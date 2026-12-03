//! `manual_range_loop`: a counter that only counts hand-written bottom-tested loops,
//! `i = K; loop { ..; if !inc_lt(&mut i, N) { break; } }` (or `dec_gt`, a `.rev()` range),
//! instead of the range loop `for i in K..N { .. }`, which builds the same nodes for a literal
//! range that runs at least once.
//!
//! A local counter is rewritten only when every use of it is one of these loops (its own
//! assignment, its body's reads and its step), and its one declaration is either the first
//! loop's start or a bare `let [mut] i: i16;`, which goes: the value it holds after a loop is
//! never read. A `temp[N]` counter becomes `#[temp(N)] for i in K..N { .. }` (its reads in the
//! body read `i`) only when nothing after the loop reads `temp[N]` by name before writing it.
//! A loop whose counter is still read afterwards stays a `loop`.

use super::*;
use crate::v2::lexer::{Token, TokenKind as K};

/// `e` as an integer literal (`5`, `-5`).
fn int_literal(e: &V2Expr) -> Option<i64> {
    match e {
        V2Expr::Int(_, v) => Some(*v),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => match inner.as_ref() {
            V2Expr::Int(_, v) => Some(-*v),
            _ => None,
        },
        _ => None,
    }
}

/// The counter a hand-written loop steps.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Counter {
    /// A local, by name.
    Local(String),
    /// `temp[N]`.
    Temp(i64),
}

/// `e` as a counter: a plain name or `temp[N]`.
fn counter_of(e: &V2Expr) -> Option<Counter> {
    match e {
        V2Expr::Ident(_, name) => Some(Counter::Local(name.clone())),
        V2Expr::Index { base, index, .. } => match (base.as_ref(), index.as_ref()) {
            (V2Expr::Ident(_, b), V2Expr::Int(_, n)) if b == "temp" => Some(Counter::Temp(*n)),
            _ => None,
        },
        _ => None,
    }
}

/// Whether `e` is `temp[n]`, or a `temp[..]` whose index is not a literal (which may be it).
fn may_be_temp(e: &V2Expr, n: i64) -> bool {
    matches!(e, V2Expr::Index { base, index, .. }
        if is_ident(base, "temp") && !matches!(index.as_ref(), V2Expr::Int(_, k) if *k != n))
}

/// A hand-written counting loop: `counter = first;` (or the counter's own `let`), then
/// `['l:] loop { body; if !step(&mut counter, bound) { break; } }`.
struct Counted<'a> {
    /// The start statement's span (its first token: `#` of an attribute, `let`, or the
    /// counter).
    start: Span,
    /// The start is the counter's own `let`.
    fused: bool,
    counter: Counter,
    /// The loop statement.
    looped: &'a V2Stmt,
    label: Option<&'a str>,
    /// The loop's body without its step.
    body: &'a [V2Stmt],
    /// The step `if`'s span.
    step: Span,
    /// The range `for` runs: `K..N`, or `(B+1..F+1).rev()`.
    range: String,
}

