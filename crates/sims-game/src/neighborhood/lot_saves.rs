//! Lot outcomes, background saves, the save manager, and saving, loading and restoring the lot.

use super::*;

impl NeighborhoodShell {
    /// Handles a [`crate::game::Outcome`] produced by an input to the active lot
    /// (including Save, Save Manager, Photo Album, Save & Leave to Neighborhood,
    /// Quit, and Photo).
    pub fn handle_lot_outcome(&mut self, outcome: crate::game::Outcome) -> ShellOutcome {
        self.persist_options();
        self.commit_lot_biography();
        // Avoid double-saving when the player already triggered Save, and never
        // surprise-save when the player explicitly chose Neighborhood/Quit
        // without saving.
        if (outcome.save || outcome.neighborhood || outcome.quit)
            && let ActiveScreen::Lot(session) = &mut self.screen
        {
            let _ = session.game.take_auto_save_requested();
        }
        // A Camera Mode click's photo goes to the household's album only
        // (`cWinCamera`, `0x4a9144`): the host writes no file for it. The
        // screenshot hotkey keeps its own route.
        let mut out = ShellOutcome {
            redraw: outcome.redraw,
            quit: false,
            photo: false,
        };
        if outcome.photo
            && let Err(err) = self.capture_lot_photo()
        {
            self.show_notice("Photo Album", format!("The photo was not saved: {err}"));
        }
        // A lot pick does not travel by itself: the script that asked for
        // the lot asks for the trip (Generic Sims Call 17) a tick later.
        if self.pump_trip_request() {
            out.redraw = true;
            return out;
        }
        if outcome.open_save_manager {
            self.open_save_manager(None);
            out.redraw = true;
            return out;
        }
        if outcome.open_coop_lobby {
            if let ActiveScreen::Lot(session) = &mut self.screen {
                session.game.open_coop_lobby(None);
            }
            out.redraw = true;
            return out;
        }
        if outcome.open_photo_album {
            if let Err(err) = self.open_photo_album()
                && let ActiveScreen::Lot(session) = &mut self.screen
            {
                session
                    .game
                    .show_notice("Photo Album", format!("Photo Album unavailable: {err}"));
            }
            out.redraw = true;
            return out;
        }
        if outcome.neighborhood {
            match self.leave_lot(outcome.save) {
                Ok(()) => {
                    out.redraw = true;
                }
                Err(e) => {
                    if let ActiveScreen::Lot(session) = &mut self.screen {
                        session.game.after_save_failed();
                        session.game.show_notice(
                            "Neighborhood",
                            format!("Could not return to Neighborhood: {e}"),
                        );
                    }
                    out.redraw = true;
                }
            }
            return out;
        }
        let save_err = if outcome.save {
            self.save_current_lot().err()
        } else {
            None
        };
        let saved_ok = save_err.is_none();
        if let Some(err) = save_err
            && let ActiveScreen::Lot(session) = &mut self.screen
        {
            session.game.after_save_failed_with_notice(
                "Save Failed",
                format!("The lot was not saved: {err}"),
            );
            out.redraw = true;
        }
        if outcome.quit && saved_ok {
            self.leave_coop_if_active();
            self.flush_background_saves();
            out.quit = true;
        }
        if !outcome.save && !outcome.neighborhood && !outcome.quit && self.pump_auto_save() {
            out.redraw = true;
        }
        out
    }

    /// Drains any pending simulator auto-save request (`cSimulator + 0xe0`,
    /// `0x46daa5..0x46dabf` -> `0x4f26cf`) from the active lot and saves it
    /// safely when local persistence is allowed.
    ///
    /// Defers (keeping the request intact) while any game confirmation/modal
    /// dialog or shell modal (Save Manager, Photo Album, Travel dialog) is open
    /// so we never write underneath a Quit/Neighborhood decision or an open
    /// Save Manager slot list. Otherwise clears the request flag first
    /// (`0x46dabf`) so a refused or failed save never loops. Read-only co-op
    /// guests, remote host worlds, in-progress co-op startup, active travel
    /// visits, destination edit sessions, unresolved trip requests, and
    /// stopped lots silently drop the request without writing to the
    /// neighborhood store.
    pub fn pump_auto_save(&mut self) -> bool {
        if self.save_manager_open()
            || self.album_open()
            || self.travel_dialog_open()
            || self.has_dialog()
        {
            return false;
        }
        let ActiveScreen::Lot(session) = &mut self.screen else {
            return false;
        };
        if session.game.auto_save_deferred() {
            return false;
        }
        if !session.game.take_auto_save_requested() {
            return false;
        }
        if !session.game.can_auto_save()
            || session.active_trip.is_some()
            || session.is_destination_edit
        {
            return false;
        }
        match self.save_current_lot() {
            Ok(_) => true,
            Err(err) => {
                if let ActiveScreen::Lot(session) = &mut self.screen {
                    session.game.set_note(format!("Auto-save failed: {err}"));
                }
                true
            }
        }
    }

    fn commit_lot_biography(&mut self) {
        let ActiveScreen::Lot(session) = &mut self.screen else {
            return;
        };
        // A directly bound Game has already committed against this store.
        if let Some((instance, revision)) = session
            .game
            .lot()
            .neighborhood_version_in(&self.store, &session.neighborhood_id)
        {
            session.neighborhood_instance_id = instance;
            session.neighborhood_revision = revision;
            // The origin already includes any earlier outfit commit.
            let _ = session.game.take_home_outfit_revision();
        }
        let Some(edit) = session.game.take_bio_edit() else {
            return;
        };
        // A lot holding a co-op host's world never writes the local store.
        if session.game.coop_blocks_local_save() {
            return;
        }
        let before = (
            session.neighborhood_instance_id,
            session.neighborhood_revision,
        );
        match edit.persist(&self.store, &session.neighborhood_id, before) {
            Ok((instance, revision)) => {
                session.neighborhood_instance_id = instance;
                session.neighborhood_revision = revision;
                session.game.accept_bio_edit(&edit);
                if let Some(staging) = &mut session.staging {
                    staging.bio_edits.insert(edit.guid, edit);
                }
            }
            Err(error) => session
                .game
                .set_note(format!("Biography could not be saved. {error}")),
        }
    }

    /// Enqueues a non-blocking CoW [`sims_sim::World`] snapshot onto the
    /// background [`AutosaveWorker`] with `expected_instance_id` fencing.
    pub fn enqueue_background_world_save(&mut self, target: SaveTarget) -> Result<(), String> {
        let ActiveScreen::Lot(session) = &self.screen else {
            return Err("no lot is currently open".into());
        };
        if session.game.coop_blocks_local_save() {
            return Err("Only the co-op host can save the lot.".into());
        }
        if session.active_trip.is_some() {
            return Err(
                "cannot save directly while visiting a travel destination; return home first"
                    .into(),
            );
        }
        let world = session.game.lot().world().clone();
        let label = self.active_lot_save_label(session);
        self.autosave_worker.enqueue_world(
            session.neighborhood_id.clone(),
            session.neighborhood_instance_id,
            session.house,
            target,
            u64::from(session.game.lot().ticks()),
            label,
            world,
        )
    }

