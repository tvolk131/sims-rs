//! Syntactic facts about AST statements and expressions: mutation/borrow of an identifier,
//! divergence, loop exits, returns, helper-cell preservation and `stack_obj` clobbering.

use super::specialize::init_blocks;
use super::*;

/// `obj.run_functional[_with_icon](..)` or `!obj.run_functional[_with_icon](..)` without type
/// arguments, as `(negated, receiver, args, span, change_icon)`.
pub(super) fn run_functional_test(
    expr: &V2Expr,
) -> Option<(bool, &V2Expr, &[CallArg], Span, bool)> {
    let (negated, inner) = match expr {
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => (true, inner.as_ref()),
        e => (false, e),
    };
    match inner {
        V2Expr::MethodCall {
            span,
            receiver,
            method,
            type_args,
            args,
        } if matches!(
            method.as_str(),
            "run_functional" | "run_functional_with_icon"
        ) && type_args.is_empty() =>
        {
            Some((
                negated,
                receiver.as_ref(),
                args.as_slice(),
                *span,
                method == "run_functional_with_icon",
            ))
        }
        _ => None,
    }
}

/// An integer literal, possibly under unary minus (no names, so nothing tunable).
pub(super) fn is_int_literal_expr(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => is_int_literal_expr(inner),
        _ => false,
    }
}

/// Legacy list of bare call builtins whose arguments can name a local without `&mut` (now empty;
/// all out-parameters use `&mut var` and noun-builder local-slot modifiers are checked via
/// [`extract_builder_chain`]).
pub(super) const LOCAL_WRITING_BUILTINS: &[&str] = &[];

pub fn stmts_mutate_or_borrow_ident(stmts: &[V2Stmt], target_name: &str) -> bool {
    stmts_mutate_or_borrow_ident_in(stmts, target_name, LOCAL_WRITING_BUILTINS)
}

pub(super) fn stmts_mutate_or_borrow_ident_in(
    stmts: &[V2Stmt],
    target_name: &str,
    w: &[&str],
) -> bool {
    stmts.iter().any(|s| match s {
        V2Stmt::Let { init, .. } => {
            s.binds(target_name) || expr_borrows_ident_in(init, target_name, w)
        }
        V2Stmt::LetSome {
            init, else_body, ..
        } => {
            s.binds(target_name)
                || expr_borrows_ident_in(init, target_name, w)
                || stmts_mutate_or_borrow_ident_in(else_body, target_name, w)
        }
        V2Stmt::IfLetSome {
            init,
            then_body,
            else_body,
            ..
        } => {
            s.binds(target_name)
                || expr_borrows_ident_in(init, target_name, w)
                || stmts_mutate_or_borrow_ident_in(then_body, target_name, w)
                || stmts_mutate_or_borrow_ident_in(else_body, target_name, w)
        }
        V2Stmt::Assign { target, value, .. } => {
            matches!(target, V2Expr::Ident(_, n) if n == target_name)
                || expr_borrows_ident_in(target, target_name, w)
                || expr_borrows_ident_in(value, target_name, w)
        }
        V2Stmt::Block { body, .. } => stmts_mutate_or_borrow_ident_in(body, target_name, w),
        V2Stmt::Guard { init, body, .. } => {
            init.exprs()
                .into_iter()
                .any(|e| expr_borrows_ident_in(e, target_name, w))
                || init
                    .bodies()
                    .into_iter()
                    .chain(std::iter::once(body.as_slice()))
                    .any(|b| stmts_mutate_or_borrow_ident_in(b, target_name, w))
        }
        V2Stmt::While { cond, body, .. } => {
            expr_borrows_ident_in(cond, target_name, w)
                || stmts_mutate_or_borrow_ident_in(body, target_name, w)
        }
        V2Stmt::ForEach {
            binding,
            iter,
            body,
            else_body,
            ..
        } => {
            binding == target_name
                || iter
                    .exprs()
                    .into_iter()
                    .any(|e| expr_borrows_ident_in(e, target_name, w))
                || stmts_mutate_or_borrow_ident_in(body, target_name, w)
                || else_body
                    .as_deref()
                    .is_some_and(|body| stmts_mutate_or_borrow_ident_in(body, target_name, w))
        }
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_borrows_ident_in(cond, target_name, w)
                || stmts_mutate_or_borrow_ident_in(then_body, target_name, w)
                || stmts_mutate_or_borrow_ident_in(else_body, target_name, w)
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr_borrows_ident_in(scrutinee, target_name, w)
                || arms
                    .iter()
                    .any(|a| stmts_mutate_or_borrow_ident_in(&a.body, target_name, w))
        }
        V2Stmt::Return { value: Some(e), .. } | V2Stmt::Expr { expr: e, .. } => {
            expr_borrows_ident_in(e, target_name, w)
        }
        V2Stmt::LetUninit { name, .. } => name == target_name,
        V2Stmt::Break { .. }
        | V2Stmt::Continue { .. }
        | V2Stmt::Return { value: None, .. }
        | V2Stmt::ReturnError { .. }
        | V2Stmt::Release { .. }
        | V2Stmt::RawAir { .. } => false,
    })
}

