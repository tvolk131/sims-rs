//! Calls to user callables (trees, functions with an ABI): resolution, argument preparation,
//! statement/value calls and value returns.

use super::*;

mod emit;
mod staging;

use staging::{
    check_other_declarations, check_temps_pass_through, check_temps_width, is_staged, is_with_temps,
};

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
}
