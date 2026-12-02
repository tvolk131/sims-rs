//! Submitting commands, and polling and handling the session.

use super::*;

impl CoopController {
    /// Remaining local command queue capacity before backpressure would reject
    /// submissions (`0` when not in an active co-op session).
    pub fn local_command_queue_headroom(&self) -> usize {
        let CoopPhase::Active(active) = &self.phase else {
            return 0;
        };
        active.node.local_command_queue_headroom()
    }

    /// Atomically submits a batch of local [`sims_net::Command`] values only if
    /// the entire batch fits in the local command queue, preventing partial
    /// Build Mode drags/fills under queue backpressure.
    pub fn submit_command_batch(&mut self, commands: Vec<Command>) -> Result<usize, String> {
        let count = commands.len();
        if count == 0 {
            return Ok(0);
        }
        let headroom = self.local_command_queue_headroom();
        if count > headroom {
            return Err(format!(
                "Co-op command queue busy ({headroom} slots available for {count} edits); wait a moment and retry."
            ));
        }
        for cmd in commands {
            self.submit_command(cmd)?;
        }
        Ok(count)
    }

    /// Submits a local [`sims_net::Command`] through [`LockstepNode`].
    pub fn submit_command(&mut self, command: Command) -> Result<(), String> {
        let CoopPhase::Active(active) = &mut self.phase else {
            return Err("not in an active co-op session".into());
        };
        let pause_kind = match command {
            Command::SetPaused { paused: true } => Some(LocalPauseKind::ManualPause),
            Command::SetPaused { paused: false } => Some(LocalPauseKind::ManualUnpause),
            Command::AcquireFocusPause {
                max_explicit_pause_epoch,
            } => Some(LocalPauseKind::FocusAcquire {
                failover_epoch: max_explicit_pause_epoch,
            }),
            Command::ReleaseFocusPause { expected_gen } => {
                Some(LocalPauseKind::FocusRelease(expected_gen))
            }
            _ => None,
        };
        let seq = active
            .node
            .submit_command_tracked(&mut active.transport, command)
            .map_err(|e| format!("could not submit co-op command: {e}"))?;
        if let Some(kind) = pause_kind {
            // A manual pause/unpause supersedes unstamped focus goals only when
            // not already blocked by `host_speed_lock`; manual unpause also
            // keeps any staged `WantRelease` intact in case the manual command
            // is rejected (e.g., racing speed lock) or dropped at host ingress.
            let peer_speed_locked = active.node.role() == PlayerRole::Peer
                && active.node.session().time.host_speed_lock;
            if !peer_speed_locked {
                match kind {
                    LocalPauseKind::ManualPause => {
                        active.focus_goal = FocusPauseGoal::Idle;
                        active.focus_rollback_recovery = None;
                        active.wait_batch_before_focus_retry = false;
                    }
                    LocalPauseKind::ManualUnpause => {
                        if matches!(active.focus_goal, FocusPauseGoal::WantAcquire { .. }) {
                            active.focus_goal = FocusPauseGoal::Idle;
                        }
                        if matches!(
                            active.focus_rollback_recovery,
                            Some(
                                FocusRollbackRecovery::ReacquireIfSeqNotApplied { .. }
                                    | FocusRollbackRecovery::ReacquireIfRolledBackBefore { .. }
                            )
                        ) {
                            active.focus_rollback_recovery = None;
                        }
                        active.wait_batch_before_focus_retry = false;
                    }
                    LocalPauseKind::FocusAcquire { .. } | LocalPauseKind::FocusRelease(_) => {}
                }
            }
            active
                .pending_local_pauses
                .push_back(PendingLocalPause { seq, kind });
        }
        Ok(())
    }

