//! Value expressions: arithmetic in place, the value-expression lowerer, job data, operand
//! snapshots and distances.

use super::*;

mod operands;
mod value;

use operands::{is_has_function_read, option_helper_value_misuse};

impl<'a> TreeLowerer<'a> {
    /// Returns `true` iff `expr` contains a division or remainder whose divisor is not a known
    /// non-zero compile-time constant (and therefore could trap partway through evaluation).
    pub(super) fn expr_may_trap_arith(&self, expr: &V2Expr) -> bool {
        match expr {
            V2Expr::Binary { lhs, op, rhs, .. } => {
                if matches!(op, V2BinOp::Div | V2BinOp::Mod)
                    && !self.eval_const_i16(rhs).is_ok_and(|v| v != 0)
                {
                    return true;
                }
                self.expr_may_trap_arith(lhs) || self.expr_may_trap_arith(rhs)
            }
            V2Expr::Unsafe { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Deref { inner, .. }
            | V2Expr::MutRef { inner, .. } => self.expr_may_trap_arith(inner),
            // A numbered `bcon[A]` is read at runtime, like an `extern bcon` entry.
            V2Expr::Index { .. } if self.bcon_field_ref(expr).is_some() => true,
            V2Expr::Index { base, index, .. } => {
                self.expr_may_trap_arith(base) || self.expr_may_trap_arith(index)
            }
            V2Expr::Field { base, .. } => match self.bcon_field_ref(expr) {
                // `extern bcon` entries are read at runtime and trap when the chunk/entry is
                // missing; private tables are compile-time constants.
                Some(Ok((_, Some(_)))) => false,
                Some(_) => true,
                None => self.expr_may_trap_arith(base),
            },
            V2Expr::Tuple(_, elems) | V2Expr::Array(_, elems) => {
                elems.iter().any(|e| self.expr_may_trap_arith(e))
            }
            V2Expr::Call { .. }
            | V2Expr::MethodCall { .. }
            | V2Expr::Try { .. }
            | V2Expr::Match { .. }
            | V2Expr::If { .. }
            | V2Expr::Block { .. }
            | V2Expr::Closure { .. } => true,
            V2Expr::Int(..)
            | V2Expr::Bool(..)
            | V2Expr::Str(..)
            | V2Expr::Ident(..)
            | V2Expr::Path(..) => {
                // `Table::entry` reads like `Table.entry` (an `extern bcon` read may trap).
                matches!(self.bcon_field_ref(expr), Some(r) if !matches!(r, Ok((_, Some(_)))))
            }
        }
    }

    /// Returns `true` iff reading `expr` may fault at runtime (`sims-vm` `memory.rs`): a read
    /// through the stack object, a foreign handle, a neighbor or a definition, `self` through a
    /// cursor the tree may move, an index outside what every such object has, or a person word
    /// of a runner that may not be a Sim. Locals, temps, constants and the cells
    /// [`Self::safe_cell_air`] accepts never fault.
    pub(super) fn expr_may_fault_read(&self, expr: &V2Expr) -> bool {
        if self.expr_may_trap_arith(expr) {
            return true;
        }
        match expr {
            V2Expr::Int(..)
            | V2Expr::Bool(..)
            | V2Expr::Str(..)
            | V2Expr::Path(..)
            | V2Expr::Ident(..) => false,
            V2Expr::Binary { lhs, rhs, .. } => {
                self.expr_may_fault_read(lhs) || self.expr_may_fault_read(rhs)
            }
            V2Expr::Unary { inner, .. } | V2Expr::Unsafe { inner, .. } => {
                self.expr_may_fault_read(inner)
            }
            V2Expr::Tuple(_, elems) | V2Expr::Array(_, elems) => {
                elems.iter().any(|e| self.expr_may_fault_read(e))
            }
            V2Expr::Field { .. } | V2Expr::Index { .. } => {
                if matches!(self.bcon_field_ref(expr), Some(Ok((_, Some(_))))) {
                    return false;
                }
                !self
                    .known_cell_air(expr)
                    .is_some_and(|air| self.safe_cell_air(&air))
            }
            _ => true,
        }
    }

    /// The `.air` cell a plain field or constant-index read names, when it is one of the running
    /// object's, the Sim's, a temp, a parameter or a global (`None` for anything else).
    fn known_cell_air(&self, expr: &V2Expr) -> Option<String> {
        match expr {
            V2Expr::Field { base, field, .. } => match base.as_ref() {
                V2Expr::Ident(_, b) if self.is_self_ident(b) => {
                    let p = self.self_prefix();
                    if let Some(st) = self.env.states.get(field) {
                        return Some(format!("{p}.attr[{}]", st.attr_index));
                    }
                    let w = match field.as_str() {
                        "graphic" => 0,
                        "prep_score" => 31,
                        "cook_score" => 32,
                        "in_use" => 25,
                        "id" => 11,
                        "room" => 29,
                        other => object_data_word(other)?.index,
                    };
                    Some(format!("{p}.data[{w}]"))
                }
                V2Expr::Ident(_, b) if self.is_my_ident(b) => Some(match field.as_str() {
                    "id" => "my.data[11]".to_owned(),
                    "priority" => "my.person[33]".to_owned(),
                    "room" => "my.data[29]".to_owned(),
                    "age" => "my.person[58]".to_owned(),
                    "visitor_kind" => "my.person[32]".to_owned(),
                    other => match (sim_person_word(other), object_data_word(other)) {
                        (Some(w), _) => format!("my.person[{}]", w.index),
                        (None, Some(w)) => format!("my.data[{}]", w.index),
                        (None, None) => return None,
                    },
                }),
                V2Expr::Field {
                    base: root,
                    field: group,
                    ..
                } if matches!(root.as_ref(), V2Expr::Ident(_, r) if self.is_my_ident(r))
                    && matches!(group.as_str(), "motive" | "skill") =>
                {
                    let air = canonical_air_cell(&format!("my.{group}.{field}"));
                    (air != format!("my.{group}.{field}")).then_some(air)
                }
                _ => None,
            },
            V2Expr::Index { base, index, .. } => {
                let i = self.eval_const_i16(index).ok()?;
                match base.as_ref() {
                    V2Expr::Ident(_, b)
                        if matches!(b.as_str(), "temp" | "global" | "param")
                            && self.lookup_var(b).is_none() =>
                    {
                        Some(format!("{b}[{i}]"))
                    }
                    V2Expr::Field {
                        base: root, field, ..
                    } if matches!(field.as_str(), "attr" | "data" | "person") => {
                        let V2Expr::Ident(_, r) = root.as_ref() else {
                            return None;
                        };
                        let p = if self.is_self_ident(r) {
                            self.self_prefix()
                        } else if self.is_my_ident(r) {
                            "my"
                        } else {
                            return None;
                        };
                        Some(format!("{p}.{field}[{i}]"))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether reading the `.air` cell `air` can never fault (`sims-vm` `memory.rs`):
    /// - `temp[0..8]`, `param[i]` within the frame's arguments, `global[0..32]` (older saves
    ///   keep 32);
    /// - the running object's attributes it declares, and its data words below 64 (the
    ///   smallest object record); through `stack.` only in a Sim tree that never moves the
    ///   cursor, where `stack` is that object;
    /// - the runner's data words below 64;
    /// - the Sim's person words below 80 (older saves keep 80) and motives, only in a Sim tree,
    ///   whose runner is a Sim.
    pub(super) fn safe_cell_air(&self, air: &str) -> bool {
        let air = canonical_air_cell(air);
        let Some((head, rest)) = air.split_once('[') else {
            return false;
        };
        let Some(i) = rest.strip_suffix(']').and_then(|n| n.parse::<usize>().ok()) else {
            return false;
        };
        // An inherit tree's or a functional's runner may be an object.
        let sim_runner = matches!(self.tree_ctx, TreeContext::SimOnObject { .. })
            && !self.inherit_tree
            && !self.object_reachable;
        let cursor_is_self = sim_runner && !(self.explicit_stack_obj || self.cursor_may_be_moved());
        let own = |prefix: &str| prefix == self.self_prefix() && (prefix == "my" || cursor_is_self);
        let declared_attr = self.env.states.values().any(|s| s.attr_index == i);
        match head {
            "temp" => i < 8,
            "param" => i < self.frame_args,
            "global" => i < 32,
            "my.attr" => own("my") && declared_attr,
            "stack.attr" => own("stack") && declared_attr,
            "my.data" => i < 64,
            "stack.data" => own("stack") && i < 64,
            "my.person" => sim_runner && i < 80,
            "my.motive" => sim_runner && i < 16,
            _ => false,
        }
    }

    /// Returns `true` iff `expr` can be lowered directly in-place into `dst_air` without aliasing,
    /// partial writes on trap, observable VM write side effects, or premature motive/skill clamping!
    pub(super) fn can_lower_arith_in_place(
        &self,
        dst_air: &str,
        expr: &V2Expr,
        is_fresh_local: bool,
    ) -> bool {
        let canon_dst = canonical_air_cell(dst_air);
        if canon_dst.starts_with("my.motive")
            || canon_dst.starts_with("stack.motive")
            || canon_dst.starts_with("my.person")
            || canon_dst.starts_with("stack.person")
            || canon_dst.starts_with("my.data[")
            || canon_dst.starts_with("stack.data[")
            || canon_dst.starts_with("global[")
            // A temp-indexed or other scope cell: its word is not known here, so it may alias
            // an operand or be a word with write side effects.
            || canon_dst.starts_with("scope(")
        {
            return false;
        }
        if !is_fresh_local && self.expr_may_trap_arith(expr) {
            return false;
        }
        let (base, ops) = flatten_arith_chain(expr);
        // In place, `dst := base; dst op= rhs; ...` has already written `dst` when a later operand
        // read faults (an invalid stack object, say), leaving the observable cell half-updated.
        if !is_fresh_local {
            let neg_inner = match base {
                V2Expr::Unary {
                    op: V2UnaryOp::Neg,
                    inner,
                    ..
                } => Some(inner.as_ref()),
                _ => None,
            };
            if neg_inner.is_some_and(|e| self.expr_may_fault_read(e))
                || ops.iter().any(|(_, rhs)| self.expr_may_fault_read(rhs))
            {
                return false;
            }
        }
        if ops.is_empty() {
            if let V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } = base
            {
                return !self.expr_may_read_or_clobber_air(inner, &canon_dst);
            }
            return true;
        }
        if ops
            .iter()
            .any(|(_, rhs)| self.expr_may_read_or_clobber_air(rhs, &canon_dst))
        {
            return false;
        }
        // If `base` itself is unary `-inner`, emitting `dst := 0; dst -= inner;` would overwrite
        // `dst` before reading `inner` if `inner` reads `dst`!
        if let V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } = base
        {
            return !self.expr_may_read_or_clobber_air(inner, &canon_dst);
        }
        true
    }

    /// Conservatively checks whether evaluating `expr` could read or mutate `canon_target`
    /// (already canonicalized via [`canonical_air_cell`]).
    pub(super) fn expr_may_read_or_clobber_air(&self, expr: &V2Expr, canon_target: &str) -> bool {
        match expr {
            V2Expr::Int(_, _) | V2Expr::Bool(_, _) | V2Expr::Str(_, _) | V2Expr::Path(_, _) => {
                false
            }
            V2Expr::Ident(_, name) => match self.lookup_var(name) {
                Some(Binding::Local { air_name, .. }) => {
                    canonical_air_cell(air_name) == canon_target
                }
                Some(Binding::BhavParam { index, .. }) => format!("param[{index}]") == canon_target,
                Some(Binding::MutRef {
                    target: LValue::Direct { air, .. },
                }) => canonical_air_cell(air) == canon_target,
                Some(Binding::MutRef { .. }) => true,
                Some(Binding::ConstI16 { air, .. } | Binding::Operand { air, .. }) => {
                    canonical_air_cell(air) == canon_target
                }
                _ => false,
            },
            V2Expr::Deref { inner, .. } => {
                if let V2Expr::Ident(_, pname) = inner.as_ref() {
                    match self.lookup_var(pname) {
                        Some(Binding::MutRef {
                            target: LValue::Direct { air, .. },
                        }) => canonical_air_cell(air) == canon_target,
                        _ => true,
                    }
                } else {
                    true
                }
            }
            V2Expr::Field { base, field, .. } => {
                if let V2Expr::Ident(_, bname) = base.as_ref() {
                    if self.is_bcon_table_ref(bname) {
                        // Read-only BCON constant: never aliases a writable cell.
                        return false;
                    }
                    if self.is_self_ident(bname) {
                        if let Some(st) = self.env.states.get(field) {
                            return format!("{}.attr[{}]", self.self_prefix(), st.attr_index)
                                == canon_target;
                        }
                        let prop_air = match field.as_str() {
                            "graphic" => format!("{}.data[0]", self.self_prefix()),
                            "prep_score" => format!("{}.data[31]", self.self_prefix()),
                            "cook_score" => format!("{}.data[32]", self.self_prefix()),
                            "in_use" => format!("{}.data[25]", self.self_prefix()),
                            "id" => format!("{}.data[11]", self.self_prefix()),
                            "room" => format!("{}.data[29]", self.self_prefix()),
                            other => match object_data_word(other) {
                                Some(w) => format!("{}.data[{}]", self.self_prefix(), w.index),
                                None => return true,
                            },
                        };
                        return prop_air == canon_target;
                    }
                    if self.is_my_ident(bname) {
                        let sim_air = match field.as_str() {
                            "id" => "my.data[11]".to_owned(),
                            "priority" => "my.person[33]".to_owned(),
                            "room" => "my.data[29]".to_owned(),
                            "hand" => "my.slot[0]".to_owned(),
                            "age" => "my.person[58]".to_owned(),
                            "visitor_kind" => "my.person[32]".to_owned(),
                            other => match (sim_person_word(other), object_data_word(other)) {
                                (Some(w), _) => format!("my.person[{}]", w.index),
                                (None, Some(w)) => format!("my.data[{}]", w.index),
                                (None, None) => return true,
                            },
                        };
                        return sim_air == canon_target;
                    }
                    // Foreign object field access swaps `stack_obj` AND the foreign handle may
                    // alias the current object (`stack.*` in interactions OR `my.attr`/`my.data`
                    // in `ObjectSelf` lifecycle hooks such as `for p in objects_of::<Self>()`)!
                    return canon_target.starts_with("stack.")
                        || canon_target == "stack_obj"
                        || canon_target.starts_with("my.attr[")
                        || canon_target.starts_with("my.data[");
                }
                if let V2Expr::Field {
                    base: root,
                    field: group,
                    ..
                } = base.as_ref()
                    && let V2Expr::Ident(_, rname) = root.as_ref()
                    && self.is_my_ident(rname)
                {
                    let sim_air = match group.as_str() {
                        "motive" => canonical_air_cell(&format!("my.motive.{field}")),
                        "skill" => canonical_air_cell(&format!("my.skill.{field}")),
                        _ => return true,
                    };
                    return sim_air == canon_target;
                }
                true
            }
            V2Expr::Index { base, index, .. } => {
                if self.expr_may_read_or_clobber_air(index, canon_target) {
                    return true;
                }
                if let V2Expr::Ident(_, bname) = base.as_ref()
                    && matches!(bname.as_str(), "temp" | "global")
                {
                    return if let Ok(idx) = self.eval_const_i16(index) {
                        format!("{bname}[{idx}]") == canon_target
                    } else {
                        true
                    };
                }
                if let V2Expr::Field {
                    base: root, field, ..
                } = base.as_ref()
                    && let V2Expr::Ident(_, rname) = root.as_ref()
                    && self.is_self_ident(rname)
                    && matches!(field.as_str(), "attr" | "data")
                {
                    return if let Ok(idx) = self.eval_const_i16(index) {
                        format!("{}.{field}[{idx}]", self.self_prefix()) == canon_target
                    } else {
                        true
                    };
                }
                true
            }
            V2Expr::Unary { inner, .. }
            | V2Expr::Unsafe { inner, .. }
            | V2Expr::MutRef { inner, .. } => {
                self.expr_may_read_or_clobber_air(inner, canon_target)
            }
            V2Expr::Binary { lhs, rhs, .. } => {
                self.expr_may_read_or_clobber_air(lhs, canon_target)
                    || self.expr_may_read_or_clobber_air(rhs, canon_target)
            }
            V2Expr::Tuple(_, elems) | V2Expr::Array(_, elems) => elems
                .iter()
                .any(|e| self.expr_may_read_or_clobber_air(e, canon_target)),
            // Calls/method calls (and `?`-propagated calls) may have arbitrary side effects.
            V2Expr::Call { .. }
            | V2Expr::MethodCall { .. }
            | V2Expr::Try { .. }
            | V2Expr::Match { .. }
            | V2Expr::If { .. }
            | V2Expr::Block { .. }
            | V2Expr::Closure { .. } => true,
        }
    }

    /// Lowers a compound arithmetic/bitwise/unary-negation expression directly into `dst_air`,
    /// collapsing left-associative chains `(a * 24) / 5 + 1` into zero extra scratch locals!
    pub(super) fn lower_arith_into_dest(
        &mut self,
        expr: &V2Expr,
        dst_air: &str,
        declare_let: bool,
    ) -> Result<ValueType> {
        // Constant-fold compile-time `Bitflags` expressions (e.g. `Placement::Floor | Placement::Terrain` -> `3`).
        if let Some((key, mask, _)) = self.try_eval_any_const_bitflag(expr)? {
            if declare_let {
                self.emit_let(dst_air, mask);
            } else {
                self.emit_store(dst_air, ":=", mask.to_string());
            }
            return Ok(ValueType::Bitflags(key));
        }

        let (base, ops) = flatten_arith_chain(expr);

        // Emit base into `dst_air`.
        let base_ty = match base {
            V2Expr::Unary {
                span,
                op: V2UnaryOp::Neg,
                inner,
            } => {
                if let V2Expr::Int(_, v) = inner.as_ref() {
                    let n = v
                        .checked_neg()
                        .and_then(|x| i16::try_from(x).ok())
                        .ok_or_else(|| {
                            Error::at(*span, format!("negated integer -{v} out of i16 range"))
                        })?;
                    if declare_let {
                        self.emit_let(dst_air, n);
                    } else {
                        self.emit_store(dst_air, ":=", n.to_string());
                    }
                    ValueType::I16
                } else {
                    let (v_air, v_ty) = self.lower_value_expr(inner)?;
                    if v_ty != ValueType::I16 && !is_engine_word(&v_ty) {
                        return Err(Error::at(
                            *span,
                            format!(
                                "cannot apply unary '-' to '{}' expression",
                                self.env.display_value_type(&v_ty)
                            ),
                        ));
                    }
                    if declare_let {
                        self.emit_let(dst_air, mir::Opnd::Int(0));
                    } else {
                        self.emit_store(dst_air, ":=", "0");
                    }
                    self.emit_store(dst_air, "-=", &v_air);
                    ValueType::I16
                }
            }
            other => {
                let (b_air, b_ty) = self.lower_value_expr(other)?;
                // A `keeps_i16_ops` word (`self.pace`, `world.interface_mode`) is its `i16` here.
                if !ops.is_empty()
                    && !matches!(b_ty, ValueType::I16 | ValueType::Bitflags(_))
                    && !keeps_i16_ops(&b_ty)
                {
                    return Err(Error::at(
                        other.span(),
                        format!(
                            "arithmetic/bitwise operator cannot be applied to '{}' operand",
                            self.env.display_value_type(&b_ty)
                        ),
                    ));
                }
                if declare_let {
                    self.emit_let(dst_air, &b_air);
                } else if b_air != dst_air {
                    self.emit_store(dst_air, ":=", &b_air);
                }
                b_ty
            }
        };

        let mut base_ty = base_ty;
        for (op, rhs) in ops {
            let is_bit_op = matches!(op, V2BinOp::BitAnd | V2BinOp::BitOr | V2BinOp::BitXor);
            if matches!(base_ty, ValueType::Bitflags(_)) && !is_bit_op && !is_engine_word(&base_ty)
            {
                return Err(Error::at(
                    rhs.span(),
                    format!(
                        "arithmetic operator cannot be applied to bitflags '{}' (only |, &, ^ are allowed)",
                        self.env.display_value_type(&base_ty)
                    ),
                ));
            }
            let (r_air, r_ty) = self.lower_value_expr(rhs)?;
            // An engine word in arithmetic, or mixed with a raw word, is a plain `i16`.
            if (is_engine_word(&base_ty) && (r_ty == ValueType::I16 || !is_bit_op))
                || (base_ty == ValueType::I16 && is_engine_word(&r_ty))
            {
                base_ty = ValueType::I16;
            }
            let r_ty = if base_ty == ValueType::I16 && is_engine_word(&r_ty) {
                ValueType::I16
            } else {
                r_ty
            };
            if r_ty != base_ty {
                return Err(Error::at(
                    rhs.span(),
                    format!(
                        "mismatched operand types in arithmetic/bitwise expression: '{}' vs '{}'",
                        self.env.display_value_type(&base_ty),
                        self.env.display_value_type(&r_ty)
                    ),
                ));
            }
            let aop = match op {
                V2BinOp::Add => "+=",
                V2BinOp::Sub => "-=",
                V2BinOp::Mul => "*=",
                V2BinOp::Div => "/=",
                V2BinOp::Mod => "%=",
                V2BinOp::BitAnd => "&=",
                V2BinOp::BitOr => "|=",
                V2BinOp::BitXor => "^=",
                _ => unreachable!(),
            };
            self.emit_store(dst_air, aop, &r_air);
        }

        Ok(base_ty)
    }
}
