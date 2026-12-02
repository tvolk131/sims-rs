//! Dialogs: `match dialog(...)`, dialog string arguments, option parsing and `dialog(...)`
//! primitives.

use super::*;

impl<'a> TreeLowerer<'a> {
    pub(super) fn lower_match_dialog(
        &mut self,
        match_span: Span,
        chain: &BuilderChain<'_>,
        arms: &[MatchArm],
    ) -> Result<()> {
        let call_span = chain.terminal_span;
        let (opts, _) = self.parse_dialog_builder_parts(chain, true)?;
        if (opts.effective_flags & 1) != 0 {
            return Err(Error::at(
                call_span,
                "'match Dialog::...show()' cannot set the inform bit ('.inform()' or 'flags' bit 0), because informational dialogs do not wait for a button choice",
            ));
        }

        let arms_have_third = arms
            .iter()
            .flat_map(|a| pattern_alternatives(&a.pattern))
            .any(|p| {
                matches!(
                    p,
                    MatchPattern::Ident(_, n) if matches!(n.as_str(), "Button3" | "Cancel")
                ) || matches!(p, MatchPattern::Int(_, 2))
            });
        let is_three_way = match opts.kind_num {
            Some(1) => false,
            Some(2) => true,
            Some(other) => {
                return Err(Error::at(
                    call_span,
                    format!(
                        "'match dialog(...)' only supports 2-button ('yes_no') or 3-button ('yes_no_cancel') dialogs, found kind {other}"
                    ),
                ));
            }
            None => opts.button_count == 3 || arms_have_third,
        };
        if let Some(tuple_len) = opts.buttons_tuple_len {
            let expected_len = if is_three_way { 3 } else { 2 };
            if tuple_len != expected_len {
                return Err(Error::at(
                    call_span,
                    format!(
                        "dialog 'buttons:' tuple has {tuple_len} entries, but {} dialog requires exactly {expected_len}",
                        if is_three_way {
                            "'yes_no_cancel'"
                        } else {
                            "'yes_no'"
                        }
                    ),
                ));
            }
        }

        // Map arm patterns to button indices: 0 (Button1/Yes/0), 1 (Button2/No/1), 2 (Button3/Cancel/2).
        let mut arm_bodies: [Option<&[V2Stmt]>; 3] = [None, None, None];
        let mut wildcard_body: Option<&[V2Stmt]> = None;
        for arm in arms {
            if wildcard_body.is_some() {
                return Err(Error::at(
                    arm.span,
                    "unreachable arm after '_' wildcard in 'match dialog'",
                ));
            }
            for alt in pattern_alternatives(&arm.pattern) {
                let slot: Option<usize> = match alt {
                    MatchPattern::Wildcard(_) => {
                        wildcard_body = Some(arm.body.as_slice());
                        None
                    }
                    MatchPattern::Range(pspan, ..) => {
                        return Err(Error::at(
                            *pspan,
                            "range patterns cannot match a 'dialog(...)' result",
                        ));
                    }
                    MatchPattern::Ident(pspan, name) => match name.as_str() {
                        "Button1" | "Yes" => Some(0),
                        "Button2" | "No" => Some(1),
                        "Button3" | "Cancel" => {
                            if !is_three_way {
                                return Err(Error::at(
                                    *pspan,
                                    format!(
                                        "arm '{name}' is invalid for 2-button 'yes_no' dialog (expected Button1/Yes or Button2/No)"
                                    ),
                                ));
                            }
                            Some(2)
                        }
                        other => {
                            return Err(Error::at(
                                *pspan,
                                format!(
                                    "invalid 'match dialog' arm '{other}' (expected Button1/Yes, Button2/No{}{})",
                                    if is_three_way { ", Button3/Cancel" } else { "" },
                                    ", 0/1/2, or _"
                                ),
                            ));
                        }
                    },
                    MatchPattern::Int(pspan, v) => match *v {
                        0 => Some(0),
                        1 => Some(1),
                        2 if is_three_way => Some(2),
                        other => {
                            return Err(Error::at(
                                *pspan,
                                format!(
                                    "invalid 'match dialog' button index {other} (expected {})",
                                    if is_three_way { "0, 1, or 2" } else { "0 or 1" }
                                ),
                            ));
                        }
                    },
                    MatchPattern::Or(pspan, _) => {
                        return Err(Error::at(*pspan, "nested OR-pattern in 'match dialog'"));
                    }
                    MatchPattern::Path(pspan, segs) => {
                        return Err(Error::at(
                            *pspan,
                            format!(
                                "unexpected path pattern '{}' in 'match dialog' (expected Button1/Button2/Button3, Yes/No/Cancel, 0/1/2, or _)",
                                segs.join("::")
                            ),
                        ));
                    }
                };
                if let Some(idx) = slot {
                    if arm_bodies[idx].is_some() {
                        return Err(Error::at(
                            arm.span,
                            format!("duplicate arm for button {} in 'match dialog'", idx + 1),
                        ));
                    }
                    arm_bodies[idx] = Some(arm.body.as_slice());
                }
            }
        }

        let required = if is_three_way { 3 } else { 2 };
        for (i, slot) in arm_bodies.iter_mut().enumerate().take(required) {
            if slot.is_none() {
                if let Some(wc) = wildcard_body {
                    *slot = Some(wc);
                } else {
                    return Err(Error::at(
                        match_span,
                        format!(
                            "non-exhaustive 'match dialog': missing arm for Button{} (add the missing arm or a '_' fallback)",
                            i + 1
                        ),
                    ));
                }
            }
        }

        // Build effective dialog() air string (injecting kind and temp for 3-way dialogs if omitted).
        let override_kind = if opts.kind_num.is_none() {
            Some(if is_three_way {
                "yes_no_cancel"
            } else {
                "yes_no"
            })
        } else {
            None
        };
        let temp_slot = opts.effective_temp_slot;
        let save_implicit_temp = is_three_way && !opts.explicit_temp_specified;
        let extra_temp = save_implicit_temp.then_some(temp_slot);

        let saved_temp_local = if save_implicit_temp {
            let s = self.fresh("dlg_t0");
            self.line(format!("let {s} = temp[{temp_slot}];"));
            Some(s)
        } else {
            None
        };

        let dlg_air = self.format_dialog_builder_with_extra(chain, override_kind, extra_temp)?;
        let body0 = arm_bodies[0].unwrap();
        self.line(format!("if {dlg_air} {{"));
        self.em.indent();
        self.push_scope(ScopeFrame::block());
        let r0 = self.lower_stmts(body0);
        let p0 = if stmts_always_return(body0, self.env, &self.owner_module, self.in_object_scope) {
            self.pop_scope_discard_cleanups();
            Ok(())
        } else {
            self.pop_scope_and_run_cleanups()
        };
        self.em.dedent();
        r0.and(p0)?;

        let body1 = arm_bodies[1].unwrap();
        if !is_three_way {
            self.line("} else {".to_owned());
            self.em.indent();
            self.push_scope(ScopeFrame::block());
            let r1 = self.lower_stmts(body1);
            let p1 =
                if stmts_always_return(body1, self.env, &self.owner_module, self.in_object_scope) {
                    self.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    self.pop_scope_and_run_cleanups()
                };
            self.em.dedent();
            self.line("}".to_owned());
            r1.and(p1)
        } else if let Some(saved_t) = saved_temp_local {
            // Restore implicit temp[0] BEFORE executing Button2/Button3 user code or defers!
            self.line("} else {".to_owned());
            self.em.indent();
            let choice = self.fresh("dlg_choice");
            self.line(format!("let {choice} = temp[{temp_slot}];"));
            self.line(format!("temp[{temp_slot}] := {saved_t};"));
            self.line(format!("if {choice} == 0 {{"));
            self.em.indent();
            self.push_scope(ScopeFrame::block());
            let r1 = self.lower_stmts(body1);
            let p1 =
                if stmts_always_return(body1, self.env, &self.owner_module, self.in_object_scope) {
                    self.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    self.pop_scope_and_run_cleanups()
                };
            self.em.dedent();
            r1.and(p1)?;
            let body2 = arm_bodies[2].unwrap();
            self.line("} else {".to_owned());
            self.em.indent();
            self.push_scope(ScopeFrame::block());
            let r2 = self.lower_stmts(body2);
            let p2 =
                if stmts_always_return(body2, self.env, &self.owner_module, self.in_object_scope) {
                    self.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    self.pop_scope_and_run_cleanups()
                };
            self.em.dedent();
            self.line("}".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
            r2.and(p2)
        } else {
            self.line(format!("}} else if temp[{temp_slot}] == 0 {{"));
            self.em.indent();
            self.push_scope(ScopeFrame::block());
            let r1 = self.lower_stmts(body1);
            let p1 =
                if stmts_always_return(body1, self.env, &self.owner_module, self.in_object_scope) {
                    self.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    self.pop_scope_and_run_cleanups()
                };
            self.em.dedent();
            r1.and(p1)?;
            let body2 = arm_bodies[2].unwrap();
            self.line("} else {".to_owned());
            self.em.indent();
            self.push_scope(ScopeFrame::block());
            let r2 = self.lower_stmts(body2);
            let p2 =
                if stmts_always_return(body2, self.env, &self.owner_module, self.in_object_scope) {
                    self.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    self.pop_scope_and_run_cleanups()
                };
            self.em.dedent();
            self.line("}".to_owned());
            r2.and(p2)
        }
    }

    pub(super) fn resolve_dialog_str_arg(
        &self,
        expr: &V2Expr,
        field: &str,
        span: Span,
    ) -> Result<String> {
        match expr {
            V2Expr::Str(sspan, text) => {
                let interned = self.env.dialog_strings.borrow_mut().intern(text, *sspan)?;
                Ok(format!("{field}: str.{interned}"))
            }
            V2Expr::Index { base, index, .. } => {
                let V2Expr::Ident(tspan, tname) = base.as_ref() else {
                    return Err(Error::at(span, format!("invalid dialog {field}")));
                };
                let Some(&table_id) = self.env.string_const_tables.get(tname) else {
                    return Err(Error::at(
                        *tspan,
                        format!(
                            "unknown strings const '{tname}' (declare '#[strings(id = 301)] const {tname}: &[&str] = &[...];' or pass an inline string literal \"...\")"
                        ),
                    ));
                };
                if table_id != 301 {
                    return Err(Error::at(
                        *tspan,
                        format!(
                            "dialog {field} must reference table 301 (found '{tname}' with id = {table_id})"
                        ),
                    ));
                }
                let idx = self.eval_const_i16(index)?;
                let Some(st) = self.env.strings.get(&301) else {
                    return Err(Error::at(span, format!("invalid dialog {field}")));
                };
                let Ok(uidx) = usize::try_from(idx) else {
                    return Err(Error::at(
                        index.span(),
                        format!(
                            "strings index {idx} out of bounds for '{tname}' (len {})",
                            st.entries.len()
                        ),
                    ));
                };
                let Some((_, ename, _)) = st.entries.get(uidx) else {
                    return Err(Error::at(
                        index.span(),
                        format!(
                            "strings index {idx} out of bounds for '{tname}' (len {})",
                            st.entries.len()
                        ),
                    ));
                };
                Ok(format!("{field}: str.{ename}"))
            }
            V2Expr::Ident(ispan, sname) => Err(Error::at(
                *ispan,
                format!(
                    "unknown string reference '{sname}' (pass an inline string literal \"...\", a table index like 'DIALOG[0]', or a 1-based integer index)"
                ),
            )),
            V2Expr::Int(_, n) => Ok(format!("{field}: {n}")),
            _ => Err(Error::at(span, format!("invalid dialog {field}"))),
        }
    }
}
