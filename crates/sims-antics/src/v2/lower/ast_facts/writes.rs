//! Mutation, borrow and unshadowed-write facts about an identifier.

use super::*;

pub fn stmts_mutate_or_borrow_ident(stmts: &[V2Stmt], target_name: &str) -> bool {
    stmts_mutate_or_borrow_ident_in(stmts, target_name, LOCAL_WRITING_BUILTINS)
}

pub(in crate::v2::lower) fn stmts_mutate_or_borrow_ident_in(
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
pub(in crate::v2::lower) fn stmts_write_unshadowed(
    stmts: &[V2Stmt],
    name: &str,
    w: &[&str],
) -> bool {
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

/// `e` with each closure and value block it holds (outside other ones) moved into `out`, an
/// integer in its place.
pub(in crate::v2::lower) fn strip_scopes(e: &mut V2Expr, out: &mut Vec<V2Expr>) {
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

pub(in crate::v2::lower) fn expr_borrows_ident_in(
    expr: &V2Expr,
    target_name: &str,
    w: &[&str],
) -> bool {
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