/// [`stmts_mutate_or_borrow_ident_in`], shadow-aware: a `let` (or `let Some`) of `name` ends
/// the search after its initializer, and a `for` / `if let` binding of `name` hides it in the
/// body it binds; inner blocks end their own shadowing.
pub(super) fn stmts_write_unshadowed(stmts: &[V2Stmt], name: &str, w: &[&str]) -> bool {
    let reads = |e: &V2Expr| expr_writes_unshadowed(e, name, w);
    let inner = |b: &[V2Stmt]| stmts_write_unshadowed(b, name, w);
    for s in stmts {
        let writes = match s {
            V2Stmt::Let { init, .. } if s.binds(name) => return reads(init),
            V2Stmt::LetUninit { name: n, .. } if n == name => return false,
            V2Stmt::LetSome {
                init, else_body, ..
            } if s.binds(name) => return reads(init) || inner(else_body),
            V2Stmt::LetSome {
                init, else_body, ..
            } => reads(init) || inner(else_body),
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => reads(init) || (!s.binds(name) && inner(then_body)) || inner(else_body),
            V2Stmt::ForEach {
                binding,
                iter,
                body,
                else_body,
                ..
            } => {
                iter.exprs().into_iter().any(reads)
                    || (binding != name && inner(body))
                    || else_body.as_deref().is_some_and(inner)
            }
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => reads(cond) || inner(then_body) || inner(else_body),
            V2Stmt::While { cond, body, .. } => reads(cond) || inner(body),
            V2Stmt::Block { body, .. } => inner(body),
            // A guard's name is never a value, so it shadows nothing anyone reads.
            V2Stmt::Guard { init, body, .. } => {
                init.exprs().into_iter().any(reads)
                    || init.bodies().into_iter().any(inner)
                    || inner(body)
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => reads(scrutinee) || arms.iter().any(|a| inner(&a.body)),
            V2Stmt::Let { init, .. } => reads(init),
            V2Stmt::Assign { target, value, .. } => {
                matches!(target, V2Expr::Ident(_, n) if n == name) || reads(target) || reads(value)
            }
            V2Stmt::Return { value: Some(e), .. } | V2Stmt::Expr { expr: e, .. } => reads(e),
            V2Stmt::LetUninit { .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. }
            | V2Stmt::Return { value: None, .. }
            | V2Stmt::ReturnError { .. }
            | V2Stmt::Release { .. }
            | V2Stmt::RawAir { .. } => false,
        };
        if writes {
            return true;
        }
    }
    false
}

/// [`expr_borrows_ident_in`], shadow-aware in the statement scopes `e` holds: a closure whose
/// parameter is `name` hides it, and a value block's statements are read by
/// [`stmts_write_unshadowed`].
pub(super) fn expr_writes_unshadowed(e: &V2Expr, name: &str, w: &[&str]) -> bool {
    match e {
        V2Expr::Closure { param, body, .. } => {
            param != name && stmts_write_unshadowed(body, name, w)
        }
        V2Expr::Block { body, .. } => stmts_write_unshadowed(body, name, w),
        _ => {
            let mut own = e.clone();
            let mut scopes = Vec::new();
            strip_scopes(&mut own, &mut scopes);
            expr_borrows_ident_in(&own, name, w)
                || scopes.iter().any(|s| expr_writes_unshadowed(s, name, w))
        }
    }
}

/// `e` with each closure and value block it holds (outside other ones) moved into `out`, an
/// integer in its place.
pub(super) fn strip_scopes(e: &mut V2Expr, out: &mut Vec<V2Expr>) {
    match e {
        V2Expr::Closure { span, .. } | V2Expr::Block { span, .. } => {
            let at = *span;
            out.push(std::mem::replace(e, V2Expr::Int(at, 0)));
        }
        V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Ident(..)
        | V2Expr::Path(..) => {}
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
            for i in items {
                strip_scopes(i, out);
            }
        }
        V2Expr::Field { base, .. } => strip_scopes(base, out),
        V2Expr::Index { base, index, .. } => {
            strip_scopes(base, out);
            strip_scopes(index, out);
        }
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::Try { inner, .. } => strip_scopes(inner, out),
        V2Expr::Binary { lhs, rhs, .. } => {
            strip_scopes(lhs, out);
            strip_scopes(rhs, out);
        }
        V2Expr::Call { callee, args, .. } => {
            strip_scopes(callee, out);
            for a in args {
                strip_scopes(&mut a.value, out);
            }
        }
        V2Expr::MethodCall { receiver, args, .. } => {
            strip_scopes(receiver, out);
            for a in args {
                strip_scopes(&mut a.value, out);
            }
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            strip_scopes(scrutinee, out);
            for arm in arms {
                strip_scopes(&mut arm.value, out);
            }
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            strip_scopes(cond, out);
            strip_scopes(then_value, out);
            strip_scopes(else_value, out);
        }
    }
}

/// Whether a call to a builtin names `target_name` as a local it may write without `&mut`.
/// (Now always `false`: all mutable out-parameters use `&mut var`, and builder local-slot
/// modifiers are handled in `expr_borrows_ident_in`.)
pub(super) fn builtin_args_write_ident(
    _fname: &str,
    _args: &[CallArg],
    _target_name: &str,
    _builtins: &[&str],
) -> bool {
    false
}

