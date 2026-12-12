//! Lowering `return` statements (an arm of the dispatcher).

use super::*;

impl TreeLowerer<'_> {
    /// Lowers a `return` and its value: an arm of [`Self::lower_stmt_at`].
    pub(super) fn lower_return_stmt(
        &mut self,
        span: &Span,
        value: &Option<V2Expr>,
        bare_error: &bool,
    ) -> Result<()> {
        // `return error;` returns a value named `error`. It was once the error exit,
        // unless a local or parameter of that name was in scope; with none, point at
        // the one spelling the exit has now. A `const error` alone did not count, so
        // returning it would silently swap the error exit for a value.
        // (`return (error);` and a tail `error` were always values.)
        if *bare_error
            && let Some(V2Expr::Ident(at, name)) = value
            && name == "error"
            && self.lookup_var(name).is_none()
            && !self.env.i16_params.contains_key(name)
            && !self.env.bool_params.contains_key(name)
        {
            return Err(Error::at(
                *at,
                if self.const_item(name).is_some() {
                    "'return error;' names only the const 'error', and was the error exit before v2.2: write 'panic!();' for the exit, or return the const under another name"
                } else {
                    "unknown identifier 'error': 'return error;' is no longer the error exit; write 'panic!();' (or bind a value named 'error' to return it)"
                },
            ));
        }
        if let Some(active_fn) = self.active_inline_fn.clone() {
            if active_fn.owner_glue_id != self.current_glue_id {
                return Err(Error::at(
                    *span,
                    "'return' cannot exit out of an 'on_drop' closure",
                ));
            }
            // A `-> Option<T>` helper returns as a `bool` one once `Some(v)` stored `v`.
            let as_bool;
            let value = if let Some((slot, ty)) = &active_fn.option_slot {
                let Some(b) = self.lower_option_helper_return(*span, value.as_ref(), slot, ty)?
                else {
                    return Ok(());
                };
                as_bool = Some(b);
                &as_bool
            } else {
                value
            };
            let ret_val = match active_fn.target {
                InlineReturnTarget::Void => String::new(),
                InlineReturnTarget::Store(dest) => dest,
                InlineReturnTarget::Branch { arms, break_after } => {
                    let expr = value.as_ref().ok_or_else(|| {
                        Error::at(
                            *span,
                            "helper function with return type must return a value",
                        )
                    })?;
                    return self.emit_inline_return_edges(
                        expr,
                        arms.terminal,
                        (&arms.on_true, &arms.on_false),
                        &mut |c, edge| {
                            c.emit_all_cleanups()?;
                            let arm = if edge { &arms.on_true } else { &arms.on_false };
                            c.em.append(arm.iter().cloned());
                            if break_after {
                                c.emit(mir::Inst::brk(None));
                            }
                            Ok(())
                        },
                    );
                }
            };
            match (active_fn.ret_kind, value) {
                (FnReturnKind::Void, Some(_)) => {
                    return Err(Error::at(
                        *span,
                        "void helper function cannot return a value",
                    ));
                }
                (FnReturnKind::Bool | FnReturnKind::Value(_), None) => {
                    return Err(Error::at(
                        *span,
                        "helper function with return type must return a value",
                    ));
                }
                (FnReturnKind::Void, None) => {}
                (FnReturnKind::Bool, Some(expr)) => {
                    self.emit_bool_into_local(expr, &ret_val)?;
                }
                (FnReturnKind::Value(expected_ty), Some(expr)) => {
                    if is_compound_arith_or_neg(expr)
                        && self.can_lower_arith_in_place(&ret_val, expr, true)
                    {
                        let val_ty = self.lower_arith_into_dest(expr, &ret_val, false)?;
                        if !types_compatible_for_assign(&expected_ty, &val_ty) {
                            return Err(Error::at(
                                *span,
                                format!(
                                    "helper function returning '{}' cannot return '{}' expression",
                                    self.env.display_value_type(&expected_ty),
                                    self.env.display_value_type(&val_ty)
                                ),
                            ));
                        }
                    } else {
                        let (val_air, val_ty) = self.lower_value_expr(expr)?;
                        if !types_compatible_for_assign(&expected_ty, &val_ty) {
                            return Err(Error::at(
                                *span,
                                format!(
                                    "helper function returning '{}' cannot return '{}' expression",
                                    self.env.display_value_type(&expected_ty),
                                    self.env.display_value_type(&val_ty)
                                ),
                            ));
                        }
                        self.emit_store(&ret_val, ":=", &val_air);
                    }
                }
            }
            self.emit_all_cleanups()?;
            if let Some(ret_flag) = active_fn.ret_flag {
                self.emit_store(&ret_flag, ":=", "1");
            }
            self.emit(mir::Inst::brk(None));
            return Ok(());
        }
        if self.in_glue() {
            return Err(Error::at(
                *span,
                "'return' cannot exit out of an 'on_drop' closure",
            ));
        }

        // Value-returning `functional kind(...) -> T` tree / `#[bhav] fn .. -> T` with `#[ret(temp = N)]`:
        // `return None;` / `return false;` (functionals, non-bool T) exits with `return false;`
        // `return Some(expr);` / `return expr;` writes `temp[N] := val;` and exits `return true;`
        // `Some(..)` / `None` outside a tree returning `Option`.
        if self.tuple_return.is_none()
            && !self.value_return.as_ref().is_some_and(|a| a.allow_none)
            && let Some(v) = value
            && let Some(at) = self.option_literal_in(v)
        {
            let what = self.tree_display.as_deref().unwrap_or("function");
            let ret = match (&self.value_return, self.return_mode) {
                (Some(abi), _) => {
                    format!("returns '{}'", self.env.display_value_type(&abi.ty))
                }
                (None, TreeReturnMode::Void) => "returns nothing".to_owned(),
                (None, _) => "returns 'bool'".to_owned(),
            };
            return Err(Error::at(
                at,
                format!(
                    "'Some(..)' / 'None' is an 'Option' return: {what} {ret}; declare '#[ret(temp = N)] -> Option<T>' to return one"
                ),
            ));
        }
        if let Some(fields) = self.tuple_return.clone() {
            if let Some(v) = value
                && self.try_lower_arm_returns(*span, v, true, false)?
            {
                return Ok(());
            }
            return self.lower_tuple_return(*span, value.as_ref(), &fields);
        }
        if let Some(abi) = self.value_return.clone() {
            return self.lower_value_return(*span, value.as_ref(), &abi);
        }
        match value {
            None => {
                if self.return_mode == TreeReturnMode::Bool {
                    let what = self.tree_display.as_deref().unwrap_or("function");
                    return Err(Error::at(
                        *span,
                        format!(
                            "{what} returning 'bool' must return a boolean value (e.g. 'return true;' or 'return false;')"
                        ),
                    ));
                }
                self.emit_all_cleanups()?;
                self.emit(mir::Inst::ret(mir::Ret::True));
                Ok(())
            }
            Some(expr) => {
                if self.return_mode == TreeReturnMode::Void {
                    let what = self.tree_display.as_deref().unwrap_or("function");
                    let hint = if matches!(expr, V2Expr::Bool(_, true)) {
                        " (or use bare 'return;' to exit early)"
                    } else {
                        ""
                    };
                    return Err(Error::at(
                        *span,
                        format!(
                            "void {what} cannot return a value; declare '-> bool' to return a boolean{hint}"
                        ),
                    ));
                }
                if self.try_lower_inline_branch(
                    expr,
                    &[V2Stmt::Return {
                        span: *span,
                        value: Some(V2Expr::Bool(*span, true)),
                        bare_error: false,
                    }],
                    &[V2Stmt::Return {
                        span: *span,
                        value: Some(V2Expr::Bool(*span, false)),
                        bare_error: false,
                    }],
                    true,
                )? {
                    return Ok(());
                }
                if !self.has_active_cleanups() {
                    self.emit_return_bool_expr(expr)
                } else {
                    // Evaluate return expression BEFORE running cleanups (so cleanups cannot
                    // clobber values read by the return expression), then run LIFO cleanups!
                    if let Some(const_b) = self.try_eval_const_bool(expr) {
                        self.emit_all_cleanups()?;
                        self.emit(mir::Inst::ret(mir::Ret::from(const_b)));
                        Ok(())
                    } else {
                        let ret_loc = self.fresh("ret");
                        self.emit_let(&ret_loc, mir::Opnd::Int(0));
                        self.emit_bool_into_local(expr, &ret_loc)?;
                        self.emit_all_cleanups()?;
                        self.open_if(mir::Cond::cmp(&ret_loc, "!=", mir::Opnd::Int(0)));
                        self.emit(mir::Inst::ret(mir::Ret::True));
                        self.open_else();
                        self.emit(mir::Inst::ret(mir::Ret::False));
                        self.close();
                        Ok(())
                    }
                }
            }
        }
    }
}
