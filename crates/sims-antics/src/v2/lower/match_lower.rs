//! `match` lowering: statement/value/expression matches, arm lowering, range alternatives and the
//! comparison chain.

use super::*;

/// The range of an extern BCON entry's `match` arm: empty (`1..=0`), as the entry's value is
/// not known here, so it covers and overlaps no value.
const EXTERN_ENTRY: (i16, i16) = (1, 0);

impl<'a> TreeLowerer<'a> {
    pub(super) fn lower_match(
        &mut self,
        span: Span,
        scrutinee: &V2Expr,
        arms: &[MatchArm],
    ) -> Result<()> {
        if let Some(chain) = self.extract_unshadowed_builder(scrutinee)
            && chain.noun == "Dialog"
        {
            if chain.terminal != "show" {
                return Err(Error::at(
                    chain.terminal_span,
                    format!(
                        "'match Dialog::...' expects '.show()', found '.{}()'",
                        chain.terminal
                    ),
                ));
            }
            if !chain.terminal_type_args.is_empty() || !chain.terminal_args.is_empty() {
                return Err(Error::at(
                    chain.terminal_span,
                    "Dialog::show() takes no arguments",
                ));
            }
            return self.lower_match_dialog(span, &chain, arms);
        }
        self.lower_match_value(span, scrutinee, arms)
    }

