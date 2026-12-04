//! Saving a lot between two steps and restoring it from a save.

use super::*;

impl Lot {
    /// The lot as it stands, to go on from later ([`Lot::restore`]). Call
    /// it between steps. While a dialog waits for the player
    /// ([`Lot::asking`]) the world is as it was before the tick that
    /// showed it, so a restored lot runs that tick again and asks again.
    /// Once answered, until that tick runs again, the save keeps the
    /// answer, and the restored lot takes no input before its next step.
    ///
    /// A trip the shell declined ([`Lot::set_declined_trip`]) and still
    /// pending is dropped from the save, with the tokens routine 17 wrote
    /// for it ([`Lot::cancel_trip_request`]), so a lot loaded from it does
    /// not carry out the trip refused.
    pub fn save(&self) -> Result<Saved, SaveError> {
        self.save_inner(None, false)
    }

    /// The save a co-op snapshot or fork carries: as [`Lot::save`], but a
    /// declined trip ([`Lot::set_declined_trip`]) stays, as it does in
    /// every peer's world.
    pub(crate) fn save_for_coop(&self) -> Result<Saved, SaveError> {
        self.save_inner(None, true)
    }

    /// Like [`Lot::save`], but strips an active unpaid Buy Mode preview
    /// (`cursor.held` and `cursor.cursor`) from the saved world copy before
    /// purging detached Buy history so restoring the save never orphans an
    /// unpaid item or `"Tile Cursor"` and never double-deletes a preview
    /// still linked inside a detached surface container.
    pub fn save_without_buy_cursor(&self, cursor: &crate::BuyCursor) -> Result<Saved, SaveError> {
        self.save_inner(Some(cursor), false)
    }

