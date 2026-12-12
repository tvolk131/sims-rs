//! Pure operands and conditions, comparison operands, bitflag predicates and padded compares.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Returns `true` iff lowering `expr` emits zero setup statements and has zero side effects.
    pub(in crate::v2::lower) fn is_pure_single_operand(&self, expr: &V2Expr) -> bool {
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
                && args.len() == 1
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
            // `neighborhood.tutorial_house` is `neighborhood.data[N]`'s one operand.
            V2Expr::Field { .. } if self.neighborhood_named_word(expr).is_some() => true,
            V2Expr::Field { base, field, .. } => match base.as_ref() {
                // A definition cell is read in place only on the stack object.
                V2Expr::Ident(_, bname)
                    if definition_field(field).is_some()
                        && !self.is_bcon_table_ref(bname)
                        && !self.handle_has_state(bname, field) =>
                {
                    self.definition_cell_in_place(bname)
                }
                // `stack_obj.<field>` is the stack object's own cell (no switch), and a person
                // word of an object tree's `me` its runner's `my.` cell.
                V2Expr::Ident(_, bname) => {
                    (self.is_self_ident(bname) && self.self_stack_target() == "stack_obj")
                        || self.is_my_ident(bname)
                        || (self.is_runner_me(bname) && lvalue::my_person_cell(field).is_some())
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
    pub(in crate::v2::lower) fn is_pure_simple_air_cond(&self, expr: &V2Expr) -> bool {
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
            // These cursor/animation operations are a single condition node with no hoisted setup.
            V2Expr::MethodCall { .. }
                if self.extract_unshadowed_builder(expr).is_some_and(|chain| {
                    matches!(
                        (chain.noun, chain.terminal),
                        ("SetToNext", "step")
                            | ("CreateObject", "spawn_into_stack")
                            | ("Anim", "step")
                    )
                }) =>
            {
                true
            }
            // `expr(a > b, 0xNN)` is the comparison's own node.
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } if type_args.is_empty()
                && matches!(callee.as_ref(), V2Expr::Ident(_, f) if f == "expr")
                && !self.user_callable_named(callee, *span).unwrap_or(true) =>
            {
                match args.as_slice() {
                    [cmp, _pad4] => {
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
                    [place, bound] if matches!(&place.value, V2Expr::MutRef { inner, .. } if self.is_pure_single_operand(inner))
                        && self.is_pure_single_operand(&bound.value)
                )
            }
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } => false,
            _ => self.is_pure_single_operand(expr),
        }
    }

    /// A compare operand. v3.3 Wave 7I-1: with `in_place`, an operand that is a
    /// `sprite_flags[i]` cell lets `read_lvalue` test the stack object's cell in place at a
    /// literal index (`temp[0] := 2; if scope(27, 0) == 1`, as the corpus spells it). Every
    /// other read copies the cell as before; a store folds that copy away
    /// (`opt::forward_copies`), a test does not.
    fn lower_cmp_operand(&mut self, expr: &V2Expr, in_place: bool) -> Result<(String, ValueType)> {
        let cell = in_place
            && matches!(expr, V2Expr::Index { base, .. }
                if matches!(base.as_ref(), V2Expr::Field { field, .. } if field == "sprite_flags"));
        self.cmp_cell_in_place = cell;
        let out = self.lower_value_expr(expr);
        self.cmp_cell_in_place = false;
        out
    }

    pub(in crate::v2::lower) fn lower_cmp_operands(
        &mut self,
        lhs: &V2Expr,
        op: V2BinOp,
        rhs: &V2Expr,
        span: Span,
    ) -> Result<(String, String)> {
        // The Expression primitive reads its right operand first, so a left cell read in place
        // would be read after the right one: only a constant right side, which reads nothing
        // and cannot fault, leaves the order of the cell reads (and of their faults) as the
        // copy had it. A right cell is read after the left one is in a local (it is never a
        // pure single operand), so it is always read in place.
        let rhs_const = self.eval_const_i16(rhs).is_ok();
        let (l, l_ty) = self.lower_cmp_operand(lhs, rhs_const)?;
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
            let (r, r_ty) = self.lower_cmp_operand(rhs, true)?;
            (l, r, r_ty)
        } else {
            let snap_l = self.fresh("cmp_l");
            self.emit_let(&snap_l, &l);
            let (r, r_ty) = self.lower_cmp_operand(rhs, true)?;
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
                    matches!(t, ValueType::I16 | ValueType::ObjectId) || is_engine_word(t)
                };
                // Two typed words compare only when they are one type (as `==` requires).
                let typed =
                    |t: &ValueType| matches!(t, ValueType::Bitflags(_) | ValueType::Enum(_));
                let same_kind = !(typed(&l_ty) && typed(&r_ty))
                    || types_compatible_for_assign(&l_ty, &r_ty)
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
                if !(l_ty == ValueType::I16 || is_engine_word(&l_ty)) || r_ty != ValueType::I16 =>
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
    pub(in crate::v2::lower) fn lower_bitflag_predicate(
        &mut self,
        receiver: &V2Expr,
        method: &str,
        args: &[CallArg],
        span: Span,
        negated: bool,
    ) -> Result<mir::Cond> {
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
                mir::Cond::cmp(&lhs_air, "!=", mir::Opnd::Int(0))
            } else {
                mir::Cond::cmp(&lhs_air, "==", mir::Opnd::Int(0))
            });
        }
        if args.len() != 1 {
            return Err(Error::at(
                span,
                format!("'.{method}(flag)' expects exactly 1 positional argument"),
            ));
        }
        if let Some((mask, single_bit)) = self.try_eval_const_bitflag(&args[0].value, &key)? {
            if let Some(bit) = single_bit {
                return Ok(if negated {
                    mir::Cond::negate(mir::Cond::cmp(&lhs_air, "flag_test", bit))
                } else {
                    mir::Cond::cmp(&lhs_air, "flag_test", bit)
                });
            }
            if mask == 0 {
                let res = contains;
                let effective = if negated { !res } else { res };
                return Ok(mir::Cond::cmp(
                    mir::Opnd::Int(1),
                    "==",
                    mir::Opnd::Int(i16::from(effective)),
                ));
            }
            let tmp = self.fresh("bf_tst");
            self.emit_let(&tmp, &lhs_air);
            self.emit_store(&tmp, "&=", mask);
            return Ok(if contains {
                if negated {
                    mir::Cond::cmp(&tmp, "!=", mask)
                } else {
                    mir::Cond::cmp(&tmp, "==", mask)
                }
            } else if negated {
                mir::Cond::cmp(&tmp, "==", mir::Opnd::Int(0))
            } else {
                mir::Cond::cmp(&tmp, "!=", mir::Opnd::Int(0))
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
        self.emit_store(&tmp, "&=", &rhs_air);
        Ok(if contains {
            if negated {
                mir::Cond::cmp(&tmp, "!=", &rhs_air)
            } else {
                mir::Cond::cmp(&tmp, "==", &rhs_air)
            }
        } else if negated {
            mir::Cond::cmp(&tmp, "==", mir::Opnd::Int(0))
        } else {
            mir::Cond::cmp(&tmp, "!=", mir::Opnd::Int(0))
        })
    }

    /// `expr(a > b, 0xNN)`: the comparison `a > b` as one Expression node whose operand
    /// byte 4 holds `0xNN`. No primitive reads that byte (`canonicalize_primitive_operands`),
    /// so it changes nothing the comparison does; a tree lifted from a shipped object keeps it to
    /// encode byte for byte. Both operands must be plain (one operand each, no node before the
    /// comparison), and the `.air` `pad(4: ..)` clause refuses a byte that would change nothing.
    pub(in crate::v2::lower) fn format_padded_compare(
        &mut self,
        args: &[CallArg],
        span: Span,
    ) -> Result<mir::Cond> {
        self.format_padded_compare_as(args, span, false)
    }

    /// [`Self::format_padded_compare`], negated as `!(a > b)` is where a value is computed
    /// (`a <= b`; `!a flag_test b`), so the node is the plain negation's with byte 4 set.
    pub(in crate::v2::lower) fn format_padded_compare_as(
        &mut self,
        args: &[CallArg],
        span: Span,
        negate: bool,
    ) -> Result<mir::Cond> {
        const USAGE: &str = "expr(<a> <op> <b>, 0xNN) takes one comparison of two plain \
                             operands ('==', '!=', '<', '<=', '>', '>=' or '.has_bit(...)') and its \
                             operand byte 4";
        let [arg, pad_arg] = args else {
            return Err(Error::at(span, USAGE));
        };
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
        let byte = self.eval_builtin_int(&pad_arg.value, "expr pad4", 0, 255)? as u8;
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
        let op = match (negate, op) {
            (true, V2BinOp::FlagTest) | (false, _) => *op,
            (true, op) => negated_cmp(*op),
        };
        let cmp = mir::Cond::cmp(&l, cmp_op_str(op), &r);
        let node = Call::new("expr")
            .arg(Opnd::Raw(cmp.text().into()))
            .pad(Pad::Bytes(vec![(4, byte)]));
        Ok(if negate && op == V2BinOp::FlagTest {
            mir::Cond::negate(node)
        } else {
            mir::Cond::call(node)
        })
    }
}
