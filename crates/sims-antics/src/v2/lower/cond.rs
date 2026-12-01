//! Conditions and control flow: simple `.air` conditions, comparisons, bitflag predicates, booleans
//! into locals, `if`, blocks, short circuits and boolean returns.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Returns `true` iff lowering `expr` emits zero setup statements and has zero side effects.
    pub(super) fn is_pure_single_operand(&self, expr: &V2Expr) -> bool {
        match expr {
            V2Expr::Int(_, _) | V2Expr::Bool(_, _) | V2Expr::Path(_, _) => true,
            V2Expr::Ident(_, name) => !matches!(
                self.lookup_var(name),
                Some(
                    Binding::AutonomousFlag
                        | Binding::MutRef {
                            target: LValue::ForeignAttr { .. } | LValue::ForeignCell { .. }
                        }
                )
            ),
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } => matches!(inner.as_ref(), V2Expr::Int(_, _)),
            // The conversions add no node: `x as i16` and `T::from_raw(x)` are `x`'s operand.
            V2Expr::Unary {
                op: V2UnaryOp::AsI16,
                inner,
                ..
            } => self.is_pure_single_operand(inner),
            V2Expr::Call {
                callee,
                type_args,
                args,
                ..
            } if type_args.is_empty()
                && matches!(args.as_slice(), [a] if a.name.is_none())
                && self.raw_conversion_target(callee).is_some() =>
            {
                self.is_pure_single_operand(&args[0].value)
            }
            V2Expr::Deref { inner, .. } => {
                if let V2Expr::Ident(_, pname) = inner.as_ref() {
                    matches!(
                        self.lookup_var(pname),
                        Some(Binding::MutRef {
                            target: LValue::Direct { .. }
                        })
                    )
                } else {
                    false
                }
            }
            V2Expr::Field { base, field, .. } => match base.as_ref() {
                // A definition cell is read in place only on the stack object.
                V2Expr::Ident(_, bname)
                    if definition_field(field).is_some()
                        && !self.is_bcon_table_ref(bname)
                        && !self.handle_has_state(bname, field) =>
                {
                    self.definition_cell_in_place(bname)
                }
                // `stack_obj.<field>` is the stack object's own cell (no switch).
                V2Expr::Ident(_, bname) => {
                    (self.is_self_ident(bname) && self.self_stack_target() == "stack_obj")
                        || self.is_my_ident(bname)
                        || self.is_bcon_table_ref(bname)
                        || bname == "stack_obj"
                }
                // A neighbor cell reads through the stack object, like a definition cell.
                V2Expr::Field {
                    base: root,
                    field: middle,
                    ..
                } if middle == "neighbor" => {
                    neighbor_cell(field).is_some()
                        && matches!(root.as_ref(), V2Expr::Ident(_, r)
                            if !self.handle_has_state(r, "neighbor") && self.definition_cell_in_place(r))
                }
                V2Expr::Field { base: root, .. } => {
                    matches!(root.as_ref(), V2Expr::Ident(_, rname) if self.is_my_ident(rname))
                }
                _ => false,
            },
            V2Expr::Index { .. } if self.bcon_field_ref(expr).is_some() => {
                matches!(self.bcon_field_ref(expr), Some(Ok(_)))
            }
            // `stack_obj.attr[param[N]]` is the one operand `scope(22, N)`.
            V2Expr::Index { base, index, .. } if self.is_param_attr_place(base, index) => true,
            V2Expr::Index { base, index, .. } => {
                if self.eval_const_i16(index).is_err() {
                    return false;
                }
                match base.as_ref() {
                    V2Expr::Ident(_, bname) => {
                        matches!(bname.as_str(), "temp" | "global")
                            || (bname == "param" && self.lookup_var("param").is_none())
                    }
                    V2Expr::Field {
                        base: root, field, ..
                    } if field == "has_function" => {
                        matches!(root.as_ref(), V2Expr::Ident(_, r) if self.definition_cell_in_place(r))
                    }
                    _ if let Some(r) = self.definition_words_handle(base) => {
                        self.definition_cell_in_place(r)
                    }
                    _ if self.is_neighborhood_data(base) => true,
                    V2Expr::Field {
                        base: mid, field, ..
                    } if neighbor_indexed_scope(field).is_some()
                        && matches!(mid.as_ref(), V2Expr::Field { field: m, .. } if m == "neighbor") =>
                    {
                        matches!(mid.as_ref(), V2Expr::Field { base: root, .. }
                            if matches!(root.as_ref(), V2Expr::Ident(_, r)
                                if !self.handle_has_state(r, "neighbor") && self.definition_cell_in_place(r)))
                    }
                    V2Expr::Field {
                        base: root, field, ..
                    } => {
                        field != "sprite_flags"
                            && matches!(
                                root.as_ref(),
                                // In a Sim tree that moves the cursor, `self.f[i]` switches to
                                // the entry object first, like the named fields above.
                                V2Expr::Ident(_, rname) if (self.is_self_ident(rname)
                                        && self.self_stack_target() == "stack_obj")
                                    || self.is_sim_ident(rname)
                                    || self.is_frame_me(rname)
                                    || rname == "stack_obj"
                            )
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Returns `true` iff `expr` can be lowered directly into an `.air` `while <cond>` header
    /// without hoisting any setup statements before the loop!
    pub(super) fn is_pure_simple_air_cond(&self, expr: &V2Expr) -> bool {
        match expr {
            V2Expr::Bool(_, _) => true,
            V2Expr::Ident(_, name)
                if matches!(self.lookup_var(name), Some(Binding::AutonomousFlag)) =>
            {
                true
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => self.is_pure_simple_air_cond(inner),
            V2Expr::Binary { lhs, op, rhs, .. } => match op {
                V2BinOp::Eq
                | V2BinOp::Ne
                | V2BinOp::Lt
                | V2BinOp::Le
                | V2BinOp::Gt
                | V2BinOp::Ge
                | V2BinOp::FlagTest => {
                    self.is_pure_single_operand(lhs) && self.is_pure_single_operand(rhs)
                }
                _ => false,
            },
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } if method == "is_empty" && args.is_empty() => self.is_pure_single_operand(receiver),
            // These cursor operations are a single condition node with no hoisted setup.
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } if matches!(callee.as_ref(), V2Expr::Ident(_, name)
                    if (name == "set_to_next" && type_args.is_empty())
                        || (name == "create_object" && has_create_dest(args))) =>
            {
                !self.user_callable_named(callee, *span).unwrap_or(true)
            }
            // `expr(a > b, pad4: ..)` is the comparison's own node.
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } if type_args.is_empty()
                && matches!(callee.as_ref(), V2Expr::Ident(_, f) if f == "expr")
                && !self.user_callable_named(callee, *span).unwrap_or(true) =>
            {
                let mut positional = args.iter().filter(|a| a.name.is_none());
                match (positional.next(), positional.next()) {
                    (Some(cmp), None) => {
                        matches!(
                            &cmp.value,
                            V2Expr::Binary {
                                op: V2BinOp::Eq
                                    | V2BinOp::Ne
                                    | V2BinOp::Lt
                                    | V2BinOp::Le
                                    | V2BinOp::Gt
                                    | V2BinOp::Ge
                                    | V2BinOp::FlagTest,
                                ..
                            }
                        ) && self.is_pure_simple_air_cond(&cmp.value)
                    }
                    _ => false,
                }
            }
            // `inc_lt(&mut x, n)` / `dec_gt(&mut x, n)` on a direct slot is one node.
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } if type_args.is_empty()
                && matches!(callee.as_ref(), V2Expr::Ident(_, f) if matches!(f.as_str(), "inc_lt" | "dec_gt"))
                && !self.user_callable_named(callee, *span).unwrap_or(true) =>
            {
                matches!(
                    args.as_slice(),
                    [place, bound] if place.name.is_none()
                        && bound.name.is_none()
                        && matches!(&place.value, V2Expr::MutRef { inner, .. } if self.is_pure_single_operand(inner))
                        && self.is_pure_single_operand(&bound.value)
                )
            }
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } => false,
            _ => self.is_pure_single_operand(expr),
        }
    }

    pub(super) fn lower_cmp_operands(
        &mut self,
        lhs: &V2Expr,
        op: V2BinOp,
        rhs: &V2Expr,
        span: Span,
    ) -> Result<(String, String)> {
        let (l, l_ty) = self.lower_value_expr(lhs)?;
        // An engine word also takes a raw bit number (`w flag_test 3`), compared below exactly
        // as an `i16` word is; an `i16` word takes a single flag constant of any bitflags type
        // (`temp[0] flag_test Expansions::Pets`).
        if op == V2BinOp::FlagTest
            && let Some(key) = flag_op_key(&l_ty)
            && let const_bit = self.try_eval_const_bitflag(rhs, key)?
            && (const_bit.is_some() || is_strict_flags(&l_ty))
        {
            let Some((_, Some(bit))) = const_bit else {
                return Err(Error::at(
                    rhs.span(),
                    format!(
                        "'.has_bit(...)' on '{}' requires a single flag constant (use '.contains(...)' for masks)",
                        self.env.display_value_type(&l_ty)
                    ),
                ));
            };
            return Ok((l, bit.to_string()));
        }
        let (l_eff, r, r_ty) = if self.is_pure_single_operand(rhs) {
            let (r, r_ty) = self.lower_value_expr(rhs)?;
            (l, r, r_ty)
        } else {
            let snap_l = self.fresh("cmp_l");
            self.emit_let(&snap_l, &l);
            let (r, r_ty) = self.lower_value_expr(rhs)?;
            (snap_l, r, r_ty)
        };
        match op {
            V2BinOp::Eq | V2BinOp::Ne => {
                if !types_compatible_for_assign(&l_ty, &r_ty)
                    && !types_compatible_for_assign(&r_ty, &l_ty)
                {
                    return Err(Error::at(
                        span,
                        format!(
                            "cannot compare '{}' with '{}'",
                            self.env.display_value_type(&l_ty),
                            self.env.display_value_type(&r_ty)
                        ),
                    ));
                }
            }
            V2BinOp::Lt | V2BinOp::Le | V2BinOp::Gt | V2BinOp::Ge => {
                // An engine word compares as the `i16` it is.
                let ordered = |t: &ValueType| {
                    matches!(t, ValueType::I16 | ValueType::ObjectId) || is_engine_flags(t)
                };
                // Two typed words compare only when they are one type (as `==` requires).
                let same_kind = !matches!(
                    (&l_ty, &r_ty),
                    (ValueType::Bitflags(_), ValueType::Bitflags(_))
                ) || types_compatible_for_assign(&l_ty, &r_ty)
                    || types_compatible_for_assign(&r_ty, &l_ty);
                if !ordered(&l_ty) || !ordered(&r_ty) || !same_kind {
                    return Err(Error::at(
                        span,
                        format!(
                            "ordering comparison is not supported between '{}' and '{}'",
                            self.env.display_value_type(&l_ty),
                            self.env.display_value_type(&r_ty)
                        ),
                    ));
                }
            }
            V2BinOp::FlagTest
                if !(l_ty == ValueType::I16 || is_engine_flags(&l_ty))
                    || r_ty != ValueType::I16 =>
            {
                return Err(Error::at(
                    span,
                    format!(
                        "'.has_bit(...)' requires matching bitflags or i16 operands, found '{}' and '{}'",
                        self.env.display_value_type(&l_ty),
                        self.env.display_value_type(&r_ty)
                    ),
                ));
            }
            _ => {}
        }
        Ok((l_eff, r))
    }

    /// `flags.contains(F)` / `.intersects(F)` / `.is_empty()`, and the list forms
    /// `flags.contains_all([A, B])` / `.contains_any([A, B])`, which lower exactly as
    /// `.contains(A | B)` / `.intersects(A | B)`.
    pub(super) fn lower_bitflag_predicate(
        &mut self,
        receiver: &V2Expr,
        method: &str,
        args: &[CallArg],
        span: Span,
        negated: bool,
    ) -> Result<String> {
        let contains = matches!(method, "contains" | "contains_all");
        let folded;
        let args = if FLAG_LIST_METHODS.contains(&method) {
            folded = [super::stmt::fold_flag_list(method, args, span)?];
            &folded[..]
        } else {
            args
        };
        let derefed = self.maybe_auto_deref_mut_ref(receiver);
        let (lhs_air, lhs_ty) = self.lower_value_expr(derefed.as_ref().unwrap_or(receiver))?;
        let ValueType::Bitflags(key) = lhs_ty else {
            return Err(Error::at(
                span,
                format!(
                    "'.{method}(...)' requires a bitflags receiver, found '{}'",
                    self.env.display_value_type(&lhs_ty)
                ),
            ));
        };
        if method == "is_empty" {
            if !args.is_empty() {
                return Err(Error::at(span, "'.is_empty()' takes no arguments"));
            }
            return Ok(if negated {
                format!("{lhs_air} != 0")
            } else {
                format!("{lhs_air} == 0")
            });
        }
        if args.len() != 1 || args[0].name.is_some() {
            return Err(Error::at(
                span,
                format!("'.{method}(flag)' expects exactly 1 positional argument"),
            ));
        }
        if let Some((mask, single_bit)) = self.try_eval_const_bitflag(&args[0].value, &key)? {
            if let Some(bit) = single_bit {
                return Ok(if negated {
                    format!("!{lhs_air} flag_test {bit}")
                } else {
                    format!("{lhs_air} flag_test {bit}")
                });
            }
            if mask == 0 {
                let res = contains;
                let effective = if negated { !res } else { res };
                return Ok(if effective { "1 == 1" } else { "1 == 0" }.to_owned());
            }
            let tmp = self.fresh("bf_tst");
            self.emit_let(&tmp, &lhs_air);
            self.line(format!("{tmp} &= {mask};"));
            return Ok(if contains {
                if negated {
                    format!("{tmp} != {mask}")
                } else {
                    format!("{tmp} == {mask}")
                }
            } else if negated {
                format!("{tmp} == 0")
            } else {
                format!("{tmp} != 0")
            });
        }
        let lhs_snap = if self.is_pure_single_operand(&args[0].value) {
            lhs_air
        } else {
            let s = self.fresh("bf_lhs");
            self.emit_let(&s, &lhs_air);
            s
        };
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
        let tmp = self.fresh("bf_tst");
        self.emit_let(&tmp, &lhs_snap);
        self.line(format!("{tmp} &= {rhs_air};"));
        Ok(if contains {
            if negated {
                format!("{tmp} != {rhs_air}")
            } else {
                format!("{tmp} == {rhs_air}")
            }
        } else if negated {
            format!("{tmp} == 0")
        } else {
            format!("{tmp} != 0")
        })
    }

    /// `expr(a > b, pad4: 0xNN)`: the comparison `a > b` as one Expression node whose operand
    /// byte 4 holds `0xNN`. No primitive reads that byte (`canonicalize_primitive_operands`),
    /// so it changes nothing the comparison does; a tree lifted from a shipped object keeps it to
    /// encode byte for byte. Both operands must be plain (one operand each, no node before the
    /// comparison), and the `.air` `pad(4: ..)` clause refuses a byte that would change nothing.
    pub(super) fn format_padded_compare(&mut self, args: &[CallArg], span: Span) -> Result<String> {
        self.format_padded_compare_as(args, span, false)
    }

    /// [`Self::format_padded_compare`], negated as `!(a > b)` is where a value is computed
    /// (`a <= b`; `!a flag_test b`), so the node is the plain negation's with byte 4 set.
    pub(super) fn format_padded_compare_as(
        &mut self,
        args: &[CallArg],
        span: Span,
        negate: bool,
    ) -> Result<String> {
        const USAGE: &str = "expr(<a> <op> <b>, pad4: 0xNN) takes one comparison of two plain \
                             operands ('==', '!=', '<', '<=', '>', '>=' or '.has_bit(...)') and its \
                             operand byte 4";
        // Bytes 0-3 and 5-7 hold the operands and the operator: only byte 4 is free.
        let (rest, pad) = self.split_pad_args("expr", args, &[0, 1, 2, 3, 5, 6, 7])?;
        let [arg] = rest.as_slice() else {
            return Err(Error::at(span, USAGE));
        };
        if arg.name.is_some() {
            return Err(Error::at(arg.span, USAGE));
        }
        let V2Expr::Binary {
            span: cmp_span,
            lhs,
            op:
                op @ (V2BinOp::Eq
                | V2BinOp::Ne
                | V2BinOp::Lt
                | V2BinOp::Le
                | V2BinOp::Gt
                | V2BinOp::Ge
                | V2BinOp::FlagTest),
            rhs,
        } = &arg.value
        else {
            return Err(Error::at(arg.span, USAGE));
        };
        if pad.is_empty() {
            return Err(Error::at(
                span,
                "expr(..) without 'pad4:' is the comparison itself: write it without 'expr'",
            ));
        }
        // An operand that writes a node before the comparison (a call, a sum) would put it
        // between the comparison and what reads it.
        let mark = self.em.mark();
        let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *cmp_span)?;
        if self.em.mark() != mark {
            return Err(Error::at(
                *cmp_span,
                "expr(..) compares two plain operands: a value that needs its own nodes \
                 goes in a 'let' first",
            ));
        }
        Ok(match (negate, op) {
            (true, V2BinOp::FlagTest) => format!("!expr({l} flag_test {r}){pad}"),
            (true, op) => format!("expr({l} {} {r}){pad}", cmp_op_str(negated_cmp(*op))),
            (false, op) => format!("expr({l} {} {r}){pad}", cmp_op_str(*op)),
        })
    }

    /// Tries to lower a boolean condition into a single `.air` `Condition` string (no `&&`/`||`).
    pub(super) fn try_lower_simple_air_cond(&mut self, expr: &V2Expr) -> Result<Option<String>> {
        match expr {
            V2Expr::Bool(_, true) => Ok(Some("1 == 1".to_owned())),
            V2Expr::Bool(_, false) => Ok(Some("1 == 0".to_owned())),
            V2Expr::Ident(_, name)
                if matches!(self.lookup_var(name), Some(Binding::AutonomousFlag)) =>
            {
                Ok(Some("param[0] == 1".to_owned()))
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => {
                // A written `!(a > b)` keeps its compare: `.air` `!a > b` is the same compare
                // node with its exits swapped, so the node's own result (the thread's last
                // result) matches the source, where `a <= b` would invert it.
                if let V2Expr::Binary {
                    span: ispan,
                    lhs,
                    op:
                        op @ (V2BinOp::Eq
                        | V2BinOp::Ne
                        | V2BinOp::Lt
                        | V2BinOp::Le
                        | V2BinOp::Gt
                        | V2BinOp::Ge),
                    rhs,
                } = inner.as_ref()
                {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *ispan)?;
                    return Ok(Some(format!("!{l} {} {r}", cmp_op_str(*op))));
                }
                // So does a written `!expr(a > b, pad4: ..)`.
                if let V2Expr::Call {
                    span: cspan,
                    callee,
                    type_args,
                    args,
                } = inner.as_ref()
                    && type_args.is_empty()
                    && matches!(callee.as_ref(), V2Expr::Ident(_, f) if f == "expr")
                    && !self.user_callable_named(callee, *cspan)?
                {
                    let cmp = self.format_padded_compare(args, *cspan)?;
                    return Ok(Some(format!("!{cmp}")));
                }
                if let Some(neg) = self.try_lower_negated_simple_air_cond(inner)? {
                    return Ok(Some(neg));
                }
                Ok(None)
            }
            V2Expr::Binary { span, lhs, op, rhs } => match op {
                V2BinOp::And | V2BinOp::Or => Ok(None),
                V2BinOp::Eq
                | V2BinOp::Ne
                | V2BinOp::Lt
                | V2BinOp::Le
                | V2BinOp::Gt
                | V2BinOp::Ge
                | V2BinOp::FlagTest => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    let sym = cmp_op_str(*op);
                    Ok(Some(format!("{l} {sym} {r}")))
                }
                _ => Err(Error::at(
                    expr.span(),
                    "arithmetic expression cannot be used directly as a boolean condition",
                )),
            },
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } => {
                if matches!(callee.as_ref(), V2Expr::Ident(_, name) if name == "create_object")
                    && has_create_dest(args)
                    && !self.user_callable_named(callee, *span)?
                {
                    let prim = self.format_create_object(type_args, args, *span)?.0;
                    self.cursor_moved_here = true;
                    return Ok(Some(prim));
                }
                if !type_args.is_empty() {
                    return Ok(None);
                }
                if let Some(sig) = self.resolve_callable(callee, *span)? {
                    return match sig.ret {
                        // An `Option<T>` call tests `Some` (its true exit), like `-> bool`.
                        ResolvedReturnAbi::Bool
                        | ResolvedReturnAbi::Result
                        | ResolvedReturnAbi::OptionValue { .. } => {
                            Ok(Some(self.prepare_callable_call(&sig, args, *span)?))
                        }
                        _ => Err(Error::at(
                            *span,
                            format!(
                                "{} cannot be used as a condition (only '-> bool', '-> Result' and '-> Option<T>' calls can)",
                                sig.display
                            ),
                        )),
                    };
                }
                if let V2Expr::Ident(_, fname) = callee.as_ref() {
                    match fname.as_str() {
                        "can_afford" => {
                            return Ok(Some(self.format_alter_budget(args, *span, true, false)?));
                        }
                        "debit_funds" => {
                            return Ok(Some(self.format_alter_budget(args, *span, false, false)?));
                        }
                        "credit_funds" => {
                            return Ok(Some(self.format_alter_budget(args, *span, false, true)?));
                        }
                        "dialog" => return Ok(Some(self.format_dialog(args, *span)?)),
                        "expr"
                            if self
                                .env
                                .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                                .is_none() =>
                        {
                            return Ok(Some(self.format_padded_compare(args, *span)?));
                        }
                        "route_to" => {
                            return Ok(Some(self.format_slot_prim("route_to", args, *span)?));
                        }
                        "snap" => return Ok(Some(self.format_slot_prim("snap", args, *span)?)),
                        // Find Best Object's own node: true leaves the found object in
                        // `stack_obj`, false leaves `stack_obj` as it was (`sims-vm`
                        // `primitives/find_best_object.rs`). The tree keeps its cursor through
                        // later builtins (`ExplicitStackOps`), like `set_to_next`.
                        "find_best_object"
                            if self
                                .env
                                .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                                .is_none() =>
                        {
                            let prim = self.parse_find_best_object(&[], args, *span)?.prim_air;
                            self.cursor_moved_here = true;
                            self.stack_obj_may_be_self = true;
                            return Ok(Some(prim));
                        }
                        _ => {}
                    }
                    if let Some((fn_mod, fn_decl, is_local)) =
                        self.env
                            .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                        && self.helper_returns_condition(&fn_mod, &fn_decl, is_local)
                        && self.has_single_inline_tail_return(&fn_decl)
                    {
                        let (text, _) = self
                            .inline_helper_call_mode(
                                &fn_mod,
                                &fn_decl,
                                is_local,
                                args,
                                *span,
                                InlineCallMode::TailCondition,
                                false,
                            )?
                            .expect("tail bool helpers return a condition");
                        return Ok(Some(text));
                    }
                    if self
                        .env
                        .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                        .is_none()
                    {
                        return self.format_prim_builtin(fname, args, *span);
                    }
                    return Ok(None);
                }
                Ok(None)
            }
            V2Expr::MethodCall { method, .. } if method == "run_functional" => Ok(None),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if method == "is_type" && type_args.is_empty() => {
                Ok(Some(self.format_is_type(receiver, args, *span)?))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if method == "remove" => Ok(Some(
                self.format_remove_method(receiver, type_args, args, *span)?,
            )),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if matches!(method.as_str(), "debit_funds" | "credit_funds") => Ok(Some(
                self.format_budget_method(receiver, method, type_args, args, *span)?,
            )),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if is_bitflag_predicate(method) => {
                if !type_args.is_empty() {
                    return Err(Error::at(
                        *span,
                        format!("'.{method}()' does not accept type arguments"),
                    ));
                }
                Ok(Some(self.lower_bitflag_predicate(
                    receiver, method, args, *span, false,
                )?))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if type_args.is_empty()
                && !is_self_builtin_method(method)
                && (self.is_self_receiver_expr(receiver)
                    || self.is_stack_obj_receiver_expr(receiver)) =>
            {
                if let Some((sig, wrap)) = self.resolve_method_callable(receiver, method, *span)? {
                    return match sig.ret {
                        ResolvedReturnAbi::Bool
                        | ResolvedReturnAbi::Result
                        | ResolvedReturnAbi::OptionValue { .. } => {
                            let call = self.prepare_callable_call(&sig, args, *span)?;
                            if let Some(saved) = self.begin_self_cursor_call(&sig, wrap, *span)? {
                                let tmp = self.fresh("call");
                                self.line(format!("let {tmp} = 0;"));
                                self.line(format!("if {call} {{"));
                                self.em.indent();
                                self.emit_store(&tmp, ":=", "1");
                                self.em.dedent();
                                self.line("}".to_owned());
                                self.stack_op(mir::StackObjOp::Set(&saved));
                                Ok(Some(format!("{tmp} != 0")))
                            } else {
                                Ok(Some(call))
                            }
                        }
                        _ => Err(Error::at(
                            *span,
                            format!(
                                "{} cannot be used as a condition (only '-> bool', '-> Result' and '-> Option<T>' calls can)",
                                sig.display
                            ),
                        )),
                    };
                }
                if self.is_self_receiver_expr(receiver)
                    && let Some((fn_mod, fn_decl, is_local)) =
                        self.env
                            .lookup_fn(&self.owner_module, method, self.in_object_scope)
                {
                    if self.helper_returns_condition(&fn_mod, &fn_decl, is_local)
                        && self.has_single_inline_tail_return(&fn_decl)
                    {
                        let (text, _) = self
                            .inline_helper_call_mode(
                                &fn_mod,
                                &fn_decl,
                                is_local,
                                args,
                                *span,
                                InlineCallMode::TailCondition,
                                true,
                            )?
                            .expect("tail bool helpers return a condition");
                        return Ok(Some(text));
                    }
                    return Ok(None);
                }
                let (val, ty) = self.lower_value_expr(expr)?;
                if ty != ValueType::Bool {
                    return Err(Error::at(
                        expr.span(),
                        "expected boolean condition (use an explicit comparison like 'x != 0')",
                    ));
                }
                Ok(Some(format!("{val} != 0")))
            }
            _ => {
                let (val, ty) = self.lower_value_expr(expr)?;
                if ty != ValueType::Bool {
                    return Err(Error::at(
                        expr.span(),
                        "expected boolean condition (use an explicit comparison like 'x != 0')",
                    ));
                }
                Ok(Some(format!("{val} != 0")))
            }
        }
    }

    pub(super) fn try_lower_negated_simple_air_cond(
        &mut self,
        expr: &V2Expr,
    ) -> Result<Option<String>> {
        match expr {
            V2Expr::Bool(_, true) => Ok(Some("1 == 0".to_owned())),
            V2Expr::Bool(_, false) => Ok(Some("1 == 1".to_owned())),
            V2Expr::Ident(_, name)
                if matches!(self.lookup_var(name), Some(Binding::AutonomousFlag)) =>
            {
                Ok(Some("param[0] != 1".to_owned()))
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => self.try_lower_simple_air_cond(inner),
            V2Expr::Binary { span, lhs, op, rhs } => match op {
                V2BinOp::And | V2BinOp::Or => Ok(None),
                V2BinOp::Eq => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(format!("{l} != {r}")))
                }
                V2BinOp::Ne => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(format!("{l} == {r}")))
                }
                V2BinOp::Lt => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(format!("{l} >= {r}")))
                }
                V2BinOp::Le => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(format!("{l} > {r}")))
                }
                V2BinOp::Gt => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(format!("{l} <= {r}")))
                }
                V2BinOp::Ge => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(format!("{l} < {r}")))
                }
                V2BinOp::FlagTest => {
                    let (l, r) = self.lower_cmp_operands(lhs, *op, rhs, *span)?;
                    Ok(Some(format!("!{l} flag_test {r}")))
                }
                _ => Err(Error::at(
                    expr.span(),
                    "cannot apply '!' to arithmetic expression",
                )),
            },
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } if type_args.is_empty()
                && matches!(callee.as_ref(), V2Expr::Ident(_, f) if f == "expr")
                && !self.user_callable_named(callee, *span)? =>
            {
                Ok(Some(self.format_padded_compare_as(args, *span, true)?))
            }
            V2Expr::Call { .. } => {
                if let Some(pos) = self.try_lower_simple_air_cond(expr)? {
                    return Ok(Some(format!("!{pos}")));
                }
                Ok(None)
            }
            V2Expr::MethodCall { method, .. } if method == "run_functional" => Ok(None),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if method == "is_type" && type_args.is_empty() => Ok(Some(format!(
                "!{}",
                self.format_is_type(receiver, args, *span)?
            ))),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if method == "remove" => Ok(Some(format!(
                "!{}",
                self.format_remove_method(receiver, type_args, args, *span)?
            ))),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if matches!(method.as_str(), "debit_funds" | "credit_funds") => Ok(Some(format!(
                "!{}",
                self.format_budget_method(receiver, method, type_args, args, *span)?
            ))),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if is_bitflag_predicate(method) => {
                if !type_args.is_empty() {
                    return Err(Error::at(
                        *span,
                        format!("'.{method}()' does not accept type arguments"),
                    ));
                }
                Ok(Some(self.lower_bitflag_predicate(
                    receiver, method, args, *span, true,
                )?))
            }
            V2Expr::MethodCall {
                receiver,
                method,
                type_args,
                ..
            } if type_args.is_empty()
                && !is_self_builtin_method(method)
                && (self.is_self_receiver_expr(receiver)
                    || self.is_stack_obj_receiver_expr(receiver)) =>
            {
                if let Some(pos) = self.try_lower_simple_air_cond(expr)? {
                    if let Some(lhs) = pos.strip_suffix(" != 0") {
                        return Ok(Some(format!("{lhs} == 0")));
                    }
                    return Ok(Some(format!("!{pos}")));
                }
                Ok(None)
            }
            _ => {
                let (val, ty) = self.lower_value_expr(expr)?;
                if ty != ValueType::Bool {
                    return Err(Error::at(
                        expr.span(),
                        "cannot apply '!' to non-bool expression",
                    ));
                }
                Ok(Some(format!("{val} == 0")))
            }
        }
    }

    /// Evaluates an arbitrary boolean expression (including short-circuit `&&`, `||`, `!`,
    /// helper calls, and `run_functional`) into `dst_local` (`0` or `1`).
    pub(super) fn emit_bool_into_local(&mut self, expr: &V2Expr, dst_local: &str) -> Result<()> {
        if let Some(b) = self.try_eval_const_bool(expr) {
            self.emit_store(dst_local, ":=", if b { "1" } else { "0" });
            return Ok(());
        }
        match expr {
            V2Expr::Binary {
                lhs,
                op: V2BinOp::And,
                rhs,
                ..
            } => {
                // Short-circuit `lhs && rhs`: evaluate rhs ONLY when lhs is true!
                self.emit_bool_into_local(lhs, dst_local)?;
                self.line(format!("if {dst_local} != 0 {{"));
                self.em.indent();
                self.emit_bool_into_local(rhs, dst_local)?;
                self.em.dedent();
                self.line("}".to_owned());
                Ok(())
            }
            V2Expr::Binary {
                lhs,
                op: V2BinOp::Or,
                rhs,
                ..
            } => {
                // Short-circuit `lhs || rhs`: evaluate rhs ONLY when lhs is false!
                self.emit_bool_into_local(lhs, dst_local)?;
                self.line(format!("if {dst_local} == 0 {{"));
                self.em.indent();
                self.emit_bool_into_local(rhs, dst_local)?;
                self.em.dedent();
                self.line("}".to_owned());
                Ok(())
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => {
                if let Some(neg) = self.try_lower_negated_simple_air_cond(inner)? {
                    self.line(format!("if {neg} {{"));
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "1");
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "0");
                    self.em.dedent();
                    self.line("}".to_owned());
                } else {
                    self.emit_bool_into_local(inner, dst_local)?;
                    self.line(format!("if {dst_local} == 0 {{"));
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "1");
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "0");
                    self.em.dedent();
                    self.line("}".to_owned());
                }
                Ok(())
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if method == "run_functional" => {
                if !type_args.is_empty() {
                    return Err(Error::at(
                        *span,
                        "type arguments on run_functional are only valid inside 'let Some(x) = obj.run_functional::<T>(...)'",
                    ));
                }
                self.emit_run_functional(receiver, args, *span, Some(dst_local))
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if type_args.is_empty()
                && !is_self_builtin_method(method)
                && (self.is_self_receiver_expr(receiver)
                    || self.is_stack_obj_receiver_expr(receiver)) =>
            {
                if let Some(simple) = self.try_lower_simple_air_cond(expr)? {
                    self.line(format!("if {simple} {{"));
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "1");
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "0");
                    self.em.dedent();
                    self.line("}".to_owned());
                    return Ok(());
                }
                if let Some((fn_mod, fn_decl, is_local)) =
                    self.env
                        .lookup_fn(&self.owner_module, method, self.in_object_scope)
                {
                    let (rv, vty) = self
                        .inline_helper_call(&fn_mod, &fn_decl, is_local, args, *span, true)?
                        .ok_or_else(|| {
                            Error::at(
                                *span,
                                format!("void helper function '{method}' cannot be used as bool"),
                            )
                        })?;
                    if vty != ValueType::Bool {
                        let actual = self.env.display_value_type(&vty);
                        return Err(Error::at(
                            *span,
                            format!(
                                "helper function '{method}' returns '{actual}' and cannot be used directly as a bool condition (use an explicit comparison)"
                            ),
                        ));
                    }
                    self.emit_store(dst_local, ":=", &rv);
                    return Ok(());
                }
                Err(Error::at(*span, format!("unknown method '.{method}(...)'")))
            }
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } => {
                if let V2Expr::Ident(_, fname) = callee.as_ref()
                    && fname == "create_object"
                    && !self.user_callable_named(callee, *span)?
                {
                    // `if create_object(...)`: success flag only; `stack_obj` gets back its
                    // pre-call value on both edges (bind the new object with
                    // `let Some(x) = create_object(...)`).
                    let (prim, _) = self.format_create_object(type_args, args, *span)?;
                    let saved = if has_create_dest(args) {
                        self.cursor_moved_here = true;
                        None
                    } else {
                        let pre = self.fresh("pre_stack_obj");
                        self.stack_op(mir::StackObjOp::Save(&pre));
                        Some(pre)
                    };
                    self.line(format!("if {prim} {{"));
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "1");
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "0");
                    self.em.dedent();
                    self.line("}".to_owned());
                    if let Some(saved) = saved {
                        self.stack_op(mir::StackObjOp::Set(&saved));
                    }
                    return Ok(());
                }
                if !type_args.is_empty() {
                    if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "find_best_object") {
                        return Err(Error::at(
                            *span,
                            "find_best_object::<T>() binds the object it checks against T: use 'let Some(x) = find_best_object::<T>(..) else { .. };' (the untyped search is a condition)",
                        ));
                    }
                    return Err(Error::at(
                        *span,
                        "type arguments are only supported on 'create_object::<T>', 'find_best_object::<T>', and 'objects_of::<T>'",
                    ));
                }
                if let Some(simple) = self.try_lower_simple_air_cond(expr)? {
                    self.line(format!("if {simple} {{"));
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "1");
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.emit_store(dst_local, ":=", "0");
                    self.em.dedent();
                    self.line("}".to_owned());
                    return Ok(());
                }
                if let V2Expr::Ident(_, fname) = callee.as_ref()
                    && let Some((fn_mod, fn_decl, is_local)) =
                        self.env
                            .lookup_fn(&self.owner_module, fname, self.in_object_scope)
                {
                    let (rv, vty) = self
                        .inline_helper_call(&fn_mod, &fn_decl, is_local, args, *span, false)?
                        .ok_or_else(|| {
                            Error::at(
                                *span,
                                format!("void helper function '{fname}' cannot be used as bool"),
                            )
                        })?;
                    if vty != ValueType::Bool {
                        let actual = self.env.display_value_type(&vty);
                        return Err(Error::at(
                            *span,
                            format!(
                                "helper function '{fname}' returns '{actual}' and cannot be used directly as a bool condition (use an explicit comparison)"
                            ),
                        ));
                    }
                    self.emit_store(dst_local, ":=", &rv);
                    return Ok(());
                }
                Err(Error::at(*span, "unsupported boolean call expression"))
            }
            _ => {
                let simple = self
                    .try_lower_simple_air_cond(expr)?
                    .ok_or_else(|| Error::at(expr.span(), "expected boolean expression"))?;
                self.line(format!("if {simple} {{"));
                self.em.indent();
                self.emit_store(dst_local, ":=", "1");
                self.em.dedent();
                self.line("} else {".to_owned());
                self.em.indent();
                self.emit_store(dst_local, ":=", "0");
                self.em.dedent();
                self.line("}".to_owned());
                Ok(())
            }
        }
    }

    /// Emits direct, zero-temporary short-circuit `return true` / `return false` for
    /// `guard(sim) => <expr>` and cleanup-free `return <expr>;`.
    /// Lowers a block in its own scope.
    pub(super) fn lower_block(&mut self, stmts: &[V2Stmt]) -> Result<()> {
        self.push_scope(ScopeFrame::block());
        let r = self.lower_stmts(stmts);
        let p = self.pop_scope_and_run_cleanups();
        r.and(p)
    }

    /// One branch of an `if` statement (a block) or `if` expression (a value into `result`).
    pub(super) fn lower_branch(
        &mut self,
        body: ArmBody<'_>,
        result: Option<&mut MatchResult>,
    ) -> Result<()> {
        match body {
            ArmBody::Stmts(stmts) => self.lower_block(stmts),
            ArmBody::Value(_) => self.lower_match_arm(body, result),
        }
    }

    /// One branch of an `if` / `match` expression: a value, or (in a `let` initializer's chain,
    /// `may_diverge`) a `{ ..; return ..; }` block that leaves on every path, lowered as a
    /// statement arm. It writes no value, so the binding is never read unset.
    pub(super) fn value_arm<'e>(&self, e: &'e V2Expr, may_diverge: bool) -> Result<ArmBody<'e>> {
        let V2Expr::Block { span, body } = e else {
            return Ok(ArmBody::Value(e));
        };
        if !may_diverge {
            return Err(Error::at(
                *span,
                "a diverging '{ ..; return ..; }' branch can only be a branch of 'let x = if ..' or 'let x = match ..'",
            ));
        }
        // Raw code that may jump out (a `break`, a branch to a label or node) could reach the
        // join without a value, so the leaving analysis cannot vouch for it.
        let raw_jumps = super::specialize::stmts_any(body, &|s| {
            matches!(s, V2Stmt::RawAir { code, .. }
                if super::raw_facts::raw_facts(code, None).may_jump_out())
        });
        if raw_jumps {
            return Err(Error::at(
                *span,
                "this branch yields no value, and its 'raw { .. }' code may jump out of it ('break', or a branch to a label or node), so it cannot be checked to leave; write the branch without raw jumps",
            ));
        }
        if !stmts_unconditionally_diverge(body, self.env, &self.owner_module, self.in_object_scope)
        {
            return Err(Error::at(
                *span,
                "this branch yields no value, so it must leave on every path (end it with 'return', 'break' or 'continue')",
            ));
        }
        Ok(ArmBody::Stmts(body))
    }

    /// `if c { a } else { b }` as a value, written to `dest` (or a fresh local). The condition
    /// takes the `if` statement's paths: constant fold (the untaken branch is still checked),
    /// short-circuit `||` / `&&`, a simple test, or a `__cond` local.
    pub(super) fn lower_if_expr(
        &mut self,
        span: Span,
        cond: &V2Expr,
        then_value: &V2Expr,
        else_value: &V2Expr,
        dest: Option<&str>,
        may_diverge: bool,
    ) -> Result<(String, ValueType)> {
        let (dest, ty) = self.lower_if_expr_opt(cond, then_value, else_value, dest, may_diverge)?;
        let ty = ty
            .ok_or_else(|| Error::at(span, "'if' expression has no value (every branch leaves)"))?;
        Ok((dest, ty))
    }

    /// [`Self::lower_if_expr`], with no type when every branch leaves (a nested chain of a
    /// `let` initializer, whose enclosing chain has the value: `else if c { return 1; } else
    /// { return 2; }`).
    pub(super) fn lower_if_expr_opt(
        &mut self,
        cond: &V2Expr,
        then_value: &V2Expr,
        else_value: &V2Expr,
        dest: Option<&str>,
        may_diverge: bool,
    ) -> Result<(String, Option<ValueType>)> {
        let (then_b, else_b) = (
            self.value_arm(then_value, may_diverge)?,
            self.value_arm(else_value, may_diverge)?,
        );
        let dest = match dest {
            Some(d) => d.to_owned(),
            None => {
                let d = self.fresh("ifv");
                self.line(format!("let {d};"));
                d
            }
        };
        let mut result = MatchResult {
            dest: dest.clone(),
            ty: None,
            if_expr: true,
            may_diverge,
        };
        if let Some(const_b) = self
            .try_eval_const_bool(cond)
            .or_else(|| self.try_fold_literal_cond(cond))
        {
            self.check_folded_cond(cond)?;
            if const_b {
                self.lower_match_arm(then_b, Some(&mut result))?;
                self.check_match_arm(else_b, Some(&mut result))?;
            } else {
                self.check_match_arm(then_b, Some(&mut result))?;
                self.lower_match_arm(else_b, Some(&mut result))?;
            }
        } else if !self.try_lower_short_circuit_if(cond, then_b, else_b, Some(&mut result))? {
            let cond_text = if let Some(simple) = self.try_lower_simple_air_cond(cond)? {
                simple
            } else {
                let c = self.fresh("cond");
                self.line(format!("let {c} = 0;"));
                self.emit_bool_into_local(cond, &c)?;
                format!("{c} != 0")
            };
            self.line(format!("if {cond_text} {{"));
            self.em.indent();
            let r1 = self.lower_match_arm(then_b, Some(&mut result));
            self.em.dedent();
            r1?;
            self.line("} else {".to_owned());
            self.em.indent();
            let r2 = self.lower_match_arm(else_b, Some(&mut result));
            self.em.dedent();
            r2?;
            self.line("}".to_owned());
        }
        Ok((dest, result.ty))
    }

    /// Whether `if` bodies may sit inside a condition-free single-pass loop: nothing in them,
    /// or in what lowering adds, may `break` / `continue` an enclosing loop.
    pub(super) fn single_pass_loop_ok(&self, bodies: &[ArmBody<'_>]) -> bool {
        self.active_inline_fn.is_none()
            && !self.in_defer()
            && self.enclosing_cancel_flag().is_none()
            && !bodies.iter().any(|&b| arm_exits_loop(b))
    }

    /// `if` on a flat `a || b || ..` or `a && b && ..` of simple conditions, without a `__cond`
    /// local. Each test keeps its place in evaluation order:
    /// - `a || b`: `while true { if !a { if !b { E; break; } } T; break; }`
    /// - `a && b` with `else`: `while true { if a { if b { T; break; } } E; break; }`
    /// - `a && b` without `else`: `if a { if b { T } }`
    ///
    /// Returns `false`, with nothing emitted, when the shape does not apply.
    pub(super) fn try_lower_short_circuit_if(
        &mut self,
        cond: &V2Expr,
        then_body: ArmBody<'_>,
        else_body: ArmBody<'_>,
        mut result: Option<&mut MatchResult>,
    ) -> Result<bool> {
        let V2Expr::Binary { op, .. } = cond else {
            return Ok(false);
        };
        let op = *op;
        if !matches!(op, V2BinOp::And | V2BinOp::Or) {
            return Ok(false);
        }
        let mut leaves = Vec::new();
        flatten_logic_chain(cond, op, &mut leaves);
        let has_else = !matches!(else_body, ArmBody::Stmts(s) if s.is_empty());
        let looped = op == V2BinOp::Or || has_else;
        if looped && !self.single_pass_loop_ok(&[then_body, else_body]) {
            // `if a || b || .. { break/continue; }` (with no `else`, outside `defer` / inline /
            // cancel-flag wrappers) cannot wrap `break`/`continue` in a synthetic `while true`,
            // so lower each leaf directly to `if leaf { <jump> }` with zero extra nodes or locals
            // whenever `last_result` matches the `__cond != 0` fallback on every observable path.
            // Runs transactionally on a clone so a failing leaf never pollutes declarations,
            // fresh counters, dialog strings, or inherit call facts.
            if op == V2BinOp::Or
                && !has_else
                && result.is_none()
                && self.active_inline_fn.is_none()
                && !self.in_defer()
                && self.enclosing_cancel_flag().is_none()
                && self.cleanup_scopes.iter().all(|f| f.cleanups.is_empty())
                && let ArmBody::Stmts(
                    [jump_stmt @ (V2Stmt::Break { .. } | V2Stmt::Continue { .. })],
                ) = then_body
            {
                let marks_len = self.stmt_marks.len();
                let prefix = self.em.take_text();
                let mut trial = self.clone();
                self.em.set_text(prefix);
                let dialog_strings = self.env.dialog_strings.borrow().clone();
                let inherit_calls = self.env.inherit_calls.borrow().clone();
                let restore_env = |this: &Self| {
                    *this.env.dialog_strings.borrow_mut() = dialog_strings;
                    *this.env.inherit_calls.borrow_mut() = inherit_calls;
                };
                for (idx, leaf) in leaves.iter().enumerate() {
                    let leaf_mark = trial.em.mark();
                    let text = match trial.try_lower_simple_air_cond(leaf) {
                        Ok(Some(text)) => text,
                        Ok(None) => {
                            restore_env(self);
                            return Ok(false);
                        }
                        Err(e) => {
                            restore_env(self);
                            return Err(e);
                        }
                    };
                    let negated = text.starts_with('!');
                    // `__cond != 0` sets `last_result = true` via `let __cond = 0;` before leaf 0,
                    // enters subsequent leaves with `last_result = true`, takes the jump with
                    // `last_result = true`, and falls through with `last_result = false`.
                    let leaf_ignores =
                        air_leaf_ignores_last_result(trial.em.since(leaf_mark), &text);
                    if !leaf_ignores
                        || (negated && !trial.jump_target_ignores_last_result(jump_stmt))
                        || (idx + 1 == leaves.len() && negated && !trial.next_ignores_last_result)
                    {
                        restore_env(self);
                        return Ok(false);
                    }
                    trial.line(format!("if {text} {{"));
                    trial.em.indent();
                    if let Err(e) = trial.lower_branch(then_body, None) {
                        restore_env(self);
                        return Err(e);
                    }
                    trial.em.dedent();
                    trial.line("}".to_owned());
                }
                self.commit_trial(trial, marks_len);
                return Ok(true);
            }
            return Ok(false);
        }
        let marks_len = self.stmt_marks.len();
        let prefix = self.em.take_text();
        let mut trial = self.clone();
        self.em.set_text(prefix);
        let dialog_strings = self.env.dialog_strings.borrow().clone();
        let inherit_calls = self.env.inherit_calls.borrow().clone();
        let restore_env = |this: &Self| {
            *this.env.dialog_strings.borrow_mut() = dialog_strings;
            *this.env.inherit_calls.borrow_mut() = inherit_calls;
        };
        if looped {
            trial.line("while true {".to_owned());
            trial.em.indent();
        }
        for leaf in &leaves {
            let text = match trial.try_lower_simple_air_cond(leaf) {
                Ok(Some(text)) => text,
                Ok(None) => {
                    restore_env(self);
                    return Ok(false);
                }
                Err(e) => {
                    restore_env(self);
                    return Err(e);
                }
            };
            let text = if op == V2BinOp::Or {
                negate_air_cond(&text)
            } else {
                text
            };
            trial.line(format!("if {text} {{"));
            trial.em.indent();
        }
        self.commit_trial(trial, marks_len);
        let (inner, outer) = if op == V2BinOp::Or {
            (else_body, then_body)
        } else {
            (then_body, else_body)
        };
        let before_stack_self = self.stack_obj_may_be_self;
        let before_cursor_moved = self.cursor_moved_here;
        self.lower_branch(inner, result.as_deref_mut())?;
        let after_inner_stack_self = self.stack_obj_may_be_self;
        let after_inner_cursor_moved = self.cursor_moved_here;
        if looped {
            self.line("break;".to_owned());
        }
        for _ in &leaves {
            self.em.dedent();
            self.line("}".to_owned());
        }
        if looped {
            self.stack_obj_may_be_self = before_stack_self;
            self.cursor_moved_here = before_cursor_moved;
            self.lower_branch(outer, result)?;
            let after_outer_stack_self = self.stack_obj_may_be_self;
            let after_outer_cursor_moved = self.cursor_moved_here;
            self.stack_obj_may_be_self = after_inner_stack_self || after_outer_stack_self;
            self.cursor_moved_here = after_inner_cursor_moved || after_outer_cursor_moved;
            self.line("break;".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
        } else {
            self.stack_obj_may_be_self = before_stack_self || after_inner_stack_self;
            self.cursor_moved_here = before_cursor_moved || after_inner_cursor_moved;
        }
        Ok(true)
    }

    /// Commits a transactional trial clone, rebasing any `stmt_marks` recorded during the trial
    /// from the trial's 0-based emitter buffer onto `self.em`'s prefix offset.
    fn commit_trial(&mut self, mut trial: Self, marks_len: usize) {
        let prefix_len = self.em.mark();
        for (mark, _) in &mut trial.stmt_marks[marks_len..] {
            *mark += prefix_len;
        }
        self.em.append(trial.em.text());
        trial.em.set_text(self.em.take_text());
        *self = trial;
    }

    /// Whether executing `stmts` (then falling through to a continuation whose own status is
    /// `after`) is guaranteed to overwrite `last_result` with its first surviving BHAV node
    /// without reading `last_result`, faulting, yielding, or running a callback.
    pub(super) fn stmts_ignore_last_result(&self, stmts: &[V2Stmt], after: bool) -> bool {
        for stmt in stmts {
            match stmt {
                // `let x: T;` emits no BHAV instruction.
                V2Stmt::LetUninit { .. } => continue,
                _ => return self.stmt_ignores_last_result(stmt),
            }
        }
        after
    }

    fn stmt_ignores_last_result(&self, stmt: &V2Stmt) -> bool {
        match stmt {
            V2Stmt::Assign {
                target,
                op,
                value,
                pad4: None,
                ..
            } => {
                // Only `temp[0..8]` assignments with an infallible operand survive copy
                // forwarding and dead-store elimination without ever faulting or running a
                // callback. Exclude self-assign `temp[i] = temp[i]`, which `opt::drop_self_stores`
                // removes.
                matches!(
                    op,
                    V2AssignOp::Set
                        | V2AssignOp::Add
                        | V2AssignOp::Sub
                        | V2AssignOp::Mul
                        | V2AssignOp::BitAnd
                        | V2AssignOp::BitOr
                        | V2AssignOp::BitXor
                        | V2AssignOp::FlagSet
                        | V2AssignOp::FlagClear
                ) && self.is_infallible_plain_operand(value)
                    && bare_temp_index(target).is_some_and(|dst_temp| {
                        !(*op == V2AssignOp::Set && bare_temp_index(value) == Some(dst_temp))
                    })
            }
            V2Stmt::If { cond, .. } | V2Stmt::While { cond, .. } => {
                self.expr_starts_with_infallible_test(cond)
            }
            V2Stmt::ForEach { iter, .. } => match iter {
                ForEachIter::ObjectsByGuid(_)
                | ForEachIter::LotSims
                | ForEachIter::LotObjects
                | ForEachIter::ObjectsOf { .. } => true,
                ForEachIter::Range { start, end, .. } => {
                    self.is_infallible_plain_operand(start) && self.is_infallible_plain_operand(end)
                }
                ForEachIter::SelfParts => false,
            },
            V2Stmt::Expr { expr, .. } => self.infallible_expr_stmt_ignores_last_result(expr),
            V2Stmt::Break { .. } | V2Stmt::Continue { .. } => {
                self.jump_target_ignores_last_result(stmt)
            }
            _ => false,
        }
    }

    fn infallible_expr_stmt_ignores_last_result(&self, expr: &V2Expr) -> bool {
        match expr {
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                method == "play_sound"
                    && matches!(receiver.as_ref(), V2Expr::Ident(_, n) if n == "me" || n == "self")
                    && args
                        .iter()
                        .all(|a| self.is_infallible_plain_operand(&a.value))
            }
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } if type_args.is_empty()
                && !self.user_callable_named(callee, *span).unwrap_or(true) =>
            {
                matches!(callee.as_ref(), V2Expr::Ident(_, name) if name == "play_sound")
                    && args
                        .iter()
                        .all(|a| self.is_infallible_plain_operand(&a.value))
            }
            _ => false,
        }
    }

    fn jump_target_ignores_last_result(&self, stmt: &V2Stmt) -> bool {
        let (is_continue, label) = match stmt {
            V2Stmt::Break { label, .. } => (false, label.as_deref()),
            V2Stmt::Continue { label, .. } => (true, label.as_deref()),
            _ => return false,
        };
        let floor = self.fn_scope_floor();
        let target = match label {
            Some(lbl) => self.cleanup_scopes[floor..]
                .iter()
                .rposition(|f| f.jump.as_ref().is_some_and(|j| j.name == lbl))
                .map(|rel| floor + rel),
            None => self.cleanup_scopes[floor..]
                .iter()
                .rposition(|f| f.is_loop_body)
                .map(|rel| floor + rel),
        };
        let Some(target) = target else {
            return false;
        };
        let frame = &self.cleanup_scopes[target];
        if is_continue {
            frame.continue_step.is_some() || frame.continue_ignores_last_result
        } else {
            frame.break_ignores_last_result
        }
    }

    /// Whether `expr` begins with a non-constant, non-faulting condition node that overwrites
    /// `last_result` without reading it, yielding, or running a callback.
    pub(super) fn expr_starts_with_infallible_test(&self, expr: &V2Expr) -> bool {
        if self.try_eval_const_bool(expr).is_some() || self.try_fold_literal_cond(expr).is_some() {
            return false;
        }
        match expr {
            V2Expr::Binary {
                lhs,
                op: V2BinOp::And | V2BinOp::Or,
                ..
            } => self.expr_starts_with_infallible_test(lhs),
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => self.expr_starts_with_infallible_test(inner),
            V2Expr::Binary {
                lhs,
                op:
                    V2BinOp::Eq
                    | V2BinOp::Ne
                    | V2BinOp::Lt
                    | V2BinOp::Le
                    | V2BinOp::Gt
                    | V2BinOp::Ge
                    | V2BinOp::FlagTest,
                rhs,
                ..
            } => self.is_infallible_plain_operand(lhs) && self.is_infallible_plain_operand(rhs),
            V2Expr::Ident(_, name) => matches!(self.lookup_var(name), Some(Binding::Local { .. })),
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } if is_bitflag_predicate(method) => {
                self.is_infallible_plain_operand(receiver)
                    && args
                        .iter()
                        .all(|a| self.is_infallible_plain_operand(&a.value))
            }
            _ => false,
        }
    }

    /// Whether `expr` lowers directly to a single infallible `.air` operand (`sims-vm`
    /// `memory.rs`: literals, `temp[0..8]`, `local`, `stack_obj`, `my.id`, or a typed
    /// constant/enum/bitflag path) that never faults, runs callbacks, or emits setup statements.
    fn is_infallible_plain_operand(&self, expr: &V2Expr) -> bool {
        match expr {
            V2Expr::Int(_, _) | V2Expr::Bool(_, _) => true,
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } => matches!(inner.as_ref(), V2Expr::Int(_, _)),
            V2Expr::Ident(_, name) => {
                name == "stack_obj"
                    || matches!(
                        self.lookup_var(name),
                        Some(Binding::Local { .. } | Binding::ConstI16 { .. })
                    )
            }
            V2Expr::Index { base, index, .. } => {
                let V2Expr::Ident(_, name) = base.as_ref() else {
                    return false;
                };
                let V2Expr::Int(_, idx) = index.as_ref() else {
                    return false;
                };
                name == "temp" && (0..8).contains(idx)
            }
            V2Expr::Field { base, field, .. } => {
                matches!(base.as_ref(), V2Expr::Ident(_, owner) if matches!(owner.as_str(), "self" | "me" | "my"))
                    && field == "id"
            }
            V2Expr::Path(_, segs) => segs.len() >= 2,
            _ => false,
        }
    }

    /// Evaluates a helper return before emitting the matching cleanup and caller edge.
    /// A comparison keeps its own polarity, and logical operators short-circuit.
    ///
    /// `exits[v]` says that the edge for the value `v` goes
    /// to an arm that exits the tree with a result. A constant leaf whose value reaches such an
    /// arm leaves its value as the last result with a test node
    /// ([`Self::emit_const_result_node`]), as a non-constant leaf's test does, unless the test
    /// before it on that path already left that value.
    fn emit_inline_bool_edges(
        &mut self,
        expr: &V2Expr,
        terminal: bool,
        exits: [bool; 2],
        edge: &mut dyn FnMut(&mut Self, bool) -> Result<()>,
    ) -> Result<()> {
        let value = match self.try_eval_const_bool(expr) {
            Some(value) => Some(value),
            None => match self.try_fold_literal_cond(expr) {
                Some(value) => {
                    self.check_folded_cond(expr)?;
                    Some(value)
                }
                None => None,
            },
        };
        if let Some(value) = value {
            if exits[usize::from(value)] && self.edge_node_result != Some(value) {
                self.emit_const_result_node(value);
            }
            return edge(self, value);
        }
        match expr {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => {
                return self.emit_inline_bool_edges(
                    inner,
                    terminal,
                    [exits[1], exits[0]],
                    &mut |c, b| edge(c, !b),
                );
            }
            V2Expr::Binary {
                lhs,
                op: op @ (V2BinOp::And | V2BinOp::Or),
                rhs,
                ..
            } => {
                if self.try_fold_literal_cond(lhs) == Some(*op == V2BinOp::Or) {
                    self.check_folded_cond(rhs)?;
                }
                // The value that goes on to `rhs` reaches no arm yet.
                let go_on = usize::from(*op == V2BinOp::And);
                let mut lhs_exits = exits;
                lhs_exits[go_on] = false;
                return self.emit_inline_bool_edges(lhs, terminal, lhs_exits, &mut |c, b| {
                    if b == (*op == V2BinOp::And) {
                        c.emit_inline_bool_edges(rhs, terminal, exits, edge)
                    } else {
                        edge(c, b)
                    }
                });
            }
            _ => {}
        }

        // `Some(saved)` after a `run_functional` test: each edge first restores the stack object
        // (to `saved`, or to the entry object when `saved` is `None`).
        let (test, restore) = if let Some((_, receiver, args, span)) = run_functional_test(expr) {
            let PreparedFunctional {
                prim,
                saved_stack_obj,
                ..
            } = self.prepare_run_functional(receiver, args, span)?;
            (prim, Some(saved_stack_obj))
        } else if let Some(test) = self.try_lower_simple_air_cond(expr)? {
            (test, None)
        } else {
            let local = self.fresh("cond");
            self.line(format!("let {local};"));
            self.emit_bool_into_local(expr, &local)?;
            (format!("{local} != 0"), None)
        };
        self.emit_test_edges(&test, restore.as_ref(), terminal, edge)
    }

    /// A helper's `return <cond>;` routing the caller's branch
    /// ([`Self::emit_inline_bool_edges`]): when a constant condition's arm exits the tree with a
    /// result (`return true;` / `return false;`, as `return h();` gives), a test node still
    /// leaves the condition as the last result, as a non-constant condition's test does and as
    /// a called tree's return would, not the result of the node before it. Ending an active
    /// action records that result (`release_use`).
    ///
    /// The node is left out when the node before already left the value
    /// ([`Self::last_node_result`]), and for any other arm: its own nodes, or the caller's code
    /// after the call, decide the last result (as they do after a call node). A raw block's
    /// layout keeps the test in every case. The test is `if 1 == 1 { <arm> }` for `true` and
    /// `if 1 == 0 { } <arm>` for `false`, so only the taken arm is emitted.
    pub(super) fn emit_inline_return_edges(
        &mut self,
        expr: &V2Expr,
        terminal: bool,
        arms: (&str, &str),
        edge: &mut dyn FnMut(&mut Self, bool) -> Result<()>,
    ) -> Result<()> {
        let value = match self.try_eval_const_bool(expr) {
            Some(value) => Some(value),
            None => match self.try_fold_literal_cond(expr) {
                Some(value) => {
                    self.check_folded_cond(expr)?;
                    Some(value)
                }
                None => None,
            },
        };
        let exits_with_result = |arm: &str| {
            arm.lines()
                .next()
                .is_some_and(|l| matches!(l.trim(), "return true;" | "return false;"))
        };
        let Some(value) = value else {
            // A constant leaf inside the chain (`temp[0] == 1 && false`) follows the same rule.
            self.edge_node_result = None;
            let exits = [exits_with_result(arms.1), exits_with_result(arms.0)];
            return self.emit_inline_bool_edges(expr, terminal, exits, edge);
        };
        let taken = if value { arms.0 } else { arms.1 };
        if !exits_with_result(taken) || self.last_node_result() == Some(value) {
            return edge(self, value);
        }
        if value {
            self.line("if 1 == 1 {".to_owned());
            self.em.indent();
            edge(self, true)?;
            self.em.dedent();
            self.line("}".to_owned());
        } else {
            self.line("if 1 == 0 {".to_owned());
            self.line("}".to_owned());
            edge(self, false)?;
        }
        Ok(())
    }

    /// A test node that leaves `value` as the last result and goes on to the next line on
    /// either exit: `if 1 == 1 { }` / `if 1 == 0 { }`. For a constant leaf of a short circuit
    /// whose arm exits the tree with a result: the test that decided the path before it left
    /// the opposite value.
    fn emit_const_result_node(&mut self, value: bool) {
        self.line(format!("if 1 == {} {{", u8::from(value)));
        self.line("}".to_owned());
        self.edge_node_result = Some(value);
    }

    /// The last result the node just emitted leaves on the straight-line path to the next
    /// line, when the text shows it: `true` after a cell assignment (Expression's assignments
    /// return true); the branch's polarity first thing in an `if <test> {` arm (a node branches on
    /// its result). `None` when unknown.
    fn last_node_result(&self) -> Option<bool> {
        let line = self
            .em
            .text()
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())?
            .trim();
        if is_cell_assignment(line) {
            return Some(true);
        }
        let test = line.strip_prefix("if ")?.strip_suffix(" {")?;
        if test.contains("&&") || test.contains("||") {
            return None;
        }
        Some(!test.starts_with('!'))
    }

    /// `if <test> { <true edge> } <false edge>` (or an `else` arm when not `terminal`); each
    /// edge first restores the stack object to `restore` when given.
    fn emit_test_edges(
        &mut self,
        test: &str,
        restore: Option<&StackRestore>,
        terminal: bool,
        edge: &mut dyn FnMut(&mut Self, bool) -> Result<()>,
    ) -> Result<()> {
        self.line(format!("if {test} {{"));
        self.em.indent();
        // The node's own result on each edge: its polarity, as `!` swaps the exits.
        let simple = restore.is_none() && !test.contains("&&") && !test.contains("||");
        let node_result = |edge: bool| simple.then_some(edge != test.starts_with('!'));
        if let Some(saved) = restore {
            self.emit_stack_restore(saved);
        }
        self.edge_node_result = node_result(true);
        edge(self, true)?;
        self.em.dedent();
        if terminal {
            self.line("}".to_owned());
        } else {
            let else_at = self.em.mark();
            self.line("} else {".to_owned());
            self.em.indent();
            let arm_at = self.em.mark();
            if let Some(saved) = restore {
                self.emit_stack_restore(saved);
            }
            self.edge_node_result = node_result(false);
            edge(self, false)?;
            self.em.dedent();
            if self.em.mark() == arm_at {
                self.em.truncate(else_at);
            }
            self.line("}".to_owned());
            return Ok(());
        }
        if let Some(saved) = restore {
            self.emit_stack_restore(saved);
        }
        self.edge_node_result = node_result(false);
        edge(self, false)?;
        Ok(())
    }

    pub(super) fn emit_return_bool_expr(&mut self, expr: &V2Expr) -> Result<()> {
        self.emit_return_bool_expr_after(expr, None)
    }

    /// [`Self::emit_return_bool_expr`] for `expr`, reached after the test before it left
    /// `last` (`Some(None)`: unknown) as the result; `None` for a whole `return` value. A
    /// constant right side of `&&` / `||` (`return temp[0] == 1 && false;`) leaves its own value
    /// as the tree's last result ([`Self::emit_const_result_node`]), as a non-constant one's
    /// test does, rather than the opposite result of the test before it.
    fn emit_return_bool_expr_after(
        &mut self,
        expr: &V2Expr,
        last: Option<Option<bool>>,
    ) -> Result<()> {
        if let Some(b) = self.try_eval_const_bool(expr) {
            if let Some(last) = last
                && last != Some(b)
            {
                self.emit_const_result_node(b);
            }
            self.line(if b {
                "return true;".to_owned()
            } else {
                "return false;".to_owned()
            });
            return Ok(());
        }
        match expr {
            V2Expr::Binary {
                lhs,
                op: V2BinOp::And,
                rhs,
                ..
            } => {
                // `!` swaps the test's exits, so the false exit still ends on `lhs`'s own result.
                if let Some(pos_lhs) = self.try_lower_simple_air_cond(lhs)? {
                    self.line(format!("if {} {{", swap_exits(&pos_lhs)));
                    self.em.indent();
                    self.line("return false;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.emit_return_bool_expr_after(rhs, Some(test_result(&pos_lhs, true)))
                } else {
                    let tmp = self.fresh("and");
                    self.line(format!("let {tmp} = 0;"));
                    self.emit_bool_into_local(lhs, &tmp)?;
                    self.line(format!("if {tmp} == 0 {{"));
                    self.em.indent();
                    self.line("return false;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.emit_return_bool_expr_after(rhs, Some(Some(false)))
                }
            }
            V2Expr::Binary {
                lhs,
                op: V2BinOp::Or,
                rhs,
                ..
            } => {
                if let Some(pos_lhs) = self.try_lower_simple_air_cond(lhs)? {
                    self.line(format!("if {pos_lhs} {{"));
                    self.em.indent();
                    self.line("return true;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.emit_return_bool_expr_after(rhs, Some(test_result(&pos_lhs, false)))
                } else {
                    let tmp = self.fresh("or");
                    self.line(format!("let {tmp} = 0;"));
                    self.emit_bool_into_local(lhs, &tmp)?;
                    self.line(format!("if {tmp} != 0 {{"));
                    self.em.indent();
                    self.line("return true;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.emit_return_bool_expr_after(rhs, Some(Some(false)))
                }
            }
            _ => {
                if let Some((negated, receiver, args, rspan)) = run_functional_test(expr) {
                    let PreparedFunctional {
                        prim,
                        saved_stack_obj,
                        ..
                    } = self.prepare_run_functional(receiver, args, rspan)?;
                    let bang = if negated { "!" } else { "" };
                    self.line(format!("if {bang}{prim} {{"));
                    self.em.indent();
                    self.emit_stack_restore(&saved_stack_obj);
                    self.line("return true;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.emit_stack_restore(&saved_stack_obj);
                    self.line("return false;".to_owned());
                    return Ok(());
                }
                // `return a == b;` tests `a == b` itself and returns on its exits, so the last
                // result at each return is the test's own (a flipped `a != b` would invert it).
                if let Some(pos) = self.try_lower_simple_air_cond(expr)? {
                    self.line(format!("if {pos} {{"));
                    self.em.indent();
                    self.line("return true;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.line("return false;".to_owned());
                    Ok(())
                } else {
                    let tmp = self.fresh("ret");
                    self.line(format!("let {tmp} = 0;"));
                    self.emit_bool_into_local(expr, &tmp)?;
                    self.line(format!("if {tmp} != 0 {{"));
                    self.em.indent();
                    self.line("return true;".to_owned());
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.line("return false;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    Ok(())
                }
            }
        }
    }
}

/// The result a one-node test `test` leaves on the edge it takes for `value`: its polarity, as
/// `!` swaps the exits. `None` for a test that is not one node.
fn test_result(test: &str, value: bool) -> Option<bool> {
    (!test.contains("&&") && !test.contains("||")).then_some(value != test.starts_with('!'))
}

/// Whether an `.air` line is an assignment (an Expression node, which returns true) to a cell
/// other than a named local: `stack.attr[0] := 1;`, `my.motive.fun += x;`, `temp[2] := 0;`. The
/// optimizer may drop a local's store and a `stack_obj` move, so neither counts.
fn is_cell_assignment(line: &str) -> bool {
    let line = line.trim();
    let Some(body) = line.strip_suffix(';') else {
        return false;
    };
    let ops = [
        " := ",
        " += ",
        " -= ",
        " *= ",
        " /= ",
        " %= ",
        " &= ",
        " |= ",
        " ^= ",
        " flag_set ",
        " flag_clear ",
    ];
    let Some(at) = ops.iter().filter_map(|op| body.find(op)).min() else {
        return false;
    };
    let lhs = &body[..at];
    let first = lhs.split(['.', '[', '(']).next().unwrap_or("");
    !matches!(
        first,
        "let" | "if" | "while" | "return" | "break" | "continue" | "stack_obj" | "local"
    ) && !lhs.contains(' ')
        && (lhs.contains('.') || lhs.contains('[') || lhs.starts_with("scope("))
}

/// The comparison `!(a op b)` is: `<` for `>=`, `==` for `!=`, and so on (not `flag_test`).
fn negated_cmp(op: V2BinOp) -> V2BinOp {
    match op {
        V2BinOp::Eq => V2BinOp::Ne,
        V2BinOp::Ne => V2BinOp::Eq,
        V2BinOp::Lt => V2BinOp::Ge,
        V2BinOp::Le => V2BinOp::Gt,
        V2BinOp::Gt => V2BinOp::Le,
        V2BinOp::Ge => V2BinOp::Lt,
        other => other,
    }
}

/// Whether the lowered `.air` setup lines + condition `cond` for a short-circuit leaf are
/// guaranteed to overwrite `last_result` with their first surviving BHAV node without reading
/// the prior `last_result`, faulting, yielding, or running a callback.
///
/// Requires empty `setup` (so `opt` copy forwarding / dead-store elimination cannot remove a
/// setup `let` and expose a faulting or callback-running instruction) and a single comparison
/// whose operands are infallible (`sims-vm` `memory.rs`: literals, `temp[0..8]`, `stack_obj`,
/// `my.id`, `my.data[0..72]`, or a frame local).
fn air_leaf_ignores_last_result(setup: &str, cond: &str) -> bool {
    if !setup.trim().is_empty() {
        return false;
    }
    let mut bare = cond.strip_prefix('!').unwrap_or(cond).trim();
    if let Some(rest) = bare.strip_prefix("expr(") {
        let Some(close) = rest.find(')') else {
            return false;
        };
        bare = rest[..close].trim();
    }
    if bare.contains('"') || bare.contains('(') {
        return false;
    }
    for op in [" == ", " != ", " <= ", " >= ", " < ", " > ", " flag_test "] {
        if let Some((lhs, rhs)) = bare.split_once(op) {
            return is_infallible_air_operand(lhs.trim()) && is_infallible_air_operand(rhs.trim());
        }
    }
    false
}

/// Whether an `.air` operand token always resolves in `sims-vm/src/memory.rs` without faulting
/// or running callbacks.
fn is_infallible_air_operand(op: &str) -> bool {
    if op.is_empty() {
        return false;
    }
    if op.parse::<i64>().is_ok()
        || op
            .strip_prefix("0x")
            .or_else(|| op.strip_prefix("0X"))
            .is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return true;
    }
    if op == "stack_obj" || op == "my.id" {
        return true;
    }
    if let Some(idx) = op.strip_prefix("temp[").and_then(|s| s.strip_suffix(']')) {
        return idx.parse::<usize>().is_ok_and(|n| n < 8);
    }
    if let Some(idx) = op
        .strip_prefix("my.data[")
        .and_then(|s| s.strip_suffix(']'))
    {
        return idx.parse::<usize>().is_ok_and(|n| n < 72);
    }
    // Plain frame local identifier (`__v_*`, `slot_*`, etc.) — never `stack.*`, `my.*`,
    // `global[...]`, `param[...]`, or `scope(...)`.
    op.bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && op.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// `Some(idx)` when `expr` is `temp[idx]` with `idx in 0..8`.
fn bare_temp_index(expr: &V2Expr) -> Option<i64> {
    let V2Expr::Index { base, index, .. } = expr else {
        return None;
    };
    let V2Expr::Ident(_, name) = base.as_ref() else {
        return None;
    };
    let V2Expr::Int(_, idx) = index.as_ref() else {
        return None;
    };
    (name == "temp" && (0..8).contains(idx)).then_some(*idx)
}
