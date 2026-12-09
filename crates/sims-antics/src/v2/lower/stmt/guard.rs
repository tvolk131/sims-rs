//! Guards with drop glue ([`V2Stmt::Guard`]): a `MutexGuard` from `place.try_lock(..)`, a
//! `ScopeGuard` from `on_drop(|| { .. })`, and their release by `drop(g)` / `g.defuse()`
//! ([`V2Stmt::Release`]).
//!
//! A guard's scope is a [`ScopeFrame`] whose first cleanup is the guard's glue (an `Unlock` of
//! the mutex word, or the `on_drop` closure as a `Glue`), so every exit the cleanup engine already
//! handles (`return`, `break` / `continue`, labelled jumps, `?` / `panic!()` / `assert!`, a
//! `#[cancel_on_abort]` exit, and falling off the end) runs it, last guard first. A release
//! takes the glue out of the frame for the rest of the path it is on: at the top level of the
//! guard's scope for good, in a nested block only for that block's remainder, which must return
//! ([`TreeLowerer::lower_stmts`]). No flag local is ever needed: whether a guard is live is known
//! statically at every exit.

use super::*;

/// A numbered raw edge could land past a guard's acquire or its glue.
const RAW_EDGE_WITH_GUARD: &str = "a tree that takes a guard ('try_lock', 'on_drop') cannot hold a 'raw { .. }' block with an edge out of it (a numbered edge, '-> true: 4', or one to a label the block does not define): the edge could skip the guard's acquire or its drop glue";

/// `.{method}(..)` that no type gives: `defuse` names no `on_drop` guard in scope (the
/// parser took one that does as its release).
pub(in crate::v2::lower) fn unknown_method(method: &str, span: Span) -> Error {
    if method == "defuse" {
        Error::at(
            span,
            "'.defuse()' forgets the closure of an 'on_drop' guard in scope ('let g = on_drop(|| { .. }); .. g.defuse();'), and this names none",
        )
    } else {
        Error::at(span, format!("unknown method '.{method}(...)'"))
    }
}

/// `.lock()` on a mutex.
pub(in crate::v2::lower) const MUTEX_LOCK: &str = "a Sims 1 tree runs single-threaded and cooperatively, so a blocking 'lock()' could only wait forever: take the mutex with 'try_lock()' ('let Some(_g) = self.occupied.try_lock() else { return false; };')";

/// A `Mutex` method call ([`TreeLowerer::mutex_method`]): the mutex place, the method, its
/// arguments, the call's span and the mutex's inner type.
type MutexCall<'e> = (&'e V2Expr, &'e str, &'e [CallArg], Span, MutexInner);

impl<'a> TreeLowerer<'a> {
    pub(in crate::v2::lower) fn lower_guard(
        &mut self,
        span: Span,
        name: &str,
        init: &GuardInit,
        body: &[V2Stmt],
    ) -> Result<()> {
        if self.in_glue() {
            return Err(Error::at(
                span,
                "a guard cannot be taken inside an 'on_drop' closure: it runs as a scope ends, where no new scope opens",
            ));
        }
        if self.checking_discarded == 0 {
            if let Some(at) = self.raw_edge_span {
                return Err(Error::at(at, RAW_EDGE_WITH_GUARD));
            }
            self.guard_span.get_or_insert(span);
        }
        match init {
            GuardInit::TryLock {
                place,
                holder,
                on_locked,
            } => self.lower_try_lock(span, name, place, holder.as_deref(), on_locked, body),
            GuardInit::OnDrop { body: glue } => {
                let glue = self.glue_action(glue.clone());
                self.check_glue(&glue)?;
                self.lower_guard_scope(name, None, glue, body)
            }
        }
    }

    /// Lowers an `on_drop` closure once and throws the code away, so a closure that a
    /// `defuse()` keeps from ever running is still checked.
    #[inline(never)]
    fn check_glue(&mut self, glue: &CleanupAction) -> Result<()> {
        if self.checking_discarded > 0 {
            return Ok(());
        }
        let frame = ScopeFrame {
            cleanups: vec![glue.clone()],
            owner_glue_id: self.current_glue_id,
            ..ScopeFrame::block()
        };
        self.check_discarded(|c| c.run_frame_cleanups(&frame))
    }

