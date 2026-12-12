//! Emitting calls as statements and values, BCON field references, and tuple and value returns.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Lowers a callable used as a statement (`f(..);` or `f(..)?;`).
    pub(in crate::v2::lower) fn emit_callable_stmt(
        &mut self,
        sig: &CallableSig,
        args: &[CallArg],
        span: Span,
        is_try: bool,
    ) -> Result<()> {
        self.emit_callable_stmt_wrapped(sig, args, span, is_try, false)
    }

    pub(in crate::v2::lower) fn emit_callable_stmt_wrapped(
        &mut self,
        sig: &CallableSig,
        args: &[CallArg],
        span: Span,
        is_try: bool,
        wrap_self_cursor: bool,
    ) -> Result<()> {
        // `assert!(call)` keeps the error exit even where `?` returns `None`.
        let assert = std::mem::take(&mut self.try_is_assert);
        match (&sig.ret, is_try) {
            (ResolvedReturnAbi::OptionTuple { .. }, _) => Err(Error::at(
                span,
                format!(
                    "{} returns multiple values and requires tuple destructuring",
                    sig.display
                ),
            )),
            (ResolvedReturnAbi::Result | ResolvedReturnAbi::ResultValue { .. }, false) => {
                Err(Error::at(
                    span,
                    format!(
                        "unused Result from {}: propagate failure with '?' or test it with 'if'",
                        sig.display
                    ),
                ))
            }
            (ResolvedReturnAbi::Void | ResolvedReturnAbi::Value { .. }, true) => Err(Error::at(
                span,
                format!(
                    "'?' needs a call returning 'bool' or 'Result', but {} does not",
                    sig.display
                ),
            )),
            (_, false) => {
                // Both exits continue: the result (if any) is ignored.
                let call = self.prepare_callable_call(sig, args, span)?;
                let saved = self.begin_self_cursor_call(sig, wrap_self_cursor, span)?;
                self.open_if(&call);
                self.close();
                if let Some(s) = &saved {
                    self.stack_op(mir::StackObjOp::Set(s));
                }
                Ok(())
            }
            (_, true) => {
                let call = self.prepare_callable_call(sig, args, span)?;
                let saved = self.begin_self_cursor_call(sig, wrap_self_cursor, span)?;
                let option = !assert && matches!(sig.ret, ResolvedReturnAbi::OptionValue { .. });
                self.emit_try_fail_branch_restore(&call, saved.as_deref(), span, option)
            }
        }
    }

    /// Lowers a callable in value position. With `raw`, a `temp[N]` result is returned as-is
    /// (the caller must consume it before anything else can run).
    pub(in crate::v2::lower) fn lower_callable_value(
        &mut self,
        sig: &CallableSig,
        args: &[CallArg],
        span: Span,
        is_try: bool,
        raw: bool,
    ) -> Result<(String, ValueType)> {
        self.lower_callable_value_wrapped(sig, args, span, is_try, raw, false)
    }

    pub(in crate::v2::lower) fn lower_callable_value_wrapped(
        &mut self,
        sig: &CallableSig,
        args: &[CallArg],
        span: Span,
        is_try: bool,
        raw: bool,
        wrap_self_cursor: bool,
    ) -> Result<(String, ValueType)> {
        match (&sig.ret, is_try) {
            (ResolvedReturnAbi::OptionTuple { .. }, _) => Err(Error::at(
                span,
                format!(
                    "{} returns multiple values and requires tuple destructuring",
                    sig.display
                ),
            )),
            (ResolvedReturnAbi::Value { ty, temp }, false) => {
                let (ty, temp) = (ty.clone(), *temp);
                let call = self.prepare_callable_call(sig, args, span)?;
                let saved = self.begin_self_cursor_call(sig, wrap_self_cursor, span)?;
                self.open_if(&call);
                self.close();
                if let Some(s) = &saved {
                    self.stack_op(mir::StackObjOp::Set(s));
                }
                Ok((self.capture_temp(temp, raw), ty))
            }
            (
                ResolvedReturnAbi::ResultValue { ty, temp }
                | ResolvedReturnAbi::OptionValue { ty, temp },
                true,
            ) => {
                let (ty, temp) = (ty.clone(), *temp);
                let option = matches!(sig.ret, ResolvedReturnAbi::OptionValue { .. });
                let call = self.prepare_callable_call(sig, args, span)?;
                let saved = self.begin_self_cursor_call(sig, wrap_self_cursor, span)?;
                self.emit_try_fail_branch_restore(&call, saved.as_deref(), span, option)?;
                Ok((self.capture_temp(temp, raw), ty))
            }
            (ResolvedReturnAbi::OptionValue { .. }, false) => Err(Error::at(
                span,
                format!(
                    "{} returns an Option: bind its value with 'let Some(v) = .. else {{ .. }};', unwrap it with '?', or test it with 'if'",
                    sig.display
                ),
            )),
            (ResolvedReturnAbi::Bool, false) => {
                let call = self.prepare_callable_call(sig, args, span)?;
                let saved = self.begin_self_cursor_call(sig, wrap_self_cursor, span)?;
                let tmp = self.fresh("call");
                self.emit_let(&tmp, mir::Opnd::Int(0));
                self.open_if(&call);
                self.emit_store(&tmp, ":=", "1");
                self.close();
                if let Some(s) = &saved {
                    self.stack_op(mir::StackObjOp::Set(s));
                }
                Ok((tmp, ValueType::Bool))
            }
            (ResolvedReturnAbi::Result | ResolvedReturnAbi::ResultValue { .. }, false) => {
                Err(Error::at(
                    span,
                    format!(
                        "{} returns a Result: unwrap it with '?' or test it with 'if'",
                        sig.display
                    ),
                ))
            }
            (ResolvedReturnAbi::Void, false) => Err(Error::at(
                span,
                format!("{} does not return a value", sig.display),
            )),
            (_, true) => Err(Error::at(
                span,
                format!(
                    "'?' in value position needs a call returning 'Result<T>' or 'Option<T>' with '#[ret(temp = N)]', but {} does not",
                    sig.display
                ),
            )),
        }
    }

    pub(in crate::v2::lower) fn capture_temp(&mut self, temp: u8, raw: bool) -> String {
        if raw {
            return format!("temp[{temp}]");
        }
        let tmp = self.fresh("xret");
        self.emit_let(&tmp, mir::Opnd::temp(temp));
        self.record_option_alias(&tmp);
        tmp
    }

    /// If `expr` is a value-returning callable (`f(..)` with `#[ret(temp = N)] .. -> T`, or `f(..)?` with
    /// `#[ret(temp = N)] .. -> Result<T>` / `-> Option<T>`), lowers the call and returns the raw `temp[N]` operand.
    pub(in crate::v2::lower) fn try_lower_callable_value_raw(
        &mut self,
        expr: &V2Expr,
    ) -> Result<Option<(String, ValueType)>> {
        let (call_expr, is_try) = match expr {
            V2Expr::Try { inner, .. } => (inner.as_ref(), true),
            other => (other, false),
        };
        let (sig, args, span, wrap) = match call_expr {
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } if type_args.is_empty() => {
                let Some(sig) = self.resolve_callable(callee, *span)? else {
                    return Ok(None);
                };
                (sig, args.as_slice(), *span, false)
            }
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if type_args.is_empty() && !is_self_builtin_method(method) => {
                let Some((sig, wrap)) = self.resolve_method_callable(receiver, method, *span)?
                else {
                    return Ok(None);
                };
                (sig, args.as_slice(), *span, wrap)
            }
            _ => return Ok(None),
        };
        if !matches!(
            (&sig.ret, is_try),
            (ResolvedReturnAbi::Value { .. }, false)
                | (
                    ResolvedReturnAbi::ResultValue { .. } | ResolvedReturnAbi::OptionValue { .. },
                    true
                )
        ) {
            return Ok(None);
        }
        self.lower_callable_value_wrapped(&sig, args, span, is_try, true, wrap)
            .map(Some)
    }

    /// `true` if `name` names a BCON table / `extern bcon` block in scope. Table names take
    /// priority over same-named variables (matching the `stack_obj` clobber analysis); only the
    /// `self` / Sim handles are never treated as tables.
    pub(in crate::v2::lower) fn is_bcon_table_ref(&self, name: &str) -> bool {
        !self.is_self_ident(name)
            && !self.is_my_ident(name)
            && self
                .env
                .is_bcon_table_name(&self.owner_module, name, self.in_object_scope)
    }

    /// Resolves `Table.entry` (or the path form `Table::entry`) to its `bcon[addr]` operand (and
    /// compile-time value for private tables). `None` if `expr` is not a BCON table entry reference.
    /// An enum or bitflags type of the same name wins the path form.
    ///
    /// `bcon[A]` (an unshadowed `bcon` that names no table) is the numbered form: the packed
    /// address `A = (table << 7) | entry` (owner tables 0–63, semi-global 64–127, global
    /// 128–191), read at runtime like an `extern bcon` entry (no compile-time value, so it keeps
    /// its scope-26 read and the fault on a missing chunk or entry).
    pub(in crate::v2::lower) fn bcon_field_ref(
        &self,
        expr: &V2Expr,
    ) -> Option<Result<(String, Option<i16>)>> {
        let (span, bname, field) = match expr {
            V2Expr::Index { base, index, .. } => {
                let V2Expr::Ident(_, bname) = base.as_ref() else {
                    return None;
                };
                if bname != "bcon"
                    || self.lookup_var(bname).is_some()
                    || self.is_bcon_table_ref(bname)
                {
                    return None;
                }
                return Some(
                    self.eval_builtin_int(index, "BCON address", 0, MAX_BCON_ADDRESS)
                        .map(|a| (format!("bcon[{a}]"), None)),
                );
            }
            V2Expr::Field { span, base, field } => {
                let V2Expr::Ident(_, bname) = base.as_ref() else {
                    return None;
                };
                (span, bname, field)
            }
            V2Expr::Path(span, segs) if segs.len() == 2 => {
                let bname = &segs[0];
                if self
                    .env
                    .lookup_enum(&self.owner_module, bname, self.in_object_scope)
                    .is_some()
                    || self
                        .env
                        .lookup_bitflags(&self.owner_module, bname, self.in_object_scope)
                        .is_some()
                {
                    return None;
                }
                (span, bname, &segs[1])
            }
            _ => return None,
        };
        if !self.is_bcon_table_ref(bname) {
            return None;
        }
        self.env.lookup_bcon_entry(
            &self.owner_module,
            bname,
            field,
            self.in_object_scope,
            *span,
        )
    }

    pub(in crate::v2::lower) fn lower_tuple_return(
        &mut self,
        span: Span,
        value: Option<&V2Expr>,
        fields: &[(ValueType, u8)],
    ) -> Result<()> {
        if matches!(value, Some(V2Expr::Ident(_, name)) if name == "None" && self.lookup_var(name).is_none())
        {
            self.emit_all_cleanups()?;
            self.emit(mir::Inst::ret(mir::Ret::False));
            return Ok(());
        }
        let values = match value {
            Some(V2Expr::Call {
                callee,
                type_args,
                args,
                ..
            }) if type_args.is_empty()
                && matches!(callee.as_ref(), V2Expr::Ident(_, name) if name == "Some")
                && let [
                    CallArg {
                        value: V2Expr::Tuple(_, values),
                        ..
                    },
                ] = args.as_slice() =>
            {
                values
            }
            _ => {
                return Err(Error::at(
                    span,
                    "a multi-return tree requires 'return Some((..));' or 'return None;'",
                ));
            }
        };
        if values.len() != fields.len() {
            return Err(Error::at(
                span,
                format!(
                    "return tuple arity {} does not match declared arity {}",
                    values.len(),
                    fields.len()
                ),
            ));
        }

        let dests = fields
            .iter()
            .map(|(_, temp)| format!("temp[{temp}]"))
            .collect::<Vec<_>>();
        let snapshot = self.has_active_cleanups()
            || values.iter().enumerate().skip(1).any(|(i, value)| {
                dests[..i]
                    .iter()
                    .any(|dest| self.expr_may_read_or_clobber_air(value, dest))
            });
        let mut staged = Vec::new();
        for ((value, (ty, _)), dest) in values.iter().zip(fields).zip(&dests) {
            let local = snapshot.then(|| self.fresh("fret"));
            let output = local.as_deref().unwrap_or(dest);
            let actual = if is_compound_arith_or_neg(value)
                && (snapshot || self.can_lower_arith_in_place(dest, value, false))
            {
                self.lower_arith_into_dest(value, output, snapshot)?
            } else {
                let (air, actual) = self.lower_value_expr(value)?;
                if snapshot {
                    self.emit_let(output, &air);
                } else {
                    self.emit_store(output, ":=", &air);
                }
                actual
            };
            if !types_compatible_for_assign(ty, &actual) {
                return Err(Error::at(
                    value.span(),
                    format!(
                        "tuple return value for {dest} has type '{}', expected '{}'",
                        self.env.display_value_type(&actual),
                        self.env.display_value_type(ty),
                    ),
                ));
            }
            staged.extend(local);
        }
        if snapshot {
            self.emit_all_cleanups()?;
            for (dest, local) in dests.iter().zip(staged) {
                self.emit_store(dest, ":=", &local);
            }
        }
        self.emit(mir::Inst::ret(mir::Ret::True));
        Ok(())
    }

    /// Lowers `return [expr];` inside a body that returns its value in `temp[N]`.
    pub(in crate::v2::lower) fn lower_value_return(
        &mut self,
        span: Span,
        value: Option<&V2Expr>,
        abi: &ValueReturnAbi,
    ) -> Result<()> {
        let expected_ty = abi.ty.clone();
        let dest = format!("temp[{}]", abi.temp);
        let Some(raw_expr) = value else {
            return Err(Error::at(
                span,
                if abi.allow_none {
                    format!(
                        "{} declaring '-> {}' must return a value (or 'return false;' / 'return None;' on failure)",
                        abi.what,
                        self.env.display_value_type(&expected_ty)
                    )
                } else {
                    format!(
                        "{} declaring '-> {} @ {dest}' must return a value",
                        abi.what,
                        self.env.display_value_type(&expected_ty)
                    )
                },
            ));
        };
        if abi.allow_none
            && (matches!(raw_expr, V2Expr::Ident(_, n) if n == "None" && self.lookup_var(n).is_none())
                || (matches!(raw_expr, V2Expr::Bool(_, false)) && expected_ty != ValueType::Bool))
        {
            self.emit_all_cleanups()?;
            self.emit(mir::Inst::ret(mir::Ret::False));
            return Ok(());
        }
        // `return if c { Some(a) } else { None };` (or a `match`): each arm returns, as the
        // same `if` in tail position does.
        if abi.allow_none && self.try_lower_arm_returns(span, raw_expr, abi.option, false)? {
            return Ok(());
        }
        if abi.option && !is_some_call(raw_expr) {
            return Err(Error::at(
                raw_expr.span(),
                format!(
                    "{} returning 'Option<{}>' returns 'Some(value)' or 'None', not a bare value: write 'Some(..)'",
                    abi.what,
                    self.env.display_value_type(&expected_ty)
                ),
            ));
        }
        let inner_expr = match raw_expr {
            V2Expr::Call {
                callee,
                type_args,
                args,
                ..
            } if abi.allow_none
                && type_args.is_empty()
                && args.len() == 1
                && matches!(callee.as_ref(), V2Expr::Ident(_, s) if s == "Some") =>
            {
                &args[0].value
            }
            other => other,
        };
        let type_err = |this: &Self, val_ty: &ValueType| {
            Error::at(
                span,
                format!(
                    "{} returning '{}' cannot return '{}' expression",
                    abi.what,
                    this.env.display_value_type(&expected_ty),
                    this.env.display_value_type(val_ty)
                ),
            )
        };
        if abi.in_place && !self.has_active_cleanups() {
            // `Some(random(n))` / `return random(n);` is `temp[N] = random(n); return true;`:
            // the draw goes straight into the return word, as that assignment's does
            // (`lower_random_assign`, in every object: it is the assignment's own lowering, not a
            // staging), with no scratch local.
            if let Some(draw) = self.builtin_random_value(inner_expr)? {
                let target = V2Expr::Index {
                    span,
                    base: Box::new(V2Expr::Ident(span, "temp".to_owned())),
                    index: Box::new(V2Expr::Int(span, i64::from(abi.temp))),
                };
                if types_compatible_for_assign(&expected_ty, &ValueType::I16)
                    && self.lower_random_assign(&target, V2AssignOp::Set, &draw)?
                {
                    self.emit(mir::Inst::ret(mir::Ret::True));
                    return Ok(());
                }
            }
            if is_compound_arith_or_neg(inner_expr)
                && self.can_lower_arith_in_place(&dest, inner_expr, false)
            {
                let val_ty = self.lower_arith_into_dest(inner_expr, &dest, false)?;
                if !types_compatible_for_assign(&expected_ty, &val_ty) {
                    return Err(type_err(self, &val_ty));
                }
                self.emit(mir::Inst::ret(mir::Ret::True));
                return Ok(());
            }
            if !self.copy_staging()
                && let V2Expr::If {
                    span: ispan,
                    cond,
                    then_value,
                    else_value,
                } = inner_expr
            {
                let val_ty = self
                    .lower_if_expr(*ispan, cond, then_value, else_value, Some(&dest), false)?
                    .1;
                if !types_compatible_for_assign(&expected_ty, &val_ty) {
                    return Err(type_err(self, &val_ty));
                }
                self.staged_in_place = true;
                self.emit(mir::Inst::ret(mir::Ret::True));
                return Ok(());
            }
            if !self.copy_staging()
                && let V2Expr::Match {
                    span: mspan,
                    scrutinee,
                    arms,
                } = inner_expr
            {
                let val_ty = self
                    .lower_match_expr(*mspan, scrutinee, arms, Some(&dest), false)?
                    .1;
                if !types_compatible_for_assign(&expected_ty, &val_ty) {
                    return Err(type_err(self, &val_ty));
                }
                self.staged_in_place = true;
                self.emit(mir::Inst::ret(mir::Ret::True));
                return Ok(());
            }
        }
        let (val_air, val_ty) = self.lower_value_expr(inner_expr)?;
        if !types_compatible_for_assign(&expected_ty, &val_ty) {
            return Err(type_err(self, &val_ty));
        }
        if self.has_active_cleanups() {
            let ret_snap = self.fresh("fret");
            self.emit_let(&ret_snap, &val_air);
            self.emit_all_cleanups()?;
            self.emit_store(&dest, ":=", &ret_snap);
        } else if val_air == dest
            && abi.in_place
            && !self.copy_staging()
            && !self.env.reads_global_34
        {
            self.staged_in_place = true;
        } else {
            self.emit_store(&dest, ":=", &val_air);
        }
        self.emit(mir::Inst::ret(mir::Ret::True));
        Ok(())
    }
}

