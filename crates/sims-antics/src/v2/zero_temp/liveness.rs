//! Stage 2: backward `temp` liveness, fault filters and the `stack_obj` and local checks behavioral
//! edits rely on.

use super::*;

// ============================================================================
// Stage 2: Behavioral-Mode Equivalence-Verified Dead-Temp Elimination
// ============================================================================

/// Checks if `stmt` is `random_into(temp[k], <range>)[?];` and returns `(k, range_expr, range_text, stmt_range)`.
pub(super) fn match_random_into_temp<'a>(
    idx: &SourceIndex,
    stmt: &'a V2Stmt,
) -> Option<(u8, &'a V2Expr, String, Range<usize>)> {
    // `temp[k] = random(range)[?];`: the draw's own spelling of the same Random node (which
    // never takes its false branch: it returns true or traps, `random.rs`), so `?` adds
    // nothing a run observes.
    if let V2Stmt::Assign {
        target,
        op: V2AssignOp::Set,
        value,
        pad4: None,
        ..
    } = stmt
    {
        let k = bare_temp_index(target)?;
        let call = match value {
            V2Expr::Try { inner, .. } => inner.as_ref(),
            other => other,
        };
        let V2Expr::Call {
            span,
            callee,
            type_args,
            args,
        } = call
        else {
            return None;
        };
        if !type_args.is_empty()
            || !matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "random")
            || args.len() != 1
        {
            return None;
        }
        let stmt_range = idx.stmt_range(stmt)?;
        if has_comment(&idx.text[stmt_range.clone()]) {
            return None;
        }
        let (lparen, rparen) = idx.call_parens(*span)?;
        let range_text = idx
            .text
            .get(idx.tok_end(lparen)?..idx.tok_start(rparen)?)?
            .trim()
            .to_owned();
        if range_text.is_empty() {
            return None;
        }
        return Some((k, &args[0].value, range_text, stmt_range));
    }
    let V2Stmt::Expr { expr, .. } = stmt else {
        return None;
    };
    let call = match expr {
        V2Expr::Try { inner, .. } => inner.as_ref(),
        other => other,
    };
    let V2Expr::Call {
        span,
        callee,
        type_args,
        args,
    } = call
    else {
        return None;
    };
    if !type_args.is_empty()
        || !matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "random")
        || args.len() != 2
    {
        return None;
    }
    let V2Expr::MutRef { inner, .. } = &args[0].value else {
        return None;
    };
    let k = bare_temp_index(inner)?;
    let stmt_range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[stmt_range.clone()]) {
        return None;
    }
    let (lparen, rparen) = idx.call_parens(*span)?;
    let rparen_start = idx.tok_start(rparen)?;
    // Find comma separating arg 0 and arg 1 inside `random_into(temp[k], <range>)`.
    let mut i = lparen + 1;
    let mut comma_idx = None;
    while i < rparen {
        match idx.tokens[i].kind {
            K::Comma => {
                comma_idx = Some(i);
                break;
            }
            K::LParen | K::LBracket | K::LBrace => {
                i = *idx.pairs.get(&i)? + 1;
            }
            _ => i += 1,
        }
    }
    let comma_end = idx.tok_end(comma_idx?)?;
    let range_text = idx.text.get(comma_end..rparen_start)?.trim().to_owned();
    if range_text.is_empty() {
        return None;
    }
    Some((k, &args[1].value, range_text, stmt_range))
}

impl LiveCtx {
    pub(super) const fn for_tree(exit_live: u8, ret_temp: Option<u8>) -> Self {
        Self {
            live_out: exit_live,
            exit_live,
            ret_temp,
            break_live: 0xFF,
            cont_live: 0xFF,
            loop_depth: 0,
        }
    }

    pub(super) const fn with_out(self, live_out: u8) -> Self {
        Self { live_out, ..self }
    }
}

