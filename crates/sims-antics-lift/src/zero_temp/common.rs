//! Shared helpers: statement spans, temp and param reads, temp-independent builtins, literal
//! packing and the statement lists of a file.

use super::*;

pub(super) fn stmt_span(s: &V2Stmt) -> Span {
    match s {
        V2Stmt::Let { span, .. }
        | V2Stmt::LetSome { span, .. }
        | V2Stmt::IfLetSome { span, .. }
        | V2Stmt::Assign { span, .. }
        | V2Stmt::WithLock { span, .. }
        | V2Stmt::Defer { span, .. }
        | V2Stmt::While { span, .. }
        | V2Stmt::ForEach { span, .. }
        | V2Stmt::Block { span, .. }
        | V2Stmt::If { span, .. }
        | V2Stmt::Match { span, .. }
        | V2Stmt::Break { span, .. }
        | V2Stmt::Continue { span, .. }
        | V2Stmt::Return { span, .. }
        | V2Stmt::ReturnError { span, .. }
        | V2Stmt::Expr { span, .. }
        | V2Stmt::RawAir { span, .. }
        | V2Stmt::LetUninit { span, .. }
        | V2Stmt::Guard { span, .. }
        | V2Stmt::Release { span, .. } => *span,
    }
}

pub(super) fn has_comment(s: &str) -> bool {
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

/// If `cond` compares `temp[k]` against an expression not reading `temp[k]` (possibly negated
/// `!(...)` or at the head of a `&&` / `||` chain whose rest does not read `temp[k]`), returns
/// the `V2Expr` node of `temp[k]` to substitute.
pub(super) fn find_cond_temp_use(cond: &V2Expr, k: u8) -> Option<&V2Expr> {
    let bit = 1u8 << k;
    match cond {
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => find_cond_temp_use(inner, k),
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And | V2BinOp::Or,
            rhs,
            ..
        } if expr_temp_read_mask(rhs) & bit == 0 => find_cond_temp_use(lhs, k),
        V2Expr::Binary {
            lhs,
            op: V2BinOp::Eq | V2BinOp::Ne | V2BinOp::Lt | V2BinOp::Le | V2BinOp::Gt | V2BinOp::Ge,
            rhs,
            ..
        } => {
            if bare_temp_index(lhs) == Some(k) && expr_temp_read_mask(rhs) & bit == 0 {
                Some(lhs.as_ref())
            } else if bare_temp_index(rhs) == Some(k) && expr_temp_read_mask(lhs) & bit == 0 {
                Some(rhs.as_ref())
            } else {
                None
            }
        }
        _ => None,
    }
}

/// If `e` is `temp[k]` with `0 <= k < 8`, returns `Some(k as u8)`.
pub(super) fn bare_temp_index(e: &V2Expr) -> Option<u8> {
    if let V2Expr::Index { base, index, .. } = e
        && matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp")
        && let V2Expr::Int(_, k) = index.as_ref()
        && (0..8).contains(k)
    {
        u8::try_from(*k).ok()
    } else {
        None
    }
}

/// If `e` is `param[k]` with `0 <= k < 8`, returns `Some(k as u8)`.
pub(super) fn bare_param_index(e: &V2Expr) -> Option<u8> {
    if let V2Expr::Index { base, index, .. } = e
        && matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "param")
        && let V2Expr::Int(_, k) = index.as_ref()
        && (0..8).contains(k)
    {
        u8::try_from(*k).ok()
    } else {
        None
    }
}

/// Builtins whose VM primitive does NOT implicitly read `temp[0..8]` (only reads whatever
/// explicitly appears in their AST arguments). Builtins that may read caller temps in some modes
/// (`create_object`, `set_headline`, `find_best_object`, `reach`, `dialog`, `distance_to`) are
/// intentionally excluded so liveness stays conservative without relying solely on verifier
/// rejection.
pub(super) fn is_temp_independent_builtin(name: &str) -> bool {
    matches!(
        name,
        "sleep"
            | "idle"
            | "animate"
            | "play_sound"
            | "stop_all_sounds"
            | "change_suit"
            | "refresh"
            | "set_motive_change"
            | "clear_motive_changes"
            | "route_to"
            | "snap"
            | "go_to_relative"
            | "special_effect"
            | "action_label"
            | "show_string"
            | "push_interaction"
            | "remove_object"
            | "destroy_self"
            | "find_location"
            | "set_to_next"
            | "look_towards"
            | "grab"
            | "drop"
            | "burn"
            | "breakpoint"
            | "notify_out_of_idle"
            | "lock"
            | "unlock"
            | "set_graphic"
            | "relationship"
            | "old_relationship"
            | "alter_budget"
            | "random"
            | "inc_lt"
            | "dec_gt"
            | "Some"
            | "test_sim_interacting_with"
            | "verify_object_id"
            | "is_type"
            | "has_bit"
            | "set_bit"
            | "clear_bit"
            | "set"
            | "clear"
            | "set_all"
            | "clear_all"
            | "contains"
            | "contains_all"
            | "contains_any"
            | "intersects"
            | "is_empty"
    )
}

