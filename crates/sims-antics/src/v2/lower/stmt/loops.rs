//! Padded assignments, local aliasing, and counted and range `for` loops.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// `#[pad4(0xNN)] a = b;`: the assignment as one Expression node whose operand byte 4
    /// holds `0xNN` (`.air` `expr(a := b) pad 0xNN;`). No primitive reads that byte, so it
    /// changes nothing the assignment does; a tree lifted from a shipped object keeps it to
    /// encode byte for byte. The assignment must lower to that one node: a value that needs
    /// nodes of its own (a call, a sum into another cell) or a target that does (a foreign
    /// object's cell) is refused, as is a local variable or `stack_obj`, whose writes the
    /// lowering tracks by the plain spelling.
    pub(super) fn lower_padded_assign(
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
    pub(super) fn lower_counted_for(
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
    pub(in crate::v2::lower) fn lower_range_for(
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
}

impl TreeLowerer<'_> {
    /// `for i in K..N do { body }` ([`V2Stmt::CountedFor`]): checks the counter and the body,
    /// then lowers the loop's `lowered` statements, `i = first; loop { body; if !step { break;
    /// } }`. They are the shape the corpus is written in, so the loop builds exactly its bytes.
    ///
    /// - The counter is an `i16` local or parameter, or `temp[N]`.
    /// - The body never writes it: no assignment, `&mut` or nested loop over it in the source,
    ///   and, in the code it emits, no write by an inlined helper or a builtin and no `raw`
    ///   ([`Self::check_counted_do_emitted`]). A tree the body calls may still write a temp, as
    ///   with `#[temp(N)] for`.
    /// - No `defer` at the top of the body: it would run after the step.
    /// - `continue` to this loop is refused: the step is at the bottom, and a `continue` there
    ///   would skip it.
    pub(super) fn lower_counted_do(&mut self, span: Span, lowered: &[V2Stmt]) -> Result<()> {
        let parts = crate::v2::ast::counted_for_parts(lowered)
            .ok_or_else(|| Error::at(span, "internal error: malformed counted 'do' loop"))?;
        // The step is the builtin: a fn of this file by its name would take the call.
        if self.user_callable_named(&V2Expr::Ident(span, parts.step.to_owned()), span)? {
            return Err(Error::at(
                span,
                format!(
                    "a counted 'do' loop steps with the builtin '{}', which a fn of this file \
                     shadows: rename that fn",
                    parts.step
                ),
            ));
        }
        // The frame word the counter lives in, when the source can name it another way.
        let word = match parts.counter {
            V2Expr::Ident(cspan, name) => {
                let word = match self.lookup_var(name) {
                    Some(Binding::Local { ty, air_name }) if *ty == ValueType::I16 => {
                        Some(frame_word(air_name).unwrap_or(("local", None)))
                    }
                    Some(Binding::BhavParam { ty, index, .. }) if *ty == ValueType::I16 => {
                        i64::try_from(*index).ok().map(|i| ("param", Some(i)))
                    }
                    _ => None,
                };
                let Some(word) = word else {
                    return Err(Error::at(
                        *cspan,
                        format!(
                            "a 'do' loop counts in an i16 local or parameter declared before it, \
                             or in 'temp[N]': '{name}' is not one"
                        ),
                    ));
                };
                if let Some(at) = stmts_declare_name(parts.body, name) {
                    return Err(Error::at(
                        at,
                        format!(
                            "the body of this 'do' loop declares another '{name}': give it \
                             another name, so the counter stays the loop's"
                        ),
                    ));
                }
                if self.stmts_write_ident(parts.body, name)? {
                    return Err(Error::at(
                        *cspan,
                        format!("the body of this 'do' loop writes its counter '{name}'"),
                    ));
                }
                word
            }
            counter => {
                let n = temp_index(counter).ok_or_else(|| {
                    Error::at(
                        counter.span(),
                        "internal error: malformed 'do' loop counter",
                    )
                })?;
                if self.lookup_var("temp").is_some() {
                    return Err(Error::at(
                        counter.span(),
                        "a local named 'temp' hides the temps: rename it to count in 'temp[N]'",
                    ));
                }
                ("temp", Some(n))
            }
        };
        // Writes to the counter's word under another spelling: `temp[e]`, `local[e]` and
        // `param[e]` with an index that is not a different literal, another name pinned to the
        // same word, a `#[slot]` / `#[param]` / `#[temp]` that reuses it, or `raw { .. }`
        // (which could). Names are placed apart from each other, so an unpinned counter shares
        // its word with no other name.
        let aliases = |e: &V2Expr| match e {
            V2Expr::Ident(_, n) => match self.lookup_var(n) {
                Some(Binding::Local { air_name, .. }) => {
                    frame_word(air_name).is_some_and(|w| exact_word(w, word))
                }
                Some(Binding::BhavParam { index, .. }) => {
                    exact_word(("param", i64::try_from(*index).ok()), word)
                }
                _ => false,
            },
            _ => indexed_word(e).is_some_and(|w| same_word(w, word)),
        };
        if let Some(at) = stmts_write_word(parts.body, word, &aliases) {
            let counter = match word {
                (kind, Some(n)) => format!("{kind}[{n}]"),
                (kind, None) => format!("its {kind} word"),
            };
            return Err(Error::at(
                at,
                format!(
                    "the body of this 'do' loop may write its counter's frame word ({counter}) \
                     under another name, or holds 'raw {{ .. }}', which could"
                ),
            ));
        }
        if let Some(at) = stmts_continue_to(parts.body, parts.label, true) {
            return Err(Error::at(
                at,
                "'continue' in a counted 'do' loop would skip its step, which is at the bottom: \
                 use an 'if' around the rest of the body, or 'for i in a..b { .. }'",
            ));
        }
        // A `defer` of the body's own scope runs after the step, on the next value.
        if let Some(V2Stmt::Defer { span: at, .. }) = parts
            .body
            .iter()
            .find(|s| matches!(s, V2Stmt::Defer { .. }))
        {
            return Err(Error::at(
                *at,
                "a 'defer' at the top of a counted 'do' loop's body would run after the step, \
                 on the next value: move it after the loop, or into an 'if' in the body",
            ));
        }
        // The cell the emitted code names the counter by.
        let cell = match (parts.counter, word) {
            (V2Expr::Ident(_, name), ("local", _)) => match self.lookup_var(name) {
                Some(Binding::Local { air_name, .. }) => slot_spelling(air_name),
                _ => return Err(Error::at(span, "internal error: 'do' loop counter moved")),
            },
            (_, (kind, Some(n))) => format!("{kind}[{n}]"),
            _ => return Err(Error::at(span, "internal error: 'do' loop counter word")),
        };
        let (mark, raw_before) = (self.em.mark(), self.raw_blocks);
        self.lower_stmts(lowered)?;
        self.check_counted_do_emitted(span, &cell, mark, raw_before)
    }

    /// What the source checks of [`Self::lower_counted_do`] cannot see: an inlined helper, or a
    /// builtin that stages its operands in temps, writing the counter. As with
    /// `check_temp_counter_untouched` (`#[temp(N)] for`), the code emitted for the body (from
    /// the `while` to the step, without the step) may only read `cell`, and no `raw { .. }`
    /// may be lowered on the way.
    fn check_counted_do_emitted(
        &self,
        span: Span,
        cell: &str,
        mark: usize,
        raw_before: usize,
    ) -> Result<()> {
        if self.raw_blocks > raw_before {
            return Err(Error::at(
                span,
                format!(
                    "the body of this 'do' loop (or a helper it calls) contains 'raw {{ .. }}', \
                     which could write its counter '{cell}'"
                ),
            ));
        }
        let air = slot_spelling(self.em.since(mark));
        let lines: Vec<&str> = air.lines().collect();
        // The loop's head, `while true {`, after its label if it has one.
        let start = lines
            .iter()
            .position(|l| l.trim_end().ends_with("while true {"));
        let step = lines.iter().rposition(|l| {
            let l = l.trim_start();
            l.starts_with(&format!("if !{cell} inc_lt "))
                || l.starts_with(&format!("if !{cell} dec_gt "))
        });
        let (Some(start), Some(step)) = (start, step) else {
            return Err(Error::at(
                span,
                "internal error: a 'do' loop without its step",
            ));
        };
        let body = lines.get(start + 1..step).unwrap_or_default().join("\n");
        if air_writes_cell(&body, cell) {
            return Err(Error::at(
                span,
                format!(
                    "the body of this 'do' loop (or a helper or builtin it calls) writes its \
                     counter '{cell}'"
                ),
            ));
        }
        if !counter_only_read(&body, cell) {
            return Err(Error::at(
                span,
                format!(
                    "the body of this 'do' loop passes its counter '{cell}' to a primitive or \
                     call that may write it; copy it into a 'let' first"
                ),
            ));
        }
        Ok(())
    }
}

/// `air` with every slot-pinned local `__slotN_name` spelled as the frame word `local[N]` it
/// is placed in, so two names pinned to one slot, and `local[N]`, read as the same cell.
fn slot_spelling(air: &str) -> String {
    let mut out = String::with_capacity(air.len());
    let mut rest = air;
    while let Some(at) = rest.find("__slot") {
        let boundary = rest[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        let tail = &rest[at + "__slot".len()..];
        let digits = tail.chars().take_while(char::is_ascii_digit).count();
        let name = tail[digits..].strip_prefix('_').map(|n| {
            n.chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .count()
        });
        match name {
            Some(len) if boundary && digits > 0 => {
                out.push_str(&rest[..at]);
                out.push_str(&format!("local[{}]", &tail[..digits]));
                rest = &tail[digits + 1 + len..];
            }
            _ => {
                out.push_str(&rest[..at + "__slot".len()]);
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A frame word: `temp`, `local` or `param`, and its index when known.
type FrameWord = (&'static str, Option<i64>);

/// The frame word an `.air` local name is pinned to: `local[N]`, `__slotN_name`,
/// `temp[N]` or `param[N]`.
fn frame_word(air: &str) -> Option<FrameWord> {
    if let Some(rest) = air.strip_prefix("__slot") {
        let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
        return n.parse().ok().map(|n| ("local", Some(n)));
    }
    for kind in ["temp", "local", "param"] {
        if let Some(n) = air
            .strip_prefix(kind)
            .and_then(|r| r.strip_prefix('['))
            .and_then(|r| r.strip_suffix(']'))
        {
            return n.parse().ok().map(|n| (kind, Some(n)));
        }
    }
    None
}

/// `temp[e]`, `local[e]` or `param[e]` as a frame word (the index only when a literal).
fn indexed_word(e: &V2Expr) -> Option<FrameWord> {
    let V2Expr::Index { base, index, .. } = e else {
        return None;
    };
    let V2Expr::Ident(_, b) = base.as_ref() else {
        return None;
    };
    let kind = ["temp", "local", "param"].into_iter().find(|k| k == b)?;
    Some((kind, crate::v2::ast::int_literal_value(index)))
}

/// Whether two frame words may be the same word (an unknown index may be any).
fn same_word(a: FrameWord, b: FrameWord) -> bool {
    a.0 == b.0 && (a.1.is_none() || b.1.is_none() || a.1 == b.1)
}

/// Whether two frame words are known to be the same word.
fn exact_word(a: FrameWord, b: FrameWord) -> bool {
    a.0 == b.0 && a.1.is_some() && a.1 == b.1
}

/// `N` when `e` is `temp[N]`.
fn temp_index(e: &V2Expr) -> Option<i64> {
    match e {
        V2Expr::Index { base, index, .. } => match (base.as_ref(), index.as_ref()) {
            (V2Expr::Ident(_, t), V2Expr::Int(_, n)) if t == "temp" => Some(*n),
            _ => None,
        },
        _ => None,
    }
}

/// Where `stmts` declare a binding named `name` (which would hide the counter after it).
fn stmts_declare_name(stmts: &[V2Stmt], name: &str) -> Option<Span> {
    use crate::v2::specialize::{stmt_bodies, stmt_exprs, visit_expr};
    for s in stmts {
        match s {
            V2Stmt::Let { span, name: n, .. }
            | V2Stmt::LetSome { span, name: n, .. }
            | V2Stmt::IfLetSome { span, name: n, .. }
            | V2Stmt::LetUninit { span, name: n, .. }
            | V2Stmt::ForEach {
                span, binding: n, ..
            } if n == name => return Some(*span),
            _ => {}
        }
        let mut found = None;
        for e in stmt_exprs(s) {
            visit_expr(e, &mut |e| {
                if found.is_none()
                    && let V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } = e
                {
                    found = stmts_declare_name(body, name);
                }
            });
        }
        if found.is_some() {
            return found;
        }
        for b in stmt_bodies(s) {
            if let Some(at) = stmts_declare_name(b, name) {
                return Some(at);
            }
        }
    }
    None
}

/// Where `stmts` may write the frame word `word` under another spelling: an assignment to or
/// `&mut` of a place `aliases` accepts, a `#[slot(N)]` / `#[param(N)]` / `#[temp(N)]` that
/// reuses the word, or a `raw { .. }` block (which could).
fn stmts_write_word(
    stmts: &[V2Stmt],
    word: FrameWord,
    aliases: &dyn Fn(&V2Expr) -> bool,
) -> Option<Span> {
    use crate::v2::specialize::{stmt_bodies, stmt_exprs, visit_expr};
    let reuses = |kind: &'static str, n: Option<u8>| {
        n.is_some_and(|n| exact_word((kind, Some(i64::from(n))), word))
    };
    for s in stmts {
        match s {
            V2Stmt::Assign { span, target, .. } if aliases(target) => return Some(*span),
            V2Stmt::RawAir { span, .. } => return Some(*span),
            V2Stmt::ForEach {
                span,
                iter: ForEachIter::Range { temp, .. },
                ..
            } if reuses("temp", *temp) => return Some(*span),
            V2Stmt::Let { span, slot, .. } if reuses("local", *slot) => return Some(*span),
            V2Stmt::LetUninit {
                span, slot, param, ..
            } if reuses("local", *slot) || reuses("param", *param) => return Some(*span),
            _ => {}
        }
        let mut found = None;
        for e in stmt_exprs(s) {
            visit_expr(e, &mut |e| {
                if found.is_none()
                    && let V2Expr::MutRef { span, inner } = e
                    && aliases(inner)
                {
                    found = Some(*span);
                }
                if found.is_none()
                    && let V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } = e
                {
                    found = stmts_write_word(body, word, aliases);
                }
            });
        }
        if found.is_some() {
            return found;
        }
        for b in stmt_bodies(s) {
            if let Some(at) = stmts_write_word(b, word, aliases) {
                return Some(at);
            }
        }
    }
    None
}

/// Where `stmts` hold a `continue` to the loop they are the body of: an unlabelled one outside
/// any nested loop (`top`), or `continue 'label` naming that loop's `label`.
fn stmts_continue_to(stmts: &[V2Stmt], label: Option<&str>, top: bool) -> Option<Span> {
    use crate::v2::specialize::{stmt_bodies, stmt_exprs, visit_expr};
    for s in stmts {
        match s {
            V2Stmt::Continue { span, label: l } => {
                if (l.is_none() && top) || (l.is_some() && l.as_deref() == label) {
                    return Some(*span);
                }
            }
            V2Stmt::While { body, .. } | V2Stmt::ForEach { body, .. } => {
                if let Some(at) = stmts_continue_to(body, label, false) {
                    return Some(at);
                }
                continue;
            }
            V2Stmt::CountedFor { lowered, .. } => {
                if let Some(at) = stmts_continue_to(lowered, label, false) {
                    return Some(at);
                }
                continue;
            }
            _ => {}
        }
        let mut found = None;
        for e in stmt_exprs(s) {
            visit_expr(e, &mut |e| {
                if found.is_none()
                    && let V2Expr::Block { body, .. } = e
                {
                    found = stmts_continue_to(body, label, top);
                }
            });
        }
        if found.is_some() {
            return found;
        }
        for b in stmt_bodies(s) {
            if let Some(at) = stmts_continue_to(b, label, top) {
                return Some(at);
            }
        }
    }
    None
}
