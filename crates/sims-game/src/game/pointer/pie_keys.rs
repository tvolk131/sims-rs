//! The keys an open pie menu takes: Tab, Escape and Space.
//!
//! While the picker runs a pie menu modally (`0x48d56c` → `vf+0x258`
//! `0x5eba78` → `0x5dab4b`), the window manager gives the menu window the
//! keyboard focus (`[0x6fe944]+0x20`), and the menu forwards what it is
//! sent to its owner, the Live Mode people panel (`cTSPieMenu` keeps the
//! default `vf+0x12c` `0x5dda73`, which hands the message to `[+0x40]`).
//! The panel's key handler (`cWinLive` message `0x12`, `0x51ba1c`) answers
//! the visible menu (its submenu `+0xe0` before its first menu `+0xdc`,
//! `vf+0x1f4` `0x5eb7c2`) through `vf+0x268` (`0x5eb762`, which posts the
//! answer as message `0x10` and ends the modal loop), and swallows every
//! key it does not know (`0x51c4b0` returns 1). The lot's own key handler
//! (`0x4d12b1`), whose Tab steps the floor (`0x4d150c`) and whose Escape
//! hides the tutorial marker (`0x4d14a5`), never sees them.

use super::*;

/// A key the open pie menu takes ([`Game::pie_key`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieKey {
    /// `VK_TAB`: the next page of the open menu (answer -3).
    Tab,
    /// `VK_ESCAPE`: back from a submenu, or close (answer -1).
    Escape,
    /// `VK_SPACE`: the next Sim, then the same press again (answer -2).
    Space,
}

/// Space's press again, waiting for the next Sim's selection to apply: in
/// co-op selecting is a lockstep command ([`NetCommand::SelectPerson`]), so
/// the pie is listed for the new Sim only once its batch has run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::game) struct PieRepress {
    /// Where the pie opened: the press dispatched again.
    at: [i32; 2],
    /// The Sim selected.
    sim: u16,
    /// Whether the left button was down when Space was pressed.
    button_down: bool,
}

impl Game {
    /// `key` pressed while a pie menu is open, as `0x51ba1c` takes it.
    /// `None`, doing nothing, when no pie menu is open (or a dialog is in
    /// front of it), so the key goes on to the lot's hotkeys; otherwise
    /// what the key did, the key being used up either way.
    ///
    /// - [`PieKey::Tab`] pages the open menu (-3, `0x48dac2`,
    ///   [`Menu::next_page`]), laying it out again at once and running it
    ///   again from the button's state; the floor does not change.
    /// - [`PieKey::Escape`] goes back from a submenu when the pointer is
    ///   within its dead zone, and closes the pie otherwise (-1,
    ///   `0x48daf4`, [`Menu::escape`]); it reaches no other Escape handler.
    /// - [`PieKey::Space`] first selects the next Sim (`0x51ba53`..
    ///   `0x51ba5d` → `0x445501`, unconditionally:
    ///   `Game::cycle_next_sim`), then closes
    ///   the pie (-2, `0x48dc0d` → `0x48dce2(-2)`), and the picker
    ///   re-dispatches the press that opened it (`0x48d0c4`..`0x48d103`:
    ///   the object under the pointer becomes none, `0x48c834`, the tool's
    ///   `vf+0x1c` takes the same press event, and the press handler runs
    ///   again from `0x48cc2e` for the newly selected Sim), so the pie
    ///   opens again at the same place for the next Sim. In co-op the
    ///   press waits for the selection's batch.
    pub fn pie_key(&mut self, key: PieKey) -> Option<Outcome> {
        if self.travel_splash.is_some() || self.hud.menu.is_none() || self.has_dialog() {
            return None;
        }
        self.pie_repress = None;
        let now_ms = (self.clock_us / 1_000) as u32;
        match key {
            PieKey::Tab => {
                let hud = &mut self.hud;
                let menu = hud.menu.as_mut()?;
                menu.next_page(&hud.art);
                // Paging runs the menu again (`0x48dac2` -> `0x48d8d0`),
                // whose show plays the appear sound (`0x48da4f` ->
                // `0x5eba1b`).
                self.hud.play(crate::hud::PIE_APPEAR);
                self.flush_hud_sounds();
                self.pie_menu_relaid();
            }
            PieKey::Escape => {
                let pointer = self.pointer;
                let hud = &mut self.hud;
                let menu = hud.menu.as_mut()?;
                if menu.escape(&hud.art, pointer, now_ms) {
                    // Back to the first menu, shown again with its
                    // sound (`0x48db38` -> `0x48d8d0` -> `0x48da4f`).
                    self.hud.play(crate::hud::PIE_APPEAR);
                    self.flush_hud_sounds();
                    self.pie_menu_relaid();
                } else {
                    self.close_menu();
                }
            }
            PieKey::Space => {
                let menu = self.hud.menu.as_ref()?;
                let (at, button_down) = (menu.opened_at(), menu.held());
                // 0x445501 runs before the menu is answered; it closes the
                // pie itself here, and the answer -2 closes it regardless.
                let next = self.cycle_next_sim();
                self.close_menu();
                match next {
                    Some(sim) if self.local_selected_sim() != Some(sim) => {
                        self.pie_repress = Some(PieRepress {
                            at,
                            sim,
                            button_down,
                        });
                    }
                    _ => self.repress_for_pie(at, button_down),
                }
            }
        }
        Some(Outcome::redraw())
    }

