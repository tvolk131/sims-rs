//! Stepping buffered ticks and reporting local fingerprints.

use super::*;

impl LockstepNode {
    /// Returns whether the next tick (`session.current_tick + 1`) is ready to
    /// execute under the current buffer delay policy.
    ///
    /// - When `flush` is `false` on a peer, requires at least
    ///   `target_buffer_delay.max(1)` contiguous buffered batches starting at
    ///   `current_tick + 1` so the configured tick delay behind the host is
    ///   both established on startup and maintained during steady-state play.
    /// - When `flush` is `true`, executes any contiguous buffered tick without
    ///   waiting for the buffer threshold (useful for catch-up or teardown).
    /// - While syncing or awaiting host failover, always returns `false`.
    pub fn can_step_tick(&self, flush: bool) -> bool {
        if self.is_syncing() {
            return false;
        }
        if matches!(
            self.peer_phase,
            PeerConnectionPhase::AwaitingFailover { .. }
        ) {
            return false;
        }
        let next = self.session.current_tick.next();
        if !self.pending_batches.contains_key(&next) {
            return false;
        }
        if self.role == PlayerRole::Host || flush {
            return true;
        }
        let min_buf = (self.target_buffer_delay as usize).max(1);
        self.contiguous_buffered_len(next) >= min_buf
    }

    /// Executes the next ready [`TickBatch`] against [`SessionState`], returning
    /// the [`AppliedBatch`] for the simulation VM to execute.
    pub fn step_next_tick(&mut self, flush: bool) -> Result<Option<AppliedBatch>, SessionError> {
        if !self.can_step_tick(flush) {
            return Ok(None);
        }
        let next = self.session.current_tick.next();
        let Some(batch) = self.pending_batches.remove(&next) else {
            return Ok(None);
        };
        if self.role == PlayerRole::Peer {
            self.primed = true;
            self.smoothed_pacing_ms = batch.pacing_hint_ms;
        }
        let applied = self.session.apply_batch(&batch)?;
        for (&pid, &cseq) in &batch.stamped_command_seqs {
            self.applied_peer_seqs
                .entry(pid)
                .and_modify(|cur| *cur = (*cur).max(cseq))
                .or_insert(cseq);
        }
        if let Some(local_id) = self.local_player_id
            && let Some(&applied_seq) = batch.stamped_command_seqs.get(&local_id)
        {
            self.peer_in_flight_seqs.retain(|&s, _| s > applied_seq);
        }
        if self.role == PlayerRole::Peer && !self.peer_in_flight_seqs.is_empty() {
            // Age out commands already handed to transport that were never
            // stamped or dropped within a generous tick window (e.g. silent
            // frame loss during a partition without disconnect) so build
            // headroom can never wedge at zero.
            let per_tick = self.session.config.max_commands_per_peer_per_tick.max(1);
            let drain_ticks = self.max_peer_ingress_queue().div_ceil(per_tick) as u64;
            let stale_window = self
                .session
                .config
                .max_ticks_ahead_of_slowest
                .saturating_add(u64::from(self.session.config.tick_delay))
                .saturating_add(drain_ticks)
                .saturating_add(8);
            let now_tick = self.session.current_tick.0;
            self.peer_in_flight_seqs.retain(|_, sent_tick| {
                !sent_tick.is_some_and(|st| now_tick.saturating_sub(st.0) >= stale_window)
            });
        }
        for (&pid, &cseq) in &batch.stamped_focus_acquire_seqs {
            self.applied_peer_focus_acquire_seqs
                .entry(pid)
                .and_modify(|cur| *cur = (*cur).max(cseq))
                .or_insert(cseq);
        }
        // Keep sequence tracking maps bounded to currently active players on
        // both hosts and peers once `PlayerLeft` removes a departed player.
        let active_players = &self.session.players;
        self.applied_peer_seqs
            .retain(|pid, _| active_players.contains_key(pid));
        self.applied_peer_focus_acquire_seqs
            .retain(|pid, _| active_players.contains_key(pid));
        // Transition any JoinStamped peers now present in `session.players` to Active.
        if self.role == PlayerRole::Host {
            for track in self.host_peers_by_addr.values_mut() {
                if track.join_lifecycle == JoinLifecycle::JoinStamped
                    && self.session.players.contains_key(&track.player_id)
                {
                    track.join_lifecycle = JoinLifecycle::Active;
                }
            }
        }
        self.record_retained_batch(batch);
        Ok(Some(applied))
    }

