//! Lexical scopes and cleanups: `defer`, locks, loop exits, `continue` steps and cancel
//! propagation.

use super::*;

impl<'a> TreeLowerer<'a> {
    pub(super) fn push_scope(&mut self, frame: ScopeFrame) {
        self.var_scopes.push(BTreeMap::new());
        self.cleanup_scopes.push(frame);
    }

    pub(super) fn pop_scope_and_run_cleanups(&mut self) -> Result<()> {
        let frame = self.cleanup_scopes.pop().expect("cleanup_scopes balanced");
        let res = self.run_frame_cleanups(&frame);
        self.var_scopes.pop();
        res
    }

    pub(super) fn pop_scope_discard_cleanups(&mut self) {
        let frame = self.cleanup_scopes.pop().expect("cleanup_scopes balanced");
        for action in frame.cleanups.iter().rev() {
            if let CleanupAction::Unlock(lval) = action
                && let Some(pos) = self.held_locks.iter().rposition(|x| x == lval)
            {
                self.held_locks.remove(pos);
            }
        }
        self.var_scopes.pop();
    }

    pub(super) fn fn_scope_floor(&self) -> usize {
        self.cleanup_scopes
            .iter()
            .rposition(|f| f.is_fn_root)
            .unwrap_or(0)
    }

    pub(super) fn has_active_cleanups(&self) -> bool {
        let floor = self.fn_scope_floor();
        self.cleanup_scopes[floor..]
            .iter()
            .any(|f| !f.cleanups.is_empty())
    }

    /// Whether a `break` (when `brk`) or a `continue` (when `cont`) of the innermost loop emits
    /// code besides cleanups (which `has_any_active_cleanups` covers): a `continue`'s counter or
    /// range step, or a `break`'s stack-object restore in a `for ... else`. A raw block's own
    /// loop exit would skip it.
    pub(super) fn loop_exit_has_work(&self, brk: bool, cont: bool) -> bool {
        let floor = self.fn_scope_floor();
        let Some(frame) = self.cleanup_scopes[floor..]
            .iter()
            .rev()
            .find(|f| f.is_loop_body)
        else {
            return false;
        };
        (cont && frame.continue_step.is_some())
            || (brk
                && frame.restore_stack_on_break
                && (frame.loop_saved_cursor.is_some()
                    || self.has_self_obj_local
                    || matches!(self.tree_ctx, TreeContext::ObjectSelf)))
    }

    pub(super) fn has_any_active_cleanups(&self) -> bool {
        self.cleanup_scopes.iter().any(|f| !f.cleanups.is_empty())
    }

    pub(super) fn emit_cleanups_down_to(&mut self, start: usize) -> Result<()> {
        let saved = self.cleanup_scopes.split_off(start);
        let saved_locks = self.held_locks.clone();
        let mut res = Ok(());
        for frame in saved.iter().rev() {
            if let Err(e) = self.run_frame_cleanups(frame) {
                res = Err(e);
                break;
            }
        }
        self.held_locks = saved_locks;
        self.cleanup_scopes.extend(saved);
        res
    }

    pub(super) fn emit_all_cleanups(&mut self) -> Result<()> {
        let floor = self.fn_scope_floor();
        self.emit_cleanups_down_to(floor)
    }

