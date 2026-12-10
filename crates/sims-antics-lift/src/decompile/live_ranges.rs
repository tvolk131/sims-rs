//! A binding read once, right where the next statement first evaluates anything, written as
//! that value in place (v3.3 Wave 7H-3, behavioral mode).
//!
//! `let x = v;` (with or without a `#[temp(k)]` / `#[slot(k)]` pin, `mut` or not) where `v`
//! is a draw `random(n)` or a place read (`obj.attr[2]`, `self.attr_1`, `y`), and the
//! statement after it first evaluates `x` (an `if`'s test, a `match`'s scrutinee, a
//! `let` / assignment's value or a `return`'s value, leftmost operand first):
//!
//! - **Read once.** Where nothing else in that statement or after it in the block names `x`,
//!   the `let` goes and `v` takes the read's place: `let roll = random(4); if roll == 0 {..}`
//!   becomes `if random(4) == 0 {..}`.
//! - **Overwritten.** Where the statement is an `if` / `match` assigning `x` on every arm,
//!   the binding's live range is split: `v` takes the read's place, the `let` becomes the
//!   declaration `let mut x: T;` (keeping its pin), and the `if` / `match` folds into it as
//!   v3.3 Wave 6I folds it ([`proposed_folds`]): `#[temp(1)] let mut r = random(100); if r >
//!   75 && a { r = -1; } else { r = 0; }` becomes `#[temp(1)] let r = if random(100) > 75 &&
//!   a { -1 } else { 0 };`. A split is proposed only where that fold follows.
//! - **Reassigned.** Where the statement is `x = <expr>;`, the assignment becomes the `let`:
//!   `let mut r = random(100); r = if r > 75 { -1 } else { 0 };` becomes `let mut r = if
//!   random(100) > 75 { -1 } else { 0 };` (the lift's last pass drops a needless `mut`).
//!
//! Every rewrite changes the tree's code (the value no longer passes through the binding, a
//! draw goes through a scratch local of its own), so each one is kept only where its tree's
//! behavioral proof holds and the tree takes no more nodes.

use super::arith_lets::{block_close, names_between};
use super::let_branch_init::{Source, proposed_folds};
use super::*;
use sims_antics::v2::ast::{V2AssignOp, V2BinOp, V2Expr, V2Stmt, V2UnaryOp};
use sims_antics::v2::lexer::TokenKind as K;

/// The longest value a binding may move into its read.
const MAX_VALUE: usize = 60;

/// The most rounds of rewrites: each round proposes the rewrites no earlier round tried, so a
/// chain of reads (`let a = x; let b = a; if b == 2 ..`) moves one link a round.
const LIVE_RANGE_ROUNDS: usize = 3;

/// The cursor's register: its bindings are the cursor idioms' (`let o = stack_obj;`).
const CURSOR: &str = "stack_obj";

/// A read with no effect of its own: a name (never the cursor), or a field or constant- /
/// name-indexed element of one.
fn is_place_read(e: &V2Expr) -> bool {
    match e {
        V2Expr::Ident(_, n) => n != CURSOR,
        V2Expr::Field { base, .. } => is_place_read(base),
        V2Expr::Index { base, index, .. } => {
            is_place_read(base)
                && matches!(
                    index.as_ref(),
                    V2Expr::Int(..) | V2Expr::Path(..) | V2Expr::Ident(..)
                )
        }
        _ => false,
    }
}

/// Whether `e` is the builtin draw `random(n)` of a plain range, or a place read.
fn is_movable(e: &V2Expr) -> bool {
    match e {
        V2Expr::Call {
            callee,
            type_args,
            args,
            ..
        } => {
            matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "random")
                && type_args.is_empty()
                && matches!(args.as_slice(), [a] if matches!(
                    a.value,
                    V2Expr::Int(..) | V2Expr::Path(..) | V2Expr::Ident(..) | V2Expr::Field { .. }
                ))
        }
        _ => is_place_read(e),
    }
}

/// Whether the movable value `e` ([`is_movable`]) is the draw rather than a place read.
fn is_draw(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Call { .. })
}

/// A leaf read for nothing but its value: a literal or a constant path.
fn is_constant(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Path(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        _ => false,
    }
}

/// The first thing evaluating `e` reads: the leftmost operand that is not a constant,
/// descending through operators and a free function's first argument. The right operand of
/// `&&` / `||` is never it: evaluating the test may skip it.
fn first_read(e: &V2Expr) -> &V2Expr {
    match e {
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And | V2BinOp::Or,
            ..
        } => {
            if is_constant(lhs) {
                e
            } else {
                first_read(lhs)
            }
        }
        V2Expr::Binary { lhs, rhs, .. } => {
            if is_constant(lhs) {
                first_read(rhs)
            } else {
                first_read(lhs)
            }
        }
        V2Expr::Unary { inner, .. } => first_read(inner),
        V2Expr::If { cond, .. } => first_read(cond),
        V2Expr::Match { scrutinee, .. } => first_read(scrutinee),
        V2Expr::Call { callee, args, .. }
            if matches!(callee.as_ref(), V2Expr::Ident(..) | V2Expr::Path(..)) =>
        {
            match args.first() {
                Some(a) if !matches!(a.value, V2Expr::MutRef { .. }) => first_read(&a.value),
                _ => e,
            }
        }
        _ => e,
    }
}