    /// After the open pie was laid out again by a key: the pointer moves
    /// where placement put it, if anywhere, and the entry under the pointer
    /// is found anew from where the pointer is (the menu's hit state is
    /// rebuilt as it runs again, `0x5ebd05`..`0x5ebd29`), so a release
    /// there chooses what is now under it.
    fn pie_menu_relaid(&mut self) {
        if let Some(point) = self.hud.menu.as_ref().and_then(Menu::pending_pointer) {
            self.pointer = Some(point);
            self.hud.set_pointer(point);
        }
        self.highlighted = None;
        if let Some(point) = self.pointer {
            self.highlight(point);
        }
    }

    /// The press at `at` that opened the pie, dispatched again after Space
    /// answered -2 (`0x48d0c4`..`0x48d103` → `0x48cc2e`): what is under it
    /// is picked again and its pie opens for the Sim now selected, run
    /// from the button's state (`button_down`, [`Menu::rerun`]) as any
    /// pie the picker runs. Picking waits, as a press does, while the
    /// drawn pick buffers are stale.
    fn repress_for_pie(&mut self, at: [i32; 2], button_down: bool) {
        self.highlighted = None;
        self.reached = None;
        if self.hud.controls.mode != Mode::Live || self.press_pick_buffers_stale() {
            return;
        }
        let Some(target) = self.under(at) else {
            return;
        };
        // The pointer stays where the player has it: only placement moves
        // it (0x5ebab2), and the hit is taken from it (0x5ebd05).
        let live = self.pointer;
        self.open_menu(target, at);
        let Some(menu) = self.hud.menu.as_mut() else {
            return;
        };
        menu.rerun(button_down);
        if menu.pending_pointer().is_none()
            && let Some(point) = live
        {
            self.pointer = Some(point);
            self.hud.set_pointer(point);
        }
        self.pie_menu_relaid();
    }

    /// After a co-op batch: Space's press again, once the batch applied
    /// (or refused) the local player's selection of the Sim Space chose
    /// (an earlier selection of another Sim still in flight does not count).
    /// The pie opens only if that Sim is now selected, in Live Mode, with no
    /// pie open and no dialog or travel in front.
    pub(in crate::game) fn resolve_pie_repress(&mut self, report: &sims_vm::coop::CoopBatchReport) {
        let Some(pending) = self.pie_repress else {
            return;
        };
        let local = self.coop.local_player_id();
        let selection_ran = report.command_results.iter().any(|(stamped, _)| {
            Some(stamped.issuer) == local
                && stamped.command
                    == NetCommand::SelectPerson {
                        sim_id: Some(pending.sim),
                    }
        });
        if !selection_ran {
            return;
        }
        self.pie_repress = None;
        if self.hud.menu.is_none()
            && self.travel_splash.is_none()
            && !self.has_dialog()
            && self.local_selected_sim() == Some(pending.sim)
        {
            self.repress_for_pie(pending.at, pending.button_down);
        }
    }

    /// The Live tool's Space in co-op: once the local player's
    /// selection of the next Sim has run, the view ends the follow and
    /// centres on that Sim (0x48dead..0x48dec8) if it is selected.
    pub(in crate::game) fn resolve_space_centre(
        &mut self,
        report: &sims_vm::coop::CoopBatchReport,
    ) {
        let Some(sim) = self.space_centre else {
            return;
        };
        let local = self.coop.local_player_id();
        let selection_ran = report.command_results.iter().any(|(stamped, _)| {
            Some(stamped.issuer) == local
                && stamped.command == NetCommand::SelectPerson { sim_id: Some(sim) }
        });
        if !selection_ran {
            return;
        }
        self.space_centre = None;
        if self.local_selected_sim() == Some(sim) {
            self.end_follow_and_centre(sim);
        }
    }

    /// Whether Space's press again waits for the next Sim's selection to
    /// run (co-op): the pie it opens is not up yet.
    pub fn pie_repress_pending(&self) -> bool {
        self.pie_repress.is_some()
    }

    /// Forgets Space's press again (and the Live tool's Space's centring),
    /// as any other press, key, selection, mode change or restored
    /// snapshot does before the selection applies.
    pub(in crate::game) fn forget_pie_repress(&mut self) {
        self.pie_repress = None;
        self.space_centre = None;
    }

    /// A left release while Space's press again waits: the pie it opens
    /// runs with the button up (`0x48d992` reads the button when it runs).
    pub(in crate::game) fn lift_pie_repress_button(&mut self) {
        if let Some(pending) = &mut self.pie_repress {
            pending.button_down = false;
        }
    }
}