    fn save_inner(
        &self,
        cursor: Option<&crate::BuyCursor>,
        keep_declined_trip: bool,
    ) -> Result<Saved, SaveError> {
        if self.load.finished.is_none() {
            return Err(SaveError::Incomplete);
        }
        if self.halted {
            return Err(SaveError::Halted);
        }
        let cursor = cursor
            .filter(|c| self.is_active_buy_cursor(c))
            .or_else(|| self.active_buy_cursor.as_ref().map(|a| &a.cursor));
        let mut world = self.world.clone();
        let has_history = !self.buy_redo.is_empty()
            || !self.buy_undo.is_empty()
            || !self.buy_orphans.is_empty()
            || !self.build_undo.is_empty()
            || !self.build_redo.is_empty();
        let has_wall_cursor = self.active_wall_cursor.is_some();
        if cursor.is_some() || has_history || has_wall_cursor {
            let sounds = std::cell::RefCell::new(Vec::new());
            let interpreter = crate::interpreter::Interpreter {
                sounds: Some(&sounds),
                view_rotation: self.view_rotation,
                view_centre: self.view_centre,
                ..crate::interpreter::Interpreter::new(
                    &self.program,
                    &self.catalog,
                    crate::interpreter::Stream::Global,
                )
            };
            // Strip any active Buy preview (or snap back any held existing
            // furniture) first so a saved lot never serializes an unpaid item,
            // a `"Tile Cursor"`, or a held/hidden paid object stranded off-lot,
            // and never double-deletes a preview linked in a detached surface.
            if let Some(cursor) = cursor {
                let live = self.strip_detached_origin_children(cursor);
                interpreter.buy_cancel(&mut world, &live).map_err(|e| {
                    SaveError::Format(format!("clearing Buy Mode preview for save: {e}"))
                })?;
            }
            if let Some(wall_cur) = self.active_wall_cursor.as_ref() {
                interpreter
                    .build_cursor_close(&mut world, wall_cur)
                    .map_err(|e| {
                        SaveError::Format(format!("clearing Build Mode cursor for save: {e}"))
                    })?;
            }
            if has_history {
                let empty = std::collections::BTreeSet::new();
                let mut build_detached = Vec::new();
                for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                    build_detached.extend_from_slice(entry.detached_objects());
                }
                interpreter
                    .buy_purge_detached(&mut world, &self.buy_redo, &empty)
                    .and_then(|()| {
                        interpreter.buy_purge_detached(&mut world, &self.buy_undo, &empty)
                    })
                    .and_then(|()| {
                        interpreter.buy_purge_detached(&mut world, &self.buy_orphans, &empty)
                    })
                    .and_then(|()| {
                        interpreter.buy_purge_detached(&mut world, &build_detached, &empty)
                    })
                    .map_err(|e| {
                        SaveError::Format(format!("clearing detached Buy Mode redo objects: {e}"))
                    })?;
            }
        }
        if !keep_declined_trip
            && let Some(declined) = &self.declined_trip
            && world
                .trip_request
                .as_ref()
                .is_some_and(|trip| crate::travel::same_trip(declined, trip))
        {
            crate::travel::cancel_trip_request_in(&mut world);
        }
        let mut deferred_offline_sync = self.deferred_offline_sync;
        if !keep_declined_trip && let Some(ctx) = self.coop.as_ref() {
            // An offline save taken while hosting a co-op session must not
            // persist temporary co-op pauses (such as a guest's focus pause or
            // remote Buy/Build pause). Keep only a committed manual pause and
            // the host's committed panel mode (deferring both across an
            // interrupted blocking dialog so the frozen pre-tick world replays
            // identically on reload).
            let manual_pause =
                ctx.session.time.explicit_pause && !ctx.session.time.explicit_pause_is_focus;
            let host_mode = ctx
                .session
                .players
                .get(&ctx.session.host_id)
                .map(|p| match p.mode {
                    sims_net::PlayerMode::Live => crate::PanelMode::Live,
                    sims_net::PlayerMode::Buy => crate::PanelMode::Buy,
                    sims_net::PlayerMode::Build => crate::PanelMode::Build,
                });
            if ctx.frozen_dialog.is_some()
                || self.asking.is_some()
                || self.asking_special_panel.is_some()
                || self.answered
            {
                deferred_offline_sync = Some(crate::boot::DeferredOfflineSync {
                    manual_pause,
                    mode: host_mode,
                });
            } else {
                let prev_mode = crate::panel_mode(&world);
                if let Some(mode) = host_mode
                    && prev_mode != mode
                {
                    let sounds = std::cell::RefCell::new(Vec::new());
                    let interpreter = crate::interpreter::Interpreter {
                        floor_categories: Some(self.architecture_prices.floor_categories()),
                        fast: Some(&self.fast),
                        sounds: Some(&sounds),
                        view_rotation: self.view_rotation,
                        view_centre: self.view_centre,
                        move_objects: self.placement_bypass(),
                        ..crate::interpreter::Interpreter::new(
                            &self.program,
                            &self.catalog,
                            crate::interpreter::Stream::Global,
                        )
                    };
                    interpreter.set_mode(&mut world, mode).map_err(|e| {
                        SaveError::Format(format!("reconciling co-op panel mode for save: {e}"))
                    })?;
                    if prev_mode != crate::PanelMode::Live && mode == crate::PanelMode::Live {
                        interpreter.update_comeandsee(&mut world).map_err(|e| {
                            SaveError::Format(format!(
                                "updating come-and-see markers on co-op mode save: {e}"
                            ))
                        })?;
                    }
                }
                if manual_pause {
                    world.pause();
                } else {
                    world.unpause();
                }
            }
        }
        let generated_portrait_2002 = world.generated_portrait_2002.clone();
        let made_portrait_head = world.made_portrait_head.clone();
        let ambiguous_portraits = world.ambiguous_portraits.clone();
        let loaded_indexed_skeletons = world.loaded_indexed_skeletons.clone();
        let loaded_indexed_suits = world.loaded_indexed_suits.clone();
        let loaded_indexed_suit_bones = world.loaded_indexed_suit_bones.clone();
        let loaded_indexed_suit_catalogs = world.loaded_indexed_suit_catalogs.clone();
        let made_outfits = world.made_outfits.clone();
        let person_outfits = world.person_outfits.clone();
        let person_outfit_meta = world
            .person_outfits
            .iter()
            .map(|(&id, outfit)| (id, outfit.meta()))
            .collect();
        let animator_offsets = Some(collect_animator_offsets(&world));
        let scratch_ptr_set = world.scratch_ptrs.to_btreeset(sims_sim::SCRATCH_PTR_SET);
        let scratch_ptr_set_to_next = world
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_SET_TO_NEXT);
        let scratch_ptr_expression = world
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_EXPRESSION);
        let scratch_ptr_arg_slot = world
            .scratch_ptrs
            .to_btreeset(sims_sim::SCRATCH_PTR_ARG_SLOT);
        let runtime_added_suits = world.runtime_added_suits.clone();
        let suit_scan_cache = world.suit_scan_cache.clone();
        let family_flags = Some(world.family_flags.clone());
        let indicator_queues = world.indicator_queues.clone();
        let trip_request = world.trip_request.clone();
        let trip_request_tail = world.trip_request_tail;
        let highest_freed = world.highest_freed;
        // Only the texts of the records saved (some may have gone above).
        world.dialogs.prune_texts();
        let dialog_texts = world.dialogs.texts.clone();
        Ok(Saved {
            world,
            ticks: self.ticks,
            start: self.start,
            answers: self.player.clone(),
            fresh: self.play.fresh.clone(),
            view_rotation: self.view_rotation,
            answered: self.answered,
            house: self.load.house,
            family: self.load.family,
            loaded: self.loaded,
            view_centre: self.view_centre,
            floor_rotation: self.floor_rotation,
            replay_view: self.replay_view,
            last_dialog_text: self.last_dialog_text.clone(),
            character_names: self.character_names.clone(),
            lot_name: self.lot_name.clone(),
            lot_description: self.lot_description.clone(),
            deletion_epoch: 0,
            generated_portrait_2002,
            made_portrait_head,
            ambiguous_portraits,
            loaded_indexed_skeletons,
            loaded_indexed_suits,
            loaded_indexed_suit_bones,
            made_outfits,
            person_outfits,
            scratch_ptr_set,
            scratch_ptr_set_to_next,
            scratch_ptr_expression,
            scratch_ptr_arg_slot,
            runtime_added_suits,
            suit_scan_cache,
            special_panels: self.special_panels.clone(),
            special_panel_responses: self.special_panel_responses.clone(),
            family_flags,
            indicator_queues,
            trip_request,
            trip_request_tail,
            highest_freed,
            dialog_texts,
            loaded_indexed_suit_catalogs,
            person_outfit_meta,
            animator_offsets,
            deferred_joiners: self.deferred_joiners.clone(),
            deferred_offline_sync,
        })
    }

    /// Goes on from `saved`, a save of a lot loaded from the same install
    /// and house: the lot then steps exactly as the saved lot would have.
    /// A dialog this lot waited on, or a failed step, is forgotten; a
    /// dialog the saved lot had answered, whose tick had not run again,
    /// is answered here too.
    /// The frames drawn and whether the lot waits for the player's answers
    /// are this lot's, given at its load.
    pub fn restore(&mut self, saved: Saved) -> Result<(), SaveError> {
        self.restore_inner(saved, true)
    }

    pub(crate) fn restore_inner(
        &mut self,
        saved: Saved,
        probe_answered: bool,
    ) -> Result<(), SaveError> {
        if self.load.finished.is_none() {
            return Err(SaveError::Incomplete);
        }
        let loaded = (self.load.house, self.load.family);
        if (saved.house, saved.family) != loaded {
            return Err(SaveError::OtherHouse {
                saved: (saved.house, saved.family),
                loaded,
            });
        }
        if saved.loaded != self.loaded || saved.floor_rotation != self.floor_rotation {
            return Err(SaveError::OtherLoad);
        }
        validate_world_object_ids(&saved.world)?;
        let needs_legacy_offsets = saved.needs_legacy_animator_offsets();
        let prev_family_flags = std::mem::take(&mut self.world.family_flags);
        self.world = saved.world;
        if saved.family_flags.is_none() {
            self.world.family_flags = prev_family_flags;
        }
        if needs_legacy_offsets {
            let interpreter =
                crate::Interpreter::new(&self.program, &self.catalog, crate::Stream::Lot);
            interpreter.backfill_legacy_animator_offsets(&mut self.world);
        }
        self.ticks = saved.ticks;
        self.start = saved.start;
        self.player = saved.answers;
        self.play.fresh = saved.fresh;
        self.view_rotation = saved.view_rotation;
        self.view_centre = saved.view_centre;
        self.replay_view = saved.replay_view;
        self.last_dialog_text = saved.last_dialog_text;
        self.character_names = saved.character_names;
        self.lot_name = saved.lot_name;
        self.lot_description = saved.lot_description;
        self.halted = false;
        self.asking = None;
        self.asking_special_panel = None;
        self.special_panels = saved.special_panels;
        self.special_panel_responses = saved.special_panel_responses;
        self.answered = saved.answered;
        self.answered_emergency = false;
        self.auto_save_requested = false;
        self.buy_undo.clear();
        self.buy_redo.clear();
        self.buy_orphans.clear();
        self.active_buy_cursor = None;
        self.declined_trip = None;
        self.deferred_joiners = saved.deferred_joiners;
        self.build_undo.clear();
        self.build_redo.clear();
        self.undo_order.clear();
        self.redo_order.clear();
        self.active_wall_cursor = None;
        // Restoring an external snapshot replaces `self.world` (including its
        // cached `families` and `neighbors`), so it is no longer a live
        // continuation of the store revision this `Lot` was opened from.
        self.neighborhood_origin = None;
        self.coop = None;
        self.deferred_offline_sync = saved.deferred_offline_sync;
        if probe_answered
            && (self.answered || self.replay_view.is_some())
            && self.world.fires.is_empty()
        {
            self.probe_answered_emergency(true);
        }
        Ok(())
    }
}
