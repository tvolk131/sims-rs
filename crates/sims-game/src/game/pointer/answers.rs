//! Answering dialogs, and selecting a Sim.

use super::*;

impl Game {
    /// Answers the dialog `caller` shows with its button `button` (0 the
    /// first): the answer the button gives (`Shown::answers`) goes to the
    /// lot, and the tick that showed it runs again at once.
    pub fn answer(&mut self, caller: u16, button: u8) {
        let Some(asking) = self.lot.asking() else {
            // A dialog that does not stop the game (its dismiss box answers
            // with the first button).
            if let Some(shown) = self
                .lot
                .non_modal_dialogs()
                .into_iter()
                .find(|d| d.caller == caller)
            {
                if !self.hud_shows(caller, shown.operands) {
                    self.note = Some(format!(
                        "Object {caller}'s dialog changed before the answer."
                    ));
                    return;
                }
                match shown.answers.get(usize::from(button)) {
                    Some(&status) => self.answer_non_modal(caller, status),
                    None => self.note = Some(format!("The dialog has no button {button}.")),
                }
                return;
            }
            self.note = Some("No dialog waits for an answer.".into());
            return;
        };
        if asking.shown.object != caller {
            self.note = Some(format!(
                "The dialog shown is object {}'s, not object {caller}'s.",
                asking.shown.object
            ));
            return;
        }
        let Some(&answer) = asking.shown.answers.get(usize::from(button)) else {
            self.note = Some(format!("The dialog has no button {button}."));
            return;
        };
        let text = self.hud.active_dialog_entry().map(str::to_owned);
        if self.coop.is_active() {
            let dialog_id = self.lot.coop().and_then(|c| c.active_dialog).or_else(|| {
                self.coop
                    .session()
                    .and_then(|s| s.open_dialogs.keys().next().copied())
            });
            let Some(dialog_id) = dialog_id else {
                self.note = Some("No co-op blocking dialog is active.".into());
                return;
            };
            let cmd = NetCommand::AnswerBlockingDialog {
                dialog_id,
                answer: sims_net::DialogAnswer {
                    status: answer,
                    bitmap_id: Some(sims_ui::dialog::BUTTON as i16),
                    text,
                },
            };
            if let Err(e) = self.coop.submit_command(cmd) {
                self.note = Some(format!("The answer was not sent: {e}"));
                // A timer that ran out into a send that failed (the host's
                // queue full, say) runs again, as for a non-modal dialog.
                self.hud.restart_auto_answer(caller);
            } else {
                self.hud.clear_vm_dialog();
            }
            return;
        }
        if let Err(e) = self.lot.answer(sims_vm::Answer {
            status: answer,
            bitmap_id: Some(sims_ui::dialog::BUTTON as i16),
            text,
        }) {
            self.note = Some(format!("The answer was not taken: {e}"));
            return;
        }
        // `0x523825..0x523887`: clear the cached VM dialog before replaying the
        // tick so a consecutive prompt with the same caller & operands starts
        // with a freshly initialized entry field.
        self.hud.clear_vm_dialog();
        // The tick that showed the dialog runs again now, with the answer,
        // so nothing is listed or ordered on the lot as it was before it.
        self.run(1);
    }

    /// Answers the dialog that does not stop the game `caller` shows with
    /// the status `answer` (`Lot::answer_non_modal`, `0x4370be`), between
    /// ticks: the game goes on, and the caller reads the answer on its
    /// next turn.
    ///
    /// In co-op it sends `Command::AnswerNonModalPrompt` for the prompt
    /// shown (`Lot::coop_non_modal_prompt`), which every peer applies
    /// between the same two ticks; the first answer in tick order wins,
    /// and one that arrives after its caller asked again answers nothing.
    pub fn answer_non_modal(&mut self, caller: u16, answer: u8) {
        let text = self
            .hud
            .vm_dialog_key()
            .filter(|&(shown, _)| shown == caller)
            .and_then(|_| self.hud.active_dialog_entry().map(str::to_owned));
        if self.coop.is_active() {
            if !self.lot.takes_non_modal_answer() {
                // Every peer would ignore it: a modal dialog's tick has
                // not run again yet.
                self.note = Some("Answer the dialog in front first.".into());
                return;
            }
            let Some(shown) = self
                .lot
                .non_modal_dialogs()
                .into_iter()
                .find(|d| d.caller == caller)
            else {
                self.note = Some(format!("Object {caller} shows no dialog to answer."));
                return;
            };
            let Some(prompt) = self.lot.coop_non_modal_prompt(caller, shown.operands) else {
                self.note = Some(format!("Object {caller} shows no dialog to answer."));
                return;
            };
            let cmd = NetCommand::AnswerNonModalPrompt {
                prompt,
                caller,
                operands: shown.operands,
                answer: sims_net::DialogAnswer {
                    status: answer,
                    bitmap_id: None,
                    text,
                },
            };
            if let Err(e) = self.coop.submit_command(cmd) {
                self.note = Some(format!("The answer was not sent: {e}"));
                // A timer that ran out into a send that failed runs again
                // (no-op unless this caller's dialog is shown with one).
                self.hud.restart_auto_answer(caller);
            }
            return;
        }
        match self.lot.answer_non_modal(caller, answer, text) {
            Ok(()) => {
                // The answer is the lot's state, as a tick's change is.
                self.dirty = true;
                self.hud.clear_vm_dialog();
            }
            Err(e) => self.note = Some(format!("The answer was not taken: {e}")),
        }
    }

