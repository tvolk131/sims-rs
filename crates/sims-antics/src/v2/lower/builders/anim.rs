//! The `Anim` builder and its play loop.

use super::*;

/// The `.air` local an `Anim` with `.ignore_events()` stores its events in: one word per tree,
/// declared after every other local, which nothing reads.
pub(in crate::v2::lower) const ANIM_EVENT_SCRATCH: &str = "__anim_events";

/// The test of the step loop `for binding in chain { .. }` is: `!chain.step(&mut binding)`, or
/// `!chain.step()` for `for _ in chain`.
pub(crate) fn anim_step_cond(chain: &V2Expr, binding: &str, span: Span) -> V2Expr {
    let args = if binding == "_" || chain_has_modifier(chain, "event_param") {
        Vec::new()
    } else {
        vec![CallArg {
            span,
            value: V2Expr::MutRef {
                span,
                inner: Box::new(V2Expr::Ident(span, binding.to_owned())),
            },
        }]
    };
    V2Expr::Unary {
        span,
        op: V2UnaryOp::Not,
        inner: Box::new(V2Expr::MethodCall {
            span,
            receiver: Box::new(chain.clone()),
            method: "step".to_owned(),
            type_args: Vec::new(),
            args,
        }),
    }
}

/// Whether the animation chain `Anim::new(a).m(b)..` has the modifier `.name(..)`.
pub(crate) fn chain_has_modifier(chain: &V2Expr, name: &str) -> bool {
    match chain {
        V2Expr::MethodCall {
            receiver, method, ..
        } => method == name || chain_has_modifier(receiver, name),
        _ => false,
    }
}

/// Whether an argument of `chain` (`Anim::new(a).m(b)..`) names `name`; the constructor's
/// and the modifiers' own names do not count.
fn chain_args_mention(chain: &V2Expr, name: &str) -> bool {
    let mentions = |args: &[CallArg]| {
        args.iter()
            .any(|a| crate::v2::lower::trees::expr_mentions_ident(&a.value, name))
    };
    match chain {
        V2Expr::MethodCall { receiver, args, .. } => {
            mentions(args) || chain_args_mention(receiver, name)
        }
        V2Expr::Call { args, .. } => mentions(args),
        other => crate::v2::lower::trees::expr_mentions_ident(other, name),
    }
}

