//! Argument staging: `call_with_temps!` callee checks, in-place staging, temp moves, self-cursor calls and try-fail restores.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Refuses a `call_with_temps!(..)` in `stmt`'s own expressions (not its nested bodies,
    /// which are lowered as statements of their own) around anything but a call of a tree
    /// (`#[bhav]`, hook, interaction, functional) or of an `extern mod` fn: an inline helper's
    /// body is inlined with its arguments bound by value, and a builtin, builder or primitive
    /// takes its operands by value, so none has the temps to read.
    pub(in crate::v2::lower) fn check_with_temps_callees(&self, stmt: &V2Stmt) -> Result<()> {
        self.check_with_temps_callee_exprs(&crate::v2::analysis::stmt_exprs(stmt))
    }

    /// [`Self::check_with_temps_callees`] for expressions lowered outside a statement: an
    /// inline helper's tail test, an expression-bodied guard, a helper's default argument.
    pub(in crate::v2::lower) fn check_with_temps_callee_exprs(
        &self,
        exprs: &[&V2Expr],
    ) -> Result<()> {
        for &e in exprs {
            let mut calls: Vec<V2Expr> = Vec::new();
            crate::v2::specialize::visit_expr(e, &mut |x| {
                if crate::v2::temp_args::is_call_with_temps(x) {
                    calls.push(x.clone());
                }
            });
            for call in &calls {
                let (span, name, tree) = match call {
                    V2Expr::Call { span, callee, .. } => (
                        *span,
                        crate::v2::analysis::print_lint_expr(callee).unwrap_or_default(),
                        self.resolve_callable(callee, *span)?.is_some(),
                    ),
                    V2Expr::MethodCall {
                        span,
                        receiver,
                        method,
                        ..
                    } => (
                        *span,
                        format!(
                            "{}.{method}",
                            crate::v2::analysis::print_lint_expr(receiver).unwrap_or_default()
                        ),
                        !is_self_builtin_method(method)
                            && self
                                .resolve_method_callable(receiver, method, *span)?
                                .is_some(),
                    ),
                    _ => unreachable!("is_call_with_temps matched a call"),
                };
                if !tree {
                    return Err(Error::at(
                        span,
                        format!(
                            "'call_with_temps!(..)' calls a tree ('#[bhav]', a hook, an interaction or a functional) or an 'extern mod' fn with the caller's temps as its arguments, and '{name}' is neither: an inline helper, builtin, builder or primitive takes its arguments by value"
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Whether `expr` is the `temps` of the lifter's pass-through call `f(temps)` (only under
    /// its guard, [`crate::v2::temp_args::pass_through_allowed`]), or what its `temps(..)`
    /// left.
    pub(in crate::v2::lower) fn is_temps_pass_through(&self, expr: &V2Expr) -> bool {
        is_staged(expr)
            || (crate::v2::temp_args::pass_through_allowed() && self.names_temps_word(expr))
    }

    /// Whether `expr` is the bare word `temps`, naming no binding, no `const` item and no
    /// object parameter.
    pub(in crate::v2::lower) fn names_temps_word(&self, expr: &V2Expr) -> bool {
        matches!(expr, V2Expr::Ident(_, n) if n == crate::v2::temp_args::TEMPS)
            && self.lookup_var("temps").is_none()
            && self.const_item("temps").is_none()
            && !self.env.i16_params.contains_key("temps")
            && !self.env.bool_params.contains_key("temps")
    }

    /// Whether call arguments are staged in the copying form ([`Self::emit_temp_moves`]): in an
    /// object whose trees may read global 34 (each store is an Expression, which sets the
    /// scratch pointer that read depends on, and a call carries the pointer into the callee),
    /// in an object with a tree that keeps its layout (`ObjectEnv::copy_staging`: numbered raw
    /// branch targets count nodes, or where `finish` finds frame words observable), inside a
    /// `#[temp]` loop, whose counter check reads the stores, in a tree with an explicit
    /// `kind` (an indexed tree is entered at a numbered node), and in an object one of whose
    /// trees formats text that may name frame words (`$Local:N` and the other frame-word
    /// tokens): that tree reads its own frame, whose words an earlier frame may have left
    /// behind, so any tree's frame words are observable. A string no tree formats reads none.
    pub(in crate::v2::lower) fn copy_staging(&self) -> bool {
        self.env.copy_staging
            || self.env.reads_global_34
            || self.temp_loops > 0
            || self.fixed_entry
            || (self.env.text_trees && mir::reads_a_word(&self.env.text_reads))
    }

    /// Records an option binding's copy of its temp for [`crate::v2::mir::alias_option_temps_nodes`],
    /// which drops the copy and so, like an in-place staging, changes the tree's nodes and
    /// frame words: only where those are not observable ([`Self::copy_staging`]). `finish`
    /// treats an applied alias as a staging, so the object is lowered again without it where
    /// the result turns out observable.
    pub(in crate::v2::lower) fn record_option_alias(&mut self, air_name: &str) {
        // A discarded check's trial lowering leaves no code, and its names may come again.
        if self.checking_discarded == 0 && !self.copy_staging() {
            self.option_aliases.insert(air_name.to_owned());
        }
        // Dropping a copy would move a numbered entry node, and in a `#[temp]` loop it follows
        // the loop's staging; neither is a fixed frame's to settle.
        if self.checking_discarded == 0 && self.temp_loops == 0 && !self.fixed_entry {
            self.fit_aliases.insert(air_name.to_owned());
        }
    }

    /// Whether `arg` is a left-associative arithmetic/bitwise chain whose base and every RHS
    /// operand are pure single operands not reading any `temp[k]`, without arithmetic traps or
    /// faulting RHS reads, so [`Self::lower_arith_into_dest`] can stage it directly into
    /// `temp[dst]` without allocating a scratch local or risking aliasing/partial writes.
    pub(in crate::v2::lower) fn can_stage_arith_in_place(&self, arg: &V2Expr) -> bool {
        let V2Expr::Binary { op, .. } = arg else {
            return false;
        };
        if !matches!(
            op,
            V2BinOp::Add
                | V2BinOp::Sub
                | V2BinOp::Mul
                | V2BinOp::Div
                | V2BinOp::Mod
                | V2BinOp::BitAnd
                | V2BinOp::BitOr
                | V2BinOp::BitXor
        ) {
            return false;
        }
        if self.expr_may_trap_arith(arg) {
            return false;
        }
        let (base, ops) = flatten_arith_chain(arg);
        if ops.is_empty() {
            return false;
        }
        let no_temps = |e: &V2Expr| -> bool {
            fn walk(e: &V2Expr) -> bool {
                match e {
                    V2Expr::Ident(_, n) => n != "temp",
                    V2Expr::Index { base, index, .. } => walk(base) && walk(index),
                    V2Expr::Field { base, .. } => walk(base),
                    V2Expr::Unary { inner, .. }
                    | V2Expr::Unsafe { inner, .. }
                    | V2Expr::Deref { inner, .. } => walk(inner),
                    V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Path(..) => true,
                    _ => false,
                }
            }
            walk(e)
        };
        let neg_base_faults = matches!(
            base,
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } if self.expr_may_fault_read(inner)
        );
        !neg_base_faults
            && self.is_pure_single_operand(base)
            && no_temps(base)
            && ops.iter().all(|(_, rhs)| {
                self.is_pure_single_operand(rhs) && no_temps(rhs) && !self.expr_may_fault_read(rhs)
            })
    }

    /// Whether `arg` can be staged in place: a literal, a bare `temp[k]` (`k < 8`), a tree
    /// local (a `let` of this frame, not a temp binding), a parameter word (`param[N]`, by its
    /// name), or a compile-time constant that lowers to a literal (a `const` item, an enum
    /// variant, a bitflags constant, or one cast `as i16`). None can fault or run code (an
    /// object's attribute, a BCON entry read at run time and a computed value are refused),
    /// and a temp is read where it is stored.
    pub(in crate::v2::lower) fn stages_in_place(&self, arg: &V2Expr) -> bool {
        match arg {
            V2Expr::Int(..) | V2Expr::Bool(..) => true,
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } => matches!(inner.as_ref(), V2Expr::Int(..)),
            V2Expr::Index { base, index, .. } => {
                matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp" && self.lookup_var(b).is_none())
                    && matches!(index.as_ref(), V2Expr::Int(_, k) if (0..8).contains(k))
            }
            V2Expr::Ident(_, n) => match self.lookup_var(n) {
                Some(Binding::Local { air_name, .. }) => !reads_temps(air_name),
                Some(Binding::BhavParam { .. }) => true,
                Some(_) => self.const_word(arg),
                None => self.const_item(n).is_some_and(|v| i16::try_from(v).is_ok()),
            },
            V2Expr::Path(..) => self.const_word(arg),
            // `Mode::Work as i16`: the cast stores its constant's word.
            V2Expr::Unary {
                op: V2UnaryOp::AsI16,
                inner,
                ..
            } => self.const_word(inner),
            _ => false,
        }
    }

    /// Whether `arg` is a constant enum variant or bitflags value, or a `const` operand that
    /// lowers to a literal (never a BCON entry, which is read at run time and may fault).
    fn const_word(&self, arg: &V2Expr) -> bool {
        matches!(self.try_eval_any_const_enum(arg), Ok(Some(_)))
            || matches!(self.try_eval_any_const_bitflag(arg), Ok(Some(_)))
            || self.try_const_bool_arg(arg).is_some()
            || matches!(self.try_const_i16_air_operand(arg), Ok(Some((air, _))) if air.parse::<i16>().is_ok())
    }

    /// Stores the argument words of `call_with_temps!(f(w0, ..))` (`words`, one per parameter
    /// of `sig`) to the temps the callee reads them from. A word that is already its own temp
    /// (`temp[i]` for the parameter read from `temp[i]`) stores nothing: the caller's temps pass
    /// through as they are. Any other word is stored, in parameter order, as the `temp[N] = ..;`
    /// statements it replaces would store it, so it must neither read a temp (an earlier store
    /// could have overwritten it) nor run code (a call between two stores could overwrite the
    /// first): a literal, a `const` or `extern bcon` constant, a local or a parameter.
    pub(super) fn stage_with_temps_words(
        &mut self,
        sig: &CallableSig,
        words: &[CallArg],
        span: Span,
    ) -> Result<()> {
        let n = sig.params.len();
        if words.len() != n {
            return Err(Error::at(
                span,
                format!(
                    "'call_with_temps!(..)' names either none of {}'s argument words or all {n} of them, and this call names {}",
                    sig.display,
                    words.len()
                ),
            ));
        }
        let mut positional = 0usize;
        for (p, word) in sig.params.iter().zip(words) {
            let dst = match p.slot {
                AbiParamSlot::Temp(t) => usize::from(t),
                AbiParamSlot::Positional => {
                    positional += 1;
                    positional - 1
                }
                AbiParamSlot::StackObj => {
                    unreachable!("cursor::desugar_file removes '#[stack_obj]' parameters")
                }
            };
            let expr = &word.value;
            let own = matches!(
                expr,
                V2Expr::Index { base, index, .. }
                    if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp" && self.lookup_var(b).is_none())
                        && matches!(index.as_ref(), V2Expr::Int(_, k) if usize::try_from(*k) == Ok(dst))
            );
            let (air, ty) = self.lower_value_expr(expr)?;
            if !types_compatible_for_assign(&p.ty, &ty) {
                return Err(Error::at(
                    expr.span(),
                    format!(
                        "argument '{}' of {} expects '{}', found '{}'",
                        p.name,
                        sig.display,
                        self.env.display_value_type(&p.ty),
                        self.env.display_value_type(&ty)
                    ),
                ));
            }
            if own {
                continue;
            }
            let constant = air.starts_with("bcon[")
                || matches!(self.try_const_i16_air_operand(expr), Ok(Some(_)));
            if reads_temps(&air)
                || !(constant || self.stages_in_place(expr) || self.is_pure_single_operand(expr))
            {
                return Err(Error::at(
                    expr.span(),
                    format!(
                        "'call_with_temps!(..)' passes argument '{}' of {} in 'temp[{dst}]': name 'temp[{dst}]' itself, or a literal, constant, local or parameter, which is stored there before the call (stage anything else first: 'temp[{dst}] = ..;')",
                        p.name, sig.display
                    ),
                ));
            }
            self.emit_store(mir::Opnd::temp(dst), ":=", &air);
        }
        Ok(())
    }

    /// Stores call operands into their temps, each `(dst, src)` as `temp[dst] := src`, in
    /// parameter order.
    ///
    /// The copying form (`in_place` false) emits every store as written; its operands were
    /// snapshotted already. In place, every `src` is a literal, a constant, a frame word or a
    /// bare `temp[k]` ([`Self::stages_in_place`]); only a temp may change as the stores run,
    /// and each reads the value it had before any of them: before a store overwrites a temp a later store
    /// still reads (`f(temp[1], temp[0])`), that temp is saved into a fresh local, which the
    /// later store reads instead. A store of a temp into itself is dropped, except the last
    /// store: it is the staging's final Expression, whose result and scratch pointer the callee
    /// sees, so it stays exactly as the copying form leaves it. No operand can fault, so no
    /// other store is observable once the next one runs. The destinations are distinct (the
    /// signature check refuses a `#[temp(N)]` inside the positional window).
    pub(in crate::v2::lower) fn emit_temp_moves(
        &mut self,
        mut moves: Vec<(usize, String)>,
        in_place: bool,
    ) {
        if moves.is_empty() {
            return;
        }
        if !in_place || moves.iter().all(|(_, src)| bare_temp(src).is_none()) {
            for (dst, src) in moves {
                self.emit_store(mir::Opnd::temp(dst), ":=", &src);
            }
            return;
        }
        self.staged_in_place = true;
        let last = moves.len().saturating_sub(1);
        for k in 0..moves.len() {
            let (dst, src) = moves[k].clone();
            if k < last && bare_temp(&src) == Some(dst) {
                continue;
            }
            if moves[k + 1..]
                .iter()
                .any(|(_, later)| bare_temp(later) == Some(dst))
            {
                let saved = self.fresh("arg");
                self.emit_let(&saved, mir::Opnd::temp(dst));
                for (_, later) in &mut moves[k + 1..] {
                    if bare_temp(later) == Some(dst) {
                        later.clone_from(&saved);
                    }
                }
            }
            self.emit_store(mir::Opnd::temp(dst), ":=", &src);
        }
    }

    /// Saves the current `stack_obj` and switches it to `__self_obj` when a Sim-on-object caller
    /// whose cursor may have moved calls `self.<sim_method>(sim, ...)`. Returns the local holding
    /// the saved cursor so callers restore it on both exits.
    pub(in crate::v2::lower) fn begin_self_cursor_call(
        &mut self,
        sig: &CallableSig,
        wrap: bool,
        span: Span,
    ) -> Result<Option<String>> {
        if !wrap {
            return Ok(None);
        }
        if sig.cursor_param {
            return Err(Error::at(
                span,
                format!(
                    "{} is entered with its caller's cursor ('#[stack_obj]'), and a 'self.' call after 'stack_obj' moved enters it with this tree's object instead: call it as 'stack_obj.<name>(..)' with the cursor on the object it gets",
                    sig.display
                ),
            ));
        }
        if !self.has_self_obj_local {
            return Err(Error::at(
                span,
                format!(
                    "cannot preserve 'self' across {} after 'stack_obj' moved: call it on 'stack_obj' instead",
                    sig.display
                ),
            ));
        }
        let saved = self.fresh("pre_stack_obj");
        self.stack_op(mir::StackObjOp::Save(&saved));
        self.stack_op(mir::StackObjOp::Set(mir::SELF_OBJ));
        Ok(Some(saved))
    }

    /// Emits `if !<call> { <restore?> <all cleanups> return error; } <restore?>` for `?` propagation.
    /// With `option` (the call returns `Option`) in a function returning `Option`, the failing
    /// edge is `return None;` instead ([`Self::option_try_returns_none`]).
    pub(in crate::v2::lower) fn emit_try_fail_branch_restore(
        &mut self,
        call: &str,
        saved: Option<&str>,
        span: Span,
        option: bool,
    ) -> Result<()> {
        if self.in_glue() {
            return Err(Error::at(
                span,
                "'?' cannot exit out of an 'on_drop' closure",
            ));
        }
        self.open_if(mir::Cond::negate(call));
        if let Some(s) = saved {
            self.stack_op(mir::StackObjOp::Set(s));
        }
        if option && self.option_try_returns_none() {
            self.lower_none_return(span)?;
        } else {
            self.emit_cleanups_down_to(0)?;
            self.emit(mir::Inst::ret(mir::Ret::Error));
        }
        self.close();
        if let Some(s) = saved {
            self.stack_op(mir::StackObjOp::Set(s));
        }
        Ok(())
    }

    /// Whether `?` on an `Option` returns `None` here, as in Rust: the innermost function is a
    /// `-> Option<T>` inline helper. A tree body (even `#[ret(temp = N)] -> Option<T>`) keeps
    /// the error exit: corpus trees rely on it (v3.3 Wave 7A-1 ADR).
    pub(in crate::v2::lower) fn option_try_returns_none(&self) -> bool {
        !self.inline_call_stack.is_empty()
            && self
                .active_inline_fn
                .as_ref()
                .is_some_and(|active| active.option_slot.is_some())
    }

    /// `return None;` from the innermost function, which returns `Option`: every cleanup on
    /// the way out runs, as for the written statement.
    pub(in crate::v2::lower) fn lower_none_return(&mut self, span: Span) -> Result<()> {
        self.lower_stmt(&V2Stmt::Return {
            span,
            value: Some(V2Expr::Ident(span, OPTION_NONE.to_owned())),
            bare_error: false,
        })
    }
}

/// Whether `e` is the pass-through marker `call_with_temps!(..)` left as the call's last
/// argument.
pub(super) fn is_with_temps(e: &V2Expr) -> bool {
    crate::v2::temp_args::is_with_temps_marker(e)
}

/// Whether `e` is the pass-through `temps` a `temps(v0, ..)` form left.
pub(super) fn is_staged(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == crate::v2::temp_args::STAGED)
}

/// Refuses a pass-through of the 8 temps to a callee whose frame reads more argument words.
pub(super) fn check_temps_width(
    sig: &CallableSig,
    env: &ObjectEnv,
    span: Span,
    form: &str,
) -> Result<()> {
    let width = sig.frame_args.max(env.widest_declared_frame(sig.id));
    if let Some(n) = width.filter(|&n| n > 8) {
        return Err(Error::at(
            span,
            format!(
                "{form} passes the 8 temps, and {} reads {n} argument words",
                sig.display
            ),
        ));
    }
    Ok(())
}

/// Refuses `f(temps)` where the callee could not take whatever the temps hold: a frame that
/// reads past the 8 temps (native fault), or a parameter whose type does not take every word
/// ([`takes_any_word`]), by this declaration or any other of the same tree. Declarations are
/// trusted (the compiler cannot see a global's or semi-global's tree), so one that alone says
/// `i16` passes; one that disagrees with another of the same tree is refused here.
pub(super) fn check_temps_pass_through(
    sig: &CallableSig,
    env: &ObjectEnv,
    span: Span,
    form: &str,
) -> Result<()> {
    check_temps_width(sig, env, span, form)?;
    for p in &sig.params {
        if !takes_any_word(&p.ty) {
            return Err(Error::at(
                span,
                format!(
                    "{form} cannot pass the temps to {}: its parameter '{}' is a '{}', which not every word is (pass the arguments by name)",
                    sig.display,
                    p.name,
                    env.display_value_type(&p.ty)
                ),
            ));
        }
    }
    check_other_declarations(sig, env, span, form)
}

/// Refuses a pass-through of the temps to a tree another declaration of which gives a
/// parameter a type not every word is: the call leaves that word as the caller's temp.
pub(super) fn check_other_declarations(
    sig: &CallableSig,
    env: &ObjectEnv,
    span: Span,
    form: &str,
) -> Result<()> {
    if let Some((other, param, ty)) = env.other_declaration_refusing_any_word(sig) {
        return Err(Error::at(
            span,
            format!(
                "{form} cannot pass the temps to {}: '{other}' declares the same tree {} with parameter '{param}' a '{ty}', which not every word is (pass the arguments by name)",
                sig.display, sig.id
            ),
        ));
    }
    Ok(())
}