    pub(super) fn emit_loop_cleanups(&mut self, span: Span, is_continue: bool) -> Result<()> {
        let floor = self.fn_scope_floor();
        let loop_idx = self.cleanup_scopes[floor..]
            .iter()
            .rposition(|f| f.is_loop_body)
            .map(|rel| floor + rel)
            .ok_or_else(|| {
                Error::at(
                    span,
                    if self.in_defer() {
                        if is_continue {
                            "'continue' cannot exit out of a 'defer' block"
                        } else {
                            "'break' cannot exit out of a 'defer' block"
                        }
                    } else if is_continue {
                        "'continue' outside of a loop"
                    } else {
                        "'break' outside of a loop"
                    },
                )
            })?;
        if self.cleanup_scopes[loop_idx].owner_defer_id != self.current_defer_id {
            return Err(Error::at(
                span,
                if is_continue {
                    "'continue' cannot exit out of a 'defer' block"
                } else {
                    "'break' cannot exit out of a 'defer' block"
                },
            ));
        }
        // As in Rust, an unlabelled `break` / `continue` does not pass through a labelled block
        // (the `.air` it lowers to would: a bare jump there skips blocks).
        if self.cleanup_scopes[loop_idx + 1..]
            .iter()
            .any(|f| f.is_label_block)
        {
            let what = if is_continue { "continue" } else { "break" };
            return Err(Error::at(
                span,
                format!(
                    "an unlabelled '{what}' inside a labelled block cannot leave the enclosing loop: label the loop and write '{what} 'label;'"
                ),
            ));
        }
        self.emit_cleanups_down_to(loop_idx)?;
        if is_continue {
            if let Some(step) = self.cleanup_scopes[loop_idx].continue_step.clone() {
                self.emit_continue_step(&step, None);
            }
            self.cleanup_scopes[loop_idx].continue_stack_obj_may_be_self |=
                self.stack_obj_may_be_self;
            self.cleanup_scopes[loop_idx].continue_cursor_moved_here |= self.cursor_moved_here;
        } else {
            if self.cleanup_scopes[loop_idx].restore_stack_on_break {
                let saved = self.cleanup_scopes[loop_idx].loop_saved_cursor.clone();
                self.emit_loop_stack_restore(saved.as_deref());
            }
            self.cleanup_scopes[loop_idx].break_stack_obj_may_be_self |= self.stack_obj_may_be_self;
            self.cleanup_scopes[loop_idx].break_cursor_moved_here |= self.cursor_moved_here;
        }
        Ok(())
    }

    /// The label a loop or labelled block carries: `None` without one. Its `.air` label is set
    /// only when some `break` / `continue` in `body` names it, so an unnamed one leaves the
    /// `.air` exactly as without the label. A label already carried by an enclosing loop or
    /// block of the same function is refused (Rust only warns; here it would be ambiguous to
    /// read).
    pub(super) fn loop_label(
        &mut self,
        span: Span,
        label: Option<&str>,
        body: &[V2Stmt],
    ) -> Result<Option<JumpLabel>> {
        let Some(name) = label else {
            return Ok(None);
        };
        let floor = self.fn_scope_floor();
        // A `defer` body is lowered where its scope closes, inside whatever loops are open
        // there; it cannot jump to them, so their labels do not clash with its own.
        if self.cleanup_scopes[floor..].iter().any(|f| {
            f.owner_defer_id == self.current_defer_id
                && f.jump.as_ref().is_some_and(|j| j.name == name)
        }) {
            return Err(Error::at(
                span,
                format!("the label '{name} shadows a label already in scope"),
            ));
        }
        let air = stmts_jump_to_label(body, name).then(|| self.fresh(&format!("l_{name}")));
        Ok(Some(JumpLabel {
            name: name.to_owned(),
            air,
        }))
    }