    /// Whether the dialog the window shows for `caller`, if it shows one
    /// of `caller`'s, is the record with `operands`: a press or a timer
    /// read off an older one of `caller`'s, replaced before the next
    /// draw, answers nothing.
    fn hud_shows(&self, caller: u16, operands: [u8; 8]) -> bool {
        self.hud
            .vm_dialog_key()
            .is_none_or(|(shown, ops)| shown != caller || ops == operands)
    }

    /// What the shown simulation dialog's 40 s timer does when it runs
    /// out (`0x5248a8`): presses the button answering `status`, as a
    /// press of it would, modal dialog or not.
    pub(in crate::game) fn auto_answer(&mut self, caller: u16, status: u8, modal: bool) {
        if !modal {
            let current = self
                .lot
                .non_modal_dialogs()
                .into_iter()
                .find(|d| d.caller == caller);
            if current.is_some_and(|d| self.hud_shows(caller, d.operands)) {
                self.answer_non_modal(caller, status);
            }
            return;
        }
        let button = self
            .lot
            .asking()
            .filter(|asking| asking.shown.object == caller)
            .and_then(|asking| asking.shown.answers.iter().position(|&a| a == status))
            .and_then(|button| u8::try_from(button).ok());
        if let Some(button) = button {
            self.answer(caller, button);
        }
    }

    /// A press on the portrait of the Sim `sim` (0x4cf9c4). On another
    /// Sim's portrait it selects `sim` (`Lot::select`, through 0x4e989b
    /// and 0x445449), keeping the sounds that made, and drops a menu
    /// listed for the Sim selected before. On the selected Sim's own
    /// portrait it centres the view on the Sim instead
    /// ([`Game::centre_on`]). Either way it then plays `UI_click`
    /// (0x4cfa51).
    ///
    /// On a residential lot 0x4e989b selects the person only when person
    /// word 32 is 0 (it lives here), and nobody otherwise; the portraits
    /// show only the household's people, whose word is 0, so that is not
    /// checked here. Not ported: a person the household's table names
    /// but who is not on the lot (0x4e9652), and the people panel's call
    /// on a press on the selected Sim's portrait (0x51ea7a, behind a
    /// check of global 0x6f6bac) whose effect has not been read.
    pub fn select(&mut self, sim: u16) {
        self.forget_pie_repress();
        let world = self.lot.world();
        let current_selected = self.local_selected_sim();
        let same_neighbor = current_selected == Some(sim)
            || current_selected
                .and_then(|id| world.objects.get(&id))
                .zip(world.objects.get(&sim))
                .is_some_and(|(selected, target)| selected.guid == target.guid);
        if same_neighbor {
            // 0x4cfa0d..0x4cfa47: centres on the first live person of that
            // neighbor in person-registry order (`0x4e9608`).
            let target = world
                .objects
                .get(&sim)
                .and_then(|o| sims_ui::household::first_person_for_guid(world, o.guid))
                .map_or(sim, |o| o.id);
            self.end_follow_and_centre(target);
            self.hud.play(crate::hud::CLICK);
            return;
        }
        if self.coop.is_active() {
            match self
                .coop
                .submit_command(NetCommand::SelectPerson { sim_id: Some(sim) })
            {
                Ok(()) => {
                    self.close_menu();
                    self.reached = None;
                    self.listed = None;
                    self.highlighted = None;
                    self.hud.play(crate::hud::CLICK);
                }
                Err(e) => {
                    self.note = Some(format!("Person {sim} was not selected: {e}"));
                }
            }
            return;
        }
        match self.lot.select(sim) {
            Ok(sounds) => {
                self.dirty = true;
                self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
                self.keep_sounds(sounds);
                self.hud.play(crate::hud::CLICK);
            }
            Err(e) => self.note = Some(format!("Person {sim} was not selected: {e}")),
        }
        self.listed = None;
        self.reached = None;
    }

    /// 0x4cfa16..0x4cfa47 and 0x48dead..0x48dec8: centring on anyone but
    /// the followed person ends the follow (0x51ea7a), then the view
    /// centres on `target` (0x434ced with 1).
    pub(in crate::game) fn end_follow_and_centre(&mut self, target: u16) {
        if self.followed != Some(target) {
            self.set_followed(None);
        }
        let smooth = self.smooth_pan_active();
        self.centre_on_with_pan(target, smooth);
    }
}
