//! The dialog primitive, and the pickers it opens: lots, the wardrobe, the Charm transform, calling a neighbor, pets and the reference book.

use super::*;

impl Machine<'_, '_> {
    pub(crate) fn dialog(&mut self, operands: &[u8; 8]) -> Result<Flow, Trap> {
        let kind = operands[5] & 0x7f;
        let me = self.me;
        // `0x451562..0x45158d` runs unconditionally before the `informs` check
        // (`0x451593`) and the `kind` dispatch (`0x4515ae..0x4515b1`).
        let records = &mut self.world.dialogs.records;
        let mut found = records.iter().position(|record| record.caller == me);
        if let Some(index) = found {
            match records[index].status {
                SHOWN => {
                    records[index].status = DONE;
                    found = None;
                }
                DONE => found = None,
                _ => {}
            }
        }
        // `0x451593..0x4515a9`: when `informs` (operand 7 bit 0) is set, call
        // `0x4443ab` and take the true branch immediately. `0x4443ab` has
        // dedicated neighborhood-picker constructors for kinds 5, 7, 8, 11, 13
        // (skipping `0x43601c` / portrait formatting) and routes ordinary kinds
        // `0..=4` through `0x435d8a` + `0x43601c`.
        if informs(operands) {
            let record = Dialog {
                caller: me,
                operands: *operands,
                status: NEW,
            };
            match kind {
                0..=4 => {
                    self.dialog_portrait(operands)?;
                    self.world.dialogs.records.push(record);
                    return Ok(Flow::Branch(true));
                }
                5 | 7 | 8 | 11 | 13 => {
                    self.world.dialogs.records.push(record);
                    return Ok(Flow::Branch(true));
                }
                _ => {
                    return Err(Trap::unsupported(format!(
                        "Dialog kind {kind} (operand 5) with informs flag (operand 7 bit 0) is \
                         not ported (0x4443ab)"
                    )));
                }
            }
        }
        if kind > 15 {
            return Err(Trap::unsupported(format!(
                "Dialog kind {kind} (operand 5) is unknown, which is not ported (0x451552)"
            )));
        }
        match kind {
            5 => return self.dialog_lot_picker(5, false, |sp| &mut sp.downtown_lot),
            7 => return self.dialog_lot_picker(7, false, |sp| &mut sp.vacation_lot),
            8 => return self.dialog_lot_picker(8, false, |sp| &mut sp.old_town_lot),
            11 => return self.dialog_lot_picker(11, false, |sp| &mut sp.studio_lot),
            13 => return self.dialog_lot_picker(13, true, |sp| &mut sp.magic_lot),
            6 => return self.dialog_wardrobe(),
            14 => return self.dialog_charm_transform(),
            10 => return self.dialog_call_neighbor(),
            9 => return self.dialog_pet_picker(),
            12 => {
                let caller = self.me()?.person.is_some().then_some(me);
                return self.dialog_reference_book(SpecialPanelRequest::SpellBook { caller });
            }
            15 => {
                let caller = self.me()?.person.is_some().then_some(me);
                return self.dialog_reference_book(SpecialPanelRequest::CookBook { caller });
            }
            _ => {}
        }
        let record = Dialog {
            caller: me,
            operands: *operands,
            status: NEW,
        };
        let Some(index) = found else {
            self.dialog_portrait(operands)?;
            self.world.dialogs.records.push(record);
            return Ok(Flow::Yield);
        };
        let status = self.world.dialogs.records[index].status;
        // The record's own text, before the acknowledgment closes it.
        let text = if status == FIRST {
            self.world.dialogs.take_text(me)
        } else {
            None
        };
        let records = &mut self.world.dialogs.records;
        if (FIRST..=THIRD).contains(&status) {
            records[index].status = DONE;
        }
        let temp = usize::from((operands[7] >> 4) & 7);
        Ok(match status {
            NEW | SHOWN => Flow::Yield,
            FIRST => {
                // 0x451a6b..0x451a85: a text-entry dialog's text goes from
                // its record to the global the game reads it from.
                if kind == 3
                    && let Some(slot) = self.dialog_text
                {
                    *slot.borrow_mut() = text.unwrap_or_default();
                }
                Flow::Branch(true)
            }
            SECOND => {
                if kind == 2 {
                    self.set_temp(temp, 0)?;
                }
                self.world.dialogs.declined = -1;
                Flow::Branch(false)
            }
            THIRD => {
                if kind == 2 {
                    self.set_temp(temp, 1)?;
                }
                Flow::Branch(false)
            }
            _ => Flow::Branch(true),
        })
    }