/// The expression statement `next` evaluates first (an `if`'s test, a `match`'s scrutinee, a
/// `let`'s initializer, an assignment's or a `return`'s value), and whether `next` is an
/// `if` / `match` (whose arms may write the binding again).
fn evaluated_first(next: &V2Stmt) -> Option<(&V2Expr, bool)> {
    match next {
        V2Stmt::If { cond, .. } => Some((cond, true)),
        V2Stmt::Match { scrutinee, .. } => Some((scrutinee, true)),
        V2Stmt::Let {
            tuple: None, init, ..
        } => Some((init, false)),
        V2Stmt::Assign {
            op: V2AssignOp::Set,
            value,
            pad4: None,
            ..
        } => Some((value, false)),
        V2Stmt::Return { value: Some(v), .. } => Some((v, false)),
        _ => None,
    }
}

/// The span of statement `s`, for the kinds [`evaluated_first`] reads.
fn next_span(s: &V2Stmt) -> Option<sims_antics::Span> {
    match s {
        V2Stmt::If { span, .. }
        | V2Stmt::Match { span, .. }
        | V2Stmt::Let { span, .. }
        | V2Stmt::Assign { span, .. }
        | V2Stmt::Return { span, .. } => Some(*span),
        _ => None,
    }
}

/// The fix moving the value bound by `head` into its read in `next` (see the module docs), or
/// `None`.
fn live_range_at(src: &Source, head: &V2Stmt, next: &V2Stmt) -> Option<Rewrite> {
    let V2Stmt::Let {
        span,
        name,
        tuple: None,
        init,
        ..
    } = head
    else {
        return None;
    };
    if name == CURSOR || !is_movable(init) {
        return None;
    }
    let (expr, branches) = evaluated_first(next)?;
    let V2Expr::Ident(use_span, used) = first_read(expr) else {
        return None;
    };
    if used != name {
        return None;
    }
    // The head: any pin, then `let [mut] x[: T] = v;`.
    let first = src.at(*span)?;
    let kw = (first..(first + 12).min(src.tokens.len())).find(|&k| src.is_ident(k, "let"))?;
    let name_at = if src.is_ident(kw + 1, "mut") {
        kw + 2
    } else {
        kw + 1
    };
    if !src.is_ident(name_at, name) {
        return None;
    }
    let eq = (name_at + 1..(name_at + 16).min(src.tokens.len()))
        .find(|&k| matches!(src.kind(k), Some(K::Assign | K::Semicolon)))?;
    if src.kind(eq) != Some(&K::Assign) {
        return None;
    }
    let ty = if src.kind(name_at + 1) == Some(&K::Colon) {
        Some(src.piece(name_at + 2, eq)?)
    } else {
        None
    };
    let semi = src.stmt_end(eq + 1)?;
    if src.kind(semi) != Some(&K::Semicolon) {
        return None;
    }
    let value = src.piece(eq + 1, semi)?;
    if value.len() > MAX_VALUE || value.contains(CURSOR) {
        return None;
    }
    let head_start = src.tokens[first].1.start;
    if slice_has_comment(&src.text[head_start..src.tokens[semi].1.end]) {
        return None;
    }
    // The next statement, right after the head.
    let at = src.at(next_span(next)?)?;
    if at != semi + 1 || src.gap_has_comment(semi, at) {
        return None;
    }
    let last = if branches {
        src.branch_end(next)?
    } else {
        let end = src.stmt_end(at)?;
        match src.kind(end)? {
            K::Semicolon => end,
            _ => return None,
        }
    };
    let use_at = src.at(*use_span)?;
    // `x = ..;` names `x` before the read: its target, which the reassigned case drops.
    let reassign = matches!(next, V2Stmt::Assign { target: V2Expr::Ident(_, t), .. } if t == name);
    if !(at..=last).contains(&use_at)
        || names_between(src, at + usize::from(reassign), use_at, name)
    {
        return None;
    }
    let tok = |k: usize| src.tokens[k].1.clone();
    // `x = <value reading x first>;`: the assignment is the binding's `let`.
    if reassign {
        if !src.is_ident(at, name)
            || src.kind(at + 1) != Some(&K::Assign)
            || names_between(src, use_at + 1, last + 1, name)
        {
            return None;
        }
        let text = format!(
            "{} {}{value}{}",
            &src.text[head_start..tok(eq).end],
            &src.text[tok(at + 2).start..tok(use_at).start],
            &src.text[tok(use_at).end..tok(last).end],
        );
        return Some(Rewrite {
            range: head_start..tok(last).end,
            text,
        });
    }
    let close = block_close(src, last + 1)?;
    let read_once = !names_between(src, use_at + 1, last + 1, name)
        && !names_between(src, last + 1, close, name);
    if read_once {
        // The `let` goes; its value takes the read's place.
        let text = format!(
            "{}{value}{}",
            &src.text[tok(at).start..tok(use_at).start],
            &src.text[tok(use_at).end..tok(last).end],
        );
        return Some(Rewrite {
            range: head_start..tok(last).end,
            text,
        });
    }
    if !branches {
        return None;
    }
    // Split: `let mut x: T;` keeping the pin, the value in the read, then the 6I fold.
    let ty = match ty {
        Some(t) => t,
        None if is_draw(init) => "i16".to_owned(),
        None => return None,
    };
    let decl = format!("let mut {name}: {ty};");
    let split = format!(
        "{}{decl}{}{value}{}",
        &src.text[..tok(kw).start],
        &src.text[tok(semi).end..tok(use_at).start],
        &src.text[tok(use_at).end..],
    );
    let shift = decl.len() as isize - (tok(semi).end - tok(kw).start) as isize
        + value.len() as isize
        - (tok(use_at).end - tok(use_at).start) as isize;
    let end_in_split = tok(last).end.checked_add_signed(shift)?;
    let fold = proposed_folds(&split)
        .into_iter()
        .find(|f| f.name == *name && f.rewrite.range == (tok(kw).start..end_in_split))?;
    Some(Rewrite {
        range: tok(kw).start..tok(last).end,
        text: fold.rewrite.text,
    })
}