pub(super) fn expr_borrows_ident_in(expr: &V2Expr, target_name: &str, w: &[&str]) -> bool {
    match expr {
        V2Expr::MutRef { inner, .. } => {
            matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == target_name)
                || expr_borrows_ident_in(inner, target_name, w)
        }
        V2Expr::Field { base, .. }
        | V2Expr::Deref { inner: base, .. }
        | V2Expr::Unary { inner: base, .. }
        | V2Expr::Unsafe { inner: base, .. }
        | V2Expr::Try { inner: base, .. } => expr_borrows_ident_in(base, target_name, w),
        V2Expr::Index { base, index, .. } => {
            expr_borrows_ident_in(base, target_name, w)
                || expr_borrows_ident_in(index, target_name, w)
        }
        V2Expr::Binary { lhs, rhs, .. } => {
            expr_borrows_ident_in(lhs, target_name, w) || expr_borrows_ident_in(rhs, target_name, w)
        }
        V2Expr::Tuple(_, elems) | V2Expr::Array(_, elems) => elems
            .iter()
            .any(|e| expr_borrows_ident_in(e, target_name, w)),
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_borrows_ident_in(scrutinee, target_name, w)
                || arms
                    .iter()
                    .any(|a| expr_borrows_ident_in(&a.value, target_name, w))
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => [cond, then_value, else_value]
            .iter()
            .any(|e| expr_borrows_ident_in(e, target_name, w)),
        V2Expr::Call { callee, args, .. } => {
            expr_borrows_ident_in(callee, target_name, w)
                || matches!(callee.as_ref(), V2Expr::Ident(_, f) if builtin_args_write_ident(f, args, target_name, w))
                || args
                    .iter()
                    .any(|a| expr_borrows_ident_in(&a.value, target_name, w))
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            let builder_local_slot = extract_builder_chain(expr).is_some_and(|chain| {
                chain.modifiers.iter().any(|&(m, margs, _, _)| {
                    matches!(m, "local" | "icon")
                        && margs
                            .iter()
                            .any(|a| matches!(&a.value, V2Expr::Ident(_, n) if n == target_name))
                })
            });
            builder_local_slot
                || (matches!(method.as_str(), "set" | "clear" | "set_all" | "clear_all")
                    && matches!(receiver.as_ref(), V2Expr::Ident(_, n) if n == target_name))
                || expr_borrows_ident_in(receiver, target_name, w)
                || args
                    .iter()
                    .any(|a| expr_borrows_ident_in(&a.value, target_name, w))
        }
        V2Expr::Block { body, .. } => stmts_mutate_or_borrow_ident_in(body, target_name, w),
        V2Expr::Closure { param, body, .. } => {
            param == target_name || stmts_mutate_or_borrow_ident_in(body, target_name, w)
        }
        V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Ident(..)
        | V2Expr::Path(..) => false,
    }
}

pub(super) fn stmts_unconditionally_diverge(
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

/// Whether a `break` in `stmts` exits the loop whose body `stmts` is (breaks inside nested loops,
/// including an `animate` event handler, exit those instead), or a labelled jump leaves it from
/// any depth ([`jumps_out_by_label`]). `label` is the loop's own label: a `continue` naming it
/// stays in the loop.
pub(super) fn loop_body_breaks(stmts: &[V2Stmt], label: Option<&str>) -> bool {
    jumps_out_by_label_except(stmts, label) || loop_body_breaks_unlabelled(stmts)
}

/// Whether some `break 'l` / `continue 'l` in `stmts`, at any depth (nested loops included),
/// names a label no loop or block within `stmts` carries: it leaves `stmts` from wherever it
/// sits. (Labels are unique along a nesting path, so a name declared inside resolves there.)
pub(super) fn jumps_out_by_label(stmts: &[V2Stmt]) -> bool {
    jumps_out_by_label_except(stmts, None)
}

/// [`jumps_out_by_label`], where a `continue` naming `own` (the label of the loop whose body
/// `stmts` is) stays in that loop.
fn jumps_out_by_label_except(stmts: &[V2Stmt], own: Option<&str>) -> bool {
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
            let out = super::specialize::stmt_bodies(s)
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

fn loop_body_breaks_unlabelled(stmts: &[V2Stmt]) -> bool {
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
        V2Stmt::Guard { .. } => super::specialize::stmt_bodies(s)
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
        V2Stmt::Guard { .. } => super::specialize::stmt_bodies(s)
            .into_iter()
            .any(stmts_exit_loop),
        V2Stmt::LetSome { else_body, .. } => stmts_exit_loop(else_body),
        V2Stmt::ForEach { else_body, .. } => else_body.as_deref().is_some_and(stmts_exit_loop),
        V2Stmt::RawAir { code, .. } => {
            super::raw_facts::raw_facts(code, None).exits_enclosing_loop()
        }
        V2Stmt::Let { init, .. } => init_blocks(init).into_iter().any(stmts_exit_loop),
        _ => false,
    })
}

/// Whether a `raw { }` block in `stmts` (a loop's body) depends on where the loop's nodes
/// sit: it may `continue` the loop (`in_nested`: false, outside the loops nested in it), which
/// jumps to its test, or it names a node by number (`-> true: 4`) at any depth.
pub(super) fn stmts_raw_pin_loop_layout(stmts: &[V2Stmt], in_nested: bool) -> bool {
    let pins = |b: &[V2Stmt]| stmts_raw_pin_loop_layout(b, in_nested);
    stmts.iter().any(|s| match s {
        V2Stmt::Block { body, .. } => pins(body),
        V2Stmt::Guard { .. } => super::specialize::stmt_bodies(s).into_iter().any(pins),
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
            let facts = super::raw_facts::raw_facts(code, None);
            facts.positional_target || (!in_nested && facts.continues_enclosing_loop)
        }
        // A `let` initializer's closure (an iterator combinator's test) holds a body too.
        V2Stmt::Let { init, .. } => {
            init_blocks(init).into_iter().any(pins)
                || super::specialize::closure_bodies(init)
                    .into_iter()
                    .any(|b| stmts_raw_pin_loop_layout(b, true))
        }
        V2Stmt::Expr { expr, .. } => super::specialize::closure_bodies(expr)
            .into_iter()
            .any(|b| stmts_raw_pin_loop_layout(b, true)),
        _ => false,
    })
}

