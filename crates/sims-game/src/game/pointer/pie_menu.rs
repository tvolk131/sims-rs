//! Pie menus: listing, opening and closing them, and ordering and cancelling.

use super::*;

impl Game {
    /// Lists the selected Sim's pie menu on `object` (`Lot::pie_menu`,
    /// which changes the lot), keeping its sounds for the host. True if
    /// the simulation listed it, and so may have changed the lot.
    pub(in crate::game) fn list(&mut self, object: u16) -> bool {
        if self.coop.is_active() {
            let Some(player_id) = self.coop.local_player_id() else {
                return false;
            };
            let Some(person) = self.local_selected_sim() else {
                return false;
            };
            let listing = menu::coop_entries(&self.lot, &self.assets, player_id, object);
            if let Ok(listing) = &listing {
                self.keep_sounds(listing.sounds.clone());
            }
            self.listed = Some((person, object, listing));
            // Throwaway co-op pie probe never mutates the shared lot.
            return false;
        }
        let Some(person) = self.lot.world().selected() else {
            return false;
        };
        let listing = menu::entries(&mut self.lot, &self.assets, person, object);
        let changed = listing.as_ref().is_ok_and(|l| l.unchecked.is_none());
        if !listing.as_ref().is_ok_and(|l| l.unchecked.is_some()) {
            // `Lot::pie_menu` commits check-tree side effects before `menu::named`
            // runs, so invalidate steady-state damage even if naming returns `Err`.
            self.prev_steady_key = None;
            self.present_damage = None;
        }
        if let Ok(listing) = &listing {
            self.keep_sounds(listing.sounds.clone());
        }
        self.listed = Some((person, object, listing));
        changed
    }

    /// Opens the pie menu of `object` at `point` for the selected Sim:
    /// the one listed when the pointer reached it, or, when it was not
    /// listed then (the pointer did not move onto it first), one listed
    /// now.
    pub(in crate::game) fn open_menu(&mut self, object: u16, point: [i32; 2]) {
        if self.stopped.is_some() {
            self.note = Some("The lot has stopped, so it takes no orders.".into());
            return;
        }
        let Some(person) = self.local_selected_sim() else {
            self.note = Some("Nobody is selected to do anything.".into());
            return;
        };
        // The press lists the menu again: the live mode's press handler
        // (0x48cbec) first sets the object under the pointer to none
        // (0x48c834 with 0), so the press's own pick lists it anew.
        self.list(object);
        self.reached = Some(object);
        let Some((_, _, listing)) = self.listed.take() else {
            return;
        };
        match listing {
            Ok(listing) => {
                // Where the simulation cannot list the menu yet, the note
                // says so and why.
                let why = listing
                    .unchecked
                    .map(|reason| format!("the simulation cannot list this menu yet: {reason}"));
                if listing.entries.is_empty() {
                    let line = format!("Object {object} offers nothing to do");
                    self.note = Some(match why {
                        Some(why) => format!("{line} ({why})."),
                        None => format!("{line}."),
                    });
                } else {
                    self.note = why.map(|why| format!("Every entry is shown, as {why}"));
                    self.highlighted = None;
                    let target = listing.target.unwrap_or(object);
                    let mut menu = if self.pie_animations_active() {
                        Menu::new_animated(
                            person,
                            object,
                            listing.entries,
                            point,
                            &self.hud.art,
                            self.view.size,
                            (self.clock_us / 1_000) as u32,
                        )
                    } else {
                        Menu::new(
                            person,
                            object,
                            listing.entries,
                            point,
                            &self.hud.art,
                            self.view.size,
                        )
                    };
                    // Native menu setup reads the current cursor (0x5ebd05)
                    // after any on-screen clamp warp (0x5ebab2) and updates
                    // hit state (0x5ebd29), so the opening frame aims the head
                    // at the press or warped center rather than a stale hover.
                    menu.target = target;
                    let effective = menu.pending_pointer().unwrap_or(point);
                    self.pointer = Some(effective);
                    self.hud.set_pointer(effective);
                    self.hud.menu = Some(menu);
                    // The menu window's show (vtable `+0x254`,
                    // `0x5eba03..0x5eba1b`).
                    self.hud.play(crate::hud::PIE_APPEAR);
                    self.flush_hud_sounds();
                }
            }
            Err(e) => self.note = Some(format!("Object {object}'s menu is not listed: {e}")),
        }
    }

    /// The control panel as it was last laid out, from the world as it
    /// was when the frame was drawn ([`Game::render`]).
    pub fn panel(&self) -> &[sims_ui::hud::Item] {
        self.hud.items()
    }

    /// What the control panel shows of `world`: [`Game::render`] lays
    /// the panel out from this for the lot's world.
    pub fn snapshot(&self, world: &sims_sim::World) -> sims_ui::household::Snapshot {
        self.hud.snapshot(world, self.lot.residential())
    }

