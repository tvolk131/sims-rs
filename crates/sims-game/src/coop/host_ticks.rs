//! The host's ticks and step batches, and restaging the host's lot.

use super::*;

impl CoopController {
    /// Host-only: schedules one lockstep [`TickBatch`](sims_net::TickBatch) if
    /// adaptive pacing allows it, stamping any staged focus goal directly into
    /// the batch only if pacing, quota, FIFO order, and byte budget permit it.
    pub fn advance_host_tick(&mut self) -> Result<Option<HostStepResult>, String> {
        let CoopPhase::Active(active) = &mut self.phase else {
            return Ok(None);
        };
        if active.node.role() != PlayerRole::Host {
            return Ok(None);
        }
        let candidate = Self::next_focus_command(active);
        let (candidate_cmd, candidate_kind) = match candidate {
            Some((cmd, kind)) => (Some(cmd), Some(kind)),
            None => (None, None),
        };
        let (res, stamped) = active
            .node
            .advance_host_tick_with_local_command(&mut active.transport, candidate_cmd)
            .map_err(|e| format!("host tick scheduling failed: {e}"))?;
        if stamped && let Some(kind) = candidate_kind {
            active.focus_goal = FocusPauseGoal::Idle;
            active
                .pending_local_pauses
                .push_back(PendingLocalPause { seq: None, kind });
        }
        Ok(Some(res))
    }

    /// Returns `(host_house, host_family)` if a verified snapshot is parked
    /// waiting for the guest shell to load the host's matching base house.
    pub fn pending_restage_target(&self) -> Option<(u32, u32)> {
        match &self.phase {
            CoopPhase::Active(active) => active
                .pending_restage
                .as_ref()
                .map(|p| (p.host_house, p.host_family)),
            _ => None,
        }
    }

    /// Attempts to complete a parked host-lot snapshot restore onto candidate
    /// `lot` without disconnecting on `OtherHouse` / `OtherLoad` so callers can
    /// try multiple local candidates (e.g. REDB store first, then installed
    /// `HouseNN.iff`) before failing and disconnecting.
    pub fn try_complete_pending_restage(
        &mut self,
        lot: &mut Lot,
    ) -> Result<String, RestageAttemptError> {
        self.try_complete_pending_restage_tracking_detach(lot).0
    }

    pub(crate) fn try_complete_pending_restage_tracking_detach(
        &mut self,
        lot: &mut Lot,
    ) -> (Result<String, RestageAttemptError>, bool) {
        let CoopPhase::Active(active) = &mut self.phase else {
            return (
                Err(RestageAttemptError::Fatal(
                    "not in an active co-op session".into(),
                )),
                false,
            );
        };
        let Some(pending) = active.pending_restage.take() else {
            return (
                Err(RestageAttemptError::Fatal(
                    "no pending co-op snapshot restage".into(),
                )),
                false,
            );
        };
        let Some(mut pending_session) = active
            .node
            .pending_snapshot_session(pending.snapshot_id)
            .cloned()
        else {
            let msg = format!(
                "Missing pending session for snapshot {}",
                pending.snapshot_id
            );
            let detached = self.shutdown_active(lot, false);
            self.phase = CoopPhase::Failed(ConnectionState::Error(msg.clone()));
            return (Err(RestageAttemptError::Fatal(msg)), detached);
        };
        pending_session.current_tick = pending.at_tick;
        match lot.restore_coop_snapshot_verified(
            &pending.redb_bytes,
            pending_session,
            pending.state_fingerprint,
        ) {
            Ok(()) => {
                if let Err(err) = active
                    .node
                    .confirm_snapshot_applied(&mut active.transport, pending.snapshot_id)
                {
                    let msg = format!(
                        "Could not confirm restaged snapshot {}: {err}",
                        pending.snapshot_id
                    );
                    let detached = self.shutdown_active(lot, false);
                    self.phase = CoopPhase::Failed(ConnectionState::Error(msg.clone()));
                    return (Err(RestageAttemptError::Fatal(msg)), detached);
                }
                active.reconcile_focus_pause_after_snapshot_restore();
                active.resync_reason = None;
                active.resync_progress_ticks = 0;
                active.snapshot_restore_count = active.snapshot_restore_count.saturating_add(1);
                active.refresh_known_names();
                (
                    Ok(format!(
                        "Co-op Lot {} synced at tick {} (verified).",
                        pending.host_house, pending.at_tick.0
                    )),
                    false,
                )
            }
            Err(sims_vm::boot::save::SaveError::OtherHouse { .. })
            | Err(sims_vm::boot::save::SaveError::OtherLoad) => {
                let msg = format!(
                    "Host is playing Lot {} (family {}), which does not match your local Lot {} \
                     (family {}) or neighborhood load. Load the matching lot and rejoin.",
                    pending.host_house,
                    pending.host_family,
                    pending.local_house,
                    pending.local_family
                );
                // Keep snapshot parked so caller can try another local candidate!
                active.pending_restage = Some(pending);
                (Err(RestageAttemptError::Mismatch(msg)), false)
            }
            Err(err) => {
                let msg = format!("Snapshot verification/restore failed: {err}");
                let detached = self.shutdown_active(lot, false);
                self.phase = CoopPhase::Failed(ConnectionState::Error(msg.clone()));
                (Err(RestageAttemptError::Fatal(msg)), detached)
            }
        }
    }

