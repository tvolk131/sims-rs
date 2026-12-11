//! `temp_binding`, a lift rule: a temp a block's statements store and then read by register,
//! written as a `#[temp(k)]` binding (`sims_antics::v2::temp_bindings`, which rewrites it back
//! to `temp[k]` before lowering), so each rewrite builds the same nodes; the proposal is kept
//! where the object builds the same bytes. Three shapes:
//!
//! * a store `temp[k] = v;` read later: `#[temp(k)] let [mut] name = v;`, a draw named `roll`
//!   and any other value `value` (`_k` after the name for `temp[1]` and up);
//! * a statement whose branches store `temp[k]` (it is not a store itself), read later, or an
//!   `if` whose test stores it and which reads it itself (`if try_daily(&mut temp[0]) {
//!   temp[0] -= 2; .. }`, v3.3 Wave 7H-3):
//!   `#[temp(k)] let [mut] value: i16;` declared before it;
//! * a pass-through call `f(temps)` after stores of its words, on branches or out of order:
//!   each word from `temp[0]` up, while one is found, bound as `word_k` from its last store
//!   (or a declaration before the statement whose branches store it), and the call written
//!   `f(temps(word_0, .., word_m))`.
//!
//! The last shape reads and writes the lifter's intermediate pass-throughs, which parse under
//! its guard alone (v3.2 Wave 6G-3, `sims_antics::v2::temp_args`): the lift's last pass writes
//! each as the typed call or `call_with_temps!`. So that shape is proposed under the guard
//! alone, and no user's file is offered `temps` or `temps(..)`; a `call_with_temps!(..)`
//! reads the temps unnamed, so the stores before one are no shape at all.
//!
//! Each `temp[k]` in the range is written as the name. The range ends at a statement reading
//! the register (a name only stored would never be read), up to the next store of the
//! register that does not read it, cut back (to an earlier such statement) until the
//! compiler's own check of the binding ([`check_binding`]) accepts it: no read after a call or
//! raw block that may have written the register, and so on. `mut` is what the compiler's
//! mutability rule asks (`needless_mut`'s `needs_mut`). A statement that does not start its
//! line, a name its member (header and block) already spells, and a `temp[k]` not spelled `temp[k]` are left alone. A
//! declaration or a call's words over the statements of a store's binding wait for the next
//! pass, which names the store first.
//!
//! [`temp_places`] tells the other lints where a name is its register.

use super::cursor_walk::member_bodies;
use super::mut_bindings::needs_mut;
use super::*;
use sims_antics::v2::ast::CallArg;
use sims_antics::v2::ast::{ForEachIter, MatchArm};
use sims_antics::v2::cursor;
use sims_antics::v2::lexer::{Token, TokenKind as K};
use sims_antics::v2::temp_bindings::check_binding;
use std::cell::OnceCell;

/// The most ranges one store tries, longest first.
const MAX_TRIES: usize = 4;

/// `temp[k] = v;`: `k` and `v`.
fn temp_store(s: &V2Stmt) -> Option<(u8, &V2Expr)> {
    let V2Stmt::Assign {
        target,
        op: V2AssignOp::Set,
        value,
        pad4: None,
        ..
    } = s
    else {
        return None;
    };
    Some((literal_temp(target)?, value))
}

/// The register a literal `temp[k]` names.
fn literal_temp(e: &V2Expr) -> Option<u8> {
    let V2Expr::Index { base, index, .. } = e else {
        return None;
    };
    match (base.as_ref(), index.as_ref()) {
        (V2Expr::Ident(_, t), V2Expr::Int(_, k)) if t == "temp" => {
            u8::try_from(*k).ok().filter(|k| *k < 8)
        }
        _ => None,
    }
}

/// Renames each `temp[k]` in statements and expressions to `name`, noting where each was,
/// whether one is written, and whether one is read (not only stored, by `=` or as a `&mut`
/// destination).
#[derive(Default)]
struct Rename<'n> {
    k: u8,
    name: &'n str,
    spans: Vec<Span>,
    writes: bool,
    reads: bool,
}