    /// A glue cleanup that lowers `body` with the bindings in scope now.
    pub(in crate::v2::lower) fn glue_action(&self, body: Vec<V2Stmt>) -> CleanupAction {
        CleanupAction::Glue {
            owner_module: self.owner_module.clone(),
            in_object_scope: self.in_object_scope,
            self_receiver: self.self_receiver,
            readonly_self_context: self.readonly_self_context,
            current_fn_label: self.current_fn_label.clone(),
            body,
            saved_bindings: self.var_scopes.clone(),
        }
    }

    /// `if word != 0 { <held> } word := 1 (or the holder); <scope> word := 0` for the `let`
    /// forms, and `if word == 0 { word := 1; <scope> word := 0 } else { <held> }` for `if let`.
    fn lower_try_lock(
        &mut self,
        span: Span,
        name: &str,
        place: &V2Expr,
        holder: Option<&V2Expr>,
        on_locked: &OnLocked,
        body: &[V2Stmt],
    ) -> Result<()> {
        self.check_place_mutable(place, span, "lock a mutex on 'self'")?;
        let (lval, inner) = self.resolve_mutex_place(place, "try_lock")?;
        match (inner, holder) {
            (MutexInner::Unit, Some(h)) => {
                return Err(Error::at(
                    h.span(),
                    "'try_lock()' on a 'Mutex<()>' takes no holder (a 'Mutex<ObjectId>' records one: 'try_lock(sim.id)')",
                ));
            }
            (MutexInner::ObjectId, None) => {
                return Err(Error::at(
                    span,
                    "'try_lock(holder)' on a 'Mutex<ObjectId>' takes the holder's ID ('try_lock(sim.id)', 'try_lock(self.id)')",
                ));
            }
            _ => {}
        }
        if self.held_locks.iter().any(|h| self.same_lock(h, &lval)) {
            return Err(Error::at(
                span,
                "this mutex is already locked by a guard in scope, so 'try_lock' here would always fail: drop the outer guard first",
            ));
        }
        self.refuse_handle_reassigned(place, body)?;
        let held_value = match holder {
            Some(h) => self.lower_mutex_holder(h)?,
            None => "1".to_owned(),
        };
        let (word, _) = self.read_lvalue(&lval)?;
        let before_stack_self = self.stack_obj_may_be_self;
        let before_cursor_moved = self.cursor_moved_here;
        match on_locked {
            OnLocked::Else(alt) => {
                if !stmts_unconditionally_diverge(
                    alt,
                    self.env,
                    &self.owner_module,
                    self.in_object_scope,
                ) {
                    return Err(Error::at(
                        span,
                        format!(
                            "'let Some({name}) = ...try_lock() else {{ ... }}' else-block must diverge (end with return, break, or continue)"
                        ),
                    ));
                }
                self.open_if(mir::Cond::cmp(&word, "!=", mir::Opnd::Int(0)));
                let r = self.lower_scoped_block(alt);
                self.close();
                r?;
                // The `else` leaves: what follows runs only where the mutex was free.
                self.stack_obj_may_be_self = before_stack_self;
                self.cursor_moved_here = before_cursor_moved;
                self.acquire_and_scope(name, lval, &held_value, body)
            }
            OnLocked::Try => {
                self.open_if(mir::Cond::cmp(&word, "!=", mir::Opnd::Int(0)));
                // `try_lock()` returns an `Option`: in a function returning one, `?` returns
                // `None` (v3.3 Wave 7A-1), in a tree body returning neither an `Option` nor a
                // tuple the error exit, and elsewhere it is refused, as `try_get()?` is (a
                // helper returning no `Option`, an `Option` tree's body: Wave 7C-1).
                if !self.option_try_is_error_exit() {
                    self.check_option_try_of(span, "MutexGuard")?;
                }
                if self.option_try_returns_none() {
                    self.lower_none_return(span)?;
                } else {
                    self.emit_cleanups_down_to(0)?;
                    self.emit(mir::Inst::ret(mir::Ret::Error));
                }
                self.close();
                self.acquire_and_scope(name, lval, &held_value, body)
            }
            OnLocked::IfLet(alt) => {
                self.open_if(mir::Cond::cmp(&word, "==", mir::Opnd::Int(0)));
                let r1 = self.acquire_and_scope(name, lval, &held_value, body);
                let then_falls = !self.stmts_always_leave(body);
                let after_then_stack_self = then_falls && self.stack_obj_may_be_self;
                let after_then_cursor_moved = then_falls && self.cursor_moved_here;
                if alt.is_empty() {
                    self.stack_obj_may_be_self = before_stack_self || after_then_stack_self;
                    self.cursor_moved_here = before_cursor_moved || after_then_cursor_moved;
                    self.close();
                    return r1;
                }
                self.stack_obj_may_be_self = before_stack_self;
                self.cursor_moved_here = before_cursor_moved;
                self.open_else();
                let r2 = self.lower_scoped_block(alt);
                let else_falls = !self.stmts_always_leave(alt);
                let after_else_stack_self = else_falls && self.stack_obj_may_be_self;
                let after_else_cursor_moved = else_falls && self.cursor_moved_here;
                self.close();
                self.stack_obj_may_be_self = after_then_stack_self || after_else_stack_self;
                self.cursor_moved_here = after_then_cursor_moved || after_else_cursor_moved;
                r1.and(r2)
            }
        }
    }

