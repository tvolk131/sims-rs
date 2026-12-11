//! `let` and discarded `let _` statements, builtin and hidden discards, and trial lowering.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// A `#[temp(N)]` loop's body (its `on_drop` glue and the helpers it inlines included)
    /// may not write the counter. The loop's own steps are spelled `scope(8, N)` (see
    /// [`Self::emit_continue_step`]), which nothing else emits outside raw code, so every
    /// `temp[N]` write left in the body text is the body's. Raw code, which could spell either,
    /// is rejected.
    /// `let name[: ty] = init;`
    pub(super) fn lower_let(
        &mut self,
        span: Span,
        name: &str,
        ty: Option<&V2Type>,
        init: &V2Expr,
        slot: Option<u8>,
    ) -> Result<()> {
        // `let x = random(n);` is `let x: i16;` and the draw straight into it.
        if name != "_"
            && let Some(draw) = self.builtin_random_value(init)?
            && self.lower_random_let(span, name, ty, slot, &draw)?
        {
            return Ok(());
        }
        // `let x = random(n) + c;` is the draw straight into `x`, then `x += c`.
        if name != "_" && self.lower_random_offset_let(span, name, ty, slot, init)? {
            return Ok(());
        }
        // `let x = e.min(b);` is `let x = e;`, then `if x > b { x = b; }`.
        if name != "_" && self.lower_min_max_let(span, name, ty, init, slot)? {
            return Ok(());
        }
        // `let x = direction_to(..);` is `let x: i16;` and the measure straight into it.
        if name != "_" && self.lower_direction_let(span, name, ty, slot, init)? {
            return Ok(());
        }
        let init_aliases_self = self.expr_may_alias_self(init);
        let init_restores_self = self.expr_restores_self_cursor(init);
        let air_name = self.local_air_name(name, slot, span)?;
        let inferred_ty = if is_unwrap_adapter(init) {
            // `let x = f().unwrap_or(d);`: `let x; if let Some(v) = f() { x = v; } else { x = d; }`.
            self.emit_decl(&air_name);
            // A `#[slot(N)]` binding is frame word `N`, which the call may read.
            self.try_lower_unwrap_into_local(init, &air_name, slot.is_none())?
                .expect("an unwrap adapter")
        } else if let V2Expr::Match {
            span: mspan,
            scrutinee,
            arms,
        } = init
        {
            // The arms write the binding directly (`let x;` emits no node).
            self.emit_decl(&air_name);
            self.lower_match_expr(*mspan, scrutinee, arms, Some(&air_name), true)?
                .1
        } else if let V2Expr::If {
            span: ispan,
            cond,
            then_value,
            else_value,
        } = init
        {
            // The branches write the binding directly.
            self.emit_decl(&air_name);
            self.lower_if_expr(*ispan, cond, then_value, else_value, Some(&air_name), true)?
                .1
        } else if let Some(ty) = self.try_lower_inline_into(init, &air_name)? {
            ty
        } else if is_compound_arith_or_neg(init)
            // A `#[slot(N)]` binding is frame word `N`, which the initializer may read
            // (`local[N]`, or an earlier binding of the same slot). Any other binding is a
            // fresh local nothing else names.
            && (slot.is_none() || self.can_lower_arith_in_place(&air_name, init, true))
        {
            self.lower_arith_into_dest(init, &air_name, true)?
        } else if let Some((val_air, inferred)) = self.try_lower_callable_value_raw(init)? {
            self.emit_let(&air_name, &val_air);
            inferred
        } else {
            let (val_air, inferred) = self.lower_value_expr(init)?;
            self.emit_let(&air_name, &val_air);
            inferred
        };
        let final_ty = if let Some(ann) = ty {
            let expected =
                self.env
                    .resolve_value_type(ann, &self.owner_module, self.in_object_scope, span)?;
            if !types_compatible_for_assign(&expected, &inferred_ty) {
                return Err(Error::at(
                    span,
                    format!(
                        "cannot initialize '{}' variable '{name}' from {} expression",
                        self.env.display_value_type(&expected),
                        self.env.display_value_type(&inferred_ty)
                    ),
                ));
            }
            expected
        } else {
            inferred_ty
        };
        // `let _ = ..` keeps its hidden local unbound.
        if name != "_" {
            if init_aliases_self {
                self.record_self_alias(&air_name);
            }
            if init_restores_self {
                self.saved_self_locals.insert(air_name.clone());
                self.own_saved_self = Some(air_name.clone());
            } else {
                self.forget_saved_self(&air_name);
            }
            self.bind_var(
                name.to_owned(),
                Binding::Local {
                    air_name,
                    ty: final_ty,
                },
            );
        }
        Ok(())
    }

    /// `let _ = expr;`: evaluates `expr` and binds nothing.
    /// - `expr?` lowers exactly as the statement `expr?;` (the payload is not tested).
    /// - A call lowers as `expr;` would dispatch it:
    ///   - an inline helper returning bool or `Result` lowers exactly as `if expr {}` (no
    ///     return local); any other helper lowers as the statement `expr;`. The choice comes
    ///     from the declared return type, so nested helpers are lowered once;
    ///   - a `#[bhav]` tree, an `extern mod` function or `run_functional` lowers exactly as
    ///     `if expr {}` (the same nodes as its statement, which refuses an unused `Result`),
    ///     else as `expr;`;
    ///   - a builtin lowers exactly as its statement `expr;`, which can differ from its
    ///     condition (the legacy `create_object` restores the stack object), else as `if expr {}`.
    /// - Any other bool expression lowers exactly as `if expr {}`.
    /// - A literal is checked, then dropped: it declares nothing.
    ///
    /// Anything left (a value call, any other value) is an unused `let y = expr;` of a hidden,
    /// unbound local: the optimizer drops exactly what it would drop for one, so a dropped
    /// node cannot change a read, a trap or the scratch pointer.
    pub(super) fn lower_discard_let(&mut self, span: Span, init: &V2Expr) -> Result<()> {
        // Through `lower_stmt`, so either form is specialized as the written one would be.
        let as_stmt = V2Stmt::Expr {
            span,
            expr: init.clone(),
        };
        let as_if = V2Stmt::If {
            span,
            cond: init.clone(),
            then_body: Vec::new(),
            else_body: Vec::new(),
        };
        let (callee_span, callee) = match init {
            V2Expr::Try { .. } => return self.lower_desugared_stmt(&as_stmt),
            V2Expr::Call { span, callee, .. } => (*span, Some(callee.as_ref())),
            V2Expr::MethodCall { method, .. }
                if matches!(
                    method.as_str(),
                    "run_functional" | "run_functional_with_icon"
                ) =>
            {
                (span, None)
            }
            V2Expr::MethodCall {
                span: mc_span,
                receiver,
                method,
                type_args,
                args,
            } if !is_self_builtin_method(method)
                && (self.is_self_receiver_expr(receiver)
                    || self.is_stack_obj_receiver_expr(receiver)) =>
            {
                if self.is_self_receiver_expr(receiver)
                    && !self.env.trees.contains_key(method)
                    && !self.env.lifecycle_trees.contains_key(method.as_str())
                    && let Some((module, decl, true)) =
                        self.env
                            .lookup_fn(&self.owner_module, method, self.in_object_scope)
                {
                    return if self.helper_returns_condition(&module, &decl, true) {
                        self.lower_desugared_stmt(&as_if)
                    } else {
                        self.lower_desugared_stmt(&as_stmt)
                    };
                }
                // A cursor-wrapped `self.<sim_method>(sim, ...)` discard lowers directly with
                // `if call {}` + restore (zero extra `__call_N` local).
                if type_args.is_empty()
                    && let Some((sig, true)) =
                        self.resolve_method_callable(receiver, method, *mc_span)?
                    && matches!(
                        sig.ret,
                        ResolvedReturnAbi::Void
                            | ResolvedReturnAbi::Bool
                            | ResolvedReturnAbi::Result
                            | ResolvedReturnAbi::OptionValue { .. }
                    )
                {
                    let call = self.prepare_callable_call(&sig, args, *mc_span)?;
                    let saved = self.begin_self_cursor_call(&sig, true, *mc_span)?;
                    self.open_if(&call);
                    self.close();
                    if let Some(s) = saved {
                        self.stack_op(mir::StackObjOp::Set(&s));
                    }
                    return Ok(());
                }
                (*mc_span, None)
            }
            V2Expr::MethodCall { .. } => return self.lower_builtin_discard(span, init),
            // A literal has nothing to evaluate (an unused `let y = 1;` leaves no node either).
            V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Str(..) => {
                return self.trial_lower(false, |t| t.lower_hidden_discard(span, init));
            }
            _ => {
                if self
                    .trial_lower(true, |t| t.lower_desugared_stmt(&as_if))
                    .is_ok()
                {
                    return Ok(());
                }
                return self.lower_hidden_discard(span, init);
            }
        };
        if let Some(callee) = callee {
            if let Some((module, decl, local)) = self.stmt_dispatch_helper(callee, callee_span)? {
                return if self.helper_returns_condition(&module, &decl, local) {
                    self.lower_desugared_stmt(&as_if)
                } else {
                    self.lower_desugared_stmt(&as_stmt)
                };
            }
            if self.resolve_callable(callee, callee_span)?.is_none() {
                return self.lower_builtin_discard(span, init);
            }
        }
        let Err(if_err) = self.trial_lower(true, |t| t.lower_desugared_stmt(&as_if)) else {
            return Ok(());
        };
        let Err(stmt_err) = self.trial_lower(true, |t| t.lower_desugared_stmt(&as_stmt)) else {
            return Ok(());
        };
        // A value call (`Result<i16>`) discards into a local. The statement's error is the one
        // to report, unless it only refuses an unused `Result` (which `if` takes): then the
        // `if`'s error is the call's own.
        self.trial_lower(true, |t| t.lower_hidden_discard(span, init))
            .map_err(|_| {
                if stmt_err.message.starts_with("unused Result from ") {
                    if_err
                } else {
                    stmt_err
                }
            })
    }

    /// `let _ = builtin(..);`: its statement, else its condition (a predicate with no
    /// statement form), else a hidden local; errors are the statement's.
    fn lower_builtin_discard(&mut self, span: Span, init: &V2Expr) -> Result<()> {
        let as_stmt = V2Stmt::Expr {
            span,
            expr: init.clone(),
        };
        let Err(stmt_err) = self.trial_lower(true, |t| t.lower_desugared_stmt(&as_stmt)) else {
            return Ok(());
        };
        let as_if = V2Stmt::If {
            span,
            cond: init.clone(),
            then_body: Vec::new(),
            else_body: Vec::new(),
        };
        if self
            .trial_lower(true, |t| t.lower_desugared_stmt(&as_if))
            .is_ok()
        {
            return Ok(());
        }
        self.trial_lower(true, |t| t.lower_hidden_discard(span, init))
            .map_err(|_| stmt_err)
    }

    /// The inline helper the statement `callee(..);` runs, following `lower_expr_stmt`'s order:
    /// `create_object` unless a user callable has that name, then `#[bhav]` trees and `extern
    /// mod` functions, then the statement builtins, then helpers.
    fn stmt_dispatch_helper(
        &self,
        callee: &V2Expr,
        span: Span,
    ) -> Result<Option<(String, FnDecl, bool)>> {
        let V2Expr::Ident(_, name) = callee else {
            return Ok(None);
        };
        if STMT_BUILTINS_BEFORE_HELPERS.contains(&name.as_str())
            || self.resolve_callable(callee, span)?.is_some()
        {
            return Ok(None);
        }
        Ok(self
            .env
            .lookup_fn(&self.owner_module, name, self.in_object_scope))
    }

    /// The fallback of `let _ = expr;`: a `let` of a local nothing can name.
    fn lower_hidden_discard(&mut self, span: Span, init: &V2Expr) -> Result<()> {
        self.note_decl_named(span, "_");
        self.lower_let(span, "_", None, init, None)
    }

    /// Runs `f` on a copy of the lowerer; keeps the copy (its emission and state) when `f`
    /// succeeds and `commit`, else leaves `self` and the object's shared tables untouched.
    fn trial_lower<T>(
        &mut self,
        commit: bool,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        // The whole emission is copied, so offsets the copy records stay valid.
        let mut trial = self.clone();
        let strings = self.env.dialog_strings.borrow().clone();
        let inherit = self.env.inherit_calls.borrow().clone();
        let out = f(&mut trial);
        if commit && out.is_ok() {
            *self = trial;
        } else {
            *self.env.dialog_strings.borrow_mut() = strings;
            *self.env.inherit_calls.borrow_mut() = inherit;
        }
        out
    }

    pub(super) fn check_temp_counter_untouched(
        &self,
        span: Span,
        counter: &str,
        body_mark: usize,
        raw_before: usize,
    ) -> Result<()> {
        if self.raw_blocks > raw_before {
            return Err(Error::at(
                span,
                format!(
                    "the body of this '#[temp]' loop (or a helper it calls) contains 'raw {{ .. }}', which could write its counter '{counter}'; use an ordinary range loop"
                ),
            ));
        }
        let body = self.em.since(body_mark);
        if air_writes_cell(body, counter) {
            return Err(Error::at(
                span,
                format!(
                    "the body of this '#[temp]' loop writes its counter '{counter}' (directly, in an 'on_drop' closure, or through a nested '#[temp]' loop)"
                ),
            ));
        }
        if !counter_only_read(body, counter) {
            return Err(Error::at(
                span,
                format!(
                    "the body of this '#[temp]' loop passes its counter '{counter}' to a primitive or call that may write it; copy it into a 'let' first"
                ),
            ));
        }
        Ok(())
    }
}