    /// The first name the panel shows for people of type `guid`.
    pub fn name(&self, guid: u32) -> Option<&str> {
        self.hud.name(guid)
    }

    /// The pie menu, while one is open. Its labels are placed when the
    /// game is rendered.
    pub fn menu(&self) -> Option<&Menu> {
        self.hud.menu.as_ref()
    }

    /// Where the window is to move the pointer (canvas pixels), once:
    /// the original moves it to the middle of a pie menu that opened
    /// elsewhere than asked, and of a submenu that opens.
    pub fn take_pointer(&mut self) -> Option<[i32; 2]> {
        self.hud.take_pointer()
    }

    /// Closes the pie menu; false if none was open. A floor marker whose
    /// menu it was is removed, as a menu closed with no pick does.
    pub fn close_menu(&mut self) -> bool {
        let closed = self.hud.menu.take().is_some();
        if closed {
            self.highlighted = None;
        }
        self.settle_floor_marker();
        closed
    }

    /// A live-mode press at `point` that finds no object (`0x48cbec`,
    /// `0x48ce9e`..`0x48d021`): with a person selected, a marker is put
    /// down where the press is ([`sims_vm::boot::Lot::place_floor_marker`],
    /// at the press's unrotated lot position on the viewed level) and its
    /// pie menu opens for the selected person. True if the press was taken.
    ///
    /// A lot with no marker type (GUID `0x7c4`), or a press where none
    /// fits, puts nothing down and opens nothing, as in the original. In
    /// co-op a press changes nothing locally: the shared lot only takes
    /// commands, and none puts a marker down, so the press does nothing.
    pub(in crate::game) fn press_floor(&mut self, point: [i32; 2]) -> bool {
        if self.coop.is_active() || self.stopped.is_some() {
            return false;
        }
        let Some(person) = self.lot.world().selected() else {
            return false;
        };
        // A marker an earlier press left with no open menu goes first.
        self.settle_floor_marker();
        let at = self.unproject_build_fine(point);
        let level = self.view.camera.level;
        match self.lot.place_floor_marker(person, at, level) {
            Ok(click) => {
                self.keep_sounds(click.sounds);
                self.deliver_lot_removals();
                let Some(marker) = click.marker else {
                    return false;
                };
                self.dirty = true;
                self.prev_steady_key = None;
                self.present_damage = None;
                self.floor_marker = Some(marker);
                self.open_menu(marker, point);
                // A listing that offers nothing removes the marker at once
                // (`0x48d1a9`).
                self.settle_floor_marker();
                true
            }
            Err(e) => {
                self.note = Some(format!("No marker was put down: {e}"));
                true
            }
        }
    }

    /// Removes the floor marker a press put down once its pie menu is no
    /// longer open and nothing was picked from it (`0x48d310` → `0x44123f`).
    /// A pick ([`Game::order`]) hands the marker to its entry instead.
    pub(in crate::game) fn settle_floor_marker(&mut self) {
        let Some(marker) = self.floor_marker else {
            return;
        };
        if self.hud.menu.as_ref().is_some_and(|m| m.object == marker) {
            return;
        }
        self.floor_marker = None;
        if self.lot.world().objects.get(&marker).map(|o| o.guid) != Some(sims_vm::FLOOR_MARKER) {
            return;
        }
        if let Ok(sounds) = self.lot.remove_floor_marker(marker) {
            self.keep_sounds(sounds);
            self.dirty = true;
            self.prev_steady_key = None;
            self.present_damage = None;
        }
        self.deliver_lot_removals();
    }

    /// The interface's part of signal 0x87, sent as object or person `id`
    /// is deleted (0x441009 → 0x4f665a). The person hook (0x4cfa62)
    /// does nothing. The current tool's hook (`vf+0x6c`) does something
    /// only for the live mode's picker (0x48e19f): if an entry of the
    /// menu it listed has `id` for its caller or target (+4, +8), the pie
    /// menu closes (`vf+0x268(-1)` on both of its windows), the tool
    /// forgets the entry it reached (0x48dce2 with -1) and the object
    /// under the pointer becomes none (0x48c834 with 0), so the next
    /// frame's pick lists whatever is under the pointer anew
    /// ([`Game::follow`]). The house view then takes down its
    /// picture-in-picture window if it shows `id` (0x4d2db4 → 0x525390).
    pub(in crate::game) fn object_removed(&mut self, id: u16) {
        if self
            .coop_buy_preview
            .as_ref()
            .is_some_and(|preview| preview.existing_object_id == Some(id))
        {
            self.coop_buy_preview = None;
            self.buy_dragging = None;
            self.buy_commit_on_release = false;
            self.buy_in_house = false;
            self.dirty = true;
        }
        if self.picker_lists(id) {
            self.close_menu();
            self.highlighted = None;
            self.listed = None;
            self.reached = None;
            self.dirty = true;
        }
        self.close_pip(id);
        self.people.object_removed(id);
    }