    /// Completes a parked host-lot snapshot restore onto `lot` (single-shot
    /// wrapper that disconnects cleanly on any mismatch or failure).
    pub fn complete_pending_restage(&mut self, lot: &mut Lot) -> Result<String, String> {
        self.complete_pending_restage_tracking_detach(lot).0
    }

    pub(crate) fn complete_pending_restage_tracking_detach(
        &mut self,
        lot: &mut Lot,
    ) -> (Result<String, String>, bool) {
        match self.try_complete_pending_restage_tracking_detach(lot) {
            (Ok(note), detached) => (Ok(note), detached),
            (Err(RestageAttemptError::Mismatch(msg)), _) => {
                let detached = self.fail_pending_restage(lot, msg.clone());
                (Err(msg), detached)
            }
            (Err(RestageAttemptError::Fatal(msg)), detached) => (Err(msg), detached),
        }
    }

    /// Aborts a parked host-lot restage cleanly with an actionable UI error.
    /// Returns whether an attached co-op lot was detached.
    pub fn fail_pending_restage(&mut self, lot: &mut Lot, reason: String) -> bool {
        let detached = self.shutdown_active(lot, false);
        self.phase = CoopPhase::Failed(ConnectionState::Error(reason));
        detached
    }

    /// Host-only: accumulates `step_elapsed_us` toward owed lockstep ticks
    /// (capped at `max_ticks` periods). Pair with
    /// [`Self::schedule_one_host_tick_if_due`] interleaved 1-for-1 with
    /// [`Self::step_next_batch`] so the host never yields with scheduled-but-
    /// unapplied batches that could create a tick gap for a mid-game joiner.
    pub fn accumulate_host_elapsed(&mut self, step_elapsed_us: u64, max_ticks: u32) {
        let CoopPhase::Active(active) = &mut self.phase else {
            return;
        };
        if active.node.role() != PlayerRole::Host {
            return;
        }
        let period_us = Self::host_period_us(active);
        active.host_accum_us = active
            .host_accum_us
            .saturating_add(step_elapsed_us)
            .min(period_us.saturating_mul(u64::from(max_ticks.max(1))));
    }

    /// Host-only: schedules at most ONE owed lockstep batch if the accumulated
    /// elapsed time covers one tick period and pacing permits it.
    pub fn schedule_one_host_tick_if_due(&mut self) -> Result<bool, String> {
        let CoopPhase::Active(active) = &mut self.phase else {
            return Ok(false);
        };
        if active.node.role() != PlayerRole::Host {
            return Ok(false);
        }
        let period_us = Self::host_period_us(active);
        if active.host_accum_us < period_us {
            return Ok(false);
        }
        // Only consume a staged focus goal if the batch builder actually
        // stamps it into this due batch (respecting pacing, quota, FIFO order,
        // and the encoded wire-frame byte budget).
        let candidate = Self::next_focus_command(active);
        let (candidate_cmd, candidate_kind) = match candidate {
            Some((cmd, kind)) => (Some(cmd), Some(kind)),
            None => (None, None),
        };
        let (res, stamped) = active
            .node
            .advance_host_tick_with_local_command(&mut active.transport, candidate_cmd)
            .map_err(|e| format!("host tick scheduling failed: {e}"))?;
        if stamped && let Some(kind) = candidate_kind {
            active.focus_goal = FocusPauseGoal::Idle;
            active
                .pending_local_pauses
                .push_back(PendingLocalPause { seq: None, kind });
        }
        match res {
            HostStepResult::Scheduled(_) => {
                active.host_accum_us = active.host_accum_us.saturating_sub(period_us);
                Ok(true)
            }
            HostStepResult::WaitingForSlowestPeer { .. } => {
                active.host_accum_us = period_us;
                Ok(false)
            }
        }
    }

    fn host_period_us(active: &ActiveCoop) -> u64 {
        let period_ms = if active.node.session().is_paused() {
            SimSpeed::NORMAL.period_ms()
        } else {
            let speed_period = active.node.session().time.speed.period_ms();
            active.node.pacing_hint_ms().max(speed_period).max(1)
        };
        u64::from(period_ms).saturating_mul(1_000).max(1_000)
    }

    /// Advances host pacing by `step_elapsed_us` and schedules owed lockstep
    /// ticks (including command ticks while paused so unpause / Buy-Build /
    /// dialogs remain live).
    pub fn schedule_host_ticks_for_elapsed(
        &mut self,
        step_elapsed_us: u64,
        max_ticks: u32,
    ) -> Result<u32, String> {
        self.accumulate_host_elapsed(step_elapsed_us, max_ticks);
        let mut scheduled = 0u32;
        while scheduled < max_ticks && self.schedule_one_host_tick_if_due()? {
            scheduled += 1;
        }
        Ok(scheduled)
    }

