//! Arithmetic written as one expression, as Rust writes it (v3.3 Wave 7F).
//!
//! - **Folds.** `let mut x = a; x -= b; x *= c;` becomes `let x = (a - b) * c;`, and
//!   `x = a; x += b;` becomes `x = a + b;`. The compiler lowers a left-nested chain of
//!   arithmetic straight into its destination with no scratch local (`lower_arith_into_dest`),
//!   so a fold usually builds the same bytes. Each one is kept only where the object builds
//!   `recompiled`'s bytes (both modes). A draw takes one offset: `let mut x = random(n); x +=
//!   c;` becomes `let x = random(n) + c;` (v3.3 Wave 9C-2), which v3.3 Wave 9C-1 lowers as the
//!   draw into `x` and then `x += c`.
//! - **Inlined bindings (behavioral).** `let x = 4 - a; Some(x)` becomes `Some(4 - a)`, and
//!   `let x = 60 - a; dest = x;` becomes `dest = 60 - a;`. Each one is kept where its tree's
//!   proof holds and its tree takes no more nodes or locals. The compiler computes the value
//!   straight into its destination (the copy goes), or, for a cell it never writes in two
//!   steps (a person or motive word), in a local of its own that takes the binding's place.
//! - **Walk commutes (behavioral).** In `stack_obj = 0; let mut n = 0; while SetToNext::X()
//!   .step() { .. }`, pure initializations are moved above `stack_obj = 0;`. The step loop then
//!   reads as the walk `for obj in SetToNext::X() { .. }`. A commute is proposed only where
//!   the `cursor_walk` rule writes that walk, and kept where its tree's proof holds.

use super::let_branch_init::{Source, lets_needing_mut};
use super::*;
use sims_antics::v2::ast::{V2AssignOp, V2BinOp, V2Expr, V2Stmt, V2UnaryOp};
use sims_antics::v2::lexer::TokenKind as K;

/// Builds one round of [`Model::arith_lets`] may spend on byte trials.
const ARITH_BUILDS: usize = 24;

/// The widest line a fold or an inlined binding may write.
const MAX_LINE: usize = 100;

/// The most parentheses a folded expression may need: a longer mix of operators reads
/// worse than its statements.
const MAX_PARENS: usize = 2;

/// The longest expression an inlined binding may move into its use.
const MAX_INLINE: usize = 60;

/// The cursor's register.
const CURSOR: &str = "stack_obj";

/// The binary operator of compound assignment `op`.
fn bin_of(op: V2AssignOp) -> Option<V2BinOp> {
    Some(match op {
        V2AssignOp::Add => V2BinOp::Add,
        V2AssignOp::Sub => V2BinOp::Sub,
        V2AssignOp::Mul => V2BinOp::Mul,
        V2AssignOp::Div => V2BinOp::Div,
        V2AssignOp::Mod => V2BinOp::Mod,
        V2AssignOp::BitAnd => V2BinOp::BitAnd,
        V2AssignOp::BitOr => V2BinOp::BitOr,
        V2AssignOp::BitXor => V2BinOp::BitXor,
        _ => return None,
    })
}

fn op_text(op: V2BinOp) -> &'static str {
    match op {
        V2BinOp::Add => "+",
        V2BinOp::Sub => "-",
        V2BinOp::Mul => "*",
        V2BinOp::Div => "/",
        V2BinOp::Mod => "%",
        V2BinOp::BitAnd => "&",
        V2BinOp::BitOr => "|",
        V2BinOp::BitXor => "^",
        _ => "",
    }
}

/// The binding power of arithmetic and bitwise operator `op` (Rust's and the parser's),
/// `0` for any other operator.
fn prec(op: V2BinOp) -> u8 {
    match op {
        V2BinOp::Mul | V2BinOp::Div | V2BinOp::Mod => 8,
        V2BinOp::Add | V2BinOp::Sub => 7,
        V2BinOp::BitAnd => 6,
        V2BinOp::BitXor => 5,
        V2BinOp::BitOr => 4,
        _ => 0,
    }
}

