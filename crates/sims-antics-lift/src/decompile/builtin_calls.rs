//! Builtin spellings of primitives and the `set_to_next` loops.

use super::*;

impl Translator<'_> {
    /// Whether a Relationship node may take `value`, an object's `i16` word, as its value
    /// (wave 3). Checked before the value is spelled, so a node refused for another reason
    /// does not mark its tree as using wave 3:
    /// - its direction is one the chain spells, and the local it names, if any, has a name;
    /// - outside a `for` loop over the stack object, where a cell spelled through the cursor
    ///   binding would make lowering restore the incoming `stack_obj` before the node;
    /// - not a Sim's container word (`sim.container` is an `ObjectId`).
    fn relationship_widens(&self, value: &Operand, direction: u8, local: u8) -> bool {
        let names_local = matches!(direction, 2 | 3) || local != 0;
        direction <= 3
            && (!names_local || u16::from(local) < self.named_locals)
            && self.cursor.is_none()
            && !(self.sim && value.scope == 3 && value.index == 2)
    }

    /// Builtins that are the same primitive as a statement or a condition.
    pub(super) fn builtin(&self, p: &PrimitiveCall) -> Option<String> {
        Some(match p {
            PrimitiveCall::FindBestInteraction => "find_best_interaction()".to_owned(),
            PrimitiveCall::Grab => "grab()".to_owned(),
            PrimitiveCall::Drop => "drop()".to_owned(),
            PrimitiveCall::GosubFoundAction => "gosub_found_action()".to_owned(),
            PrimitiveCall::NotifyIdle => "notify_out_of_idle()".to_owned(),
            // The bytes v2 writes for `notify_out_of_idle()` (`notify_idle() pad 0xff`), so
            // a tree that drops its extras keeps it: the build is the original's node.
            PrimitiveCall::Padded {
                call,
                pad: sims_antics::ast::OperandPad::Fill(0xff),
            } if **call == PrimitiveCall::NotifyIdle => "notify_out_of_idle()".to_owned(),
            // v2 restores `stack_obj` after the call (and, as a condition, carries the
            // result through a local).
            PrimitiveCall::RunFunctionalTree {
                function,
                change_icon,
            } if *function <= 255 && self.extra() => {
                if *change_icon {
                    format!("stack_obj.run_functional_with_icon({function})")
                } else {
                    format!("stack_obj.run_functional({function})")
                }
            }
            PrimitiveCall::SetToNext { .. } => return self.set_to_next(p),
            PrimitiveCall::ClearMotiveChanges if self.wave2() => {
                "clear_motive_changes()".to_owned()
            }
            PrimitiveCall::SetMotiveChange {
                motive,
                delta_per_hour,
                stop_at,
            } if *motive < 16 && self.wave2() => {
                let motive = motive_index(i16::from(*motive));
                format!(
                    "set_motive_change({motive}, {}, {})",
                    self.rvalue(delta_per_hour)?,
                    self.rvalue(stop_at)?
                )
            }
            // `.spawn_into_stack()` is the primitive alone: the new object stays selected (v2
            // saves and restores `stack_obj` around `.spawn()` otherwise).
            PrimitiveCall::CreateObject {
                guid,
                mode,
                flags,
                local: LocalRef::Index(local),
            } if self.cursor.is_none() && self.wave2() => {
                let local_mod = match (mode, local) {
                    (8 | 9, i) => format!(".local({})", self.local_name(u16::from(*i))?),
                    (_, 0) => String::new(),
                    _ => return None,
                };
                let mode_name =
                    create_mode_name(*mode).map_or_else(|| mode.to_string(), str::to_owned);
                let mut chain = format!("CreateObject::new({})", self.guid(*guid));
                if mode_name != "here" {
                    chain.push_str(&format!(".at({mode_name})"));
                }
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                chain.push_str(&local_mod);
                format!("{chain}.spawn_into_stack()")
            }
            PrimitiveCall::Breakpoint { cond } => format!("breakpoint({})", self.rvalue(cond)?),
            PrimitiveCall::BreakpointInvalidScope { scope, index } if self.wave3() => {
                format!("Breakpoint::invalid_scope({scope:#06x}, {index}).run()")
            }
            PrimitiveCall::Random { dst, range } => {
                let range = self.rvalue(range)?;
                if range.starts_with("global[") || range.starts_with("world.") {
                    return None;
                }
                format!("random(&mut {}, {range})", self.lvalue(dst)?)
            }
            PrimitiveCall::ActionString { table, index } => {
                format!("action_label({table}, {index})")
            }
            PrimitiveCall::Padded { call, .. }
                if matches!(call.as_ref(), PrimitiveCall::ActionString { .. }) && self.extra() =>
            {
                return self.builtin(call);
            }
            PrimitiveCall::ShowString { table, index } => {
                format!("show_string({table}, {index})")
            }
            // Frame-local forms: flag 0x02 reads the object from local N (`local[N]`), flag 0x01
            // the icon from local M (`.icon(var)`); an unread icon byte is `.pad(4, icon)`.
            PrimitiveCall::PushInteraction {
                menu,
                object_slot: LocalRef::Index(object_slot),
                priority,
                flags,
                icon_local: LocalRef::Index(icon),
            } if (flags & 0x02 != 0 || (flags & 0x01 == 0 && *icon != 0)) && self.wave3() => {
                // A named local holds the object as it holds the icon (v3.1). Strict lifts
                // keep `local[N]`: there a named object word can leave the node raw (15 files
                // in the v70 strict relift), where the number keeps it idiomatic.
                let object = if flags & 0x02 != 0 {
                    self.model
                        .behavioral
                        .then(|| self.local_name(u16::from(*object_slot)))
                        .flatten()
                        .or_else(|| self.local_word(i16::from(*object_slot), false))?
                } else {
                    object_slot.to_string()
                };
                let mut chain = format!("PushInteraction::new({menu}, {object})");
                if *priority != 0 {
                    chain.push_str(&format!(".priority({priority})"));
                }
                let eff_flags = flags & !0x03;
                if eff_flags != 0 {
                    chain.push_str(&format!(".flags({eff_flags})"));
                }
                if flags & 0x01 != 0 {
                    let i = u16::from(*icon);
                    let name = self
                        .local_name(i)
                        .or_else(|| self.local_word(i16::try_from(i).ok()?, false))?;
                    chain.push_str(&format!(".icon({name})"));
                } else if *icon != 0 && self.pads() {
                    chain.push_str(&format!(".pad(4, {icon})"));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::PushInteraction {
                menu,
                object_slot: LocalRef::Index(object_slot),
                priority,
                flags,
                icon_local: LocalRef::Index(0),
            } if flags & 0x03 == 0 => {
                let mut chain = format!("PushInteraction::new({menu}, {object_slot})");
                if *priority != 0 {
                    chain.push_str(&format!(".priority({priority})"));
                }
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                format!("{chain}.run()")
            }
            // Flag 0x01 reads the icon from a local, which `.icon(var)` names (and implies).
            PrimitiveCall::PushInteraction {
                menu,
                object_slot: LocalRef::Index(object_slot),
                priority,
                flags,
                icon_local: LocalRef::Index(icon),
            } if flags & 0x03 == 0x01 && self.wave2() => {
                let mut chain = format!("PushInteraction::new({menu}, {object_slot})");
                if *priority != 0 {
                    chain.push_str(&format!(".priority({priority})"));
                }
                let eff_flags = flags & !0x01;
                if eff_flags != 0 {
                    chain.push_str(&format!(".flags({eff_flags})"));
                }
                chain.push_str(&format!(".icon({})", self.local_name(u16::from(*icon))?));
                format!("{chain}.run()")
            }
            PrimitiveCall::RunTreeByName {
                table,
                index,
                mode,
                global,
            } => {
                let mut chain = format!("RunTreeByName::new({table}, {index})");
                if *mode != 0 {
                    chain.push_str(&format!(".mode({mode})"));
                }
                if *global {
                    chain.push_str(".global()");
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::GoToRelative {
                location,
                facing,
                options,
            } => {
                let mut chain = format!("GoToRelative::at({location})");
                if *facing != 0 {
                    chain.push_str(&format!(".facing({facing})"));
                }
                if *options != 0 {
                    chain.push_str(&format!(".options({options})"));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::ManageInventory {
                operation,
                kind,
                flags,
                guid,
            } => {
                let mut chain =
                    format!("Inventory::new({operation}, {kind}, {})", self.guid(*guid));
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::Refresh { target, mode } if *target <= 1 => {
                format!("refresh({target}, {mode})")
            }
            PrimitiveCall::SetHeadline {
                use_stack_object,
                local: LocalRef::Index(local),
                index,
                kind,
                duration,
                options,
            } => {
                // v3.3 Wave 7C-2: a local operand as `.local(x)` (an `i16` or object-ID local,
                // v3.3 Wave 7B-1), with the wave 2 spellings.
                let local = match local {
                    0 => None,
                    i if self.wave2() => Some(self.local_name(u16::from(*i))?),
                    _ => return None,
                };
                let mut chain = format!("Headline::new({kind}, {index})");
                if *duration != 0 {
                    chain.push_str(&format!(".duration({duration})"));
                }
                if *options != 0 {
                    chain.push_str(&format!(".options({options})"));
                }
                if *use_stack_object {
                    chain.push_str(".on_stack_obj()");
                }
                if let Some(local) = local {
                    chain.push_str(&format!(".local({local})"));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::SpecialEffect {
                duration,
                kind,
                size,
                flags,
                str_index,
            } if flags & 0x20 == 0 => {
                let mut chain = format!("SpecialEffect::new({kind})");
                if *duration != 0 {
                    chain.push_str(&format!(".duration({duration})"));
                }
                if *size != 0 {
                    chain.push_str(&format!(".size({size})"));
                }
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                if *str_index != 0 {
                    chain.push_str(&format!(".str_index({str_index})"));
                }
                format!("{chain}.run()")
            }
            // v3.3 Wave 7C-2: Test Sim Interacting With as `is_using_stack_obj()` (the running
            // person) or `is_using_stack_obj(person)`, and opcode 10's two modes as the
            // interface-event builtins (v3.3 Wave 7B-1). A tree the compiler refuses them in
            // (an object's own tree when the object is no person) is written without the
            // wave 2 spellings, as for the others.
            PrimitiveCall::TestSimInteractingWith { person: None } if self.wave2() => {
                "is_using_stack_obj()".to_owned()
            }
            PrimitiveCall::TestSimInteractingWith {
                person: Some(person),
            } if self.wave2() => {
                format!("is_using_stack_obj({})", self.rvalue(person)?)
            }
            PrimitiveCall::Tutorial { mode: 0 } if self.wave2() => {
                "take_interface_events()".to_owned()
            }
            PrimitiveCall::Tutorial { mode: 1 } if self.wave2() => {
                "release_interface_events()".to_owned()
            }
            // The pad covers only bytes the VM reads no differently.
            PrimitiveCall::Padded { call, pad } if self.extra() => {
                return self
                    .padded_find_location(call, pad)
                    .or_else(|| self.builtin(call))
                    .or_else(|| self.pilot_builtin(p));
            }
            _ => self.pilot_builtin(p)?,
        })
    }

    /// A padded `FindLocation` with its unread operand bytes written back as `.pad(i, v)`
    /// (v3.3 Wave 7I-2), where the tree keeps its pads ([`Self::pads`]): byte 1 without a
    /// `NearLocal` flag (flag bit 0), and bytes 3 to 7. `None` for any other pad, which the
    /// plain call leaves out.
    fn padded_find_location(
        &self,
        call: &PrimitiveCall,
        pad: &sims_antics::ast::OperandPad,
    ) -> Option<String> {
        let (
            PrimitiveCall::FindLocation {
                mode,
                flags,
                local: LocalRef::Index(local),
            },
            sims_antics::ast::OperandPad::Bytes(bytes),
        ) = (call, pad)
        else {
            return None;
        };
        if !self.pads() {
            return None;
        }
        let near = flags & 1 != 0;
        let mut pads = bytes.clone();
        if !near && *local != 0 {
            pads.push((1, *local));
        }
        pads.sort_unstable();
        let unread = |i: u8| (i == 1 && !near) || (3..=7).contains(&i);
        if pads.windows(2).any(|w| w[0].0 == w[1].0) || !pads.iter().all(|&(i, _)| unread(i)) {
            return None;
        }
        let mut chain = format!("FindLocation::new({mode})");
        if *flags != 0 {
            chain.push_str(&format!(".flags({flags})"));
        }
        if near {
            chain.push_str(&format!(".local({})", self.local_name(u16::from(*local))?));
        }
        for (i, v) in pads {
            chain.push_str(&format!(".pad({i}, {v})"));
        }
        Some(format!("{chain}.run()"))
    }

    fn pilot_builtin(&self, p: &PrimitiveCall) -> Option<String> {
        let text = match unpadded(p) {
            PrimitiveCall::ChangeSuit {
                index,
                scope,
                remove,
            } => {
                if *remove {
                    format!("ChangeSuit::remove({index}, {scope}).run()")
                } else {
                    format!("ChangeSuit::wear({index}, {scope}).run()")
                }
            }
            PrimitiveCall::Burn { mode, flags } => {
                if *flags == 0 {
                    format!("burn({mode})")
                } else {
                    format!("burn({mode}, {flags})")
                }
            }
            PrimitiveCall::LookTowards { mode } => format!("look_towards({mode})"),
            PrimitiveCall::DropOnto {
                src: SlotSpec::Literal(src),
                dst: SlotSpec::Literal(dst),
            } => format!("drop_onto({src}, {dst})"),
            // PR I-4: a slot read from a tree parameter.
            PrimitiveCall::DropOnto { src, dst } if self.wave3() => format!(
                "drop_onto({}, {})",
                self.slot_spec(src)?,
                self.slot_spec(dst)?
            ),
            // PR I-4: mode 1 reads the slot from a parameter; the others read none.
            PrimitiveCall::Reach {
                mode,
                moves,
                slot_param,
            } if self.wave3() => {
                let mut chain = format!("Reach::new({mode})");
                if *moves {
                    chain.push_str(".moves()");
                }
                match (*mode, *slot_param) {
                    (1, p) => chain.push_str(&format!(".slot({})", self.param_slot(p)?)),
                    (_, 0) => {}
                    _ => return None,
                }
                format!("{chain}.run()")
            }
            // PR I-4: skin, age and sex are read from `i16` locals.
            PrimitiveCall::MakeNewCharacter {
                skin: LocalRef::Index(skin),
                age: LocalRef::Index(age),
                sex: LocalRef::Index(sex),
                species,
            } if *species <= 2 && self.wave3() => {
                let s = self.local_name(u16::from(*skin))?;
                let a = self.local_name(u16::from(*age))?;
                let x = self.local_name(u16::from(*sex))?;
                if *species == 0 {
                    format!("make_new_character({s}, {a}, {x})")
                } else {
                    format!("make_new_character({s}, {a}, {x}, {species})")
                }
            }
            PrimitiveCall::FindLocation {
                mode,
                flags,
                local: LocalRef::Index(local),
            } => {
                let mut chain = format!("FindLocation::new({mode})");
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                // Operand byte 1 is the local a `NearLocal` search (flag bit 0) reads; without
                // that flag the VM reads nothing there, so a nonzero byte is `.pad(1, v)` (the
                // pads a behavioral tree may leave out, [`Self::pads`]), never a local.
                if flags & 1 != 0 {
                    chain.push_str(&format!(".local({})", self.local_name(u16::from(*local))?));
                } else if *local != 0 && self.pads() {
                    chain.push_str(&format!(".pad(1, {local})"));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::Relationship {
                column,
                direction,
                flags,
                local: LocalRef::Index(local),
                value,
            } => {
                // A cell the primitive writes (or, with flag 4, reads): a local, a temp or
                // a parameter; with flag 4 also a literal. Since wave 3, also an `i16` word
                // of an object (`widened`; see [`Self::relationship_widens`]).
                let mut widened = false;
                let value = match value {
                    OperandRef::Direct(Operand { scope: 25, index }) => {
                        self.local_name(u16::try_from(*index).ok()?)?
                    }
                    OperandRef::Direct(Operand { scope: 8 | 9, .. }) if self.wave2() => {
                        self.lvalue(value)?
                    }
                    OperandRef::Direct(Operand { scope: 7, index })
                        if flags & 4 != 0 && self.wave2() =>
                    {
                        index.to_string()
                    }
                    // An attribute, an object data word, a motive or a person word of an
                    // object; with flag 4 also a value the node only reads: a global (`world.*`
                    // is `global[N]`, an `i16`), a constant, a job field or a neighborhood
                    // data word. A slot names an object, not an `i16`, so it stays raw.
                    OperandRef::Direct(
                        o @ Operand {
                            scope: 0 | 1 | 3 | 4 | 14 | 15 | 18 | 19,
                            ..
                        },
                    ) if self.relationship_widens(o, *direction, *local) => {
                        widened = true;
                        if flags & 4 != 0 {
                            self.rvalue(value)?
                        } else {
                            self.lvalue(value)?
                        }
                    }
                    OperandRef::Direct(
                        o @ Operand {
                            scope: 6 | 26 | 33 | 34,
                            ..
                        },
                    ) if flags & 4 != 0 && self.relationship_widens(o, *direction, *local) => {
                        widened = true;
                        self.rvalue(value)?
                    }
                    _ => return None,
                };
                let mut chain = match *direction {
                    0 => {
                        let mut c = "Rel::from_me()".to_owned();
                        if *local != 0 {
                            c.push_str(&format!(".local({})", self.local_name(u16::from(*local))?));
                        }
                        c
                    }
                    1 => {
                        let mut c = "Rel::to_me()".to_owned();
                        if *local != 0 {
                            c.push_str(&format!(".local({})", self.local_name(u16::from(*local))?));
                        }
                        c
                    }
                    2 => format!(
                        "Rel::between(stack_obj, {})",
                        self.local_name(u16::from(*local))?
                    ),
                    3 => format!(
                        "Rel::between({}, stack_obj)",
                        self.local_name(u16::from(*local))?
                    ),
                    _ => return None,
                };
                if *column != 0 {
                    chain.push_str(&format!(".column({column})"));
                }
                if flags & 2 != 0 {
                    chain.push_str(".neighborhood()");
                }
                let extra_flags = flags & !7;
                if extra_flags != 0 {
                    chain.push_str(&format!(".flags({extra_flags})"));
                }
                if widened && !self.wave3() {
                    return None;
                }
                let write = flags & 4 != 0;
                let fail = flags & 1 != 0;
                match (write, fail) {
                    (false, false) => format!("{chain}.get(&mut {value})"),
                    (false, true) => format!("{chain}.try_get(&mut {value})"),
                    (true, false) => format!("{chain}.set({value})"),
                    (true, true) => format!("{chain}.try_set({value})"),
                }
            }
            PrimitiveCall::OldRelationship {
                write,
                column,
                param,
                direction,
                flags,
            } => {
                if !(0..=127).contains(param) {
                    return None;
                }
                let mut chain = match *direction {
                    0 => "Rel::from_me()".to_owned(),
                    1 => "Rel::to_me()".to_owned(),
                    2 => "Rel::between(stack_obj, param[0])".to_owned(),
                    3 => "Rel::between(param[0], stack_obj)".to_owned(),
                    _ => return None,
                };
                if *column != 0 {
                    chain.push_str(&format!(".column({column})"));
                }
                if flags & 2 != 0 {
                    chain.push_str(".neighborhood()");
                }
                chain.push_str(".legacy()");
                let extra_flags = flags & !3;
                if extra_flags != 0 {
                    chain.push_str(&format!(".flags({extra_flags})"));
                }
                let fail = flags & 1 != 0;
                match (*write, fail) {
                    (false, false) => format!("{chain}.get(&mut param[{param}])"),
                    (false, true) => format!("{chain}.try_get(&mut param[{param}])"),
                    (true, false) => format!("{chain}.set(param[{param}])"),
                    (true, true) => format!("{chain}.try_set(param[{param}])"),
                }
            }
            PrimitiveCall::GenericCall { routine } => format!("generic_call({routine})"),
            PrimitiveCall::RouteTo {
                slot,
                source,
                flags,
            } if *source <= 2 => {
                let mut chain = match *source {
                    1 => format!("Route::to({slot})"),
                    2 => format!("Route::to_global({slot})"),
                    0 => format!("Route::to_param({slot})"),
                    _ => unreachable!(),
                };
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::Snap { slot, mode, flags } if *mode <= 4 => {
                let mut chain = match *mode {
                    3 => format!("Snap::to({slot})"),
                    4 => format!("Snap::to_global({slot})"),
                    0 => format!("Snap::to_param({slot})"),
                    1 => {
                        if *slot == 0 {
                            "Snap::into_container()".to_owned()
                        } else {
                            format!("Snap::into_container({slot})")
                        }
                    }
                    2 => {
                        if *slot == 0 {
                            "Snap::in_front()".to_owned()
                        } else {
                            format!("Snap::in_front({slot})")
                        }
                    }
                    _ => unreachable!(),
                };
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                format!("{chain}.run()")
            }
            _ => return None,
        };
        self.extra().then_some(text)
    }

    /// In-place step, `SetToNext::<mode>(...).step([&mut cursor])`: one primitive that moves
    /// the stack object (or another cursor). Not inside a loop whose cursor is `stack_obj`.
    fn set_to_next(&self, p: &PrimitiveCall) -> Option<String> {
        let PrimitiveCall::SetToNext {
            mode,
            guid,
            dest,
            local,
        } = p
        else {
            return None;
        };
        if self.cursor.is_some() || !self.extra() {
            return None;
        }
        let step_arg = match dest {
            None => String::new(),
            Some(d) if is_operand(d, 10, 0) => "&mut stack_obj".to_owned(),
            // A local, a parameter or a temp (`temp[0]` to `temp[7]`).
            Some(OperandRef::Direct(Operand { scope, index }))
                if (*scope == 25 || *scope == 9 || (*scope == 8 && (0..8).contains(index)))
                    && self.wave2() =>
            {
                format!("&mut {}", self.lvalue(dest.as_ref()?)?)
            }
            Some(_) => return None,
        };
        let base = mode & 0x7F;
        if base != 9 && !matches!(local, LocalRef::Index(0)) {
            return None;
        }
        let guid_str = if *guid == 0 {
            "0".to_owned()
        } else {
            self.guid(*guid)
        };
        let mut chain = match base {
            0 => "SetToNext::all()".to_owned(),
            1 => "SetToNext::person()".to_owned(),
            2 => "SetToNext::non_person()".to_owned(),
            3 => "SetToNext::part()".to_owned(),
            4 => format!("SetToNext::guid({guid_str})"),
            5 => "SetToNext::neighbor()".to_owned(),
            6 => "SetToNext::category()".to_owned(),
            7 => format!("SetToNext::neighbor_guid({guid_str})"),
            8 => "SetToNext::on_tile()".to_owned(),
            9 => {
                let LocalRef::Index(i) = local else {
                    return None;
                };
                format!("SetToNext::beside({})", self.local_name(u16::from(*i))?)
            }
            10 => "SetToNext::career()".to_owned(),
            12 => "SetToNext::family()".to_owned(),
            _ => return None,
        };
        if !matches!(base, 4 | 7) && *guid != 0 {
            chain.push_str(&format!(".guid({guid_str})"));
        }
        Some(format!("{chain}.step({step_arg})"))
    }
}
