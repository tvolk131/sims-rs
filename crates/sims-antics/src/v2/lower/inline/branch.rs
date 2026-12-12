//! Direct helpers, inline-into and inline-branch lowering, and the single-tail-return checks.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Resolves the same direct helper calls as value lowering. A tree and the
    /// pre-existing builtins with priority over helpers keep their usual paths.
    pub(in crate::v2::lower) fn direct_helper<'e>(
        &self,
        expr: &'e V2Expr,
    ) -> Result<Option<InlineHelperCall<'e>>> {
        match expr {
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } => {
                let V2Expr::Ident(_, name) = callee.as_ref() else {
                    return Ok(None);
                };
                if !type_args.is_empty()
                    || self.resolve_callable(callee, *span)?.is_some()
                    || matches!(
                        name.as_str(),
                        "random"
                            | "can_afford"
                            | "debit_funds"
                            | "credit_funds"
                            | "find_best_object"
                    )
                {
                    return Ok(None);
                }
                Ok(self
                    .env
                    .lookup_fn(&self.owner_module, name, self.in_object_scope)
                    .map(|(module, decl, local)| {
                        (module, decl, local, args.as_slice(), *span, false)
                    }))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if type_args.is_empty() && self.is_self_receiver_expr(receiver) => {
                if self.resolve_self_callable(method, *span)?.is_some()
                    || is_self_builtin_method(method)
                {
                    return Ok(None);
                }
                Ok(self
                    .env
                    .lookup_fn(&self.owner_module, method, self.in_object_scope)
                    .map(|(module, decl, local)| {
                        (module, decl, local, args.as_slice(), *span, true)
                    }))
            }
            _ => Ok(None),
        }
    }

    pub(in crate::v2::lower) fn try_lower_inline_into(
        &mut self,
        expr: &V2Expr,
        dest: &str,
    ) -> Result<Option<ValueType>> {
        if self.enclosing_cancel_flag().is_some() {
            return Ok(None);
        }
        let Some((module, decl, local, args, span, via_self)) = self.direct_helper(expr)? else {
            return Ok(None);
        };
        // Into mode stores the result in `dest` at the helper's `return`, before its
        // `on_drop` glue runs, and an `#[slot]` word is visible to raw code by number: either
        // could observe the early store, so those keep the general path (store after the
        // helper finishes).
        if decl.return_type.is_none()
            || dest.starts_with("__slot")
            || crate::v2::lower::specialize::stmts_any(&decl.body, &|s| {
                matches!(
                    s,
                    V2Stmt::Guard {
                        init: GuardInit::OnDrop { .. },
                        ..
                    }
                )
            })
        {
            return Ok(None);
        }
        Ok(self
            .inline_helper_call_mode(
                &module,
                &decl,
                local,
                args,
                span,
                InlineCallMode::Into(dest),
                via_self,
            )?
            .map(|(_, ty)| ty))
    }

    /// A caller arm is lowered in the caller's lexical and cleanup scopes. Hoist its
    /// declarations once so that copies on multiple exits share the same frame slots.
    pub(in crate::v2::lower) fn capture_inline_arm(
        &mut self,
        body: &[V2Stmt],
        declarations: &mut Vec<Inst>,
    ) -> Result<Vec<Event>> {
        let start = self.em.mark();
        let result = self.lower_block(body);
        let arm = self.em.split_off(start);
        result?;
        Ok(arm
            .into_iter()
            .filter_map(|event| {
                let Event::Inst(inst) = &event else {
                    return Some(event);
                };
                let Some((decl, init)) = inst.split_let() else {
                    return Some(event);
                };
                declarations.push(decl);
                init.map(Event::Inst)
            })
            .collect())
    }

    pub(in crate::v2::lower) fn try_lower_inline_branch(
        &mut self,
        cond: &V2Expr,
        then_body: &[V2Stmt],
        else_body: &[V2Stmt],
        terminal: bool,
    ) -> Result<bool> {
        let cond = cond.without_unsafe();
        // A synthetic loop cannot host caller arms that jump to an enclosing loop.
        // An enclosing inline return also uses a relative break target.
        if self.active_inline_fn.is_some()
            || self.enclosing_cancel_flag().is_some()
            || self.keep_layout
            || self.pin_span.is_some()
            || stmts_exit_loop(then_body)
            || stmts_exit_loop(else_body)
        {
            return Ok(false);
        }
        let (call, negated) = match cond {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => (inner.as_ref(), true),
            _ => (cond, false),
        };
        let Some((module, decl, local, args, span, via_self)) = self.direct_helper(call)? else {
            return Ok(false);
        };
        // A helper's cleanup (a guard's drop glue) runs after its `return` routes the
        // branch, so the caller's arm would see the cleanup's last result rather than the
        // condition's (which a primitive such as `gosub_found_action` reads): the general path
        // tests a flag after it.
        if !self.helper_returns_condition(&module, &decl, local)
            || stmts_return_through_loop(&decl.body)
            || (matches!(decl.return_type, Some(V2Type::Option(_)))
                && stmts_question_mark_through_loop(&decl.body))
            || crate::v2::lower::specialize::stmts_any(&decl.body, &|s| {
                // Every statement that registers a cleanup (`CleanupAction`).
                matches!(s, V2Stmt::Guard { .. })
            })
        {
            return Ok(false);
        }

        // Check a trial emission for raw code, pinned slots and calls that depend on the
        // layout of adjacent nodes. These need the ordinary single-copy branch lowering.
        // The arms are captured before the condition's helper is lowered: a raw cursor write
        // in the helper must already count for them.
        self.note_loop_raw_cursor(Some(cond), &[]);
        let prefix = self.em.take();
        let mut trial = self.clone();
        self.em.set(prefix);
        let strings = self.env.dialog_strings.borrow().clone();
        let mut declarations = Vec::new();
        let before_stack_self = trial.stack_obj_may_be_self;
        let before_cursor_moved = trial.cursor_moved_here;
        let then_air = trial.capture_inline_arm(then_body, &mut declarations)?;
        let after_then_stack_self = trial.stack_obj_may_be_self;
        let after_then_cursor_moved = trial.cursor_moved_here;
        trial.stack_obj_may_be_self = before_stack_self;
        trial.cursor_moved_here = before_cursor_moved;
        let else_air = trial.capture_inline_arm(else_body, &mut declarations)?;
        let after_else_stack_self = trial.stack_obj_may_be_self;
        let after_else_cursor_moved = trial.cursor_moved_here;
        trial.stack_obj_may_be_self = after_then_stack_self || after_else_stack_self;
        trial.cursor_moved_here = after_then_cursor_moved || after_else_cursor_moved;
        // Raw code keeps the single-copy lowering: copying it to each return site could push a
        // tree past the node limit its author counted with one copy.
        if trial.raw_blocks != self.raw_blocks {
            *self.env.dialog_strings.borrow_mut() = strings;
            return Ok(false);
        }
        let (on_true, on_false) = if negated {
            (else_air, then_air)
        } else {
            (then_air, else_air)
        };
        let arms = Rc::new(InlineBranchArms {
            on_true,
            on_false,
            terminal,
        });
        if !trial.keep_layout && trial.pin_span.is_none() {
            trial.inline_helper_call_mode(
                &module,
                &decl,
                local,
                args,
                span,
                InlineCallMode::Branch(arms),
                via_self,
            )?;
        }
        if trial.keep_layout || trial.pin_span.is_some() {
            *self.env.dialog_strings.borrow_mut() = strings;
            return Ok(false);
        }
        for decl in declarations {
            trial.emit(decl);
        }
        self.em.append(trial.em.take());
        trial.em.set(self.em.take());
        *self = trial;
        Ok(true)
    }

    pub(in crate::v2::lower) fn inline_helper_call(
        &mut self,
        fn_mod: &str,
        fn_decl: &FnDecl,
        is_local_fn: bool,
        args: &[CallArg],
        call_span: Span,
        via_self: bool,
    ) -> Result<Option<(String, ValueType)>> {
        let mode = InlineCallMode::Materialize;
        let inlined = self.inline_helper_call_mode(
            fn_mod,
            fn_decl,
            is_local_fn,
            args,
            call_span,
            mode,
            via_self,
        )?;
        Ok(inlined.map(|(value, ty)| match value {
            Inlined::Value(value) => (value, ty),
            Inlined::Test(_) => unreachable!("only a tail-condition inline yields a test"),
        }))
    }

    /// An inline Result uses the same true/false edges as bool. `panic!()` still exits the
    /// enclosing BHAV, as it does in other helpers.
    /// Preserve the meaning of existing user-defined types named Result.
    pub(in crate::v2::lower) fn helper_returns_condition(
        &self,
        module: &str,
        decl: &FnDecl,
        is_local: bool,
    ) -> bool {
        match decl.return_type.as_ref() {
            // A `-> Option<T>` helper is a `bool` one whose `Some` also stores its value.
            Some(V2Type::Bool | V2Type::Option(_)) => true,
            Some(V2Type::Named(name)) if name == "Result" => {
                self.env.lookup_named_type(module, name, is_local).is_none()
            }
            _ => false,
        }
    }

    /// Whether a bool or Result helper ends in one `return <cond>;`, which
    /// inlines as a branch condition without the return-flag loop wrapper.
    pub(in crate::v2::lower) fn has_single_inline_tail_return(&self, fn_decl: &FnDecl) -> bool {
        let Some((
            V2Stmt::Return {
                value: Some(tail),
                bare_error,
                ..
            },
            prefix,
        )) = fn_decl.body.split_last()
        else {
            return false;
        };
        // A tail testing an `Option` (`self.pick(..).is_some()`) is a statement's: that
        // lowering rewrites the adapter and checks for a bare `Option` helper call.
        if self.any_option_helper && self.env.mentions_option_call(tail) {
            return false;
        }
        // `return error;` (a binding named `error`) keeps the lowering it had when it parsed
        // as the error exit, which was never a tail return. An `Option` helper's `Some` stores
        // its value, so its tail is a statement too.
        if *bare_error || matches!(fn_decl.return_type, Some(V2Type::Option(_))) {
            return false;
        }
        // (An `on_drop` guard's scope runs to its block's end, so it is never in `prefix`.)
        !stmts_have_return(prefix)
            && (prefix.is_empty() || self.in_glue() || self.enclosing_cancel_flag().is_none())
    }
}

