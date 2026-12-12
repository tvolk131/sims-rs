//! Lowering an assignment statement (an arm of the dispatcher).

use super::*;

impl TreeLowerer<'_> {
    /// Lowers an assignment `target op= value` (no `#[pad4]`): an arm of [`Self::lower_stmt_at`].
    pub(super) fn lower_assign_stmt(
        &mut self,
        span: &Span,
        target: &V2Expr,
        op: &V2AssignOp,
        value: &V2Expr,
    ) -> Result<()> {
        self.reject_read_only_sim_slot(target)?;
        self.check_place_mutable(target, *span, "mutate 'self'")?;
        // The draw `place = random(n);` into a direct word is the statement
        // `random(&mut place, n);`, with that statement's bookkeeping (none of an
        // assignment's below); any other draw is assigned below.
        if let Some(draw) = self.builtin_random_value(value)?
            && self.lower_random_assign(target, *op, &draw)?
        {
            return Ok(());
        }
        // `place = random(n) + c;` likewise, then `place += c`.
        if self.lower_random_offset_assign(target, *op, value)? {
            return Ok(());
        }
        // `place = direction_to(..);` measures straight into a direct word.
        if self.lower_direction_assign(target, *op, value)? {
            return Ok(());
        }
        // `place op= f(..).unwrap_or(d);`: the call runs before the store's bookkeeping.
        if is_unwrap_adapter(value) {
            return self.lower_unwrap_assign(*span, target, *op, value);
        }
        let value_aliases_self = *op == V2AssignOp::Set && self.expr_may_alias_self(value);
        let value_restores_self = *op == V2AssignOp::Set && self.expr_restores_self_cursor(value);
        let lval = self.resolve_lvalue(target)?;
        if *op == V2AssignOp::Set {
            if self.is_stack_obj_receiver_expr(target) {
                self.stack_obj_may_be_self = value_aliases_self;
                self.cursor_moved_here = !value_restores_self;
            } else if let LValue::Direct { ref air, .. } = lval {
                let is_local_var = matches!(target, V2Expr::Ident(_, name) if matches!(self.lookup_var(name), Some(Binding::Local { .. })));
                // An argument word (`mut id: ObjectId`, `#[param(i)] let`) is a frame
                // word too: it may hold `self` after `id = self;`.
                let is_frame_word = air.starts_with("temp[")
                    || air.starts_with("local[")
                    || air.starts_with("param[");
                if (is_local_var || is_frame_word) && value_aliases_self {
                    self.record_self_alias(air);
                }
                if (is_local_var || is_frame_word) && value_restores_self {
                    self.saved_self_locals.insert(air.clone());
                    self.own_saved_self = Some(air.clone());
                } else {
                    // Also a write through a `&mut` parameter (`*x = ..`), whose word
                    // is the caller's local.
                    self.forget_saved_self(air);
                }
            }
        } else if let LValue::Direct { ref air, .. } = lval {
            // `x += 1` leaves a number in `x`.
            self.forget_saved_self(air);
        }
        let target_ty = lval.value_type().clone();
        // `place = place.min(b);` is `if place > b { place = b; }` where nothing could
        // tell the two apart; any other `.min` / `.max` value is an `if` value.
        if self.lower_min_max_assign(*span, target, *op, value, &lval)? {
            return Ok(());
        }
        // Handle bitflags `flag_set` / `flag_clear` explicitly (1-based bit index!).
        // An engine word also takes a raw bit number (`w flag_set 3`), lowered below
        // exactly as for an `i16` cell.
        // An `i16` target takes a single flag constant of any bitflags type.
        if matches!(op, V2AssignOp::FlagSet | V2AssignOp::FlagClear)
            && let Some(key) = flag_op_key(&target_ty)
            && let const_bit = self.try_eval_const_bitflag(value, key)?
            && (const_bit.is_some() || is_strict_flags(&target_ty))
        {
            let Some((_, Some(bit))) = const_bit else {
                return Err(Error::at(
                    value.span(),
                    format!(
                        "'.set_bit(...)'/'.clear_bit(...)' on '{}' requires a single flag constant (use '.set(...)' / '.clear(...)' for masks)",
                        self.env.display_value_type(&target_ty)
                    ),
                ));
            };
            return self.emit_lvalue_assign(&lval, *op, &bit.to_string());
        }
        // In-place `temp[k] = if ... { ... } else { ... };` and `temp[k] = match ...`
        // lowering: `temp[k]` has no dynamic index or stack_obj address, so writing each
        // branch directly into `temp[k]` is sound with zero scratch locals when layout is
        // not observable (`!copy_staging()`).
        if *op == V2AssignOp::Set
            && !self.copy_staging()
            && let LValue::Direct { ref air, .. } = lval
            && air.starts_with("temp[")
        {
            if let V2Expr::If {
                span: ispan,
                cond,
                then_value,
                else_value,
            } = value
            {
                let val_ty = self
                    .lower_if_expr(*ispan, cond, then_value, else_value, Some(air), false)?
                    .1;
                if !types_compatible_for_assign(&target_ty, &val_ty) {
                    return Err(Error::at(
                        *span,
                        format!(
                            "cannot assign '{}' expression to '{}' target",
                            self.env.display_value_type(&val_ty),
                            self.env.display_value_type(&target_ty)
                        ),
                    ));
                }
                self.staged_in_place = true;
                return Ok(());
            }
            if let V2Expr::Match {
                span: mspan,
                scrutinee,
                arms,
            } = value
            {
                let val_ty = self
                    .lower_match_expr(*mspan, scrutinee, arms, Some(air), false)?
                    .1;
                if !types_compatible_for_assign(&target_ty, &val_ty) {
                    return Err(Error::at(
                        *span,
                        format!(
                            "cannot assign '{}' expression to '{}' target",
                            self.env.display_value_type(&val_ty),
                            self.env.display_value_type(&target_ty)
                        ),
                    ));
                }
                self.staged_in_place = true;
                return Ok(());
            }
        }
        // `place op= if c { a } else { b };`: each branch assigns the place itself,
        // `if c { place op= a; } else { place op= b; }`, with no `__ifv` scratch local.
        // A trial lowering of the whole `if` value, discarded, first gives every
        // diagnostic the scratch form gives (branch types, diverging branches) in the
        // same order. Only where nothing could tell the two apart
        // ([`in_place_if_store`]): an `i16`, `bool`, enum or bitflags word (never an
        // object, which the cursor tracking follows) that neither aliases nor restores
        // `self` (the tracking would see each branch's store, the last one winning),
        // with a test that does not fold where the place is new to Wave 9A-1 (there
        // the scratch form of a folded test stores one value, and a staging could
        // make `finish` lower the whole object again; v2.21's places keep their
        // in-place fold),
        // and where the scratch copy is not observable (`copy_staging`: a fixed frame,
        // a `#[temp]` loop, a Global 34 read whose Expression pointer would retarget
        // the store, and so on). It counts as a staging, so where the layout turns out
        // observable (a numbered branch target, say) `finish` lowers the object again
        // without it.
        if let V2Expr::If {
            span: ispan,
            cond,
            then_value,
            else_value,
        } = value
            && let LValue::Direct { ref air, .. } = lval
            && matches!(
                target_ty,
                ValueType::I16 | ValueType::Bool | ValueType::Enum(_) | ValueType::Bitflags(_)
            )
            && !value_aliases_self
            && !value_restores_self
            && in_place_if_store(air, *op, &[&**cond, &**then_value, &**else_value])
            && (v2_21_in_place_target(air, &target_ty)
                || self
                    .try_eval_const_bool(cond)
                    .or_else(|| self.try_fold_literal_cond(cond))
                    .is_none())
            && !self.copy_staging()
        {
            self.check_discarded(|c| {
                c.lower_if_expr(*ispan, cond, then_value, else_value, None, false)
                    .map(|_| ())
            })?;
            self.staged_in_place = true;
            let branch = |v: &V2Expr| {
                vec![V2Stmt::Assign {
                    span: *span,
                    target: target.clone(),
                    op: *op,
                    value: v.clone(),
                    pad4: None,
                }]
            };
            return self.lower_desugared_stmt(&V2Stmt::If {
                span: *ispan,
                cond: (**cond).clone(),
                then_body: branch(then_value),
                else_body: branch(else_value),
            });
        }
        // `place op= match s { P => a, .., _ => z };` likewise: one store per arm, under
        // the same guards as the `if` above (a constant scrutinee for a folded test).
        if let V2Expr::Match {
            span: mspan,
            scrutinee,
            arms,
        } = value
            && let LValue::Direct { ref air, .. } = lval
            && matches!(
                target_ty,
                ValueType::I16 | ValueType::Bool | ValueType::Enum(_) | ValueType::Bitflags(_)
            )
            && !value_aliases_self
            && !value_restores_self
            && in_place_if_store(
                air,
                *op,
                &std::iter::once(&**scrutinee)
                    .chain(arms.iter().map(|a| &a.value))
                    .collect::<Vec<_>>(),
            )
            && (v2_21_in_place_target(air, &target_ty)
                || self.const_match_scrutinee(scrutinee).is_none())
            && !self.copy_staging()
        {
            self.check_discarded(|c| {
                c.lower_match_expr(*mspan, scrutinee, arms, None, false)
                    .map(|_| ())
            })?;
            self.staged_in_place = true;
            return self.lower_desugared_stmt(&V2Stmt::Match {
                span: *mspan,
                scrutinee: (**scrutinee).clone(),
                arms: arms
                    .iter()
                    .map(|a| MatchArm {
                        span: a.span,
                        pattern: a.pattern.clone(),
                        body: vec![V2Stmt::Assign {
                            span: *span,
                            target: target.clone(),
                            op: *op,
                            value: a.value.clone(),
                            pad4: None,
                        }],
                    })
                    .collect(),
            });
        }
        // Compact in-place compound arithmetic lowering when target is Direct, alias-free,
        // side-effect-free, and cannot trap partway through! An `as i16` around the
        // arithmetic adds no node.
        let (arith, cast_at) = peel_as_i16(value);
        if *op == V2AssignOp::Set
            && let LValue::Direct { ref air, .. } = lval
            && is_compound_arith_or_neg(arith)
            && self.can_lower_arith_in_place(air, arith, false)
        {
            let mut val_ty = self.lower_arith_into_dest(arith, air, false)?;
            if let Some(at) = cast_at {
                self.check_as_i16_source(at, &val_ty)?;
                val_ty = ValueType::I16;
            }
            if !types_compatible_for_assign(&target_ty, &val_ty) {
                return Err(Error::at(
                    *span,
                    format!(
                        "cannot assign '{}' expression to '{}' target",
                        self.env.display_value_type(&val_ty),
                        self.env.display_value_type(&target_ty)
                    ),
                ));
            }
            return Ok(());
        }
        // A value-returning call into a plain (non-foreign) target reads `temp[N]` directly.
        let raw_call = if matches!(lval, LValue::Direct { .. }) {
            self.try_lower_callable_value_raw(value)?
        } else {
            None
        };
        let (val_air, val_ty) = match raw_call {
            Some(r) => r,
            None => self.lower_value_expr(value)?,
        };
        // Past the constant path, a flag operation takes a raw bit number: a runtime
        // bitflags value is a mask, not a bit.
        if matches!(op, V2AssignOp::FlagSet | V2AssignOp::FlagClear)
            && !matches!(val_ty, ValueType::I16 | ValueType::ObjectId)
        {
            return Err(Error::at(
                value.span(),
                format!(
                    "'.set_bit(...)'/'.clear_bit(...)' takes a single flag constant or an i16 bit number, found '{}'",
                    self.env.display_value_type(&val_ty)
                ),
            ));
        }
        if *op != V2AssignOp::Set {
            match &target_ty {
                ValueType::Bool => {
                    return Err(Error::at(
                        *span,
                        "compound assignment is not allowed on a bool target",
                    ));
                }
                // A Wave 6C-Types-1 engine enum word (`self.pace += 1`) keeps the compound
                // assignments its `i16` cell takes, as an engine bitflags word does.
                ValueType::Enum(_)
                    if keeps_i16_ops(&target_ty)
                        && (val_ty == ValueType::I16 || val_ty == target_ty) => {}
                ValueType::Enum(_) | ValueType::ObjectRef(_) | ValueType::Mutex(_) => {
                    return Err(Error::at(
                        *span,
                        format!(
                            "compound assignment is not allowed on '{}' target",
                            self.env.display_value_type(&target_ty)
                        ),
                    ));
                }
                // An engine word takes any compound assignment from a raw word, or
                // from a word of its own type (`w += world.expansions`), as `w + ..`
                // takes arithmetic.
                ValueType::Bitflags(_)
                    if is_engine_word(&target_ty)
                        && (val_ty == ValueType::I16 || val_ty == target_ty) => {}
                ValueType::Bitflags(_) => {
                    if !matches!(
                        op,
                        V2AssignOp::BitAnd | V2AssignOp::BitOr | V2AssignOp::BitXor
                    ) {
                        return Err(Error::at(
                            *span,
                            format!(
                                "arithmetic assignment is not allowed on bitflags '{}' (use |=, &=, ^=, .set(), or .clear())",
                                self.env.display_value_type(&target_ty)
                            ),
                        ));
                    }
                }
                ValueType::I16 | ValueType::ObjectId => {}
            }
        }
        if !types_compatible_for_assign(&target_ty, &val_ty) {
            return Err(Error::at(
                *span,
                format!(
                    "cannot assign '{}' expression to '{}' target",
                    self.env.display_value_type(&val_ty),
                    self.env.display_value_type(&target_ty)
                ),
            ));
        }
        self.emit_lvalue_assign(&lval, *op, &val_air)
    }
}
