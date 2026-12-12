//! Value operands: job data, stack-object and neighbor cells, snapshots, distances, random values and raw conversions.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// `job_data(career, level, field)`: scope 33 reads a field of a career level, the career
    /// taken from `temp[0]` and the level from `temp[1]`. Both temps are overwritten.
    pub(in crate::v2::lower) fn lower_job_data(
        &mut self,
        args: &[CallArg],
        span: Span,
    ) -> Result<(String, ValueType)> {
        let [career_arg, level_arg, field_arg] = args else {
            return Err(Error::at(
                span,
                "job_data(career, level, field) expects exactly 3 arguments",
            ));
        };
        let mut career = self.lower_job_operand("career", career_arg)?;
        if !self.is_pure_single_operand(&level_arg.value) {
            career = self.snapshot_operand(career, "job_career");
        }
        let mut level = self.lower_job_operand("level", level_arg)?;
        let field = self.eval_builtin_int(&field_arg.value, "job_data field", 0, 32767)?;
        // The career's staging writes `temp[0]` first: a level that reads it (job data reads
        // both temps) is copied before.
        if reads_temp0(&level) {
            level = self.snapshot_operand(level, "job_level");
        }
        self.emit_store("temp[0]", ":=", &career);
        self.emit_store("temp[1]", ":=", &level);
        let tmp = self.fresh("job");
        self.emit_let(&tmp, mir::Opnd::scope(33, field));
        Ok((tmp, ValueType::I16))
    }

    /// Whether `handle.<field>` names a state of the object `handle` is (which then wins over an
    /// engine field of the same name).
    pub(in crate::v2::lower) fn handle_has_state(&self, handle: &str, field: &str) -> bool {
        if self.is_self_ident(handle) {
            return self.env.states.contains_key(field);
        }
        match self.lookup_var(handle) {
            Some(
                Binding::Local {
                    ty: ValueType::ObjectRef(key),
                    ..
                }
                | Binding::BhavParam {
                    ty: ValueType::ObjectRef(key),
                    ..
                },
            ) => self
                .env
                .object_schemas
                .get(key)
                .is_some_and(|s| s.states.contains_key(field)),
            _ => false,
        }
    }

    /// Whether a definition cell (`scope(21, ..)`, `scope(35, ..)`) of `handle` is read in place,
    /// with no cursor switch (see [`Self::read_stack_object_cell`]).
    pub(in crate::v2::lower) fn definition_cell_in_place(&self, handle: &str) -> bool {
        handle == "stack_obj"
            || (self.is_self_keyword(handle)
                && !self.inherit_tree
                && matches!(self.tree_ctx, TreeContext::SimOnObject { .. })
                && self.self_stack_target() == "stack_obj")
    }

    /// Reads `cell`, a cell of the stack object (`scope(21, ..)`, `scope(35, ..)`), for the object
    /// `handle` names: in place when that is the stack object, else with the stack object moved
    /// to it and put back. `None` when `handle` is no object handle. A Sim handle (`sim`, `me`
    /// in a Sim tree) is refused: it is `my.`, not reached through the stack object, so a tree
    /// that never moves the cursor keeps no entry save to put it back with.
    pub(in crate::v2::lower) fn read_stack_object_cell(
        &mut self,
        handle: &str,
        span: Span,
        cell: &str,
        ty: ValueType,
    ) -> Result<Option<(String, ValueType)>> {
        let direct = |ty| LValue::Direct {
            air: cell.to_owned(),
            ty,
        };
        let foreign = |obj_air: &str, ty| LValue::ForeignCell {
            obj_air: obj_air.to_owned(),
            cell: cell.to_owned(),
            setup: None,
            ty,
        };
        let lval = if handle == "stack_obj" {
            direct(ty)
        } else if self.is_self_keyword(handle) {
            if self.inherit_tree {
                return Err(Error::at(
                    span,
                    "a tree that takes 'me' runs on whichever object calls it; read the field through 'me' or 'stack_obj'",
                ));
            }
            self.check_self_readable(handle, span)?;
            match self.tree_ctx {
                TreeContext::ObjectSelf => foreign("my.id", ty),
                TreeContext::SimOnObject { .. } => match self.self_stack_target() {
                    "stack_obj" => direct(ty),
                    target => foreign(target, ty),
                },
            }
        } else if self.is_frame_me(handle)
            && !self.is_my_ident(handle)
            && matches!(self.tree_ctx, TreeContext::ObjectSelf)
        {
            // In an object's own tree `me` is the running object, as `self` is.
            foreign("my.id", ty)
        } else if self.is_my_ident(handle) || self.is_frame_me(handle) {
            return Err(Error::at(
                span,
                format!(
                    "'{handle}' is read through 'my.', not the stack object: select it first ('stack_obj = {handle};') and read the field on 'stack_obj'"
                ),
            ));
        } else if let Some((obj_air, _)) = self.object_handle_air(handle) {
            foreign(&obj_air, ty)
        } else {
            return Ok(None);
        };
        self.read_lvalue(&lval).map(Some)
    }

    /// A neighbor cell (`scope(24, ..)`, `scope(32, ..)`), read through the stack object like a
    /// definition cell.
    pub(super) fn read_neighbor_cell(
        &mut self,
        handle: &str,
        span: Span,
        cell: &str,
        ty: ValueType,
    ) -> Result<(String, ValueType)> {
        self.read_stack_object_cell(handle, span, cell, ty)?
            .ok_or_else(|| {
                Error::at(
                    span,
                    format!(
                        "'{handle}.neighbor' needs an object handle holding a neighbor ('stack_obj' after 'set_to_next(neighbor)', or an object variable)"
                    ),
                )
            })
    }

    pub(in crate::v2::lower) fn lower_job_operand(
        &mut self,
        key: &str,
        arg: &CallArg,
    ) -> Result<String> {
        let (air, ty) = self.lower_value_expr(&arg.value)?;
        if !i16_like(&ty) {
            return Err(Error::at(
                arg.span,
                format!("job_data {key} must be an i16"),
            ));
        }
        // A runtime (`extern bcon`) read faults on a missing chunk: as for a call argument, it is
        // read now, so the fault cannot follow a partial staging of the temps.
        Ok(if air.starts_with("bcon[") {
            self.snapshot_operand(air, &format!("job_{key}"))
        } else {
            air
        })
    }

    /// `air` copied into a fresh local, unless it is a literal (which nothing can change).
    pub(in crate::v2::lower) fn snapshot_operand(&mut self, air: String, prefix: &str) -> String {
        if air.parse::<i64>().is_ok() {
            return air;
        }
        let copy = self.fresh(prefix);
        self.emit_let(&copy, &air);
        copy
    }

    /// `distance_to(target)`: Get Distance To measures from the running object to `target`,
    /// returning the distance in a fresh local. For `.from(...)` / `.temp(...)`, use
    /// `Distance::to(target)...get()`.
    pub(in crate::v2::lower) fn lower_distance_to(
        &mut self,
        args: &[CallArg],
        span: Span,
    ) -> Result<(String, ValueType)> {
        let [target_arg] = args else {
            return Err(Error::at(
                span,
                "distance_to(target) expects 1 argument in value position (use 'distance_to(&mut out, target);' as a statement, or 'Distance::to(target).from(...).temp(...).get()')",
            ));
        };
        self.lower_distance_core(target_arg, None, None)
    }

    pub(in crate::v2::lower) fn lower_distance_core(
        &mut self,
        target_arg: &CallArg,
        from_arg: Option<&CallArg>,
        temp_arg: Option<&CallArg>,
    ) -> Result<(String, ValueType)> {
        let temp = self.emit_get_distance_to(target_arg, from_arg, temp_arg)?;
        let tmp = self.fresh("dist");
        self.emit_let(&tmp, mir::Opnd::temp(temp));
        self.record_option_alias(&tmp);
        Ok((tmp, ValueType::I16))
    }

    /// `distance_to(&mut out, target);` / `Distance::to(target)...into(&mut out);`: measures into
    /// `temp[n]` and stores directly into `out` without allocating an extra local.
    pub(in crate::v2::lower) fn lower_distance_into_place(
        &mut self,
        out_arg: &CallArg,
        target_arg: &CallArg,
        from_arg: Option<&CallArg>,
        temp_arg: Option<&CallArg>,
    ) -> Result<()> {
        let place = require_mut_ref(out_arg, "distance_to / Distance::into")?;
        self.reject_read_only_sim_slot(place)?;
        self.check_place_mutable(place, out_arg.span, "write distance into 'self'")?;
        let mut lval = self.resolve_borrowed_lvalue(place)?;
        if let LValue::Direct { air, .. } = &lval {
            let air = air.clone();
            self.forget_saved_self(&air);
        }
        if !i16_like(lval.value_type()) {
            return Err(Error::at(
                out_arg.span,
                format!(
                    "distance_to(&mut out, ...) requires an i16 target, found '{}'",
                    self.env.display_value_type(lval.value_type())
                ),
            ));
        }
        let args_may_move_cursor = self.expr_may_move_cursor(&target_arg.value)
            || from_arg.is_some_and(|a| self.expr_may_move_cursor(&a.value));
        let args_may_mutate = !self.is_pure_single_operand(&target_arg.value)
            || from_arg.is_some_and(|a| !self.is_pure_single_operand(&a.value));
        // Hold the borrowed object handle and any dynamic index before evaluating `target`/`from`
        // (and before `get_distance_to` overwrites `temp[n]`), mirroring `&mut` helper arguments.
        if let LValue::Direct { air, ty } = &lval
            && air != "stack_obj"
            && reads_stack_obj(air)
            && args_may_move_cursor
        {
            let snap = self.fresh("dist_out_obj");
            self.emit_let(&snap, "stack_obj");
            self.stack_cell_refs.push(snap.clone());
            lval = LValue::ForeignCell {
                obj_air: snap,
                cell: air.clone(),
                setup: None,
                ty: ty.clone(),
            };
        } else {
            match &mut lval {
                LValue::ForeignAttr { obj_air, .. } | LValue::ForeignCell { obj_air, .. } => {
                    let is_cursor = obj_air == "stack_obj";
                    let needs_snap = (is_cursor && args_may_move_cursor)
                        || (!is_cursor && obj_air != "__self_obj" && args_may_mutate);
                    if needs_snap {
                        let snap = self.fresh("dist_out_obj");
                        self.emit_let(&snap, &*obj_air);
                        if is_cursor {
                            self.stack_cell_refs.push(snap.clone());
                        }
                        *obj_air = snap;
                    }
                }
                LValue::Direct { .. } => {}
            }
        }
        if let LValue::ForeignCell {
            setup: Some(setup), ..
        } = &mut lval
            && !setup.is_int()
            && (args_may_mutate || setup.is_temp())
        {
            let snap = self.fresh("dist_out_idx");
            self.emit_let(&snap, setup.clone());
            *setup = mir::Opnd::of(&snap);
        }
        let temp = self.emit_get_distance_to(target_arg, from_arg, temp_arg)?;
        self.emit_lvalue_assign(&lval, V2AssignOp::Set, &format!("temp[{temp}]"))
    }

    fn emit_get_distance_to(
        &mut self,
        target_arg: &CallArg,
        from_arg: Option<&CallArg>,
        temp_arg: Option<&CallArg>,
    ) -> Result<i64> {
        let mut target = self.lower_distance_handle("target", target_arg)?;
        // The target is read when `stack_obj` moves, after `from` is lowered: a `from` that may
        // write anything gets a copy of the target first.
        // That includes `stack_obj` itself, which a `from` that moves and restores the stack
        // object (a nested `distance_to`) leaves pointing elsewhere.
        if from_arg.is_some_and(|a| !self.pure_measure_operand(&a.value)) {
            target = self.snapshot_operand(target, "dist_target");
        }
        let mut from = match from_arg {
            Some(arg) => Some(self.lower_distance_handle("from", arg)?),
            None => None,
        };
        let temp = match temp_arg {
            Some(arg) => self.eval_builtin_int(&arg.value, "distance_to temp", 0, 7)?,
            None => 0,
        };
        let moves = target != "stack_obj";
        // `from` is read after `stack_obj` moves to the target: one that names the stack object
        // (`stack_obj`, or a `stack.` cell such as `stack.id`) is copied before the move.
        if moves && let Some(f) = from.take() {
            let stack_relative = f.contains("stack.") || reads_stack_obj(&f);
            from = Some(if stack_relative {
                self.snapshot_operand(f, "dist_from")
            } else {
                f
            });
        }
        let saved = if moves {
            let saved = self.save_stack_obj_for_move();
            self.stack_op(mir::StackObjOp::Set(&target));
            saved
        } else {
            None
        };
        self.emit(mir::Inst::prim_from(
            "get_distance_to",
            vec![mir::Opnd::temp(temp)],
            from.as_deref(),
        ));
        if moves {
            self.emit_restore_stack_obj(saved.as_deref());
        }
        Ok(temp)
    }

    /// `random(n)`: draws a uniform integer in `0..n` into a fresh local (`random(tmp, n)`).
    pub(in crate::v2::lower) fn lower_random_expr(
        &mut self,
        args: &[CallArg],
        span: Span,
    ) -> Result<(String, ValueType)> {
        let [range] = args else {
            return Err(Error::at(
                span,
                "random(n) expects 1 argument in value position (use 'random(&mut dst, n);' as a statement)",
            ));
        };
        let (mut range_air, range_ty) = self.lower_value_expr(&range.value)?;
        if !i16_like(&range_ty) {
            return Err(Error::at(range.span, "random(n): 'n' must be an i16"));
        }
        if range_air.starts_with("global[") {
            let tmp = self.fresh("rnd_range");
            self.emit_let(&tmp, &range_air);
            range_air = tmp;
        }
        let dst = self.fresh("rand");
        self.emit_decl(&dst);
        self.emit(mir::Inst::prim(
            "random",
            vec![mir::Opnd::of(&dst), mir::Opnd::of(&range_air)],
        ));
        Ok((dst, ValueType::I16))
    }

    pub(in crate::v2::lower) fn lower_distance_handle(
        &mut self,
        key: &str,
        arg: &CallArg,
    ) -> Result<String> {
        let (air, ty) = self.lower_value_expr(&arg.value)?;
        // The node reads its `from` operand as an object ID: an `i16` word holding one is as
        // good as a handle.
        if !ty.is_object_handle() && !(key == "from" && i16_like(&ty)) {
            let what = if key == "from" {
                "an object or an i16 object ID"
            } else {
                "an object"
            };
            return Err(Error::at(
                arg.span,
                format!(
                    "distance_to {key} must be {what}, found '{}'",
                    self.env.display_value_type(&ty)
                ),
            ));
        }
        Ok(air)
    }

    /// The type `T` of a `T::from_raw(..)` call, when `T` names an enum or bitflags type in
    /// scope (`from_raw` is a built-in conversion, not a user function).
    pub(in crate::v2::lower) fn raw_conversion_target(&self, callee: &V2Expr) -> Option<ValueType> {
        let V2Expr::Path(_, segs) = callee else {
            return None;
        };
        let [tname, method] = segs.as_slice() else {
            return None;
        };
        if method != "from_raw" {
            return None;
        }
        // An `extern mod` named like the type owns the path, in every position: the call
        // then resolves (or fails) as that module's fn.
        if self
            .env
            .lookup_extern_mod(&self.owner_module, tname, self.in_object_scope)
            .is_some()
        {
            return None;
        }
        match self
            .env
            .lookup_named_type(&self.owner_module, tname, self.in_object_scope)?
        {
            ResolvedNamedType::Enum(k) if self.env.all_enums.contains_key(&k) => {
                Some(ValueType::Enum(k))
            }
            ResolvedNamedType::Bitflags(k) if self.env.all_bitflags.contains_key(&k) => {
                Some(ValueType::Bitflags(k))
            }
            _ => None,
        }
    }

    /// `T::from_raw(e)`: the operand of the `i16` expression `e`, typed `T` (no `.air` nodes),
    /// for a bitflags type or a `std::engine` enum. Any word is accepted: engine enums stay
    /// open, so a `match` on one needs a `_` arm.
    pub(in crate::v2::lower) fn lower_from_raw(
        &mut self,
        span: Span,
        target: ValueType,
        type_args: &[V2Type],
        args: &[CallArg],
    ) -> Result<(String, ValueType)> {
        self.check_from_raw_call(span, &target, type_args, args)?;
        let (air, ty) = self.lower_value_expr(&args[0].value)?;
        self.check_from_raw_arg(&args[0].value, &target, &ty)?;
        Ok((air, target))
    }

    /// The shape rules of `T::from_raw(..)`, shared by value lowering and constant evaluation.
    pub(in crate::v2::lower) fn check_from_raw_call(
        &self,
        span: Span,
        target: &ValueType,
        type_args: &[V2Type],
        args: &[CallArg],
    ) -> Result<()> {
        let name = self.env.display_value_type(target);
        if !type_args.is_empty() || args.len() != 1 {
            return Err(Error::at(
                span,
                format!("'{name}::from_raw' takes exactly one positional i16 argument"),
            ));
        }
        // A user enum is closed: a `match` lists its variants with no `_`, so a word with no
        // variant must not reach one.
        if let ValueType::Enum(key) = target
            && !is_engine_enum_key(key)
        {
            return Err(Error::at(
                span,
                format!(
                    "'{name}::from_raw' is only for 'std::engine' enums and bitflags types: '{name}' is a closed enum, so a word with no variant would match a listed arm"
                ),
            ));
        }
        Ok(())
    }

    /// `T::from_raw(e)` takes an `i16` or a `T`.
    pub(in crate::v2::lower) fn check_from_raw_arg(
        &self,
        arg: &V2Expr,
        target: &ValueType,
        ty: &ValueType,
    ) -> Result<()> {
        if !i16_like(ty) && ty != target {
            return Err(Error::at(
                arg.span(),
                format!(
                    "'{}::from_raw' expects an i16, found '{}' (use 'as i16' first)",
                    self.env.display_value_type(target),
                    self.env.display_value_type(ty)
                ),
            ));
        }
        Ok(())
    }

    /// `e as i16` accepts integers, bools, enums and bitflags; object handles already
    /// convert to and from `i16` implicitly.
    pub(in crate::v2::lower) fn check_as_i16_source(
        &self,
        span: Span,
        ty: &ValueType,
    ) -> Result<()> {
        match ty {
            ValueType::I16 | ValueType::Bool | ValueType::Enum(_) | ValueType::Bitflags(_) => {
                Ok(())
            }
            ValueType::Mutex(_) => Err(Error::at(
                span,
                format!(
                    "'as i16' does not apply to '{}' (read it with 'is_locked()' or 'holder()')",
                    self.env.display_value_type(ty)
                ),
            )),
            ValueType::ObjectId | ValueType::ObjectRef(_) => Err(Error::at(
                span,
                format!(
                    "'as i16' does not apply to '{}' (object ids already convert to i16)",
                    self.env.display_value_type(ty)
                ),
            )),
        }
    }
}

/// `h.has_function[N]` (`sims-vm` `memory.rs` scope 35): a bool the engine computes as exactly
/// 0 or 1.
pub(super) fn is_has_function_read(expr: &V2Expr) -> bool {
    matches!(expr, V2Expr::Index { base, .. }
        if matches!(base.as_ref(), V2Expr::Field { base: root, field, .. }
            if field == "has_function" && matches!(root.as_ref(), V2Expr::Ident(..))))
}

/// Refuses a `-> Option<T>` helper's call where a plain value is wanted (a backstop to
/// `check_bare_option_helpers`, which refuses it before lowering).
pub(super) fn option_helper_value_misuse(decl: &FnDecl, span: Span) -> Result<()> {
    let Some(V2Type::Option(inner)) = &decl.return_type else {
        return Ok(());
    };
    Err(Error::at(
        span,
        format!(
            "helper '{}' returns 'Option<{}>', not a value or a condition: bind it with 'if let Some(v) = ..' / 'let Some(v) = .. else {{ .. }};', unwrap it with '?' or '.unwrap_or(..)', or test it with '.is_some()' / '.is_none()'",
            decl.name,
            inner.display_name()
        ),
    ))
}