    /// Kinds 5 (`reg+0xea`), 7 (`reg+0xec`), 8 (`reg+0xf2`), 11 (`reg+0xee`),
    /// and 13 (`reg+0xf0`) at `0x4515b3..0x451656`: if the slot is 0, arm it
    /// to -1 and yield (except kind 13 when `magic_picker_blocked` / `[0x6f2a58]+0xf8`
    /// is set at `0x451628..0x451634`, which yields without arming `-1`);
    /// otherwise copy the picked lot into `temp 0`, clear the slot to 0, and
    /// take the true branch.
    fn dialog_lot_picker(
        &mut self,
        kind: u8,
        check_magic_blocked: bool,
        slot: impl FnOnce(&mut SpecialPanels) -> &mut i16,
    ) -> Result<Flow, Trap> {
        let Some(panels) = self.special_panels else {
            return Err(Trap::unsupported(format!(
                "Dialog kind {kind} (operand 5) requires Interpreter::special_panels (0x451552)"
            )));
        };
        let value = {
            let mut panels = panels.borrow_mut();
            let blocked = check_magic_blocked && panels.magic_picker_blocked;
            let field = slot(&mut panels);
            let value = *field;
            if value == 0 {
                if !blocked {
                    *field = -1;
                }
                return Ok(Flow::Yield);
            }
            *field = 0;
            value
        };
        self.set_temp(0, value)?;
        Ok(Flow::Branch(true))
    }

    /// Kind 6 (`0x451657..0x4516f8`): Wardrobe / Clothing Shop picker
    /// (`reg+0xf4`, `+0xf6`, `+0xf8`).
    fn dialog_wardrobe(&mut self) -> Result<Flow, Trap> {
        if self.me()?.person.is_none() {
            return Err(Trap::native(0x1c, "object is not a person"));
        }
        let Some(panels) = self.special_panels else {
            return Err(Trap::unsupported(
                "Dialog kind 6 (operand 5) requires Interpreter::special_panels (0x451657)".into(),
            ));
        };
        let me = self.me;
        let mode = *self
            .me()?
            .temps
            .first()
            .ok_or_else(|| Trap::native(2, "temp out of range"))?;
        let outcome = {
            let mut sp = panels.borrow_mut();
            match sp.wardrobe_caller {
                None => {
                    sp.wardrobe_status = mode;
                    sp.wardrobe_caller = Some(me);
                    None
                }
                Some(owner) if owner == me => {
                    let index = sp.wardrobe_index;
                    let accepted = sp.wardrobe_status == SPECIAL_PANEL_ACCEPTED;
                    sp.wardrobe_status = 0;
                    sp.wardrobe_caller = None;
                    Some((index, accepted))
                }
                Some(_) => {
                    sp.wardrobe_status = 0;
                    sp.wardrobe_caller = None;
                    Some((0, false))
                }
            }
        };
        match outcome {
            None => Ok(Flow::Yield),
            Some((index, accepted)) => {
                self.set_temp(0, index)?;
                Ok(Flow::Branch(accepted))
            }
        }
    }

    /// Kind 14 (`0x4516f9..0x451799`): Magic Charm Transform picker
    /// (`reg+0xf4`, `+0xf6`, `+0xfc`).
    fn dialog_charm_transform(&mut self) -> Result<Flow, Trap> {
        if self.me()?.person.is_none() {
            return Err(Trap::native(0x1c, "object is not a person"));
        }
        let Some(panels) = self.special_panels else {
            return Err(Trap::unsupported(
                "Dialog kind 14 (operand 5) requires Interpreter::special_panels (0x4516f9)".into(),
            ));
        };
        let me = self.me;
        let input = *self
            .me()?
            .temps
            .first()
            .ok_or_else(|| Trap::native(2, "temp out of range"))?;
        let outcome = {
            let mut sp = panels.borrow_mut();
            match sp.charm_caller {
                None => {
                    sp.wardrobe_index = input;
                    sp.charm_caller = Some(me);
                    None
                }
                Some(owner) if owner == me => {
                    let index = sp.wardrobe_index;
                    let accepted = sp.wardrobe_status == SPECIAL_PANEL_ACCEPTED;
                    sp.wardrobe_index = 0;
                    sp.charm_caller = None;
                    Some((index, accepted))
                }
                Some(_) => {
                    sp.wardrobe_index = 0;
                    sp.charm_caller = None;
                    Some((0, false))
                }
            }
        };
        match outcome {
            None => Ok(Flow::Yield),
            Some((index, accepted)) => {
                self.set_temp(0, index)?;
                Ok(Flow::Branch(accepted))
            }
        }
    }

