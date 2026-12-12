//! Calls to user callables (trees, functions with an ABI): resolution, argument preparation,
//! statement/value calls and value returns.

use super::*;

/// The highest packed BCON address `bcon[A]` names: global table 191, entry 127.
const MAX_BCON_ADDRESS: i64 = (191 << 7) | 127;

impl<'a> TreeLowerer<'a> {
    /// Whether a receiverless user `fn`, `#[bhav] fn`, or `extern` answers to a bare `callee`
    /// call (it then wins over a builtin of the same name). Methods with `&self`/`&mut self`
    /// are called as `self.<name>(...)` and do not shadow bare builtin calls.
    pub(super) fn user_callable_named(&self, callee: &V2Expr, span: Span) -> Result<bool> {
        match callee {
            V2Expr::Ident(_, name) => {
                if self.in_object_scope
                    && let Some(sig) = self.env.trees.get(name)
                {
                    return Ok(sig.receiver == SelfReceiver::None || self.inherit_tree);
                }
                if let Some((_, decl, _)) =
                    self.env
                        .lookup_fn(&self.owner_module, name, self.in_object_scope)
                {
                    return Ok(decl.receiver == SelfReceiver::None);
                }
                Ok(false)
            }
            _ => Ok(self.resolve_callable(callee, span)?.is_some()),
        }
    }

    /// Resolves `self.<method>(...)` against object `#[bhav] fn`s and lifecycle hooks
    /// (`init`, `run`, `load`, `reset`, `cleanup`).
    pub(super) fn resolve_self_callable(
        &self,
        method: &str,
        span: Span,
    ) -> Result<Option<CallableSig>> {
        if !self.in_object_scope {
            self.check_self_readable("self", span)?;
            return Ok(None);
        }
        if let Some(sig) = self.env.trees.get(method) {
            self.check_receiver_call(method, sig.receiver, true, span)?;
            return Ok(Some(sig.clone()));
        }
        if method == "main"
            && self
                .env
                .lookup_fn(&self.owner_module, method, self.in_object_scope)
                .is_none()
        {
            return Err(Error::at(
                span,
                "lifecycle hook 'main' was renamed to 'run': call 'self.run()' instead of 'self.main()'",
            ));
        }
        if let Some(entry) = self.env.lifecycle_trees.get(method) {
            return match entry {
                Ok(sig) => {
                    self.check_receiver_call(method, sig.receiver, true, span)?;
                    Ok(Some(sig.clone()))
                }
                Err(refusal) => Err(Error::at(span, refusal.clone())),
            };
        }
        if matches!(method, "init" | "run" | "load" | "reset" | "cleanup")
            && self
                .env
                .lookup_fn(&self.owner_module, method, self.in_object_scope)
                .is_none()
        {
            return Err(Error::at(
                span,
                format!(
                    "'self.{method}()' calls the object's 'impl Object {{ fn {method}(...) }}' hook, and it declares none"
                ),
            ));
        }
        Ok(None)
    }