/// Whether `then` applied to an expression whose outermost operator is `top` needs
/// parentheses around it: where it binds tighter, and where either is bitwise and they
/// differ (`(a + b) & c`, which Rust reads the same unparenthesized, but a reader may not).
fn needs_parens(top: V2BinOp, then: V2BinOp) -> bool {
    let arith = |op: V2BinOp| prec(op) >= 7;
    !(prec(then) == prec(top) || (arith(top) && arith(then) && prec(then) < prec(top)))
}

/// A place read as a plain cell: a name, a field of one, or an element at a constant or
/// named index.
fn is_place(e: &V2Expr) -> bool {
    match e {
        V2Expr::Ident(..) => true,
        V2Expr::Field { base, .. } => is_place(base),
        V2Expr::Index { base, index, .. } => {
            is_place(base) && matches!(index.as_ref(), V2Expr::Int(..) | V2Expr::Ident(..))
        }
        _ => false,
    }
}

/// An operand the compiler reads with no node of its own: a literal (`-1` included), a
/// constant path or a place.
fn is_atom(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Path(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        _ => is_place(e),
    }
}

/// Whether `e` is the draw `random(n)`: a call of `random` with one argument that is not
/// `&mut` (the builtin unless the file names its own, which the byte check settles).
fn is_random_draw(e: &V2Expr) -> bool {
    matches!(
        e,
        V2Expr::Call { callee, type_args, args, .. }
            if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "random")
                && type_args.is_empty()
                && matches!(args.as_slice(), [a] if !matches!(a.value, V2Expr::MutRef { .. }))
    )
}

/// The outermost operator of `e` where it is a left-nested chain of arithmetic and bitwise
/// operators over atoms (`(a + b) * c`), which the compiler lowers into its destination; `Some
/// (None)` for an atom alone.
fn chain_top(e: &V2Expr) -> Option<Option<V2BinOp>> {
    if is_atom(e) {
        return Some(None);
    }
    let V2Expr::Binary { lhs, op, rhs, .. } = e else {
        return None;
    };
    (prec(*op) >= 4 && chain_top(lhs).is_some() && is_atom(rhs)).then_some(Some(*op))
}

/// `base` (whose outermost operator is `top`) with each `(op, rhs)` applied in turn,
/// parenthesized where Rust would read it otherwise ([`needs_parens`]).
fn compose(base: &str, mut top: Option<V2BinOp>, ops: &[(V2BinOp, String)]) -> String {
    let mut out = base.to_owned();
    for (op, rhs) in ops {
        if top.is_some_and(|t| needs_parens(t, *op)) {
            out = format!("({out})");
        }
        out = format!("{out} {} {rhs}", op_text(*op));
        top = Some(*op);
    }
    out
}

/// One fold of a binding's initialization and the compound assignments after it.
#[derive(Clone, Debug)]
pub(super) struct ArithFold {
    /// The `let` (from its keyword) or the assignment through the last compound
    /// assignment's `;`, as the one statement. A `let` that drops its `: i16` drops it here.
    pub(super) rewrite: Rewrite,
    /// The same `let` keeping its `: i16`, where [`Self::rewrite`] drops it.
    pub(super) annotated: Option<Rewrite>,
    /// The same `let` reading an atom of another type as `i16` (`let s = sim.facing as i16 %
    /// 8;` for `let mut s: i16 = sim.facing; s %= 8;`), where it keeps its `: i16`.
    pub(super) cast: Option<Rewrite>,
}

/// The index of the first token in `from..to` at bracket depth 0 that `pick` accepts.
fn find_top(src: &Source, from: usize, to: usize, pick: impl Fn(&K) -> bool) -> Option<usize> {
    let mut depth = 0i32;
    for k in from..to {
        match src.kind(k)? {
            K::LParen | K::LBracket | K::LBrace => depth += 1,
            K::RParen | K::RBracket | K::RBrace => depth -= 1,
            kind if depth == 0 && pick(kind) => return Some(k),
            _ => {}
        }
    }
    None
}