/// Resolves a `V2Expr::Call` callee to a known BHAV ID (`private_ids`, `extern_ids`, or
/// `std_global_ids`) so Stage 2 can look up `callee_temp_effects`.
pub(super) fn resolve_callee_id(callee: &V2Expr, env: &BehBlockEnv<'_>) -> Option<u16> {
    match callee {
        V2Expr::Ident(_, fname) => env
            .private_ids
            .get(fname)
            .copied()
            .or_else(|| env.std_global_ids.get(fname.as_str()).copied()),
        V2Expr::Path(_, segs) if segs.len() == 2 => env
            .extern_ids
            .get(&(segs[0].clone(), segs[1].clone()))
            .copied()
            .or_else(|| {
                (segs[0] == "globals")
                    .then(|| env.std_global_ids.get(segs[1].as_str()).copied())
                    .flatten()
            }),
        _ => None,
    }
}

/// Stage-2-aware `expr_temp_read_mask`: uses known `callee_temp_effects` for private and
/// trusted library calls (when not passing temps directly), and models `set_headline` /
/// `alter_budget`.
pub(super) fn expr_temp_read_mask_env(e: &V2Expr, env: &BehBlockEnv<'_>) -> u8 {
    match e {
        V2Expr::Index { base, index, .. } => {
            if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp") {
                if let V2Expr::Int(_, k) = index.as_ref()
                    && (0..8).contains(k)
                {
                    return 1u8 << (*k as u8);
                }
                return 0xFF;
            }
            expr_temp_read_mask_env(base, env) | expr_temp_read_mask_env(index, env)
        }
        V2Expr::Field { base, .. } => expr_temp_read_mask_env(base, env),
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Try { inner, .. } => expr_temp_read_mask_env(inner, env),
        V2Expr::Binary { lhs, rhs, .. } => {
            expr_temp_read_mask_env(lhs, env) | expr_temp_read_mask_env(rhs, env)
        }
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items
            .iter()
            .fold(0u8, |acc, it| acc | expr_temp_read_mask_env(it, env)),
        V2Expr::Call { callee, args, .. } => {
            let arg_reads = || {
                args.iter()
                    .fold(0u8, |acc, a| acc | expr_temp_read_mask_env(&a.value, env))
            };
            if let V2Expr::Ident(_, fname) = callee.as_ref()
                && (is_temp_independent_builtin(fname) || fname == "alter_budget")
            {
                return arg_reads();
            }
            if let Some(cid) = resolve_callee_id(callee, env)
                && let Some(&(mr, _)) = env.callee_temp_effects.get(&cid)
                && is_temps_call_args(args).is_none()
            {
                return mr | arg_reads();
            }
            0xFF
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
                let chain_arg_reads = || {
                    let mut mask = chain
                        .ctor_args
                        .iter()
                        .fold(0u8, |acc, a| acc | expr_temp_read_mask_env(&a.value, env));
                    for &(_, margs, _, _) in &chain.modifiers {
                        mask = margs
                            .iter()
                            .fold(mask, |acc, a| acc | expr_temp_read_mask_env(&a.value, env));
                    }
                    chain
                        .terminal_args
                        .iter()
                        .fold(mask, |acc, a| acc | expr_temp_read_mask_env(&a.value, env))
                };
                if is_temp_independent_builder(chain.noun) {
                    return chain_arg_reads();
                }
                if chain.noun == "Headline" {
                    let reads_t0 = chain.modifiers.iter().any(|&(m, margs, _, _)| {
                        m == "options"
                            && margs
                                .first()
                                .and_then(|a| eval_lit_i64(&a.value))
                                .is_none_or(|v| (v & 0x1000) != 0)
                    });
                    return chain_arg_reads() | if reads_t0 { 1 } else { 0 };
                }
                return 0xFF;
            }
            let arg_reads = || {
                expr_temp_read_mask_env(receiver, env)
                    | args
                        .iter()
                        .fold(0u8, |acc, a| acc | expr_temp_read_mask_env(&a.value, env))
            };
            if is_temp_independent_builtin(method) {
                return arg_reads();
            }
            if let Some(&cid) = env.private_ids.get(method)
                && let Some(&(mr, _)) = env.callee_temp_effects.get(&cid)
                && is_temps_call_args(args).is_none()
            {
                return mr | arg_reads();
            }
            0xFF
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            expr_temp_read_mask_env(cond, env)
                | expr_temp_read_mask_env(then_value, env)
                | expr_temp_read_mask_env(else_value, env)
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => arms
            .iter()
            .fold(expr_temp_read_mask_env(scrutinee, env), |acc, a| {
                acc | expr_temp_read_mask_env(&a.value, env)
            }),
        V2Expr::Block { .. } | V2Expr::Closure { .. } => 0xFF,
        V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Ident(..)
        | V2Expr::Path(..) => 0,
    }
}

