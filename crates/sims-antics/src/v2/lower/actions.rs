//! Action builtins with object effects: functionals, sounds, budget, find-best-object, create/next
//! object, slots and motive changes.

use super::*;

impl<'a> TreeLowerer<'a> {
    pub(super) fn prepare_run_functional(
        &mut self,
        receiver: &V2Expr,
        args: &[CallArg],
        span: Span,
        change_icon: bool,
    ) -> Result<PreparedFunctional> {
        if args.is_empty() {
            return Err(Error::at(
                span,
                "run_functional(kind [, args...]) requires a functional kind",
            ));
        }
        // A kind name (`prep`, `cook`, ...) or a raw function-table index (`run_functional(4)`),
        // which is always untyped.
        let (kspan, kind_name, numeric) = match &args[0].value {
            V2Expr::Ident(kspan, kind_name) => {
                let _ = functional_kind_info(kind_name, *kspan)?;
                (*kspan, kind_name.clone(), false)
            }
            V2Expr::Int(kspan, v) => {
                if !(0..=255).contains(v) {
                    return Err(Error::at(
                        *kspan,
                        format!("run_functional() function index {v} is outside 0..=255"),
                    ));
                }
                (*kspan, v.to_string(), true)
            }
            _ => {
                return Err(Error::at(
                    args[0].span,
                    "first argument to run_functional() must be a functional kind identifier (e.g. prep, cook) or a function index (0..=255)",
                ));
            }
        };
        let kind_name = &kind_name;
        let kspan = &kspan;
        self.check_object_mutable(receiver, span, "call 'self.run_functional()'")?;
        let (target_air, target_ty) = self.lower_value_expr(receiver)?;
        // A lenient engine word is the number it holds, as an `i16` receiver is.
        let target_ty = numeric_view(target_ty);
        if !matches!(
            target_ty,
            ValueType::ObjectId | ValueType::ObjectRef(_) | ValueType::I16
        ) {
            return Err(Error::at(
                receiver.span(),
                format!(
                    "run_functional() receiver must be an ObjectId or typed object reference, found '{}'",
                    self.env.display_value_type(&target_ty)
                ),
            ));
        }
        let sig_opt = if numeric {
            None
        } else if let ValueType::ObjectRef(ref schema_key) = target_ty {
            let schema = self
                .env
                .object_schemas
                .get(schema_key)
                .expect("ObjectRef schema must exist");
            let sig = schema.functionals.get(kind_name).cloned().ok_or_else(|| {
                Error::at(
                    *kspan,
                    format!(
                        "object '{}' does not declare 'functional {kind_name}'",
                        schema.display_name
                    ),
                )
            })?;
            Some(sig)
        } else {
            None
        };
        // Operands that later argument code cannot change (literals, BCON entries, `my.id`)
        // are used in place; anything else is staged when argument code follows it.
        let is_fixed =
            |air: &str| air.parse::<i16>().is_ok() || air.starts_with("bcon.") || air == "my.id";
        let positional = args[1..].len();
        // The live cursor as receiver stays in place unless argument code moves it (below).
        let receiver_is_cursor = target_air == "stack_obj";
        let args_at = self.em.mark();
        let mut staged_target = if positional == 0 || is_fixed(&target_air) || receiver_is_cursor {
            target_air
        } else {
            let staged = self.fresh("rf_obj");
            self.emit_let(&staged, &target_air);
            staged
        };
        let mut staged_args: Vec<(String, ValueType, Span)> = Vec::new();
        for (idx, arg) in args[1..].iter().enumerate() {
            let (val, val_ty) = self.lower_value_expr(&arg.value)?;
            let last = idx + 1 == positional;
            let staged =
                if is_fixed(&val) || (last && !val.starts_with("temp[") && !reads_temps(&val)) {
                    val
                } else {
                    let staged = self.fresh("rf_arg");
                    self.emit_let(&staged, &val);
                    staged
                };
            staged_args.push((staged, val_ty, arg.span));
        }
        if staged_args.len() > 8 {
            return Err(Error::at(
                span,
                "run_functional() supports at most 8 temp arguments (temp[0..7])",
            ));
        }
        if let Some(ref sig) = sig_opt {
            if staged_args.len() != sig.params.len() {
                return Err(Error::at(
                    span,
                    format!(
                        "functional '{kind_name}' expects {} argument(s), found {}",
                        sig.params.len(),
                        staged_args.len()
                    ),
                ));
            }
            for (idx, ((_, actual_ty, aspan), expected_ty)) in
                staged_args.iter().zip(sig.params.iter()).enumerate()
            {
                if !types_compatible_for_assign(expected_ty, actual_ty) {
                    return Err(Error::at(
                        *aspan,
                        format!(
                            "argument {} to functional '{kind_name}' expects '{}', found '{}'",
                            idx + 1,
                            self.env.display_value_type(expected_ty),
                            self.env.display_value_type(actual_ty)
                        ),
                    ));
                }
            }
        }
        // Argument code may move the cursor (reading another object's cells puts back the
        // entry object, and a primitive such as `set_to_next` steps it), so when there is any,
        // save the cursor before it and select it again for the call (which leaves the caller's
        // frame's cursor as it was).
        let mut cursor_saved = false;
        // A tree that steps its own cursor keeps the one its argument code left (a search's
        // find), so the call puts it back after running on the receiver.
        let mut args_cursor = None;
        if receiver_is_cursor && !self.em.since(args_at).is_empty() {
            let args_text = self.em.split_off(args_at);
            let staged = self.fresh("rf_obj");
            self.emit_let(&staged, "stack_obj");
            self.em.append(args_text);
            staged_target = staged;
            cursor_saved = true;
            if args.iter().any(|a| self.arg_moves_cursor(&a.value)) {
                let after = self.fresh("pre_stack_obj");
                self.stack_op(mir::StackObjOp::Save(&after));
                args_cursor = Some(after);
                // The cursor at exit is observable (item 5): this restore is the source's.
                self.sets_stack_obj = true;
            }
        }
        for (i, (val, _, _)) in staged_args.iter().enumerate() {
            self.emit_store(mir::Opnd::temp(i), ":=", val);
        }
        let saved_stack_obj = if cursor_saved {
            self.stack_op(mir::StackObjOp::Set(&staged_target));
            match args_cursor {
                Some(after) => StackRestore::Moved(Some(after)),
                None => StackRestore::Unmoved,
            }
        } else if staged_target != "stack_obj" {
            let saved = self.save_stack_obj_for_move();
            self.stack_op(mir::StackObjOp::Set(&staged_target));
            StackRestore::Moved(saved)
        } else {
            StackRestore::Unmoved
        };
        let prim = Call::new("run_functional_tree").arg(kind_name.as_str());
        let prim = if change_icon {
            prim.key("change_icon", true)
        } else {
            prim
        };
        Ok(PreparedFunctional {
            prim,
            sig: sig_opt,
            kind_name: kind_name.clone(),
            saved_stack_obj,
        })
    }