impl Rename<'_> {
    fn stmts(&mut self, list: &mut [V2Stmt]) {
        for s in list {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &mut V2Stmt) {
        match s {
            V2Stmt::Let { init, .. } => self.expr(init),
            V2Stmt::LetSome {
                init, else_body, ..
            } => {
                self.expr(init);
                self.stmts(else_body);
            }
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => {
                self.expr(init);
                self.stmts(then_body);
                self.stmts(else_body);
            }
            V2Stmt::Assign {
                target, op, value, ..
            } => {
                let own = literal_temp(target) == Some(self.k);
                self.writes |= own;
                let reads = self.reads;
                self.expr(target);
                if own && *op == V2AssignOp::Set {
                    self.reads = reads;
                }
                self.expr(value);
            }
            V2Stmt::Block { body, .. } => self.stmts(body),
            V2Stmt::Guard { init, body, .. } => {
                for e in init.exprs_mut() {
                    self.expr(e);
                }
                for b in init.bodies_mut() {
                    self.stmts(b);
                }
                self.stmts(body);
            }
            V2Stmt::Release { .. } => {}
            V2Stmt::While { cond, body, .. } => {
                self.expr(cond);
                self.stmts(body);
            }
            V2Stmt::ForEach {
                iter,
                body,
                else_body,
                ..
            } => {
                self.iter(iter);
                self.stmts(body);
                if let Some(e) = else_body {
                    self.stmts(e);
                }
            }
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.expr(cond);
                self.stmts(then_body);
                self.stmts(else_body);
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for MatchArm { body, .. } in arms {
                    self.stmts(body);
                }
            }
            V2Stmt::Return { value: Some(v), .. } => self.expr(v),
            V2Stmt::Expr { expr, .. } => self.expr(expr),
            V2Stmt::Return { value: None, .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. }
            | V2Stmt::ReturnError { .. }
            | V2Stmt::RawAir { .. }
            | V2Stmt::LetUninit { .. } => {}
        }
    }

    fn iter(&mut self, iter: &mut ForEachIter) {
        for e in iter.exprs_mut() {
            self.expr(e);
        }
    }

    fn expr(&mut self, e: &mut V2Expr) {
        if literal_temp(e) == Some(self.k) {
            let at = e.span();
            self.spans.push(at);
            self.reads = true;
            *e = V2Expr::Ident(at, self.name.to_owned());
            return;
        }
        match e {
            V2Expr::Int(..)
            | V2Expr::Bool(..)
            | V2Expr::Str(..)
            | V2Expr::Ident(..)
            | V2Expr::Path(..) => {}
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                for i in items {
                    self.expr(i);
                }
            }
            V2Expr::Field { base, .. } => self.expr(base),
            V2Expr::Index { base, index, .. } => {
                self.expr(base);
                self.expr(index);
            }
            V2Expr::MutRef { inner, .. } => {
                let own = literal_temp(inner) == Some(self.k);
                self.writes |= own;
                let reads = self.reads;
                self.expr(inner);
                if own {
                    self.reads = reads;
                }
            }
            V2Expr::Deref { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Unsafe { inner, .. }
            | V2Expr::Try { inner, .. } => self.expr(inner),
            V2Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            V2Expr::Call { callee, args, .. } => {
                self.expr(callee);
                for a in args {
                    self.expr(&mut a.value);
                }
            }
            V2Expr::MethodCall { receiver, args, .. } => {
                self.expr(receiver);
                for a in args {
                    self.expr(&mut a.value);
                }
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for a in arms {
                    self.expr(&mut a.value);
                }
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                self.expr(cond);
                self.expr(then_value);
                self.expr(else_value);
            }
            V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } => self.stmts(body),
        }
    }
}

/// Whether `e` is the draw `random(n)`.
fn is_draw(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Call { callee, .. } if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "random"))
}

/// A binding found: where its store starts, the edits writing it, and its `let`.
type Found = (Span, Vec<TextEdit>, String);

