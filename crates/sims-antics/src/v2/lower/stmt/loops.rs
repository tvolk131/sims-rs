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

    /// Lowers `for binding in start..end` (or `..=`, `.rev()`, `#[temp(N)]`), one of three ways:
    /// - A literal range that runs at least once, whose one-node form fits `i16`, counts
    ///   bottom-tested: `i := first; while true { ...; if !i inc_lt|dec_gt bound { break; } }`
    ///   (`continue` runs the step, [`ContinueStep::Bottom`]). Not under `cancel_on_abort`, in
    ///   a tree whose layout is kept, nor with a `raw { }` block that continues the loop or
    ///   branches to a node by number.
    /// - Otherwise, where the step's bound fits (`..` up; `..=` up below `i16::MAX`; `.rev()`
    ///   with literal ends off the edges), the one-node head-tested form `i := first ∓ 1; while
    ///   i inc_lt|dec_gt bound { ... }`.
    /// - Every other range (a run-time inclusive or reversed bound, or a literal one at the i16
    ///   edge) uses the edge-safe form `if a < b { i := first; while true { ...; if i == last {
    ///   break; } i ±= 1; } }`, which never steps past the last value.
    ///
    /// Non-literal bounds are read once, start first; the loop variable is read-only.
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
        let mut guarded = false;
        // A literal range that runs at least once: bottom-tested, `i = first; loop { body;
        // if !inc_lt|dec_gt(&mut i, bound) { break; } }` (the step's bound must fit i16).
        //
        // Only where the head-tested one-node form would serve (so the counter and the
        // exit node's result after the loop are the same), and not where the loop's node order
        // shows: a `raw { continue; }` (which jumps to the loop's test, skipping a step at the
        // bottom), a raw branch to a node by number, or a kept layout.
        let bottom = match (&lo, &hi, cancel_on_abort) {
            _ if !one_node
                || self.keep_layout
                || self.pinned_layout
                || stmts_raw_pin_loop_layout(body, false) =>
            {
                None
            }
            (Bound::Lit(l), Bound::Lit(h), false) => {
                let (l, h) = (i32::from(*l), i32::from(*h));
                let nonempty = if inclusive { l <= h } else { l < h };
                let fits = |v: i32| i16::try_from(v).ok();
                match (nonempty, rev) {
                    (false, _) => None,
                    (true, false) => {
                        fits(if inclusive { h + 1 } else { h }).map(|b| (l, "inc_lt", b))
                    }
                    (true, true) => {
                        fits(l - 1).map(|b| (if inclusive { h } else { h - 1 }, "dec_gt", b))
                    }
                }
            }
            _ => None,
        };
        if let Some((first, op, bound)) = bottom {
            set_iter(self, &first.to_string());
            self.line(format!("{lp}while true {{"));
            edge_step = Some(ContinueStep::Bottom {
                var: iter_var.clone(),
                op,
                bound,
            });
        } else if one_node {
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
            guarded = true;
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
                    temp_counter: true,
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
        if guarded {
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
                    // A `#[temp]` counter stays its temp (a temp-indexed scope names it).
                    let counter = if temp.is_some() {
                        Binding::Operand {
                            air: iter_var.clone(),
                            ty: ValueType::I16,
                            temp_counter: true,
                        }
                    } else {
                        Binding::Local {
                            air_name: this.fresh("rng_recheck"),
                            ty: ValueType::I16,
                        }
                    };
                    this.bind_var(binding.to_owned(), counter);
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
