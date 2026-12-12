//! Control-flow facts: divergence, loop exits, returns, `?` through loops, callee names, helper-cell preservation and constant booleans.

use super::*;

pub(in crate::v2::lower) fn stmts_unconditionally_diverge(
    stmts: &[V2Stmt],
    env: &ObjectEnv<'_>,
    owner_module: &str,
    allow_local: bool,
) -> bool {
    stmts_diverge_with(stmts, &|scrutinee, arms| {
        match_is_exhaustive(scrutinee, arms, env, owner_module, allow_local)
    })
}

/// [`stmts_unconditionally_diverge`] where `exhaustive` tells whether a `match` covers every
/// value of its scrutinee.
pub(crate) fn stmts_diverge_with(
    stmts: &[V2Stmt],
    exhaustive: &dyn Fn(&V2Expr, &[MatchArm]) -> bool,
) -> bool {
    match stmts.last() {
        Some(
            V2Stmt::Return { .. }
            | V2Stmt::ReturnError { .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. },
        ) => true,
        Some(
            V2Stmt::If {
                then_body,
                else_body,
                ..
            }
            | V2Stmt::IfLetSome {
                then_body,
                else_body,
                ..
            },
        ) => {
            !else_body.is_empty()
                && stmts_diverge_with(then_body, exhaustive)
                && stmts_diverge_with(else_body, exhaustive)
        }
        Some(V2Stmt::Match {
            scrutinee, arms, ..
        }) => {
            !arms.is_empty()
                && exhaustive(scrutinee, arms)
                && arms.iter().all(|a| stmts_diverge_with(&a.body, exhaustive))
        }
        // The `else` of `let Some(g) = m.try_lock() else { .. }` diverges, and `?` takes the
        // error exit: the guard's scope decides. An `if let` also runs its `else` arm.
        Some(V2Stmt::Guard { init, body, .. }) => {
            stmts_diverge_with(body, exhaustive)
                && match init {
                    GuardInit::TryLock {
                        on_locked: OnLocked::IfLet(alt),
                        ..
                    } => !alt.is_empty() && stmts_diverge_with(alt, exhaustive),
                    _ => true,
                }
        }
        // A `cancel_on_abort` loop leaves (with a `break`) when the interaction is cancelled.
        Some(V2Stmt::While {
            cond: V2Expr::Bool(_, true),
            cancel_on_abort: false,
            body,
            label,
            ..
        }) => !loop_body_breaks(body, label.as_deref()),
        // A `let` chain with an `else` ([`crate::v2::ast::let_chain_label`]): a failed link
        // falls to the `else` statements after the nest, and a then-body that does not
        // diverge leaves by the chain's own `break`.
        Some(V2Stmt::Block {
            label,
            body,
            is_unsafe: false,
            ..
        }) if crate::v2::ast::is_let_chain_label(label) => {
            stmts_diverge_with(body, exhaustive)
                && !crate::v2::analysis::flow::jumps_to(body, label)
        }
        _ => false,
    }
}

/// [`jumps_out_by_label`], where a `continue` naming `own` (the label of the loop whose body
/// `stmts` is) stays in that loop.
pub(super) fn jumps_out_by_label_except(stmts: &[V2Stmt], own: Option<&str>) -> bool {
    fn walk<'s>(stmts: &'s [V2Stmt], inner: &mut Vec<&'s str>, own: Option<&str>) -> bool {
        stmts.iter().any(|s| {
            let own_label = match s {
                V2Stmt::Break { label: Some(l), .. } => return !inner.contains(&l.as_str()),
                V2Stmt::Continue { label: Some(l), .. } => {
                    return !inner.contains(&l.as_str()) && own != Some(l.as_str());
                }
                V2Stmt::Block { label, .. } => Some(label.as_str()),
                V2Stmt::While { label, .. } | V2Stmt::ForEach { label, .. } => label.as_deref(),
                _ => None,
            };
            inner.extend(own_label);
            let out = crate::v2::lower::specialize::stmt_bodies(s)
                .into_iter()
                .any(|b| walk(b, inner, own));
            if own_label.is_some() {
                inner.pop();
            }
            out
        })
    }
    walk(stmts, &mut Vec::new(), own)
}

