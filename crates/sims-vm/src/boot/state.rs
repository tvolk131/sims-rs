//! Dialog answers, and what the lot exposes about its state.

use super::*;

/// Simulator global 2, the camera zoom ([`Lot::set_zoom_global`]).
const ZOOM_GLOBAL: usize = 2;

impl Lot {
    /// Replace the pending answers with an explicit replay, one entry
    /// per dialog shown, including one-button notices. Supply the bitmap
    /// ID only when the replay calls for a wait-check publication
    /// (0x4764fe). An exhausted replay leaves the next dialog unanswered.
    /// Call between steps, before the lot is waiting for an answer.
    /// The loaders' `&[u8]` lists still answer only dialogs with choices.
    pub fn replay_dialogs(&mut self, answers: &[Answer]) -> Result<(), OrderError> {
        self.ready()?;
        self.player = Answers::replay(answers);
        Ok(())
    }

    /// From now on, a dialog with no answer left in the list waits for
    /// the player (0x436da0). The step returns [`StepError::Asking`] and
    /// the lot stays ready to retry the tick. The window turns this on.
    ///
    /// The tick runs again once [`Lot::answer`] has the answer. A tick
    /// runs the same from the same lot, so it reaches the same dialog,
    /// and the lot then goes on as if the answer had been queued before
    /// the tick.
    pub fn wait_for_answers(&mut self) {
        self.asks = true;
    }

    /// The dialog the lot waits on, if it waits.
    pub fn asking(&self) -> Option<&Asking> {
        self.asking.as_deref()
    }

    /// The special panel (`Dialog` kinds `5..=15`) the lot waits on, if it waits.
    pub fn asking_special_panel(&self) -> Option<&AskingSpecialPanel> {
        self.asking_special_panel.as_deref()
    }

    /// Registry special-panel slots (`cObjectRegistry +0xe8..=+0x10c`).
    pub fn special_panels(&self) -> &SpecialPanels {
        &self.special_panels
    }

    /// Answers the dialog the lot waits on with `answer` (the status its
    /// button gives: 2 the first, 3 the second, 4 the third). The window
    /// can include the activated button's bitmap ID in an [`Answer`].
    /// The next step runs the tick again and gives it this answer; until
    /// then the lot is as it was before that tick and takes no orders.
    pub fn answer(&mut self, answer: impl Into<Answer>) -> Result<(), AnswerError> {
        self.answer_inner(answer.into(), true)
    }

    pub(crate) fn answer_inner(
        &mut self,
        answer: Answer,
        probe_emergency: bool,
    ) -> Result<(), AnswerError> {
        let asking = self.asking.as_ref().ok_or(AnswerError::NotAsked)?;
        let offered = asking.shown.answers;
        if !offered.contains(&answer.status) {
            return Err(AnswerError::NotOffered {
                answer: answer.status,
                offered,
            });
        }
        let emergency = !asking.world.fires.is_empty();
        self.player.push_back_answer(answer);
        self.asking = None;
        self.answered = true;
        self.answered_emergency |= emergency;
        if probe_emergency
            && !self.answered_emergency
            && self.world.fires.is_empty()
            && self.player.len() + self.special_panel_responses.len() > 1
        {
            let play = self.coop.as_ref().is_none_or(|c| c.play_mode);
            self.probe_answered_emergency(play);
        }
        Ok(())
    }

    /// Answers the special panel (`Dialog` kinds `5..=15`) the lot waits on.
    /// The next step replays that tick and supplies `response` where the
    /// original modal panel waited (`0x4413e1..0x442320` or `0x4518e2`/`0x451946`).
    pub fn answer_special_panel(
        &mut self,
        response: SpecialPanelResponse,
    ) -> Result<(), SpecialPanelAnswerError> {
        self.answer_special_panel_inner(response, true)
    }

