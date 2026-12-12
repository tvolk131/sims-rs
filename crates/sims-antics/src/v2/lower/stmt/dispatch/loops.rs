//! Lowering `while` and `for` loops (arms of the dispatcher).

use super::*;

impl TreeLowerer<'_> {
    /// Lowers a `while` loop: an arm of [`Self::lower_stmt_at`].
    pub(super) fn lower_while_stmt(
        &mut self,
        span: &Span,
        cond: &V2Expr,
        cancel_on_abort: &bool,
        body: &[V2Stmt],
        label: &Option<String>,
    ) -> Result<()> {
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
                cancel_flag.is_none() && self.stmts_ignore_last_result(body, continue_ignores),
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
                && self.stmts_ignore_last_result(body, self.expr_starts_with_infallible_test(cond));
            let tree_exit = self.try_lower_logic_tree_exit(cond, tree_body_quiet, after_loop);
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
        let mut exit_stack_self = backedge_stack_self || break_stack_self || cond_exit_stack_self;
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

    /// Lowers a `for` loop over an object, person or index walk, with its `else` body: an arm of [`Self::lower_stmt_at`].
    pub(super) fn lower_for_each_stmt(&mut self, stmt: &V2Stmt) -> Result<()> {
        let V2Stmt::ForEach {
            span,
            binding,
            iter,
            cancel_on_abort,
            body,
            else_body,
            label,
        } = stmt
        else {
            unreachable!("only `for` statements reach `lower_for_each_stmt`")
        };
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
        let (mut break_stack_self, mut break_cursor_moved, cont_stack_self, cont_cursor_moved) = (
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
        let (pass_moved, break_moved) = crate::v2::mir::body_may_leave_stack_obj_moved(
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
            self.cursor_moved_here = (else_falls && self.cursor_moved_here) || break_cursor_moved;
        } else {
            self.stack_obj_may_be_self = exit_stack_self;
            self.cursor_moved_here = exit_cursor_moved;
        }
        self.close();
        if else_body.is_none() || (restore_on_exhaustion && else_diverges) || restore_after_break {
            self.emit_restore_stack_obj(loop_saved.as_deref());
        }
        let restore = restore_on_break.then_some(loop_saved.as_deref());
        self.emit_inline_fn_return_propagation(restore)?;
        self.emit_cancel_propagation(restore)?;
        Ok(())
    }
}
