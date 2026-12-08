//! Simple `.air` conditions and their negations.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Tries to lower a boolean condition into a single `.air` `Condition` string (no `&&`/`||`).
    pub(in crate::v2::lower) fn try_lower_simple_air_cond(
        &mut self,
        expr: &V2Expr,
    ) -> Result<Option<mir::Cond>> {
        let expr = expr.without_unsafe();
        if matches!(expr, V2Expr::MethodCall { .. })
            && let Some(prim) = self.format_builder_prim(expr)?
        {
            return Ok(Some(mir::Cond::from(prim)));
        }
        match expr {
            V2Expr::Bool(_, true) => Ok(Some(mir::Cond::cmp(
                mir::Opnd::Int(1),
                "==",
                mir::Opnd::Int(1),
            ))),
            V2Expr::Bool(_, false) => Ok(Some(mir::Cond::cmp(
                mir::Opnd::Int(1),
                "==",
                mir::Opnd::Int(0),
            ))),
            V2Expr::Ident(_, name)
                if matches!(self.lookup_var(name), Some(Binding::AutonomousFlag)) =>
            {
                Ok(Some(mir::Cond::cmp("param[0]", "==", mir::Opnd::Int(1))))
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => {
                // A written `!(a > b)` keeps its compare: `.air` `!a > b` is the same compare
                // node with its exits swapped, so the node's own result (the thread's last
                // result) matches the source, where `a <= b` would invert it.
                if let V2Expr::Binary {
                    span: ispan,
                    lhs,
                    op:
                        op @ (V2BinOp::Eq
                        | V2BinOp::Ne
                        | V2BinOp::Lt
                        | V2BinOp::Le
                        | V2BinOp::Gt
                        | V2BinOp::Ge),
                    rhs,
                } = inner.as_ref()
                {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *ispan)?;
                    return Ok(Some(mir::Cond::negate(mir::Cond::cmp(
                        &l,
                        cmp_op_str(*op),
                        &r,
                    ))));
                }
                // So does a written `!expr(a > b, pad4: ..)`.
                if let V2Expr::Call {
                    span: cspan,
                    callee,
                    type_args,
                    args,
                } = inner.as_ref()
                    && type_args.is_empty()
                    && matches!(callee.as_ref(), V2Expr::Ident(_, f) if f == "expr")
                    && !self.user_callable_named(callee, *cspan)?
                {
                    let cmp = self.format_padded_compare(args, *cspan)?;
                    return Ok(Some(mir::Cond::negate(&cmp)));
                }
                if let Some(neg) = self.try_lower_negated_simple_air_cond(inner)? {
                    return Ok(Some(neg));
                }
                Ok(None)
            }
            V2Expr::Binary { span, lhs, op, rhs } => match op {
                V2BinOp::And | V2BinOp::Or => Ok(None),
                V2BinOp::Eq
                | V2BinOp::Ne
                | V2BinOp::Lt
                | V2BinOp::Le
                | V2BinOp::Gt
                | V2BinOp::Ge
                | V2BinOp::FlagTest => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    let sym = cmp_op_str(*op);
                    Ok(Some(mir::Cond::cmp(&l, sym, &r)))
                }
                _ => Err(Error::at(
                    expr.span(),
                    "arithmetic expression cannot be used directly as a boolean condition",
                )),
            },
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } => {
                if !type_args.is_empty() {
                    return Ok(None);
                }
                if let Some(sig) = self.resolve_callable(callee, *span)? {
                    return match sig.ret {
                        ResolvedReturnAbi::OptionTuple { .. } => Err(Error::at(
                            *span,
                            format!(
                                "{} returns multiple values and requires tuple destructuring",
                                sig.display
                            ),
                        )),
                        // An `Option<T>` call tests `Some` (its true exit), like `-> bool`.
                        ResolvedReturnAbi::Bool
                        | ResolvedReturnAbi::Result
                        | ResolvedReturnAbi::OptionValue { .. } => Ok(Some(mir::Cond::from(
                            self.prepare_callable_call(&sig, args, *span)?,
                        ))),
                        _ => Err(Error::at(
                            *span,
                            format!(
                                "{} cannot be used as a condition (only '-> bool', '-> Result' and '-> Option<T>' calls can)",
                                sig.display
                            ),
                        )),
                    };
                }
                if let V2Expr::Ident(_, fname) = callee.as_ref() {
                    match fname.as_str() {
                        "can_afford" => {
                            return Ok(Some(mir::Cond::from(
                                self.format_alter_budget(args, *span, true, false)?,
                            )));
                        }
                        "debit_funds" => {
                            return Ok(Some(mir::Cond::from(
                                self.format_alter_budget(args, *span, false, false)?,
                            )));
                        }
                        "credit_funds" => {
                            return Ok(Some(mir::Cond::from(
                                self.format_alter_budget(args, *span, false, true)?,
                            )));
                        }
                        "expr"
                            if self
                                .env
                                .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                                .is_none() =>
                        {
                            return Ok(Some(mir::Cond::from(
                                self.format_padded_compare(args, *span)?,
                            )));
                        }
                        // Find Best Object's own node: true leaves the found object in
                        // `stack_obj`, false leaves `stack_obj` as it was (`sims-vm`
                        // `primitives/find_best_object.rs`). The tree keeps its cursor through
                        // later builtins (`ExplicitStackOps`), like `set_to_next`.
                        "find_best_object"
                            if self
                                .env
                                .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                                .is_none() =>
                        {
                            let prim = self.parse_find_best_object(&[], args, *span)?.prim_air;
                            self.cursor_moved_here = true;
                            self.stack_obj_may_be_self = true;
                            return Ok(Some(mir::Cond::from(prim)));
                        }
                        _ => {}
                    }
                    if let Some((fn_mod, fn_decl, is_local)) =
                        self.env
                            .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                        && self.helper_returns_condition(&fn_mod, &fn_decl, is_local)
                        && self.has_single_inline_tail_return(&fn_decl)
                    {
                        let (text, _) = self
                            .inline_helper_call_mode(
                                &fn_mod,
                                &fn_decl,
                                is_local,
                                args,
                                *span,
                                InlineCallMode::TailCondition,
                                false,
                            )?
                            .expect("tail bool helpers return a condition");
                        return Ok(Some(mir::Cond::from(text)));
                    }
                    if self
                        .env
                        .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                        .is_none()
                    {
                        if fname == "random" {
                            return Err(Error::at(
                                *span,
                                crate::v2::lower::stmt::RANDOM_NEVER_FAILS,
                            ));
                        }
                        return Ok(self
                            .format_prim_builtin(fname, args, *span)?
                            .map(mir::Cond::from));
                    }
                    return Ok(None);
                }
                Ok(None)
            }
            V2Expr::MethodCall { method, .. }
                if matches!(
                    method.as_str(),
                    "run_functional" | "run_functional_with_icon"
                ) =>
            {
                Ok(None)
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if method == "is_type" && type_args.is_empty() => Ok(Some(mir::Cond::from(
                self.format_is_type(receiver, args, *span)?,
            ))),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if method == "remove" => Ok(Some(mir::Cond::from(
                self.format_remove_method(receiver, type_args, args, *span)?,
            ))),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if matches!(method.as_str(), "debit_funds" | "credit_funds") => {
                Ok(Some(mir::Cond::from(self.format_budget_method(
                    receiver, method, type_args, args, *span,
                )?)))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if is_bitflag_predicate(method) => {
                if !type_args.is_empty() {
                    return Err(Error::at(
                        *span,
                        format!("'.{method}()' does not accept type arguments"),
                    ));
                }
                Ok(Some(self.lower_bitflag_predicate(
                    receiver, method, args, *span, false,
                )?))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if type_args.is_empty()
                && !is_self_builtin_method(method)
                && (self.is_self_receiver_expr(receiver)
                    || self.is_stack_obj_receiver_expr(receiver)) =>
            {
                if let Some((sig, wrap)) = self.resolve_method_callable(receiver, method, *span)? {
                    return match sig.ret {
                        ResolvedReturnAbi::OptionTuple { .. } => Err(Error::at(
                            *span,
                            format!(
                                "{} returns multiple values and requires tuple destructuring",
                                sig.display
                            ),
                        )),
                        ResolvedReturnAbi::Bool
                        | ResolvedReturnAbi::Result
                        | ResolvedReturnAbi::OptionValue { .. } => {
                            let call = self.prepare_callable_call(&sig, args, *span)?;
                            if let Some(saved) = self.begin_self_cursor_call(&sig, wrap, *span)? {
                                let tmp = self.fresh("call");
                                self.emit_let(&tmp, mir::Opnd::Int(0));
                                self.open_if(&call);
                                self.emit_store(&tmp, ":=", "1");
                                self.close();
                                self.stack_op(mir::StackObjOp::Set(&saved));
                                Ok(Some(mir::Cond::cmp(&tmp, "!=", mir::Opnd::Int(0))))
                            } else {
                                Ok(Some(mir::Cond::from(call)))
                            }
                        }
                        _ => Err(Error::at(
                            *span,
                            format!(
                                "{} cannot be used as a condition (only '-> bool', '-> Result' and '-> Option<T>' calls can)",
                                sig.display
                            ),
                        )),
                    };
                }
                if self.is_self_receiver_expr(receiver)
                    && let Some((fn_mod, fn_decl, is_local)) =
                        self.env
                            .lookup_fn(&self.owner_module, method, self.in_object_scope)
                {
                    if self.helper_returns_condition(&fn_mod, &fn_decl, is_local)
                        && self.has_single_inline_tail_return(&fn_decl)
                    {
                        let (text, _) = self
                            .inline_helper_call_mode(
                                &fn_mod,
                                &fn_decl,
                                is_local,
                                args,
                                *span,
                                InlineCallMode::TailCondition,
                                true,
                            )?
                            .expect("tail bool helpers return a condition");
                        return Ok(Some(mir::Cond::from(text)));
                    }
                    return Ok(None);
                }
                let (val, ty) = self.lower_value_expr(expr)?;
                if ty != ValueType::Bool {
                    return Err(Error::at(
                        expr.span(),
                        "expected boolean condition (use an explicit comparison like 'x != 0')",
                    ));
                }
                Ok(Some(mir::Cond::cmp(&val, "!=", mir::Opnd::Int(0))))
            }
            _ => {
                let (val, ty) = self.lower_value_expr(expr)?;
                if ty != ValueType::Bool {
                    return Err(Error::at(
                        expr.span(),
                        "expected boolean condition (use an explicit comparison like 'x != 0')",
                    ));
                }
                Ok(Some(mir::Cond::cmp(&val, "!=", mir::Opnd::Int(0))))
            }
        }
    }

    pub(in crate::v2::lower) fn try_lower_negated_simple_air_cond(
        &mut self,
        expr: &V2Expr,
    ) -> Result<Option<mir::Cond>> {
        let expr = expr.without_unsafe();
        if matches!(expr, V2Expr::MethodCall { .. })
            && let Some(prim) = self.format_builder_prim(expr)?
        {
            return Ok(Some(mir::Cond::negate(&prim)));
        }
        match expr {
            V2Expr::Bool(_, true) => Ok(Some(mir::Cond::cmp(
                mir::Opnd::Int(1),
                "==",
                mir::Opnd::Int(0),
            ))),
            V2Expr::Bool(_, false) => Ok(Some(mir::Cond::cmp(
                mir::Opnd::Int(1),
                "==",
                mir::Opnd::Int(1),
            ))),
            V2Expr::Ident(_, name)
                if matches!(self.lookup_var(name), Some(Binding::AutonomousFlag)) =>
            {
                Ok(Some(mir::Cond::cmp("param[0]", "!=", mir::Opnd::Int(1))))
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => self.try_lower_simple_air_cond(inner),
            V2Expr::Binary { span, lhs, op, rhs } => match op {
                V2BinOp::And | V2BinOp::Or => Ok(None),
                V2BinOp::Eq => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(mir::Cond::cmp(&l, "!=", &r)))
                }
                V2BinOp::Ne => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(mir::Cond::cmp(&l, "==", &r)))
                }
                V2BinOp::Lt => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(mir::Cond::cmp(&l, ">=", &r)))
                }
                V2BinOp::Le => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(mir::Cond::cmp(&l, ">", &r)))
                }
                V2BinOp::Gt => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(mir::Cond::cmp(&l, "<=", &r)))
                }
                V2BinOp::Ge => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(mir::Cond::cmp(&l, "<", &r)))
                }
                V2BinOp::FlagTest => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(mir::Cond::negate(mir::Cond::cmp(&l, "flag_test", &r))))
                }
                _ => Err(Error::at(
                    expr.span(),
                    "cannot apply '!' to arithmetic expression",
                )),
            },
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } if type_args.is_empty()
                && matches!(callee.as_ref(), V2Expr::Ident(_, f) if f == "expr")
                && !self.user_callable_named(callee, *span)? =>
            {
                Ok(Some(mir::Cond::from(
                    self.format_padded_compare_as(args, *span, true)?,
                )))
            }
            V2Expr::Call { .. } => {
                if let Some(pos) = self.try_lower_simple_air_cond(expr)? {
                    return Ok(Some(mir::Cond::negate(&pos)));
                }
                Ok(None)
            }
            V2Expr::MethodCall { method, .. }
                if matches!(
                    method.as_str(),
                    "run_functional" | "run_functional_with_icon"
                ) =>
            {
                Ok(None)
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if method == "is_type" && type_args.is_empty() => Ok(Some(mir::Cond::negate(
                &self.format_is_type(receiver, args, *span)?,
            ))),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if method == "remove" => Ok(Some(mir::Cond::negate(
                &self.format_remove_method(receiver, type_args, args, *span)?,
            ))),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if matches!(method.as_str(), "debit_funds" | "credit_funds") => {
                Ok(Some(mir::Cond::negate(&self.format_budget_method(
                    receiver, method, type_args, args, *span,
                )?)))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if is_bitflag_predicate(method) => {
                if !type_args.is_empty() {
                    return Err(Error::at(
                        *span,
                        format!("'.{method}()' does not accept type arguments"),
                    ));
                }
                Ok(Some(self.lower_bitflag_predicate(
                    receiver, method, args, *span, true,
                )?))
            }
            V2Expr::MethodCall {
                receiver,
                method,
                type_args,
                ..
            } if type_args.is_empty()
                && !is_self_builtin_method(method)
                && (self.is_self_receiver_expr(receiver)
                    || self.is_stack_obj_receiver_expr(receiver)) =>
            {
                if let Some(pos) = self.try_lower_simple_air_cond(expr)? {
                    if let Some(flipped) = pos.ne_zero_flipped() {
                        return Ok(Some(flipped));
                    }
                    return Ok(Some(mir::Cond::negate(&pos)));
                }
                Ok(None)
            }
            _ => {
                let (val, ty) = self.lower_value_expr(expr)?;
                if ty != ValueType::Bool {
                    return Err(Error::at(
                        expr.span(),
                        "cannot apply '!' to non-bool expression",
                    ));
                }
                Ok(Some(mir::Cond::cmp(&val, "==", mir::Opnd::Int(0))))
            }
        }
    }
}