/// Conservative loop-aware backward liveness of `temp[0..8]` across a statement slice.
/// Returns `(live_in, live_after)` where `live_after[i]` is the bitmask of temps live right
/// AFTER `stmts[i]` finishes.
pub(super) fn backward_temp_liveness_ctx(
    stmts: &[V2Stmt],
    ctx: LiveCtx,
    env: &BehBlockEnv<'_>,
) -> (u8, Vec<u8>) {
    let mut live_after = vec![0u8; stmts.len()];
    let mut live = ctx.live_out;
    for i in (0..stmts.len()).rev() {
        live_after[i] = live;
        live = stmt_temp_live_in_ctx(&stmts[i], ctx.with_out(live), env);
    }
    (live, live_after)
}

/// Conservative check for whether evaluating `expr` may fault at runtime (in which case
/// `verify/live.rs` observes all 8 `temp[0..8]` registers at `Exit::PrimitiveFault` /
/// `Exit::Trap`, so a preceding edit that stopped writing `temp[k]` will be rejected).
fn expr_may_fault_for_filter(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Str(..) | V2Expr::Ident(..) => false,
        V2Expr::Path(..) => false,
        V2Expr::Unary { inner, .. } => expr_may_fault_for_filter(inner),
        V2Expr::Binary { lhs, op, rhs, .. } => {
            if matches!(op, V2BinOp::Div | V2BinOp::Mod)
                && !eval_lit_i64(rhs).is_some_and(|v| v != 0)
            {
                return true;
            }
            expr_may_fault_for_filter(lhs) || expr_may_fault_for_filter(rhs)
        }
        V2Expr::Field { base, field, .. } => match base.as_ref() {
            V2Expr::Ident(_, b) if b == "self" => {
                // `self.id` and guaranteed `self.attr_*` / state fields do not fault on `me`.
                // Conservatively treat `self.person` / `self.motive` / `self.skill` as may-fault.
                matches!(
                    field.as_str(),
                    "person" | "motive" | "skill" | "personality" | "motives" | "skills"
                )
            }
            _ => true,
        },
        V2Expr::Index { base, index, .. } => {
            if bare_temp_index(e).is_some() || bare_param_index(e).is_some() {
                return false;
            }
            if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "local")
                && eval_lit_i64(index).is_some()
            {
                return false;
            }
            if let V2Expr::Field {
                base: fb, field, ..
            } = base.as_ref()
                && matches!(fb.as_ref(), V2Expr::Ident(_, b) if b == "self")
                && field == "data"
                && eval_lit_i64(index).is_some_and(|i| (0..72).contains(&i) && i != 38)
            {
                return false;
            }
            true
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            expr_may_fault_for_filter(cond)
                || expr_may_fault_for_filter(then_value)
                || expr_may_fault_for_filter(else_value)
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_may_fault_for_filter(scrutinee)
                || arms.iter().any(|a| expr_may_fault_for_filter(&a.value))
        }
        _ => true,
    }
}