pub(super) fn loop_body_breaks_unlabelled(stmts: &[V2Stmt]) -> bool {
    let loop_body_breaks = loop_body_breaks_unlabelled;
    stmts.iter().any(|s| match s {
        V2Stmt::Break { label: None, .. } => true,
        V2Stmt::Block { body, .. } => loop_body_breaks(body),
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => loop_body_breaks(then_body) || loop_body_breaks(else_body),
        V2Stmt::Match { arms, .. } => arms.iter().any(|a| loop_body_breaks(&a.body)),
        V2Stmt::Guard { .. } => crate::v2::lower::specialize::stmt_bodies(s)
            .into_iter()
            .any(loop_body_breaks),
        V2Stmt::LetSome { else_body, .. } => loop_body_breaks(else_body),
        V2Stmt::ForEach { else_body, .. } => else_body.as_deref().is_some_and(loop_body_breaks),
        V2Stmt::Let { init, .. } => init_blocks(init).into_iter().any(loop_body_breaks),
        _ => false,
    })
}

/// Whether `stmts` may `break` or `continue` the loop they sit in (nested loops own their
/// unlabelled jumps), or leave through a labelled jump from any depth.
pub(crate) fn stmts_exit_loop(stmts: &[V2Stmt]) -> bool {
    jumps_out_by_label(stmts) || stmts_exit_loop_unlabelled(stmts)
}

pub(crate) fn stmts_exit_loop_unlabelled(stmts: &[V2Stmt]) -> bool {
    let stmts_exit_loop = stmts_exit_loop_unlabelled;
    stmts.iter().any(|s| match s {
        V2Stmt::Break { label: None, .. } | V2Stmt::Continue { label: None, .. } => true,
        V2Stmt::Block { body, .. } => stmts_exit_loop(body),
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => stmts_exit_loop(then_body) || stmts_exit_loop(else_body),
        V2Stmt::Match { arms, .. } => arms.iter().any(|a| stmts_exit_loop(&a.body)),
        V2Stmt::Guard { .. } => crate::v2::lower::specialize::stmt_bodies(s)
            .into_iter()
            .any(stmts_exit_loop),
        V2Stmt::LetSome { else_body, .. } => stmts_exit_loop(else_body),
        V2Stmt::ForEach { else_body, .. } => else_body.as_deref().is_some_and(stmts_exit_loop),
        V2Stmt::RawAir { code, .. } => {
            crate::v2::lower::raw_facts::raw_facts(code, None).exits_enclosing_loop()
        }
        V2Stmt::Let { init, .. } => init_blocks(init).into_iter().any(stmts_exit_loop),
        _ => false,
    })
}

/// Whether a `raw { }` block in `stmts` (a loop's body) depends on where the loop's nodes
/// sit: it may `continue` the loop (`in_nested`: false, outside the loops nested in it), which
/// jumps to its test, or it names a node by number (`-> true: 4`) at any depth.
pub(in crate::v2::lower) fn stmts_raw_pin_loop_layout(stmts: &[V2Stmt], in_nested: bool) -> bool {
    let pins = |b: &[V2Stmt]| stmts_raw_pin_loop_layout(b, in_nested);
    stmts.iter().any(|s| match s {
        V2Stmt::Block { body, .. } => pins(body),
        V2Stmt::Guard { .. } => crate::v2::lower::specialize::stmt_bodies(s)
            .into_iter()
            .any(pins),
        V2Stmt::While { body, .. } => stmts_raw_pin_loop_layout(body, true),
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => pins(then_body) || pins(else_body),
        V2Stmt::Match { arms, .. } => arms.iter().any(|a| pins(&a.body)),
        V2Stmt::LetSome { else_body, .. } => pins(else_body),
        V2Stmt::ForEach {
            body, else_body, ..
        } => stmts_raw_pin_loop_layout(body, true) || else_body.as_deref().is_some_and(pins),
        V2Stmt::RawAir { code, .. } => {
            let facts = crate::v2::lower::raw_facts::raw_facts(code, None);
            facts.positional_target || (!in_nested && facts.continues_enclosing_loop)
        }
        // A `let` initializer's closure (an iterator combinator's test) holds a body too.
        V2Stmt::Let { init, .. } => {
            init_blocks(init).into_iter().any(pins)
                || crate::v2::lower::specialize::closure_bodies(init)
                    .into_iter()
                    .any(|b| stmts_raw_pin_loop_layout(b, true))
        }
        V2Stmt::Expr { expr, .. } => crate::v2::lower::specialize::closure_bodies(expr)
            .into_iter()
            .any(|b| stmts_raw_pin_loop_layout(b, true)),
        _ => false,
    })
}