/// Whether a compile-time noun builder chain's VM primitive does NOT implicitly read `temp[0..8]`.
pub(super) fn is_temp_independent_builder(noun: &str) -> bool {
    matches!(
        noun,
        "Anim"
            | "Route"
            | "Snap"
            | "GoToRelative"
            | "Rel"
            | "PlaySound"
            | "SetToNext"
            | "PushInteraction"
            | "SpecialEffect"
            | "ChangeSuit"
            | "FindLocation"
            | "Breakpoint"
            | "UiEffect"
    )
}

/// Bitmask of `temp[0..8]` read anywhere inside `e` (conservative: sets all 8 bits on dynamic
/// `temp[idx]` or non-builtin calls).
pub(super) fn expr_temp_read_mask(e: &V2Expr) -> u8 {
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
            expr_temp_read_mask(base) | expr_temp_read_mask(index)
        }
        V2Expr::Field { base, .. } => expr_temp_read_mask(base),
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::Try { inner, .. } => expr_temp_read_mask(inner),
        V2Expr::Binary { lhs, rhs, .. } => expr_temp_read_mask(lhs) | expr_temp_read_mask(rhs),
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items
            .iter()
            .fold(0u8, |acc, it| acc | expr_temp_read_mask(it)),
        V2Expr::Call { callee, args, .. } => {
            if let V2Expr::Ident(_, fname) = callee.as_ref()
                && is_temp_independent_builtin(fname)
            {
                return args
                    .iter()
                    .fold(0u8, |acc, a| acc | expr_temp_read_mask(&a.value));
            }
            0xFF
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            if let Some(chain) = sims_antics::v2::lower::extract_builder_chain(e) {
                if is_temp_independent_builder(chain.noun) {
                    let mut mask = chain
                        .ctor_args
                        .iter()
                        .fold(0u8, |acc, a| acc | expr_temp_read_mask(&a.value));
                    for &(_, margs, _, _) in &chain.modifiers {
                        mask = margs
                            .iter()
                            .fold(mask, |acc, a| acc | expr_temp_read_mask(&a.value));
                    }
                    mask = chain
                        .terminal_args
                        .iter()
                        .fold(mask, |acc, a| acc | expr_temp_read_mask(&a.value));
                    return mask;
                }
                return 0xFF;
            }
            if is_temp_independent_builtin(method) {
                return expr_temp_read_mask(receiver)
                    | args
                        .iter()
                        .fold(0u8, |acc, a| acc | expr_temp_read_mask(&a.value));
            }
            0xFF
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            expr_temp_read_mask(cond)
                | expr_temp_read_mask(then_value)
                | expr_temp_read_mask(else_value)
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => arms.iter().fold(expr_temp_read_mask(scrutinee), |acc, a| {
            acc | expr_temp_read_mask(&a.value)
        }),
        V2Expr::Block { .. } | V2Expr::Closure { .. } => 0xFF,
        V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Ident(..)
        | V2Expr::Path(..) => 0,
    }
}

/// Whether `e` might evaluate to a compile-time constant integer (so a positional call with ONLY
/// such arguments packs into literal call bytes instead of `temp[k] := ...; call(temps);`).
pub(super) fn may_pack_as_literal(
    e: &V2Expr,
    const_names: &BTreeSet<String>,
    bcon_mods: &BTreeSet<String>,
) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => may_pack_as_literal(inner, const_names, bcon_mods),
        V2Expr::Ident(_, name) => const_names.contains(name),
        V2Expr::Path(_, segs) => segs.len() == 2 && bcon_mods.contains(&segs[0]),
        _ => false,
    }
}