/// If `expr` is `distance_to(...)` or `Distance::to(...)...get()/into(...)`, returns the temp
/// register `0..8` it writes (`0` by default, or `n` when `.temp(n)` is specified).
pub(super) fn distance_to_written_temp(expr: &V2Expr) -> Option<u8> {
    if let V2Expr::Call { callee, .. } = expr
        && matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "distance_to")
    {
        return Some(0);
    }
    if let Some(chain) = crate::v2::lower::extract_builder_chain(expr)
        && chain.noun == "Distance"
    {
        return match chain
            .modifiers
            .iter()
            .find(|&&(m, _, _, _)| m == "temp")
            .and_then(|&(_, margs, _, _)| margs.first())
        {
            None => Some(0),
            Some(a) => eval_lit_i64(&a.value).and_then(|v| (0..8).contains(&v).then_some(v as u8)),
        };
    }
    None
}

pub(super) fn stmt_temp_live_in_ctx(s: &V2Stmt, ctx: LiveCtx, env: &BehBlockEnv<'_>) -> u8 {
    let live_out = ctx.live_out;
    match s {
        V2Stmt::Assign {
            target, op, value, ..
        } => {
            let op_may_fault = matches!(op, V2AssignOp::Div | V2AssignOp::Mod)
                && !eval_lit_i64(value).is_some_and(|v| v != 0);
            if op_may_fault || expr_may_fault_for_filter(target) || expr_may_fault_for_filter(value)
            {
                return 0xFF;
            }
            if let Some(k) = bare_temp_index(target) {
                let bit = 1u8 << k;
                if *op == V2AssignOp::Set {
                    (live_out & !bit) | expr_temp_read_mask_env(value, env)
                } else {
                    live_out | bit | expr_temp_read_mask_env(value, env)
                }
            } else {
                live_out
                    | expr_temp_read_mask_env(target, env)
                    | expr_temp_read_mask_env(value, env)
            }
        }
        V2Stmt::Expr { expr, .. } => {
            let call = match expr {
                V2Expr::Try { inner, .. } => inner.as_ref(),
                other => other,
            };
            if let V2Expr::Call { callee, args, .. } = call
                && matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "random")
                && args.len() == 2
                && let V2Expr::MutRef { inner, .. } = &args[0].value
                && let Some(k) = bare_temp_index(inner)
                && eval_lit_i64(&args[1].value).is_some_and(|v| v != 0)
            {
                return live_out & !(1u8 << k);
            }
            // Any other expression statement (calls, primitives, relationship, etc.) may fault,
            // and `verify/live.rs` observes all 8 temps (`0xFF`) at fault exits.
            0xFF
        }
        V2Stmt::Let { init, .. } => {
            if expr_may_fault_for_filter(init) {
                0xFF
            } else {
                live_out | expr_temp_read_mask_env(init, env)
            }
        }
        V2Stmt::LetUninit { .. } => live_out,
        V2Stmt::Return { value, .. } => {
            if value.as_ref().is_some_and(expr_may_fault_for_filter) {
                return 0xFF;
            }
            let kill = match (value.is_some(), ctx.ret_temp) {
                (true, Some(k)) if k < 8 => 1u8 << k,
                _ => 0,
            };
            (ctx.exit_live & !kill)
                | value
                    .as_ref()
                    .map_or(0, |e| expr_temp_read_mask_env(e, env))
        }
        V2Stmt::ReturnError { .. } => 0xFF,
        V2Stmt::Break { label: None, .. } => ctx.break_live,
        V2Stmt::Continue { label: None, .. } => ctx.cont_live,
        V2Stmt::Break { label: Some(_), .. } | V2Stmt::Continue { label: Some(_), .. } => 0xFF,
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            if expr_may_fault_for_filter(cond) {
                return 0xFF;
            }
            let (lt, _) = backward_temp_liveness_ctx(then_body, ctx, env);
            let (le, _) = backward_temp_liveness_ctx(else_body, ctx, env);
            expr_temp_read_mask_env(cond, env) | lt | le
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            if expr_may_fault_for_filter(scrutinee) {
                return 0xFF;
            }
            let mut acc = expr_temp_read_mask_env(scrutinee, env);
            for a in arms {
                let (la, _) = backward_temp_liveness_ctx(&a.body, ctx, env);
                acc |= la;
            }
            acc
        }
        V2Stmt::While {
            cond, body, label, ..
        } => {
            if ctx.loop_depth >= 2 || expr_may_fault_for_filter(cond) {
                return 0xFF;
            }
            let cond_reads = expr_temp_read_mask_env(cond, env);
            let is_infinite = matches!(cond, V2Expr::Bool(_, true));
            let base_out = if is_infinite { 0 } else { live_out };
            let break_target = if label.is_some() { 0xFF } else { live_out };
            let mut loop_in = cond_reads | base_out;
            for _ in 0..2 {
                let bctx = LiveCtx {
                    live_out: loop_in,
                    exit_live: ctx.exit_live,
                    ret_temp: ctx.ret_temp,
                    break_live: break_target,
                    cont_live: loop_in,
                    loop_depth: ctx.loop_depth + 1,
                };
                let (body_in, _) = backward_temp_liveness_ctx(body, bctx, env);
                let next = cond_reads | base_out | body_in;
                if next == loop_in {
                    break;
                }
                loop_in = next;
            }
            loop_in
        }
        V2Stmt::ForEach {
            iter,
            body,
            else_body,
            label,
            ..
        } => {
            if ctx.loop_depth >= 2 {
                return 0xFF;
            }
            let (iter_reads, iter_counter) = match iter {
                ForEachIter::ObjectsByGuid(_) | ForEachIter::Anim(_) | ForEachIter::Take { .. } => {
                    (
                        iter.exprs()
                            .into_iter()
                            .fold(0u8, |m, e| m | expr_temp_read_mask_env(e, env)),
                        0u8,
                    )
                }
                ForEachIter::Range {
                    start, end, temp, ..
                } => {
                    let reads =
                        expr_temp_read_mask_env(start, env) | expr_temp_read_mask_env(end, env);
                    let counter = temp.filter(|&k| k < 8).map_or(0u8, |k| 1u8 << k);
                    (reads, counter)
                }
                _ => (0u8, 0u8),
            };
            let else_in = else_body
                .as_ref()
                .map_or(live_out, |eb| backward_temp_liveness_ctx(eb, ctx, env).0);
            let break_target = if label.is_some() { 0xFF } else { live_out };
            let mut loop_in = iter_reads | iter_counter | else_in;
            for _ in 0..2 {
                let bctx = LiveCtx {
                    live_out: loop_in,
                    exit_live: ctx.exit_live,
                    ret_temp: ctx.ret_temp,
                    break_live: break_target,
                    cont_live: loop_in,
                    loop_depth: ctx.loop_depth + 1,
                };
                let (body_in, _) = backward_temp_liveness_ctx(body, bctx, env);
                let next = iter_reads | iter_counter | else_in | body_in;
                if next == loop_in {
                    break;
                }
                loop_in = next;
            }
            loop_in
        }
        V2Stmt::Block { body, .. } => {
            let bctx = LiveCtx {
                live_out,
                exit_live: ctx.exit_live,
                ret_temp: ctx.ret_temp,
                break_live: live_out | ctx.break_live,
                cont_live: ctx.cont_live,
                loop_depth: ctx.loop_depth,
            };
            backward_temp_liveness_ctx(body, bctx, env).0
        }
        _ => 0xFF,
    }
}