pub(in crate::v2::lower) fn stmts_have_return(stmts: &[V2Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        // The error exit counts too, as it always has (a helper with `panic!()` or `?` in
        // its prefix keeps the return-flag form).
        V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } => true,
        V2Stmt::Block { body, .. } | V2Stmt::While { body, .. } => stmts_have_return(body),
        // `?` on `try_lock()` takes the error exit, as `?` on a call does.
        V2Stmt::Guard {
            init:
                GuardInit::TryLock {
                    on_locked: OnLocked::Try,
                    ..
                },
            ..
        } => true,
        V2Stmt::Guard { .. } => crate::v2::lower::specialize::stmt_bodies(s)
            .into_iter()
            .any(stmts_have_return),
        V2Stmt::Expr { expr, .. } => crate::v2::lower::specialize::closure_bodies(expr)
            .into_iter()
            .any(stmts_have_return),
        V2Stmt::ForEach {
            body, else_body, ..
        } => stmts_have_return(body) || else_body.as_deref().is_some_and(stmts_have_return),
        V2Stmt::LetSome { else_body, .. } => stmts_have_return(else_body),
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => stmts_have_return(then_body) || stmts_have_return(else_body),
        V2Stmt::Match { arms, .. } => arms.iter().any(|a| stmts_have_return(&a.body)),
        V2Stmt::Let { init, .. } => {
            init_blocks(init).into_iter().any(stmts_have_return)
                || crate::v2::lower::specialize::closure_bodies(init)
                    .into_iter()
                    .any(stmts_have_return)
        }
        _ => false,
    })
}

/// A helper's relative `break` reaches its wrapper directly unless a return is nested
/// inside one of the helper's own loops, including the loop for animation events.
pub(in crate::v2::lower) fn stmts_return_through_loop(stmts: &[V2Stmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        V2Stmt::While { body, .. } => stmts_have_return(body),
        V2Stmt::Expr { expr, .. } => crate::v2::lower::specialize::closure_bodies(expr)
            .into_iter()
            .any(stmts_have_return),
        // The exhaustion block is lowered inside the iterator's loop, so a return there leaves
        // a loop too.
        V2Stmt::ForEach {
            body, else_body, ..
        } => stmts_have_return(body) || else_body.as_deref().is_some_and(stmts_have_return),
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => stmts_return_through_loop(then_body) || stmts_return_through_loop(else_body),
        V2Stmt::Match { arms, .. } => arms.iter().any(|a| stmts_return_through_loop(&a.body)),
        V2Stmt::Block { body, .. } => stmts_return_through_loop(body),
        V2Stmt::Guard { .. } => crate::v2::lower::specialize::stmt_bodies(stmt)
            .into_iter()
            .any(stmts_return_through_loop),
        V2Stmt::LetSome { else_body, .. } => stmts_return_through_loop(else_body),
        V2Stmt::Let { init, .. } => {
            init_blocks(init).into_iter().any(stmts_return_through_loop)
                || crate::v2::lower::specialize::closure_bodies(init)
                    .into_iter()
                    .any(stmts_have_return)
        }
        _ => false,
    })
}