    /// `stmts` in a block scope of their own.
    fn lower_scoped_block(&mut self, stmts: &[V2Stmt]) -> Result<()> {
        self.push_scope(ScopeFrame {
            owner_glue_id: self.current_glue_id,
            ..ScopeFrame::block()
        });
        let r = self.lower_stmts(stmts);
        let p = self.pop_scope_and_run_cleanups();
        r.and(p)
    }

    /// Sets the mutex word to `value` and lowers the guard's scope with its unlock as glue. A
    /// word of the stack object is unlocked on the object it was locked on: when the scope may
    /// leave the cursor elsewhere, the guard holds that object.
    fn acquire_and_scope(
        &mut self,
        name: &str,
        lval: LValue,
        value: &str,
        body: &[V2Stmt],
    ) -> Result<()> {
        self.emit_lvalue_assign(&lval, V2AssignOp::Set, value)?;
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
        self.lower_guard_scope(name, Some(lval.clone()), CleanupAction::Unlock(lval), body)
    }

    fn lower_guard_scope(
        &mut self,
        name: &str,
        mutex: Option<LValue>,
        glue: CleanupAction,
        body: &[V2Stmt],
    ) -> Result<()> {
        self.push_scope(ScopeFrame {
            cleanups: vec![glue],
            guard: Some(Box::new(GuardFrame {
                name: name.to_owned(),
                mutex,
                released: None,
            })),
            owner_glue_id: self.current_glue_id,
            ..ScopeFrame::block()
        });
        let prev_next = self.next_ignores_last_result;
        self.next_ignores_last_result = false;
        let res = self.lower_stmts(body);
        self.next_ignores_last_result = prev_next;
        // Every path out of a body that always returns already ran the glue.
        let pop_res =
            if stmts_always_return(body, self.env, &self.owner_module, self.in_object_scope) {
                self.pop_scope_discard_cleanups();
                Ok(())
            } else {
                self.pop_scope_and_run_cleanups()
            };
        res.and(pop_res)
    }