    /// Enqueues a non-blocking CoW [`Saved`] lot snapshot onto the background
    /// [`AutosaveWorker`] (encoding runs off-thread).
    pub fn enqueue_background_lot_save(&mut self, target: SaveTarget) -> Result<(), String> {
        let ActiveScreen::Lot(session) = &self.screen else {
            return Err("no lot is currently open".into());
        };
        if session.game.coop_blocks_local_save() {
            return Err("Only the co-op host can save the lot.".into());
        }
        if session.active_trip.is_some() {
            return Err(
                "cannot save directly while visiting a travel destination; return home first"
                    .into(),
            );
        }
        let saved = session.game.save()?;
        let label = self.active_lot_save_label(session);
        self.autosave_worker.enqueue_saved_lot(
            session.neighborhood_id.clone(),
            session.neighborhood_instance_id,
            session.house,
            target,
            u64::from(session.game.lot().ticks()),
            label,
            saved,
        )
    }

    pub(super) fn active_lot_save_label(&self, session: &LotSession) -> String {
        let world = session.game.lot().world();
        let hour = session.game.hour().min(23) as u8;
        let minute = world.globals.get(5).copied().unwrap_or(0).clamp(0, 59) as u8;
        let sim_day = (world.globals.get(28).copied().unwrap_or(0).max(0) as u32) + 1;
        let fam_name = self
            .stored
            .family_in(session.house)
            .and_then(|(id, _)| self.family_names.get(&id))
            .map(String::as_str);
        format_save_label(fam_name, sim_day, hour, minute)
    }

    /// Polls background save completions and triggers a periodic rotating
    /// autosave whenever the active lot's VM `days_played` (`world.globals[28]`)
    /// advances across midnight.
    /// Returns `true` if status feedback changed and the screen should redraw.
    pub fn poll_background_saves(&mut self) -> bool {
        let mut redraw = false;
        let mut refresh_manager = false;
        let completions = self.autosave_worker.poll_completions();
        for completion in completions {
            if self.save_manager.is_open()
                && self.save_manager_target_lot == Some(completion.lot_id)
                && completion.neighborhood_id == self.neighborhood_id
            {
                refresh_manager = true;
            }
            match &completion.result {
                Ok(meta) => {
                    if completion.target == SaveTarget::Autosave
                        && let ActiveScreen::Lot(session) = &mut self.screen
                        && session.house == completion.lot_id
                        && session.game.note().is_none()
                    {
                        session.game.set_note(format!(
                            "Autosaved ({}) at tick {}.",
                            meta.slot, meta.sim_tick
                        ));
                        redraw = true;
                    }
                }
                Err(err) => {
                    let msg = format!("Background save warning (existing saves preserved): {err}");
                    if let ActiveScreen::Lot(session) = &mut self.screen {
                        session.game.set_note(msg);
                    } else {
                        self.note = Some(msg);
                    }
                    redraw = true;
                }
            }
            if self.last_save_completions.len() >= 64 {
                self.last_save_completions.remove(0);
            }
            self.last_save_completions.push(completion);
        }

        if refresh_manager && let Some(lot_id) = self.save_manager_target_lot {
            let active_err = self
                .save_manager_snapshot
                .as_ref()
                .and_then(|s| s.active_error.clone());
            let label = self.format_lot_label_for_saves(lot_id);
            self.save_manager_snapshot = Some(build_save_manager_snapshot(
                &self.store.autosaves(),
                &self.neighborhood_id,
                self.slot,
                lot_id,
                label,
                active_err,
            ));
            redraw = true;
        }

        // Periodic midnight rotating autosave (triggered strictly when VM
        // `daily::turn_day` increments `world.globals[28]`). Skip during active
        // travel visits so destination community templates are never overwritten.
        let trigger_midnight = if let ActiveScreen::Lot(session) = &mut self.screen {
            let days_played = session
                .game
                .lot()
                .world()
                .globals
                .get(28)
                .copied()
                .unwrap_or(0);
            let turned = session.active_trip.is_none()
                && !session.game.coop_blocks_local_save()
                && days_played > session.last_days_played;
            session.last_days_played = days_played;
            turned
        } else {
            false
        };
        if trigger_midnight && let Err(err) = self.enqueue_background_lot_save(SaveTarget::Autosave)
        {
            if let ActiveScreen::Lot(session) = &mut self.screen {
                session.game.set_note(format!("Autosave skipped: {err}"));
            }
            redraw = true;
        }
        redraw
    }

    /// Flushes all pending background save/autosave jobs and drains completions.
    pub fn flush_background_saves(&mut self) {
        self.autosave_worker.flush();
        let _ = self.poll_background_saves();
    }

    /// Returns completed background save results observed since the last drain.
    pub fn take_save_completions(&mut self) -> Vec<SaveCompletion> {
        std::mem::take(&mut self.last_save_completions)
    }

    /// Opens the crash-safe [`SaveManagerDialog`] for the currently active lot
    /// (or hovered/last lot), flushing pending background saves first so every
    /// manual and rotating autosave slot is shown.
    pub fn open_save_manager(&mut self, active_error: Option<String>) -> bool {
        self.flush_background_saves();
        let lot_id = match &self.screen {
            ActiveScreen::Lot(session) => {
                if let Some(trip) = &session.active_trip {
                    Some(trip.home_house)
                } else {
                    Some(session.house)
                }
            }
            _ => self
                .save_manager_target_lot
                .or_else(|| self.hovered_lot_id.map(u32::from)),
        };
        let Some(lot_id) = lot_id else {
            self.note = Some("Enter a lot to manage its saves.".into());
            return false;
        };
        self.save_manager_target_lot = Some(lot_id);
        let lot_label = self.format_lot_label_for_saves(lot_id);
        let snapshot = build_save_manager_snapshot(
            &self.store.autosaves(),
            &self.neighborhood_id,
            self.slot,
            lot_id,
            lot_label,
            active_error,
        );
        self.clear_hover_state();
        if let ActiveScreen::Lot(session) = &mut self.screen {
            session.game.close_camera_strip();
        }
        self.save_manager_snapshot = Some(snapshot);
        self.save_manager.open();
        true
    }

    /// Closes the [`SaveManagerDialog`] without modifying any save slot.
    pub fn close_save_manager(&mut self) {
        self.save_manager.close();
        self.save_manager_snapshot = None;
    }

