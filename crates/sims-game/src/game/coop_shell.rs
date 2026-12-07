//! The co-op lobby and multiplayer live shell (Wave 3).

use super::*;

impl Game {
    // -------------------------------------------------------------------------
    // Co-op Multiplayer Live Shell (Wave 3)
    // -------------------------------------------------------------------------

    /// Whether the Host / Join Co-op Lobby modal dialog is currently open.
    pub fn coop_lobby_open(&self) -> bool {
        self.coop_lobby.is_open()
    }

    /// Opens the Host / Join Co-op Lobby dialog on `tab` (defaulting to Host
    /// if offline/hosting or Join if currently a client).
    pub fn open_coop_lobby(&mut self, tab: Option<LobbyTab>) {
        let _ = self.release_background_captures();
        let target_tab = tab.unwrap_or(if self.coop.is_peer() {
            LobbyTab::Join
        } else {
            LobbyTab::Host
        });
        self.coop_lobby.open(target_tab);
    }

    /// Closes the Host / Join Co-op Lobby dialog.
    pub fn close_coop_lobby(&mut self) {
        self.coop_lobby.close();
    }

    /// Toggles the Host / Join Co-op Lobby dialog (`F6` / `Ctrl+M`).
    pub fn toggle_coop_lobby(&mut self) -> bool {
        if self.coop_lobby.is_open() {
            self.coop_lobby.close();
        } else {
            self.open_coop_lobby(None);
        }
        true
    }

    /// Switches between Host and Join tabs in the open Co-op Lobby dialog.
    pub fn coop_lobby_switch_tab(&mut self) -> bool {
        if !self.coop_lobby.is_open() {
            return false;
        }
        let next = match self.coop_lobby.tab() {
            LobbyTab::Host => LobbyTab::Join,
            LobbyTab::Join => LobbyTab::Host,
        };
        self.coop_lobby.set_tab(next);
        true
    }

    /// Types a character into the Co-op Lobby Join ticket box.
    pub fn coop_lobby_char(&mut self, ch: char) -> bool {
        self.coop_lobby.insert_char(ch)
    }

    /// Pastes text (or system clipboard when `text` is `None`) into the Co-op
    /// Lobby Join ticket box.
    pub fn coop_lobby_paste(&mut self, text: Option<&str>) -> bool {
        match text {
            Some(s) => self.coop_lobby.paste_text(s),
            None => clipboard_paste().is_some_and(|s| self.coop_lobby.paste_text(&s)),
        }
    }

    /// Deletes the last character from the Co-op Lobby Join ticket box.
    pub fn coop_lobby_backspace(&mut self) -> bool {
        self.coop_lobby.backspace()
    }

    /// Switches between the Host and Join tabs in the open Co-op Lobby (`Tab`).
    pub fn coop_lobby_toggle_tab(&mut self) -> bool {
        if !self.coop_lobby.is_open() {
            return false;
        }
        let next = match self.coop_lobby.tab() {
            LobbyTab::Host => LobbyTab::Join,
            LobbyTab::Join => LobbyTab::Host,
        };
        self.coop_lobby.set_tab(next);
        true
    }

    /// Submits the active Co-op Lobby tab (`Enter`).
    pub fn coop_lobby_submit(&mut self) -> Outcome {
        let snap = self.coop_snapshot();
        match self.coop_lobby.submit(&snap) {
            Some(cmd) => self.execute_coop_ui_command(cmd),
            None => Outcome::default(),
        }
    }

    /// Handles `Escape` while the Co-op Lobby dialog is open.
    pub fn coop_lobby_escape(&mut self) -> Outcome {
        let snap = self.coop_snapshot();
        match self.coop_lobby.escape(&snap) {
            Some(cmd) => self.execute_coop_ui_command(cmd),
            None => Outcome::default(),
        }
    }

    /// Whether a co-op session is active or asynchronously starting up.
    pub fn coop_active(&self) -> bool {
        self.coop.is_active_or_starting()
    }

    /// Whether the local player is currently the authoritative co-op Host.
    pub fn coop_is_host(&self) -> bool {
        self.coop.is_host()
    }

    /// Whether the local player is currently a joined/connecting co-op Peer.
    pub fn coop_is_peer(&self) -> bool {
        self.coop.is_peer()
    }

    /// Whether local saves/autosaves must be blocked because this `Game` is
    /// currently connected as a peer OR holds a remote host's restored world
    /// (persists even after disconnect so a host's world never overwrites a
    /// guest's local REDB/standalone save slots).
    pub fn coop_blocks_local_save(&self) -> bool {
        self.coop.is_peer() || self.coop_remote_world
    }

    /// Returns `(host_house, host_family)` if a verified `"SCOP"` v2 snapshot
    /// is parked awaiting guest shell restaging onto the host's matching lot.
    pub fn pending_coop_restage(&self) -> Option<(u32, u32)> {
        self.coop.pending_restage_target()
    }

    /// Detaches and returns the live [`CoopController`] (used when the shell
    /// re-stages a fresh `Game` for a remote host's lot before completing a
    /// parked snapshot restore).
    pub fn take_coop_controller(&mut self) -> CoopController {
        std::mem::take(&mut self.coop)
    }

    /// Installs a transferred [`CoopController`] onto a freshly staged `Game`.
    pub fn install_coop_controller(&mut self, coop: CoopController, mark_remote: bool) {
        self.coop = coop;
        if mark_remote {
            self.coop_remote_world = true;
        }
        if !self.coop.is_active_or_starting() {
            let local_mode = match self.hud.controls.mode {
                Mode::Live => Some(sims_vm::PanelMode::Live),
                Mode::Buy => Some(sims_vm::PanelMode::Buy),
                Mode::Build => Some(sims_vm::PanelMode::Build),
                Mode::Options => None,
            };
            let detached_lot = self.lot.detach_coop_with_local_mode(local_mode).is_some();
            self.finish_coop_teardown(detached_lot, true);
        }
    }

    /// Attempts to complete a parked host-lot snapshot restore onto this
    /// candidate `Game`, preserving the parked snapshot on `OtherHouse` /
    /// `OtherLoad` mismatches so the shell can try fallback local candidates.
    pub fn try_complete_pending_coop_restage(
        &mut self,
    ) -> Result<(), crate::coop::RestageAttemptError> {
        let audio_paused_before = self.audio_paused();
        let (res, detached_lot) = self
            .coop
            .try_complete_pending_restage_tracking_detach(&mut self.lot);
        let note = match res {
            Ok(note) => note,
            Err(err) => {
                if matches!(err, crate::coop::RestageAttemptError::Fatal(_)) || detached_lot {
                    self.finish_coop_teardown(detached_lot, true);
                } else {
                    self.reconcile_offline_blur_fallback();
                }
                return Err(err);
            }
        };
        self.coop_remote_world = true;
        self.sync_after_coop_snapshot_restore(audio_paused_before);
        self.note = Some(note);
        Ok(())
    }

    /// Completes a parked host-lot snapshot restore onto this newly staged
    /// `Game`, verifying the snapshot transactionally BEFORE sending the
    /// completion ACK to the host.
    pub fn complete_pending_coop_restage(&mut self) -> Result<(), String> {
        let audio_paused_before = self.audio_paused();
        let (res, detached_lot) = self
            .coop
            .complete_pending_restage_tracking_detach(&mut self.lot);
        let note = match res {
            Ok(note) => note,
            Err(err) => {
                self.finish_coop_teardown(detached_lot, true);
                return Err(err);
            }
        };
        self.coop_remote_world = true;
        self.sync_after_coop_snapshot_restore(audio_paused_before);
        self.note = Some(note);
        Ok(())
    }

    /// Fails and cleans up a parked host-lot restage with an actionable message.
    pub fn fail_pending_coop_restage(&mut self, reason: String) {
        let detached_lot = self
            .coop
            .fail_pending_restage(&mut self.lot, reason.clone());
        self.finish_coop_teardown(detached_lot, true);
        self.note = Some(reason);
    }

    /// Local assigned [`sims_net::PlayerId`], once hosting or joined.
    pub fn coop_local_player_id(&self) -> Option<NetPlayerId> {
        self.coop.local_player_id()
    }

    /// Currently selected Sim for the local player (their per-player selection
    /// in co-op, or `lot.world().selected()` in single-player).
    pub fn local_selected_sim(&self) -> Option<u16> {
        if self.coop.is_active() {
            self.coop.local_selected_sim()
        } else {
            self.lot.world().selected()
        }
    }

    /// Shareable `simscoop1...` invite ticket when hosting over `iroh`.
    pub fn coop_invite_ticket(&self) -> Option<&str> {
        self.coop.invite_ticket()
    }

    /// Read-only access to the live [`CoopController`].
    pub fn coop_controller(&self) -> &CoopController {
        &self.coop
    }

