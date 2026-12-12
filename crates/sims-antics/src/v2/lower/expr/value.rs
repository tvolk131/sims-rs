//! `lower_value_expr`: one value expression to an `.air` operand and its type.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Lowers a value-producing expression into an `.air` operand string + its [`ValueType`].
    pub(in crate::v2::lower) fn lower_value_expr(
        &mut self,
        expr: &V2Expr,
    ) -> Result<(String, ValueType)> {
        if matches!(expr, V2Expr::Call { .. } | V2Expr::Ident(..))
            && let Some(at) = self.option_literal_in(expr)
        {
            return Err(Error::at(
                at,
                "'Some(..)' / 'None' is an 'Option' return, not a value: a tree declaring '#[ret(temp = N)] -> Option<T>' returns one, and its caller binds the value ('if let Some(v) = f(..)', '.unwrap_or(d)')",
            ));
        }
        if let Some(res) = self.try_lower_mutex_value(expr)? {
            return Ok(res);
        }
        // `a.min(b)` / `a.max(b)` on plain `i16`s: the value `if a < b { a } else { b }`.
        if let Some(res) = self.lower_min_max_value(expr)? {
            return Ok(res);
        }
        if is_unwrap_adapter(expr) {
            // A scratch local the `unwrap_or` writes, as `let` would.
            let dest = self.fresh("__unwrap");
            self.emit_decl(&dest);
            let ty = self
                .try_lower_unwrap_into_local(expr, &dest, true)?
                .expect("an unwrap adapter");
            return Ok((dest, ty));
        }
        if matches!(expr, V2Expr::MethodCall { .. })
            && let Some(res) = self.try_lower_builder_value_expr(expr)?
        {
            return Ok(res);
        }
        match expr {
            V2Expr::Int(span, v) => {
                let n = i16::try_from(*v)
                    .map_err(|_| Error::at(*span, format!("integer {v} out of i16 range")))?;
                Ok((n.to_string(), ValueType::I16))
            }
            V2Expr::Bool(_, b) => Ok((if *b { "1" } else { "0" }.to_owned(), ValueType::Bool)),
            V2Expr::Path(span, segs) => {
                if let Some(r) = self.bcon_field_ref(expr) {
                    return Ok((r?.0, ValueType::I16));
                }
                if segs.len() != 2 {
                    return Err(Error::at(
                        *span,
                        format!("unsupported path expression '{}'", segs.join("::")),
                    ));
                }
                let (tname, vname) = (&segs[0], &segs[1]);
                if let Some(e) =
                    self.env
                        .lookup_enum(&self.owner_module, tname, self.in_object_scope)
                {
                    let &val = e.variants.get(vname).ok_or_else(|| {
                        Error::at(
                            *span,
                            format!("enum '{}' has no variant '{vname}'", e.display_name),
                        )
                    })?;
                    return Ok((val.to_string(), ValueType::Enum(e.canonical_key.clone())));
                }
                if let Some(bf) =
                    self.env
                        .lookup_bitflags(&self.owner_module, tname, self.in_object_scope)
                {
                    let mask = if vname == "None" {
                        0i16
                    } else if let Some(&bit) = bf.flags.get(vname) {
                        bit_to_mask(bit)
                    } else {
                        return Err(Error::at(
                            *span,
                            format!("bitflags '{}' has no flag '{vname}'", bf.display_name),
                        ));
                    };
                    return Ok((
                        mask.to_string(),
                        ValueType::Bitflags(bf.canonical_key.clone()),
                    ));
                }
                Err(Error::at(
                    *span,
                    format!("unknown enum or bitflags type '{tname}'"),
                ))
            }
            V2Expr::Ident(span, name) => {
                if let Some(binding) = self.lookup_var(name).cloned() {
                    return match binding {
                        Binding::Local { air_name, ty } => Ok((air_name, ty)),
                        Binding::Operand { air, ty, .. } => Ok((air, ty)),
                        Binding::ConstI16 { air, .. } => Ok((air, ValueType::I16)),
                        Binding::ConstBool(b) => {
                            Ok((if b { "1" } else { "0" }.to_owned(), ValueType::Bool))
                        }
                        Binding::ConstEnum { key, value } => {
                            Ok((value.to_string(), ValueType::Enum(key)))
                        }
                        Binding::ConstBitflag { key, mask, .. } => {
                            Ok((mask.to_string(), ValueType::Bitflags(key)))
                        }
                        Binding::AutonomousFlag => {
                            let tmp = self.fresh("auto");
                            self.emit_let(&tmp, mir::Opnd::Int(0));
                            self.open_if(mir::Cond::cmp("param[0]", "==", mir::Opnd::Int(1)));
                            self.emit_store(&tmp, ":=", "1");
                            self.close();
                            Ok((tmp, ValueType::Bool))
                        }
                        Binding::BhavParam { index, ty, .. } => {
                            // Counted as an ambient `param[index]` read is (a functional's
                            // header declares every word its body names).
                            self.note_param_word(index);
                            Ok((format!("param[{index}]"), ty))
                        }
                        Binding::ForeignObject { air_name } => Ok((air_name, ValueType::ObjectId)),
                        Binding::MutRef { .. } => Err(Error::at(
                            *span,
                            format!("use '*{name}' to read through '&mut' parameter '{name}'"),
                        )),
                        Binding::SelfHandle => match self.tree_ctx {
                            TreeContext::ObjectSelf => {
                                Ok(("my.id".to_owned(), ValueType::ObjectId))
                            }
                            TreeContext::SimOnObject { .. } => Ok((
                                if self.has_self_obj_local {
                                    "__self_obj".to_owned()
                                } else {
                                    "stack_obj".to_owned()
                                },
                                ValueType::ObjectId,
                            )),
                        },
                        Binding::SimHandle => Ok(("my.id".to_owned(), ValueType::ObjectId)),
                        Binding::Motive(_)
                        | Binding::Guid(_)
                        | Binding::Skill(_)
                        | Binding::Sound(_)
                        | Binding::Slot(_) => Err(Error::at(
                            *span,
                            format!("'{name}' cannot be used directly as a numeric value"),
                        )),
                    };
                }
                if self.is_self_ident(name) {
                    self.check_self_readable(name, *span)?;
                    return match self.tree_ctx {
                        TreeContext::ObjectSelf => Ok(("my.id".to_owned(), ValueType::ObjectId)),
                        TreeContext::SimOnObject { .. } => Ok((
                            if self.has_self_obj_local {
                                "__self_obj".to_owned()
                            } else {
                                "stack_obj".to_owned()
                            },
                            ValueType::ObjectId,
                        )),
                    };
                }
                if name == "sim" && matches!(self.tree_ctx, TreeContext::ObjectSelf) {
                    return Err(Error::at(
                        *span,
                        "'sim' is not available in init/main (object lifecycle context)",
                    ));
                }
                if let Some(v) = self.const_item(name) {
                    let n = i16::try_from(v).map_err(|_| {
                        Error::at(
                            *span,
                            format!(
                                "const '{name}' ({v:#x}) does not fit in i16; use it where a GUID is expected"
                            ),
                        )
                    })?;
                    return Ok((n.to_string(), ValueType::I16));
                }
                if name == "stack_obj" {
                    return Ok(("stack_obj".to_owned(), ValueType::ObjectId));
                }
                if self.env.i16_params.contains_key(name) {
                    return Ok((format!("bcon.{name}"), ValueType::I16));
                }
                if let Some(&b) = self.env.bool_params.get(name) {
                    return Ok((if b { "1" } else { "0" }.to_owned(), ValueType::Bool));
                }
                if name == "error" {
                    return Err(Error::at(
                        *span,
                        "unknown identifier 'error' (the error exit is 'panic!();')",
                    ));
                }
                if name == crate::v2::temp_args::WITH_TEMPS {
                    return Err(Error::at(
                        *span,
                        "'call_with_temps!(..)' calls a tree or an 'extern mod' fn with the caller's temps as its arguments: write it around that call alone",
                    ));
                }
                if name == crate::v2::temp_args::TEMPS
                    && !crate::v2::temp_args::pass_through_allowed()
                {
                    return Err(crate::v2::temp_args::retired_pass_through(*span));
                }
                if name == crate::v2::temp_args::STAGED {
                    return Err(Error::at(
                        *span,
                        "'temps(..)' stages the arguments of a call to a tree or library fn that takes them in the temps: write it as that call's last argument",
                    ));
                }
                Err(Error::at(*span, format!("unknown identifier '{name}'")))
            }
            V2Expr::Deref { span, inner } => {
                let lval = self.resolve_lvalue(&V2Expr::Deref {
                    span: *span,
                    inner: inner.clone(),
                })?;
                self.read_lvalue(&lval)
            }
            // `neighborhood.tutorial_house`: a named word of the neighborhood's data, read as
            // `neighborhood.data[N]` is.
            V2Expr::Field { .. } if let Some(n) = self.neighborhood_named_word(expr) => {
                Ok((format!("scope(34, {n})"), ValueType::I16))
            }
            V2Expr::Field { span, base, field } => {
                if let Some(r) = self.bcon_field_ref(expr) {
                    return Ok((r?.0, ValueType::I16));
                }
                // Handle read-only properties like `sim.id`, `sim.priority`, `self.id`, `self.room`
                if let V2Expr::Ident(bspan, bname) = base.as_ref() {
                    if self.is_my_ident(bname) {
                        return match field.as_str() {
                            "id" => Ok(("my.id".to_owned(), ValueType::ObjectId)),
                            "priority" => Ok(("my.person.priority".to_owned(), ValueType::I16)),
                            "room" => Ok(("my.room".to_owned(), ValueType::I16)),
                            "hand" => Ok(("my.slot[0]".to_owned(), ValueType::ObjectId)),
                            "age" => Ok(("my.person[58]".to_owned(), ValueType::I16)),
                            "visitor_kind" => Ok(("my.person[32]".to_owned(), ValueType::I16)),
                            other if let Some(w) = sim_person_word(other) => {
                                Ok((format!("my.person[{}]", w.index), w.value_type()))
                            }
                            // The named object-data words (`container` is word 2, the object
                            // whose slot holds the Sim).
                            other if let Some(w) = object_data_word(other) => {
                                Ok((format!("my.data[{}]", w.index), w.value_type()))
                            }
                            other => Err(Error::at(
                                *span,
                                format!(
                                    "unknown Sim property '{bname}.{other}' (expected motive, skill, personality, id, priority, room, hand, age, visitor_kind, a named person word (posture, job_level, gender_kind, date_partner, ...), a named object-data word (container, facing, flags, value, ...), attr[i], data[i], slot[i], or person[i]; use 'self.<state>' for object state)"
                                ),
                            )),
                        };
                    }
                    if bname == "sim" && matches!(self.tree_ctx, TreeContext::ObjectSelf) {
                        return Err(Error::at(
                            *bspan,
                            "'sim' is not available in an object lifecycle hook ('impl Object') or object-only '#[bhav] fn'",
                        ));
                    }
                    // `self.id` and `self.room` read their words (data 11 and 29) by name.
                    if self.is_self_ident(bname) {
                        self.check_self_readable(bname, *bspan)?;
                        match field.as_str() {
                            "id" => {
                                return self
                                    .read_lvalue(&self.self_cell("id", ValueType::ObjectId));
                            }
                            "room" => {
                                return self.read_lvalue(&self.self_cell("room", ValueType::I16));
                            }
                            _ => {}
                        }
                    }
                }
                // `h.neighbor.<name>`: the neighborhood record the handle names, read through
                // the stack object.
                if let V2Expr::Field {
                    base: root,
                    field: middle,
                    ..
                } = base.as_ref()
                    && middle == "neighbor"
                    && let V2Expr::Ident(_, rname) = root.as_ref()
                    && !self.handle_has_state(rname, "neighbor")
                {
                    let Some((cell, ty)) = neighbor_cell(field) else {
                        return Err(Error::at(
                            *span,
                            format!(
                                "unknown neighbor field '{field}' (expected person_on_lot, in_selected_family, age, friend_count, family_house, family_friend_count, a named person word (family, gender_kind, job_type, fame, ...), field[i], or person[i])"
                            ),
                        ));
                    };
                    return self.read_neighbor_cell(rname, *span, &cell, ty);
                }
                if let V2Expr::Ident(_, bname) = base.as_ref()
                    && let Some(word) = definition_field(field)
                    && !self.handle_has_state(bname, field)
                    && let Some(read) = self.read_stack_object_cell(
                        bname,
                        *span,
                        &format!("scope(21, {word})"),
                        ValueType::I16,
                    )?
                {
                    return Ok(read);
                }
                let lval = self.resolve_lvalue(expr)?;
                self.read_lvalue(&lval)
            }
            // `x.has_function[N]`: whether the stack object's definition names a tree for
            // function N (`sims-vm` `memory.rs` scope 35), read through the stack object.
            V2Expr::Index { span, base, index }
                if matches!(base.as_ref(), V2Expr::Field { base: root, field, .. }
                    if field == "has_function" && matches!(root.as_ref(), V2Expr::Ident(..))) =>
            {
                let V2Expr::Field { base: root, .. } = base.as_ref() else {
                    unreachable!("matched above");
                };
                let V2Expr::Ident(_, rname) = root.as_ref() else {
                    unreachable!("matched above");
                };
                let n = self.eval_builtin_int(index, "has_function index", 0, 255)?;
                match self.read_stack_object_cell(
                    rname,
                    *span,
                    &format!("scope(35, {n})"),
                    ValueType::Bool,
                )? {
                    Some(read) => Ok(read),
                    None => Err(Error::at(
                        *span,
                        format!(
                            "'{rname}.has_function[..]' needs an object handle ('self', 'stack_obj', or an object variable)"
                        ),
                    )),
                }
            }
            // `h.definition[N]`: word N of the object's definition (`sims-vm` `memory.rs` scope
            // 21, 108 words), read through the stack object like a named definition field.
            V2Expr::Index { span, base, index } if self.definition_words_handle(base).is_some() => {
                let rname = self.definition_words_handle(base).expect("matched above");
                let n = self.eval_builtin_int(index, "definition index", 0, 107)?;
                match self.read_stack_object_cell(
                    rname,
                    *span,
                    &format!("scope(21, {n})"),
                    ValueType::I16,
                )? {
                    Some(read) => Ok(read),
                    None => Err(Error::at(
                        *span,
                        format!(
                            "'{rname}.definition[..]' needs an object handle ('self', 'stack_obj', or an object variable)"
                        ),
                    )),
                }
            }
            // `neighborhood.data[N]`: word N of the neighborhood's sixteen (scope 34; 1 to 15,
            // a value with no word behind it).
            V2Expr::Index { base, index, .. } if self.is_neighborhood_data(base) => {
                let n = self.eval_builtin_int(index, "neighborhood.data index", 1, 15)?;
                Ok((format!("scope(34, {n})"), ValueType::I16))
            }
            // `h.neighbor.field[i]` and `h.neighbor.person[i]`.
            V2Expr::Index { span, base, index }
                if matches!(base.as_ref(), V2Expr::Field { base: mid, field, .. }
                    if neighbor_indexed_scope(field).is_some()
                        && matches!(mid.as_ref(), V2Expr::Field { base: root, field: m, .. }
                            if m == "neighbor"
                                && matches!(root.as_ref(), V2Expr::Ident(_, r) if !self.handle_has_state(r, "neighbor")))) =>
            {
                let V2Expr::Field {
                    base: mid, field, ..
                } = base.as_ref()
                else {
                    unreachable!("matched above");
                };
                let V2Expr::Field { base: root, .. } = mid.as_ref() else {
                    unreachable!("matched above");
                };
                let V2Expr::Ident(_, rname) = root.as_ref() else {
                    unreachable!("matched above");
                };
                let (scope, hi) = neighbor_indexed_scope(field).expect("matched above");
                let i = self.eval_builtin_int(index, &format!("neighbor.{field} index"), 0, hi)?;
                self.read_neighbor_cell(
                    rname,
                    *span,
                    &format!("scope({scope}, {i})"),
                    ValueType::I16,
                )
            }
            V2Expr::Index { span, base, index }
                if matches!(base.as_ref(), V2Expr::Ident(_, n) if n == "local")
                    && self.lookup_var("local").is_none() =>
            {
                self.read_frame_local_slot(*span, index)
            }
            V2Expr::Index { .. } if let Some(r) = self.bcon_field_ref(expr) => {
                Ok((r?.0, ValueType::I16))
            }
            V2Expr::Index { .. } => {
                let lval = self.resolve_lvalue(expr)?;
                self.read_lvalue(&lval)
            }
            V2Expr::Match {
                span,
                scrutinee,
                arms,
            } => self.lower_match_expr(*span, scrutinee, arms, None, false),
            V2Expr::If {
                span,
                cond,
                then_value,
                else_value,
            } => self.lower_if_expr(*span, cond, then_value, else_value, None, false),
            V2Expr::Block { span, .. } => Err(Error::at(
                *span,
                "a diverging '{ ..; return ..; }' branch can only be a branch of 'let x = if ..' or 'let x = match ..'",
            )),
            V2Expr::Unsafe { inner, .. } => self.lower_value_expr(inner),
            V2Expr::Unary { span, op, inner } => match op {
                V2UnaryOp::Not => {
                    let tmp = self.fresh("not");
                    self.emit_let(&tmp, mir::Opnd::Int(0));
                    self.emit_bool_into_local(expr, &tmp)?;
                    Ok((tmp, ValueType::Bool))
                }
                V2UnaryOp::Neg => {
                    if let V2Expr::Int(_, v) = inner.as_ref() {
                        let n = v
                            .checked_neg()
                            .and_then(|x| i16::try_from(x).ok())
                            .ok_or_else(|| {
                                Error::at(*span, format!("negated integer -{v} out of i16 range"))
                            })?;
                        return Ok((n.to_string(), ValueType::I16));
                    }
                    let tmp = self.fresh("neg");
                    let ty = self.lower_arith_into_dest(expr, &tmp, true)?;
                    Ok((tmp, ty))
                }
                // `e as i16`: the operand of `e` itself, retyped (no `.air` nodes).
                V2UnaryOp::AsI16 => {
                    if let Some(b) = self.try_eval_cast_bool(inner) {
                        return Ok((i16::from(b).to_string(), ValueType::I16));
                    }
                    let (air, ty) = self.lower_value_expr(inner)?;
                    self.check_as_i16_source(*span, &ty)?;
                    // A bool word may hold any nonzero value (a visitor's person word 32 is
                    // 2 for some), so only a constant bool converts in place, and
                    // `h.has_function[N]`, which the engine computes as exactly 0 or 1 (`sims-vm`
                    // `memory.rs` scope 35; a copy of it through a moved cursor is that value).
                    if ty == ValueType::Bool
                        && air != "0"
                        && air != "1"
                        && !is_has_function_read(inner)
                    {
                        return Err(Error::at(
                            *span,
                            "'as i16' converts only a constant bool (a bool word may hold any nonzero value); write 'if b { 1 } else { 0 }'",
                        ));
                    }
                    Ok((air, ValueType::I16))
                }
            },
            V2Expr::Binary { op, .. } => match op {
                V2BinOp::And
                | V2BinOp::Or
                | V2BinOp::Eq
                | V2BinOp::Ne
                | V2BinOp::Lt
                | V2BinOp::Le
                | V2BinOp::Gt
                | V2BinOp::Ge
                | V2BinOp::FlagTest => {
                    let tmp = self.fresh("bool");
                    self.emit_let(&tmp, mir::Opnd::Int(0));
                    self.emit_bool_into_local(expr, &tmp)?;
                    Ok((tmp, ValueType::Bool))
                }
                V2BinOp::Add
                | V2BinOp::Sub
                | V2BinOp::Mul
                | V2BinOp::Div
                | V2BinOp::Mod
                | V2BinOp::BitAnd
                | V2BinOp::BitOr
                | V2BinOp::BitXor => {
                    // Constant-fold pure Bitflags expressions into an immediate literal!
                    if let Some((key, mask, _)) = self.try_eval_any_const_bitflag(expr)? {
                        return Ok((mask.to_string(), ValueType::Bitflags(key)));
                    }
                    let tmp = self.fresh("arith");
                    let ty = self.lower_arith_into_dest(expr, &tmp, true)?;
                    Ok((tmp, ty))
                }
            },
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } => {
                if let Some(target) = self.raw_conversion_target(callee) {
                    return self.lower_from_raw(*span, target, type_args, args);
                }
                if !type_args.is_empty() {
                    return Err(Error::at(
                        *span,
                        "type arguments are only supported on 'CreateObject::typed::<T>', 'find_best_object::<T>', and 'objects_of::<T>'",
                    ));
                }
                if let Some(sig) = self.resolve_callable(callee, *span)? {
                    return self.lower_callable_value(&sig, args, *span, false, false);
                }
                if let V2Expr::Ident(_, fname) = callee.as_ref() {
                    // `job_field(F)`: field F of the job `temp[0]` (career) and `temp[1]` (level)
                    // name as they are where it is read (`sims-vm` `memory.rs` scope 33), as a
                    // plain operand a compare or store reads in place.
                    if fname == "job_field"
                        && self
                            .env
                            .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                            .is_none()
                    {
                        let [field] = args.as_slice() else {
                            return Err(Error::at(
                                *span,
                                "job_field(field) expects exactly 1 argument",
                            ));
                        };
                        let f = self.eval_builtin_int(&field.value, "job_field field", 0, 32767)?;
                        return Ok((format!("scope(33, {f})"), ValueType::I16));
                    }
                    if fname == "job_data"
                        && self
                            .env
                            .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                            .is_none()
                    {
                        return self.lower_job_data(args, *span);
                    }
                    if fname == "distance_to"
                        && self
                            .env
                            .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                            .is_none()
                    {
                        return self.lower_distance_to(args, *span);
                    }
                    if let Some((name, call_span, call_args)) = self.direction_call(expr)? {
                        return self.lower_direction_value(name, call_args, call_span);
                    }
                    let is_random_mut_pair = fname == "random"
                        && matches!(args.as_slice(), [first, _] if matches!(first.value, V2Expr::MutRef { .. }));
                    if fname == "random"
                        && !is_random_mut_pair
                        && self
                            .env
                            .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                            .is_none()
                        && !self.user_callable_named(callee, *span)?
                    {
                        return self.lower_random_expr(args, *span);
                    }
                    if is_random_mut_pair && self.is_builtin_random(callee, *span)? {
                        return Err(Error::at(*span, crate::v2::lower::stmt::RANDOM_NEVER_FAILS));
                    }
                    if matches!(
                        fname.as_str(),
                        "can_afford" | "debit_funds" | "credit_funds"
                    ) || (matches!(fname.as_str(), "find_best_object" | "expr")
                        && !self.user_callable_named(callee, *span)?)
                    {
                        let tmp = self.fresh("call");
                        self.emit_let(&tmp, mir::Opnd::Int(0));
                        self.emit_bool_into_local(expr, &tmp)?;
                        return Ok((tmp, ValueType::Bool));
                    }
                    if let Some((fn_mod, fn_decl, is_local)) =
                        self.env
                            .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                    {
                        option_helper_value_misuse(&fn_decl, *span)?;
                        let ret = self
                            .inline_helper_call(&fn_mod, &fn_decl, is_local, args, *span, false)?;
                        let (rv, vty) = ret.ok_or_else(|| {
                            Error::at(
                                *span,
                                format!("void helper function '{fname}' does not return a value"),
                            )
                        })?;
                        return Ok((rv, vty));
                    }
                    if is_prim_builtin_name(fname) {
                        let tmp = self.fresh("call");
                        self.emit_let(&tmp, mir::Opnd::Int(0));
                        self.emit_bool_into_local(expr, &tmp)?;
                        return Ok((tmp, ValueType::Bool));
                    }
                }
                Err(Error::at(*span, "unsupported value call expression"))
            }
            V2Expr::MethodCall {
                method, type_args, ..
            } if (method == "is_type" && type_args.is_empty())
                || matches!(method.as_str(), "debit_funds" | "credit_funds" | "remove") =>
            {
                let tmp = self.fresh("call");
                self.emit_let(&tmp, mir::Opnd::Int(0));
                self.emit_bool_into_local(expr, &tmp)?;
                Ok((tmp, ValueType::Bool))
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
                let tmp = self.fresh("rf");
                self.emit_let(&tmp, mir::Opnd::Int(0));
                self.emit_run_functional(receiver, args, *span, Some(&tmp), change_icon)?;
                Ok((tmp, ValueType::Bool))
            }
            V2Expr::MethodCall { method, .. } if is_bitflag_predicate(method) => {
                let tmp = self.fresh("bf");
                self.emit_let(&tmp, mir::Opnd::Int(0));
                self.emit_bool_into_local(expr, &tmp)?;
                Ok((tmp, ValueType::Bool))
            }
            V2Expr::MethodCall { span, method, .. }
                if matches!(method.as_str(), "set_bit" | "clear_bit") =>
            {
                Err(Error::at(
                    *span,
                    format!(
                        "'.{method}(...)' is a statement and cannot be used as a value expression"
                    ),
                ))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if !is_self_builtin_method(method)
                && (self.is_self_receiver_expr(receiver)
                    || self.is_stack_obj_receiver_expr(receiver)) =>
            {
                if !type_args.is_empty() {
                    return Err(Error::at(
                        *span,
                        format!("'.{method}()' does not accept type arguments"),
                    ));
                }
                if let Some((sig, wrap)) = self.resolve_method_callable(receiver, method, *span)? {
                    return self
                        .lower_callable_value_wrapped(&sig, args, *span, false, false, wrap);
                }
                if self.is_self_receiver_expr(receiver)
                    && let Some((fn_mod, fn_decl, is_local)) =
                        self.env
                            .lookup_fn(&self.owner_module, method, self.in_object_scope)
                {
                    option_helper_value_misuse(&fn_decl, *span)?;
                    let ret =
                        self.inline_helper_call(&fn_mod, &fn_decl, is_local, args, *span, true)?;
                    let (rv, vty) = ret.ok_or_else(|| {
                        Error::at(
                            *span,
                            format!("void helper function '{method}' does not return a value"),
                        )
                    })?;
                    return Ok((rv, vty));
                }
                Err(crate::v2::lower::stmt::unknown_method(method, *span))
            }
            V2Expr::Try { span, inner, .. } => {
                if let Some(ty) = self.option_helper_some_type(inner)? {
                    return self.lower_option_helper_try(*span, inner, ty);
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
                        return Err(Error::at(*span, crate::v2::lower::stmt::RANDOM_NEVER_FAILS));
                    }
                    if let Some(sig) = self.resolve_callable(callee, *cspan)? {
                        return self.lower_callable_value(&sig, args, *cspan, true, false);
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
                    return self
                        .lower_callable_value_wrapped(&sig, args, *cspan, true, false, wrap);
                }
                Err(Error::at(
                    *span,
                    "'?' in an expression needs a call to an 'extern mod' fn or '#[bhav] fn' (use 'cond?;' as a statement for plain bool checks)",
                ))
            }
            V2Expr::Array(span, _) => Err(Error::at(
                *span,
                "array literals '[...]' are only supported in 'RunTreeByName::...args([...])' and 'generic_call(..., [...])'",
            )),
            V2Expr::MethodCall { span, .. } if iter_combinator_misuse(expr).is_some() => Err(
                Error::at(*span, iter_combinator_misuse(expr).unwrap_or_default()),
            ),
            other => Err(Error::at(
                other.span(),
                "expression cannot be evaluated as a value",
            )),
        }
    }
}