    /// Resolves `receiver.<method>(...)` against object `#[bhav] fn`s and lifecycle hooks.
    /// Returns `(sig, wrap_self_cursor)`:
    /// - `self.<method>(...)`: resolves private trees & lifecycle hooks. In a `SimOnObject` caller:
    ///   - Before `stack_obj` moves (`!cursor_moved_here`), calls directly with `wrap = false` (no
    ///     extra cursor nodes).
    ///   - After `stack_obj` moves in an explicit-cursor tree (`explicit_stack_obj == true`, where
    ///     `self.<field>` also routes through `__self_obj`), sets `wrap = true` so `self` is
    ///     preserved uniformly.
    ///   - After `stack_obj` moves in a tree without an explicit cursor (`!explicit_stack_obj`,
    ///     where `self.<field>` follows `stack_obj`), refuses `self.<method>(...)` with a diagnostic
    ///     pointing to `stack_obj.<method>(...)` or `stack_obj = self;`.
    /// - `stack_obj.<method>(sim, ...)`: in a `SimOnObject` tree, calls a `SimOnObject` `#[bhav] fn`
    ///   directly on the current `stack_obj` cursor (`wrap_self_cursor = false`), enforcing `&self`
    ///   mutability if `stack_obj` may still alias `self`.
    pub(super) fn resolve_method_callable(
        &self,
        receiver: &V2Expr,
        method: &str,
        span: Span,
    ) -> Result<Option<(CallableSig, bool)>> {
        if self.is_self_receiver_expr(receiver) {
            let Some(sig) = self.resolve_self_callable(method, span)? else {
                return Ok(None);
            };
            let wrap = if sig.context == CallContext::SimOnObject
                && matches!(self.tree_ctx, TreeContext::SimOnObject { .. })
                && self.cursor_moved_here
            {
                if self.explicit_stack_obj {
                    true
                } else {
                    return Err(Error::at(
                        span,
                        format!(
                            "cannot call 'self.{method}(...)' after 'stack_obj' moved: in a Sim tree without an explicit cursor, 'self' follows 'stack_obj' — write 'stack_obj.{method}(...)' to call on the moved object, or restore 'stack_obj = self;' first"
                        ),
                    ));
                }
            } else {
                false
            };
            return Ok(Some((sig, wrap)));
        }
        if self.is_stack_obj_receiver_expr(receiver)
            && self.in_object_scope
            && !self.inherit_tree
            && matches!(self.tree_ctx, TreeContext::SimOnObject { .. })
            && let Some(sig) = self.env.trees.get(method)
            && sig.context == CallContext::SimOnObject
        {
            if self.stack_obj_may_be_self && sig.receiver == SelfReceiver::MutRef {
                self.check_self_mutable_alias(
                    span,
                    &format!("call '&mut self' method '{method}' via 'stack_obj'"),
                )?;
            }
            return Ok(Some((sig.clone(), false)));
        }
        Ok(None)
    }

    pub(super) fn resolve_callable(
        &self,
        callee: &V2Expr,
        span: Span,
    ) -> Result<Option<CallableSig>> {
        match callee {
            V2Expr::Ident(_, name) => {
                if self.in_object_scope
                    && let Some(sig) = self.env.trees.get(name)
                {
                    // Methods with `&self`/`&mut self` are called via `self.<name>(...)` and
                    // leave bare `std::prelude` verbs (`animate`, `route_to`, `snap`) reachable.
                    if !self.inherit_tree
                        && sig.receiver != SelfReceiver::None
                        && self
                            .env
                            .lookup_fn(&self.owner_module, name, self.in_object_scope)
                            .is_some_and(|(m, decl, local)| {
                                !local && m == "std::prelude" && decl.receiver == SelfReceiver::None
                            })
                    {
                        return Ok(None);
                    }
                    self.check_receiver_call(name, sig.receiver, false, span)?;
                    return Ok(Some(sig.clone()));
                }
                // Bare lifecycle calls `init()`, `main()`, `run()` are removed in favor of
                // `self.init()` / `self.run()`.
                if self.in_object_scope
                    && matches!(name.as_str(), "init" | "main" | "run")
                    && self
                        .env
                        .lookup_fn(&self.owner_module, name, self.in_object_scope)
                        .is_none()
                {
                    if name == "main" {
                        return Err(Error::at(
                            span,
                            "bare 'main()' was removed: call 'self.run()' to invoke the object's 'impl Object { fn run(...) }' hook",
                        ));
                    }
                    if self.env.lifecycle_trees.contains_key(name.as_str()) {
                        return Err(Error::at(
                            span,
                            format!(
                                "lifecycle hook '{name}' takes a receiver: call it as 'self.{name}()'"
                            ),
                        ));
                    }
                    return Err(Error::at(
                        span,
                        format!(
                            "'{name}()' must be called as 'self.{name}()', and this object declares no 'impl Object {{ fn {name}(...) }}' hook"
                        ),
                    ));
                }
                Ok(None)
            }
            V2Expr::Path(_, segs) if segs.len() == 2 => {
                if segs[0] == "Self" && self.in_object_scope {
                    if let Some(sig) = self.env.trees.get(&segs[1]) {
                        if !self.inherit_tree && sig.receiver != SelfReceiver::None {
                            return Err(Error::at(
                                span,
                                format!(
                                    "method '{}' takes '{}': call it as 'self.{}(...)'",
                                    segs[1],
                                    sig.receiver.as_str(),
                                    segs[1]
                                ),
                            ));
                        }
                        return Ok(Some(sig.clone()));
                    }
                    return Err(Error::at(
                        span,
                        format!("'Self' has no '#[bhav] fn {}'", segs[1]),
                    ));
                }
                self.env.extern_callable_sig(
                    &self.owner_module,
                    self.in_object_scope,
                    &segs[0],
                    &segs[1],
                    span,
                )
            }
            _ => Ok(None),
        }
    }

