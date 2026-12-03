//! The registry's end-of-update pass: removals, dynamic groups, dialog owners, deferred people, reselecting a resident, and Play Mode's recovery.

use super::*;

impl Interpreter<'_> {
    /// The registry's pass at the end of a lot update (0x4412d1):
    ///
    /// 1. The dialogs, from the first record, starting over after each
    ///    one it acts on: a new record is shown (0x436da0: status 1) and,
    ///    if it stops the game, answered by the player then and there; a
    ///    finished one (status 5) is destroyed (0x448663). While a dialog
    ///    waits, the family panel is redrawn and the modal message loop
    ///    (0x5dab4b) lets the application poll the wait check (0x4d1a8b).
    ///    The answer can carry the bitmap ID that poll writes to global 12.
    /// 2. After a full pass, the queued removals, oldest first: each ID is
    ///    taken off the queue and, if it still names an object, the
    ///    object is removed at once ([`Interpreter::remove_now`],
    ///    0x44123f), a tile of a group with its whole group. A tile whose
    ///    type has the dynamic group function (8, 0x42344e) would first
    ///    leave its group (0x42346a), which is not ported. A partial
    ///    pass leaves the queue as it is; one that leaves a person queued
    ///    fails, since that person's animator would live on past the
    ///    refresh its take-off skipped
    ///    ([`Interpreter::take_off_to_remove`]).
    /// 3. Also after a full pass, on a tick count (already counted for this
    ///    update) that is a multiple of 40, registry byte 0x12
    ///    ([`sims_sim::neighbors::Neighbors::relationships_changed`]) is cleared
    ///    (0x4424cb).
    /// 4. If no Sim is selected, or the selected one is a visitor on a
    ///    residential lot, the game selects another household member
    ///    (`0x445501`, [`Interpreter::select_next_resident`]).
    pub fn end_of_update(
        &self,
        world: &mut World,
        partial: bool,
        player: &mut dyn Player,
        update: &mut Update,
    ) -> Result<(), TickError> {
        self.end_of_update_with(world, partial, player, None, update)
    }

    /// Registry end-of-update pass (`0x4412d1`), with Play Mode recovery when
    /// `play` is `Some`: removal, dynamic-group, dialog-owner, `+0x109`
    /// partial-pass person deferral, and resident-reselection faults are caught
    /// and cleaned up instead of halting the lot. Strict Mode (`play: None`)
    /// is unchanged.
    pub(super) fn end_of_update_with(
        &self,
        world: &mut World,
        partial: bool,
        player: &mut dyn Player,
        mut play: Option<&mut Play>,
        update: &mut Update,
    ) -> Result<(), TickError> {
        if play.is_some() {
            world
                .dialogs
                .records
                .retain(|record| world.objects.contains_key(&record.caller));
        }
        loop {
            let records = &mut world.dialogs.records;
            let Some(index) = records
                .iter()
                .position(|record| record.status == NEW || record.status == DONE)
            else {
                break;
            };
            if records[index].status == DONE {
                records.remove(index);
                continue;
            }
            if play.is_some() && !world.objects.contains_key(&records[index].caller) {
                records.remove(index);
                continue;
            }
            let record = &mut records[index];
            record.status = SHOWN;
            let kind = record.operands[5] & 0x7f;
            if dialog::informs(&record.operands) && matches!(kind, 5 | 7 | 8 | 11 | 13) {
                // `0x4443ab` constructed a dedicated neighborhood-picker dialog
                // with literal `0` (ignoring operand 7 bit 7 and portrait
                // formatting). For kind 13, `0x551285` initializes
                // `[dialog + 0xec] = 1` (`via_blimp: true`) without the
                // blocking path's global-34 override (`0x4421e3..0x442219`).
                let req = match kind {
                    5 => SpecialPanelRequest::DowntownLotPicker,
                    7 => {
                        let current_lot = world.globals.get(LOT).copied().unwrap_or(0);
                        let on_residential =
                            current_lot == 0 || self.program.zoning.get(&current_lot) == Some(&1);
                        SpecialPanelRequest::VacationLotPicker { on_residential }
                    }
                    8 => SpecialPanelRequest::OldTownLotPicker {
                        unleashed: self.program.expansions & 0x20 != 0,
                    },
                    11 => SpecialPanelRequest::StudioTownLotPicker { star_limo: false },
                    13 => SpecialPanelRequest::MagicTownLotPicker { via_blimp: true },
                    _ => unreachable!(),
                };
                let shown = ShownSpecialPanel {
                    tick: world.ticks,
                    request: req.clone(),
                };
                self.draw_panel_open(world, &req)?;
                self.refresh_family_panel(world);
                match player.special_panel(&shown) {
                    Some(resp) if req.accepts(&resp) => {
                        world.dialogs.records[index].status = DONE;
                        update.special_panels_answered.push((req, resp));
                        continue;
                    }
                    other => {
                        return Err(TickError::UnansweredSpecialPanel {
                            shown,
                            given: other,
                        });
                    }
                }
            }
            let Some(answers) = dialog::answers(record.operands[5]) else {
                let caller = record.caller;
                let msg =
                    format!("object {caller}'s dialog is of a kind that is not ported (0x436da0)");
                if play.is_some() {
                    // An informing dialog already branched; a yielding dialog
                    // needs `FIRST` so its caller consumes the answer once on
                    // its next tick instead of recreating the record forever.
                    record.status = if dialog::informs(&record.operands) {
                        DONE
                    } else {
                        FIRST
                    };
                    update.errors.push(ScriptError {
                        tick: world.ticks,
                        object: caller,
                        fault: Fault {
                            object: caller,
                            at: None,
                            trap: Trap::unsupported(msg),
                        },
                        in_thread: false,
                        then: None,
                        recovery: Recovery::Reset,
                    });
                    continue;
                }
                return Err(TickError::Unsupported(msg));
            };
            if !dialog::modal(&record.operands) {
                // `0x436da0`: a dialog that does not stop the game keeps its
                // widget (byte `0x69` clear) with the record shown, and the
                // game goes on. The player answers it between updates
                // (`Lot::answer_non_modal`, `0x4370be`), or its caller's
                // next `Dialog` closes it (`0x437058`). Co-op always does
                // this in play mode, as every peer must do the same; an
                // answer comes as a command (`Command::AnswerNonModalDialog`).
                if play.is_some()
                    && (self.coop.is_some()
                        || self
                            .special_panels
                            .is_some_and(|panels| panels.borrow().present_non_modal))
                {
                    update.non_modal_shown.push(record.caller);
                    continue;
                }
                let caller = record.caller;
                let msg = format!(
                    "object {caller} shows a dialog that does not stop the game; answering one \
                     while the game runs is not ported (0x436da0)"
                );
                if play.is_some() {
                    // For a non-modal choice dialog (`!informs`), supply
                    // `FIRST` so the yielding caller advances on its next turn
                    // and then marks the record `DONE`.
                    record.status = if dialog::informs(&record.operands) {
                        DONE
                    } else {
                        FIRST
                    };
                    // A text-entry dialog so answered keeps an empty text
                    // at its own place in its caller's list.
                    if record.holds_text() {
                        world.dialogs.keep_text(index, String::new());
                    }
                    update.errors.push(ScriptError {
                        tick: world.ticks,
                        object: caller,
                        fault: Fault {
                            object: caller,
                            at: None,
                            trap: Trap::unsupported(msg),
                        },
                        in_thread: false,
                        then: None,
                        recovery: Recovery::Reset,
                    });
                    continue;
                }
                return Err(TickError::Unsupported(msg));
            }
            let shown = Shown {
                tick: world.ticks,
                object: record.caller,
                answers,
                text_entry: record.operands[5] & 0x7f == 3,
            };
            // While the dialog waits, the game handles its messages, which
            // redraws the family panel.
            self.refresh_family_panel(world);
            let given = player.answer(&shown);
            let answer = match given {
                Some(answer) if answers.contains(&answer.status) => answer,
                other => {
                    return Err(TickError::Unanswered {
                        shown,
                        given: other.map(|answer| answer.status),
                    });
                }
            };
            if let Some(bitmap_id) = answer.bitmap_id {
                publish_waited_for(world, bitmap_id)?;
            }
            let record = &mut world.dialogs.records[index];
            // 0x4370be: the button's result, or done at once for a dialog
            // that only informs.
            record.status = if dialog::informs(&record.operands) {
                DONE
            } else {
                answer.status
            };
            let caller = record.caller;
            if record.operands[5] & 0x7f == 3 {
                let text = answer.text.unwrap_or_default();
                // The record keeps it until its caller reads the answer
                // (`sims_sim::Dialogs::texts`).
                if record.status == FIRST {
                    world.dialogs.keep_text(index, text.clone());
                }
                update.dialog_text = Some(text);
            }
            update.answered.push((caller, answer.status));
        }
        self.end_of_update_special_panels(world, player, update)?;
        if partial
            && play.is_none()
            && let Some(&id) = world.removals.iter().find(|id| {
                world
                    .objects
                    .get(id)
                    .is_some_and(|object| object.person.is_some())
            })
        {
            return Err(TickError::Unsupported(format!(
                "person {id} stays queued for removal after a partial pass; its animator's \
                 refresh as it left the lot (0x58da12) depends on whether the view drew it \
                 (animator byte +0x109), which is not kept"
            )));
        }
        if !partial {
            while !world.removals.is_empty() {
                let id = world.removals.remove(0);
                let Some(object) = world.objects.get(&id) else {
                    continue;
                };
                let guid = object.guid;
                let has_multipart = object.multipart.is_some();
                let master = crate::interpreter::object_definition(self.catalog, world, guid)
                    .and_then(|d| self.program.definition(d.resource, d.chunk))
                    .map(|words| words[10]);
                let master = match master {
                    Some(master) => master,
                    None => {
                        let fault = Fault {
                            object: id,
                            at: None,
                            trap: Trap::invalid(format!("no definition for GUID 0x{guid:08X}")),
                        };
                        if let Some(play) = play.as_deref_mut() {
                            update.errors.push(ScriptError {
                                tick: world.ticks,
                                object: id,
                                fault,
                                in_thread: false,
                                then: None,
                                recovery: Recovery::Parked(None),
                            });
                            for gone in self.force_remove_object(world, id, &mut update.errors) {
                                play.fresh.remove(&gone);
                            }
                            world
                                .dialogs
                                .records
                                .retain(|r| world.objects.contains_key(&r.caller));
                            update.removed.push(id);
                            continue;
                        }
                        return Err(fault.into());
                    }
                };
                // 0x442450 to 0x4424b0: a tile of a group whose type has
                // the dynamic group function leaves its group first.
                if master != 0
                    && has_multipart
                    && self.has_function(world, id, function::DYNAMIC_GROUP)
                    && let Err(fault) = self.leave_group(world, id)
                {
                    if play.is_some() {
                        update.errors.push(ScriptError {
                            tick: world.ticks,
                            object: id,
                            fault,
                            in_thread: false,
                            then: None,
                            recovery: Recovery::Reset,
                        });
                        crate::placement::unlink_tile_force(world, id);
                    } else {
                        return Err(fault.into());
                    }
                }
                if !world.objects.contains_key(&id) {
                    if let Some(play) = play.as_deref_mut() {
                        play.fresh.remove(&id);
                        world
                            .dialogs
                            .records
                            .retain(|r| world.objects.contains_key(&r.caller));
                    }
                    update.removed.push(id);
                    continue;
                }
                if world.dialogs.records.iter().any(|r| r.caller == id) {
                    if play.is_some() {
                        world.dialogs.records.retain(|r| r.caller != id);
                    } else {
                        return Err(TickError::Unsupported(format!(
                            "removing object {id}, which owns a dialog, is not ported"
                        )));
                    }
                }
                if let Some(play) = play.as_deref_mut() {
                    let group_parts = self.parts(world, id).unwrap_or_else(|_| vec![id]);
                    let local_deleted = RefCell::new(Vec::new());
                    let deleted_log = self.deleted.unwrap_or(&local_deleted);
                    let deleted_before = deleted_log.borrow().len();
                    let remover = Interpreter {
                        deleted: Some(deleted_log),
                        draining_removals: true,
                        ..*self
                    };
                    if let Err(fault) = remover.remove_now(world, id) {
                        update.errors.push(ScriptError {
                            tick: world.ticks,
                            object: id,
                            fault,
                            in_thread: false,
                            then: None,
                            recovery: Recovery::Parked(None),
                        });
                        // Exclude any part ID already deleted during this
                        // `remove_now` call: if a later part's Reset callback
                        // created a brand-new object reusing that ID, the
                        // fallback must NOT delete the replacement!
                        let already_deleted: std::collections::BTreeSet<u16> = deleted_log.borrow()
                            [deleted_before..]
                            .iter()
                            .copied()
                            .collect();
                        for &gone in &already_deleted {
                            play.fresh.remove(&gone);
                        }
                        for part in group_parts {
                            if already_deleted.contains(&part) {
                                continue;
                            }
                            for gone in remover.force_remove_object(world, part, &mut update.errors)
                            {
                                play.fresh.remove(&gone);
                            }
                        }
                        if !already_deleted.contains(&id) && world.objects.contains_key(&id) {
                            for gone in remover.force_remove_object(world, id, &mut update.errors) {
                                play.fresh.remove(&gone);
                            }
                        }
                        play.fresh.remove(&id);
                    }
                    // Drop any orphaned dialog records left by deleted held
                    // children, multi-tile partners, or removal callbacks that
                    // posted an informing dialog on an object being removed.
                    world
                        .dialogs
                        .records
                        .retain(|r| world.objects.contains_key(&r.caller));
                } else {
                    let remover = Interpreter {
                        draining_removals: true,
                        ..*self
                    };
                    remover.remove_now(world, id)?;
                }
                update.removed.push(id);
            }
            // 0x4424cb: on a tick count that is a multiple of 40, registry
            // byte 0x12 is cleared, after a call that only returns
            // (0x46fb64).
            if world.neighbors.relationships_changed && (world.ticks as i32) % 40 == 0 {
                world.neighbors.relationships_changed = false;
            }
        }
        // A text goes with its record: read, closed, or removed with its
        // caller above.
        world.dialogs.prune_texts();
        let lot = global(world, LOT)?;
        let reselect = match selected(world) {
            // `0x445501` (`0x4455e8..0x4456e3`): when the active family
            // (`game + 0x10`) has zero members (an unoccupied lot), scanning
            // for a replacement Sim returns NULL without changing selection.
            None => match self.active_family {
                Some(members) => !members.is_empty(),
                // With global 9 at 0 the game holds the family numbered 0
                // (0x428041 at 0x42827c..0x42830d), which the World keeps.
                None if world.globals.get(9).copied().unwrap_or(0) == 0 => {
                    crate::person_factory::family_zero_members(None, world)
                        .is_none_or(|members| !members.is_empty())
                }
                None => true,
            },
            Some(sim) => {
                let visitor = world
                    .objects
                    .get(&sim)
                    .and_then(|o| o.person.as_ref())
                    .and_then(|p| p.data.get(person::VISITOR))
                    .copied()
                    .unwrap_or(0);
                // The original also asks that the dword at 0x6e4f64 be 0
                // (0x442563). It starts 0 (zero-initialised data) and its
                // one writer is typed text command 41 (0x4f961d, through
                // the switch at 0x4f8815), a cheat the simulation does not
                // take, so it is 0 here. Verified by disassembly.
                self.program.zoning.get(&lot) == Some(&1) && visitor != 0
            }
        };
        if reselect {
            let before = selected(world);
            let mut reselect_faulted = false;
            let chosen = match self.select_next_resident(world) {
                Ok(chosen) => chosen,
                Err(fault) if play.is_some() => {
                    reselect_faulted = true;
                    update.errors.push(ScriptError {
                        tick: world.ticks,
                        object: fault.object,
                        fault,
                        in_thread: false,
                        then: None,
                        recovery: Recovery::Reset,
                    });
                    // Reconcile global 3 with the live `selected` flag (for
                    // example if `select` marked a resident selected before
                    // faulting on an unported date marker in `move_indicators`).
                    let reconciled = selected(world).map_or(0, |sim| sim as i16);
                    if let Some(slot) = world.globals.get_mut(3) {
                        *slot = reconciled;
                    }
                    None
                }
                Err(fault) => return Err(fault.into()),
            };
            let after = selected(world);
            if let Some(coop) = self.coop
                && (chosen.is_some() || after != before || reselect_faulted)
            {
                let mut ctx = coop.borrow_mut();
                let host_id = ctx.session.host_id;
                if let Some(host) = ctx.session.players.get_mut(&host_id) {
                    host.selected_sim = after;
                }
            }
        }
        Ok(())
    }
}
