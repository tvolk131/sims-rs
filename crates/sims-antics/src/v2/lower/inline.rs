//! Helper inlining: specialization splits, helper-argument binding and cell forwarding, inline
//! branches and the inline call mode.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// A builtin call statement with a `match` / `if` operand whose arms are compile-time
    /// operands, as one statement per arm (see [`specialize::split_inline_operand`]): each copy
    /// passes its own constant, which an operand that must be compile-time requires. User
    /// functions and trees take their arguments as values, so their calls are left alone.
    pub(super) fn split_inline_specialization(&self, stmt: &V2Stmt) -> Result<Option<V2Stmt>> {
        let V2Stmt::Expr { span, expr } = stmt else {
            return Ok(None);
        };
        let (call, tried, assert) = match expr {
            V2Expr::Try { inner, assert, .. } => (inner.as_ref(), true, *assert),
            other => (other, false, false),
        };
        match call {
            V2Expr::Call {
                span: cspan,
                callee,
                type_args,
                args,
            } => {
                let V2Expr::Ident(_, name) = callee.as_ref() else {
                    return Ok(None);
                };
                let is_prelude_verb = self.resolve_callable(callee, *cspan)?.is_none()
                    && self
                        .env
                        .lookup_fn(&self.owner_module, name, self.in_object_scope)
                        .is_some_and(|(m, _, local)| !local && m == "std::prelude");
                if !is_prelude_verb && self.user_callable_named(callee, *cspan)? {
                    return Ok(None);
                }
                let rebuild = |args: Vec<CallArg>| {
                    let call = V2Expr::Call {
                        span: *cspan,
                        callee: callee.clone(),
                        type_args: type_args.clone(),
                        args,
                    };
                    V2Stmt::Expr {
                        span: *span,
                        expr: if tried {
                            V2Expr::Try {
                                span: expr.span(),
                                inner: Box::new(call),
                                assert,
                            }
                        } else {
                            call
                        },
                    }
                };
                Ok(specialize::split_inline_operand(*span, args, &rebuild))
            }
            V2Expr::MethodCall { .. } if self.extract_unshadowed_builder(call).is_some() => {
                let mut flat_args: Vec<CallArg> = Vec::new();
                collect_builder_args(call, &mut flat_args);
                let rebuild = |new_args: Vec<CallArg>| {
                    let mut iter = new_args.into_iter();
                    let rebuilt = rebuild_builder_args(call, &mut iter);
                    V2Stmt::Expr {
                        span: *span,
                        expr: if tried {
                            V2Expr::Try {
                                span: expr.span(),
                                inner: Box::new(rebuilt),
                                assert,
                            }
                        } else {
                            rebuilt
                        },
                    }
                };
                Ok(specialize::split_inline_operand(
                    *span, &flat_args, &rebuild,
                ))
            }
            _ => Ok(None),
        }
    }

    /// A by-value read may move from argument evaluation to its uses only for a valid,
    /// stable cell. Unknown effects (including primitives, calls, raw code, and indirect
    /// writes) force a snapshot. A Sim tree's `stack.attr` can address a different object
    /// even before the helper is entered, so only declared attributes on `my` qualify.
    /// Any other cell (an object's, the Sim's, a global) is forwarded only when reading it can
    /// neither fault nor wake an object ([`Self::safe_cell_air`]), so moving, repeating or
    /// dropping the read changes nothing, and the helper is pure ([`HelperCell::Pure`]).
    pub(super) fn can_forward_helper_cell(
        &self,
        air: &str,
        decl: &FnDecl,
        args: &[&V2Expr],
    ) -> bool {
        let index = |prefix| {
            air.strip_prefix(prefix)?
                .strip_suffix(']')?
                .parse::<i16>()
                .ok()
        };
        let cell = if let Some(i) = index("temp[").filter(|i| (0..8).contains(i)) {
            HelperCell::Temp(i)
        } else if let Some(i) = index("param[").filter(|&i| (i as usize) < self.frame_args) {
            HelperCell::Param(i)
        } else if let Some(i) = index("my.attr[")
            && self.env.states.values().any(|s| s.attr_index == i as usize)
        {
            HelperCell::OwnAttr(i)
        } else if self.safe_cell_air(air)
            // Resolving data word 25 wakes its object, so that read must happen as written.
            && !canonical_air_cell(air).ends_with(".data[25]")
            // Nothing proves a Sim tree's entry cursor names a live object of this kind.
            && !canonical_air_cell(air).starts_with("stack.")
        {
            HelperCell::Pure
        } else {
            return false;
        };
        let self_states = (!decl.params.iter().any(|p| p.name == "self")
            && !stmts_mutate_or_borrow_ident(&decl.body, "self"))
        .then_some(&self.env.states);
        args.iter().all(|e| helper_expr_has_no_writes(e))
            && decl
                .params
                .iter()
                .filter_map(|p| p.default.as_ref())
                .all(helper_expr_has_no_writes)
            && stmts_preserve_helper_cell(&decl.body, cell, self_states)
    }

    /// Whether a call of `decl` (declared in `module`) with `args` may leave `stack_obj` on
    /// another object while the helper runs: its body or a parameter default (transitively)
    /// assigns or borrows the cursor, steps it (a search, a creation, `set_to_next`, raw code),
    /// or moves it for a foreign read, an iteration or a functional run; or an argument does,
    /// or names a `&mut` alias of the cursor (see [`Self::names_cursor_alias`]). Only the
    /// defaults of the parameters `supplied` marks false run.
    pub(super) fn call_may_retarget_cursor(
        &self,
        module: &str,
        allow_local: bool,
        decl: &FnDecl,
        args: &[&V2Expr],
        supplied: &[bool],
    ) -> bool {
        let env = self.env;
        // Only an omitted parameter's default runs.
        let defaults = || {
            decl.params
                .iter()
                .zip(supplied)
                .filter(|(_, s)| !**s)
                .filter_map(|(p, _)| p.default.as_ref())
        };
        let caller_sim = match &self.tree_ctx {
            TreeContext::SimOnObject { sim_name } => Some(sim_name.as_str()),
            TreeContext::ObjectSelf => None,
        };
        let fn_sim = decl
            .params
            .iter()
            .find(|p| p.ty == V2Type::Sim)
            .map(|p| p.name.as_str());
        let mut ops = ExplicitStackOps {
            assignments: true,
            raw_writes: true,
            ..Default::default()
        };
        ops.in_stmts(&decl.body, env, module, allow_local)
            || defaults().any(|d| ops.in_expr(d, env, module, allow_local))
            || args.iter().any(|a| {
                ops.in_expr(a, env, &self.owner_module, self.in_object_scope)
                    || self.names_cursor_alias(a)
            })
            || stmts_may_clobber_stack_obj(&decl.body, env, module, allow_local, fn_sim, 0)
            || defaults()
                .any(|d| expr_may_clobber_stack_obj(d, env, module, allow_local, fn_sim, 0))
            || args.iter().any(|a| {
                expr_may_clobber_stack_obj(
                    a,
                    env,
                    &self.owner_module,
                    self.in_object_scope,
                    caller_sim,
                    0,
                )
            })
    }

    /// The stack cell `l` locks, if it is one: a `stack.*` cell, or one a borrow rebased on a
    /// snapshot of the cursor.
    fn lock_stack_cell<'l>(&self, l: &'l LValue) -> Option<&'l str> {
        match l {
            LValue::Direct { air, .. } if air != "stack_obj" && reads_stack_obj(air) => Some(air),
            LValue::ForeignCell { obj_air, cell, .. } if self.stack_cell_refs.contains(obj_air) => {
                Some(cell)
            }
            _ => None,
        }
    }

    /// The note a refusal adds when `l` is a borrowed stack cell rebased on a snapshot of the
    /// cursor (the helper that borrowed it may move the cursor).
    pub(super) fn rebased_stack_cell_note(&self, l: &LValue) -> &'static str {
        if matches!(l, LValue::ForeignCell { obj_air, .. } if self.stack_cell_refs.contains(obj_air))
        {
            " (it is a borrowed cell of the stack object, and this helper may move 'stack_obj': step a local copy and store it back)"
        } else {
            ""
        }
    }

    /// Whether a `Mutex` guard on `b` would re-lock what `a` holds. A borrowed stack cell names
    /// the cell it was borrowed from, as it did before the borrow took a snapshot.
    pub(super) fn same_lock(&self, a: &LValue, b: &LValue) -> bool {
        a == b
            || self
                .lock_stack_cell(a)
                .is_some_and(|c| self.lock_stack_cell(b) == Some(c))
    }

    /// Whether evaluating `e` may leave `stack_obj` on another object: it assigns, borrows or
    /// steps the cursor (directly or in a helper it runs), runs raw code that may write it, or
    /// names a `&mut` alias of it. Moves the lowering puts back (a foreign read, an iteration)
    /// do not count.
    pub(super) fn expr_may_move_cursor(&self, e: &V2Expr) -> bool {
        let mut ops = ExplicitStackOps {
            assignments: true,
            raw_writes: true,
            ..Default::default()
        };
        ops.in_expr(e, self.env, &self.owner_module, self.in_object_scope)
            || self.names_cursor_alias(e)
    }

    /// [`Self::expr_may_move_cursor`] for a statement list (nested bodies included).
    pub(super) fn stmts_may_move_cursor(&self, stmts: &[V2Stmt]) -> bool {
        let mut ops = ExplicitStackOps {
            assignments: true,
            raw_writes: true,
            ..Default::default()
        };
        ops.in_stmts(stmts, self.env, &self.owner_module, self.in_object_scope)
            || super::specialize::stmts_any(stmts, &|s| {
                super::specialize::stmt_exprs(s)
                    .into_iter()
                    .any(|e| self.names_cursor_alias(e))
            })
    }

    /// The `stack.*` cell `lval` stores into, if it is one (not `stack_obj` itself): a cell the
    /// cursor selects when the store runs.
    pub(super) fn stack_cell_store(lval: &LValue) -> Option<&str> {
        match lval {
            LValue::Direct { air, .. } if air != "stack_obj" && reads_stack_obj(air) => Some(air),
            _ => None,
        }
    }

    /// Whether `e` names a `&mut` parameter bound to `stack_obj` itself: a helper it is passed
    /// to (or one `e` calls with it) may write through it, which moves the cursor where no
    /// scan of that helper's body can see it. A diverging branch (`V2Expr::Block`) is not
    /// looked into: a call that runs one never returns to store anything.
    pub(super) fn names_cursor_alias(&self, e: &V2Expr) -> bool {
        let mut found = false;
        crate::v2::specialize::visit_expr(e, &mut |x| {
            if let V2Expr::Ident(_, name) = x
                && matches!(
                    self.lookup_var(name),
                    Some(Binding::MutRef { target: LValue::Direct { air, .. } }) if air == "stack_obj"
                )
            {
                found = true;
            }
        });
        found
    }

    /// Whether inlining `decl` (declared in `module`) can write a caller's frame word without
    /// naming it: it, or a helper it calls (transitively), runs a `raw { }` block.
    pub(super) fn helper_may_write_frame_words(
        &self,
        decl: &FnDecl,
        module: &str,
        allow_local: bool,
        depth: usize,
    ) -> bool {
        if depth > 32
            || super::specialize::stmts_any(&decl.body, &|s| matches!(s, V2Stmt::RawAir { .. }))
        {
            return true;
        }
        let mut callees = Vec::new();
        collect_callee_names(&decl.body, &mut callees);
        callees.iter().any(|name| {
            self.env
                .lookup_fn(module, name, allow_local)
                .is_some_and(|(m, d, l)| self.helper_may_write_frame_words(&d, &m, l, depth + 1))
        })
    }

    /// Whether evaluating `expr` in this scope calls a helper that may write frame words (see
    /// [`Self::helper_may_write_frame_words`]).
    pub(super) fn expr_may_write_frame_words(&self, expr: &V2Expr, depth: usize) -> bool {
        let mut callees = Vec::new();
        super::specialize::visit_expr(expr, &mut |e| match e {
            V2Expr::Call { callee, .. } => {
                if let V2Expr::Ident(_, name) = callee.as_ref() {
                    callees.push(name.clone());
                }
            }
            V2Expr::MethodCall {
                receiver, method, ..
            } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                && !is_self_builtin_method(method) =>
            {
                callees.push(method.clone());
            }
            _ => {}
        });
        callees.iter().any(|name| {
            self.env
                .lookup_fn(&self.owner_module, name, self.in_object_scope)
                .is_some_and(|(m, d, l)| self.helper_may_write_frame_words(&d, &m, l, depth + 1))
        })
    }

    /// Whether `param` of `decl` (an `Object`) takes a bare `stack_obj` argument (or the stack
    /// object's neighbor record, `stack_obj.neighbor`) by name: the helper's body then reads the
    /// cursor itself, as the caller would spelling it out, instead of a snapshot of it. A
    /// neighbor record is no object a snapshot could hold, so it is taken only this way, and
    /// only by a body whose every use of the parameter reads a neighbor word (`who.age`). Only
    /// when that is the same object at every read: the body neither
    /// assigns, borrows nor rebinds the parameter, runs no `raw { }` code or closure, and
    /// nothing the call runs (the body, an omitted default, any argument) may move the cursor.
    #[allow(clippy::too_many_arguments)]
    fn binds_cursor_by_name(
        &self,
        module: &str,
        allow_local: bool,
        decl: &FnDecl,
        param: &crate::v2::ast::FnParam,
        arg: &V2Expr,
        args: &[&V2Expr],
        supplied: &[bool],
    ) -> bool {
        // Only for a `std` helper, whose body reads engine words: a user's helper keeps its own
        // name resolution (a parameter named like a BCON table, a borrowed field).
        if !module.starts_with("std::")
            || param.ty != V2Type::Object
            || param.is_const
            || !(is_stack_obj(arg) || neighbor_of_stack_obj(arg).is_some())
            || self.lookup_var("stack_obj").is_some()
        {
            return false;
        }
        if neighbor_of_stack_obj(arg).is_some()
            && !uses_only_neighbor_words(&decl.body, param.name.as_str())
        {
            return false;
        }
        let active = self.local_writing_builtins_in(module, allow_local);
        let name = param.name.as_str();
        let rebinds_or_opaque = |s: &V2Stmt| match s {
            V2Stmt::RawAir { .. } => true,
            V2Stmt::Let { tuple: Some(_), .. }
            | V2Stmt::LetUninit { .. }
            | V2Stmt::LetSome { .. }
            | V2Stmt::IfLetSome { .. }
            | V2Stmt::ForEach { .. } => s.binds(name),
            _ => super::specialize::stmt_exprs(s).into_iter().any(|e| {
                let mut closure = false;
                super::specialize::visit_expr(e, &mut |x| {
                    closure |= matches!(x, V2Expr::Closure { .. });
                });
                closure
            }),
        };
        if stmts_mutate_or_borrow_ident_in(&decl.body, name, &active)
            || super::specialize::stmts_any(&decl.body, &rebinds_or_opaque)
        {
            return false;
        }
        // The body as it would run: its reads of the parameter are reads of the cursor, which
        // (unlike a snapshot's) do not move it.
        let mut renamed = decl.clone();
        let pair = [(param.name.clone(), arg.clone())];
        super::specialize::subst_stmts(&mut renamed.body, &pair).is_ok()
            && !self.call_may_retarget_cursor(module, allow_local, &renamed, args, supplied)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn bind_helper_arg(
        &mut self,
        fn_mod: &str,
        is_local_fn: bool,
        fn_decl: &FnDecl,
        param: &crate::v2::ast::FnParam,
        arg_expr: &V2Expr,
        arg_span: Span,
        call_args: &[&V2Expr],
        supplied: &[bool],
    ) -> Result<Binding> {
        if !param.is_const {
            return self.bind_helper_arg_value(
                fn_mod,
                is_local_fn,
                fn_decl,
                param,
                arg_expr,
                arg_span,
                call_args,
                supplied,
            );
        }
        let active = self.local_writing_builtins_in(fn_mod, is_local_fn);
        if stmts_mutate_or_borrow_ident_in(&fn_decl.body, &param.name, &active) {
            return Err(Error::at(
                param.span,
                format!(
                    "const parameter '{}' cannot be assigned or borrowed",
                    param.name
                ),
            ));
        }
        let binding = self.bind_helper_arg_value(
            fn_mod,
            is_local_fn,
            fn_decl,
            param,
            arg_expr,
            arg_span,
            call_args,
            supplied,
        )?;
        match binding {
            // A tunable `param` binds as its BCON read: still a run-time value.
            Binding::ConstI16 { ref air, .. } if air.parse::<i16>().is_ok() => Ok(binding),
            Binding::ConstBool(_) | Binding::ConstEnum { .. } | Binding::ConstBitflag { .. } => {
                Ok(binding)
            }
            _ => Err(Error::at(
                arg_span,
                format!(
                    "const parameter '{}' of '{}' needs a compile-time constant argument",
                    param.name, fn_decl.name
                ),
            )),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn bind_helper_arg_value(
        &mut self,
        fn_mod: &str,
        is_local_fn: bool,
        fn_decl: &FnDecl,
        param: &crate::v2::ast::FnParam,
        arg_expr: &V2Expr,
        arg_span: Span,
        call_args: &[&V2Expr],
        supplied: &[bool],
    ) -> Result<Binding> {
        let active = self.local_writing_builtins_in(fn_mod, is_local_fn);
        let read_only = !stmts_mutate_or_borrow_ident_in(&fn_decl.body, &param.name, &active);
        // A caller local passed by value needs no `__arg_*` copy when nothing can change it
        // while the helper runs: the helper never mutates or borrows the parameter, and no
        // argument of this call borrows the local (`&mut x`, or a local-writing builtin). An
        // `#[slot]` local lives in an explicit frame word, which helper raw code can write as
        // `local[N]`, so it is always copied. So is any local when the helper, or a helper an
        // argument calls, runs raw code (directly or through the helpers it calls): raw code
        // can write any frame word by number or by its `.air` name.
        let frame_writer = self.helper_may_write_frame_words(fn_decl, fn_mod, is_local_fn, 0)
            || call_args
                .iter()
                .any(|a| self.expr_may_write_frame_words(a, 0));
        let elide_local = match arg_expr {
            _ if frame_writer => None,
            V2Expr::Ident(_, n)
                if !matches!(param.ty, V2Type::MutRef(_))
                    && read_only
                    && !call_args
                        .iter()
                        .any(|a| expr_borrows_ident_in(a, n, LOCAL_WRITING_BUILTINS)) =>
            {
                match self.lookup_var(n) {
                    Some(Binding::Local { air_name, .. })
                        if !air_name.starts_with("__slot")
                            && !call_args.iter().any(|e| {
                            matches!(e, V2Expr::Ident(_, name)
                                if matches!(self.lookup_var(name), Some(Binding::MutRef { target: LValue::Direct { air, .. } }) if air == air_name))
                        }) => Some(air_name.clone()),
                    _ => None,
                }
            }
            _ => None,
        };
        let arg_local = |c: &mut Self, air: String| -> String {
            if elide_local.as_deref() == Some(air.as_str()) {
                return air;
            }
            let loc = c.fresh(&format!("arg_{}", param.name));
            c.emit_let(&loc, &air);
            loc
        };
        let bind_operand = |c: &mut Self, air: String, ty: ValueType| {
            if read_only && c.can_forward_helper_cell(&air, fn_decl, call_args) {
                Binding::Operand {
                    air,
                    ty,
                    temp_counter: false,
                }
            } else {
                Binding::Local {
                    air_name: arg_local(c, air),
                    ty,
                }
            }
        };
        let binding = match &param.ty {
            V2Type::I16 => {
                if read_only
                    && let Some((const_air, const_val)) =
                        self.try_const_i16_air_operand(arg_expr)?
                {
                    Binding::ConstI16 {
                        air: const_air,
                        value: const_val,
                    }
                } else {
                    let (air, ty) = self.lower_value_expr(arg_expr)?;
                    if !types_compatible_for_assign(&ValueType::I16, &ty) {
                        return Err(Error::at(
                            arg_span,
                            format!(
                                "parameter '{}' expects i16, found '{}'",
                                param.name,
                                self.env.display_value_type(&ty)
                            ),
                        ));
                    }
                    bind_operand(self, air, ValueType::I16)
                }
            }
            V2Type::Bool => {
                if read_only && let Some(const_b) = self.try_const_bool_arg(arg_expr) {
                    Binding::ConstBool(const_b)
                } else {
                    let (air, ty) = self.lower_value_expr(arg_expr)?;
                    if ty != ValueType::Bool {
                        return Err(Error::at(
                            arg_span,
                            format!("parameter '{}' expects bool", param.name),
                        ));
                    }
                    bind_operand(self, air, ValueType::Bool)
                }
            }
            V2Type::ObjectId => {
                let aliases_self = self.expr_may_alias_self(arg_expr);
                let restores_self = self.expr_restores_self_cursor(arg_expr);
                let (air, ty) = self.lower_value_expr(arg_expr)?;
                let is_null_zero = matches!(arg_expr, V2Expr::Int(_, 0));
                if !ty.is_object_handle() && !is_null_zero {
                    return Err(Error::at(
                        arg_span,
                        format!(
                            "parameter '{}' expects ObjectId (or 0), found '{}' (convert numeric temps explicitly via 'let id: ObjectId = ...;')",
                            param.name,
                            self.env.display_value_type(&ty)
                        ),
                    ));
                }
                let loc = arg_local(self, air);
                if aliases_self {
                    self.record_self_alias(&loc);
                }
                if restores_self {
                    self.saved_self_locals.insert(loc.clone());
                }
                Binding::Local {
                    air_name: loc,
                    ty: ValueType::ObjectId,
                }
            }
            V2Type::Named(_) => {
                let expected =
                    self.env
                        .resolve_value_type(&param.ty, fn_mod, is_local_fn, param.span)?;
                if read_only {
                    if let ValueType::Bitflags(ref bf_key) = expected
                        && let Some((mask, single_bit)) =
                            self.try_eval_const_bitflag(arg_expr, bf_key)?
                    {
                        return Ok(Binding::ConstBitflag {
                            key: bf_key.clone(),
                            mask,
                            single_bit,
                        });
                    }
                    if let ValueType::Enum(ref e_key) = expected
                        && let Some(val) = self.try_eval_const_enum(arg_expr, e_key)?
                    {
                        return Ok(Binding::ConstEnum {
                            key: e_key.clone(),
                            value: val,
                        });
                    }
                }
                let aliases_self =
                    expected.is_object_handle() && self.expr_may_alias_self(arg_expr);
                let restores_self =
                    expected.is_object_handle() && self.expr_restores_self_cursor(arg_expr);
                let (air, ty) = self.lower_value_expr(arg_expr)?;
                if !types_compatible_for_assign(&expected, &ty) {
                    return Err(Error::at(
                        arg_span,
                        format!(
                            "parameter '{}' expects '{}', found '{}'",
                            param.name,
                            self.env.display_value_type(&expected),
                            self.env.display_value_type(&ty)
                        ),
                    ));
                }
                let loc = arg_local(self, air);
                if aliases_self {
                    self.record_self_alias(&loc);
                }
                if restores_self {
                    self.saved_self_locals.insert(loc.clone());
                }
                Binding::Local {
                    air_name: loc,
                    ty: expected,
                }
            }
            // Only a helper's return is spelled `Option<T>` (the parser takes it nowhere else).
            V2Type::Option(_) => {
                return Err(Error::at(
                    param.span,
                    format!("parameter '{}' cannot take an 'Option'", param.name),
                ));
            }
            V2Type::MutRef(inner) => {
                let mut lval = match arg_expr {
                    V2Expr::MutRef { inner: place, .. } => {
                        self.reject_read_only_sim_slot(place)?;
                        self.resolve_borrowed_lvalue(place)?
                    }
                    V2Expr::Ident(_, pname) => match self.lookup_var(pname).cloned() {
                        Some(Binding::MutRef { target }) => target,
                        _ => {
                            return Err(Error::at(
                                arg_span,
                                format!(
                                    "parameter '{}' expects '&mut {}'",
                                    param.name,
                                    inner.display_name()
                                ),
                            ));
                        }
                    },
                    _ => {
                        return Err(Error::at(
                            arg_span,
                            format!(
                                "parameter '{}' expects '&mut {}'",
                                param.name,
                                inner.display_name()
                            ),
                        ));
                    }
                };
                let expected_inner =
                    self.env
                        .resolve_value_type(inner, fn_mod, is_local_fn, param.span)?;
                // `&mut i16` takes a lenient engine word's cell, seen as the `i16` it holds.
                if expected_inner == ValueType::I16 && is_engine_word(lval.value_type()) {
                    lval.set_value_type(ValueType::I16);
                }
                if lval.value_type() != &expected_inner {
                    return Err(Error::at(
                        arg_span,
                        format!(
                            "type mismatch for '&mut {}' parameter '{}' (found '{}')",
                            self.env.display_value_type(&expected_inner),
                            param.name,
                            self.env.display_value_type(lval.value_type())
                        ),
                    ));
                }
                // Snapshot foreign object handle so later reassignment of caller local cannot alias.
                match &mut lval {
                    LValue::ForeignAttr { obj_air, .. } | LValue::ForeignCell { obj_air, .. } => {
                        let snap = self.fresh(&format!("ref_obj_{}", param.name));
                        self.emit_let(&snap, &*obj_air);
                        *obj_air = snap;
                    }
                    LValue::Direct { .. } => {}
                }
                // A borrowed cell of the stack object (`&mut stack_obj.person[i]`, or a Sim
                // tree's `&mut self.n`) names the object the cursor holds at the call. When the
                // helper, its defaults or another argument may retarget the cursor first, the
                // reference goes through a snapshot of it, as a foreign handle's cell does.
                if let LValue::Direct { air, ty } = &lval
                    && air != "stack_obj"
                    && reads_stack_obj(air)
                    && self.call_may_retarget_cursor(
                        fn_mod,
                        is_local_fn,
                        fn_decl,
                        call_args,
                        supplied,
                    )
                {
                    let snap = self.fresh(&format!("ref_obj_{}", param.name));
                    self.emit_let(&snap, "stack_obj");
                    self.stack_cell_refs.push(snap.clone());
                    lval = LValue::ForeignCell {
                        obj_air: snap,
                        cell: air.clone(),
                        setup: None,
                        ty: ty.clone(),
                    };
                }
                // Likewise a run-time dynamic-sprite index: the reference names the cell chosen
                // at the call, even if the helper reassigns the caller's index variable.
                if let LValue::ForeignCell {
                    setup: Some(setup), ..
                } = &mut lval
                    && !setup.is_int()
                {
                    let snap = self.fresh(&format!("ref_idx_{}", param.name));
                    self.emit_let(&snap, setup.clone());
                    *setup = mir::Opnd::of(&snap);
                }
                Binding::MutRef { target: lval }
            }
            V2Type::Sim => {
                let V2Expr::Ident(ispan, ident) = arg_expr else {
                    return Err(Error::at(
                        arg_span,
                        format!("parameter '{}' expects Sim handle", param.name),
                    ));
                };
                if !self.is_sim_ident(ident) {
                    return Err(Error::at(
                        *ispan,
                        format!(
                            "expected Sim handle for parameter '{}', found '{ident}'",
                            param.name
                        ),
                    ));
                }
                Binding::SimHandle
            }
            V2Type::Object => {
                // A `std` helper reads the engine's words through its handle. On `self` it reads
                // a copy, as `self.<field>` names the object's states (`state age: i16`) and not
                // the person words; on the running Sim it reads in place where each word it reads
                // means on a Sim what it means on an object. A user's helper keeps `self` in
                // place and never takes the Sim in place (its own names, such as a parameter
                // named like a BCON table, resolve as they always have).
                let std_fn = fn_mod.starts_with("std::");
                let fields = param_field_reads(&fn_decl.body, &param.name);
                if let V2Expr::Ident(ispan, ident) = arg_expr
                    && self.is_self_ident(ident)
                    && !std_fn
                {
                    self.check_self_readable(ident, *ispan)?;
                    Binding::SelfHandle
                } else if let V2Expr::Ident(_, ident) = arg_expr
                    && std_fn
                    && self.is_my_ident(ident)
                    && fields
                        .as_ref()
                        .is_some_and(|f| f.iter().all(|f| sim_reads_like_object(f)))
                    && !stmts_mutate_or_borrow_ident_in(
                        &fn_decl.body,
                        &param.name,
                        &self.local_writing_builtins_in(fn_mod, is_local_fn),
                    )
                {
                    // The running Sim (`me` where it is one, or a Sim handle): one object for
                    // the whole frame, so the helper names it as the caller does (`my.` cells),
                    // where every field the body reads means on a Sim what it means on an object.
                    Binding::SimHandle
                } else {
                    let (air, ty) = self.lower_value_expr(arg_expr)?;
                    if !ty.is_object_handle() {
                        return Err(Error::at(
                            arg_span,
                            format!(
                                "parameter '{}' expects 'self' or ObjectId, found '{}'",
                                param.name,
                                self.env.display_value_type(&ty)
                            ),
                        ));
                    }
                    let aliases_self = self.expr_may_alias_self(arg_expr);
                    let loc = self.fresh(&format!("obj_{}", param.name));
                    self.emit_let(&loc, &air);
                    if aliases_self {
                        self.self_alias_locals.insert(loc.clone());
                    }
                    Binding::ForeignObject { air_name: loc }
                }
            }
            V2Type::Motive => {
                let m = self.resolve_motive_expr(arg_expr)?;
                Binding::Motive(m)
            }
            V2Type::Skill => {
                let sk = self.resolve_skill_expr(arg_expr)?;
                Binding::Skill(sk)
            }
            V2Type::Sound => {
                let sid = self.resolve_sound_expr(arg_expr)?;
                Binding::Sound(sid)
            }
            V2Type::Slot => {
                let slot_idx = self.resolve_slot_expr(arg_expr)?;
                Binding::Slot(slot_idx)
            }
            V2Type::Guid => Binding::Guid(self.resolve_guid_expr(arg_expr)?),
        };
        Ok(binding)
    }

    /// Resolves the same direct helper calls as value lowering. A tree and the
    /// pre-existing builtins with priority over helpers keep their usual paths.
    pub(super) fn direct_helper<'e>(
        &self,
        expr: &'e V2Expr,
    ) -> Result<Option<InlineHelperCall<'e>>> {
        match expr {
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } => {
                let V2Expr::Ident(_, name) = callee.as_ref() else {
                    return Ok(None);
                };
                if !type_args.is_empty()
                    || self.resolve_callable(callee, *span)?.is_some()
                    || matches!(
                        name.as_str(),
                        "random"
                            | "can_afford"
                            | "debit_funds"
                            | "credit_funds"
                            | "find_best_object"
                    )
                {
                    return Ok(None);
                }
                Ok(self
                    .env
                    .lookup_fn(&self.owner_module, name, self.in_object_scope)
                    .map(|(module, decl, local)| {
                        (module, decl, local, args.as_slice(), *span, false)
                    }))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if type_args.is_empty() && self.is_self_receiver_expr(receiver) => {
                if self.resolve_self_callable(method, *span)?.is_some()
                    || is_self_builtin_method(method)
                {
                    return Ok(None);
                }
                Ok(self
                    .env
                    .lookup_fn(&self.owner_module, method, self.in_object_scope)
                    .map(|(module, decl, local)| {
                        (module, decl, local, args.as_slice(), *span, true)
                    }))
            }
            _ => Ok(None),
        }
    }

    pub(super) fn try_lower_inline_into(
        &mut self,
        expr: &V2Expr,
        dest: &str,
    ) -> Result<Option<ValueType>> {
        if self.enclosing_cancel_flag().is_some() {
            return Ok(None);
        }
        let Some((module, decl, local, args, span, via_self)) = self.direct_helper(expr)? else {
            return Ok(None);
        };
        // Into mode stores the result in `dest` at the helper's `return`, before its
        // `on_drop` glue runs, and an `#[slot]` word is visible to raw code by number: either
        // could observe the early store, so those keep the general path (store after the
        // helper finishes).
        if decl.return_type.is_none()
            || dest.starts_with("__slot")
            || super::specialize::stmts_any(&decl.body, &|s| {
                matches!(
                    s,
                    V2Stmt::Guard {
                        init: GuardInit::OnDrop { .. },
                        ..
                    }
                )
            })
        {
            return Ok(None);
        }
        Ok(self
            .inline_helper_call_mode(
                &module,
                &decl,
                local,
                args,
                span,
                InlineCallMode::Into(dest),
                via_self,
            )?
            .map(|(_, ty)| ty))
    }

    /// A caller arm is lowered in the caller's lexical and cleanup scopes. Hoist its
    /// declarations once so that copies on multiple exits share the same frame slots.
    pub(super) fn capture_inline_arm(
        &mut self,
        body: &[V2Stmt],
        declarations: &mut Vec<Inst>,
    ) -> Result<Vec<Event>> {
        let start = self.em.mark();
        let result = self.lower_block(body);
        let arm = self.em.split_off(start);
        result?;
        Ok(arm
            .into_iter()
            .filter_map(|event| {
                let Event::Inst(inst) = &event else {
                    return Some(event);
                };
                let Some((decl, init)) = inst.split_let() else {
                    return Some(event);
                };
                declarations.push(decl);
                init.map(Event::Inst)
            })
            .collect())
    }

    pub(super) fn try_lower_inline_branch(
        &mut self,
        cond: &V2Expr,
        then_body: &[V2Stmt],
        else_body: &[V2Stmt],
        terminal: bool,
    ) -> Result<bool> {
        let cond = cond.without_unsafe();
        // A synthetic loop cannot host caller arms that jump to an enclosing loop.
        // An enclosing inline return also uses a relative break target.
        if self.active_inline_fn.is_some()
            || self.enclosing_cancel_flag().is_some()
            || self.keep_layout
            || self.pin_span.is_some()
            || stmts_exit_loop(then_body)
            || stmts_exit_loop(else_body)
        {
            return Ok(false);
        }
        let (call, negated) = match cond {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => (inner.as_ref(), true),
            _ => (cond, false),
        };
        let Some((module, decl, local, args, span, via_self)) = self.direct_helper(call)? else {
            return Ok(false);
        };
        // A helper's cleanup (a guard's drop glue) runs after its `return` routes the
        // branch, so the caller's arm would see the cleanup's last result rather than the
        // condition's (which a primitive such as `gosub_found_action` reads): the general path
        // tests a flag after it.
        if !self.helper_returns_condition(&module, &decl, local)
            || stmts_return_through_loop(&decl.body)
            || (matches!(decl.return_type, Some(V2Type::Option(_)))
                && stmts_question_mark_through_loop(&decl.body))
            || super::specialize::stmts_any(&decl.body, &|s| {
                // Every statement that registers a cleanup (`CleanupAction`).
                matches!(s, V2Stmt::Guard { .. })
            })
        {
            return Ok(false);
        }

        // Check a trial emission for raw code, pinned slots and calls that depend on the
        // layout of adjacent nodes. These need the ordinary single-copy branch lowering.
        // The arms are captured before the condition's helper is lowered: a raw cursor write
        // in the helper must already count for them.
        self.note_loop_raw_cursor(Some(cond), &[]);
        let prefix = self.em.take();
        let mut trial = self.clone();
        self.em.set(prefix);
        let strings = self.env.dialog_strings.borrow().clone();
        let mut declarations = Vec::new();
        let before_stack_self = trial.stack_obj_may_be_self;
        let before_cursor_moved = trial.cursor_moved_here;
        let then_air = trial.capture_inline_arm(then_body, &mut declarations)?;
        let after_then_stack_self = trial.stack_obj_may_be_self;
        let after_then_cursor_moved = trial.cursor_moved_here;
        trial.stack_obj_may_be_self = before_stack_self;
        trial.cursor_moved_here = before_cursor_moved;
        let else_air = trial.capture_inline_arm(else_body, &mut declarations)?;
        let after_else_stack_self = trial.stack_obj_may_be_self;
        let after_else_cursor_moved = trial.cursor_moved_here;
        trial.stack_obj_may_be_self = after_then_stack_self || after_else_stack_self;
        trial.cursor_moved_here = after_then_cursor_moved || after_else_cursor_moved;
        // Raw code keeps the single-copy lowering: copying it to each return site could push a
        // tree past the node limit its author counted with one copy.
        if trial.raw_blocks != self.raw_blocks {
            *self.env.dialog_strings.borrow_mut() = strings;
            return Ok(false);
        }
        let (on_true, on_false) = if negated {
            (else_air, then_air)
        } else {
            (then_air, else_air)
        };
        let arms = Rc::new(InlineBranchArms {
            on_true,
            on_false,
            terminal,
        });
        if !trial.keep_layout && trial.pin_span.is_none() {
            trial.inline_helper_call_mode(
                &module,
                &decl,
                local,
                args,
                span,
                InlineCallMode::Branch(arms),
                via_self,
            )?;
        }
        if trial.keep_layout || trial.pin_span.is_some() {
            *self.env.dialog_strings.borrow_mut() = strings;
            return Ok(false);
        }
        for decl in declarations {
            trial.emit(decl);
        }
        self.em.append(trial.em.take());
        trial.em.set(self.em.take());
        *self = trial;
        Ok(true)
    }

    pub(super) fn inline_helper_call(
        &mut self,
        fn_mod: &str,
        fn_decl: &FnDecl,
        is_local_fn: bool,
        args: &[CallArg],
        call_span: Span,
        via_self: bool,
    ) -> Result<Option<(String, ValueType)>> {
        let mode = InlineCallMode::Materialize;
        let inlined = self.inline_helper_call_mode(
            fn_mod,
            fn_decl,
            is_local_fn,
            args,
            call_span,
            mode,
            via_self,
        )?;
        Ok(inlined.map(|(value, ty)| match value {
            Inlined::Value(value) => (value, ty),
            Inlined::Test(_) => unreachable!("only a tail-condition inline yields a test"),
        }))
    }

    /// An inline Result uses the same true/false edges as bool. `panic!()` still exits the
    /// enclosing BHAV, as it does in other helpers.
    /// Preserve the meaning of existing user-defined types named Result.
    pub(super) fn helper_returns_condition(
        &self,
        module: &str,
        decl: &FnDecl,
        is_local: bool,
    ) -> bool {
        match decl.return_type.as_ref() {
            // A `-> Option<T>` helper is a `bool` one whose `Some` also stores its value.
            Some(V2Type::Bool | V2Type::Option(_)) => true,
            Some(V2Type::Named(name)) if name == "Result" => {
                self.env.lookup_named_type(module, name, is_local).is_none()
            }
            _ => false,
        }
    }

    /// Whether a bool or Result helper ends in one `return <cond>;`, which
    /// inlines as a branch condition without the return-flag loop wrapper.
    pub(super) fn has_single_inline_tail_return(&self, fn_decl: &FnDecl) -> bool {
        let Some((
            V2Stmt::Return {
                value: Some(tail),
                bare_error,
                ..
            },
            prefix,
        )) = fn_decl.body.split_last()
        else {
            return false;
        };
        // A tail testing an `Option` (`self.pick(..).is_some()`) is a statement's: that
        // lowering rewrites the adapter and checks for a bare `Option` helper call.
        if self.any_option_helper && self.env.mentions_option_call(tail) {
            return false;
        }
        // `return error;` (a binding named `error`) keeps the lowering it had when it parsed
        // as the error exit, which was never a tail return. An `Option` helper's `Some` stores
        // its value, so its tail is a statement too.
        if *bare_error || matches!(fn_decl.return_type, Some(V2Type::Option(_))) {
            return false;
        }
        // (An `on_drop` guard's scope runs to its block's end, so it is never in `prefix`.)
        !stmts_have_return(prefix)
            && (prefix.is_empty() || self.in_glue() || self.enclosing_cancel_flag().is_none())
    }

    /// Inlines a helper; with `TailCondition` (only for [`Self::has_single_inline_tail_return`]
    /// helpers) the prefix is emitted and the returned operand is the tail condition's `.air`
    /// text, to be used directly as the caller's branch condition.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn inline_helper_call_mode(
        &mut self,
        fn_mod: &str,
        fn_decl: &FnDecl,
        is_local_fn: bool,
        args: &[CallArg],
        call_span: Span,
        mode: InlineCallMode<'_>,
        via_self: bool,
    ) -> Result<Option<(Inlined, ValueType)>> {
        // Taken before the arguments run, so an `Option` helper called in one cannot take it;
        // only an `Option` helper takes it.
        let pending_option_slot = if matches!(fn_decl.return_type, Some(V2Type::Option(_))) {
            self.pending_option_slot.take()
        } else {
            None
        };
        self.check_receiver_call(&fn_decl.name, fn_decl.receiver, via_self, call_span)?;
        let fqn = format!(
            "{}::{fn_mod}::{}",
            if is_local_fn { "local" } else { "mod" },
            fn_decl.name
        );
        if let Some(pos) = self.inline_call_stack.iter().position(|n| n == &fqn) {
            let mut chain: Vec<&str> = self.inline_call_stack[pos..]
                .iter()
                .map(String::as_str)
                .collect();
            chain.push(&fqn);
            return Err(Error::at(
                call_span,
                format!(
                    "recursive function call cycle detected: {}",
                    chain.join(" -> ")
                ),
            ));
        }
        if self.inline_call_stack.len() >= MAX_INLINE_DEPTH {
            return Err(Error::at(
                call_span,
                format!("helper function nesting exceeds maximum depth {MAX_INLINE_DEPTH}"),
            ));
        }
        self.inline_expansions += 1;
        if self.inline_expansions > MAX_INLINE_EXPANSIONS {
            return Err(Error::at(
                call_span,
                format!("helper function expansion budget ({MAX_INLINE_EXPANSIONS}) exceeded"),
            ));
        }

        // Resolve positional arguments against `fn_decl.params` (supporting trailing defaults).
        if args.len() > fn_decl.params.len() {
            return Err(Error::at(
                call_span,
                format!(
                    "function '{}' expects at most {} argument(s), found {}",
                    fn_decl.name,
                    fn_decl.params.len(),
                    args.len()
                ),
            ));
        }
        let mut supplied = vec![false; fn_decl.params.len()];
        let mut call_order: Vec<(usize, &CallArg)> = Vec::with_capacity(args.len());
        for (idx, arg) in args.iter().enumerate() {
            supplied[idx] = true;
            call_order.push((idx, arg));
        }
        for (i, param) in fn_decl.params.iter().enumerate() {
            if !supplied[i] && param.default.is_none() {
                return Err(Error::at(
                    call_span,
                    format!(
                        "missing required argument '{}' in call to '{}'",
                        param.name, fn_decl.name
                    ),
                ));
            }
        }

        // Evaluate caller-supplied arguments in call-site order BEFORE registering `fqn` on
        // `inline_call_stack` (so finite explicit nesting like `f(f(1))` succeeds).
        let mut bound_params: BTreeMap<String, Binding> = BTreeMap::new();
        let arg_values: Vec<&V2Expr> = args.iter().map(|a| &a.value).collect();
        let mut by_name: Vec<(String, V2Expr)> = Vec::new();
        for (param_idx, arg) in call_order {
            let param = &fn_decl.params[param_idx];
            if self.binds_cursor_by_name(
                fn_mod,
                is_local_fn,
                fn_decl,
                param,
                &arg.value,
                &arg_values,
                &supplied,
            ) {
                by_name.push((param.name.clone(), arg.value.clone()));
                continue;
            }
            let binding = self.bind_helper_arg(
                fn_mod,
                is_local_fn,
                fn_decl,
                param,
                &arg.value,
                arg.span,
                &arg_values,
                &supplied,
            )?;
            bound_params.insert(param.name.clone(), binding);
        }

        // A parameter taken by name is its argument throughout the body.
        let renamed;
        let fn_decl = if by_name.is_empty() {
            fn_decl
        } else {
            let mut decl = fn_decl.clone();
            super::specialize::subst_stmts(&mut decl.body, &by_name)?;
            renamed = decl;
            &renamed
        };

        // Register `fqn` on `inline_call_stack` BEFORE evaluating omitted default expressions
        // so recursive default parameters (e.g. `fn f(x: i16 = f())`) trigger cycle/depth detection.
        self.inline_call_sites
            .truncate(self.inline_call_stack.len());
        self.inline_call_sites
            .push((call_span.line, call_span.column));
        self.inline_call_stack.push(fqn);

        // Evaluate omitted defaulted parameters hygienically in the callee's module/object scope
        // (never capturing caller local variables or caller `run(actor)` Sim bindings).
        if supplied.iter().any(|&s| !s) {
            let prev_vars = std::mem::replace(&mut self.var_scopes, vec![BTreeMap::new()]);
            let prev_in_obj = self.in_object_scope;
            let prev_self_recv = self.self_receiver;
            let prev_ro = self.readonly_self_context;
            let prev_fn_label = if is_local_fn {
                std::mem::replace(
                    &mut self.current_fn_label,
                    format!("method '{}'", fn_decl.name),
                )
            } else {
                self.current_fn_label.clone()
            };
            self.in_object_scope = is_local_fn;
            self.self_receiver = if is_local_fn {
                fn_decl.receiver
            } else {
                prev_self_recv
            };
            self.readonly_self_context =
                prev_ro || (is_local_fn && fn_decl.receiver == SelfReceiver::Ref);
            let default_res = self.with_owner_module(fn_mod, |c| {
                for (i, param) in fn_decl.params.iter().enumerate() {
                    if !supplied[i] {
                        let def_expr = param
                            .default
                            .as_ref()
                            .expect("missing required args rejected above");
                        // The default is read in the caller's frame, as an argument is.
                        c.reject_ambient_param_exprs(&[def_expr])?;
                        c.check_with_temps_callee_exprs(&[def_expr])?;
                        let binding = c.bind_helper_arg(
                            fn_mod,
                            is_local_fn,
                            fn_decl,
                            param,
                            def_expr,
                            param.span,
                            &[],
                            &supplied,
                        )?;
                        bound_params.insert(param.name.clone(), binding);
                    }
                }
                Ok(())
            });
            self.self_receiver = prev_self_recv;
            self.readonly_self_context = prev_ro;
            self.current_fn_label = prev_fn_label;
            self.in_object_scope = prev_in_obj;
            self.var_scopes = prev_vars;
            if let Err(e) = default_res {
                self.inline_call_stack.pop();
                return Err(e);
            }
        }

        let ret_kind = match &fn_decl.return_type {
            None => FnReturnKind::Void,
            Some(_) if self.helper_returns_condition(fn_mod, fn_decl, is_local_fn) => {
                FnReturnKind::Bool
            }
            Some(other) => {
                match self
                    .env
                    .resolve_value_type(other, fn_mod, is_local_fn, fn_decl.span)
                {
                    Ok(vty) => FnReturnKind::Value(vty),
                    Err(_) => {
                        self.inline_call_stack.pop();
                        return Err(Error::at(
                            fn_decl.span,
                            format!(
                                "helper function '{}' has unsupported return type '{}'",
                                fn_decl.name,
                                other.display_name()
                            ),
                        ));
                    }
                }
            }
        };
        if ret_kind != FnReturnKind::Void
            && !stmts_always_return(&fn_decl.body, self.env, fn_mod, is_local_fn)
        {
            self.inline_call_stack.pop();
            return Err(Error::at(
                fn_decl.span,
                format!(
                    "helper function '{}' declares '-> {}' but does not return on all control-flow paths",
                    fn_decl.name,
                    fn_decl
                        .return_type
                        .as_ref()
                        .expect("non-void has return_type")
                        .display_name()
                ),
            ));
        }

        let option_slot = match &fn_decl.return_type {
            Some(V2Type::Option(inner)) => {
                let ty = match self
                    .env
                    .resolve_value_type(inner, fn_mod, is_local_fn, fn_decl.span)
                {
                    Ok(ty) => ty,
                    Err(e) => {
                        self.inline_call_stack.pop();
                        return Err(e);
                    }
                };
                // A bare test (`if self.pick(..)`, `.is_some()`) keeps the value nowhere else.
                let slot = pending_option_slot.unwrap_or_else(|| {
                    let s = self.fresh("opt_some");
                    self.emit_decl(&s);
                    s
                });
                Some((slot, ty))
            }
            _ => None,
        };

        if matches!(mode, InlineCallMode::TailCondition) {
            let prev_vars = std::mem::replace(&mut self.var_scopes, vec![bound_params]);
            let prev_active_fn = self.active_inline_fn.take();
            let prev_in_obj = self.in_object_scope;
            let prev_self_recv = self.self_receiver;
            let prev_ro = self.readonly_self_context;
            let prev_fn_label = if is_local_fn {
                std::mem::replace(
                    &mut self.current_fn_label,
                    format!("method '{}'", fn_decl.name),
                )
            } else {
                self.current_fn_label.clone()
            };
            self.in_object_scope = is_local_fn;
            self.self_receiver = if is_local_fn {
                fn_decl.receiver
            } else {
                prev_self_recv
            };
            self.readonly_self_context =
                prev_ro || (is_local_fn && fn_decl.receiver == SelfReceiver::Ref);
            let res = self.with_owner_module(fn_mod, |c| {
                let Some((
                    V2Stmt::Return {
                        value: Some(tail), ..
                    },
                    prefix,
                )) = fn_decl.body.split_last()
                else {
                    unreachable!("checked by has_single_inline_tail_return");
                };
                c.push_scope(ScopeFrame {
                    cleanups: Vec::new(),
                    is_loop_body: false,
                    is_fn_root: true,
                    is_air_while: false,
                    owner_glue_id: c.current_glue_id,
                    cancel_flag: None,
                    restore_stack_on_break: false,
                    continue_step: None,
                    ..ScopeFrame::block()
                });
                let prev_next = c.next_ignores_last_result;
                c.next_ignores_last_result = c.expr_starts_with_infallible_test(tail);
                let prefix_res = c.lower_stmts(prefix);
                c.next_ignores_last_result = prev_next;
                let r = prefix_res.and_then(|()| {
                    // The tail is lowered as a test, not a statement (see `lower_stmt`).
                    c.check_with_temps_callee_exprs(&[tail])?;
                    if let Some(test) = c.try_lower_simple_air_cond(tail)? {
                        return Ok(test);
                    }
                    let cond = c.fresh("cond");
                    c.emit_let(&cond, mir::Opnd::Int(0));
                    c.emit_bool_into_local(tail, &cond)?;
                    Ok(mir::Cond::cmp(&cond, "!=", mir::Opnd::Int(0)))
                });
                let p = c.pop_scope_and_run_cleanups();
                let text = r?;
                p?;
                Ok(text)
            });
            self.self_receiver = prev_self_recv;
            self.readonly_self_context = prev_ro;
            self.current_fn_label = prev_fn_label;
            self.in_object_scope = prev_in_obj;
            self.active_inline_fn = prev_active_fn;
            self.var_scopes = prev_vars;
            self.inline_call_stack.pop();
            return Ok(Some((Inlined::Test(res?), ValueType::Bool)));
        }

        // In an `Option` helper, `?` returns `None` (`Self::option_try_returns_none`).
        let option_question_mark = option_slot.is_some() && stmts_have_question_mark(&fn_decl.body);
        let has_returns = stmts_have_return(&fn_decl.body) || option_question_mark;
        let has_enclosing_cancel = !self.in_glue()
            && self.enclosing_cancel_flag().is_some()
            && (fn_mod != "std::prelude" || stmts_may_cancel_or_call_helper(&fn_decl.body));
        let branch = matches!(&mode, InlineCallMode::Branch(_));
        let needs_wrapper = if let InlineCallMode::Branch(arms) = &mode {
            !arms.terminal && !self.has_single_inline_tail_return(fn_decl)
        } else {
            has_returns || has_enclosing_cancel
        };
        let ret_val_local = match &mode {
            InlineCallMode::Into(dest) => {
                // Keep later source-local names stable when the result slot is elided.
                self.next_id += 1;
                self.emit_decl(dest);
                Some((*dest).to_owned())
            }
            InlineCallMode::Materialize if ret_kind != FnReturnKind::Void => {
                let rv = self.fresh(&format!("ret_{}", fn_decl.name));
                self.emit_let(&rv, mir::Opnd::Int(0));
                Some(rv)
            }
            _ => None,
        };
        let ret_flag = if !branch && has_returns {
            let flag = self.fresh("fn_ret");
            if stmts_return_through_loop(&fn_decl.body)
                || (option_question_mark && stmts_question_mark_through_loop(&fn_decl.body))
            {
                self.emit_let(&flag, mir::Opnd::Int(0));
                Some(flag)
            } else {
                None
            }
        } else {
            None
        };
        let target = match mode {
            InlineCallMode::Branch(arms) => InlineReturnTarget::Branch {
                arms,
                break_after: needs_wrapper,
            },
            _ => ret_val_local
                .clone()
                .map_or(InlineReturnTarget::Void, InlineReturnTarget::Store),
        };

        let prev_vars = std::mem::replace(&mut self.var_scopes, vec![bound_params]);
        let prev_active_fn = self.active_inline_fn.take();
        let prev_in_obj = self.in_object_scope;
        let prev_self_recv = self.self_receiver;
        let prev_ro = self.readonly_self_context;
        let prev_fn_label = if is_local_fn {
            std::mem::replace(
                &mut self.current_fn_label,
                format!("method '{}'", fn_decl.name),
            )
        } else {
            self.current_fn_label.clone()
        };
        self.in_object_scope = is_local_fn;
        self.self_receiver = if is_local_fn {
            fn_decl.receiver
        } else {
            prev_self_recv
        };
        self.readonly_self_context =
            prev_ro || (is_local_fn && fn_decl.receiver == SelfReceiver::Ref);
        if has_returns {
            self.active_inline_fn = Some(ActiveInlineFn {
                ret_flag,
                target,
                ret_kind: ret_kind.clone(),
                option_slot,
                owner_glue_id: self.current_glue_id,
            });
        }

        let res = self.with_owner_module(fn_mod, |c| {
            if needs_wrapper {
                c.open_loop(None);
            }
            c.push_scope(ScopeFrame {
                is_fn_root: true,
                is_air_while: needs_wrapper,
                owner_glue_id: c.current_glue_id,
                ..ScopeFrame::block()
            });
            let prev_next = c.next_ignores_last_result;
            c.next_ignores_last_result = false;
            let r = c.lower_stmts(&fn_decl.body);
            c.next_ignores_last_result = prev_next;
            let p = c.pop_scope_and_run_cleanups();
            if needs_wrapper {
                c.emit(mir::Inst::brk(None));
                c.close();
            }
            r.and(p)
        });

        self.self_receiver = prev_self_recv;
        self.readonly_self_context = prev_ro;
        self.current_fn_label = prev_fn_label;
        self.in_object_scope = prev_in_obj;
        self.active_inline_fn = prev_active_fn;
        self.var_scopes = prev_vars;
        self.inline_call_stack.pop();
        res?;
        if needs_wrapper {
            self.emit_cancel_propagation(None)?;
        }
        Ok(ret_val_local.map(|rv| {
            let vty = match ret_kind {
                FnReturnKind::Bool => ValueType::Bool,
                FnReturnKind::Value(v) => v,
                FnReturnKind::Void => unreachable!("ret_val_local only set for non-void"),
            };
            (Inlined::Value(rv), vty)
        }))
    }

    /// The tail condition of a [`Self::has_single_inline_tail_return`] helper call, its prefix
    /// emitted: the caller's branch condition.
    pub(super) fn inline_tail_condition(
        &mut self,
        fn_mod: &str,
        fn_decl: &FnDecl,
        is_local_fn: bool,
        args: &[CallArg],
        call_span: Span,
        via_self: bool,
    ) -> Result<mir::Cond> {
        let mode = InlineCallMode::TailCondition;
        match self.inline_helper_call_mode(
            fn_mod,
            fn_decl,
            is_local_fn,
            args,
            call_span,
            mode,
            via_self,
        )? {
            Some((Inlined::Test(test), _)) => Ok(test),
            _ => unreachable!("a tail-condition inline yields its test"),
        }
    }
}