    /// Refuses a guard on `handle.field` whose scope assigns `handle` (a `let mut` handle): the
    /// unlock would land on the object `handle` names when the scope ends, not the one locked
    /// (as Rust refuses assigning a borrowed binding).
    #[inline(never)]
    fn refuse_handle_reassigned(&self, place: &V2Expr, body: &[V2Stmt]) -> Result<()> {
        let V2Expr::Field { base, .. } = place.without_unsafe() else {
            return Ok(());
        };
        let V2Expr::Ident(_, handle) = base.as_ref() else {
            return Ok(());
        };
        if self.is_self_ident(handle) || !self.stmts_write_ident_unshadowed(body, handle)? {
            return Ok(());
        }
        Err(Error::at(
            place.span(),
            format!(
                "'{handle}' is assigned while this guard holds '{handle}'s mutex, so the unlock would land on another object: take the lock through a handle the guard's scope does not assign"
            ),
        ))
    }

    /// The `try_lock(holder)` value of a `Mutex<ObjectId>`: the ID word of a live object (the
    /// Sim, the running object, or a cursor handle's object), which is never 0. A stored ID
    /// could be 0 and leave the mutex reading as free while held, so it is refused, and so are
    /// the raw cursor words `stack_obj` / `stack.id`, which `unsafe` code may have set to 0.
    /// `self.id` is the running object's ID however it lowers (inside an object `for` it is
    /// read from the local that saved it).
    fn lower_mutex_holder(&mut self, holder: &V2Expr) -> Result<String> {
        let spelled = holder.without_unsafe();
        let base_name = match spelled {
            V2Expr::Field { base, field, .. } if field == "id" => match base.as_ref() {
                V2Expr::Ident(_, b) => Some(b.as_str()),
                _ => None,
            },
            _ => None,
        };
        let raw_cursor = matches!(spelled, V2Expr::Ident(_, n) if n == "stack_obj")
            || base_name == Some("stack");
        let self_id = base_name.is_some_and(|b| self.is_self_ident(b));
        let (air, ty) = self.lower_value_expr(holder)?;
        let live_id = self_id
            || matches!(air.as_str(), "my.id" | "stack.id" | "stack_obj" | "me.id")
            || air.ends_with(".data[11]")
            || air == "me";
        if raw_cursor || !ty.is_object_handle() || !live_id {
            return Err(Error::at(
                holder.span(),
                "a 'Mutex<ObjectId>' holder is the ID of a live object read in place ('sim.id', 'self.id', or a cursor handle's '.id'; not the raw 'stack_obj' or 'stack.id'): a stored ID may be 0, which would leave the mutex reading as free while held",
            ));
        }
        Ok(air)
    }

    /// The innermost frame of this function whose guard is `name`.
    fn guard_frame_index(&self, name: &str) -> Option<usize> {
        let floor = self.fn_scope_floor();
        self.cleanup_scopes[floor..]
            .iter()
            .rposition(|f| f.guard.as_ref().is_some_and(|g| g.name == name))
            .map(|rel| floor + rel)
    }

    /// `drop(g);` runs the guard's glue now; `g.defuse();` forgets it. Either way the scope's
    /// later exits run nothing for `g` on this path.
    pub(in crate::v2::lower) fn lower_release(
        &mut self,
        span: Span,
        name: &str,
        defuse: bool,
    ) -> Result<()> {
        let Some(idx) = self.guard_frame_index(name) else {
            return Err(Error::at(
                span,
                format!("internal error: no guard '{name}' is in scope"),
            ));
        };
        let frame = &mut self.cleanup_scopes[idx];
        let guard = frame.guard.as_mut().expect("guard frame");
        if guard.released.is_some() {
            return Err(Error::at(
                span,
                format!(
                    "'{name}' was already released by 'drop({name})' or '{name}.defuse()' on this path: a guard is consumed once"
                ),
            ));
        }
        if defuse && guard.mutex.is_some() {
            return Err(Error::at(
                span,
                format!(
                    "'{name}' is a 'MutexGuard': 'defuse()' forgets an 'on_drop' guard's closure; release the lock with 'drop({name})'"
                ),
            ));
        }
        // The glue is the frame's first cleanup (a later guard opens a frame of its own).
        let glue = frame.cleanups.remove(0);
        guard.released = Some(glue.clone());
        if defuse {
            return Ok(());
        }
        let now = ScopeFrame {
            cleanups: vec![glue],
            owner_glue_id: self.current_glue_id,
            ..ScopeFrame::block()
        };
        self.run_frame_cleanups(&now)
    }

