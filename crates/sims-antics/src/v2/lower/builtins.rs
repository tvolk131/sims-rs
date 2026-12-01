//! Builtin calls: argument binding, primitive formatting (`PRIM_BUILTINS`), animation, dynamic
//! sprites, type tests and `sleep`.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Compile-time integer argument for a primitive builtin (literal, enum, `const`, constant
    /// helper binding, or a BCON entry with a known value), checked against `lo..=hi`.
    pub(super) fn eval_builtin_int(
        &self,
        expr: &V2Expr,
        what: &str,
        lo: i64,
        hi: i64,
    ) -> Result<i64> {
        let v: i64 = match expr {
            V2Expr::Int(_, v) => *v,
            V2Expr::Ident(_, name)
                if self.lookup_var(name).is_none() && self.const_item(name).is_some() =>
            {
                // A `const` that does not fit in i16 is a GUID, not a number.
                let v = self.const_item(name).unwrap_or_default();
                if i16::try_from(v).is_err() {
                    return Err(Error::at(
                        expr.span(),
                        format!(
                            "const '{name}' ({v:#x}) does not fit in i16; use it where a GUID is expected"
                        ),
                    ));
                }
                v
            }
            // A `std::engine` variant or `std::flags` constant is its number.
            _ if let Some(v) = self.try_eval_engine_const(expr)? => i64::from(v),
            // `c as i16` is the constant `c` (`-32768 as i16` too). A literal or `T::from_raw`
            // keeps its own error (out of range, a closed enum); any other operand is not a
            // constant.
            V2Expr::Unary {
                op: V2UnaryOp::AsI16,
                inner,
                ..
            } => match self.eval_const_i16(expr) {
                Ok(v) => i64::from(v),
                Err(e)
                    if matches!(
                        inner.as_ref(),
                        V2Expr::Int(..)
                            | V2Expr::Unary {
                                op: V2UnaryOp::Neg | V2UnaryOp::AsI16,
                                ..
                            }
                            | V2Expr::Call { .. }
                            | V2Expr::Path(..)
                    ) =>
                {
                    return Err(e);
                }
                Err(_) => {
                    return Err(Error::at(
                        expr.span(),
                        format!("{what} must be a compile-time constant"),
                    ));
                }
            },
            _ => match self.literal_compare_operand(expr) {
                Some((_, v)) => i64::from(v),
                None => i64::from(self.eval_const_i16(expr).map_err(|_| {
                    Error::at(
                        expr.span(),
                        format!("{what} must be a compile-time constant"),
                    )
                })?),
            },
        };
        if v < lo || v > hi {
            return Err(Error::at(
                expr.span(),
                format!("{what} {v} out of range {lo}..={hi}"),
            ));
        }
        Ok(v)
    }

    /// `.air` local name of a v2 `i16` local variable used as a primitive's local slot.
    /// The local `push_interaction(icon:)` reads: an `i16` local, or an object handle. The handle
    /// given as `object:` too is the pinned slot itself; another handle is a local (`self` in an
    /// interaction is the entry save, or a copy of `stack_obj` when the tree never changes it).
    pub(super) fn push_icon_local(
        &mut self,
        icon: &V2Expr,
        object: Option<&CallArg>,
        pinned_object: bool,
    ) -> Result<String> {
        // `icon: local[M]`: frame word M itself (`local[0]` too, which an omitted `icon:` with
        // the read flag set would also read).
        if let V2Expr::Index { span, base, index } = icon
            && matches!(base.as_ref(), V2Expr::Ident(_, n) if n == "local")
            && self.lookup_var("local").is_none()
        {
            return Ok(self.read_frame_local_slot(*span, index)?.0);
        }
        if let V2Expr::Ident(_, name) = icon {
            if pinned_object
                && matches!(object.map(|o| &o.value), Some(V2Expr::Ident(_, o)) if o == name)
            {
                return Ok(PIN_SLOT.to_owned());
            }
            if let Some(Binding::Local { air_name, ty }) = self.lookup_var(name)
                && ty.is_object_handle()
            {
                return Ok(air_name.clone());
            }
            if self.is_self_ident(name) {
                self.check_self_readable(name, icon.span())?;
                if self.has_self_obj_local {
                    return Ok("__self_obj".to_owned());
                }
                // The object is the stack object on entry to a Sim tree and `my` in its own.
                let self_air = match self.tree_ctx {
                    TreeContext::SimOnObject { .. } => "stack_obj",
                    TreeContext::ObjectSelf => "my.id",
                };
                let tmp = self.fresh("icon");
                self.emit_let(&tmp, self_air);
                return Ok(tmp);
            }
        }
        self.builtin_local_arg(icon, "push_interaction(icon:)")
            .map_err(|_| {
                Error::at(
                    icon.span(),
                    "push_interaction(icon:) must name an i16 local, an object-handle local, 'self', the 'object:' handle, or 'local[N]'",
                )
            })
    }

    /// Relationship's `value:` operand: a value the VM reads (`writes`), or the direct `i16`
    /// cell it stores the number into. A value that needs lowering lines is computed into a
    /// temporary before the primitive.
    pub(super) fn relationship_value_arg(&mut self, expr: &V2Expr, writes: bool) -> Result<String> {
        if writes {
            let (air, ty) = self.lower_value_expr(expr)?;
            if !i16_like(&ty) {
                return Err(Error::at(
                    expr.span(),
                    format!(
                        "relationship(value:) must be an i16, found '{}'",
                        self.env.display_value_type(&ty)
                    ),
                ));
            }
            return Ok(air);
        }
        self.reject_read_only_sim_slot(expr)?;
        self.check_place_mutable(expr, expr.span(), "mutate 'self' via 'relationship()'")?;
        let lval = match self.resolve_lvalue(expr) {
            Ok(l) => l,
            Err(_) if self.eval_const_i16(expr).is_ok() => {
                return Err(Error::at(
                    expr.span(),
                    "relationship(value:) without flag 4 stores the number into a cell, so a constant is not allowed (flag 4 writes the value instead)",
                ));
            }
            Err(e) => return Err(e),
        };
        match lval {
            // A lenient engine word is the `i16` cell it was before it was typed.
            LValue::Direct { air, ty } if i16_like(&ty) => Ok(air),
            LValue::Direct { ty, .. } => Err(Error::at(
                expr.span(),
                format!(
                    "relationship(value:) must be an i16 cell, found '{}'",
                    self.env.display_value_type(&ty)
                ),
            )),
            _ => Err(Error::at(
                expr.span(),
                "relationship(value:) must be a local, temp, attribute, or other direct i16 cell of this object or the stack object",
            )),
        }
    }

    pub(super) fn builtin_local_arg(&self, expr: &V2Expr, what: &str) -> Result<String> {
        self.builtin_local_arg_typed(expr, what, true)
    }

    /// [`Self::builtin_local_arg`]; an `enum` local is accepted only with `allow_enum` (a slot
    /// the VM writes arbitrary codes into must be a plain `i16`).
    pub(super) fn builtin_local_arg_typed(
        &self,
        expr: &V2Expr,
        what: &str,
        allow_enum: bool,
    ) -> Result<String> {
        if let V2Expr::Ident(_, name) = expr
            && let Some(Binding::Local { air_name, ty }) = self.lookup_var(name)
            && (i16_like(ty) || (allow_enum && matches!(ty, ValueType::Enum(_))))
        {
            return Ok(air_name.clone());
        }
        Err(Error::at(
            expr.span(),
            format!("{what} must name an i16 local variable (declare one with 'let x: i16;')"),
        ))
    }

    /// The index of the tree parameter `expr` names (a parameter variable, an inline helper
    /// parameter bound to one, or `param[N]`), for a primitive that reads a parameter by index;
    /// `None` when `expr` is no parameter.
    pub(super) fn builtin_param_index(&mut self, expr: &V2Expr) -> Result<Option<i16>> {
        let names_param = match expr {
            V2Expr::Ident(_, n) => matches!(
                self.lookup_var(n),
                Some(Binding::BhavParam { .. } | Binding::Operand { .. })
            ),
            V2Expr::Index { base, .. } => matches!(
                base.as_ref(),
                V2Expr::Ident(_, b) if b == "param" && self.lookup_var("param").is_none()
            ),
            _ => false,
        };
        if !names_param {
            return Ok(None);
        }
        let (air, ty) = self.lower_value_expr(expr)?;
        if !i16_like(&ty) {
            return Err(Error::at(
                expr.span(),
                format!(
                    "a slot parameter must be an i16, found '{}'",
                    self.env.display_value_type(&ty)
                ),
            ));
        }
        Ok(air
            .strip_prefix("param[")
            .and_then(|r| r.strip_suffix(']'))
            .and_then(|d| d.parse().ok()))
    }

    /// Binds a builtin's arguments to its parameter names. Positional arguments fill
    /// `positional` in order; a named argument must name one of `positional` or `named_only`.
    /// Unknown names, a parameter given twice, too many positional arguments, and a
    /// positional argument after a named one are errors.
    pub(super) fn bind_builtin_args<'e>(
        &self,
        prim: &str,
        args: &'e [CallArg],
        positional: &[&str],
        named_only: &[&str],
    ) -> Result<BTreeMap<String, &'e CallArg>> {
        let mut out = BTreeMap::new();
        let mut next = 0usize;
        let mut saw_named = false;
        for a in args {
            let key = match &a.name {
                Some(key) => {
                    saw_named = true;
                    if !positional.contains(&key.as_str()) && !named_only.contains(&key.as_str()) {
                        return Err(Error::at(
                            a.span,
                            format!(
                                "unknown {prim}() argument '{key}' (expected one of: {})",
                                positional
                                    .iter()
                                    .chain(named_only)
                                    .copied()
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        ));
                    }
                    key.clone()
                }
                None if saw_named => {
                    return Err(Error::at(
                        a.span,
                        format!("positional argument cannot follow a named argument in {prim}()"),
                    ));
                }
                None => {
                    let Some(&key) = positional.get(next) else {
                        return Err(Error::at(
                            a.span,
                            format!(
                                "too many positional arguments to {prim}() (it takes at most {})",
                                positional.len()
                            ),
                        ));
                    };
                    next += 1;
                    key.to_owned()
                }
            };
            if out.insert(key.clone(), a).is_some() {
                return Err(Error::at(
                    a.span,
                    format!("duplicate {prim}() argument '{key}'"),
                ));
            }
        }
        Ok(out)
    }

    /// Collects `name: value` arguments, rejecting positional, unknown, and repeated keys.
    pub(super) fn builtin_named_args<'e>(
        &self,
        prim: &str,
        args: &'e [CallArg],
        allowed: &[&str],
    ) -> Result<BTreeMap<String, &'e CallArg>> {
        let mut out = BTreeMap::new();
        for a in args {
            let Some(key) = &a.name else {
                return Err(Error::at(
                    a.span,
                    format!(
                        "{prim}() only takes named arguments ({})",
                        allowed
                            .iter()
                            .map(|k| format!("'{k}:'"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
            };
            if !allowed.contains(&key.as_str()) {
                return Err(Error::at(
                    a.span,
                    format!(
                        "unknown {prim}() argument '{key}' (expected one of: {})",
                        allowed.join(", ")
                    ),
                ));
            }
            if out.insert(key.clone(), a).is_some() {
                return Err(Error::at(
                    a.span,
                    format!("duplicate {prim}() argument '{key}'"),
                ));
            }
        }
        Ok(out)
    }

    /// Formats `animate(clip:, table:, flags:, events:, local:)` and returns the `.air` primitive
    /// text plus the event local's `.air` name (`local:` sets flag `0x20`).
    pub(super) fn format_animate(&mut self, args: &[CallArg]) -> Result<(String, Option<String>)> {
        let named = self.builtin_named_args(
            "animate",
            args,
            &["clip", "table", "flags", "events", "local", "event_local"],
        )?;
        let int = |key: &str, lo: i64, hi: i64| -> Result<i64> {
            match named.get(key) {
                Some(a) => self.eval_builtin_int(&a.value, &format!("animate {key}"), lo, hi),
                None => Ok(0),
            }
        };
        let clip = int("clip", 0, 65535)?;
        let table = int("table", 0, 255)?;
        let mut flags = int("flags", 0, 255)?;
        let events = int("events", -128, 127)?;
        // `event_local: N`: events go to slot N outside the frame, unbound. `.air`'s
        // `animate(local: N)` would grow the frame to N + 1, so this is the primitive's raw form.
        if let Some(a) = named.get("event_local") {
            if let Some(l) = named.get("local") {
                return Err(Error::at(
                    l.span,
                    "animate takes 'local:' or 'event_local:', not both",
                ));
            }
            let slot = self.eval_builtin_int(&a.value, "animate event_local", 0, 255)?;
            let Some(locals) = self.frame_locals else {
                return Err(Error::at(
                    a.span,
                    "animate(event_local:) needs the tree's frame size: add #[frame(locals = K)] with K <= the slot",
                ));
            };
            if slot < i64::from(locals) {
                return Err(Error::at(
                    a.span,
                    format!(
                        "animate(event_local: {slot}) is inside the frame (#[frame(locals = {locals})]); use 'local:' with a variable instead"
                    ),
                ));
            }
            let slot = slot as u8;
            self.event_local.get_or_insert((a.span, slot));
            flags |= 0x20;
            let [c0, c1] = (clip as u16).to_le_bytes();
            let text = format!(
                "op 0x002c ({c0:#04x}, {c1:#04x}, {slot:#04x}, 0x00, {table:#04x}, {flags:#04x}, {:#04x}, 0x00)",
                events as u8
            );
            return Ok((text, None));
        }
        let local = match named.get("local") {
            Some(a) => {
                flags |= 0x20;
                Some(self.builtin_local_arg_typed(&a.value, "animate(local:)", false)?)
            }
            None if flags & 0x20 != 0 => {
                let a = named.get("flags").expect("flags were given");
                return Err(Error::at(
                    a.span,
                    "animate flags 0x20 store events in a local; name it with 'local:' instead",
                ));
            }
            None => None,
        };
        let mut text =
            format!("animate(clip: {clip}, table: {table}, flags: {flags:#04x}, events: {events}");
        if let Some(l) = &local {
            text.push_str(&format!(", local: {l}"));
        }
        text.push(')');
        Ok((text, local))
    }

    /// `animate(...)` as a statement (runs to completion) or `animate(...) |event| { ... }`
    /// (runs the body once per event). Both lower to `while !animate(...) { ... }`.
    pub(super) fn lower_animate_stmt(
        &mut self,
        span: Span,
        args: &[CallArg],
        event: Option<&str>,
        body: &[V2Stmt],
    ) -> Result<()> {
        self.note_loop_raw_cursor(None, body);
        if let Some(name) = event
            && self.stmts_write_ident(body, name)?
        {
            return Err(Error::at(
                span,
                format!("the animation event '{name}' is read-only"),
            ));
        }
        if let Some(a) = args
            .iter()
            .find(|a| a.name.as_deref() == Some("event_local"))
            && (event.is_some() || !body.is_empty())
        {
            return Err(Error::at(
                a.span,
                "animate(event_local:) leaves events unbound: it takes no '|event|' body",
            ));
        }
        let (prim, local) = self.format_animate(args)?;
        self.line(format!("while !{prim} {{"));
        self.em.indent();
        self.push_scope(ScopeFrame {
            cleanups: Vec::new(),
            is_loop_body: true,
            is_fn_root: false,
            is_air_while: true,
            owner_defer_id: self.current_defer_id,
            cancel_flag: None,
            restore_stack_on_break: false,
            continue_step: None,
            is_handler: true,
            ..ScopeFrame::block()
        });
        if let Some(name) = event {
            let binding = match local {
                Some(air_name) => Binding::Local {
                    air_name,
                    ty: ValueType::I16,
                },
                None => Binding::BhavParam {
                    index: 0,
                    ty: ValueType::I16,
                },
            };
            self.bind_var(name.to_owned(), binding);
        }
        let prev_next = self.next_ignores_last_result;
        self.next_ignores_last_result = false;
        let res = self.lower_stmts(body);
        self.next_ignores_last_result = prev_next;
        let pop_res = self.pop_scope_and_run_cleanups();
        self.em.dedent();
        self.line("}".to_owned());
        res.and(pop_res)?;
        self.emit_inline_fn_return_propagation(None)?;
        self.emit_cancel_propagation(None)?;
        Ok(())
    }

    /// `set_dynamic_sprite(index: i, value: v)`: `self.sprite_flags[i] = v`.
    pub(super) fn lower_set_dynamic_sprite(&mut self, args: &[CallArg], span: Span) -> Result<()> {
        self.check_self_mutable(span, "call 'set_dynamic_sprite()'")?;
        let mut index = None;
        let mut value = None;
        for a in args {
            match a.name.as_deref() {
                Some("index") if index.is_none() => index = Some(&a.value),
                Some("value") if value.is_none() => value = Some(&a.value),
                _ => {
                    return Err(Error::at(
                        a.span,
                        "set_dynamic_sprite takes exactly 'index:' and 'value:'",
                    ));
                }
            }
        }
        let (Some(index), Some(value)) = (index, value) else {
            return Err(Error::at(
                span,
                "set_dynamic_sprite takes exactly 'index:' and 'value:'",
            ));
        };
        let target = V2Expr::Index {
            span,
            base: Box::new(V2Expr::Field {
                span,
                base: Box::new(V2Expr::Ident(span, "self".to_owned())),
                field: "sprite_flags".to_owned(),
            }),
            index: Box::new(index.clone()),
        };
        let (rhs, rty) = self.lower_value_expr(value)?;
        if !(i16_like(&rty) || rty == ValueType::Bool) {
            return Err(Error::at(
                value.span(),
                format!(
                    "set_dynamic_sprite value must be i16 or bool (found '{}')",
                    self.env.display_value_type(&rty)
                ),
            ));
        }
        let lval = self.resolve_lvalue(&target)?;
        self.emit_lvalue_assign(&lval, V2AssignOp::Set, &rhs)
    }

    /// Formats a primitive builtin (`PRIM_BUILTINS`, `OP_BUILTINS`, `animate`, `breakpoint`,
    /// `random_into`) as `.air` primitive text usable as a statement or a condition. Returns
    /// `None` for other names. Callers resolve user callables and helpers first.
    pub(super) fn format_prim_builtin(
        &mut self,
        fname: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<Option<String>> {
        if let Some(&(_, opcode)) = OP_BUILTINS.iter().find(|(n, _)| *n == fname) {
            if !args.is_empty() {
                return Err(Error::at(span, format!("{fname}() takes no arguments")));
            }
            self.check_prim_self_effect(fname, prim_self_effect(fname), span)?;
            if fname == "find_best_interaction" {
                self.cursor_moved_here = true;
            }
            // The VM ignores Notify Stack Object out of Idle's operand; the original fills it
            // with 0xFF, and a faulting primitive's operand bytes are observable.
            if opcode == 0x0031 {
                return Ok(Some("notify_idle() pad 0xff".to_owned()));
            }
            return Ok(Some(format!("op {opcode:#06x} (0, 0, 0, 0, 0, 0, 0, 0)")));
        }
        match fname {
            "animate" => return Ok(Some(self.format_animate(args)?.0)),
            "set_to_next" => return Ok(Some(self.format_set_to_next(args, span)?)),
            "remove_object" => return Ok(Some(self.format_remove_object_call(args, span)?)),
            // `inc_lt(&mut x, n)` / `dec_gt(&mut x, n)`: the VM's increment-and-compare
            // operators (`x = x ± 1` wrapping at i16, then compare with `n` as read before the
            // store). A condition; as a statement it is an empty `if`.
            "inc_lt" | "dec_gt" => {
                let [place, bound] = args else {
                    return Err(Error::at(
                        span,
                        format!("{fname}(&mut x, n) expects 2 positional arguments"),
                    ));
                };
                if place.name.is_some() || bound.name.is_some() {
                    return Err(Error::at(
                        span,
                        format!("{fname}(&mut x, n) expects 2 positional arguments"),
                    ));
                }
                let V2Expr::MutRef { inner, .. } = &place.value else {
                    return Err(Error::at(
                        place.span,
                        format!("{fname}() steps its first argument in place; pass it as '&mut x'"),
                    ));
                };
                self.reject_read_only_sim_slot(inner)?;
                let lval = self.resolve_borrowed_lvalue(inner)?;
                let LValue::Direct { air, ty } = lval else {
                    return Err(Error::at(
                        place.span,
                        format!(
                            "{fname}(&mut x, n): 'x' must be a local, field, or other direct i16 slot of this object{}",
                            self.rebased_stack_cell_note(&lval)
                        ),
                    ));
                };
                if !i16_like(&ty) {
                    return Err(Error::at(
                        place.span,
                        format!(
                            "{fname}(&mut x, n): 'x' must be an i16, found '{}'",
                            self.env.display_value_type(&ty)
                        ),
                    ));
                }
                // The step runs after `n` is lowered: a cell of the stack object must still name
                // the object the cursor held when it was borrowed.
                if air != "stack_obj"
                    && reads_stack_obj(&air)
                    && self.expr_may_move_cursor(&bound.value)
                {
                    return Err(Error::at(
                        bound.span,
                        format!(
                            "{fname}(&mut x, n): 'n' may move 'stack_obj', which 'x' is a cell of (compute 'n' into a local first)"
                        ),
                    ));
                }
                let (n, n_ty) = self.lower_value_expr(&bound.value)?;
                if !i16_like(&n_ty) {
                    return Err(Error::at(
                        bound.span,
                        format!("{fname}(&mut x, n): 'n' must be an i16"),
                    ));
                }
                return Ok(Some(format!("{air} {fname} {n}")));
            }
            // `breakpoint(invalid_scope: W, index: I)`: a scope word above 255, which the VM
            // refuses (native error 9) before it reads anything; `padN:` fills operand bytes
            // 4 to 7, which the instruction otherwise leaves 0.
            "breakpoint" if args.iter().any(|a| a.name.is_some()) => {
                let (rest, pad) = self.split_pad_args("breakpoint", args, &[0, 1, 2, 3])?;
                if rest.is_empty() {
                    return Ok(Some(format!("breakpoint(){pad}")));
                }
                let bound =
                    self.bind_builtin_args("breakpoint", &rest, &[], &["invalid_scope", "index"])?;
                let (Some(scope), Some(index)) = (bound.get("invalid_scope"), bound.get("index"))
                else {
                    return Err(Error::at(
                        span,
                        "breakpoint(invalid_scope: W, index: I) takes both a scope word (256 to 65535) and an index",
                    ));
                };
                let scope =
                    self.eval_builtin_int(&scope.value, "breakpoint invalid_scope", 256, 65535)?;
                let index =
                    self.eval_builtin_int(&index.value, "breakpoint index", -32768, 32767)?;
                return Ok(Some(format!(
                    "breakpoint(invalid_scope: {scope:#06x}, index: {index}){pad}"
                )));
            }
            "breakpoint" => {
                return match args {
                    [] => Ok(Some("breakpoint()".to_owned())),
                    [a] if a.name.is_none() => {
                        let (v, _) = self.lower_value_expr(&a.value)?;
                        Ok(Some(format!("breakpoint({v})")))
                    }
                    _ => Err(Error::at(
                        span,
                        "breakpoint() takes at most one positional argument",
                    )),
                };
            }
            "random_into" => {
                let [dst, range] = args else {
                    return Err(Error::at(
                        span,
                        "random_into(x, n) expects 2 positional arguments",
                    ));
                };
                if dst.name.is_some() || range.name.is_some() {
                    return Err(Error::at(
                        span,
                        "random_into(x, n) expects 2 positional arguments",
                    ));
                }
                // `x` comes first: a cell of the stack object names the object the cursor holds
                // before `n` runs, so a range that may move the cursor is refused.
                if self.expr_may_move_cursor(&range.value)
                    && let Ok(lval) = self.resolve_lvalue(&dst.value)
                    && Self::stack_cell_store(&lval).is_some()
                {
                    return Err(Error::at(
                        range.span,
                        "random_into(x, n): 'n' may move 'stack_obj', which 'x' is a cell of (compute 'n' into a local first)",
                    ));
                }
                let (mut range_air, range_ty) = self.lower_value_expr(&range.value)?;
                if !i16_like(&range_ty) {
                    return Err(Error::at(
                        range.span,
                        "random_into(x, n): 'n' must be an i16",
                    ));
                }
                // The VM's Random Number writes the draw into a global range operand (the
                // original's pointer aliasing on global 34), so a global range is copied first.
                if range_air.starts_with("global[") {
                    let tmp = self.fresh("rnd_range");
                    self.emit_let(&tmp, &range_air);
                    range_air = tmp;
                }
                self.reject_read_only_sim_slot(&dst.value)?;
                self.check_place_mutable(
                    &dst.value,
                    dst.span,
                    "mutate 'self' via 'random_into()'",
                )?;
                let lval = self.resolve_lvalue(&dst.value)?;
                let LValue::Direct { air, ty } = lval else {
                    return Err(Error::at(
                        dst.span,
                        format!(
                            "random_into(x, n): 'x' must be a local, attribute, or other direct i16 slot of this object{}",
                            self.rebased_stack_cell_note(&lval)
                        ),
                    ));
                };
                if !i16_like(&ty) {
                    return Err(Error::at(
                        dst.span,
                        format!(
                            "random_into(x, n): 'x' must be an i16, found '{}'",
                            self.env.display_value_type(&ty)
                        ),
                    ));
                }
                return Ok(Some(format!("random({air}, {range_air})")));
            }
            _ => {}
        }
        if fname == "generic_call" {
            // Generic Sims Call: the routine number is the whole operand; optional `args: [...]`
            // stages `temp[0..k]` immediately before the primitive.
            let bound = self.bind_builtin_args(fname, args, &["routine"], &["args"])?;
            let Some(r) = bound.get("routine") else {
                return Err(Error::at(
                    span,
                    "generic_call(routine) requires a routine number",
                ));
            };
            let routine = self.eval_builtin_int(&r.value, "generic_call routine", 0, 65535)?;
            if let Some(targs) = bound.get("args") {
                self.stage_builtin_array_temps(fname, targs)?;
            }
            return Ok(Some(format!("generic_call({routine})")));
        }
        let Some(spec) = PRIM_BUILTINS.iter().find(|b| b.v2 == fname) else {
            return Ok(None);
        };
        // `push_interaction(.., padN: V)` fills an operand byte no argument spells: byte 4
        // (the icon local) when no `icon:` is given and the read flag is clear.
        // `run_tree_by_name(.., args: [...])` and `manage_inventory(.., owner:, count:, index:,
        // neighbor:)` stage temp-register inputs immediately before the primitive.
        let padded;
        let mut temp_arg_list: Option<&CallArg> = None;
        let mut inv_temp_args: Vec<(&str, &CallArg)> = Vec::new();
        let filtered_args: Vec<CallArg>;
        let (args, pad) = if fname == "push_interaction" {
            let icon = args.iter().any(|a| a.name.as_deref() == Some("icon"));
            let spelled: &[u8] = if icon {
                &[0, 1, 2, 3, 4]
            } else {
                &[0, 1, 2, 3]
            };
            padded = self.split_pad_args(fname, args, spelled)?;
            (padded.0.as_slice(), padded.1.as_str())
        } else if fname == "run_tree_by_name" {
            let mut rest = Vec::with_capacity(args.len());
            for a in args {
                if a.name.as_deref() == Some("args") {
                    if temp_arg_list.is_some() {
                        return Err(Error::at(
                            a.span,
                            "duplicate 'args:' argument in 'run_tree_by_name()'",
                        ));
                    }
                    temp_arg_list = Some(a);
                } else {
                    rest.push(a.clone());
                }
            }
            filtered_args = rest;
            (filtered_args.as_slice(), "")
        } else if fname == "manage_inventory" {
            let mut rest = Vec::with_capacity(args.len());
            for a in args {
                match a.name.as_deref() {
                    Some(k @ ("owner" | "count" | "index" | "neighbor")) => {
                        if inv_temp_args.iter().any(|(prev, _)| *prev == k) {
                            return Err(Error::at(
                                a.span,
                                format!("duplicate '{k}:' argument in 'manage_inventory()'"),
                            ));
                        }
                        inv_temp_args.push((k, a));
                    }
                    _ => rest.push(a.clone()),
                }
            }
            filtered_args = rest;
            (filtered_args.as_slice(), "")
        } else {
            (args, "")
        };
        let mut allowed: Vec<&str> = spec.keys.iter().map(|(k, _, _)| *k).collect();
        if fname == "run_tree_by_name" {
            allowed.push("args");
        } else if fname == "manage_inventory" {
            allowed.extend(["owner", "count", "index", "neighbor"]);
        }
        let named = self.builtin_named_args(fname, args, &allowed)?;
        let required: &[&str] = match fname {
            "relationship" => &["value"],
            // An omitted local would encode as local slot 0, whichever variable lives there.
            "make_new_character" => &["skin", "age", "sex"],
            _ => &[],
        };
        if fname == "make_new_character" {
            self.cursor_moved_here = true;
        }
        if let Some(missing) = required.iter().find(|k| !named.contains_key(**k)) {
            return Err(Error::at(span, format!("{fname}() requires '{missing}:'")));
        }
        // `reach(mode: 1, slot: p)` reads the slot from parameter `p`; other modes read no
        // parameter, and an omitted `slot:` would encode as parameter 0.
        if fname == "reach" {
            let mode = match named.get("mode") {
                Some(m) => self.eval_builtin_int(&m.value, "reach mode", -32768, 32767)?,
                None => 0,
            };
            match (mode == 1, named.get("slot")) {
                (true, None) => {
                    return Err(Error::at(
                        span,
                        "reach(mode: 1) reads the slot from a parameter; name it with 'slot:'",
                    ));
                }
                (false, Some(a)) => {
                    return Err(Error::at(a.span, "reach reads 'slot:' only in mode 1"));
                }
                _ => {}
            }
        }
        // `push_interaction(object: <#[slot(N)] handle>)`: the handle already lives in frame word
        // N, which `#[slot]` fixes, so the VM reads it from there (flag 0x02) with no copy.
        // `object: local[N]` names frame word N itself: the VM reads the object from it, with
        // the tree's layout kept as every `local[N]` keeps it.
        let slot_object = match named.get("object") {
            Some(CallArg {
                value: V2Expr::Ident(_, name),
                ..
            }) if fname == "push_interaction" => match self.lookup_var(name) {
                Some(Binding::Local { air_name, ty }) if ty.is_object_handle() => {
                    slot_word(air_name)
                }
                _ => None,
            },
            Some(CallArg {
                value: V2Expr::Index { span, base, index },
                ..
            }) if fname == "push_interaction"
                && matches!(base.as_ref(), V2Expr::Ident(_, n) if n == "local")
                && self.lookup_var("local").is_none() =>
            {
                let (air, _) = self.read_frame_local_slot(*span, index)?;
                air.strip_prefix("local[")
                    .and_then(|r| r.strip_suffix(']'))
                    .and_then(|d| d.parse::<u8>().ok())
            }
            _ => None,
        };
        if slot_object.is_some()
            && let Some(f) = named.get("flags")
            && self.eval_builtin_int(&f.value, "push_interaction flags", 0, 255)? & 0x02 != 0
        {
            return Err(Error::at(
                f.span,
                "push_interaction flags 0x02 is implied by an object handle or 'local[N]'; leave it out",
            ));
        }
        // `push_interaction(object: <handle>)`: the VM reads the object from a local slot
        // (flag 0x02), so the handle is copied into the tree's pinned slot first.
        let pinned_object = match named.get("object") {
            Some(a)
                if fname == "push_interaction"
                    && slot_object.is_none()
                    && self
                        .eval_builtin_int(&a.value, "push_interaction object", 0, 255)
                        .is_err() =>
            {
                if self.checking_discarded == 0 {
                    self.pin_span.get_or_insert(a.span);
                    if self.raw_span.is_some() {
                        return Err(Error::at(a.span, RAW_WITH_PIN));
                    }
                    if self.slot_span.is_some() {
                        return Err(Error::at(a.span, SLOT_WITH_PIN));
                    }
                }
                let (obj, ty) = self.lower_value_expr(&a.value)?;
                if !ty.is_object_handle() {
                    return Err(Error::at(
                        a.span,
                        format!(
                            "push_interaction object: expects an object handle or a constant parameter index, found '{}'",
                            self.env.display_value_type(&ty)
                        ),
                    ));
                }
                if let Some(f) = named.get("flags") {
                    let flags =
                        self.eval_builtin_int(&f.value, "push_interaction flags", 0, 255)?;
                    if flags & 0x02 != 0 {
                        return Err(Error::at(
                            f.span,
                            "push_interaction flags 0x02 is implied by an object handle; leave it out",
                        ));
                    }
                }
                self.line(format!("local[{PIN_SLOT}] := {obj};"));
                true
            }
            _ => false,
        };
        // Flag bits that make the VM read an operand as a local slot index. `icon:` names its
        // local by variable and sets its bit; operand forms v2 cannot spell by name are rejected.
        let (local_bits, implied_bits): (&[(i64, &str)], i64) = match fname {
            "push_interaction" => (
                &[
                    (
                        0x01,
                        "reads the icon from a local; name it with 'icon:' instead",
                    ),
                    (
                        0x02,
                        "reads the object from a local slot: name it with 'object: local[N]' (a bare number is a parameter index)",
                    ),
                ],
                (if named.contains_key("icon") { 0x01 } else { 0 })
                    | (if pinned_object || slot_object.is_some() {
                        0x02
                    } else {
                        0
                    }),
            ),
            "special_effect" => (
                &[(
                    0x20,
                    "reads the duration from a local slot, which v2 cannot name",
                )],
                0,
            ),
            _ => (&[], 0),
        };
        if let Some(a) = named.get("flags") {
            let flags = self.eval_builtin_int(&a.value, &format!("{fname} flags"), 0, 65535)?;
            for &(bit, why) in local_bits {
                if flags & bit != 0 && implied_bits & bit == 0 {
                    return Err(Error::at(a.span, format!("{fname} flags {bit:#04x} {why}")));
                }
            }
        }
        self.check_prim_self_effect(fname, prim_self_effect(fname), span)?;
        if fname == "set_headline" {
            let targets_stack = match named.get("stack_obj") {
                Some(a) => self.eval_const_bool_required(&a.value, a.span)?,
                None => false,
            };
            let eff = if targets_stack {
                PrimSelfEffect::MutatesStackObj
            } else {
                PrimSelfEffect::MutatesMe
            };
            self.check_prim_self_effect(fname, eff, span)?;
        }
        if fname == "refresh" && !named.contains_key("target") {
            self.check_prim_self_effect("refresh", PrimSelfEffect::MutatesMe, span)?;
        }
        let mut parts = Vec::new();
        for &(key, air_key, kind) in spec.keys {
            let Some(a) = named.get(key) else {
                if key == "flags" && implied_bits != 0 {
                    parts.push(format!("{air_key}: {implied_bits}"));
                }
                continue;
            };
            let what = format!("{fname} {key}");
            if key == "object" && pinned_object {
                parts.push(format!("{air_key}: {PIN_SLOT}"));
                continue;
            }
            if key == "object"
                && let Some(n) = slot_object
            {
                parts.push(format!("{air_key}: {n}"));
                continue;
            }
            let text = match kind {
                PrimArg::Int(lo, hi) if key == "flags" && implied_bits != 0 => {
                    (self.eval_builtin_int(&a.value, &what, lo, hi)? | implied_bits).to_string()
                }
                PrimArg::Int(lo, hi) => self.eval_builtin_int(&a.value, &what, lo, hi)?.to_string(),
                PrimArg::Bool => self.eval_const_bool_required(&a.value, a.span)?.to_string(),
                PrimArg::Guid => format!("{:#010x}", self.resolve_guid_expr(&a.value)?),
                PrimArg::Local if fname == "push_interaction" && key == "icon" => {
                    self.push_icon_local(&a.value, named.get("object").copied(), pinned_object)?
                }
                // Make New Character's skin, age and sex locals hold codes the VM reads whole,
                // with no enum range, so only a plain `i16` names them.
                PrimArg::Local if fname == "make_new_character" => self.builtin_local_arg_typed(
                    &a.value,
                    &format!("{fname}({key}:)"),
                    false,
                )?,
                PrimArg::Local => self.builtin_local_arg(&a.value, &format!("{fname}({key}:)"))?,
                PrimArg::SlotOrParam => match self.builtin_param_index(&a.value)? {
                    Some(index) => format!("param[{index}]"),
                    None => self
                        .eval_builtin_int(&a.value, &what, -32768, 32767)
                        .map_err(|_| {
                            Error::at(
                                a.span,
                                format!(
                                    "{fname}({key}:) expects a constant slot number or a tree parameter (the VM reads the slot from the operand or from a parameter)"
                                ),
                            )
                        })?
                        .to_string(),
                },
                PrimArg::ParamIndex => match self.builtin_param_index(&a.value)? {
                    Some(index) => index.to_string(),
                    None => {
                        return Err(Error::at(
                            a.span,
                            format!(
                                "{fname}({key}:) expects a tree parameter (a parameter variable or 'param[N]'); the VM reads it from the parameter"
                            ),
                        ));
                    }
                },
                PrimArg::RelValue => {
                    let flags = match named.get("flags") {
                        Some(f) => self.eval_builtin_int(&f.value, "relationship flags", 0, 255)?,
                        None => 0,
                    };
                    self.relationship_value_arg(&a.value, flags & 4 != 0)?
                }
                // `refresh` names the running frame's object (`me`) or its stack object. In a
                // Sim-on-object tree `me` is the Sim and the object is the stack object.
                PrimArg::RefreshTarget => match (&a.value, &self.tree_ctx) {
                    (V2Expr::Ident(_, n), TreeContext::ObjectSelf) if self.is_self_ident(n) => {
                        self.check_object_mutable(&a.value, a.span, "refresh 'self'")?;
                        "me".to_owned()
                    }
                    (V2Expr::Ident(_, n), TreeContext::SimOnObject { .. })
                        if self.is_self_ident(n) =>
                    {
                        self.check_object_mutable(&a.value, a.span, "refresh 'self'")?;
                        if self.explicit_stack_obj {
                            return Err(Error::at(
                                a.span,
                                "'refresh(target: self)' cannot temporarily select self in a Sim tree using an explicit stack_obj cursor",
                            ));
                        }
                        "stack_obj".to_owned()
                    }
                    (V2Expr::Ident(_, n), TreeContext::SimOnObject { .. })
                        if self.is_my_ident(n) =>
                    {
                        "me".to_owned()
                    }
                    (V2Expr::Ident(_, n), _) if self.is_frame_me(n) => {
                        self.check_object_mutable(&a.value, a.span, "refresh 'self'")?;
                        "me".to_owned()
                    }
                    (V2Expr::Ident(_, n), _) if n == "stack_obj" => {
                        self.check_object_mutable(&a.value, a.span, "refresh 'self'")?;
                        "stack_obj".to_owned()
                    }
                    (other, _) => {
                        let sel = self.eval_builtin_int(other, &what, 0, 1)?;
                        let eff = if sel == 0 {
                            PrimSelfEffect::MutatesMe
                        } else {
                            PrimSelfEffect::MutatesStackObj
                        };
                        self.check_prim_self_effect("refresh", eff, a.span)?;
                        sel.to_string()
                    }
                },
            };
            parts.push(format!("{air_key}: {text}"));
        }
        if let Some(targs) = temp_arg_list {
            self.stage_builtin_array_temps(fname, targs)?;
        }
        if !inv_temp_args.is_empty() {
            let op = match named.get("op") {
                Some(a) => self.eval_builtin_int(&a.value, "manage_inventory op", 0, 255)?,
                None => 0,
            };
            let flags = match named.get("flags") {
                Some(a) => self.eval_builtin_int(&a.value, "manage_inventory flags", 0, 65535)?,
                None => 0,
            };
            let mut pairs: Vec<(usize, &V2Expr, Span)> = Vec::with_capacity(inv_temp_args.len());
            for &(key, arg) in &inv_temp_args {
                let dst: usize = match key {
                    "owner" => {
                        if flags & 0x2000 == 0 {
                            return Err(Error::at(
                                arg.span,
                                "manage_inventory(owner:) requires flags bit 0x2000 (OWNER_IN_TEMP_4)",
                            ));
                        }
                        4
                    }
                    "count" => {
                        if op > 2 || flags & 0x0002 == 0 {
                            return Err(Error::at(
                                arg.span,
                                "manage_inventory(count:) requires op 0..=2 and flags bit 0x0002 (COUNT_IN_TEMP)",
                            ));
                        }
                        usize::try_from((flags >> 2) & 3).unwrap_or(0)
                    }
                    "index" => {
                        if op != 2 && op != 4 {
                            return Err(Error::at(
                                arg.span,
                                "manage_inventory(index:) is only read by op 2 (remove at index) and op 4 (next token)",
                            ));
                        }
                        usize::try_from((flags >> 8) & 3).unwrap_or(0)
                    }
                    "neighbor" => {
                        if op != 5 && op != 6 {
                            return Err(Error::at(
                                arg.span,
                                "manage_inventory(neighbor:) is only read by op 5 and op 6",
                            ));
                        }
                        0
                    }
                    _ => unreachable!(),
                };
                if pairs.iter().any(|(prev, _, _)| *prev == dst) {
                    return Err(Error::at(
                        arg.span,
                        format!(
                            "manage_inventory({key}:) writes temp[{dst}], which is already targeted by another argument"
                        ),
                    ));
                }
                pairs.push((dst, &arg.value, arg.span));
            }
            self.stage_builtin_temp_pairs(fname, &pairs)?;
        }
        Ok(Some(format!("{}({}){pad}", spec.air, parts.join(", "))))
    }

    fn stage_builtin_array_temps(&mut self, fname: &str, arg: &CallArg) -> Result<()> {
        let V2Expr::Array(_, elems) = &arg.value else {
            return Err(Error::at(
                arg.span,
                format!("{fname}(args:) expects a bracketed list '[e0, e1, ...]'"),
            ));
        };
        if elems.is_empty() || elems.len() > 8 {
            return Err(Error::at(
                arg.span,
                format!(
                    "{fname}(args:) expects 1 to 8 arguments (temp[0]..temp[7]), found {}",
                    elems.len()
                ),
            ));
        }
        let pairs: Vec<(usize, &V2Expr, Span)> = elems
            .iter()
            .enumerate()
            .map(|(i, e)| (i, e, e.span()))
            .collect();
        self.stage_builtin_temp_pairs(fname, &pairs)
    }

    fn stage_builtin_temp_pairs(
        &mut self,
        fname: &str,
        pairs: &[(usize, &V2Expr, Span)],
    ) -> Result<()> {
        // Single-temp builtin arg: stage arithmetic chains, `if`, and `match` directly into
        // `temp[dst]` with zero scratch locals when layout is not observable (`!copy_staging()`).
        if !self.copy_staging()
            && let &[(dst, expr, espan)] = pairs
        {
            let dst_air = format!("temp[{dst}]");
            let staged_ty = if self.can_stage_arith_in_place(expr)
                && self
                    .try_const_i16_air_operand(expr)
                    .ok()
                    .flatten()
                    .is_none()
            {
                Some(self.lower_arith_into_dest(expr, &dst_air, false)?)
            } else if let V2Expr::If {
                span: ispan,
                cond,
                then_value,
                else_value,
            } = expr
            {
                Some(
                    self.lower_if_expr(
                        *ispan,
                        cond,
                        then_value,
                        else_value,
                        Some(&dst_air),
                        false,
                    )?
                    .1,
                )
            } else if let V2Expr::Match {
                span: mspan,
                scrutinee,
                arms,
            } = expr
            {
                Some(
                    self.lower_match_expr(*mspan, scrutinee, arms, Some(&dst_air), false)?
                        .1,
                )
            } else {
                None
            };
            if let Some(ty) = staged_ty {
                if !i16_like(&ty) && !ty.is_object_handle() {
                    return Err(Error::at(
                        espan,
                        format!(
                            "{fname}() temp[{dst}] argument must be an i16 or object handle, found '{}'",
                            self.env.display_value_type(&ty)
                        ),
                    ));
                }
                self.staged_in_place = true;
                return Ok(());
            }
        }
        let in_place =
            !self.copy_staging() && pairs.iter().all(|(_, e, _)| self.stages_in_place(e));
        let mut moves: Vec<(usize, String)> = Vec::with_capacity(pairs.len());
        let expr_mentions_temp = |e: &V2Expr| -> bool {
            fn walk(e: &V2Expr) -> bool {
                match e {
                    V2Expr::Ident(_, n) => n == "temp",
                    V2Expr::Field { base, .. } => walk(base),
                    V2Expr::Index { base, index, .. } => walk(base) || walk(index),
                    V2Expr::Unary { inner, .. }
                    | V2Expr::Deref { inner, .. }
                    | V2Expr::MutRef { inner, .. }
                    | V2Expr::Try { inner, .. } => walk(inner),
                    V2Expr::Binary { lhs, rhs, .. } => walk(lhs) || walk(rhs),
                    V2Expr::Tuple(_, xs) | V2Expr::Array(_, xs) => xs.iter().any(walk),
                    _ => false,
                }
            }
            walk(e)
        };
        for (k, &(dst, expr, espan)) in pairs.iter().enumerate() {
            let (air, ty) = self.lower_value_expr(expr)?;
            if !i16_like(&ty) && !ty.is_object_handle() {
                return Err(Error::at(
                    espan,
                    format!(
                        "{fname}() temp[{dst}] argument must be an i16 or object handle, found '{}'",
                        self.env.display_value_type(&ty)
                    ),
                ));
            }
            let const_i16_op = self.try_const_i16_air_operand(expr).ok().flatten();
            let is_local_bcon = air.starts_with("bcon[") && const_i16_op.is_some();
            let is_const = air.parse::<i16>().is_ok() || (!is_local_bcon && const_i16_op.is_some());
            let later_impure = pairs[k + 1..]
                .iter()
                .any(|(_, next, _)| !self.is_pure_single_operand(next));
            let later_may_emit = later_impure
                || pairs[k + 1..].iter().any(|(_, next, _)| {
                    (!in_place && expr_mentions_temp(next)) || self.expr_may_fault_read(next)
                });
            let may_fault = (air.starts_with("bcon[") && !is_local_bcon)
                || (self.expr_may_fault_read(expr) && later_may_emit);
            let read_at_store = in_place && bare_temp(&air).is_some();
            let staged = if !is_const
                && ((reads_temps(&air) && !read_at_store) || later_impure || may_fault)
            {
                let snap = self.fresh("arg");
                self.emit_let(&snap, &air);
                snap
            } else {
                air
            };
            moves.push((dst, staged));
        }
        self.emit_temp_moves(moves, in_place);
        Ok(())
    }

    /// `x.is_type(GUID)` on an object handle: `test_object_type(guid, object: x)`.
    pub(super) fn format_is_type(
        &mut self,
        receiver: &V2Expr,
        args: &[CallArg],
        span: Span,
    ) -> Result<String> {
        let [a] = args else {
            return Err(Error::at(
                span,
                "'.is_type(GUID)' expects exactly 1 argument",
            ));
        };
        if a.name.is_some() {
            return Err(Error::at(
                a.span,
                "'.is_type(GUID)' takes a positional GUID",
            ));
        }
        let guid = self.resolve_guid_expr(&a.value)?;
        let (obj, ty) = self.lower_value_expr(receiver)?;
        if !ty.is_object_handle() {
            return Err(Error::at(
                receiver.span(),
                format!(
                    "'.is_type(...)' needs an object handle, found '{}'",
                    self.env.display_value_type(&ty)
                ),
            ));
        }
        Ok(format!("test_object_type({guid:#010x}, object: {obj})"))
    }

    pub(super) fn emit_sleep(&mut self, args: &[CallArg], span: Span) -> Result<()> {
        if args.len() != 1 || args[0].name.is_some() {
            return Err(Error::at(
                span,
                "sleep(ticks) expects 1 positional argument",
            ));
        }
        let (ticks_air, _) = self.lower_value_expr(&args[0].value)?;
        self.sleep_span.get_or_insert(span);
        let cancel = if self.in_defer() {
            None
        } else {
            self.enclosing_cancel_flag()
        };
        if let Some((_, ref flag)) = cancel {
            let target_while = self
                .nearest_air_while_idx()
                .expect("enclosing cancel_flag implies an enclosing air while loop");
            self.line("if my.person.priority == 0 {".to_owned());
            self.em.indent();
            self.emit_store(flag, ":=", "1");
            self.emit_cleanups_down_to(target_while)?;
            self.line("break;".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
        }
        self.line(format!("idle({ticks_air});"));
        if let Some((_, ref flag)) = cancel {
            let target_while = self
                .nearest_air_while_idx()
                .expect("enclosing cancel_flag implies an enclosing air while loop");
            self.line("if my.person.priority == 0 {".to_owned());
            self.em.indent();
            self.emit_store(flag, ":=", "1");
            self.emit_cleanups_down_to(target_while)?;
            self.line("break;".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
        }
        Ok(())
    }
}
