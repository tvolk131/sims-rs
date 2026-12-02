//! Statement lowering: the statement dispatcher, range `for`, `let Some`, expression statements and
//! bitflag mutation.

use super::*;

impl<'a> TreeLowerer<'a> {
    pub(super) fn lower_stmts(&mut self, stmts: &[V2Stmt]) -> Result<()> {
        let after_block = self.next_ignores_last_result;
        for (i, stmt) in stmts.iter().enumerate() {
            self.next_ignores_last_result =
                self.stmts_ignore_last_result(&stmts[i + 1..], after_block);
            if let Err(e) = self.lower_stmt(stmt) {
                self.next_ignores_last_result = after_block;
                return Err(e);
            }
        }
        self.next_ignores_last_result = after_block;
        Ok(())
    }

    pub(super) fn lower_stmt(&mut self, stmt: &V2Stmt) -> Result<()> {
        self.reject_ambient_params(stmt)?;
        if let Some(split) = self.split_inline_specialization(stmt)? {
            return self.lower_stmt(&split);
        }
        // A binding allocated after its statement's nested bodies (`let Some`'s `else`) keeps its
        // own statement as its declaration origin, so the span is restored on the way out.
        let outer = self
            .stmt_span
            .replace(crate::v2::specialize::stmt_span(stmt));
        let lowered = self.lower_stmt_at(stmt);
        self.stmt_span = outer;
        lowered
    }

