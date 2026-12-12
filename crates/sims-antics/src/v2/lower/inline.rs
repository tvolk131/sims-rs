//! Helper inlining: specialization splits, helper-argument binding and cell forwarding, inline
//! branches and the inline call mode.

use super::*;

mod bind;
mod branch;
mod call_mode;

use bind::{is_stack_obj, neighbor_of_stack_obj, uses_only_neighbor_words};
use branch::{collect_builder_args, rebuild_builder_args, stmts_may_cancel_or_call_helper};

impl<'a> TreeLowerer<'a> {
    /// A builtin call statement with a `match` / `if` operand whose arms are compile-time
    /// operands, as one statement per arm (see [`specialize::split_inline_operand`]): each copy
    /// passes its own constant, which an operand that must be compile-time requires. User
    /// functions and trees take their arguments as values, so their calls are left alone.
    pub(super) fn split_inline_specialization(&self, stmt: &V2Stmt) -> Result<Option<V2Stmt>> {
        let V2Stmt::Expr { span, expr } = stmt else {
            return Ok(None);
        };
        let (call, tried, assert) = match expr {
            V2Expr::Try { inner, assert, .. } => (inner.as_ref(), true, *assert),
            other => (other, false, false),
        };
        match call {
            V2Expr::Call {
                span: cspan,
                callee,
                type_args,
                args,
            } => {
                let V2Expr::Ident(_, name) = callee.as_ref() else {
                    return Ok(None);
                };
                let is_prelude_verb = self.resolve_callable(callee, *cspan)?.is_none()
                    && self
                        .env
                        .lookup_fn(&self.owner_module, name, self.in_object_scope)
                        .is_some_and(|(m, _, local)| !local && m == "std::prelude");
                if !is_prelude_verb && self.user_callable_named(callee, *cspan)? {
                    return Ok(None);
                }
                let rebuild = |args: Vec<CallArg>| {
                    let call = V2Expr::Call {
                        span: *cspan,
                        callee: callee.clone(),
                        type_args: type_args.clone(),
                        args,
                    };
                    V2Stmt::Expr {
                        span: *span,
                        expr: if tried {
                            V2Expr::Try {
                                span: expr.span(),
                                inner: Box::new(call),
                                assert,
                            }
                        } else {
                            call
                        },
                    }
                };
                Ok(specialize::split_inline_operand(*span, args, &rebuild))
            }
            V2Expr::MethodCall { .. } if self.extract_unshadowed_builder(call).is_some() => {
                let mut flat_args: Vec<CallArg> = Vec::new();
                collect_builder_args(call, &mut flat_args);
                let rebuild = |new_args: Vec<CallArg>| {
                    let mut iter = new_args.into_iter();
                    let rebuilt = rebuild_builder_args(call, &mut iter);
                    V2Stmt::Expr {
                        span: *span,
                        expr: if tried {
                            V2Expr::Try {
                                span: expr.span(),
                                inner: Box::new(rebuilt),
                                assert,
                            }
                        } else {
                            rebuilt
                        },
                    }
                };
                Ok(specialize::split_inline_operand(
                    *span, &flat_args, &rebuild,
                ))
            }
            _ => Ok(None),
        }
    }