/// What an inlined helper call yields: its value's operand, or (`TailCondition`) its tail test.
pub(super) enum Inlined {
    Value(String),
    Test(mir::Cond),
}

fn stmts_may_cancel_or_call_helper(stmts: &[V2Stmt]) -> bool {
    super::specialize::stmts_any(stmts, &|s| {
        if matches!(
            s,
            V2Stmt::While {
                cancel_on_abort: true,
                ..
            } | V2Stmt::ForEach {
                cancel_on_abort: true,
                ..
            } | V2Stmt::RawAir { .. }
        ) {
            return true;
        }
        for e in super::specialize::stmt_exprs(s) {
            let mut found = false;
            super::specialize::visit_expr(e, &mut |sub| {
                if matches!(sub, V2Expr::Call { callee, .. } if matches!(callee.as_ref(), V2Expr::Ident(..)))
                    || matches!(sub, V2Expr::MethodCall { receiver, method, .. } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self") && !is_self_builtin_method(method))
                {
                    found = true;
                }
            });
            if found {
                return true;
            }
        }
        false
    })
}

fn collect_builder_args(expr: &V2Expr, out: &mut Vec<CallArg>) {
    match expr {
        V2Expr::MethodCall { receiver, args, .. } => {
            collect_builder_args(receiver, out);
            out.extend(args.iter().cloned());
        }
        V2Expr::Call { args, .. } => {
            out.extend(args.iter().cloned());
        }
        _ => {}
    }
}

fn rebuild_builder_args(expr: &V2Expr, iter: &mut std::vec::IntoIter<CallArg>) -> V2Expr {
    match expr {
        V2Expr::MethodCall {
            span,
            receiver,
            method,
            type_args,
            args,
        } => {
            let new_recv = rebuild_builder_args(receiver, iter);
            let new_args: Vec<CallArg> = iter.take(args.len()).collect();
            V2Expr::MethodCall {
                span: *span,
                receiver: Box::new(new_recv),
                method: method.clone(),
                type_args: type_args.clone(),
                args: new_args,
            }
        }
        V2Expr::Call {
            span,
            callee,
            type_args,
            args,
        } => {
            let new_args: Vec<CallArg> = iter.take(args.len()).collect();
            V2Expr::Call {
                span: *span,
                callee: callee.clone(),
                type_args: type_args.clone(),
                args: new_args,
            }
        }
        other => other.clone(),
    }
}

/// The fields `body` reads through `name` (`name.<field>`), or `None` where it names `name` any
/// other way (passes it on, compares it, rebinds it).
fn param_field_reads(body: &[V2Stmt], name: &str) -> Option<BTreeSet<String>> {
    use std::cell::{Cell, RefCell};
    let fields = RefCell::new(BTreeSet::new());
    let other = Cell::new(false);
    crate::v2::specialize::stmts_any(body, &|s| {
        match s {
            V2Stmt::Let { tuple: Some(_), .. }
            | V2Stmt::LetUninit { .. }
            | V2Stmt::LetSome { .. }
            | V2Stmt::IfLetSome { .. }
            | V2Stmt::ForEach { .. }
                if s.binds(name) =>
            {
                other.set(true)
            }
            V2Stmt::RawAir { .. } => other.set(true),
            _ => {}
        }
        for e in crate::v2::specialize::stmt_exprs(s) {
            let (mut bare, mut via) = (0usize, 0usize);
            crate::v2::specialize::visit_expr(e, &mut |x| match x {
                V2Expr::Ident(_, n) if n == name => bare += 1,
                V2Expr::Field { base, field, .. } if matches!(base.as_ref(), V2Expr::Ident(_, n) if n == name) =>
                {
                    via += 1;
                    fields.borrow_mut().insert(field.clone());
                }
                V2Expr::Closure { .. } | V2Expr::Block { .. } => other.set(true),
                _ => {}
            });
            if bare != via {
                other.set(true);
            }
        }
        false
    });
    (!other.get()).then(|| fields.into_inner())
}

/// Whether `<sim>.<field>` reads the cell `<object>.<field>` does: the words every handle shares
/// and the person words. Not `kind`, `is_visitor` or a definition word (`object_type`), which a
/// Sim handle does not name.
fn sim_reads_like_object(field: &str) -> bool {
    matches!(
        field,
        "id" | "room" | "hand" | "age" | "priority" | "visitor_kind"
    ) || super::tree::object_data_word(field).is_some()
        || super::tree::sim_person_word(field).is_some()
}

fn is_stack_obj(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == "stack_obj")
}