    pub(super) fn emit_run_functional(
        &mut self,
        receiver: &V2Expr,
        args: &[CallArg],
        span: Span,
        result_local: Option<&str>,
        change_icon: bool,
    ) -> Result<()> {
        let PreparedFunctional {
            prim,
            saved_stack_obj,
            ..
        } = self.prepare_run_functional(receiver, args, span, change_icon)?;
        if let Some(dst) = result_local {
            self.open_if(prim);
            self.emit_store(dst, ":=", "1");
            self.open_else();
            self.emit_store(dst, ":=", "0");
            self.close();
        } else {
            self.emit_call(prim);
        }
        self.emit_stack_restore(&saved_stack_obj);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_run_functional_let_some(
        &mut self,
        receiver: &V2Expr,
        type_args: &[V2Type],
        args: &[CallArg],
        span: Span,
        binding_name: &str,
        ty_ann: Option<&V2Type>,
        else_body: &[V2Stmt],
        change_icon: bool,
    ) -> Result<(ValueType, StackRestore)> {
        if type_args.len() > 1 {
            return Err(Error::at(
                span,
                "run_functional::<T>() accepts at most 1 return type argument",
            ));
        }
        let PreparedFunctional {
            prim,
            sig: sig_opt,
            kind_name,
            saved_stack_obj,
        } = self.prepare_run_functional(receiver, args, span, change_icon)?;
        let is_untyped_receiver = sig_opt.is_none();
        let inferred_ty = match sig_opt {
            Some(sig) => sig.return_type.ok_or_else(|| {
                Error::at(
                    span,
                    format!(
                        "functional '{kind_name}' does not declare a return type (use 'if !obj.run_functional({kind_name})' instead of 'let Some(...)')"
                    ),
                )
            })?,
            None => {
                if let Some(t) = type_args.first() {
                    self.env
                        .resolve_value_type(t, &self.owner_module, self.in_object_scope, span)?
                } else {
                    ValueType::I16
                }
            }
        };
        let after_generic_ty = if let Some(t) = type_args.first() {
            let expected =
                self.env
                    .resolve_value_type(t, &self.owner_module, self.in_object_scope, span)?;
            if !types_compatible_for_assign(&expected, &inferred_ty) {
                return Err(Error::at(
                    span,
                    format!(
                        "run_functional::<{}> does not match functional '{kind_name}' return type '{}'",
                        self.env.display_value_type(&expected),
                        self.env.display_value_type(&inferred_ty)
                    ),
                ));
            }
            expected
        } else {
            inferred_ty
        };
        let final_ty = if let Some(ann) = ty_ann {
            let expected =
                self.env
                    .resolve_value_type(ann, &self.owner_module, self.in_object_scope, span)?;
            if !types_compatible_for_assign(&expected, &after_generic_ty) {
                return Err(Error::at(
                    span,
                    format!(
                        "'let Some({binding_name}: {})' does not match functional '{kind_name}' return type '{}'",
                        self.env.display_value_type(&expected),
                        self.env.display_value_type(&after_generic_ty)
                    ),
                ));
            }
            expected
        } else {
            after_generic_ty
        };
        if is_untyped_receiver && !matches!(final_ty, ValueType::I16 | ValueType::ObjectId) {
            return Err(Error::at(
                span,
                format!(
                    "untyped ObjectId.run_functional({kind_name}) cannot safely manufacture nominal type '{}' (bind the target via a typed object reference such as 'find_best_object::<T>' or 'objects_of::<T>')",
                    self.env.display_value_type(&final_ty)
                ),
            ));
        }

        self.open_if(mir::Cond::negate(prim));
        self.emit_stack_restore(&saved_stack_obj);
        self.push_scope(ScopeFrame::block());
        let r = self.lower_stmts(else_body);
        let p = self.pop_scope_and_run_cleanups();
        self.close();
        r.and(p)?;
        Ok((final_ty, saved_stack_obj))
    }

    pub(super) fn resolve_motive_expr(&self, expr: &V2Expr) -> Result<u8> {
        match expr {
            V2Expr::Ident(span, name) => {
                if let Some(binding) = self.lookup_var(name) {
                    return match binding {
                        Binding::Motive(m) => Ok(*m),
                        _ => Err(Error::at(
                            *span,
                            format!("variable '{name}' is not a Motive"),
                        )),
                    };
                }
                if self.env.i16_params.contains_key(name) || self.env.bool_params.contains_key(name)
                {
                    return Err(Error::at(
                        *span,
                        format!(
                            "parameter '{name}' is not a Motive (use 'Motive::...' to refer to a motive explicitly)"
                        ),
                    ));
                }
                motive_by_name(name)
                    .ok_or_else(|| Error::at(*span, format!("unknown motive '{name}'")))
            }
            V2Expr::Path(span, segs) if segs.len() == 2 && segs[0] == "Motive" => {
                let lower = segs[1].to_ascii_lowercase();
                motive_by_name(&lower)
                    .ok_or_else(|| Error::at(*span, format!("unknown Motive::{}", segs[1])))
            }
            V2Expr::Int(span, v) => u8::try_from(*v)
                .ok()
                .filter(|&i| i < 16)
                .ok_or_else(|| Error::at(*span, format!("motive index {v} out of 0..16 range"))),
            other => Err(Error::at(
                other.span(),
                "expected motive name (e.g. energy, Motive::Energy) or index",
            )),
        }
    }

    pub(super) fn resolve_skill_expr(&self, expr: &V2Expr) -> Result<u8> {
        match expr {
            V2Expr::Ident(span, name) => {
                if let Some(binding) = self.lookup_var(name) {
                    return match binding {
                        Binding::Skill(sk) => Ok(*sk),
                        _ => Err(Error::at(
                            *span,
                            format!("variable '{name}' is not a Skill"),
                        )),
                    };
                }
                if self.env.i16_params.contains_key(name) || self.env.bool_params.contains_key(name)
                {
                    return Err(Error::at(
                        *span,
                        format!(
                            "parameter '{name}' is not a Skill (use 'Skill::...' to refer to a skill explicitly)"
                        ),
                    ));
                }
                skill_by_name(name)
                    .ok_or_else(|| Error::at(*span, format!("unknown skill '{name}'")))
            }
            V2Expr::Path(span, segs) if segs.len() == 2 && segs[0] == "Skill" => {
                let lower = segs[1].to_ascii_lowercase();
                skill_by_name(&lower)
                    .ok_or_else(|| Error::at(*span, format!("unknown Skill::{}", segs[1])))
            }
            other => Err(Error::at(
                other.span(),
                "expected skill (e.g. Skill::Cooking, Skill::Mechanical, Skill::Charisma, Skill::Body, Skill::Logic, Skill::Creativity)",
            )),
        }
    }

    pub(super) fn resolve_sound_expr(&self, expr: &V2Expr) -> Result<u16> {
        match expr {
            V2Expr::Ident(span, name) => {
                if let Some(Binding::Sound(id)) = self.lookup_var(name) {
                    return Ok(*id);
                }
                if let Some(s) = self.env.sounds.get(name) {
                    return Ok(s.id);
                }
                if self.const_item(name).is_some() {
                    return u16::try_from(self.eval_builtin_int(expr, "sound id", 0, 65535)?)
                        .map_err(|_| Error::at(*span, "sound id out of range"));
                }
                Err(Error::at(*span, format!("unknown sound '{name}'")))
            }
            // A library (global) sound by FWAV id, as a literal or `const`.
            V2Expr::Int(..) => u16::try_from(self.eval_builtin_int(expr, "sound id", 0, 65535)?)
                .map_err(|_| Error::at(expr.span(), "sound id out of range")),
            other => Err(Error::at(
                other.span(),
                "expected typed sound identifier (declared with 'const name: Sound = Sound::preset(...);') or an FWAV id",
            )),
        }
    }

    pub(super) fn resolve_slot_expr(&self, expr: &V2Expr) -> Result<u16> {
        match expr {
            V2Expr::Ident(span, name) => {
                if let Some(Binding::Slot(idx)) = self.lookup_var(name) {
                    return Ok(*idx);
                }
                match self.env.slots.get(name) {
                    Some((Some(idx), _)) => Ok(*idx),
                    Some((None, _)) => Err(Error::at(
                        *span,
                        format!(
                            "slot '{name}' is not a routing slot (only 'kind: routing' slots can be used with route_to/snap/Slot)"
                        ),
                    )),
                    None => Err(Error::at(*span, format!("unknown slot '{name}'"))),
                }
            }
            V2Expr::Int(span, v) => u16::try_from(*v)
                .map_err(|_| Error::at(*span, format!("slot index {v} out of u16 range"))),
            other => Err(Error::at(other.span(), "expected slot identifier or index")),
        }
    }

    /// `play_sound(sound [, target])`: positional sound playback (for flags or pad bytes, use
    /// `PlaySound::new(sound)...play()`).
    pub(super) fn format_play_sound(&self, args: &[CallArg], span: Span) -> Result<(Call, bool)> {
        let (sound, target) = match args {
            [s] => (s, None),
            [s, t] => (s, Some(t)),
            _ => {
                return Err(Error::at(
                    span,
                    "play_sound(sound [, target]) expects 1 or 2 positional arguments (use PlaySound::new(...) for flags or pad bytes)",
                ));
            }
        };
        let sound_id = self.resolve_sound_expr(&sound.value)?;
        let on_self = self.sound_targets_self(target);
        let on_stack = match target {
            Some(t) => self.sound_target_is_stack_obj("play_sound", &t.value)?,
            None => matches!(self.tree_ctx, TreeContext::SimOnObject { .. }),
        };
        let target = if on_stack {
            Opnd::stack_obj()
        } else {
            Opnd::from(false)
        };
        Ok((Call::new("play_sound").arg(sound_id).arg(target), on_self))
    }

    /// Whether a sound primitive's target is the stack object (its flag) rather than `me`.
    pub(super) fn sound_target_is_stack_obj(&self, prim: &str, target: &V2Expr) -> Result<bool> {
        match target {
            V2Expr::Bool(_, b) => Ok(*b),
            V2Expr::Ident(_, n) if n == "stack_obj" => Ok(true),
            V2Expr::Ident(ispan, n) if self.is_self_ident(n) => {
                self.check_self_readable(n, *ispan)?;
                Ok(matches!(self.tree_ctx, TreeContext::SimOnObject { .. }))
            }
            V2Expr::Ident(_, n) if self.is_my_ident(n) => Ok(false),
            other => Err(Error::at(
                other.span(),
                format!("{prim} target must be 'self', 'sim', 'stack_obj', or a literal bool"),
            )),
        }
    }

    pub(super) fn sound_targets_self(&self, target: Option<&CallArg>) -> bool {
        target.is_none_or(|arg| matches!(&arg.value, V2Expr::Ident(_, n) if self.is_self_ident(n)))
    }

    pub(super) fn format_stop_all_sounds(&self, args: &[CallArg]) -> Result<(Call, bool)> {
        let target = match args {
            [] => None,
            [t] => Some(t),
            _ => {
                return Err(Error::at(
                    args[1].span,
                    "stop_all_sounds([target]) expects at most 1 positional argument",
                ));
            }
        };
        let use_stack = match target {
            Some(t) => self.sound_target_is_stack_obj("stop_all_sounds", &t.value)?,
            None => matches!(self.tree_ctx, TreeContext::SimOnObject { .. }),
        };
        Ok((
            Call::new("stop_all_sounds").arg(use_stack),
            self.sound_targets_self(target),
        ))
    }

    /// `sim.debit_funds(n [, category])` / `sim.credit_funds(n [, category])`: the Sim's household
    /// budget, the same primitive as the call form (a statement, a condition, or a bool value).
    pub(super) fn format_budget_method(
        &mut self,
        receiver: &V2Expr,
        method: &str,
        type_args: &[V2Type],
        args: &[CallArg],
        span: Span,
    ) -> Result<Call> {
        if !type_args.is_empty() {
            return Err(Error::at(
                span,
                format!("'.{method}()' does not accept type arguments"),
            ));
        }
        if !matches!(receiver, V2Expr::Ident(_, n) if self.is_sim_ident(n)) {
            return Err(Error::at(
                receiver.span(),
                format!(
                    "'.{method}()' is called on the interaction's Sim (its household's budget)"
                ),
            ));
        }
        self.format_alter_budget(args, span, false, method == "credit_funds")
    }

    pub(super) fn format_alter_budget(
        &mut self,
        args: &[CallArg],
        span: Span,
        test_only: bool,
        income: bool,
    ) -> Result<Call> {
        let prim = match (test_only, income) {
            (true, _) => "can_afford",
            (false, true) => "credit_funds",
            (false, false) => "debit_funds",
        };
        let (amount, category_arg) = match args {
            [a] => (a, None),
            [a, c] => (a, Some(c)),
            _ => {
                return Err(Error::at(
                    span,
                    format!("{prim}(amount [, category]) expects 1 or 2 positional arguments"),
                ));
            }
        };
        let (amount_air, _) = self.lower_value_expr(&amount.value)?;
        let category = match category_arg {
            Some(a) => self.eval_builtin_int(&a.value, &format!("{prim} category"), 0, 255)?,
            None => 0,
        };
        let mut call = Call::new("alter_budget")
            .arg(amount_air)
            .key("category", category);
        if test_only {
            call = call.key("test_only", true);
        }
        if income {
            call = call.key("income", true);
        }
        Ok(call)
    }

    pub(super) fn parse_find_best_object(
        &self,
        type_args: &[V2Type],
        args: &[CallArg],
        span: Span,
    ) -> Result<FindBestObjectPlan> {
        let (kind_arg, flags_arg) = match args {
            [k] => (k, None),
            [k, f] => (k, Some(f)),
            _ => {
                return Err(Error::at(
                    span,
                    "find_best_object(kind [, flags]) expects 1 or 2 positional arguments",
                ));
            }
        };
        let V2Expr::Ident(kspan, kind_name) = &kind_arg.value else {
            return Err(Error::at(
                kind_arg.span,
                "find_best_object() expects a functional kind identifier (e.g. prep, cook)",
            ));
        };
        if !(kind_name == "category4" && type_args.is_empty()) {
            functional_kind_info(kind_name, *kspan)?;
        }
        if crate::parser::function_kind(kind_name)
            .is_some_and(|k| k.search == crate::parser::FunctionSearch::None)
        {
            return Err(Error::at(
                *kspan,
                format!(
                    "find_best_object({kind_name}) always fails: Find Best Object never searches for '{kind_name}'"
                ),
            ));
        }
        let typed_schema = if type_args.is_empty() {
            None
        } else if type_args.len() == 1 {
            let V2Type::Named(ref obj_name) = type_args[0] else {
                return Err(Error::at(
                    span,
                    "find_best_object::<T>() expects an imported object type name",
                ));
            };
            let schema = self
                .env
                .lookup_object_schema(&self.owner_module, obj_name, self.in_object_scope)
                .ok_or_else(|| {
                    Error::at(
                        span,
                        format!(
                            "unknown object type '{obj_name}' in 'find_best_object::<{obj_name}>({kind_name})'"
                        ),
                    )
                })?;
            if !schema.functionals.contains_key(kind_name) {
                return Err(Error::at(
                    *kspan,
                    format!(
                        "object '{}' does not declare 'functional {kind_name}'",
                        schema.display_name
                    ),
                ));
            }
            Some(schema.clone())
        } else {
            return Err(Error::at(
                span,
                "find_best_object::<T>() accepts at most 1 type argument",
            ));
        };
        let flags_opt = match flags_arg {
            Some(a) => Some(
                u8::try_from(self.eval_builtin_int(&a.value, "find_best_object flags", 0, 255)?)
                    .expect("checked range"),
            ),
            None => None,
        };
        let flags = flags_opt.unwrap_or(0);
        if typed_schema.is_some() && (flags & 0x0b) != 0 {
            return Err(Error::at(
                span,
                format!(
                    "typed find_best_object::<T>() does not support indoor/outdoor or custom-origin flags ({flags:#04x}); use default flags (0) or same-room (FindBestFlags::SameRoom)"
                ),
            ));
        }
        let prim = Call::new("find_best_object").arg(kind_name.as_str());
        let prim = match flags_opt {
            Some(f) => prim.key("flags", f),
            None => prim,
        };
        Ok(FindBestObjectPlan {
            kind_name: kind_name.clone(),
            flags,
            prim,
            typed_schema,
        })
    }

    /// Remove Object Instance's optional positional `RemoveFlags` / `u8` flags argument.
    pub(super) fn remove_object_flags(&self, prim: &str, options: &[CallArg]) -> Result<u8> {
        match options {
            [] => Ok(0),
            [a] => Ok(self.eval_builtin_int(&a.value, &format!("{prim} flags"), 0, 255)? as u8),
            _ => Err(Error::at(
                options[1].span,
                format!(
                    "{prim}() takes at most 1 flags argument (e.g. RemoveFlags::NoYield | RemoveFlags::SkipResets)"
                ),
            )),
        }
    }

    /// `remove_object(target, ..)` / `target.remove(..)`: Remove Object Instance (opcode 18),
    /// whose operand names the object by mode, not by value (`sims-vm` `primitives/remove.rs`):
    /// 0 is the running object (`me`), 1 the stack object. So the target is `me` (the Sim handle
    /// in a Sim tree), `stack_obj`, a handle that is the stack object itself (a cursor loop's
    /// binding), or `self` where `self` is one of those. Another handle would need the stack
    /// object moved to it first, which is a node the source should spell. The primitive takes
    /// its false branch when the object is already gone.
    pub(super) fn format_remove_object(
        &mut self,
        prim: &str,
        target: &V2Expr,
        options: &[CallArg],
    ) -> Result<Call> {
        let flags = self.remove_object_flags(prim, options)?;
        let other = || {
            Error::at(
                target.span(),
                format!(
                    "{prim}() removes 'me', 'stack_obj', or a handle the stack object holds; \
                     select another object first ('stack_obj = x;') and remove 'stack_obj'"
                ),
            )
        };
        let V2Expr::Ident(_, name) = target else {
            return Err(other());
        };
        let air = if name == "stack_obj" {
            self.check_object_mutable(target, target.span(), &format!("call '{prim}(stack_obj)'"))?;
            "stack_obj"
        } else if self.is_self_keyword(name) {
            if self.inherit_tree {
                return Err(Error::at(
                    target.span(),
                    format!(
                        "{prim}(): a tree that takes 'me' runs on whichever object calls it; \
                         name 'me' or 'stack_obj'"
                    ),
                ));
            }
            self.check_object_mutable(target, target.span(), &format!("call '{prim}(self)'"))?;
            match self.tree_ctx {
                TreeContext::ObjectSelf => "me",
                TreeContext::SimOnObject { .. } if self.self_stack_target() == "stack_obj" => {
                    "stack_obj"
                }
                TreeContext::SimOnObject { .. } => {
                    return Err(Error::at(
                        target.span(),
                        format!(
                            "{prim}(self): this Sim tree moves 'stack_obj', so 'self' is no longer \
                             the stack object; use 'destroy_self()', which selects it"
                        ),
                    ));
                }
            }
        } else if self.is_my_ident(name) || self.is_frame_me(name) {
            self.check_object_mutable(target, target.span(), &format!("call '{prim}(me)'"))?;
            "me"
        } else if self
            .object_handle_air(name)
            .is_some_and(|(air, _)| air == "stack_obj")
        {
            self.check_object_mutable(target, target.span(), &format!("call '{prim}({name})'"))?;
            "stack_obj"
        } else {
            return Err(other());
        };
        Ok(remove_object(air, flags))
    }

    /// The method form: `target.remove(..)`.
    pub(super) fn format_remove_method(
        &mut self,
        receiver: &V2Expr,
        type_args: &[V2Type],
        options: &[CallArg],
        span: Span,
    ) -> Result<Call> {
        if !type_args.is_empty() {
            return Err(Error::at(
                span,
                "'.remove()' does not accept type arguments",
            ));
        }
        self.format_remove_object("remove", receiver, options)
    }

    /// The call form: `remove_object(target [, flags])`.
    pub(super) fn format_remove_object_call(
        &mut self,
        args: &[CallArg],
        span: Span,
    ) -> Result<Call> {
        let Some((target, options)) = args.split_first() else {
            return Err(Error::at(
                span,
                "remove_object(target [, flags]) requires a target",
            ));
        };
        self.format_remove_object("remove_object", &target.value, options)
    }

    /// The cell `SetToNext::...step(&mut x)` steps: Set To Next reads the cursor there and
    /// writes the next one back into it (`sims-vm` `primitives/set_to_next.rs`, operand bit 7
    /// with the destination scope and index), so it is both read and written. That is
    /// `stack_obj`, an `i16` or untyped `ObjectId` local, `local[N]`, `param[N]`, or `temp[N]`. A typed
    /// handle is refused: the next object need not be of its type.
    pub(super) fn set_to_next_dest(&mut self, dest: &V2Expr) -> Result<String> {
        let refuse = |what: String| Error::at(dest.span(), what);
        match dest {
            V2Expr::Ident(_, name) => match self.lookup_var(name) {
                None if name == "stack_obj" => Ok("stack_obj".to_owned()),
                Some(Binding::Local { air_name, ty }) => match ty {
                    ValueType::I16 | ValueType::ObjectId => Ok(air_name.clone()),
                    // A local read from a lenient engine word holds a number, as an `i16`.
                    ty if is_engine_word(ty) => Ok(air_name.clone()),
                    ValueType::ObjectRef(_) => Err(refuse(format!(
                        "SetToNext::step(&mut {name}): '{name}' is a typed object handle, and the next object need not be of its type; step an untyped 'ObjectId' local"
                    ))),
                    _ => Err(refuse(format!(
                        "SetToNext::step(&mut {name}) needs an i16 or ObjectId local, not '{}'",
                        self.env.display_value_type(ty)
                    ))),
                },
                Some(Binding::BhavParam {
                    index,
                    ty,
                    mutable: true,
                }) => {
                    // As for a local: the word must be able to hold any object id.
                    match ty {
                        ValueType::I16 | ValueType::ObjectId => {}
                        ty if is_engine_word(ty) => {}
                        ValueType::ObjectRef(_) => {
                            return Err(refuse(format!(
                                "SetToNext::step(&mut {name}): '{name}' is a typed object handle, and the next object need not be of its type; step an untyped 'ObjectId' parameter"
                            )));
                        }
                        _ => {
                            return Err(refuse(format!(
                                "SetToNext::step(&mut {name}) needs an i16 or ObjectId parameter, not '{}'",
                                self.env.display_value_type(ty)
                            )));
                        }
                    }
                    let index = *index;
                    self.note_param_word(index);
                    Ok(format!("param[{index}]"))
                }
                Some(Binding::BhavParam { .. }) => Err(refuse(format!(
                    "SetToNext::step(&mut {name}): parameter '{name}' is immutable; declare it 'mut {name}' to step its word"
                ))),
                _ => Err(refuse(format!(
                    "SetToNext::step(&mut ...) steps 'stack_obj', a local, 'param[N]', or 'temp[N]', not '{name}'"
                ))),
            },
            V2Expr::Index { base, .. }
                if matches!(base.as_ref(), V2Expr::Ident(_, b)
                    if matches!(b.as_str(), "param" | "temp" | "local") && self.lookup_var(b).is_none()) =>
            {
                match self.resolve_lvalue(dest)? {
                    LValue::Direct { air, .. }
                        if air
                            .strip_prefix("temp[")
                            .and_then(|r| r.strip_suffix(']'))
                            .and_then(|n| n.trim().parse::<i32>().ok())
                            .is_some_and(|n| !(0..=7).contains(&n)) =>
                    {
                        Err(refuse(format!(
                            "SetToNext::step(&mut {air}): there are 8 temps, 'temp[0]' to 'temp[7]'"
                        )))
                    }
                    LValue::Direct { air, .. } => Ok(air),
                    _ => Err(refuse(
                        "SetToNext::step(&mut ...) steps 'stack_obj', a local, 'param[N]', or 'temp[N]'"
                            .to_owned(),
                    )),
                }
            }
            _ => Err(refuse(
                "SetToNext::step(&mut ...) steps 'stack_obj', a local, 'param[N]', or 'temp[N]'"
                    .to_owned(),
            )),
        }
    }

    pub(super) fn format_set_motive_change(
        &mut self,
        args: &[CallArg],
        span: Span,
    ) -> Result<Call> {
        let [motive, delta_arg_expr, stop_at] = args else {
            return Err(Error::at(
                span,
                "set_motive_change(motive, delta_per_hour, stop_at) expects 3 positional arguments",
            ));
        };
        let m = self.resolve_motive_expr(&motive.value)?;
        let (delta, _) = self.lower_value_expr(&delta_arg_expr.value)?;
        let delta_arg = if self.is_pure_single_operand(&stop_at.value) {
            delta
        } else {
            let snap = self.fresh("mc_d");
            self.emit_let(&snap, &delta);
            snap
        };
        let (stop, _) = self.lower_value_expr(&stop_at.value)?;
        Ok(Call::new("set_motive_change")
            .arg(m)
            .arg(delta_arg)
            .arg(stop))
    }
}

/// `remove_object(target)`, with `flags: N` where any are set.
pub(super) fn remove_object(target: &str, flags: u8) -> Call {
    let call = Call::new("remove_object").arg(target);
    if flags == 0 {
        call
    } else {
        call.key("flags", flags)
    }
}