    /// A by-value read may move from argument evaluation to its uses only for a valid,
    /// stable cell. Unknown effects (including primitives, calls, raw code, and indirect
    /// writes) force a snapshot. A Sim tree's `stack.attr` can address a different object
    /// even before the helper is entered, so only declared attributes on `my` qualify.
    /// Any other cell (an object's, the Sim's, a global) is forwarded only when reading it can
    /// neither fault nor wake an object ([`Self::safe_cell_air`]), so moving, repeating or
    /// dropping the read changes nothing, and the helper is pure ([`HelperCell::Pure`]).
    pub(super) fn can_forward_helper_cell(
        &self,
        air: &str,
        decl: &FnDecl,
        args: &[&V2Expr],
    ) -> bool {
        let index = |prefix| {
            air.strip_prefix(prefix)?
                .strip_suffix(']')?
                .parse::<i16>()
                .ok()
        };
        let cell = if let Some(i) = index("temp[").filter(|i| (0..8).contains(i)) {
            HelperCell::Temp(i)
        } else if let Some(i) = index("param[").filter(|&i| (i as usize) < self.frame_args) {
            HelperCell::Param(i)
        } else if let Some(i) = index("my.attr[")
            && self.env.states.values().any(|s| s.attr_index == i as usize)
        {
            HelperCell::OwnAttr(i)
        } else if self.safe_cell_air(air)
            // Resolving data word 25 wakes its object, so that read must happen as written.
            && !canonical_air_cell(air).ends_with(".data[25]")
            // Nothing proves a Sim tree's entry cursor names a live object of this kind.
            && !canonical_air_cell(air).starts_with("stack.")
        {
            HelperCell::Pure
        } else {
            return false;
        };
        let self_states = (!decl.params.iter().any(|p| p.name == "self")
            && !stmts_mutate_or_borrow_ident(&decl.body, "self"))
        .then_some(&self.env.states);
        args.iter().all(|e| helper_expr_has_no_writes(e))
            && decl
                .params
                .iter()
                .filter_map(|p| p.default.as_ref())
                .all(helper_expr_has_no_writes)
            && stmts_preserve_helper_cell(&decl.body, cell, self_states)
    }

    /// Whether a call of `decl` (declared in `module`) with `args` may leave `stack_obj` on
    /// another object while the helper runs: its body or a parameter default (transitively)
    /// assigns or borrows the cursor, steps it (a search, a creation, `set_to_next`, raw code),
    /// or moves it for a foreign read, an iteration or a functional run; or an argument does,
    /// or names a `&mut` alias of the cursor (see [`Self::names_cursor_alias`]). Only the
    /// defaults of the parameters `supplied` marks false run.
    pub(super) fn call_may_retarget_cursor(
        &self,
        module: &str,
        allow_local: bool,
        decl: &FnDecl,
        args: &[&V2Expr],
        supplied: &[bool],
    ) -> bool {
        let env = self.env;
        // Only an omitted parameter's default runs.
        let defaults = || {
            decl.params
                .iter()
                .zip(supplied)
                .filter(|(_, s)| !**s)
                .filter_map(|(p, _)| p.default.as_ref())
        };
        let caller_sim = match &self.tree_ctx {
            TreeContext::SimOnObject { sim_name } => Some(sim_name.as_str()),
            TreeContext::ObjectSelf => None,
        };
        let fn_sim = decl
            .params
            .iter()
            .find(|p| p.ty == V2Type::Sim)
            .map(|p| p.name.as_str());
        let mut ops = ExplicitStackOps {
            assignments: true,
            raw_writes: true,
            ..Default::default()
        };
        ops.in_stmts(&decl.body, env, module, allow_local)
            || defaults().any(|d| ops.in_expr(d, env, module, allow_local))
            || args.iter().any(|a| {
                ops.in_expr(a, env, &self.owner_module, self.in_object_scope)
                    || self.names_cursor_alias(a)
            })
            || stmts_may_clobber_stack_obj(&decl.body, env, module, allow_local, fn_sim, 0)
            || defaults()
                .any(|d| expr_may_clobber_stack_obj(d, env, module, allow_local, fn_sim, 0))
            || args.iter().any(|a| {
                expr_may_clobber_stack_obj(
                    a,
                    env,
                    &self.owner_module,
                    self.in_object_scope,
                    caller_sim,
                    0,
                )
            })
    }