    /// Kind 10 (`0x45179a..0x45181b`): Phone / Call Neighbor picker (`reg+0xe8`).
    fn dialog_call_neighbor(&mut self) -> Result<Flow, Trap> {
        let neighbor_id = self
            .me()?
            .person
            .as_ref()
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
            .data
            .get(PERSON_NEIGHBOR)
            .copied()
            .unwrap_or(0);
        let Some(panels) = self.special_panels else {
            return Err(Trap::unsupported(
                "Dialog kind 10 (operand 5) requires Interpreter::special_panels (0x45179a)".into(),
            ));
        };
        let value = {
            let mut sp = panels.borrow_mut();
            let v = sp.call_neighbor;
            if v == 0 {
                sp.call_neighbor = neighbor_id.wrapping_neg();
                return Ok(Flow::Yield);
            }
            sp.call_neighbor = 0;
            v
        };
        if value > 0 {
            self.set_temp(0, value)?;
            Ok(Flow::Branch(true))
        } else {
            Ok(Flow::Branch(false))
        }
    }

    /// Kind 9 (`0x45181c..0x4518e1`): Unleashed Pet Adoption / Buy Pet picker
    /// (`reg+0x100` in [`sims_sim::Dialogs::declined`], `reg+0x104`, `reg+0x108`).
    fn dialog_pet_picker(&mut self) -> Result<Flow, Trap> {
        let stack_object = self.frame()?.stack_object;
        let pet_id = u16::try_from(stack_object)
            .ok()
            .filter(|&id| {
                id > 0
                    && self
                        .world
                        .objects
                        .get(&id)
                        .is_some_and(|o| o.person.is_some())
            })
            .ok_or_else(|| Trap::native(0x1c, "stack object is not a person"))?;
        let Some(panels) = self.special_panels else {
            return Err(Trap::unsupported(
                "Dialog kind 9 (operand 5) requires Interpreter::special_panels (0x45181c)".into(),
            ));
        };
        let outcome = {
            let mut sp = panels.borrow_mut();
            match sp.pet_target {
                None => {
                    sp.pet_target = Some(pet_id);
                    None
                }
                Some(owner) if owner == pet_id => {
                    let index = self.world.dialogs.declined;
                    let accepted = sp.pet_status == SPECIAL_PANEL_ACCEPTED;
                    sp.pet_target = None;
                    if !accepted {
                        self.world.dialogs.declined = -1;
                    }
                    Some((index, accepted))
                }
                Some(_) => {
                    sp.pet_target = None;
                    self.world.dialogs.declined = -1;
                    Some((0, false))
                }
            }
        };
        match outcome {
            None => Ok(Flow::Yield),
            Some((index, accepted)) => {
                self.set_temp(0, index)?;
                Ok(Flow::Branch(accepted))
            }
        }
    }

    /// Kinds 12 (Spellbook, `0x4518e2`) and 15 (Cookbook, `0x451946`): open
    /// modal `0x5107dc(person, mode)` synchronously inside `Dialog` and always
    /// take the true branch on the same tick.
    fn dialog_reference_book(&mut self, request: SpecialPanelRequest) -> Result<Flow, Trap> {
        if self.in_both_ways {
            return Err(Trap::unsupported(format!(
                "Dialog kind {} (inline reference book) while an animator refresh is pending \
                 cannot run speculatively in both-ways mode (0x4518e2, 0x451946)",
                request.kind()
            )));
        }
        if let Some(inline) = self.inline_special_panel {
            self.interpreter().refresh_family_panel(self.world);
            if inline.ask_inline(request) {
                return Ok(Flow::Branch(true));
            }
            return Ok(Flow::Yield);
        }
        Ok(Flow::Branch(true))
    }
}