    /// `args` past the callee's context arguments (v3 Stage 1), which come first (after the
    /// Sim) and name the caller's context as written: `me` (or, in a Sim tree, its Sim) for
    /// `me: &Actor`, and `lot` / `world` / `neighborhood` / `advert` for the others. They take
    /// no frame word; whether the caller may pass them is [`capabilities`]' check.
    ///
    /// [`capabilities`]: super::capabilities
    fn strip_context_args<'c>(
        &self,
        sig: &CallableSig,
        args: &'c [CallArg],
        span: Span,
    ) -> Result<&'c [CallArg]> {
        let k = sig.ctx.contexts.len();
        if k == 0 {
            return Ok(args);
        }
        let names = || {
            sig.ctx
                .contexts
                .iter()
                .map(|c| c.cap.param_name())
                .collect::<Vec<_>>()
                .join(", ")
        };
        if args.len() < k {
            return Err(Error::at(
                span,
                format!(
                    "{} takes its context arguments first: pass '{}'",
                    sig.display,
                    names()
                ),
            ));
        }
        for (cp, a) in sig.ctx.contexts.iter().zip(args) {
            let want = cp.cap.param_name();
            let ok = match &a.value {
                V2Expr::Ident(_, n) if cp.cap == Capability::Actor => {
                    self.is_frame_me(n) || self.is_sim_ident(n)
                }
                V2Expr::Ident(_, n) => n == want && self.lookup_var(n).is_none(),
                _ => false,
            };
            if !ok {
                return Err(Error::at(
                    a.span,
                    format!(
                        "{} takes the caller's '{want}' here (its context arguments come first: '{}')",
                        sig.display,
                        names()
                    ),
                ));
            }
        }
        Ok(&args[k..])
    }

    /// Evaluates call arguments, writes `#[temp(N)]` / `call(temps)` operands, and returns the
    /// `.air` call text (`call ID`, `call ID(1, 2)`, or `call ID(temps)`).
    pub(super) fn prepare_callable_call(
        &mut self,
        sig: &CallableSig,
        args: &[CallArg],
        span: Span,
    ) -> Result<String> {
        let mut args = args;
        match sig.context {
            CallContext::SimOnObject => {
                if !self.inherit_tree && !matches!(self.tree_ctx, TreeContext::SimOnObject { .. }) {
                    return Err(Error::at(
                        span,
                        format!(
                            "{} runs in the Sim-on-object context and can only be called from interactions or other Sim trees",
                            sig.display
                        ),
                    ));
                }
                // A functional's runner is whoever runs it: `run_functional` and Find Best Object
                // run its action and guard on whichever object asks, so its `sim` binding may be
                // an object, and a Sim tree would run with the object as its Sim. (The same rule
                // refuses reaching a Sim tree through a `context = inherit` tree.)
                if self.object_reachable && !self.inherit_tree {
                    return Err(Error::at(
                        span,
                        format!(
                            "{} runs in the Sim-on-object context, and a functional's action or guard may run on an object ('run_functional' and Find Best Object run it on whichever object asks), so it cannot call a Sim tree",
                            sig.display
                        ),
                    ));
                }
                // In an inherit tree the Sim is the runner, `me`, in both passes.
                let first_is_sim = args.first().is_some_and(|a| {
                    matches!(&a.value, V2Expr::Ident(_, n) if if self.inherit_tree {
                        self.is_frame_me(n)
                    } else {
                        self.is_sim_ident(n)
                    })
                });
                if !first_is_sim {
                    return Err(Error::at(
                        span,
                        if self.inherit_tree {
                            format!(
                                "{} expects 'me' (the runner its caller passes) as its first argument",
                                sig.display
                            )
                        } else {
                            format!(
                                "{} expects the Sim handle as its first argument",
                                sig.display
                            )
                        },
                    ));
                }
                // Discarded code emits no call.
                if self.checking_discarded == 0 {
                    let mut facts = self.env.inherit_calls.borrow_mut();
                    let facts = Rc::make_mut(&mut facts);
                    if self.inherit_tree {
                        if let Some(caller) = &self.tree_display {
                            facts.calls_sim.entry(caller.clone()).or_insert(span);
                        }
                        if sig.receiver == SelfReceiver::MutRef && self.stack_obj_may_be_self {
                            self.inherit_mutates_stack_obj = true;
                        }
                    } else {
                        // A Sim tree reaching a Sim-only inherit tree passes the restriction on.
                        facts.edges.push((
                            self.tree_display.clone(),
                            self.object_reachable,
                            sig.display.clone(),
                            false,
                            span,
                        ));
                    }
                }
                args = &args[1..];
            }
            CallContext::ObjectSelf if !matches!(self.tree_ctx, TreeContext::ObjectSelf) => {
                return Err(Error::at(
                    span,
                    format!(
                        "{} runs in the object's own context (it has no Sim parameter) and can only be called from 'impl Object' hooks (init/run/load/reset/cleanup) or other object trees",
                        sig.display
                    ),
                ));
            }
            CallContext::Inherit if self.checking_discarded == 0 => {
                let named =
                    self.inherit_tree || matches!(self.tree_ctx, TreeContext::SimOnObject { .. });
                let caller = named.then(|| self.tree_display.clone()).flatten();
                let from_object = self.object_reachable
                    || (!self.inherit_tree && matches!(self.tree_ctx, TreeContext::ObjectSelf));
                let mut facts = self.env.inherit_calls.borrow_mut();
                let facts = Rc::make_mut(&mut facts);
                facts
                    .edges
                    .push((caller.clone(), from_object, sig.display.clone(), true, span));
                if self.inherit_tree {
                    if let Some(c) = caller {
                        facts.inherit_edges.push((c, sig.display.clone()));
                    }
                } else if self.readonly_self_context || self.self_receiver == SelfReceiver::Ref {
                    let label = if self.current_fn_label.is_empty() {
                        "method".to_owned()
                    } else {
                        self.current_fn_label.clone()
                    };
                    match self.tree_ctx {
                        TreeContext::ObjectSelf => {
                            facts
                                .ro_object_calls
                                .push((label.clone(), sig.display.clone(), span));
                            if self.stack_obj_may_be_self {
                                facts.ro_sim_calls.push((label, sig.display.clone(), span));
                            }
                        }
                        TreeContext::SimOnObject { .. } if self.stack_obj_may_be_self => {
                            facts.ro_sim_calls.push((label, sig.display.clone(), span));
                        }
                        TreeContext::SimOnObject { .. } => {}
                    }
                }
            }
            CallContext::Inherit | CallContext::ObjectSelf | CallContext::Extern => {}
        }
        // Externs describe the contexts the engine already supplies to a library call.
        if sig.context != CallContext::Extern {
            args = self.strip_context_args(sig, args, span)?;
        }

        // `call_with_temps!(f(..))` (see `crate::v2::temp_args::CALL_WITH_TEMPS`): the call
        // names its Sim, contexts and `#[stack_obj]` cursor (the cursor desugar took that one
        // out) and either no argument word or every one of them; its pass-through is
        // `f(temps)`'s, checks and node alike. A named word already in its own temp (`temp[i]`,
        // or a `#[temp(i)]` binding) stores nothing; any other is stored to its temp, in
        // parameter order, before the call (v3.4 Wave 10D-1).
        if let Some(last) = args.last()
            && is_with_temps(&last.value)
        {
            let words = &args[..args.len() - 1];
            if let Some(extra) = words.iter().find(|a| {
                is_with_temps(&a.value) || is_staged(&a.value) || self.names_temps_word(&a.value)
            }) {
                return Err(Error::at(
                    extra.span,
                    "'call_with_temps!(..)' already passes the caller's temps: drop the call's 'temps' argument",
                ));
            }
            if words.is_empty() {
                check_temps_pass_through(sig, self.env, span, "'call_with_temps!(..)'")?;
            } else {
                // Each named word is checked against its parameter, as a call's argument is.
                // Another declaration of the tree may read more words, which the call leaves as
                // the caller's temps: those must take any word, as for the argless form.
                self.stage_with_temps_words(sig, words, span)?;
                check_temps_width(sig, self.env, span, "'call_with_temps!(..)'")?;
                check_other_declarations(sig, self.env, span, "'call_with_temps!(..)'")?;
            }
            return Ok(format!("call {}(temps)", sig.id));
        }

        // The lifter's `f(temps)` (under `LiftSyntaxGuard` alone, see `crate::v2::temp_args`)
        // passes the caller's temps through as the arguments, whatever the callee's
        // parameters: the native `call ID(temps)` with nothing staged and no locals copied. The
        // callee reads its positional parameters from `temp[0]..` and each `#[temp(N)]` one from
        // `temp[N]`, as the caller left them. A binding or `const` named `temps` is an ordinary
        // argument instead. A user's file is refused the form (v3.2 Wave 6G-3).
        // `temps(v0, ..)` left its pass-through `temps` (see `crate::v2::temp_args`), which is
        // the call's only argument.
        if !crate::v2::temp_args::pass_through_allowed()
            && let Some(arg) = args.iter().find(|a| self.names_temps_word(&a.value))
        {
            return Err(crate::v2::temp_args::retired_pass_through(arg.span));
        }
        if args.len() > 1
            && let Some(arg) = args.iter().find(|a| is_staged(&a.value))
        {
            return Err(Error::at(
                arg.span,
                format!(
                    "'temps(..)' passes {}'s arguments in the temps, so it is its only argument (after any Sim or context argument)",
                    sig.display
                ),
            ));
        }
        if let [arg] = args
            && self.is_temps_pass_through(&arg.value)
        {
            check_temps_pass_through(sig, self.env, span, "'(temps)'")?;
            return Ok(format!("call {}(temps)", sig.id));
        }

        // Match positional arguments to parameters.
        let n = sig.params.len();
        if args.len() != n {
            return Err(Error::at(
                span,
                if args.len() > n {
                    format!(
                        "{} takes {n} argument(s), but {} were given",
                        sig.display,
                        args.len()
                    )
                } else {
                    format!(
                        "missing argument '{}' in call to {} (expected {n}, found {})",
                        sig.params[args.len()].name,
                        sig.display,
                        args.len()
                    )
                },
            ));
        }
        let values: Vec<&V2Expr> = args.iter().map(|a| &a.value).collect();
        let source_order: Vec<usize> = (0..n).collect();

        // Single-argument non-constant arithmetic chain, `if`, or `match` expression staged
        // directly into its destination `temp[dst]` with zero scratch locals (byte-identical to
        // `temp[dst] := ...; call ID(temps)`). Disabled under `copy_staging()` so observable node
        // layout / frame words keep the copying form.
        if n == 1 && !self.copy_staging() {
            let expr = values[0];
            let dst = match sig.params[0].slot {
                AbiParamSlot::Temp(t) => usize::from(t),
                AbiParamSlot::Positional => 0,
                AbiParamSlot::StackObj => {
                    unreachable!("cursor::desugar_file removes '#[stack_obj]' parameters")
                }
            };
            let dst_air = format!("temp[{dst}]");
            let staged_ty = if self.can_stage_arith_in_place(expr)
                && self
                    .try_const_i16_air_operand(expr)
                    .ok()
                    .flatten()
                    .is_none()
            {
                Some(self.lower_arith_into_dest(expr, &dst_air, false)?)
            } else if let V2Expr::If {
                span: ispan,
                cond,
                then_value,
                else_value,
            } = expr
            {
                Some(
                    self.lower_if_expr(
                        *ispan,
                        cond,
                        then_value,
                        else_value,
                        Some(&dst_air),
                        false,
                    )?
                    .1,
                )
            } else if let V2Expr::Match {
                span: mspan,
                scrutinee,
                arms,
            } = expr
            {
                Some(
                    self.lower_match_expr(*mspan, scrutinee, arms, Some(&dst_air), false)?
                        .1,
                )
            } else {
                None
            };
            if let Some(ty) = staged_ty {
                let pty = &sig.params[0].ty;
                if !types_compatible_for_assign(pty, &ty) {
                    return Err(Error::at(
                        expr.span(),
                        format!(
                            "argument '{}' of {} expects '{}', found '{}'",
                            sig.params[0].name,
                            sig.display,
                            self.env.display_value_type(pty),
                            self.env.display_value_type(&ty)
                        ),
                    ));
                }
                self.staged_in_place = true;
                return Ok(format!("call {}(temps)", sig.id));
            }
        }

        // Evaluate operands left to right in source order (named arguments may be reordered). An
        // operand is snapshotted into a fresh local when it reads a temp (about to be
        // overwritten), a later-evaluated argument may run code (calls, foreign reads) that could
        // change it, or it may fault. That is the copying form. A call whose every argument is a
        // bare `temp[k]` or a literal stages in place instead ([`Self::emit_temp_moves`]): no
        // operand can fault or run code, so each temp is read where it is stored.
        let in_place = !self.copy_staging() && values.iter().all(|v| self.stages_in_place(v));
        let mut operands: Vec<(String, Option<i16>)> = vec![(String::new(), None); n];
        for (k, &i) in source_order.iter().enumerate() {
            let expr = values[i];
            let (air, ty) = self.lower_value_expr(expr)?;
            let pty = &sig.params[i].ty;
            if !types_compatible_for_assign(pty, &ty) {
                return Err(Error::at(
                    expr.span(),
                    format!(
                        "argument '{}' of {} expects '{}', found '{}'",
                        sig.params[i].name,
                        sig.display,
                        self.env.display_value_type(pty),
                        self.env.display_value_type(&ty)
                    ),
                ));
            }
            let const_val = air.parse::<i16>().ok().or_else(|| {
                self.try_const_i16_air_operand(expr)
                    .ok()
                    .flatten()
                    .map(|(_, v)| v)
            });
            let later_impure = source_order[k + 1..]
                .iter()
                .any(|&j| !self.is_pure_single_operand(values[j]));
            // A runtime (`extern bcon`) read can fault on a missing chunk: read it now, in source
            // order, so a fault cannot follow a partial temp staging or an out-of-order read.
            let may_fault = air.starts_with("bcon[");
            let read_at_store = in_place && bare_temp(&air).is_some();
            operands[i] = if const_val.is_none()
                && ((reads_temps(&air) && !read_at_store) || later_impure || may_fault)
            {
                let snap = self.fresh("arg");
                self.emit_let(&snap, &air);
                (snap, None)
            } else {
                (air, const_val)
            };
        }

        let positional: Vec<usize> = (0..n)
            .filter(|&i| sig.params[i].slot == AbiParamSlot::Positional)
            .collect();
        let literals: Option<Vec<i16>> = if positional.len() <= 4 {
            positional.iter().map(|&i| operands[i].1).collect()
        } else {
            None
        };
        let literals = literals.filter(|l| !(l.len() == 4 && l.iter().all(|&v| v == -1)));
        let mut moves: Vec<(usize, String)> = Vec::with_capacity(n);
        for (i, p) in sig.params.iter().enumerate() {
            let dst = match p.slot {
                AbiParamSlot::Temp(t) => usize::from(t),
                AbiParamSlot::Positional if literals.is_some() => continue,
                AbiParamSlot::Positional => positional
                    .iter()
                    .position(|&x| x == i)
                    .expect("positional index"),
                AbiParamSlot::StackObj => {
                    unreachable!("cursor::desugar_file removes '#[stack_obj]' parameters")
                }
            };
            moves.push((dst, operands[i].0.clone()));
        }
        self.emit_temp_moves(moves, in_place);
        Ok(match literals {
            // An argless call is spelled `(temps)` (`[0xFF; 8]`), the authoring tools' encoding:
            // the callee sees the caller's temps as its arguments (the temps pass-through ABI).
            Some(l) if l.is_empty() => format!("call {}(temps)", sig.id),
            Some(l) => {
                // A callee frame wider than the call's four operand words reads the rest from
                // the instructions after the call, so the tree's layout must stay as lowered.
                // So must a call not proven narrow: a narrow declaration is listed only when no
                // other declaration of the id disagrees. Discarded code emits no call, so it
                // keeps nothing.
                match sig.frame_args {
                    Some(n) if n <= 4 && self.env.frame_is_narrow(sig.id) => {
                        self.narrow_callees.insert(sig.id);
                    }
                    _ if self.checking_discarded > 0 => {}
                    frame => {
                        self.keep_layout = true;
                        if self.wide_call.is_none() {
                            let why = match frame {
                                Some(n) if n <= 4 => {
                                    if sig.id >= 8192 && !self.env.library_declares(sig.id) {
                                        "a semi-global tree, whose library (and frame) depends \
                                         on the object that runs the call (its 'semi_global: \
                                         \"Name\";' link), and no 'extern \"Name\" mod' of that \
                                         library declares it"
                                            .to_owned()
                                    } else {
                                        "whose tree id another declaration gives a wider frame"
                                            .to_owned()
                                    }
                                }
                                frame => format!(
                                    "whose frame holds {} arguments",
                                    frame.map_or("an unknown number of".to_owned(), |n| n
                                        .to_string())
                                ),
                            };
                            self.wide_call = Some((span, format!("to {}, {why}", sig.display)));
                        }
                    }
                }
                let parts: Vec<String> = l.iter().map(i16::to_string).collect();
                format!("call {}({})", sig.id, parts.join(", "))
            }
            None => format!("call {}(temps)", sig.id),
        })
    }

    /// Refuses a `call_with_temps!(..)` in `stmt`'s own expressions (not its nested bodies,
    /// which are lowered as statements of their own) around anything but a call of a tree
    /// (`#[bhav]`, hook, interaction, functional) or of an `extern mod` fn: an inline helper's
    /// body is inlined with its arguments bound by value, and a builtin, builder or primitive
    /// takes its operands by value, so none has the temps to read.
    pub(super) fn check_with_temps_callees(&self, stmt: &V2Stmt) -> Result<()> {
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
    pub(super) fn is_temps_pass_through(&self, expr: &V2Expr) -> bool {
        is_staged(expr)
            || (crate::v2::temp_args::pass_through_allowed() && self.names_temps_word(expr))
    }

    /// Whether `expr` is the bare word `temps`, naming no binding, no `const` item and no
    /// object parameter.
    pub(super) fn names_temps_word(&self, expr: &V2Expr) -> bool {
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
    pub(super) fn copy_staging(&self) -> bool {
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
    pub(super) fn record_option_alias(&mut self, air_name: &str) {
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
    pub(super) fn can_stage_arith_in_place(&self, arg: &V2Expr) -> bool {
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
    pub(super) fn stages_in_place(&self, arg: &V2Expr) -> bool {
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
    fn stage_with_temps_words(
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
    pub(super) fn emit_temp_moves(&mut self, mut moves: Vec<(usize, String)>, in_place: bool) {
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
    pub(super) fn begin_self_cursor_call(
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
    pub(super) fn emit_try_fail_branch_restore(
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
    pub(super) fn option_try_returns_none(&self) -> bool {
        !self.inline_call_stack.is_empty()
            && self
                .active_inline_fn
                .as_ref()
                .is_some_and(|active| active.option_slot.is_some())
    }

    /// `return None;` from the innermost function, which returns `Option`: every cleanup on
    /// the way out runs, as for the written statement.
    pub(super) fn lower_none_return(&mut self, span: Span) -> Result<()> {
        self.lower_stmt(&V2Stmt::Return {
            span,
            value: Some(V2Expr::Ident(span, OPTION_NONE.to_owned())),
            bare_error: false,
        })
    }

    /// Lowers a callable used as a statement (`f(..);` or `f(..)?;`).
    pub(super) fn emit_callable_stmt(
        &mut self,
        sig: &CallableSig,
        args: &[CallArg],
        span: Span,
        is_try: bool,
    ) -> Result<()> {
        self.emit_callable_stmt_wrapped(sig, args, span, is_try, false)
    }

    pub(super) fn emit_callable_stmt_wrapped(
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
    pub(super) fn lower_callable_value(
        &mut self,
        sig: &CallableSig,
        args: &[CallArg],
        span: Span,
        is_try: bool,
        raw: bool,
    ) -> Result<(String, ValueType)> {
        self.lower_callable_value_wrapped(sig, args, span, is_try, raw, false)
    }

    pub(super) fn lower_callable_value_wrapped(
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

    pub(super) fn capture_temp(&mut self, temp: u8, raw: bool) -> String {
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
    pub(super) fn try_lower_callable_value_raw(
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
    pub(super) fn is_bcon_table_ref(&self, name: &str) -> bool {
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
    pub(super) fn bcon_field_ref(&self, expr: &V2Expr) -> Option<Result<(String, Option<i16>)>> {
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

    pub(super) fn lower_tuple_return(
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
    pub(super) fn lower_value_return(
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

/// Whether `e` is the pass-through marker `call_with_temps!(..)` left as the call's last
/// argument.
fn is_with_temps(e: &V2Expr) -> bool {
    crate::v2::temp_args::is_with_temps_marker(e)
}

/// Whether `e` is the pass-through `temps` a `temps(v0, ..)` form left.
fn is_staged(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == crate::v2::temp_args::STAGED)
}

/// Refuses a pass-through of the 8 temps to a callee whose frame reads more argument words.
fn check_temps_width(sig: &CallableSig, env: &ObjectEnv, span: Span, form: &str) -> Result<()> {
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
fn check_temps_pass_through(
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
fn check_other_declarations(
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
    pub(super) fn try_lower_arm_returns(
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
    pub(super) fn option_literal_in(&self, e: &V2Expr) -> Option<Span> {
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