fn is_compound_assign(kind: &K) -> bool {
    matches!(
        kind,
        K::PlusEq
            | K::MinusEq
            | K::StarEq
            | K::SlashEq
            | K::PercentEq
            | K::AmpEq
            | K::PipeEq
            | K::CaretEq
    )
}

/// The indentation of the line holding byte `at`, and the text before `at` on it.
pub(super) fn line_prefix(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    &text[start..at]
}

/// The fold starting at statement `head` of a list whose next statements are `rest`.
/// Returns the fold and how many statements of `rest` it takes.
fn fold_at(src: &Source, head: &V2Stmt, rest: &[V2Stmt]) -> Option<(ArithFold, usize)> {
    // The head: `let mut x[: T] = init;` or `place = init;`.
    let (span, name, init) = match head {
        V2Stmt::Let {
            span,
            name,
            tuple: None,
            init,
            is_mut: true,
            ..
        } => (*span, Some(name.as_str()), init),
        V2Stmt::Assign {
            span,
            target,
            op: V2AssignOp::Set,
            value,
            pad4: None,
        } if is_place(target) && !matches!(target, V2Expr::Ident(_, n) if n == CURSOR) => {
            (*span, None, value)
        }
        _ => return None,
    };
    // A draw `random(n)` takes one offset (`random(n) + c`, v3.3 Wave 9C-1's form, which draws
    // straight into the destination and then adds `c`).
    let draw = is_random_draw(init);
    let top = if draw { None } else { chain_top(init)? };
    let first = src.at(span)?;
    let (start, target, annotation, eq) = if let Some(name) = name {
        let kw = (first..first + 8).find(|&k| src.is_ident(k, "let"))?;
        if !src.is_ident(kw + 1, "mut") || !src.is_ident(kw + 2, name) {
            return None;
        }
        let eq = find_top(src, kw + 3, (kw + 64).min(src.tokens.len()), |k| {
            matches!(k, K::Assign)
        })?;
        let annotation = match src.kind(kw + 3)? {
            K::Colon => Some(src.piece(kw + 4, eq)?),
            K::Assign => None,
            _ => return None,
        };
        (kw, name.to_owned(), annotation, eq)
    } else {
        let end = src.stmt_end(first)?;
        let eq = find_top(src, first, end, |k| matches!(k, K::Assign))?;
        (first, src.piece(first, eq)?, None, eq)
    };
    let mut semi = src.stmt_end(eq + 1)?;
    if src.kind(semi) != Some(&K::Semicolon) {
        return None;
    }
    let base = src.piece(eq + 1, semi)?;
    // The compound assignments right after it.
    let mut ops: Vec<(V2BinOp, String)> = Vec::new();
    for stmt in rest {
        let V2Stmt::Assign {
            span,
            op,
            value,
            pad4: None,
            ..
        } = stmt
        else {
            break;
        };
        let (Some(op), true) = (bin_of(*op), is_atom(value)) else {
            break;
        };
        if draw && (!ops.is_empty() || !matches!(op, V2BinOp::Add | V2BinOp::Sub)) {
            break;
        }
        let at = src.at(*span)?;
        if at != semi + 1 || src.gap_has_comment(semi, at) {
            break;
        }
        let end = src.stmt_end(at)?;
        let Some(opk) = find_top(src, at, end, is_compound_assign) else {
            break;
        };
        if src.kind(end) != Some(&K::Semicolon) || src.piece(at, opk).as_deref() != Some(&target) {
            break;
        }
        let rhs = src.piece(opk + 1, end)?;
        // A later operand naming the binding read its new value; the folded one would read
        // the old (or, for a `let`, an outer binding of the name). A field's or element's
        // later operands are constants: another place may alias it.
        match name.or(match head {
            V2Stmt::Assign {
                target: V2Expr::Ident(_, n),
                ..
            } => Some(n.as_str()),
            _ => None,
        }) {
            Some(root) if Source::mentions(&rhs, root) => break,
            None if !is_constant(value) => break,
            _ => {}
        }
        ops.push((op, rhs));
        semi = end;
    }
    if ops.is_empty() {
        return None;
    }
    let expr = compose(&base, top, &ops);
    if expr.matches('(').count() > MAX_PARENS {
        return None;
    }
    let range = src.tokens[start].1.start..src.tokens[semi].1.end;
    if slice_has_comment(&src.text[range.clone()]) {
        return None;
    }
    let prefix = line_prefix(src.text, range.start);
    let write = |annotation: Option<&str>| -> Option<String> {
        let line = match name {
            Some(name) => match annotation {
                Some(ty) => format!("let {name}: {ty} = {expr};"),
                None => format!("let {name} = {expr};"),
            },
            None => format!("{target} = {expr};"),
        };
        (prefix.len() + line.len() <= MAX_LINE).then_some(line)
    };
    let rewrite = |text: String| Rewrite {
        range: range.clone(),
        text,
    };
    let fold = match annotation.as_deref() {
        Some("i16") => ArithFold {
            rewrite: rewrite(write(None)?),
            annotated: write(Some("i16")).map(rewrite),
            // An enum or flags word read as a number: `as` binds before any operator.
            cast: name
                .filter(|_| top.is_none() && !draw)
                .map(|name| {
                    format!(
                        "let {name} = {};",
                        compose(&format!("{base} as i16"), None, &ops)
                    )
                })
                .filter(|line| prefix.len() + line.len() <= MAX_LINE)
                .map(rewrite),
        },
        ann => ArithFold {
            rewrite: rewrite(write(ann)?),
            annotated: None,
            cast: None,
        },
    };
    Some((fold, ops.len()))
}