impl<'a> TreeLowerer<'a> {
    /// `for binding in chain { body }` over an animation's events: the step loop
    /// `{ let binding: i16; while !chain.step(&mut binding) { body } }`, whose binding the body
    /// only reads (`for _ in chain` stores no event: `while !chain.step() { body }`).
    pub(in crate::v2::lower) fn lower_anim_for(
        &mut self,
        span: Span,
        binding: &str,
        chain: &V2Expr,
        body: &[V2Stmt],
        label: Option<&String>,
    ) -> Result<()> {
        // The chain is the loop's iterator: its arguments are read in the scope around the
        // loop, where the step loop's own `binding` (declared first) is not yet bound. An
        // argument naming an outer local reads it through a hidden alias; one naming a `const`
        // item reads its value.
        let resolved;
        let chain = if binding != "_" && chain_args_mention(chain, binding) {
            let outer = if let Some(local) = self.lookup_var(binding).cloned() {
                let alias = format!("0anim_{binding}_{}_{}", span.line, span.column);
                self.bind_var(alias.clone(), local);
                Some(V2Expr::Ident(chain.span(), alias))
            } else {
                self.const_item(binding)
                    .map(|v| V2Expr::Int(chain.span(), v))
            };
            match outer {
                Some(to) => {
                    resolved = crate::v2::specialize::subst_ident(chain, binding, to);
                    &resolved
                }
                None => {
                    return Err(Error::at(
                        chain.span(),
                        format!(
                            "the animation's arguments name its own event '{binding}', which is no local or constant around the loop"
                        ),
                    ));
                }
            }
        } else {
            chain
        };
        let cond = anim_step_cond(chain, binding, span);
        let V2Expr::Unary { inner: step, .. } = &cond else {
            unreachable!()
        };
        let Some(parts) = self.extract_unshadowed_builder(step) else {
            return Err(Error::at(
                chain.span(),
                "an animation's events are 'for event in Anim::new(clip)[.table(t)][.flags(f)][.events(n)] { .. }'",
            ));
        };
        if parts.noun != "Anim"
            || parts
                .modifiers
                .iter()
                .any(|(m, ..)| *m == "step" || *m == "play")
        {
            return Err(Error::at(
                chain.span(),
                "an animation's events are 'for event in Anim::new(clip)[.table(t)][.flags(f)][.events(n)] { .. }': the loop steps it",
            ));
        }
        // `.event_param()`: the events go to the tree's first argument word, which `binding`
        // names (read-only) inside the loop; no local is declared for it.
        if parts.modifiers.iter().any(|(m, ..)| *m == "event_param") {
            if let Some(label) = label {
                return Err(Error::at(
                    span,
                    format!(
                        "a loop over '.event_param()' events takes no label ('{label}): its events are its handler's"
                    ),
                ));
            }
            if let Some(&(m, _, _, mspan)) = parts
                .modifiers
                .iter()
                .find(|(m, ..)| matches!(*m, "ignore_events" | "event_local"))
            {
                return Err(Error::at(
                    mspan,
                    format!("'.{m}()' and '.event_param()' both say where the events go: keep one"),
                ));
            }
            if binding != "_" && self.stmts_write_ident_unshadowed(body, binding)? {
                return Err(Error::at(
                    span,
                    format!("the animation event '{binding}' is read-only"),
                ));
            }
            let event = (binding != "_").then_some(binding);
            return self.lower_anim_play_loop(&parts, None, event, body);
        }
        if binding == "_"
            && !parts
                .modifiers
                .iter()
                .any(|(m, ..)| matches!(*m, "ignore_events" | "event_local"))
        {
            return Err(Error::at(
                chain.span(),
                "'for _ in Anim::..' needs '.ignore_events()', '.event_local(slot)', or '.event_param()' (the events go to the tree's first argument word)",
            ));
        }
        if binding != "_" {
            if let Some(&(m, _, _, mspan)) = parts
                .modifiers
                .iter()
                .find(|(m, ..)| matches!(*m, "ignore_events" | "event_local"))
            {
                return Err(Error::at(
                    mspan,
                    format!(
                        "'.{m}()' leaves the events unbound: write 'for _ in ..' (or leave '.{m}()' out to bind each event)"
                    ),
                ));
            }
            if self.stmts_write_ident_unshadowed(body, binding)? {
                return Err(Error::at(
                    span,
                    format!("the animation event '{binding}' is read-only"),
                ));
            }
        }
        let mut stmts = Vec::with_capacity(2);
        if binding != "_" {
            stmts.push(V2Stmt::LetUninit {
                span,
                name: binding.to_owned(),
                ty: V2Type::I16,
                slot: None,
                param: None,
                temp: None,
                // Each pass of the loop writes the event.
                is_mut: true,
            });
        }
        stmts.push(V2Stmt::While {
            span,
            cond,
            cancel_on_abort: false,
            body: body.to_vec(),
            label: label.cloned(),
        });
        self.lower_block(&stmts)
    }

    // -------------------------------------------------------------------------
    // 1. Anim
    // -------------------------------------------------------------------------