    pub(crate) fn answer_special_panel_inner(
        &mut self,
        response: SpecialPanelResponse,
        probe_emergency: bool,
    ) -> Result<(), SpecialPanelAnswerError> {
        let asking = self
            .asking_special_panel
            .as_ref()
            .ok_or(SpecialPanelAnswerError::NotAsked)?;
        if !asking.shown.request.accepts(&response) {
            return Err(SpecialPanelAnswerError::WrongResponse {
                expected_kind: asking.shown.request.kind(),
                given: response,
            });
        }
        let emergency = !asking.world.fires.is_empty();
        self.special_panel_responses.push_back(response);
        self.asking_special_panel = None;
        self.answered = true;
        self.answered_emergency |= emergency;
        if probe_emergency
            && !self.answered_emergency
            && self.world.fires.is_empty()
            && self.player.len() + self.special_panel_responses.len() > 1
        {
            let play = self.coop.as_ref().is_none_or(|c| c.play_mode);
            self.probe_answered_emergency(play);
        }
        Ok(())
    }

    /// Appends scripted responses for upcoming special panels (`Dialog` kinds
    /// `5..=15`), for headless stepping and automated sweeps.
    pub fn queue_special_panel_responses(
        &mut self,
        responses: &[SpecialPanelResponse],
    ) -> Result<(), OrderError> {
        self.ready()?;
        self.special_panel_responses
            .extend(responses.iter().cloned());
        Ok(())
    }

    /// Whether a blocking dialog or special panel has already been answered and
    /// its interrupted tick is ready to replay on the next step.
    pub fn has_answered_dialog(&self) -> bool {
        self.answered && self.asking.is_none() && self.asking_special_panel.is_none()
    }

    /// Panel mode that will be active offline once any deferred post-co-op
    /// dialog replay completes, or [`Self::mode`] otherwise.
    pub fn effective_offline_mode(&self) -> PanelMode {
        self.deferred_offline_sync
            .and_then(|sync| sync.mode)
            .unwrap_or_else(|| self.mode())
    }

    pub(super) fn apply_deferred_offline_sync(&mut self) {
        let Some(sync) = self.deferred_offline_sync.take() else {
            return;
        };
        if let Some(mode) = sync.mode
            && self.mode() != mode
            && self.set_mode(mode).is_err()
        {
            crate::buy::write_mode_global(&mut self.world, mode);
        }
        if sync.manual_pause {
            self.world.pause();
        } else {
            self.world.unpause();
        }
    }

    /// Whether the lot takes a player's input.
    pub(crate) fn ready(&self) -> Result<(), OrderError> {
        if self.halted {
            return Err(OrderError::Halted);
        }
        if self.asking.is_some() || self.asking_special_panel.is_some() || self.answered {
            return Err(OrderError::Asking);
        }
        if self.load.finished.is_none() {
            return Err(OrderError::Incomplete);
        }
        Ok(())
    }

    /// The lot's state.
    /// Takes each object deleted outside a lot update since the last
    /// call, in deletion order (`Lot::removed`).
    pub fn take_removed(&mut self) -> Vec<u16> {
        std::mem::take(&mut self.removed)
    }

    /// Marks the transient simulator auto-save request flag (`cSimulator + 0xe0`,
    /// `0x46dc55`) so the shell drains and executes a lot save (`0x46dab4` ->
    /// `0x4f26cf`) after the tick loop without altering `World` or world hashes.
    pub fn request_auto_save(&mut self) {
        self.auto_save_requested = true;
    }

    /// Whether a transient simulator auto-save request (`cSimulator + 0xe0`) is
    /// currently pending.
    pub fn auto_save_requested(&self) -> bool {
        self.auto_save_requested
    }

