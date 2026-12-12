//! Syntactic facts about AST statements and expressions: mutation/borrow of an identifier,
//! divergence, loop exits, returns, helper-cell preservation and `stack_obj` clobbering.

use super::specialize::init_blocks;
use super::*;

mod flow;
mod stack_obj;
mod writes;
use flow::{jumps_out_by_label_except, loop_body_breaks_unlabelled};

pub(super) use flow::{
    collect_callee_names, helper_expr_has_no_writes, stmts_always_return, stmts_have_question_mark,
    stmts_have_return, stmts_preserve_helper_cell, stmts_question_mark_through_loop,
    stmts_raw_pin_loop_layout, stmts_return_through_loop, stmts_unconditionally_diverge,
};
pub(crate) use flow::{
    pure_const_bool_lit, stmts_diverge_with, stmts_exit_loop, stmts_exit_loop_unlabelled,
};
pub(super) use stack_obj::{expr_may_clobber_stack_obj, stmts_may_clobber_stack_obj};
pub(crate) use stack_obj::{node_moves_cursor_implicitly, raw_moves_cursor};
pub use stack_obj::{raw_defines_label, raw_jumps_by_number};
pub use writes::stmts_mutate_or_borrow_ident;
pub(super) use writes::{
    expr_borrows_ident_in, stmts_mutate_or_borrow_ident_in, stmts_write_unshadowed, strip_scopes,
};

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