/// `Some(x)`.
fn is_some_call(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Call { callee, type_args, args, .. }
        if type_args.is_empty()
            && args.len() == 1
            && matches!(callee.as_ref(), V2Expr::Ident(_, s) if s == "Some"))
}

/// `return <if/match>;` as one `return` per arm: `if c { return a; } else { return b; }`.
fn arm_returns(span: Span, e: &V2Expr) -> V2Stmt {
    let ret = |v: &V2Expr| match v {
        V2Expr::Block { body, .. } => body.clone(),
        V2Expr::If { .. } | V2Expr::Match { .. } => vec![arm_returns(span, v)],
        v => vec![V2Stmt::Return {
            span,
            value: Some(v.clone()),
            bare_error: false,
        }],
    };
    match e {
        V2Expr::If {
            span: ispan,
            cond,
            then_value,
            else_value,
        } => V2Stmt::If {
            span: *ispan,
            cond: (**cond).clone(),
            then_body: ret(then_value),
            else_body: ret(else_value),
        },
        V2Expr::Match {
            span: mspan,
            scrutinee,
            arms,
        } => V2Stmt::Match {
            span: *mspan,
            scrutinee: (**scrutinee).clone(),
            arms: arms
                .iter()
                .map(|a| MatchArm {
                    span: a.span,
                    pattern: a.pattern.clone(),
                    body: ret(&a.value),
                })
                .collect(),
        },
        _ => unreachable!("an if or a match"),
    }
}