    pub(super) fn format_anim_builder(
        &mut self,
        chain: &BuilderChain<'_>,
        out_arg: Option<&CallArg>,
    ) -> Result<(Call, Option<String>)> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Anim::new()")?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Anim constructor 'Anim::{}()' (expected 'Anim::new(clip)')",
                    chain.ctor
                ),
            ));
        }
        let [clip_arg] = expect_arity(chain.ctor_args, 1, chain.ctor_span, "Anim::new(clip)")?
        else {
            unreachable!()
        };
        let clip = self.eval_builtin_int(&clip_arg.value, "Anim clip", 0, 65535)?;
        let mut table_arg: Option<&CallArg> = None;
        let mut flags_arg: Option<&CallArg> = None;
        let mut events_arg: Option<&CallArg> = None;
        let mut event_local_arg: Option<&CallArg> = None;
        let mut ignore_events: Option<Span> = None;
        let mut event_param: Option<Span> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Anim::{m}()"))?;
            match m {
                "table" => {
                    let [a] = expect_arity(args, 1, mspan, "Anim::table(t)")? else {
                        unreachable!()
                    };
                    set_once(&mut table_arg, a, mspan, "Anim", "table")?;
                }
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "Anim::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "Anim", "flags")?;
                }
                "events" => {
                    let [a] = expect_arity(args, 1, mspan, "Anim::events(n)")? else {
                        unreachable!()
                    };
                    set_once(&mut events_arg, a, mspan, "Anim", "events")?;
                }
                "event_local" => {
                    let [a] = expect_arity(args, 1, mspan, "Anim::event_local(slot)")? else {
                        unreachable!()
                    };
                    set_once(&mut event_local_arg, a, mspan, "Anim", "event_local")?;
                }
                "ignore_events" => {
                    expect_arity(args, 0, mspan, "Anim::ignore_events()")?;
                    if ignore_events.replace(mspan).is_some() {
                        return Err(Error::at(mspan, "Anim: '.ignore_events()' is given twice"));
                    }
                }
                "event_param" => {
                    expect_arity(args, 0, mspan, "Anim::event_param()")?;
                    if event_param.replace(mspan).is_some() {
                        return Err(Error::at(mspan, "Anim: '.event_param()' is given twice"));
                    }
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Anim modifier '.{other}()' (expected '.table()', '.flags()', '.events()', '.event_local()', '.event_param()', or '.ignore_events()')"
                        ),
                    ));
                }
            }
        }
        if let Some(span) = event_param
            && (out_arg.is_some() || event_local_arg.is_some() || ignore_events.is_some())
        {
            return Err(Error::at(
                span,
                "Anim: '.event_param()' sends the events to the tree's first argument word: it takes no '&mut var' output, '.event_local()' or '.ignore_events()'",
            ));
        }
        let table = match table_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Anim table", 0, 255)?,
            None => 0,
        };
        let mut flags = match flags_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Anim flags", 0, 255)?,
            None => 0,
        };
        let events = match events_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Anim events", -128, 127)?,
            None => 0,
        };
        if let Some(span) = ignore_events {
            if out_arg.is_some() || event_local_arg.is_some() {
                return Err(Error::at(
                    span,
                    "Anim: '.ignore_events()' drops the events: it takes no '&mut var' output or '.event_local()'",
                ));
            }
            if flags & 0x20 != 0 {
                return Err(Error::at(
                    span,
                    "Anim: '.ignore_events()' sets flag 0x20 itself; leave it out of '.flags()'",
                ));
            }
            self.event_scratch = true;
            flags |= 0x20;
            let call = animate(clip, table, flags, events).key("local", ANIM_EVENT_SCRATCH);
            return Ok((call, None));
        }
        if let Some(a) = event_local_arg {
            if let Some(out) = out_arg {
                return Err(Error::at(
                    out.span,
                    "Anim takes either '.event_local(slot)' or an '&mut var' output, not both",
                ));
            }
            let slot = self.eval_builtin_int(&a.value, "Anim event_local", 0, 255)?;
            let Some(locals) = self.frame_locals else {
                return Err(Error::at(
                    a.span,
                    "Anim::event_local() needs the tree's frame size: add #[frame(locals = K)] with K <= the slot",
                ));
            };
            if slot < i64::from(locals) {
                return Err(Error::at(
                    a.span,
                    format!(
                        "Anim::event_local({slot}) is inside the frame (#[frame(locals = {locals})]); pass '&mut var' to .play()/.step() instead"
                    ),
                ));
            }
            let slot = slot as u8;
            self.event_local.get_or_insert((a.span, slot));
            flags |= 0x20;
            let [c0, c1] = (clip as u16).to_le_bytes();
            let bytes = [c0, c1, slot, 0, table as u8, flags as u8, events as u8, 0];
            let call = Call::op(0x002c, bytes.map(|b| Opnd::hex(b, 2)));
            return Ok((call, None));
        }
        let local = match out_arg {
            Some(a) => {
                let inner = require_mut_ref(a, "Anim event local")?;
                flags |= 0x20;
                let local = self.builtin_local_arg_typed(inner, "Anim event local", false)?;
                // The animation stores its events there.
                self.forget_saved_self(&local);
                Some(local)
            }
            None if flags & 0x20 != 0 => {
                let fspan = flags_arg.map_or(chain.terminal_span, |a| a.span);
                return Err(Error::at(
                    fspan,
                    "Anim flags 0x20 store events in a local; pass '&mut var' to .play()/.step() instead",
                ));
            }
            None => None,
        };
        let mut call = animate(clip, table, flags, events);
        if let Some(l) = &local {
            call = call.key("local", l);
        }
        Ok((call, local))
    }

    pub(super) fn lower_anim_play_loop(
        &mut self,
        chain: &BuilderChain<'_>,
        out_arg: Option<&CallArg>,
        event: Option<&str>,
        body: &[V2Stmt],
    ) -> Result<()> {
        self.note_loop_raw_cursor(None, body);
        if let Some(name) = event
            && self.stmts_write_ident_unshadowed(body, name)?
        {
            return Err(Error::at(
                chain.terminal_span,
                format!("the animation event '{name}' is read-only"),
            ));
        }
        if let Some(&(_, _, _, span)) = chain
            .modifiers
            .iter()
            .find(|(m, _, _, _)| *m == "event_local")
            && (event.is_some() || !body.is_empty())
        {
            return Err(Error::at(
                span,
                "Anim::event_local() leaves events unbound: it cannot be used with an event loop",
            ));
        }
        if let Some(&(_, _, _, span)) = chain
            .modifiers
            .iter()
            .find(|(m, _, _, _)| *m == "ignore_events")
            && event.is_some()
        {
            return Err(Error::at(
                span,
                "Anim::ignore_events() drops the events: it cannot be used with an event loop",
            ));
        }
        let (prim, local) = self.format_anim_builder(chain, out_arg)?;
        let before_loop_stack_self = self.stack_obj_may_be_self;
        let before_loop_cursor_moved = self.cursor_moved_here;
        self.open_while(None, mir::Cond::negate(prim));
        self.push_scope(ScopeFrame {
            cleanups: Vec::new(),
            is_loop_body: true,
            is_fn_root: false,
            is_air_while: true,
            owner_glue_id: self.current_glue_id,
            cancel_flag: None,
            restore_stack_on_break: false,
            continue_step: None,
            is_handler: true,
            ..ScopeFrame::block()
        });
        if let Some(name) = event {
            let binding = match &local {
                Some(air_name) => Binding::Local {
                    air_name: air_name.clone(),
                    ty: ValueType::I16,
                },
                None => Binding::BhavParam {
                    index: 0,
                    ty: ValueType::I16,
                    mutable: false,
                },
            };
            self.bind_var(name.to_owned(), binding);
        }
        let prev_next = self.next_ignores_last_result;
        self.next_ignores_last_result = false;
        let res = self.lower_stmts(body);
        self.next_ignores_last_result = prev_next;
        let jump_frame = self
            .cleanup_scopes
            .last()
            .expect("anim handler scope balanced");
        let break_stack_self = jump_frame.break_stack_obj_may_be_self;
        let break_cursor_moved = jump_frame.break_cursor_moved_here;
        let cont_stack_self = jump_frame.continue_stack_obj_may_be_self;
        let cont_cursor_moved = jump_frame.continue_cursor_moved_here;
        let pop_res = self.pop_scope_and_run_cleanups();
        self.close();
        res.and(pop_res)?;
        // An animation may complete with zero events (skipping the handler), exit via `break`,
        // or re-enter on a later event via fallthrough or `continue`. Join both backedge and exit
        // cursor facts, and recheck the handler if the backedge widened cursor state.
        let body_falls_through = !self.stmts_always_leave(body);
        let backedge_stack_self = before_loop_stack_self
            || (body_falls_through && self.stack_obj_may_be_self)
            || cont_stack_self;
        let backedge_cursor_moved = before_loop_cursor_moved
            || (body_falls_through && self.cursor_moved_here)
            || cont_cursor_moved;
        let mut exit_stack_self = backedge_stack_self || break_stack_self;
        let mut exit_cursor_moved = backedge_cursor_moved || break_cursor_moved;
        if self.checking_dead == 0
            && ((!before_loop_stack_self && backedge_stack_self)
                || (!before_loop_cursor_moved && backedge_cursor_moved))
        {
            self.stack_obj_may_be_self = backedge_stack_self;
            self.cursor_moved_here = backedge_cursor_moved;
            self.check_loop_recheck(|this| {
                this.push_scope(ScopeFrame {
                    cleanups: Vec::new(),
                    is_loop_body: true,
                    is_fn_root: false,
                    is_air_while: true,
                    owner_glue_id: this.current_glue_id,
                    cancel_flag: None,
                    restore_stack_on_break: false,
                    continue_step: None,
                    is_handler: true,
                    ..ScopeFrame::block()
                });
                if let Some(name) = event {
                    let binding = match &local {
                        Some(air_name) => Binding::Local {
                            air_name: air_name.clone(),
                            ty: ValueType::I16,
                        },
                        None => Binding::BhavParam {
                            index: 0,
                            ty: ValueType::I16,
                            mutable: false,
                        },
                    };
                    this.bind_var(name.to_owned(), binding);
                }
                let r_body = this.lower_stmts(body);
                let recheck_jf = this.cleanup_scopes.last().expect("anim recheck scope");
                exit_stack_self |= recheck_jf.break_stack_obj_may_be_self;
                exit_cursor_moved |= recheck_jf.break_cursor_moved_here;
                let r_pop = this.pop_scope_and_run_cleanups();
                r_body.and(r_pop)
            })?;
        }
        self.stack_obj_may_be_self = exit_stack_self;
        self.cursor_moved_here = exit_cursor_moved;
        self.emit_inline_fn_return_propagation(None)?;
        self.emit_cancel_propagation(None)?;
        Ok(())
    }
}

/// `animate(clip: .., table: .., flags: 0x.., events: ..)`, without its event local.
fn animate(clip: i64, table: i64, flags: i64, events: i64) -> Call {
    Call::new("animate")
        .key("clip", clip)
        .key("table", table)
        .key("flags", Opnd::hex(flags as u64, 2))
        .key("events", events)
}