/// `list[i]` and `list[i + 1]` as a [`Counted`] loop: literal `first` and `bound` that fit
/// `i16`, and a range that runs at least once (`first < bound` for `inc_lt`, `first > bound`
/// for `dec_gt`), exactly what `for` builds bottom-tested.
fn counted(list: &[V2Stmt], i: usize) -> Option<Counted<'_>> {
    let [
        start,
        looped @ V2Stmt::While {
            cond: V2Expr::Bool(_, true),
            cancel_on_abort: false,
            body,
            label,
            ..
        },
    ] = list.get(i..i + 2)?
    else {
        return None;
    };
    let (span, fused, counter, first) = match start {
        V2Stmt::Assign {
            span,
            target,
            op: V2AssignOp::Set,
            value,
            pad4: None,
        } => (*span, false, counter_of(target)?, int_literal(value)?),
        V2Stmt::Let {
            span,
            name,
            ty: None | Some(V2Type::I16),
            init,
            ..
        } => (
            *span,
            true,
            Counter::Local(name.clone()),
            int_literal(init)?,
        ),
        _ => return None,
    };
    let (
        V2Stmt::If {
            span: step,
            cond,
            then_body,
            else_body,
        },
        rest,
    ) = body.split_last()?
    else {
        return None;
    };
    let [V2Stmt::Break { label: brk, .. }] = then_body.as_slice() else {
        return None;
    };
    if !else_body.is_empty() || (brk.is_some() && brk != label) {
        return None;
    }
    let V2Expr::Unary {
        op: V2UnaryOp::Not,
        inner,
        ..
    } = cond
    else {
        return None;
    };
    let V2Expr::Call {
        callee,
        type_args,
        args,
        ..
    } = inner.as_ref()
    else {
        return None;
    };
    let (V2Expr::Ident(_, step_fn), [place, bound]) = (callee.as_ref(), args.as_slice()) else {
        return None;
    };
    let V2Expr::MutRef { inner: place, .. } = &place.value else {
        return None;
    };
    if !type_args.is_empty() || counter_of(place)? != counter {
        return None;
    }
    let bound = int_literal(&bound.value)?;
    let fits = |v: i64| i16::try_from(v).is_ok();
    if !fits(first) || !fits(bound) {
        return None;
    }
    let range = match step_fn.as_str() {
        "inc_lt" if first < bound => format!("{first}..{bound}"),
        "dec_gt" if first > bound && fits(first + 1) => {
            format!("({}..{}).rev()", bound + 1, first + 1)
        }
        _ => return None,
    };
    Some(Counted {
        start: span,
        fused,
        counter,
        looped,
        label: label.as_deref(),
        body: rest,
        step: *step,
        range,
    })
}

/// One [`Counted`] loop found in a body, with the statement lists around it (outermost
/// first: each list and the index of the statement holding the next).
struct Found<'a> {
    m: Counted<'a>,
    list: &'a [V2Stmt],
    at: usize,
    outer: Vec<(&'a [V2Stmt], usize)>,
}

/// Every [`Counted`] loop in `list` and the lists nested in it.
fn find_all<'a>(
    list: &'a [V2Stmt],
    outer: &mut Vec<(&'a [V2Stmt], usize)>,
    out: &mut Vec<Found<'a>>,
) {
    for (i, s) in list.iter().enumerate() {
        if let Some(m) = counted(list, i) {
            out.push(Found {
                m,
                list,
                at: i,
                outer: outer.clone(),
            });
        }
        outer.push((list, i));
        for b in stmt_blocks(s) {
            find_all(b, outer, out);
        }
        outer.pop();
    }
}

/// Every name `list` binds or uses (nested statements included, closure bodies not).
fn direct_names(list: &[V2Stmt]) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    walk_stmts(list, &mut |s| {
        match s {
            V2Stmt::Let { name, .. }
            | V2Stmt::LetSome { name, .. }
            | V2Stmt::IfLetSome { name, .. }
            | V2Stmt::LetUninit { name, .. } => {
                names.insert(name.clone());
            }
            V2Stmt::ForEach { binding, .. } => {
                names.insert(binding.clone());
            }
            _ => {}
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Ident(_, n) = x {
                    names.insert(n.clone());
                }
            });
        }
    });
    names
}

/// Every event closure in `list` (`|param| { body }`), those inside closures too, since
/// `walk_stmts` enters closure bodies.
fn closures_in<'a>(list: &'a [V2Stmt], out: &mut Vec<(&'a str, &'a [V2Stmt])>) {
    walk_stmts(list, &mut |s| {
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Closure { param, body, .. } = x {
                    out.push((param.as_str(), body.as_slice()));
                }
            });
        }
    });
}

/// How many times `name` is read or written in `list` (nested statements included).
fn uses_in(list: &[V2Stmt], name: &str) -> usize {
    let mut n = 0;
    walk_stmts(list, &mut |s| {
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| n += usize::from(is_ident(x, name)));
        }
    });
    n
}