    pub(super) fn format_lot_label_for_saves(&self, lot_id: u32) -> String {
        let fam = self
            .stored
            .family_in(lot_id)
            .and_then(|(id, _)| self.family_names.get(&id))
            .cloned();
        match fam {
            Some(name) => format!("Neighborhood {} · Lot {lot_id} ({name})", self.slot),
            None => format!("Neighborhood {} · Lot {lot_id}", self.slot),
        }
    }

    /// Executes a [`SaveManagerCommand`] emitted by [`SaveManagerDialog`]
    /// (`LoadSlot`, `FallbackToNewestIntact`, `DeleteSlot`, or `Cancel`).
    pub fn handle_save_manager_command(&mut self, cmd: SaveManagerCommand) -> ShellOutcome {
        // Always target the lot displayed in Save Manager (e.g. the home house
        // during a live travel visit), never overriding it with a destination lot.
        let Some(lot_id) = self
            .save_manager_target_lot
            .or_else(|| self.active_lot_house())
        else {
            self.close_save_manager();
            return ShellOutcome::redraw();
        };
        match cmd {
            SaveManagerCommand::Cancel => {
                self.close_save_manager();
                ShellOutcome::redraw()
            }
            SaveManagerCommand::DeleteSlot { slot_id } => {
                let err = match parse_slot_id(&slot_id) {
                    Some(slot) => self
                        .store
                        .autosaves()
                        .delete_slot(&self.neighborhood_id, lot_id, slot)
                        .err()
                        .map(|e| format!("Could not delete save slot: {e}")),
                    None => Some(format!("Unknown save slot identifier: {slot_id}")),
                };
                let label = self.format_lot_label_for_saves(lot_id);
                self.save_manager_snapshot = Some(build_save_manager_snapshot(
                    &self.store.autosaves(),
                    &self.neighborhood_id,
                    self.slot,
                    lot_id,
                    label,
                    err,
                ));
                ShellOutcome::redraw()
            }
            SaveManagerCommand::LoadSlot { slot_id } => {
                let result = if self.active_trip().is_some() {
                    Err(
                        "Cannot load a save slot while visiting a travel destination; return home first."
                            .to_owned(),
                    )
                } else {
                    parse_slot_id(&slot_id)
                        .ok_or_else(|| format!("unknown save slot {slot_id:?}"))
                        .and_then(|slot| self.load_autosave_slot_into_lot(lot_id, slot))
                };
                match result {
                    Ok(tick) => {
                        self.close_save_manager();
                        if let ActiveScreen::Lot(session) = &mut self.screen {
                            session
                                .game
                                .set_note(format!("Loaded save slot {slot_id} (tick {tick})."));
                        }
                    }
                    Err(err) => {
                        // Non-destructive: keep dialog open with warning banner & fallback.
                        let label = self.format_lot_label_for_saves(lot_id);
                        self.save_manager_snapshot = Some(build_save_manager_snapshot(
                            &self.store.autosaves(),
                            &self.neighborhood_id,
                            self.slot,
                            lot_id,
                            label,
                            Some(err),
                        ));
                    }
                }
                ShellOutcome::redraw()
            }
            SaveManagerCommand::FallbackToNewestIntact { slot_id } => {
                let result = if self.active_trip().is_some() {
                    Err(
                        "Cannot load a save slot while visiting a travel destination; return home first."
                            .to_owned(),
                    )
                } else {
                    // Always consult current REDB metadata first and validate
                    // candidates in descending `(sim_tick, saved_at_unix_secs, slot)`
                    // order so a newer save committed after the UI snapshot is
                    // never bypassed in favor of an older slot.
                    let mut candidates: Vec<sims_sim::autosave::SaveMetadata> = self
                        .store
                        .autosaves()
                        .list_saves_metadata(&self.neighborhood_id, lot_id)
                        .map_err(|e| e.to_string())
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|entry| match entry {
                            sims_sim::autosave::SaveSlotEntry::Intact(meta) => Some(meta),
                            sims_sim::autosave::SaveSlotEntry::Corrupt { .. } => None,
                        })
                        .collect();
                    candidates.sort_by(|a, b| {
                        let key_a = match a.slot {
                            SaveSlot::Manual => (1u8, 0u64),
                            SaveSlot::Autosave(seq) => (0u8, seq),
                        };
                        let key_b = match b.slot {
                            SaveSlot::Manual => (1u8, 0u64),
                            SaveSlot::Autosave(seq) => (0u8, seq),
                        };
                        b.sim_tick
                            .cmp(&a.sim_tick)
                            .then_with(|| b.saved_at_unix_secs.cmp(&a.saved_at_unix_secs))
                            .then_with(|| key_b.cmp(&key_a))
                    });
                    let mut ordered_slots: Vec<SaveSlot> =
                        candidates.into_iter().map(|m| m.slot).collect();
                    if let Some(hint_slot) = parse_slot_id(&slot_id)
                        && !ordered_slots.contains(&hint_slot)
                    {
                        ordered_slots.push(hint_slot);
                    }
                    let mut recovered_tick = None;
                    let mut last_err = format!("no intact save slots available for lot {lot_id}");
                    for slot in ordered_slots {
                        match self.load_autosave_slot_into_lot(lot_id, slot) {
                            Ok(tick) => {
                                recovered_tick = Some(tick);
                                break;
                            }
                            Err(err) => {
                                last_err = err;
                            }
                        }
                    }
                    recovered_tick.ok_or(last_err)
                };
                match result {
                    Ok(tick) => {
                        self.close_save_manager();
                        if let ActiveScreen::Lot(session) = &mut self.screen {
                            session.game.set_note(format!(
                                "Recovered newest intact save (tick {tick}); corrupt saves preserved."
                            ));
                        }
                    }
                    Err(err) => {
                        let label = self.format_lot_label_for_saves(lot_id);
                        self.save_manager_snapshot = Some(build_save_manager_snapshot(
                            &self.store.autosaves(),
                            &self.neighborhood_id,
                            self.slot,
                            lot_id,
                            label,
                            Some(format!("Recovery failed: {err}")),
                        ));
                    }
                }
                ShellOutcome::redraw()
            }
        }
    }

    pub(super) fn load_autosave_slot_into_lot(
        &mut self,
        lot_id: u32,
        slot: sims_sim::autosave::SaveSlot,
    ) -> Result<u64, String> {
        let loaded = self
            .store
            .autosaves()
            .load_save_validated_with_sha256(
                &self.neighborhood_id,
                lot_id,
                slot,
                validate_save_payload_cached_with_sha256,
            )
            .map_err(|e| e.to_string())?;
        self.apply_loaded_save_into_lot(lot_id, &loaded)
    }

    pub(super) fn apply_loaded_save_into_lot(
        &mut self,
        lot_id: u32,
        loaded: &sims_sim::autosave::LoadedSave,
    ) -> Result<u64, String> {
        if matches!(&self.screen, ActiveScreen::Lot(s) if s.game.coop_active()) {
            return Err("Leave the co-op session before loading a local save slot.".into());
        }
        if self.active_trip().is_some() {
            return Err(
                "cannot restore a save slot while visiting a travel destination; return home first"
                    .into(),
            );
        }
        let snapshot = self
            .store
            .load_lot_snapshot(&self.neighborhood_id, lot_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("neighborhood {:?} not found", self.neighborhood_id))?;
        let has_trvl_envelope = snapshot
            .saved_lot
            .as_deref()
            .is_some_and(|bytes| bytes.len() >= 4 && &bytes[0..4] == b"TRVL");
        let secondary_dest = snapshot
            .neighborhood
            .family_in(lot_id)
            .map(|(_, f)| f.secondary_house())
            .filter(|&d| d != 0);
        if has_trvl_envelope || secondary_dest.is_some() {
            let dest_detail = match secondary_dest {
                Some(dest) => format!(" to lot {dest}"),
                None => String::new(),
            };
            return Err(format!(
                "lot {lot_id} has an active travel trip{dest_detail}; resume or abort the trip before restoring a save slot"
            ));
        }
        let real_instance_id = snapshot.neighborhood.instance_id;
        let real_revision = snapshot.neighborhood.revision;

        // Boot through an ephemeral staging NeighborhoodStore populated with the
        // CURRENT StoredNeighborhood (all newer CAF families, NBRS, NGBH, TATT,
        // made_characters, and deletion_epoch tombstones) + the selected validated
        // save slot. This avoids retrying a corrupt SAVED_LOTS record and runs
        // `sims_vm::lifecycle::enter_lot`'s full neighborhood reconciliation
        // before replacing the live session.
        let staging_dir = TempStagingDir::new("slot-boot")?;
        let staging_store = NeighborhoodStore::open(&staging_dir.path().join("stage.redb"))
            .map_err(|e| e.to_string())?;
        for (file_name, bytes) in &snapshot.character_files {
            staging_store
                .save_character_file(&self.neighborhood_id, file_name, bytes)
                .map_err(|e| e.to_string())?;
        }
        if let Some(base_house) = &snapshot.base_house {
            staging_store
                .save_base_house(&self.neighborhood_id, lot_id, base_house)
                .map_err(|e| e.to_string())?;
        }

        let install_assets = self.ensure_install_assets()?;
        let (staged_saved_bytes, restored_tick) = match &loaded.metadata.payload_kind {
            SavePayloadKind::SavedLot => {
                let _ = Saved::decode(&loaded.payload).map_err(|e| e.to_string())?;
                (loaded.payload.clone(), None)
            }
            SavePayloadKind::WorldSnapshot => {
                let (mut world, queues, animator_offsets) =
                    sims_sim::World::decode_snapshot_parts(&loaded.payload)
                        .map_err(|e| e.to_string())?;
                if loaded.metadata.format_version < sims_sim::AUTOSAVE_MADE_ORDER_FORMAT {
                    world.characters.made.sort_by_guid();
                }
                // A payload saved before the queues were kept takes its star
                // pools from where its stars stand, as a `Saved` of that age
                // does.
                let queues =
                    queues.unwrap_or_else(|| sims_vm::boot::save::queues_saved_before_kept(&world));
                // Obtain a compatible base `Saved` envelope without touching a
                // potentially corrupt SAVED_LOTS entry: reuse the open lot if it
                // matches `lot_id`, otherwise boot the clean base house in staging.
                let base_saved = match &self.screen {
                    ActiveScreen::Lot(session) if session.house == lot_id => session.game.save()?,
                    _ => {
                        staging_store
                            .save_neighborhood(&self.neighborhood_id, &snapshot.neighborhood)
                            .map_err(|e| e.to_string())?;
                        let base_game = Game::open_from_store_cached(
                            &self.install_root,
                            &staging_store,
                            &self.neighborhood_id,
                            lot_id,
                            &self.answers,
                            self.play,
                            self.frames.clone(),
                            Some(&install_assets),
                        )?;
                        base_game.save()?
                    }
                };
                let mut spliced = base_saved.with_world(world);
                // Older WorldSnapshot payloads written before animator offsets
                // were appended reconstruct seated container-slot offsets on
                // lot boot, whereas current snapshots carry authoritative
                // offsets (including explicit all-zero maps).
                if animator_offsets.is_none() {
                    spliced.mark_legacy_animator_offsets();
                }
                // The replacement keeps the base lot's pending indicator refreshes,
                // which may name people the restored world lacks: take the
                // snapshot's own (`World::encode_snapshot`).
                spliced.set_indicator_queues(queues);
                // Nor the base lot's unread text-entry texts, which belong
                // to its records: the snapshot kept none, so each of its
                // records that holds one reads an empty text.
                spliced.forget_dialog_texts();
                // Nor the open lot's pending deferred-joiner recovery record,
                // which belongs to a specific home-lot return tail: importing
                // a world-only snapshot must not pull an off-lot member to the
                // curb or consume their kind-2 tokens on the next play tick.
                spliced.forget_deferred_joiners();
                spliced.forget_deferred_offline_sync();
                let spliced = spliced.encode();
                (spliced, Some(loaded.metadata.sim_tick))
            }
            SavePayloadKind::Custom(tag) => {
                return Err(format!("unsupported custom payload kind {tag:?}"));
            }
        };

        // Keep `snapshot.neighborhood` unmodified so restoring an older slot
        // reconciles against the live neighborhood's current FAMI budgets, NBRS,
        // made_characters, and deletion_epoch without rolling any of them back.
        staging_store
            .save_lot_and_neighborhood(
                &self.neighborhood_id,
                lot_id,
                &staged_saved_bytes,
                &snapshot.neighborhood,
            )
            .map_err(|e| e.to_string())?;

        let mut game = Game::open_from_store_cached(
            &self.install_root,
            &staging_store,
            &self.neighborhood_id,
            lot_id,
            &self.answers,
            self.play,
            self.frames.clone(),
            Some(&install_assets),
        )?;
        self.load_saved_options(&mut game);
        game.set_album_button_enabled(true);
        game.set_neighborhood_slot(self.slot);
        game.set_special_lot_catalog(self.build_special_lot_catalog());
        game.set_debug(self.debug);
        game.resize(self.size);
        let initial_days_played = game.lot().world().globals.get(28).copied().unwrap_or(0);
        let ticks = restored_tick.unwrap_or_else(|| u64::from(game.lot().ticks()));
        let next_music = sound::lot_music_mode_for_lot(
            game.mode(),
            game.lot().lot_id(),
            sound::lot_zoning_for_game(&game),
        )
        .unwrap_or(MusicMode::None);

        // Replace live session only after the reconciled boot succeeded.
        self.stored = snapshot.neighborhood;
        self.sync_neighborhood_iff();
        game.delegate_bio_to_shell();
        // The Credits screen lives over the map only.
        self.drop_credits_modal();
        self.screen = ActiveScreen::Lot(Box::new(LotSession {
            game,
            neighborhood_id: self.neighborhood_id.clone(),
            neighborhood_instance_id: real_instance_id,
            neighborhood_revision: real_revision,
            staging: Some(StagingStoreHandle {
                _dir: staging_dir,
                store: staging_store,
                bio_edits: BTreeMap::new(),
            }),
            house: lot_id,
            last_days_played: initial_days_played,
            active_trip: None,
            is_destination_edit: false,
        }));
        self.lot_generation = self.lot_generation.wrapping_add(1);
        self.dialog = None;
        self.save_manager_target_lot = Some(lot_id);
        self.note = None;
        self.hovered_lot_id = None;
        self.hovered_lot_since_us = None;
        self.hover_card_shown_for = None;
        self.hover_fade.reset();
        self.hover_fade_was_animating = false;
        self.pressed_lot_id = None;
        self.nbhd_state.hovered_lot = None;
        self.audio_queue
            .push(Input::Events(vec![SoundEvent::StopAll]));
        self.audio_queue.push(Input::MusicMode(next_music));
        Ok(ticks)
    }

    /// Saves the currently open lot to REDB (F5 or Options → Save): performs the
    /// strictly fenced `SAVED_LOTS` + neighborhood writeback commit first, then
    /// mirrors the exact committed `Saved` bytes to the background
    /// [`AutosaveWorker`] manual slot and updates the cached neighborhood map
    /// thumbnail immediately.
    pub fn save_current_lot(&mut self) -> Result<SaveReport, String> {
        let cached_vm = self.install_assets.as_ref().map(|a| a.vm_cache().clone());
        let (report, committed_bytes, nh_id, expected_instance_id, house, ticks, label) = {
            let ActiveScreen::Lot(session) = &mut self.screen else {
                return Err("no lot is currently open".into());
            };
            // Coalesce any pending simulator auto-save with this manual save.
            let _ = session.game.take_auto_save_requested();
            if session.game.coop_blocks_local_save() {
                let msg = "Only the co-op host can save the lot.";
                session.game.set_note(msg);
                return Err(msg.into());
            }
            if session.active_trip.is_some() {
                let msg =
                    "Cannot save directly while visiting a travel destination; return home first.";
                session.game.set_note(msg);
                return Err(msg.into());
            }
            if let Some(revision) = session.game.take_home_outfit_revision() {
                session.neighborhood_revision = revision;
            }
            let (report, lot_bytes) = if session.game.world_mutated_via_restore() {
                save_cheat_mutated_lot_to_store(
                    &self.install_root,
                    &self.store,
                    &session.neighborhood_id,
                    session.neighborhood_instance_id,
                    session.neighborhood_revision,
                    session.house,
                    self.arch_multiplier,
                    &self.answers,
                    self.frames.clone(),
                    cached_vm.as_deref(),
                    &mut session.game,
                )?
            } else if let Some(staging) = &mut session.staging {
                // Bring the staging files up to date before the save reads
                // them to merge outfit edits. This mirror can be retried.
                for edit in staging.bio_edits.values() {
                    session.game.persist_staged_bio(
                        &staging.store,
                        &session.neighborhood_id,
                        edit,
                    )?;
                }
                staging.bio_edits.clear();
                save_staged_lot_to_store(
                    &self.install_root,
                    &self.store,
                    &staging.store,
                    &session.neighborhood_id,
                    session.neighborhood_instance_id,
                    session.neighborhood_revision,
                    session.house,
                    &mut session.game,
                )?
            } else {
                // Propagate fencing / stale-revision / replacement errors directly
                // instead of bypassing them with an unfenced fallback.
                let report = session.game.save_to_neighborhood(
                    &self.install_root,
                    &self.store,
                    &session.neighborhood_id,
                )?;
                let bytes = self
                    .store
                    .load_saved_lot(&session.neighborhood_id, session.house)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| "committed saved lot missing after save".to_owned())?;
                (report, bytes)
            };
            session.neighborhood_revision = report.revision;
            let nh_id = session.neighborhood_id.clone();
            let inst = session.neighborhood_instance_id;
            let house = session.house;
            let ticks = u64::from(session.game.lot().ticks());
            let world = session.game.lot().world();
            let hour = session.game.hour().min(23) as u8;
            let minute = world.globals.get(5).copied().unwrap_or(0).clamp(0, 59) as u8;
            let sim_day = (world.globals.get(28).copied().unwrap_or(0).max(0) as u32) + 1;
            let fam_name = self
                .stored
                .family_in(house)
                .and_then(|(id, _)| self.family_names.get(&id))
                .map(String::as_str);
            let label = format_save_label(fam_name, sim_day, hour, minute);
            (report, lot_bytes, nh_id, inst, house, ticks, label)
        };
        let reloaded_ok = if let Ok(Some(reloaded)) = self.store.load_neighborhood(&nh_id) {
            self.stored = reloaded;
            true
        } else {
            self.stored.revision = report.revision;
            false
        };
        self.sync_neighborhood_iff();
        // Mirror the exact committed `Saved` bytes into the crash-safe manual slot
        // on the background worker so F9 and Save Manager share one source of truth.
        if let Err(err) = self.autosave_worker.enqueue_saved_lot_bytes(
            nh_id,
            expected_instance_id,
            house,
            SaveTarget::Manual,
            ticks,
            label,
            committed_bytes,
        ) && let ActiveScreen::Lot(session) = &mut self.screen
        {
            session
                .game
                .set_note(format!("Saved lot; manual slot mirror warning: {err}"));
        }
        self.capture_active_lot_thumbnail();
        if reloaded_ok {
            self.export_html_after_save(house);
        } else if self.html_export_root.is_some()
            && let ActiveScreen::Lot(session) = &mut self.screen
            && session.game.options().play.export_html
        {
            session
                .game
                .set_note("Saved lot; HTML export skipped because neighborhood reload failed.");
        }
        Ok(report)
    }

    /// Configures the writable output root for **Export HTML** (`opt+5`,
    /// `0x4e2e4c`). Leave `None` in headless tests unless testing HTML export.
    pub fn set_html_export_root(&mut self, root: Option<PathBuf>) {
        self.html_export_root = root;
    }

    /// Currently configured writable root for **Export HTML**, if any.
    pub fn html_export_root(&self) -> Option<&Path> {
        self.html_export_root.as_deref()
    }

    fn resolved_family_name(&self, family_id: u16) -> String {
        self.stored
            .family_surnames
            .get(&family_id)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.family_names.get(&family_id))
            .cloned()
            .unwrap_or_else(|| format!("Family {family_id}"))
    }

    /// Builds the neighborhood summary table for HTML export from the current
    /// freshly-reloaded `self.stored` neighborhood.
    fn build_neighborhood_html_export(&self) -> crate::html_export::NeighborhoodExport {
        let mut families = Vec::new();
        for (&fid, fam) in &self.stored.families {
            if !crate::html_export::is_exportable_family_id(fid) {
                continue;
            }
            let fname = self.resolved_family_name(fid);
            let fam_house = u32::try_from(fam.house).unwrap_or(0);
            let faddr = if fam_house > 0 {
                u16::try_from(fam_house)
                    .ok()
                    .and_then(|id| self.street_names.address_for(id))
                    .unwrap_or_else(|| format!("Lot {fam_house}"))
            } else {
                String::new()
            };
            let fworth = family_net_worth(fam);
            families.push(crate::html_export::NeighborhoodFamilySummary {
                family_id: fid,
                family_name: fname,
                house: fam_house,
                lot_address: faddr,
                member_count: fam.members.len(),
                net_worth: fworth,
            });
        }
        crate::html_export::NeighborhoodExport {
            neighborhood_id: self.neighborhood_id.clone(),
            slot: self.slot,
            families,
        }
    }

    /// Exports an evicted houseless family (`house = 0`, `0x4e29c8` -> `0x4e18b5`
    /// -> `0x4dde45`) and refreshes the neighborhood HTML directory when
    /// **Export HTML** is enabled and [`Self::html_export_root`] is configured.
    pub(super) fn export_html_after_evict(&mut self, family_id: u16) {
        if !self.options_state.play.export_html {
            return;
        }
        let Some(export_root) = self.html_export_root.clone() else {
            return;
        };
        if !crate::html_export::is_exportable_family_id(family_id) {
            return;
        }
        let Some(stored_family) = self.stored.families.get(&family_id) else {
            return;
        };
        let family_name = self.resolved_family_name(family_id);
        let members = stored_family
            .members
            .iter()
            .map(|&guid| {
                let name = self
                    .faces
                    .name(guid)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Sim 0x{guid:08X}"));
                let bio = self.faces.bio(guid).unwrap_or_default().to_owned();
                let pdata = self
                    .stored
                    .neighbors
                    .iter()
                    .flatten()
                    .find(|n| n.guid == guid)
                    .map(|n| n.person_data.as_slice())
                    .unwrap_or_default();
                let age = pdata.get(58).copied().unwrap_or(27);
                let species = match sims_ui::household::PetKind::from_kind(
                    pdata.get(65).copied().unwrap_or(0),
                ) {
                    Some(sims_ui::household::PetKind::Dog) => {
                        crate::html_export::MemberSpecies::Dog
                    }
                    Some(sims_ui::household::PetKind::Cat) => {
                        crate::html_export::MemberSpecies::Cat
                    }
                    None => crate::html_export::MemberSpecies::Human,
                };
                let is_child = !species.is_pet() && age < 18;
                const SKILL_NAMES: [&str; 6] = [
                    "Cooking",
                    "Mechanical",
                    "Charisma",
                    "Body",
                    "Logic",
                    "Creativity",
                ];
                let skills = std::array::from_fn(|i| {
                    let raw = pdata
                        .get(sims_ui::household::SKILLS[i])
                        .copied()
                        .unwrap_or(0);
                    let pts = (raw.max(0) / 100).min(10) as u8;
                    (SKILL_NAMES[i].to_owned(), pts)
                });
                let personality = std::array::from_fn(|i| {
                    let raw = pdata
                        .get(sims_ui::household::PERSONALITY[i])
                        .copied()
                        .unwrap_or(0);
                    (raw.max(0) / 100).min(10) as u8
                });
                crate::html_export::FamilyMemberExport {
                    guid,
                    name,
                    bio,
                    is_child,
                    species,
                    skills,
                    personality,
                }
            })
            .collect();
        let scrapbook = self
            .store
            .albums()
            .list_summaries(&self.neighborhood_id, family_id)
            .unwrap_or_default()
            .into_iter()
            .map(|s| crate::html_export::ScrapbookEntryExport {
                title: s.title,
                caption: s.caption,
                sim_day: s.sim_day,
            })
            .collect();
        let fam_export = crate::html_export::FamilyExport {
            family_id,
            family_name,
            house: 0,
            lot_address: String::new(),
            lot_name: String::new(),
            lot_description: String::new(),
            funds: stored_family.budget,
            house_value: 0,
            net_worth: family_net_worth(stored_family),
            days_existed: 0,
            friends: u32::try_from(stored_family.friends.max(0)).unwrap_or(0),
            magic_tokens: lifecycle::family_magic_coins(&self.stored, family_id),
            members,
            scrapbook,
        };
        let nbhd_export = self.build_neighborhood_html_export();
        let templates_dir = self
            .install
            .file("UserData/Web Templates/English")
            .ok()
            .filter(|p| p.is_dir());
        if let Err(err) = crate::html_export::export_family_and_neighborhood(
            &export_root,
            Some(&self.install_root),
            templates_dir.as_deref(),
            Some(&fam_export),
            &nbhd_export,
        ) {
            self.note = Some(format!("Evicted family; HTML export warning: {err}"));
        }
    }

    /// Exports household and neighborhood HTML pages after a successful local
    /// home-lot save when **Export HTML** (`opt+5`, `0x4e6304` -> `0x4f2880`
    /// -> `0x4e2e4c`) is enabled and [`Self::html_export_root`] is configured.
    ///
    /// Strictly fenced off for co-op guests/remote worlds, active travel
    /// visits, destination edit sessions, unoccupied lots, and system/NPC
    /// family IDs (`0, 2000, 3000..=3009, 4000, 5000, 5500, 6000`).
    fn export_html_after_save(&mut self, house: u32) {
        let Some(export_root) = self.html_export_root.clone() else {
            return;
        };
        let (export_enabled, is_fenced) = match &self.screen {
            ActiveScreen::Lot(session) => (
                session.game.options().play.export_html,
                session.game.coop_blocks_local_save()
                    || session.active_trip.is_some()
                    || session.is_destination_edit,
            ),
            _ => return,
        };
        if !export_enabled || is_fenced {
            return;
        }
        let Some((family_id, stored_family)) = self.stored.family_in(house) else {
            return;
        };
        if !crate::html_export::is_exportable_family_id(family_id) {
            return;
        }
        let nh_id = self.neighborhood_id.clone();
        let family_name = self.resolved_family_name(family_id);
        let lot_id_u16 = u16::try_from(house).ok();
        let lot_address = lot_id_u16
            .and_then(|id| self.street_names.address_for(id))
            .unwrap_or_else(|| format!("Lot {house}"));
        let (lot_name, lot_description, members, funds, days_existed) = match &self.screen {
            ActiveScreen::Lot(session) => {
                let world = session.game.lot().world();
                let mut members = Vec::with_capacity(stored_family.members.len());
                for &guid in &stored_family.members {
                    let name = self
                        .faces
                        .name(guid)
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("Sim 0x{guid:08X}"));
                    let bio = session
                        .game
                        .portrait_bio(guid)
                        .unwrap_or_default()
                        .to_owned();
                    let pdata =
                        sims_ui::household::person_data_for_guid(world, guid).unwrap_or_default();
                    let age = pdata.get(58).copied().unwrap_or(27);
                    // Species comes from person word 65 (`0x51d5d3..0x51d5e7`),
                    // bit 1 = dog, bit 2 = cat.
                    let species = match sims_ui::household::PetKind::from_kind(
                        pdata.get(65).copied().unwrap_or(0),
                    ) {
                        Some(sims_ui::household::PetKind::Dog) => {
                            crate::html_export::MemberSpecies::Dog
                        }
                        Some(sims_ui::household::PetKind::Cat) => {
                            crate::html_export::MemberSpecies::Cat
                        }
                        None => crate::html_export::MemberSpecies::Human,
                    };
                    let is_child = !species.is_pet() && age < 18;
                    const SKILL_NAMES: [&str; 6] = [
                        "Cooking",
                        "Mechanical",
                        "Charisma",
                        "Body",
                        "Logic",
                        "Creativity",
                    ];
                    let skills = std::array::from_fn(|i| {
                        let raw = pdata
                            .get(sims_ui::household::SKILLS[i])
                            .copied()
                            .unwrap_or(0);
                        let pts = (raw.max(0) / 100).min(10) as u8;
                        (SKILL_NAMES[i].to_owned(), pts)
                    });
                    let personality = std::array::from_fn(|i| {
                        let raw = pdata
                            .get(sims_ui::household::PERSONALITY[i])
                            .copied()
                            .unwrap_or(0);
                        (raw.max(0) / 100).min(10) as u8
                    });
                    members.push(crate::html_export::FamilyMemberExport {
                        guid,
                        name,
                        bio,
                        is_child,
                        species,
                        skills,
                        personality,
                    });
                }
                // Read committed lot name & description directly from the saved
                // lot (an intentionally cleared description stays empty instead
                // of falling back to stale cached `lot_meta`).
                let lot_name = session.game.lot_name().to_owned();
                let lot_desc = session.game.lot_description().to_owned();
                let days =
                    u32::try_from(world.globals.get(28).copied().unwrap_or(0).max(0)).unwrap_or(0);
                (lot_name, lot_desc, members, stored_family.budget, days)
            }
            _ => return,
        };
        let house_value = stored_family.architecture_value;
        let net_worth = family_net_worth(stored_family);
        let friends = u32::try_from(stored_family.friends.max(0)).unwrap_or(0);
        let magic_tokens = lifecycle::family_magic_coins(&self.stored, family_id);
        let scrapbook = self
            .store
            .albums()
            .list_summaries(&nh_id, family_id)
            .unwrap_or_default()
            .into_iter()
            .map(|s| crate::html_export::ScrapbookEntryExport {
                title: s.title,
                caption: s.caption,
                sim_day: s.sim_day,
            })
            .collect();

        let fam_export = crate::html_export::FamilyExport {
            family_id,
            family_name,
            house,
            lot_address,
            lot_name,
            lot_description,
            funds,
            house_value,
            net_worth,
            days_existed,
            friends,
            magic_tokens,
            members,
            scrapbook,
        };

        let nbhd_export = self.build_neighborhood_html_export();

        // Optional read-only native templates under `<install>/UserData/Web Templates/English`.
        let templates_dir = self
            .install
            .file("UserData/Web Templates/English")
            .ok()
            .filter(|p| p.is_dir());

        if let Err(err) = crate::html_export::export_family_and_neighborhood(
            &export_root,
            Some(&self.install_root),
            templates_dir.as_deref(),
            Some(&fam_export),
            &nbhd_export,
        ) && let ActiveScreen::Lot(session) = &mut self.screen
        {
            session
                .game
                .set_note(format!("Saved lot; HTML export warning: {err}"));
        }
    }

    pub(super) fn capture_active_lot_thumbnail(&mut self) {
        if let ActiveScreen::Lot(session) = &mut self.screen
            && session.active_trip.is_none()
            && let Ok(lot_id) = u16::try_from(session.house)
        {
            let target_size_and_cutaway = self
                .map
                .lot(lot_id)
                .map(|m| ([m.normal.width, m.normal.height], m.roofs_off.is_some()))
                .or_else(|| {
                    let kind = map_kind_for_house(&self.install, self.slot, session.house);
                    load_map_for_slot(&self.install, self.slot, kind)
                        .ok()
                        .and_then(|m| {
                            m.lot(lot_id)
                                .map(|l| ([l.normal.width, l.normal.height], l.roofs_off.is_some()))
                        })
                });
            // A cell the store would refuse (over its 1024-per-side limit)
            // is not rendered and resized first: the map keeps its art.
            let storable = |[w, h]: [usize; 2]| {
                let limit = sims_sim::neighborhood_store::MAX_LOT_THUMBNAIL_DIM as usize;
                (1..=limit).contains(&w) && (1..=limit).contains(&h)
            };
            if let Some((normal_size, has_cutaway)) =
                target_size_and_cutaway.filter(|&(size, _)| storable(size))
            {
                let (world, lot_shape, assets) = session.game.render_parts_mut();
                let thumb =
                    capture_lot_thumbnail(world, lot_shape, assets, normal_size, has_cutaway);
                let stored_thumb = StoredLotThumbnail {
                    normal: to_stored_thumb_surface(&thumb.normal),
                    roofs_off: thumb.roofs_off.as_ref().map(to_stored_thumb_surface),
                };
                // Fenced on the revision the save just committed, so a
                // commit in between (a bulldoze, say) is never undone by a
                // picture of the lot as it was.
                match self.store.save_lot_thumbnail_at_revision_checked(
                    &session.neighborhood_id,
                    session.neighborhood_instance_id,
                    session.neighborhood_revision,
                    session.house,
                    &stored_thumb,
                ) {
                    Ok(Ok(())) => {
                        self.custom_thumbs
                            .insert((session.neighborhood_id.clone(), lot_id), thumb);
                    }
                    Ok(Err(commit_err)) => {
                        session.game.set_note(format!(
                            "Saved lot; map thumbnail was not updated ({commit_err:?})."
                        ));
                    }
                    Err(err) => {
                        session
                            .game
                            .set_note(format!("Saved lot; map thumbnail update warning: {err}"));
                    }
                }
            }
        }
    }

    /// Reloads the currently open lot from its latest REDB manual save (F9),
    /// preferring the primary committed `SAVED_LOTS` record whenever it is
    /// intact (so a newer F5 commit is never shadowed by a stale manual mirror)
    /// and falling back non-destructively to [`SaveManagerDialog`] if either
    /// the manual slot or `SAVED_LOTS` is corrupt.
    ///
    /// *(code)* The original reloads the lot through its lot clear
    /// (0x44279a), which stops each object's sounds (kind 23) and not every
    /// sound, as [`Game::restore`] does: the stop of every sound entering
    /// the lot queued gives way to the lot left's stops
    /// ([`Game::lot_clear_stops`], [`NeighborhoodShell::restored_in_place`]).
    pub fn restore_current_lot(&mut self) -> Result<(), String> {
        let stops = match &self.screen {
            ActiveScreen::Lot(session) => session.game.lot_clear_stops(),
            _ => std::collections::VecDeque::new(),
        };
        let generation = self.lot_generation;
        let queued = self.audio_queue.len();
        let restored = self.reload_current_lot();
        if restored.is_ok() && self.lot_generation != generation {
            self.clear_lot_in_place(queued, stops);
        }
        restored
    }

    /// Whether the last lot change was an F9 restore, whose lot clear
    /// stopped each object's sounds rather than every sound, so the window
    /// sends no `StopAll` for it.
    pub fn restored_in_place(&self) -> bool {
        self.lot_clear_generation == Some(self.lot_generation)
    }

    /// Puts the lot left's stops where entering the lot queued the stop of
    /// every sound, among what the restore queued after the `queued`
    /// inputs before it (an earlier exit's `StopAll` stays).
    fn clear_lot_in_place(
        &mut self,
        queued: usize,
        stops: std::collections::VecDeque<sims_vm::SoundEvent>,
    ) {
        let stops = Input::Events(stops.into_iter().map(crate::sound::event).collect());
        let queued = queued.min(self.audio_queue.len());
        let stop_all = self.audio_queue[queued..].iter().rposition(
            |input| matches!(input, Input::Events(events) if matches!(events.as_slice(), [SoundEvent::StopAll])),
        );
        match stop_all {
            Some(at) => self.audio_queue[queued + at] = stops,
            None => self.audio_queue.insert(queued, stops),
        }
        self.lot_clear_generation = Some(self.lot_generation);
    }

    fn reload_current_lot(&mut self) -> Result<(), String> {
        self.flush_background_saves();
        let (neighborhood_id, house) = match &mut self.screen {
            ActiveScreen::Lot(session) => {
                if session.game.coop_active() {
                    let msg = "Leave the co-op session before restoring a local save.";
                    session.game.set_note(msg);
                    return Err(msg.into());
                }
                if session.active_trip.is_some() {
                    let msg = "Cannot restore directly while visiting a travel destination; return home first.";
                    session.game.set_note(msg);
                    return Err(msg.into());
                }
                // Clear any pending simulator auto-save once F9 restore is accepted
                // so a failed restore never saves the lot after the failure notice closes.
                let _ = session.game.take_auto_save_requested();
                (session.neighborhood_id.clone(), session.house)
            }
            _ => return Err("no lot is currently open".into()),
        };
        let manual_slot = self.store.autosaves().load_save_validated_with_sha256(
            &neighborhood_id,
            house,
            sims_sim::autosave::SaveSlot::Manual,
            validate_save_payload_cached_with_sha256,
        );
        let manual_loaded = match manual_slot {
            Ok(loaded) => Some(loaded),
            Err(sims_sim::autosave::SaveError::Missing { .. }) => None,
            Err(corrupt_err) => {
                let msg = format!(
                    "Manual save could not be loaded ({corrupt_err}). Choose an intact autosave below."
                );
                self.open_save_manager(Some(msg.clone()));
                return Err(msg);
            }
        };
        let saved_lot_bytes = self
            .store
            .load_saved_lot(&neighborhood_id, house)
            .map_err(|e| e.to_string())?;
        if let Some(bytes) = saved_lot_bytes {
            if Saved::decode(&bytes).is_ok() {
                match self.enter_lot(house) {
                    Ok(()) => {
                        if let ActiveScreen::Lot(session) = &mut self.screen {
                            let ticks = session.game.lot().ticks();
                            session
                                .game
                                .set_note(format!("Back to the save after tick {ticks}."));
                        }
                        return Ok(());
                    }
                    Err(err) => {
                        self.open_save_manager(Some(format!(
                            "Saved lot could not be restored ({err}). Choose an intact autosave below."
                        )));
                        return Err(err);
                    }
                }
            } else if let Some(loaded) = manual_loaded {
                // Primary SAVED_LOTS is unreadable, but the validated Manual slot is intact.
                return match self.apply_loaded_save_into_lot(house, &loaded) {
                    Ok(ticks) => {
                        if let ActiveScreen::Lot(session) = &mut self.screen {
                            session
                                .game
                                .set_note(format!("Back to the save after tick {ticks}."));
                        }
                        Ok(())
                    }
                    Err(err) => {
                        self.open_save_manager(Some(format!(
                            "Manual save could not be restored ({err}). Choose an intact autosave below."
                        )));
                        Err(err)
                    }
                };
            } else {
                let msg =
                    "Saved lot is corrupt and no intact manual slot is available. Choose an intact autosave below."
                        .to_owned();
                self.open_save_manager(Some(msg.clone()));
                return Err(msg);
            }
        }
        if let Some(loaded) = manual_loaded {
            return match self.apply_loaded_save_into_lot(house, &loaded) {
                Ok(ticks) => {
                    if let ActiveScreen::Lot(session) = &mut self.screen {
                        session
                            .game
                            .set_note(format!("Back to the save after tick {ticks}."));
                    }
                    Ok(())
                }
                Err(err) => {
                    self.open_save_manager(Some(format!(
                        "Manual save could not be restored ({err}). Choose an intact autosave below."
                    )));
                    Err(err)
                }
            };
        }
        if let ActiveScreen::Lot(session) = &mut self.screen {
            session
                .game
                .set_note("The save was not restored: nothing is saved for this house");
        }
        Err("nothing is saved for this house".into())
    }
}