/// Each `let mut x[: T] = a;` or `place = a;` followed by compound assignments of it whose
/// operands are atoms ([`is_atom`]), written as one statement (`let x = (a + b) * c;`), where
/// it takes at most [`MAX_PARENS`] parentheses and fits [`MAX_LINE`]. A `let` drops its `mut`
/// (given back where a later write needs it) and its `: i16` (kept as a fallback).
fn arith_folds(text: &str) -> Vec<ArithFold> {
    let Ok(ast) = sims_antics::v2::parser::parse_v2_file(text) else {
        return Vec::new();
    };
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for_each_ast_stmt_list(&ast, |stmts| {
        let mut i = 0;
        while i < stmts.len() {
            match fold_at(&src, &stmts[i], &stmts[i + 1..]) {
                Some((fold, taken)) => {
                    out.push(fold);
                    i += 1 + taken;
                }
                None => i += 1,
            }
        }
    });
    out
}

/// The folds [`arith_folds`] finds in `text`, each `let` with `mut` where the mutability rule
/// asks it (the binding written again later), judged with that fold alone applied.
pub(super) fn proposed_arith_folds(text: &str) -> Vec<ArithFold> {
    arith_folds(text)
        .into_iter()
        .filter_map(|mut f| {
            if !f.rewrite.text.starts_with("let ") {
                return Some(f);
            }
            let one = apply_rewrites(text, std::slice::from_ref(&f.rewrite));
            if lets_needing_mut(&one)?.contains(&f.rewrite.range.start) {
                for r in std::iter::once(&mut f.rewrite)
                    .chain(f.annotated.as_mut())
                    .chain(f.cast.as_mut())
                {
                    r.text = r.text.replacen("let ", "let mut ", 1);
                }
            }
            Some(f)
        })
        .collect()
}