/// `stack_obj.neighbor`: the stack object's neighbor record, as a whole.
fn neighbor_of_stack_obj(e: &V2Expr) -> Option<()> {
    match e {
        V2Expr::Field { base, field, .. } if field == "neighbor" && is_stack_obj(base) => Some(()),
        _ => None,
    }
}

/// Whether every mention of `name` in `body` is the base of a field read a neighbor record has
/// (`name.age`, see [`super::tree::neighbor_cell`]), and there is one.
fn uses_only_neighbor_words(body: &[V2Stmt], name: &str) -> bool {
    // Per statement, the field reads of `name` a neighbor has against every mention of it (the
    // walk visits a field read's base too): one short means a mention of another kind.
    let tally = |s: &V2Stmt| -> (usize, usize) {
        let (mut fields, mut mentions) = (0, 0);
        for e in super::specialize::stmt_exprs(s) {
            super::specialize::visit_expr(e, &mut |x| match x {
                V2Expr::Field { base, field, .. }
                    if matches!(base.as_ref(), V2Expr::Ident(_, n) if n == name)
                        && super::tree::neighbor_cell(field).is_some() =>
                {
                    fields += 1;
                }
                V2Expr::Ident(_, n) if n == name => mentions += 1,
                _ => {}
            });
        }
        (fields, mentions)
    };
    let named = |s: &V2Stmt| {
        let (fields, mentions) = tally(s);
        fields > 0 && fields == mentions
    };
    let other = |s: &V2Stmt| {
        let (fields, mentions) = tally(s);
        fields != mentions
    };
    super::specialize::stmts_any(body, &named) && !super::specialize::stmts_any(body, &other)
}