pub(super) fn stmts_have_return(stmts: &[V2Stmt]) -> bool {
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
        V2Stmt::Guard { .. } => super::specialize::stmt_bodies(s)
            .into_iter()
            .any(stmts_have_return),
        V2Stmt::Expr { expr, .. } => super::specialize::closure_bodies(expr)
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
                || super::specialize::closure_bodies(init)
                    .into_iter()
                    .any(stmts_have_return)
        }
        _ => false,
    })
}

/// A helper's relative `break` reaches its wrapper directly unless a return is nested
/// inside one of the helper's own loops, including the loop for animation events.
pub(super) fn stmts_return_through_loop(stmts: &[V2Stmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        V2Stmt::While { body, .. } => stmts_have_return(body),
        V2Stmt::Expr { expr, .. } => super::specialize::closure_bodies(expr)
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
        V2Stmt::Guard { .. } => super::specialize::stmt_bodies(stmt)
            .into_iter()
            .any(stmts_return_through_loop),
        V2Stmt::LetSome { else_body, .. } => stmts_return_through_loop(else_body),
        V2Stmt::Let { init, .. } => {
            init_blocks(init).into_iter().any(stmts_return_through_loop)
                || super::specialize::closure_bodies(init)
                    .into_iter()
                    .any(stmts_have_return)
        }
        _ => false,
    })
}

/// Whether `stmts` hold a `?` (not `assert!`), nested bodies, blocks and closures included.
/// Inside an `-> Option<T>` helper each one is a return (`None`), which
/// [`stmts_have_return`] does not count: elsewhere `?` takes the tree's error exit.
pub(super) fn stmts_have_question_mark(stmts: &[V2Stmt]) -> bool {
    stmts.iter().any(|s| {
        super::specialize::stmt_exprs(s)
            .into_iter()
            .any(|e| expr_question_marks(e).0)
            || super::specialize::stmt_bodies(s)
                .into_iter()
                .any(stmts_have_question_mark)
    })
}