/// Checks if `stmt` is `stack_obj = <rhs>;` (not reading any temp in `mask`).
pub(super) fn is_pure_stack_obj_assign(
    stmt: &V2Stmt,
    idx: &SourceIndex,
) -> Option<(Range<usize>, String, u8)> {
    let V2Stmt::Assign {
        target,
        op: V2AssignOp::Set,
        value,
        pad4: None,
        ..
    } = stmt
    else {
        return None;
    };
    if !matches!(target, V2Expr::Ident(_, n) if n == "stack_obj") {
        return None;
    }
    let range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[range.clone()]) {
        return None;
    }
    Some((
        range.clone(),
        idx.text[range].to_owned(),
        expr_temp_read_mask(value),
    ))
}

/// Whether `e` reads `stack_obj` or `self` (so hoisting `stack_obj = x;` past `e` would change `e`).
pub(super) fn expr_reads_stack_obj_or_self(e: &V2Expr) -> bool {
    match e {
        V2Expr::Ident(_, n) => n == "stack_obj" || n == "self" || n == "stack",
        V2Expr::Field { base, .. } => expr_reads_stack_obj_or_self(base),
        V2Expr::Index { base, index, .. } => {
            expr_reads_stack_obj_or_self(base) || expr_reads_stack_obj_or_self(index)
        }
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Try { inner, .. } => expr_reads_stack_obj_or_self(inner),
        V2Expr::Binary { lhs, rhs, .. } => {
            expr_reads_stack_obj_or_self(lhs) || expr_reads_stack_obj_or_self(rhs)
        }
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
            items.iter().any(expr_reads_stack_obj_or_self)
        }
        V2Expr::Call { .. } | V2Expr::MethodCall { .. } | V2Expr::Block { .. } => true,
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            expr_reads_stack_obj_or_self(cond)
                || expr_reads_stack_obj_or_self(then_value)
                || expr_reads_stack_obj_or_self(else_value)
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_reads_stack_obj_or_self(scrutinee)
                || arms.iter().any(|a| expr_reads_stack_obj_or_self(&a.value))
        }
        _ => false,
    }
}

