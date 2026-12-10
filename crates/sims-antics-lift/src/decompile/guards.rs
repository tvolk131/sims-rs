//! Guard-chain and nested-`if` spellings.

use super::*;

#[derive(Clone, PartialEq, Eq)]
enum GuardJump {
    ReturnBool(bool),
    ReturnVoid,
    Break(Option<String>),
    Continue(Option<String>),
}

fn guard_jump_of(s: &sims_antics::v2::ast::V2Stmt) -> Option<GuardJump> {
    use sims_antics::v2::ast::{V2Expr, V2Stmt};
    match s {
        V2Stmt::Return {
            value: Some(V2Expr::Bool(_, b)),
            ..
        } => Some(GuardJump::ReturnBool(*b)),
        V2Stmt::Return { value: None, .. } => Some(GuardJump::ReturnVoid),
        V2Stmt::Break { label, .. } => Some(GuardJump::Break(label.clone())),
        V2Stmt::Continue { label, .. } => Some(GuardJump::Continue(label.clone())),
        _ => None,
    }
}

/// Whether the logic of `e` (its `&&` / `||` tree, not the operands of a call or a
/// comparison) holds `target` anywhere: a guard chain joins tests of `||` alone and a nest
/// joins tests of `&&` alone, so a test mixing the two is left to the lint's late joins
/// (v3.3 Wave 7H-3), which parenthesize one `||` group at most.
fn logic_holds(e: &sims_antics::v2::ast::V2Expr, target: sims_antics::v2::ast::V2BinOp) -> bool {
    use sims_antics::v2::ast::{V2BinOp, V2Expr};
    match e {
        V2Expr::Binary { op, .. } if *op == target => true,
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And | V2BinOp::Or,
            rhs,
            ..
        } => logic_holds(lhs, target) || logic_holds(rhs, target),
        _ => false,
    }
}

pub(super) fn slice_has_comment(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        if in_str {
            if b[i] == b'\\' {
                i += 2;
                continue;
            }
            if b[i] == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            in_str = true;
            i += 1;
            continue;
        }
        if b[i..].starts_with(b"//") || b[i..].starts_with(b"/*") {
            return true;
        }
        i += 1;
    }
    false
}

/// Byte bounds `(if_start, cond_start, body_open, body_close)` of a plain `if <cond> { .. }`
/// statement with no trailing `else` token (including an empty `else {}`).
fn plain_if_bounds(
    tokens: &[sims_antics::v2::lexer::Token],
    offsets: &TokenOffsets,
    pairs: &BTreeMap<usize, usize>,
    span: sims_antics::Span,
) -> Option<(usize, usize, usize, usize)> {
    use sims_antics::v2::lexer::TokenKind as K;
    let at = tokens.partition_point(|t| (t.span.line, t.span.column) < (span.line, span.column));
    if !matches!(tokens.get(at).map(|t| &t.kind), Some(K::Ident(w)) if w == "if") {
        return None;
    }
    let mut depth = 0i32;
    let mut open_idx = None;
    for (k, t) in tokens.iter().enumerate().skip(at + 1) {
        match t.kind {
            K::LParen | K::LBracket => depth += 1,
            K::RParen | K::RBracket => depth -= 1,
            K::LBrace if depth == 0 => {
                open_idx = Some(k);
                break;
            }
            K::RBrace | K::Semicolon | K::Eof => return None,
            _ => {}
        }
    }
    let open_idx = open_idx?;
    let close_idx = *pairs.get(&open_idx)?;
    if matches!(tokens.get(close_idx + 1).map(|t| &t.kind), Some(K::Ident(w)) if w == "else") {
        return None;
    }
    let if_start = offsets.of(&tokens[at])?;
    let cond_start = if_start + 2;
    let body_open = offsets.of(&tokens[open_idx])?;
    let body_close = offsets.of(&tokens[close_idx])?;
    (cond_start <= body_open && body_open < body_close)
        .then_some((if_start, cond_start, body_open, body_close))
}

