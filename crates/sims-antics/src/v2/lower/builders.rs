//! Compile-time noun builders (`Anim`, `Route`, `Snap`, `GoToRelative`, `Rel`, `Dialog`,
//! `CreateObject`, `PlaySound`, `SetToNext`, `PushInteraction`, `RunTreeByName`, `Inventory`,
//! `Headline`, `SpecialEffect`, `ChangeSuit`, `FindLocation`, `Reach`, `Breakpoint`, `Distance`).
//!
//! Each builder parses as ordinary Rust method-chain syntax (`Noun::ctor(...).opt(...).verb(...)`)
//! and lowers directly to its exact single `.air` primitive with zero runtime overhead and zero
//! named call arguments.

use super::*;

/// Built-in compile-time noun builder type names.
pub(crate) const BUILDER_NOUNS: &[&str] = &[
    "Anim",
    "Route",
    "Snap",
    "GoToRelative",
    "Rel",
    "Dialog",
    "CreateObject",
    "PlaySound",
    "SetToNext",
    "PushInteraction",
    "RunTreeByName",
    "Inventory",
    "Headline",
    "SpecialEffect",
    "ChangeSuit",
    "FindLocation",
    "Reach",
    "Breakpoint",
    "Distance",
];

#[must_use]
pub(crate) fn is_builder_noun(name: &str) -> bool {
    BUILDER_NOUNS.contains(&name)
}

/// Unwrapped representation of a compile-time noun builder chain:
/// `Noun::ctor::<T>(ctor_args).mod1(a1)...terminal(terminal_args)`.
#[derive(Debug)]
pub(crate) struct BuilderChain<'e> {
    pub noun: &'e str,
    pub ctor: &'e str,
    pub ctor_span: Span,
    pub ctor_type_args: &'e [V2Type],
    pub ctor_args: &'e [CallArg],
    /// Modifier steps in source order (excluding the terminal method).
    pub modifiers: Vec<(&'e str, &'e [CallArg], &'e [V2Type], Span)>,
    pub terminal: &'e str,
    pub terminal_args: &'e [CallArg],
    pub terminal_type_args: &'e [V2Type],
    pub terminal_span: Span,
}

/// Unwraps a method-call chain rooted at `Noun::ctor(...)` where `Noun` is in [`BUILDER_NOUNS`].
/// Returns `None` if `expr` is not a method call rooted at a builder constructor.
#[must_use]
pub(crate) fn extract_builder_chain(expr: &V2Expr) -> Option<BuilderChain<'_>> {
    let V2Expr::MethodCall {
        span: terminal_span,
        receiver,
        method: terminal,
        type_args: terminal_type_args,
        args: terminal_args,
    } = expr
    else {
        return None;
    };
    let mut modifiers = Vec::new();
    let mut cur = receiver.as_ref();
    loop {
        match cur {
            V2Expr::MethodCall {
                span,
                receiver: next,
                method,
                type_args,
                args,
            } => {
                modifiers.push((
                    method.as_str(),
                    args.as_slice(),
                    type_args.as_slice(),
                    *span,
                ));
                cur = next.as_ref();
            }
            V2Expr::Call {
                span: ctor_span,
                callee,
                type_args: ctor_type_args,
                args: ctor_args,
            } => {
                let V2Expr::Path(_, segs) = callee.as_ref() else {
                    return None;
                };
                let [noun, ctor] = segs.as_slice() else {
                    return None;
                };
                if !is_builder_noun(noun) {
                    return None;
                }
                modifiers.reverse();
                return Some(BuilderChain {
                    noun: noun.as_str(),
                    ctor: ctor.as_str(),
                    ctor_span: *ctor_span,
                    ctor_type_args: ctor_type_args.as_slice(),
                    ctor_args: ctor_args.as_slice(),
                    modifiers,
                    terminal: terminal.as_str(),
                    terminal_args: terminal_args.as_slice(),
                    terminal_type_args: terminal_type_args.as_slice(),
                    terminal_span: *terminal_span,
                });
            }
            _ => return None,
        }
    }
}

/// Requires `arg` to be an explicit `&mut expr` borrow, returning the inner place expression.
pub(super) fn require_mut_ref<'e>(arg: &'e CallArg, what: &str) -> Result<&'e V2Expr> {
    match &arg.value {
        V2Expr::MutRef { inner, .. } => Ok(inner.as_ref()),
        _ => Err(Error::at(
            arg.span,
            format!("{what} writes its output in place; pass it as '&mut var'"),
        )),
    }
}

/// Rejects type arguments on a builder constructor or method that takes none.
fn reject_type_args(type_args: &[V2Type], span: Span, what: &str) -> Result<()> {
    if !type_args.is_empty() {
        return Err(Error::at(
            span,
            format!("{what} does not accept type arguments"),
        ));
    }
    Ok(())
}

/// Rejects duplicate builder modifiers.
fn set_once<T>(slot: &mut Option<T>, val: T, span: Span, noun: &str, method: &str) -> Result<()> {
    if slot.is_some() {
        return Err(Error::at(
            span,
            format!("duplicate '{noun}::{method}()' modifier"),
        ));
    }
    *slot = Some(val);
    Ok(())
}

/// Requires exactly `n` positional arguments.
fn expect_arity<'e>(
    args: &'e [CallArg],
    n: usize,
    span: Span,
    what: &str,
) -> Result<&'e [CallArg]> {
    if args.len() != n {
        return Err(Error::at(
            span,
            format!("{what} expects {n} argument(s), found {}", args.len()),
        ));
    }
    Ok(args)
}

impl<'a> TreeLowerer<'a> {
    /// Returns `true` if `noun` is shadowed by a local binding, object, enum, bitflags, or
    /// extern module in scope (so user code can still define a type/module with the same name).
    pub(super) fn builder_noun_is_shadowed(&self, noun: &str) -> bool {
        self.lookup_var(noun).is_some()
            || self
                .env
                .lookup_enum(&self.owner_module, noun, self.in_object_scope)
                .is_some()
            || self
                .env
                .lookup_bitflags(&self.owner_module, noun, self.in_object_scope)
                .is_some()
            || self
                .env
                .lookup_object_schema(&self.owner_module, noun, self.in_object_scope)
                .is_some()
            || self
                .env
                .lookup_extern_mod(&self.owner_module, noun, self.in_object_scope)
                .is_some()
    }