/// Whether `list` writes `counter` (an assignment or a `&mut` of it), holds a `continue`
/// (which skips the hand-written step but not `for`'s) or raw code, or starts a `defer` of
/// its own scope (which runs after the hand-written step but before `for`'s).
fn body_refused(list: &[V2Stmt], counter: &Counter) -> bool {
    let is_counter = |e: &V2Expr| match counter {
        Counter::Local(name) => is_ident(e, name),
        Counter::Temp(n) => may_be_temp(e, *n),
    };
    // A `defer` at the top of the body runs after the hand-written step, but before `for`'s.
    let mut refused = list.iter().any(|s| matches!(s, V2Stmt::Defer { .. }));
    walk_stmts(list, &mut |s| match s {
        V2Stmt::Continue { .. } | V2Stmt::RawAir { .. } => refused = true,
        V2Stmt::Assign { target, .. } if is_counter(target) => refused = true,
        _ => {}
    });
    refused
        || any_expr(
            list,
            &mut |x| matches!(x, V2Expr::MutRef { inner, .. } if is_counter(inner)),
        )
}

/// Whether `list` holds a `break` or `continue` that may leave it: an unlabelled one outside
/// the loops nested in it (`in_loop`: `list` is such a loop's body), or any labelled one.
fn jumps_out(list: &[V2Stmt], in_loop: bool) -> bool {
    list.iter().any(|s| match s {
        V2Stmt::Break { label, .. } | V2Stmt::Continue { label, .. } => label.is_some() || !in_loop,
        V2Stmt::While { .. } | V2Stmt::ForEach { .. } => {
            stmt_blocks(s).into_iter().any(|b| jumps_out(b, true))
        }
        _ => stmt_blocks(s).into_iter().any(|b| jumps_out(b, in_loop)),
    })
}

/// What a statement does with `temp[n]` first, seen from before it.
enum TempUse {
    /// It may read it (or holds raw code, which may).
    Read,
    /// It writes it before any read (`temp[n] = v;` with `v` not reading it), or returns.
    Done,
}

/// The first statement of `list` that reads or overwrites `temp[n]`.
fn first_temp_use(list: &[V2Stmt], n: i64) -> Option<TempUse> {
    for s in list {
        let mut raw = false;
        walk_stmts(std::slice::from_ref(s), &mut |x| {
            raw |= matches!(x, V2Stmt::RawAir { .. });
        });
        if raw {
            return Some(TempUse::Read);
        }
        // A `break` or `continue` may leave for code after an enclosing loop, past a write
        // further down: it counts as a read.
        if jumps_out(std::slice::from_ref(s), false) {
            return Some(TempUse::Read);
        }
        if let V2Stmt::Assign {
            target,
            op: V2AssignOp::Set,
            value,
            ..
        } = s
            && counter_of(target) == Some(Counter::Temp(n))
        {
            let mut reads = false;
            walk_expr(value, &mut |x| reads |= may_be_temp(x, n));
            return Some(if reads { TempUse::Read } else { TempUse::Done });
        }
        if any_expr(std::slice::from_ref(s), &mut |x| may_be_temp(x, n)) {
            return Some(TempUse::Read);
        }
        if matches!(s, V2Stmt::Return { .. }) {
            return Some(TempUse::Done);
        }
    }
    None
}