    /// Executes the next ready lockstep batch on `lot`, reports the resulting
    /// [`Lot::coop_world_hash`] to [`LockstepNode::report_local_tick`], and
    /// updates speed/pause attribution toasts.
    pub fn step_next_batch(
        &mut self,
        lot: &mut Lot,
        flush: bool,
    ) -> Result<Option<CoopBatchReport>, String> {
        self.step_next_batch_with(lot, flush, |_| {})
    }

    /// Like [`CoopController::step_next_batch`], invoking `before_apply` on
    /// the pre-tick `lot` once a lockstep batch is ready to apply.
    pub fn step_next_batch_with(
        &mut self,
        lot: &mut Lot,
        flush: bool,
        before_apply: impl FnOnce(&Lot),
    ) -> Result<Option<CoopBatchReport>, String> {
        let CoopPhase::Active(active) = &mut self.phase else {
            return Ok(None);
        };
        if lot.coop().is_none() {
            return Ok(None);
        }
        let Some(applied) = active
            .node
            .step_next_tick(flush)
            .map_err(|e| format!("lockstep batch error: {e}"))?
        else {
            return Ok(None);
        };
        before_apply(lot);

        let started = Instant::now();
        let report = lot
            .apply_coop_batch(&applied, active.node.session_mut())
            .map_err(|e| format!("co-op VM batch error: {e}"))?;
        let step_us = started.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;

        active.refresh_known_names();
        // A batch just applied, draining at least one host ingress slot; any
        // deferred focus-release retry after `CommandDropped` may now proceed.
        active.wait_batch_before_focus_retry = false;
        // Reconcile locally submitted pause/release requests (applied, ignored,
        // or rejected) and record transient speed/pause attribution toasts for
        // accepted commands.
        let local_id = active.node.local_player_id();
        for (stamped, status) in &report.command_results {
            if Some(stamped.issuer) == local_id {
                let pos = match stamped.command {
                    Command::SetPaused { paused: true } => active
                        .pending_local_pauses
                        .iter()
                        .position(|pending| matches!(pending.kind, LocalPauseKind::ManualPause)),
                    Command::SetPaused { paused: false } => active
                        .pending_local_pauses
                        .iter()
                        .position(|pending| matches!(pending.kind, LocalPauseKind::ManualUnpause)),
                    Command::AcquireFocusPause { .. } => {
                        active.pending_local_pauses.iter().position(|pending| {
                            matches!(pending.kind, LocalPauseKind::FocusAcquire { .. })
                        })
                    }
                    Command::ReleaseFocusPause { expected_gen } => {
                        active.pending_local_pauses.iter().position(|pending| {
                            pending.kind == LocalPauseKind::FocusRelease(expected_gen)
                        })
                    }
                    _ => None,
                };
                if let Some(pos) = pos {
                    // Peer commands execute in strict FIFO order on the host, so
                    // any earlier unmatched local pause entry cannot still be pending.
                    active.pending_local_pauses.drain(..=pos);
                }
                if *status != CoopCommandStatus::Applied
                    && matches!(stamped.command, Command::SetPaused { .. })
                    && active.window_focused
                    && active.focus_goal == FocusPauseGoal::Idle
                {
                    let (owned_gen, pending_focus_acquire) =
                        Self::in_flight_blur_pause_state(active);
                    if owned_gen.is_some() || pending_focus_acquire {
                        // A manual pause/unpause rejected by `host_speed_lock`
                        // must not strand a focused client's own automatic
                        // focus pause or an in-flight `AcquireFocusPause`.
                        active.focus_goal = FocusPauseGoal::WantRelease;
                    }
                }
            }
            if *status != CoopCommandStatus::Applied {
                continue;
            }
            let player_name = active.player_name(stamped.issuer);
            let action = match stamped.command {
                Command::SetPaused { paused: true } | Command::AcquireFocusPause { .. } => {
                    Some(TimeAction::Paused)
                }
                Command::SetPaused { paused: false } | Command::ReleaseFocusPause { .. } => {
                    Some(TimeAction::Resumed)
                }
                Command::SetSpeed { speed } => {
                    let v = speed.value();
                    if v >= SimSpeed::ULTRA.value() {
                        Some(TimeAction::UltraSpeed)
                    } else if v >= SimSpeed::FAST.value() {
                        Some(TimeAction::FastSpeed)
                    } else {
                        Some(TimeAction::NormalSpeed)
                    }
                }
                _ => None,
            };
            if let Some(action) = action {
                active.time_toast = Some(TimeAttribution {
                    player_name,
                    action,
                    remaining_ms: TIME_TOAST_DURATION_MS,
                });
            }
        }

        active
            .node
            .report_local_tick(
                &mut active.transport,
                report.tick,
                step_us,
                Some(report.world_hash),
            )
            .map_err(|e| format!("lockstep report_local_tick error: {e}"))?;

        Ok(Some(report))
    }
}