/// Whether any token of `src` in `from..to` names `name` (a word not after `.` or `::` and
/// not before `::`), or is a raw block whose `.air` names it, the frame word it lowers to, or
/// any local by number (`local[N]`, which may be the binding's).
pub(super) fn names_between(src: &Source, from: usize, to: usize, name: &str) -> bool {
    (from..to).any(|k| {
        if let Some(K::RawBlock(code)) = src.kind(k) {
            return code.contains("local[")
                || sims_antics::v2::analysis::ast_walk::raw_names(code, name);
        }
        src.is_ident(k, name)
            && (k == 0 || !matches!(src.kind(k - 1), Some(K::Dot | K::ColonColon)))
            && src.kind(k + 1) != Some(&K::ColonColon)
    })
}

/// The index of the `}` closing the block the token at `from` is in.
pub(super) fn block_close(src: &Source, from: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = from;
    while let Some(kind) = src.kind(k) {
        match kind {
            K::LParen | K::LBracket | K::LBrace => depth += 1,
            K::RParen | K::RBracket => depth -= 1,
            K::RBrace if depth == 0 => return Some(k),
            K::RBrace => depth -= 1,
            K::Eof => return None,
            _ => {}
        }
        k += 1;
    }
    None
}

/// The rewrite moving the value of `let` statement `head` into the statement `next` using it,
/// where `head` binds `x` to an arithmetic chain and `next` is `Some(x)`, `x` (a tail),
/// `return Some(x);`, `return x;` or `place = x;`, and nothing after `next` in the block names
/// `x`.
fn inline_at(src: &Source, head: &V2Stmt, next: &V2Stmt) -> Option<Rewrite> {
    let V2Stmt::Let {
        span,
        name,
        tuple: None,
        init,
        slot: None,
        temp: None,
        ..
    } = head
    else {
        return None;
    };
    if !matches!(chain_top(init), Some(Some(_))) {
        return None;
    }
    let is_name = |e: &V2Expr| matches!(e, V2Expr::Ident(_, n) if n == name);
    let is_some_name = |e: &V2Expr| {
        matches!(e, V2Expr::Call { callee, args, .. }
            if matches!(callee.as_ref(), V2Expr::Ident(_, s) if s == "Some")
                && matches!(args.as_slice(), [a] if is_name(&a.value)))
    };
    let next_span = match next {
        V2Stmt::Return {
            span,
            value: Some(v),
            bare_error: false,
        } if is_name(v) || is_some_name(v) => *span,
        V2Stmt::Expr { span, expr } if is_name(expr) || is_some_name(expr) => *span,
        V2Stmt::Assign {
            span,
            target,
            op: V2AssignOp::Set,
            value,
            pad4: None,
        } if is_name(value) && is_place(target) => *span,
        _ => return None,
    };
    let kw = src.at(*span)?;
    if !src.is_ident(kw, "let") {
        return None;
    }
    let name_at = if src.is_ident(kw + 1, "mut") {
        kw + 2
    } else {
        kw + 1
    };
    if !src.is_ident(name_at, name) {
        return None;
    }
    let eq = find_top(src, name_at, (name_at + 64).min(src.tokens.len()), |k| {
        matches!(k, K::Assign)
    })?;
    let semi = src.stmt_end(eq + 1)?;
    if src.kind(semi) != Some(&K::Semicolon) {
        return None;
    }
    let value = src.piece(eq + 1, semi)?;
    if value.len() > MAX_INLINE {
        return None;
    }
    let at = src.at(next_span)?;
    if at != semi + 1 || src.gap_has_comment(semi, at) {
        return None;
    }
    let end = src.stmt_end(at)?;
    // The statement's last token (its `;`, or a tail's last token before the block's `}`).
    let last = match src.kind(end)? {
        K::Semicolon => end,
        K::RBrace => end - 1,
        _ => return None,
    };
    // The use: the last token naming the binding.
    let use_at = (at..=last).rev().find(|&k| src.is_ident(k, name))?;
    if names_between(src, at, use_at, name) {
        return None;
    }
    let close = block_close(src, last + 1)?;
    if names_between(src, last + 1, close, name) {
        return None;
    }
    let range = src.tokens[kw].1.start..src.tokens[last].1.end;
    if slice_has_comment(&src.text[range.clone()]) {
        return None;
    }
    let text = format!(
        "{}{value}{}",
        &src.text[src.tokens[at].1.start..src.tokens[use_at].1.start],
        &src.text[src.tokens[use_at].1.end..src.tokens[last].1.end],
    );
    let prefix = line_prefix(src.text, range.start);
    (!text.contains('\n') && prefix.len() + text.len() <= MAX_LINE)
        .then_some(Rewrite { range, text })
}

