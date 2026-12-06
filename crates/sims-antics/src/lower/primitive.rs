//! Primitive call encoding.

use super::*;

impl<'a> TreeBuilder<'a> {
    pub(super) fn encode_primitive(
        &mut self,
        prim: &PrimitiveCall,
        span: Span,
    ) -> Result<(u16, [u8; 8])> {
        match prim {
            PrimitiveCall::Sleep { param_index } => {
                self.note_operand(Operand::new(9, *param_index), span)?;
                let [p0, p1] = param_index.to_le_bytes();
                Ok((0, [p0, p1, 0, 0, 0, 0, 0, 0]))
            }
            PrimitiveCall::GenericCall { routine } => {
                let [r0, r1] = routine.to_le_bytes();
                Ok((1, [r0, r1, 0, 0, 0, 0, 0, 0]))
            }
            PrimitiveCall::ExprRaw { lhs, operator, rhs } => {
                let lhs = self.resolve_operand(lhs, span)?;
                let rhs = self.resolve_operand(rhs, span)?;
                Ok((2, encode_expr_operands(lhs, *operator, rhs)))
            }
            PrimitiveCall::FindBestInteraction => Ok((3, [0; 8])),
            PrimitiveCall::Grab => Ok((4, [0; 8])),
            PrimitiveCall::Drop => Ok((5, [0; 8])),
            PrimitiveCall::ChangeSuit {
                index,
                scope,
                remove,
            } => Ok((6, [*index, *scope, u8::from(*remove), 0, 0, 0, 0, 0])),
            PrimitiveCall::Refresh { target, mode } => {
                let [t0, t1] = target.to_le_bytes();
                let [m0, m1] = mode.to_le_bytes();
                Ok((7, [t0, t1, m0, m1, 0, 0, 0, 0]))
            }
            PrimitiveCall::Random { dst, range } => {
                let dst = self.resolve_operand(dst, span)?;
                let range = self.resolve_operand(range, span)?;
                let [d0, d1] = dst.index.to_le_bytes();
                let [ds0, ds1] = u16::from(dst.scope).to_le_bytes();
                let [r0, r1] = range.index.to_le_bytes();
                let [rs0, rs1] = u16::from(range.scope).to_le_bytes();
                Ok((8, [d0, d1, ds0, ds1, r0, r1, rs0, rs1]))
            }
            PrimitiveCall::Burn { mode, flags } => Ok((9, [*mode, *flags, 0, 0, 0, 0, 0, 0])),
            PrimitiveCall::Tutorial { mode } => Ok((10, [*mode, 0, 0, 0, 0, 0, 0, 0])),
            PrimitiveCall::GetDistanceTo { temp, flags, from } => {
                if *temp >= 8 {
                    return Err(Error::at(
                        span,
                        format!("get_distance_to temp {temp} out of 0..=7 range"),
                    ));
                }
                let [t0, t1] = u16::from(*temp).to_le_bytes();
                if flags & 1 != 0 {
                    let op = from.as_ref().ok_or_else(|| {
                        Error::at(
                            span,
                            "get_distance_to with flag bit 0 requires a 'from' operand",
                        )
                    })?;
                    let resolved = self.resolve_operand(op, span)?;
                    let [i0, i1] = resolved.index.to_le_bytes();
                    Ok((11, [t0, t1, *flags, resolved.scope, i0, i1, 0, 0]))
                } else {
                    Ok((11, [t0, t1, *flags, 0, 0, 0, 0, 0]))
                }
            }
            PrimitiveCall::GetDirectionTo { dst, flags, from } => {
                let dst = self.resolve_operand(dst, span)?;
                let [d0, d1] = dst.index.to_le_bytes();
                let [ds0, ds1] = u16::from(dst.scope).to_le_bytes();
                if flags & 1 != 0 {
                    let op = from.as_ref().ok_or_else(|| {
                        Error::at(
                            span,
                            "get_direction_to with flag bit 0 requires a 'from' operand",
                        )
                    })?;
                    let resolved = self.resolve_operand(op, span)?;
                    let [i0, i1] = resolved.index.to_le_bytes();
                    Ok((12, [d0, d1, ds0, ds1, *flags, resolved.scope, i0, i1]))
                } else {
                    Ok((12, [d0, d1, ds0, ds1, *flags, 0, 0, 0]))
                }
            }
            PrimitiveCall::Breakpoint { cond } => {
                let cond = self.resolve_operand(cond, span)?;
                let [i0, i1] = cond.index.to_le_bytes();
                let [s0, s1] = u16::from(cond.scope).to_le_bytes();
                Ok((15, [i0, i1, s0, s1, 0, 0, 0, 0]))
            }
            PrimitiveCall::BreakpointInvalidScope { scope, index } => {
                // Scopes 0..=255 are operands, spelled `breakpoint(scope(N, I))`.
                if *scope <= 255 {
                    return Err(Error::at(
                        span,
                        format!(
                            "breakpoint scope word {scope} is a valid scope; write breakpoint(scope({scope}, {index}))"
                        ),
                    ));
                }
                let [i0, i1] = index.to_le_bytes();
                let [s0, s1] = scope.to_le_bytes();
                Ok((15, [i0, i1, s0, s1, 0, 0, 0, 0]))
            }
            PrimitiveCall::Padded { call, pad } => {
                if matches!(**call, PrimitiveCall::Padded { .. }) {
                    return Err(Error::at(span, "a primitive takes one pad clause"));
                }
                let (opcode, base) = self.encode_primitive(call, span)?;
                let operands = apply_operand_pad(opcode, base, pad)
                    .map_err(|message| Error::at(span, message))?;
                Ok((opcode, operands))
            }
            PrimitiveCall::MakeNewCharacter {
                skin,
                age,
                sex,
                species,
            } => {
                let skin = self.resolve_local_ref(skin, span, true)?;
                let age = self.resolve_local_ref(age, span, true)?;
                let sex = self.resolve_local_ref(sex, span, true)?;
                Ok((19, [skin, age, sex, *species, 0, 0, 0, 0]))
            }
            PrimitiveCall::ShowString { table, index } => {
                let [t0, t1] = table.to_le_bytes();
                let [i0, i1] = index.to_le_bytes();
                Ok((21, [t0, t1, i0, i1, 0, 0, 0, 0]))
            }
            PrimitiveCall::LookTowards { mode } => {
                let [m0, m1] = mode.to_le_bytes();
                Ok((22, [m0, m1, 0, 0, 0, 0, 0, 0]))
            }
            PrimitiveCall::OldRelationship {
                write,
                column,
                param,
                direction,
                flags,
            } => {
                self.note_operand(Operand::new(9, i16::from(*param)), span)?;
                if matches!(direction, 2 | 3) {
                    self.note_operand(Operand::new(9, 0), span)?;
                }
                Ok((
                    24,
                    [
                        u8::from(*write),
                        *column,
                        *param as u8,
                        *direction,
                        *flags,
                        0,
                        0,
                        0,
                    ],
                ))
            }
            PrimitiveCall::GosubFoundAction => Ok((30, [0; 8])),
            PrimitiveCall::FindWorstMotives { target, mode } => {
                let [t0, t1] = target.to_le_bytes();
                let [m0, m1] = mode.to_le_bytes();
                Ok((33, [0, 0, 0, 0, t0, t1, m0, m1]))
            }
            PrimitiveCall::UiEffect {
                mode,
                target,
                flags,
            } => {
                if *mode <= 2 {
                    let op = target.as_ref().ok_or_else(|| {
                        Error::at(
                            span,
                            format!("ui_effect mode {mode} requires a 'target' operand"),
                        )
                    })?;
                    let resolved = self.resolve_operand(op, span)?;
                    let [i0, i1] = resolved.index.to_le_bytes();
                    Ok((34, [*mode, resolved.scope, i0, i1, *flags, 0, 0, 0]))
                } else if let Some(op) = target {
                    let resolved = self.resolve_operand(op, span)?;
                    let [i0, i1] = resolved.index.to_le_bytes();
                    Ok((34, [*mode, resolved.scope, i0, i1, *flags, 0, 0, 0]))
                } else {
                    Ok((34, [*mode, 0, 0, 0, *flags, 0, 0, 0]))
                }
            }
            PrimitiveCall::SpecialEffect {
                duration,
                kind,
                size,
                flags,
                str_index,
            } => {
                if flags & 0x20 != 0 {
                    self.note_operand(Operand::new(25, *duration), span)?;
                }
                let [d0, d1] = duration.to_le_bytes();
                Ok((35, [d0, d1, *kind, *size, *flags, *str_index, 0, 0]))
            }
            PrimitiveCall::Reach {
                mode,
                moves,
                slot_param,
            } => {
                if *mode == 1 {
                    self.note_operand(Operand::new(9, *slot_param), span)?;
                }
                let [m0, m1] = mode.to_le_bytes();
                let [p0, p1] = slot_param.to_le_bytes();
                Ok((47, [m0, m1, u8::from(*moves), 0, p0, p1, 0, 0]))
            }
            PrimitiveCall::PushInteraction {
                menu,
                object_slot,
                priority,
                flags,
                icon_local,
            } => {
                let object_byte = match object_slot {
                    _ if flags & 2 != 0 => self.resolve_local_ref(object_slot, span, true)?,
                    LocalRef::Index(i) => {
                        self.note_operand(Operand::new(9, i16::from(*i)), span)?;
                        *i
                    }
                    LocalRef::Named(name) => {
                        return Err(Error::at(
                            span,
                            format!(
                                "push_interaction object '{name}' is a local, which flag 0x02 reads"
                            ),
                        ));
                    }
                };
                let icon_byte = self.resolve_local_ref(icon_local, span, flags & 1 != 0)?;
                Ok((
                    13,
                    [*menu, object_byte, *priority, *flags, icon_byte, 0, 0, 0],
                ))
            }
            PrimitiveCall::FindBestObject {
                function,
                flags,
                origin,
            } => {
                let [f0, f1] = function.to_le_bytes();
                if flags & 8 != 0 {
                    let op = origin.as_ref().ok_or_else(|| {
                        Error::at(
                            span,
                            "find_best_object with flag bit 8 requires an 'origin' operand",
                        )
                    })?;
                    let resolved = self.resolve_operand(op, span)?;
                    let [i0, i1] = resolved.index.to_le_bytes();
                    Ok((14, [f0, f1, i0, i1, resolved.scope, 0, *flags, 0]))
                } else {
                    Ok((14, [f0, f1, 0, 0, 0, 0, *flags, 0]))
                }
            }
            PrimitiveCall::FindLocation { mode, local, flags } => {
                let local_byte = self.resolve_local_ref(local, span, flags & 1 != 0)?;
                Ok((16, [*mode, local_byte, *flags, 0, 0, 0, 0, 0]))
            }
            PrimitiveCall::IdleForInput {
                param_index,
                allow_push,
            } => {
                self.note_operand(Operand::new(9, *param_index), span)?;
                let [p0, p1] = param_index.to_le_bytes();
                let [a0, a1] = allow_push.to_le_bytes();
                Ok((17, [p0, p1, a0, a1, 0, 0, 0, 0]))
            }
            PrimitiveCall::RemoveObject { target, flags } => {
                if *target > 2 {
                    return Err(Error::at(
                        span,
                        format!(
                            "remove_object target {target} out of valid range (0=me, 1=stack_obj, 2=0)"
                        ),
                    ));
                }
                let [t0, t1] = target.to_le_bytes();
                Ok((18, [t0, t1, *flags, 0, 0, 0, 0, 0]))
            }
            PrimitiveCall::RunFunctionalTree {
                function,
                change_icon,
            } => {
                let [f0, f1] = function.to_le_bytes();
                Ok((20, [f0, f1, u8::from(*change_icon), 0, 0, 0, 0, 0]))
            }
            PrimitiveCall::PlaySound { sound_id, flags } => {
                let [s0, s1] = sound_id.to_le_bytes();
                Ok((23, [s0, s1, 0, 0, *flags, 0, 0, 0]))
            }
            PrimitiveCall::AlterBudget {
                amount,
                category,
                flags,
            } => {
                if *category > 8 {
                    return Err(Error::at(
                        span,
                        format!("alter_budget category {category} out of 0..=8 range"),
                    ));
                }
                let amount = self.resolve_operand(amount, span)?;
                let scope_sel = match amount.scope {
                    7 => 0u8,
                    9 => 1u8,
                    25 => 2u8,
                    _ => 3u8,
                };
                let [i0, i1] = amount.index.to_le_bytes();
                Ok((
                    25,
                    [scope_sel, amount.scope, i0, i1, *flags, 0, *category, 0],
                ))
            }
            PrimitiveCall::Relationship {
                column,
                direction,
                flags,
                local,
                value,
            } => {
                let local_byte = self.resolve_local_ref(local, span, matches!(direction, 2 | 3))?;
                let resolved = self.resolve_operand(value, span)?;
                let [v0, v1] = resolved.index.to_le_bytes();
                Ok((
                    26,
                    [
                        *column,
                        *direction,
                        *flags,
                        local_byte,
                        resolved.scope,
                        0,
                        v0,
                        v1,
                    ],
                ))
            }
            PrimitiveCall::GoToRelative {
                location,
                facing,
                options,
            } => Ok((27, [0, 0, *location as u8, *facing, 0, 0, *options, 0])),
            PrimitiveCall::RunTreeByName {
                table,
                index,
                mode,
                global,
            } => {
                let [t0, t1] = table.to_le_bytes();
                Ok((28, [t0, t1, u8::from(*global), 0, *index, *mode, 0, 0]))
            }
            PrimitiveCall::StopAllSounds { use_stack_object } => {
                let target: u16 = u16::from(*use_stack_object);
                let [t0, t1] = target.to_le_bytes();
                Ok((48, [t0, t1, 0, 0, 0, 0, 0, 0]))
            }
            PrimitiveCall::SetMotiveChange {
                motive,
                delta_per_hour,
                stop_at,
            } => {
                if !matches!(motive, 5..=9 | 14..=15) {
                    return Err(Error::at(
                        span,
                        format!("motive {motive} cannot be modified by set_motive_change"),
                    ));
                }
                let delta_per_hour = self.resolve_operand(delta_per_hour, span)?;
                let stop_at = self.resolve_operand(stop_at, span)?;
                let [a0, a1] = delta_per_hour.index.to_le_bytes();
                let [s0, s1] = stop_at.index.to_le_bytes();
                Ok((
                    29,
                    [
                        delta_per_hour.scope,
                        stop_at.scope,
                        *motive,
                        0,
                        a0,
                        a1,
                        s0,
                        s1,
                    ],
                ))
            }
            PrimitiveCall::ClearMotiveChanges => Ok((29, [0, 0, 0, 1, 0, 0, 0, 0])),
            PrimitiveCall::SetToNext {
                mode,
                guid,
                dest,
                local,
            } => {
                let base_mode = *mode & 0x7F;
                if base_mode == 6 {
                    self.note_operand(Operand::new(9, 0), span)?;
                }
                let local_byte = self.resolve_local_ref(local, span, base_mode == 9)?;
                let (mode_byte, dest_scope, dest_index) = match dest {
                    Some(d) => {
                        let resolved = self.resolve_operand(d, span)?;
                        if resolved.scope == 7 {
                            return Err(Error::at(
                                span,
                                "set_to_next destination cannot be a read-only literal",
                            ));
                        }
                        let idx = u8::try_from(resolved.index).map_err(|_| {
                            Error::at(
                                span,
                                format!(
                                    "set_to_next destination index {} out of 0..=255 range",
                                    resolved.index
                                ),
                            )
                        })?;
                        (base_mode | 0x80, resolved.scope, idx)
                    }
                    None => (base_mode, 0, 0),
                };
                let [g0, g1, g2, g3] = guid.to_le_bytes();
                Ok((
                    31,
                    [
                        g0, g1, g2, g3, mode_byte, dest_scope, local_byte, dest_index,
                    ],
                ))
            }
            PrimitiveCall::TestObjectType { guid, object } => {
                let resolved = self.resolve_operand(object, span)?;
                let [g0, g1, g2, g3] = guid.to_le_bytes();
                let [i0, i1] = resolved.index.to_le_bytes();
                Ok((32, [g0, g1, g2, g3, i0, i1, resolved.scope, 0]))
            }
            PrimitiveCall::Dialog {
                kind,
                message,
                title,
                button1,
                button2,
                button3,
                mode4_str,
                flags,
            } => {
                // Dialog operand layout (`sims-vm/src/primitives/dialog.rs:712`):
                // [0]=button3, [1]=mode4_str, [2]=message, [3]=button1,
                // [4]=button2, [5]=kind, [6]=title, [7]=flags.
                let message = self.resolve_dialog_string(message, span)?;
                let title = self.resolve_dialog_string(title, span)?;
                let button1 = self.resolve_dialog_string(button1, span)?;
                let button2 = self.resolve_dialog_string(button2, span)?;
                let button3 = self.resolve_dialog_string(button3, span)?;
                let mode4_str = self.resolve_dialog_string(mode4_str, span)?;
                Ok((
                    36,
                    [
                        button3, mode4_str, message, button1, button2,
                        // The VM shows kind `& 0x7F` but keeps the whole byte in the
                        // dialog record (`dialog.rs`), so it is written as given.
                        *kind, title, *flags,
                    ],
                ))
            }
            PrimitiveCall::TestSimInteractingWith { person } => match person {
                None => Ok((37, [0; 8])),
                Some(op) => {
                    let resolved = self.resolve_operand(op, span)?;
                    let [i0, i1] = resolved.index.to_le_bytes();
                    Ok((37, [1, resolved.scope, i0, i1, 0, 0, 0, 0]))
                }
            },
            PrimitiveCall::SetHeadline {
                use_stack_object,
                local,
                index,
                kind,
                duration,
                options,
            } => {
                let local_byte = self.resolve_local_ref(local, span, *kind == 7 && *index == 2)?;
                let w0 = (u16::from(local_byte) << 1) | u16::from(*use_stack_object);
                let [w0_lo, w0_hi] = w0.to_le_bytes();
                let [d0, d1] = duration.to_le_bytes();
                let [o0, o1] = options.to_le_bytes();
                Ok((41, [w0_lo, w0_hi, *index, *kind, d0, d1, o0, o1]))
            }
            PrimitiveCall::CreateObject {
                guid,
                mode,
                flags,
                local,
            } => {
                if *mode == 7 {
                    self.note_operand(Operand::new(9, 0), span)?;
                }
                let local_byte = self.resolve_local_ref(local, span, *mode == 8 || *mode == 9)?;
                if (*mode == 8 || *mode == 9) && local_byte >= 128 {
                    return Err(Error::at(
                        span,
                        format!(
                            "create_object mode {mode} local index {local_byte} exceeds signed i8 range 0..=127"
                        ),
                    ));
                }
                let [g0, g1, g2, g3] = guid.to_le_bytes();
                Ok((42, [g0, g1, g2, g3, *mode, *flags, local_byte, 0]))
            }
            PrimitiveCall::DropOnto { src, dst } => {
                let (sk, sv) = match *src {
                    SlotSpec::Literal(v) => (0i16, v),
                    SlotSpec::Param(p) => {
                        self.note_operand(Operand::new(9, p), span)?;
                        (1i16, p)
                    }
                };
                let (dk, dv) = match *dst {
                    SlotSpec::Literal(v) => (0i16, v),
                    SlotSpec::Param(p) => {
                        self.note_operand(Operand::new(9, p), span)?;
                        (1i16, p)
                    }
                };
                let [sk0, sk1] = sk.to_le_bytes();
                let [sv0, sv1] = sv.to_le_bytes();
                let [dk0, dk1] = dk.to_le_bytes();
                let [dv0, dv1] = dv.to_le_bytes();
                Ok((43, [sk0, sk1, sv0, sv1, dk0, dk1, dv0, dv1]))
            }
            PrimitiveCall::Animate {
                clip_id,
                table,
                flags,
                events,
                local_index,
            } => {
                let local_byte = self.resolve_local_ref(local_index, span, flags & 0x20 != 0)?;
                if flags & 0x20 == 0 && *events != 0 && matches!(flags & 0x11, 0x00 | 0x11) {
                    self.note_operand(Operand::new(9, 0), span)?;
                }
                if flags & 0x04 != 0 {
                    self.note_operand(Operand::new(9, *clip_id as i16), span)?;
                }
                let [c0, c1] = clip_id.to_le_bytes();
                Ok((
                    44,
                    [c0, c1, local_byte, 0, *table, *flags, *events as u8, 0],
                ))
            }
            PrimitiveCall::RouteTo {
                slot,
                source,
                flags,
            } => {
                // Go To Routing Slot (opcode 45): word 0 = slot/param, word 1 = source
                // (0 = param, 1 = literal object slot, 2 = global slot), byte 4 = flags.
                if *source == 0 {
                    self.note_operand(Operand::new(9, *slot as i16), span)?;
                }
                let [s0, s1] = slot.to_le_bytes();
                let [src0, src1] = source.to_le_bytes();
                Ok((45, [s0, s1, src0, src1, *flags, 0, 0, 0]))
            }
            PrimitiveCall::Snap { slot, mode, flags } => {
                // Snap (opcode 46): word 0 = slot/param, word 1 = mode
                // (0 = param, 1 = object container 0, 2 = front, 3 = object slot, 4 = global slot),
                // byte 4 = flags.
                if *mode == 0 {
                    self.note_operand(Operand::new(9, *slot as i16), span)?;
                }
                let [s0, s1] = slot.to_le_bytes();
                let [m0, m1] = mode.to_le_bytes();
                Ok((46, [s0, s1, m0, m1, *flags, 0, 0, 0]))
            }
            PrimitiveCall::NotifyIdle => Ok((49, [0; 8])),
            PrimitiveCall::ActionString { table, index } => {
                let [t0, t1] = table.to_le_bytes();
                Ok((50, [t0, t1, 0, 0, *index, 0, 0, 0]))
            }
            PrimitiveCall::ManageInventory {
                operation,
                kind,
                flags,
                guid,
            } => {
                let [f0, f1] = flags.to_le_bytes();
                let [g0, g1, g2, g3] = guid.to_le_bytes();
                Ok((51, [*operation, *kind, f0, f1, g0, g1, g2, g3]))
            }
        }
    }
}