/// Whether something after the loop `f` may read `temp[n]` before writing it: a `defer`
/// registered before it (in its list or one around it), the rest of its list, then of each
/// list around it; an enclosing loop's own test and body (from the top, its next run) come
/// before what follows that loop (which a test other than `true` may reach too), a `break` or
/// `continue` (or a labelled one in the loop's body) may leave past a write, and an
/// enclosing `defer` may run anywhere.
fn temp_read_after(f: &Found<'_>, n: i64) -> bool {
    // A `defer` registered before the loop, in its list or one around it, runs after it.
    let deferred_read = |before: &[V2Stmt]| {
        before.iter().any(|s| {
            matches!(s, V2Stmt::Defer { .. })
                && (any_expr(std::slice::from_ref(s), &mut |x| may_be_temp(x, n)) || {
                    let mut raw = false;
                    walk_stmts(std::slice::from_ref(s), &mut |x| {
                        raw |= matches!(x, V2Stmt::RawAir { .. });
                    });
                    raw
                })
        })
    };
    // A labelled jump out of the body leaves past what follows the loop.
    if jumps_out(f.m.body, true)
        || deferred_read(&f.list[..f.at])
        || f.outer.iter().any(|&(list, at)| deferred_read(&list[..at]))
    {
        return true;
    }
    match first_temp_use(&f.list[f.at + 2..], n) {
        Some(TempUse::Read) => return true,
        Some(TempUse::Done) => return false,
        None => {}
    }
    for &(list, at) in f.outer.iter().rev() {
        let s = &list[at];
        match s {
            V2Stmt::Defer { .. } => return true,
            V2Stmt::While { cond, body, .. } => {
                let mut reads = false;
                walk_expr(cond, &mut |x| reads |= may_be_temp(x, n));
                if reads {
                    return true;
                }
                // The next pass writes it first; a test other than `true` may also end the
                // loop, for what follows it.
                match first_temp_use(body, n) {
                    Some(TempUse::Read) => return true,
                    Some(TempUse::Done) if matches!(cond, V2Expr::Bool(_, true)) => return false,
                    _ => {}
                }
            }
            V2Stmt::ForEach { .. } => return true,
            _ => {}
        }
        match first_temp_use(&list[at + 1..], n) {
            Some(TempUse::Read) => return true,
            Some(TempUse::Done) => return false,
            None => {}
        }
    }
    false
}

/// The token-level parts of a [`Counted`] loop whose start is token `at` and whose step
/// `if` is token `step_at`: the loop's opening `{` and closing `}` and its label's token.
struct LoopTokens {
    label: Option<usize>,
    open: usize,
    close: usize,
}

fn loop_tokens(tokens: &[Token], at: usize, step_at: usize, labelled: bool) -> Option<LoopTokens> {
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    // The start's `;` at depth 0.
    let mut depth = 0i32;
    let mut semi = None;
    for (k, t) in tokens.iter().enumerate().skip(at) {
        match t.kind {
            K::LParen | K::LBracket | K::LBrace => depth += 1,
            K::RParen | K::RBracket | K::RBrace => depth -= 1,
            K::Semicolon if depth == 0 => {
                semi = Some(k);
                break;
            }
            K::Eof => return None,
            _ => {}
        }
    }
    let semi = semi?;
    let mut loop_at = semi + 1;
    let label = match kind(loop_at) {
        Some(K::Label(_)) if kind(loop_at + 1) == Some(&K::Colon) => {
            loop_at += 2;
            Some(semi + 1)
        }
        _ => None,
    };
    if label.is_some() != labelled
        || !matches!(kind(loop_at), Some(K::Ident(w)) if w == "loop")
        || kind(loop_at + 1) != Some(&K::LBrace)
    {
        return None;
    }
    let open = loop_at + 1;
    let mut depth = 0i32;
    let mut close = None;
    for (k, t) in tokens.iter().enumerate().skip(open) {
        match t.kind {
            K::LBrace => depth += 1,
            K::RBrace => {
                depth -= 1;
                if depth == 0 {
                    close = Some(k);
                    break;
                }
            }
            K::Eof => return None,
            _ => {}
        }
    }
    let close = close?;
    // `if ..(..) { break ['label]; } }`
    let brk_semi = close.checked_sub(2)?;
    let brk = if matches!(kind(brk_semi.checked_sub(1)?), Some(K::Label(_))) {
        brk_semi - 2
    } else {
        brk_semi - 1
    };
    if step_at <= open
        || kind(close - 1) != Some(&K::RBrace)
        || kind(brk_semi) != Some(&K::Semicolon)
        || !matches!(kind(brk), Some(K::Ident(w)) if w == "break")
        || kind(brk - 1) != Some(&K::LBrace)
    {
        return None;
    }
    Some(LoopTokens { label, open, close })
}