/// Collects constant names and private `#[bcon] mod` names in the file.
pub(super) fn collect_const_and_bcon_names(file: &V2File) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut consts = BTreeSet::new();
    let mut bcons = BTreeSet::new();
    for item in &file.items {
        match item {
            V2Item::Const(c) => {
                consts.insert(c.name.clone());
            }
            V2Item::Object(obj) => {
                for m in &obj.members {
                    match m {
                        ObjectMember::Const(c) => {
                            consts.insert(c.name.clone());
                        }
                        ObjectMember::Bcon(b) => {
                            bcons.insert(b.name.clone());
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    (consts, bcons)
}

/// Walks every statement slice in the file (every object tree, lifecycle hook, interaction, etc.).
pub(super) fn for_each_stmt_list<'a>(file: &'a V2File, mut f: impl FnMut(&'a [V2Stmt])) {
    fn walk<'a>(stmts: &'a [V2Stmt], f: &mut impl FnMut(&'a [V2Stmt])) {
        f(stmts);
        for s in stmts {
            match s {
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                }
                | V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                } => {
                    walk(then_body, f);
                    walk(else_body, f);
                }
                V2Stmt::LetSome { else_body, .. } => walk(else_body, f),
                V2Stmt::While { body, .. }
                | V2Stmt::Block { body, .. }
                | V2Stmt::WithLock { body, .. }
                | V2Stmt::Defer { body, .. } => walk(body, f),
                V2Stmt::Expr { expr, .. } => {
                    for b in sims_antics::v2::specialize::closure_bodies(expr) {
                        walk(b, f);
                    }
                }
                V2Stmt::ForEach {
                    body, else_body, ..
                } => {
                    walk(body, f);
                    if let Some(eb) = else_body {
                        walk(eb, f);
                    }
                }
                V2Stmt::Match { arms, .. } => {
                    for a in arms {
                        walk(&a.body, f);
                    }
                }
                _ => {}
            }
        }
    }
    for item in &file.items {
        if let V2Item::Object(obj) = item {
            for m in &obj.members {
                match m {
                    ObjectMember::Tree(t) => walk(&t.body, &mut f),
                    ObjectMember::ImplObject(imp) => {
                        for h in &imp.hooks {
                            walk(&h.body, &mut f);
                        }
                    }
                    ObjectMember::Fn(func) => walk(&func.body, &mut f),
                    ObjectMember::Interaction(it) => {
                        if let Some(g) = &it.guard
                            && let GuardBody::Block(stmts) = &g.kind
                        {
                            walk(stmts, &mut f);
                        }
                        walk(&it.run_body, &mut f);
                    }
                    ObjectMember::Functional(fun) => walk(&fun.body, &mut f),
                    _ => {}
                }
            }
        }
    }
}

/// Extracts the single head call expression of a statement where prepending temp staging BEFORE the
/// statement runs identically to staging inside the call (NEVER `while` conditions!).
pub(super) fn head_call_expr(stmt: &V2Stmt) -> Option<&V2Expr> {
    fn unwrap_call(e: &V2Expr) -> Option<&V2Expr> {
        match e {
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } => Some(e),
            V2Expr::Try { inner, .. } => unwrap_call(inner),
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => unwrap_call(inner),
            V2Expr::Binary {
                op: V2BinOp::And | V2BinOp::Or,
                lhs,
                ..
            } => unwrap_call(lhs),
            _ => None,
        }
    }
    match stmt {
        V2Stmt::Expr { expr, .. } => unwrap_call(expr),
        V2Stmt::Let { name, init, .. } if name == "_" => unwrap_call(init),
        V2Stmt::If { cond, .. } => unwrap_call(cond),
        V2Stmt::Return {
            value: Some(val), ..
        } => unwrap_call(val),
        _ => None,
    }
}

/// Evaluates a tiny constant integer expression (`123`, `-5`, `0x10`) for `manage_inventory` op/flags.
pub(super) fn eval_lit_i64(e: &V2Expr) -> Option<i64> {
    match e {
        V2Expr::Int(_, v) => Some(*v),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => eval_lit_i64(inner).map(|v| -v),
        _ => None,
    }
}

/// Collects the maximal contiguous temp-assignment prefix ending immediately before `stmts[call_idx]`
/// such that all temp indices are distinct and no later RHS reads an earlier-written temp in the
/// prefix. Returned in statement order `(stmt_idx, temp_k, rhs_text, rhs_expr)`.
pub(super) fn trailing_temp_prefix<'a>(
    idx: &SourceIndex,
    stmts: &'a [V2Stmt],
    call_idx: usize,
) -> Vec<(usize, u8, String, &'a V2Expr)> {
    let mut rev: Vec<(usize, u8, String, &'a V2Expr)> = Vec::new();
    let mut seen_mask = 0u8;
    let mut j = call_idx;
    while j > 0 && rev.len() < 8 {
        j -= 1;
        let Some((k, rhs_text, _)) = idx.temp_set(&stmts[j]) else {
            break;
        };
        let V2Stmt::Assign { value, .. } = &stmts[j] else {
            break;
        };
        if seen_mask & (1u8 << k) != 0 {
            break;
        }
        // Check that no LATER statement already in `rev` reads `temp[k]`.
        if rev
            .iter()
            .any(|(_, _, _, later_expr)| expr_temp_read_mask(later_expr) & (1u8 << k) != 0)
        {
            break;
        }
        seen_mask |= 1u8 << k;
        rev.push((j, k, rhs_text, value));
    }
    rev.reverse();
    rev
}

/// Filters out overlapping rewrites (keeping earlier non-overlapping ones).
pub(super) fn non_overlapping(mut rewrites: Vec<TextRewrite>) -> Vec<TextRewrite> {
    rewrites.retain(|r| r.range.start <= r.range.end);
    rewrites.sort_by_key(|r| (r.range.start, r.range.end));
    let mut out: Vec<TextRewrite> = Vec::with_capacity(rewrites.len());
    for r in rewrites {
        if let Some(prev) = out.last()
            && (r.range.start < prev.range.end
                || (prev.range.is_empty() && r.range.start == prev.range.start))
        {
            continue;
        }
        out.push(r);
    }
    out
}