pub(super) fn for_each_ast_stmt_list<'a>(
    file: &'a sims_antics::v2::ast::V2File,
    mut f: impl FnMut(&'a [sims_antics::v2::ast::V2Stmt]),
) {
    use sims_antics::v2::ast::{ObjectMember, V2Item, V2Stmt};
    fn walk<'a>(stmts: &'a [V2Stmt], f: &mut impl FnMut(&'a [V2Stmt])) {
        f(stmts);
        for s in stmts {
            for body in sims_antics::v2::specialize::stmt_bodies(s) {
                walk(body, f);
            }
        }
    }
    for item in &file.items {
        match item {
            V2Item::Fn(func) => walk(&func.body, &mut f),
            V2Item::Object(obj) => {
                for m in &obj.members {
                    match m {
                        ObjectMember::Tree(t) => walk(&t.body, &mut f),
                        ObjectMember::Fn(func) => walk(&func.body, &mut f),
                        ObjectMember::ImplObject(imp) => {
                            for b in &imp.hooks {
                                walk(&b.body, &mut f);
                            }
                        }
                        ObjectMember::Functional(func) => {
                            if let Some(sims_antics::v2::ast::GuardDecl {
                                kind: sims_antics::v2::ast::GuardBody::Block(body),
                                ..
                            }) = &func.guard
                            {
                                walk(body, &mut f);
                            }
                            walk(&func.body, &mut f);
                        }
                        ObjectMember::Interaction(i) => {
                            if let Some(sims_antics::v2::ast::GuardDecl {
                                kind: sims_antics::v2::ast::GuardBody::Block(body),
                                ..
                            }) = &i.guard
                            {
                                walk(body, &mut f);
                            }
                            walk(&i.run_body, &mut f);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

/// Consecutive sibling `if c1 { X } if c2 { X } ...` where `X` is the same unconditionally
/// diverging jump (`return true;`, `return false;`, `break;`, `continue;`, `break 'lbl;`,
/// `continue 'lbl;`) with no intervening comments or attributes, rewritten to
/// `if c1 || c2 || ... { X }`.
///
/// When `returns_only` is `true`, collects only `return true;` / `return false;` chains; when
/// `false`, collects only `break` / `continue` chains so ineligible loop jumps never exhaust
/// the joint-keep budget for return guard chains.
pub(super) fn guard_chain_spellings(text: &str, returns_only: bool) -> Vec<Rewrite> {
    use sims_antics::v2::ast::{V2BinOp, V2Stmt};
    use sims_antics::v2::lexer::tokenize;
    use sims_antics::v2::parser::parse_v2_file;

    let (Ok(ast), Ok(tokens)) = (parse_v2_file(text), tokenize(text)) else {
        return Vec::new();
    };
    let Some(pairs) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();

    for_each_ast_stmt_list(&ast, |stmts| {
        let mut i = 0;
        while i < stmts.len() {
            let item = |s: &V2Stmt| {
                let V2Stmt::If {
                    span,
                    cond,
                    then_body,
                    else_body,
                } = s
                else {
                    return None;
                };
                if !else_body.is_empty() || then_body.len() != 1 || logic_holds(cond, V2BinOp::And)
                {
                    return None;
                }
                let jump = guard_jump_of(&then_body[0])?;
                if matches!(jump, GuardJump::ReturnBool(_) | GuardJump::ReturnVoid) != returns_only
                {
                    return None;
                }
                let (if_start, cond_start, body_open, body_close) =
                    plain_if_bounds(&tokens, &offsets, &pairs, *span)?;
                let cond_slice = text.get(cond_start..body_open)?;
                let body_slice = text.get(body_open + 1..body_close)?;
                if slice_has_comment(cond_slice) || slice_has_comment(body_slice) {
                    return None;
                }
                let cond_text = cond_slice.trim();
                if cond_text.is_empty() {
                    return None;
                }
                Some((
                    jump,
                    cond_text.to_owned(),
                    body_slice.trim().to_owned(),
                    if_start,
                    body_close,
                ))
            };

            let Some((first_jump, first_cond, first_body, first_start, mut prev_close)) =
                item(&stmts[i])
            else {
                i += 1;
                continue;
            };
            let mut conds = vec![first_cond];
            let mut j = i + 1;
            while j < stmts.len() {
                let Some((next_jump, next_cond, _, next_start, next_close)) = item(&stmts[j])
                else {
                    break;
                };
                if next_jump != first_jump {
                    break;
                }
                if !text
                    .get(prev_close + 1..next_start)
                    .is_some_and(|gap| gap.trim().is_empty())
                {
                    break;
                }
                conds.push(next_cond);
                prev_close = next_close;
                j += 1;
            }
            if conds.len() >= 2 {
                let line_start = text[..first_start].rfind('\n').map_or(0, |n| n + 1);
                let indent = &text[line_start..first_start];
                let indent = if indent.chars().all(|c| c == ' ') {
                    indent
                } else {
                    ""
                };
                out.push(Rewrite {
                    range: first_start..prev_close + 1,
                    text: format!(
                        "if {} {{\n{indent}    {first_body}\n{indent}}}",
                        conds.join(" || ")
                    ),
                });
                i = j;
            } else {
                i += 1;
            }
        }
    });
    out
}

/// Outermost nested single-statement `if a { if b { X } }` (with no `else` on either `if`, no
/// `if let`, no `||` in either test, and no intervening comments or attributes) rewritten to
/// `if a && b { X }`. A test holding `||` joins in the late rounds alone (lint
/// `collapsible_if`, v3.3 Wave 7H-3): this pass runs before the temp, cursor and `first()`
/// passes, whose sites an early join may take.
/// Chains already in `refused` are skipped so inner nests can still be tried on a later pass.
pub(super) fn nested_if_spellings(text: &str, refused: &BTreeSet<String>) -> Vec<Rewrite> {
    use sims_antics::v2::ast::{ObjectMember, V2BinOp, V2Item, V2Stmt};
    use sims_antics::v2::lexer::tokenize;
    use sims_antics::v2::parser::parse_v2_file;

    let (Ok(ast), Ok(tokens)) = (parse_v2_file(text), tokenize(text)) else {
        return Vec::new();
    };
    let Some(pairs) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn visit(
        stmts: &[V2Stmt],
        text: &str,
        tokens: &[sims_antics::v2::lexer::Token],
        offsets: &TokenOffsets,
        pairs: &BTreeMap<usize, usize>,
        refused: &BTreeSet<String>,
        out: &mut Vec<Rewrite>,
    ) {
        for s in stmts {
            if let V2Stmt::If {
                span,
                cond,
                then_body,
                else_body,
            } = s
                && else_body.is_empty()
                && !logic_holds(cond, V2BinOp::Or)
                && let Some((outer_start, mut cur_cond_start, mut cur_open, outer_close)) =
                    plain_if_bounds(tokens, offsets, pairs, *span)
                && !refused.contains(&text[outer_start..outer_close + 1])
            {
                let mut conds: Vec<String> = Vec::new();
                let mut cur_then = then_body.as_slice();
                let mut cur_close = outer_close;
                let mut ok = true;
                loop {
                    let Some(c_slice) = text.get(cur_cond_start..cur_open) else {
                        ok = false;
                        break;
                    };
                    if slice_has_comment(c_slice) || c_slice.trim().is_empty() {
                        ok = false;
                        break;
                    }
                    conds.push(c_slice.trim().to_owned());
                    let [
                        V2Stmt::If {
                            span: inner_span,
                            cond: inner_cond,
                            then_body: inner_then,
                            else_body: inner_else,
                        },
                    ] = cur_then
                    else {
                        break;
                    };
                    if !inner_else.is_empty() || logic_holds(inner_cond, V2BinOp::Or) {
                        break;
                    }
                    let Some((inner_start, inner_cond_start, inner_open, inner_close)) =
                        plain_if_bounds(tokens, offsets, pairs, *inner_span)
                    else {
                        break;
                    };
                    let gap_before = text
                        .get(cur_open + 1..inner_start)
                        .is_some_and(|g| g.trim().is_empty());
                    let gap_after = text
                        .get(inner_close + 1..cur_close)
                        .is_some_and(|g| g.trim().is_empty());
                    if !(gap_before && gap_after) {
                        break;
                    }
                    cur_cond_start = inner_cond_start;
                    cur_open = inner_open;
                    cur_close = inner_close;
                    cur_then = inner_then.as_slice();
                }
                if ok
                    && conds.len() >= 2
                    && let Some(body) = text.get(cur_open..=cur_close)
                {
                    out.push(Rewrite {
                        range: outer_start..outer_close + 1,
                        text: format!("if {} {body}", conds.join(" && ")),
                    });
                    continue;
                }
            }
            for body in sims_antics::v2::specialize::stmt_bodies(s) {
                visit(body, text, tokens, offsets, pairs, refused, out);
            }
        }
    }

    for item in &ast.items {
        match item {
            V2Item::Fn(func) => {
                visit(
                    &func.body, text, &tokens, &offsets, &pairs, refused, &mut out,
                );
            }
            V2Item::Object(obj) => {
                for m in &obj.members {
                    match m {
                        ObjectMember::Tree(t) => {
                            visit(&t.body, text, &tokens, &offsets, &pairs, refused, &mut out);
                        }
                        ObjectMember::Fn(func) => {
                            visit(
                                &func.body, text, &tokens, &offsets, &pairs, refused, &mut out,
                            );
                        }
                        ObjectMember::ImplObject(imp) => {
                            for b in &imp.hooks {
                                visit(&b.body, text, &tokens, &offsets, &pairs, refused, &mut out);
                            }
                        }
                        ObjectMember::Functional(func) => {
                            if let Some(sims_antics::v2::ast::GuardDecl {
                                kind: sims_antics::v2::ast::GuardBody::Block(body),
                                ..
                            }) = &func.guard
                            {
                                visit(body, text, &tokens, &offsets, &pairs, refused, &mut out);
                            }
                            visit(
                                &func.body, text, &tokens, &offsets, &pairs, refused, &mut out,
                            );
                        }
                        ObjectMember::Interaction(i) => {
                            if let Some(sims_antics::v2::ast::GuardDecl {
                                kind: sims_antics::v2::ast::GuardBody::Block(body),
                                ..
                            }) = &i.guard
                            {
                                visit(body, text, &tokens, &offsets, &pairs, refused, &mut out);
                            }
                            visit(
                                &i.run_body,
                                text,
                                &tokens,
                                &offsets,
                                &pairs,
                                refused,
                                &mut out,
                            );
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}
