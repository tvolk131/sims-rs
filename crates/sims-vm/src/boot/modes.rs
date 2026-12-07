//! Cheats, emergencies and switching the panel mode.

use super::*;

impl Lot {
    /// Adjusts household funds by signed `delta` directly on the live
    /// [`World`] without invoking [`Lot::restore`], preserving Buy/Build undo
    /// history and `neighborhood_origin`. Updates globals 13 and 14 via
    /// [`World::set_funds`] (respecting budget mode `global[32]`), clamps the
    /// resulting balance to the exact lossless `globals[13..14]` script range
    /// `[-327_689_999, 327_679_999]`, refuses mutation while a co-op session is
    /// attached, and returns the resulting `world.budget.funds`.
    pub fn add_funds(&mut self, delta: i32) -> Result<i32, OrderError> {
        const MIN_CHEAT_FUNDS: i32 = -327_689_999;
        const MAX_CHEAT_FUNDS: i32 = 327_679_999;
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot invoke local add_funds cheat while co-op session is attached".into(),
                ),
            }));
        }
        let next = self
            .world
            .budget
            .funds
            .saturating_add(delta)
            .clamp(MIN_CHEAT_FUNDS, MAX_CHEAT_FUNDS);
        self.world.set_funds(next).map_err(|error| {
            OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(error.to_string()),
            })
        })?;
        Ok(self.world.budget.funds)
    }

    /// Sets the live lot clock to `hour:00:00` (`0..24`) directly on the live
    /// [`World`] without invoking [`Lot::restore`], preserving Buy/Build undo
    /// history and `neighborhood_origin`. Updates global 0 (hour), clears
    /// globals 5 and 6 (minute/second), updates global 4 (time-of-day period,
    /// marking all rooms for light recount when the period changes, matching
    /// `0x46d86f` / `0x46d525`), and refuses mutation while a co-op session is
    /// attached.
    pub fn set_hour(&mut self, hour: u8) -> Result<(), OrderError> {
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot invoke local set_hour cheat while co-op session is attached".into(),
                ),
            }));
        }
        if hour >= 24 {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(format!("hour {hour} out of range 0..24")),
            }));
        }
        if self.world.globals.len() <= 6 {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(format!(
                    "lot has only {} globals; cannot set hour",
                    self.world.globals.len()
                )),
            }));
        }
        self.world.globals[0] = i16::from(hour);
        self.world.globals[5] = 0;
        self.world.globals[6] = 0;
        let tod = match hour {
            0..=5 => 2,
            6 => 3,
            7..=17 => 0,
            18 => 1,
            _ => 2,
        };
        if self.world.globals[4] != tod {
            self.world.globals[4] = tod;
            self.world.mark_all_rooms();
        }
        Ok(())
    }

    /// The simulation's active panel mode from global 19 (`0x4ce44f`).
    pub fn mode(&self) -> PanelMode {
        crate::panel_mode(&self.world)
    }

    /// Whether an emergency (`world.fires`, signal `0x108` / `iface+0x64`) is
    /// currently active on the committed lot or in a suspended mid-tick dialog
    /// snapshot (`asking` / `asking_special_panel`).
    pub fn has_active_emergency(&self) -> bool {
        !self.world.fires.is_empty()
            || (self.answered && self.answered_emergency)
            || self
                .asking
                .as_ref()
                .is_some_and(|a| !a.world.fires.is_empty())
            || self
                .asking_special_panel
                .as_ref()
                .is_some_and(|a| !a.world.fires.is_empty())
    }

    /// Refuses a local Buy/Build history replay while a co-op session is
    /// attached. The lockstep protocol carries no Undo or Redo command, so a
    /// replay on one peer would split the shared world; the game already
    /// turns Undo/Redo off during a session (`Game::apply_buy_history`), and
    /// this gate holds the same line at the `Lot` boundary for direct
    /// callers. The stacks and the world are left untouched.
    pub(crate) fn refuse_history_during_coop(&self, action: &str) -> Result<(), OrderError> {
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(format!(
                    "{action} is unavailable while a co-op session is attached"
                )),
            }));
        }
        Ok(())
    }

    pub(crate) fn refuse_during_emergency(&self, action: &str) -> Result<(), OrderError> {
        if self.has_active_emergency() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(format!(
                    "{action} is unavailable while an emergency is active"
                )),
            }));
        }
        Ok(())
    }

    /// Reconstructs `self.answered_emergency` after restoring a snapshot taken
    /// while an answered blocking dialog/panel tick was deferred before replay
    /// (`self.answered == true`). Walks every prompt stop reached by the saved
    /// answers/responses in execution order (checking `!world.fires.is_empty()`
    /// at each stop before post-prompt fire unregistrations run) and restores
    /// all mutable lot state verbatim.
    pub(crate) fn probe_answered_emergency(&mut self, play: bool) {
        if (!self.answered && self.replay_view.is_none())
            || !self.world.fires.is_empty()
            || self.load.finished.is_none()
            || self.halted
            || (self.player.len() == 0 && self.special_panel_responses.is_empty())
        {
            return;
        }
        if self.tuning.is_none() {
            let Ok(tuning) = self.program.motive_tuning() else {
                return;
            };
            self.tuning = Some(tuning);
        }
        let backup_world = self.world.clone();
        let backup_player = self.player.clone();
        let backup_ticks = self.ticks;
        let backup_start = self.start;
        let backup_halted = self.halted;
        let backup_play = self.play.clone();
        let backup_asks = self.asks;
        let backup_asking = self.asking.clone();
        let backup_asking_special_panel = self.asking_special_panel.clone();
        let backup_special_panels = self.special_panels.clone();
        let backup_special_panel_responses = self.special_panel_responses.clone();
        let backup_answered = self.answered;
        let backup_replay_view = self.replay_view;
        let backup_last_dialog_text = self.last_dialog_text.clone();
        let backup_character_names = self.character_names.clone();
        let backup_active_buy_cursor = self.active_buy_cursor.clone();
        let backup_coop = self.coop.clone();
        let backup_deferred_joiners = self.deferred_joiners.clone();
        let backup_removed = self.removed.clone();

        let restore_probe = |lot: &mut Self| {
            lot.world = backup_world.clone();
            lot.ticks = backup_ticks;
            lot.start = backup_start;
            lot.halted = backup_halted;
            lot.play = backup_play.clone();
            lot.asks = true;
            lot.asking = None;
            lot.asking_special_panel = None;
            lot.special_panels = backup_special_panels.clone();
            lot.answered = false;
            lot.answered_emergency = false;
            lot.replay_view = backup_replay_view;
            lot.last_dialog_text = backup_last_dialog_text.clone();
            lot.character_names = backup_character_names.clone();
            lot.active_buy_cursor = backup_active_buy_cursor.clone();
            lot.coop = backup_coop.clone();
            if let Some(ctx) = lot.coop.as_mut()
                && let Some(frozen) = ctx.frozen_dialog.clone()
            {
                ctx.session = frozen.session;
                ctx.activity_owners = frozen.activity_owners;
                if let Some(slot) = lot.world.globals.get_mut(crate::coop::GLOBAL_FREE_WILL) {
                    *slot = i16::from(frozen.free_will);
                }
            }
            lot.deferred_joiners = backup_deferred_joiners.clone();
            lot.removed.clear();
        };

        let max_dlg = backup_player.len();
        let max_sp = backup_special_panel_responses.len();
        let mut dlg_count = 0usize;
        let mut sp_count = 0usize;
        let emergency = loop {
            restore_probe(self);
            self.player = backup_player.prefix(dlg_count);
            self.special_panel_responses = backup_special_panel_responses
                .iter()
                .take(sp_count)
                .cloned()
                .collect();
            match self.advance(play, None) {
                Err(Stop::Asks { .. }) => {
                    if dlg_count >= max_dlg {
                        break false;
                    }
                    if !self.world.fires.is_empty() {
                        break true;
                    }
                    dlg_count += 1;
                }
                Err(Stop::AsksSpecialPanel { .. }) => {
                    if sp_count >= max_sp {
                        break false;
                    }
                    if !self.world.fires.is_empty() {
                        break true;
                    }
                    sp_count += 1;
                }
                _ => break false,
            }
        };

        self.world = backup_world;
        self.player = backup_player;
        self.ticks = backup_ticks;
        self.start = backup_start;
        self.halted = backup_halted;
        self.play = backup_play;
        self.asks = backup_asks;
        self.asking = backup_asking;
        self.asking_special_panel = backup_asking_special_panel;
        self.special_panels = backup_special_panels;
        self.special_panel_responses = backup_special_panel_responses;
        self.answered = backup_answered;
        self.replay_view = backup_replay_view;
        self.last_dialog_text = backup_last_dialog_text;
        self.character_names = backup_character_names;
        self.active_buy_cursor = backup_active_buy_cursor;
        self.coop = backup_coop;
        self.deferred_joiners = backup_deferred_joiners;
        self.removed = backup_removed;
        self.answered_emergency = emergency;
    }

    /// Switches the simulation's active panel mode between ticks
    /// (`0x4cea5d` + `0x4ce44f`). Leaving a non-Live mode back to
    /// [`PanelMode::Live`] marks all rooms uncounted, updates lot
    /// statistics, and clears global 19 (`0x416534`). Leaving any non-Live
    /// mode clears the Buy Mode Undo/Redo stacks and deletes any detached
    /// off-lot redo instances (`0x4cea5d` → `0x4933dc` → `0x48c20e`).
    pub fn set_mode(&mut self, mode: PanelMode) -> Result<(), OrderError> {
        self.set_mode_releasing_buy_cursor(mode, None)
    }

    /// Switches the simulation's active panel mode while tearing down an
    /// active Buy Mode `cursor` in exact native `0x4cea5d` order:
    /// 1. `0x4cea9e` → `0x416534` (`go_live` / `set_mode`),
    /// 2. `0x4ceac2` → `0x40726a` (`update_comeandsee`, while detached
    ///    history objects and the active Buy cursor/preview are still
    ///    registered so marker IDs and positions match native),
    /// 3. `0x4ceaf5` → `0x4933dc` → `0x48c20e` (`buy_purge_detached`,
    ///    keeping objects owned by `cursor` alive for step 4),
    /// 4. `0x4cec3a` → `0x4cef9b` → `0x487191` / `0x487105` (`buy_cancel` on
    ///    `cursor`, deleting unpaid previews or snapping back held existing
    ///    objects). If snapback is refused, the entire mode switch rolls back
    ///    atomically.
    pub fn set_mode_releasing_buy_cursor(
        &mut self,
        mode: PanelMode,
        cursor: Option<&BuyCursor>,
    ) -> Result<(), OrderError> {
        self.ready()?;
        if matches!(mode, PanelMode::Buy | PanelMode::Build) {
            self.refuse_during_emergency("Buy/Build mode")?;
        }
        let previous = self.mode();
        let clearing = previous != PanelMode::Live && mode != previous;
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let release_cursor = cursor
            .filter(|c| self.is_active_buy_cursor(c))
            .cloned()
            .or_else(|| {
                clearing
                    .then(|| self.active_buy_cursor.as_ref().map(|a| a.cursor.clone()))
                    .flatten()
            });
        let mut world = self.world.clone();
        interpreter
            .set_mode(&mut world, mode)
            .map_err(OrderError::Refused)?;
        if previous != PanelMode::Live && mode == PanelMode::Live {
            interpreter
                .update_comeandsee(&mut world)
                .map_err(OrderError::Refused)?;
        }
        if clearing {
            let mut keep = BTreeSet::new();
            if let Some(cur) = release_cursor.as_ref() {
                crate::buy::collect_cursor_ids(cur, &mut keep);
                keep.insert(interpreter.lead_object(&world, cur.cursor));
                keep.insert(interpreter.lead_object(&world, cur.held));
                // Protect any detached ancestor container holding `cur.held`
                // (e.g. an unpaid preview sitting in an undone table's slot)
                // until `buy_cancel` unlinks `cur.held` cleanly; a final pass
                // below purges any deferred off-lot container afterwards.
                let mut probe: Vec<u16> = keep.iter().copied().collect();
                while let Some(id) = probe.pop() {
                    if let Some(cid) = world
                        .objects
                        .get(&id)
                        .and_then(|o| o.data.get(2).copied())
                        .and_then(|c| u16::try_from(c).ok())
                        .filter(|&c| c != 0)
                    {
                        let lead = interpreter.lead_object(&world, cid);
                        if keep.insert(cid) {
                            probe.push(cid);
                        }
                        if keep.insert(lead) {
                            probe.push(lead);
                        }
                    }
                }
            }
            interpreter
                .buy_purge_detached(&mut world, &self.buy_redo, &keep)
                .map_err(OrderError::Refused)?;
            interpreter
                .buy_purge_detached(&mut world, &self.buy_undo, &keep)
                .map_err(OrderError::Refused)?;
            interpreter
                .buy_purge_detached(&mut world, &self.buy_orphans, &keep)
                .map_err(OrderError::Refused)?;
            let mut build_detached = Vec::new();
            for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                build_detached.extend_from_slice(entry.detached_objects());
            }
            interpreter
                .buy_purge_detached(&mut world, &build_detached, &keep)
                .map_err(OrderError::Refused)?;
        }
        if let Some(cur) = release_cursor.as_ref() {
            let live = self.strip_detached_origin_children(cur);
            interpreter
                .buy_cancel(&mut world, &live)
                .map_err(OrderError::Refused)?;
            if clearing {
                let empty = BTreeSet::new();
                interpreter
                    .buy_purge_detached(&mut world, &self.buy_redo, &empty)
                    .map_err(OrderError::Refused)?;
                interpreter
                    .buy_purge_detached(&mut world, &self.buy_undo, &empty)
                    .map_err(OrderError::Refused)?;
                interpreter
                    .buy_purge_detached(&mut world, &self.buy_orphans, &empty)
                    .map_err(OrderError::Refused)?;
                let mut build_detached = Vec::new();
                for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                    build_detached.extend_from_slice(entry.detached_objects());
                }
                interpreter
                    .buy_purge_detached(&mut world, &build_detached, &empty)
                    .map_err(OrderError::Refused)?;
            }
            self.active_buy_cursor = None;
        } else {
            let clear = self.reconcile_active_buy_cursor(&interpreter, &mut world, None);
            if clear {
                self.active_buy_cursor = None;
            }
        }
        if clearing && let Some(wall_cur) = self.active_wall_cursor.as_ref() {
            interpreter
                .build_cursor_close(&mut world, wall_cur)
                .map_err(OrderError::Refused)?;
        }
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        if clearing {
            self.buy_undo.clear();
            self.buy_redo.clear();
            self.buy_orphans.clear();
            self.build_undo.clear();
            self.build_redo.clear();
            self.undo_order.clear();
            self.redo_order.clear();
            self.active_wall_cursor = None;
        }
        Ok(())
    }
}
