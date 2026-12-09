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
        self.builtin_local_arg(icon, "PushInteraction::icon()")
            .map_err(|_| {
                Error::at(
                    icon.span(),
                    "PushInteraction::icon() must name an i16 local, an object-handle local, 'self', the object handle, or 'local[N]'",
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

    /// `set_dynamic_sprite(index, value)`: `self.sprite_flags[index] = value`.
    pub(super) fn lower_set_dynamic_sprite(&mut self, args: &[CallArg], span: Span) -> Result<()> {
        self.check_self_mutable(span, "call 'set_dynamic_sprite()'")?;
        let [index, value] = args else {
            return Err(Error::at(
                span,
                "set_dynamic_sprite(index, value) expects 2 positional arguments",
            ));
        };
        let target = V2Expr::Index {
            span,
            base: Box::new(V2Expr::Field {
                span,
                base: Box::new(V2Expr::Ident(span, "self".to_owned())),
                field: "sprite_flags".to_owned(),
            }),
            index: Box::new(index.value.clone()),
        };
        let (rhs, rty) = self.lower_value_expr(&value.value)?;
        if !(i16_like(&rty) || rty == ValueType::Bool) {
            return Err(Error::at(
                value.span,
                format!(
                    "set_dynamic_sprite value must be i16 or bool (found '{}')",
                    self.env.display_value_type(&rty)
                ),
            ));
        }
        let lval = self.resolve_lvalue(&target)?;
        self.emit_lvalue_assign(&lval, V2AssignOp::Set, &rhs)
    }

    /// Formats a positional primitive builtin (`OP_BUILTINS`, `breakpoint`, `random(&mut dst, n)`,
    /// `inc_lt`/`dec_gt`, `remove_object`, `generic_call`, `refresh`, `action_label`, `show_string`,
    /// `burn`, `look_towards`, `drop_onto`, `make_new_character`) as `.air` primitive text usable
    /// as a statement or a condition. Returns `None` for other names.
    /// `inc_lt(&mut x, n)` / `dec_gt(&mut x, n)`: the stepping comparison `x inc_lt n`, a test
    /// node usable as a statement (both exits on) or a condition. Returns `None` for other names.
    pub(super) fn format_step_test(
        &mut self,
        fname: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<Option<mir::Cond>> {
        if !matches!(fname, "inc_lt" | "dec_gt") {
            return Ok(None);
        }
        let [place, bound] = args else {
            return Err(Error::at(
                span,
                format!("{fname}(&mut x, n) expects 2 positional arguments"),
            ));
        };
        let inner = require_mut_ref(place, &format!("{fname}()"))?;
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
        if air != "stack_obj" && reads_stack_obj(&air) && self.expr_may_move_cursor(&bound.value) {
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
        self.forget_saved_self(&air);
        Ok(Some(mir::Cond::cmp(air.as_str(), fname, n)))
    }

    pub(super) fn format_prim_builtin(
        &mut self,
        fname: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<Option<Call>> {
        if let Some(&(_, opcode)) = OP_BUILTINS.iter().find(|(n, _)| *n == fname) {
            if !args.is_empty() {
                return Err(Error::at(
                    span,
                    if fname == "drop" {
                        // The parser took `drop(g)` of a guard in scope as its release.
                        "drop() (the Drop primitive) takes no arguments; 'drop(g)' releases a guard in scope ('let g = m.try_lock()?;', 'let g = on_drop(|| { .. });'), and this names none".to_owned()
                    } else {
                        format!("{fname}() takes no arguments")
                    },
                ));
            }
            self.check_prim_self_effect(fname, prim_self_effect(fname), span)?;
            if fname == "find_best_interaction" {
                self.cursor_moved_here = true;
            }
            if opcode == 0x0031 {
                return Ok(Some(Call::new("notify_idle").pad(Pad::Fill(0xff))));
            }
            return Ok(Some(Call::op(opcode, [0i16; 8].map(Opnd::Int))));
        }
        match fname {
            "remove_object" => Ok(Some(self.format_remove_object_call(args, span)?)),
            "is_using_stack_obj" => Ok(Some(self.format_is_using_stack_obj(args, span)?)),
            // Opcode 10 (`.air` `tutorial(mode)`): mode 0 takes the ownership of interface
            // events, true only when no object holds it; mode 1 gives it up, true only for the
            // owner (`sims-vm` `primitives/events.rs`). Any other mode is a native error, so
            // the two modes are the two builtins (v3.3 Wave 7B-1).
            "take_interface_events" | "release_interface_events" => {
                if !args.is_empty() {
                    return Err(Error::at(span, format!("{fname}() takes no arguments")));
                }
                let mode = i16::from(fname == "release_interface_events");
                Ok(Some(Call::new("tutorial").arg(mir::Opnd::Int(mode))))
            }
            "breakpoint" => match args {
                [] => Ok(Some(Call::new("breakpoint"))),
                [a] => {
                    let (v, _) = self.lower_value_expr(&a.value)?;
                    Ok(Some(Call::new("breakpoint").arg(v)))
                }
                _ => Err(Error::at(
                    span,
                    "breakpoint() takes at most 1 positional argument (use Breakpoint::invalid_scope() / .pad() for raw forms)",
                )),
            },
            "random" if args.len() == 2 => {
                let [dst, range] = args else {
                    unreachable!();
                };
                let dst_inner = require_mut_ref(dst, "random(&mut x, n)")?;
                if self.expr_may_move_cursor(&range.value)
                    && let Ok(lval) = self.resolve_lvalue(dst_inner)
                    && Self::stack_cell_store(&lval).is_some()
                {
                    return Err(Error::at(
                        range.span,
                        "random(&mut x, n): 'n' may move 'stack_obj', which 'x' is a cell of (compute 'n' into a local first)",
                    ));
                }
                let (mut range_air, range_ty) = self.lower_value_expr(&range.value)?;
                if !i16_like(&range_ty) {
                    return Err(Error::at(
                        range.span,
                        "random(&mut x, n): 'n' must be an i16",
                    ));
                }
                if range_air.starts_with("global[") {
                    let tmp = self.fresh("rnd_range");
                    self.emit_let(&tmp, &range_air);
                    range_air = tmp;
                }
                self.reject_read_only_sim_slot(dst_inner)?;
                self.check_place_mutable(dst_inner, dst.span, "mutate 'self' via 'random()'")?;
                let lval = self.resolve_borrowed_lvalue(dst_inner)?;
                let LValue::Direct { air, ty } = lval else {
                    return Err(Error::at(
                        dst.span,
                        format!(
                            "random(&mut x, n): 'x' must be a local, attribute, or other direct i16 slot of this object{}",
                            self.rebased_stack_cell_note(&lval)
                        ),
                    ));
                };
                if !i16_like(&ty) {
                    return Err(Error::at(
                        dst.span,
                        format!(
                            "random(&mut x, n): 'x' must be an i16, found '{}'",
                            self.env.display_value_type(&ty)
                        ),
                    ));
                }
                self.forget_saved_self(&air);
                Ok(Some(Call::new("random").arg(air).arg(range_air)))
            }
            "generic_call" => {
                let (r, targs) = match args {
                    [r] => (r, None),
                    [r, a] => (r, Some(a)),
                    _ => {
                        return Err(Error::at(
                            span,
                            "generic_call(routine [, [a0, ...]]) expects 1 or 2 positional arguments",
                        ));
                    }
                };
                let routine = self.eval_builtin_int(&r.value, "generic_call routine", 0, 65535)?;
                if let Some(targs) = targs {
                    self.stage_builtin_array_temps(fname, targs)?;
                }
                Ok(Some(Call::new("generic_call").arg(routine)))
            }
            "refresh" => {
                let (target_arg, mode_arg) = match args {
                    [] => (None, None),
                    [t] => (Some(t), None),
                    [t, m] => (Some(t), Some(m)),
                    _ => {
                        return Err(Error::at(
                            span,
                            "refresh([target [, mode]]) expects 0 to 2 positional arguments",
                        ));
                    }
                };
                let mut call = Call::new("refresh");
                if let Some(a) = target_arg {
                    let target_text = match (&a.value, &self.tree_ctx) {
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
                                    "'refresh(self)' cannot temporarily select self in a Sim tree using an explicit stack_obj cursor",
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
                            let sel = self.eval_builtin_int(other, "refresh target", 0, 1)?;
                            let eff = if sel == 0 {
                                PrimSelfEffect::MutatesMe
                            } else {
                                PrimSelfEffect::MutatesStackObj
                            };
                            self.check_prim_self_effect("refresh", eff, a.span)?;
                            sel.to_string()
                        }
                    };
                    call = call.key("target", target_text);
                } else {
                    self.check_prim_self_effect("refresh", PrimSelfEffect::MutatesMe, span)?;
                }
                if let Some(m) = mode_arg {
                    let mode = self.eval_builtin_int(&m.value, "refresh mode", 0, 65535)?;
                    call = call.key("mode", mode);
                }
                Ok(Some(call))
            }
            "action_label" => {
                let [table_arg, index_arg] = args else {
                    return Err(Error::at(
                        span,
                        "action_label(table, index) expects 2 positional arguments",
                    ));
                };
                let table =
                    self.eval_builtin_int(&table_arg.value, "action_label table", 0, 65535)?;
                let index =
                    self.eval_builtin_int(&index_arg.value, "action_label index", 0, 255)?;
                Ok(Some(
                    Call::new("action_string")
                        .key("table", table)
                        .key("index", index),
                ))
            }
            "show_string" => {
                let [table_arg, index_arg] = args else {
                    return Err(Error::at(
                        span,
                        "show_string(table, index) expects 2 positional arguments",
                    ));
                };
                let table =
                    self.eval_builtin_int(&table_arg.value, "show_string table", 0, 65535)?;
                let index =
                    self.eval_builtin_int(&index_arg.value, "show_string index", 0, 65535)?;
                Ok(Some(
                    Call::new("show_string")
                        .key("table", table)
                        .key("index", index),
                ))
            }
            "burn" => {
                let (mode_arg, flags_arg) = match args {
                    [m] => (m, None),
                    [m, f] => (m, Some(f)),
                    _ => {
                        return Err(Error::at(
                            span,
                            "burn(mode [, flags]) expects 1 or 2 positional arguments",
                        ));
                    }
                };
                self.check_prim_self_effect("burn", PrimSelfEffect::MutatesBoth, span)?;
                let mode = self.eval_builtin_int(&mode_arg.value, "burn mode", 0, 255)?;
                let flags = match flags_arg {
                    Some(f) => self.eval_builtin_int(&f.value, "burn flags", 0, 255)?,
                    None => 0,
                };
                Ok(Some(
                    Call::new("burn").key("mode", mode).key("flags", flags),
                ))
            }
            "look_towards" => {
                let [mode_arg] = args else {
                    return Err(Error::at(
                        span,
                        "look_towards(mode) expects 1 positional argument",
                    ));
                };
                let mode =
                    self.eval_builtin_int(&mode_arg.value, "look_towards mode", -32768, 32767)?;
                Ok(Some(Call::new("look_towards").key("mode", mode)))
            }
            "drop_onto" => {
                let [src_arg, dst_arg] = args else {
                    return Err(Error::at(
                        span,
                        "drop_onto(src, dst) expects 2 positional arguments",
                    ));
                };
                self.check_prim_self_effect("drop_onto", PrimSelfEffect::MutatesBoth, span)?;
                let mut slot_or_param = |a: &CallArg, key: &str| -> Result<Opnd> {
                    match self.builtin_param_index(&a.value)? {
                        Some(index) => Ok(Opnd::index("param", index).expect("param is a cell base")),
                        None => Ok(self
                            .eval_builtin_int(&a.value, &format!("drop_onto {key}"), -32768, 32767)
                            .map_err(|_| {
                                Error::at(
                                    a.span,
                                    format!(
                                        "drop_onto {key} expects a constant slot number or a tree parameter"
                                    ),
                                )
                            })?
                            .into()),
                    }
                };
                let src = slot_or_param(src_arg, "src")?;
                let dst = slot_or_param(dst_arg, "dst")?;
                Ok(Some(Call::new("drop_onto").key("src", src).key("dst", dst)))
            }
            "make_new_character" => {
                let (skin_arg, age_arg, sex_arg, species_arg) = match args {
                    [sk, ag, sx] => (sk, ag, sx, None),
                    [sk, ag, sx, sp] => (sk, ag, sx, Some(sp)),
                    _ => {
                        return Err(Error::at(
                            span,
                            "make_new_character(skin, age, sex [, species]) expects 3 or 4 positional arguments",
                        ));
                    }
                };
                self.cursor_moved_here = true;
                let skin = self.builtin_local_arg_typed(
                    &skin_arg.value,
                    "make_new_character skin",
                    false,
                )?;
                let age =
                    self.builtin_local_arg_typed(&age_arg.value, "make_new_character age", false)?;
                let sex =
                    self.builtin_local_arg_typed(&sex_arg.value, "make_new_character sex", false)?;
                let species = match species_arg {
                    Some(sp) => {
                        self.eval_builtin_int(&sp.value, "make_new_character species", 0, 2)?
                    }
                    None => 0,
                };
                Ok(Some(
                    Call::new("make_new_character")
                        .key("skin", skin)
                        .key("age", age)
                        .key("sex", sex)
                        .key("species", species),
                ))
            }
            _ => Ok(None),
        }
    }

    pub(super) fn stage_builtin_array_temps(&mut self, fname: &str, arg: &CallArg) -> Result<()> {
        let V2Expr::Array(_, elems) = &arg.value else {
            return Err(Error::at(
                arg.span,
                format!("{fname} expects a bracketed list '[e0, e1, ...]'"),
            ));
        };
        if elems.is_empty() || elems.len() > 8 {
            return Err(Error::at(
                arg.span,
                format!(
                    "{fname} expects 1 to 8 arguments (temp[0]..temp[7]), found {}",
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

    pub(super) fn stage_builtin_temp_pairs(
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
                    V2Expr::Unsafe { inner, .. }
                    | V2Expr::Unary { inner, .. }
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

    /// `is_using_stack_obj()` / `is_using_stack_obj(person)` (v3.3 Wave 7B-1): Test Sim
    /// Interacting With, whether the running person, or the person whose object ID `person`
    /// holds, lists the stack object among the objects it uses (`sims-vm`
    /// `primitives/interacting.rs`: operand byte 0 is 1 with an operand at bytes 1..=3, 0 for
    /// the running person). The primitive raises native error 0x05 when `me` is no person,
    /// whichever person it asks about, so an object's own tree (`me` the object) may call it
    /// only when the object is a person, and a tree that calls it needs a person runner
    /// (`capabilities.rs`), as one that names a person cell does. A `person` that is
    /// statically none (`self` of an object that is no person, a constant ID of 0 or less) is
    /// native error 0x1c, and refused.
    fn format_is_using_stack_obj(&mut self, args: &[CallArg], span: Span) -> Result<Call> {
        if matches!(self.tree_ctx, TreeContext::ObjectSelf) && !self.env.person_object {
            return Err(Error::at(
                span,
                "is_using_stack_obj() asks the running person: in an object's own tree 'me' is the object, which the primitive refuses (call it from a tree a Sim runs)",
            ));
        }
        match args {
            [] => Ok(Call::new("test_sim_interacting_with")),
            [person] => {
                // A person argument that is statically none (no object, or this object when
                // it is no person) is native error 0x1c: refuse it here.
                let no_person = match &person.value {
                    V2Expr::Ident(_, n) if self.is_self_ident(n) => (!self.env.person_object)
                        .then_some("'self' is this object, which is no person"),
                    other => match self.try_const_i16_air_operand(other)? {
                        Some((_, n)) if n <= 0 => Some("an object ID of 0 or less names no object"),
                        _ => None,
                    },
                };
                if let Some(why) = no_person {
                    return Err(Error::at(
                        person.span,
                        format!(
                            "is_using_stack_obj(person): {why}, so the primitive refuses it (pass a person's object ID)"
                        ),
                    ));
                }
                let (air, ty) = self.lower_value_expr(&person.value)?;
                if !(ty.is_object_handle() || i16_like(&ty)) {
                    return Err(Error::at(
                        person.span,
                        format!(
                            "is_using_stack_obj(person): 'person' must be an object handle or an i16 object ID, found '{}'",
                            self.env.display_value_type(&ty)
                        ),
                    ));
                }
                Ok(Call::new("test_sim_interacting_with").arg(air))
            }
            _ => Err(Error::at(
                span,
                "is_using_stack_obj() takes at most 1 argument (the person; none for the running person)",
            )),
        }
    }

    /// `x.is_type(GUID)` on an object handle: `test_object_type(guid, object: x)`.
    pub(super) fn format_is_type(
        &mut self,
        receiver: &V2Expr,
        args: &[CallArg],
        span: Span,
    ) -> Result<Call> {
        let [a] = args else {
            return Err(Error::at(
                span,
                "'.is_type(GUID)' expects exactly 1 argument",
            ));
        };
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
        Ok(Call::new("test_object_type")
            .arg(Opnd::hex(guid, 8))
            .key("object", obj))
    }

    pub(super) fn emit_sleep(&mut self, args: &[CallArg], span: Span) -> Result<()> {
        if args.len() != 1 {
            return Err(Error::at(
                span,
                "sleep(ticks) expects 1 positional argument",
            ));
        }
        let (ticks_air, _) = self.lower_value_expr(&args[0].value)?;
        self.sleep_span.get_or_insert(span);
        let cancel = if self.in_glue() {
            None
        } else {
            self.enclosing_cancel_flag()
        };
        if let Some((_, ref flag)) = cancel {
            let target_while = self
                .nearest_air_while_idx()
                .expect("enclosing cancel_flag implies an enclosing air while loop");
            self.open_if(mir::Cond::cmp(
                "my.person.priority",
                "==",
                mir::Opnd::Int(0),
            ));
            self.emit_store(flag, ":=", "1");
            self.emit_cleanups_down_to(target_while)?;
            self.emit(mir::Inst::brk(None));
            self.close();
        }
        self.emit(mir::Inst::prim("idle", vec![mir::Opnd::of(&ticks_air)]));
        if let Some((_, ref flag)) = cancel {
            let target_while = self
                .nearest_air_while_idx()
                .expect("enclosing cancel_flag implies an enclosing air while loop");
            self.open_if(mir::Cond::cmp(
                "my.person.priority",
                "==",
                mir::Opnd::Int(0),
            ));
            self.emit_store(flag, ":=", "1");
            self.emit_cleanups_down_to(target_while)?;
            self.emit(mir::Inst::brk(None));
            self.close();
        }
        Ok(())
    }
}
