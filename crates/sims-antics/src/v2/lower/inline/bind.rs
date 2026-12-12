//! Binding a helper's arguments: forwarded cells, cursor handles, neighbor words and copied values.

use super::*;

impl<'a> TreeLowerer<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::v2::lower) fn bind_helper_arg(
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
    ) || crate::v2::lower::tree::object_data_word(field).is_some()
        || crate::v2::lower::tree::sim_person_word(field).is_some()
}

pub(super) fn is_stack_obj(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == "stack_obj")
}

/// `stack_obj.neighbor`: the stack object's neighbor record, as a whole.
pub(super) fn neighbor_of_stack_obj(e: &V2Expr) -> Option<()> {
    match e {
        V2Expr::Field { base, field, .. } if field == "neighbor" && is_stack_obj(base) => Some(()),
        _ => None,
    }
}

/// Whether every mention of `name` in `body` is the base of a field read a neighbor record has
/// (`name.age`, see [`crate::v2::lower::tree::neighbor_cell`]), and there is one.
pub(super) fn uses_only_neighbor_words(body: &[V2Stmt], name: &str) -> bool {
    // Per statement, the field reads of `name` a neighbor has against every mention of it (the
    // walk visits a field read's base too): one short means a mention of another kind.
    let tally = |s: &V2Stmt| -> (usize, usize) {
        let (mut fields, mut mentions) = (0, 0);
        for e in crate::v2::lower::specialize::stmt_exprs(s) {
            crate::v2::lower::specialize::visit_expr(e, &mut |x| match x {
                V2Expr::Field { base, field, .. }
                    if matches!(base.as_ref(), V2Expr::Ident(_, n) if n == name)
                        && crate::v2::lower::tree::neighbor_cell(field).is_some() =>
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
    crate::v2::lower::specialize::stmts_any(body, &named)
        && !crate::v2::lower::specialize::stmts_any(body, &other)
}