    /// Polls pending async startup, network transport events, and high-level
    /// [`NodeEvent`]s (handling `"SCOP"` v2 snapshot serving & verified
    /// restoration, manifest rejection, drift detection, and host failover).
    pub fn poll_and_handle(
        &mut self,
        lot: &mut Lot,
        install: &Install,
        play_mode: bool,
        frames: Frames,
    ) -> CoopPollOutput {
        let mut out = CoopPollOutput::default();

        // 1. Check non-blocking async Iroh startup completion.
        let completed_start = if let CoopPhase::Starting(pending) = &mut self.phase {
            match pending.rx.try_recv() {
                Ok(res) => Some(res),
                Err(mpsc::TryRecvError::Empty) => return out,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("co-op startup task terminated unexpectedly".to_owned()))
                }
            }
        } else {
            None
        };

        if let Some(res) = completed_start {
            let CoopPhase::Starting(mut pending) =
                std::mem::replace(&mut self.phase, CoopPhase::Idle)
            else {
                unreachable!();
            };
            let runtime = pending.runtime.take();
            match (res, runtime) {
                (Ok((transport, manifest)), Some(runtime)) => {
                    match IrohBridge::from_parts(transport, runtime) {
                        Ok(bridge) => {
                            let start_res = if pending.is_host {
                                self.start_host_with_transport(
                                    lot,
                                    install,
                                    play_mode,
                                    frames.clone(),
                                    CoopTransport::Iroh(bridge),
                                    manifest,
                                    pending.options.clone(),
                                )
                            } else {
                                let ticket = pending.ticket.clone().unwrap_or_default();
                                self.start_join_with_transport(
                                    CoopTransport::Iroh(bridge),
                                    PeerAddress::new(ticket),
                                    manifest,
                                    pending.options.player_name.clone(),
                                )
                            };
                            match start_res {
                                Ok(()) => {
                                    if pending.pending_focus_pause == Some(true) {
                                        self.request_focus_pause(true);
                                    }
                                    out.redraw = true;
                                    if pending.is_host
                                        && let Some(ticket) = self.invite_ticket()
                                    {
                                        out.note = Some(format!(
                                            "Hosting co-op session. Ticket: {}...",
                                            &ticket[..ticket.len().min(28)]
                                        ));
                                    }
                                }
                                Err(err) => {
                                    if pending.pending_focus_pause == Some(true) {
                                        self.pending_offline_focus_pause = true;
                                    }
                                    self.phase =
                                        CoopPhase::Failed(ConnectionState::Error(err.clone()));
                                    out.redraw = true;
                                    out.note = Some(err);
                                    out.ended = true;
                                    return out;
                                }
                            }
                        }
                        Err(err) => {
                            if pending.pending_focus_pause == Some(true) {
                                self.pending_offline_focus_pause = true;
                            }
                            self.phase = CoopPhase::Failed(ConnectionState::Error(err.clone()));
                            out.redraw = true;
                            out.note = Some(err);
                            out.ended = true;
                            return out;
                        }
                    }
                }
                (Err(err), Some(runtime)) => {
                    runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
                    if pending.pending_focus_pause == Some(true) {
                        self.pending_offline_focus_pause = true;
                    }
                    self.phase = CoopPhase::Failed(ConnectionState::Error(err.clone()));
                    out.redraw = true;
                    out.note = Some(err);
                    out.ended = true;
                    return out;
                }
                (_, None) => {
                    let err = "co-op async runtime missing".to_owned();
                    if pending.pending_focus_pause == Some(true) {
                        self.pending_offline_focus_pause = true;
                    }
                    self.phase = CoopPhase::Failed(ConnectionState::Error(err.clone()));
                    out.redraw = true;
                    out.note = Some(err);
                    out.ended = true;
                    return out;
                }
            }
        }

        // 2. Poll active LockstepNode + transport and drain NodeEvents.
        let mut disconnect_with_state: Option<ConnectionState> = None;
        if let CoopPhase::Active(active) = &mut self.phase {
            active.node.poll(&mut active.transport);
            if active.node.is_syncing() {
                active.resync_progress_ticks = active.resync_progress_ticks.saturating_add(1);
            }
            let events = active.node.drain_events();
            for event in events {
                out.redraw = true;
                match event {
                    NodeEvent::Joined {
                        player_id,
                        awaiting_snapshot,
                        ..
                    } => {
                        active.connection = ConnectionState::Connected;
                        active.refresh_known_names();
                        if awaiting_snapshot {
                            active.resync_reason =
                                Some("Receiving host lot snapshot...".to_owned());
                            active.resync_progress_ticks = 1;
                            out.note = Some(format!(
                                "Joined co-op as {player_id}; syncing lot snapshot..."
                            ));
                        } else {
                            active.resync_reason = None;
                            active.resync_progress_ticks = 0;
                            if lot.coop().is_none() {
                                if let Err(err) = lot.attach_coop_with_install(
                                    active.node.session().clone(),
                                    install,
                                ) {
                                    let msg = format!("Could not attach co-op VM on join: {err}");
                                    out.note = Some(msg.clone());
                                    disconnect_with_state = Some(ConnectionState::Error(msg));
                                    break;
                                }
                                if let Some(ctx) = lot.coop_mut() {
                                    ctx.play_mode = play_mode;
                                    ctx.frames = frames.clone();
                                }
                            }
                            out.joined_no_snapshot = true;
                            out.note = Some(format!("Joined co-op session as {player_id}."));
                        }
                    }
                    NodeEvent::JoinRejected(reason) => {
                        let (conn_state, note) = match reason {
                            RejectReason::ManifestMismatch { expected, actual } => (
                                ConnectionState::ManifestMismatch {
                                    local_summary: format!("{actual}"),
                                    remote_summary: format!("{expected}"),
                                    mismatched_files: vec![
                                        "Game files or Downloads/ custom content differ from host"
                                            .to_owned(),
                                    ],
                                },
                                format!(
                                    "Join rejected: game files/custom content manifest mismatch (local {actual}, host {expected})."
                                ),
                            ),
                            RejectReason::ProtocolVersionMismatch { expected, actual } => {
                                let msg = sims_net::protocol_mismatch_message(expected, actual);
                                (ConnectionState::Error(msg.clone()), msg)
                            }
                            RejectReason::BuildMismatch { expected, actual } => {
                                let msg = sims_net::build_mismatch_message(expected, actual);
                                (ConnectionState::Error(msg.clone()), msg)
                            }
                            RejectReason::SessionFull { max_players } => {
                                let msg = format!("Session is full ({max_players} players max)");
                                (ConnectionState::Error(msg.clone()), msg)
                            }
                            RejectReason::NotHost { current_host } => {
                                let msg = format!(
                                    "Remote peer is not the session host (host is {current_host})"
                                );
                                (ConnectionState::Error(msg.clone()), msg)
                            }
                            RejectReason::InvalidPlayerName => {
                                let msg = "Invalid player display name".to_owned();
                                (ConnectionState::Error(msg.clone()), msg)
                            }
                            RejectReason::InvalidEndpointHint => {
                                let msg = "Peer endpoint identity verification failed".to_owned();
                                (ConnectionState::Error(msg.clone()), msg)
                            }
                            RejectReason::InvalidConfig => {
                                let msg = "Host sent an invalid session configuration".to_owned();
                                (ConnectionState::Error(msg.clone()), msg)
                            }
                        };
                        out.note = Some(note);
                        disconnect_with_state = Some(conn_state);
                        break;
                    }
                    NodeEvent::SnapshotNeeded {
                        player_id,
                        snapshot_id,
                        reason,
                        ..
                    } => match lot.coop_snapshot_bytes() {
                        Ok(redb_bytes) => {
                            let world_hash = lot.coop_world_hash();
                            if let Err(err) = active.node.send_snapshot(
                                &mut active.transport,
                                snapshot_id,
                                world_hash,
                                redb_bytes,
                                SnapshotCompression::Deflate,
                                DEFAULT_SNAPSHOT_CHUNK_BYTES,
                            ) {
                                active
                                    .node
                                    .fail_snapshot(&mut active.transport, snapshot_id);
                                out.note =
                                    Some(format!("Could not send snapshot to {player_id}: {err}"));
                            } else if reason == ResyncReason::DriftDetected {
                                out.note = Some(format!(
                                    "Sending drift-recovery snapshot to {player_id}..."
                                ));
                            }
                        }
                        Err(err) => {
                            active
                                .node
                                .fail_snapshot(&mut active.transport, snapshot_id);
                            out.note = Some(format!(
                                "Could not capture co-op snapshot for {player_id}: {err}"
                            ));
                        }
                    },
                    NodeEvent::ApplySnapshot {
                        snapshot_id,
                        at_tick,
                        state_fingerprint,
                        redb_bytes,
                    } => {
                        // Transactionally verify and restore the VM snapshot BEFORE
                        // confirming completion to the host so a failed or mismatched
                        // restore never sends `SnapshotAck(complete=true)`.
                        let Some(mut pending_session) =
                            active.node.pending_snapshot_session(snapshot_id).cloned()
                        else {
                            let msg = format!("Missing pending session for snapshot {snapshot_id}");
                            out.note = Some(msg.clone());
                            disconnect_with_state = Some(ConnectionState::Error(msg));
                            break;
                        };
                        pending_session.current_tick = at_tick;
                        match lot.restore_coop_snapshot_verified(
                            &redb_bytes,
                            pending_session,
                            state_fingerprint,
                        ) {
                            Ok(()) => {
                                if let Err(err) = active
                                    .node
                                    .confirm_snapshot_applied(&mut active.transport, snapshot_id)
                                {
                                    let msg =
                                        format!("Could not confirm snapshot {snapshot_id}: {err}");
                                    out.note = Some(msg.clone());
                                    disconnect_with_state = Some(ConnectionState::Error(msg));
                                    break;
                                }
                                active.pending_restage = None;
                                active.reconcile_focus_pause_after_snapshot_restore();
                                active.resync_reason = None;
                                active.resync_progress_ticks = 0;
                                active.snapshot_restore_count =
                                    active.snapshot_restore_count.saturating_add(1);
                                active.refresh_known_names();
                                out.snapshot_restored = true;
                                out.note = Some(format!(
                                    "Co-op lot synced at tick {} (verified).",
                                    at_tick.0
                                ));
                            }
                            Err(sims_vm::boot::save::SaveError::OtherHouse {
                                saved: (host_house, host_family),
                                loaded: (local_house, local_family),
                            }) => {
                                // Park snapshot for guest shell lot restaging without
                                // confirming or disconnecting yet.
                                active.resync_reason = Some(format!(
                                    "Loading host's Lot {host_house} before snapshot restore..."
                                ));
                                active.pending_restage = Some(PendingHostLotRestage {
                                    snapshot_id,
                                    at_tick,
                                    state_fingerprint,
                                    redb_bytes,
                                    host_house,
                                    host_family: u32::from(host_family),
                                    local_house,
                                    local_family: u32::from(local_family),
                                });
                                out.needs_lot_restage = Some((host_house, u32::from(host_family)));
                                out.note = Some(format!(
                                    "Host is playing Lot {host_house} (family {host_family}); staging matching lot..."
                                ));
                            }
                            Err(sims_vm::boot::save::SaveError::OtherLoad) => {
                                let msg = "Host's lot was loaded from a different neighborhood or \
                                           save layout. Open the matching neighborhood/lot and rejoin."
                                    .to_owned();
                                out.note = Some(msg.clone());
                                disconnect_with_state = Some(ConnectionState::Error(msg));
                                break;
                            }
                            Err(err) => {
                                let msg = format!("Snapshot verification/restore failed: {err}");
                                out.note = Some(msg.clone());
                                disconnect_with_state = Some(ConnectionState::Error(msg));
                                break;
                            }
                        }
                    }
                    NodeEvent::SnapshotFailed { snapshot_id, error } => {
                        active.resync_reason =
                            Some(format!("Retrying snapshot {snapshot_id} ({error})..."));
                        out.note = Some(format!("Snapshot {snapshot_id} failed: {error}"));
                    }
                    NodeEvent::DriftDetected {
                        player_id, tick, ..
                    } => {
                        active.drift_count = active.drift_count.saturating_add(1);
                        out.drift_events = out.drift_events.saturating_add(1);
                        if active.node.role() == PlayerRole::Peer {
                            active.resync_reason = Some(format!(
                                "Drift detected at tick {}; resyncing from host...",
                                tick.0
                            ));
                            active.resync_progress_ticks = 1;
                        }
                        out.note = Some(format!(
                            "Sync drift detected for {player_id} at tick {}; resyncing...",
                            tick.0
                        ));
                    }
                    NodeEvent::HostPromoted {
                        new_host,
                        new_epoch,
                    } => {
                        lot.reconcile_coop_failover(active.node.session());
                        let ticket = active.transport.invite_ticket_string();
                        active.invite_ticket = ticket.clone();
                        active.connection = ConnectionState::Hosting {
                            invite_ticket: ticket
                                .unwrap_or_else(|| "local-memory-session".to_owned()),
                        };
                        active.pending_restage = None;
                        active.resync_reason = None;
                        active.resync_progress_ticks = 0;
                        active.reconcile_focus_pause_after_epoch_change();
                        active.refresh_known_names();
                        out.epoch_changed = true;
                        out.note = Some(format!(
                            "Previous host left; you ({new_host}) are now Host ({new_epoch})."
                        ));
                    }
                    NodeEvent::HostChanged {
                        new_host,
                        new_epoch,
                    } => {
                        active.pending_restage = None;
                        if !active.node.is_syncing() {
                            lot.reconcile_coop_failover(active.node.session());
                        }
                        active.reconcile_focus_pause_after_epoch_change();
                        active.refresh_known_names();
                        if Some(new_host) != active.node.local_player_id() {
                            active.invite_ticket = None;
                            active.connection = ConnectionState::Connected;
                            if active.node.is_syncing() {
                                active.resync_reason =
                                    Some("Resyncing with new co-op host...".to_owned());
                                active.resync_progress_ticks = 1;
                            } else {
                                active.resync_reason = None;
                                active.resync_progress_ticks = 0;
                            }
                        }
                        out.epoch_changed = true;
                        let name = active.player_name(new_host);
                        out.note = Some(format!(
                            "Host migrated to {name} ({new_host}, {new_epoch})."
                        ));
                    }
                    NodeEvent::PeerAccepted {
                        player_id, name, ..
                    } => {
                        active.known_names.insert(player_id, name.clone());
                        out.note = Some(format!("{name} ({player_id}) joined the lot."));
                    }
                    NodeEvent::CommandDropped { seq } => {
                        out.command_dropped = true;
                        if let Some(pos) = active
                            .pending_local_pauses
                            .iter()
                            .position(|pending| pending.seq == Some(seq))
                            && let Some(dropped) = active.pending_local_pauses.remove(pos)
                            && pos == active.pending_local_pauses.len()
                            && active.focus_goal == FocusPauseGoal::Idle
                        {
                            match dropped.kind {
                                LocalPauseKind::FocusRelease(expected_gen)
                                    if active.committed_owned_focus_gen() == Some(expected_gen) =>
                                {
                                    // Preserve refocus resume intent when host
                                    // dropped our release and no newer local pause
                                    // intent superseded it: retry after the next
                                    // applied batch or snapshot restore.
                                    active.focus_goal = FocusPauseGoal::WantRelease;
                                    active.wait_batch_before_focus_retry = true;
                                }
                                LocalPauseKind::ManualPause | LocalPauseKind::ManualUnpause
                                    if active.window_focused =>
                                {
                                    // A manual pause/unpause that was dropped
                                    // must not leave a focused client holding
                                    // its own automatic focus pause or an
                                    // earlier in-flight `AcquireFocusPause`.
                                    let (owned_gen, pending_focus_acquire) =
                                        Self::in_flight_blur_pause_state(active);
                                    if owned_gen.is_some() || pending_focus_acquire {
                                        active.focus_goal = FocusPauseGoal::WantRelease;
                                        active.wait_batch_before_focus_retry = owned_gen.is_some();
                                    }
                                }
                                LocalPauseKind::FocusAcquire { failover_epoch } => {
                                    // Preserve blur pause intent when host dropped
                                    // our acquire (e.g. peer entered Syncing on
                                    // host or ingress was full) and no newer local
                                    // pause intent superseded it: retry after the
                                    // next applied batch or snapshot restore.
                                    active.focus_goal =
                                        FocusPauseGoal::WantAcquire { failover_epoch };
                                    active.wait_batch_before_focus_retry = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    NodeEvent::PeerDisconnected {
                        player_id, reason, ..
                    } => {
                        let name = active.player_name(player_id);
                        let suffix = match reason {
                            LeaveReason::Voluntary => "left the session",
                            LeaveReason::Disconnected => "disconnected",
                            LeaveReason::HostDisconnected => "host disconnected",
                            LeaveReason::SessionClosed => "session closed",
                        };
                        out.note = Some(format!("{name} ({player_id}) {suffix}."));
                    }
                    NodeEvent::SessionEnded { reason } => {
                        let msg = format!("Co-op session ended: {reason}");
                        out.note = Some(msg.clone());
                        disconnect_with_state = Some(ConnectionState::Error(msg));
                        break;
                    }
                }
            }
        }

        if let Some(failed_state) = disconnect_with_state {
            out.detached_lot = self.shutdown_active(lot, false);
            self.phase = CoopPhase::Failed(failed_state);
            out.ended = true;
            out.redraw = true;
        }

        out
    }
}