impl FileLinter<'_> {
    /// `temp_binding` (proposed only in its mode): each store of a temp whose register later
    /// statements of its block read, in the file's trees, hooks and handlers, written as a
    /// `#[temp(k)] let` those reads name, kept where the object builds the same bytes.
    pub(super) fn temp_bindings(&mut self, members: &[ObjectMember]) {
        let (mut stores, mut others): (Vec<Found>, Vec<Found>) = (Vec::new(), Vec::new());
        for body in member_bodies(members) {
            let extent = self.member_extent(body).unwrap_or((0, self.tokens.len()));
            let names = Names {
                spelled: self.names_spelled(extent),
                extent,
                braces: OnceCell::new(),
            };
            self.bindings_in(body, &names, &mut stores, &mut others);
        }
        // A declaration or a call's words over the statements of a store's binding waits for
        // the next pass, which sees the binding: the store's own `let` names it closer.
        let extent = |f: &Found| {
            let start = f.1.iter().map(|e| e.start).min().unwrap_or(0);
            (start, f.1.iter().map(|e| e.end).max().unwrap_or(start))
        };
        let held: Vec<(usize, usize)> = stores.iter().map(extent).collect();
        others.retain(|f| {
            let (a, b) = extent(f);
            !held.iter().any(|&(c, d)| a <= d && c <= b)
        });
        // Of a declaration inside a block and one before the block naming the same reads
        // (`unsafe { if try_daily(&mut temp[0]) { .. } }`), the outer one: the block then
        // holds no register, and the two would not apply together. A nested proposal renaming
        // other reads (another register) stays.
        let spans: Vec<(usize, usize)> = others.iter().map(extent).collect();
        let shared = |a: &[TextEdit], b: &[TextEdit]| {
            a.iter().any(|x| {
                b.iter()
                    .any(|y| x.start < x.end && x.start < y.end && y.start < x.end)
            })
        };
        let keep: Vec<bool> = (0..others.len())
            .map(|n| {
                let (a, b) = spans[n];
                !(0..others.len()).any(|m| {
                    let (c, d) = spans[m];
                    c <= a && b <= d && (c, d) != (a, b) && shared(&others[n].1, &others[m].1)
                })
            })
            .collect();
        let mut n = 0;
        others.retain(|_| {
            n += 1;
            keep[n - 1]
        });
        stores.extend(others);
        for (at, edits, binding) in stores {
            let saved = self.stmt.take();
            self.propose(
                TEMP_BINDING,
                at,
                "a temp the statements after its store read by register".to_owned(),
                format!("name it with `{binding}`; it builds the same nodes"),
                binding,
                edits,
                None,
            );
            self.stmt = saved;
        }
    }

    /// Every name the tokens `from..to` spell, but a field's or a path's last segment, with
    /// the tokens spelling it.
    fn names_spelled(&self, (from, to): (usize, usize)) -> BTreeMap<&str, Vec<usize>> {
        let mut out: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for i in from..to {
            if let K::Ident(w) = &self.tokens[i].kind
                && !i
                    .checked_sub(1)
                    .is_some_and(|p| matches!(self.tokens[p].kind, K::Dot | K::ColonColon))
            {
                out.entry(w.as_str()).or_default().push(i);
            }
        }
        out
    }

    /// The tokens of the member whose block `body` is: from after the `}` or `;` before its
    /// header (so its parameters count) to the block's `}`. A local's name need only be new
    /// there, as a `fn`'s locals are its own; `None` where the block is not found.
    fn member_extent(&self, body: &[V2Stmt]) -> Option<(usize, usize)> {
        let at = stmt_span(body.first()?);
        let first = self
            .tokens
            .partition_point(|t| (t.span.line, t.span.column) < (at.line, at.column));
        let mut depth = 0usize;
        let mut open = None;
        for i in (0..first).rev() {
            match self.tokens[i].kind {
                K::RBrace => depth += 1,
                K::LBrace if depth == 0 => {
                    open = Some(i);
                    break;
                }
                K::LBrace => depth -= 1,
                _ => {}
            }
        }
        let open = open?;
        let header = (0..open)
            .rev()
            .find(|&i| matches!(self.tokens[i].kind, K::RBrace | K::Semicolon))
            .map_or(0, |i| i + 1);
        let mut depth = 0usize;
        for i in open..self.tokens.len() {
            match self.tokens[i].kind {
                K::LBrace => depth += 1,
                K::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((header, i + 1));
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Whether a binding `let name` at `list[i]` (its scope: from there to the end of `list`'s
    /// block) neither shadows nor is shadowed by what the member already spells `name`: each
    /// such spelling sits in braces wholly before or after that scope (a sibling branch's own
    /// binding, `if a { let value: i16; .. } else { <here> }`). A name never spelled is free;
    /// one in the header (a parameter) or among `list`'s own statements is not.
    fn name_free(&self, names: &Names<'_>, name: &str, list: &[V2Stmt], i: usize) -> bool {
        let Some(at) = names.spelled.get(name) else {
            return true;
        };
        let (from, to) = names.extent;
        let braces = names
            .braces
            .get_or_init(|| Braces::of(&self.tokens[from..to]));
        let token = |at: Span| {
            self.tokens
                .partition_point(|t| (t.span.line, t.span.column) < (at.line, at.column))
        };
        // The scope, in tokens relative to the member: the statement's first token through
        // the `}` closing its list's block.
        let Some(start) = token(stmt_span(&list[i])).checked_sub(from) else {
            return false;
        };
        let Some(end) = braces.open[start].map(|o| braces.close[o]) else {
            return false;
        };
        // A binding's scope never leaves the braces holding its name.
        at.iter()
            .all(|&t| braces.open[t - from].is_some_and(|o| braces.close[o] < start || o > end))
    }

    /// The bindings of `list` and of every list nested in it: the stores' (`stores`) and the
    /// declarations and calls' words (`others`).
    fn bindings_in(
        &self,
        list: &[V2Stmt],
        names: &Names<'_>,
        stores: &mut Vec<Found>,
        others: &mut Vec<Found>,
    ) {
        // The registers each statement's own declaration names.
        let mut declared = vec![0u8; list.len()];
        for (i, s) in list.iter().enumerate() {
            for b in cursor::stmt_lists(s) {
                self.bindings_in(b, names, stores, others);
            }
            stores.extend(self.binding(list, i, names));
            if let Some((k, found)) = self.declared(list, i, names, &declared) {
                declared[i] = 1 << k;
                others.push(found);
            }
            others.extend(self.words(list, i, names));
        }
    }

    /// The store `list[i]` as a binding of the longest range the compiler accepts.
    fn binding(&self, list: &[V2Stmt], i: usize, names: &Names<'_>) -> Option<Found> {
        let (k, value) = temp_store(&list[i])?;
        let name = register_name(if is_draw(value) { "roll" } else { "value" }, k);
        if !self.name_free(names, &name, list, i) {
            return None;
        }
        let plan = Plan {
            k,
            i,
            name,
            init: true,
        };
        ends(list, i, k)
            .into_iter()
            .find_map(|j| self.planned(list, j, std::slice::from_ref(&plan), false))
    }

    /// A declared binding `#[temp(k)] let mut value: i16;` before `list[i]`, a statement
    /// whose branches store `temp[k]` (and which is not itself a store), over the longest
    /// range the compiler accepts, with `k`. A statement after one whose own declaration of
    /// `k` is proposed (`declared`, by statement) is not tried: that range spans this
    /// statement's stores if the compiler takes it, and two `let value`s in one list would
    /// shadow. One after statements whose declarations the compiler refused (or a store it
    /// names over no range, `if !try_daily(&mut temp[0]) { .. }` read by nothing) still is.
    fn declared(
        &self,
        list: &[V2Stmt],
        i: usize,
        names: &Names<'_>,
        declared: &[u8],
    ) -> Option<(u8, Found)> {
        if temp_store(&list[i]).is_some() {
            return None;
        }
        (0..8u8).find_map(|k| {
            if !probe(&list[i], k).0 || declared[..i].iter().any(|d| d & 1 << k != 0) {
                return None;
            }
            let name = register_name("value", k);
            if !self.name_free(names, &name, list, i) {
                return None;
            }
            let plan = Plan {
                k,
                i,
                name,
                init: false,
            };
            // The statement itself last: an `if` whose own test stores the register and which
            // then reads it (`if try_daily(&mut temp[0]) { temp[0] -= 2; .. }`) names it alone.
            // One storing it on its branches alone waits for a binding inside them, which
            // keeps the branch's own `let` (`let value = if ..`). A branch opening on an `if`
            // that tests the register is no exception: the lift's later join of the two tests
            // (`try_daily(&mut value) && value > 80`) reads the store on the right of `&&`,
            // which the compiler takes with the name (v3.3 Wave 7J-1).
            let mut tries = ends(list, i, k);
            if test_stores(&list[i], k) && probe(&list[i], k).1 {
                tries.push(i);
            }
            tries
                .into_iter()
                .find_map(|j| self.planned(list, j, std::slice::from_ref(&plan), false))
                .map(|f| (k, f))
        })
    }

    /// The pass-through `f(temps)` at `list[j]` written `f(temps(word_0, .., word_m))`: each
    /// word, from `temp[0]` up while one is found, bound (`#[temp(k)] let word_k`) from its
    /// last store before the call (or a declaration before the statement whose branches store
    /// it) to the call.
    fn words(&self, list: &[V2Stmt], j: usize, names: &Names<'_>) -> Option<Found> {
        pass_through(&list[j])?;
        let mut plans: Vec<Plan> = Vec::new();
        let mut found = None;
        for k in 0..8u8 {
            let name = format!("word_{k}");
            let mut next = None;
            for i in (0..j)
                .rev()
                .filter(|&i| probe(&list[i], k).0)
                .take(MAX_TRIES)
            {
                // Its scope opens at the store.
                if !self.name_free(names, &name, list, i) {
                    break;
                }
                let init = temp_store(&list[i]).is_some_and(|(t, v)| t == k && !reads(v, k));
                let mut trial = plans.clone();
                trial.push(Plan {
                    k,
                    i,
                    name: name.clone(),
                    init,
                });
                if let Some(f) = self.planned(list, j, &trial, true) {
                    next = Some((trial, f));
                    break;
                }
                if init {
                    break;
                }
            }
            let Some((trial, f)) = next else {
                break;
            };
            plans = trial;
            found = Some(f);
        }
        found
    }

    /// `plans` applied to `list[..=j]` (and, with `words`, the pass-through at `list[j]`
    /// written with their names), when the compiler accepts each binding to `list[j]`: the
    /// proposal.
    fn planned(&self, list: &[V2Stmt], j: usize, plans: &[Plan], words: bool) -> Option<Found> {
        let mut cand: Vec<V2Stmt> = list[..=j].to_vec();
        let mut renames: Vec<(Vec<Span>, bool)> = Vec::new();
        for p in plans {
            let from = if p.init { p.i + 1 } else { p.i };
            let mut rename = Rename {
                k: p.k,
                name: &p.name,
                ..Rename::default()
            };
            rename.stmts(&mut cand[from..]);
            renames.push((rename.spans, rename.writes));
        }
        let temps_at = if words {
            let at = pass_through_mut(&mut cand[j])?;
            let span = at.span();
            *at = V2Expr::Call {
                span,
                callee: Box::new(V2Expr::Ident(span, "temps".to_owned())),
                type_args: Vec::new(),
                args: plans
                    .iter()
                    .map(|p| CallArg {
                        span,
                        value: V2Expr::Ident(span, p.name.clone()),
                    })
                    .collect(),
            };
            Some(span)
        } else {
            None
        };
        for p in plans.iter().filter(|p| p.init) {
            let (_, value) = temp_store(&list[p.i])?;
            cand[p.i] = V2Stmt::Let {
                span: stmt_span(&list[p.i]),
                name: p.name.clone(),
                tuple: None,
                ty: None,
                init: value.clone(),
                slot: None,
                temp: Some(p.k),
                is_mut: false,
            };
        }
        let mut decls: Vec<&Plan> = plans.iter().filter(|p| !p.init).collect();
        decls.sort_by_key(|p| (std::cmp::Reverse(p.i), std::cmp::Reverse(p.k)));
        for p in &decls {
            cand.insert(
                p.i,
                V2Stmt::LetUninit {
                    span: stmt_span(&list[p.i]),
                    name: p.name.clone(),
                    ty: V2Type::I16,
                    slot: None,
                    param: None,
                    temp: Some(p.k),
                    is_mut: false,
                },
            );
        }
        let mut muts = Vec::new();
        for (p, (_, writes)) in plans.iter().zip(&renames) {
            let at = cand.iter().position(|s| {
                matches!(s, V2Stmt::Let { name, temp: Some(_), .. }
                    | V2Stmt::LetUninit { name, temp: Some(_), .. } if *name == p.name)
            })?;
            if !matches!(check_binding(&cand, at), Ok(end) if end == cand.len()) {
                return None;
            }
            let rest = &cand[at + 1..];
            muts.push(needs_mut(rest, &p.name, p.init, self.raw_edges, true).unwrap_or(*writes));
        }
        self.plan_edits(list, plans, &renames, &muts, temps_at)
    }

    /// The edits writing `plans` (each binding's `let` and its renamed reads) and, at
    /// `temps_at`, the call's words.
    fn plan_edits(
        &self,
        list: &[V2Stmt],
        plans: &[Plan],
        renames: &[(Vec<Span>, bool)],
        muts: &[bool],
        temps_at: Option<Span>,
    ) -> Option<Found> {
        let mut edits = Vec::new();
        let mut lets = Vec::new();
        let mut inserts: BTreeMap<usize, (usize, String)> = BTreeMap::new();
        for ((p, (spans, _)), m) in plans.iter().zip(renames).zip(muts) {
            let mutable = if *m { "mut " } else { "" };
            let at = stmt_span(&list[p.i]);
            let (start, end) = if p.init {
                self.register_text(at, p.k)?
            } else {
                // Above the comments on the statement: a directive there covers it alone.
                let start = self.above_comments(self.offset(at)?);
                (start, start)
            };
            let indent = self.indent_before(start)?;
            if p.init {
                let text = format!("#[temp({})]\n{indent}let {mutable}{}", p.k, p.name);
                lets.push(text.clone());
                edits.push(TextEdit {
                    start,
                    end,
                    replacement: text,
                });
            } else {
                let text = format!(
                    "#[temp({})]\n{indent}let {mutable}{}: i16;\n{indent}",
                    p.k, p.name
                );
                lets.push(text.trim_end().to_owned());
                inserts
                    .entry(p.i)
                    .or_insert((start, String::new()))
                    .1
                    .push_str(&text);
            }
            for span in spans {
                let (start, end) = self.register_text(*span, p.k)?;
                // `temp[0]as i16` is two tokens; `valueas` would be one.
                let joins =
                    self.source[end..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
                edits.push(TextEdit {
                    start,
                    end,
                    replacement: if joins {
                        format!("{} ", p.name)
                    } else {
                        p.name.clone()
                    },
                });
            }
        }
        for (start, text) in inserts.into_values() {
            edits.push(TextEdit {
                start,
                end: start,
                replacement: text,
            });
        }
        if let Some(at) = temps_at {
            let start = self.offset(at)?;
            let word = self.source.get(start..)?;
            if !word.starts_with("temps")
                || word[5..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            {
                return None;
            }
            let names: Vec<&str> = plans.iter().map(|p| p.name.as_str()).collect();
            edits.push(TextEdit {
                start,
                end: start + 5,
                replacement: format!("temps({})", names.join(", ")),
            });
        }
        let first = plans.iter().map(|p| p.i).min()?;
        Some((stmt_span(&list[first]), edits, lets.join(" ")))
    }

    /// `start`, a statement's first token, moved up over each whole `//` comment line right
    /// above it written at its indent (a lint directive covers the next statement alone).
    fn above_comments(&self, mut start: usize) -> usize {
        let Some(indent) = self.indent_before(start) else {
            return start;
        };
        let indent = indent.len();
        loop {
            let line_start = start - indent;
            let Some(prev_end) = line_start.checked_sub(1) else {
                return start;
            };
            let prev_start = self.source[..prev_end].rfind('\n').map_or(0, |n| n + 1);
            let line = &self.source[prev_start..prev_end];
            let body = line.trim_start_matches(' ');
            if line.len() - body.len() != indent || !body.starts_with("//") {
                return start;
            }
            start = prev_start + indent;
        }
    }

    /// The spaces from its line's start to `start`, which must be all there is before it.
    fn indent_before(&self, start: usize) -> Option<&str> {
        let line_start = self.source[..start].rfind('\n').map_or(0, |n| n + 1);
        let indent = self.source.get(line_start..start)?;
        indent.chars().all(|c| c == ' ').then_some(indent)
    }

    /// The text of the `temp[k]` at `at` (its `temp`, or its `[`: an index's span), spelled
    /// exactly so.
    fn register_text(&self, at: Span, k: u8) -> Option<(usize, usize)> {
        let t = &self.tokens;
        let mut z = self.token_at(at)?;
        if t.get(z)?.kind == K::LBracket {
            z = z.checked_sub(1)?;
        }
        if !matches!(&t.get(z)?.kind, K::Ident(w) if w == "temp")
            || t.get(z + 1)?.kind != K::LBracket
            || !matches!(t.get(z + 2)?.kind, K::Int(n) if n == i64::from(k))
            || t.get(z + 3)?.kind != K::RBracket
        {
            return None;
        }
        let start = self.offset(t[z].span)?;
        let end = self.offset(t[z + 3].span)? + 1;
        (self.source.get(start..end)? == format!("temp[{k}]")).then_some((start, end))
    }
}

/// Whether `e` reads `temp[k]`.
fn reads(e: &V2Expr, k: u8) -> bool {
    let mut probe = e.clone();
    let mut r = Rename {
        k,
        name: "_",
        ..Rename::default()
    };
    r.expr(&mut probe);
    !r.spans.is_empty()
}

/// Whether `s` writes `temp[k]`, and whether it reads it.
fn probe(s: &V2Stmt, k: u8) -> (bool, bool) {
    let mut copy = s.clone();
    let mut r = Rename {
        k,
        name: "_",
        ..Rename::default()
    };
    r.stmt(&mut copy);
    (r.writes, r.reads)
}

/// Whether `s` is an `if` whose test itself stores `temp[k]` (through `&mut temp[k]`), an `if`
/// without `else` holding just such an `if` (the lift joins the two tests:
/// `if ready && try_daily(&mut value) && value > 80`, so the binding goes before both), or an
/// `unsafe { }` block holding just one of these.
fn test_stores(s: &V2Stmt, k: u8) -> bool {
    match s {
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            let mut r = Rename {
                k,
                name: "_",
                ..Rename::default()
            };
            r.expr(&mut cond.clone());
            r.writes
                || (else_body.is_empty() && then_body.len() == 1 && test_stores(&then_body[0], k))
        }
        V2Stmt::Block {
            body,
            is_unsafe: true,
            ..
        } if body.len() == 1 => test_stores(&body[0], k),
        _ => false,
    }
}

/// What a member already spells, for a binding's name.
struct Names<'a> {
    /// Every name the member's tokens spell (header and block), with where (by token).
    spelled: BTreeMap<&'a str, Vec<usize>>,
    /// The member's tokens.
    extent: (usize, usize),
    /// Its braces, found when a taken name is first asked about.
    braces: OnceCell<Braces>,
}

/// The braces of a run of tokens, by index into it.
struct Braces {
    /// For each token, the innermost `{` still open before it (a `{` itself: the one around
    /// it).
    open: Vec<Option<usize>>,
    /// For each `{`, its `}` (or the run's end, unclosed).
    close: Vec<usize>,
}

impl Braces {
    fn of(tokens: &[Token]) -> Self {
        let mut open = Vec::with_capacity(tokens.len());
        let mut close = vec![tokens.len(); tokens.len()];
        let mut stack: Vec<usize> = Vec::new();
        for (t, token) in tokens.iter().enumerate() {
            if token.kind == K::RBrace
                && let Some(o) = stack.pop()
            {
                close[o] = t;
            }
            open.push(stack.last().copied());
            if token.kind == K::LBrace {
                stack.push(t);
            }
        }
        Self { open, close }
    }
}

/// `base` for `temp[0]`, `base_k` for the others, so two registers never share a name.
fn register_name(base: &str, k: u8) -> String {
    if k == 0 {
        base.to_owned()
    } else {
        format!("{base}_{k}")
    }
}

/// One register named over a range: bound at `list[i]` (its store, `init`, or a declaration
/// before it) as `name`.
#[derive(Clone)]
struct Plan {
    k: u8,
    i: usize,
    name: String,
    init: bool,
}

/// The ends a binding of `temp[k]` at `list[i]` tries, longest first: the statements reading
/// the register up to its next store that does not read it (a range ending at a store would
/// leave its name never read).
fn ends(list: &[V2Stmt], i: usize, k: u8) -> Vec<usize> {
    let next = list[i + 1..]
        .iter()
        .position(|s| temp_store(s).is_some_and(|(t, v)| t == k && !reads(v, k)))
        .map_or(list.len(), |p| i + 1 + p);
    (i + 1..next)
        .rev()
        .filter(|&j| probe(&list[j], k).1)
        .take(MAX_TRIES)
        .collect()
}

/// The lifter's pass-through `temps`, the last argument of the call of `s` (under its guard
/// alone: a user's file passes no `temps`, and is offered no `temps(..)`).
fn pass_through(s: &V2Stmt) -> Option<&V2Expr> {
    if !sims_antics::v2::temp_args::pass_through_allowed() {
        return None;
    }
    let (V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }) =
        sims_antics::v2::temp_args::staged_call(s)?
    else {
        return None;
    };
    let last = &args.last()?.value;
    matches!(last, V2Expr::Ident(_, n) if n == "temps").then_some(last)
}

/// [`pass_through`], mutably.
fn pass_through_mut(s: &mut V2Stmt) -> Option<&mut V2Expr> {
    let last = &mut sims_antics::v2::temp_args::staged_args_mut(s)?
        .last_mut()?
        .value;
    matches!(last, V2Expr::Ident(_, n) if n == "temps").then_some(last)
}

/// Where `body` names a `#[temp(k)]` binding within the range the compiler gives it (by line
/// and column), with `k`: each such name is `temp[k]` itself. A binding the compiler refuses
/// names none.
pub(super) fn temp_places(body: &[V2Stmt]) -> BTreeMap<(usize, usize), u8> {
    let mut out = BTreeMap::new();
    let mut lists: Vec<&[V2Stmt]> = vec![body];
    walk_stmts(body, &mut |s| lists.extend(stmt_blocks(s)));
    for list in lists {
        for (i, s) in list.iter().enumerate() {
            let (V2Stmt::Let {
                name,
                temp: Some(k),
                ..
            }
            | V2Stmt::LetUninit {
                name,
                temp: Some(k),
                ..
            }) = s
            else {
                continue;
            };
            let Ok(end) = check_binding(list, i) else {
                continue;
            };
            walk_stmts(&list[i + 1..end], &mut |s| {
                for e in stmt_exprs(s) {
                    walk_expr(e, &mut |x| {
                        if let V2Expr::Ident(at, n) = x
                            && n == name
                        {
                            out.insert((at.line, at.column), *k);
                        }
                    });
                }
            });
        }
    }
    out
}