    /// Sets the local player display name for subsequent co-op sessions.
    pub fn coop_set_player_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        if !name.trim().is_empty() {
            self.coop_player_name = name;
        }
    }

    /// Configures `iroh` binding mode (`P2pDefault` or `Loopback`) for async
    /// co-op startup.
    pub fn coop_set_iroh_config(&mut self, config: IrohConfig) {
        self.coop_iroh_config = config;
    }

    /// Marks whether this lot is an away-from-home travel visit or community
    /// destination edit lot (refused for v1 home-lot co-op).
    pub fn coop_set_travel_blocked(&mut self, blocked: bool) {
        self.coop_travel_blocked = blocked;
    }

    /// Checks v1 home-lot co-op eligibility per `docs/vision.md`:
    /// refuses tutorial lots (`Global 26 != 0`) and away-from-home travel /
    /// community destination lots cleanly with an explicit message.
    pub fn coop_preflight_check(&self) -> Result<(), String> {
        if self.stopped.is_some() {
            return Err("cannot start co-op while the lot is stopped".into());
        }
        if self.lot.world().globals.get(26).copied().unwrap_or(0) != 0 {
            return Err(
                "Tutorial lots are single-player only and cannot be played in co-op mode.".into(),
            );
        }
        if self.coop_travel_blocked || !self.lot.residential() {
            return Err(
                "Co-op multiplayer v1 is only available on home lots (return home from travel first)."
                    .into(),
            );
        }
        Ok(())
    }

    /// Starts hosting a co-op session over real `iroh` asynchronously without
    /// blocking the UI thread.
    pub fn coop_start_host_async(
        &mut self,
        options: Option<CoopStartOptions>,
    ) -> Result<(), String> {
        if let Err(err) = self.coop_preflight_check() {
            self.coop.set_error(err.clone());
            self.note = Some(err.clone());
            return Err(err);
        }
        self.cancel_active_buy_build_tools();
        self.close_menu();
        let opts = options.unwrap_or_else(|| CoopStartOptions {
            player_name: self.coop_player_name.clone(),
            iroh_config: self.coop_iroh_config,
            ..CoopStartOptions::default()
        });
        let install_root = self.hud.install().root.clone();
        self.zoom_global_for_coop();
        if let Err(err) = self.coop.start_host_iroh_async(install_root, opts) {
            self.sync_zoom_global();
            self.coop.set_error(err.clone());
            self.note = Some(err.clone());
            return Err(err);
        }
        self.close_edit_bio_for_coop();
        self.offline_blur_saved_paused = None;
        self.note = Some("Starting co-op host over iroh...".into());
        Ok(())
    }

    /// Validates `ticket` and joins a co-op session over real `iroh`
    /// asynchronously without blocking the UI thread.
    pub fn coop_start_join_async(
        &mut self,
        ticket: String,
        options: Option<CoopStartOptions>,
    ) -> Result<(), String> {
        if let Err(err) = self.coop_preflight_check() {
            self.coop.set_error(err.clone());
            self.note = Some(err.clone());
            return Err(err);
        }
        self.cancel_active_buy_build_tools();
        self.close_menu();
        let opts = options.unwrap_or_else(|| CoopStartOptions {
            player_name: self.coop_player_name.clone(),
            iroh_config: self.coop_iroh_config,
            ..CoopStartOptions::default()
        });
        let install_root = self.hud.install().root.clone();
        self.zoom_global_for_coop();
        if let Err(err) = self.coop.start_join_iroh_async(install_root, ticket, opts) {
            self.sync_zoom_global();
            self.note = Some(err.clone());
            return Err(err);
        }
        self.close_edit_bio_for_coop();
        self.offline_blur_saved_paused = None;
        self.note = Some("Connecting to co-op host...".into());
        Ok(())
    }

    /// Synchronously starts hosting on this lot over `transport`
    /// (`CoopTransport::Memory` or pre-bound `CoopTransport::Iroh`).
    pub fn coop_start_host_with_transport(
        &mut self,
        transport: CoopTransport,
        manifest: ManifestDigest,
        options: CoopStartOptions,
    ) -> Result<(), String> {
        if let Err(err) = self.coop_preflight_check() {
            self.coop.set_error(err.clone());
            self.note = Some(err.clone());
            return Err(err);
        }
        self.cancel_active_buy_build_tools();
        self.close_menu();
        let _ = self.close_budget();
        self.close_edit_bio();
        let install = self.hud.install().clone();
        let frames = self.frames.clone();
        let audio_paused_before = self.audio_paused();
        self.zoom_global_for_coop();
        if let Err(err) = self.coop.start_host_with_transport(
            &mut self.lot,
            &install,
            self.play,
            frames,
            transport,
            manifest,
            options,
        ) {
            self.sync_zoom_global();
            return Err(err);
        }
        self.offline_blur_saved_paused = None;
        self.coop_last_submitted_mode = self.coop.local_player_id().and_then(|pid| {
            self.coop
                .session()
                .and_then(|s| s.players.get(&pid).map(|p| (p.mode, s.current_tick)))
        });
        self.apply_coop_prime_report(audio_paused_before);
        self.sync_coop_hud_mode();
        self.refresh_world();
        Ok(())
    }

    /// Applies the side effects of the prime tick a starting host ran
    /// ([`crate::coop::CoopController::take_prime_report`]), as for any
    /// batch: a non-modal dialog it showed is read from that tick.
    fn apply_coop_prime_report(&mut self, audio_paused_before: bool) {
        if let Some(report) = self.coop.take_prime_report() {
            self.apply_coop_batch_side_effects(&report, audio_paused_before);
        }
    }

    /// Synchronously starts joining a host at `host_addr` over `transport`
    /// (`CoopTransport::Memory` or pre-bound `CoopTransport::Iroh`).
    pub fn coop_start_join_with_transport(
        &mut self,
        transport: CoopTransport,
        host_addr: PeerAddress,
        manifest: ManifestDigest,
        player_name: impl Into<String>,
    ) -> Result<(), String> {
        if let Err(err) = self.coop_preflight_check() {
            self.coop.set_error(err.clone());
            self.note = Some(err.clone());
            return Err(err);
        }
        self.cancel_active_buy_build_tools();
        self.close_menu();
        let _ = self.close_budget();
        self.close_edit_bio();
        self.zoom_global_for_coop();
        if let Err(err) =
            self.coop
                .start_join_with_transport(transport, host_addr, manifest, player_name)
        {
            self.sync_zoom_global();
            return Err(err);
        }
        self.offline_blur_saved_paused = None;
        self.coop_last_submitted_mode = None;
        self.coop_expand_whoosh.clear();
        Ok(())
    }

    /// Submits a raw [`sims_net::Command`] through the active co-op
    /// [`LockstepNode`](sims_net::LockstepNode).
    pub fn coop_submit_command(&mut self, command: NetCommand) -> Result<(), String> {
        let set_mode = match command {
            NetCommand::SetMode { mode } => Some(mode),
            _ => None,
        };
        self.coop.submit_command(command)?;
        if let Some(mode) = set_mode {
            let now_tick = self
                .coop
                .session()
                .map_or(sims_net::Tick(0), |s| s.current_tick);
            self.coop_last_submitted_mode = Some((mode, now_tick));
        }
        Ok(())
    }

    /// Submits a [`sims_net::BuyBuildEdit`] through the active co-op lockstep
    /// session.
    pub fn coop_submit_buy_build(&mut self, edit: BuyBuildEdit) -> Result<(), String> {
        self.coop.submit_command(NetCommand::BuyBuild(edit))
    }

    /// Polls pending async co-op startup and network/snapshot events.
    pub fn coop_poll(&mut self) -> CoopPollOutput {
        self.coop_poll_with_replay(true)
    }

    fn coop_poll_with_replay(&mut self, allow_disconnect_replay: bool) -> CoopPollOutput {
        // Ensure no lingering VM Buy/Build cursors (e.g. Wall Cursor) survive
        // into the moment async startup finishes and attaches co-op to `Lot`.
        if self.coop.is_starting() && (self.wall_cursor.is_some() || self.buy_cursor.is_some()) {
            self.cancel_active_buy_build_tools();
        }
        self.close_budget_for_coop();
        self.close_edit_bio_for_coop();
        self.close_cheat_console_for_coop();
        let install = self.hud.install().clone();
        let frames = self.frames.clone();
        let audio_paused_before = self.audio_paused();
        let was_active = self.coop.is_active();
        let was_engaged = self.coop.is_active_or_starting();
        let out = self
            .coop
            .poll_and_handle(&mut self.lot, &install, self.play, frames);
        if let Some(note) = &out.note {
            self.note = Some(note.clone());
        }
        if self.coop.is_peer() && self.coop.local_player_id().is_some() && self.lot.coop().is_some()
        {
            // Even a tick-0 peer join without a snapshot shares the host's
            // remote lot once attached and must keep local save/travel fences
            // active after disconnecting.
            self.coop_remote_world = true;
        }
        if !was_active && self.coop.is_active() && self.coop.is_host() {
            self.coop_last_submitted_mode = self.coop.local_player_id().and_then(|pid| {
                self.coop
                    .session()
                    .and_then(|s| s.players.get(&pid).map(|p| (p.mode, s.current_tick)))
            });
        }
        if out.joined_no_snapshot
            && let Some(session) = self.coop.session()
        {
            self.hud.controls.options.play.free_will = session.config.free_will;
            if let Some(speed) = pace::shown(self.lot.world()) {
                self.pace.speed = speed;
            }
            self.hud.sync_clock_blink(self.lot.world(), self.clock_us);
            self.blink_dirty = true;
        }
        // An `iroh` host that finished starting ran its prime tick here.
        self.apply_coop_prime_report(audio_paused_before);
        if out.epoch_changed || out.command_dropped {
            // A dropped selection is in no batch to come: a pie waiting to
            // open again for its Sim would wait for ever, and hold back a
            // held Space's repeats.
            self.forget_pie_repress();
            self.coop_last_submitted_mode = None;
            self.coop_expand_whoosh.clear();
            self.submitted_coop_special_panel = None;
            if !out.snapshot_restored && !out.ended {
                self.resync_pending_coop_modals();
            }
        }
        if out.snapshot_restored {
            self.sync_after_coop_snapshot_restore(audio_paused_before);
        } else if self.coop.is_active() {
            let prev_mode = self.hud.controls.mode;
            if self.sync_coop_hud_mode()
                && (prev_mode == Mode::Live) != (self.hud.controls.mode == Mode::Live)
            {
                self.mark_audio_pause_boundary();
            }
        }
        if out.ended || out.detached_lot {
            self.finish_coop_teardown(out.detached_lot, allow_disconnect_replay);
        } else {
            self.reconcile_offline_blur_fallback();
        }
        // A startup that failed or a session that ended hands global 2
        // back to the camera ([`Game::sync_zoom_global`]).
        if was_engaged && !self.coop.is_active_or_starting() {
            self.sync_zoom_global();
        }
        out
    }

    /// Deterministic headless co-op pump step (polls network/snapshots,
    /// optionally schedules one host tick, and steps all ready lockstep
    /// batches). Used by integration tests for both `MemoryMesh` and real
    /// `IrohTransport` loopback.
    pub fn coop_pump(
        &mut self,
        schedule_host_tick: bool,
        flush_peer: bool,
    ) -> Result<CoopPumpStats, String> {
        let mut stats = CoopPumpStats::default();
        let poll = self.coop_poll();
        if poll.snapshot_restored {
            stats.snapshots_restored += 1;
        }
        stats.drift_events += poll.drift_events as u32;

        let flush = self.coop.is_host() || flush_peer;
        loop {
            let audio_paused_before = self.audio_paused();
            let Some(report) = self.coop.step_next_batch(&mut self.lot, flush)? else {
                break;
            };
            stats.batches_applied += 1;
            if report.stepped {
                stats.sim_ticks_stepped += 1;
            }
            self.apply_coop_batch_side_effects(&report, audio_paused_before);
        }

        // For peers, flush any coalesced focus pause/release onto the wire now
        // that all ready batches have updated pause ownership; for hosts, keep
        // it cancellable until `advance_host_tick()` actually schedules a batch.
        if !self.coop.is_host() {
            self.coop.flush_staged_focus_pause()?;
        }

        if schedule_host_tick
            && self.coop.is_host()
            && let Some(sims_net::HostStepResult::Scheduled(_)) = self.coop.advance_host_tick()?
        {
            stats.host_scheduled = true;
        }

        loop {
            let audio_paused_before = self.audio_paused();
            let Some(report) = self.coop.step_next_batch(&mut self.lot, flush)? else {
                break;
            };
            stats.batches_applied += 1;
            if report.stepped {
                stats.sim_ticks_stepped += 1;
            }
            self.apply_coop_batch_side_effects(&report, audio_paused_before);
        }

        let poll2 = self.coop_poll();
        if poll2.snapshot_restored {
            stats.snapshots_restored += 1;
        }
        stats.drift_events += poll2.drift_events as u32;
        self.tick_coop_special_panel_retry();
        Ok(stats)
    }

    /// Bounded retry guard shared by both headless (`coop_pump`) and live
    /// (`advance_coop_while`) co-op loops: if a peer's special-panel answer was
    /// dropped by full host ingress while the same dialog ID remains active,
    /// reopen the modal so the client can retry instead of waiting forever.
    pub(super) fn tick_coop_special_panel_retry(&mut self) -> bool {
        const COOP_SPECIAL_PANEL_RETRY_PUMPS: u32 = 120;
        let Some((submitted_id, ref mut pumps)) = self.submitted_coop_special_panel else {
            return false;
        };
        let still_active = self
            .lot
            .coop()
            .and_then(|c| c.active_special_panel.as_ref().map(|(id, _)| *id))
            == Some(submitted_id);
        if still_active {
            *pumps = pumps.saturating_add(1);
            if *pumps >= COOP_SPECIAL_PANEL_RETRY_PUMPS {
                self.submitted_coop_special_panel = None;
                self.sync_special_panel();
                return true;
            }
        } else {
            self.submitted_coop_special_panel = None;
        }
        false
    }

    /// Unified co-op teardown cleanup shared across explicit leaves,
    /// `SessionEnded` / `JoinRejected` / `SessionClosed` disconnects, and
    /// failed restages so no stale buy preview, overlay button hit-rect,
    /// suppressed special panel, or hidden blocking modal leaks into offline play.
    fn finish_coop_teardown(&mut self, detached_lot: bool, allow_replay: bool) {
        self.coop_buy_preview = None;
        self.coop_overlay_buttons = CoopOverlayButtons::default();
        self.submitted_coop_special_panel = None;
        self.coop_last_submitted_mode = None;
        self.coop_expand_whoosh.clear();
        // Offline again, global 2 follows the camera, before a dialog
        // answered meanwhile is replayed, whichever way the session ended.
        self.sync_zoom_global();
        // So are the lot's view rotation and centre pick, which co-op left
        // alone ([`Game::sync_view`]): the Wall tool's snap, press and plan
        // read the rotation offline ([`Game::wall_snap_rotation`]), and a
        // placement starts from the centre pick, before the camera next
        // moves.
        if !self.coop.is_active_or_starting() {
            self.sync_view();
        }
        if detached_lot {
            self.sync_hud_mode_after_coop_disconnect_with_replay(allow_replay);
        }
        self.resync_pending_coop_modals();
        self.reconcile_offline_blur_fallback();
    }

    /// Re-opens any still-pending blocking VM dialog or special panel if its
    /// local UI widget was hidden optimistically while awaiting a co-op command
    /// that was dropped or invalidated by failover/disconnect.
    fn resync_pending_coop_modals(&mut self) {
        if let Some(asking) = self.lot.asking()
            && !self.hud.has_modal_vm_dialog()
        {
            self.hud.read_dialog(&asking.world, &self.assets);
            self.blink_dirty = true;
        }
        if self.lot.asking_special_panel().is_some() {
            self.sync_special_panel();
            self.blink_dirty = true;
        }
    }

    /// Gracefully leaves any active co-op session, detaching `Lot::coop` and
    /// closing any `iroh` endpoint and background Tokio runtime cleanly.
    pub fn leave_coop(&mut self) {
        let was_remote = self.coop_remote_world;
        let detached_lot = self.coop.leave_and_shutdown(&mut self.lot);
        self.finish_coop_teardown(detached_lot, true);
        self.note = Some(if was_remote {
            "Disconnected from co-op session (read-only remote lot; return to Neighborhood for local saves)."
                .into()
        } else {
            "Disconnected from co-op session.".into()
        });
    }

    /// Non-blocking interactive Leave/Cancel for UI buttons so endpoint drain
    /// and runtime shutdown never stall the `winit` UI thread.
    pub fn leave_coop_nonblocking(&mut self) {
        let was_remote = self.coop_remote_world;
        let detached_lot = self.coop.leave_nonblocking(&mut self.lot);
        self.finish_coop_teardown(detached_lot, true);
        self.note = Some(if was_remote {
            "Disconnected from co-op session (read-only remote lot; return to Neighborhood for local saves)."
                .into()
        } else {
            "Disconnected from co-op session.".into()
        });
    }

    /// Applies an offline focus pause if an unfocused co-op startup failed/was
    /// cancelled or an unfocused co-op session exited back to offline Live mode
    /// with **Sim In Background** off, saving the prior offline pause state so
    /// [`crate::sound::Feed::set_focused`] restores it on refocus. Like
    /// [`Self::set_paused_for_focus`], nothing pauses while the travel
    /// picture is up (0x46d813), and nothing is deferred.
    pub(crate) fn reconcile_offline_blur_fallback(&mut self) {
        if !self.coop.take_pending_offline_focus_pause() {
            return;
        }
        if self.coop.is_active_or_starting()
            || self.mode() != Mode::Live
            || self.options().play.sim_in_background
            || self.travel_splash.is_some()
        {
            return;
        }
        if self.offline_blur_saved_paused.is_some() {
            return;
        }
        let saved_paused = self.paused();
        if self.lot.pause().is_ok() {
            // The window is already unfocused (`Input::Active(false)` was sent
            // on blur), so discard refresh sounds instead of queuing them past
            // a later refocus (`Active(true)`).
            let _ = self.refresh_visible_people_for_view_returning_sounds();
            self.mark_audio_pause_boundary();
            if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
                self.blink_dirty = true;
            }
            self.offline_blur_saved_paused = Some(saved_paused);
        } else if self.lot.has_answered_dialog()
            || self.lot.asking().is_some()
            || self.lot.asking_special_panel().is_some()
        {
            self.coop.arm_pending_offline_focus_pause();
        }
    }

    /// Takes any saved prior pause state recorded by
    /// [`Self::reconcile_offline_blur_fallback`] for [`crate::sound::Feed`].
    pub(crate) fn take_offline_blur_saved_paused(&mut self) -> Option<bool> {
        self.offline_blur_saved_paused.take()
    }

    /// Clears any pending or saved offline blur fallback state (e.g. on a new
    /// focus transition).
    pub(crate) fn clear_offline_blur_fallback(&mut self) {
        let _ = self.coop.take_pending_offline_focus_pause();
        self.offline_blur_saved_paused = None;
    }

    /// Realigns the offline HUD mode with the detached VM's actual panel mode
    /// after co-op teardown (for example, when a locally clicked Buy/Build
    /// switch had not yet committed before `SessionClosed` or `leave_coop`).
    /// Also replays any already-answered co-op blocking dialog tick that was
    /// held behind a pause (once no modal reader covers it) so disconnecting
    /// in Options never strands the lot with `Lot::ready() == Err(Asking)`.
    pub(super) fn sync_hud_mode_after_coop_disconnect(&mut self) {
        self.sync_hud_mode_after_coop_disconnect_with_replay(true);
    }

    fn sync_hud_mode_after_coop_disconnect_with_replay(&mut self, allow_replay: bool) {
        if allow_replay
            && self.lot.has_answered_dialog()
            && !self.hud.has_ui_dialog()
            && !self.modal_reader_open()
            && !self.shell_modal
        {
            let _ = self.run(1);
        }
        let vm_mode = match self.lot.effective_offline_mode() {
            sims_vm::PanelMode::Live | sims_vm::PanelMode::Camera => Mode::Live,
            sims_vm::PanelMode::Buy => Mode::Buy,
            sims_vm::PanelMode::Build => Mode::Build,
            sims_vm::PanelMode::Options => Mode::Options,
        };
        let prev_mode = self.hud.controls.mode;
        if prev_mode == vm_mode || (prev_mode == Mode::Options && vm_mode == Mode::Live) {
            return;
        }
        self.buy_cursor = None;
        self.buy_dragging = None;
        self.buy_grab_offset = [0, 0];
        self.buy_commit_on_release = false;
        self.buy_in_house = false;
        self.buy_selected = None;
        self.wall_cursor = None;
        self.build_drag = None;
        self.build_preview_shape = None;
        self.terrain_hover_overlay = None;
        self.water_hover_overlay = None;
        self.hud.buy_state.reset();
        self.buy_popup_up = false;
        self.hud.build_state.reset();
        self.hud.controls.mode = vm_mode;
        let was_expanded = self.hud.controls.expanded;
        let next_expanded = if vm_mode == Mode::Live {
            self.live_panel_expanded
        } else {
            true
        };
        self.hud.controls.expanded = next_expanded;
        if was_expanded != next_expanded {
            self.sync_view_centre();
        }
        if (prev_mode == Mode::Live) != (vm_mode == Mode::Live) {
            self.mark_audio_pause_boundary();
        }
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
            self.blink_dirty = true;
        }
        self.refresh_world();
        self.hud.relayout_panel(
            self.view.size,
            self.lot.world(),
            self.lot.residential(),
            self.lot.lot_zoning(),
            self.lot_visibility(),
            &self.assets,
            None,
        );
        if vm_mode == Mode::Buy {
            self.layout_buy();
        } else if vm_mode == Mode::Build {
            self.sync_build_roof_ui();
            self.layout_build();
        }
    }

    /// Builds a read-only [`CoopSnapshot`] for the Co-op Lobby & HUD Overlay.
    pub fn coop_snapshot(&self) -> CoopSnapshot {
        let lot = &self.lot;
        let hud = &self.hud;
        self.coop.ui_snapshot(lot, |sim_id| {
            let obj = lot.world().objects.get(&sim_id)?;
            lot.character_names()
                .get(&obj.guid)
                .cloned()
                .or_else(|| hud.name(obj.guid).map(str::to_owned))
                .or_else(|| Some(format!("Sim #{sim_id}")))
        })
    }

    pub(super) fn execute_coop_ui_command(&mut self, cmd: CoopCommand) -> Outcome {
        self.hud.play(crate::hud::CLICK);
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        match cmd {
            CoopCommand::StartHosting => {
                let _ = self.coop_start_host_async(None);
            }
            CoopCommand::Disconnect | CoopCommand::CancelConnect => {
                self.leave_coop_nonblocking();
            }
            CoopCommand::CopyInviteTicket(ticket) => match clipboard_copy(&ticket) {
                Ok(()) => {
                    self.note = Some("Invite ticket copied to clipboard.".into());
                }
                Err(err) => {
                    self.note = Some(format!("Could not copy invite ticket: {err}"));
                }
            },
            CoopCommand::SetHostOnlyTimeControl(locked) => {
                if let Err(err) = self
                    .coop
                    .submit_command(NetCommand::SetHostSpeedLock { locked })
                {
                    self.note = Some(format!("Could not toggle host time lock: {err}"));
                }
            }
            CoopCommand::JoinSession { ticket } => {
                let _ = self.coop_start_join_async(ticket, None);
            }
            CoopCommand::CloseDialog => {
                self.coop_lobby.close();
            }
        }
        Outcome::redraw()
    }

    pub(super) fn execute_coop_overlay_action(&mut self, action: CoopOverlayAction) -> Outcome {
        match action {
            CoopOverlayAction::OpenLobby => {
                self.open_coop_lobby(None);
            }
            CoopOverlayAction::CopyTicket => {
                if let Some(ticket) = self.coop.invite_ticket().map(str::to_owned) {
                    match clipboard_copy(&ticket) {
                        Ok(()) => {
                            self.coop_overlay_buttons.copied_flash = true;
                            self.note = Some("Invite ticket copied to clipboard.".into());
                        }
                        Err(err) => {
                            self.note = Some(format!("Could not copy invite ticket: {err}"));
                        }
                    }
                }
            }
            CoopOverlayAction::Leave => {
                self.leave_coop_nonblocking();
            }
        }
        Outcome::redraw()
    }

    pub(super) fn advance_coop_while(
        &mut self,
        clock_elapsed_us: u64,
        step_elapsed_us: u64,
        mut keep_going: impl FnMut(u32) -> bool,
    ) -> (u32, bool) {
        let toast_expired = self
            .coop
            .tick_toasts((clock_elapsed_us / 1_000).min(u64::from(u32::MAX)) as u32);
        if toast_expired {
            self.blink_dirty = true;
        }
        let poll = self.coop_poll_with_replay(false);
        if poll.redraw {
            self.blink_dirty = true;
        }
        if !self.coop.is_active() {
            if poll.detached_lot
                && self.lot.has_answered_dialog()
                && !self.hud.has_ui_dialog()
                && !self.modal_reader_open()
                && !self.shell_modal
                && self.trip_request().is_none()
            {
                if !keep_going(0) {
                    self.pace.restart();
                    return (0, true);
                }
                let ran = self.run(1);
                self.pace.restart();
                if ran > 0 {
                    self.sync_hud_mode_after_coop_disconnect_with_replay(false);
                    self.reconcile_offline_blur_fallback();
                }
                return (ran, false);
            }
            return (0, false);
        }

        let is_host = self.coop.is_host();
        if is_host {
            self.coop.accumulate_host_elapsed(step_elapsed_us, 8);
        }

        let mut ran = 0u32;
        let mut capped = false;
        let mut any_batch = false;

        // Interleave host tick scheduling and stepping 1-for-1 inside the budget
        // loop so the host never yields with scheduled-but-unapplied batches
        // that would create a tick gap for a mid-game joiner.
        let selected_override = self.panel_selected_override();
        let clock_us = self.clock_us;
        while self.stopped.is_none() {
            if !keep_going(ran) {
                capped = true;
                break;
            }
            self.sync_do_modal();
            let audio_paused_before = self.audio_paused();
            let hud = &mut self.hud;
            match self
                .coop
                .step_next_batch_with(&mut self.lot, is_host, |lot| {
                    if clock_us > 0 {
                        hud.prepare_needs_trend_pass(
                            lot.world(),
                            lot.residential(),
                            selected_override,
                        );
                    }
                }) {
                Ok(Some(report)) => {
                    any_batch = true;
                    if report.stepped {
                        ran += 1;
                    }
                    self.apply_coop_batch_side_effects(&report, audio_paused_before);
                    continue;
                }
                Ok(None) => {}
                Err(err) => {
                    self.note = Some(err);
                    break;
                }
            }
            if is_host {
                // `schedule_one_host_tick_if_due` flushes any staged focus
                // pause/release only once a host batch is actually due and can
                // stamp it, keeping rapid toggles cancellable across wakeups.
                match self.coop.schedule_one_host_tick_if_due() {
                    Ok(true) => {
                        let audio_paused_before = self.audio_paused();
                        let hud = &mut self.hud;
                        match self.coop.step_next_batch_with(&mut self.lot, true, |lot| {
                            if clock_us > 0 {
                                hud.prepare_needs_trend_pass(
                                    lot.world(),
                                    lot.residential(),
                                    selected_override,
                                );
                            }
                        }) {
                            Ok(Some(report)) => {
                                any_batch = true;
                                if report.stepped {
                                    ran += 1;
                                }
                                self.apply_coop_batch_side_effects(&report, audio_paused_before);
                                continue;
                            }
                            Ok(None) => break,
                            Err(err) => {
                                self.note = Some(err);
                                break;
                            }
                        }
                    }
                    Ok(false) => break,
                    Err(err) => {
                        self.note = Some(err);
                        break;
                    }
                }
            } else {
                // All received batches are applied: flush any staged peer focus
                // pause/release onto the wire.
                if let Err(err) = self.coop.flush_staged_focus_pause() {
                    self.note = Some(err);
                }
                break;
            }
        }

        if self.tick_coop_special_panel_retry() {
            self.blink_dirty = true;
        }
        if any_batch || poll.snapshot_restored {
            self.dirty = true;
            self.blink_dirty = true;
            if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
                self.blink_dirty = true;
            }
        }
        (ran, capped)
    }

    pub(super) fn apply_coop_batch_side_effects(
        &mut self,
        report: &sims_vm::coop::CoopBatchReport,
        audio_paused_before: bool,
    ) {
        // A non-modal answer applied closes its widget on every peer, as
        // `0x4370be` destroys it: the text read for it goes, so the
        // caller's next identical prompt starts fresh.
        let mut answered_non_modal = false;
        let mut answered_modal = false;
        for (stamped, status) in &report.command_results {
            match (&stamped.command, status) {
                (
                    NetCommand::AnswerNonModalDialog {
                        caller, operands, ..
                    }
                    | NetCommand::AnswerNonModalPrompt {
                        caller, operands, ..
                    },
                    sims_vm::coop::CoopCommandStatus::Applied,
                ) => {
                    self.hud.close_non_modal((*caller, *operands));
                    answered_non_modal = true;
                }
                (
                    NetCommand::SetFreeWill { enabled },
                    sims_vm::coop::CoopCommandStatus::Applied,
                ) => {
                    self.hud.controls.options.play.free_will = *enabled;
                }
                (_, sims_vm::coop::CoopCommandStatus::DialogAnswered { .. }) => {
                    answered_modal = true;
                }
                _ => {}
            }
        }
        if answered_modal {
            // A blocking dialog answered, by any player or the host's
            // timer, closes its widget and its timer on every peer, so the
            // caller's next identical prompt is a new widget with the
            // whole 40 s, as after a press (`0x523825`).
            self.hud.clear_vm_dialog();
        }
        // Compute the post-batch audio pause state using the authoritative
        // post-batch HUD mode so a `Buy/Build -> Live` commit that unpauses the
        // session records `Unpause` BEFORE this batch's running-tick sounds,
        // and a `Live -> Buy/Build` commit records `Pause` AFTER them.
        let audio_paused_after = self.paused()
            || self.coop_target_hud_mode() != Mode::Live
            || self.coop.session().is_some_and(|s| s.is_paused());
        // If this batch resumed from a paused state, emit the `Unpause`
        // transition BEFORE keeping this batch's running-tick sounds so a later
        // pause in the same catch-up pass delivers `Unpause -> sounds -> Pause`
        // rather than sending running sounds to a still-paused mixer.
        if audio_paused_before && !audio_paused_after {
            self.record_coop_audio_pause_transition(false);
        }
        // Each deletion a command or a mode change made (a sale) is a
        // `0x87` the interface takes as one the step made (`0x4f665a`).
        self.deliver_lot_removals();
        if report.command_masks_rebuilt != 0 {
            self.view.masks_rebuilt(report.command_masks_rebuilt);
        }
        if !report.command_sounds.is_empty() {
            self.keep_sounds(report.command_sounds.clone());
        }
        // L2/L4 for this player's own picks, after the sounds the picks'
        // trees made and before the tick's.
        self.sound_local_coop_picks(report);
        if !report.command_ui_effects.is_empty() {
            self.keep_ui_effects(report.command_ui_effects.clone());
        }
        if !report.command_non_modal_shown.is_empty() {
            self.hud.read_non_modal_shown(
                self.lot.world(),
                &self.assets,
                &report.command_non_modal_shown,
            );
        }
        if let Some(update) = &report.update {
            let at = self.lot.ticks();
            for line in in_order(at, &update.errors, &update.frame_errors) {
                self.errors.push(at, line);
            }
            self.view.masks_rebuilt(update.masks_rebuilt);
            self.keep_sounds(update.sounds.clone());
            self.keep_ui_effects(update.ui_effects.clone());
            if !update.non_modal_shown.is_empty() {
                // As outside co-op: read each shown record from the tick
                // that showed it, and start its timer over.
                self.hud.read_non_modal_shown(
                    self.lot.world(),
                    &self.assets,
                    &update.non_modal_shown,
                );
            }
        }
        // If this batch transitioned the session into a paused state (focus
        // pause, manual pause, remote Buy/Build, or blocking dialog), record
        // the ordered `Pause(true)` edge after any sounds already queued so a
        // subsequent resume in the same catch-up pass preserves both `Pause`
        // (clearing ducking and stopping day/night loops) and `Unpause`.
        if audio_paused_after && !audio_paused_before {
            self.record_coop_audio_pause_transition(true);
        }
        if (answered_non_modal || (answered_modal && report.stepped)) && self.lot.asking().is_none()
        {
            // The next dialog shown takes its place (and its timer) now,
            // not at the next frame drawn.
            self.hud.read_shown_dialogs(self.lot.world(), &self.assets);
        }
        if report.opened_dialog.is_some() {
            self.hud.clear_vm_dialog();
            // The widget, and so its 40 s timer (`0x436c89`), is made now,
            // as outside co-op, not at the next frame drawn: the host's
            // timer runs whether or not it draws.
            if let Some(asking) = self.lot.asking() {
                self.hud.read_dialog(&asking.world, &self.assets);
            }
        }
        if report.opened_special_panel.is_some() {
            self.submitted_coop_special_panel = None;
            self.close_special_panel_ui();
            self.sync_special_panel();
        }
        let mut visual_changed = report.stepped
            || report.opened_dialog.is_some()
            || report.opened_special_panel.is_some();
        for (stamped, status) in &report.command_results {
            let is_local = Some(stamped.issuer) == self.coop.local_player_id();
            match status {
                sims_vm::coop::CoopCommandStatus::BuyBuildApplied
                | sims_vm::coop::CoopCommandStatus::QueuedInteraction { .. }
                | sims_vm::coop::CoopCommandStatus::CancelledInteraction { .. }
                | sims_vm::coop::CoopCommandStatus::DialogAnswered { .. }
                | sims_vm::coop::CoopCommandStatus::Applied => {
                    visual_changed = true;
                }
                sims_vm::coop::CoopCommandStatus::Refused(reason) if is_local => {
                    self.submitted_coop_special_panel = None;
                    visual_changed = true;
                    self.note = Some(format!("Co-op command refused: {reason}"));
                }
                sims_vm::coop::CoopCommandStatus::RejectedBySession(reason) if is_local => {
                    self.submitted_coop_special_panel = None;
                    visual_changed = true;
                    self.note = Some(format!("Co-op command rejected: {reason:?}"));
                }
                _ => {}
            }
        }
        if visual_changed {
            self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
            if self.lot.asking_special_panel().is_none() {
                self.submitted_coop_special_panel = None;
                self.close_special_panel_ui();
            } else {
                self.sync_special_panel();
            }
            self.hud.sync_character_names(self.lot.character_names());
            let world = self.lot.world();
            self.people.refresh(world);
            if let Ok(shape) = sims_render::Lot::from_world(world) {
                self.set_lot_shape(shape.with_floor_rotation(self.lot.floor_rotation()));
            }
        }
        let prev_mode = self.hud.controls.mode;
        let mode_changed = self.sync_coop_hud_mode();
        if mode_changed
            && (prev_mode == Mode::Live) != (self.hud.controls.mode == Mode::Live)
            && audio_paused_before == audio_paused_after
        {
            self.mark_audio_pause_boundary();
        }
        if visual_changed && !mode_changed {
            if self.hud.controls.mode == Mode::Buy {
                self.layout_buy();
            } else if self.hud.controls.mode == Mode::Build {
                self.layout_build();
            }
        }
        if report.stepped && self.coop.is_host() {
            self.commit_tick_outfits();
        }
        self.resolve_pie_repress(report);
        self.resolve_space_centre(report);
    }

    pub(super) fn sync_after_coop_snapshot_restore(&mut self, audio_paused_before: bool) {
        self.forget_pie_repress();
        // The host's queue replaces this one: its icons are made anew, and
        // an action ID this world used must not keep its old label.
        self.hud.forget_queue_tooltips();
        let _ = self.close_budget();
        self.close_edit_bio();
        self.forget_event_icon();
        let _ = self.lot.take_auto_save_requested();
        self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
        if self.coop.is_peer() {
            self.coop_remote_world = true;
        }
        self.stopped = None;
        self.errors = Errors::default();
        self.buy_cursor = None;
        self.coop_buy_preview = None;
        self.buy_selected = None;
        self.buy_dragging = None;
        self.buy_commit_on_release = false;
        self.wall_cursor = None;
        self.build_drag = None;
        self.build_preview_shape = None;
        self.terrain_hover_overlay = None;
        self.water_hover_overlay = None;
        self.hud.buy_state.selected = None;
        self.buy_popup_up = false;
        self.close_menu();
        self.reached = None;
        self.listed = None;
        self.highlighted = None;
        self.camera_dragging = false;
        self.submitted_coop_special_panel = None;
        self.coop_last_submitted_mode = None;
        self.coop_expand_whoosh.clear();
        self.close_special_panel_ui();
        self.pending_travel_lot = None;
        self.travel_splash = None;
        self.travel_splash_art = None;
        // The snapshot's objects replace ours, so an id may now be someone
        // else: the follow ends, as a load ends it (`0x5880c9`).
        self.set_followed(None);
        self.hud.cancel_portrait_tip();
        self.hud.clear_vm_dialog();
        // A snapshot is a house load (signal 0xf6): `0x4ffd1d` empties the
        // icon's remembered rect, after the cleared dialog kept its rect.
        self.hud.forget_dialog_anchor();
        self.hud.forget_non_modal_text();
        // The boxes/headlines over people and the live panel's need histories/bars
        // are transient HUD presentation state tied to the replaced world (not
        // persisted in co-op snapshots); a fresh Set Balloon/Headline recreates
        // any active headline cleanly without affecting simulation determinism.
        self.hud.clear_overheads();
        self.hud.clear_needs_trend();
        self.hud.sync_character_names(self.lot.character_names());
        self.edit_mode = self.lot.world().globals.get(32).copied().unwrap_or(0) == 1;
        if let Some(session) = self.coop.session() {
            self.hud.controls.options.play.free_will = session.config.free_will;
        }
        if let Some(speed) = pace::shown(self.lot.world()) {
            self.pace.speed = speed;
        }
        self.hud
            .set_idle_speed(self.lot.world().return_speed() >= 0);
        self.hud.sync_clock_blink(self.lot.world(), self.clock_us);
        // The dialog the restored lot shows gets its widget, and so its
        // 40 s timer, now, as when it opens: no dialog-open report comes
        // for one already open, and a peer promoted to host before it
        // draws must still answer it when the timer runs out. Its text is
        // read from the restored world, with the restored names.
        match self.lot.asking() {
            Some(asking) => self.hud.read_dialog(&asking.world, &self.assets),
            None => self.hud.read_shown_dialogs(self.lot.world(), &self.assets),
        }
        self.sync_special_panel();
        // The restored world's people are models built anew.
        self.people.models_rebuilt();
        self.people.refresh(self.lot.world());
        if let Ok(shape) = sims_render::Lot::from_world(self.lot.world()) {
            self.set_lot_shape(shape.with_floor_rotation(self.lot.floor_rotation()));
        }
        self.drop_to_ground_floor();
        self.clear_lot_cache();
        if !self.sync_coop_hud_mode() {
            self.hud.relayout_panel(
                self.view.size,
                self.lot.world(),
                self.lot.residential(),
                self.lot.lot_zoning(),
                self.lot_visibility(),
                &self.assets,
                None,
            );
            if self.hud.controls.mode == Mode::Buy {
                self.layout_buy();
            } else if self.hud.controls.mode == Mode::Build {
                self.sync_build_roof_ui();
                self.layout_build();
            }
        }
        if audio_paused_before && !self.audio_paused() {
            self.record_coop_audio_pause_transition(false);
        } else if !audio_paused_before && self.audio_paused() {
            self.record_coop_audio_pause_transition(true);
        } else if self.audio_paused() && !self.sounds.is_empty() {
            self.mark_audio_pause_boundary();
        }
        self.restore_generation = self.restore_generation.wrapping_add(1);
        self.blink_dirty = true;
    }

    /// Submits `NetCommand::SetMode { mode: net_mode }` on a same-mode panel or
    /// Buy-sort press only when the most recently submitted local mode for the
    /// current lockstep tick differs (or is unknown after a snapshot restore),
    /// so repeated F1/F2/F3 taps in place within a tick never fill the command
    /// queue while genuine reversals and next-tick retries after a dropped peer
    /// reversal always submit and surface any queue-full error via `self.note`.
    pub(super) fn submit_coop_same_mode_if_needed(&mut self, net_mode: NetPlayerMode) {
        if !self.coop.is_active() || self.coop.local_player_id().is_none() {
            return;
        }
        let now_tick = self
            .coop
            .session()
            .map_or(sims_net::Tick(0), |s| s.current_tick);
        if self.coop_last_submitted_mode == Some((net_mode, now_tick)) {
            return;
        }
        match self
            .coop
            .submit_command(NetCommand::SetMode { mode: net_mode })
        {
            Ok(()) => self.coop_last_submitted_mode = Some((net_mode, now_tick)),
            Err(e) => self.note = Some(format!("The mode was not changed: {e}")),
        }
    }

    /// Authoritative co-op HUD mode for the local player (`Live`, `Buy`, or
    /// `Build`), falling back to `Mode::Live` if the authoritative mode is
    /// currently disabled on this lot (for example during an active emergency).
    pub(super) fn coop_authoritative_hud_mode(&self) -> Option<Mode> {
        let auth_mode = self
            .coop
            .local_player_id()
            .and_then(|pid| self.coop.session().and_then(|s| s.players.get(&pid)))
            .map(|p| match p.mode {
                sims_net::PlayerMode::Live => Mode::Live,
                sims_net::PlayerMode::Buy => Mode::Buy,
                sims_net::PlayerMode::Build => Mode::Build,
            })?;
        if self.mode_enabled(auth_mode) {
            Some(auth_mode)
        } else if self.mode_enabled(Mode::Live) {
            Some(Mode::Live)
        } else {
            None
        }
    }

    fn coop_target_hud_mode(&self) -> Mode {
        if !self.coop.is_active() {
            return self.hud.controls.mode;
        }
        if self.hud.controls.mode != Mode::Options {
            self.coop_authoritative_hud_mode()
                .unwrap_or(self.hud.controls.mode)
        } else if !self.mode_enabled(self.hud.controls.mode) && self.mode_enabled(Mode::Live) {
            Mode::Live
        } else {
            Mode::Options
        }
    }

    /// Reconciles the local HUD mode with the authoritative co-op session mode
    /// whenever the local player is not viewing the local-only Options strip
    /// (`Mode::Options`).
    pub(super) fn sync_coop_hud_mode(&mut self) -> bool {
        if !self.coop.is_active() {
            return false;
        }
        let next_mode = self.coop_target_hud_mode();
        self.set_coop_resynced_hud_mode(next_mode)
    }

    /// Switches the local HUD mode to match the authoritative co-op session
    /// mode (on batch application, emergency fallback, snapshot restore, or
    /// exiting the local Options strip), preserving and restoring the Live
    /// panel's collapsed/expanded state just like [`Game::set_mode`].
    pub(super) fn set_coop_resynced_hud_mode(&mut self, next_mode: Mode) -> bool {
        if self.hud.controls.mode == next_mode {
            return false;
        }
        let expand_whoosh = std::mem::take(&mut self.coop_expand_whoosh);
        self.hud.close_camera_strip();
        self.buy_cursor = None;
        self.coop_buy_preview = None;
        self.buy_dragging = None;
        self.buy_grab_offset = [0, 0];
        self.buy_commit_on_release = false;
        self.buy_in_house = false;
        self.buy_selected = None;
        self.wall_cursor = None;
        self.build_drag = None;
        self.build_preview_shape = None;
        self.terrain_hover_overlay = None;
        self.water_hover_overlay = None;
        self.hud.buy_state.selected = None;
        self.close_menu();
        self.reached = None;
        self.listed = None;
        self.highlighted = None;
        if self.hud.controls.mode == Mode::Live && next_mode != Mode::Live {
            self.live_panel_expanded = self.hud.controls.expanded;
        }
        let was_expanded = self.hud.controls.expanded;
        let next_expanded = if next_mode == Mode::Live {
            self.live_panel_expanded
        } else {
            true
        };
        self.hud.controls.mode = next_mode;
        self.hud.controls.expanded = next_expanded;
        if was_expanded != next_expanded {
            self.sync_view_centre();
        }
        self.hud.controls.help = None;
        self.hud.controls.options.help = None;
        self.hud.buy_state.reset();
        self.buy_popup_up = false;
        self.hud.build_state.reset();
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
            self.blink_dirty = true;
        }
        self.hud.relayout_panel(
            self.view.size,
            self.lot.world(),
            self.lot.residential(),
            self.lot.lot_zoning(),
            self.lot_visibility(),
            &self.assets,
            None,
        );
        if next_mode == Mode::Buy {
            self.layout_buy();
        } else if next_mode == Mode::Build {
            self.sync_build_roof_ui();
            self.layout_build();
        }
        // The local press that asked for this mode expanded a collapsed
        // panel with a whoosh (`0x4cfc75(0, 0)`); in co-op the panel
        // expands only now, as the session takes the mode, so the whoosh
        // plays now. A mode the local player did not press for (a restore,
        // a fallback) stays silent.
        if expand_whoosh.contains(&next_mode) && !was_expanded && next_expanded {
            self.hud.play(crate::hud::WHOOSH);
            self.flush_hud_sounds();
        }
        self.blink_dirty = true;
        true
    }

    /// Presentation-only Hand Tool pickup preview for Buy/Build modes in co-op
    /// (never calls `Lot::buy_pick_up`, keeping the shared world immutable until
    /// `BuyBuildEdit::MoveObject` / `SellObject` commits via lockstep).
    pub(super) fn coop_pick_up_preview(&mut self, target: u16, point: [i32; 2]) -> Outcome {
        // The same CanPickUp test as a local pickup (`0x435315`); it only
        // reads the shared world.
        if let Some(obj) = self.lot.world().objects.get(&target)
            && obj.person.is_none()
            && matches!(self.lot.can_pick_up(target), Ok(true))
        {
            self.coop_buy_preview = Some(CoopBuyPreview {
                guid: obj.guid,
                existing_object_id: Some(target),
                position: obj.position,
                facing: obj.data.get(1).copied().unwrap_or(0).rem_euclid(8),
            });
            self.buy_in_house = true;
            self.buy_dragging = Some(point);
            self.buy_commit_on_release = false;
            self.pointer = Some(point);
            if self.hud.controls.mode == Mode::Build {
                self.layout_build();
            } else {
                self.layout_buy();
            }
            self.hud.play("UI_object_move");
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return Outcome::redraw();
        }
        // A refused pickup is silent (`0x435315`, `0x4863ba(code, -1)`).
        Outcome::redraw()
    }

    /// The placement the co-op Buy marker stands for, if one is up: the
    /// object (its GUID, and the lot object for a move), where it would go
    /// (`[x, y, level]` in fine coordinates) and its facing, as a commit
    /// would send them. Read only.
    ///
    /// Public for the integration tests, which find the point of the view
    /// over a tile with it.
    #[doc(hidden)]
    pub fn coop_buy_marker(&self) -> Option<(u32, Option<u16>, [i32; 3], i16)> {
        self.coop_buy_preview
            .as_ref()
            .map(|p| (p.guid, p.existing_object_id, p.position, p.facing))
    }

    pub(super) fn hover_buy_coop(&mut self, point: [i32; 2]) -> bool {
        let at = [point[0] - pick::ORIGIN_COLUMN, point[1]];
        let fine = sims_render::unproject_terrain(&self.lot_shape, &self.view.camera, at)
            .unwrap_or_else(|| self.view.camera.unproject_fine(at));
        let snapped = [
            (fine[0] & !15) + 8,
            (fine[1] & !15) + 8,
            self.view.camera.level,
        ];
        if let Some(preview) = self.coop_buy_preview.as_mut()
            && let Some(anchor) = self.buy_dragging
        {
            let dx = point[0] - anchor[0];
            let dy = point[1] - anchor[1];
            if dx * dx + dy * dy > 36 {
                let quad = if dy < 0 {
                    if dx < 0 { 6 } else { 4 }
                } else if dx < 0 {
                    0
                } else {
                    2
                };
                let desired = (quad - 2 * i16::from(self.view.camera.rotation & 3)).rem_euclid(8);
                let turned = preview.facing != desired;
                preview.facing = desired;
                self.buy_facing = Some(desired);
                // B1 (`0x485dd7`), as the local drag plays it.
                if turned {
                    self.play_limited(
                        super::tool_sounds::Tool::Move,
                        super::tool_sounds::Limited::Rotate,
                    );
                    self.flush_hud_sounds();
                }
                return true;
            }
        }
        self.place_coop_buy_preview(snapped)
    }

    /// Puts the co-op Buy marker on the tile `snapped` (a new catalog
    /// object's marker, where none is up yet), turned as the peers will
    /// place it there ([`Game::coop_buy_settled_facing`]): a wall-mounted
    /// object turns away from the wall it reaches, as a local
    /// [`Lot::buy_move`] turns it. Only a move to another tile turns it, so a
    /// turn the player drags in on this tile stands. Whether a marker is up.
    fn place_coop_buy_preview(&mut self, snapped: [i32; 3]) -> bool {
        if let Some(preview) = self.coop_buy_preview {
            if preview.position != snapped {
                let moved = CoopBuyPreview {
                    position: snapped,
                    ..preview
                };
                let facing = self.coop_buy_settled_facing(&moved);
                self.coop_buy_preview = Some(CoopBuyPreview { facing, ..moved });
            }
            return true;
        }
        if let Some(guid) = self.buy_selected {
            let facing = self
                .buy_facing
                .unwrap_or_else(|| sims_vm::default_buy_direction(self.view.camera.rotation));
            let mut preview = CoopBuyPreview {
                guid,
                existing_object_id: None,
                position: snapped,
                facing,
            };
            preview.facing = self.coop_buy_settled_facing(&preview);
            self.coop_buy_preview = Some(preview);
            self.buy_in_house = true;
            return true;
        }
        false
    }

    /// The facing a co-op placement of `preview` settles on: where the
    /// object does not fit at its own facing, a wall-mounted one turns to the
    /// first facing that does (the turn away from the wall a local
    /// [`Lot::buy_move`] makes, `0x48736b`), and that is the facing to send,
    /// since every peer refuses a placement whose facing drifts from the
    /// requested one.
    ///
    /// It replays what each peer runs for the edit (a Buy, or a pickup and
    /// turn, then the move) on copies of the shared world that are then
    /// dropped, so the shared world, and the lockstep, see nothing of it. A
    /// turned facing is kept only when the replay puts the object on its own
    /// tile, in no container (as the edit sends it), and a second replay
    /// started at that facing places it unturned, as the peers will run it.
    /// Otherwise the facing is unchanged (and the peers refuse a placement
    /// that does not fit, as they would).
    fn coop_buy_settled_facing(&self, preview: &CoopBuyPreview) -> i16 {
        let requested = preview.facing.rem_euclid(8);
        match self.replay_coop_placement(preview, requested) {
            Some(settled)
                if settled != requested
                    && self.replay_coop_placement(preview, settled) == Some(settled) =>
            {
                settled
            }
            _ => preview.facing,
        }
    }

    /// Replays the co-op edit placing `preview` with `facing` on a copy of
    /// the shared world, as the peers run it: the object's facing once it is
    /// placed, or `None` where it is not placed on its own tile, outside
    /// any container.
    fn replay_coop_placement(&self, preview: &CoopBuyPreview, facing: i16) -> Option<i16> {
        let [x, y, level] = preview.position;
        // The peers' interpreter as far as placement goes: the host's camera
        // rotation, as the session holds it, and no view centre.
        let mut interpreter = sims_vm::Interpreter::new(
            self.lot.program(),
            self.lot.catalog(),
            sims_vm::Stream::Global,
        );
        interpreter.view_rotation = self
            .coop
            .session()
            .and_then(|s| s.players.get(&s.host_id))
            .map_or(0, |host| host.camera_rotation.quarter_turns());
        interpreter.view_centre = None;
        let mut world = self.lot.world().clone();
        let mut cursor = match preview.existing_object_id {
            None => interpreter
                .buy_start(&mut world, preview.guid, level, facing)
                .ok()
                .flatten()?,
            Some(object_id) => {
                let mut cursor = interpreter
                    .buy_pick_up(&mut world, object_id)
                    .ok()
                    .flatten()?;
                interpreter
                    .buy_rotate(&mut world, &mut cursor, facing)
                    .ok()?;
                // The peers refuse a pickup that cannot turn to the facing.
                let turned = world.objects.get(&cursor.held)?.data.get(1)?;
                if turned.rem_euclid(8) != facing {
                    return None;
                }
                cursor.container = None;
                cursor
            }
        };
        let placed = matches!(
            interpreter.buy_move(&mut world, &mut cursor, [x, y], level),
            Ok(true)
        ) && cursor.valid
            && cursor.container.is_none()
            && cursor.position[..2] == sims_vm::snap_to_tile_centre([x, y])
            && cursor.position[2] == level;
        if !placed {
            return None;
        }
        world
            .objects
            .get(&cursor.held)
            .and_then(|o| o.data.get(1).copied())
            .map(|facing| facing.rem_euclid(8))
    }

    pub(super) fn commit_buy_coop(&mut self) -> Outcome {
        let Some(preview) = self.coop_buy_preview.take() else {
            return Outcome::default();
        };
        // Every peer refuses a new object's `BuyObject` outside Buy Mode,
        // so none is sent from Build Mode ([`Game::select_build_item`]).
        if preview.existing_object_id.is_none() && self.hud.controls.mode == Mode::Build {
            self.buy_selected = None;
            self.hud.build_state.selected = None;
            self.note = Some(super::build_mode::COOP_BUILD_LIST_REFUSED.into());
            self.hud.play(crate::hud::ERROR);
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return Outcome::redraw();
        }
        // Sent as the marker stands: turned as the peers will place it when
        // it came onto this tile ([`Game::place_coop_buy_preview`]), or as
        // the player then dragged it round.
        let edit = match preview.existing_object_id {
            Some(object_id) => BuyBuildEdit::MoveObject {
                object_id,
                position: preview.position,
                facing: preview.facing,
                container: None,
            },
            None => BuyBuildEdit::BuyObject {
                guid: preview.guid,
                position: preview.position,
                facing: preview.facing,
                container: None,
            },
        };
        match self.coop.submit_command(NetCommand::BuyBuild(edit)) {
            Ok(()) => {
                self.buy_facing = Some(preview.facing);
                self.buy_last_guid = Some(preview.guid);
                if preview.existing_object_id.is_some() || !self.shift_held {
                    self.buy_selected = None;
                    self.hud.buy_state.selected = None;
                }
                self.hud.play("UI_object_move_place");
            }
            Err(e) => {
                self.note = Some(format!("Co-op placement not sent: {e}"));
                self.hud.play(crate::hud::ERROR);
            }
        }
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        Outcome::redraw()
    }

    pub(super) fn commit_build_coop(&mut self, drag: BuildDrag) -> Outcome {
        // Stay strictly below `LockstepNode`'s 64-command per-player queue cap
        // so a single Build drag never silently drops trailing commands.
        const MAX_COOP_BUILD_DRAG_COMMANDS: usize = 48;
        // `sims_vm::build::cell_index(x, y) = x * 64 + y` (column-major stride 64).
        const FULL_GRID_STRIDE: usize = 64;
        let level = self.view.camera.level.clamp(1, 2) as u8;
        let mut sent = 0usize;
        let mut err_msg: Option<String> = None;
        match drag {
            BuildDrag::Wall {
                start_corner,
                end_corner,
                style,
                mode,
                plan,
            } => {
                if let Some(plan) = plan
                    && plan.valid
                    && plan.affordable
                {
                    let is_horizontal_line =
                        matches!(mode, WallDragMode::Build | WallDragMode::Demolish)
                            && start_corner[1] == end_corner[1]
                            && start_corner[0] != end_corner[0];
                    let mut changed_north_segments = Vec::new();
                    let mut has_unsupported_segment = !is_horizontal_line;
                    if is_horizontal_line {
                        let non_north_owned =
                            WALL_WEST | sims_vm::WALL_DESCENDING | sims_vm::WALL_ASCENDING;
                        for &(idx, before, after) in &plan.wall_changes {
                            let diff = before[0] ^ after[0];
                            if (diff & non_north_owned) != 0 {
                                has_unsupported_segment = true;
                                break;
                            }
                            if (diff & WALL_NORTH) != 0 {
                                let x = (idx / FULL_GRID_STRIDE) as i16;
                                let y = (idx % FULL_GRID_STRIDE) as i16;
                                changed_north_segments.push((x, y));
                            }
                        }
                        // A wall built over an existing door or window
                        // keeps its segment and sells the portal
                        // (`0x496050`): send it as a wall placement, which
                        // the peers plan the same way.
                        for &([x, y], bit) in &plan.sold_segments {
                            let at = (i16::from(x), i16::from(y));
                            if bit == WALL_NORTH && !changed_north_segments.contains(&at) {
                                changed_north_segments.push(at);
                            }
                        }
                    }
                    if has_unsupported_segment {
                        err_msg = Some(
                            "Co-op wall edits currently support straight horizontal wall segments."
                                .into(),
                        );
                    } else if changed_north_segments.len() > MAX_COOP_BUILD_DRAG_COMMANDS {
                        err_msg = Some(format!(
                            "Co-op wall drag ({} segments) exceeds {MAX_COOP_BUILD_DRAG_COMMANDS}-segment limit; drag a smaller section.",
                            changed_north_segments.len()
                        ));
                    } else {
                        let commands: Vec<NetCommand> = changed_north_segments
                            .into_iter()
                            .map(|(x, y)| {
                                let edit = if mode.is_demolish() {
                                    BuyBuildEdit::RemoveWall { x, y, level }
                                } else {
                                    BuyBuildEdit::PlaceWall {
                                        x,
                                        y,
                                        level,
                                        style: style.style_id(),
                                        pattern: style.default_pattern(),
                                    }
                                };
                                NetCommand::BuyBuild(edit)
                            })
                            .collect();
                        match self.coop.submit_command_batch(commands) {
                            Ok(n) => sent += n,
                            Err(e) => err_msg = Some(e),
                        }
                    }
                }
            }
            BuildDrag::Floor {
                floor_id,
                mode,
                plan,
                ..
            } => {
                if let Some(plan) = plan
                    && plan.valid
                    && plan.affordable
                {
                    let level_idx = usize::from(level.saturating_sub(1)).min(1);
                    let walls_arr = self
                        .lot
                        .world()
                        .arrays
                        .get(&sims_sim::load::WALLS[level_idx]);
                    let touches_diagonal = !plan.wall_changes.is_empty()
                        || plan.floor_changes.iter().any(|&(idx, _, _)| {
                            walls_arr
                                .and_then(|w| w.data.get(idx * 14))
                                .is_some_and(|&segs| {
                                    (segs & (sims_vm::WALL_DESCENDING | sims_vm::WALL_ASCENDING))
                                        != 0
                                })
                        });
                    if touches_diagonal {
                        err_msg = Some(
                            "Co-op floor edits do not yet support split diagonal tiles.".into(),
                        );
                    } else if plan.floor_changes.len() > MAX_COOP_BUILD_DRAG_COMMANDS {
                        err_msg = Some(format!(
                            "Co-op floor drag ({} tiles) exceeds {MAX_COOP_BUILD_DRAG_COMMANDS}-tile limit; drag a smaller area.",
                            plan.floor_changes.len()
                        ));
                    } else {
                        let pattern = if mode.is_remove() { 0 } else { floor_id };
                        let commands: Vec<NetCommand> = plan
                            .floor_changes
                            .iter()
                            .map(|&(idx, _before, _after)| {
                                let x = (idx / FULL_GRID_STRIDE) as i16;
                                let y = (idx % FULL_GRID_STRIDE) as i16;
                                NetCommand::BuyBuild(BuyBuildEdit::SetFloorTile {
                                    x,
                                    y,
                                    level,
                                    pattern,
                                })
                            })
                            .collect();
                        match self.coop.submit_command_batch(commands) {
                            Ok(n) => sent += n,
                            Err(e) => err_msg = Some(e),
                        }
                    }
                }
            }
            BuildDrag::Wallpaper {
                pattern_id,
                mode,
                plan,
                ..
            } => {
                if let Some(plan) = plan
                    && plan.valid
                    && plan.affordable
                {
                    let has_diagonal = plan.changed_faces.iter().any(|face| {
                        matches!(face.bit, sims_vm::WALL_DESCENDING | sims_vm::WALL_ASCENDING)
                    });
                    if has_diagonal {
                        err_msg =
                            Some("Co-op wallpaper edits do not yet support diagonal walls.".into());
                    } else if plan.changed_faces.len() > MAX_COOP_BUILD_DRAG_COMMANDS {
                        err_msg = Some(format!(
                            "Co-op wallpaper drag ({} faces) exceeds {MAX_COOP_BUILD_DRAG_COMMANDS}-face limit; drag a smaller section.",
                            plan.changed_faces.len()
                        ));
                    } else {
                        let pattern = if mode.is_strip() { 0 } else { pattern_id };
                        let commands: Vec<NetCommand> = plan
                            .changed_faces
                            .into_iter()
                            .filter_map(|face| {
                                let side = match face.bit {
                                    WALL_NORTH => 0,
                                    WALL_EAST => 1,
                                    WALL_SOUTH => 2,
                                    WALL_WEST => 3,
                                    _ => return None,
                                };
                                Some(NetCommand::BuyBuild(BuyBuildEdit::SetWallpaper {
                                    x: i16::from(face.tile[0]),
                                    y: i16::from(face.tile[1]),
                                    level,
                                    side,
                                    pattern,
                                }))
                            })
                            .collect();
                        match self.coop.submit_command_batch(commands) {
                            Ok(n) => sent += n,
                            Err(e) => err_msg = Some(e),
                        }
                    }
                }
            }
            BuildDrag::Terrain { .. } | BuildDrag::Water { .. } | BuildDrag::Pool { .. } => {
                err_msg = Some(
                    "Terrain, Water, and Pool tools are not yet supported in co-op mode.".into(),
                );
            }
        }
        if let Some(msg) = err_msg {
            self.note = Some(msg);
            self.hud.play(crate::hud::ERROR);
        } else if sent > 0 {
            self.hud.play(crate::hud::BLD_DRAG_UP);
        }
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        Outcome::redraw()
    }

    pub(super) fn ensure_coop_art(&mut self) {
        if self.coop_art.is_none()
            && let Ok(ui) = UiGraphics::open(self.hud.install())
            && let Ok(art) = sims_ui::coop::load_art(&ui, US_ENGLISH)
        {
            self.coop_art = Some(art);
        }
    }

    /// Draws distinct colored faceted diamond plumbob indicators above Sims
    /// selected by remote teammates (and above the local peer's own selected
    /// Sim when it differs from the host's native plumbob). Never runs in
    /// single-player (`coop == None`).
    pub(super) fn draw_coop_remote_indicators(&mut self, viewport: (u32, u32)) {
        let Some(session) = self.coop.session() else {
            return;
        };
        let host_selected = session
            .players
            .get(&session.host_id)
            .and_then(|p| p.selected_sim);
        let local_id = self.coop.local_player_id();
        let world = self.lot.world();
        let vp_w = i32::try_from(viewport.0)
            .unwrap_or(i32::MAX)
            .min(self.canvas.width as i32);
        let vp_h = i32::try_from(viewport.1)
            .unwrap_or(i32::MAX)
            .min(self.canvas.height as i32);
        if vp_w <= 0 || vp_h <= 0 {
            return;
        }

        // Group players by selected Sim so co-selected Sims fan out badges cleanly.
        type RemotePlumbobEntry = (NetPlayerId, String, [u8; 3], bool);
        let mut by_sim: BTreeMap<u16, Vec<RemotePlumbobEntry>> = BTreeMap::new();
        for player in session.players.values() {
            let Some(sim_id) = player.selected_sim else {
                continue;
            };
            // The host's selected Sim already has the native 3D plumbob when we
            // are the host (or when it is the host's own Sim); draw colored
            // accents for every remote player AND for the local peer when they
            // select a different Sim from the host.
            let is_local = Some(player.player_id) == local_id;
            if is_local && Some(sim_id) == host_selected && player.player_id == session.host_id {
                continue;
            }
            by_sim.entry(sim_id).or_default().push((
                player.player_id,
                player.name.clone(),
                player_badge_color(player.player_id),
                is_local,
            ));
        }
        if by_sim.is_empty() {
            return;
        }

        let (head_lift, half_w, half_h) = match self.view.camera.zoom {
            sims_render::Zoom::Far => (34i32, 4i32, 7i32),
            sims_render::Zoom::Medium => (68i32, 6i32, 11i32),
            sims_render::Zoom::Near => (132i32, 9i32, 16i32),
        };
        // Gentle vertical bob driven by `clock_us` (pure presentation).
        let phase = ((self.clock_us / 120_000) % 4) as i32;
        let bob = match phase {
            1 => -2,
            2 => -1,
            3 => 1,
            _ => 0,
        };

        for (sim_id, markers) in by_sim {
            let Some(obj) = world.objects.get(&sim_id) else {
                continue;
            };
            if obj.position[2] > self.view.camera.level
                || (obj.position[0] == 0 && obj.position[1] == 0)
            {
                continue;
            }
            let base = lot_point(&self.view.camera, &self.lot_shape, obj.position);
            let base_x = base[0] + pick::ORIGIN_COLUMN;
            let base_y = base[1] - head_lift + bob;
            let spacing = half_w * 2 + 6;
            let start_x = base_x - ((markers.len() as i32 - 1) * spacing) / 2;
            for (idx, (pid, _name, color, is_local)) in markers.iter().enumerate() {
                let cx = start_x + (idx as i32) * spacing;
                let cy = base_y;
                draw_coop_plumbob_diamond(
                    &mut self.canvas,
                    cx,
                    cy,
                    half_w,
                    half_h,
                    *color,
                    *is_local,
                    (vp_w, vp_h),
                );
                let _ = pid;
            }
        }
    }

    pub(super) fn draw_coop_buy_preview(&mut self, viewport: (u32, u32)) {
        let Some(preview) = &self.coop_buy_preview else {
            return;
        };
        let vp_w = i32::try_from(viewport.0)
            .unwrap_or(i32::MAX)
            .min(self.canvas.width as i32);
        let vp_h = i32::try_from(viewport.1)
            .unwrap_or(i32::MAX)
            .min(self.canvas.height as i32);
        let pt = lot_point(&self.view.camera, &self.lot_shape, preview.position);
        let cx = pt[0] + pick::ORIGIN_COLUMN;
        let cy = pt[1];
        draw_coop_plumbob_diamond(
            &mut self.canvas,
            cx,
            cy,
            10,
            6,
            [64, 224, 255],
            true,
            (vp_w, vp_h),
        );
    }

    /// Draws the co-op status overlay and its buttons. A notice up over
    /// the destination picker goes over them and takes their input, so
    /// they show no hover under it.
    pub(super) fn draw_coop_hud(&mut self) {
        if !self.coop.is_active_or_starting() {
            self.coop_overlay_buttons.clear_rects();
            return;
        }
        let pointer = self.pointer.filter(|_| !self.picker_notice_open());
        self.ensure_coop_art();
        let snapshot = self.coop_snapshot();
        let art = self.coop_art.as_ref().unwrap_or(&self.hud.art);
        let (w, h) = (
            u32::try_from(self.canvas.width).unwrap_or(0),
            u32::try_from(self.canvas.height).unwrap_or(0),
        );
        let Ok(mut frame) =
            sims_ui::frame::Frame::from_packed(w, h, std::mem::take(&mut self.canvas.color))
        else {
            return;
        };
        CoopHudOverlay::draw(&mut frame, &snapshot, art);
        let overlay_layout = CoopHudOverlay::layout([w, h], &snapshot, art);
        if let Some(panel) = overlay_layout.status_panel {
            let hosting = matches!(snapshot.connection, CoopConnectionState::Hosting { .. });
            self.coop_overlay_buttons
                .layout_and_draw(&mut frame, art, panel, hosting, pointer);
        } else {
            self.coop_overlay_buttons.clear_rects();
        }
        self.canvas.color = frame.into_packed();
    }

    /// Draws the co-op lobby, over everything else.
    pub(super) fn draw_coop_lobby(&mut self) {
        if !self.coop_lobby.is_open() {
            return;
        }
        self.ensure_coop_art();
        let snapshot = self.coop_snapshot();
        let art = self.coop_art.as_ref().unwrap_or(&self.hud.art);
        let (w, h) = (
            u32::try_from(self.canvas.width).unwrap_or(0),
            u32::try_from(self.canvas.height).unwrap_or(0),
        );
        let Ok(mut frame) =
            sims_ui::frame::Frame::from_packed(w, h, std::mem::take(&mut self.canvas.color))
        else {
            return;
        };
        self.coop_lobby.draw(&mut frame, &snapshot, art);
        self.canvas.color = frame.into_packed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The open pack's wall phone, and the tile of the living room's west
    /// wall it hangs on facing east (2), into the room.
    const WALL_PHONE: u32 = 0x7F00_0030;
    const WEST_WALL: [i32; 3] = [22 * 16 + 8, 26 * 16 + 8, 1];
    const EAST: i16 = 2;
    const WEST: i16 = 6;

    fn open_pack() -> Game {
        let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
        Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack")
    }

    fn pump(mesh: &sims_net::MemoryMesh, host: &mut Game, peer: &mut Game) {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }

    fn phones(game: &Game) -> Vec<(u16, [i32; 3], i16)> {
        game.lot
            .world()
            .objects
            .iter()
            .filter(|(_, o)| o.guid == WALL_PHONE)
            .map(|(&id, o)| (id, o.position, o.data[1].rem_euclid(8)))
            .collect()
    }

    /// A host and a peer on one lot of the open pack, both in Buy Mode.
    fn coop_pair(seed: u64) -> (sims_net::MemoryMesh, Game, Game) {
        let mut host = open_pack();
        let mut peer = open_pack();
        let mesh = sims_net::MemoryMesh::new(seed);
        let manifest = sims_net::ManifestDigest([0x62; 32]);
        let host_tx = mesh.add_node("mem://new-phone-host");
        let host_addr = sims_net::Transport::local_address(&host_tx).clone();
        let peer_tx = mesh.add_node("mem://new-phone-peer");
        host.coop_start_host_with_transport(
            crate::coop::CoopTransport::memory(host_tx),
            manifest,
            crate::coop::CoopStartOptions {
                player_name: "Host".into(),
                prime_tick_on_start: true,
                ..crate::coop::CoopStartOptions::default()
            },
        )
        .expect("host start");
        peer.coop_start_join_with_transport(
            crate::coop::CoopTransport::memory(peer_tx),
            host_addr,
            manifest,
            "Peer",
        )
        .expect("peer join");
        for _ in 0..40 {
            pump(&mesh, &mut host, &mut peer);
            if host.coop.session().is_some_and(|s| s.players.len() == 2)
                && peer.coop.snapshot_restore_count() >= 1
            {
                break;
            }
        }
        host.set_mode(Mode::Buy);
        for _ in 0..10 {
            pump(&mesh, &mut host, &mut peer);
        }
        assert_eq!(host.mode(), Mode::Buy);
        (mesh, host, peer)
    }

    /// Whether `game` shows a co-op refusal.
    fn refused(game: &Game) -> bool {
        game.note.as_deref().is_some_and(|n| n.starts_with("Co-op"))
    }

    /// A new wall phone brought onto a wall in co-op Buy facing the wall
    /// (west, the way the catalog arms it here) turns away from it, as a
    /// local Buy turns it, and is sent so: every peer takes the
    /// `BuyObject`, and the lots stay the same bytes. Sent as it was, the
    /// peers would refuse it (the facing would drift).
    #[test]
    fn a_new_wall_phone_is_sent_turned_away_from_the_wall() {
        let (mesh, mut host, mut peer) = coop_pair(8_611);
        let preview = CoopBuyPreview {
            guid: WALL_PHONE,
            existing_object_id: None,
            position: WEST_WALL,
            facing: WEST,
        };
        let world = host.lot.world().encode();
        assert_eq!(host.coop_buy_settled_facing(&preview), EAST);
        assert_eq!(
            host.lot.world().encode(),
            world,
            "the shared world is untouched"
        );
        // Where it fits as it is, it is sent as it is.
        let turned = CoopBuyPreview {
            facing: EAST,
            ..preview
        };
        assert_eq!(host.coop_buy_settled_facing(&turned), EAST);

        // Armed facing west, the marker turns as it comes onto the wall.
        host.buy_selected = Some(WALL_PHONE);
        host.buy_facing = Some(WEST);
        host.coop_buy_preview = None;
        assert!(host.place_coop_buy_preview(WEST_WALL));
        assert_eq!(
            host.coop_buy_marker(),
            Some((WALL_PHONE, None, WEST_WALL, EAST))
        );

        let before = phones(&host);
        let funds = host.lot.world().budget.funds;
        let _ = host.commit_buy_coop();
        assert!(!refused(&host), "sent: {:?}", host.note);
        for _ in 0..12 {
            pump(&mesh, &mut host, &mut peer);
        }
        assert!(!refused(&host), "taken: {:?}", host.note);
        for game in [&host, &peer] {
            let new: Vec<_> = phones(game)
                .into_iter()
                .filter(|p| !before.contains(p))
                .collect();
            assert_eq!(new.len(), 1, "{new:?}");
            assert_eq!((new[0].1, new[0].2), (WEST_WALL, EAST));
            assert_eq!(game.lot.world().budget.funds, funds - 95);
        }
        assert_eq!(host.lot.ticks(), peer.lot.ticks());
        assert!(host.lot.world().encode() == peer.lot.world().encode());
        assert_eq!(host.lot.coop_world_hash(), peer.lot.coop_world_hash());
    }

    /// A turn the player drags in on the tile stands: the marker turned
    /// back to face the wall is sent facing the wall, not turned away again
    /// on release. That placement does not fit, so every peer refuses it,
    /// and both lots stay as they were, the same bytes.
    #[test]
    fn a_turn_dragged_in_on_the_wall_is_sent_as_dragged() {
        let (mesh, mut host, mut peer) = coop_pair(8_612);
        host.buy_selected = Some(WALL_PHONE);
        host.buy_facing = Some(WEST);
        host.coop_buy_preview = None;
        assert!(host.place_coop_buy_preview(WEST_WALL));
        assert_eq!(host.coop_buy_marker().map(|m| m.3), Some(EAST));
        // What a drag towards the wall leaves: the marker facing it, on the
        // same tile (a later hover on the tile keeps it).
        host.coop_buy_preview.as_mut().unwrap().facing = WEST;
        assert!(host.place_coop_buy_preview(WEST_WALL));
        assert_eq!(host.coop_buy_marker().map(|m| m.3), Some(WEST));

        let before = phones(&host);
        let _ = host.commit_buy_coop();
        assert_eq!(host.buy_facing, Some(WEST), "sent as dragged");
        for _ in 0..12 {
            pump(&mesh, &mut host, &mut peer);
        }
        assert!(refused(&host), "the peers refuse it: {:?}", host.note);
        for game in [&host, &peer] {
            assert_eq!(phones(game), before, "no phone placed");
        }
        assert!(host.lot.world().encode() == peer.lot.world().encode());
        assert_eq!(host.lot.coop_world_hash(), peer.lot.coop_world_hash());
    }
}