/// Each binding [`inline_at`] moves into its one use, as a fix.
pub(super) fn inline_fixes(text: &str) -> Vec<sims_antics_lint::LintFix> {
    let Ok(ast) = sims_antics::v2::parser::parse_v2_file(text) else {
        return Vec::new();
    };
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for_each_ast_stmt_list(&ast, |stmts| {
        for pair in stmts.windows(2) {
            if let Some(r) = inline_at(&src, &pair[0], &pair[1]) {
                out.push(as_fix(r));
            }
        }
    });
    out
}

fn as_fix(r: Rewrite) -> sims_antics_lint::LintFix {
    sims_antics_lint::LintFix {
        edits: vec![sims_antics_lint::TextEdit {
            start: r.range.start,
            end: r.range.end,
            replacement: r.text,
        }],
        imports: Vec::new(),
        applicability: sims_antics_lint::Applicability::MachineApplicable,
    }
}

/// A value whose read has no effect of its own: a literal or a constant path.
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

/// A statement that reads and writes nothing but its own binding or local: `let [mut] x[: T]
/// = <constant>;`, `let x: T;` or `x = <constant>;` (never the cursor).
fn is_pure_init(s: &V2Stmt) -> bool {
    match s {
        V2Stmt::Let {
            tuple: None,
            temp: None,
            init,
            name,
            ..
        } => name != CURSOR && is_constant(init),
        V2Stmt::LetUninit { param: None, .. } => true,
        V2Stmt::Assign {
            target: V2Expr::Ident(_, n),
            op: V2AssignOp::Set,
            value,
            pad4: None,
            ..
        } => n != CURSOR && is_constant(value),
        _ => false,
    }
}

/// A statement's span, where it is one [`is_pure_init`] accepts.
fn stmt_span(s: &V2Stmt) -> Option<sims_antics::Span> {
    match s {
        V2Stmt::Let { span, .. } | V2Stmt::LetUninit { span, .. } | V2Stmt::Assign { span, .. } => {
            Some(*span)
        }
        _ => None,
    }
}

/// One commute: the rewrite, and the offset of its `stack_obj` in the rewrite's text.
struct Commute {
    rewrite: Rewrite,
    cursor_in_text: usize,
}

/// Each `stack_obj = 0;` followed by pure initializations ([`is_pure_init`]) and then a `while`
/// whose test steps a `SetToNext` chain, with the initializations moved above it.
fn walk_commutes(text: &str) -> Vec<Commute> {
    let Ok(ast) = sims_antics::v2::parser::parse_v2_file(text) else {
        return Vec::new();
    };
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for_each_ast_stmt_list(&ast, |stmts| {
        for (i, s) in stmts.iter().enumerate() {
            let V2Stmt::Assign {
                span,
                target: V2Expr::Ident(_, t),
                op: V2AssignOp::Set,
                value: V2Expr::Int(_, 0),
                pad4: None,
            } = s
            else {
                continue;
            };
            if t != CURSOR {
                continue;
            }
            let pure = stmts[i + 1..]
                .iter()
                .take_while(|s| is_pure_init(s))
                .count();
            let Some(V2Stmt::While { span: wspan, .. }) = stmts.get(i + 1 + pure) else {
                continue;
            };
            if pure == 0 {
                continue;
            }
            if let Some(c) = commute_one(&src, *span, &stmts[i + 1..=i + pure], *wspan) {
                out.push(c);
            }
        }
    });
    out
}