/// Whether a statement list already declares any local (`let` / `let Some`).
fn body_has_let(stmts: &[V2Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        V2Stmt::Let { .. } | V2Stmt::LetUninit { .. } | V2Stmt::LetSome { .. } => true,
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => body_has_let(then_body) || body_has_let(else_body),
        V2Stmt::While { body, .. }
        | V2Stmt::Block { body, .. }
        | V2Stmt::WithLock { body, .. }
        | V2Stmt::Defer { body, .. } => body_has_let(body),
        V2Stmt::Expr { expr, .. } => crate::v2::specialize::closure_bodies(expr)
            .into_iter()
            .any(body_has_let),
        V2Stmt::ForEach {
            body, else_body, ..
        } => body_has_let(body) || else_body.as_ref().is_some_and(|e| body_has_let(e)),
        V2Stmt::Match { arms, .. } => arms.iter().any(|a| body_has_let(&a.body)),
        _ => false,
    })
}

/// Whether introducing a new `let` local in this tree preserves the verifier's frame-shape
/// invariant (`args > 0 || locals > 0`, or non-`Main` tree with `allow_locals_from_zero`)
/// and is allowed by the BHAV format.
pub(super) fn tree_can_add_local(
    params: &[crate::v2::ast::AbiParam],
    frame: Option<&crate::v2::ast::TreeFrame>,
    body: &[V2Stmt],
    allow_from_zero: bool,
) -> bool {
    if frame.and_then(|f| f.format) == Some(0x8000) {
        return false;
    }
    if allow_from_zero && frame.and_then(|f| f.kind) != Some(4) {
        return true;
    }
    let has_pos_arg = params
        .iter()
        .any(|p| matches!(p.slot, AbiParamSlot::Positional))
        || frame.and_then(|f| f.args).is_some_and(|a| a > 0);
    let has_local = frame.and_then(|f| f.locals).is_some_and(|l| l > 0) || body_has_let(body);
    has_pos_arg || has_local
}

/// Parenthesizes `rhs_text` when `expr` could shift operator precedence if pasted into a
/// comparison or compound assignment.
pub(super) fn wrap_expr_for_paste(expr: &V2Expr, rhs_text: &str) -> String {
    match expr {
        V2Expr::Binary { .. } | V2Expr::Unary { .. } | V2Expr::If { .. } | V2Expr::Match { .. } => {
            format!("({rhs_text})")
        }
        _ => rhs_text.to_owned(),
    }
}