    /// `break 'label;` (or `continue 'label;` when `is_continue`): runs the cleanups of every
    /// scope down to the target's, puts the entry stack object back when it leaves an object
    /// `for` (whose exits do), runs the target loop's `continue` step, then jumps.
    pub(super) fn emit_labelled_jump(
        &mut self,
        span: Span,
        label: &str,
        is_continue: bool,
    ) -> Result<()> {
        let what = if is_continue { "continue" } else { "break" };
        let floor = self.fn_scope_floor();
        let Some(target) = self.cleanup_scopes[floor..]
            .iter()
            .rposition(|f| f.jump.as_ref().is_some_and(|j| j.name == label))
            .map(|rel| floor + rel)
        else {
            return Err(Error::at(
                span,
                if self.in_defer() {
                    format!("'{what}' cannot exit out of a 'defer' block")
                } else if self.active_inline_fn.is_some() || floor > 0 {
                    format!(
                        "use of undeclared label '{label} ('{what}' cannot leave a helper function)"
                    )
                } else {
                    format!("use of undeclared label '{label}")
                },
            ));
        };
        let frame = &self.cleanup_scopes[target];
        if is_continue && !frame.is_loop_body {
            return Err(Error::at(
                span,
                format!("'continue '{label};' names a block: 'continue' needs a loop label"),
            ));
        }
        if frame.owner_defer_id != self.current_defer_id {
            return Err(Error::at(
                span,
                format!("'{what}' cannot exit out of a 'defer' block"),
            ));
        }
        if self.cleanup_scopes[target + 1..]
            .iter()
            .any(|f| f.is_handler)
        {
            return Err(Error::at(
                span,
                format!("'{what} '{label};' cannot leave an 'animate' event handler"),
            ));
        }
        let air = frame
            .jump
            .as_ref()
            .and_then(|j| j.air.clone())
            .expect("a named label has an .air label (prescan)");
        // Innermost first, as the scopes would close: each crossed object `for` restores the
        // entry stack object right after its body's cleanups, before the enclosing scopes'.
        let saved = self.cleanup_scopes.split_off(target);
        let saved_locks = self.held_locks.clone();
        let mut res = Ok(());
        for (i, f) in saved.iter().enumerate().rev() {
            if let Err(e) = self.run_frame_cleanups(f) {
                res = Err(e);
                break;
            }
            if i > 0 && f.exit_restores_stack {
                self.emit_restore_stack_obj(f.loop_saved_cursor.as_deref());
            }
        }
        self.held_locks = saved_locks;
        self.cleanup_scopes.extend(saved);
        res?;
        if is_continue {
            if let Some(step) = self.cleanup_scopes[target].continue_step.clone() {
                self.emit_continue_step(&step, Some(&air));
            }
            self.cleanup_scopes[target].continue_stack_obj_may_be_self |=
                self.stack_obj_may_be_self;
            self.cleanup_scopes[target].continue_cursor_moved_here |= self.cursor_moved_here;
        } else {
            if self.cleanup_scopes[target].restore_stack_on_break {
                let saved = self.cleanup_scopes[target].loop_saved_cursor.clone();
                self.emit_loop_stack_restore(saved.as_deref());
            }
            self.cleanup_scopes[target].break_stack_obj_may_be_self |= self.stack_obj_may_be_self;
            self.cleanup_scopes[target].break_cursor_moved_here |= self.cursor_moved_here;
        }
        self.line(format!("{what} '{air};"));
        Ok(())
    }

    /// A `continue`'s step: a `repeat` counter's increment, or a range's edge test and step.
    /// The edge test's `break` leaves the range loop: `brk_label` names it when the `continue`
    /// sits in an inner loop.
    pub(super) fn emit_continue_step(&mut self, step: &ContinueStep, brk_label: Option<&str>) {
        match step {
            ContinueStep::Counter(counter) => self.line(format!("{counter} += 1;")),
            ContinueStep::Bottom { var, op, bound } => {
                let operand = match var.strip_prefix("temp[").and_then(|r| r.strip_suffix(']')) {
                    Some(n) => format!("scope(8, {n})"),
                    None => var.clone(),
                };
                self.line(format!("if !{operand} {op} {bound} {{"));
                self.em.indent();
                match brk_label {
                    Some(l) => self.line(format!("break '{l};")),
                    None => self.line("break;".to_owned()),
                }
                self.em.dedent();
                self.line("}".to_owned());
            }
            ContinueStep::Range { var, last, step } => {
                self.line(format!("if {var} == {last} {{"));
                self.em.indent();
                match brk_label {
                    Some(l) => self.line(format!("break '{l};")),
                    None => self.line("break;".to_owned()),
                }
                self.em.dedent();
                self.line("}".to_owned());
                // A `#[temp(N)]` counter steps as `scope(8, N)`: the same operand, in a spelling
                // only raw code could also write (see `check_temp_counter_untouched`).
                match var.strip_prefix("temp[").and_then(|r| r.strip_suffix(']')) {
                    Some(n) => self.line(format!("scope(8, {n}) {step} 1;")),
                    None => self.line(format!("{var} {step} 1;")),
                }
            }
        }
    }