    pub(super) fn lower_match_value(
        &mut self,
        span: Span,
        scrutinee: &V2Expr,
        arms: &[MatchArm],
    ) -> Result<()> {
        let arms: Vec<(Span, &MatchPattern, ArmBody<'_>)> = arms
            .iter()
            .map(|a| (a.span, &a.pattern, ArmBody::Stmts(a.body.as_slice())))
            .collect();
        self.lower_match_core(span, scrutinee, &arms, None)
    }

    /// Expression `match` into `dest` (a declared local), or into a fresh local that is returned.
    pub(super) fn lower_match_expr(
        &mut self,
        span: Span,
        scrutinee: &V2Expr,
        arms: &[MatchExprArm],
        dest: Option<&str>,
        may_diverge: bool,
    ) -> Result<(String, ValueType)> {
        let (dest, ty) = self.lower_match_expr_opt(span, scrutinee, arms, dest, may_diverge)?;
        let ty = ty
            .ok_or_else(|| Error::at(span, "'match' expression has no value (every arm leaves)"))?;
        Ok((dest, ty))
    }

    /// [`Self::lower_match_expr`], with no type when every arm leaves (see
    /// [`Self::lower_if_expr_opt`]).
    pub(super) fn lower_match_expr_opt(
        &mut self,
        span: Span,
        scrutinee: &V2Expr,
        arms: &[MatchExprArm],
        dest: Option<&str>,
        may_diverge: bool,
    ) -> Result<(String, Option<ValueType>)> {
        let arms = arms
            .iter()
            .map(|a| Ok((a.span, &a.pattern, self.value_arm(&a.value, may_diverge)?)))
            .collect::<Result<Vec<(Span, &MatchPattern, ArmBody<'_>)>>>()?;
        let dest = match dest {
            Some(d) => d.to_owned(),
            None => {
                let d = self.fresh("mval");
                self.emit_decl(&d);
                d
            }
        };
        let mut result = MatchResult {
            dest: dest.clone(),
            ty: None,
            if_expr: false,
            may_diverge,
        };
        self.lower_match_core(span, scrutinee, &arms, Some(&mut result))?;
        Ok((dest, result.ty))
    }

    /// A compile-time scrutinee (literal, `const`, constant parameter, enum variant), if any.
    pub(super) fn const_match_scrutinee(&self, scrutinee: &V2Expr) -> Option<(i16, ValueType)> {
        match scrutinee {
            V2Expr::Path(_, segs) if segs.len() == 2 => {
                let e = self
                    .env
                    .lookup_enum(&self.owner_module, &segs[0], self.in_object_scope)?;
                let v = *e.variants.get(&segs[1])?;
                Some((v, ValueType::Enum(e.canonical_key.clone())))
            }
            V2Expr::Ident(_, name) => match self.lookup_var(name) {
                Some(Binding::ConstEnum { key, value }) => {
                    Some((*value, ValueType::Enum(key.clone())))
                }
                // A helper argument folds only when it lowered to a literal: one bound to a
                // tunable `param` (a BCON read) stays a run-time test.
                Some(Binding::ConstI16 { air, value }) if air.parse::<i16>().is_ok() => {
                    Some((*value, ValueType::I16))
                }
                Some(_) => None,
                // `const` items fold; a tunable `param` does not.
                None => self
                    .const_item(name)
                    .and_then(|v| i16::try_from(v).ok())
                    .map(|v| (v, ValueType::I16)),
            },
            V2Expr::Int(..) | V2Expr::Unary { .. } if is_int_literal_expr(scrutinee) => self
                .eval_const_i16(scrutinee)
                .ok()
                .map(|v| (v, ValueType::I16)),
            _ => None,
        }
    }

    /// Lowers one arm body in its own block scope.
    pub(super) fn lower_match_arm(
        &mut self,
        body: ArmBody<'_>,
        result: Option<&mut MatchResult>,
    ) -> Result<()> {
        match body {
            ArmBody::Stmts(stmts) => {
                let prev_next = self.next_ignores_last_result;
                if result.is_some() {
                    self.next_ignores_last_result = false;
                }
                self.push_scope(ScopeFrame::block());
                let r = self.lower_stmts(stmts);
                let p = if stmts_always_return(
                    stmts,
                    self.env,
                    &self.owner_module,
                    self.in_object_scope,
                ) {
                    self.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    self.pop_scope_and_run_cleanups()
                };
                self.next_ignores_last_result = prev_next;
                r.and(p)
            }
            ArmBody::Value(expr) => {
                let result = result.expect("value arms always have a result");
                let dest = result.dest.clone();
                let is_bool_shape = matches!(
                    expr,
                    V2Expr::Binary {
                        op: V2BinOp::And
                            | V2BinOp::Or
                            | V2BinOp::Eq
                            | V2BinOp::Ne
                            | V2BinOp::Lt
                            | V2BinOp::Le
                            | V2BinOp::Gt
                            | V2BinOp::Ge
                            | V2BinOp::FlagTest,
                        ..
                    } | V2Expr::Unary {
                        op: V2UnaryOp::Not,
                        ..
                    }
                );
                // A nested chain whose every branch leaves (only in a `let` initializer, where
                // branches may diverge) gives no value: the enclosing chain's other arms do.
                // The destination may be a `#[slot(N)]` binding the arm reads as `local[N]` or a
                // `temp[k]` cell the arm reads or traps against: a short-circuit chain or an
                // arithmetic chain built in place would overwrite it before that read or leave a
                // partial write on trap.
                // (Any other destination is a fresh local nothing else names.)
                let is_temp_dest = dest.starts_with("temp[");
                let reads_dest = (slot_word(&dest).is_some() || is_temp_dest)
                    && self.expr_may_read_or_clobber_air(expr, &canonical_air_cell(&dest));
                let ty = if is_bool_shape
                    && !reads_dest
                    && (!is_temp_dest
                        || (!self.expr_may_fault_read(expr) && !self.expr_may_trap_arith(expr)))
                {
                    self.emit_bool_into_local(expr, &dest)?;
                    ValueType::Bool
                } else if is_compound_arith_or_neg(expr)
                    && if is_temp_dest {
                        self.can_lower_arith_in_place(&dest, expr, false)
                    } else {
                        !reads_dest
                    }
                {
                    self.lower_arith_into_dest(expr, &dest, false)?
                } else if let V2Expr::Match {
                    span,
                    scrutinee,
                    arms,
                } = expr
                {
                    match self
                        .lower_match_expr_opt(
                            *span,
                            scrutinee,
                            arms,
                            Some(&dest),
                            result.may_diverge,
                        )?
                        .1
                    {
                        Some(ty) => ty,
                        None => return Ok(()),
                    }
                } else if let V2Expr::If {
                    cond,
                    then_value,
                    else_value,
                    ..
                } = expr
                {
                    match self
                        .lower_if_expr_opt(
                            cond,
                            then_value,
                            else_value,
                            Some(&dest),
                            result.may_diverge,
                        )?
                        .1
                    {
                        Some(ty) => ty,
                        None => return Ok(()),
                    }
                } else {
                    let (air, ty) = self.lower_value_expr(expr)?;
                    self.emit_store(&dest, ":=", &air);
                    ty
                };
                match &result.ty {
                    None => result.ty = Some(ty),
                    Some(first) => {
                        // The first arm's type is the match's type, so the others must equal it
                        // (assignment-compatible is not enough: a generic handle is not a typed
                        // one).
                        if *first != ty {
                            return Err(Error::at(
                                expr.span(),
                                format!(
                                    "{} have different types: '{}' and '{}'",
                                    if result.if_expr {
                                        "'if' expression branches"
                                    } else {
                                        "'match' arms"
                                    },
                                    self.env.display_value_type(first),
                                    self.env.display_value_type(&ty)
                                ),
                            ));
                        }
                    }
                }
                Ok(())
            }
        }
    }

    pub(super) fn lower_match_core(
        &mut self,
        span: Span,
        scrutinee: &V2Expr,
        arms: &[(Span, &MatchPattern, ArmBody<'_>)],
        mut result: Option<&mut MatchResult>,
    ) -> Result<()> {
        let is_expr = result.is_some();
        let folded = self.const_match_scrutinee(scrutinee);
        let (val_air, val_ty) = match &folded {
            Some((v, ty)) => (v.to_string(), ty.clone()),
            None => self.lower_value_expr(scrutinee)?,
        };
        // A lenient engine `bitflags` word (`world.expansions`, `sim.route_side`) matches as
        // the `i16` it was before it was typed: its arms are integers, or its type's flags
        // (`RouteSide::Back`), each the one-bit mask it names, as `==` compares it.
        let (val_ty, flags_key) = match val_ty {
            ValueType::Bitflags(k) if is_engine_flags_key(&k) => (ValueType::I16, Some(k)),
            ty => (ty, None),
        };
        if !matches!(val_ty, ValueType::I16 | ValueType::Enum(_)) {
            return Err(Error::at(
                span,
                format!(
                    "'match' scrutinee must be 'Dialog::...show()', an enum, or 'i16', found '{}'",
                    self.env.display_value_type(&val_ty)
                ),
            ));
        }

        // Each arm's alternatives as inclusive ranges (`lo == hi` for a single value).
        let mut cases: Vec<MatchCase<'_>> = Vec::new();
        let mut wildcard: Option<ArmBody<'_>> = None;
        let mut seen_vals = BTreeSet::new();
        let mut alts_scratch: Vec<(i16, i16)> = Vec::new();
        let mut operands_scratch: Vec<Option<String>> = Vec::new();
        let mut ends_scratch: Vec<Option<RangeEnd>> = Vec::new();
        // Only a v3 `match` (one with an open-start range arm) tests a range by its end alone.
        let ladder = arms.iter().any(|&(_, p, _)| {
            pattern_alternatives(p)
                .iter()
                .any(|a| matches!(a, MatchPattern::Range(.., true)))
        });

        for &(arm_span, pattern, body) in arms {
            if wildcard.is_some() {
                return Err(Error::at(
                    arm_span,
                    "unreachable match arm after '_' wildcard",
                ));
            }
            if let MatchPattern::Wildcard(_) = pattern {
                wildcard = Some(body);
                continue;
            }
            alts_scratch.clear();
            operands_scratch.clear();
            ends_scratch.clear();
            let alternatives = pattern_alternatives(pattern);
            for alt in alternatives {
                let (range, operand) = self.match_alt_range(
                    alt,
                    &val_ty,
                    flags_key.as_deref(),
                    &mut seen_vals,
                    &cases,
                    &alts_scratch,
                )?;
                // An extern BCON entry ([`Self::match_alt_range`]) covers no value, so only the
                // same entry named again is its duplicate. It is an arm's only pattern: the
                // lowerings of an `|` pattern fold its alternatives by the values they cover.
                if range == EXTERN_ENTRY
                    && alternatives.len() > 1
                    && let MatchPattern::Path(pspan, segs) = alt
                {
                    return Err(Error::at(
                        *pspan,
                        format!(
                            "the extern BCON entry '{}' must be its arm's only pattern: write the other alternatives as their own arms",
                            segs.join("::")
                        ),
                    ));
                }
                if range == EXTERN_ENTRY
                    && let (Some(air), MatchPattern::Path(pspan, segs)) = (&operand, alt)
                    && cases
                        .iter()
                        .flat_map(|c| c.operands.iter())
                        .chain(&operands_scratch)
                        .any(|o| o.as_ref() == Some(air))
                {
                    return Err(Error::at(
                        *pspan,
                        format!("duplicate match arm for '{}'", segs.join("::")),
                    ));
                }
                alts_scratch.push(range);
                operands_scratch.push(operand);
                ends_scratch.push(match alt {
                    MatchPattern::Range(.., end, _) if ladder => Some(*end),
                    _ => None,
                });
            }
            cases.push(MatchCase {
                alts: alts_scratch.clone(),
                operands: operands_scratch.clone(),
                ends: ends_scratch.clone(),
                body,
            });
        }

        // The first `i16` the arms' own values leave uncovered (past `i16::MAX` when they
        // cover every one). A BCON entry's arm tests the word it reads at run time, so it
        // covers nothing here.
        let uncovered = || {
            let mut ranges: Vec<(i32, i32)> = cases
                .iter()
                .flat_map(|c| c.alts.iter().zip(&c.operands))
                .filter(|(_, operand)| operand.is_none())
                .map(|(&(lo, hi), _)| (i32::from(lo), i32::from(hi)))
                .collect();
            ranges.sort_unstable();
            let mut next = i32::from(i16::MIN);
            for (lo, hi) in ranges {
                if lo > next {
                    break;
                }
                next = next.max(hi + 1);
            }
            next
        };
        // A BCON entry's arm on an enum covers no variant: the word it reads is not one.
        if let ValueType::Enum(ref key) = val_ty
            && wildcard.is_none()
            && cases.iter().any(|c| c.operands.iter().any(Option::is_some))
        {
            let name = self
                .env
                .all_enums
                .get(key)
                .map_or_else(|| key.clone(), |e| e.display_name.clone());
            return Err(Error::at(
                span,
                format!(
                    "a match on '{name}' with a BCON entry pattern needs a '_' arm (an entry covers no variant)"
                ),
            ));
        }
        // Enforce exhaustiveness for enum matches when no `_` fallback is provided.
        let mut exhaustive_without_wildcard = false;
        if let ValueType::Enum(ref key) = val_ty
            && wildcard.is_none()
            && let Some(e) = self.env.all_enums.get(key)
        {
            // A `keeps_i16_ops` word's number patterns that cover every `i16` need no `_`,
            // as on the `i16` it was. Otherwise an engine word may hold a value no variant
            // names.
            let covered = keeps_i16_ops(&val_ty) && uncovered() > i32::from(i16::MAX);
            if !covered && is_engine_enum_key(key) {
                return Err(Error::at(
                    span,
                    format!(
                        "a match on engine enum '{}' needs a '_' arm (the engine word may hold a value with no variant)",
                        e.display_name
                    ),
                ));
            }
            for (vname, &vval) in e.variants.iter().filter(|_| !covered) {
                if !seen_vals.contains(&vval) {
                    return Err(Error::at(
                        span,
                        format!(
                            "non-exhaustive match on enum '{}': missing variant '{}' (add the missing arm or a '_' fallback)",
                            e.display_name, vname
                        ),
                    ));
                }
            }
            exhaustive_without_wildcard = true;
        }
        if val_ty == ValueType::I16 && wildcard.is_none() {
            let next = uncovered();
            if next > i32::from(i16::MAX) {
                exhaustive_without_wildcard = true;
            } else if is_expr {
                return Err(Error::at(
                    span,
                    format!(
                        "non-exhaustive 'match' expression on 'i16': {next} is not covered (add a '_' arm)"
                    ),
                ));
            }
        }

        // A constant scrutinee selects one arm; the others are only checked. A BCON entry's
        // pattern reads its word at run time, as `0 == Table::entry` does, so its tests stay.
        let reads_bcon = cases.iter().any(|c| c.operands.iter().any(Option::is_some));
        if let Some((v, _)) = folded.filter(|_| !reads_bcon) {
            let selected = cases.iter().position(|c| c.contains(v));
            for (idx, case) in cases.iter().enumerate() {
                if Some(idx) == selected {
                    self.lower_match_arm(case.body, result.as_deref_mut())?;
                } else {
                    self.check_match_arm(case.body, result.as_deref_mut())?;
                }
            }
            if let Some(wc) = wildcard {
                if selected.is_none() {
                    self.lower_match_arm(wc, result.as_deref_mut())?;
                } else {
                    self.check_match_arm(wc, result.as_deref_mut())?;
                }
            }
            return Ok(());
        }

        // One arm and no test: the scrutinee is still read once (a read can fault), unless it
        // is a local or a literal.
        let single_arm = match wildcard {
            Some(wc) if cases.is_empty() => Some(wc),
            None if exhaustive_without_wildcard && cases.len() == 1 => Some(cases[0].body),
            _ => None,
        };
        if let Some(arm) = single_arm {
            let plain = val_air.parse::<i16>().is_ok()
                || (val_air.starts_with("__")
                    && val_air
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_'));
            if !plain {
                let l = self.fresh("match");
                self.emit_let(&l, &val_air);
            }
            return self.lower_match_arm(arm, result);
        }

        // Every test runs before any arm body, and an operand read has no side effects, so a
        // plain operand scrutinee is tested in place instead of copied.
        let scrut_local = if self.is_pure_single_operand(scrutinee) {
            val_air
        } else {
            let l = self.fresh("match");
            self.emit_let(&l, &val_air);
            l
        };
        self.emit_match_chain(
            &scrut_local,
            &cases,
            wildcard,
            exhaustive_without_wildcard,
            result,
        )
    }

    /// One non-`_` match alternative as an inclusive range, after its type, duplicate and
    /// overlap checks against every earlier alternative (`prior` arms and this arm's `current`),
    /// with the operand its test reads where that is not the value (a BCON entry's word).
    pub(super) fn match_alt_range(
        &self,
        pattern: &MatchPattern,
        val_ty: &ValueType,
        flags_key: Option<&str>,
        seen_vals: &mut BTreeSet<i16>,
        prior: &[MatchCase<'_>],
        current: &[(i16, i16)],
    ) -> Result<((i16, i16), Option<String>)> {
        // A BCON table's entry (`Table::entry`) on a scrutinee `x == Table::entry` compares
        // (an `i16`, or an engine word's enum such as `self.facing`), a `const` of the file as
        // Rust's const patterns are: its test reads the entry's word, as `x == Table::entry`
        // does (resolved as that operand is: an enum or bitflags type of the same name wins),
        // and its value (the table's) is what the checks see.
        if let MatchPattern::Path(pspan, segs) = pattern
            && (*val_ty == ValueType::I16
                || matches!(val_ty, ValueType::Enum(k) if is_engine_word_enum_key(k)))
            && let [table, entry] = segs.as_slice()
            && let Some(found) = self.bcon_field_ref(&V2Expr::Path(*pspan, segs.clone()))
        {
            let (air, value) = found?;
            // v3.3 Wave 9C-1: an extern table's entry (`library_consts::G260_2`), whose value
            // this file does not know, is tested in arm order like any other, so the first arm
            // whose test holds runs, as in the `else if` chain it stands for. It covers no
            // value and overlaps none ([`EXTERN_ENTRY`]), so no later arm is dropped or folded
            // for it; the caller refuses the same entry named twice.
            let Some(v) = value else {
                return Ok((EXTERN_ENTRY, Some(air)));
            };
            let overlaps = prior
                .iter()
                .flat_map(|c| c.alts.iter())
                .chain(current)
                .any(|&(a, b)| a <= v && v <= b);
            if !seen_vals.insert(v) || overlaps {
                return Err(Error::at(
                    *pspan,
                    format!("duplicate match arm for value {v} ('{table}::{entry}')"),
                ));
            }
            return Ok(((v, v), Some(air)));
        }
        self.match_value_range(pattern, val_ty, flags_key, seen_vals, prior, current)
            .map(|r| (r, None))
    }

    /// [`Self::match_alt_range`] for an alternative whose test compares against its value.
    /// `flags_key` is the type of a lenient engine `bitflags` scrutinee (matched as `i16`),
    /// whose flags are patterns too.
    fn match_value_range(
        &self,
        pattern: &MatchPattern,
        val_ty: &ValueType,
        flags_key: Option<&str>,
        seen_vals: &mut BTreeSet<i16>,
        prior: &[MatchCase<'_>],
        current: &[(i16, i16)],
    ) -> Result<(i16, i16)> {
        let overlaps = |lo: i16, hi: i16| {
            prior
                .iter()
                .flat_map(|c| c.alts.iter())
                .chain(current)
                // An extern entry's empty range ([`EXTERN_ENTRY`]) overlaps nothing.
                .any(|&(a, b)| a <= b && a <= hi && lo <= b)
        };
        match pattern {
            // A `keeps_i16_ops` engine word (`match world.interface_mode { 0 => .. }`) keeps the
            // number patterns its `i16` cell takes.
            MatchPattern::Int(pspan, v) => {
                if *val_ty != ValueType::I16 && !keeps_i16_ops(val_ty) {
                    return Err(Error::at(
                        *pspan,
                        format!(
                            "integer pattern {v} cannot match '{}'",
                            self.env.display_value_type(val_ty)
                        ),
                    ));
                }
                if !seen_vals.insert(*v) || overlaps(*v, *v) {
                    return Err(Error::at(
                        *pspan,
                        format!("duplicate match arm for value {v}"),
                    ));
                }
                Ok((*v, *v))
            }
            MatchPattern::Range(pspan, lo, hi, ..) => {
                if *val_ty != ValueType::I16 && !keeps_i16_ops(val_ty) {
                    return Err(Error::at(
                        *pspan,
                        format!(
                            "range pattern {lo}..={hi} cannot match '{}'",
                            self.env.display_value_type(val_ty)
                        ),
                    ));
                }
                if overlaps(*lo, *hi) {
                    return Err(Error::at(
                        *pspan,
                        format!("range pattern {lo}..={hi} overlaps an earlier match arm"),
                    ));
                }
                Ok((*lo, *hi))
            }
            // A flag of the engine `bitflags` word's own type (`RouteSide::Back` on
            // `sim.route_side`) matches its one-bit mask (`1 << (bit - 1)`, `16` for bit 5),
            // the value `sim.route_side == RouteSide::Back` compares with.
            MatchPattern::Path(pspan, segs)
                if let Some(key) = flags_key
                    && let [ty, flag] = segs.as_slice()
                    && let Some(b) =
                        self.env
                            .lookup_bitflags(&self.owner_module, ty, self.in_object_scope)
                    && (b.canonical_key == key || key == ANY_BITFLAGS) =>
            {
                let Some(&bit) = b.flags.get(flag) else {
                    return Err(Error::at(
                        *pspan,
                        format!("bitflags '{}' has no flag '{flag}'", b.display_name),
                    ));
                };
                let v = (1u16 << (bit - 1)).cast_signed();
                if !seen_vals.insert(v) || overlaps(v, v) {
                    return Err(Error::at(
                        *pspan,
                        format!("duplicate match arm for value {v} ('{ty}::{flag}')"),
                    ));
                }
                Ok((v, v))
            }
            MatchPattern::Path(pspan, segs) => {
                let ValueType::Enum(expected_key) = val_ty else {
                    return Err(Error::at(
                        *pspan,
                        format!(
                            "enum pattern '{}' cannot match '{}'",
                            segs.join("::"),
                            self.env.display_value_type(val_ty)
                        ),
                    ));
                };
                if segs.len() != 2 {
                    return Err(Error::at(
                        *pspan,
                        format!(
                            "expected 'Enum::Variant' pattern, found '{}'",
                            segs.join("::")
                        ),
                    ));
                }
                let e = self
                    .env
                    .lookup_enum(&self.owner_module, &segs[0], self.in_object_scope)
                    .ok_or_else(|| Error::at(*pspan, format!("unknown enum '{}'", segs[0])))?;
                if &e.canonical_key != expected_key {
                    return Err(Error::at(
                        *pspan,
                        format!(
                            "mismatched enum pattern '{}': expected '{}'",
                            e.display_name,
                            self.env.display_value_type(val_ty)
                        ),
                    ));
                }
                let Some(&v) = e.variants.get(&segs[1]) else {
                    return Err(Error::at(
                        *pspan,
                        format!("enum '{}' has no variant '{}'", e.display_name, segs[1]),
                    ));
                };
                if !seen_vals.insert(v) {
                    return Err(Error::at(
                        *pspan,
                        format!("duplicate match arm for '{}::{}'", e.display_name, segs[1]),
                    ));
                }
                Ok((v, v))
            }
            // A `const` item matches its value.
            MatchPattern::Ident(pspan, name) => {
                let Some(raw) = self.const_item(name) else {
                    return Err(Error::at(
                        *pspan,
                        format!(
                            "unexpected identifier pattern '{name}' in match (use 'Enum::Variant', an integer literal or const, or '_')"
                        ),
                    ));
                };
                let v = i16::try_from(raw).map_err(|_| {
                    Error::at(
                        *pspan,
                        format!("const pattern '{name}' = {raw} is outside the i16 range"),
                    )
                })?;
                if *val_ty != ValueType::I16 {
                    return Err(Error::at(
                        *pspan,
                        format!(
                            "const pattern '{name}' cannot match '{}'",
                            self.env.display_value_type(val_ty)
                        ),
                    ));
                }
                if !seen_vals.insert(v) || overlaps(v, v) {
                    return Err(Error::at(
                        *pspan,
                        format!("duplicate match arm for value {v} ('{name}')"),
                    ));
                }
                Ok((v, v))
            }
            // The parser flattens OR-patterns and keeps `_` out of them.
            MatchPattern::Wildcard(pspan) | MatchPattern::Or(pspan, _) => Err(Error::at(
                *pspan,
                "'_' and nested OR-patterns cannot be OR-pattern alternatives",
            )),
        }
    }

    /// Emits the test chain for `cases` (then `wildcard`) on `scrut`. A case whose
    /// alternatives are all single compares, and whose body and later arms cannot leave an
    /// enclosing loop, tests them in a condition-free single-pass loop:
    /// `while true { if !a { if !b { <later arms>; break; } } <body>; break; }`. Other
    /// multi-compare cases compute a flag first, inside the previous arm's `else`.
    pub(super) fn emit_match_chain(
        &mut self,
        scrut: &str,
        cases: &[MatchCase<'_>],
        wildcard: Option<ArmBody<'_>>,
        exhaustive: bool,
        mut result: Option<&mut MatchResult>,
    ) -> Result<()> {
        if cases.is_empty() {
            return match wildcard {
                Some(wc) => self.lower_match_arm(wc, result),
                None => Ok(()),
            };
        }
        if wildcard.is_none() && exhaustive && cases.len() == 1 {
            return self.lower_match_arm(cases[0].body, result);
        }
        let before_stack_self = self.stack_obj_may_be_self;
        let before_cursor_moved = self.cursor_moved_here;
        let mut after_stack_self = !exhaustive && wildcard.is_none() && before_stack_self;
        let mut after_cursor_moved = !exhaustive && wildcard.is_none() && before_cursor_moved;
        let last_idx = cases.len() - 1;
        let mut extra_closes = 0usize;
        let mut tests: Vec<Option<mir::Cond>> = Vec::new();
        for (idx, case) in cases.iter().enumerate() {
            tests.clear();
            let prior = &cases[..idx];
            tests.extend(case.alts.iter().zip(&case.operands).zip(&case.ends).map(
                |((&(lo, hi), operand), end)| match operand {
                    Some(op) => Some(mir::Cond::cmp(scrut, "==", op)),
                    None => range_test(scrut, lo, hi, *end, prior),
                },
            ));
            let is_last_exhaustive = exhaustive && wildcard.is_none() && idx == last_idx && idx > 0;
            if is_last_exhaustive {
                self.open_else();
            } else if let [Some(cond)] = tests.as_slice() {
                if idx == 0 {
                    self.open_if(cond);
                } else {
                    self.else_if(cond);
                }
            } else {
                if idx > 0 {
                    self.open_else();
                    extra_closes += 1;
                }
                if tests.len() > 1
                    && tests.iter().all(Option::is_some)
                    && self.match_loop_form_ok(&cases[idx..], wildcard)
                {
                    self.open_loop(None);
                    for cond in tests.iter().flatten() {
                        self.open_if(cond.swap_exits());
                    }
                    self.stack_obj_may_be_self = before_stack_self;
                    self.cursor_moved_here = before_cursor_moved;
                    let rest = self.emit_match_chain(
                        scrut,
                        &cases[idx + 1..],
                        wildcard,
                        exhaustive,
                        result.as_deref_mut(),
                    );
                    let rest_stack_self = self.stack_obj_may_be_self;
                    let rest_cursor_moved = self.cursor_moved_here;
                    self.emit(mir::Inst::brk(None));
                    for _ in &tests {
                        self.close();
                    }
                    rest?;
                    self.stack_obj_may_be_self = before_stack_self;
                    self.cursor_moved_here = before_cursor_moved;
                    let r = self.lower_match_arm(case.body, result);
                    let case_stack_self = self.stack_obj_may_be_self;
                    let case_cursor_moved = self.cursor_moved_here;
                    self.emit(mir::Inst::brk(None));
                    self.close();
                    self.close_match_chain(extra_closes);
                    self.stack_obj_may_be_self =
                        after_stack_self || rest_stack_self || case_stack_self;
                    self.cursor_moved_here =
                        after_cursor_moved || rest_cursor_moved || case_cursor_moved;
                    return r;
                }
                let flag = self.fresh("in_range");
                self.emit_let(&flag, mir::Opnd::Int(0));
                for (&(lo, hi), test) in case.alts.iter().zip(&tests) {
                    if let Some(cond) = test {
                        self.open_if(cond);
                    } else {
                        self.open_if(mir::Cond::cmp(scrut, ">=", lo));
                        self.open_if(mir::Cond::cmp(scrut, "<=", hi));
                    }
                    self.emit_store(&flag, ":=", "1");
                    if test.is_none() {
                        self.close();
                    }
                    self.close();
                }
                self.open_if(mir::Cond::cmp(&flag, "!=", mir::Opnd::Int(0)));
            }
            self.stack_obj_may_be_self = before_stack_self;
            self.cursor_moved_here = before_cursor_moved;
            let r = self.lower_match_arm(case.body, result.as_deref_mut());
            after_stack_self |= self.stack_obj_may_be_self;
            after_cursor_moved |= self.cursor_moved_here;
            r?;
        }
        if let Some(wc) = wildcard {
            self.open_else();
            self.stack_obj_may_be_self = before_stack_self;
            self.cursor_moved_here = before_cursor_moved;
            let r = self.lower_match_arm(wc, result);
            after_stack_self |= self.stack_obj_may_be_self;
            after_cursor_moved |= self.cursor_moved_here;
            self.close();
            self.close_match_chain(extra_closes);
            self.stack_obj_may_be_self = after_stack_self;
            self.cursor_moved_here = after_cursor_moved;
            r
        } else {
            self.close();
            self.close_match_chain(extra_closes);
            self.stack_obj_may_be_self = after_stack_self;
            self.cursor_moved_here = after_cursor_moved;
            Ok(())
        }
    }

    /// Whether `cases` (and `wildcard`) may sit inside a single-pass loop (see
    /// [`Self::single_pass_loop_ok`]).
    pub(super) fn match_loop_form_ok(
        &self,
        cases: &[MatchCase<'_>],
        wildcard: Option<ArmBody<'_>>,
    ) -> bool {
        let bodies: Vec<ArmBody<'_>> = cases.iter().map(|c| c.body).chain(wildcard).collect();
        self.single_pass_loop_ok(&bodies)
    }

    /// Checks an arm that a constant scrutinee never selects (lowered, then discarded).
    pub(super) fn check_match_arm(
        &mut self,
        body: ArmBody<'_>,
        result: Option<&mut MatchResult>,
    ) -> Result<()> {
        match body {
            ArmBody::Stmts(stmts) => self.check_dead_branch(stmts),
            ArmBody::Value(_) => {
                let result = result.expect("value arms always have a result");
                let mut scratch = MatchResult {
                    dest: result.dest.clone(),
                    ty: result.ty.clone(),
                    if_expr: result.if_expr,
                    may_diverge: result.may_diverge,
                };
                self.check_discarded(|c| c.lower_match_arm(body, Some(&mut scratch)))?;
                if result.ty.is_none() {
                    result.ty = scratch.ty;
                }
                Ok(())
            }
        }
    }

    pub(super) fn close_match_chain(&mut self, extra_closes: usize) {
        for _ in 0..extra_closes {
            self.close();
        }
    }
}
