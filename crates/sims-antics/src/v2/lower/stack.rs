//! `stack_obj` management: tracking, saves around moves, entry restore, `self` targeting and
//! `cursor` statement checks.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Emits one typed `stack_obj` operation.
    pub(super) fn stack_op(&mut self, op: mir::StackObjOp<'_>) {
        self.emit(op.inst());
    }

    /// `let NAME = VALUE;`.
    pub(super) fn emit_let(&mut self, name: &str, value: impl Into<mir::Opnd>) {
        self.emit(mir::Inst::let_(name, value));
    }

    /// `LHS OP RHS;`.
    pub(super) fn emit_store(
        &mut self,
        lhs: impl Into<mir::Opnd>,
        op: &str,
        rhs: impl Into<mir::Opnd>,
    ) {
        self.emit(mir::Inst::store(lhs, op, rhs));
    }

    pub(super) fn track_stack_obj(&mut self, explicit_stack_obj: bool) {
        self.explicit_stack_obj = explicit_stack_obj;
        self.has_self_obj_local |=
            explicit_stack_obj && matches!(self.tree_ctx, TreeContext::SimOnObject { .. });
    }

    /// Whether evaluating `expr` moves the cursor on purpose: a search, `set_to_next`, a
    /// `create_object` with a destination (as [`ExplicitStackOps`] counts them), or a helper that
    /// assigns `stack_obj`.
    pub(super) fn arg_moves_cursor(&self, expr: &V2Expr) -> bool {
        ExplicitStackOps {
            assignments: true,
            raw_writes: true,
            ..Default::default()
        }
        .in_expr(expr, self.env, &self.owner_module, self.in_object_scope)
    }

    /// Whether the cursor may rest on another object than the entry object here
    /// ([`Self::reassigns_stack_obj`], [`Self::raw_moves_cursor`]).
    pub(super) fn cursor_may_be_moved(&self) -> bool {
        self.reassigns_stack_obj || self.raw_moves_cursor
    }

    /// Sets [`Self::raw_moves_cursor`] before a loop whose body (or condition) has a raw block
    /// that may write the cursor: the next iteration runs earlier code after it. Also used for
    /// code lowered ahead of the condition that runs first (inline branch arms).
    pub(super) fn note_loop_raw_cursor(&mut self, cond: Option<&V2Expr>, body: &[V2Stmt]) {
        let mut ops = ExplicitStackOps {
            raw_writes: true,
            ..Default::default()
        };
        let (env, owner, local) = (self.env, self.owner_module.clone(), self.in_object_scope);
        if cond.is_some_and(|c| ops.in_expr(c, env, &owner, local))
            || ops.in_stmts(body, env, &owner, local)
        {
            self.raw_moves_cursor = true;
        }
    }

    pub(super) fn save_stack_obj_for_move(&mut self) -> Option<String> {
        (self.explicit_stack_obj || self.cursor_may_be_moved()).then(|| {
            let saved = self.fresh("pre_stack_obj");
            self.stack_op(mir::StackObjOp::Save(&saved));
            saved
        })
    }

    pub(super) fn emit_restore_stack_obj(&mut self, saved: Option<&str>) {
        if let Some(saved) = saved {
            self.stack_op(mir::StackObjOp::Set(saved));
        } else if !self.explicit_stack_obj {
            self.emit_entry_stack_restore();
        }
    }

    /// Restores `stack_obj` after a `run_functional` call (see [`StackRestore`]).
    pub(super) fn emit_stack_restore(&mut self, restore: &StackRestore) {
        if let StackRestore::Moved(saved) = restore {
            self.emit_restore_stack_obj(saved.as_deref());
        }
    }

    /// Puts back the cursor an object `for` loop started on: `saved` when the loop recorded it
    /// (the tree may have moved it off the entry object), else the entry object.
    pub(super) fn emit_loop_stack_restore(&mut self, saved: Option<&str>) {
        match saved {
            Some(saved) => self.stack_op(mir::StackObjOp::Set(saved)),
            None => self.emit_entry_stack_restore(),
        }
    }

    pub(super) fn emit_entry_stack_restore(&mut self) {
        if self.has_self_obj_local {
            self.stack_op(mir::StackObjOp::Set(mir::SELF_OBJ));
        } else if matches!(self.tree_ctx, TreeContext::ObjectSelf) {
            self.used_saved_stack_obj = true;
            self.stack_op(mir::StackObjOp::Set(mir::SAVED_STACK_OBJ));
        }
    }

    /// A Sim tree's `self` is always its entry object, even when the user moves the cursor.
    pub(super) fn self_stack_target(&self) -> &'static str {
        if self.explicit_stack_obj && matches!(self.tree_ctx, TreeContext::SimOnObject { .. }) {
            "__self_obj"
        } else {
            "stack_obj"
        }
    }

    pub(super) fn self_cell(&self, field: &str, ty: ValueType) -> LValue {
        if self.self_stack_target() == "__self_obj" {
            LValue::ForeignCell {
                cell: format!("stack.{field}"),
                setup: None,
                obj_air: "__self_obj".to_owned(),
                ty,
            }
        } else {
            LValue::Direct {
                air: format!("{}.{field}", self.self_prefix()),
                ty,
            }
        }
    }

    /// Emits a statement whose target selector is the entry object (`self`) rather than the
    /// current cursor. In a Sim tree the primitive can only select it through `stack_obj`.
    pub(super) fn emit_on_self(&mut self, prim: Call) {
        let target = self.self_stack_target();
        let saved = if target != "stack_obj" {
            let saved = self.save_stack_obj_for_move();
            self.stack_op(mir::StackObjOp::Set(target));
            saved
        } else {
            None
        };
        self.emit_call(prim);
        if let Some(saved) = saved {
            self.emit_restore_stack_obj(Some(&saved));
        }
    }

    /// Whether a `for` body statement keeps `stack_obj` free to be the loop cursor `cursor`: it
    /// neither writes `stack_obj` nor reads the stack object other than through `cursor`'s own
    /// cells. A conservative syntactic whitelist (no calls, no `raw`, no other handles).
    pub(super) fn cursor_stmt_ok(&self, stmt: &V2Stmt, cursor: &str) -> bool {
        match stmt {
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.cursor_expr_ok(cond, cursor)
                    && then_body
                        .iter()
                        .chain(else_body)
                        .all(|s| self.cursor_stmt_ok(s, cursor))
            }
            // An `unsafe { }` block builds what its statements build unwrapped.
            V2Stmt::Block {
                body,
                is_unsafe: true,
                ..
            } => body.iter().all(|s| self.cursor_stmt_ok(s, cursor)),
            V2Stmt::Return { value, .. } => value
                .as_ref()
                .is_none_or(|v| self.cursor_expr_ok(v, cursor)),
            V2Stmt::Break { .. } | V2Stmt::Continue { .. } | V2Stmt::ReturnError { .. } => true,
            V2Stmt::Expr {
                expr: e @ V2Expr::MethodCall { method, .. },
                ..
            } if method == "remove" => self.cursor_expr_ok(e, cursor),
            // A flag method on a cell (`o.flags2.set(F)`, `o.wall_placement.clear_all([A, B])`)
            // lowers as the operator on that cell (`flag_set`, `|=`, `&=`), which the loop
            // already takes.
            V2Stmt::Expr {
                expr:
                    V2Expr::MethodCall {
                        receiver,
                        method,
                        type_args,
                        args,
                        ..
                    },
                ..
            } if matches!(method.as_str(), "set" | "clear" | "set_all" | "clear_all") => {
                type_args.is_empty() && self.cursor_flag_method_ok(receiver, args, cursor)
            }
            V2Stmt::Let {
                name,
                tuple: None,
                init,
                ..
            } => self.cursor_fresh_name(name, cursor) && self.cursor_expr_ok(init, cursor),
            V2Stmt::Let { init, .. } => {
                stmt.binding_names()
                    .all(|name| self.cursor_fresh_name(name, cursor))
                    && self.cursor_expr_ok(init, cursor)
            }
            V2Stmt::LetUninit { name, .. } => self.cursor_fresh_name(name, cursor),
            V2Stmt::Assign { target, value, .. } => {
                let target_ok = match target {
                    V2Expr::Ident(_, name) => {
                        name != cursor
                            && matches!(self.lookup_var(name), Some(Binding::Local { .. }))
                    }
                    other => self.cursor_place_ok(other, cursor),
                };
                target_ok && self.cursor_expr_ok(value, cursor)
            }
            _ => false,
        }
    }

    /// Whether a body `let` may bind `name`: it shadows nothing. The whitelist resolves names as
    /// they stand outside the body, so a shadowing binding (`let sim = o;`) would be checked as
    /// the outer one.
    pub(super) fn cursor_fresh_name(&self, name: &str, cursor: &str) -> bool {
        name != cursor
            && name != "self"
            && name != "stack_obj"
            && name != "me"
            && self.lookup_var(name).is_none()
    }

    /// Whether `base.<field>` / `base.<group>[i]` names a cell the cursor loop may touch: the
    /// cursor's own (`stack.`), the Sim's (`my.` in an interaction), or `self`'s in an object's
    /// own tree (`my.`).
    pub(super) fn cursor_cell_root_ok(&self, root: &str, cursor: &str) -> bool {
        root == cursor
            || self.is_my_ident(root)
            || (self.is_self_ident(root) && matches!(self.tree_ctx, TreeContext::ObjectSelf))
    }

    /// `sprite_flags[i]` is rejected on every root: it lowers through scope 27, which reads the
    /// current stack object, so it switches `stack_obj` and restores it.
    pub(super) fn cursor_place_ok(&self, place: &V2Expr, cursor: &str) -> bool {
        match place {
            V2Expr::Field { field, .. } if field == "sprite_flags" => false,
            // A neighbor cell reads the stack object, so only the cursor's own is in place.
            V2Expr::Field { base, .. } if is_neighbor_place(base) => {
                matches!(base.as_ref(), V2Expr::Field { base: root, .. }
                    if matches!(root.as_ref(), V2Expr::Ident(_, r) if r == cursor))
            }
            V2Expr::Index { base, index, .. } if matches!(base.as_ref(), V2Expr::Field { base: mid, .. } if is_neighbor_place(mid)) => {
                matches!(base.as_ref(), V2Expr::Field { base: mid, .. }
                    if matches!(mid.as_ref(), V2Expr::Field { base: root, .. }
                        if matches!(root.as_ref(), V2Expr::Ident(_, r) if r == cursor)))
                    && self.cursor_expr_ok(index, cursor)
            }
            // A definition cell reads the stack object, so only the cursor's own is in place.
            V2Expr::Field { base, field, .. }
                if definition_field(field).is_some()
                    && matches!(base.as_ref(), V2Expr::Ident(_, root)
                        if !self.handle_has_state(root, field)) =>
            {
                matches!(base.as_ref(), V2Expr::Ident(_, root) if root == cursor)
            }
            V2Expr::Field { base, .. } => match base.as_ref() {
                V2Expr::Ident(_, root) => self.cursor_cell_root_ok(root, cursor),
                V2Expr::Field { base: inner, .. } => {
                    matches!(inner.as_ref(), V2Expr::Ident(_, root) if self.cursor_cell_root_ok(root, cursor))
                }
                _ => false,
            },
            V2Expr::Index { base, index, .. } => {
                let base_ok = match base.as_ref() {
                    V2Expr::Ident(_, name) => {
                        matches!(name.as_str(), "temp" | "param") && self.lookup_var(name).is_none()
                    }
                    V2Expr::Field {
                        base: root, field, ..
                    } if field == "has_function" || field == "definition" => {
                        matches!(root.as_ref(), V2Expr::Ident(_, r) if r == cursor)
                    }
                    V2Expr::Field {
                        base: root, field, ..
                    } => {
                        field != "sprite_flags"
                            && matches!(root.as_ref(), V2Expr::Ident(_, r) if self.cursor_cell_root_ok(r, cursor))
                    }
                    _ => false,
                };
                base_ok && self.cursor_expr_ok(index, cursor)
            }
            _ => false,
        }
    }

    pub(super) fn cursor_expr_ok(&self, expr: &V2Expr, cursor: &str) -> bool {
        match expr {
            V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Path(..) => true,
            V2Expr::Ident(_, name) => {
                if name == "stack_obj" {
                    return false;
                }
                match self.lookup_var(name) {
                    Some(Binding::MutRef { .. } | Binding::SelfHandle) => false,
                    Some(_) => true,
                    None => name != "self",
                }
            }
            V2Expr::Unary { inner, .. } | V2Expr::Unsafe { inner, .. } => {
                self.cursor_expr_ok(inner, cursor)
            }
            V2Expr::Binary { lhs, rhs, .. } => {
                self.cursor_expr_ok(lhs, cursor) && self.cursor_expr_ok(rhs, cursor)
            }
            V2Expr::Field { .. } | V2Expr::Index { .. } if self.bcon_field_ref(expr).is_some() => {
                true
            }
            V2Expr::Field { .. } | V2Expr::Index { .. } => self.cursor_place_ok(expr, cursor),
            // `Some(v)` (a `-> Option<T>` tree's `return Some(v);`) stores `v` in the return
            // word as `temp[N] = v; return true;` does, which the loop takes: only `v` counts.
            V2Expr::Call {
                callee,
                type_args,
                args,
                ..
            } if type_args.is_empty()
                && matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "Some")
                && self
                    .env
                    .lookup_fn(&self.owner_module, "Some", self.in_object_scope)
                    .is_none() =>
            {
                matches!(args.as_slice(), [a] if self.cursor_expr_ok(&a.value, cursor))
            }
            // A flag test on a cell (`o.flags2.contains(F)`), as `flag_test` / `&` on it.
            V2Expr::MethodCall {
                receiver,
                method,
                type_args,
                args,
                ..
            } if is_bitflag_predicate(method) => {
                type_args.is_empty() && self.cursor_flag_method_ok(receiver, args, cursor)
            }
            V2Expr::MethodCall {
                receiver,
                method,
                type_args,
                args,
                ..
            } => {
                let literal_args = args.iter().all(|a| {
                    matches!(
                        a.value,
                        V2Expr::Int(..) | V2Expr::Ident(..) | V2Expr::Path(..)
                    )
                });
                let on_cursor = matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == cursor);
                type_args.is_empty()
                    && on_cursor
                    && (method == "is_type"
                        // Remove Object of the stack object, with constant flags.
                        || (method == "remove"
                            && args.len() <= 1
                            && args.iter().all(|a| {
                                self.eval_const_i16(&a.value).is_ok()
                                    || self.try_eval_engine_const(&a.value).ok().flatten().is_some()
                            })))
                    && (method != "is_type" || literal_args)
            }
            _ => false,
        }
    }
}

impl TreeLowerer<'_> {
    /// Whether a flag method's receiver and arguments keep the loop's cursor: the receiver is
    /// a cell the loop may touch or a local (never the cursor handle itself), and the
    /// arguments read nothing else (flag constants, locals, the cursor's own cells).
    fn cursor_flag_method_ok(&self, receiver: &V2Expr, args: &[CallArg], cursor: &str) -> bool {
        let receiver_ok = match receiver {
            V2Expr::Field { .. } | V2Expr::Index { .. } => self.cursor_place_ok(receiver, cursor),
            V2Expr::Ident(_, name) => {
                name != cursor && matches!(self.lookup_var(name), Some(Binding::Local { .. }))
            }
            _ => false,
        };
        receiver_ok && args.iter().all(|a| self.cursor_expr_ok(&a.value, cursor))
    }
}

/// Whether `e` is `h.neighbor` (the base of a neighbor cell).
fn is_neighbor_place(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Field { base, field, .. }
        if field == "neighbor" && matches!(base.as_ref(), V2Expr::Ident(..)))
}