fn commute_one(
    src: &Source,
    cursor: sims_antics::Span,
    inits: &[V2Stmt],
    wspan: sims_antics::Span,
) -> Option<Commute> {
    let at = src.at(cursor)?;
    // Exactly `stack_obj = 0;`.
    if !(src.is_ident(at, CURSOR)
        && src.kind(at + 1) == Some(&K::Assign)
        && matches!(src.kind(at + 2), Some(K::Int(0)))
        && src.kind(at + 3) == Some(&K::Semicolon))
    {
        return None;
    }
    let mut prev = at + 3;
    for s in inits {
        let k = src.at(stmt_span(s)?)?;
        if k != prev + 1 || src.gap_has_comment(prev, k) {
            return None;
        }
        prev = src.stmt_end(k)?;
        if src.kind(prev) != Some(&K::Semicolon) {
            return None;
        }
    }
    // The `while`, or a labelled loop's `'l: while` (the loop's span is its `while`).
    let w = src.at(wspan)?;
    let labelled = w == prev + 3
        && matches!(src.kind(prev + 1), Some(K::Label(_)))
        && src.kind(prev + 2) == Some(&K::Colon);
    if !(w == prev + 1 || labelled)
        || src.gap_has_comment(prev, w)
        || !src.is_ident(w, "while")
        || !src.is_ident(w + 1, "SetToNext")
    {
        return None;
    }
    let start = src.tokens[at].1.start;
    let end = src.tokens[prev].1.end;
    let indent = line_prefix(src.text, start);
    if !indent.chars().all(|c| c == ' ') {
        return None;
    }
    let inits_text = &src.text[src.tokens[at + 4].1.start..end];
    if slice_has_comment(&src.text[start..end]) {
        return None;
    }
    let text = format!("{inits_text}\n{indent}{CURSOR} = 0;");
    let cursor_in_text = text.len() - format!("{CURSOR} = 0;").len();
    Some(Commute {
        rewrite: Rewrite {
            range: start..end,
            text,
        },
        cursor_in_text,
    })
}

/// The commutes [`walk_commutes`] finds that the `cursor_walk` rule then writes as a walk:
/// all of them are applied together, and each is kept where a walk's first edit starts at
/// its `stack_obj = 0;` in the commuted text.
pub(super) fn walk_commute_fixes(text: &str) -> Vec<sims_antics_lint::LintFix> {
    let mut commutes = walk_commutes(text);
    if commutes.is_empty() {
        return Vec::new();
    }
    commutes.sort_by_key(|c| c.rewrite.range.start);
    let rws: Vec<Rewrite> = commutes.iter().map(|c| c.rewrite.clone()).collect();
    let applied = apply_rewrites(text, &rws);
    let walk_starts: Vec<usize> =
        sims_antics_lint::lint_v2_cursor_walks(&applied, "decompiled.antics")
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.rule == sims_antics_lint::CURSOR_WALK)
            .filter_map(|d| d.fix?.edits.iter().map(|e| e.start).min())
            .collect();
    // Each commute's `stack_obj` in the commuted text: its range's start moved by what the
    // commutes before it grew or shrank the text.
    let mut shift = 0isize;
    let mut out = Vec::new();
    for c in commutes {
        let at = c.rewrite.range.start.checked_add_signed(shift);
        shift += c.rewrite.text.len() as isize - c.rewrite.range.len() as isize;
        if at.is_some_and(|at| walk_starts.contains(&(at + c.cursor_in_text))) {
            out.push(as_fix(c.rewrite));
        }
    }
    out
}