    pub(super) fn extract_unshadowed_builder<'e>(
        &self,
        expr: &'e V2Expr,
    ) -> Option<BuilderChain<'e>> {
        let chain = extract_builder_chain(expr)?;
        if self.builder_noun_is_shadowed(chain.noun) {
            return None;
        }
        Some(chain)
    }

    // -------------------------------------------------------------------------
    // Statement-only builders: Anim::play / play_events, Distance::into
    // -------------------------------------------------------------------------

    /// Lowers a builder expression in statement position if it is a statement-only builder
    /// (`Anim::...play()`, `Anim::...play_events(...)`, `Distance::...into(&mut out)`), or
    /// any primitive action builder (`Route`, `Snap`, `GoToRelative`, `Rel`, `Dialog`, etc.).
    pub(super) fn try_lower_builder_stmt(&mut self, expr: &V2Expr) -> Result<bool> {
        let Some(chain) = self.extract_unshadowed_builder(expr) else {
            return Ok(false);
        };
        match (chain.noun, chain.terminal) {
            ("Anim", "play") => {
                reject_type_args(
                    chain.terminal_type_args,
                    chain.terminal_span,
                    "Anim::play()",
                )?;
                let out_arg = match chain.terminal_args {
                    [] => None,
                    [a] => Some(a),
                    _ => {
                        return Err(Error::at(
                            chain.terminal_span,
                            "Anim::play() expects 0 arguments or 1 '&mut var' event local",
                        ));
                    }
                };
                self.lower_anim_play_loop(&chain, out_arg, None, &[])?;
                Ok(true)
            }
            ("Anim", "play_events") => {
                reject_type_args(
                    chain.terminal_type_args,
                    chain.terminal_span,
                    "Anim::play_events()",
                )?;
                let (out_arg, closure_arg) = match chain.terminal_args {
                    [c] => (None, c),
                    [out, c] => (Some(out), c),
                    _ => {
                        return Err(Error::at(
                            chain.terminal_span,
                            "Anim::play_events() expects (|event| { ... }) or (&mut var, |event| { ... })",
                        ));
                    }
                };
                let V2Expr::Closure { param, body, .. } = &closure_arg.value else {
                    return Err(Error::at(
                        closure_arg.span,
                        "Anim::play_events() expects an event closure '|event| { ... }'",
                    ));
                };
                self.lower_anim_play_loop(&chain, out_arg, Some(param.as_str()), body)?;
                Ok(true)
            }
            ("Distance", "into") => {
                reject_type_args(
                    chain.terminal_type_args,
                    chain.terminal_span,
                    "Distance::into()",
                )?;
                let [out] = expect_arity(
                    chain.terminal_args,
                    1,
                    chain.terminal_span,
                    "Distance::into(&mut out)",
                )?
                else {
                    unreachable!()
                };
                self.lower_distance_into(&chain, out)?;
                Ok(true)
            }
            ("Distance", "get") => {
                let _ = self.lower_distance_builder(&chain)?;
                Ok(true)
            }
            ("Rel", "get") if chain.terminal_args.is_empty() => {
                let _ = self.lower_rel_value_builder(&chain)?;
                Ok(true)
            }
            ("CreateObject", "spawn") => Err(Error::at(
                chain.terminal_span,
                "CreateObject::spawn() produces an object handle; bind it with 'let Some(obj) = ... else { ... };' or use '.spawn_into_stack()'",
            )),
            ("PlaySound", "play") => {
                let (prim, on_self) = self.format_play_sound_builder(&chain)?;
                self.emit_sound_prim(&prim, on_self, chain.terminal_span)?;
                Ok(true)
            }
            _ => {
                let Some(prim) = self.format_builder_prim_inner(&chain)? else {
                    return Ok(false);
                };
                self.line(format!("{prim};"));
                Ok(true)
            }
        }
    }

    // -------------------------------------------------------------------------
    // Condition / bool primitive builders -> .air text
    // -------------------------------------------------------------------------

    /// Formats a bool-returning noun builder chain as `.air` primitive text usable in a
    /// condition, statement, or `bool` expression. Returns `Ok(None)` if `expr` is not a
    /// builder chain (or is a non-primitive value builder like `Distance::get`).
    pub(super) fn format_builder_prim(&mut self, expr: &V2Expr) -> Result<Option<String>> {
        let Some(chain) = self.extract_unshadowed_builder(expr) else {
            return Ok(None);
        };
        if matches!(
            (chain.noun, chain.terminal),
            ("Distance", "get" | "into") | ("CreateObject", "spawn")
        ) || (chain.noun == "Rel" && chain.terminal == "get" && chain.terminal_args.is_empty())
        {
            return Ok(None);
        }
        self.format_builder_prim_inner(&chain)
    }

    fn format_builder_prim_inner(&mut self, chain: &BuilderChain<'_>) -> Result<Option<String>> {
        match chain.noun {
            "Anim" => match chain.terminal {
                "step" => {
                    reject_type_args(
                        chain.terminal_type_args,
                        chain.terminal_span,
                        "Anim::step()",
                    )?;
                    let out_arg = match chain.terminal_args {
                        [] => None,
                        [a] => Some(a),
                        _ => {
                            return Err(Error::at(
                                chain.terminal_span,
                                "Anim::step() expects 0 arguments or 1 '&mut var' event local",
                            ));
                        }
                    };
                    Ok(Some(self.format_anim_builder(chain, out_arg)?.0))
                }
                "play" | "play_events" => Err(Error::at(
                    chain.terminal_span,
                    format!(
                        "Anim::{}() is a statement (runs to completion) and does not return a bool; use '.step()' for a single VM step",
                        chain.terminal
                    ),
                )),
                other => Err(Error::at(
                    chain.terminal_span,
                    format!(
                        "unknown Anim method '.{other}()' (expected '.play()', '.play_events(...)', or '.step()')"
                    ),
                )),
            },
            "Route" => Ok(Some(self.format_route_builder(chain)?)),
            "Snap" => Ok(Some(self.format_snap_builder(chain)?)),
            "GoToRelative" => Ok(Some(self.format_go_to_relative_builder(chain)?)),
            "Rel" => Ok(Some(self.format_rel_builder(chain)?)),
            "Dialog" => Ok(Some(self.format_dialog_builder(chain)?)),
            "CreateObject" => match chain.terminal {
                "spawn_into_stack" => {
                    reject_type_args(
                        chain.terminal_type_args,
                        chain.terminal_span,
                        "CreateObject::spawn_into_stack()",
                    )?;
                    expect_arity(
                        chain.terminal_args,
                        0,
                        chain.terminal_span,
                        "CreateObject::spawn_into_stack()",
                    )?;
                    self.cursor_moved_here = true;
                    Ok(Some(self.format_create_object_builder(chain)?.0))
                }
                other => Err(Error::at(
                    chain.terminal_span,
                    format!(
                        "unknown CreateObject terminal '.{other}()' (expected '.spawn()' or '.spawn_into_stack()')"
                    ),
                )),
            },
            "PlaySound" => {
                let (prim, on_self) = self.format_play_sound_builder(chain)?;
                if on_self && self.self_stack_target() != "stack_obj" {
                    return Ok(None);
                }
                Ok(Some(prim))
            }
            "SetToNext" => Ok(Some(self.format_set_to_next_builder(chain)?)),
            "PushInteraction" => Ok(Some(self.format_push_interaction_builder(chain)?)),
            "RunTreeByName" => Ok(Some(self.format_run_tree_by_name_builder(chain)?)),
            "Inventory" => Ok(Some(self.format_inventory_builder(chain)?)),
            "Headline" => Ok(Some(self.format_headline_builder(chain)?)),
            "SpecialEffect" => Ok(Some(self.format_special_effect_builder(chain)?)),
            "ChangeSuit" => Ok(Some(self.format_change_suit_builder(chain)?)),
            "FindLocation" => Ok(Some(self.format_find_location_builder(chain)?)),
            "Reach" => Ok(Some(self.format_reach_builder(chain)?)),
            "Breakpoint" => Ok(Some(self.format_breakpoint_builder(chain)?)),
            _ => Ok(None),
        }
    }

    /// Lowers a value-returning builder chain (`Distance::...get()`, 0-arg `Rel::...get()`, or
    /// any bool-returning builder primitive in expression position).
    pub(super) fn try_lower_builder_value_expr(
        &mut self,
        expr: &V2Expr,
    ) -> Result<Option<(String, ValueType)>> {
        let Some(chain) = self.extract_unshadowed_builder(expr) else {
            return Ok(None);
        };
        match (chain.noun, chain.terminal) {
            ("Distance", "get") => Ok(Some(self.lower_distance_builder(&chain)?)),
            ("Distance", "into") => Err(Error::at(
                chain.terminal_span,
                "Distance::into(&mut out) is a statement; use '.get()' to return an i16 value",
            )),
            ("Rel", "get") if chain.terminal_args.is_empty() => {
                Ok(Some(self.lower_rel_value_builder(&chain)?))
            }
            ("PlaySound", "play") => {
                let (prim, on_self) = self.format_play_sound_builder(&chain)?;
                Ok(Some((
                    self.lower_sound_prim_value(&prim, on_self, chain.terminal_span)?,
                    ValueType::Bool,
                )))
            }
            _ => {
                let Some(prim) = self.format_builder_prim_inner(&chain)? else {
                    return Ok(None);
                };
                let dst = self.fresh("prim");
                self.line(format!("let {dst};"));
                self.line(format!("if {prim} {{"));
                self.em.indent();
                self.emit_store(&dst, ":=", "1");
                self.em.dedent();
                self.line("} else {".to_owned());
                self.em.indent();
                self.emit_store(&dst, ":=", "0");
                self.em.dedent();
                self.line("}".to_owned());
                Ok(Some((dst, ValueType::Bool)))
            }
        }
    }

    // -------------------------------------------------------------------------
    // 1. Anim
    // -------------------------------------------------------------------------

    fn format_anim_builder(
        &mut self,
        chain: &BuilderChain<'_>,
        out_arg: Option<&CallArg>,
    ) -> Result<(String, Option<String>)> {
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
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Anim modifier '.{other}()' (expected '.table()', '.flags()', '.events()', or '.event_local()')"
                        ),
                    ));
                }
            }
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
            let text = format!(
                "op 0x002c ({c0:#04x}, {c1:#04x}, {slot:#04x}, 0x00, {table:#04x}, {flags:#04x}, {:#04x}, 0x00)",
                events as u8
            );
            return Ok((text, None));
        }
        let local = match out_arg {
            Some(a) => {
                let inner = require_mut_ref(a, "Anim event local")?;
                flags |= 0x20;
                Some(self.builtin_local_arg_typed(inner, "Anim event local", false)?)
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
        let mut text =
            format!("animate(clip: {clip}, table: {table}, flags: {flags:#04x}, events: {events}");
        if let Some(l) = &local {
            text.push_str(&format!(", local: {l}"));
        }
        text.push(')');
        Ok((text, local))
    }

    fn lower_anim_play_loop(
        &mut self,
        chain: &BuilderChain<'_>,
        out_arg: Option<&CallArg>,
        event: Option<&str>,
        body: &[V2Stmt],
    ) -> Result<()> {
        self.note_loop_raw_cursor(None, body);
        if let Some(name) = event
            && self.stmts_write_ident(body, name)?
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
                "Anim::event_local() leaves events unbound: it cannot be used with '.play_events()'",
            ));
        }
        let (prim, local) = self.format_anim_builder(chain, out_arg)?;
        let before_loop_stack_self = self.stack_obj_may_be_self;
        let before_loop_cursor_moved = self.cursor_moved_here;
        self.line(format!("while !{prim} {{"));
        self.em.indent();
        self.push_scope(ScopeFrame {
            cleanups: Vec::new(),
            is_loop_body: true,
            is_fn_root: false,
            is_air_while: true,
            owner_defer_id: self.current_defer_id,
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
        self.em.dedent();
        self.line("}".to_owned());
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
                    owner_defer_id: this.current_defer_id,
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

    // -------------------------------------------------------------------------
    // 2. Route
    // -------------------------------------------------------------------------

    /// The argument word `Snap::to(x)` / `Route::to(x)` reads its slot number from: `x` an
    /// argument word's name. A name that also names a routing slot (a `Slot` binding or an
    /// object slot) is that slot, as it was before parameters could name one.
    fn slot_arg_param_word(&self, expr: &V2Expr) -> Option<i64> {
        if let V2Expr::Ident(_, name) = expr
            && (matches!(self.lookup_var(name), Some(Binding::Slot(_)))
                || self.env.slots.contains_key(name))
        {
            return None;
        }
        self.param_word_index(expr)
    }

    /// The parameter word `index` that `Snap::to(name)` / `Route::to(name)` reads its slot
    /// number from, checked against the frame's arguments as `param[N]` is, and counted
    /// among the words the tree uses (a functional's header declares them).
    fn slot_param_word(&mut self, index: i64, span: Span) -> Result<u16> {
        match u16::try_from(index) {
            Ok(i) if usize::from(i) < self.frame_args => {
                self.note_param_word(usize::from(i));
                Ok(i)
            }
            _ => Err(Error::at(
                span,
                format!(
                    "param[{index}] is outside this tree's {} argument(s) (declare the parameter or pin '#[frame(args = N)]')",
                    self.frame_args
                ),
            )),
        }
    }

    fn format_route_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Route")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Route::run()",
        )?;
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Route terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(chain.terminal_args, 0, chain.terminal_span, "Route::run()")?;
        let (source, slot_idx) = match chain.ctor {
            "to" => {
                let [a] = expect_arity(chain.ctor_args, 1, chain.ctor_span, "Route::to(slot)")?
                else {
                    unreachable!()
                };
                // A parameter (`Route::to(arg_1)`) holds the slot number: source 0 reads it
                // from that word, as `Route::to_param(1)` does.
                match self.slot_arg_param_word(&a.value) {
                    Some(i) => (0i64, self.slot_param_word(i, a.value.span())?),
                    None => (1i64, self.resolve_slot_expr(&a.value)?),
                }
            }
            "to_global" => {
                let [a] = expect_arity(
                    chain.ctor_args,
                    1,
                    chain.ctor_span,
                    "Route::to_global(slot)",
                )?
                else {
                    unreachable!()
                };
                (2i64, self.resolve_slot_expr(&a.value)?)
            }
            "to_param" => {
                let [a] =
                    expect_arity(chain.ctor_args, 1, chain.ctor_span, "Route::to_param(slot)")?
                else {
                    unreachable!()
                };
                (0i64, self.resolve_slot_expr(&a.value)?)
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown Route constructor 'Route::{other}()' (expected 'to', 'to_global', or 'to_param')"
                    ),
                ));
            }
        };
        let mut flags_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Route::{m}()"))?;
            match m {
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "Route::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "Route", "flags")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!("unknown Route modifier '.{other}()' (expected '.flags()')"),
                    ));
                }
            }
        }
        let flags = match flags_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Route flags", 0, 255)?,
            None => 0,
        };
        let mut out = format!("route_to({slot_idx}");
        if flags != 0 {
            out.push_str(&format!(", flags: {flags}"));
        }
        if source != 1 {
            out.push_str(&format!(", source: {source}"));
        }
        out.push(')');
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // 3. Snap
    // -------------------------------------------------------------------------

    fn format_snap_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Snap")?;
        reject_type_args(chain.terminal_type_args, chain.terminal_span, "Snap::run()")?;
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Snap terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(chain.terminal_args, 0, chain.terminal_span, "Snap::run()")?;
        self.check_prim_self_effect("snap", PrimSelfEffect::MutatesBoth, chain.terminal_span)?;
        let (mode, slot_idx) = match chain.ctor {
            "to" => {
                let [a] = expect_arity(chain.ctor_args, 1, chain.ctor_span, "Snap::to(slot)")?
                else {
                    unreachable!()
                };
                // A parameter (`Snap::to(arg_1)`) holds the slot number: mode 0 reads it from
                // that word, as `Snap::to_param(1)` does.
                match self.slot_arg_param_word(&a.value) {
                    Some(i) => (0i64, self.slot_param_word(i, a.value.span())?),
                    None => (3i64, self.resolve_slot_expr(&a.value)?),
                }
            }
            "to_global" => {
                let [a] =
                    expect_arity(chain.ctor_args, 1, chain.ctor_span, "Snap::to_global(slot)")?
                else {
                    unreachable!()
                };
                (4i64, self.resolve_slot_expr(&a.value)?)
            }
            "to_param" => {
                let [a] =
                    expect_arity(chain.ctor_args, 1, chain.ctor_span, "Snap::to_param(slot)")?
                else {
                    unreachable!()
                };
                (0i64, self.resolve_slot_expr(&a.value)?)
            }
            "into_container" => {
                let slot = match chain.ctor_args {
                    [] => 0u16,
                    [a] => self.resolve_slot_expr(&a.value)?,
                    _ => {
                        return Err(Error::at(
                            chain.ctor_span,
                            "Snap::into_container() expects 0 or 1 slot argument",
                        ));
                    }
                };
                (1i64, slot)
            }
            "in_front" => {
                let slot = match chain.ctor_args {
                    [] => 0u16,
                    [a] => self.resolve_slot_expr(&a.value)?,
                    _ => {
                        return Err(Error::at(
                            chain.ctor_span,
                            "Snap::in_front() expects 0 or 1 slot argument",
                        ));
                    }
                };
                (2i64, slot)
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown Snap constructor 'Snap::{other}()' (expected 'to', 'to_global', 'to_param', 'into_container', or 'in_front')"
                    ),
                ));
            }
        };
        let mut flags_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Snap::{m}()"))?;
            match m {
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "Snap::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "Snap", "flags")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!("unknown Snap modifier '.{other}()' (expected '.flags()')"),
                    ));
                }
            }
        }
        let flags = match flags_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Snap flags", 0, 255)?,
            None => 0,
        };
        let mut out = format!("snap({slot_idx}");
        if flags != 0 {
            out.push_str(&format!(", flags: {flags}"));
        }
        if mode != 3 {
            out.push_str(&format!(", mode: {mode}"));
        }
        out.push(')');
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // 4. GoToRelative
    // -------------------------------------------------------------------------

    fn format_go_to_relative_builder(&self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "GoToRelative")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "GoToRelative::run()",
        )?;
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown GoToRelative terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "GoToRelative::run()",
        )?;
        let location = match chain.ctor {
            "at" => {
                let [a] =
                    expect_arity(chain.ctor_args, 1, chain.ctor_span, "GoToRelative::at(loc)")?
                else {
                    unreachable!()
                };
                self.eval_builtin_int(&a.value, "GoToRelative location", -128, 127)?
            }
            "in_front" => {
                expect_arity(
                    chain.ctor_args,
                    0,
                    chain.ctor_span,
                    "GoToRelative::in_front()",
                )?;
                0
            }
            "behind" => {
                expect_arity(
                    chain.ctor_args,
                    0,
                    chain.ctor_span,
                    "GoToRelative::behind()",
                )?;
                4
            }
            "anywhere_near" => {
                expect_arity(
                    chain.ctor_args,
                    0,
                    chain.ctor_span,
                    "GoToRelative::anywhere_near()",
                )?;
                -1
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown GoToRelative constructor 'GoToRelative::{other}()' (expected 'at', 'in_front', 'behind', or 'anywhere_near')"
                    ),
                ));
            }
        };
        let mut facing_arg: Option<&CallArg> = None;
        let mut options_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("GoToRelative::{m}()"))?;
            match m {
                "facing" => {
                    let [a] = expect_arity(args, 1, mspan, "GoToRelative::facing(dir)")? else {
                        unreachable!()
                    };
                    set_once(&mut facing_arg, a, mspan, "GoToRelative", "facing")?;
                }
                "options" | "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "GoToRelative::options(flags)")? else {
                        unreachable!()
                    };
                    set_once(&mut options_arg, a, mspan, "GoToRelative", "options")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown GoToRelative modifier '.{other}()' (expected '.facing()' or '.options()')"
                        ),
                    ));
                }
            }
        }
        let facing = match facing_arg {
            Some(a) => self.eval_builtin_int(&a.value, "GoToRelative facing", 0, 255)?,
            None => 0,
        };
        let options = match options_arg {
            Some(a) => self.eval_builtin_int(&a.value, "GoToRelative options", 0, 255)?,
            None => 0,
        };
        Ok(format!(
            "go_to_relative(location: {location}, facing: {facing}, options: {options})"
        ))
    }

    // -------------------------------------------------------------------------
    // 5. Rel (Relationship opcode 26 + OldRelationship opcode 24)
    // -------------------------------------------------------------------------

    fn format_rel_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Rel")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            &format!("Rel::{}()", chain.terminal),
        )?;
        let (dir, other_arg): (u8, Option<&CallArg>) = match chain.ctor {
            "from_me" => {
                match chain.ctor_args {
                    [] => {}
                    [a] => {
                        if !matches!(&a.value, V2Expr::Ident(_, n) if n == "stack_obj") {
                            return Err(Error::at(
                                a.span,
                                "Rel::from_me() targets 'stack_obj' (omit the argument or pass 'stack_obj')",
                            ));
                        }
                    }
                    _ => {
                        return Err(Error::at(
                            chain.ctor_span,
                            "Rel::from_me() expects 0 arguments or 'stack_obj'",
                        ));
                    }
                }
                (0, None)
            }
            "to_me" => {
                match chain.ctor_args {
                    [] => {}
                    [a] => {
                        if !matches!(&a.value, V2Expr::Ident(_, n) if n == "stack_obj") {
                            return Err(Error::at(
                                a.span,
                                "Rel::to_me() reads from 'stack_obj' (omit the argument or pass 'stack_obj')",
                            ));
                        }
                    }
                    _ => {
                        return Err(Error::at(
                            chain.ctor_span,
                            "Rel::to_me() expects 0 arguments or 'stack_obj'",
                        ));
                    }
                }
                (1, None)
            }
            "between" => {
                let [src, dst] = expect_arity(
                    chain.ctor_args,
                    2,
                    chain.ctor_span,
                    "Rel::between(src, dst)",
                )?
                else {
                    unreachable!()
                };
                if matches!(&src.value, V2Expr::Ident(_, n) if n == "stack_obj") {
                    (2, Some(dst))
                } else if matches!(&dst.value, V2Expr::Ident(_, n) if n == "stack_obj") {
                    (3, Some(src))
                } else {
                    return Err(Error::at(
                        chain.ctor_span,
                        "Rel::between(src, dst) requires one argument to be 'stack_obj' (set 'stack_obj = ...;' first)",
                    ));
                }
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown Rel constructor 'Rel::{other}()' (expected 'from_me', 'to_me', or 'between')"
                    ),
                ));
            }
        };

        let mut column_arg: Option<&CallArg> = None;
        let mut neighborhood = false;
        let mut legacy = false;
        let mut extra_flags_arg: Option<&CallArg> = None;
        let mut local_arg: Option<&CallArg> = other_arg;
        let mut explicit_local_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Rel::{m}()"))?;
            match m {
                "column" => {
                    let [a] = expect_arity(args, 1, mspan, "Rel::column(col)")? else {
                        unreachable!()
                    };
                    set_once(&mut column_arg, a, mspan, "Rel", "column")?;
                }
                "neighborhood" => {
                    expect_arity(args, 0, mspan, "Rel::neighborhood()")?;
                    if neighborhood {
                        return Err(Error::at(mspan, "duplicate 'Rel::neighborhood()' modifier"));
                    }
                    neighborhood = true;
                }
                "legacy" => {
                    expect_arity(args, 0, mspan, "Rel::legacy()")?;
                    if legacy {
                        return Err(Error::at(mspan, "duplicate 'Rel::legacy()' modifier"));
                    }
                    legacy = true;
                }
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "Rel::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut extra_flags_arg, a, mspan, "Rel", "flags")?;
                }
                "local" => {
                    let [a] = expect_arity(args, 1, mspan, "Rel::local(var)")? else {
                        unreachable!()
                    };
                    set_once(&mut local_arg, a, mspan, "Rel", "local")?;
                    explicit_local_arg = Some(a);
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Rel modifier '.{other}()' (expected '.column()', '.neighborhood()', '.legacy()', '.flags()', or '.local()')"
                        ),
                    ));
                }
            }
        }

        let column = match column_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Rel column", 0, 255)?,
            None => 0,
        };
        let extra_flags = match extra_flags_arg {
            Some(a) => {
                let f = self.eval_builtin_int(&a.value, "Rel flags", 0, 255)?;
                if f & 0x01 != 0 {
                    return Err(Error::at(
                        a.span,
                        "Rel::flags() cannot set bit 0x01 (fail-if-missing); use '.try_get()' or '.try_set()' instead",
                    ));
                }
                if !legacy && f & 0x04 != 0 {
                    return Err(Error::at(
                        a.span,
                        "Rel::flags() cannot set bit 0x04 (write); use '.set()' or '.try_set()' instead",
                    ));
                }
                f
            }
            None => 0,
        };
        let (write, fail_if_missing, val_arg) = match chain.terminal {
            "get" => {
                let [a] = expect_arity(
                    chain.terminal_args,
                    1,
                    chain.terminal_span,
                    "Rel::get(&mut out)",
                )?
                else {
                    unreachable!()
                };
                (false, false, a)
            }
            "try_get" => {
                let [a] = expect_arity(
                    chain.terminal_args,
                    1,
                    chain.terminal_span,
                    "Rel::try_get(&mut out)",
                )?
                else {
                    unreachable!()
                };
                (false, true, a)
            }
            "set" => {
                let [a] =
                    expect_arity(chain.terminal_args, 1, chain.terminal_span, "Rel::set(val)")?
                else {
                    unreachable!()
                };
                (true, false, a)
            }
            "try_set" => {
                let [a] = expect_arity(
                    chain.terminal_args,
                    1,
                    chain.terminal_span,
                    "Rel::try_set(val)",
                )?
                else {
                    unreachable!()
                };
                (true, true, a)
            }
            other => {
                return Err(Error::at(
                    chain.terminal_span,
                    format!(
                        "unknown Rel terminal '.{other}()' (expected '.get()', '.try_get()', '.set()', or '.try_set()')"
                    ),
                ));
            }
        };

        if legacy {
            // Old Relationship (opcode 24): dir 2/3 always read param[0]; value goes through param[N].
            if let Some(larg) = explicit_local_arg {
                return Err(Error::at(
                    larg.span,
                    "Rel::legacy() (old_relationship) does not take '.local()'",
                ));
            }
            if let Some(oarg) = other_arg {
                let ok = self.builtin_param_index(&oarg.value)? == Some(0);
                if !ok {
                    return Err(Error::at(
                        oarg.span,
                        "Rel::between(...).legacy() always reads param[0] for directions 2 and 3; pass 'param[0]'",
                    ));
                }
            }
            let param_idx = if write {
                match self.builtin_param_index(&val_arg.value)? {
                    Some(idx) => i64::from(idx),
                    None => {
                        return Err(Error::at(
                            val_arg.span,
                            "Rel::legacy().set(...) expects a tree parameter (e.g. 'param[0]')",
                        ));
                    }
                }
            } else {
                let inner = require_mut_ref(val_arg, "Rel::legacy() output")?;
                if let V2Expr::Ident(ispan, name) = inner
                    && let Some(Binding::BhavParam { mutable: false, .. }) = self.lookup_var(name)
                {
                    return Err(Error::at(
                        *ispan,
                        format!(
                            "Rel::legacy().{}(): parameter '{name}' is immutable; declare it 'mut {name}' to write its word",
                            chain.terminal
                        ),
                    ));
                }
                match self.builtin_param_index(inner)? {
                    Some(idx) => i64::from(idx),
                    None => {
                        return Err(Error::at(
                            val_arg.span,
                            "Rel::legacy().get(&mut param[N]) expects '&mut param[N]'",
                        ));
                    }
                }
            };
            if !(-128..=127).contains(&param_idx) {
                return Err(Error::at(
                    val_arg.span,
                    format!("Rel::legacy() param index {param_idx} out of range -128..=127"),
                ));
            }
            let flags = extra_flags | i64::from(fail_if_missing) | if neighborhood { 2 } else { 0 };
            return Ok(format!(
                "old_relationship(write: {write}, column: {column}, param: {param_idx}, dir: {dir}, flags: {flags})"
            ));
        }

        let flags = extra_flags
            | i64::from(fail_if_missing)
            | if neighborhood { 2 } else { 0 }
            | if write { 4 } else { 0 };
        let value_air = if write {
            self.relationship_value_arg(&val_arg.value, true)?
        } else {
            let inner = require_mut_ref(val_arg, "Rel::get() / Rel::try_get()")?;
            self.relationship_value_arg(inner, false)?
        };
        let mut parts = vec![
            format!("column: {column}"),
            format!("dir: {dir}"),
            format!("flags: {flags}"),
        ];
        if let Some(oarg) = local_arg {
            let loc = match &oarg.value {
                V2Expr::Ident(_, name) => match self.lookup_var(name) {
                    Some(Binding::Local { air_name, ty }) if ty.is_object_handle() => {
                        air_name.clone()
                    }
                    _ => self.builtin_local_arg(&oarg.value, "Rel local")?,
                },
                _ => self.builtin_local_arg(&oarg.value, "Rel local")?,
            };
            parts.push(format!("local: {loc}"));
        }
        parts.push(format!("value: {value_air}"));
        Ok(format!("relationship({})", parts.join(", ")))
    }

    /// Value-returning `Rel::...get() -> i16` (allocates a fresh local and returns its value).
    fn lower_rel_value_builder(&mut self, chain: &BuilderChain<'_>) -> Result<(String, ValueType)> {
        if chain.modifiers.iter().any(|(m, _, _, _)| *m == "legacy") {
            return Err(Error::at(
                chain.terminal_span,
                "Rel::legacy().get() writes into a parameter; pass '&mut param[N]'",
            ));
        }
        let tmp = self.fresh("rel");
        self.line(format!("let {tmp};"));
        let synthetic_arg = CallArg {
            span: chain.terminal_span,
            value: V2Expr::MutRef {
                span: chain.terminal_span,
                inner: Box::new(V2Expr::Ident(chain.terminal_span, tmp.clone())),
            },
        };
        // Temporarily bind `tmp` as an i16 local so `format_rel_builder` resolves it directly.
        self.push_scope(ScopeFrame::block());
        self.bind_var(
            tmp.clone(),
            Binding::Local {
                air_name: tmp.clone(),
                ty: ValueType::I16,
            },
        );
        let synthetic = BuilderChain {
            noun: chain.noun,
            ctor: chain.ctor,
            ctor_span: chain.ctor_span,
            ctor_type_args: chain.ctor_type_args,
            ctor_args: chain.ctor_args,
            modifiers: chain.modifiers.clone(),
            terminal: "get",
            terminal_args: std::slice::from_ref(&synthetic_arg),
            terminal_type_args: chain.terminal_type_args,
            terminal_span: chain.terminal_span,
        };
        let res = self.format_rel_builder(&synthetic);
        let _ = self.pop_scope_and_run_cleanups();
        let prim = res?;
        self.line(format!("{prim};"));
        Ok((tmp, ValueType::I16))
    }

    // -------------------------------------------------------------------------
    // 6. Dialog
    // -------------------------------------------------------------------------

    #[allow(clippy::type_complexity)]
    pub(super) fn parse_dialog_builder_parts<'e>(
        &self,
        chain: &'e BuilderChain<'e>,
        for_match: bool,
    ) -> Result<(
        ParsedDialogOptions,
        Vec<(&'static str, Option<&'e V2Expr>, Span)>,
    )> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Dialog")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Dialog::show()",
        )?;
        if chain.terminal != "show" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Dialog terminal '.{}()' (expected '.show()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "Dialog::show()",
        )?;

        let mut kind_num: Option<u8> = None;
        let mut parts: Vec<(&'static str, Option<&'e V2Expr>, Span)> = Vec::new();

        match chain.ctor {
            "ok" | "message" => {
                kind_num = Some(0);
                let [t, m] = expect_arity(
                    chain.ctor_args,
                    2,
                    chain.ctor_span,
                    "Dialog::ok(title, message)",
                )?
                else {
                    unreachable!()
                };
                parts.push(("title", Some(&t.value), t.span));
                parts.push(("message", Some(&m.value), m.span));
            }
            "yes_no" => {
                kind_num = Some(1);
                let [t, m] = expect_arity(
                    chain.ctor_args,
                    2,
                    chain.ctor_span,
                    "Dialog::yes_no(title, message)",
                )?
                else {
                    unreachable!()
                };
                parts.push(("title", Some(&t.value), t.span));
                parts.push(("message", Some(&m.value), m.span));
            }
            "yes_no_cancel" | "three_choice" => {
                kind_num = Some(2);
                let [t, m] = expect_arity(
                    chain.ctor_args,
                    2,
                    chain.ctor_span,
                    "Dialog::yes_no_cancel(title, message)",
                )?
                else {
                    unreachable!()
                };
                parts.push(("title", Some(&t.value), t.span));
                parts.push(("message", Some(&m.value), m.span));
            }
            "text_entry" => {
                kind_num = Some(3);
                let [t, m] = expect_arity(
                    chain.ctor_args,
                    2,
                    chain.ctor_span,
                    "Dialog::text_entry(title, message)",
                )?
                else {
                    unreachable!()
                };
                parts.push(("title", Some(&t.value), t.span));
                parts.push(("message", Some(&m.value), m.span));
            }
            "icon" => {
                kind_num = Some(4);
                let [t, m] = expect_arity(
                    chain.ctor_args,
                    2,
                    chain.ctor_span,
                    "Dialog::icon(title, message)",
                )?
                else {
                    unreachable!()
                };
                parts.push(("title", Some(&t.value), t.span));
                parts.push(("message", Some(&m.value), m.span));
            }
            "custom" => {
                let [k, t, m] = expect_arity(
                    chain.ctor_args,
                    3,
                    chain.ctor_span,
                    "Dialog::custom(kind, title, message)",
                )?
                else {
                    unreachable!()
                };
                let kn = u8::try_from(self.eval_builtin_int(&k.value, "Dialog kind", 0, 255)?)
                    .expect("checked u8");
                kind_num = Some(kn);
                parts.push(("kind_raw", Some(&k.value), k.span));
                parts.push(("title", Some(&t.value), t.span));
                parts.push(("message", Some(&m.value), m.span));
            }
            "kind" => {
                let [k] = expect_arity(chain.ctor_args, 1, chain.ctor_span, "Dialog::kind(kind)")?
                else {
                    unreachable!()
                };
                let kn = u8::try_from(self.eval_builtin_int(&k.value, "Dialog kind", 0, 255)?)
                    .expect("checked u8");
                kind_num = Some(kn);
                parts.push(("kind_raw", Some(&k.value), k.span));
            }
            "new" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "Dialog::new()")?;
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown Dialog constructor 'Dialog::{other}()' (expected 'ok', 'yes_no', 'yes_no_cancel', 'text_entry', 'icon', 'custom', 'kind', or 'new')"
                    ),
                ));
            }
        }

        let mut effective_flags: u8 = 0;
        let mut explicit_temp_specified = false;
        let mut button_count: usize = 0;
        let mut buttons_tuple_len: Option<usize> = None;
        let mut saw_buttons_tuple = false;
        let mut saw_explicit_button = false;

        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Dialog::{m}()"))?;
            match m {
                "title" | "message" | "text" | "mode4_str" => {
                    let [a] = expect_arity(args, 1, mspan, &format!("Dialog::{m}(str)"))? else {
                        unreachable!()
                    };
                    let key = match m {
                        "title" => "title",
                        "message" => "message",
                        "text" => "text",
                        _ => "mode4_str",
                    };
                    parts.push((key, Some(&a.value), a.span));
                }
                "button1" | "button2" | "button3" => {
                    if saw_buttons_tuple {
                        return Err(Error::at(
                            mspan,
                            "cannot combine '.buttons(...)' with explicit '.button1()' / '.button2()' / '.button3()'",
                        ));
                    }
                    saw_explicit_button = true;
                    let [a] = expect_arity(args, 1, mspan, &format!("Dialog::{m}(label)"))? else {
                        unreachable!()
                    };
                    let (key, idx) = match m {
                        "button1" => ("button1", 1),
                        "button2" => ("button2", 2),
                        _ => ("button3", 3),
                    };
                    button_count = button_count.max(idx);
                    parts.push((key, Some(&a.value), a.span));
                }
                "buttons" => {
                    if saw_explicit_button || saw_buttons_tuple {
                        return Err(Error::at(
                            mspan,
                            "duplicate '.buttons()' or conflict with '.button1()' / '.button2()' / '.button3()'",
                        ));
                    }
                    saw_buttons_tuple = true;
                    let [a] = expect_arity(args, 1, mspan, "Dialog::buttons((...))")? else {
                        unreachable!()
                    };
                    let V2Expr::Tuple(tspan, elems) = &a.value else {
                        return Err(Error::at(
                            a.span,
                            "Dialog::buttons() expects a tuple of 1 to 3 strings, e.g. .buttons((\"Yes\", \"No\"))",
                        ));
                    };
                    if elems.is_empty() || elems.len() > 3 {
                        return Err(Error::at(
                            *tspan,
                            format!(
                                "Dialog::buttons() tuple must have 1 to 3 entries, found {}",
                                elems.len()
                            ),
                        ));
                    }
                    buttons_tuple_len = Some(elems.len());
                    button_count = elems.len();
                    parts.push(("buttons", Some(&a.value), a.span));
                }
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "Dialog::flags(f)")? else {
                        unreachable!()
                    };
                    let n = self.eval_const_i16(&a.value)?;
                    let raw = u8::try_from(n).map_err(|_| {
                        Error::at(a.span, format!("Dialog flags {n} out of u8 range"))
                    })?;
                    effective_flags |= raw;
                    if (raw & 0x70) != 0 {
                        explicit_temp_specified = true;
                    }
                    parts.push(("flags", Some(&a.value), a.span));
                }
                "inform" => {
                    let enable = match args {
                        [] => true,
                        [a] => self.eval_const_bool_required(&a.value, a.span)?,
                        _ => {
                            return Err(Error::at(
                                mspan,
                                "Dialog::inform() expects 0 arguments or 1 bool",
                            ));
                        }
                    };
                    if enable {
                        effective_flags |= 1;
                        parts.push(("inform_true", None, mspan));
                    }
                }
                "non_modal" => {
                    let enable = match args {
                        [] => true,
                        [a] => self.eval_const_bool_required(&a.value, a.span)?,
                        _ => {
                            return Err(Error::at(
                                mspan,
                                "Dialog::non_modal() expects 0 arguments or 1 bool",
                            ));
                        }
                    };
                    if enable {
                        effective_flags |= 0x80;
                        parts.push(("non_modal_true", None, mspan));
                    }
                }
                "icon_mode" => {
                    let [a] = expect_arity(args, 1, mspan, "Dialog::icon_mode(m)")? else {
                        unreachable!()
                    };
                    let n = self.eval_const_i16(&a.value)?;
                    let mode = u8::try_from(n)
                        .ok()
                        .filter(|&m| m <= 7)
                        .ok_or_else(|| Error::at(a.span, "Dialog icon_mode must be in 0..=7"))?;
                    effective_flags = (effective_flags & !(7 << 1)) | (mode << 1);
                    parts.push(("icon_mode", Some(&a.value), a.span));
                }
                "temp" => {
                    let [a] = expect_arity(args, 1, mspan, "Dialog::temp(t)")? else {
                        unreachable!()
                    };
                    let n = self.eval_const_i16(&a.value)?;
                    let t = u8::try_from(n)
                        .ok()
                        .filter(|&m| m <= 7)
                        .ok_or_else(|| Error::at(a.span, "Dialog temp must be in 0..=7"))?;
                    effective_flags = (effective_flags & !(7 << 4)) | (t << 4);
                    explicit_temp_specified = true;
                    parts.push(("temp", Some(&a.value), a.span));
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!("unknown Dialog modifier '.{other}()'"),
                    ));
                }
            }
        }

        if !for_match && let Some(tuple_len) = buttons_tuple_len {
            let eff_kind = kind_num.unwrap_or(0) & 0x7f;
            let expected = match eff_kind {
                0 => Some((1, "'ok'")),
                1 => Some((2, "'yes_no'")),
                2 => Some((3, "'yes_no_cancel'")),
                3 => Some((1, "'text_entry'")),
                4 => Some((1, "'icon'")),
                _ => None,
            };
            match expected {
                Some((exp, label)) if tuple_len != exp => {
                    return Err(Error::at(
                        chain.terminal_span,
                        format!(
                            "Dialog::buttons() tuple has {tuple_len} entries, but {label} dialog requires exactly {exp}"
                        ),
                    ));
                }
                None => {
                    return Err(Error::at(
                        chain.terminal_span,
                        format!(
                            "Dialog kind {eff_kind} does not accept custom '.buttons()' tuple labels"
                        ),
                    ));
                }
                _ => {}
            }
        }

        Ok((
            ParsedDialogOptions {
                kind_num,
                effective_flags,
                effective_temp_slot: (effective_flags >> 4) & 7,
                explicit_temp_specified,
                button_count,
                buttons_tuple_len,
            },
            parts,
        ))
    }

    pub(super) fn format_dialog_builder_with_extra(
        &self,
        chain: &BuilderChain<'_>,
        override_kind: Option<&str>,
        extra_temp: Option<u8>,
    ) -> Result<String> {
        let (opts, parts) = self.parse_dialog_builder_parts(chain, override_kind.is_some())?;
        let mut air_parts = Vec::new();
        if let Some(k) = override_kind {
            air_parts.push(format!("kind: {k}"));
        } else if let Some(kn) = opts.kind_num
            && !parts.iter().any(|(k, _, _)| *k == "kind_raw")
        {
            air_parts.push(format!("kind: {kn}"));
        }
        for (key, expr, span) in parts {
            match (key, expr) {
                ("kind_raw", Some(e)) => {
                    let kn = self.eval_builtin_int(e, "Dialog kind", 0, 255)?;
                    air_parts.push(format!("kind: {kn}"));
                }
                (
                    "title" | "message" | "text" | "mode4_str" | "button1" | "button2" | "button3",
                    Some(e),
                ) => {
                    air_parts.push(self.resolve_dialog_str_arg(e, key, span)?);
                }
                ("buttons", Some(V2Expr::Tuple(_, elems))) => {
                    let btn_fields = ["button1", "button2", "button3"];
                    for (idx, elem) in elems.iter().enumerate() {
                        air_parts.push(self.resolve_dialog_str_arg(
                            elem,
                            btn_fields[idx],
                            elem.span(),
                        )?);
                    }
                }
                ("temp" | "icon_mode" | "flags", Some(e)) => {
                    let n = self.eval_const_i16(e)?;
                    air_parts.push(format!("{key}: {n}"));
                }
                ("inform_true", None) => air_parts.push("inform: true".to_owned()),
                ("non_modal_true", None) => air_parts.push("non_modal: true".to_owned()),
                _ => unreachable!(),
            }
        }
        if let Some(t) = extra_temp {
            air_parts.push(format!("temp: {t}"));
        }
        Ok(format!("dialog({})", air_parts.join(", ")))
    }

    pub(super) fn format_dialog_builder(&self, chain: &BuilderChain<'_>) -> Result<String> {
        self.format_dialog_builder_with_extra(chain, None, None)
    }

    // -------------------------------------------------------------------------
    // 7. CreateObject
    // -------------------------------------------------------------------------

    pub(super) fn format_create_object_builder(
        &self,
        chain: &BuilderChain<'_>,
    ) -> Result<(String, ValueType)> {
        let (is_typed, guid, result_ty) = match chain.ctor {
            "typed" => {
                expect_arity(
                    chain.ctor_args,
                    0,
                    chain.ctor_span,
                    "CreateObject::typed::<T>()",
                )?;
                if chain.ctor_type_args.len() != 1 {
                    return Err(Error::at(
                        chain.ctor_span,
                        "CreateObject::typed::<T>() expects exactly 1 object type argument",
                    ));
                }
                let V2Type::Named(ref obj_name) = chain.ctor_type_args[0] else {
                    return Err(Error::at(
                        chain.ctor_span,
                        "CreateObject::typed::<T>() expects an imported object type name",
                    ));
                };
                let schema = self
                    .env
                    .lookup_object_schema(&self.owner_module, obj_name, self.in_object_scope)
                    .ok_or_else(|| {
                        Error::at(
                            chain.ctor_span,
                            format!(
                                "unknown object type '{obj_name}' in 'CreateObject::typed::<{obj_name}>()'"
                            ),
                        )
                    })?;
                (
                    true,
                    schema.master_guid,
                    ValueType::ObjectRef(schema.canonical_key.clone()),
                )
            }
            "new" => {
                reject_type_args(chain.ctor_type_args, chain.ctor_span, "CreateObject::new()")?;
                let [g] = expect_arity(
                    chain.ctor_args,
                    1,
                    chain.ctor_span,
                    "CreateObject::new(guid)",
                )?
                else {
                    unreachable!()
                };
                (
                    false,
                    self.resolve_guid_expr(&g.value)?,
                    ValueType::ObjectId,
                )
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown CreateObject constructor 'CreateObject::{other}()' (expected 'new(guid)' or 'typed::<T>()')"
                    ),
                ));
            }
        };

        let mut mode = "here".to_owned();
        let mut saw_mode = false;
        let mut flags = 0u8;
        let mut saw_flags = false;
        let mut local: Option<(Span, String)> = None;

        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("CreateObject::{m}()"))?;
            match m {
                "at" | "mode" => {
                    if saw_mode {
                        return Err(Error::at(mspan, "duplicate 'CreateObject::at()' modifier"));
                    }
                    saw_mode = true;
                    let [a] = expect_arity(args, 1, mspan, "CreateObject::at(mode)")? else {
                        unreachable!()
                    };
                    mode = match &a.value {
                        V2Expr::Ident(_, name)
                            if self.const_item(name).is_none()
                                && (matches!(
                                    name.as_str(),
                                    "ahead"
                                        | "my_slot"
                                        | "stack_ahead"
                                        | "stack_slot"
                                        | "here"
                                        | "off_lot"
                                        | "param_pos"
                                        | "my_slot_2"
                                        | "my_slot_3"
                                        | "stack_slot_2"
                                        | "stack_slot_3"
                                        | "stack_slot_4"
                                ) || self.lookup_var(name).is_none()) =>
                        {
                            name.clone()
                        }
                        other => self
                            .eval_builtin_int(other, "CreateObject mode", 0, 255)?
                            .to_string(),
                    };
                }
                "flags" => {
                    if saw_flags {
                        return Err(Error::at(
                            mspan,
                            "duplicate 'CreateObject::flags()' modifier",
                        ));
                    }
                    saw_flags = true;
                    let [a] = expect_arity(args, 1, mspan, "CreateObject::flags(f)")? else {
                        unreachable!()
                    };
                    let f = self.eval_builtin_int(&a.value, "CreateObject flags", 0, 255)?;
                    flags = f as u8;
                }
                "local" => {
                    if local.is_some() {
                        return Err(Error::at(
                            mspan,
                            "duplicate 'CreateObject::local()' modifier",
                        ));
                    }
                    let [a] = expect_arity(args, 1, mspan, "CreateObject::local(var)")? else {
                        unreachable!()
                    };
                    local = Some((
                        a.span,
                        self.builtin_local_arg(&a.value, "CreateObject::local()")?,
                    ));
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown CreateObject modifier '.{other}()' (expected '.at()', '.flags()', or '.local()')"
                        ),
                    ));
                }
            }
        }

        let reads_local = matches!(mode.as_str(), "local_pos" | "turned" | "8" | "9");
        let local_text = match (reads_local, local) {
            (true, Some((_, air))) => format!(", local: {air}"),
            (true, None) => {
                return Err(Error::at(
                    chain.terminal_span,
                    format!("CreateObject mode '{mode}' reads a local; pass '.local(var)'"),
                ));
            }
            (false, Some((lspan, _))) => {
                return Err(Error::at(
                    lspan,
                    format!("CreateObject mode '{mode}' does not read '.local()'"),
                ));
            }
            (false, None) => String::new(),
        };
        if is_typed && (flags & 0x04) != 0 {
            return Err(Error::at(
                chain.terminal_span,
                "CreateObject::typed::<T>() cannot set FROM_RECORD flag (0x04), which overrides T's GUID from a neighbor record at runtime; use CreateObject::new(0).flags(CreateFlags::FromRecord)",
            ));
        }
        Ok((
            format!("create_object({guid:#010x}, mode: {mode}, flags: {flags:#04x}{local_text})"),
            result_ty,
        ))
    }

    // -------------------------------------------------------------------------
    // 8. PlaySound
    // -------------------------------------------------------------------------

    pub(super) fn format_play_sound_builder(
        &self,
        chain: &BuilderChain<'_>,
    ) -> Result<(String, bool)> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "PlaySound")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "PlaySound::play()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown PlaySound constructor 'PlaySound::{}()' (expected 'PlaySound::new(sound)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "play" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown PlaySound terminal '.{}()' (expected '.play()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "PlaySound::play()",
        )?;
        let [sound_arg] =
            expect_arity(chain.ctor_args, 1, chain.ctor_span, "PlaySound::new(sound)")?
        else {
            unreachable!()
        };
        let sound_id = self.resolve_sound_expr(&sound_arg.value)?;
        let mut target_arg: Option<&CallArg> = None;
        let mut flags_arg: Option<&CallArg> = None;
        let mut pads: Vec<(u8, u8)> = Vec::new();
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("PlaySound::{m}()"))?;
            match m {
                "on" => {
                    let [a] = expect_arity(args, 1, mspan, "PlaySound::on(target)")? else {
                        unreachable!()
                    };
                    set_once(&mut target_arg, a, mspan, "PlaySound", "on")?;
                }
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "PlaySound::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "PlaySound", "flags")?;
                }
                "pad" => {
                    self.collect_pad_modifier("PlaySound", args, mspan, &[0, 1, 4], &mut pads)?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown PlaySound modifier '.{other}()' (expected '.on()', '.flags()', or '.pad()')"
                        ),
                    ));
                }
            }
        }
        let pad_suffix = format_pad_suffix(&mut pads);
        let on_self = self.sound_targets_self(target_arg);
        let on_stack = match target_arg {
            Some(t) => self.sound_target_is_stack_obj("PlaySound", &t.value)?,
            None => matches!(self.tree_ctx, TreeContext::SimOnObject { .. }),
        };
        let Some(f) = flags_arg else {
            let target = if on_stack { "stack_obj" } else { "false" };
            return Ok((
                format!("play_sound({sound_id}, {target}){pad_suffix}"),
                on_self,
            ));
        };
        let flags = self.eval_builtin_int(&f.value, "PlaySound flags", 0, 255)?;
        if flags & 0x02 != 0 {
            return Err(Error::at(
                f.span,
                "PlaySound flags 0x02 selects the stack object; pass '.on(stack_obj)' instead",
            ));
        }
        let flags = flags | if on_stack { 0x02 } else { 0 };
        if flags == 0xFF {
            return Err(Error::at(
                f.span,
                "PlaySound flags 0xFD with the stack object as target encode as 0xFF, which the VM plays on the running object",
            ));
        }
        Ok((
            format!("play_sound({sound_id}, flags: {flags}){pad_suffix}"),
            on_self,
        ))
    }

    fn collect_pad_modifier(
        &self,
        prim: &str,
        args: &[CallArg],
        span: Span,
        spelled: &[u8],
        pads: &mut Vec<(u8, u8)>,
    ) -> Result<()> {
        let [idx_arg, val_arg] =
            expect_arity(args, 2, span, &format!("{prim}::pad(byte_idx, val)"))?
        else {
            unreachable!()
        };
        let index =
            self.eval_builtin_int(&idx_arg.value, &format!("{prim} pad index"), 0, 7)? as u8;
        if spelled.contains(&index) {
            return Err(Error::at(
                idx_arg.span,
                format!(
                    "{prim}: operand byte {index} is spelled by the builder's arguments, not '.pad({index}, ...)'"
                ),
            ));
        }
        if pads.iter().any(|(i, _)| *i == index) {
            return Err(Error::at(
                idx_arg.span,
                format!("{prim}: '.pad({index}, ...)' is given twice"),
            ));
        }
        let value =
            self.eval_builtin_int(&val_arg.value, &format!("{prim} pad({index})"), 0, 255)? as u8;
        pads.push((index, value));
        Ok(())
    }

    // -------------------------------------------------------------------------
    // 9. SetToNext
    // -------------------------------------------------------------------------

    fn format_set_to_next_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "SetToNext")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "SetToNext::step()",
        )?;
        if chain.terminal != "step" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown SetToNext terminal '.{}()' (expected '.step()' or '.step(&mut cursor)')",
                    chain.terminal
                ),
            ));
        }
        let mut guid_arg: Option<&CallArg> = None;
        let mut local_arg: Option<&CallArg> = None;
        let mode: i64 = match chain.ctor {
            "all" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "SetToNext::all()")?;
                0
            }
            "person" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "SetToNext::person()")?;
                1
            }
            "non_person" => {
                expect_arity(
                    chain.ctor_args,
                    0,
                    chain.ctor_span,
                    "SetToNext::non_person()",
                )?;
                2
            }
            "part" | "tile" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "SetToNext::part()")?;
                3
            }
            "guid" => {
                let [g] =
                    expect_arity(chain.ctor_args, 1, chain.ctor_span, "SetToNext::guid(guid)")?
                else {
                    unreachable!()
                };
                guid_arg = Some(g);
                4
            }
            "neighbor" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "SetToNext::neighbor()")?;
                5
            }
            "category" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "SetToNext::category()")?;
                6
            }
            "neighbor_guid" => {
                let [g] = expect_arity(
                    chain.ctor_args,
                    1,
                    chain.ctor_span,
                    "SetToNext::neighbor_guid(guid)",
                )?
                else {
                    unreachable!()
                };
                guid_arg = Some(g);
                7
            }
            "on_tile" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "SetToNext::on_tile()")?;
                8
            }
            "beside" => {
                let [l] = expect_arity(
                    chain.ctor_args,
                    1,
                    chain.ctor_span,
                    "SetToNext::beside(local)",
                )?
                else {
                    unreachable!()
                };
                local_arg = Some(l);
                9
            }
            "career" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "SetToNext::career()")?;
                10
            }
            "family" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "SetToNext::family()")?;
                12
            }
            "mode" => {
                let [m] = expect_arity(chain.ctor_args, 1, chain.ctor_span, "SetToNext::mode(m)")?
                else {
                    unreachable!()
                };
                self.eval_builtin_int(&m.value, "SetToNext mode", 0, 12)?
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!("unknown SetToNext constructor 'SetToNext::{other}()'"),
                ));
            }
        };

        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("SetToNext::{m}()"))?;
            match m {
                "guid" => {
                    let [a] = expect_arity(args, 1, mspan, "SetToNext::guid(g)")? else {
                        unreachable!()
                    };
                    set_once(&mut guid_arg, a, mspan, "SetToNext", "guid")?;
                }
                "beside" | "local" => {
                    let [a] = expect_arity(args, 1, mspan, "SetToNext::beside(local)")? else {
                        unreachable!()
                    };
                    set_once(&mut local_arg, a, mspan, "SetToNext", "beside")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!("unknown SetToNext modifier '.{other}()'"),
                    ));
                }
            }
        }

        let mut air = format!("set_to_next({mode}");
        if let Some(arg) = guid_arg {
            let guid = self.resolve_guid_expr(&arg.value)?;
            let _ = write!(air, ", guid: {guid:#010x}");
        }
        let writes_stack_obj = match chain.terminal_args {
            [] => true,
            [arg] => {
                let inner = require_mut_ref(arg, "SetToNext::step(&mut cursor)")?;
                let dest = self.set_to_next_dest(inner)?;
                let _ = write!(air, ", dest: {dest}");
                dest == "stack_obj"
            }
            _ => {
                return Err(Error::at(
                    chain.terminal_span,
                    "SetToNext::step() expects 0 arguments or 1 '&mut cursor'",
                ));
            }
        };
        if writes_stack_obj {
            self.cursor_moved_here = true;
            self.stack_obj_may_be_self = true;
        }
        match (mode, local_arg) {
            (9, Some(arg)) => {
                let local = match &arg.value {
                    V2Expr::Ident(_, name) => match self.lookup_var(name) {
                        Some(Binding::Local { air_name, ty }) if ty.is_object_handle() => {
                            air_name.clone()
                        }
                        _ => self.builtin_local_arg(&arg.value, "SetToNext::beside()")?,
                    },
                    _ => self.builtin_local_arg(&arg.value, "SetToNext::beside()")?,
                };
                let _ = write!(air, ", local: {local}");
            }
            (9, None) => {
                return Err(Error::at(
                    chain.terminal_span,
                    "SetToNext mode 9 (beside) requires a local object argument",
                ));
            }
            (_, Some(arg)) => {
                return Err(Error::at(
                    arg.span,
                    "only SetToNext::beside() reads a local",
                ));
            }
            _ => {}
        }
        air.push(')');
        Ok(air)
    }

    // -------------------------------------------------------------------------
    // 10. PushInteraction
    // -------------------------------------------------------------------------

    fn format_push_interaction_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "PushInteraction")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "PushInteraction::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown PushInteraction constructor 'PushInteraction::{}()' (expected 'new(menu, object)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown PushInteraction terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "PushInteraction::run()",
        )?;
        let (menu_arg, obj_arg): (Option<&CallArg>, Option<&CallArg>) = match chain.ctor_args {
            [] => (None, None),
            [m] => (Some(m), None),
            [m, o] => (Some(m), Some(o)),
            _ => {
                return Err(Error::at(
                    chain.ctor_span,
                    "PushInteraction::new() expects (menu, object) (or 0..=2 arguments)",
                ));
            }
        };
        let mut priority_arg: Option<&CallArg> = None;
        let mut flags_arg: Option<&CallArg> = None;
        let mut icon_arg: Option<&CallArg> = None;
        let mut pads: Vec<(u8, u8)> = Vec::new();
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("PushInteraction::{m}()"))?;
            match m {
                "priority" => {
                    let [a] = expect_arity(args, 1, mspan, "PushInteraction::priority(p)")? else {
                        unreachable!()
                    };
                    set_once(&mut priority_arg, a, mspan, "PushInteraction", "priority")?;
                }
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "PushInteraction::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "PushInteraction", "flags")?;
                }
                "icon" => {
                    let [a] = expect_arity(args, 1, mspan, "PushInteraction::icon(local)")? else {
                        unreachable!()
                    };
                    set_once(&mut icon_arg, a, mspan, "PushInteraction", "icon")?;
                }
                "pad" => {
                    let spelled: &[u8] = if icon_arg.is_some() {
                        &[0, 1, 2, 3, 4]
                    } else {
                        &[0, 1, 2, 3]
                    };
                    self.collect_pad_modifier("PushInteraction", args, mspan, spelled, &mut pads)?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown PushInteraction modifier '.{other}()' (expected '.priority()', '.flags()', '.icon()', or '.pad()')"
                        ),
                    ));
                }
            }
        }
        // Re-check pad against byte 4 if `.icon()` appeared after `.pad(4, ...)`.
        if icon_arg.is_some() && pads.iter().any(|(i, _)| *i == 4) {
            return Err(Error::at(
                chain.terminal_span,
                "PushInteraction: operand byte 4 is spelled by '.icon()', not '.pad(4, ...)'",
            ));
        }
        let pad_suffix = format_pad_suffix(&mut pads);

        // Object handle / slot resolution (same semantics as legacy `push_interaction`).
        let slot_object = match obj_arg {
            Some(CallArg {
                value: V2Expr::Ident(_, name),
                ..
            }) => match self.lookup_var(name) {
                Some(Binding::Local { air_name, ty }) if ty.is_object_handle() => {
                    slot_word(air_name)
                }
                _ => None,
            },
            Some(CallArg {
                value: V2Expr::Index { span, base, index },
                ..
            }) if matches!(base.as_ref(), V2Expr::Ident(_, n) if n == "local")
                && self.lookup_var("local").is_none() =>
            {
                let (air, _) = self.read_frame_local_slot(*span, index)?;
                air.strip_prefix("local[")
                    .and_then(|r| r.strip_suffix(']'))
                    .and_then(|d| d.parse::<u8>().ok())
            }
            _ => None,
        };
        if slot_object.is_some()
            && let Some(f) = flags_arg
            && self.eval_builtin_int(&f.value, "PushInteraction flags", 0, 255)? & 0x02 != 0
        {
            return Err(Error::at(
                f.span,
                "PushInteraction flags 0x02 is implied by an object handle or 'local[N]'; leave it out",
            ));
        }
        let pinned_object = match obj_arg {
            Some(a)
                if slot_object.is_none()
                    && self
                        .eval_builtin_int(&a.value, "PushInteraction object", 0, 255)
                        .is_err() =>
            {
                if self.checking_discarded == 0 {
                    self.pin_span.get_or_insert(a.span);
                    if self.raw_span.is_some() {
                        return Err(Error::at(a.span, RAW_WITH_PIN));
                    }
                    if self.slot_span.is_some() {
                        return Err(Error::at(a.span, SLOT_WITH_PIN));
                    }
                }
                let (obj, ty) = self.lower_value_expr(&a.value)?;
                if !ty.is_object_handle() {
                    return Err(Error::at(
                        a.span,
                        format!(
                            "PushInteraction object expects an object handle or a constant parameter index, found '{}'",
                            self.env.display_value_type(&ty)
                        ),
                    ));
                }
                if let Some(f) = flags_arg {
                    let flags = self.eval_builtin_int(&f.value, "PushInteraction flags", 0, 255)?;
                    if flags & 0x02 != 0 {
                        return Err(Error::at(
                            f.span,
                            "PushInteraction flags 0x02 is implied by an object handle; leave it out",
                        ));
                    }
                }
                self.line(format!("local[{PIN_SLOT}] := {obj};"));
                true
            }
            _ => false,
        };
        let implied_bits = (if icon_arg.is_some() { 0x01i64 } else { 0 })
            | (if pinned_object || slot_object.is_some() {
                0x02
            } else {
                0
            });
        if let Some(a) = flags_arg {
            let flags = self.eval_builtin_int(&a.value, "PushInteraction flags", 0, 255)?;
            for &(bit, why) in &[
                (
                    0x01i64,
                    "reads the icon from a local; use '.icon(var)' instead",
                ),
                (
                    0x02,
                    "reads the object from a local slot; pass an object handle or 'local[N]' instead",
                ),
            ] {
                if flags & bit != 0 && implied_bits & bit == 0 {
                    return Err(Error::at(
                        a.span,
                        format!("PushInteraction flags {bit:#04x} {why}"),
                    ));
                }
            }
        }
        let mut parts = Vec::new();
        if let Some(m) = menu_arg {
            let v = self.eval_builtin_int(&m.value, "PushInteraction menu", 0, 255)?;
            parts.push(format!("menu: {v}"));
        }
        if let Some(o) = obj_arg {
            if pinned_object {
                parts.push(format!("object: {PIN_SLOT}"));
            } else if let Some(n) = slot_object {
                parts.push(format!("object: {n}"));
            } else {
                let v = self.eval_builtin_int(&o.value, "PushInteraction object", 0, 255)?;
                parts.push(format!("object: {v}"));
            }
        }
        if let Some(p) = priority_arg {
            let v = self.eval_builtin_int(&p.value, "PushInteraction priority", 0, 255)?;
            parts.push(format!("priority: {v}"));
        }
        match flags_arg {
            Some(f) => {
                let v = self.eval_builtin_int(&f.value, "PushInteraction flags", 0, 255)?
                    | implied_bits;
                parts.push(format!("flags: {v}"));
            }
            None if implied_bits != 0 => {
                parts.push(format!("flags: {implied_bits}"));
            }
            None => {}
        }
        if let Some(i) = icon_arg {
            let air = self.push_icon_local(&i.value, obj_arg, pinned_object)?;
            parts.push(format!("icon: {air}"));
        }
        Ok(format!(
            "push_interaction({}){pad_suffix}",
            parts.join(", ")
        ))
    }

    // -------------------------------------------------------------------------
    // 11. RunTreeByName
    // -------------------------------------------------------------------------

    fn format_run_tree_by_name_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "RunTreeByName")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "RunTreeByName::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown RunTreeByName constructor 'RunTreeByName::{}()' (expected 'new(table, index)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown RunTreeByName terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "RunTreeByName::run()",
        )?;
        let [table_arg, index_arg] = expect_arity(
            chain.ctor_args,
            2,
            chain.ctor_span,
            "RunTreeByName::new(table, index)",
        )?
        else {
            unreachable!()
        };
        let mut mode_arg: Option<&CallArg> = None;
        let mut global = false;
        let mut temp_args: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("RunTreeByName::{m}()"))?;
            match m {
                "mode" => {
                    let [a] = expect_arity(args, 1, mspan, "RunTreeByName::mode(m)")? else {
                        unreachable!()
                    };
                    set_once(&mut mode_arg, a, mspan, "RunTreeByName", "mode")?;
                }
                "global" => {
                    let g = match args {
                        [] => true,
                        [a] => self.eval_const_bool_required(&a.value, a.span)?,
                        _ => {
                            return Err(Error::at(
                                mspan,
                                "RunTreeByName::global() expects 0 arguments or 1 bool",
                            ));
                        }
                    };
                    global = g;
                }
                "args" => {
                    let [a] = expect_arity(args, 1, mspan, "RunTreeByName::args([...])")? else {
                        unreachable!()
                    };
                    set_once(&mut temp_args, a, mspan, "RunTreeByName", "args")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown RunTreeByName modifier '.{other}()' (expected '.mode()', '.global()', or '.args()')"
                        ),
                    ));
                }
            }
        }
        self.check_prim_self_effect(
            "run_tree_by_name",
            PrimSelfEffect::MutatesBoth,
            chain.terminal_span,
        )?;
        let table = self.eval_builtin_int(&table_arg.value, "RunTreeByName table", 0, 65535)?;
        let index = self.eval_builtin_int(&index_arg.value, "RunTreeByName index", 0, 255)?;
        let mode = match mode_arg {
            Some(a) => self.eval_builtin_int(&a.value, "RunTreeByName mode", 0, 255)?,
            None => 0,
        };
        if let Some(targs) = temp_args {
            self.stage_builtin_array_temps("RunTreeByName", targs)?;
        }
        Ok(format!(
            "run_tree_by_name(table: {table}, index: {index}, mode: {mode}, global: {global})"
        ))
    }

    // -------------------------------------------------------------------------
    // 12. Inventory (Manage Inventory opcode 51)
    // -------------------------------------------------------------------------

    fn format_inventory_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Inventory")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Inventory::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Inventory constructor 'Inventory::{}()' (expected 'new(op, kind, guid)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Inventory terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "Inventory::run()",
        )?;
        let [op_arg, kind_arg, guid_arg] = expect_arity(
            chain.ctor_args,
            3,
            chain.ctor_span,
            "Inventory::new(op, kind, guid)",
        )?
        else {
            unreachable!()
        };
        let mut flags_arg: Option<&CallArg> = None;
        let mut inv_temp_args: Vec<(&str, &CallArg)> = Vec::new();
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Inventory::{m}()"))?;
            match m {
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "Inventory::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "Inventory", "flags")?;
                }
                k @ ("owner" | "count" | "index" | "neighbor") => {
                    let [a] = expect_arity(args, 1, mspan, &format!("Inventory::{k}(val)"))? else {
                        unreachable!()
                    };
                    if inv_temp_args.iter().any(|(prev, _)| *prev == k) {
                        return Err(Error::at(
                            mspan,
                            format!("duplicate 'Inventory::{k}()' modifier"),
                        ));
                    }
                    inv_temp_args.push((k, a));
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Inventory modifier '.{other}()' (expected '.flags()', '.owner()', '.count()', '.index()', or '.neighbor()')"
                        ),
                    ));
                }
            }
        }
        self.check_prim_self_effect(
            "manage_inventory",
            PrimSelfEffect::MutatesMe,
            chain.terminal_span,
        )?;
        let op = self.eval_builtin_int(&op_arg.value, "Inventory op", 0, 255)?;
        let kind = self.eval_builtin_int(&kind_arg.value, "Inventory kind", 0, 255)?;
        let flags = match flags_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Inventory flags", 0, 65535)?,
            None => 0,
        };
        let guid = self.resolve_guid_expr(&guid_arg.value)?;
        if !inv_temp_args.is_empty() {
            let mut pairs: Vec<(usize, &V2Expr, Span)> = Vec::with_capacity(inv_temp_args.len());
            for &(key, arg) in &inv_temp_args {
                let dst: usize = match key {
                    "owner" => {
                        if flags & 0x2000 == 0 {
                            return Err(Error::at(
                                arg.span,
                                "Inventory::owner() requires flags bit 0x2000 (OWNER_IN_TEMP_4)",
                            ));
                        }
                        4
                    }
                    "count" => {
                        if op > 2 || flags & 0x0002 == 0 {
                            return Err(Error::at(
                                arg.span,
                                "Inventory::count() requires op 0..=2 and flags bit 0x0002 (COUNT_IN_TEMP)",
                            ));
                        }
                        usize::try_from((flags >> 2) & 3).unwrap_or(0)
                    }
                    "index" => {
                        if op != 2 && op != 4 {
                            return Err(Error::at(
                                arg.span,
                                "Inventory::index() is only read by op 2 (remove at index) and op 4 (next token)",
                            ));
                        }
                        usize::try_from((flags >> 8) & 3).unwrap_or(0)
                    }
                    "neighbor" => {
                        if op != 5 && op != 6 {
                            return Err(Error::at(
                                arg.span,
                                "Inventory::neighbor() is only read by op 5 and op 6",
                            ));
                        }
                        0
                    }
                    _ => unreachable!(),
                };
                if pairs.iter().any(|(prev, _, _)| *prev == dst) {
                    return Err(Error::at(
                        arg.span,
                        format!(
                            "Inventory::{key}() writes temp[{dst}], which is already targeted by another modifier"
                        ),
                    ));
                }
                pairs.push((dst, &arg.value, arg.span));
            }
            self.stage_builtin_temp_pairs("Inventory", &pairs)?;
        }
        Ok(format!(
            "manage_inventory(op: {op}, kind: {kind}, flags: {flags}, guid: {guid:#010x})"
        ))
    }

    // -------------------------------------------------------------------------
    // 13. Headline (Set Balloon/Headline opcode 32)
    // -------------------------------------------------------------------------

    fn format_headline_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Headline")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Headline::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Headline constructor 'Headline::{}()' (expected 'new(kind, index)')",
                    chain.ctor
                ),
            ));
        }
        if !matches!(chain.terminal, "run" | "show") {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Headline terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "Headline::run()",
        )?;
        let [kind_arg, index_arg] = expect_arity(
            chain.ctor_args,
            2,
            chain.ctor_span,
            "Headline::new(kind, index)",
        )?
        else {
            unreachable!()
        };
        let mut duration_arg: Option<&CallArg> = None;
        let mut options_arg: Option<&CallArg> = None;
        let mut on_stack_obj = false;
        let mut local_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Headline::{m}()"))?;
            match m {
                "duration" => {
                    let [a] = expect_arity(args, 1, mspan, "Headline::duration(d)")? else {
                        unreachable!()
                    };
                    set_once(&mut duration_arg, a, mspan, "Headline", "duration")?;
                }
                "options" => {
                    let [a] = expect_arity(args, 1, mspan, "Headline::options(o)")? else {
                        unreachable!()
                    };
                    set_once(&mut options_arg, a, mspan, "Headline", "options")?;
                }
                "on_stack_obj" => {
                    let b = match args {
                        [] => true,
                        [a] => self.eval_const_bool_required(&a.value, a.span)?,
                        _ => {
                            return Err(Error::at(
                                mspan,
                                "Headline::on_stack_obj() expects 0 arguments or 1 bool",
                            ));
                        }
                    };
                    on_stack_obj = b;
                }
                "local" => {
                    let [a] = expect_arity(args, 1, mspan, "Headline::local(var)")? else {
                        unreachable!()
                    };
                    set_once(&mut local_arg, a, mspan, "Headline", "local")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Headline modifier '.{other}()' (expected '.duration()', '.options()', '.on_stack_obj()', or '.local()')"
                        ),
                    ));
                }
            }
        }
        let eff = if on_stack_obj {
            PrimSelfEffect::MutatesStackObj
        } else {
            PrimSelfEffect::MutatesMe
        };
        self.check_prim_self_effect("set_headline", eff, chain.terminal_span)?;
        let kind = self.eval_builtin_int(&kind_arg.value, "Headline kind", 0, 255)?;
        let index = self.eval_builtin_int(&index_arg.value, "Headline index", 0, 255)?;
        let duration = match duration_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Headline duration", -32768, 32767)?,
            None => 0,
        };
        let options = match options_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Headline options", 0, 65535)?,
            None => 0,
        };
        let mut parts = vec![
            format!("kind: {kind}"),
            format!("index: {index}"),
            format!("duration: {duration}"),
            format!("options: {options}"),
            format!("stack_obj: {on_stack_obj}"),
        ];
        if let Some(a) = local_arg {
            let loc = self.builtin_local_arg(&a.value, "Headline::local()")?;
            parts.push(format!("local: {loc}"));
        }
        Ok(format!("set_headline({})", parts.join(", ")))
    }

    // -------------------------------------------------------------------------
    // 14. SpecialEffect
    // -------------------------------------------------------------------------

    fn format_special_effect_builder(&self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "SpecialEffect")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "SpecialEffect::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown SpecialEffect constructor 'SpecialEffect::{}()' (expected 'new(kind)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown SpecialEffect terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "SpecialEffect::run()",
        )?;
        let [kind_arg] = expect_arity(
            chain.ctor_args,
            1,
            chain.ctor_span,
            "SpecialEffect::new(kind)",
        )?
        else {
            unreachable!()
        };
        let mut duration_arg: Option<&CallArg> = None;
        let mut size_arg: Option<&CallArg> = None;
        let mut flags_arg: Option<&CallArg> = None;
        let mut str_index_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("SpecialEffect::{m}()"))?;
            match m {
                "duration" => {
                    let [a] = expect_arity(args, 1, mspan, "SpecialEffect::duration(d)")? else {
                        unreachable!()
                    };
                    set_once(&mut duration_arg, a, mspan, "SpecialEffect", "duration")?;
                }
                "size" => {
                    let [a] = expect_arity(args, 1, mspan, "SpecialEffect::size(s)")? else {
                        unreachable!()
                    };
                    set_once(&mut size_arg, a, mspan, "SpecialEffect", "size")?;
                }
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "SpecialEffect::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "SpecialEffect", "flags")?;
                }
                "str_index" => {
                    let [a] = expect_arity(args, 1, mspan, "SpecialEffect::str_index(i)")? else {
                        unreachable!()
                    };
                    set_once(&mut str_index_arg, a, mspan, "SpecialEffect", "str_index")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown SpecialEffect modifier '.{other}()' (expected '.duration()', '.size()', '.flags()', or '.str_index()')"
                        ),
                    ));
                }
            }
        }
        let duration = match duration_arg {
            Some(a) => self.eval_builtin_int(&a.value, "SpecialEffect duration", -32768, 32767)?,
            None => 0,
        };
        let kind = self.eval_builtin_int(&kind_arg.value, "SpecialEffect kind", 0, 255)?;
        let size = match size_arg {
            Some(a) => self.eval_builtin_int(&a.value, "SpecialEffect size", 0, 255)?,
            None => 0,
        };
        let flags = match flags_arg {
            Some(a) => {
                let f = self.eval_builtin_int(&a.value, "SpecialEffect flags", 0, 255)?;
                if f & 0x20 != 0 {
                    return Err(Error::at(
                        a.span,
                        "SpecialEffect flags 0x20 reads the duration from a local slot, which v2 cannot name",
                    ));
                }
                f
            }
            None => 0,
        };
        let str_index = match str_index_arg {
            Some(a) => self.eval_builtin_int(&a.value, "SpecialEffect str_index", 0, 255)?,
            None => 0,
        };
        Ok(format!(
            "special_effect(duration: {duration}, kind: {kind}, size: {size}, flags: {flags}, str_index: {str_index})"
        ))
    }

    // -------------------------------------------------------------------------
    // 15. ChangeSuit
    // -------------------------------------------------------------------------

    fn format_change_suit_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "ChangeSuit")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "ChangeSuit::run()",
        )?;
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown ChangeSuit terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "ChangeSuit::run()",
        )?;
        let remove = match chain.ctor {
            "wear" | "new" => false,
            "remove" => true,
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown ChangeSuit constructor 'ChangeSuit::{other}()' (expected 'wear(index, scope)' or 'remove(index, scope)')"
                    ),
                ));
            }
        };
        let [index_arg, scope_arg] = expect_arity(
            chain.ctor_args,
            2,
            chain.ctor_span,
            &format!("ChangeSuit::{}(index, scope)", chain.ctor),
        )?
        else {
            unreachable!()
        };
        if let Some(&(other, _, _, mspan)) = chain.modifiers.first() {
            return Err(Error::at(
                mspan,
                format!("unknown ChangeSuit modifier '.{other}()'"),
            ));
        }
        self.check_prim_self_effect(
            "change_suit",
            PrimSelfEffect::MutatesMe,
            chain.terminal_span,
        )?;
        let index = self.eval_builtin_int(&index_arg.value, "ChangeSuit index", 0, 255)?;
        let scope = self.eval_builtin_int(&scope_arg.value, "ChangeSuit scope", 0, 255)?;
        if remove {
            Ok(format!(
                "change_suit(index: {index}, scope: {scope}, remove: true)"
            ))
        } else {
            Ok(format!("change_suit(index: {index}, scope: {scope})"))
        }
    }

    // -------------------------------------------------------------------------
    // 16. FindLocation
    // -------------------------------------------------------------------------

    fn format_find_location_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "FindLocation")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "FindLocation::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown FindLocation constructor 'FindLocation::{}()' (expected 'new(mode)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown FindLocation terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "FindLocation::run()",
        )?;
        let [mode_arg] = expect_arity(
            chain.ctor_args,
            1,
            chain.ctor_span,
            "FindLocation::new(mode)",
        )?
        else {
            unreachable!()
        };
        let mut flags_arg: Option<&CallArg> = None;
        let mut local_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("FindLocation::{m}()"))?;
            match m {
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "FindLocation::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "FindLocation", "flags")?;
                }
                "local" => {
                    let [a] = expect_arity(args, 1, mspan, "FindLocation::local(var)")? else {
                        unreachable!()
                    };
                    set_once(&mut local_arg, a, mspan, "FindLocation", "local")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown FindLocation modifier '.{other}()' (expected '.flags()' or '.local()')"
                        ),
                    ));
                }
            }
        }
        self.check_prim_self_effect(
            "find_location",
            PrimSelfEffect::MutatesMe,
            chain.terminal_span,
        )?;
        let mode = self.eval_builtin_int(&mode_arg.value, "FindLocation mode", 0, 255)?;
        let flags = match flags_arg {
            Some(a) => self.eval_builtin_int(&a.value, "FindLocation flags", 0, 255)?,
            None => 0,
        };
        let mut parts = vec![format!("mode: {mode}"), format!("flags: {flags}")];
        if let Some(a) = local_arg {
            let loc = self.builtin_local_arg(&a.value, "FindLocation::local()")?;
            parts.push(format!("local: {loc}"));
        }
        Ok(format!("find_location({})", parts.join(", ")))
    }

    // -------------------------------------------------------------------------
    // 17. Reach
    // -------------------------------------------------------------------------

    fn format_reach_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Reach")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Reach::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Reach constructor 'Reach::{}()' (expected 'new(mode)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Reach terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(chain.terminal_args, 0, chain.terminal_span, "Reach::run()")?;
        let [mode_arg] = expect_arity(chain.ctor_args, 1, chain.ctor_span, "Reach::new(mode)")?
        else {
            unreachable!()
        };
        let mut moves = false;
        let mut slot_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Reach::{m}()"))?;
            match m {
                "moves" => {
                    let b = match args {
                        [] => true,
                        [a] => self.eval_const_bool_required(&a.value, a.span)?,
                        _ => {
                            return Err(Error::at(
                                mspan,
                                "Reach::moves() expects 0 arguments or 1 bool",
                            ));
                        }
                    };
                    moves = b;
                }
                "slot" => {
                    let [a] = expect_arity(args, 1, mspan, "Reach::slot(param)")? else {
                        unreachable!()
                    };
                    set_once(&mut slot_arg, a, mspan, "Reach", "slot")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Reach modifier '.{other}()' (expected '.moves()' or '.slot()')"
                        ),
                    ));
                }
            }
        }
        let mode = self.eval_builtin_int(&mode_arg.value, "Reach mode", -32768, 32767)?;
        let mut parts = vec![format!("mode: {mode}"), format!("moves: {moves}")];
        match (mode == 1, slot_arg) {
            (true, Some(a)) => {
                let Some(idx) = self.builtin_param_index(&a.value)? else {
                    return Err(Error::at(
                        a.span,
                        "Reach::slot() expects a tree parameter (a parameter variable or 'param[N]')",
                    ));
                };
                parts.push(format!("param: {idx}"));
            }
            (true, None) => {
                return Err(Error::at(
                    chain.terminal_span,
                    "Reach::new(1) reads the slot from a parameter; chain '.slot(param)'",
                ));
            }
            (false, Some(a)) => {
                return Err(Error::at(a.span, "Reach reads '.slot()' only in mode 1"));
            }
            (false, None) => {}
        }
        Ok(format!("reach({})", parts.join(", ")))
    }

    // -------------------------------------------------------------------------
    // 18. Breakpoint
    // -------------------------------------------------------------------------

    fn format_breakpoint_builder(&self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Breakpoint")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Breakpoint::run()",
        )?;
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Breakpoint terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "Breakpoint::run()",
        )?;
        let base = match chain.ctor {
            "new" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "Breakpoint::new()")?;
                "breakpoint()".to_owned()
            }
            "invalid_scope" => {
                let [scope_arg, index_arg] = expect_arity(
                    chain.ctor_args,
                    2,
                    chain.ctor_span,
                    "Breakpoint::invalid_scope(scope, index)",
                )?
                else {
                    unreachable!()
                };
                let scope = self.eval_builtin_int(
                    &scope_arg.value,
                    "Breakpoint invalid_scope",
                    256,
                    65535,
                )?;
                let index =
                    self.eval_builtin_int(&index_arg.value, "Breakpoint index", -32768, 32767)?;
                format!("breakpoint(invalid_scope: {scope:#06x}, index: {index})")
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown Breakpoint constructor 'Breakpoint::{other}()' (expected 'new()' or 'invalid_scope(scope, index)')"
                    ),
                ));
            }
        };
        let mut pads: Vec<(u8, u8)> = Vec::new();
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Breakpoint::{m}()"))?;
            match m {
                "pad" => {
                    self.collect_pad_modifier("Breakpoint", args, mspan, &[0, 1, 2, 3], &mut pads)?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!("unknown Breakpoint modifier '.{other}()' (expected '.pad()')"),
                    ));
                }
            }
        }
        let pad_suffix = format_pad_suffix(&mut pads);
        Ok(format!("{base}{pad_suffix}"))
    }

    // -------------------------------------------------------------------------
    // 19. Distance
    // -------------------------------------------------------------------------

    pub(super) fn lower_distance_builder(
        &mut self,
        chain: &BuilderChain<'_>,
    ) -> Result<(String, ValueType)> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Distance")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Distance::get()",
        )?;
        if chain.ctor != "to" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Distance constructor 'Distance::{}()' (expected 'Distance::to(target)')",
                    chain.ctor
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "Distance::get()",
        )?;
        let [target_arg] =
            expect_arity(chain.ctor_args, 1, chain.ctor_span, "Distance::to(target)")?
        else {
            unreachable!()
        };
        let mut from_arg: Option<&CallArg> = None;
        let mut temp_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Distance::{m}()"))?;
            match m {
                "from" => {
                    let [a] = expect_arity(args, 1, mspan, "Distance::from(obj)")? else {
                        unreachable!()
                    };
                    set_once(&mut from_arg, a, mspan, "Distance", "from")?;
                }
                "temp" => {
                    let [a] = expect_arity(args, 1, mspan, "Distance::temp(n)")? else {
                        unreachable!()
                    };
                    set_once(&mut temp_arg, a, mspan, "Distance", "temp")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Distance modifier '.{other}()' (expected '.from()' or '.temp()')"
                        ),
                    ));
                }
            }
        }
        self.lower_distance_core(target_arg, from_arg, temp_arg)
    }

    fn lower_distance_into(&mut self, chain: &BuilderChain<'_>, out_arg: &CallArg) -> Result<()> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Distance")?;
        if chain.ctor != "to" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Distance constructor 'Distance::{}()' (expected 'Distance::to(target)')",
                    chain.ctor
                ),
            ));
        }
        let [target_arg] =
            expect_arity(chain.ctor_args, 1, chain.ctor_span, "Distance::to(target)")?
        else {
            unreachable!()
        };
        let mut from_arg: Option<&CallArg> = None;
        let mut temp_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Distance::{m}()"))?;
            match m {
                "from" => {
                    let [a] = expect_arity(args, 1, mspan, "Distance::from(obj)")? else {
                        unreachable!()
                    };
                    set_once(&mut from_arg, a, mspan, "Distance", "from")?;
                }
                "temp" => {
                    let [a] = expect_arity(args, 1, mspan, "Distance::temp(n)")? else {
                        unreachable!()
                    };
                    set_once(&mut temp_arg, a, mspan, "Distance", "temp")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Distance modifier '.{other}()' (expected '.from()' or '.temp()')"
                        ),
                    ));
                }
            }
        }
        self.lower_distance_into_place(out_arg, target_arg, from_arg, temp_arg)
    }
}

fn format_pad_suffix(pads: &mut [(u8, u8)]) -> String {
    if pads.is_empty() {
        return String::new();
    }
    pads.sort_unstable();
    let bytes: Vec<String> = pads.iter().map(|(i, v)| format!("{i}: {v:#04x}")).collect();
    format!(" pad({})", bytes.join(", "))
}
