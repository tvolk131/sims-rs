//! Stage 2: temp-prefix, read-mask and promotion-blocking checks, and temp token ranges.

use super::*;

/// Scans backwards from `call_idx` collecting distinct `temp[k] = expr;` assignments plus
/// at most one interleaved `stack_obj = <rhs>;` assignment.
#[allow(clippy::type_complexity)]
pub(super) fn trailing_temp_prefix_with_stack_obj<'a>(
    idx: &SourceIndex,
    stmts: &'a [V2Stmt],
    call_idx: usize,
) -> (
    Vec<(usize, u8, String, &'a V2Expr)>,
    Option<(Range<usize>, String, u8, usize)>,
) {
    let mut rev: Vec<(usize, u8, String, &'a V2Expr)> = Vec::new();
    let mut seen_mask = 0u8;
    let mut hoisted: Option<(Range<usize>, String, u8, usize)> = None;
    let mut j = call_idx;
    while j > 0 {
        j -= 1;
        if let Some((k, rhs_text, _)) = idx.temp_set(&stmts[j])
            && let V2Stmt::Assign { value, .. } = &stmts[j]
        {
            let bit = 1u8 << k;
            if seen_mask & bit != 0 {
                break;
            }
            seen_mask |= bit;
            rev.push((j, k, rhs_text, value));
            continue;
        }
        if hoisted.is_none()
            && let Some((sr, stext, smask)) = is_pure_stack_obj_assign(&stmts[j], idx)
        {
            hoisted = Some((sr, stext, smask, j));
            continue;
        }
        break;
    }
    rev.reverse();
    (rev, hoisted)
}

pub(super) fn expr_temp_read_mask_stmt(s: &V2Stmt) -> u8 {
    match s {
        V2Stmt::Expr { expr, .. } => expr_temp_read_mask(expr),
        V2Stmt::Assign { value, .. } => expr_temp_read_mask(value),
        _ => 0xFF,
    }
}

/// Whether `s` may implicitly read or clobber `temp[k]` (preventing safe promotion of
/// `temp[k]` to a local variable across `s`).
pub(super) fn stmt_blocks_temp_promo(
    s: &V2Stmt,
    k: u8,
    ctx: LiveCtx,
    env: &BehBlockEnv<'_>,
) -> bool {
    let bit = 1u8 << k;
    let callee_blocks = |callee: &V2Expr, args: &[CallArg]| -> bool {
        if let V2Expr::Ident(_, callee_name) = callee
            && (is_temp_independent_builtin(callee_name) || callee_name == "alter_budget")
        {
            return false;
        }
        if let Some(cid) = resolve_callee_id(callee, env)
            && let Some(&(mr, mw)) = env.callee_temp_effects.get(&cid)
            && is_temps_call_args(args).is_none()
            && ((mr | mw) & bit) == 0
        {
            return false;
        }
        true
    };
    let method_blocks = |method: &str, args: &[CallArg]| -> bool {
        if is_temp_independent_builtin(method) {
            return false;
        }
        if let Some(&cid) = env.private_ids.get(method)
            && let Some(&(mr, mw)) = env.callee_temp_effects.get(&cid)
            && is_temps_call_args(args).is_none()
            && ((mr | mw) & bit) == 0
        {
            return false;
        }
        true
    };
    let expr_blocks = |e: &V2Expr| -> bool {
        fn walk(
            e: &V2Expr,
            k: u8,
            callee_blocks: &dyn Fn(&V2Expr, &[CallArg]) -> bool,
            method_blocks: &dyn Fn(&str, &[CallArg]) -> bool,
        ) -> bool {
            match e {
                V2Expr::Call { callee, args, .. } => {
                    callee_blocks(callee, args)
                        || args
                            .iter()
                            .any(|a| walk(&a.value, k, callee_blocks, method_blocks))
                }
                V2Expr::MethodCall {
                    receiver,
                    method,
                    args,
                    ..
                } => {
                    if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
                        let builder_blocked = if is_temp_independent_builder(chain.noun) {
                            false
                        } else if chain.noun == "Headline" {
                            let reads_t0 = chain.modifiers.iter().any(|&(m, margs, _, _)| {
                                m == "options"
                                    && margs
                                        .first()
                                        .and_then(|a| eval_lit_i64(&a.value))
                                        .is_none_or(|v| (v & 0x1000) != 0)
                            });
                            k == 0 && reads_t0
                        } else {
                            true
                        };
                        return builder_blocked
                            || chain
                                .ctor_args
                                .iter()
                                .any(|a| walk(&a.value, k, callee_blocks, method_blocks))
                            || chain.modifiers.iter().any(|&(_, margs, _, _)| {
                                margs
                                    .iter()
                                    .any(|a| walk(&a.value, k, callee_blocks, method_blocks))
                            })
                            || chain
                                .terminal_args
                                .iter()
                                .any(|a| walk(&a.value, k, callee_blocks, method_blocks));
                    }
                    method_blocks(method, args)
                        || walk(receiver, k, callee_blocks, method_blocks)
                        || args
                            .iter()
                            .any(|a| walk(&a.value, k, callee_blocks, method_blocks))
                }
                V2Expr::Field { base, .. } => walk(base, k, callee_blocks, method_blocks),
                V2Expr::Index { base, index, .. } => {
                    walk(base, k, callee_blocks, method_blocks)
                        || walk(index, k, callee_blocks, method_blocks)
                }
                V2Expr::Deref { inner, .. }
                | V2Expr::MutRef { inner, .. }
                | V2Expr::Unary { inner, .. }
                | V2Expr::Try { inner, .. } => walk(inner, k, callee_blocks, method_blocks),
                V2Expr::Binary { lhs, rhs, .. } => {
                    walk(lhs, k, callee_blocks, method_blocks)
                        || walk(rhs, k, callee_blocks, method_blocks)
                }
                V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items
                    .iter()
                    .any(|x| walk(x, k, callee_blocks, method_blocks)),
                V2Expr::If {
                    cond,
                    then_value,
                    else_value,
                    ..
                } => {
                    walk(cond, k, callee_blocks, method_blocks)
                        || walk(then_value, k, callee_blocks, method_blocks)
                        || walk(else_value, k, callee_blocks, method_blocks)
                }
                V2Expr::Match {
                    scrutinee, arms, ..
                } => {
                    walk(scrutinee, k, callee_blocks, method_blocks)
                        || arms
                            .iter()
                            .any(|a| walk(&a.value, k, callee_blocks, method_blocks))
                }
                V2Expr::Block { .. } | V2Expr::Closure { .. } => true,
                _ => false,
            }
        }
        walk(e, k, &callee_blocks, &method_blocks)
    };
    match s {
        V2Stmt::RawAir { .. } | V2Stmt::ReturnError { .. } => true,
        V2Stmt::Return { value, .. } => {
            let ret_overwrites = value.is_some() && ctx.ret_temp == Some(k);
            (!ret_overwrites && (ctx.exit_live & bit) != 0)
                || value.as_ref().is_some_and(expr_blocks)
        }
        V2Stmt::Break { label: None, .. } => (ctx.break_live & bit) != 0,
        V2Stmt::Continue { label: None, .. } => (ctx.cont_live & bit) != 0,
        V2Stmt::Break { label: Some(_), .. } | V2Stmt::Continue { label: Some(_), .. } => true,
        V2Stmt::Assign { target, value, .. } => expr_blocks(target) || expr_blocks(value),
        V2Stmt::Let { init, .. } => expr_blocks(init),
        V2Stmt::LetUninit { .. } => false,
        V2Stmt::Expr { expr, .. } => expr_blocks(expr),
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_blocks(cond)
                || then_body
                    .iter()
                    .any(|st| stmt_blocks_temp_promo(st, k, ctx, env))
                || else_body
                    .iter()
                    .any(|st| stmt_blocks_temp_promo(st, k, ctx, env))
        }
        V2Stmt::While {
            cond, body, label, ..
        } => {
            let bctx = LiveCtx {
                break_live: if label.is_some() { 0xFF } else { ctx.live_out },
                ..ctx
            };
            expr_blocks(cond)
                || body
                    .iter()
                    .any(|st| stmt_blocks_temp_promo(st, k, bctx, env))
        }
        V2Stmt::ForEach {
            iter,
            body,
            else_body,
            label,
            ..
        } => {
            let iter_blocked = match iter {
                ForEachIter::ObjectsByGuid(e) => expr_blocks(e),
                ForEachIter::Range {
                    start, end, temp, ..
                } => temp.is_some_and(|tk| tk == k) || expr_blocks(start) || expr_blocks(end),
                _ => false,
            };
            let bctx = LiveCtx {
                break_live: if label.is_some() { 0xFF } else { ctx.live_out },
                ..ctx
            };
            iter_blocked
                || body
                    .iter()
                    .any(|st| stmt_blocks_temp_promo(st, k, bctx, env))
                || else_body
                    .as_ref()
                    .is_some_and(|eb| eb.iter().any(|st| stmt_blocks_temp_promo(st, k, ctx, env)))
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr_blocks(scrutinee)
                || arms.iter().any(|a| {
                    a.body
                        .iter()
                        .any(|st| stmt_blocks_temp_promo(st, k, ctx, env))
                })
        }
        V2Stmt::Block { body, .. } | V2Stmt::CountedFor { lowered: body, .. } => body
            .iter()
            .any(|st| stmt_blocks_temp_promo(st, k, ctx, env)),
        _ => true,
    }
}

/// Finds all exact `temp[k]` token byte ranges within byte span `start..end`.
pub(super) fn temp_token_ranges_in_span(
    idx: &SourceIndex,
    start: usize,
    end: usize,
    k: u8,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 3 < idx.tokens.len() {
        let Some(off) = idx.tok_start(i) else {
            i += 1;
            continue;
        };
        if off < start {
            i += 1;
            continue;
        }
        if off >= end {
            break;
        }
        if matches!(&idx.tokens[i].kind, K::Ident(w) if w == "temp")
            && matches!(idx.tokens[i + 1].kind, K::LBracket)
            && matches!(idx.tokens[i + 2].kind, K::Int(v) if v == i64::from(k))
            && matches!(idx.tokens[i + 3].kind, K::RBracket)
            && let Some(e) = idx.tok_end(i + 3)
            && e <= end
        {
            out.push(off..e);
            i += 4;
            continue;
        }
        i += 1;
    }
    out
}