    /// Executes all currently ready contiguous ticks (respecting `flush`).
    ///
    /// Note: when reporting periodic state fingerprints, prefer stepping one
    /// tick at a time via [`Self::step_next_tick`] followed immediately by
    /// [`Self::report_local_tick`] so each world hash pairs with its exact
    /// [`SessionState`] tick.
    pub fn drain_ready_ticks(&mut self, flush: bool) -> Result<Vec<AppliedBatch>, SessionError> {
        let mut out = Vec::new();
        while let Some(applied) = self.step_next_tick(flush)? {
            out.push(applied);
        }
        Ok(out)
    }

    /// Reports the local simulation's execution of `tick`, its step duration in
    /// microseconds (for adaptive pacing), and optional state fingerprint.
    ///
    /// Enforces `tick == self.session.current_tick` so a world hash from an
    /// earlier tick can never be paired with a later [`SessionState`].
    pub fn report_local_tick<T: Transport>(
        &mut self,
        transport: &mut T,
        tick: Tick,
        sim_step_us: u32,
        world_hash: Option<[u8; 32]>,
    ) -> Result<(), SessionError> {
        if tick != self.session.current_tick {
            return Err(SessionError::UnexpectedTick {
                expected: self.session.current_tick,
                actual: tick,
            });
        }
        self.local_step_us = sim_step_us.min(MAX_PACING_STEP_US);
        let is_fp_tick = self.session.config.fingerprint_interval > 0
            && tick.0 > 0
            && tick
                .0
                .is_multiple_of(self.session.config.fingerprint_interval);

        let fingerprint = world_hash.map(|wh| self.session.combined_fingerprint(wh));
        if let Some(fp) = fingerprint {
            // Always record latest executed tick fingerprint (for failover verification)
            // and periodic interval fingerprints (for drift checks).
            self.record_local_fingerprint(tick, fp);
            if is_fp_tick && self.role == PlayerRole::Host {
                self.last_reported_host_fp = Some((tick, fp));
            }
        }

        if self.role == PlayerRole::Peer && self.peer_phase == PeerConnectionPhase::Joined {
            self.pending_host_fingerprints.retain(|&t, _| t >= tick);
            if let Some(host_fp) = self.pending_host_fingerprints.remove(&tick)
                && let Some(local_fp) = fingerprint
                && !self.is_syncing()
                && local_fp != host_fp
            {
                if let Some(local_id) = self.local_player_id {
                    self.events.push_back(NodeEvent::DriftDetected {
                        player_id: local_id,
                        tick,
                        expected: host_fp,
                        actual: local_fp,
                    });
                }
                if !self.resync_requested {
                    self.resync_requested = true;
                    self.queue_peer_resync_request(transport, ResyncReason::DriftDetected);
                }
            }
            let ack_fp = if is_fp_tick { fingerprint } else { None };
            let ack_res = self.enqueue_peer_to_host(
                transport,
                WireMessage::TickAck {
                    epoch: self.session.epoch,
                    tick,
                    sim_step_us: self.local_step_us,
                    fingerprint: ack_fp,
                },
            );
            if !self.is_syncing() {
                ack_res?;
            }
        }
        Ok(())
    }

    fn contiguous_buffered_len(&self, start: Tick) -> usize {
        let mut count = 0usize;
        let mut cursor = start;
        while self.pending_batches.contains_key(&cursor) {
            count += 1;
            cursor = cursor.next();
        }
        count
    }

    fn record_local_fingerprint(&mut self, tick: Tick, fp: StateFingerprint) {
        self.local_fingerprints.insert(tick, fp);
        let cap = self
            .session
            .config
            .retained_batch_history
            .max((self.session.config.max_ticks_ahead_of_slowest as usize).saturating_add(8))
            .max(16);
        while self.local_fingerprints.len() > cap {
            self.local_fingerprints.pop_first();
        }
    }
}
