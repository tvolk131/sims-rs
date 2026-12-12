//! `inline_helper_call_mode`: inlining one helper call in a statement or value position, and inline tail conditions.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Inlines a helper; with `TailCondition` (only for [`Self::has_single_inline_tail_return`]
    /// helpers) the prefix is emitted and the returned operand is the tail condition's `.air`
    /// text, to be used directly as the caller's branch condition.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::v2::lower) fn inline_helper_call_mode(
        &mut self,
        fn_mod: &str,
        fn_decl: &FnDecl,
        is_local_fn: bool,
        args: &[CallArg],
        call_span: Span,
        mode: InlineCallMode<'_>,
        via_self: bool,
    ) -> Result<Option<(Inlined, ValueType)>> {
        // Taken before the arguments run, so an `Option` helper called in one cannot take it;
        // only an `Option` helper takes it.
        let pending_option_slot = if matches!(fn_decl.return_type, Some(V2Type::Option(_))) {
            self.pending_option_slot.take()
        } else {
            None
        };
        self.check_receiver_call(&fn_decl.name, fn_decl.receiver, via_self, call_span)?;
        let fqn = format!(
            "{}::{fn_mod}::{}",
            if is_local_fn { "local" } else { "mod" },
            fn_decl.name
        );
        if let Some(pos) = self.inline_call_stack.iter().position(|n| n == &fqn) {
            let mut chain: Vec<&str> = self.inline_call_stack[pos..]
                .iter()
                .map(String::as_str)
                .collect();
            chain.push(&fqn);
            return Err(Error::at(
                call_span,
                format!(
                    "recursive function call cycle detected: {}",
                    chain.join(" -> ")
                ),
            ));
        }
        if self.inline_call_stack.len() >= MAX_INLINE_DEPTH {
            return Err(Error::at(
                call_span,
                format!("helper function nesting exceeds maximum depth {MAX_INLINE_DEPTH}"),
            ));
        }
        self.inline_expansions += 1;
        if self.inline_expansions > MAX_INLINE_EXPANSIONS {
            return Err(Error::at(
                call_span,
                format!("helper function expansion budget ({MAX_INLINE_EXPANSIONS}) exceeded"),
            ));
        }

        // Resolve positional arguments against `fn_decl.params` (supporting trailing defaults).
        if args.len() > fn_decl.params.len() {
            return Err(Error::at(
                call_span,
                format!(
                    "function '{}' expects at most {} argument(s), found {}",
                    fn_decl.name,
                    fn_decl.params.len(),
                    args.len()
                ),
            ));
        }
        let mut supplied = vec![false; fn_decl.params.len()];
        let mut call_order: Vec<(usize, &CallArg)> = Vec::with_capacity(args.len());
        for (idx, arg) in args.iter().enumerate() {
            supplied[idx] = true;
            call_order.push((idx, arg));
        }
        for (i, param) in fn_decl.params.iter().enumerate() {
            if !supplied[i] && param.default.is_none() {
                return Err(Error::at(
                    call_span,
                    format!(
                        "missing required argument '{}' in call to '{}'",
                        param.name, fn_decl.name
                    ),
                ));
            }
        }

        // Evaluate caller-supplied arguments in call-site order BEFORE registering `fqn` on
        // `inline_call_stack` (so finite explicit nesting like `f(f(1))` succeeds).
        let mut bound_params: BTreeMap<String, Binding> = BTreeMap::new();
        let arg_values: Vec<&V2Expr> = args.iter().map(|a| &a.value).collect();
        let mut by_name: Vec<(String, V2Expr)> = Vec::new();
        for (param_idx, arg) in call_order {
            let param = &fn_decl.params[param_idx];
            if self.binds_cursor_by_name(
                fn_mod,
                is_local_fn,
                fn_decl,
                param,
                &arg.value,
                &arg_values,
                &supplied,
            ) {
                by_name.push((param.name.clone(), arg.value.clone()));
                continue;
            }
            let binding = self.bind_helper_arg(
                fn_mod,
                is_local_fn,
                fn_decl,
                param,
                &arg.value,
                arg.span,
                &arg_values,
                &supplied,
            )?;
            bound_params.insert(param.name.clone(), binding);
        }

        // A parameter taken by name is its argument throughout the body.
        let renamed;
        let fn_decl = if by_name.is_empty() {
            fn_decl
        } else {
            let mut decl = fn_decl.clone();
            crate::v2::lower::specialize::subst_stmts(&mut decl.body, &by_name)?;
            renamed = decl;
            &renamed
        };

        // Register `fqn` on `inline_call_stack` BEFORE evaluating omitted default expressions
        // so recursive default parameters (e.g. `fn f(x: i16 = f())`) trigger cycle/depth detection.
        self.inline_call_sites
            .truncate(self.inline_call_stack.len());
        self.inline_call_sites
            .push((call_span.line, call_span.column));
        self.inline_call_stack.push(fqn);

        // Evaluate omitted defaulted parameters hygienically in the callee's module/object scope
        // (never capturing caller local variables or caller `run(actor)` Sim bindings).
        if supplied.iter().any(|&s| !s) {
            let prev_vars = std::mem::replace(&mut self.var_scopes, vec![BTreeMap::new()]);
            let prev_in_obj = self.in_object_scope;
            let prev_self_recv = self.self_receiver;
            let prev_ro = self.readonly_self_context;
            let prev_fn_label = if is_local_fn {
                std::mem::replace(
                    &mut self.current_fn_label,
                    format!("method '{}'", fn_decl.name),
                )
            } else {
                self.current_fn_label.clone()
            };
            self.in_object_scope = is_local_fn;
            self.self_receiver = if is_local_fn {
                fn_decl.receiver
            } else {
                prev_self_recv
            };
            self.readonly_self_context =
                prev_ro || (is_local_fn && fn_decl.receiver == SelfReceiver::Ref);
            let default_res = self.with_owner_module(fn_mod, |c| {
                for (i, param) in fn_decl.params.iter().enumerate() {
                    if !supplied[i] {
                        let def_expr = param
                            .default
                            .as_ref()
                            .expect("missing required args rejected above");
                        // The default is read in the caller's frame, as an argument is.
                        c.reject_ambient_param_exprs(&[def_expr])?;
                        c.check_with_temps_callee_exprs(&[def_expr])?;
                        let binding = c.bind_helper_arg(
                            fn_mod,
                            is_local_fn,
                            fn_decl,
                            param,
                            def_expr,
                            param.span,
                            &[],
                            &supplied,
                        )?;
                        bound_params.insert(param.name.clone(), binding);
                    }
                }
                Ok(())
            });
            self.self_receiver = prev_self_recv;
            self.readonly_self_context = prev_ro;
            self.current_fn_label = prev_fn_label;
            self.in_object_scope = prev_in_obj;
            self.var_scopes = prev_vars;
            if let Err(e) = default_res {
                self.inline_call_stack.pop();
                return Err(e);
            }
        }

        let ret_kind = match &fn_decl.return_type {
            None => FnReturnKind::Void,
            Some(_) if self.helper_returns_condition(fn_mod, fn_decl, is_local_fn) => {
                FnReturnKind::Bool
            }
            Some(other) => {
                match self
                    .env
                    .resolve_value_type(other, fn_mod, is_local_fn, fn_decl.span)
                {
                    Ok(vty) => FnReturnKind::Value(vty),
                    Err(_) => {
                        self.inline_call_stack.pop();
                        return Err(Error::at(
                            fn_decl.span,
                            format!(
                                "helper function '{}' has unsupported return type '{}'",
                                fn_decl.name,
                                other.display_name()
                            ),
                        ));
                    }
                }
            }
        };
        if ret_kind != FnReturnKind::Void
            && !stmts_always_return(&fn_decl.body, self.env, fn_mod, is_local_fn)
        {
            self.inline_call_stack.pop();
            return Err(Error::at(
                fn_decl.span,
                format!(
                    "helper function '{}' declares '-> {}' but does not return on all control-flow paths",
                    fn_decl.name,
                    fn_decl
                        .return_type
                        .as_ref()
                        .expect("non-void has return_type")
                        .display_name()
                ),
            ));
        }

        let option_slot = match &fn_decl.return_type {
            Some(V2Type::Option(inner)) => {
                let ty = match self
                    .env
                    .resolve_value_type(inner, fn_mod, is_local_fn, fn_decl.span)
                {
                    Ok(ty) => ty,
                    Err(e) => {
                        self.inline_call_stack.pop();
                        return Err(e);
                    }
                };
                // A bare test (`if self.pick(..)`, `.is_some()`) keeps the value nowhere else.
                let slot = pending_option_slot.unwrap_or_else(|| {
                    let s = self.fresh("opt_some");
                    self.emit_decl(&s);
                    s
                });
                Some((slot, ty))
            }
            _ => None,
        };

        if matches!(mode, InlineCallMode::TailCondition) {
            let prev_vars = std::mem::replace(&mut self.var_scopes, vec![bound_params]);
            let prev_active_fn = self.active_inline_fn.take();
            let prev_in_obj = self.in_object_scope;
            let prev_self_recv = self.self_receiver;
            let prev_ro = self.readonly_self_context;
            let prev_fn_label = if is_local_fn {
                std::mem::replace(
                    &mut self.current_fn_label,
                    format!("method '{}'", fn_decl.name),
                )
            } else {
                self.current_fn_label.clone()
            };
            self.in_object_scope = is_local_fn;
            self.self_receiver = if is_local_fn {
                fn_decl.receiver
            } else {
                prev_self_recv
            };
            self.readonly_self_context =
                prev_ro || (is_local_fn && fn_decl.receiver == SelfReceiver::Ref);
            let res = self.with_owner_module(fn_mod, |c| {
                let Some((
                    V2Stmt::Return {
                        value: Some(tail), ..
                    },
                    prefix,
                )) = fn_decl.body.split_last()
                else {
                    unreachable!("checked by has_single_inline_tail_return");
                };
                c.push_scope(ScopeFrame {
                    cleanups: Vec::new(),
                    is_loop_body: false,
                    is_fn_root: true,
                    is_air_while: false,
                    owner_glue_id: c.current_glue_id,
                    cancel_flag: None,
                    restore_stack_on_break: false,
                    continue_step: None,
                    ..ScopeFrame::block()
                });
                let prev_next = c.next_ignores_last_result;
                c.next_ignores_last_result = c.expr_starts_with_infallible_test(tail);
                let prefix_res = c.lower_stmts(prefix);
                c.next_ignores_last_result = prev_next;
                let r = prefix_res.and_then(|()| {
                    // The tail is lowered as a test, not a statement (see `lower_stmt`).
                    c.check_with_temps_callee_exprs(&[tail])?;
                    if let Some(test) = c.try_lower_simple_air_cond(tail)? {
                        return Ok(test);
                    }
                    let cond = c.fresh("cond");
                    c.emit_let(&cond, mir::Opnd::Int(0));
                    c.emit_bool_into_local(tail, &cond)?;
                    Ok(mir::Cond::cmp(&cond, "!=", mir::Opnd::Int(0)))
                });
                let p = c.pop_scope_and_run_cleanups();
                let text = r?;
                p?;
                Ok(text)
            });
            self.self_receiver = prev_self_recv;
            self.readonly_self_context = prev_ro;
            self.current_fn_label = prev_fn_label;
            self.in_object_scope = prev_in_obj;
            self.active_inline_fn = prev_active_fn;
            self.var_scopes = prev_vars;
            self.inline_call_stack.pop();
            return Ok(Some((Inlined::Test(res?), ValueType::Bool)));
        }

        // In an `Option` helper, `?` returns `None` (`Self::option_try_returns_none`).
        let option_question_mark = option_slot.is_some() && stmts_have_question_mark(&fn_decl.body);
        let has_returns = stmts_have_return(&fn_decl.body) || option_question_mark;
        let has_enclosing_cancel = !self.in_glue()
            && self.enclosing_cancel_flag().is_some()
            && (fn_mod != "std::prelude" || stmts_may_cancel_or_call_helper(&fn_decl.body));
        let branch = matches!(&mode, InlineCallMode::Branch(_));
        let needs_wrapper = if let InlineCallMode::Branch(arms) = &mode {
            !arms.terminal && !self.has_single_inline_tail_return(fn_decl)
        } else {
            has_returns || has_enclosing_cancel
        };
        let ret_val_local = match &mode {
            InlineCallMode::Into(dest) => {
                // Keep later source-local names stable when the result slot is elided.
                self.next_id += 1;
                self.emit_decl(dest);
                Some((*dest).to_owned())
            }
            InlineCallMode::Materialize if ret_kind != FnReturnKind::Void => {
                let rv = self.fresh(&format!("ret_{}", fn_decl.name));
                self.emit_let(&rv, mir::Opnd::Int(0));
                Some(rv)
            }
            _ => None,
        };
        let ret_flag = if !branch && has_returns {
            let flag = self.fresh("fn_ret");
            if stmts_return_through_loop(&fn_decl.body)
                || (option_question_mark && stmts_question_mark_through_loop(&fn_decl.body))
            {
                self.emit_let(&flag, mir::Opnd::Int(0));
                Some(flag)
            } else {
                None
            }
        } else {
            None
        };
        let target = match mode {
            InlineCallMode::Branch(arms) => InlineReturnTarget::Branch {
                arms,
                break_after: needs_wrapper,
            },
            _ => ret_val_local
                .clone()
                .map_or(InlineReturnTarget::Void, InlineReturnTarget::Store),
        };

        let prev_vars = std::mem::replace(&mut self.var_scopes, vec![bound_params]);
        let prev_active_fn = self.active_inline_fn.take();
        let prev_in_obj = self.in_object_scope;
        let prev_self_recv = self.self_receiver;
        let prev_ro = self.readonly_self_context;
        let prev_fn_label = if is_local_fn {
            std::mem::replace(
                &mut self.current_fn_label,
                format!("method '{}'", fn_decl.name),
            )
        } else {
            self.current_fn_label.clone()
        };
        self.in_object_scope = is_local_fn;
        self.self_receiver = if is_local_fn {
            fn_decl.receiver
        } else {
            prev_self_recv
        };
        self.readonly_self_context =
            prev_ro || (is_local_fn && fn_decl.receiver == SelfReceiver::Ref);
        if has_returns {
            self.active_inline_fn = Some(ActiveInlineFn {
                ret_flag,
                target,
                ret_kind: ret_kind.clone(),
                option_slot,
                owner_glue_id: self.current_glue_id,
            });
        }

        let res = self.with_owner_module(fn_mod, |c| {
            if needs_wrapper {
                c.open_loop(None);
            }
            c.push_scope(ScopeFrame {
                is_fn_root: true,
                is_air_while: needs_wrapper,
                owner_glue_id: c.current_glue_id,
                ..ScopeFrame::block()
            });
            let prev_next = c.next_ignores_last_result;
            c.next_ignores_last_result = false;
            let r = c.lower_stmts(&fn_decl.body);
            c.next_ignores_last_result = prev_next;
            let p = c.pop_scope_and_run_cleanups();
            if needs_wrapper {
                c.emit(mir::Inst::brk(None));
                c.close();
            }
            r.and(p)
        });

        self.self_receiver = prev_self_recv;
        self.readonly_self_context = prev_ro;
        self.current_fn_label = prev_fn_label;
        self.in_object_scope = prev_in_obj;
        self.active_inline_fn = prev_active_fn;
        self.var_scopes = prev_vars;
        self.inline_call_stack.pop();
        res?;
        if needs_wrapper {
            self.emit_cancel_propagation(None)?;
        }
        Ok(ret_val_local.map(|rv| {
            let vty = match ret_kind {
                FnReturnKind::Bool => ValueType::Bool,
                FnReturnKind::Value(v) => v,
                FnReturnKind::Void => unreachable!("ret_val_local only set for non-void"),
            };
            (Inlined::Value(rv), vty)
        }))
    }

    /// The tail condition of a [`Self::has_single_inline_tail_return`] helper call, its prefix
    /// emitted: the caller's branch condition.
    pub(in crate::v2::lower) fn inline_tail_condition(
        &mut self,
        fn_mod: &str,
        fn_decl: &FnDecl,
        is_local_fn: bool,
        args: &[CallArg],
        call_span: Span,
        via_self: bool,
    ) -> Result<mir::Cond> {
        let mode = InlineCallMode::TailCondition;
        match self.inline_helper_call_mode(
            fn_mod,
            fn_decl,
            is_local_fn,
            args,
            call_span,
            mode,
            via_self,
        )? {
            Some((Inlined::Test(test), _)) => Ok(test),
            _ => unreachable!("a tail-condition inline yields its test"),
        }
    }
}