    fn lower_stmt_at(&mut self, stmt: &V2Stmt) -> Result<()> {
        self.note_decl(stmt);
        if self.inline_call_stack.is_empty() {
            self.stmt_marks
                .push((self.em.mark(), crate::v2::specialize::stmt_span(stmt)));
        }
        match stmt {
            V2Stmt::Let {
                span,
                name,
                ty: None,
                init,
                slot: None,
            } if name == "_" => self.lower_discard_let(*span, init),
            V2Stmt::Let {
                span,
                name,
                ty,
                init,
                slot,
            } => self.lower_let(*span, name, ty.as_ref(), init, *slot),
            V2Stmt::LetSome {
                span,
                name,
                ty,
                init,
                else_body,
            } => self.lower_let_some(*span, name, ty.as_ref(), init, else_body),
            V2Stmt::IfLetSome {
                span,
                name,
                ty,
                init,
                then_body,
                else_body,
            } => self.lower_if_let_some(*span, name, ty.as_ref(), init, then_body, else_body),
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
            } => {
                let resolved = self.env.resolve_value_type(
                    ty,
                    &self.owner_module,
                    self.in_object_scope,
                    *span,
                )?;
                let air_name = self.local_air_name(name, *slot, *span)?;
                self.line(format!("let {air_name};"));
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
                        if is_local_var || is_frame_word {
                            if value_aliases_self {
                                self.record_self_alias(air);
                            }
                            if value_restores_self {
                                self.saved_self_locals.insert(air.clone());
                            } else {
                                self.saved_self_locals.remove(air);
                            }
                        }
                    }
                }
                let target_ty = lval.value_type().clone();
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
                // ([`in_place_if_store`]): an `i16` that neither aliases nor restores `self`
                // (the cursor tracking would see each branch's store, the last one winning),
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
                    && target_ty == ValueType::I16
                    && !value_aliases_self
                    && !value_restores_self
                    && in_place_if_store(air, *op, [&**cond, &**then_value, &**else_value])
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
                    return self.lower_stmt(&V2Stmt::If {
                        span: *ispan,
                        cond: (**cond).clone(),
                        then_body: branch(then_value),
                        else_body: branch(else_value),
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
                        ValueType::Enum(_) | ValueType::ObjectRef(_) => {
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
                            if is_engine_flags(&target_ty)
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
            V2Stmt::WithLock {
                span,
                lock_expr,
                body,
            } => {
                self.check_place_mutable(lock_expr, *span, "lock a field on 'self'")?;
                let lval = self.resolve_lvalue(lock_expr)?;
                if *lval.value_type() != ValueType::Bool {
                    return Err(Error::at(
                        *span,
                        "with lock(...) requires a bool state or &mut bool target",
                    ));
                }
                if self.held_locks.iter().any(|h| self.same_lock(h, &lval)) {
                    return Err(Error::at(
                        *span,
                        "re-entrant 'with lock(...)' on an already-locked target in the same scope chain",
                    ));
                }
                self.emit_lvalue_assign(&lval, V2AssignOp::Set, "1")?;
                // A lock on a cell of the stack object is released on the object it was taken
                // on: when the body may leave the cursor elsewhere, the lock holds that object
                // (a snapshot of the cursor), and every exit unlocks through it.
                let lval = match Self::stack_cell_store(&lval) {
                    Some(cell) if self.stmts_may_move_cursor(body) => {
                        let snap = self.fresh("lock_obj");
                        self.emit_let(&snap, "stack_obj");
                        self.stack_cell_refs.push(snap.clone());
                        LValue::ForeignCell {
                            obj_air: snap,
                            cell: cell.to_owned(),
                            setup: None,
                            ty: lval.value_type().clone(),
                        }
                    }
                    _ => lval,
                };
                self.held_locks.push(lval.clone());
                self.push_scope(ScopeFrame {
                    cleanups: vec![CleanupAction::Unlock(lval)],
                    is_loop_body: false,
                    is_fn_root: false,
                    is_air_while: false,
                    owner_defer_id: self.current_defer_id,
                    cancel_flag: None,
                    restore_stack_on_break: false,
                    continue_step: None,
                    ..ScopeFrame::block()
                });
                let prev_next = self.next_ignores_last_result;
                self.next_ignores_last_result = false;
                let res = self.lower_stmts(body);
                self.next_ignores_last_result = prev_next;
                let pop_res = if stmts_always_return(
                    body,
                    self.env,
                    &self.owner_module,
                    self.in_object_scope,
                ) {
                    self.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    self.pop_scope_and_run_cleanups()
                };
                res.and(pop_res)
            }
            V2Stmt::Defer { span, body } => {
                if self.in_defer() {
                    return Err(Error::at(
                        *span,
                        "nested 'defer' inside another 'defer' block is not allowed",
                    ));
                }
                let saved_bindings = self.var_scopes.clone();
                let owner_module = self.owner_module.clone();
                let in_object_scope = self.in_object_scope;
                let self_receiver = self.self_receiver;
                let readonly_self_context = self.readonly_self_context;
                let current_fn_label = self.current_fn_label.clone();
                if let Some(frame) = self.cleanup_scopes.last_mut() {
                    frame.cleanups.push(CleanupAction::Defer {
                        owner_module,
                        in_object_scope,
                        self_receiver,
                        readonly_self_context,
                        current_fn_label,
                        body: body.clone(),
                        saved_bindings,
                    });
                }
                Ok(())
            }
            V2Stmt::While {
                span,
                cond,
                cancel_on_abort,
                body,
                label,
            } => {
                let jump = self.loop_label(*span, label.as_deref(), body)?;
                let lp = air_label_prefix(jump.as_ref());
                self.note_loop_raw_cursor(Some(cond), body);
                if *cancel_on_abort && matches!(self.tree_ctx, TreeContext::ObjectSelf) {
                    return Err(Error::at(
                        *span,
                        "'cancel_on_abort' requires a Sim interaction context (not available in init/main)",
                    ));
                }
                if *cancel_on_abort && self.in_defer() {
                    return Err(Error::at(
                        *span,
                        "'cancel_on_abort' is not allowed inside a 'defer' block",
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
                    self.line(format!("let {f} = 0;"));
                    Some(f)
                } else {
                    None
                };
                // `loop { }` / `while true { }` (or a literal-true comparison) lower to `.air`
                // `while true`, which has no condition node at all.
                let header = if folded == Some(true) {
                    Some("true".to_owned())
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
                    self.line(format!("{lp}while {simple_cond} {{"));
                    self.em.indent();
                    self.push_scope(ScopeFrame {
                        cleanups: Vec::new(),
                        is_loop_body: true,
                        is_fn_root: false,
                        is_air_while: true,
                        owner_defer_id: self.current_defer_id,
                        cancel_flag: cancel_flag.clone(),
                        restore_stack_on_break: false,
                        continue_step: None,
                        jump: jump.clone(),
                        break_ignores_last_result: after_loop,
                        continue_ignores_last_result: continue_ignores,
                        ..ScopeFrame::block()
                    });
                    if let Some(flag) = &cancel_flag {
                        self.line("if my.person.priority == 0 {".to_owned());
                        self.em.indent();
                        self.emit_store(flag, ":=", "1");
                        self.line("break;".to_owned());
                        self.em.dedent();
                        self.line("}".to_owned());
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
                    self.em.dedent();
                    self.line("}".to_owned());
                    res.and(pop_res)?;
                    jumps
                } else {
                    self.line(format!("{lp}while true {{"));
                    self.em.indent();
                    self.push_scope(ScopeFrame {
                        cleanups: Vec::new(),
                        is_loop_body: true,
                        is_fn_root: false,
                        is_air_while: true,
                        owner_defer_id: self.current_defer_id,
                        cancel_flag: cancel_flag.clone(),
                        restore_stack_on_break: false,
                        continue_step: None,
                        jump: jump.clone(),
                        break_ignores_last_result: after_loop,
                        continue_ignores_last_result: false,
                        ..ScopeFrame::block()
                    });
                    if let Some(flag) = &cancel_flag {
                        self.line("if my.person.priority == 0 {".to_owned());
                        self.em.indent();
                        self.emit_store(flag, ":=", "1");
                        self.line("break;".to_owned());
                        self.em.dedent();
                        self.line("}".to_owned());
                    }
                    // The condition is tested at the top of every pass. One that lowers to a
                    // single `.air` condition (a call, `!f()`) needs no local to hold it. The
                    // exit swaps the test's exits rather than inverting it, so the body starts
                    // after the test came out as the source wrote it.
                    let mut continue_ignores = false;
                    let cond_res = match self.try_lower_simple_air_cond(cond) {
                        Ok(Some(test)) => {
                            continue_ignores = self.expr_starts_with_infallible_test(cond);
                            self.line(format!("if {} {{", swap_exits(&test)));
                            Ok(())
                        }
                        Ok(None) => {
                            let cond_loc = self.fresh("wcond");
                            self.line(format!("let {cond_loc} = 0;"));
                            let r = self.emit_bool_into_local(cond, &cond_loc);
                            self.line(format!("if {cond_loc} == 0 {{"));
                            r
                        }
                        Err(e) => Err(e),
                    };
                    // When the condition evaluates to false, the `break` below exits the loop
                    // carrying the cursor state produced by evaluating `cond` (even if `body`
                    // always diverges).
                    let cond_exit_stack_self = self.stack_obj_may_be_self;
                    let cond_exit_cursor_moved = self.cursor_moved_here;
                    if let Some(frame) = self.cleanup_scopes.last_mut() {
                        frame.continue_ignores_last_result = continue_ignores;
                    }
                    self.em.indent();
                    self.line("break;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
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
                    self.em.dedent();
                    self.line("}".to_owned());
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
                            owner_defer_id: this.current_defer_id,
                            jump: jump.clone(),
                            ..ScopeFrame::block()
                        });
                        let r_cond = if folded.is_none() {
                            this.try_lower_simple_air_cond(cond).and_then(|opt| {
                                if opt.is_none() {
                                    let tmp = this.fresh("wcond_recheck");
                                    this.line(format!("let {tmp} = 0;"));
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
                    self.line(format!("if {inner_flag} != 0 {{"));
                    self.em.indent();
                    self.emit_store(&outer_flag, ":=", "1");
                    self.em.dedent();
                    self.line("}".to_owned());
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
                let jump = self.loop_label(*span, label.as_deref(), body)?;
                let lp = air_label_prefix(jump.as_ref());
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
                    if *cancel_on_abort && self.in_defer() {
                        return Err(Error::at(
                            *span,
                            "'cancel_on_abort' is not allowed inside a 'defer' block",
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
                    && !self.in_defer()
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
                    mir::StackObjOp::Set("0").text()
                } else {
                    format!("let {iter_var} = 0;")
                };
                let mut parts_root_opt = None;
                let mut iter_may_alias_self = false;
                let own_lead_guid = self
                    .env
                    .object_schemas
                    .get(&self.env.self_object_key)
                    .map(|s| s.lead_guid);
                let (step, binding_ty) = match iter {
                    ForEachIter::Range { .. } => unreachable!("handled above"),
                    ForEachIter::ObjectsByGuid(guid_expr) => {
                        let guid = self.resolve_guid_expr(guid_expr)?;
                        if own_lead_guid == Some(guid) {
                            iter_may_alias_self = true;
                        }
                        self.line(init_line);
                        (format!("guid, {guid:#010x}"), ValueType::ObjectId)
                    }
                    ForEachIter::LotSims | ForEachIter::LotObjects => {
                        let mode = if matches!(iter, ForEachIter::LotSims) {
                            "person"
                        } else {
                            "all"
                        };
                        self.line(init_line);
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
                        self.line(format!("let {iter_var} = 0;"));
                        (format!("guid, {guid:#010x}"), ValueType::ObjectRef(key))
                    }
                    ForEachIter::SelfParts => {
                        let root_expr = match self.tree_ctx {
                            TreeContext::ObjectSelf => {
                                let root_loc = self.fresh("parts_root");
                                self.line(format!("let {root_loc} = my.id;"));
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
                    self.line(format!("{lp}while true {{"));
                } else {
                    self.line(format!("{lp}while {step} {{"));
                }
                self.em.indent();
                if let Some(root_expr) = &parts_root_opt
                    && else_body.is_none()
                {
                    self.line(format!("if {iter_var} == {root_expr} {{"));
                    self.em.indent();
                    self.line("break;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                }
                let after_loop = self.next_ignores_last_result;
                let continue_ignores = !matches!(iter, ForEachIter::SelfParts);
                let own_air_label = jump.as_ref().and_then(|j| j.air.clone());
                self.push_scope(ScopeFrame {
                    cleanups: Vec::new(),
                    is_loop_body: true,
                    is_fn_root: false,
                    is_air_while: true,
                    owner_defer_id: self.current_defer_id,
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
                    self.line(format!("if {step} {{"));
                    self.em.indent();
                    if let Some(root_expr) = &parts_root_opt {
                        self.line(format!("if !{iter_var} == {root_expr} {{"));
                        self.em.indent();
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
                            owner_defer_id: this.current_defer_id,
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
                .text();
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
                    self.line("continue;".to_owned());
                    if parts_root_opt.is_some() {
                        self.em.dedent();
                        self.line("}".to_owned());
                    }
                    self.em.dedent();
                    self.line("}".to_owned());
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
                    self.line("break;".to_owned());
                    let else_falls = !else_diverges && !self.stmts_always_leave(else_body);
                    self.stack_obj_may_be_self =
                        (else_falls && self.stack_obj_may_be_self) || break_stack_self;
                    self.cursor_moved_here =
                        (else_falls && self.cursor_moved_here) || break_cursor_moved;
                } else {
                    self.stack_obj_may_be_self = exit_stack_self;
                    self.cursor_moved_here = exit_cursor_moved;
                }
                self.em.dedent();
                self.line("}".to_owned());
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
                    let bang = if negated { "!" } else { "" };
                    self.line(format!("if {bang}{prim} {{"));
                    self.em.indent();
                    self.emit_stack_restore(&saved_stack_obj);
                    self.push_scope(ScopeFrame::block());
                    let r1 = self.lower_stmts(then_body);
                    let p1 = self.pop_scope_and_run_cleanups();
                    let then_falls = !self.stmts_always_leave(then_body);
                    let after_then_stack_self = then_falls && self.stack_obj_may_be_self;
                    let after_then_cursor_moved = then_falls && self.cursor_moved_here;
                    self.em.dedent();
                    let mark = self.em.mark();
                    self.line("} else {".to_owned());
                    self.em.indent();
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
                    self.em.dedent();
                    if else_body.is_empty() && !restored {
                        self.em.truncate(mark);
                    }
                    self.line("}".to_owned());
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
                )? {
                    return Ok(());
                }

                let cond_text = if let Some(simple) = self.try_lower_simple_air_cond(cond)? {
                    simple
                } else {
                    let c = self.fresh("cond");
                    self.line(format!("let {c} = 0;"));
                    self.emit_bool_into_local(cond, &c)?;
                    format!("{c} != 0")
                };

                let before_stack_self = self.stack_obj_may_be_self;
                let before_cursor_moved = self.cursor_moved_here;
                self.line(format!("if {cond_text} {{"));
                self.em.indent();
                self.push_scope(ScopeFrame::block());
                let r1 = self.lower_stmts(then_body);
                let p1 = self.pop_scope_and_run_cleanups();
                let then_falls = !self.stmts_always_leave(then_body);
                let after_then_stack_self = then_falls && self.stack_obj_may_be_self;
                let after_then_cursor_moved = then_falls && self.cursor_moved_here;
                self.em.dedent();
                if else_body.is_empty() {
                    self.stack_obj_may_be_self = before_stack_self || after_then_stack_self;
                    self.cursor_moved_here = before_cursor_moved || after_then_cursor_moved;
                    self.line("}".to_owned());
                    r1.and(p1)
                } else {
                    self.stack_obj_may_be_self = before_stack_self;
                    self.cursor_moved_here = before_cursor_moved;
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.push_scope(ScopeFrame::block());
                    let r2 = self.lower_stmts(else_body);
                    let p2 = self.pop_scope_and_run_cleanups();
                    let else_falls = !self.stmts_always_leave(else_body);
                    let after_else_stack_self = else_falls && self.stack_obj_may_be_self;
                    let after_else_cursor_moved = else_falls && self.cursor_moved_here;
                    self.em.dedent();
                    self.line("}".to_owned());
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
            V2Stmt::Block { span, label, body } => {
                let jump = self.loop_label(*span, Some(label), body)?;
                let air = jump.as_ref().and_then(|j| j.air.clone());
                if let Some(air) = &air {
                    self.line(format!("'{air}: {{"));
                    self.em.indent();
                }
                self.push_scope(ScopeFrame {
                    owner_defer_id: self.current_defer_id,
                    jump,
                    is_label_block: true,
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
                    self.em.dedent();
                    self.line("}".to_owned());
                }
                res.and(pop_res)
            }
            V2Stmt::Break { span, label: None } => {
                self.emit_loop_cleanups(*span, false)?;
                self.line("break;".to_owned());
                Ok(())
            }
            V2Stmt::Continue { span, label: None } => {
                self.emit_loop_cleanups(*span, true)?;
                self.line("continue;".to_owned());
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
                    if active_fn.owner_defer_id != self.current_defer_id {
                        return Err(Error::at(
                            *span,
                            "'return' cannot exit out of a 'defer' block",
                        ));
                    }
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
                                    for line in arm.lines() {
                                        c.line(line.to_owned());
                                    }
                                    if break_after {
                                        c.line("break;".to_owned());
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
                    self.line("break;".to_owned());
                    return Ok(());
                }
                if self.in_defer() {
                    return Err(Error::at(
                        *span,
                        "'return' cannot exit out of a 'defer' block",
                    ));
                }

                // Value-returning `functional kind(...) -> T` tree / `#[bhav] fn .. -> T` with `#[ret(temp = N)]`:
                // `return None;` / `return false;` (functionals, non-bool T) exits with `return false;`
                // `return Some(expr);` / `return expr;` writes `temp[N] := val;` and exits `return true;`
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
                        self.line("return true;".to_owned());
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
                                self.line(if const_b {
                                    "return true;".to_owned()
                                } else {
                                    "return false;".to_owned()
                                });
                                Ok(())
                            } else {
                                let ret_loc = self.fresh("ret");
                                self.line(format!("let {ret_loc} = 0;"));
                                self.emit_bool_into_local(expr, &ret_loc)?;
                                self.emit_all_cleanups()?;
                                self.line(format!("if {ret_loc} != 0 {{"));
                                self.em.indent();
                                self.line("return true;".to_owned());
                                self.em.dedent();
                                self.line("} else {".to_owned());
                                self.em.indent();
                                self.line("return false;".to_owned());
                                self.em.dedent();
                                self.line("}".to_owned());
                                Ok(())
                            }
                        }
                    }
                }
            }
            V2Stmt::ReturnError { span, panic } => {
                if self.in_defer() {
                    let what = if *panic { "panic!()" } else { "?" };
                    return Err(Error::at(
                        *span,
                        format!("'{what}' cannot exit out of a 'defer' block"),
                    ));
                }
                // Exits the whole BHAV (even from an inlined helper), so every active cleanup runs.
                self.emit_cleanups_down_to(0)?;
                self.line("return error;".to_owned());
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
                if self.in_defer() {
                    return Err(Error::at(
                        *span,
                        "'raw { ... }' is not allowed inside a 'defer' block",
                    ));
                }
                if self.checking_discarded == 0 {
                    for name in raw_reserved_declarations(code) {
                        self.raw_reserved.push((name, *span));
                    }
                }
                let prelude = self.collect_raw_consts(code, *span)?;
                let facts = super::raw_facts::raw_facts(code, Some(&prelude));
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
                    let wrapped = format!("tree 4096 \"__raw_check\" {{\n{prelude}{code}\n}}\n");
                    let parsed = crate::parser::parse_module(&wrapped).map_err(|e| {
                        Error::at(
                            *span,
                            format!("invalid .air syntax in raw block: {}", e.message),
                        )
                    })?;
                    let stmts = match parsed.items.first() {
                        Some(crate::ast::Item::Tree(t)) => &t.body,
                        _ => unreachable!("synthetic wrapper always has one tree"),
                    };
                    let mut defined_labels = BTreeSet::new();
                    collect_raw_air_labels(stmts, &mut defined_labels);
                    validate_raw_air_stmts(stmts, false, &defined_labels, *span)?;
                } else if self.checking_discarded > 0 {
                    // Discarded code is never parsed by the `.air` compiler, so check it here.
                    let wrapped = format!("tree 4096 \"__raw_check\" {{\n{prelude}{code}\n}}\n");
                    crate::parser::parse_module(&wrapped).map_err(|e| {
                        Error::at(
                            *span,
                            format!("invalid .air syntax in raw block: {}", e.message),
                        )
                    })?;
                }
                if layout_free {
                    for line in layout_free_raw_lines(code) {
                        self.line(line);
                    }
                } else {
                    for raw_line in code.lines() {
                        let trimmed = raw_line.trim();
                        if !trimmed.is_empty() {
                            self.line(trimmed.to_owned());
                        }
                    }
                }
                Ok(())
            }
        }
    }

    /// `#[pad4(0xNN)] a = b;`: the assignment as one Expression node whose operand byte 4
    /// holds `0xNN` (`.air` `expr(a := b) pad 0xNN;`). No primitive reads that byte, so it
    /// changes nothing the assignment does; a tree lifted from a shipped object keeps it to
    /// encode byte for byte. The assignment must lower to that one node: a value that needs
    /// nodes of its own (a call, a sum into another cell) or a target that does (a foreign
    /// object's cell) is refused, as is a local variable or `stack_obj`, whose writes the
    /// lowering tracks by the plain spelling.
    fn lower_padded_assign(
        &mut self,
        span: Span,
        target: &V2Expr,
        op: V2AssignOp,
        value: &V2Expr,
        byte: u8,
    ) -> Result<()> {
        let mark = self.em.mark();
        self.lower_stmt(&V2Stmt::Assign {
            span,
            target: target.clone(),
            op,
            value: value.clone(),
            pad4: None,
        })?;
        let written = self.em.split_off(mark);
        let mut lines = written.lines().map(str::trim);
        let line = match (lines.next(), lines.next()) {
            (Some(line), None) => line,
            _ => {
                return Err(Error::at(
                    span,
                    "'#[pad4]' pads one Expression node: this assignment needs more than one \
                     (put a computed value or a foreign object's cell in a 'let' first)",
                ));
            }
        };
        let body = line.strip_suffix(';').unwrap_or(line);
        match air_assign_target(body) {
            Some(lhs) if mir::is_ident(lhs) => Err(Error::at(
                target.span(),
                "'#[pad4]' takes a cell target (an attribute, data word, temp or parameter), \
                 not a local variable or 'stack_obj'",
            )),
            Some(_) => {
                self.line(format!("expr({body}) pad {byte:#04x};"));
                Ok(())
            }
            None => Err(Error::at(
                span,
                "'#[pad4]' pads one Expression node: this assignment does not lower to one",
            )),
        }
    }

    /// Counted `for` loops. The VM's `inc_lt` / `dec_gt` step the cursor with i16 wrap-around and
    /// then compare, so a range whose adjusted bounds stay inside i16 lowers to one node per
    /// iteration:
    /// - `a..b` → `i := a - 1; while i inc_lt b { ... }` (`a - 1` may wrap; still exact);
    /// - `a..=b` → the same with `b + 1` (literal `b < 32767` only);
    /// - `(a..b).rev()` → `i := b; while i dec_gt a - 1 { ... }` (literal bounds above -32768);
    /// - `(a..=b).rev()` → the same with `b + 1` (literal `b < 32767` too).
    ///
    /// Whether `expr` (or any inline helper it calls) mentions `local[...]` or calls a helper
    /// containing `raw { ... }` or `local[...]`.
    fn expr_may_alias_local(
        &self,
        expr: &V2Expr,
        owner_mod: &str,
        allow_local: bool,
        depth: usize,
    ) -> bool {
        let mut aliased = false;
        super::specialize::visit_expr(expr, &mut |e| {
            if aliased {
                return;
            }
            match e {
                V2Expr::Ident(_, n) if n == "local" => {
                    aliased = true;
                }
                V2Expr::Call { callee, .. } => match callee.as_ref() {
                    V2Expr::Ident(_, fname) => {
                        if let Some((fn_mod, fn_decl, is_local)) =
                            self.env.lookup_fn(owner_mod, fname, allow_local)
                            && (self.stmts_may_alias_local(
                                &fn_decl.body,
                                &fn_mod,
                                is_local,
                                depth + 1,
                            ) || fn_decl
                                .params
                                .iter()
                                .filter_map(|p| p.default.as_ref())
                                .any(|def| {
                                    self.expr_may_alias_local(def, &fn_mod, is_local, depth + 1)
                                }))
                        {
                            aliased = true;
                        }
                    }
                    V2Expr::Path(_, segs) => {
                        // An `extern mod` call runs in its own BHAV frame; any other
                        // path call may inline a helper into this frame.
                        let is_extern = segs.len() == 2
                            && self
                                .env
                                .lookup_extern_mod(owner_mod, &segs[0], allow_local)
                                .is_some();
                        if !is_extern {
                            aliased = true;
                        }
                    }
                    _ => {
                        aliased = true;
                    }
                },
                V2Expr::MethodCall {
                    receiver, method, ..
                } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                    && !is_self_builtin_method(method) =>
                {
                    if let Some((fn_mod, fn_decl, is_local)) =
                        self.env.lookup_fn(owner_mod, method, allow_local)
                        && (self.stmts_may_alias_local(&fn_decl.body, &fn_mod, is_local, depth + 1)
                            || fn_decl
                                .params
                                .iter()
                                .filter_map(|p| p.default.as_ref())
                                .any(|def| {
                                    self.expr_may_alias_local(def, &fn_mod, is_local, depth + 1)
                                }))
                    {
                        aliased = true;
                    }
                }
                _ => {}
            }
        });
        aliased
    }

    /// Whether `stmts` (or any inline helper they call) contains a `raw { ... }` block or an
    /// explicit `local[...]` reference that could alias a local variable in the caller's frame.
    fn stmts_may_alias_local(
        &self,
        stmts: &[V2Stmt],
        owner_mod: &str,
        allow_local: bool,
        depth: usize,
    ) -> bool {
        if depth > MAX_INLINE_DEPTH {
            return true;
        }
        for stmt in stmts {
            if matches!(stmt, V2Stmt::RawAir { .. }) {
                return true;
            }
            for expr in super::specialize::stmt_exprs(stmt) {
                if self.expr_may_alias_local(expr, owner_mod, allow_local, depth) {
                    return true;
                }
            }
            for sub in super::specialize::stmt_bodies(stmt) {
                if self.stmts_may_alias_local(sub, owner_mod, allow_local, depth) {
                    return true;
                }
            }
        }
        false
    }

    /// Counted loop fast path for `for _ in 0..N [cancel_on_abort] { ... }`.
    /// Lowers directly to `let __rep = 0; while __rep < limit { ...; __rep += 1; }`, preserving
    /// compact BHAV codegen (byte-identical to the removed `repeat N` form) while snapshotting
    /// any upper bound that the loop body could mutate.
    fn lower_counted_for(
        &mut self,
        end: &V2Expr,
        cancel_on_abort: bool,
        body: &[V2Stmt],
        jump: Option<JumpLabel>,
    ) -> Result<()> {
        let lp = air_label_prefix(jump.as_ref());
        let (mut limit_air, limit_ty) = self.lower_value_expr(end)?;
        if !i16_like(&limit_ty) {
            return Err(Error::at(
                end.span(),
                format!(
                    "range bounds must be i16, found '{}'",
                    self.env.display_value_type(&limit_ty)
                ),
            ));
        }
        let stable = self.try_const_i16_air_operand(end)?.is_some()
            || matches!(
                end,
                V2Expr::Ident(_, name)
                    if match self.lookup_var(name) {
                        Some(Binding::ConstI16 { .. }) => true,
                        Some(Binding::Local { air_name, .. }) => {
                            !air_name.starts_with("__slot")
                                && !self.stmts_write_ident(body, name)?
                                && !self.stmts_may_alias_local(
                                    body,
                                    &self.owner_module,
                                    self.in_object_scope,
                                    0,
                                )
                        }
                        _ => false,
                    }
            );
        if !stable {
            let snap = self.fresh("range");
            self.emit_let(&snap, &limit_air);
            limit_air = snap;
        }
        let cancel_flag = if cancel_on_abort {
            let f = self.fresh("abort");
            self.line(format!("let {f} = 0;"));
            Some(f)
        } else {
            None
        };
        let counter = self.fresh("rep");
        self.line(format!("let {counter} = 0;"));
        self.line(format!("{lp}while {counter} < {limit_air} {{"));
        self.em.indent();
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
        self.push_scope(ScopeFrame {
            cleanups: Vec::new(),
            is_loop_body: true,
            is_fn_root: false,
            is_air_while: true,
            owner_defer_id: self.current_defer_id,
            cancel_flag: cancel_flag.clone(),
            restore_stack_on_break: false,
            continue_step: Some(ContinueStep::Counter(counter.clone())),
            jump: jump.clone(),
            break_ignores_last_result: after_loop,
            continue_ignores_last_result: true,
            ..ScopeFrame::block()
        });
        if let Some(flag) = &cancel_flag {
            self.line("if my.person.priority == 0 {".to_owned());
            self.em.indent();
            self.emit_store(flag, ":=", "1");
            self.line("break;".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
        }
        self.next_ignores_last_result = true;
        let res = self.lower_stmts(body);
        self.next_ignores_last_result = after_loop;
        let jf = self.cleanup_scopes.last().expect("repeat scope balanced");
        let (break_stack_self, break_cursor_moved, cont_stack_self, cont_cursor_moved) = (
            jf.break_stack_obj_may_be_self,
            jf.break_cursor_moved_here,
            jf.continue_stack_obj_may_be_self,
            jf.continue_cursor_moved_here,
        );
        let pop_res = self.pop_scope_and_run_cleanups();
        self.line(format!("{counter} += 1;"));
        self.em.dedent();
        self.line("}".to_owned());
        res.and(pop_res)?;
        let body_falls_through = !self.stmts_always_leave(body);
        let backedge_stack_self = before_loop_stack_self
            || (body_falls_through && self.stack_obj_may_be_self)
            || cont_stack_self;
        let backedge_cursor_moved = before_loop_cursor_moved
            || (body_falls_through && self.cursor_moved_here)
            || cont_cursor_moved;
        let mut exit_stack_self = backedge_stack_self || break_stack_self;
        let mut exit_cursor_moved = backedge_cursor_moved || break_cursor_moved;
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
                    owner_defer_id: this.current_defer_id,
                    jump: jump.clone(),
                    ..ScopeFrame::block()
                });
                let r = this.lower_stmts(body);
                let recheck_jf = this
                    .cleanup_scopes
                    .last()
                    .expect("counted for recheck scope");
                exit_stack_self |= recheck_jf.break_stack_obj_may_be_self;
                exit_cursor_moved |= recheck_jf.break_cursor_moved_here;
                let p = this.pop_scope_and_run_cleanups();
                r.and(p)
            })?;
        }
        self.stack_obj_may_be_self = exit_stack_self;
        self.cursor_moved_here = exit_cursor_moved;
        if let Some(inner_flag) = &cancel_flag
            && let Some((_, outer_flag)) = self.enclosing_cancel_flag()
        {
            self.line(format!("if {inner_flag} != 0 {{"));
            self.em.indent();
            self.emit_store(&outer_flag, ":=", "1");
            self.em.dedent();
            self.line("}".to_owned());
        }
        self.emit_inline_fn_return_propagation(None)?;
        self.emit_cancel_propagation(None)?;
        Ok(())
    }

    /// Every other range (a run-time inclusive or reversed bound, or a literal one at the i16
    /// edge) uses the edge-safe form `if a < b { i := first; while true { ...; if i == last {
    /// break; } i ±= 1; } }`, which never steps past the last value. Non-literal bounds are read
    /// once, start first; the loop variable is read-only.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_range_for(
        &mut self,
        binding: &str,
        start: &V2Expr,
        end: &V2Expr,
        inclusive: bool,
        rev: bool,
        temp: Option<u8>,
        cancel_on_abort: bool,
        body: &[V2Stmt],
        jump: Option<JumpLabel>,
    ) -> Result<()> {
        let lp = air_label_prefix(jump.as_ref());
        if binding != "_" && self.stmts_write_ident(body, binding)? {
            return Err(Error::at(
                start.span(),
                format!("the range loop variable '{binding}' is read-only"),
            ));
        }
        enum Bound {
            Lit(i16),
            Local(String),
        }
        let snapshot = |c: &mut Self, expr: &V2Expr| -> Result<Bound> {
            if let Some((air, v)) = c.try_const_i16_air_operand(expr)?
                && air.parse::<i16>().is_ok()
            {
                return Ok(Bound::Lit(v));
            }
            let (air, ty) = c.lower_value_expr(expr)?;
            if !i16_like(&ty) {
                return Err(Error::at(
                    expr.span(),
                    format!(
                        "range bounds must be i16, found '{}'",
                        c.env.display_value_type(&ty)
                    ),
                ));
            }
            let local = c.fresh("range");
            c.emit_let(&local, &air);
            Ok(Bound::Local(local))
        };
        let lo = snapshot(self, start)?;
        let hi = snapshot(self, end)?;
        let cancel_flag = if cancel_on_abort {
            let f = self.fresh("abort");
            self.line(format!("let {f} = 0;"));
            Some(f)
        } else {
            None
        };
        // `#[temp(N)]`: the counter is `temp[N]` itself, set by a plain store.
        let iter_var = match temp {
            Some(t) => format!("temp[{t}]"),
            None => {
                if binding == "_" {
                    self.fresh("range_i")
                } else {
                    self.fresh(&format!("v_{binding}"))
                }
            }
        };
        let set_iter = |c: &mut Self, value: &str| {
            if temp.is_some() {
                c.emit_store(&iter_var, ":=", value);
            } else {
                c.emit_let(&iter_var, value);
            }
        };
        let one_node = match (&lo, &hi, rev) {
            (_, _, false) if !inclusive => true,
            (_, Bound::Lit(h), false) => *h < i16::MAX,
            (Bound::Lit(l), Bound::Lit(h), true) => {
                *l > i16::MIN
                    && (if inclusive {
                        *h < i16::MAX
                    } else {
                        *h > i16::MIN
                    })
            }
            _ => false,
        };
        // Adjusts a bound by ±1 for the one-node form (wrapping, like the VM's own step).
        let adjust = |c: &mut Self, b: &Bound, delta: i16| -> String {
            match b {
                Bound::Lit(v) => v.wrapping_add(delta).to_string(),
                Bound::Local(local) => {
                    match delta {
                        0 => {}
                        1 => c.line(format!("{local} += 1;")),
                        _ => c.line(format!("{local} -= 1;")),
                    }
                    local.clone()
                }
            }
        };
        let air = |b: &Bound| match b {
            Bound::Lit(v) => v.to_string(),
            Bound::Local(l) => l.clone(),
        };
        let mut edge_step = None;
        if one_node {
            let lo_adj = adjust(self, &lo, -1);
            let hi_adj = adjust(self, &hi, i16::from(inclusive));
            if rev {
                set_iter(self, &hi_adj);
                self.line(format!("{lp}while {iter_var} dec_gt {lo_adj} {{"));
            } else {
                set_iter(self, &lo_adj);
                self.line(format!("{lp}while {iter_var} inc_lt {hi_adj} {{"));
            }
        } else {
            let (lo_air, hi_air) = (air(&lo), air(&hi));
            let cmp = if inclusive { "<=" } else { "<" };
            self.line(format!("if {lo_air} {cmp} {hi_air} {{"));
            self.em.indent();
            // Inside the guard the range is non-empty, so `b - 1` cannot wrap.
            let last_hi = if inclusive {
                hi_air
            } else {
                match &hi {
                    Bound::Lit(v) => v.wrapping_sub(1).to_string(),
                    Bound::Local(local) => {
                        self.line(format!("{local} -= 1;"));
                        local.clone()
                    }
                }
            };
            let (first, last, step) = if rev {
                (last_hi, lo_air, "-=")
            } else {
                (lo_air, last_hi, "+=")
            };
            set_iter(self, &first);
            self.line(format!("{lp}while true {{"));
            edge_step = Some(ContinueStep::Range {
                var: iter_var.clone(),
                last,
                step,
            });
        }
        self.em.indent();
        let after_loop = self.next_ignores_last_result;
        self.push_scope(ScopeFrame {
            cleanups: Vec::new(),
            is_loop_body: true,
            is_fn_root: false,
            is_air_while: true,
            owner_defer_id: self.current_defer_id,
            cancel_flag: cancel_flag.clone(),
            restore_stack_on_break: false,
            continue_step: edge_step.clone(),
            jump: jump.clone(),
            break_ignores_last_result: after_loop,
            continue_ignores_last_result: true,
            ..ScopeFrame::block()
        });
        if let Some(flag) = &cancel_flag {
            self.line("if my.person.priority == 0 {".to_owned());
            self.em.indent();
            self.emit_store(flag, ":=", "1");
            self.line("break;".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
        }
        // A `#[temp]` counter is a read-only operand, not a frame local: a helper it is passed
        // to gets its own copy.
        if binding != "_" {
            let counter = if temp.is_some() {
                Binding::Operand {
                    air: iter_var.clone(),
                    ty: ValueType::I16,
                }
            } else {
                Binding::Local {
                    air_name: iter_var.clone(),
                    ty: ValueType::I16,
                }
            };
            self.bind_var(binding.to_owned(), counter);
        }
        let (body_mark, raw_before) = (self.em.mark(), self.raw_blocks);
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
        let in_temp_loop = usize::from(temp.is_some());
        self.temp_loops += in_temp_loop;
        self.next_ignores_last_result = true;
        let res = self.lower_stmts(body);
        self.next_ignores_last_result = after_loop;
        let jf = self.cleanup_scopes.last().expect("range scope balanced");
        let (break_stack_self, break_cursor_moved, cont_stack_self, cont_cursor_moved) = (
            jf.break_stack_obj_may_be_self,
            jf.break_cursor_moved_here,
            jf.continue_stack_obj_may_be_self,
            jf.continue_cursor_moved_here,
        );
        let pop_res = self.pop_scope_and_run_cleanups();
        self.temp_loops -= in_temp_loop;
        if let Some(step) = &edge_step {
            self.emit_continue_step(step, None);
        }
        self.em.dedent();
        self.line("}".to_owned());
        if edge_step.is_some() {
            self.em.dedent();
            self.line("}".to_owned());
        }
        res.and(pop_res)?;
        let body_falls_through = !self.stmts_always_leave(body);
        let backedge_stack_self = before_loop_stack_self
            || (body_falls_through && self.stack_obj_may_be_self)
            || cont_stack_self;
        let backedge_cursor_moved = before_loop_cursor_moved
            || (body_falls_through && self.cursor_moved_here)
            || cont_cursor_moved;
        let mut exit_stack_self = backedge_stack_self || break_stack_self;
        let mut exit_cursor_moved = backedge_cursor_moved || break_cursor_moved;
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
                    owner_defer_id: this.current_defer_id,
                    jump: jump.clone(),
                    ..ScopeFrame::block()
                });
                if binding != "_" {
                    let recheck_var = this.fresh("rng_recheck");
                    this.bind_var(
                        binding.to_owned(),
                        Binding::Local {
                            air_name: recheck_var,
                            ty: ValueType::I16,
                        },
                    );
                }
                let r = this.lower_stmts(body);
                let recheck_jf = this.cleanup_scopes.last().expect("range for recheck scope");
                exit_stack_self |= recheck_jf.break_stack_obj_may_be_self;
                exit_cursor_moved |= recheck_jf.break_cursor_moved_here;
                let p = this.pop_scope_and_run_cleanups();
                r.and(p)
            })?;
        }
        self.stack_obj_may_be_self = exit_stack_self;
        self.cursor_moved_here = exit_cursor_moved;
        if temp.is_some() {
            self.check_temp_counter_untouched(start.span(), &iter_var, body_mark, raw_before)?;
        }
        if let Some(inner_flag) = &cancel_flag
            && let Some((_, outer_flag)) = self.enclosing_cancel_flag()
        {
            self.line(format!("if {inner_flag} != 0 {{"));
            self.em.indent();
            self.emit_store(&outer_flag, ":=", "1");
            self.em.dedent();
            self.line("}".to_owned());
        }
        self.emit_inline_fn_return_propagation(None)?;
        self.emit_cancel_propagation(None)?;
        Ok(())
    }

    /// A `#[temp(N)]` loop's body (its `defer` cleanups and the helpers it inlines included)
    /// may not write the counter. The loop's own steps are spelled `scope(8, N)` (see
    /// [`Self::emit_continue_step`]), which nothing else emits outside raw code, so every
    /// `temp[N]` write left in the body text is the body's. Raw code, which could spell either,
    /// is rejected.
    /// `let name[: ty] = init;`
    fn lower_let(
        &mut self,
        span: Span,
        name: &str,
        ty: Option<&V2Type>,
        init: &V2Expr,
        slot: Option<u8>,
    ) -> Result<()> {
        let init_aliases_self = self.expr_may_alias_self(init);
        let init_restores_self = self.expr_restores_self_cursor(init);
        let air_name = self.local_air_name(name, slot, span)?;
        let inferred_ty = if let V2Expr::Match {
            span: mspan,
            scrutinee,
            arms,
        } = init
        {
            // The arms write the binding directly (`let x;` emits no node).
            self.line(format!("let {air_name};"));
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
            self.line(format!("let {air_name};"));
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
            } else {
                self.saved_self_locals.remove(&air_name);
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
    fn lower_discard_let(&mut self, span: Span, init: &V2Expr) -> Result<()> {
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
            V2Expr::Try { .. } => return self.lower_stmt(&as_stmt),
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
                        self.lower_stmt(&as_if)
                    } else {
                        self.lower_stmt(&as_stmt)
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
                    self.line(format!("if {call} {{"));
                    self.line("}".to_owned());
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
                if self.trial_lower(true, |t| t.lower_stmt(&as_if)).is_ok() {
                    return Ok(());
                }
                return self.lower_hidden_discard(span, init);
            }
        };
        if let Some(callee) = callee {
            if let Some((module, decl, local)) = self.stmt_dispatch_helper(callee, callee_span)? {
                return if self.helper_returns_condition(&module, &decl, local) {
                    self.lower_stmt(&as_if)
                } else {
                    self.lower_stmt(&as_stmt)
                };
            }
            if self.resolve_callable(callee, callee_span)?.is_none() {
                return self.lower_builtin_discard(span, init);
            }
        }
        let Err(if_err) = self.trial_lower(true, |t| t.lower_stmt(&as_if)) else {
            return Ok(());
        };
        let Err(stmt_err) = self.trial_lower(true, |t| t.lower_stmt(&as_stmt)) else {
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
        let Err(stmt_err) = self.trial_lower(true, |t| t.lower_stmt(&as_stmt)) else {
            return Ok(());
        };
        let as_if = V2Stmt::If {
            span,
            cond: init.clone(),
            then_body: Vec::new(),
            else_body: Vec::new(),
        };
        if self.trial_lower(true, |t| t.lower_stmt(&as_if)).is_ok() {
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

    fn check_temp_counter_untouched(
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
                    "the body of this '#[temp]' loop writes its counter '{counter}' (directly, in a 'defer', or through a nested '#[temp]' loop)"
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

    /// `restore_stack` as for [`Self::emit_cancel_propagation`].
    pub(super) fn emit_inline_fn_return_propagation(
        &mut self,
        restore_stack: Option<Option<&str>>,
    ) -> Result<()> {
        if let Some(ret_flag) = self
            .active_inline_fn
            .as_ref()
            .and_then(|active| active.ret_flag.clone())
        {
            // If we're still inside an outer loop inside the inline fn (Wait: the inline fn's
            // own wrapper loop is at `fn_scope_depth`!), breaking out of an inner loop needs to
            // propagate upward until we exit the wrapper loop.
            self.line(format!("if {ret_flag} != 0 {{"));
            self.em.indent();
            if let Some(saved) = restore_stack {
                self.emit_loop_stack_restore(saved);
            }
            self.line("break;".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
        }
        Ok(())
    }

    /// The type a `{form} Some(name[: ann])` pattern binds for a result of type `inferred`.
    fn some_binding_type(
        &self,
        form: &str,
        span: Span,
        name: &str,
        ty_ann: Option<&V2Type>,
        inferred: ValueType,
    ) -> Result<ValueType> {
        let Some(ann) = ty_ann else {
            return Ok(inferred);
        };
        let expected =
            self.env
                .resolve_value_type(ann, &self.owner_module, self.in_object_scope, span)?;
        if !types_compatible_for_assign(&expected, &inferred) {
            return Err(Error::at(
                span,
                format!(
                    "'{form} Some({name}: {})' does not match '{}' result",
                    self.env.display_value_type(&expected),
                    self.env.display_value_type(&inferred)
                ),
            ));
        }
        Ok(expected)
    }

    /// `if let Some(v) = f(..) { .. } else { .. }` on a `#[ret(temp = N)] -> Option<T>` tree:
    /// the call's true exit binds `v` to `temp[N]` for the then block only, and its false exit
    /// runs the else block. The same nodes and locals as `let Some(v) = f(..) else { .. }`.
    pub(super) fn lower_if_let_some(
        &mut self,
        span: Span,
        name: &str,
        ty_ann: Option<&V2Type>,
        init: &V2Expr,
        then_body: &[V2Stmt],
        else_body: &[V2Stmt],
    ) -> Result<()> {
        let (sig, cspan, args, wrap) = match init {
            V2Expr::Call {
                span: cspan,
                callee,
                type_args,
                args,
            } if type_args.is_empty() => {
                let Some(sig) = self.resolve_callable(callee, *cspan)? else {
                    return Err(Error::at(span, IF_LET_NEEDS_OPTION_TREE));
                };
                (sig, *cspan, args.as_slice(), false)
            }
            V2Expr::MethodCall {
                span: cspan,
                receiver,
                method,
                type_args,
                args,
            } if type_args.is_empty() && !is_self_builtin_method(method) => {
                let Some((sig, wrap)) = self.resolve_method_callable(receiver, method, *cspan)?
                else {
                    return Err(Error::at(span, IF_LET_NEEDS_OPTION_TREE));
                };
                (sig, *cspan, args.as_slice(), wrap)
            }
            _ => return Err(Error::at(span, IF_LET_NEEDS_OPTION_TREE)),
        };
        let ResolvedReturnAbi::OptionValue { ty, temp } = &sig.ret else {
            return Err(Error::at(
                span,
                format!(
                    "'if let Some({name}) = ..' needs a call returning 'Option<T>' with '#[ret(temp = N)]', but {} does not",
                    sig.display
                ),
            ));
        };
        let temp = *temp;
        let final_ty = self.some_binding_type("if let", span, name, ty_ann, ty.clone())?;
        let call = self.prepare_callable_call(&sig, args, cspan)?;
        let saved = self.begin_self_cursor_call(&sig, wrap, cspan)?;
        if let Some(s) = &saved {
            let ok = self.fresh("opt_ok");
            self.line(format!("let {ok} = 0;"));
            self.line(format!("if {call} {{"));
            self.em.indent();
            self.emit_store(&ok, ":=", "1");
            self.em.dedent();
            self.line("}".to_owned());
            self.stack_op(mir::StackObjOp::Set(s));
            self.line(format!("if {ok} != 0 {{"));
        } else {
            self.line(format!("if {call} {{"));
        }
        self.em.indent();
        self.push_scope(ScopeFrame::block());
        let air_name = self.fresh(&format!("v_{name}"));
        self.emit_let(&air_name, &format!("temp[{temp}]"));
        self.record_option_alias(&air_name);
        self.bind_var(
            name.to_owned(),
            Binding::Local {
                air_name,
                ty: final_ty,
            },
        );
        let before_stack_self = self.stack_obj_may_be_self;
        let before_cursor_moved = self.cursor_moved_here;
        let r1 = self.lower_stmts(then_body);
        let p1 = self.pop_scope_and_run_cleanups();
        let after_then_stack_self = self.stack_obj_may_be_self;
        let after_then_cursor_moved = self.cursor_moved_here;
        self.em.dedent();
        if else_body.is_empty() {
            self.stack_obj_may_be_self = before_stack_self || after_then_stack_self;
            self.cursor_moved_here = before_cursor_moved || after_then_cursor_moved;
            self.line("}".to_owned());
            return r1.and(p1);
        }
        self.stack_obj_may_be_self = before_stack_self;
        self.cursor_moved_here = before_cursor_moved;
        self.line("} else {".to_owned());
        self.em.indent();
        self.push_scope(ScopeFrame::block());
        let r2 = self.lower_stmts(else_body);
        let p2 = self.pop_scope_and_run_cleanups();
        let after_else_stack_self = self.stack_obj_may_be_self;
        let after_else_cursor_moved = self.cursor_moved_here;
        self.em.dedent();
        self.line("}".to_owned());
        self.stack_obj_may_be_self = after_then_stack_self || after_else_stack_self;
        self.cursor_moved_here = after_then_cursor_moved || after_else_cursor_moved;
        r1.and(p1).and(r2).and(p2)
    }

    pub(super) fn lower_let_some(
        &mut self,
        span: Span,
        name: &str,
        ty_ann: Option<&V2Type>,
        init: &V2Expr,
        else_body: &[V2Stmt],
    ) -> Result<()> {
        if !stmts_unconditionally_diverge(
            else_body,
            self.env,
            &self.owner_module,
            self.in_object_scope,
        ) {
            return Err(Error::at(
                span,
                format!(
                    "'let Some({name}) = ... else {{ ... }}' else-block must diverge (end with return, break, or continue)"
                ),
            ));
        }
        // Form 1: `let Some(val) = obj.run_functional[_with_icon](kind [, args...]) else { ... };`
        if let V2Expr::MethodCall {
            span: mspan,
            receiver,
            method,
            type_args,
            args,
        } = init
            && matches!(
                method.as_str(),
                "run_functional" | "run_functional_with_icon"
            )
        {
            let change_icon = method == "run_functional_with_icon";
            let (ret_ty, saved_stack_obj) = self.emit_run_functional_let_some(
                receiver,
                type_args,
                args,
                *mspan,
                name,
                ty_ann,
                else_body,
                change_icon,
            )?;
            let air_name = self.fresh(&format!("v_{name}"));
            self.line(format!("let {air_name} = temp[0];"));
            self.emit_stack_restore(&saved_stack_obj);
            self.bind_var(
                name.to_owned(),
                Binding::Local {
                    air_name,
                    ty: ret_ty,
                },
            );
            return Ok(());
        }

        // Form 2: `let Some(obj) = CreateObject::new(GUID)...spawn() else { ... };`
        //      or `let Some(obj) = CreateObject::typed::<T>()...spawn() else { ... };`
        if let Some(chain) = self.extract_unshadowed_builder(init)
            && chain.noun == "CreateObject"
        {
            if chain.terminal == "spawn_into_stack" {
                return Err(Error::at(
                    chain.terminal_span,
                    "test CreateObject::...spawn_into_stack() as a condition to keep its result in stack_obj",
                ));
            }
            if chain.terminal != "spawn" {
                return Err(Error::at(
                    chain.terminal_span,
                    format!(
                        "unknown CreateObject terminal '.{}()' in 'let Some(...) = ... else {{ ... }}' (expected '.spawn()')",
                        chain.terminal
                    ),
                ));
            }
            if !chain.terminal_type_args.is_empty() {
                return Err(Error::at(
                    chain.terminal_span,
                    "CreateObject::spawn() does not accept type arguments (use CreateObject::typed::<T>())",
                ));
            }
            if !chain.terminal_args.is_empty() {
                return Err(Error::at(
                    chain.terminal_span,
                    "CreateObject::spawn() takes no arguments",
                ));
            }
            let (prim_air, inferred_ty) = self.format_create_object_builder(&chain)?;
            let final_ty = self.some_binding_type("let", span, name, ty_ann, inferred_ty)?;
            let saved_stack_obj = self.save_stack_obj_for_move();
            self.line(format!("if !{prim_air} {{"));
            self.em.indent();
            self.emit_restore_stack_obj(saved_stack_obj.as_deref());
            self.push_scope(ScopeFrame::block());
            let r = self.lower_stmts(else_body);
            let p = self.pop_scope_and_run_cleanups();
            self.em.dedent();
            self.line("}".to_owned());
            r.and(p)?;

            let air_name = self.fresh(&format!("v_{name}"));
            self.stack_op(mir::StackObjOp::Save(&air_name));
            self.emit_restore_stack_obj(saved_stack_obj.as_deref());
            self.bind_var(
                name.to_owned(),
                Binding::Local {
                    air_name,
                    ty: final_ty,
                },
            );
            return Ok(());
        }

        // Form 3: `let Some(v) = f(..) else { ... };` or `let Some(v) = self.f(..) else { ... };`
        // on a `#[ret(temp = N)] -> Option<T>` tree: the call's false exit runs the else block,
        // and `v` is the value its true exit left in `temp[N]`.
        let opt_callable = match init {
            V2Expr::Call {
                span: cspan,
                callee,
                type_args,
                args,
            } if type_args.is_empty() => self
                .resolve_callable(callee, *cspan)?
                .map(|sig| (sig, *cspan, args.as_slice(), false)),
            V2Expr::MethodCall {
                span: cspan,
                receiver,
                method,
                type_args,
                args,
            } if type_args.is_empty() && !is_self_builtin_method(method) => self
                .resolve_method_callable(receiver, method, *cspan)?
                .map(|(sig, wrap)| (sig, *cspan, args.as_slice(), wrap)),
            _ => None,
        };
        if let Some((sig, cspan, args, wrap)) = opt_callable {
            let ResolvedReturnAbi::OptionValue { ty, temp } = &sig.ret else {
                return Err(Error::at(
                    span,
                    format!(
                        "'let Some({name}) = ..' needs a call returning 'Option<T>' with '#[ret(temp = N)]', but {} does not",
                        sig.display
                    ),
                ));
            };
            let temp = *temp;
            let final_ty = self.some_binding_type("let", span, name, ty_ann, ty.clone())?;
            let call = self.prepare_callable_call(&sig, args, cspan)?;
            let saved = self.begin_self_cursor_call(&sig, wrap, cspan)?;
            self.line(format!("if !{call} {{"));
            self.em.indent();
            if let Some(s) = &saved {
                self.stack_op(mir::StackObjOp::Set(s));
            }
            self.push_scope(ScopeFrame::block());
            let r = self.lower_stmts(else_body);
            let p = self.pop_scope_and_run_cleanups();
            self.em.dedent();
            self.line("}".to_owned());
            if let Some(s) = &saved {
                self.stack_op(mir::StackObjOp::Set(s));
            }
            r.and(p)?;
            let air_name = self.fresh(&format!("v_{name}"));
            self.emit_let(&air_name, &format!("temp[{temp}]"));
            self.record_option_alias(&air_name);
            self.bind_var(
                name.to_owned(),
                Binding::Local {
                    air_name,
                    ty: final_ty,
                },
            );
            return Ok(());
        }

        // Form 4: `let Some(obj) = find_best_object[::<T>](...) else { ... };`
        let V2Expr::Call {
            callee,
            type_args,
            args,
            ..
        } = init
        else {
            return Err(Error::at(
                span,
                "'let Some(x) = ... else { ... }' requires find_best_object(...), CreateObject::...spawn(), obj.run_functional(...), or a call returning 'Option<T>'",
            ));
        };
        let V2Expr::Ident(_, fname) = callee.as_ref() else {
            return Err(Error::at(
                span,
                "'let Some(x) = ... else { ... }' requires find_best_object(...), CreateObject::...spawn(), obj.run_functional(...), or a call returning 'Option<T>'",
            ));
        };

        // Typed `find_best_object::<T>(kind [, flags: f])`: runtime-checked against T's GUIDs so
        // a higher-scoring foreign object can NEVER be bound as T, AND a lower-scoring T is still
        // found via fallback `set_to_next(guid, T::lead_guid)` scan!
        if fname == "find_best_object" && !type_args.is_empty() {
            let plan = self.parse_find_best_object(type_args, args, span)?;
            let schema = plan
                .typed_schema
                .expect("non-empty type_args yields schema");
            let inferred_ty = ValueType::ObjectRef(schema.canonical_key.clone());
            let final_ty = if let Some(ann) = ty_ann {
                let expected = self.env.resolve_value_type(
                    ann,
                    &self.owner_module,
                    self.in_object_scope,
                    span,
                )?;
                if !types_compatible_for_assign(&expected, &inferred_ty) {
                    return Err(Error::at(
                        span,
                        format!(
                            "'let Some({name}: {})' does not match '{}' result",
                            self.env.display_value_type(&expected),
                            self.env.display_value_type(&inferred_ty)
                        ),
                    ));
                }
                expected
            } else {
                inferred_ty
            };

            let found_var = self.fresh(&format!("v_{name}"));
            let raw_var = self.fresh("fbo_raw");
            let cand_var = self.fresh("fbo_cand");
            // The fallback skips a candidate whose score word (the one Find Best Object reads
            // for the kind) is 0, as the primitive does; any other score is eligible.
            let score_field = match plan.kind_name.as_str() {
                "prep" => Some("stack.prep_score".to_owned()),
                "cook" => Some("stack.cook_score".to_owned()),
                kind => match crate::parser::function_kind(kind).map(|k| k.search) {
                    Some(crate::parser::FunctionSearch::Score(word)) => {
                        Some(format!("stack.data[{word}]"))
                    }
                    _ => None,
                },
            };
            let guard_summary = schema
                .functionals
                .get(&plan.kind_name)
                .map_or(FunctionalGuardSummary::Complex, |s| s.guard);
            let allow_fallback = !matches!(guard_summary, FunctionalGuardSummary::Complex);
            self.line(format!("let {found_var} = 0;"));
            let saved_stack_obj = self.save_stack_obj_for_move();
            self.line(format!("if {} {{", plan.prim_air));
            self.em.indent();
            self.stack_op(mir::StackObjOp::Save(&raw_var));
            self.line(format!("let {cand_var} = 0;"));
            let best_var = if allow_fallback && score_field.is_some() {
                let b = self.fresh("fbo_best");
                self.line(format!("let {b} = 0;"));
                Some(b)
            } else {
                None
            };
            self.line(format!(
                "while set_to_next(guid, {:#010x}, dest: {cand_var}) {{",
                schema.lead_guid
            ));
            self.em.indent();
            self.line(format!("if {cand_var} == {raw_var} {{"));
            self.em.indent();
            self.emit_store(&found_var, ":=", &cand_var);
            self.line("break;".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
            if allow_fallback {
                self.stack_op(mir::StackObjOp::Set(&cand_var));
                self.line("if stack.in_use == 0 {".to_owned());
                self.em.indent();
                self.line("if !stack.data[8] flag_test 10 {".to_owned());
                self.em.indent();
                let mut extra_blocks = 0usize;
                if (plan.flags & 4) != 0 {
                    self.line("if stack.room == my.room {".to_owned());
                    self.em.indent();
                    extra_blocks += 1;
                }
                if let FunctionalGuardSummary::AttrBool {
                    attr_index,
                    expect_true,
                } = guard_summary
                {
                    let cond = if expect_true {
                        format!("stack.attr[{attr_index}] != 0")
                    } else {
                        format!("stack.attr[{attr_index}] == 0")
                    };
                    self.line(format!("if {cond} {{"));
                    self.em.indent();
                    extra_blocks += 1;
                }
                if let (Some(sf), Some(bvar)) = (score_field.as_deref(), &best_var) {
                    self.line(format!("if {sf} != 0 {{"));
                    self.em.indent();
                    self.line(format!("if {found_var} == 0 {{"));
                    self.em.indent();
                    self.emit_store(&found_var, ":=", &cand_var);
                    self.emit_store(bvar, ":=", sf);
                    self.em.dedent();
                    self.line(format!("}} else if {sf} > {bvar} {{"));
                    self.em.indent();
                    self.emit_store(&found_var, ":=", &cand_var);
                    self.emit_store(bvar, ":=", sf);
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                } else {
                    self.line(format!("if {found_var} == 0 {{"));
                    self.em.indent();
                    self.emit_store(&found_var, ":=", &cand_var);
                    self.em.dedent();
                    self.line("}".to_owned());
                }
                for _ in 0..extra_blocks {
                    self.em.dedent();
                    self.line("}".to_owned());
                }
                self.em.dedent();
                self.line("}".to_owned());
                self.em.dedent();
                self.line("}".to_owned());
            }
            self.em.dedent();
            self.line("}".to_owned());

            // Multi-tile object support: if the VM's winner was a non-lead tile of T, accept it too.
            for &tile_guid in &schema.tile_guids {
                if tile_guid == schema.lead_guid {
                    continue;
                }
                let tchk = self.fresh("fbo_tile");
                self.line(format!("if {found_var} != {raw_var} {{"));
                self.em.indent();
                self.line(format!("let {tchk} = 0;"));
                self.line(format!(
                    "while set_to_next(guid, {tile_guid:#010x}, dest: {tchk}) {{"
                ));
                self.em.indent();
                self.line(format!("if {tchk} == {raw_var} {{"));
                self.em.indent();
                self.emit_store(&found_var, ":=", &raw_var);
                self.line("break;".to_owned());
                self.em.dedent();
                self.line("}".to_owned());
                self.em.dedent();
                self.line("}".to_owned());
                self.em.dedent();
                self.line("}".to_owned());
            }
            self.em.dedent();
            self.line("}".to_owned());

            self.line(format!("if {found_var} == 0 {{"));
            self.em.indent();
            self.emit_restore_stack_obj(saved_stack_obj.as_deref());
            self.push_scope(ScopeFrame::block());
            let r = self.lower_stmts(else_body);
            let p = self.pop_scope_and_run_cleanups();
            self.em.dedent();
            self.line("}".to_owned());
            r.and(p)?;

            self.emit_restore_stack_obj(saved_stack_obj.as_deref());
            if schema.canonical_key == self.env.self_object_key {
                self.record_self_alias(&found_var);
            }
            self.bind_var(
                name.to_owned(),
                Binding::Local {
                    air_name: found_var,
                    ty: final_ty,
                },
            );
            return Ok(());
        }

        let (prim_air, inferred_ty) = match fname.as_str() {
            "find_best_object" => {
                let plan = self.parse_find_best_object(type_args, args, span)?;
                (plan.prim_air, ValueType::ObjectId)
            }
            other => {
                return Err(Error::at(
                    span,
                    format!(
                        "'let Some({name}) = {other}(...)' is not supported (expected 'find_best_object', 'CreateObject::...spawn()', 'obj.run_functional', or a call returning 'Option<T>')"
                    ),
                ));
            }
        };
        let final_ty = if let Some(ann) = ty_ann {
            let expected =
                self.env
                    .resolve_value_type(ann, &self.owner_module, self.in_object_scope, span)?;
            if !types_compatible_for_assign(&expected, &inferred_ty) {
                return Err(Error::at(
                    span,
                    format!(
                        "'let Some({name}: {})' does not match '{}' result",
                        self.env.display_value_type(&expected),
                        self.env.display_value_type(&inferred_ty)
                    ),
                ));
            }
            expected
        } else {
            inferred_ty
        };

        let saved_stack_obj = self.save_stack_obj_for_move();
        self.line(format!("if !{prim_air} {{"));
        self.em.indent();
        self.emit_restore_stack_obj(saved_stack_obj.as_deref());
        self.push_scope(ScopeFrame::block());
        let r = self.lower_stmts(else_body);
        let p = self.pop_scope_and_run_cleanups();
        self.em.dedent();
        self.line("}".to_owned());
        r.and(p)?;

        let air_name = self.fresh(&format!("v_{name}"));
        self.stack_op(mir::StackObjOp::Save(&air_name));
        self.emit_restore_stack_obj(saved_stack_obj.as_deref());
        self.bind_var(
            name.to_owned(),
            Binding::Local {
                air_name,
                ty: final_ty,
            },
        );
        Ok(())
    }

    pub(super) fn lower_expr_stmt(&mut self, expr: &V2Expr) -> Result<()> {
        match expr {
            V2Expr::Try { span, inner } => {
                // Checked up front: the generic desugaring below may constant-fold its error
                // branch away before `return error;` would report it.
                if self.in_defer() {
                    return Err(Error::at(*span, "'?' cannot exit out of a 'defer' block"));
                }
                if let V2Expr::Call {
                    span: cspan,
                    callee,
                    type_args,
                    args,
                } = inner.as_ref()
                    && type_args.is_empty()
                    && let Some(sig) = self.resolve_callable(callee, *cspan)?
                {
                    return self.emit_callable_stmt(&sig, args, *cspan, true);
                }
                if let V2Expr::MethodCall {
                    span: cspan,
                    receiver,
                    method,
                    type_args,
                    args,
                } = inner.as_ref()
                    && type_args.is_empty()
                    && !is_self_builtin_method(method)
                    && let Some((sig, wrap)) =
                        self.resolve_method_callable(receiver, method, *cspan)?
                {
                    return self.emit_callable_stmt_wrapped(&sig, args, *cspan, true, wrap);
                }
                // Generic `cond?;` on a bool expression: `if !cond { return error; }`.
                let desugared = V2Stmt::If {
                    span: *span,
                    cond: V2Expr::Unary {
                        span: *span,
                        op: V2UnaryOp::Not,
                        inner: inner.clone(),
                    },
                    then_body: vec![V2Stmt::ReturnError {
                        span: *span,
                        panic: false,
                    }],
                    else_body: Vec::new(),
                };
                self.lower_stmt(&desugared)
            }
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } => {
                if !type_args.is_empty() {
                    return Err(Error::at(
                        *span,
                        "type arguments are only supported on 'CreateObject::typed::<T>', 'find_best_object::<T>', and 'objects_of::<T>'",
                    ));
                }
                if let Some(sig) = self.resolve_callable(callee, *span)? {
                    return self.emit_callable_stmt(&sig, args, *span, false);
                }
                if let V2Expr::Ident(_, fname) = callee.as_ref() {
                    match fname.as_str() {
                        "sleep" | "idle" => return self.emit_sleep(args, *span),
                        "play_sound" | "stop_all_sounds" => {
                            let (prim, on_self) = if fname == "play_sound" {
                                self.format_play_sound(args, *span)?
                            } else {
                                self.format_stop_all_sounds(args)?
                            };
                            return self.emit_sound_prim(&prim, on_self, *span);
                        }
                        "debit_funds" => {
                            let s = self.format_alter_budget(args, *span, false, false)?;
                            self.line(format!("{s};"));
                            return Ok(());
                        }
                        "credit_funds" => {
                            let s = self.format_alter_budget(args, *span, false, true)?;
                            self.line(format!("{s};"));
                            return Ok(());
                        }
                        "destroy_self" => {
                            self.check_self_mutable(*span, "call 'destroy_self()'")?;
                            let flags = self.remove_object_flags("destroy_self", args)?;
                            let target = match self.tree_ctx {
                                TreeContext::ObjectSelf => "me",
                                TreeContext::SimOnObject { .. } => "stack_obj",
                            };
                            let prim = if flags == 0 {
                                format!("remove_object({target})")
                            } else {
                                format!("remove_object({target}, flags: {flags})")
                            };
                            self.emit_on_self(prim);
                            return Ok(());
                        }
                        "set_graphic" => {
                            self.check_self_mutable(*span, "call 'set_graphic()'")?;
                            if args.len() != 1 {
                                return Err(Error::at(
                                    *span,
                                    "set_graphic(index) expects exactly one positional argument",
                                ));
                            }
                            let (val, _) = self.lower_value_expr(&args[0].value)?;
                            let cell = self.self_cell("data[0]", ValueType::I16);
                            return self.emit_lvalue_assign(&cell, V2AssignOp::Set, &val);
                        }
                        "set_motive_change" => {
                            let s = self.format_set_motive_change(args, *span)?;
                            self.line(format!("{s};"));
                            return Ok(());
                        }
                        "clear_motive_changes" => {
                            let pad = match args.as_slice() {
                                [] => String::new(),
                                [arr] => {
                                    let V2Expr::Array(aspan, elems) = &arr.value else {
                                        return Err(Error::at(
                                            arr.span,
                                            "clear_motive_changes() takes 0 arguments or an 8-byte pad array [b0, ..., b7]",
                                        ));
                                    };
                                    if elems.len() != 8 {
                                        return Err(Error::at(
                                            *aspan,
                                            format!(
                                                "clear_motive_changes([...]) pad array must have 8 bytes, found {}",
                                                elems.len()
                                            ),
                                        ));
                                    }
                                    const BASE: [u8; 8] = [0, 0, 0, 1, 0, 0, 0, 0];
                                    let mut parts = Vec::new();
                                    for (i, e) in elems.iter().enumerate() {
                                        let b = self.eval_builtin_int(
                                            e,
                                            "clear_motive_changes pad byte",
                                            0,
                                            255,
                                        )? as u8;
                                        if b != BASE[i] {
                                            parts.push(format!("{i}: {b:#04x}"));
                                        }
                                    }
                                    if parts.is_empty() {
                                        return Err(Error::at(
                                            *aspan,
                                            "clear_motive_changes() pad array matches default operand bytes; omit it",
                                        ));
                                    }
                                    format!(" pad({})", parts.join(", "))
                                }
                                _ => {
                                    return Err(Error::at(
                                        *span,
                                        "clear_motive_changes() takes 0 arguments or an 8-byte pad array [b0, ..., b7]",
                                    ));
                                }
                            };
                            self.line(format!("clear_motive_changes(){pad};"));
                            return Ok(());
                        }
                        _ => {
                            // User helper function call (including std::prelude::animate/route_to/snap).
                            if let Some((fn_mod, fn_decl, is_local)) =
                                self.env
                                    .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                            {
                                if fn_mod == "std::prelude"
                                    && self.helper_returns_condition(&fn_mod, &fn_decl, is_local)
                                    && self.has_single_inline_tail_return(&fn_decl)
                                {
                                    let (prim, _) = self
                                        .inline_helper_call_mode(
                                            &fn_mod,
                                            &fn_decl,
                                            is_local,
                                            args,
                                            *span,
                                            InlineCallMode::TailCondition,
                                            false,
                                        )?
                                        .expect("std::prelude bool helper returns a condition");
                                    self.line(format!("{prim};"));
                                    return Ok(());
                                }
                                let _ = self.inline_helper_call(
                                    &fn_mod, &fn_decl, is_local, args, *span, false,
                                )?;
                                return Ok(());
                            }
                            if fname == "set_dynamic_sprite" {
                                return self.lower_set_dynamic_sprite(args, *span);
                            }
                            if fname == "distance_to" && args.len() == 2 {
                                return self
                                    .lower_distance_into_place(&args[0], &args[1], None, None);
                            }
                            // `expr(a > b, 0xNN);`: the padded comparison's node, both
                            // exits on to the next statement (as `if expr(..) {}`).
                            if fname == "expr" {
                                let cmp = self.format_padded_compare(args, *span)?;
                                self.line(format!("if {cmp} {{"));
                                self.line("}".to_owned());
                                return Ok(());
                            }
                            if let Some(prim) = self.format_prim_builtin(fname, args, *span)? {
                                if matches!(fname.as_str(), "inc_lt" | "dec_gt") {
                                    self.line(format!("if {prim} {{"));
                                    self.line("}".to_owned());
                                } else {
                                    self.line(format!("{prim};"));
                                }
                                return Ok(());
                            }
                            if fname == "random" {
                                return Err(Error::at(
                                    *span,
                                    "random(n) returns a value; assign it (e.g. 'let x = random(n);') or use 'random(&mut dst, n);'",
                                ));
                            }
                            return Err(Error::at(*span, format!("unknown function '{fname}'")));
                        }
                    }
                }
                Err(Error::at(*span, "unsupported call target expression"))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } => {
                if self.try_lower_builder_stmt(expr)? {
                    return Ok(());
                }
                if !is_self_builtin_method(method)
                    && type_args.is_empty()
                    && let Some((sig, wrap)) =
                        self.resolve_method_callable(receiver, method, *span)?
                {
                    return self.emit_callable_stmt_wrapped(&sig, args, *span, false, wrap);
                }
                match method.as_str() {
                    "run_functional" | "run_functional_with_icon" => {
                        if !type_args.is_empty() {
                            return Err(Error::at(
                                *span,
                                format!(
                                    "type arguments on {method} are only valid inside 'let Some(x) = obj.{method}::<T>(...)'"
                                ),
                            ));
                        }
                        let change_icon = method == "run_functional_with_icon";
                        self.emit_run_functional(receiver, args, *span, None, change_icon)?;
                        Ok(())
                    }
                    // `x.play_sound(s)`, `x.stop_all_sounds()`, `x.refresh([mode])`: positional
                    // method forms of the builtins with receiver as target.
                    "play_sound" | "stop_all_sounds" | "refresh" => {
                        if !type_args.is_empty() {
                            return Err(Error::at(
                                *span,
                                format!("'.{method}()' does not accept type arguments"),
                            ));
                        }
                        let recv_arg = CallArg {
                            span: receiver.span(),
                            value: (**receiver).clone(),
                        };
                        match method.as_str() {
                            "refresh" => {
                                if args.len() > 1 {
                                    return Err(Error::at(
                                        *span,
                                        "'.refresh([mode])' expects 0 or 1 positional argument",
                                    ));
                                }
                                let mut full = vec![recv_arg];
                                full.extend(args.iter().cloned());
                                let prim = self
                                    .format_prim_builtin("refresh", &full, *span)?
                                    .expect("refresh is a primitive builtin");
                                self.line(format!("{prim};"));
                            }
                            "play_sound" => {
                                if args.len() != 1 {
                                    return Err(Error::at(
                                        *span,
                                        "'.play_sound(sound)' expects 1 positional argument (use PlaySound::new(sound).target(x)...play() for flags)",
                                    ));
                                }
                                let full = vec![args[0].clone(), recv_arg];
                                let (prim, on_self) = self.format_play_sound(&full, *span)?;
                                self.emit_sound_prim(&prim, on_self, *span)?;
                            }
                            _ => {
                                if !args.is_empty() {
                                    return Err(Error::at(
                                        *span,
                                        "'.stop_all_sounds()' takes no arguments",
                                    ));
                                }
                                let full = vec![recv_arg];
                                let (prim, on_self) = self.format_stop_all_sounds(&full)?;
                                self.emit_sound_prim(&prim, on_self, *span)?;
                            }
                        }
                        Ok(())
                    }
                    // `sim.debit_funds(n [, cat])` / `sim.credit_funds(n [, cat])`
                    "debit_funds" | "credit_funds" => {
                        let s =
                            self.format_budget_method(receiver, method, type_args, args, *span)?;
                        self.line(format!("{s};"));
                        Ok(())
                    }
                    "set" | "clear" | "set_all" | "clear_all" => {
                        if !type_args.is_empty() {
                            return Err(Error::at(
                                *span,
                                format!("'.{method}()' does not accept type arguments"),
                            ));
                        }
                        self.emit_bitflag_mutate(receiver, method, args, *span)
                    }
                    "remove" => {
                        let prim = self.format_remove_method(receiver, type_args, args, *span)?;
                        self.line(format!("{prim};"));
                        Ok(())
                    }
                    _ => {
                        if self.is_self_receiver_expr(receiver) {
                            if !type_args.is_empty() {
                                return Err(Error::at(
                                    *span,
                                    format!("'.{method}()' does not accept type arguments"),
                                ));
                            }
                            if let Some((fn_mod, fn_decl, is_local)) =
                                self.env
                                    .lookup_fn(&self.owner_module, method, self.in_object_scope)
                            {
                                let _ = self.inline_helper_call(
                                    &fn_mod, &fn_decl, is_local, args, *span, true,
                                )?;
                                return Ok(());
                            }
                        }
                        Err(Error::at(*span, format!("unknown method '.{method}(...)'")))
                    }
                }
            }
            other => Err(Error::at(
                other.span(),
                "expression has no effect as a statement",
            )),
        }
    }

    pub(super) fn emit_sound_prim(&mut self, prim: &str, on_self: bool, _span: Span) -> Result<()> {
        if on_self {
            self.emit_on_self(prim.to_owned());
        } else {
            self.line(format!("{prim};"));
        }
        Ok(())
    }

    pub(super) fn lower_sound_prim_value(
        &mut self,
        prim: &str,
        on_self: bool,
        _span: Span,
    ) -> Result<String> {
        let dst = self.fresh("snd");
        self.line(format!("let {dst} = 0;"));
        let saved = if on_self && self.self_stack_target() != "stack_obj" {
            let s = self.save_stack_obj_for_move();
            let target = self.self_stack_target().to_owned();
            self.stack_op(mir::StackObjOp::Set(&target));
            Some(s)
        } else {
            None
        };
        self.line(format!("if {prim} {{"));
        self.em.indent();
        self.emit_store(&dst, ":=", "1");
        self.em.dedent();
        self.line("}".to_owned());
        if let Some(s) = saved {
            self.emit_restore_stack_obj(s.as_deref());
        }
        Ok(dst)
    }

    pub(super) fn maybe_auto_deref_mut_ref(&self, expr: &V2Expr) -> Option<V2Expr> {
        if let V2Expr::Ident(span, name) = expr
            && matches!(self.lookup_var(name), Some(Binding::MutRef { .. }))
        {
            return Some(V2Expr::Deref {
                span: *span,
                inner: Box::new(expr.clone()),
            });
        }
        None
    }

    /// `flags.set(F)` / `flags.clear(F)`, and the list forms `flags.set_all([A, B])` /
    /// `flags.clear_all([A, B])`, which lower exactly as `.set(A | B)` / `.clear(A | B)`.
    pub(super) fn emit_bitflag_mutate(
        &mut self,
        receiver: &V2Expr,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<()> {
        let is_set = matches!(method, "set" | "set_all");
        let folded;
        let args = if FLAG_LIST_METHODS.contains(&method) {
            folded = [fold_flag_list(method, args, span)?];
            &folded[..]
        } else {
            args
        };
        if args.len() != 1 {
            return Err(Error::at(
                span,
                format!("'.{method}(flag)' expects exactly 1 positional argument"),
            ));
        }
        let derefed = self.maybe_auto_deref_mut_ref(receiver);
        let target_expr = derefed.as_ref().unwrap_or(receiver);
        self.check_place_mutable(
            target_expr,
            span,
            &format!("mutate 'self' via '.{method}()'"),
        )?;
        let lval = self.resolve_lvalue(target_expr)?;
        let ValueType::Bitflags(key) = lval.value_type().clone() else {
            return Err(Error::at(
                span,
                format!(
                    "'.{method}(...)' requires a bitflags target, found '{}'",
                    self.env.display_value_type(lval.value_type())
                ),
            ));
        };
        if let Some((mask, single_bit)) = self.try_eval_const_bitflag(&args[0].value, &key)? {
            if let Some(bit) = single_bit {
                let op = if is_set {
                    V2AssignOp::FlagSet
                } else {
                    V2AssignOp::FlagClear
                };
                return self.emit_lvalue_assign(&lval, op, &bit.to_string());
            }
            if is_set {
                return self.emit_lvalue_assign(&lval, V2AssignOp::BitOr, &mask.to_string());
            }
            return self.emit_lvalue_assign(&lval, V2AssignOp::BitAnd, &(!mask).to_string());
        }
        // The receiver comes first: a cell of the stack object names the object the cursor holds
        // before the argument runs.
        if Self::stack_cell_store(&lval).is_some() && self.expr_may_move_cursor(&args[0].value) {
            return Err(Error::at(
                args[0].span,
                format!(
                    "'.{method}(..)': the argument may move 'stack_obj', which the receiver is a cell of (compute it into a local first)"
                ),
            ));
        }
        let (rhs_air, rhs_ty) = self.lower_value_expr(&args[0].value)?;
        if !types_compatible_for_assign(&ValueType::Bitflags(key.clone()), &rhs_ty)
            || !matches!(rhs_ty, ValueType::Bitflags(_))
        {
            return Err(Error::at(
                args[0].span,
                format!(
                    "type mismatch in '.{method}(...)': expected '{}', found '{}'",
                    self.env.display_value_type(&ValueType::Bitflags(key)),
                    self.env.display_value_type(&rhs_ty)
                ),
            ));
        }
        if is_set {
            self.emit_lvalue_assign(&lval, V2AssignOp::BitOr, &rhs_air)
        } else {
            let inv = self.fresh("bf_inv");
            self.line(format!("let {inv} = -1;"));
            self.line(format!("{inv} ^= {rhs_air};"));
            self.emit_lvalue_assign(&lval, V2AssignOp::BitAnd, &inv)
        }
    }

    /// Rejects an ambient `param[N]` (with `param` naming no binding) in `stmt`'s own
    /// expressions: an argument word is named as a parameter (`fn f(&self, mut arg_0: i16)`),
    /// a `#[param(N)] let`, or read in `raw { }`. Nested statement lists are checked as they are
    /// lowered.
    fn reject_ambient_params(&self, stmt: &V2Stmt) -> Result<()> {
        self.reject_ambient_param_exprs(&crate::v2::lint::stmt_exprs(stmt))
    }

    /// [`Self::reject_ambient_params`] for expressions lowered outside a statement: an
    /// expression-bodied guard (`=> param[0] == 1`) or an inline helper's default argument.
    pub(super) fn reject_ambient_param_exprs(&self, exprs: &[&V2Expr]) -> Result<()> {
        if crate::v2::ambient_params_allowed() || self.lookup_var("param").is_some() {
            return Ok(());
        }
        let mut found = None;
        for &e in exprs {
            crate::v2::specialize::visit_expr(e, &mut |x| {
                if found.is_none()
                    && let V2Expr::Index { span, base, index } = x
                    && matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "param")
                {
                    found = Some((*span, self.eval_const_i16(index).ok()));
                }
            });
        }
        let Some((span, n)) = found else {
            return Ok(());
        };
        let (word, name) = match n {
            Some(n) => (format!("param[{n}]"), format!("param_{n}")),
            None => ("param[..]".to_owned(), "param_N".to_owned()),
        };
        let n = n.map_or_else(|| "N".to_owned(), |n| n.to_string());
        Err(Error::at(
            span,
            format!(
                "ambient '{word}' is only allowed in 'raw {{ }}': name the argument word as a parameter ('mut arg_{n}: i16'), bind it with '#[param({n})] let {name}: i16;', or read it in 'raw {{ }}'"
            ),
        ))
    }

    /// `#[param(n)] let [mut] name: T;`: binds `name` to the frame's argument word `param[n]`
    /// (mutable, like any `let`). The word must be one of the frame's arguments, and named
    /// once: a tree's positional parameter already names its word.
    fn bind_param_word(&mut self, span: Span, name: &str, ty: &V2Type, n: usize) -> Result<()> {
        let resolved =
            self.env
                .resolve_value_type(ty, &self.owner_module, self.in_object_scope, span)?;
        if n >= self.frame_args {
            return Err(Error::at(
                span,
                format!(
                    "'#[param({n})]' names param[{n}], outside this tree's {} argument(s) (pin '#[bhav(args = N)]' or '#[frame(args = N)]', or read the word in 'raw {{ }}')",
                    self.frame_args
                ),
            ));
        }
        // A positional parameter names its word for the whole tree: shadowing the name does
        // not free the word, and an inline helper (fresh scopes, the caller's frame) may not
        // write a word its caller declared immutable.
        if let Some((other, mutable)) = self.positional_params.get(&n) {
            let in_helper = !self.inline_call_stack.is_empty();
            if !in_helper {
                return Err(Error::at(
                    span,
                    format!("param[{n}] is already named '{other}'; use that name"),
                ));
            }
            if !mutable {
                return Err(Error::at(
                    span,
                    format!(
                        "'#[param({n})]' names param[{n}], the caller's immutable parameter '{other}'; declare it 'mut {other}' there, or read the word in 'raw {{ }}'"
                    ),
                ));
            }
        }
        // Another name for the same word, shadowed or not, would hide which one a read means.
        for scope in self.var_scopes.iter().rev() {
            for (other, b) in scope {
                if matches!(b, Binding::BhavParam { index, .. } if *index == n) {
                    return Err(Error::at(
                        span,
                        format!("param[{n}] is already named '{other}'; use that name"),
                    ));
                }
            }
        }
        self.bind_var(
            name.to_owned(),
            Binding::BhavParam {
                index: n,
                ty: resolved,
                mutable: true,
            },
        );
        Ok(())
    }
}

/// The one argument a bitflags list method (`set_all`, `clear_all`, `contains_all`,
/// `contains_any`) stands for: its flags joined by `|`, folded left as `A | B | C` parses, so
/// the list form lowers exactly as the single-argument method over that union. An empty list
/// is refused: it names no flag, and `contains_all([])` / `contains_any([])` would be a
/// constant answer.
pub(super) fn fold_flag_list(method: &str, args: &[CallArg], span: Span) -> Result<CallArg> {
    let mut items = args.iter();
    let Some(first) = items.next() else {
        return Err(Error::at(
            span,
            format!("'.{method}([])' names no flags: list at least one ('.{method}([A])')"),
        ));
    };
    let value = items.fold(first.value.clone(), |lhs, a| V2Expr::Binary {
        span: a.value.span(),
        lhs: Box::new(lhs),
        op: V2BinOp::BitOr,
        rhs: Box::new(a.value.clone()),
    });
    Ok(CallArg {
        span: first.span,
        value,
    })
}

/// Whether every use of `cell` in the `.air` text is a read: the right side of an assignment or
/// an operator, a side of a comparison, or the input of `idle` / `random`. Anything else (a
/// primitive's argument, which may be an output) may write it.
fn counter_only_read(air: &str, cell: &str) -> bool {
    const AFTER_READS: &[&str] = &["==", "!=", "<=", ">=", "<", ">", "flag_test"];
    const BEFORE_READS: &[&str] = &[
        "=",
        "<",
        ">",
        "flag_test",
        "inc_lt",
        "dec_gt",
        "flag_set",
        "flag_clear",
        "sqrt",
    ];
    air.match_indices(cell).all(|(at, _)| {
        let before = air[..at].trim_end();
        let after = air[at + cell.len()..].trim_start();
        let line = before.rsplit('\n').next().unwrap_or("").trim_start();
        BEFORE_READS.iter().any(|op| before.ends_with(op))
            || (AFTER_READS.iter().any(|op| after.starts_with(op)) && !after.starts_with("<<="))
            || (line == "idle(" && after.starts_with(')'))
            || (line.starts_with("random(") && line.ends_with(',') && after.starts_with(')'))
    })
}

/// Whether the `.air` text stores into `cell` (an assignment, compound assignment, or one of the
/// in-place operators `inc_lt` / `dec_gt` / `flag_set` / `flag_clear` / `sqrt` with `cell` on the
/// left). Calls and primitives that write temps as a side effect are not visible here.
fn air_writes_cell(air: &str, cell: &str) -> bool {
    const WRITES: &[&str] = &[
        ":=",
        "=",
        "+=",
        "-=",
        "*=",
        "/=",
        "%=",
        "&=",
        "|=",
        "^=",
        "<<=",
        ">>=",
        "inc_lt",
        "dec_gt",
        "flag_set",
        "flag_clear",
        "sqrt",
    ];
    air.match_indices(cell).any(|(at, _)| {
        let before_ok = air[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'));
        let op = air[at + cell.len()..]
            .split_whitespace()
            .next()
            .unwrap_or("");
        // A primitive's output argument (`dest: temp[0]`) writes it too.
        let is_dest = air[..at].trim_end().ends_with("dest:");
        before_ok && (WRITES.contains(&op) || is_dest)
    })
}

/// `e as i16 as i16 ..` → `e` and the span of the outermost cast, if there is one.
fn peel_as_i16(mut expr: &V2Expr) -> (&V2Expr, Option<Span>) {
    let mut at = None;
    while let V2Expr::Unary {
        span,
        op: V2UnaryOp::AsI16,
        inner,
    } = expr
    {
        at.get_or_insert(*span);
        expr = inner;
    }
    (expr, at)
}

/// The builtins `lower_expr_stmt` dispatches before user helpers: a statement `name(..);`
/// runs the builtin even when a helper has the name. Keep in step with its match.
const STMT_BUILTINS_BEFORE_HELPERS: &[&str] = &[
    "sleep",
    "idle",
    "play_sound",
    "stop_all_sounds",
    "debit_funds",
    "credit_funds",
    "destroy_self",
    "set_graphic",
    "set_motive_change",
    "clear_motive_changes",
];

/// Why an `if let Some(..) = ..` scrutinee is refused.
const IF_LET_NEEDS_OPTION_TREE: &str = "'if let Some(v) = ..' needs a call to a tree returning 'Option<T>' with '#[ret(temp = N)]'; find_best_object, CreateObject, and run_functional bind with 'let Some(v) = .. else { .. }'";

/// The target of a one-line `.air` assignment `target op value`, where `op` is one of
/// [`mir::ASSIGN_OPS`] outside any bracket: `scope(22, 0) := 7` → `scope(22, 0)`. Unlike
/// [`mir::classify`], which leaves a bracketed target to the optimizer as an unknown line, this
/// accepts every target the assembler does. `None` when the line is not an assignment (a call,
/// a comparison, a string).
fn air_assign_target(body: &str) -> Option<&str> {
    if body.contains('"') {
        return None;
    }
    let mut depth = 0i32;
    for (i, c) in body.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ' ' if depth == 0 => {
                let rest = &body[i + 1..];
                let op = rest.split(' ').next().unwrap_or("");
                if mir::ASSIGN_OPS.contains(&op) && rest.len() > op.len() {
                    let lhs = &body[..i];
                    return (!lhs.is_empty()).then_some(lhs);
                }
                return None;
            }
            _ => {}
        }
    }
    None
}

fn stmts_break_to_label(stmts: &[V2Stmt], label: &str) -> bool {
    fn expr_breaks_to_label(expr: &V2Expr, label: &str) -> bool {
        match expr {
            V2Expr::Block { body, .. } => stmts_break_to_label(body, label),
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                expr_breaks_to_label(cond, label)
                    || expr_breaks_to_label(then_value, label)
                    || expr_breaks_to_label(else_value, label)
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                expr_breaks_to_label(scrutinee, label)
                    || arms.iter().any(|a| expr_breaks_to_label(&a.value, label))
            }
            V2Expr::Unary { inner, .. }
            | V2Expr::Try { inner, .. }
            | V2Expr::Deref { inner, .. }
            | V2Expr::MutRef { inner, .. } => expr_breaks_to_label(inner, label),
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                items.iter().any(|x| expr_breaks_to_label(x, label))
            }
            V2Expr::Binary { lhs, rhs, .. } => {
                expr_breaks_to_label(lhs, label) || expr_breaks_to_label(rhs, label)
            }
            V2Expr::Call { callee, args, .. } => {
                expr_breaks_to_label(callee, label)
                    || args.iter().any(|a| expr_breaks_to_label(&a.value, label))
            }
            V2Expr::MethodCall { receiver, args, .. } => {
                expr_breaks_to_label(receiver, label)
                    || args.iter().any(|a| expr_breaks_to_label(&a.value, label))
            }
            V2Expr::Field { base, .. } => expr_breaks_to_label(base, label),
            V2Expr::Index { base, index, .. } => {
                expr_breaks_to_label(base, label) || expr_breaks_to_label(index, label)
            }
            V2Expr::Closure { body, .. } => stmts_break_to_label(body, label),
            _ => false,
        }
    }
    stmts.iter().any(|s| match s {
        V2Stmt::Break { label: Some(l), .. } => l == label,
        V2Stmt::Block {
            label: inner, body, ..
        } => inner != label && stmts_break_to_label(body, label),
        V2Stmt::While {
            cond,
            body,
            label: inner,
            ..
        } => {
            expr_breaks_to_label(cond, label)
                || (inner.as_deref() != Some(label) && stmts_break_to_label(body, label))
        }
        V2Stmt::ForEach {
            body,
            else_body,
            label: inner,
            ..
        } => {
            (inner.as_deref() != Some(label) && stmts_break_to_label(body, label))
                || else_body
                    .as_ref()
                    .is_some_and(|eb| stmts_break_to_label(eb, label))
        }
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_breaks_to_label(cond, label)
                || stmts_break_to_label(then_body, label)
                || stmts_break_to_label(else_body, label)
        }
        V2Stmt::IfLetSome {
            init,
            then_body,
            else_body,
            ..
        } => {
            expr_breaks_to_label(init, label)
                || stmts_break_to_label(then_body, label)
                || stmts_break_to_label(else_body, label)
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr_breaks_to_label(scrutinee, label)
                || arms.iter().any(|a| stmts_break_to_label(&a.body, label))
        }
        V2Stmt::WithLock { body, .. } | V2Stmt::Defer { body, .. } => {
            stmts_break_to_label(body, label)
        }
        V2Stmt::Let { init, .. } | V2Stmt::Assign { value: init, .. } => {
            expr_breaks_to_label(init, label)
        }
        V2Stmt::LetSome {
            init, else_body, ..
        } => expr_breaks_to_label(init, label) || stmts_break_to_label(else_body, label),
        V2Stmt::Expr { expr, .. } => expr_breaks_to_label(expr, label),
        V2Stmt::Return { value: Some(v), .. } => expr_breaks_to_label(v, label),
        _ => false,
    })
}

impl TreeLowerer<'_> {
    fn match_is_exhaustive(&self, scrutinee: &V2Expr, arms: &[MatchArm]) -> bool {
        if arms
            .iter()
            .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
            || extract_builder_chain(scrutinee)
                .is_some_and(|c| c.noun == "Dialog" && c.terminal == "show")
        {
            return true;
        }
        // Closed user enum covering every declared variant.
        fn collect_variants<'a>(
            pat: &'a MatchPattern,
            enum_name: &mut Option<&'a str>,
            seen: &mut BTreeSet<&'a str>,
        ) -> bool {
            match pat {
                MatchPattern::Path(_, segs) if segs.len() == 2 => {
                    match *enum_name {
                        Some(prev) if prev != segs[0].as_str() => return false,
                        None => *enum_name = Some(segs[0].as_str()),
                        _ => {}
                    }
                    seen.insert(segs[1].as_str());
                    true
                }
                MatchPattern::Or(_, alts) => {
                    alts.iter().all(|p| collect_variants(p, enum_name, seen))
                }
                _ => false,
            }
        }
        let mut enum_name: Option<&str> = None;
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        if arms
            .iter()
            .all(|arm| collect_variants(&arm.pattern, &mut enum_name, &mut seen))
            && let Some(en) = enum_name
            && let Some(def) = self
                .env
                .lookup_enum(&self.owner_module, en, self.in_object_scope)
            && !def.variants.is_empty()
            && def.variants.keys().all(|v| seen.contains(v.as_str()))
        {
            return true;
        }
        // Full `i16` range coverage (`-32768..=32767`), matching `match_lower.rs`.
        fn collect_i16_ranges(pat: &MatchPattern, out: &mut Vec<(i32, i32)>) {
            match pat {
                MatchPattern::Int(_, n) => out.push((i32::from(*n), i32::from(*n))),
                MatchPattern::Range(_, lo, hi) => out.push((i32::from(*lo), i32::from(*hi))),
                MatchPattern::Or(_, alts) => {
                    for p in alts {
                        collect_i16_ranges(p, out);
                    }
                }
                _ => {}
            }
        }
        let mut ranges: Vec<(i32, i32)> = Vec::new();
        for arm in arms {
            collect_i16_ranges(&arm.pattern, &mut ranges);
        }
        if !ranges.is_empty() {
            ranges.sort_unstable();
            let mut next = i32::from(i16::MIN);
            for (lo, hi) in ranges {
                if lo > next {
                    break;
                }
                next = next.max(hi + 1);
            }
            if next > i32::from(i16::MAX) {
                return true;
            }
        }
        false
    }

    /// Conservatively returns `true` when every path through `stmts` leaves the enclosing block
    /// via `return`, `panic!()`, `break`, or `continue` without falling through to the statement
    /// after `stmts`. Any `raw { ... }` block returns `false`.
    pub(super) fn stmts_always_leave(&self, stmts: &[V2Stmt]) -> bool {
        if stmts.iter().any(|s| matches!(s, V2Stmt::RawAir { .. })) {
            return false;
        }
        stmts.iter().any(|s| match s {
            V2Stmt::Return { .. }
            | V2Stmt::ReturnError { .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. } => true,
            V2Stmt::If {
                then_body,
                else_body,
                ..
            }
            | V2Stmt::IfLetSome {
                then_body,
                else_body,
                ..
            } => {
                !else_body.is_empty()
                    && self.stmts_always_leave(then_body)
                    && self.stmts_always_leave(else_body)
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                !arms.is_empty()
                    && self.match_is_exhaustive(scrutinee, arms)
                    && arms.iter().all(|a| self.stmts_always_leave(&a.body))
            }
            V2Stmt::Block { label, body, .. } => {
                self.stmts_always_leave(body) && !stmts_break_to_label(body, label)
            }
            V2Stmt::WithLock { body, .. } => self.stmts_always_leave(body),
            _ => false,
        })
    }
}

/// Whether `place op= value;` may be written in each branch of an `if` (`parts`: its
/// condition and values) instead of through a scratch copy, with nothing to tell the two
/// apart:
/// - a store that cannot trap or fault, which would leave a different last result: a local,
///   `temp[N]`, `local[N]`, `param[N]` or `my.attr[N]`, and no `/=` or `%=` (nor a flag op);
/// - nothing in the parts that calls or holds a block, which may move the cursor or set the
///   index of a place the compiler tracks, as an inlined helper may.
fn in_place_if_store<const N: usize>(air: &str, op: V2AssignOp, parts: [&V2Expr; N]) -> bool {
    if !matches!(
        op,
        V2AssignOp::Set
            | V2AssignOp::Add
            | V2AssignOp::Sub
            | V2AssignOp::Mul
            | V2AssignOp::BitAnd
            | V2AssignOp::BitOr
            | V2AssignOp::BitXor
    ) {
        return false;
    }
    let cell = match air.split_once('[') {
        None => !air.contains('.') && !air.contains('('),
        Some((base, rest)) => {
            matches!(base, "temp" | "local" | "param" | "my.attr")
                && rest.strip_suffix(']').is_some_and(|index| {
                    !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit())
                })
        }
    };
    if !cell || air == "stack_obj" {
        return false;
    }
    let mut calls = false;
    for part in parts {
        crate::v2::specialize::visit_expr(part, &mut |e| {
            calls |= matches!(
                e,
                V2Expr::Call { .. }
                    | V2Expr::MethodCall { .. }
                    | V2Expr::Try { .. }
                    | V2Expr::Block { .. }
                    | V2Expr::Closure { .. }
            );
        });
    }
    !calls
}
