//! Booleans into locals, blocks, branches, `if` expressions and short-circuit `if`s.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Evaluates an arbitrary boolean expression (including short-circuit `&&`, `||`, `!`,
    /// helper calls, and `run_functional`) into `dst_local` (`0` or `1`).
    pub(in crate::v2::lower) fn emit_bool_into_local(
        &mut self,
        expr: &V2Expr,
        dst_local: &str,
    ) -> Result<()> {
        if let Some(b) = self.try_eval_const_bool(expr) {
            self.emit_store(dst_local, ":=", if b { "1" } else { "0" });
            return Ok(());
        }
        match expr {
            V2Expr::Binary {
                lhs,
                op: V2BinOp::And,
                rhs,
                ..
            } => {
                // Short-circuit `lhs && rhs`: evaluate rhs ONLY when lhs is true!
                self.emit_bool_into_local(lhs, dst_local)?;
                self.line(format!("if {dst_local} != 0 {{"));
                self.em.indent();
                self.emit_bool_into_local(rhs, dst_local)?;
                self.em.dedent();
                self.line("}".to_owned());
                Ok(())
            }
            V2Expr::Binary {
                lhs,
                op: V2BinOp::Or,
                rhs,
                ..
            } => {
                // Short-circuit `lhs || rhs`: evaluate rhs ONLY when lhs is false!
                self.emit_bool_into_local(lhs, dst_local)?;
                self.line(format!("if {dst_local} == 0 {{"));
                self.em.indent();
                self.emit_bool_into_local(rhs, dst_local)?;
                self.em.dedent();
                self.line("}".to_owned());
                Ok(())
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => {
                if let Some(neg) = self.try_lower_negated_simple_air_cond(inner)? {
                    self.line(format!("if {neg} {{"));
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "1");
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "0");
                    self.em.dedent();
                    self.line("}".to_owned());
                } else {
                    self.emit_bool_into_local(inner, dst_local)?;
                    self.line(format!("if {dst_local} == 0 {{"));
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "1");
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "0");
                    self.em.dedent();
                    self.line("}".to_owned());
                }
                Ok(())
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if matches!(
                method.as_str(),
                "run_functional" | "run_functional_with_icon"
            ) =>
            {
                if !type_args.is_empty() {
                    return Err(Error::at(
                        *span,
                        format!(
                            "type arguments on {method} are only valid inside 'let Some(x) = obj.{method}::<T>(...)'"
                        ),
                    ));
                }
                let change_icon = method == "run_functional_with_icon";
                self.emit_run_functional(receiver, args, *span, Some(dst_local), change_icon)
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
                if let Some(simple) = self.try_lower_simple_air_cond(expr)? {
                    self.line(format!("if {simple} {{"));
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "1");
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "0");
                    self.em.dedent();
                    self.line("}".to_owned());
                    return Ok(());
                }
                if let Some((fn_mod, fn_decl, is_local)) =
                    self.env
                        .lookup_fn(&self.owner_module, method, self.in_object_scope)
                {
                    let (rv, vty) = self
                        .inline_helper_call(&fn_mod, &fn_decl, is_local, args, *span, true)?
                        .ok_or_else(|| {
                            Error::at(
                                *span,
                                format!("void helper function '{method}' cannot be used as bool"),
                            )
                        })?;
                    if vty != ValueType::Bool {
                        let actual = self.env.display_value_type(&vty);
                        return Err(Error::at(
                            *span,
                            format!(
                                "helper function '{method}' returns '{actual}' and cannot be used directly as a bool condition (use an explicit comparison)"
                            ),
                        ));
                    }
                    self.emit_store(dst_local, ":=", &rv);
                    return Ok(());
                }
                Err(Error::at(*span, format!("unknown method '.{method}(...)'")))
            }
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } => {
                if !type_args.is_empty() {
                    if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "find_best_object") {
                        return Err(Error::at(
                            *span,
                            "find_best_object::<T>() binds the object it checks against T: use 'let Some(x) = find_best_object::<T>(..) else { .. };' (the untyped search is a condition)",
                        ));
                    }
                    return Err(Error::at(
                        *span,
                        "type arguments are only supported on 'CreateObject::typed::<T>', 'find_best_object::<T>', and 'objects_of::<T>'",
                    ));
                }
                if let Some(simple) = self.try_lower_simple_air_cond(expr)? {
                    self.line(format!("if {simple} {{"));
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "1");
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "0");
                    self.em.dedent();
                    self.line("}".to_owned());
                    return Ok(());
                }
                if let V2Expr::Ident(_, fname) = callee.as_ref()
                    && let Some((fn_mod, fn_decl, is_local)) =
                        self.env
                            .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                {
                    let (rv, vty) = self
                        .inline_helper_call(&fn_mod, &fn_decl, is_local, args, *span, false)?
                        .ok_or_else(|| {
                            Error::at(
                                *span,
                                format!("void helper function '{fname}' cannot be used as bool"),
                            )
                        })?;
                    if vty != ValueType::Bool {
                        let actual = self.env.display_value_type(&vty);
                        return Err(Error::at(
                            *span,
                            format!(
                                "helper function '{fname}' returns '{actual}' and cannot be used directly as a bool condition (use an explicit comparison)"
                            ),
                        ));
                    }
                    self.emit_store(dst_local, ":=", &rv);
                    return Ok(());
                }
                Err(Error::at(*span, "unsupported boolean call expression"))
            }
            _ => {
                let simple = self
                    .try_lower_simple_air_cond(expr)?
                    .ok_or_else(|| Error::at(expr.span(), "expected boolean expression"))?;
                self.line(format!("if {simple} {{"));
                self.em.indent();
                self.emit_store(dst_local, ":=", "1");
                self.em.dedent();
                self.line("} else {".to_owned());
                self.em.indent();
                self.emit_store(dst_local, ":=", "0");
                self.em.dedent();
                self.line("}".to_owned());
                Ok(())
            }
        }
    }

    /// Emits direct, zero-temporary short-circuit `return true` / `return false` for
    /// `guard(sim) => <expr>` and cleanup-free `return <expr>;`.
    /// Lowers a block in its own scope.
    pub(in crate::v2::lower) fn lower_block(&mut self, stmts: &[V2Stmt]) -> Result<()> {
        self.push_scope(ScopeFrame::block());
        let r = self.lower_stmts(stmts);
        let p = self.pop_scope_and_run_cleanups();
        r.and(p)
    }

    /// One branch of an `if` statement (a block) or `if` expression (a value into `result`).
    pub(in crate::v2::lower) fn lower_branch(
        &mut self,
        body: ArmBody<'_>,
        result: Option<&mut MatchResult>,
    ) -> Result<()> {
        match body {
            ArmBody::Stmts(stmts) => self.lower_block(stmts),
            ArmBody::Value(_) => self.lower_match_arm(body, result),
        }
    }

    /// One branch of an `if` / `match` expression: a value, or (in a `let` initializer's chain,
    /// `may_diverge`) a `{ ..; return ..; }` block that leaves on every path, lowered as a
    /// statement arm. It writes no value, so the binding is never read unset.
    pub(in crate::v2::lower) fn value_arm<'e>(
        &self,
        e: &'e V2Expr,
        may_diverge: bool,
    ) -> Result<ArmBody<'e>> {
        let V2Expr::Block { span, body } = e else {
            return Ok(ArmBody::Value(e));
        };
        if !may_diverge {
            return Err(Error::at(
                *span,
                "a diverging '{ ..; return ..; }' branch can only be a branch of 'let x = if ..' or 'let x = match ..'",
            ));
        }
        // Raw code that may jump out (a `break`, a branch to a label or node) could reach the
        // join without a value, so the leaving analysis cannot vouch for it.
        let raw_jumps = super::specialize::stmts_any(body, &|s| {
            matches!(s, V2Stmt::RawAir { code, .. }
                if super::raw_facts::raw_facts(code, None).may_jump_out())
        });
        if raw_jumps {
            return Err(Error::at(
                *span,
                "this branch yields no value, and its 'raw { .. }' code may jump out of it ('break', or a branch to a label or node), so it cannot be checked to leave; write the branch without raw jumps",
            ));
        }
        if !stmts_unconditionally_diverge(body, self.env, &self.owner_module, self.in_object_scope)
        {
            return Err(Error::at(
                *span,
                "this branch yields no value, so it must leave on every path (end it with 'return', 'break' or 'continue')",
            ));
        }
        Ok(ArmBody::Stmts(body))
    }

    /// `if c { a } else { b }` as a value, written to `dest` (or a fresh local). The condition
    /// takes the `if` statement's paths: constant fold (the untaken branch is still checked),
    /// short-circuit `||` / `&&`, a simple test, or a `__cond` local.
    pub(in crate::v2::lower) fn lower_if_expr(
        &mut self,
        span: Span,
        cond: &V2Expr,
        then_value: &V2Expr,
        else_value: &V2Expr,
        dest: Option<&str>,
        may_diverge: bool,
    ) -> Result<(String, ValueType)> {
        let (dest, ty) = self.lower_if_expr_opt(cond, then_value, else_value, dest, may_diverge)?;
        let ty = ty
            .ok_or_else(|| Error::at(span, "'if' expression has no value (every branch leaves)"))?;
        Ok((dest, ty))
    }

    /// [`Self::lower_if_expr`], with no type when every branch leaves (a nested chain of a
    /// `let` initializer, whose enclosing chain has the value: `else if c { return 1; } else
    /// { return 2; }`).
    pub(in crate::v2::lower) fn lower_if_expr_opt(
        &mut self,
        cond: &V2Expr,
        then_value: &V2Expr,
        else_value: &V2Expr,
        dest: Option<&str>,
        may_diverge: bool,
    ) -> Result<(String, Option<ValueType>)> {
        let (then_b, else_b) = (
            self.value_arm(then_value, may_diverge)?,
            self.value_arm(else_value, may_diverge)?,
        );
        let dest = match dest {
            Some(d) => d.to_owned(),
            None => {
                let d = self.fresh("ifv");
                self.line(format!("let {d};"));
                d
            }
        };
        let mut result = MatchResult {
            dest: dest.clone(),
            ty: None,
            if_expr: true,
            may_diverge,
        };
        if let Some(const_b) = self
            .try_eval_const_bool(cond)
            .or_else(|| self.try_fold_literal_cond(cond))
        {
            self.check_folded_cond(cond)?;
            if const_b {
                self.lower_match_arm(then_b, Some(&mut result))?;
                self.check_match_arm(else_b, Some(&mut result))?;
            } else {
                self.check_match_arm(then_b, Some(&mut result))?;
                self.lower_match_arm(else_b, Some(&mut result))?;
            }
        } else if !self.try_lower_short_circuit_if(cond, then_b, else_b, Some(&mut result))? {
            let cond_text = if let Some(simple) = self.try_lower_simple_air_cond(cond)? {
                simple
            } else {
                let c = self.fresh("cond");
                self.line(format!("let {c} = 0;"));
                self.emit_bool_into_local(cond, &c)?;
                format!("{c} != 0")
            };
            self.line(format!("if {cond_text} {{"));
            self.em.indent();
            let r1 = self.lower_match_arm(then_b, Some(&mut result));
            self.em.dedent();
            r1?;
            self.line("} else {".to_owned());
            self.em.indent();
            let r2 = self.lower_match_arm(else_b, Some(&mut result));
            self.em.dedent();
            r2?;
            self.line("}".to_owned());
        }
        Ok((dest, result.ty))
    }

    /// Whether `if` bodies may sit inside a condition-free single-pass loop: nothing in them,
    /// or in what lowering adds, may `break` / `continue` an enclosing loop.
    pub(in crate::v2::lower) fn single_pass_loop_ok(&self, bodies: &[ArmBody<'_>]) -> bool {
        self.active_inline_fn.is_none()
            && !self.in_defer()
            && self.enclosing_cancel_flag().is_none()
            && !bodies.iter().any(|&b| arm_exits_loop(b))
    }

    /// `if` on a flat `a || b || ..` or `a && b && ..` of simple conditions, without a `__cond`
    /// local. Each test keeps its place in evaluation order:
    /// - `a || b`: `while true { if !a { if !b { E; break; } } T; break; }`
    /// - `a && b` with `else`: `while true { if a { if b { T; break; } } E; break; }`
    /// - `a && b` without `else`: `if a { if b { T } }`
    ///
    /// Returns `false`, with nothing emitted, when the shape does not apply.
    pub(in crate::v2::lower) fn try_lower_short_circuit_if(
        &mut self,
        cond: &V2Expr,
        then_body: ArmBody<'_>,
        else_body: ArmBody<'_>,
        mut result: Option<&mut MatchResult>,
    ) -> Result<bool> {
        let V2Expr::Binary { op, .. } = cond else {
            return Ok(false);
        };
        let op = *op;
        if !matches!(op, V2BinOp::And | V2BinOp::Or) {
            return Ok(false);
        }
        let mut leaves = Vec::new();
        flatten_logic_chain(cond, op, &mut leaves);
        let has_else = !matches!(else_body, ArmBody::Stmts(s) if s.is_empty());
        let looped = op == V2BinOp::Or || has_else;
        if looped && !self.single_pass_loop_ok(&[then_body, else_body]) {
            // `if a || b || .. { break/continue; }` (with no `else`, outside `defer` / inline /
            // cancel-flag wrappers) cannot wrap `break`/`continue` in a synthetic `while true`,
            // so lower each leaf directly to `if leaf { <jump> }` with zero extra nodes or locals
            // whenever `last_result` matches the `__cond != 0` fallback on every observable path.
            // Runs transactionally on a clone so a failing leaf never pollutes declarations,
            // fresh counters, dialog strings, or inherit call facts.
            if op == V2BinOp::Or
                && !has_else
                && result.is_none()
                && self.active_inline_fn.is_none()
                && !self.in_defer()
                && self.enclosing_cancel_flag().is_none()
                && self.cleanup_scopes.iter().all(|f| f.cleanups.is_empty())
                && let ArmBody::Stmts(
                    [jump_stmt @ (V2Stmt::Break { .. } | V2Stmt::Continue { .. })],
                ) = then_body
            {
                let marks_len = self.stmt_marks.len();
                let prefix = self.em.take_text();
                let mut trial = self.clone();
                self.em.set_text(prefix);
                let dialog_strings = self.env.dialog_strings.borrow().clone();
                let inherit_calls = self.env.inherit_calls.borrow().clone();
                let restore_env = |this: &Self| {
                    *this.env.dialog_strings.borrow_mut() = dialog_strings;
                    *this.env.inherit_calls.borrow_mut() = inherit_calls;
                };
                for (idx, leaf) in leaves.iter().enumerate() {
                    let leaf_mark = trial.em.mark();
                    let text = match trial.try_lower_simple_air_cond(leaf) {
                        Ok(Some(text)) => text,
                        Ok(None) => {
                            restore_env(self);
                            return Ok(false);
                        }
                        Err(e) => {
                            restore_env(self);
                            return Err(e);
                        }
                    };
                    let negated = text.starts_with('!');
                    // `__cond != 0` sets `last_result = true` via `let __cond = 0;` before leaf 0,
                    // enters subsequent leaves with `last_result = true`, takes the jump with
                    // `last_result = true`, and falls through with `last_result = false`.
                    let leaf_ignores =
                        air_leaf_ignores_last_result(trial.em.since(leaf_mark), &text);
                    if !leaf_ignores
                        || (negated && !trial.jump_target_ignores_last_result(jump_stmt))
                        || (idx + 1 == leaves.len() && negated && !trial.next_ignores_last_result)
                    {
                        restore_env(self);
                        return Ok(false);
                    }
                    trial.line(format!("if {text} {{"));
                    trial.em.indent();
                    if let Err(e) = trial.lower_branch(then_body, None) {
                        restore_env(self);
                        return Err(e);
                    }
                    trial.em.dedent();
                    trial.line("}".to_owned());
                }
                self.commit_trial(trial, marks_len);
                self.note_negations_loud(cond);
                return Ok(true);
            }
            return Ok(false);
        }
        let marks_len = self.stmt_marks.len();
        let prefix = self.em.take_text();
        let mut trial = self.clone();
        self.em.set_text(prefix);
        let dialog_strings = self.env.dialog_strings.borrow().clone();
        let inherit_calls = self.env.inherit_calls.borrow().clone();
        let restore_env = |this: &Self| {
            *this.env.dialog_strings.borrow_mut() = dialog_strings;
            *this.env.inherit_calls.borrow_mut() = inherit_calls;
        };
        if looped {
            trial.line("while true {".to_owned());
            trial.em.indent();
        }
        // Whether each leaf's setup and test overwrite the last result first (`negated_comparison`).
        let mut leaf_ignores = Vec::with_capacity(leaves.len());
        for leaf in &leaves {
            let leaf_mark = trial.em.mark();
            let text = match trial.try_lower_simple_air_cond(leaf) {
                Ok(Some(text)) => text,
                Ok(None) => {
                    restore_env(self);
                    return Ok(false);
                }
                Err(e) => {
                    restore_env(self);
                    return Err(e);
                }
            };
            leaf_ignores.push(air_leaf_ignores_last_result(
                trial.em.since(leaf_mark),
                &text,
            ));
            let text = if op == V2BinOp::Or {
                negate_air_cond(&text)
            } else {
                text
            };
            trial.line(format!("if {text} {{"));
            trial.em.indent();
        }
        self.commit_trial(trial, marks_len);
        self.note_chain_negations(op, &leaves, &leaf_ignores, &then_body, &else_body, &result);
        let (inner, outer) = if op == V2BinOp::Or {
            (else_body, then_body)
        } else {
            (then_body, else_body)
        };
        let before_stack_self = self.stack_obj_may_be_self;
        let before_cursor_moved = self.cursor_moved_here;
        self.lower_branch(inner, result.as_deref_mut())?;
        let after_inner_stack_self = self.stack_obj_may_be_self;
        let after_inner_cursor_moved = self.cursor_moved_here;
        if looped {
            self.line("break;".to_owned());
        }
        for _ in &leaves {
            self.em.dedent();
            self.line("}".to_owned());
        }
        if looped {
            self.stack_obj_may_be_self = before_stack_self;
            self.cursor_moved_here = before_cursor_moved;
            self.lower_branch(outer, result)?;
            let after_outer_stack_self = self.stack_obj_may_be_self;
            let after_outer_cursor_moved = self.cursor_moved_here;
            self.stack_obj_may_be_self = after_inner_stack_self || after_outer_stack_self;
            self.cursor_moved_here = after_inner_cursor_moved || after_outer_cursor_moved;
            self.line("break;".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
        } else {
            self.stack_obj_may_be_self = before_stack_self || after_inner_stack_self;
            self.cursor_moved_here = before_cursor_moved || after_inner_cursor_moved;
        }
        Ok(true)
    }

    /// Commits a transactional trial clone, rebasing any `stmt_marks` recorded during the trial
    /// from the trial's 0-based emitter buffer onto `self.em`'s prefix offset.
    fn commit_trial(&mut self, mut trial: Self, marks_len: usize) {
        let prefix_len = self.em.mark();
        for (mark, _) in &mut trial.stmt_marks[marks_len..] {
            *mark += prefix_len;
        }
        self.em.append(trial.em.text());
        trial.em.set_text(self.em.take_text());
        *self = trial;
    }
}

impl TreeLowerer<'_> {
    /// Notes, for `negated_comparison`, each `!(a op b)` leaf of a short-circuit `if a op b ..`
    /// chain lowered as one test per leaf ([`TreeLowerer::try_lower_short_circuit_if`]): a
    /// leaf's true and false exits go to the next leaf's test or to an arm, and the leaf is
    /// quiet when each overwrites the last result before anything reads it (the next leaf by
    /// [`air_leaf_ignores_last_result`], an arm by [`TreeLowerer::stmts_ignore_last_result`]).
    /// A value arm (`match` result) is not looked at.
    fn note_chain_negations(
        &self,
        op: V2BinOp,
        leaves: &[&V2Expr],
        leaf_ignores: &[bool],
        then_body: &ArmBody<'_>,
        else_body: &ArmBody<'_>,
        result: &Option<&mut MatchResult>,
    ) {
        let (ArmBody::Stmts(then_body), ArmBody::Stmts(else_body), None) =
            (then_body, else_body, result)
        else {
            for leaf in leaves {
                self.note_negation(leaf, false, false);
            }
            return;
        };
        let after = self.next_ignores_last_result;
        let then_quiet = self.stmts_ignore_last_result(then_body, after);
        let else_quiet = self.stmts_ignore_last_result(else_body, after);
        for (k, leaf) in leaves.iter().enumerate() {
            let next = leaf_ignores.get(k + 1).copied();
            let (on_true, on_false) = match op {
                V2BinOp::Or => (then_quiet, next.unwrap_or(else_quiet)),
                _ => (next.unwrap_or(then_quiet), else_quiet),
            };
            self.note_negation(leaf, on_true, on_false);
        }
    }

    /// Notes every `!(a op b)` in the `&&` / `||` tree of `cond` loud: it is lowered here some
    /// way [`Self::note_chain_negations`] does not follow.
    pub(in crate::v2::lower) fn note_negations_loud(&self, cond: &V2Expr) {
        match cond {
            V2Expr::Binary {
                lhs,
                op: V2BinOp::And | V2BinOp::Or,
                rhs,
                ..
            } => {
                self.note_negations_loud(lhs);
                self.note_negations_loud(rhs);
            }
            V2Expr::Unsafe { inner, .. } => self.note_negations_loud(inner),
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => {
                self.note_negation(cond, false, false);
                self.note_negations_loud(inner);
            }
            _ => {}
        }
    }
}