    /// Drains and clears the transient simulator auto-save request flag
    /// (`0x46daa5..0x46dabf`), returning whether a save was requested.
    pub fn take_auto_save_requested(&mut self) -> bool {
        std::mem::replace(&mut self.auto_save_requested, false)
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// The lot's routing history, which the House panel's Layout rating
    /// reads ([`World::routing_history`]).
    pub fn routing_history(&self) -> &sims_sim::HouseUsage {
        self.world.routing_history()
    }

    /// The floor and wall catalogs the lot's patterns are keyed by: the
    /// ones the load built, so a reader prices or draws the patterns the
    /// load gave the keys to.
    pub fn surfaces(&self) -> &Surfaces {
        &self.surfaces
    }

    /// The linked code and the catalog, for reading what an object is.
    pub fn program(&self) -> &Program {
        &self.program
    }

    /// Whether the lot is residential (0x40745f), as the idle loop and
    /// the live panel's House button ask.
    pub fn residential(&self) -> bool {
        residential(&self.world, &self.program)
    }

    /// Editable lot name shown in the edit-mode Save Card (`cWinEditLotInfo`,
    /// `0x50e1f8..0x50e42c`), loaded from `*Desc.iff` `STR# (2000 + lot_id)`
    /// and persisted in [`save::Saved`].
    pub fn lot_name(&self) -> &str {
        &self.lot_name
    }

    /// Editable lot description shown in the edit-mode Save Card
    /// (`cWinEditLotInfo`, `0x50e1f8..0x50e42c`), loaded from `*Desc.iff`
    /// `STR# (2000 + lot_id)` and persisted in [`save::Saved`].
    pub fn lot_description(&self) -> &str {
        &self.lot_description
    }

    /// Updates the lot's name and description after accepting the edit-mode
    /// Save Card (`0x50e28f..0x50e42c`), so [`Lot::save`] persists both edits.
    pub fn set_lot_info(&mut self, name: String, description: String) {
        self.lot_name = name;
        self.lot_description = description;
    }

    /// Writes `sign` into person `person`'s data 70, the sign of the zodiac,
    /// where the word is 0, as the live panel does when it shows the person
    /// (`0x51cd2d..0x51cd44`). Returns whether it wrote. The interface does
    /// this between updates, whatever the lot is doing, so it is no order.
    pub fn save_sign(&mut self, person: u16, sign: i16) -> bool {
        let Some(word) = self
            .world
            .objects
            .get_mut(&person)
            .and_then(|o| o.person.as_mut())
            .and_then(|p| p.data.get_mut(SIGN))
        else {
            return false;
        };
        if *word != 0 {
            return false;
        }
        *word = sign;
        true
    }

    /// Writes `sign` into data word 70 (the sign of the zodiac) of the person
    /// or off-lot neighbor record resolved by `0x4ea662` (`0x4e9608` first live
    /// person of `guid`, else `0x4ea192` first neighbor record of `guid`),
    /// where the word is `0`, as the Relationships card balloon does
    /// (`0x528c6d..0x528c9c`). Returns whether it wrote.
    pub fn save_sign_for_guid(&mut self, guid: u32, sign: i16) -> bool {
        let on_lot_id = if !self.world.people.is_empty() {
            self.world.people.iter().copied().find(|id| {
                self.world
                    .objects
                    .get(id)
                    .is_some_and(|o| o.guid == guid && o.person.is_some())
            })
        } else {
            self.world
                .objects
                .values()
                .find(|o| o.guid == guid && o.person.is_some())
                .map(|o| o.id)
        };
        if let Some(person) = on_lot_id {
            return self.save_sign(person, sign);
        }
        let Some(word) = self
            .world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.guid == guid)
            .and_then(|r| r.data.get_mut(SIGN))
        else {
            return false;
        };
        if *word != 0 {
            return false;
        }
        *word = sign;
        true
    }

    /// The current lot number (`world.globals[10]`, house `+0x24`).
    pub fn lot_id(&self) -> i16 {
        self.world.globals.get(10).copied().unwrap_or(0)
    }

    /// The current lot's zoning code (`0x42b9e3`: 1 residential, 2 community/
    /// Studio Town, 0 unzoned; lot 0 returns 1).
    pub fn lot_zoning(&self) -> Option<i32> {
        lot_zoning(&self.program, self.lot_id())
    }

    /// Updates lot global 30 (`Free Will`, `0x432220..0x432242` ->
    /// `0x46d9c4(0x1e, al)`). Unlike gameplay orders, Free Will is a direct
    /// preference write that also applies while waiting on or replaying an
    /// answered dialog snapshot.
    pub fn set_free_will(&mut self, enabled: bool) -> Result<(), OrderError> {
        if self.halted {
            return Err(OrderError::Halted);
        }
        if self.load.finished.is_none() {
            return Err(OrderError::Incomplete);
        }
        let value = i16::from(enabled);
        if let Some(slot) = self.world.globals.get_mut(30) {
            *slot = value;
        }
        if let Some(asking) = &mut self.asking
            && let Some(slot) = asking.world.globals.get_mut(30)
        {
            *slot = value;
        }
        if let Some(asking) = &mut self.asking_special_panel
            && let Some(slot) = asking.world.globals.get_mut(30)
        {
            *slot = value;
        }
        Ok(())
    }

