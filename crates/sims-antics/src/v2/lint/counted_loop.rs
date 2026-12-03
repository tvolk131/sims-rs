//! `manual_counted_loop`: `i = K; loop { ..; if !inc_lt(&mut i, N) { break; } }` instead of
//! `for i in K..N do { .. }` (and the `dec_gt` form, a `.rev()` range). The start may be the
//! counter's own `let [mut] i[: T] = K;`, which keeps its declaration (`let [mut] i: T;`, an
//! untyped one written `: i16`).

use super::*;
use crate::v2::ast::int_literal_value;
use crate::v2::lexer::{Token, TokenKind as K};

/// What the two statements `counter = first; loop { ..; if !step(&mut counter, bound) {
/// break; } }` hold, as the counted loop that means the same.
struct ManualCountedLoop<'a> {
    /// The `counter = first;` (or `let mut counter: i16 = first;`) statement's span (its
    /// first token).
    assign: Span,
    /// Whether that statement is the counter's `let`.
    decl: bool,
    /// The step `if`'s span (its `if`).
    step: Span,
    /// The loop's own label, if any.
    label: Option<&'a str>,
    /// The step: `inc_lt` or `dec_gt`.
    step_fn: &'a str,
    /// The range the counted loop runs: `K..N`, or `(B+1..=K).rev()`.
    range: String,
}

/// Whether `e` is a counter a counted `do` loop names: a plain name or `temp[N]`.
fn counter_word(e: &V2Expr) -> Option<String> {
    match e {
        V2Expr::Ident(_, name) => Some(name.clone()),
        V2Expr::Index { base, index, .. } => match (base.as_ref(), index.as_ref()) {
            (V2Expr::Ident(_, b), V2Expr::Int(_, n)) if b == "temp" => Some(format!("temp[{n}]")),
            _ => None,
        },
        _ => None,
    }
}

