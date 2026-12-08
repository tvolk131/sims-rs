//! Whether statements and expressions ignore or start with the last result.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Whether executing `stmts` (then falling through to a continuation whose own status is
    /// `after`) is guaranteed to overwrite `last_result` with its first surviving BHAV node
    /// without reading `last_result`, faulting, yielding, or running a callback.
    pub(in crate::v2::lower) fn stmts_ignore_last_result(
        &self,
        stmts: &[V2Stmt],
        after: bool,
    ) -> bool {
        for stmt in stmts {
            match stmt {
                // `let x: T;` emits no BHAV instruction.
                V2Stmt::LetUninit { .. } => continue,
                _ => return self.stmt_ignores_last_result(stmt),
            }
        }
        after
    }

    fn stmt_ignores_last_result(&self, stmt: &V2Stmt) -> bool {
        match stmt {
            V2Stmt::Assign {
                target,
                op,
                value,
                pad4: None,
                ..
            } => {
                // Only `temp[0..8]` assignments with an infallible operand survive copy
                // forwarding and dead-store elimination without ever faulting or running a
                // callback. Exclude self-assign `temp[i] = temp[i]`, which `opt::drop_self_stores`
                // removes.
                matches!(
                    op,
                    V2AssignOp::Set
                        | V2AssignOp::Add
                        | V2AssignOp::Sub
                        | V2AssignOp::Mul
                        | V2AssignOp::BitAnd
                        | V2AssignOp::BitOr
                        | V2AssignOp::BitXor
                        | V2AssignOp::FlagSet
                        | V2AssignOp::FlagClear
                ) && self.is_infallible_plain_operand(value)
                    // A flag operation traps on a bit outside 0..=16.
                    && (!matches!(op, V2AssignOp::FlagSet | V2AssignOp::FlagClear)
                        || self.is_flag_bit_in_range(value))
                    && bare_temp_index(target).is_some_and(|dst_temp| {
                        !(*op == V2AssignOp::Set && bare_temp_index(value) == Some(dst_temp))
                    })
            }
            V2Stmt::If { cond, .. } | V2Stmt::While { cond, .. } => {
                self.expr_starts_with_infallible_test(cond)
            }
            V2Stmt::ForEach {
                span,
                binding,
                iter,
                ..
            } => match iter {
                ForEachIter::ObjectsByGuid(_)
                | ForEachIter::LotSims
                | ForEachIter::LotObjects
                | ForEachIter::ObjectsOf { .. } => true,
                ForEachIter::Range { start, end, .. } => {
                    self.is_infallible_plain_operand(start) && self.is_infallible_plain_operand(end)
                }
                // The counter's store comes first; a walk's (`stack_obj = 0;`) too.
                ForEachIter::SelfParts
                | ForEachIter::Take { .. }
                | ForEachIter::SetToNext { .. } => false,
                // The animation's step loop, as its `while` is.
                ForEachIter::Anim(chain) => {
                    self.expr_starts_with_infallible_test(&anim_step_cond(chain, binding, *span))
                }
            },
            V2Stmt::Expr { expr, .. } => self.infallible_expr_stmt_ignores_last_result(expr),
            V2Stmt::Break { .. } | V2Stmt::Continue { .. } => {
                self.jump_target_ignores_last_result(stmt)
            }
            // An `unsafe { }` block lowers as its statements do (one that declares only, or
            // nothing, is taken not to: what follows it is not looked at).
            V2Stmt::Block {
                body,
                is_unsafe: true,
                ..
            } => self.stmts_ignore_last_result(body, false),
            _ => false,
        }
    }

    fn infallible_expr_stmt_ignores_last_result(&self, expr: &V2Expr) -> bool {
        match expr {
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                method == "play_sound"
                    && matches!(receiver.as_ref(), V2Expr::Ident(_, n) if n == "me" || n == "self")
                    && args
                        .iter()
                        .all(|a| self.is_infallible_plain_operand(&a.value))
            }
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } if type_args.is_empty()
                && !self.user_callable_named(callee, *span).unwrap_or(true) =>
            {
                matches!(callee.as_ref(), V2Expr::Ident(_, name) if name == "play_sound")
                    && args
                        .iter()
                        .all(|a| self.is_infallible_plain_operand(&a.value))
            }
            _ => false,
        }
    }

    pub(super) fn jump_target_ignores_last_result(&self, stmt: &V2Stmt) -> bool {
        let (is_continue, label) = match stmt {
            V2Stmt::Break { label, .. } => (false, label.as_deref()),
            V2Stmt::Continue { label, .. } => (true, label.as_deref()),
            _ => return false,
        };
        let floor = self.fn_scope_floor();
        let target = match label {
            Some(lbl) => self.cleanup_scopes[floor..]
                .iter()
                .rposition(|f| f.jump.as_ref().is_some_and(|j| j.name == lbl))
                .map(|rel| floor + rel),
            None => self.cleanup_scopes[floor..]
                .iter()
                .rposition(|f| f.is_loop_body)
                .map(|rel| floor + rel),
        };
        let Some(target) = target else {
            return false;
        };
        let frame = &self.cleanup_scopes[target];
        if is_continue {
            frame.continue_step.is_some() || frame.continue_ignores_last_result
        } else {
            frame.break_ignores_last_result
        }
    }

    /// Notes, for `lint`'s `negated_comparison`, whether the whole-condition `!(a op b)` test
    /// `cond` is quiet where it is lowered here: `on_true` and `on_false` say whether each
    /// successor overwrites the last result before anything reads it
    /// ([`Self::stmts_ignore_last_result`]), so the flipped compare `a op' b`, whose result is
    /// the opposite, builds a tree that behaves the same. A test lowered more than once (an
    /// inlined helper's copies) is quiet only if each copy is. One lowered under a pending
    /// cleanup (an `on_drop` closure, a lock's release) is not: a jump out of its scope, or falling off
    /// its end, runs the cleanup first, which may read the result or yield.
    pub(in crate::v2::lower) fn note_negation(&self, cond: &V2Expr, on_true: bool, on_false: bool) {
        let V2Expr::Unary {
            span,
            op: V2UnaryOp::Not,
            inner,
        } = cond
        else {
            return;
        };
        let V2Expr::Binary { op, .. } = inner.as_ref() else {
            return;
        };
        if crate::v2::analysis::flipped_comparison(*op).is_none() {
            return;
        }
        let Some(text) = crate::v2::analysis::print_lint_expr(inner) else {
            return;
        };
        let cleanup_pending = self.cleanup_scopes.iter().any(|f| !f.cleanups.is_empty());
        *self
            .env
            .negations
            .borrow_mut()
            .entry((span.line, span.column, text))
            .or_insert(true) &= on_true && on_false && !cleanup_pending;
    }

    /// Whether `expr` begins with a non-constant, non-faulting condition node that overwrites
    /// `last_result` without reading it, yielding, or running a callback.
    pub(in crate::v2::lower) fn expr_starts_with_infallible_test(&self, expr: &V2Expr) -> bool {
        if self.try_eval_const_bool(expr).is_some() || self.try_fold_literal_cond(expr).is_some() {
            return false;
        }
        match expr {
            V2Expr::Binary {
                lhs,
                op: V2BinOp::And | V2BinOp::Or,
                ..
            } => self.expr_starts_with_infallible_test(lhs),
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => self.expr_starts_with_infallible_test(inner),
            V2Expr::Binary {
                lhs,
                op:
                    V2BinOp::Eq | V2BinOp::Ne | V2BinOp::Lt | V2BinOp::Le | V2BinOp::Gt | V2BinOp::Ge,
                rhs,
                ..
            } => self.is_infallible_plain_operand(lhs) && self.is_infallible_plain_operand(rhs),
            V2Expr::Binary {
                lhs,
                op: V2BinOp::FlagTest,
                rhs,
                ..
            } => self.is_infallible_plain_operand(lhs) && self.is_flag_bit_in_range(rhs),
            V2Expr::Ident(_, name) => matches!(self.lookup_var(name), Some(Binding::Local { .. })),
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } if is_bitflag_predicate(method) => {
                self.is_infallible_plain_operand(receiver)
                    && args
                        .iter()
                        .all(|a| self.is_infallible_plain_operand(&a.value))
            }
            _ => false,
        }
    }

    /// Whether `expr` is a flag operation's bit that cannot make it trap: the VM traps on a
    /// bit outside 0..=16 (`sims-vm` `primitives/expression.rs`, "flag index out of bounds"),
    /// so a literal in range or a bitflags constant (declared in 1..=16), not a word or a
    /// `const` whose value is unknown here.
    fn is_flag_bit_in_range(&self, expr: &V2Expr) -> bool {
        match expr {
            V2Expr::Int(_, n) => (0..=16).contains(n),
            _ => matches!(
                self.try_eval_const_bitflag(expr, ANY_BITFLAGS),
                Ok(Some((_, Some(_))))
            ),
        }
    }

    /// Whether `expr` lowers directly to a single infallible `.air` operand (`sims-vm`
    /// `memory.rs`: literals, `temp[0..8]`, `local`, `stack_obj`, `my.id`, or a typed
    /// constant/enum/bitflag path) that never faults, runs callbacks, or emits setup statements.
    fn is_infallible_plain_operand(&self, expr: &V2Expr) -> bool {
        match expr {
            V2Expr::Int(_, _) | V2Expr::Bool(_, _) => true,
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } => matches!(inner.as_ref(), V2Expr::Int(_, _)),
            V2Expr::Ident(_, name) => {
                name == "stack_obj"
                    || matches!(
                        self.lookup_var(name),
                        Some(Binding::Local { .. } | Binding::ConstI16 { .. })
                    )
            }
            V2Expr::Index { base, index, .. } => {
                let V2Expr::Ident(_, name) = base.as_ref() else {
                    return false;
                };
                let V2Expr::Int(_, idx) = index.as_ref() else {
                    return false;
                };
                name == "temp" && (0..8).contains(idx)
            }
            V2Expr::Field { base, field, .. } => {
                matches!(base.as_ref(), V2Expr::Ident(_, owner) if matches!(owner.as_str(), "self" | "me" | "my"))
                    && field == "id"
            }
            // An enum, bitflags or `const` path, or a BCON entry. An extern BCON entry's word
            // faults when its table or entry is missing: lowering keeps its choices, but no
            // negation of the object is reported quiet ([`ObjectEnv::judged_extern_read`]).
            V2Expr::Path(_, segs) => {
                if segs.len() >= 2 && matches!(self.bcon_field_ref(expr), Some(Ok((_, None)))) {
                    self.env.judged_extern_read.set(true);
                }
                segs.len() >= 2
            }
            _ => false,
        }
    }
}