    /// Sets lot global 32 (`BUDGET_MODE` / `[lot + 0x50]`, `0x4f1bd9..0x4f1be5`)
    /// so edit-mode lots receive the native §999,999 budget (`0x46d8c9`).
    /// Never clears `world.fires` so live cheats like `map_edit on` cannot
    /// bypass an active emergency lock.
    pub fn set_edit_budget(&mut self, enabled: bool) {
        let value = i16::from(enabled);
        if let Some(slot) = self.world.globals.get_mut(32) {
            *slot = value;
        }
        if let Some(asking) = &mut self.asking
            && let Some(slot) = asking.world.globals.get_mut(32)
        {
            *slot = value;
        }
        if let Some(asking) = &mut self.asking_special_panel
            && let Some(slot) = asking.world.globals.get_mut(32)
        {
            *slot = value;
        }
    }

    /// Sets simulator global 2, the camera zoom (1 far, 2 medium, 3 near),
    /// as the simulator's signal listener does for signal 0xf9
    /// (`0x46d2c2`, case `0x46d2e9`: the value is stored in `[sim+0x14]`,
    /// the third word of the globals at `+0x10`, unchecked). The zoom
    /// setter `0x4a7b92` sends that signal (`0x4a7db0`) whenever the zoom
    /// changes, and the house load's camera setup forces it once per load
    /// (`0x4a8610`). Shipped scripts read global 2.
    ///
    /// The same global is written in the worlds kept for a shown dialog
    /// ([`Lot::asking`]) and a special panel ([`Lot::asking_special_panel`]),
    /// so a tree resumed or drawn from them sees it, as
    /// [`Lot::set_free_will`] and [`Lot::set_edit_budget`] do. Like the
    /// listener, it writes whatever value it is given, at any time. The
    /// globals are already saved, so the save format does not change.
    pub fn set_zoom_global(&mut self, zoom: i16) {
        if let Some(slot) = self.world.globals.get_mut(ZOOM_GLOBAL) {
            *slot = zoom;
        }
        if let Some(asking) = &mut self.asking
            && let Some(slot) = asking.world.globals.get_mut(ZOOM_GLOBAL)
        {
            *slot = zoom;
        }
        if let Some(asking) = &mut self.asking_special_panel
            && let Some(slot) = asking.world.globals.get_mut(ZOOM_GLOBAL)
        {
            *slot = zoom;
        }
    }

    /// Clears stale `Load`-time emergency entries from `world.fires` when
    /// booting an unoccupied unzoned destination lot into edit mode (matching
    /// `0x4f1ff2 -> 0x445cd7 -> 0x445e2e`). Does nothing and returns `false` on
    /// any occupied, zoned, already-stepped, or suspended-dialog lot so callers
    /// cannot use it to bypass an active emergency lock.
    pub fn clear_load_emergencies(&mut self) -> bool {
        let vacant_unzoned_boot = self.world.globals.get(9).copied().unwrap_or(0) == 0
            && self.lot_zoning().unwrap_or(0) == 0
            && matches!(self.lot_id(), 21..=30 | 40..=49 | 81..=99)
            && self.ticks == 0
            && self.asking.is_none()
            && self.asking_special_panel.is_none()
            && !self.answered;
        if !vacant_unzoned_boot {
            return false;
        }
        self.world.fires.clear();
        true
    }

    /// The text entered in the last answered kind 3 text-prompt dialog
    /// (`0x451a6b..0x451a85` -> global `[0x6e4ac0]`).
    pub fn last_dialog_text(&self) -> &str {
        &self.last_dialog_text
    }

    /// The catalog name assigned to a Make New Character GUID (`0x44b0a8..0x44b0fc`).
    pub fn character_name(&self, guid: u32) -> Option<&str> {
        self.character_names.get(&guid).map(String::as_str)
    }