    /// `restore_stack`: an object `for` loop's restore target ([`Self::emit_loop_stack_restore`])
    /// when a cancellation out of it must put the cursor back.
    pub(super) fn emit_cancel_propagation(
        &mut self,
        restore_stack: Option<Option<&str>>,
    ) -> Result<()> {
        if self.in_defer() {
            return Ok(());
        }
        let Some((_, flag)) = self.enclosing_cancel_flag() else {
            return Ok(());
        };
        let target_while = self
            .nearest_air_while_idx()
            .expect("enclosing cancel_flag implies an enclosing air while loop");
        self.line(format!("if {flag} != 0 {{"));
        self.em.indent();
        self.emit_cleanups_down_to(target_while)?;
        if let Some(saved) = restore_stack {
            self.emit_loop_stack_restore(saved);
        }
        self.line("break;".to_owned());
        self.em.dedent();
        self.line("}".to_owned());
        Ok(())
    }

    pub(super) fn run_frame_cleanups(&mut self, frame: &ScopeFrame) -> Result<()> {
        // LIFO order within each lexical scope!
        for action in frame.cleanups.iter().rev() {
            match action {
                CleanupAction::Unlock(lval) => {
                    self.emit_lvalue_assign(lval, V2AssignOp::Set, "0")?;
                    if let Some(pos) = self.held_locks.iter().rposition(|x| x == lval) {
                        self.held_locks.remove(pos);
                    }
                }
                CleanupAction::Defer {
                    owner_module,
                    in_object_scope,
                    self_receiver,
                    readonly_self_context,
                    current_fn_label,
                    body,
                    saved_bindings,
                } => {
                    self.defer_generation += 1;
                    let prev_defer_id = self.current_defer_id.replace(self.defer_generation);
                    let prev_in_obj = self.in_object_scope;
                    let prev_recv = self.self_receiver;
                    let prev_ro = self.readonly_self_context;
                    let prev_label =
                        std::mem::replace(&mut self.current_fn_label, current_fn_label.clone());
                    let prev_vars = std::mem::replace(&mut self.var_scopes, saved_bindings.clone());
                    self.in_object_scope = *in_object_scope;
                    self.self_receiver = *self_receiver;
                    self.readonly_self_context = *readonly_self_context;
                    let res = self.with_owner_module(owner_module, |c| {
                        let prev_next = c.next_ignores_last_result;
                        c.next_ignores_last_result = false;
                        c.push_scope(ScopeFrame::block());
                        let r = c.lower_stmts(body);
                        let p = c.pop_scope_and_run_cleanups();
                        c.next_ignores_last_result = prev_next;
                        r.and(p)
                    });
                    self.current_defer_id = prev_defer_id;
                    self.in_object_scope = prev_in_obj;
                    self.self_receiver = prev_recv;
                    self.readonly_self_context = prev_ro;
                    self.current_fn_label = prev_label;
                    self.var_scopes = prev_vars;
                    res?;
                }
            }
        }
        Ok(())
    }
}

/// Whether a `break` / `continue` in `stmts` (at any depth) names `label`.
pub(super) fn stmts_jump_to_label(stmts: &[V2Stmt], label: &str) -> bool {
    stmts.iter().any(|s| match s {
        V2Stmt::Break { label: Some(l), .. } | V2Stmt::Continue { label: Some(l), .. } => {
            l == label
        }
        _ => super::specialize::stmt_bodies(s)
            .into_iter()
            .any(|b| stmts_jump_to_label(b, label)),
    })
}

/// The `'air: ` prefix of a labelled loop's `while` line, empty when nothing names the label.
pub(super) fn air_label_prefix(jump: Option<&JumpLabel>) -> String {
    match jump.and_then(|j| j.air.as_deref()) {
        Some(air) => format!("'{air}: "),
        None => String::new(),
    }
}