    /// The guard a nested `drop(g)` / `g.defuse()` (`release`) consumes, once `rest` (the
    /// statements after it in its block) is known to return on every path without a `break` /
    /// `continue` out of `rest`: only then is the guard consumed on every path that leaves the
    /// block, so [`TreeLowerer::lower_stmts`] can make it live again where the block ends. Out
    /// of line, so its temporaries stay out of `lower_stmts`'s recursive frame.
    #[inline(never)]
    pub(in crate::v2::lower) fn check_nested_release<'s>(
        &self,
        release: &'s V2Stmt,
        rest: &[V2Stmt],
    ) -> Result<&'s str> {
        let V2Stmt::Release {
            span, name, defuse, ..
        } = release
        else {
            unreachable!("check_nested_release takes a release");
        };
        let returns = stmts_always_return(rest, self.env, &self.owner_module, self.in_object_scope);
        if returns && !crate::v2::analysis::flow::jumps_out(rest) {
            return Ok(name);
        }
        let how = if *defuse {
            format!("{name}.defuse()")
        } else {
            format!("drop({name})")
        };
        Err(Error::at(
            *span,
            format!(
                "'{how}' inside a branch, loop or block of '{name}''s scope must be followed by a return on every path, with no 'break' or 'continue' out of that block: elsewhere '{name}' would be released on one path and live on another (release it at the top level of its scope, or return after it)"
            ),
        ))
    }

    /// Puts back the glue a nested release of `name` took, as the block it sat in ends (that
    /// block returned on every path, so the guard is live again on the paths that go on).
    pub(in crate::v2::lower) fn restore_released(&mut self, name: &str) {
        let Some(idx) = self.guard_frame_index(name) else {
            return;
        };
        let frame = &mut self.cleanup_scopes[idx];
        let guard = frame.guard.as_mut().expect("guard frame");
        if let Some(glue) = guard.released.take() {
            frame.cleanups.insert(0, glue);
            if let Some(lval) = guard.mutex.clone() {
                self.held_locks.push(lval);
            }
        }
    }

    /// Notes a `raw` block's edge out of itself (refused in a tree that takes a guard).
    pub(in crate::v2::lower) fn note_raw_edge(&mut self, span: Span) -> Result<()> {
        if self.checking_discarded > 0 {
            return Ok(());
        }
        if self.guard_span.is_some() {
            return Err(Error::at(span, RAW_EDGE_WITH_GUARD));
        }
        self.raw_edge_span.get_or_insert(span);
        Ok(())
    }

    /// The mutex type of `place` when it names a `Mutex<T>` field of `self` or of a typed
    /// object handle, without lowering anything.
    pub(in crate::v2::lower) fn mutex_field_type(&self, place: &V2Expr) -> Option<MutexInner> {
        let V2Expr::Field { base, field, .. } = place else {
            return None;
        };
        let V2Expr::Ident(_, b) = base.as_ref() else {
            return None;
        };
        let ty = if self.is_self_ident(b) {
            self.env.states.get(field).map(|st| st.ty.clone())
        } else {
            let key = match self.lookup_var(b)? {
                Binding::Local {
                    ty: ValueType::ObjectRef(k),
                    ..
                }
                | Binding::BhavParam {
                    ty: ValueType::ObjectRef(k),
                    ..
                }
                | Binding::Operand {
                    ty: ValueType::ObjectRef(k),
                    ..
                } => k.clone(),
                _ => return None,
            };
            self.env
                .object_schemas
                .get(&key)?
                .states
                .get(field)
                .map(|(_, t)| t.clone())
        };
        match ty? {
            ValueType::Mutex(inner) => Some(inner),
            _ => None,
        }
    }

    /// `m.is_locked()`, `m.lock()`, `m.try_lock()`, `m.holder()` on a `Mutex<T>` field `m`:
    /// `Some(receiver, method)` when `e` is one. None takes type arguments (the error), as the
    /// functional guard summary does not read `m.is_locked::<T>()`
    /// (`schema::summarize_functional_guard`).
    pub(in crate::v2::lower) fn mutex_method<'e>(
        &self,
        e: &'e V2Expr,
    ) -> Result<Option<MutexCall<'e>>> {
        let V2Expr::MethodCall {
            span,
            receiver,
            method,
            type_args,
            args,
        } = e.without_unsafe()
        else {
            return Ok(None);
        };
        let Some(inner) = self.mutex_field_type(receiver) else {
            return Ok(None);
        };
        if !type_args.is_empty() {
            return Err(Error::at(
                *span,
                format!("'{method}()' on a 'Mutex' takes no type argument"),
            ));
        }
        Ok(Some((
            receiver,
            method.as_str(),
            args.as_slice(),
            *span,
            inner,
        )))
    }

    /// The condition `m.is_locked()` (`Some`), or the error any other mutex method gives as a
    /// value or condition.
    pub(in crate::v2::lower) fn try_lower_mutex_test(
        &mut self,
        e: &V2Expr,
    ) -> Result<Option<mir::Cond>> {
        let Some((receiver, method, args, span, _)) = self.mutex_method(e)? else {
            return Ok(None);
        };
        match method {
            "is_locked" => {
                if !args.is_empty() {
                    return Err(Error::at(span, "'is_locked()' takes no argument"));
                }
                let (lval, _) = self.resolve_mutex_place(receiver, "is_locked")?;
                let (word, _) = self.read_lvalue(&lval)?;
                Ok(Some(mir::Cond::cmp(&word, "!=", mir::Opnd::Int(0))))
            }
            other => Err(mutex_method_misuse(other, span)),
        }
    }

    /// `m.is_locked()` as a `bool` value: the word itself for a `Mutex<()>` (0 or 1), a 0/1
    /// local for a `Mutex<ObjectId>` (whose word is the holder's ID).
    pub(in crate::v2::lower) fn try_lower_mutex_value(
        &mut self,
        e: &V2Expr,
    ) -> Result<Option<(String, ValueType)>> {
        let Some((receiver, method, args, span, inner)) = self.mutex_method(e)? else {
            return Ok(None);
        };
        if method != "is_locked" {
            return Err(mutex_method_misuse(method, span));
        }
        if !args.is_empty() {
            return Err(Error::at(span, "'is_locked()' takes no argument"));
        }
        if inner == MutexInner::Unit {
            let (lval, _) = self.resolve_mutex_place(receiver, "is_locked")?;
            let (word, _) = self.read_lvalue(&lval)?;
            return Ok(Some((word, ValueType::Bool)));
        }
        let test = self
            .try_lower_mutex_test(e)?
            .expect("a mutex method is a test");
        let b = self.fresh("locked");
        self.emit_let(&b, mir::Opnd::Int(0));
        self.open_if(test);
        self.emit_store(&b, ":=", "1");
        self.close();
        Ok(Some((b, ValueType::Bool)))
    }
}

/// The error a mutex method other than `is_locked` gives where a value is expected.
pub(in crate::v2::lower) fn mutex_method_misuse(method: &str, span: Span) -> Error {
    match method {
        "lock" => Error::at(span, MUTEX_LOCK),
        "try_lock" => Error::at(
            span,
            "'try_lock()' gives a guard, which a 'let' binds: 'let Some(_g) = m.try_lock() else { .. };', 'let _g = m.try_lock()?;' or 'if let Some(_g) = m.try_lock() { .. }'",
        ),
        "holder" => Error::at(
            span,
            "'holder()' gives an 'Option<ObjectId>': bind it with 'if let Some(h) = m.holder() { .. }' or 'let Some(h) = m.holder() else { .. };'",
        ),
        other => Error::at(
            span,
            format!(
                "a mutex has no method '{other}': use 'try_lock', 'is_locked' or (on a 'Mutex<ObjectId>') 'holder'"
            ),
        ),
    }
}
