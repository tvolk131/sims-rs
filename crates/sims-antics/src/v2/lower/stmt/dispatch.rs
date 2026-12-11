//! The statement dispatcher: lowering one statement of any kind.

use super::option::OptionPattern;
use super::*;

impl<'a> TreeLowerer<'a> {
    pub(super) fn lower_stmt_at(&mut self, stmt: &V2Stmt) -> Result<()> {
        self.note_decl(stmt);
        if self.inline_call_stack.is_empty() {
            self.stmt_marks
                .push((self.em.mark(), crate::v2::specialize::stmt_span(stmt)));
        }
        match stmt {
            V2Stmt::Let {
                span,
                temp: Some(_),
                ..
            }
            | V2Stmt::LetUninit {
                span,
                temp: Some(_),
                ..
            } => Err(Error::at(
                *span,
                "internal error: a '#[temp(N)] let' reached lowering before 'temp_bindings' rewrote it",
            )),
            V2Stmt::Let {
                span,
                tuple: Some(names),
                init,
                ..
            } => self.lower_tuple_let(*span, names, init),
            V2Stmt::Let {
                span,
                name,
                ty: None,
                init,
                slot: None,
                ..
            } if name == "_" => self.lower_discard_let(*span, init),
            V2Stmt::Let {
                span,
                name,
                ty: None | Some(V2Type::Bool),
                init,
                slot: None,
                ..
            } if iter_combinator(init, "any").is_some() => {
                let search = iter_combinator(init, "any").expect("matched above");
                self.lower_any_let(*span, name, search)
            }
            V2Stmt::Let {
                span,
                name,
                ty,
                init,
                slot,
                ..
            } => self.lower_let(*span, name, ty.as_ref(), init, *slot),
            V2Stmt::LetSome {
                span,
                tuple: Some(names),
                init,
                else_body,
                ..
            } => self.lower_tuple_let_some(*span, names, init, else_body),
            V2Stmt::LetSome {
                span,
                name,
                ty: None,
                init,
                else_body,
                ..
            } if iter_combinator(init, "find").is_some() => {
                let search = iter_combinator(init, "find").expect("matched above");
                self.lower_find_let_else(*span, name, search, else_body)
            }
            V2Stmt::LetSome {
                span,
                name,
                ty,
                init,
                else_body,
                ..
            } => self.lower_let_some(*span, name, ty.as_ref(), init, else_body),
            V2Stmt::IfLetSome {
                span,
                name,
                tuple: None,
                ty: None,
                init,
                then_body,
                else_body,
            } if iter_combinator(init, "find").is_some() => {
                let search = iter_combinator(init, "find").expect("matched above");
                self.lower_find_if_let(*span, name, search, then_body, else_body)
            }
            V2Stmt::IfLetSome {
                span,
                name,
                tuple,
                ty,
                init,
                then_body,
                else_body,
            } => {
                let pattern = tuple.as_deref().map_or(
                    OptionPattern::Single(name, ty.as_ref()),
                    OptionPattern::Tuple,
                );
                self.lower_if_let_some(*span, pattern, init, then_body, else_body)
            }
            V2Stmt::If {
                span,
                cond,
                then_body,
                else_body,
            } if any_test(cond).is_some() => {
                let (negated, search) = any_test(cond).expect("matched above");
                self.lower_any_if(*span, negated, search, then_body, else_body)
            }
            V2Stmt::Return {
                span,
                value: Some(value),
                bare_error: false,
            } if self.tuple_return.is_none() && any_test(value).is_some() => {
                let (negated, search) = any_test(value).expect("matched above");
                self.lower_any_return(*span, negated, search)
            }
            V2Stmt::LetUninit {
                span,
                name,
                ty,
                param: Some(n),
                ..
            } => self.bind_param_word(*span, name, ty, usize::from(*n)),
            V2Stmt::LetUninit {
                span,
                name,
                ty,
                slot,
                param: None,
                temp: _,
                is_mut: _,
            } => {
                let resolved = self.env.resolve_value_type(
                    ty,
                    &self.owner_module,
                    self.in_object_scope,
                    *span,
                )?;
                let air_name = self.local_air_name(name, *slot, *span)?;
                self.emit_decl(&air_name);
                self.bind_var(
                    name.clone(),
                    Binding::Local {
                        air_name,
                        ty: resolved,
                    },
                );
                Ok(())
            }
            V2Stmt::Assign {
                span,
                target,
                op,
                value,
                pad4: Some(byte),
            } => self.lower_padded_assign(*span, target, *op, value, *byte),
            V2Stmt::Assign {
                span,
                target,
                op,
                value,
                pad4: None,
            } => {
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
                let value_restores_self =
                    *op == V2AssignOp::Set && self.expr_restores_self_cursor(value);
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
                        ValueType::I16
                            | ValueType::Bool
                            | ValueType::Enum(_)
                            | ValueType::Bitflags(_)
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
                        ValueType::I16
                            | ValueType::Bool
                            | ValueType::Enum(_)
                            | ValueType::Bitflags(_)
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
            V2Stmt::Guard {
                span,
                name,
                init,
                body,
            } => self.lower_guard(*span, name, init, body),
            V2Stmt::Release {
                span, name, defuse, ..
            } => self.lower_release(*span, name, *defuse),
            V2Stmt::While {
                span,
                cond,
                cancel_on_abort,
                body,
                label,
            } => {
                let jump = self.loop_label(*span, label.as_deref(), body)?;
                let lp = air_loop_label(jump.as_ref());
                self.note_loop_raw_cursor(Some(cond), body);
                if *cancel_on_abort && matches!(self.tree_ctx, TreeContext::ObjectSelf) {
                    return Err(Error::at(
                        *span,
                        "'cancel_on_abort' requires a Sim interaction context (not available in init/main)",
                    ));
                }
                if *cancel_on_abort && self.in_glue() {
                    return Err(Error::at(
                        *span,
                        "'cancel_on_abort' is not allowed inside an 'on_drop' closure",
                    ));
                }
                let folded = self
                    .try_eval_const_bool_inner(cond, true)
                    .or_else(|| self.try_fold_literal_cond(cond));
                if folded.is_some() {
                    self.check_folded_cond(cond)?;
                }
                // A constant-false loop never runs: its body is only checked.
                if folded == Some(false) {
                    return self.check_dead_body(body, true, jump);
                }
                let cancel_flag = if *cancel_on_abort {
                    let f = self.fresh("abort");
                    self.emit_let(&f, mir::Opnd::Int(0));
                    Some(f)
                } else {
                    None
                };
                // `loop { }` / `while true { }` (or a literal-true comparison) lower to `.air`
                // `while true`, which has no condition node at all.
                let header = if folded == Some(true) {
                    Some(mir::Cond::from("true"))
                } else if self.is_pure_simple_air_cond(cond) {
                    self.try_lower_simple_air_cond(cond)?
                } else {
                    None
                };
                let after_loop = self.next_ignores_last_result;
                let before_loop_stack_self = self.stack_obj_may_be_self;
                let before_loop_cursor_moved = self.cursor_moved_here;
                if self.explicit_stack_obj
                    && ExplicitStackOps::for_tree().in_stmts(
                        body,
                        self.env,
                        &self.owner_module,
                        self.in_object_scope,
                    )
                {
                    self.cursor_moved_here = true;
                }
                let (
                    break_stack_self,
                    break_cursor_moved,
                    cont_stack_self,
                    cont_cursor_moved,
                    cond_exit_stack_self,
                    cond_exit_cursor_moved,
                ) = if let Some(simple_cond) = header {
                    let continue_ignores = if simple_cond == "true" {
                        self.stmts_ignore_last_result(body, false)
                    } else {
                        self.expr_starts_with_infallible_test(cond)
                    };
                    self.open_while(lp.as_deref(), &simple_cond);
                    self.push_scope(ScopeFrame {
                        cleanups: Vec::new(),
                        is_loop_body: true,
                        is_fn_root: false,
                        is_air_while: true,
                        owner_glue_id: self.current_glue_id,
                        cancel_flag: cancel_flag.clone(),
                        restore_stack_on_break: false,
                        continue_step: None,
                        jump: jump.clone(),
                        break_ignores_last_result: after_loop,
                        continue_ignores_last_result: continue_ignores,
                        ..ScopeFrame::block()
                    });
                    // The test's true exit runs the body (falling off it, the test again);
                    // its false exit, what follows the loop. Breaks resolve in this scope.
                    self.note_negation(
                        cond,
                        cancel_flag.is_none()
                            && self.stmts_ignore_last_result(body, continue_ignores),
                        after_loop,
                    );
                    if let Some(flag) = &cancel_flag {
                        self.open_if(mir::Cond::cmp(
                            "my.person.priority",
                            "==",
                            mir::Opnd::Int(0),
                        ));
                        self.emit_store(flag, ":=", "1");
                        self.emit(mir::Inst::brk(None));
                        self.close();
                    }
                    self.next_ignores_last_result = continue_ignores;
                    let res = self.lower_stmts(body);
                    self.next_ignores_last_result = after_loop;
                    let jf = self.cleanup_scopes.last().expect("while scope balanced");
                    let jumps = (
                        jf.break_stack_obj_may_be_self,
                        jf.break_cursor_moved_here,
                        jf.continue_stack_obj_may_be_self,
                        jf.continue_cursor_moved_here,
                        false,
                        false,
                    );
                    let pop_res = self.pop_scope_and_run_cleanups();
                    self.close();
                    res.and(pop_res)?;
                    jumps
                } else {
                    // The test lowers through a `while true` and its exit: not noted quiet.
                    self.note_negation(cond, false, false);
                    self.open_loop(lp.as_deref());
                    self.push_scope(ScopeFrame {
                        cleanups: Vec::new(),
                        is_loop_body: true,
                        is_fn_root: false,
                        is_air_while: true,
                        owner_glue_id: self.current_glue_id,
                        cancel_flag: cancel_flag.clone(),
                        restore_stack_on_break: false,
                        continue_step: None,
                        jump: jump.clone(),
                        break_ignores_last_result: after_loop,
                        continue_ignores_last_result: false,
                        ..ScopeFrame::block()
                    });
                    if let Some(flag) = &cancel_flag {
                        self.open_if(mir::Cond::cmp(
                            "my.person.priority",
                            "==",
                            mir::Opnd::Int(0),
                        ));
                        self.emit_store(flag, ":=", "1");
                        self.emit(mir::Inst::brk(None));
                        self.close();
                    }
                    // The condition is tested at the top of every pass. One that lowers to a
                    // single `.air` condition (a call, `!f()`) needs no local to hold it. The
                    // exit swaps the test's exits rather than inverting it, so the body starts
                    // after the test came out as the source wrote it.
                    let mut continue_ignores = false;
                    // A tree of `&&` / `||` / `!` over simple tests jumps out on its own exits,
                    // its first test at the top of every pass.
                    let tree_body_quiet = cancel_flag.is_none()
                        && self.stmts_ignore_last_result(
                            body,
                            self.expr_starts_with_infallible_test(cond),
                        );
                    let tree_exit =
                        self.try_lower_logic_tree_exit(cond, tree_body_quiet, after_loop);
                    let cond_res = if let Err(e) = tree_exit {
                        Err(e)
                    } else if let Ok(Some((stack_self, cursor_moved, ignores))) = tree_exit {
                        continue_ignores = self.expr_starts_with_infallible_test(cond);
                        self.note_exit_negations(cond, &ignores, tree_body_quiet, after_loop);
                        self.stack_obj_may_be_self = stack_self;
                        self.cursor_moved_here = cursor_moved;
                        Ok(())
                    } else {
                        let cond_res = match self.try_lower_simple_air_cond(cond) {
                            Ok(Some(test)) => {
                                continue_ignores = self.expr_starts_with_infallible_test(cond);
                                self.open_if(test.swap_exits());
                                Ok(())
                            }
                            Ok(None) => {
                                let cond_loc = self.fresh("wcond");
                                self.emit_let(&cond_loc, mir::Opnd::Int(0));
                                let r = self.emit_bool_into_local(cond, &cond_loc);
                                self.open_if(mir::Cond::cmp(&cond_loc, "==", mir::Opnd::Int(0)));
                                r
                            }
                            Err(e) => Err(e),
                        };
                        self.emit(mir::Inst::brk(None));
                        self.close();
                        cond_res
                    };
                    // When the condition evaluates to false, the `break` exits the loop
                    // carrying the cursor state produced by evaluating `cond` (even if `body`
                    // always diverges).
                    let cond_exit_stack_self = self.stack_obj_may_be_self;
                    let cond_exit_cursor_moved = self.cursor_moved_here;
                    if let Some(frame) = self.cleanup_scopes.last_mut() {
                        frame.continue_ignores_last_result = continue_ignores;
                    }
                    self.next_ignores_last_result = continue_ignores;
                    let body_res = cond_res.and_then(|()| self.lower_stmts(body));
                    self.next_ignores_last_result = after_loop;
                    let jf = self.cleanup_scopes.last().expect("while scope balanced");
                    let jumps = (
                        jf.break_stack_obj_may_be_self,
                        jf.break_cursor_moved_here,
                        jf.continue_stack_obj_may_be_self,
                        jf.continue_cursor_moved_here,
                        cond_exit_stack_self,
                        cond_exit_cursor_moved,
                    );
                    let pop_res = self.pop_scope_and_run_cleanups();
                    self.close();
                    body_res.and(pop_res)?;
                    jumps
                };
                let body_falls_through = !self.stmts_always_leave(body);
                let backedge_stack_self = before_loop_stack_self
                    || (body_falls_through && self.stack_obj_may_be_self)
                    || cont_stack_self;
                let backedge_cursor_moved = before_loop_cursor_moved
                    || (body_falls_through && self.cursor_moved_here)
                    || cont_cursor_moved;
                let mut exit_stack_self =
                    backedge_stack_self || break_stack_self || cond_exit_stack_self;
                let mut exit_cursor_moved =
                    backedge_cursor_moved || break_cursor_moved || cond_exit_cursor_moved;
                // Fixpoint pass for loops: if the body (or condition, or a `continue` edge)
                // restored `stack_obj` to a self alias or moved the cursor, re-check the loop
                // condition & body under the widened post-iteration state so second-iteration
                // `&self` / cursor violations and widened break/condition exit edges are caught
                // even when the loop entered with `stack_obj` moved off `self`.
                if self.checking_dead == 0
                    && ((!before_loop_stack_self && backedge_stack_self)
                        || (!before_loop_cursor_moved && backedge_cursor_moved))
                {
                    self.stack_obj_may_be_self = backedge_stack_self;
                    self.cursor_moved_here = backedge_cursor_moved;
                    self.check_loop_recheck(|this| {
                        this.push_scope(ScopeFrame {
                            is_loop_body: true,
                            is_air_while: true,
                            owner_glue_id: this.current_glue_id,
                            jump: jump.clone(),
                            ..ScopeFrame::block()
                        });
                        let r_cond = if folded.is_none() {
                            this.try_lower_simple_air_cond(cond).and_then(|opt| {
                                if opt.is_none() {
                                    let tmp = this.fresh("wcond_recheck");
                                    this.emit_let(&tmp, mir::Opnd::Int(0));
                                    this.emit_bool_into_local(cond, &tmp)
                                } else {
                                    Ok(())
                                }
                            })
                        } else {
                            Ok(())
                        };
                        if folded.is_none() {
                            exit_stack_self |= this.stack_obj_may_be_self;
                            exit_cursor_moved |= this.cursor_moved_here;
                        }
                        let r_body = r_cond.and_then(|()| this.lower_stmts(body));
                        let recheck_jf = this.cleanup_scopes.last().expect("while recheck scope");
                        exit_stack_self |= recheck_jf.break_stack_obj_may_be_self;
                        exit_cursor_moved |= recheck_jf.break_cursor_moved_here;
                        let r_pop = this.pop_scope_and_run_cleanups();
                        r_body.and(r_pop)
                    })?;
                }
                self.stack_obj_may_be_self = exit_stack_self;
                self.cursor_moved_here = exit_cursor_moved;
                if let Some(inner_flag) = &cancel_flag
                    && let Some((_, outer_flag)) = self.enclosing_cancel_flag()
                {
                    self.open_if(mir::Cond::cmp(inner_flag, "!=", mir::Opnd::Int(0)));
                    self.emit_store(&outer_flag, ":=", "1");
                    self.close();
                }
                self.emit_inline_fn_return_propagation(None)?;
                self.emit_cancel_propagation(None)?;
                Ok(())
            }
            V2Stmt::ForEach {
                span,
                binding,
                iter,
                cancel_on_abort,
                body,
                else_body,
                label,
            } => {
                if let ForEachIter::SetToNext { .. } = iter {
                    // `cursor::desugar_file` rewrites each walk of a statement list.
                    return Err(Error::at(
                        *span,
                        "a 'SetToNext' walk cannot be written here: walk in a statement list of a tree, hook or helper body",
                    ));
                }
                if let ForEachIter::Anim(chain) = iter {
                    return self.lower_anim_for(*span, binding, chain, body, label.as_ref());
                }
                if let ForEachIter::Take { inner, count } = iter {
                    return self.lower_take_for(
                        *span,
                        binding,
                        inner,
                        count,
                        body,
                        else_body.as_deref(),
                        label.as_ref(),
                    );
                }
                let jump = self.loop_label(*span, label.as_deref(), body)?;
                let lp = air_loop_label(jump.as_ref());
                // Whether the cursor may rest off the entry object when the loop starts (a raw
                // move in its own body only matters from the second iteration on).
                let moved_before = self.cursor_may_be_moved();
                // The exhaustion block runs once, after the loop.
                self.note_loop_raw_cursor(None, body);
                if let ForEachIter::Range {
                    start,
                    end,
                    inclusive,
                    rev,
                    temp,
                } = iter
                {
                    if *cancel_on_abort && matches!(self.tree_ctx, TreeContext::ObjectSelf) {
                        return Err(Error::at(
                            *span,
                            "'cancel_on_abort' requires a Sim interaction context (not available in init/main)",
                        ));
                    }
                    if *cancel_on_abort && self.in_glue() {
                        return Err(Error::at(
                            *span,
                            "'cancel_on_abort' is not allowed inside an 'on_drop' closure",
                        ));
                    }
                    if binding == "_"
                        && !*inclusive
                        && !*rev
                        && temp.is_none()
                        && matches!(start, V2Expr::Int(_, 0))
                    {
                        return self.lower_counted_for(end, *cancel_on_abort, body, jump);
                    }
                    return self.lower_range_for(
                        binding,
                        start,
                        end,
                        *inclusive,
                        *rev,
                        *temp,
                        *cancel_on_abort,
                        body,
                        jump,
                    );
                }
                if else_body.as_deref().is_some_and(stmts_exit_loop) {
                    return Err(Error::at(
                        *span,
                        "'break' or 'continue' in 'for ... else' cannot target an enclosing loop",
                    ));
                }
                let else_diverges = else_body.as_deref().is_some_and(|stmts| {
                    stmts_always_return(stmts, self.env, &self.owner_module, self.in_object_scope)
                });
                // `stack_obj` itself is the cursor when the body can use it without
                // accidentally observing or replacing the incoming frame value.
                let stack_cursor = matches!(
                    iter,
                    ForEachIter::ObjectsByGuid(_) | ForEachIter::LotSims | ForEachIter::LotObjects
                ) && !self.explicit_stack_obj
                    && self.active_inline_fn.is_none()
                    && !self.in_glue()
                    && !self.has_active_cleanups()
                    && (else_body.is_none() || else_diverges)
                    && body.iter().all(|s| self.cursor_stmt_ok(s, binding));
                // Only a loop that moves the stack object restores it: a redundant store would
                // replace the iterator's false result, which the exhaustion block may read
                // (`gosub_found_action` in raw code).
                let sim_name = match &self.tree_ctx {
                    TreeContext::SimOnObject { sim_name } => Some(sim_name.clone()),
                    TreeContext::ObjectSelf => None,
                };
                let restore_on_exhaustion = else_body.is_some()
                    && !self.explicit_stack_obj
                    && (stack_cursor
                        || stmts_may_clobber_stack_obj(
                            body,
                            self.env,
                            &self.owner_module,
                            self.in_object_scope,
                            sim_name.as_deref(),
                            0,
                        ));
                let restore_on_break = restore_on_exhaustion && !else_diverges;
                // After `stack_obj = o;` (or a raw move) the loop's exits put back the cursor it
                // started on, not the entry object.
                let loop_saved = if (else_body.is_none() || restore_on_exhaustion)
                    && !self.explicit_stack_obj
                    && moved_before
                {
                    self.save_stack_obj_for_move()
                } else {
                    None
                };
                let iter_var = if stack_cursor {
                    "stack_obj".to_owned()
                } else {
                    self.fresh(&format!("v_{binding}"))
                };
                let init_line = if stack_cursor {
                    mir::StackObjOp::Set("0").inst()
                } else {
                    mir::Inst::let_(&iter_var, mir::Opnd::Int(0))
                };
                let mut parts_root_opt = None;
                let mut iter_may_alias_self = false;
                let own_lead_guid = self
                    .env
                    .object_schemas
                    .get(&self.env.self_object_key)
                    .map(|s| s.lead_guid);
                let (step, binding_ty) = match iter {
                    ForEachIter::Range { .. }
                    | ForEachIter::Anim(_)
                    | ForEachIter::Take { .. }
                    | ForEachIter::SetToNext { .. } => {
                        unreachable!("handled above")
                    }
                    ForEachIter::ObjectsByGuid(guid_expr) => {
                        let guid = self.resolve_guid_expr(guid_expr)?;
                        if own_lead_guid == Some(guid) {
                            iter_may_alias_self = true;
                        }
                        self.emit(init_line.clone());
                        (format!("guid, {guid:#010x}"), ValueType::ObjectId)
                    }
                    ForEachIter::LotSims | ForEachIter::LotObjects => {
                        let mode = if matches!(iter, ForEachIter::LotSims) {
                            "person"
                        } else {
                            "all"
                        };
                        self.emit(init_line.clone());
                        (mode.to_owned(), ValueType::ObjectId)
                    }
                    ForEachIter::ObjectsOf { span, object_type } => {
                        let schema = self
                            .env
                            .lookup_object_schema(
                                &self.owner_module,
                                object_type,
                                self.in_object_scope,
                            )
                            .ok_or_else(|| {
                                Error::at(
                                    *span,
                                    format!(
                                        "unknown object type '{object_type}' in 'objects_of::<{object_type}>()' (import it with 'use ...::{object_type};')"
                                    ),
                                )
                            })?;
                        let guid = schema.lead_guid;
                        let key = schema.canonical_key.clone();
                        if key == self.env.self_object_key {
                            iter_may_alias_self = true;
                        }
                        self.emit_let(&iter_var, mir::Opnd::Int(0));
                        (format!("guid, {guid:#010x}"), ValueType::ObjectRef(key))
                    }
                    ForEachIter::SelfParts => {
                        let root_expr = match self.tree_ctx {
                            TreeContext::ObjectSelf => {
                                let root_loc = self.fresh("parts_root");
                                self.emit_let(&root_loc, "my.id");
                                root_loc
                            }
                            TreeContext::SimOnObject { .. } => {
                                if self.has_self_obj_local {
                                    "__self_obj".to_owned()
                                } else {
                                    let root_loc = self.fresh("parts_root");
                                    self.stack_op(mir::StackObjOp::Save(&root_loc));
                                    root_loc
                                }
                            }
                        };
                        self.emit_let(&iter_var, &root_expr);
                        parts_root_opt = Some(root_expr);
                        (
                            "part".to_owned(),
                            ValueType::ObjectRef(self.env.self_object_key.clone()),
                        )
                    }
                };
                let step = format!("set_to_next({step}, dest: {iter_var})");
                if else_body.is_some() {
                    self.open_loop(lp.as_deref());
                } else {
                    self.open_while(lp.as_deref(), &step);
                }
                if let Some(root_expr) = &parts_root_opt
                    && else_body.is_none()
                {
                    self.open_if(mir::Cond::cmp(&iter_var, "==", root_expr));
                    self.emit(mir::Inst::brk(None));
                    self.close();
                }
                let after_loop = self.next_ignores_last_result;
                let continue_ignores = !matches!(iter, ForEachIter::SelfParts);
                let own_air_label = jump.as_ref().and_then(|j| j.air.clone());
                self.push_scope(ScopeFrame {
                    cleanups: Vec::new(),
                    is_loop_body: true,
                    is_fn_root: false,
                    is_air_while: true,
                    owner_glue_id: self.current_glue_id,
                    cancel_flag: None,
                    restore_stack_on_break: restore_on_break,
                    continue_step: None,
                    jump: jump.clone(),
                    // Every exit of a loop without `else` restores; with one, a `break` does
                    // exactly when the loop may move the stack object (`restore_on_exhaustion`
                    // before the body is seen).
                    exit_restores_stack: else_body.is_none() || restore_on_exhaustion,
                    loop_saved_cursor: loop_saved.clone(),
                    break_ignores_last_result: after_loop,
                    continue_ignores_last_result: continue_ignores,
                    ..ScopeFrame::block()
                });
                if else_body.is_some() {
                    // A successful iteration goes back to the test. Falling through the test
                    // (or wrapping to the root part) reaches the single exhaustion block.
                    self.open_if(&step);
                    if let Some(root_expr) = &parts_root_opt {
                        self.open_if(mir::Cond::negate(mir::Cond::cmp(
                            &iter_var, "==", root_expr,
                        )));
                    }
                }
                if iter_may_alias_self {
                    self.record_self_alias(&iter_var);
                }
                self.bind_var(
                    binding.clone(),
                    Binding::Local {
                        air_name: iter_var,
                        ty: binding_ty,
                    },
                );
                let before_foreach_stack_self = self.stack_obj_may_be_self;
                let before_foreach_cursor_moved = self.cursor_moved_here;
                let body_start = self.em.mark();
                self.next_ignores_last_result = continue_ignores;
                let res = self.lower_stmts(body);
                self.next_ignores_last_result = after_loop;
                let jf = self.cleanup_scopes.last().expect("foreach scope balanced");
                let (
                    mut break_stack_self,
                    mut break_cursor_moved,
                    cont_stack_self,
                    cont_cursor_moved,
                ) = (
                    jf.break_stack_obj_may_be_self,
                    jf.break_cursor_moved_here,
                    jf.continue_stack_obj_may_be_self,
                    jf.continue_cursor_moved_here,
                );
                let pop_res = self.pop_scope_and_run_cleanups();
                res.and(pop_res)?;
                let body_falls_through = !self.stmts_always_leave(body);
                let mut backedge_stack_self = before_foreach_stack_self
                    || (body_falls_through && self.stack_obj_may_be_self)
                    || cont_stack_self;
                let mut backedge_cursor_moved = before_foreach_cursor_moved
                    || (body_falls_through && self.cursor_moved_here)
                    || cont_cursor_moved;
                if self.checking_dead == 0
                    && ((!before_foreach_stack_self && backedge_stack_self)
                        || (!before_foreach_cursor_moved && backedge_cursor_moved))
                {
                    self.stack_obj_may_be_self = backedge_stack_self;
                    self.cursor_moved_here = backedge_cursor_moved;
                    self.check_loop_recheck(|this| {
                        this.push_scope(ScopeFrame {
                            is_loop_body: true,
                            is_air_while: true,
                            owner_glue_id: this.current_glue_id,
                            jump: jump.clone(),
                            ..ScopeFrame::block()
                        });
                        let recheck_var = this.fresh("fe_recheck");
                        if iter_may_alias_self {
                            this.record_self_alias(&recheck_var);
                        }
                        this.bind_var(
                            binding.clone(),
                            Binding::Local {
                                air_name: recheck_var,
                                ty: match iter {
                                    ForEachIter::ObjectsOf { object_type, .. } => {
                                        let key = this
                                            .env
                                            .lookup_object_schema(
                                                &this.owner_module,
                                                object_type,
                                                this.in_object_scope,
                                            )
                                            .map(|s| s.canonical_key.clone())
                                            .unwrap_or_default();
                                        ValueType::ObjectRef(key)
                                    }
                                    ForEachIter::SelfParts => {
                                        ValueType::ObjectRef(this.env.self_object_key.clone())
                                    }
                                    _ => ValueType::ObjectId,
                                },
                            },
                        );
                        let r = this.lower_stmts(body);
                        let recheck_jf = this.cleanup_scopes.last().expect("foreach recheck scope");
                        break_stack_self |= recheck_jf.break_stack_obj_may_be_self;
                        break_cursor_moved |= recheck_jf.break_cursor_moved_here;
                        backedge_stack_self |= recheck_jf.continue_stack_obj_may_be_self;
                        backedge_cursor_moved |= recheck_jf.continue_cursor_moved_here;
                        let p = this.pop_scope_and_run_cleanups();
                        if body_falls_through {
                            backedge_stack_self |= this.stack_obj_may_be_self;
                            backedge_cursor_moved |= this.cursor_moved_here;
                        }
                        r.and(p)
                    })?;
                }
                let exit_stack_self = backedge_stack_self || break_stack_self;
                let exit_cursor_moved = backedge_cursor_moved || break_cursor_moved;
                // The exhaustion block sees the iterator's false result, which a restore store
                // would replace: restore only if an iteration may leave the stack object moved
                // (a field read through `item` moves it back itself).
                let restore_line = mir::StackObjOp::Set(match &loop_saved {
                    Some(saved) => saved,
                    None if self.has_self_obj_local => mir::SELF_OBJ,
                    None => mir::SAVED_STACK_OBJ,
                })
                .inst();
                let (pass_moved, break_moved) = super::mir::body_may_leave_stack_obj_moved(
                    self.em.since(body_start),
                    &restore_line,
                    own_air_label.as_deref(),
                );
                // With a diverging `else`, a `break` does not restore on its own edge
                // (`restore_on_break`): the restore after the loop covers it.
                let restore_after_break =
                    restore_on_exhaustion && else_diverges && (stack_cursor || break_moved);
                let restore_on_exhaustion = restore_on_exhaustion && (stack_cursor || pass_moved);
                if let Some(else_body) = else_body {
                    self.emit(mir::Inst::cont(None));
                    if parts_root_opt.is_some() {
                        self.close();
                    }
                    self.close();
                    if restore_on_exhaustion {
                        self.emit_loop_stack_restore(loop_saved.as_deref());
                    }
                    // Exhaustion enters `else` with the backedge/entry cursor state (never a
                    // `break` edge); after the loop, join `else`'s fallthrough with `break`.
                    self.stack_obj_may_be_self = backedge_stack_self;
                    self.cursor_moved_here = backedge_cursor_moved;
                    // Inline returns and cancellation still use the emitted AIR loop to
                    // propagate outwards. Source loop exits here were rejected above.
                    self.push_scope(ScopeFrame {
                        is_air_while: true,
                        ..ScopeFrame::block()
                    });
                    let res = self.lower_stmts(else_body);
                    let pop_res = self.pop_scope_and_run_cleanups();
                    res.and(pop_res)?;
                    self.emit(mir::Inst::brk(None));
                    let else_falls = !else_diverges && !self.stmts_always_leave(else_body);
                    self.stack_obj_may_be_self =
                        (else_falls && self.stack_obj_may_be_self) || break_stack_self;
                    self.cursor_moved_here =
                        (else_falls && self.cursor_moved_here) || break_cursor_moved;
                } else {
                    self.stack_obj_may_be_self = exit_stack_self;
                    self.cursor_moved_here = exit_cursor_moved;
                }
                self.close();
                if else_body.is_none()
                    || (restore_on_exhaustion && else_diverges)
                    || restore_after_break
                {
                    self.emit_restore_stack_obj(loop_saved.as_deref());
                }
                let restore = restore_on_break.then_some(loop_saved.as_deref());
                self.emit_inline_fn_return_propagation(restore)?;
                self.emit_cancel_propagation(restore)?;
                Ok(())
            }
            V2Stmt::If {
                span: _,
                cond,
                then_body,
                else_body,
            } => {
                // Constant-fold literal boolean conditions (e.g. from `bool` params) and literal
                // comparisons (`kind == Menu::Meal` with a constant helper argument). The
                // untaken branch is still lowered (and discarded) so it stays checked.
                if let Some(const_b) = self
                    .try_eval_const_bool(cond)
                    .or_else(|| self.try_fold_literal_cond(cond))
                {
                    self.check_folded_cond(cond)?;
                    let (chosen, dead) = if const_b {
                        (then_body, else_body)
                    } else {
                        (else_body, then_body)
                    };
                    self.check_dead_branch(dead)?;
                    self.push_scope(ScopeFrame::block());
                    let r = self.lower_stmts(chosen);
                    let p = self.pop_scope_and_run_cleanups();
                    return r.and(p);
                }
                let after = self.next_ignores_last_result;
                self.note_negation(
                    cond,
                    self.stmts_ignore_last_result(then_body, after),
                    self.stmts_ignore_last_result(else_body, after),
                );

                // `if [!]obj.run_functional(..)` branches on the primitive itself; each arm
                // restores `stack_obj` first.
                if let Some((negated, receiver, args, rspan, change_icon)) =
                    run_functional_test(cond)
                {
                    let PreparedFunctional {
                        prim,
                        saved_stack_obj,
                        ..
                    } = self.prepare_run_functional(receiver, args, rspan, change_icon)?;
                    let before_stack_self = self.stack_obj_may_be_self;
                    let before_cursor_moved = self.cursor_moved_here;
                    self.open_if(if negated {
                        mir::Cond::negate(&prim)
                    } else {
                        mir::Cond::from(&prim)
                    });
                    self.emit_stack_restore(&saved_stack_obj);
                    self.push_scope(ScopeFrame::block());
                    let r1 = self.lower_stmts(then_body);
                    let p1 = self.pop_scope_and_run_cleanups();
                    let then_falls = !self.stmts_always_leave(then_body);
                    let after_then_stack_self = then_falls && self.stack_obj_may_be_self;
                    let after_then_cursor_moved = then_falls && self.cursor_moved_here;
                    let mark = self.em.mark();
                    self.open_else();
                    let restore_at = self.em.mark();
                    self.emit_stack_restore(&saved_stack_obj);
                    let restored = self.em.mark() != restore_at;
                    self.stack_obj_may_be_self = before_stack_self;
                    self.cursor_moved_here = before_cursor_moved;
                    self.push_scope(ScopeFrame::block());
                    let r2 = self.lower_stmts(else_body);
                    let p2 = self.pop_scope_and_run_cleanups();
                    let else_falls = !self.stmts_always_leave(else_body);
                    let after_else_stack_self = else_falls && self.stack_obj_may_be_self;
                    let after_else_cursor_moved = else_falls && self.cursor_moved_here;
                    if else_body.is_empty() && !restored {
                        self.em.truncate(mark);
                    }
                    self.close();
                    self.stack_obj_may_be_self = after_then_stack_self || after_else_stack_self;
                    self.cursor_moved_here = after_then_cursor_moved || after_else_cursor_moved;
                    return r1.and(p1).and(r2).and(p2);
                }

                if self.try_lower_inline_branch(cond, then_body, else_body, false)? {
                    return Ok(());
                }

                if self.try_lower_short_circuit_if(
                    cond,
                    ArmBody::Stmts(then_body),
                    ArmBody::Stmts(else_body),
                    None,
                )? || self.try_lower_logic_tree_if(
                    cond,
                    ArmBody::Stmts(then_body),
                    ArmBody::Stmts(else_body),
                    None,
                )? {
                    return Ok(());
                }
                // A chain lowered another way: its leaves are not noted quiet.
                if matches!(
                    cond,
                    V2Expr::Binary {
                        op: V2BinOp::And | V2BinOp::Or,
                        ..
                    }
                ) || is_logic_tree(cond)
                {
                    self.note_negations_loud(cond);
                }

                let cond_text = if let Some(simple) = self.try_lower_simple_air_cond(cond)? {
                    simple
                } else {
                    let c = self.fresh("cond");
                    self.emit_let(&c, mir::Opnd::Int(0));
                    self.emit_bool_into_local(cond, &c)?;
                    mir::Cond::cmp(&c, "!=", mir::Opnd::Int(0))
                };

                let before_stack_self = self.stack_obj_may_be_self;
                let before_cursor_moved = self.cursor_moved_here;
                self.open_if(&cond_text);
                self.push_scope(ScopeFrame::block());
                let r1 = self.lower_stmts(then_body);
                let p1 = self.pop_scope_and_run_cleanups();
                let then_falls = !self.stmts_always_leave(then_body);
                let after_then_stack_self = then_falls && self.stack_obj_may_be_self;
                let after_then_cursor_moved = then_falls && self.cursor_moved_here;
                if else_body.is_empty() {
                    self.stack_obj_may_be_self = before_stack_self || after_then_stack_self;
                    self.cursor_moved_here = before_cursor_moved || after_then_cursor_moved;
                    self.close();
                    r1.and(p1)
                } else {
                    self.stack_obj_may_be_self = before_stack_self;
                    self.cursor_moved_here = before_cursor_moved;
                    self.open_else();
                    self.push_scope(ScopeFrame::block());
                    let r2 = self.lower_stmts(else_body);
                    let p2 = self.pop_scope_and_run_cleanups();
                    let else_falls = !self.stmts_always_leave(else_body);
                    let after_else_stack_self = else_falls && self.stack_obj_may_be_self;
                    let after_else_cursor_moved = else_falls && self.cursor_moved_here;
                    self.close();
                    self.stack_obj_may_be_self = after_then_stack_self || after_else_stack_self;
                    self.cursor_moved_here = after_then_cursor_moved || after_else_cursor_moved;
                    r1.and(p1).and(r2).and(p2)
                }
            }
            V2Stmt::Match {
                span,
                scrutinee,
                arms,
            } => self.lower_match(*span, scrutinee, arms),
            V2Stmt::Break {
                span,
                label: Some(label),
            } => self.emit_labelled_jump(*span, label, false),
            V2Stmt::Continue {
                span,
                label: Some(label),
            } => self.emit_labelled_jump(*span, label, true),
            V2Stmt::Block {
                span,
                label,
                body,
                is_unsafe,
            } => {
                // An `unsafe { }` block has no label to jump to: it scopes its statements and
                // builds what they build.
                let jump = if *is_unsafe {
                    None
                } else {
                    self.loop_label(*span, Some(label), body)?
                };
                let air = jump.as_ref().and_then(|j| j.air.clone());
                if let Some(air) = &air {
                    self.open_block(air);
                }
                self.push_scope(ScopeFrame {
                    owner_glue_id: self.current_glue_id,
                    jump,
                    // A `let` chain's block is no source label: jumps of the loops around it
                    // pass through it, as they pass the nested `if`s it spells.
                    is_label_block: !*is_unsafe && !crate::v2::ast::is_let_chain_label(label),
                    break_ignores_last_result: self.next_ignores_last_result,
                    ..ScopeFrame::block()
                });
                let res = self.lower_stmts(body);
                let jf = self.cleanup_scopes.last().expect("block scope balanced");
                let break_stack_self = jf.break_stack_obj_may_be_self;
                let break_cursor_moved = jf.break_cursor_moved_here;
                let pop_res = self.pop_scope_and_run_cleanups();
                self.stack_obj_may_be_self |= break_stack_self;
                self.cursor_moved_here |= break_cursor_moved;
                if air.is_some() {
                    self.close();
                }
                res.and(pop_res)
            }
            V2Stmt::Break { span, label: None } => {
                self.emit_loop_cleanups(*span, false)?;
                self.emit(mir::Inst::brk(None));
                Ok(())
            }
            V2Stmt::Continue { span, label: None } => {
                self.emit_loop_cleanups(*span, true)?;
                self.emit(mir::Inst::cont(None));
                Ok(())
            }
            V2Stmt::Return {
                span,
                value,
                bare_error,
            } => {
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
                        let Some(b) =
                            self.lower_option_helper_return(*span, value.as_ref(), slot, ty)?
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
            V2Stmt::ReturnError { span, via } => {
                if self.in_glue() {
                    let what = via.spelling();
                    return Err(Error::at(
                        *span,
                        format!("'{what}' cannot exit out of an 'on_drop' closure"),
                    ));
                }
                // Exits the whole BHAV (even from an inlined helper), so every active cleanup runs.
                self.emit_cleanups_down_to(0)?;
                self.emit(mir::Inst::ret(mir::Ret::Error));
                Ok(())
            }
            V2Stmt::Expr { span: _, expr } => self.lower_expr_stmt(expr),
            V2Stmt::RawAir { span, code } => {
                if self.inherit_tree {
                    if self.checking_discarded == 0 {
                        self.inherit_mutates_me = true;
                        self.inherit_mutates_stack_obj = true;
                    }
                } else if self.readonly_self_context || self.self_receiver == SelfReceiver::Ref {
                    self.check_self_mutable_alias(*span, "use 'raw { ... }'")?;
                }
                self.raw_blocks += 1;
                let layout_free = raw_block_is_layout_free(code);
                let raw_moves = raw_air_may_clobber_stack_obj(code);
                self.forget_saved_self_in_raw(code);
                if raw_moves {
                    self.cursor_moved_here = true;
                    self.stack_obj_may_be_self = true;
                }
                // Discarded code emits nothing, so only emitted raw blocks count.
                if self.checking_discarded == 0 {
                    self.raw_span.get_or_insert(*span);
                    // A raw inline call to a callee whose signature gives it a narrow frame
                    // reads no node after the call (`narrow_callees`, for `share_tails`,
                    // `node_order` and `dead_false`); the `.air` compiler refuses any other.
                    for id in raw_inline_callees(code) {
                        if self.env.frame_is_narrow(id) {
                            self.narrow_callees.insert(id);
                        }
                    }
                    let moves_cursor = raw_moves;
                    self.raw_moves_cursor |= moves_cursor;
                    if !layout_free {
                        self.keep_layout = true;
                    } else if moves_cursor {
                        // Like a source `stack_obj = x`: the backend keeps the block's cursor
                        // stores, whose Expression result the exit may record.
                        self.sets_stack_obj = true;
                    }
                    if self.pin_span.is_some() {
                        return Err(Error::at(*span, RAW_WITH_PIN));
                    }
                }
                if self.in_glue() {
                    return Err(Error::at(
                        *span,
                        "'raw { ... }' is not allowed inside an 'on_drop' closure",
                    ));
                }
                if self.checking_discarded == 0 {
                    for name in raw_reserved_declarations(code) {
                        self.raw_reserved.push((name, *span));
                    }
                }
                let prelude = self.collect_raw_consts(code, *span)?;
                let facts = super::raw_facts::raw_facts(code, Some(&prelude));
                // A numbered edge, or one to a label the block does not define, may land
                // anywhere in the tree (`note_raw_edge`).
                if facts.positional_target || {
                    let (_, external, unresolved) =
                        crate::v2::analysis::analyze_raw_air_jumps(code);
                    unresolved || !external.is_empty()
                } {
                    self.note_raw_edge(*span)?;
                }
                if facts.jumps_to_outer_label {
                    return Err(Error::at(
                        *span,
                        "'raw { ... }' cannot 'break'/'continue' to a label outside it: write the labelled jump outside the raw block",
                    ));
                }
                if self.checking_discarded == 0 && facts.formats_text {
                    self.raw_formats_text = true;
                }
                if self.checking_discarded == 0
                    && self.loop_exit_has_work(
                        facts.breaks_enclosing_loop,
                        facts.continues_enclosing_loop,
                    )
                {
                    return Err(Error::at(
                        *span,
                        "'raw { ... }' cannot break/continue out of a loop whose exits do work (a counter step, or restoring the stack object a 'for' moved): use 'break'/'continue' outside the raw block",
                    ));
                }
                if self.has_any_active_cleanups()
                    || !self.inline_call_stack.is_empty()
                    || self.enclosing_cancel_flag().is_some()
                {
                    let parsed = code.parse_after(&prelude).map_err(|e| {
                        Error::at(
                            *span,
                            format!("invalid .air syntax in raw block: {}", e.message),
                        )
                    })?;
                    let stmts = crate::v2::raw_code::tree_body(&parsed)
                        .expect("synthetic wrapper always has one tree");
                    let mut defined_labels = BTreeSet::new();
                    collect_raw_air_labels(stmts, &mut defined_labels);
                    validate_raw_air_stmts(stmts, false, &defined_labels, *span)?;
                } else if self.checking_discarded > 0 {
                    // Discarded code is never parsed by the `.air` compiler, so check it here.
                    code.parse_after(&prelude).map_err(|e| {
                        Error::at(
                            *span,
                            format!("invalid .air syntax in raw block: {}", e.message),
                        )
                    })?;
                }
                // The block's lines: MIR events where each is a MIR line, else one raw region.
                let reads_alone = code.tokens().is_ok_and(mir::tokens_read_alone);
                if layout_free {
                    let lines = mir::statement_lines(code, false);
                    self.em
                        .raw_lines(lines.iter().map(String::as_str), reads_alone);
                } else {
                    self.em.raw_lines(code.lines(), reads_alone);
                }
                Ok(())
            }
        }
    }
}

/// `ITER.any(|p| test)` or `!ITER.any(|p| test)` as an `if` test: whether it is negated, and
/// the search.
fn any_test(cond: &V2Expr) -> Option<(bool, (ForEachIter, &str, &V2Expr))> {
    if let V2Expr::Unary {
        op: V2UnaryOp::Not,
        inner,
        ..
    } = cond
    {
        return iter_combinator(inner, "any").map(|s| (true, s));
    }
    iter_combinator(cond, "any").map(|s| (false, s))
}
