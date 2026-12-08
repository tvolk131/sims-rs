//! The `CreateObject` and `PlaySound` builders, and pad modifiers.

use super::*;

impl<'a> TreeLowerer<'a> {
    // -------------------------------------------------------------------------
    // 7. CreateObject
    // -------------------------------------------------------------------------

    pub(in crate::v2::lower) fn format_create_object_builder(
        &self,
        chain: &BuilderChain<'_>,
    ) -> Result<(Call, ValueType)> {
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
        let local = match (reads_local, local) {
            (true, Some((_, air))) => Some(air),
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
            (false, None) => None,
        };
        if is_typed && (flags & 0x04) != 0 {
            return Err(Error::at(
                chain.terminal_span,
                "CreateObject::typed::<T>() cannot set FROM_RECORD flag (0x04), which overrides T's GUID from a neighbor record at runtime; use CreateObject::new(0).flags(CreateFlags::FromRecord)",
            ));
        }
        let call = Call::new("create_object")
            .arg(Opnd::hex(guid, 8))
            .key("mode", mode)
            .key("flags", Opnd::hex(flags, 2));
        Ok((
            match local {
                Some(air) => call.key("local", air),
                None => call,
            },
            result_ty,
        ))
    }

    // -------------------------------------------------------------------------
    // 8. PlaySound
    // -------------------------------------------------------------------------

    pub(in crate::v2::lower) fn format_play_sound_builder(
        &self,
        chain: &BuilderChain<'_>,
    ) -> Result<(Call, bool)> {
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
        let on_self = self.sound_targets_self(target_arg);
        let on_stack = match target_arg {
            Some(t) => self.sound_target_is_stack_obj("PlaySound", &t.value)?,
            None => matches!(self.tree_ctx, TreeContext::SimOnObject { .. }),
        };
        let Some(f) = flags_arg else {
            let target = if on_stack {
                Opnd::stack_obj()
            } else {
                Opnd::from(false)
            };
            let call = Call::new("play_sound").arg(sound_id).arg(target);
            return Ok((call.pad(Pad::Bytes(pads)), on_self));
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
        let call = Call::new("play_sound").arg(sound_id).key("flags", flags);
        Ok((call.pad(Pad::Bytes(pads)), on_self))
    }

    pub(super) fn collect_pad_modifier(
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
}
