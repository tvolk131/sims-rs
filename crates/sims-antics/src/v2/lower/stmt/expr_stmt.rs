//! Expression statements, sound primitives, bitflag mutation, ambient parameters and parameter words.

use super::*;

impl<'a> TreeLowerer<'a> {
    pub(in crate::v2::lower) fn lower_expr_stmt(&mut self, expr: &V2Expr) -> Result<()> {
        if let Some((_, method, _, span, _)) = self.mutex_method(expr)? {
            return Err(match method {
                "is_locked" => Error::at(
                    span,
                    "unused 'is_locked()': test it ('if self.occupied.is_locked() { .. }')",
                ),
                "try_lock" => Error::at(
                    span,
                    "a 'try_lock()' whose guard is not bound would unlock at once: bind it ('let Some(_g) = m.try_lock() else { .. };', 'let _g = m.try_lock()?;')",
                ),
                other => guard::mutex_method_misuse(other, span),
            });
        }
        match expr {
            V2Expr::Try {
                span,
                inner,
                assert,
            } => {
                // Checked up front: the generic desugaring below may constant-fold its error
                // branch away before `return error;` would report it.
                if self.in_glue() {
                    let what = if *assert {
                        ErrorExit::Assert
                    } else {
                        ErrorExit::Try
                    }
                    .spelling();
                    return Err(Error::at(
                        *span,
                        format!("'{what}' cannot exit out of an 'on_drop' closure"),
                    ));
                }
                // `self.pick(..)?;` on a `-> Option<T>` helper (`assert!` keeps the error exit).
                if !*assert && let Some(ty) = self.option_helper_some_type(inner)? {
                    return self.lower_option_helper_try(*span, inner, ty).map(|_| ());
                }
                if let V2Expr::Call {
                    span: cspan,
                    callee,
                    type_args,
                    args,
                } = inner.as_ref()
                    && type_args.is_empty()
                {
                    if self.is_builtin_random(callee, *cspan)? {
                        return Err(Error::at(*span, RANDOM_NEVER_FAILS));
                    }
                    if let Some(sig) = self.resolve_callable(callee, *cspan)? {
                        self.try_is_assert = *assert;
                        return self.emit_callable_stmt(&sig, args, *cspan, true);
                    }
                }
                if let V2Expr::MethodCall {
                    span: cspan,
                    receiver,
                    method,
                    type_args,
                    args,
                } = inner.as_ref()
                    && type_args.is_empty()
                    && !is_self_builtin_method(method)
                    && let Some((sig, wrap)) =
                        self.resolve_method_callable(receiver, method, *cspan)?
                {
                    self.try_is_assert = *assert;
                    return self.emit_callable_stmt_wrapped(&sig, args, *cspan, true, wrap);
                }
                // Generic `cond?;` on a bool expression: `if !cond { return error; }`.
                let desugared = V2Stmt::If {
                    span: *span,
                    cond: V2Expr::Unary {
                        span: *span,
                        op: V2UnaryOp::Not,
                        inner: inner.clone(),
                    },
                    then_body: vec![V2Stmt::ReturnError {
                        span: *span,
                        via: if *assert {
                            ErrorExit::Assert
                        } else {
                            ErrorExit::Try
                        },
                    }],
                    else_body: Vec::new(),
                };
                self.lower_desugared_stmt(&desugared)
            }
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } => {
                if !type_args.is_empty() {
                    return Err(Error::at(
                        *span,
                        "type arguments are only supported on 'CreateObject::typed::<T>', 'find_best_object::<T>', and 'objects_of::<T>'",
                    ));
                }
                if let Some(sig) = self.resolve_callable(callee, *span)? {
                    return self.emit_callable_stmt(&sig, args, *span, false);
                }
                if let V2Expr::Ident(_, fname) = callee.as_ref() {
                    match fname.as_str() {
                        "sleep" | "idle" => return self.emit_sleep(args, *span),
                        "play_sound" | "stop_all_sounds" => {
                            let (prim, on_self) = if fname == "play_sound" {
                                self.format_play_sound(args, *span)?
                            } else {
                                self.format_stop_all_sounds(args)?
                            };
                            return self.emit_sound_prim(prim, on_self, *span);
                        }
                        "debit_funds" => {
                            let s = self.format_alter_budget(args, *span, false, false)?;
                            self.emit_call(s);
                            return Ok(());
                        }
                        "credit_funds" => {
                            let s = self.format_alter_budget(args, *span, false, true)?;
                            self.emit_call(s);
                            return Ok(());
                        }
                        "destroy_self" => {
                            self.check_self_mutable(*span, "call 'destroy_self()'")?;
                            let flags = self.remove_object_flags("destroy_self", args)?;
                            let target = match self.tree_ctx {
                                TreeContext::ObjectSelf => "me",
                                TreeContext::SimOnObject { .. } => "stack_obj",
                            };
                            self.emit_on_self(crate::v2::lower::actions::remove_object(
                                target, flags,
                            ));
                            return Ok(());
                        }
                        "set_graphic" => {
                            self.check_self_mutable(*span, "call 'set_graphic()'")?;
                            if args.len() != 1 {
                                return Err(Error::at(
                                    *span,
                                    "set_graphic(index) expects exactly one positional argument",
                                ));
                            }
                            let (val, _) = self.lower_value_expr(&args[0].value)?;
                            let cell = self.self_cell("data[0]", ValueType::I16);
                            return self.emit_lvalue_assign(&cell, V2AssignOp::Set, &val);
                        }
                        "set_motive_change" => {
                            let s = self.format_set_motive_change(args, *span)?;
                            self.emit_call(s);
                            return Ok(());
                        }
                        "clear_motive_changes" => {
                            let pad = match args.as_slice() {
                                [] => Pad::None,
                                [arr] => {
                                    let V2Expr::Array(aspan, elems) = &arr.value else {
                                        return Err(Error::at(
                                            arr.span,
                                            "clear_motive_changes() takes 0 arguments or an 8-byte pad array [b0, ..., b7]",
                                        ));
                                    };
                                    if elems.len() != 8 {
                                        return Err(Error::at(
                                            *aspan,
                                            format!(
                                                "clear_motive_changes([...]) pad array must have 8 bytes, found {}",
                                                elems.len()
                                            ),
                                        ));
                                    }
                                    const BASE: [u8; 8] = [0, 0, 0, 1, 0, 0, 0, 0];
                                    let mut bytes = Vec::new();
                                    for (i, e) in elems.iter().enumerate() {
                                        let b = self.eval_builtin_int(
                                            e,
                                            "clear_motive_changes pad byte",
                                            0,
                                            255,
                                        )? as u8;
                                        if b != BASE[i] {
                                            bytes.push((i as u8, b));
                                        }
                                    }
                                    if bytes.is_empty() {
                                        return Err(Error::at(
                                            *aspan,
                                            "clear_motive_changes() pad array matches default operand bytes; omit it",
                                        ));
                                    }
                                    Pad::Bytes(bytes)
                                }
                                _ => {
                                    return Err(Error::at(
                                        *span,
                                        "clear_motive_changes() takes 0 arguments or an 8-byte pad array [b0, ..., b7]",
                                    ));
                                }
                            };
                            self.emit_call(Call::new("clear_motive_changes").pad(pad));
                            return Ok(());
                        }
                        _ => {
                            // User helper function call (including std::prelude::animate/route_to/snap).
                            if let Some((fn_mod, fn_decl, is_local)) =
                                self.env
                                    .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                            {
                                if fn_mod == "std::prelude"
                                    && self.helper_returns_condition(&fn_mod, &fn_decl, is_local)
                                    && self.has_single_inline_tail_return(&fn_decl)
                                {
                                    let test = self.inline_tail_condition(
                                        &fn_mod, &fn_decl, is_local, args, *span, false,
                                    )?;
                                    self.emit(mir::Inst::test(&test));
                                    return Ok(());
                                }
                                let _ = self.inline_helper_call(
                                    &fn_mod, &fn_decl, is_local, args, *span, false,
                                )?;
                                return Ok(());
                            }
                            if fname == "set_dynamic_sprite" {
                                return self.lower_set_dynamic_sprite(args, *span);
                            }
                            if let Some((name, call_span, call_args)) = self.direction_call(expr)? {
                                return self.lower_direction_stmt(name, call_args, call_span);
                            }
                            if fname == "distance_to" && args.len() == 2 {
                                return self
                                    .lower_distance_into_place(&args[0], &args[1], None, None);
                            }
                            // `expr(a > b, 0xNN);`: the padded comparison's node, both
                            // exits on to the next statement (as `if expr(..) {}`).
                            if fname == "expr" {
                                let cmp = self.format_padded_compare(args, *span)?;
                                self.open_if(cmp);
                                self.close();
                                return Ok(());
                            }
                            if let Some(test) = self.format_step_test(fname, args, *span)? {
                                self.open_if(test);
                                self.close();
                                return Ok(());
                            }
                            if let Some(prim) = self.format_prim_builtin(fname, args, *span)? {
                                self.emit_call(prim);
                                return Ok(());
                            }
                            if fname == "random" {
                                return Err(Error::at(
                                    *span,
                                    "random(n) returns a value; assign it (e.g. 'let x = random(n);') or use 'random(&mut dst, n);'",
                                ));
                            }
                            return Err(Error::at(*span, format!("unknown function '{fname}'")));
                        }
                    }
                }
                Err(Error::at(*span, "unsupported call target expression"))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } => {
                if self.try_lower_builder_stmt(expr)? {
                    return Ok(());
                }
                if !is_self_builtin_method(method)
                    && type_args.is_empty()
                    && let Some((sig, wrap)) =
                        self.resolve_method_callable(receiver, method, *span)?
                {
                    return self.emit_callable_stmt_wrapped(&sig, args, *span, false, wrap);
                }
                match method.as_str() {
                    "run_functional" | "run_functional_with_icon" => {
                        if !type_args.is_empty() {
                            return Err(Error::at(
                                *span,
                                format!(
                                    "type arguments on {method} are only valid inside 'let Some(x) = obj.{method}::<T>(...)'"
                                ),
                            ));
                        }
                        let change_icon = method == "run_functional_with_icon";
                        self.emit_run_functional(receiver, args, *span, None, change_icon)?;
                        Ok(())
                    }
                    // `x.play_sound(s)`, `x.stop_all_sounds()`, `x.refresh([mode])`: positional
                    // method forms of the builtins with receiver as target.
                    "play_sound" | "stop_all_sounds" | "refresh" => {
                        if !type_args.is_empty() {
                            return Err(Error::at(
                                *span,
                                format!("'.{method}()' does not accept type arguments"),
                            ));
                        }
                        let recv_arg = CallArg {
                            span: receiver.span(),
                            value: (**receiver).clone(),
                        };
                        match method.as_str() {
                            "refresh" => {
                                if args.len() > 1 {
                                    return Err(Error::at(
                                        *span,
                                        "'.refresh([mode])' expects 0 or 1 positional argument",
                                    ));
                                }
                                let mut full = vec![recv_arg];
                                full.extend(args.iter().cloned());
                                let prim = self
                                    .format_prim_builtin("refresh", &full, *span)?
                                    .expect("refresh is a primitive builtin");
                                self.emit_call(prim);
                            }
                            "play_sound" => {
                                if args.len() != 1 {
                                    return Err(Error::at(
                                        *span,
                                        "'.play_sound(sound)' expects 1 positional argument (use PlaySound::new(sound).target(x)...play() for flags)",
                                    ));
                                }
                                let full = vec![args[0].clone(), recv_arg];
                                let (prim, on_self) = self.format_play_sound(&full, *span)?;
                                self.emit_sound_prim(prim, on_self, *span)?;
                            }
                            _ => {
                                if !args.is_empty() {
                                    return Err(Error::at(
                                        *span,
                                        "'.stop_all_sounds()' takes no arguments",
                                    ));
                                }
                                let full = vec![recv_arg];
                                let (prim, on_self) = self.format_stop_all_sounds(&full)?;
                                self.emit_sound_prim(prim, on_self, *span)?;
                            }
                        }
                        Ok(())
                    }
                    // `sim.debit_funds(n [, cat])` / `sim.credit_funds(n [, cat])`
                    "debit_funds" | "credit_funds" => {
                        let s =
                            self.format_budget_method(receiver, method, type_args, args, *span)?;
                        self.emit_call(s);
                        Ok(())
                    }
                    "set" | "clear" | "set_all" | "clear_all" => {
                        if !type_args.is_empty() {
                            return Err(Error::at(
                                *span,
                                format!("'.{method}()' does not accept type arguments"),
                            ));
                        }
                        self.emit_bitflag_mutate(receiver, method, args, *span)
                    }
                    "remove" => {
                        let prim = self.format_remove_method(receiver, type_args, args, *span)?;
                        self.emit_call(prim);
                        Ok(())
                    }
                    _ => {
                        if self.is_self_receiver_expr(receiver) {
                            if !type_args.is_empty() {
                                return Err(Error::at(
                                    *span,
                                    format!("'.{method}()' does not accept type arguments"),
                                ));
                            }
                            if let Some((fn_mod, fn_decl, is_local)) =
                                self.env
                                    .lookup_fn(&self.owner_module, method, self.in_object_scope)
                            {
                                let _ = self.inline_helper_call(
                                    &fn_mod, &fn_decl, is_local, args, *span, true,
                                )?;
                                return Ok(());
                            }
                        }
                        Err(crate::v2::lower::stmt::unknown_method(method, *span))
                    }
                }
            }
            other => Err(Error::at(
                other.span(),
                "expression has no effect as a statement",
            )),
        }
    }

    pub(in crate::v2::lower) fn emit_sound_prim(
        &mut self,
        prim: Call,
        on_self: bool,
        _span: Span,
    ) -> Result<()> {
        if on_self {
            self.emit_on_self(prim);
        } else {
            self.emit_call(prim);
        }
        Ok(())
    }

    pub(in crate::v2::lower) fn lower_sound_prim_value(
        &mut self,
        prim: Call,
        on_self: bool,
        _span: Span,
    ) -> Result<String> {
        let dst = self.fresh("snd");
        self.emit_let(&dst, mir::Opnd::Int(0));
        let saved = if on_self && self.self_stack_target() != "stack_obj" {
            let s = self.save_stack_obj_for_move();
            let target = self.self_stack_target().to_owned();
            self.stack_op(mir::StackObjOp::Set(&target));
            Some(s)
        } else {
            None
        };
        self.open_if(prim);
        self.emit_store(&dst, ":=", "1");
        self.close();
        if let Some(s) = saved {
            self.emit_restore_stack_obj(s.as_deref());
        }
        Ok(dst)
    }

    pub(in crate::v2::lower) fn maybe_auto_deref_mut_ref(&self, expr: &V2Expr) -> Option<V2Expr> {
        if let V2Expr::Ident(span, name) = expr
            && matches!(self.lookup_var(name), Some(Binding::MutRef { .. }))
        {
            return Some(V2Expr::Deref {
                span: *span,
                inner: Box::new(expr.clone()),
            });
        }
        None
    }

    /// `flags.set(F)` / `flags.clear(F)`, and the list forms `flags.set_all([A, B])` /
    /// `flags.clear_all([A, B])`, which lower exactly as `.set(A | B)` / `.clear(A | B)`.
    pub(in crate::v2::lower) fn emit_bitflag_mutate(
        &mut self,
        receiver: &V2Expr,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<()> {
        let is_set = matches!(method, "set" | "set_all");
        let folded;
        let args = if FLAG_LIST_METHODS.contains(&method) {
            folded = [fold_flag_list(method, args, span)?];
            &folded[..]
        } else {
            args
        };
        if args.len() != 1 {
            return Err(Error::at(
                span,
                format!("'.{method}(flag)' expects exactly 1 positional argument"),
            ));
        }
        let derefed = self.maybe_auto_deref_mut_ref(receiver);
        let target_expr = derefed.as_ref().unwrap_or(receiver);
        self.check_place_mutable(
            target_expr,
            span,
            &format!("mutate 'self' via '.{method}()'"),
        )?;
        let lval = self.resolve_lvalue(target_expr)?;
        let ValueType::Bitflags(key) = lval.value_type().clone() else {
            return Err(Error::at(
                span,
                format!(
                    "'.{method}(...)' requires a bitflags target, found '{}'",
                    self.env.display_value_type(lval.value_type())
                ),
            ));
        };
        if let Some((mask, single_bit)) = self.try_eval_const_bitflag(&args[0].value, &key)? {
            if let Some(bit) = single_bit {
                let op = if is_set {
                    V2AssignOp::FlagSet
                } else {
                    V2AssignOp::FlagClear
                };
                return self.emit_lvalue_assign(&lval, op, &bit.to_string());
            }
            if is_set {
                return self.emit_lvalue_assign(&lval, V2AssignOp::BitOr, &mask.to_string());
            }
            return self.emit_lvalue_assign(&lval, V2AssignOp::BitAnd, &(!mask).to_string());
        }
        // The receiver comes first: a cell of the stack object names the object the cursor holds
        // before the argument runs.
        if Self::stack_cell_store(&lval).is_some() && self.expr_may_move_cursor(&args[0].value) {
            return Err(Error::at(
                args[0].span,
                format!(
                    "'.{method}(..)': the argument may move 'stack_obj', which the receiver is a cell of (compute it into a local first)"
                ),
            ));
        }
        let (rhs_air, rhs_ty) = self.lower_value_expr(&args[0].value)?;
        if !types_compatible_for_assign(&ValueType::Bitflags(key.clone()), &rhs_ty)
            || !matches!(rhs_ty, ValueType::Bitflags(_))
        {
            return Err(Error::at(
                args[0].span,
                format!(
                    "type mismatch in '.{method}(...)': expected '{}', found '{}'",
                    self.env.display_value_type(&ValueType::Bitflags(key)),
                    self.env.display_value_type(&rhs_ty)
                ),
            ));
        }
        if is_set {
            self.emit_lvalue_assign(&lval, V2AssignOp::BitOr, &rhs_air)
        } else {
            let inv = self.fresh("bf_inv");
            self.emit_let(&inv, mir::Opnd::Int(-1));
            self.emit_store(&inv, "^=", &rhs_air);
            self.emit_lvalue_assign(&lval, V2AssignOp::BitAnd, &inv)
        }
    }

    /// Rejects an ambient `param[N]` (with `param` naming no binding) in `stmt`'s own
    /// expressions: an argument word is named as a parameter (`fn f(&self, mut arg_0: i16)`),
    /// a `#[param(N)] let`, or read in `raw { }`. Nested statement lists are checked as they are
    /// lowered.
    pub(super) fn reject_ambient_params(&self, stmt: &V2Stmt) -> Result<()> {
        self.reject_ambient_param_exprs(&crate::v2::analysis::stmt_exprs(stmt))
    }

    /// [`Self::reject_ambient_params`] for expressions lowered outside a statement: an
    /// expression-bodied guard (`=> param[0] == 1`) or an inline helper's default argument.
    pub(in crate::v2::lower) fn reject_ambient_param_exprs(&self, exprs: &[&V2Expr]) -> Result<()> {
        if crate::v2::ambient_params_allowed() || self.lookup_var("param").is_some() {
            return Ok(());
        }
        let mut found = None;
        for &e in exprs {
            crate::v2::specialize::visit_expr(e, &mut |x| {
                if found.is_none()
                    && let V2Expr::Index { span, base, index } = x
                    && let V2Expr::Ident(at, b) = base.as_ref()
                    && b == "param"
                    // Inside `unsafe { }` the word may be named by number.
                    && at.column != crate::v2::ast::UNSAFE_PARAM_COLUMN
                {
                    found = Some((*span, self.eval_const_i16(index).ok()));
                }
            });
        }
        let Some((span, n)) = found else {
            return Ok(());
        };
        let word = n.map_or_else(|| "param[..]".to_owned(), |n| format!("param[{n}]"));
        let n = n.map_or_else(|| "N".to_owned(), |n| n.to_string());
        Err(Error::at(
            span,
            format!(
                "ambient '{word}' is only allowed in 'unsafe {{ }}' or 'raw {{ }}': name the argument word as a positional parameter ('mut arg_{n}: i16') or read it in 'unsafe {{ {word} }}'"
            ),
        ))
    }

    /// `#[param(n)] let [mut] name: T;`: binds `name` to the frame's argument word `param[n]`
    /// (mutable, like any `let`). The word must be one of the frame's arguments, and named
    /// once: a tree's positional parameter already names its word.
    pub(super) fn bind_param_word(
        &mut self,
        span: Span,
        name: &str,
        ty: &V2Type,
        n: usize,
    ) -> Result<()> {
        let resolved =
            self.env
                .resolve_value_type(ty, &self.owner_module, self.in_object_scope, span)?;
        if n >= self.frame_args {
            return Err(Error::at(
                span,
                format!(
                    "'#[param({n})]' names param[{n}], outside this tree's {} argument(s) (pin '#[bhav(args = N)]' or '#[frame(args = N)]', or read the word in 'raw {{ }}')",
                    self.frame_args
                ),
            ));
        }
        // A positional parameter names its word for the whole tree: shadowing the name does
        // not free the word, and an inline helper (fresh scopes, the caller's frame) may not
        // write a word its caller declared immutable.
        if let Some((other, mutable)) = self.positional_params.get(&n) {
            let in_helper = !self.inline_call_stack.is_empty();
            if !in_helper {
                return Err(Error::at(
                    span,
                    format!("param[{n}] is already named '{other}'; use that name"),
                ));
            }
            if !mutable {
                return Err(Error::at(
                    span,
                    format!(
                        "'#[param({n})]' names param[{n}], the caller's immutable parameter '{other}'; declare it 'mut {other}' there, or read the word in 'raw {{ }}'"
                    ),
                ));
            }
        }
        // Another name for the same word, shadowed or not, would hide which one a read means.
        for scope in self.var_scopes.iter().rev() {
            for (other, b) in scope {
                if matches!(b, Binding::BhavParam { index, .. } if *index == n) {
                    return Err(Error::at(
                        span,
                        format!("param[{n}] is already named '{other}'; use that name"),
                    ));
                }
            }
        }
        self.bind_var(
            name.to_owned(),
            Binding::BhavParam {
                index: n,
                ty: resolved,
                mutable: true,
            },
        );
        Ok(())
    }
}