    /// Hands the interface each deletion made outside a lot update
    /// (`Lot::take_removed`): an edit's, or a co-op command's.
    pub(in crate::game) fn deliver_lot_removals(&mut self) {
        for object in self.lot.take_removed() {
            self.object_removed(object);
        }
    }

    /// Whether the menu the live mode's picker listed, open or not, has
    /// an entry whose caller or target is `id` (0x48e1b6..0x48e1c4). An
    /// entry of the fallback listing, which has no action, is the menu's
    /// person's on the object its orders are queued on (`menu::target`).
    fn picker_lists(&self, id: u16) -> bool {
        let lists = |person: u16, target: u16, entries: &[menu::Entry]| {
            entries.iter().any(|entry| match &entry.action {
                Some(action) => action.caller == id as i16 || action.target == id as i16,
                None => person == id || target == id,
            })
        };
        self.hud
            .menu
            .as_ref()
            .is_some_and(|m| lists(m.person, m.target, &m.entries))
            || matches!(&self.listed, Some((person, object, Ok(listing)))
                if lists(*person, listing.target.unwrap_or(*object), &listing.entries))
    }

    /// Handles Escape in Options mode (`cWinOptions::OnKeyDown`,
    /// `0x517904..0x517954`): closes any open Options subpanel tab (and help
    /// balloon) and consumes Escape so pressing Escape in Options never exits
    /// the game directly. Returns `false` outside Options mode.
    pub fn escape_options(&mut self) -> bool {
        if self.hud.controls.mode != Mode::Options {
            return false;
        }
        if self.hud.controls.options.tab.take().is_some() {
            // `0x5175ab..0x5175bb -> 0x50fb7f`: closing a tab also dismisses
            // any open Options help balloon with `UI_whoosh` before `UI_click`.
            self.hud.dismiss_options_help();
            self.hud.play(crate::hud::CLICK);
            self.hud.relayout_panel(
                self.view.size,
                self.lot.world(),
                self.lot.residential(),
                self.lot.lot_zoning(),
                self.lot_visibility(),
                &self.assets,
                None,
            );
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
        } else if self.hud.dismiss_options_help() {
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
        }
        true
    }

    /// Queues `entry` of the pie menu on `object` for `person`, as
    /// choosing it does: the action the simulation offered
    /// (`Lot::pick`, on the action's caller), or for a fallback entry the
    /// entry's menu number (`Lot::queue_interaction`).
    pub(in crate::game) fn order(&mut self, person: u16, object: u16, entry: &menu::Entry) {
        let label = &entry.label;
        // A picked action is queued on its caller: `person`, but for the
        // offer to join `person`'s running interaction.
        let on = entry
            .action
            .as_ref()
            .and_then(|a| u16::try_from(a.caller).ok())
            .unwrap_or(person);
        // A pick from a floor marker's menu leaves the marker on the lot
        // for the picked entry (`0x48ddcb`), once the pick is taken: a pick
        // refused (a full queue) leaves no action to own the marker, so it is
        // removed as a menu closed with no pick removes it.
        let from_marker = self.floor_marker == Some(object);
        if self.coop.is_active() {
            let cmd = match &entry.action {
                Some(action) => NetCommand::SimActionPick {
                    sim_id: action.caller as u16,
                    target_id: action.target as u16,
                    menu_index: action.table_index as i16,
                    joining: action.join != 0,
                    args: action.args,
                },
                None => NetCommand::SimActionPick {
                    sim_id: person,
                    target_id: object,
                    menu_index: entry.menu as i16,
                    joining: false,
                    args: [0; 4],
                },
            };
            // Sent only with room for it in the local queue and, for a
            // guest, the host's ingress as far as the guest can see, so a
            // pick the host would drop unseen is refused here instead.
            let sent = self.coop.submit_command_batch(vec![cmd]).map(|_| ());
            // L2/L4 wait for the batch that runs the pick
            // ([`Game::sound_local_coop_picks`]); a pick never sent is
            // refused here, and only this player hears it.
            if sent.is_err() {
                self.play_pick_error();
                self.flush_hud_sounds();
            }
            self.hand_off_floor_marker(from_marker, sent.is_ok());
            self.note = Some(match sent {
                Ok(()) => format!("Sent \"{label}\" for person {on}."),
                Err(e) => format!("\"{label}\" was not sent: {e}"),
            });
            return;
        }
        let queued = match &entry.action {
            Some(action) => self.lot.pick(person, action.clone()),
            None => self.lot.queue_interaction(person, object, entry.menu),
        };
        // The pick routine `0x48dd67`: a pick the simulation takes plays
        // `UI_queued` (`0x48de12` → `0x4d2cb7`); one it refuses plays
        // `UI_error`, at most once in 400 ms (`0x48de48` → `0x492a72`).
        if matches!(queued, Ok(Some(_))) {
            self.hud.play(crate::hud::QUEUED);
        } else {
            self.play_pick_error();
        }
        self.hand_off_floor_marker(from_marker, matches!(queued, Ok(Some(_))));
        self.flush_hud_sounds();
        self.note = Some(match queued {
            Ok(Some(_)) => {
                self.dirty = true;
                format!("Queued \"{label}\" for person {on}.")
            }
            // A full queue, an entry gone from the table, or a check
            // that refused an action run at once.
            Ok(None) => format!("\"{label}\" was not queued for person {on}."),
            Err(e) => format!("\"{label}\" was not queued: {e}"),
        });
    }

