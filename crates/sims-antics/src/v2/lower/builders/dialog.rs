//! The `Dialog` builder.

use super::*;

impl<'a> TreeLowerer<'a> {
    // -------------------------------------------------------------------------
    // 6. Dialog
    // -------------------------------------------------------------------------

    #[allow(clippy::type_complexity)]
    pub(in crate::v2::lower) fn parse_dialog_builder_parts<'e>(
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

    pub(in crate::v2::lower) fn format_dialog_builder_with_extra(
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

    pub(in crate::v2::lower) fn format_dialog_builder(
        &self,
        chain: &BuilderChain<'_>,
    ) -> Result<String> {
        self.format_dialog_builder_with_extra(chain, None, None)
    }
}