/// `(any '?', any '?' in a closure)` of `e`: a closure (an iterator combinator's test) is
/// lowered inside its iterator's loop.
fn expr_question_marks(e: &V2Expr) -> (bool, bool) {
    let mut any = false;
    let mut in_closure = false;
    super::specialize::visit_expr(e, &mut |x| match x {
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
pub(super) fn stmts_question_mark_through_loop(stmts: &[V2Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        // A loop's own condition and iterator run inside its loop, too.
        V2Stmt::While { .. } | V2Stmt::ForEach { .. } => {
            super::specialize::stmt_exprs(s)
                .into_iter()
                .any(|e| expr_question_marks(e).0)
                || super::specialize::stmt_bodies(s)
                    .into_iter()
                    .any(stmts_have_question_mark)
        }
        _ => {
            super::specialize::stmt_exprs(s)
                .into_iter()
                .any(|e| expr_question_marks(e).1 || expr_blocks_through_loop(e))
                || super::specialize::stmt_bodies(s)
                    .into_iter()
                    .any(stmts_question_mark_through_loop)
        }
    })
}

/// Whether a diverging block arm inside `e` holds a `?` inside a loop.
fn expr_blocks_through_loop(e: &V2Expr) -> bool {
    let mut found = false;
    super::specialize::visit_expr(e, &mut |x| {
        if let V2Expr::Block { body, .. } = x {
            found |= stmts_question_mark_through_loop(body);
        }
    });
    found
}

/// Expressions whose evaluation cannot modify a forwarded temp, parameter, or own attribute.
/// The names of the functions `stmts` call (with a plain name), nested statements included.
pub(super) fn collect_callee_names(stmts: &[V2Stmt], out: &mut Vec<String>) {
    for s in stmts {
        for e in super::specialize::stmt_exprs(s) {
            super::specialize::visit_expr(e, &mut |x| match x {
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
        for body in super::specialize::stmt_bodies(s) {
            collect_callee_names(body, out);
        }
    }
}

pub(super) fn helper_expr_has_no_writes(expr: &V2Expr) -> bool {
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

pub(super) fn stmts_preserve_helper_cell(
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

pub(super) fn stmts_always_return(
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
                if !super::scope::stmts_jump_to_label(body, label)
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

pub(super) fn stmts_may_clobber_stack_obj(
    stmts: &[V2Stmt],
    env: &ObjectEnv<'_>,
    owner_mod: &str,
    allow_local_fns: bool,
    sim_name: Option<&str>,
    depth: usize,
) -> bool {
    if depth > MAX_INLINE_DEPTH {
        return true;
    }
    stmts.iter().any(|s| match s {
        // Rebinding the Sim name makes later `sim.x` reads foreign-object reads (stack_obj swaps)
        // that the field check below would otherwise treat as plain Sim reads.
        V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::IfLetSome { .. }
            if sim_name.is_some_and(|name| s.binds(name)) =>
        {
            true
        }
        V2Stmt::LetSome {
            init, else_body, ..
        } => {
            expr_may_clobber_stack_obj(init, env, owner_mod, allow_local_fns, sim_name, depth)
                || stmts_may_clobber_stack_obj(
                    else_body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Stmt::Let { init, .. } => {
            expr_may_clobber_stack_obj(init, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        V2Stmt::IfLetSome {
            init,
            then_body,
            else_body,
            ..
        } => {
            expr_may_clobber_stack_obj(init, env, owner_mod, allow_local_fns, sim_name, depth)
                || [then_body, else_body].into_iter().any(|body| {
                    stmts_may_clobber_stack_obj(
                        body,
                        env,
                        owner_mod,
                        allow_local_fns,
                        sim_name,
                        depth,
                    )
                })
        }
        V2Stmt::Assign {
            target: V2Expr::Ident(_, name),
            ..
        } if name == "stack_obj" => true,
        V2Stmt::Assign { target, value, .. } => {
            expr_may_clobber_stack_obj(target, env, owner_mod, allow_local_fns, sim_name, depth)
                || expr_may_clobber_stack_obj(
                    value,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Stmt::Block { body, .. } => {
            stmts_may_clobber_stack_obj(body, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        V2Stmt::Guard { init, .. } => {
            init.exprs().into_iter().any(|e| {
                expr_may_clobber_stack_obj(e, env, owner_mod, allow_local_fns, sim_name, depth)
            }) || super::specialize::stmt_bodies(s).into_iter().any(|b| {
                stmts_may_clobber_stack_obj(b, env, owner_mod, allow_local_fns, sim_name, depth)
            })
        }
        V2Stmt::While { cond, body, .. } => {
            expr_may_clobber_stack_obj(cond, env, owner_mod, allow_local_fns, sim_name, depth)
                || stmts_may_clobber_stack_obj(
                    body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Stmt::ForEach {
            iter: ForEachIter::Range { start, end, .. },
            body,
            ..
        } => {
            expr_may_clobber_stack_obj(start, env, owner_mod, allow_local_fns, sim_name, depth)
                || expr_may_clobber_stack_obj(end, env, owner_mod, allow_local_fns, sim_name, depth)
                || stmts_may_clobber_stack_obj(
                    body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        // An animation's step loop, as its `while` is.
        V2Stmt::ForEach {
            iter: ForEachIter::Anim(chain),
            body,
            ..
        } => {
            expr_may_clobber_stack_obj(chain, env, owner_mod, allow_local_fns, sim_name, depth)
                || stmts_may_clobber_stack_obj(
                    body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Stmt::ForEach { .. } => true,
        V2Stmt::RawAir { code, .. } => raw_air_may_clobber_stack_obj(code),
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_may_clobber_stack_obj(cond, env, owner_mod, allow_local_fns, sim_name, depth)
                || stmts_may_clobber_stack_obj(
                    then_body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
                || stmts_may_clobber_stack_obj(
                    else_body,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr_may_clobber_stack_obj(scrutinee, env, owner_mod, allow_local_fns, sim_name, depth)
                || arms.iter().any(|a| {
                    stmts_may_clobber_stack_obj(
                        &a.body,
                        env,
                        owner_mod,
                        allow_local_fns,
                        sim_name,
                        depth,
                    )
                })
        }
        V2Stmt::Return { value: Some(e), .. } | V2Stmt::Expr { expr: e, .. } => {
            expr_may_clobber_stack_obj(e, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        _ => false,
    })
}

/// Whether `expr` is `name.field` with `name` spelled like a BCON table, used as the base of a
/// longer place (`name.person[3]`, `name.neighbor.x`). Only a whole `Table.entry` reads a BCON
/// constant (an entry is a scalar), so such a place is a field of the local or parameter
/// `name`: a foreign object, reached through `stack_obj`.
fn field_of_bcon_named_handle(
    expr: &V2Expr,
    env: &ObjectEnv<'_>,
    owner_mod: &str,
    allow_local_fns: bool,
    sim_name: Option<&str>,
) -> bool {
    matches!(expr, V2Expr::Field { base, .. }
        if matches!(base.as_ref(), V2Expr::Ident(_, rname)
            if rname != "self"
                && rname != "stack_obj"
                && Some(rname.as_str()) != sim_name
                && env.is_bcon_table_name(owner_mod, rname, allow_local_fns)))
}

pub(super) fn expr_may_clobber_stack_obj(
    expr: &V2Expr,
    env: &ObjectEnv<'_>,
    owner_mod: &str,
    allow_local_fns: bool,
    sim_name: Option<&str>,
    depth: usize,
) -> bool {
    if depth > MAX_INLINE_DEPTH {
        return true;
    }
    match expr {
        V2Expr::Call { callee, args, .. } => {
            if let V2Expr::Ident(_, fname) = callee.as_ref() {
                if fname == "find_best_object" {
                    return true;
                }
                // `distance_to` points `stack_obj` at its target unless that already is it.
                if fname == "distance_to"
                    && env.lookup_fn(owner_mod, fname, allow_local_fns).is_none()
                {
                    let target_arg = if args.len() == 2 {
                        args.get(1)
                    } else {
                        args.first()
                    };
                    if !target_arg.is_some_and(
                        |a| matches!(&a.value, V2Expr::Ident(_, n) if n == "stack_obj"),
                    ) {
                        return true;
                    }
                }
                // So do `direction_to` and `direction_from`, whose target is the last argument,
                // unless a function or tree of that name is called instead (as lowering
                // resolves it: `TreeLowerer::direction_call`).
                if matches!(fname.as_str(), "direction_to" | "direction_from")
                    && env.lookup_fn(owner_mod, fname, allow_local_fns).is_none()
                    && !(allow_local_fns && env.trees.contains_key(fname.as_str()))
                    && !args.last().is_some_and(
                        |a| matches!(&a.value, V2Expr::Ident(_, n) if n == "stack_obj"),
                    )
                {
                    return true;
                }
                if matches!(
                    fname.as_str(),
                    "find_best_interaction" | "gosub_found_action"
                ) && env.lookup_fn(owner_mod, fname, allow_local_fns).is_none()
                {
                    return true;
                }
                if let Some((fmod, fdecl, is_local)) =
                    env.lookup_fn(owner_mod, fname, allow_local_fns)
                {
                    let fn_sim = fdecl
                        .params
                        .iter()
                        .find(|p| p.ty == V2Type::Sim)
                        .map(|p| p.name.as_str());
                    if stmts_may_clobber_stack_obj(
                        &fdecl.body,
                        env,
                        &fmod,
                        is_local,
                        fn_sim,
                        depth + 1,
                    ) || fdecl
                        .params
                        .iter()
                        // Only an omitted parameter's default runs (#565).
                        .skip(args.len())
                        .filter_map(|p| p.default.as_ref())
                        .any(|def_expr| {
                            expr_may_clobber_stack_obj(
                                def_expr,
                                env,
                                &fmod,
                                is_local,
                                fn_sim,
                                depth + 1,
                            )
                        })
                    {
                        return true;
                    }
                }
            }
            args.iter().any(|a| {
                expr_may_clobber_stack_obj(
                    &a.value,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
            })
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            if matches!(
                method.as_str(),
                "run_functional" | "run_functional_with_icon"
            ) {
                return true;
            }
            // `ITER.any(..)` / `ITER.find(..)` lower to the object loop, which moves the cursor
            // as a `for` over the iterator does.
            if super::stmt::is_object_search(expr) {
                return true;
            }
            if let Some(chain) = extract_builder_chain(expr)
                && (chain.noun == "CreateObject"
                    || (chain.noun == "SetToNext"
                        && chain.terminal == "step"
                        && set_to_next_builder_steps_stack_obj(&chain))
                    || (chain.noun == "Distance"
                        && !chain.ctor_args.first().is_some_and(
                            |a| matches!(&a.value, V2Expr::Ident(_, n) if n == "stack_obj"),
                        )))
            {
                return true;
            }
            if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                && !is_self_builtin_method(method)
                && let Some((fmod, fdecl, is_local)) =
                    env.lookup_fn(owner_mod, method, allow_local_fns)
            {
                let fn_sim = fdecl
                    .params
                    .iter()
                    .find(|p| p.ty == V2Type::Sim)
                    .map(|p| p.name.as_str());
                if stmts_may_clobber_stack_obj(&fdecl.body, env, &fmod, is_local, fn_sim, depth + 1)
                    || fdecl
                        .params
                        .iter()
                        // Only an omitted parameter's default runs (#565).
                        .skip(args.len())
                        .filter_map(|p| p.default.as_ref())
                        .any(|def_expr| {
                            expr_may_clobber_stack_obj(
                                def_expr,
                                env,
                                &fmod,
                                is_local,
                                fn_sim,
                                depth + 1,
                            )
                        })
                {
                    return true;
                }
            }
            expr_may_clobber_stack_obj(receiver, env, owner_mod, allow_local_fns, sim_name, depth)
                || args.iter().any(|a| {
                    expr_may_clobber_stack_obj(
                        &a.value,
                        env,
                        owner_mod,
                        allow_local_fns,
                        sim_name,
                        depth,
                    )
                })
        }
        V2Expr::Index { base, index, .. } => {
            if let V2Expr::Field {
                base: root, field, ..
            } = base.as_ref()
                && let V2Expr::Ident(_, rname) = root.as_ref()
            {
                // Advertisement cells (scope 12 / 28 / 29) and the stack object's own cells
                // never switch `stack_obj` (`stack_obj` cannot be rebound as a name).
                let direct = (rname == "advert"
                    && matches!(field.as_str(), "delta" | "personality" | "minimum"))
                    || rname == "stack_obj";
                if direct {
                    return expr_may_clobber_stack_obj(
                        index,
                        env,
                        owner_mod,
                        allow_local_fns,
                        sim_name,
                        depth,
                    );
                }
                // A Sim tree's own Sim (`sim.attr[i]`, `sim.data[i]`) is `my.`, not a foreign
                // object reached through `stack_obj`.
                if matches!(field.as_str(), "attr" | "data")
                    && rname != "self"
                    && Some(rname.as_str()) != sim_name
                {
                    return true;
                }
            }
            if field_of_bcon_named_handle(base, env, owner_mod, allow_local_fns, sim_name) {
                return true;
            }
            expr_may_clobber_stack_obj(base, env, owner_mod, allow_local_fns, sim_name, depth)
                || expr_may_clobber_stack_obj(
                    index,
                    env,
                    owner_mod,
                    allow_local_fns,
                    sim_name,
                    depth,
                )
        }
        V2Expr::Field { base, .. } => {
            // Typed foreign object field access (`fridge.stock`, `plate.nutrition`, etc.) swaps `stack_obj`!
            // (Named BCON table entries such as `LampTuning.a` are plain constant reads.)
            if let V2Expr::Ident(_, rname) = base.as_ref()
                && rname != "self"
                && rname != "stack_obj"
                && Some(rname.as_str()) != sim_name
                && !env.is_bcon_table_name(owner_mod, rname, allow_local_fns)
            {
                return true;
            }
            if field_of_bcon_named_handle(base, env, owner_mod, allow_local_fns, sim_name) {
                return true;
            }
            expr_may_clobber_stack_obj(base, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        // A `&mut stack_obj` borrow lets the callee write the running frame's stack object.
        V2Expr::MutRef { inner, .. } if matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == "stack_obj") => {
            true
        }
        V2Expr::Deref { inner: base, .. }
        | V2Expr::MutRef { inner: base, .. }
        | V2Expr::Unary { inner: base, .. }
        | V2Expr::Unsafe { inner: base, .. }
        | V2Expr::Try { inner: base, .. } => {
            expr_may_clobber_stack_obj(base, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        V2Expr::Binary { lhs, rhs, .. } => {
            expr_may_clobber_stack_obj(lhs, env, owner_mod, allow_local_fns, sim_name, depth)
                || expr_may_clobber_stack_obj(rhs, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        V2Expr::Tuple(_, elems) | V2Expr::Array(_, elems) => elems.iter().any(|e| {
            expr_may_clobber_stack_obj(e, env, owner_mod, allow_local_fns, sim_name, depth)
        }),
        V2Expr::Match {
            scrutinee, arms, ..
        } => std::iter::once(scrutinee.as_ref())
            .chain(arms.iter().map(|a| &a.value))
            .any(|e| {
                expr_may_clobber_stack_obj(e, env, owner_mod, allow_local_fns, sim_name, depth)
            }),
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => [cond, then_value, else_value].iter().any(|e| {
            expr_may_clobber_stack_obj(e, env, owner_mod, allow_local_fns, sim_name, depth)
        }),
        V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } => {
            stmts_may_clobber_stack_obj(body, env, owner_mod, allow_local_fns, sim_name, depth)
        }
        _ => false,
    }
}

impl ExplicitStackOps {
    /// Whether a tree body may leave the cursor resting on another object than the entry object:
    /// it steps it explicitly (as [`Self::default`] counts) or assigns `stack_obj` (directly,
    /// through a helper, or as `&mut stack_obj`). After `stack_obj = o;` a builtin that moves the
    /// cursor must put back `o`, not the entry object.
    pub(super) fn for_tree() -> Self {
        Self {
            assignments: true,
            ..Self::default()
        }
    }

    pub(super) fn in_stmts(
        &mut self,
        stmts: &[V2Stmt],
        env: &ObjectEnv<'_>,
        owner: &str,
        local: bool,
    ) -> bool {
        stmts.iter().any(|stmt| {
            // `let Some(x) = find_best_object(..) else {..}` puts the cursor back itself; only
            // its arguments can move it. Anywhere else (a condition, a bool value) Find Best
            // Object leaves the found object in `stack_obj`.
            let let_some_search = match stmt {
                V2Stmt::LetSome {
                    init: V2Expr::Call { callee, args, .. },
                    ..
                } if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "find_best_object") => {
                    Some(args)
                }
                _ => None,
            };
            if self.assignments {
                if matches!(stmt, V2Stmt::Assign { target: V2Expr::Ident(_, n), .. } if n == "stack_obj")
                {
                    return true;
                }
                // Code a literal condition discards is never lowered (`check_discarded`).
                if let V2Stmt::If {
                    cond: V2Expr::Bool(_, taken),
                    then_body,
                    else_body,
                    ..
                } = stmt
                {
                    let body = if *taken { then_body } else { else_body };
                    return self.in_stmts(body, env, owner, local);
                }
            }
            // A raw block that may write the cursor leaves it there.
            if self.raw_writes
                && let V2Stmt::RawAir { code, .. } = stmt
                && super::raw::raw_air_may_clobber_stack_obj(code)
            {
                return true;
            }
            if let Some(args) = let_some_search {
                return args.iter().any(|a| self.in_expr(&a.value, env, owner, local))
                    || super::specialize::stmt_bodies(stmt)
                        .into_iter()
                        .any(|body| self.in_stmts(body, env, owner, local));
            }
            super::specialize::stmt_exprs(stmt)
                .into_iter()
                .any(|expr| self.in_expr(expr, env, owner, local))
                || super::specialize::stmt_bodies(stmt)
                    .into_iter()
                    .any(|body| self.in_stmts(body, env, owner, local))
        })
    }

    pub(super) fn in_expr(
        &mut self,
        expr: &V2Expr,
        env: &ObjectEnv<'_>,
        owner: &str,
        local: bool,
    ) -> bool {
        let mut found = false;
        let assignments = self.assignments;
        super::specialize::visit_expr(expr, &mut |expr| {
            if found {
                return;
            }
            // `&mut stack_obj` hands the cursor to code that may write it.
            if assignments
                && let V2Expr::MutRef { inner, .. } = expr
                && matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == "stack_obj")
            {
                found = true;
            } else if let Some(chain) = extract_builder_chain(expr) {
                if (chain.noun == "SetToNext"
                    && chain.terminal == "step"
                    && set_to_next_builder_steps_stack_obj(&chain))
                    || (chain.noun == "CreateObject" && chain.terminal == "spawn_into_stack")
                {
                    found = true;
                }
            } else if let V2Expr::Call { callee, args, .. } = expr
                && let V2Expr::Ident(_, name) = callee.as_ref()
            {
                found = self.in_call(name, args, env, owner, local);
            } else if let V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } = expr
                && matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                && !is_self_builtin_method(method)
            {
                found = self.in_call(method, args, env, owner, local);
            }
        });
        found
    }

    pub(super) fn in_call(
        &mut self,
        name: &str,
        args: &[CallArg],
        env: &ObjectEnv<'_>,
        owner: &str,
        local: bool,
    ) -> bool {
        if local && env.trees.contains_key(name) {
            return false; // A separate BHAV frame has its own stack object.
        }
        if let Some((module, decl, is_local)) = env.lookup_fn(owner, name, local) {
            // Arguments bind positionally, so only the defaults of the parameters after the
            // last argument run (#565): a call that supplies one never evaluates its default.
            self.visited
                .insert((module.clone(), decl.name, is_local, args.len()))
                && (self.in_stmts(&decl.body, env, &module, is_local)
                    || decl
                        .params
                        .iter()
                        .skip(args.len())
                        .filter_map(|p| p.default.as_ref())
                        .any(|expr| self.in_expr(expr, env, &module, is_local)))
        } else {
            // Make New Character puts the new neighbor in the stack object on success. Find Best
            // Interaction selects the object it found for `gosub_found_action`; it counts only
            // as a reassignment, which keeps its pick across foreign reads without making the
            // tree explicit.
            name == "find_best_object"
                || (self.assignments && name == "find_best_interaction")
                || name == "make_new_character"
        }
    }
}

/// Whether the node `expr` itself (not its subexpressions) may move the cursor without
/// assigning it, as [`ExplicitStackOps`] counts for a call that is not one of the object's
/// trees or inline helpers (a tree runs in a frame of its own): a `SetToNext` step of the
/// cursor (or a `SetToNext::..first()` or `..find(..)`, which starts the cursor's search and
/// steps it), `CreateObject..spawn_into_stack()` (or a `CreateObject::new(..)..spawn()`,
/// which is it once `crate::v2::cursor` rewrites it), Find Best Object, Find Best Interaction and
/// Make New Character. For cursor handles (`crate::v2::cursor`).
pub(crate) fn node_moves_cursor_implicitly(expr: &V2Expr) -> bool {
    if crate::v2::cursor::object_option(expr) || crate::v2::cursor::set_find(expr).is_some() {
        return true;
    }
    if let Some(chain) = extract_builder_chain(expr) {
        return (chain.noun == "SetToNext"
            && chain.terminal == "step"
            && set_to_next_builder_steps_stack_obj(&chain))
            || (chain.noun == "CreateObject" && chain.terminal == "spawn_into_stack");
    }
    matches!(expr, V2Expr::Call { callee, .. }
        if matches!(callee.as_ref(), V2Expr::Ident(_, n)
            if matches!(n.as_str(), "find_best_object" | "find_best_interaction" | "make_new_character")))
}

/// Whether a `raw { .. }` block may write the cursor (for cursor handles).
pub(crate) fn raw_moves_cursor(code: &crate::v2::ast::RawCode) -> bool {
    super::raw::raw_air_may_clobber_stack_obj(code)
}

/// Whether a `raw { .. }` block defines a jump label (another raw block may branch to), or
/// does not parse (for cursor handles: a save the compiler puts before it could be skipped).
pub fn raw_defines_label(code: &crate::v2::ast::RawCode) -> bool {
    match code.stmts() {
        Some(stmts) => {
            let mut labels = BTreeSet::new();
            super::raw::collect_raw_air_labels(stmts, &mut labels);
            !labels.is_empty()
        }
        None => true,
    }
}

/// Whether raw `.air` code branches to a node by number (`-> true: 2`, a `Node` or `Raw`
/// target), or cannot be read: a branch that may land anywhere in the tree.
pub fn raw_jumps_by_number(code: &crate::v2::ast::RawCode) -> bool {
    use crate::ast::{Branches, Stmt, Target};
    fn by_number(b: &Branches) -> bool {
        [&b.on_true, &b.on_false]
            .iter()
            .any(|t| matches!(t, Target::Node(_) | Target::Raw(_)))
    }
    fn walk(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|s| match s {
            Stmt::RawOp { branches, .. } => by_number(branches),
            Stmt::Primitive {
                branches: Some(b), ..
            }
            | Stmt::Call {
                branches: Some(b), ..
            } => by_number(b),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => walk(then_body) || walk(else_body),
            Stmt::While { body, .. } | Stmt::Loop { body, .. } | Stmt::Block { body, .. } => {
                walk(body)
            }
            _ => false,
        })
    }
    code.stmts().is_none_or(walk)
}

/// Whether a `SetToNext::...step(...)` builder chain steps `stack_obj`: it does when `.step()`
/// takes no argument (implicit `stack_obj`) or takes `&mut stack_obj`.
pub(super) fn set_to_next_builder_steps_stack_obj(chain: &BuilderChain<'_>) -> bool {
    match chain.terminal_args {
        [] => true,
        [a] => matches!(
            &a.value,
            V2Expr::MutRef { inner, .. }
                if matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == "stack_obj")
        ),
        _ => false,
    }
}