pub(super) fn stmts_may_cancel_or_call_helper(stmts: &[V2Stmt]) -> bool {
    crate::v2::lower::specialize::stmts_any(stmts, &|s| {
        if matches!(
            s,
            V2Stmt::While {
                cancel_on_abort: true,
                ..
            } | V2Stmt::ForEach {
                cancel_on_abort: true,
                ..
            } | V2Stmt::RawAir { .. }
        ) {
            return true;
        }
        for e in crate::v2::lower::specialize::stmt_exprs(s) {
            let mut found = false;
            crate::v2::lower::specialize::visit_expr(e, &mut |sub| {
                if matches!(sub, V2Expr::Call { callee, .. } if matches!(callee.as_ref(), V2Expr::Ident(..)))
                    || matches!(sub, V2Expr::MethodCall { receiver, method, .. } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self") && !is_self_builtin_method(method))
                {
                    found = true;
                }
            });
            if found {
                return true;
            }
        }
        false
    })
}

pub(super) fn collect_builder_args(expr: &V2Expr, out: &mut Vec<CallArg>) {
    match expr {
        V2Expr::MethodCall { receiver, args, .. } => {
            collect_builder_args(receiver, out);
            out.extend(args.iter().cloned());
        }
        V2Expr::Call { args, .. } => {
            out.extend(args.iter().cloned());
        }
        _ => {}
    }
}

pub(super) fn rebuild_builder_args(
    expr: &V2Expr,
    iter: &mut std::vec::IntoIter<CallArg>,
) -> V2Expr {
    match expr {
        V2Expr::MethodCall {
            span,
            receiver,
            method,
            type_args,
            args,
        } => {
            let new_recv = rebuild_builder_args(receiver, iter);
            let new_args: Vec<CallArg> = iter.take(args.len()).collect();
            V2Expr::MethodCall {
                span: *span,
                receiver: Box::new(new_recv),
                method: method.clone(),
                type_args: type_args.clone(),
                args: new_args,
            }
        }
        V2Expr::Call {
            span,
            callee,
            type_args,
            args,
        } => {
            let new_args: Vec<CallArg> = iter.take(args.len()).collect();
            V2Expr::Call {
                span: *span,
                callee: callee.clone(),
                type_args: type_args.clone(),
                args: new_args,
            }
        }
        other => other.clone(),
    }
}