/// Whether an arm of the `if` / `match` `e` (or of one nested in it) is a block.
fn has_block_arm(e: &V2Expr) -> bool {
    match e {
        V2Expr::Block { .. } => true,
        V2Expr::If {
            then_value,
            else_value,
            ..
        } => has_block_arm(then_value) || has_block_arm(else_value),
        V2Expr::Match { arms, .. } => arms.iter().any(|a| has_block_arm(&a.value)),
        _ => false,
    }
}

impl TreeLowerer<'_> {
    /// `return <if/match>;` in a tree returning `Option`, when an arm is `Some(..)` / `None`
    /// (or, with `blocks`, a block): one `return` per arm, the statement the same `if` in
    /// tail position is. Every arm must return, so a block arm must leave and a `match`
    /// cover its scrutinee. With `forwards` (an `Option` helper's `return`), an arm may also
    /// forward another `Option` call. `false` if `e` is no such `if` / `match`.
    pub(in crate::v2::lower) fn try_lower_arm_returns(
        &mut self,
        span: Span,
        e: &V2Expr,
        blocks: bool,
        forwards: bool,
    ) -> Result<bool> {
        if !matches!(e, V2Expr::If { .. } | V2Expr::Match { .. })
            || (self.option_literal_in(e).is_none()
                && !(blocks && has_block_arm(e))
                && !(forwards && self.option_call_arm_in(e)?))
        {
            return Ok(false);
        }
        let stmt = arm_returns(span, e);
        if !stmts_unconditionally_diverge(
            std::slice::from_ref(&stmt),
            self.env,
            &self.owner_module,
            self.in_object_scope,
        ) {
            return Err(Error::at(
                e.span(),
                "every arm of a returned 'if' / 'match' returns a value: a block arm must leave ('return', 'break', 'continue' or 'panic!()') and a 'match' must cover its scrutinee (add a '_' arm)",
            ));
        }
        self.lower_desugared_stmt(&stmt)?;
        Ok(true)
    }

    /// Whether an arm of the `if` / `match` `e` (nested ones included) is a call returning
    /// `Option` (a helper's, or an `Option` tree's).
    fn option_call_arm_in(&mut self, e: &V2Expr) -> Result<bool> {
        let arms: Vec<&V2Expr> = match e {
            V2Expr::If {
                then_value,
                else_value,
                ..
            } => vec![then_value, else_value],
            V2Expr::Match { arms, .. } => arms.iter().map(|a| &a.value).collect(),
            call => {
                return Ok(self.option_helper_some_type(call)?.is_some()
                    || self.returns_option_value(call)?);
            }
        };
        for arm in arms {
            if self.option_call_arm_in(arm)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The span of a `Some(..)` or `None` that `e` gives as its value (itself, or an arm of
    /// an `if` / `match` it is), if any. `None` names a local or const of that name.
    pub(in crate::v2::lower) fn option_literal_in(&self, e: &V2Expr) -> Option<Span> {
        match e {
            V2Expr::Call { span, callee, .. }
                if matches!(callee.as_ref(), V2Expr::Ident(_, s) if s == "Some")
                    && self.lookup_var("Some").is_none()
                    && self
                        .env
                        .lookup_fn(&self.owner_module, "Some", self.in_object_scope)
                        .is_none()
                    && !self.env.trees.contains_key("Some") =>
            {
                Some(*span)
            }
            V2Expr::Ident(span, n)
                if n == "None" && self.lookup_var(n).is_none() && self.const_item(n).is_none() =>
            {
                Some(*span)
            }
            V2Expr::If {
                then_value,
                else_value,
                ..
            } => self
                .option_literal_in(then_value)
                .or_else(|| self.option_literal_in(else_value)),
            V2Expr::Match { arms, .. } => {
                arms.iter().find_map(|a| self.option_literal_in(&a.value))
            }
            _ => None,
        }
    }
}