/// `list[i]` and `list[i + 1]` as a hand-written counted loop: `counter = K;` (or the
/// counter's `let` with the initializer `K`, no `#[slot]`) with a literal `K`, then a `loop` (with or without a label) whose last statement is `if !inc_lt(&mut
/// counter, N) { break; }` (or `dec_gt`) with a literal `N`, no `else`, and a `break` of this
/// loop. The range must run at least once (`K < N`, or `K > B` for `dec_gt`) and fit `i16`.
fn manual_counted_loop(list: &[V2Stmt], i: usize) -> Option<ManualCountedLoop<'_>> {
    let [
        start,
        V2Stmt::While {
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
    let (assign, decl, counter, first) = match start {
        V2Stmt::Assign {
            span,
            target,
            op: V2AssignOp::Set,
            value,
            pad4: None,
        } => (
            *span,
            false,
            counter_word(target)?,
            int_literal_value(value)?,
        ),
        V2Stmt::Let {
            span,
            name,
            ty: _,
            init,
            slot: None,
        } => (*span, true, name.clone(), int_literal_value(init)?),
        _ => return None,
    };
    let (
        V2Stmt::If {
            span: step,
            cond,
            then_body,
            else_body,
        },
        _,
    ) = body.split_last()?
    else {
        return None;
    };
    if !else_body.is_empty() {
        return None;
    }
    let [V2Stmt::Break { label: brk, .. }] = then_body.as_slice() else {
        return None;
    };
    if brk.is_some() && brk != label {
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
    let V2Expr::Ident(_, step_fn) = callee.as_ref() else {
        return None;
    };
    let [place, bound] = args.as_slice() else {
        return None;
    };
    let V2Expr::MutRef { inner: place, .. } = &place.value else {
        return None;
    };
    if !type_args.is_empty() || counter_word(place)? != counter {
        return None;
    }
    let bound = int_literal_value(&bound.value)?;
    let i16_range = i64::from(i16::MIN)..=i64::from(i16::MAX);
    if !i16_range.contains(&first) || !i16_range.contains(&bound) {
        return None;
    }
    let range = match step_fn.as_str() {
        "inc_lt" if first < bound => format!("{first}..{bound}"),
        "dec_gt" if first > bound => format!("({}..={first}).rev()", bound + 1),
        _ => return None,
    };
    Some(ManualCountedLoop {
        assign,
        decl,
        step: *step,
        label: label.as_deref(),
        step_fn,
        range,
    })
}

/// The edits writing the hand-written loop `m` (its counter assignment at token `at`, its step
/// `if` at token `step_at`) as `for counter in range do { .. }`: the text from the counter
/// through the loop's `{` becomes the header (a label stays in front of it), and the step `if`
/// goes, with the space before it. `None` unless the tokens are exactly that shape, and when
/// the text holds a comment.
fn find_counted_loop_edits(
    source: &str,
    tokens: &[Token],
    offset_of: &dyn Fn(Span) -> Option<usize>,
    at: usize,
    step_at: usize,
    m: &ManualCountedLoop<'_>,
) -> Option<(Vec<TextEdit>, String)> {
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    // `counter = first;`, or `let mut counter: T = first;`.
    let eq = (at..step_at).find(|&k| kind(k) == Some(&K::Assign))?;
    let semi = (eq..step_at).find(|&k| kind(k) == Some(&K::Semicolon))?;
    // The counter's name in a `let [mut] name[: T]`, and whether it has a type.
    let name_at = at + usize::from(matches!(kind(at + 1), Some(K::Ident(w)) if w == "mut")) + 1;
    let typed = kind(name_at + 1) == Some(&K::Colon);
    if m.decl
        && !(matches!(kind(at), Some(K::Ident(w)) if w == "let")
            && matches!(kind(name_at), Some(K::Ident(w)) if w != "mut")
            && (typed || name_at + 1 == eq))
    {
        return None;
    }
    // `['label:] loop {`
    let mut loop_at = semi + 1;
    let label_at = match kind(loop_at) {
        Some(K::Label(_)) => {
            if kind(loop_at + 1) != Some(&K::Colon) {
                return None;
            }
            loop_at += 2;
            Some(semi + 1)
        }
        _ => None,
    };
    if label_at.is_some() != m.label.is_some()
        || !matches!(kind(loop_at), Some(K::Ident(w)) if w == "loop")
        || kind(loop_at + 1) != Some(&K::LBrace)
    {
        return None;
    }
    let open = loop_at + 1;
    // The step `if` ends the loop: `if ..(..) { break ['label]; } }`.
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
    let brk_semi = close.checked_sub(2)?;
    if step_at <= open
        || kind(close - 1) != Some(&K::RBrace)
        || kind(brk_semi) != Some(&K::Semicolon)
    {
        return None;
    }
    let brk = if matches!(kind(brk_semi - 1), Some(K::Label(_))) {
        brk_semi - 2
    } else {
        brk_semi - 1
    };
    if !matches!(kind(brk), Some(K::Ident(w)) if w == "break") || kind(brk - 1) != Some(&K::LBrace)
    {
        return None;
    }
    let start = offset_of(tokens[at].span)?;
    let eq_at = offset_of(tokens[eq].span)?;
    let counter = if m.decl {
        source
            .get(offset_of(tokens[name_at].span)?..offset_of(tokens[name_at + 1].span)?)?
            .trim()
    } else {
        source.get(start..eq_at)?.trim()
    };
    let loop_start = offset_of(tokens[loop_at].span)?;
    let head_end = offset_of(tokens[open].span)? + 1;
    let step_start = offset_of(tokens[step_at].span)?;
    let step_end = offset_of(tokens[close - 1].span)? + 1;
    let end = offset_of(tokens[close].span)? + 1;
    if source.get(start..end).is_none_or(has_comment) {
        return None;
    }
    let label = match label_at {
        Some(l) => source.get(offset_of(tokens[l].span)?..loop_start)?,
        None => "",
    };
    // The step and the space before it (back to the end of the statement before it, or the
    // loop's `{`).
    let before = source.get(..step_start)?;
    let cut = before.trim_end().len().max(head_end);
    let header = format!("{label}for {counter} in {} do {{", m.range);
    // A `let` keeps its declaration, without the initializer, on its own line.
    let (head_start, head) = if m.decl {
        let semi_at = offset_of(tokens[semi].span)?;
        let typed_decl = source.get(start..eq_at)?.trim_end();
        let decl = if typed {
            format!("{typed_decl};")
        } else {
            format!("{typed_decl}: i16;")
        };
        let gap = source.get(semi_at + 1..offset_of(tokens[semi + 1].span)?)?;
        (start, format!("{decl}{gap}{header}"))
    } else {
        (start, header.clone())
    };
    Some((
        vec![
            TextEdit {
                start: head_start,
                end: head_end,
                replacement: head,
            },
            TextEdit {
                start: cut,
                end: step_end,
                replacement: String::new(),
            },
        ],
        header,
    ))
}

impl FileLinter<'_> {
    /// `manual_counted_loop`: `counter = K;` then a `loop` whose last statement steps the
    /// counter with `inc_lt` / `dec_gt` against a literal and breaks out when it is done.
    /// Reported only where `for counter in range do { .. }` builds the same bytes (the rewrite
    /// is the fix): the compiler refuses a body that writes the counter or `continue`s the
    /// loop, and a counter that is not an `i16` local, parameter or `temp[N]`.
    pub(super) fn manual_counted_loop(&mut self, list: &[V2Stmt], i: usize) {
        let Some(m) = manual_counted_loop(list, i) else {
            return;
        };
        // A fn or binding of the step's name takes the call the `do` loop makes to the builtin.
        if self.user_fn(m.step_fn) || self.bound.contains(m.step_fn) {
            return;
        }
        let (Some(at), Some(step_at)) = (self.token_at(m.assign), self.token_at(m.step)) else {
            return;
        };
        let Some((edits, header)) = find_counted_loop_edits(
            self.source,
            self.tokens,
            &|s| self.offset(s),
            at,
            step_at,
            &m,
        ) else {
            return;
        };
        self.propose(
            MANUAL_COUNTED_LOOP,
            m.assign,
            "this `loop` counts from a literal to a literal, stepping last: it is a counted `do` loop"
                .to_owned(),
            format!("write `{header} .. }}`; it builds the same nodes"),
            header,
            edits,
            None,
        );
    }
}