impl Model {
    /// The final `text` with each binding's initialization and the compound assignments after
    /// it written as one statement ([`proposed_arith_folds`]), kept where the object still
    /// builds `recompiled`'s bytes and no lint rule that gates the lift's rewrites reports
    /// more (both modes): first as written, then (where that is refused) keeping a `let`'s
    /// `: i16`. Behavioral mode then moves each arithmetic binding used once right after it
    /// into that use ([`inline_at`]), kept where its tree's proof holds and the tree takes no
    /// more nodes or locals (no scratch local beyond the one the binding was).
    pub(super) fn arith_lets(
        &self,
        mut text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !text.contains("= ") {
            return (text, recompiled, checks);
        }
        // As written, then keeping a `: i16`, then reading the value `as i16`.
        for written in [
            (|f: ArithFold| Some(f.rewrite)) as fn(ArithFold) -> Option<Rewrite>,
            |f| f.annotated,
            |f| f.cast,
        ] {
            if sims_antics::v2::trial_exhausted() {
                return (text, recompiled, checks);
            }
            let todo: Vec<ArithFold> = proposed_arith_folds(&text)
                .into_iter()
                .filter_map(|f| {
                    Some(ArithFold {
                        rewrite: written(f)?,
                        annotated: None,
                        cast: None,
                    })
                })
                .collect();
            if todo.is_empty() {
                continue;
            }
            let base = text.clone();
            let ok = |folds: &[ArithFold]| {
                let rws: Vec<Rewrite> = folds.iter().map(|f| f.rewrite.clone()).collect();
                let t = apply_rewrites(&base, &rws);
                self.same_bytes(&t, &recompiled.iff_bytes) && idioms::lint_counts_kept(&base, &t)
            };
            let kept = keep_joint(&todo, &ok, ARITH_BUILDS);
            let rws: Vec<Rewrite> = kept.into_iter().map(|f| f.rewrite).collect();
            text = apply_rewrites(&base, &rws);
        }
        if !self.behavioral || sims_antics::v2::trial_exhausted() {
            return (text, recompiled, checks);
        }
        let fixes = inline_fixes(&text);
        if fixes.is_empty() {
            return (text, recompiled, checks);
        }
        // The tree's nodes and locals before: a value the compiler cannot compute straight
        // into its destination (a person or motive word) goes through a local of its own,
        // which takes the binding's place, so neither may grow.
        let sizes: BTreeMap<u16, (usize, u16)> = recompiled
            .trees
            .iter()
            .map(|(&id, b)| (id, (b.instructions.len(), b.locals)))
            .collect();
        let no_larger = move |id: u16, rebuilt: &RecompiledFile| {
            matches!(
                (sizes.get(&id), rebuilt.trees.get(&id)),
                (Some(&(nodes, locals)), Some(after))
                    if after.instructions.len() <= nodes && after.locals <= locals
            )
        };
        self.behavioral_fixes_accepting(
            text,
            (recompiled, checks),
            cache,
            fixes,
            ((false, false), &[]),
            &no_larger,
        )
    }

    /// Behavioral: each `stack_obj = 0;` and the pure initializations between it and the
    /// `SetToNext` step loop after it commuted ([`walk_commute_fixes`]), where the
    /// `cursor_walk` rule then writes the loop as a walk, kept where its tree's proof holds.
    /// Before [`Self::cursor_walks`], which writes the walks.
    pub(super) fn walk_commutes(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("SetToNext::") || !text.contains("stack_obj = 0;") {
            return (text, recompiled, checks);
        }
        let fixes = walk_commute_fixes(&text);
        self.behavioral_fixes(text, (recompiled, checks), cache, fixes, false)
    }
}

/// How often `text` reaches the cursor outside the safe forms: its `unsafe` blocks, and its
/// words `stack_obj` that are not an attribute (`#[stack_obj]`), a field or a path segment.
pub(super) fn raw_cursor_uses(text: &str) -> (usize, usize) {
    let unsafe_blocks = text.matches("unsafe {").count();
    let raw = text
        .match_indices(CURSOR)
        .filter(|&(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + CURSOR.len()..].chars().next();
            !text[..at].ends_with("#[")
                && !matches!(before, Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == ':')
                && !matches!(after, Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == ':')
        })
        .count();
    (unsafe_blocks, raw)
}