    /// All runtime catalog names assigned to Make New Character GUIDs
    /// (`0x44b0a8..0x44b0fc`, `0x44b18a..0x44b1cc`), for HUD face/name sync.
    pub fn character_names(&self) -> &BTreeMap<u32, String> {
        &self.character_names
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// The house view's rotation, 0 to 3 (the scene at 0x6e5528, +0x84),
    /// which Generic Sims Call routine 12 reads (0x44fdb8, 0x434f58).
    pub fn view_rotation(&self) -> u8 {
        self.view_rotation
    }

    /// The house file's saved `HOUS 0` camera direction, 0 to 3
    /// ([`opening_rotation`]), which pairs with level 1's stored road-dash
    /// floor IDs (`10` and `11`, `0x4a861f`, `0x4a87b1`–`0x4a87dc`). Unlike
    /// [`Lot::view_rotation`], this does not change when the camera turns
    /// because the lot's floor array is not mutated on rotation.
    pub fn floor_rotation(&self) -> u8 {
        self.floor_rotation
    }

    /// Turns the house view to `rotation` (taken modulo 4). It is the
    /// player's choice, not the lot's, but the simulation reads it, so it
    /// is an input like an order: the game window sets it whenever its
    /// camera turns, between steps, and a recording of play must note
    /// each change. The load starts it at the house's saved camera
    /// direction ([`opening_rotation`]).
    pub fn set_view_rotation(&mut self, rotation: u8) {
        self.view_rotation = rotation & 3;
    }

    /// Rotates the house view to `rotation` (taken modulo 4), mirroring
    /// `0x4a7dfe` (`HouseView::SetRotation` with `force = false`): when the
    /// rotation changes, every visible person's animator is refreshed at the
    /// lot's current tick (`0x4a7f9b` -> `0x4b1bda`,
    /// `HouseView::RefreshAllPeople`) using `VIEW_LEVEL`. Returns whether the
    /// rotation changed.
    pub fn rotate_view(&mut self, rotation: u8) -> Result<bool, OrderError> {
        self.rotate_view_at_level(rotation, VIEW_LEVEL)
    }

    /// Like [`Lot::rotate_view`], refreshing visible people against the
    /// house view's active floor `level` (`[house_view + 0x18]` in `0x4b1bda`,
    /// clamped to `>= 1`).
    pub fn rotate_view_at_level(&mut self, rotation: u8, level: i8) -> Result<bool, OrderError> {
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot invoke local rotate_view while co-op session is attached".into(),
                ),
            }));
        }
        let next = rotation & 3;
        if next == self.view_rotation {
            return Ok(false);
        }
        let mut world = self.world.clone();
        let interpreter = Interpreter {
            view_rotation: next,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let _ = interpreter
            .refresh_visible_people(&mut world, level.max(1))
            .map_err(|(object, trap)| {
                OrderError::Refused(crate::Fault {
                    object,
                    at: None,
                    trap,
                })
            })?;
        self.view_rotation = next;
        self.world = world;
        Ok(true)
    }

    /// The tile at the house view's centre, if known
    /// ([`Lot::set_view_centre`]).
    pub fn view_centre(&self) -> Option<[i8; 2]> {
        self.view_centre
    }

    /// Sets the view-rotated tile pick at the house view's centre, `None`
    /// for not known: the pick a dialog's portrait resolves into its search
    /// start (`0x4e96dd`, `0x4347f0`, `0x4a677c`, `0x4a7b58`, bounds-checked
    /// at `0x434891` and un-rotated at `0x43491c`;
    /// [`crate::Interpreter::view_centre`]). Because the simulation reads it,
    /// it is an input like [`Lot::set_view_rotation`]: the view that shows
    /// the lot sets it whenever its camera moves, and a recording of play
    /// must note each change. Where it is not known and the tile searched
    /// from would change what the portrait does, the step fails as an
    /// unported branch does. [`Lot::load`] leaves it not known (which camera
    /// the original opens a house with is not traced); [`Lot::load_viewed`]
    /// takes it.
    pub fn set_view_centre(&mut self, centre: Option<[i8; 2]>) {
        self.view_centre = centre;
    }

    /// What the load did.
    pub fn load_report(&self) -> &LoadReport {
        &self.load
    }

    /// Ticks run so far.
    pub fn ticks(&self) -> u32 {
        self.ticks
    }
}