/// Whether `stmts` hold a `?` (not `assert!`), nested bodies, blocks and closures included.
/// Inside an `-> Option<T>` helper each one is a return (`None`), which
/// [`stmts_have_return`] does not count: elsewhere `?` takes the tree's error exit.
pub(in crate::v2::lower) fn stmts_have_question_mark(stmts: &[V2Stmt]) -> bool {
    stmts.iter().any(|s| {
        crate::v2::lower::specialize::stmt_exprs(s)
            .into_iter()
            .any(|e| expr_question_marks(e).0)
            || crate::v2::lower::specialize::stmt_bodies(s)
                .into_iter()
                .any(stmts_have_question_mark)
    })
}

/// `(any '?', any '?' in a closure)` of `e`: a closure (an iterator combinator's test) is
/// lowered inside its iterator's loop.
fn expr_question_marks(e: &V2Expr) -> (bool, bool) {
    let mut any = false;
    let mut in_closure = false;
    crate::v2::lower::specialize::visit_expr(e, &mut |x| match x {
        V2Expr::Try { assert: false, .. } => any = true,
        V2Expr::Block { body, .. } => any |= stmts_have_question_mark(body),
        V2Expr::Closure { body, .. } => {
            let q = stmts_have_question_mark(body);
            any |= q;
            in_closure |= q;
        }
        _ => {}
    });
    (any, in_closure)
}

/// Whether a `?` (not `assert!`) in `stmts` sits inside a loop (a `while`, a `for`, its
/// exhaustion block, a combinator's closure): in an `-> Option<T>` helper its `None` return
/// then leaves the loop, as [`stmts_return_through_loop`] says of a `return`.
pub(in crate::v2::lower) fn stmts_question_mark_through_loop(stmts: &[V2Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        // A loop's own condition and iterator run inside its loop, too.
        V2Stmt::While { .. } | V2Stmt::ForEach { .. } => {
            crate::v2::lower::specialize::stmt_exprs(s)
                .into_iter()
                .any(|e| expr_question_marks(e).0)
                || crate::v2::lower::specialize::stmt_bodies(s)
                    .into_iter()
                    .any(stmts_have_question_mark)
        }
        _ => {
            crate::v2::lower::specialize::stmt_exprs(s)
                .into_iter()
                .any(|e| expr_question_marks(e).1 || expr_blocks_through_loop(e))
                || crate::v2::lower::specialize::stmt_bodies(s)
                    .into_iter()
                    .any(stmts_question_mark_through_loop)
        }
    })
}

/// Whether a diverging block arm inside `e` holds a `?` inside a loop.
fn expr_blocks_through_loop(e: &V2Expr) -> bool {
    let mut found = false;
    crate::v2::lower::specialize::visit_expr(e, &mut |x| {
        if let V2Expr::Block { body, .. } = x {
            found |= stmts_question_mark_through_loop(body);
        }
    });
    found
}

/// Expressions whose evaluation cannot modify a forwarded temp, parameter, or own attribute.
/// The names of the functions `stmts` call (with a plain name), nested statements included.
pub(in crate::v2::lower) fn collect_callee_names(stmts: &[V2Stmt], out: &mut Vec<String>) {
    for s in stmts {
        for e in crate::v2::lower::specialize::stmt_exprs(s) {
            crate::v2::lower::specialize::visit_expr(e, &mut |x| match x {
                V2Expr::Call { callee, .. } => {
                    if let V2Expr::Ident(_, name) = callee.as_ref() {
                        out.push(name.clone());
                    }
                }
                V2Expr::MethodCall {
                    receiver, method, ..
                } => {
                    if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self") {
                        out.push(method.clone());
                    }
                }
                _ => {}
            });
        }
        for body in crate::v2::lower::specialize::stmt_bodies(s) {
            collect_callee_names(body, out);
        }
    }
}