    /// The stack cell `l` locks, if it is one: a `stack.*` cell, or one a borrow rebased on a
    /// snapshot of the cursor.
    fn lock_stack_cell<'l>(&self, l: &'l LValue) -> Option<&'l str> {
        match l {
            LValue::Direct { air, .. } if air != "stack_obj" && reads_stack_obj(air) => Some(air),
            LValue::ForeignCell { obj_air, cell, .. } if self.stack_cell_refs.contains(obj_air) => {
                Some(cell)
            }
            _ => None,
        }
    }

    /// The note a refusal adds when `l` is a borrowed stack cell rebased on a snapshot of the
    /// cursor (the helper that borrowed it may move the cursor).
    pub(super) fn rebased_stack_cell_note(&self, l: &LValue) -> &'static str {
        if matches!(l, LValue::ForeignCell { obj_air, .. } if self.stack_cell_refs.contains(obj_air))
        {
            " (it is a borrowed cell of the stack object, and this helper may move 'stack_obj': step a local copy and store it back)"
        } else {
            ""
        }
    }

    /// Whether a `Mutex` guard on `b` would re-lock what `a` holds. A borrowed stack cell names
    /// the cell it was borrowed from, as it did before the borrow took a snapshot.
    pub(super) fn same_lock(&self, a: &LValue, b: &LValue) -> bool {
        a == b
            || self
                .lock_stack_cell(a)
                .is_some_and(|c| self.lock_stack_cell(b) == Some(c))
    }

    /// Whether evaluating `e` may leave `stack_obj` on another object: it assigns, borrows or
    /// steps the cursor (directly or in a helper it runs), runs raw code that may write it, or
    /// names a `&mut` alias of it. Moves the lowering puts back (a foreign read, an iteration)
    /// do not count.
    pub(super) fn expr_may_move_cursor(&self, e: &V2Expr) -> bool {
        let mut ops = ExplicitStackOps {
            assignments: true,
            raw_writes: true,
            ..Default::default()
        };
        ops.in_expr(e, self.env, &self.owner_module, self.in_object_scope)
            || self.names_cursor_alias(e)
    }

    /// [`Self::expr_may_move_cursor`] for a statement list (nested bodies included).
    pub(super) fn stmts_may_move_cursor(&self, stmts: &[V2Stmt]) -> bool {
        let mut ops = ExplicitStackOps {
            assignments: true,
            raw_writes: true,
            ..Default::default()
        };
        ops.in_stmts(stmts, self.env, &self.owner_module, self.in_object_scope)
            || super::specialize::stmts_any(stmts, &|s| {
                super::specialize::stmt_exprs(s)
                    .into_iter()
                    .any(|e| self.names_cursor_alias(e))
            })
    }

    /// The `stack.*` cell `lval` stores into, if it is one (not `stack_obj` itself): a cell the
    /// cursor selects when the store runs.
    pub(super) fn stack_cell_store(lval: &LValue) -> Option<&str> {
        match lval {
            LValue::Direct { air, .. } if air != "stack_obj" && reads_stack_obj(air) => Some(air),
            _ => None,
        }
    }

    /// Whether `e` names a `&mut` parameter bound to `stack_obj` itself: a helper it is passed
    /// to (or one `e` calls with it) may write through it, which moves the cursor where no
    /// scan of that helper's body can see it. A diverging branch (`V2Expr::Block`) is not
    /// looked into: a call that runs one never returns to store anything.
    pub(super) fn names_cursor_alias(&self, e: &V2Expr) -> bool {
        let mut found = false;
        crate::v2::specialize::visit_expr(e, &mut |x| {
            if let V2Expr::Ident(_, name) = x
                && matches!(
                    self.lookup_var(name),
                    Some(Binding::MutRef { target: LValue::Direct { air, .. } }) if air == "stack_obj"
                )
            {
                found = true;
            }
        });
        found
    }

    /// Whether inlining `decl` (declared in `module`) can write a caller's frame word without
    /// naming it: it, or a helper it calls (transitively), runs a `raw { }` block.
    pub(super) fn helper_may_write_frame_words(
        &self,
        decl: &FnDecl,
        module: &str,
        allow_local: bool,
        depth: usize,
    ) -> bool {
        if depth > 32
            || super::specialize::stmts_any(&decl.body, &|s| matches!(s, V2Stmt::RawAir { .. }))
        {
            return true;
        }
        let mut callees = Vec::new();
        collect_callee_names(&decl.body, &mut callees);
        callees.iter().any(|name| {
            self.env
                .lookup_fn(module, name, allow_local)
                .is_some_and(|(m, d, l)| self.helper_may_write_frame_words(&d, &m, l, depth + 1))
        })
    }

    /// Whether evaluating `expr` in this scope calls a helper that may write frame words (see
    /// [`Self::helper_may_write_frame_words`]).
    pub(super) fn expr_may_write_frame_words(&self, expr: &V2Expr, depth: usize) -> bool {
        let mut callees = Vec::new();
        super::specialize::visit_expr(expr, &mut |e| match e {
            V2Expr::Call { callee, .. } => {
                if let V2Expr::Ident(_, name) = callee.as_ref() {
                    callees.push(name.clone());
                }
            }
            V2Expr::MethodCall {
                receiver, method, ..
            } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                && !is_self_builtin_method(method) =>
            {
                callees.push(method.clone());
            }
            _ => {}
        });
        callees.iter().any(|name| {
            self.env
                .lookup_fn(&self.owner_module, name, self.in_object_scope)
                .is_some_and(|(m, d, l)| self.helper_may_write_frame_words(&d, &m, l, depth + 1))
        })
    }

    /// Whether `param` of `decl` (an `Object`) takes a bare `stack_obj` argument (or the stack
    /// object's neighbor record, `stack_obj.neighbor`) by name: the helper's body then reads the
    /// cursor itself, as the caller would spelling it out, instead of a snapshot of it. A
    /// neighbor record is no object a snapshot could hold, so it is taken only this way, and
    /// only by a body whose every use of the parameter reads a neighbor word (`who.age`). Only
    /// when that is the same object at every read: the body neither
    /// assigns, borrows nor rebinds the parameter, runs no `raw { }` code or closure, and
    /// nothing the call runs (the body, an omitted default, any argument) may move the cursor.
    #[allow(clippy::too_many_arguments)]
    fn binds_cursor_by_name(
        &self,
        module: &str,
        allow_local: bool,
        decl: &FnDecl,
        param: &crate::v2::ast::FnParam,
        arg: &V2Expr,
        args: &[&V2Expr],
        supplied: &[bool],
    ) -> bool {
        // Only for a `std` helper, whose body reads engine words: a user's helper keeps its own
        // name resolution (a parameter named like a BCON table, a borrowed field).
        if !module.starts_with("std::")
            || param.ty != V2Type::Object
            || param.is_const
            || !(is_stack_obj(arg) || neighbor_of_stack_obj(arg).is_some())
            || self.lookup_var("stack_obj").is_some()
        {
            return false;
        }
        if neighbor_of_stack_obj(arg).is_some()
            && !uses_only_neighbor_words(&decl.body, param.name.as_str())
        {
            return false;
        }
        let active = self.local_writing_builtins_in(module, allow_local);
        let name = param.name.as_str();
        let rebinds_or_opaque = |s: &V2Stmt| match s {
            V2Stmt::RawAir { .. } => true,
            V2Stmt::Let { tuple: Some(_), .. }
            | V2Stmt::LetUninit { .. }
            | V2Stmt::LetSome { .. }
            | V2Stmt::IfLetSome { .. }
            | V2Stmt::ForEach { .. } => s.binds(name),
            _ => super::specialize::stmt_exprs(s).into_iter().any(|e| {
                let mut closure = false;
                super::specialize::visit_expr(e, &mut |x| {
                    closure |= matches!(x, V2Expr::Closure { .. });
                });
                closure
            }),
        };
        if stmts_mutate_or_borrow_ident_in(&decl.body, name, &active)
            || super::specialize::stmts_any(&decl.body, &rebinds_or_opaque)
        {
            return false;
        }
        // The body as it would run: its reads of the parameter are reads of the cursor, which
        // (unlike a snapshot's) do not move it.
        let mut renamed = decl.clone();
        let pair = [(param.name.clone(), arg.clone())];
        super::specialize::subst_stmts(&mut renamed.body, &pair).is_ok()
            && !self.call_may_retarget_cursor(module, allow_local, &renamed, args, supplied)
    }
}

/// What an inlined helper call yields: its value's operand, or (`TailCondition`) its tail test.
pub(super) enum Inlined {
    Value(String),
    Test(mir::Cond),
}