impl FileLinter<'_> {
    /// The edits writing `m` as `header` (`for i in range {` with any attribute and label):
    /// from its start through the loop's `{`, and its step `if` with the space before it.
    /// `renames` are body tokens `(first, last)` whose text becomes `binding`.
    fn range_loop_edits(
        &self,
        m: &Counted<'_>,
        attr: &str,
        binding: &str,
        temp_reads: Option<i64>,
    ) -> Option<Vec<TextEdit>> {
        let tokens = self.tokens;
        let at = self.token_at(m.start)?;
        let step_at = self.token_at(m.step)?;
        let t = loop_tokens(tokens, at, step_at, m.label.is_some())?;
        let start = self.offset(tokens[at].span)?;
        let head_end = self.offset(tokens[t.open].span)? + 1;
        let step_start = self.offset(tokens[step_at].span)?;
        let step_end = self.offset(tokens[t.close - 1].span)? + 1;
        let label = match t.label {
            Some(l) => format!(
                "{}: ",
                self.source
                    .get(self.offset(tokens[l].span)?..self.offset(tokens[l + 1].span)?)?
                    .trim()
            ),
            None => String::new(),
        };
        let cut = self
            .source
            .get(..step_start)?
            .trim_end()
            .len()
            .max(head_end);
        let mut edits = vec![TextEdit {
            start,
            end: head_end,
            replacement: format!("{attr}{label}for {binding} in {} {{", m.range),
        }];
        if let Some(n) = temp_reads {
            // `temp [ n ]` tokens of the body (not a field `x.temp[n]`) read the binding.
            for k in t.open + 1..step_at {
                let is =
                    |j: usize, f: &dyn Fn(&K) -> bool| tokens.get(j).is_some_and(|t| f(&t.kind));
                if is(k, &|x| matches!(x, K::Ident(w) if w == "temp"))
                    && is(k + 1, &|x| *x == K::LBracket)
                    && is(k + 2, &|x| *x == K::Int(n))
                    && is(k + 3, &|x| *x == K::RBracket)
                    && !is(k - 1, &|x| *x == K::Dot)
                {
                    edits.push(TextEdit {
                        start: self.offset(tokens[k].span)?,
                        end: self.offset(tokens[k + 3].span)? + 1,
                        replacement: binding.to_owned(),
                    });
                }
            }
        }
        edits.push(TextEdit {
            start: cut,
            end: step_end,
            replacement: String::new(),
        });
        Some(edits)
    }

    /// The edit removing the statement `let [mut] name: i16;` (with any attribute) at `span`:
    /// from just past the token before it through its `;`.
    fn remove_decl_edit(&self, span: Span) -> Option<TextEdit> {
        let toks = self.tokens;
        let at = self.token_at(span)?;
        let semi = toks[at..]
            .iter()
            .position(|t| matches!(t.kind, K::Semicolon | K::LBrace | K::RBrace | K::Eof))?
            + at;
        if toks[semi].kind != K::Semicolon
            || !matches!(
                toks[at.checked_sub(1)?].kind,
                K::Semicolon | K::LBrace | K::RBrace
            )
        {
            return None;
        }
        Some(TextEdit {
            start: self.offset(toks[at - 1].span)? + 1,
            end: self.offset(toks[semi].span)? + 1,
            replacement: String::new(),
        })
    }

    /// `manual_range_loop` over the tree body `body`: see the module docs. Each counter's
    /// loops are one finding (a local's loops and its declaration go together), reported only
    /// where the rewrite builds the same bytes.
    pub(super) fn manual_range_loops(&mut self, body: &[V2Stmt]) {
        if self.unbuilt
            || ["inc_lt", "dec_gt"]
                .iter()
                .any(|f| self.user_fn(f) || self.bound.contains(*f))
        {
            return;
        }
        // A counter an event closure may see is left as it is: a local a closure names, or a
        // temp any closure in the tree reads (closures run when their events fire).
        let mut closures = Vec::new();
        closures_in(body, &mut closures);
        let mut closure_names = BTreeSet::new();
        for (param, b) in &closures {
            closure_names.insert((*param).to_owned());
            closure_names.extend(direct_names(b));
        }
        let mut found = Vec::new();
        find_all(body, &mut Vec::new(), &mut found);
        if found.is_empty() {
            return;
        }
        // Every name the tree uses or binds (a local loop's `_name` must be new) and every
        // name the file and the tree's scope give a meaning.
        // A list's names and those of the closures in it.
        let names_in = |list: &[V2Stmt]| {
            let mut names = direct_names(list);
            let mut inner = Vec::new();
            closures_in(list, &mut inner);
            for (param, b) in inner {
                names.insert(param.to_owned());
                names.extend(direct_names(b));
            }
            names
        };
        let mut global: BTreeSet<String> = self.item_names.clone();
        global.extend(self.const_names.iter().cloned());
        global.extend(self.bound.iter().cloned());
        let mut taken = names_in(body);
        taken.extend(global.iter().cloned());
        // The binding each temp loop gets, by its `loop` statement: a loop inside another
        // takes a name the outer one did not.
        let mut chosen: Vec<(*const V2Stmt, String)> = Vec::new();
        let mut raw_code = Vec::new();
        walk_stmts(body, &mut |s| {
            if let V2Stmt::RawAir { code, .. } = s {
                raw_code.push(code.as_str());
            }
        });

        let mut by_local: BTreeMap<String, Vec<&Found<'_>>> = BTreeMap::new();
        let mut proposals: Vec<(Span, String, Vec<TextEdit>)> = Vec::new();
        for f in &found {
            match &f.m.counter {
                Counter::Local(name) => by_local.entry(name.clone()).or_default().push(f),
                Counter::Temp(n) => {
                    if !(0..=7).contains(n)
                        || closures
                            .iter()
                            .any(|(_, b)| first_temp_use(b, *n).is_some())
                        || body_refused(f.m.body, &f.m.counter)
                        || temp_read_after(f, *n)
                    {
                        continue;
                    }
                    let mut reads = false;
                    walk_stmts(f.m.body, &mut |s| {
                        for e in stmt_exprs(s) {
                            walk_expr(e, &mut |x| reads |= may_be_temp(x, *n));
                        }
                    });
                    // A name the body does not use, nor an enclosing temp loop's binding.
                    let mut busy = names_in(f.m.body);
                    busy.extend(global.iter().cloned());
                    busy.extend(
                        chosen
                            .iter()
                            .filter(|(at, _)| {
                                f.outer.iter().any(|&(l, k)| std::ptr::eq(&l[k], *at))
                            })
                            .map(|(_, b)| b.clone()),
                    );
                    let prefix = if reads { "" } else { "_" };
                    let binding = ["i", "j", "k", "n", "m"]
                        .iter()
                        .map(|b| format!("{prefix}{b}"))
                        .chain((1..).map(|k| format!("{prefix}i{k}")))
                        .find(|b| !busy.contains(b))
                        .unwrap_or_default();
                    let attr = format!("#[temp({n})] ");
                    let Some(edits) = self.range_loop_edits(&f.m, &attr, &binding, Some(*n)) else {
                        continue;
                    };
                    chosen.push((std::ptr::from_ref(f.m.looped), binding.clone()));
                    let header = format!("{attr}for {binding} in {}", f.m.range);
                    proposals.push((f.m.start, header, edits));
                }
            }
        }
        // A frame word read by number (`local[k]`, in source or raw code) may be the counter's
        // own: its loops are left as they are.
        let numbered_locals = any_expr(
            body,
            &mut |x| matches!(x, V2Expr::Index { base, .. } if is_ident(base, "local")),
        ) || raw_code.iter().any(|c| c.contains("local"));
        'local: for (name, loops) in by_local {
            if numbered_locals
                || closure_names.contains(&name)
                || self.read_by_string_token(&name)
                || raw_code.iter().any(|c| raw_names(c, &name))
            {
                continue;
            }
            // The one binder of `name`: the first loop's own `let`, or `let [mut] name: i16;`.
            let mut binders = Vec::new();
            walk_stmts(body, &mut |s| match s {
                V2Stmt::Let { name: n, .. }
                | V2Stmt::LetSome { name: n, .. }
                | V2Stmt::IfLetSome { name: n, .. }
                | V2Stmt::LetUninit { name: n, .. }
                | V2Stmt::ForEach { binding: n, .. }
                    if *n == name =>
                {
                    binders.push(s);
                }
                _ => {}
            });
            let [binder] = binders.as_slice() else {
                continue;
            };
            let decl = match binder {
                V2Stmt::LetUninit {
                    span,
                    ty: V2Type::I16,
                    param: None,
                    ..
                } => Some(*span),
                V2Stmt::Let { span, .. }
                    if loops.iter().any(|f| f.m.fused && f.m.start == *span) =>
                {
                    None
                }
                _ => continue,
            };
            // Every use of the counter is one of its loops'.
            let mut in_loops = 0;
            for f in &loops {
                if body_refused(f.m.body, &f.m.counter) {
                    continue 'local;
                }
                in_loops += uses_in(std::slice::from_ref(f.m.looped), &name)
                    + uses_in(&f.list[f.at..=f.at], &name);
            }
            if in_loops != uses_in(body, &name) {
                continue;
            }
            let mut edits = Vec::new();
            if let Some(span) = decl {
                let Some(edit) = self.remove_decl_edit(span) else {
                    continue;
                };
                edits.push(edit);
            }
            // Every loop binds the same name, which the backend gives one frame local, as the
            // shared counter had: `_name` when no body reads it.
            let read = loops.iter().any(|f| uses_in(f.m.body, &name) > 0);
            let binding = if read || name.starts_with('_') {
                name.clone()
            } else {
                format!("_{name}")
            };
            if binding != name && taken.contains(&binding) {
                continue;
            }
            let mut header = String::new();
            for f in &loops {
                let Some(e) = self.range_loop_edits(&f.m, "", &binding, None) else {
                    continue 'local;
                };
                edits.extend(e);
                if header.is_empty() {
                    header = format!("for {binding} in {}", f.m.range);
                }
            }
            let at = loops
                .iter()
                .map(|f| f.m.start)
                .min_by_key(|s| (s.line, s.column));
            if let Some(at) = at {
                proposals.push((at, header, edits));
            }
        }
        for (at, header, edits) in proposals {
            // A behavioral lift may also keep a rewrite whose frame words land elsewhere (the
            // `for` counter is declared where its loop is), where the tree's proof holds.
            if !edits
                .iter()
                .any(|e| self.source.get(e.start..e.end).is_none_or(has_comment))
            {
                self.behavioral.push(LintDiagnostic {
                    rule: MANUAL_RANGE_LOOP,
                    severity: Severity::Warning,
                    file: self.file.to_owned(),
                    line: at.line,
                    column: at.column,
                    message: "this counter only counts a `loop`: it is a range `for`".to_owned(),
                    help: Some(format!("write `{header} {{ .. }}`")),
                    suggestion: None,
                    note: None,
                    fix: Some(LintFix {
                        edits: edits.clone(),
                        imports: Vec::new(),
                        applicability: Applicability::MaybeIncorrect,
                    }),
                });
            }
            let (stmt, flows, secondary) = (self.stmt, self.stmt_flows, self.secondary);
            (self.stmt, self.stmt_flows, self.secondary) = (Some(at), false, false);
            self.propose(
                MANUAL_RANGE_LOOP,
                at,
                "this counter only counts a `loop` from a literal to a literal, stepping last: \
                 it is a range `for`"
                    .to_owned(),
                format!("write `{header} {{ .. }}`; it builds the same nodes"),
                header,
                edits,
                None,
            );
            (self.stmt, self.stmt_flows, self.secondary) = (stmt, flows, secondary);
        }
    }
}
