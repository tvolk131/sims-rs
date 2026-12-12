//! The `SetToNext`, `PushInteraction` and `RunTreeByName` builders.

use super::*;

impl<'a> TreeLowerer<'a> {
    // -------------------------------------------------------------------------
    // 9. SetToNext
    // -------------------------------------------------------------------------

    pub(super) fn format_set_to_next_builder(&mut self, chain: &BuilderChain<'_>) -> Result<Call> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "SetToNext")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "SetToNext::step()",
        )?;
        let first =
            |m: &str| m == crate::v2::cursor::FIRST || m == crate::v2::cursor::FIRST_STACK_OBJ;
        if first(chain.terminal) || chain.modifiers.iter().any(|(m, ..)| first(m)) {
            return Err(Error::at(
                chain.terminal_span,
                crate::v2::cursor::FIRST_USES,
            ));
        }
        let find = |m: &str| m == crate::v2::cursor::FIND || m == crate::v2::cursor::FIND_STACK_OBJ;
        if find(chain.terminal) || chain.modifiers.iter().any(|(m, ..)| find(m)) {
            return Err(Error::at(chain.terminal_span, crate::v2::cursor::FIND_USES));
        }
        if chain.terminal != "step" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown SetToNext terminal '.{}()' (expected '.step()', '.step(&mut cursor)' or '.first()')",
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

        let mut call = Call::new("set_to_next").arg(mode);
        if let Some(arg) = guid_arg {
            let guid = self.resolve_guid_expr(&arg.value)?;
            call = call.key("guid", Opnd::hex(guid, 8));
        }
        let writes_stack_obj = match chain.terminal_args {
            [] => true,
            [arg] => {
                let inner = require_mut_ref(arg, "SetToNext::step(&mut cursor)")?;
                let dest = self.set_to_next_dest(inner)?;
                // The step writes the next object into `dest`.
                self.forget_saved_self(&dest);
                let writes_stack_obj = dest == "stack_obj";
                call = call.key("dest", dest);
                writes_stack_obj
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
                call = call.key("local", local);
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
        Ok(call)
    }

    // -------------------------------------------------------------------------
    // 10. PushInteraction
    // -------------------------------------------------------------------------

    pub(super) fn format_push_interaction_builder(
        &mut self,
        chain: &BuilderChain<'_>,
    ) -> Result<Call> {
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

        // The local that holds the object (flag 0x02): a `#[slot(N)]` local by its number, an
        // `i16` `let` local by name (the frame places it), or `local[N]`. Any other
        // object-handle local is pinned to the push's slot below.
        let slot_object = match obj_arg {
            Some(CallArg {
                value: V2Expr::Ident(_, name),
                ..
            }) => match self.lookup_var(name) {
                Some(Binding::Local { air_name, ty }) => match slot_word(air_name) {
                    Some(n) if ty.is_object_handle() || i16_like(ty) => Some(n.to_string()),
                    None if i16_like(ty) => Some(air_name.clone()),
                    _ => None,
                },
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
                    .map(|n| n.to_string())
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
                self.emit_store(PIN_WORD, ":=", &obj);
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
        let mut call = Call::new("push_interaction");
        if let Some(m) = menu_arg {
            let v = self.eval_builtin_int(&m.value, "PushInteraction menu", 0, 255)?;
            call = call.key("menu", v);
        }
        if let Some(o) = obj_arg {
            let object = if pinned_object {
                Opnd::of(PIN_SLOT)
            } else if let Some(n) = slot_object {
                Opnd::from(n)
            } else {
                Opnd::from(self.eval_builtin_int(&o.value, "PushInteraction object", 0, 255)?)
            };
            call = call.key("object", object);
        }
        if let Some(p) = priority_arg {
            let v = self.eval_builtin_int(&p.value, "PushInteraction priority", 0, 255)?;
            call = call.key("priority", v);
        }
        match flags_arg {
            Some(f) => {
                let v = self.eval_builtin_int(&f.value, "PushInteraction flags", 0, 255)?
                    | implied_bits;
                call = call.key("flags", v);
            }
            None if implied_bits != 0 => call = call.key("flags", implied_bits),
            None => {}
        }
        if let Some(i) = icon_arg {
            let air = self.push_icon_local(&i.value, obj_arg, pinned_object)?;
            call = call.key("icon", air);
        }
        Ok(call.pad(Pad::Bytes(pads)))
    }

    // -------------------------------------------------------------------------
    // 11. RunTreeByName
    // -------------------------------------------------------------------------

    pub(super) fn format_run_tree_by_name_builder(
        &mut self,
        chain: &BuilderChain<'_>,
    ) -> Result<Call> {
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
        Ok(Call::new("run_tree_by_name")
            .key("table", table)
            .key("index", index)
            .key("mode", mode)
            .key("global", global))
    }
}