/// Each [`live_range_at`] rewrite in `text`, as a fix (none overlapping another).
#[cfg(test)]
pub(super) fn live_range_fixes(text: &str) -> Vec<sims_antics_lint::LintFix> {
    live_range_fixes_untried(text, &BTreeSet::new())
}

/// Each [`live_range_at`] rewrite in `text` (none overlapping another), but for the rewrites
/// in `tried` (the text each replaces, and its replacement), so one an earlier rewrite
/// overlapped gets its turn.
fn live_range_fixes_untried(
    text: &str,
    tried: &BTreeSet<(String, String)>,
) -> Vec<sims_antics_lint::LintFix> {
    let Ok(ast) = sims_antics::v2::parser::parse_v2_file(text) else {
        return Vec::new();
    };
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let mut rewrites: Vec<Rewrite> = Vec::new();
    for_each_ast_stmt_list(&ast, |stmts| {
        for pair in stmts.windows(2) {
            if let Some(r) = live_range_at(&src, &pair[0], &pair[1]) {
                rewrites.push(r);
            }
        }
    });
    rewrites.retain(|r| {
        !text
            .get(r.range.clone())
            .is_some_and(|was| tried.contains(&(was.to_owned(), r.text.clone())))
    });
    rewrites.sort_by_key(|r| r.range.start);
    let mut end = 0;
    rewrites
        .into_iter()
        .filter(|r| {
            let free = r.range.start >= end;
            if free {
                end = r.range.end;
            }
            free
        })
        .map(|r| sims_antics_lint::LintFix {
            edits: vec![sims_antics_lint::TextEdit {
                start: r.range.start,
                end: r.range.end,
                replacement: r.text,
            }],
            imports: Vec::new(),
            applicability: sims_antics_lint::Applicability::MachineApplicable,
        })
        .collect()
}

impl Model {
    /// Behavioral: each binding read once where the next statement first evaluates anything
    /// moved into that read, or its live range split and folded ([`live_range_at`]), kept
    /// where its tree's proof holds and the tree takes no more nodes, in up to
    /// [`LIVE_RANGE_ROUNDS`] rounds. Before [`Self::let_branch_inits`].
    pub(super) fn live_ranges(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || sims_antics::v2::trial_exhausted() || !text.contains("let ") {
            return (text, recompiled, checks);
        }
        let mut tried: BTreeSet<(String, String)> = BTreeSet::new();
        let (mut text, mut recompiled, mut checks) = (text, recompiled, checks);
        for _ in 0..LIVE_RANGE_ROUNDS {
            let fixes = live_range_fixes_untried(&text, &tried);
            if fixes.is_empty() || sims_antics::v2::trial_exhausted() {
                break;
            }
            for f in &fixes {
                for e in &f.edits {
                    if let Some(was) = text.get(e.start..e.end) {
                        tried.insert((was.to_owned(), e.replacement.clone()));
                    }
                }
            }
            let nodes: BTreeMap<u16, usize> = recompiled
                .trees
                .iter()
                .map(|(&id, b)| (id, b.instructions.len()))
                .collect();
            let no_larger = move |id: u16, rebuilt: &RecompiledFile| {
                matches!(
                    (nodes.get(&id), rebuilt.trees.get(&id)),
                    (Some(&n), Some(after)) if after.instructions.len() <= n
                )
            };
            (text, recompiled, checks) = self.behavioral_fixes_accepting(
                text,
                (recompiled, checks),
                cache,
                fixes,
                // A draw's scratch local may not fit a `locals = N` pin: a tree tried drops it.
                ((true, false), &[]),
                &no_larger,
            );
        }
        (text, recompiled, checks)
    }
}