    /// After a pick from the floor marker's menu (`from_marker`): a pick
    /// `taken` hands the marker to its entry (the action removes it), and
    /// one refused leaves nothing to own it, so it goes as a menu closed
    /// with no pick takes it ([`Game::settle_floor_marker`], which waits
    /// for a menu still open on it to close).
    fn hand_off_floor_marker(&mut self, from_marker: bool, taken: bool) {
        if !from_marker {
            return;
        }
        if taken {
            self.floor_marker = None;
        } else {
            self.settle_floor_marker();
        }
    }

    /// Sounds this player's co-op pie picks that `report`'s batch ran, as
    /// [`Game::order`] sounds an offline pick (`0x48dd67`): `UI_queued`
    /// for one the lot took, `UI_error` (400 ms limited) for one it
    /// refused, ignored or never offered. Only the issuer hears it; the
    /// lot, the batch and the wire are untouched, so every peer still
    /// runs the same bytes.
    pub(in crate::game) fn sound_local_coop_picks(
        &mut self,
        report: &sims_vm::coop::CoopBatchReport,
    ) {
        let Some(local) = self.coop.local_player_id() else {
            return;
        };
        let mut any = false;
        for (stamped, status) in &report.command_results {
            if stamped.issuer != local
                || !matches!(stamped.command, NetCommand::SimActionPick { .. })
            {
                continue;
            }
            any = true;
            if matches!(
                status,
                sims_vm::coop::CoopCommandStatus::QueuedInteraction { uid: Some(_) }
            ) {
                self.hud.play(crate::hud::QUEUED);
            } else {
                self.play_pick_error();
            }
        }
        if any {
            self.flush_hud_sounds();
        }
    }

    /// Plays `UI_error` for a refused pie pick through the Live tool's
    /// limiter (`0x48de48` → `0x492a72`).
    fn play_pick_error(&mut self) {
        self.play_limited(
            crate::game::tool_sounds::Tool::Live,
            crate::game::tool_sounds::Limited::Error,
        );
    }

    /// Cancels `sim`'s action numbered `action`, as a press on its icon
    /// does (`Lot::cancel`, 0x4ea3e3), keeping the sounds the trees made,
    /// then plays `UI_queue_delete` if the press counts and `UI_error` if
    /// not (0x4cb16e). A cancel the lot refuses, or a stopped lot, leaves
    /// the icon to take another press.
    pub(in crate::game) fn cancel(&mut self, sim: u16, action: i32) {
        if self.stopped.is_some() {
            self.note = Some("The lot has stopped, so it takes no orders.".into());
            self.hud.release(action);
            return;
        }
        if self.coop.is_active() {
            let cmd = NetCommand::SimActionCancel {
                sim_id: sim,
                interaction_uid: sims_vm::coop::cancel_uid_to_wire(action),
            };
            match self.coop.submit_command(cmd) {
                Ok(()) => self.hud.play(crate::hud::QUEUE_DELETE),
                Err(e) => {
                    self.hud.release(action);
                    self.note = Some(format!("The action cancel was not sent: {e}"));
                }
            }
            return;
        }
        match self.lot.cancel(sim, action) {
            Ok(cancelled) => {
                if cancelled.counts {
                    self.dirty = true;
                }
                self.keep_sounds(cancelled.sounds);
                self.hud.play(if cancelled.counts {
                    crate::hud::QUEUE_DELETE
                } else {
                    crate::hud::ERROR
                });
            }
            Err(e) => {
                // The lot is as it was, so the icon takes another press.
                self.hud.release(action);
                self.note = Some(format!("The action was not cancelled: {e}"));
            }
        }
    }

    /// The selected Sim's actions as the frame last drawn showed them.
    pub fn queue(&self) -> &sims_ui::queue::Queue {
        self.hud.queue()
    }
}