pub(in crate::v2::lower) fn helper_expr_has_no_writes(expr: &V2Expr) -> bool {
    match expr {
        V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Path(..)
        | V2Expr::Ident(..) => true,
        V2Expr::Unary { inner, .. } | V2Expr::Unsafe { inner, .. } => {
            helper_expr_has_no_writes(inner)
        }
        V2Expr::Binary { lhs, rhs, .. } => {
            helper_expr_has_no_writes(lhs) && helper_expr_has_no_writes(rhs)
        }
        V2Expr::Field { base, .. } => matches!(base.as_ref(), V2Expr::Ident(..)),
        V2Expr::Index { base, index, .. } => {
            let simple_base = match base.as_ref() {
                V2Expr::Ident(..) => true,
                V2Expr::Field { base, field, .. } => {
                    matches!(base.as_ref(), V2Expr::Ident(..)) && field != "sprite_flags"
                }
                _ => false,
            };
            simple_base && helper_expr_has_no_writes(index)
        }
        _ => false,
    }
}

pub(in crate::v2::lower) fn stmts_preserve_helper_cell(
    stmts: &[V2Stmt],
    cell: HelperCell,
    self_states: Option<&BTreeMap<String, ResolvedState>>,
) -> bool {
    let preserves = |body: &[V2Stmt]| stmts_preserve_helper_cell(body, cell, self_states);
    let expr_ok = helper_expr_has_no_writes;
    stmts.iter().all(|stmt| match stmt {
        V2Stmt::Let { init, .. } => expr_ok(init),
        V2Stmt::Assign { target, value, .. } => {
            let disjoint = match target {
                // A pure helper writes only its own locals, never the cursor.
                V2Expr::Ident(_, name) if cell == HelperCell::Pure => name != "stack_obj",
                _ if cell == HelperCell::Pure => false,
                // Bare identifiers in helper scope name local bindings or `stack_obj`.
                V2Expr::Ident(..) => true,
                V2Expr::Field { base, field, .. } => match cell {
                    HelperCell::OwnAttr(i) => {
                        matches!(base.as_ref(), V2Expr::Ident(_, name) if name == "self")
                            && self_states
                                .and_then(|s| s.get(field))
                                .is_some_and(|s| s.attr_index != i as usize)
                    }
                    _ => expr_ok(target),
                },
                V2Expr::Index { base, index, .. } => match base.as_ref() {
                    V2Expr::Ident(_, name) if name == "temp" || name == "param" => {
                        match (name.as_str(), cell) {
                            ("temp", HelperCell::Temp(i)) | ("param", HelperCell::Param(i)) => {
                                matches!(index.as_ref(), V2Expr::Int(_, n) if *n != i64::from(i))
                            }
                            _ => expr_ok(index),
                        }
                    }
                    V2Expr::Field { base, field, .. } => match cell {
                        HelperCell::OwnAttr(i) => {
                            self_states.is_some()
                                && field == "attr"
                                && matches!(base.as_ref(), V2Expr::Ident(_, name) if name == "self")
                                && matches!(index.as_ref(), V2Expr::Int(_, n) if *n != i64::from(i))
                        }
                        _ => expr_ok(target),
                    },
                    _ => false,
                },
                _ => false,
            };
            disjoint && expr_ok(value)
        }
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => expr_ok(cond) && preserves(then_body) && preserves(else_body),
        V2Stmt::While { cond, body, .. } => expr_ok(cond) && preserves(body),
        V2Stmt::ForEach {
            iter: ForEachIter::Range {
                start, end, temp, ..
            },
            body,
            ..
        } => {
            let temp_ok = match (temp, cell) {
                (Some(_), HelperCell::Pure) => false,
                (Some(t), HelperCell::Temp(i)) => i16::from(*t) != i,
                _ => true,
            };
            temp_ok && expr_ok(start) && expr_ok(end) && preserves(body)
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => expr_ok(scrutinee) && arms.iter().all(|a| preserves(&a.body)),
        V2Stmt::Block { body, .. } => preserves(body),
        V2Stmt::Return { value, .. } => value.as_ref().is_none_or(expr_ok),
        // A `#[param(n)]` name is the frame's argument word, not a helper local: a helper that
        // names the cell's word (or any word, for a pure helper) may write it through the
        // name, so it is not taken to preserve it.
        V2Stmt::LetUninit { param: Some(n), .. } => match cell {
            HelperCell::Pure => false,
            HelperCell::Param(i) => i16::from(*n) != i,
            _ => true,
        },
        V2Stmt::Break { .. }
        | V2Stmt::Continue { .. }
        | V2Stmt::ReturnError { .. }
        | V2Stmt::LetUninit { .. } => true,
        _ => false,
    })
}

/// Evaluates a pure boolean literal expression (`true`, `false`, `!`, short-circuit `&&`/`||`).
pub(crate) fn pure_const_bool_lit(expr: &V2Expr) -> Option<bool> {
    match expr {
        V2Expr::Bool(_, b) => Some(*b),
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => pure_const_bool_lit(inner).map(|b| !b),
        V2Expr::Binary {
            op: V2BinOp::And,
            lhs,
            rhs,
            ..
        } => match pure_const_bool_lit(lhs) {
            Some(false) => Some(false),
            Some(true) => pure_const_bool_lit(rhs),
            None => None,
        },
        V2Expr::Binary {
            op: V2BinOp::Or,
            lhs,
            rhs,
            ..
        } => match pure_const_bool_lit(lhs) {
            Some(true) => Some(true),
            Some(false) => pure_const_bool_lit(rhs),
            None => None,
        },
        _ => None,
    }
}

pub(in crate::v2::lower) fn stmts_always_return(
    stmts: &[V2Stmt],
    env: &ObjectEnv<'_>,
    owner_module: &str,
    allow_local: bool,
) -> bool {
    for stmt in stmts {
        match stmt {
            V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } => return true,
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => match pure_const_bool_lit(cond) {
                Some(true) => {
                    if stmts_always_return(then_body, env, owner_module, allow_local) {
                        return true;
                    }
                }
                Some(false) => {
                    if !else_body.is_empty()
                        && stmts_always_return(else_body, env, owner_module, allow_local)
                    {
                        return true;
                    }
                }
                None => {
                    if !else_body.is_empty()
                        && stmts_always_return(then_body, env, owner_module, allow_local)
                        && stmts_always_return(else_body, env, owner_module, allow_local)
                    {
                        return true;
                    }
                }
            },
            V2Stmt::IfLetSome {
                then_body,
                else_body,
                ..
            } => {
                if !else_body.is_empty()
                    && stmts_always_return(then_body, env, owner_module, allow_local)
                    && stmts_always_return(else_body, env, owner_module, allow_local)
                {
                    return true;
                }
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                if !arms.is_empty()
                    && match_is_exhaustive(scrutinee, arms, env, owner_module, allow_local)
                    && arms
                        .iter()
                        .all(|a| stmts_always_return(&a.body, env, owner_module, allow_local))
                {
                    return true;
                }
            }
            // When the mutex is held, `let .. else` runs its diverging `else`, `?` takes the
            // error exit and `if let` its `else` arm; when free, the guard's scope runs.
            V2Stmt::Guard { init, body, .. }
                if stmts_always_return(body, env, owner_module, allow_local)
                    && match init {
                        GuardInit::TryLock {
                            on_locked: OnLocked::Else(alt) | OnLocked::IfLet(alt),
                            ..
                        } => stmts_always_return(alt, env, owner_module, allow_local),
                        GuardInit::TryLock { .. } | GuardInit::OnDrop { .. } => true,
                    } =>
            {
                return true;
            }
            // A `break 'b;` (from any depth) goes on after the block, so a block always
            // returns only if its body does and nothing in it names its label.
            V2Stmt::Block { label, body, .. }
                if !crate::v2::lower::scope::stmts_jump_to_label(body, label)
                    && stmts_always_return(body, env, owner_module, allow_local) =>
            {
                return true;
            }
            V2Stmt::ForEach {
                body,
                else_body: Some(else_body),
                ..
            } if !stmts_exit_loop(body)
                && stmts_always_return(else_body, env, owner_module, allow_local) =>
            {
                return true;
            }
            // `loop { }` / `while true { }` without a `break` (or a cancel exit) never falls
            // through.
            V2Stmt::While {
                cond: V2Expr::Bool(_, true),
                cancel_on_abort: false,
                body,
                label,
                ..
            } if !loop_body_breaks(body, label.as_deref()) => return true,
            _ => {}
        }
    }
    false
}
