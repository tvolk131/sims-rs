//! Builder shadowing and dispatch: builder statements, primitives and value expressions.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Returns `true` if `noun` is shadowed by a local binding, object, enum, bitflags, or
    /// extern module in scope (so user code can still define a type/module with the same name).
    pub(in crate::v2::lower) fn builder_noun_is_shadowed(&self, noun: &str) -> bool {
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

    pub(in crate::v2::lower) fn extract_unshadowed_builder<'e>(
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
    pub(in crate::v2::lower) fn try_lower_builder_stmt(&mut self, expr: &V2Expr) -> Result<bool> {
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
            ("Anim", "play_events") if !crate::v2::legacy_syntax_allowed() => Err(Error::at(
                chain.terminal_span,
                "v3.0 retired 'Anim::...play_events(|event| { .. })': loop over the animation's events with 'for event in Anim::...event_param() { .. }' ('sims-antics migrate <pack-dir|file>' rewrites a file in its v3.0 form)",
            )),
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
    pub(in crate::v2::lower) fn format_builder_prim(
        &mut self,
        expr: &V2Expr,
    ) -> Result<Option<String>> {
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
        if chain.noun == "UiEffect" {
            return Err(ui_effect_is_a_statement(&chain));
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
            "UiEffect" => Ok(Some(self.format_ui_effect_builder(chain)?)),
            _ => Ok(None),
        }
    }

    /// Lowers a value-returning builder chain (`Distance::...get()`, 0-arg `Rel::...get()`, or
    /// any bool-returning builder primitive in expression position).
    pub(in crate::v2::lower) fn try_lower_builder_value_expr(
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
            ("UiEffect", _) => Err(ui_effect_is_a_statement(&chain)),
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
}

/// `UiEffect` has no `bool` value: the UI Effect node always takes its true exit, so the
/// builder is a statement only.
fn ui_effect_is_a_statement(chain: &BuilderChain<'_>) -> Error {
    Error::at(
        chain.terminal_span,
        "UiEffect::run() is a statement: the UI Effect node always succeeds, so it has no bool value",
    )
}
