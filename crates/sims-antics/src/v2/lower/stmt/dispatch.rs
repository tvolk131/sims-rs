//! The statement dispatcher: lowering one statement of any kind.

use super::option::OptionPattern;
use super::*;

mod assign;
mod loops;
mod returns;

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
            } => self.lower_assign_stmt(span, target, op, value),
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
            } => self.lower_while_stmt(span, cond, cancel_on_abort, body, label),
            V2Stmt::ForEach { .. } => self.lower_for_each_stmt(stmt),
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
            } => self.lower_return_stmt(span, value, bare_error),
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
