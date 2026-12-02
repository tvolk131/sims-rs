//! The host's tick: sequencing commands into batches, pacing, fingerprints,
//! and the roster.

use super::*;

impl LockstepNode {
    /// Like [`Self::advance_host_tick`], optionally trying to stamp one staged
    /// local host command (`local_command`) directly into the scheduled batch
    /// only if pacing, per-peer quota, FIFO ordering, and the encoded batch
    /// byte budget all allow stamping it right now. Returns `(result, stamped)`:
    /// when `stamped` is `false`, `local_command` was NOT queued into
    /// `host_pending_commands` and stays cancellable by the caller.
    pub fn advance_host_tick_with_local_command<T: Transport>(
        &mut self,
        transport: &mut T,
        local_command: Option<Command>,
    ) -> Result<(HostStepResult, bool), SessionError> {
        if self.role != PlayerRole::Host {
            return Err(SessionError::NotHost);
        }

        // First drain any pending outbound frames or snapshot chunks.
        self.pump_snapshot_txs(transport);
        self.flush_all_peer_outbound(transport);

        // Adaptive pacing: do not outrun the slowest ready peer past the window.
        let mut slowest: Option<(PlayerId, Tick)> = None;
        for track in self.host_peers_by_addr.values() {
            if !matches!(track.status, PeerStatus::Ready) {
                continue;
            }
            match slowest {
                None => slowest = Some((track.player_id, track.last_acked_tick)),
                Some((_, cur)) if track.last_acked_tick < cur => {
                    slowest = Some((track.player_id, track.last_acked_tick));
                }
                _ => {}
            }
        }
        if let Some((slowest_peer, slowest_tick)) = slowest {
            let lead = self
                .next_schedule_tick
                .checked_sub(slowest_tick)
                .unwrap_or(0);
            if lead > self.session.config.max_ticks_ahead_of_slowest {
                return Ok((
                    HostStepResult::WaitingForSlowestPeer {
                        slowest_peer,
                        slowest_tick,
                    },
                    false,
                ));
            }
        }

        let tick = self.next_schedule_tick;
        let pacing_hint_ms = self.compute_host_pacing_ms();
        self.smoothed_pacing_ms = pacing_hint_ms;
        let host_fingerprint = self.last_reported_host_fp.take();

        let mut batch = TickBatch {
            epoch: self.session.epoch,
            tick,
            commands: Vec::new(),
            pacing_hint_ms,
            host_fingerprint,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
        };
        let mut seq = 0u32;
        let max_batch_bytes = MAX_WIRE_FRAME_BYTES.saturating_sub(BATCH_FRAME_HEADROOM);

        // 1. Host system membership/failover commands first, in FIFO order,
        //    also budgeted against `max_batch_bytes` so a batch can never exceed
        //    the wire frame limit even under simultaneous tick-0 joins.
        let host_id = self.session.host_id;
        let mut stamped_joins: Vec<PlayerId> = Vec::new();
        let mut byte_deferred = false;
        while let Some(cmd) = self.host_system_commands.pop_front() {
            let join_pid = match &cmd {
                Command::PlayerJoined { player_id, .. } => Some(*player_id),
                _ => None,
            };
            batch.commands.push(StampedCommand {
                tick,
                sequence: seq,
                issuer: host_id,
                command: cmd,
            });
            let encoded_ok = encode_payload(&WireMessage::TickBatch(batch.clone()))
                .is_ok_and(|bytes| bytes.len() <= max_batch_bytes);
            if !encoded_ok && batch.commands.len() > 1 {
                let popped = batch.commands.pop().expect("just pushed");
                self.host_system_commands.push_front(popped.command);
                byte_deferred = true;
                break;
            }
            if let Some(pid) = join_pid {
                stamped_joins.push(pid);
            }
            seq = seq.saturating_add(1);
        }

        // 2. Player commands in exact FIFO host receipt order, respecting both
        //    per-peer per-tick quota AND encoded wire-frame size budget.
        let per_peer_cap = self.session.config.max_commands_per_peer_per_tick.max(1);
        let mut taken_per_peer: BTreeMap<PlayerId, usize> = BTreeMap::new();
        let mut deferred: VecDeque<(PlayerId, Option<CommandSeq>, Command)> = VecDeque::new();
        let mut dropped_oversized: Vec<(PlayerId, CommandSeq)> = Vec::new();

        while let Some((player_id, client_seq, cmd)) = self.host_pending_commands.pop_front() {
            let taken = taken_per_peer.get(&player_id).copied().unwrap_or(0);
            if taken >= per_peer_cap {
                deferred.push_back((player_id, client_seq, cmd));
                continue;
            }
            let is_focus_acquire = matches!(cmd, Command::AcquireFocusPause { .. });
            let candidate = StampedCommand {
                tick,
                sequence: seq,
                issuer: player_id,
                command: cmd,
            };
            batch.commands.push(candidate);
            let prev_stamped_seq = client_seq.map(|cseq| {
                let prev = batch.stamped_command_seqs.get(&player_id).copied();
                batch
                    .stamped_command_seqs
                    .entry(player_id)
                    .and_modify(|cur| *cur = (*cur).max(cseq))
                    .or_insert(cseq);
                prev
            });
            let prev_focus_acquire_seq = client_seq.filter(|_| is_focus_acquire).map(|cseq| {
                let prev = batch.stamped_focus_acquire_seqs.get(&player_id).copied();
                batch
                    .stamped_focus_acquire_seqs
                    .entry(player_id)
                    .and_modify(|cur| *cur = (*cur).max(cseq))
                    .or_insert(cseq);
                prev
            });
            let encoded_ok = encode_payload(&WireMessage::TickBatch(batch.clone()))
                .is_ok_and(|bytes| bytes.len() <= max_batch_bytes);
            if !encoded_ok {
                let popped = batch.commands.pop().expect("just pushed");
                if let Some(prev) = prev_stamped_seq {
                    match prev {
                        Some(old) => {
                            batch.stamped_command_seqs.insert(player_id, old);
                        }
                        None => {
                            batch.stamped_command_seqs.remove(&player_id);
                        }
                    }
                }
                if let Some(prev) = prev_focus_acquire_seq {
                    match prev {
                        Some(old) => {
                            batch.stamped_focus_acquire_seqs.insert(player_id, old);
                        }
                        None => {
                            batch.stamped_focus_acquire_seqs.remove(&player_id);
                        }
                    }
                }
                if batch.commands.is_empty() {
                    // Single command alone exceeds `max_batch_bytes`: drop it
                    // rather than head-of-line blocking the entire session forever.
                    if let Some(count) = self.host_peer_queued_counts.get_mut(&player_id) {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            self.host_peer_queued_counts.remove(&player_id);
                        }
                    }
                    if let Some(cseq) = client_seq {
                        dropped_oversized.push((player_id, cseq));
                    }
                    continue;
                }
                deferred.push_back((popped.issuer, client_seq, popped.command));
                // Preserve exact FIFO order for remaining commands in queue.
                while let Some(rest) = self.host_pending_commands.pop_front() {
                    deferred.push_back(rest);
                }
                byte_deferred = true;
                break;
            }
            seq = seq.saturating_add(1);
            taken_per_peer.insert(player_id, taken + 1);
            if let Some(count) = self.host_peer_queued_counts.get_mut(&player_id) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    self.host_peer_queued_counts.remove(&player_id);
                }
            }
        }
        self.host_pending_commands = deferred;
        for (pid, cseq) in dropped_oversized {
            if let Some(addr) = self
                .host_peers_by_addr
                .iter()
                .find(|(_, t)| t.player_id == pid)
                .map(|(a, _)| a.clone())
            {
                self.enqueue_peer_message(
                    transport,
                    &addr,
                    WireMessage::CommandDropped {
                        epoch: self.session.epoch,
                        seq: cseq,
                    },
                );
            }
        }

        // 3. Optional staged local host command: stamp directly only when no
        //    earlier commands were byte-deferred, the host has no earlier
        //    deferred commands and still has per-tick quota room, and the
        //    encoded batch stays within `max_batch_bytes`.
        let mut local_cmd_stamped = false;
        if let Some(cmd) = local_command
            && !cmd.is_system_membership()
            && !byte_deferred
            && let Some(local_id) = self.local_player_id
            && !self
                .host_pending_commands
                .iter()
                .any(|(pid, _, _)| *pid == local_id)
        {
            let taken = taken_per_peer.get(&local_id).copied().unwrap_or(0);
            if taken < per_peer_cap {
                batch.commands.push(StampedCommand {
                    tick,
                    sequence: seq,
                    issuer: local_id,
                    command: cmd,
                });
                let encoded_ok = encode_payload(&WireMessage::TickBatch(batch.clone()))
                    .is_ok_and(|bytes| bytes.len() <= max_batch_bytes);
                if encoded_ok {
                    local_cmd_stamped = true;
                } else {
                    let _ = batch.commands.pop();
                }
            }
        }

        // Mark stamped joins so a subsequent disconnect always emits PlayerLeft.
        for pid in stamped_joins {
            for track in self.host_peers_by_addr.values_mut() {
                if track.player_id == pid && track.join_lifecycle == JoinLifecycle::JoinQueued {
                    track.join_lifecycle = JoinLifecycle::JoinStamped;
                }
            }
        }

        self.next_schedule_tick = tick.next();
        self.record_retained_batch(batch.clone());
        self.pending_batches.insert(tick, batch.clone());

        // Queue batch onto every tracked peer's ordered outbound pipeline.
        // While a peer has an active snapshot transfer (header, chunks, or
        // catch-up batches still draining), append newly scheduled live ticks
        // behind `tx.catchup_batches` so live ticks can never overtake the
        // snapshot or earlier catch-up ticks under backpressure and strand
        // the syncing peer.
        let max_catchup = self
            .session
            .config
            .max_buffered_batches()
            .max(MAX_PEER_OUTBOUND_QUEUE);
        let recipients: Vec<PeerAddress> = self.host_peers_by_addr.keys().cloned().collect();
        for addr in recipients {
            if let Some(tx) = self
                .active_snapshot_txs
                .values_mut()
                .find(|tx| tx.peer == addr)
            {
                if tx.catchup_batches.len() >= max_catchup {
                    let _ = transport.disconnect(&addr);
                    self.remove_host_peer(addr, LeaveReason::Disconnected);
                } else {
                    tx.catchup_batches.push_back(batch.clone());
                }
                continue;
            }
            if let Some(track) = self.host_peers_by_addr.get_mut(&addr) {
                track.last_sent_tick = tick;
            }
            self.enqueue_peer_message(transport, &addr, WireMessage::TickBatch(batch.clone()));
        }

        Ok((HostStepResult::Scheduled(batch), local_cmd_stamped))
    }
}

impl LockstepNode {
    pub(super) fn max_peer_ingress_queue(&self) -> usize {
        self.session
            .config
            .max_commands_per_peer_per_tick
            .saturating_mul(4)
            .max(32)
    }

    pub(super) fn single_command_fits_batch(&self, issuer: PlayerId, command: &Command) -> bool {
        let max_batch_bytes = MAX_WIRE_FRAME_BYTES.saturating_sub(BATCH_FRAME_HEADROOM);
        let mut stamped_command_seqs = BTreeMap::new();
        stamped_command_seqs.insert(issuer, CommandSeq(u64::MAX));
        let mut stamped_focus_acquire_seqs = BTreeMap::new();
        if matches!(command, Command::AcquireFocusPause { .. }) {
            stamped_focus_acquire_seqs.insert(issuer, CommandSeq(u64::MAX));
        }
        let probe = TickBatch {
            epoch: self.session.epoch,
            tick: self.next_schedule_tick,
            commands: vec![StampedCommand {
                tick: self.next_schedule_tick,
                sequence: u32::MAX,
                issuer,
                command: command.clone(),
            }],
            pacing_hint_ms: u32::MAX,
            host_fingerprint: Some((Tick(u64::MAX), StateFingerprint([0xff; 32]))),
            stamped_command_seqs,
            stamped_focus_acquire_seqs,
        };
        encode_payload(&WireMessage::TickBatch(probe))
            .is_ok_and(|bytes| bytes.len() <= max_batch_bytes)
    }

    pub(super) fn check_host_fingerprint<T: Transport>(
        &mut self,
        transport: &mut T,
        fp_tick: Tick,
        host_fp: StateFingerprint,
    ) {
        if self.is_syncing() {
            return;
        }
        if let Some(&local_fp) = self.local_fingerprints.get(&fp_tick) {
            if local_fp != host_fp {
                if let Some(local_id) = self.local_player_id {
                    self.events.push_back(NodeEvent::DriftDetected {
                        player_id: local_id,
                        tick: fp_tick,
                        expected: host_fp,
                        actual: local_fp,
                    });
                }
                if !self.resync_requested {
                    self.resync_requested = true;
                    self.queue_peer_resync_request(transport, ResyncReason::DriftDetected);
                }
            }
        } else if fp_tick > self.session.current_tick {
            self.pending_host_fingerprints.insert(fp_tick, host_fp);
            let cap = self.session.config.max_buffered_batches().max(32);
            while self.pending_host_fingerprints.len() > cap {
                self.pending_host_fingerprints.pop_first();
            }
        }
    }

    pub(super) fn enqueue_host_command(
        &mut self,
        player_id: PlayerId,
        client_seq: Option<CommandSeq>,
        command: Command,
    ) -> bool {
        let max_queued = self.max_peer_ingress_queue();
        let current = self
            .host_peer_queued_counts
            .get(&player_id)
            .copied()
            .unwrap_or(0);
        if current >= max_queued {
            return false;
        }
        self.host_peer_queued_counts.insert(player_id, current + 1);
        self.host_pending_commands
            .push_back((player_id, client_seq, command));
        true
    }

    pub(super) fn allocate_provisional_player_id(&mut self) -> PlayerId {
        if self.host_next_player_id < self.session.next_player_id {
            self.host_next_player_id = self.session.next_player_id;
        }
        let id = PlayerId(self.host_next_player_id);
        self.host_next_player_id = self.host_next_player_id.saturating_add(1);
        id
    }

    pub(super) fn allocate_snapshot_id(&mut self) -> SnapshotId {
        let id = SnapshotId(self.next_snapshot_id);
        self.next_snapshot_id = self.next_snapshot_id.saturating_add(1);
        id
    }

    pub(super) fn reserved_unapplied_joins(&self) -> usize {
        self.host_peers_by_addr
            .values()
            .filter(|t| !self.session.players.contains_key(&t.player_id))
            .count()
    }

    pub(super) fn contiguous_buffered_len(&self, start: Tick) -> usize {
        let mut count = 0usize;
        let mut cursor = start;
        while self.pending_batches.contains_key(&cursor) {
            count += 1;
            cursor = cursor.next();
        }
        count
    }

    fn compute_host_pacing_ms(&self) -> u32 {
        let base_period = self.session.time.speed.period_ms().max(1);
        let mut slowest_us = self.local_step_us.min(MAX_PACING_STEP_US);
        for track in self.host_peers_by_addr.values() {
            if matches!(track.status, PeerStatus::Ready) {
                slowest_us = slowest_us.max(track.reported_step_us.min(MAX_PACING_STEP_US));
            }
        }
        // Convert microseconds to milliseconds with 25% headroom (integer math).
        let slowest_ms = slowest_us.saturating_mul(5).div_ceil(4000);
        let target = base_period.max(slowest_ms);
        // Deterministic integer EWMA: (3 * prev + target) / 4, bounded below by target
        // when slowing down so we never outrun the slowest machine.
        if target >= self.smoothed_pacing_ms {
            target
        } else {
            (self
                .smoothed_pacing_ms
                .saturating_mul(3)
                .saturating_add(target))
                / 4
        }
    }

    pub(super) fn record_local_fingerprint(&mut self, tick: Tick, fp: StateFingerprint) {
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

    pub(super) fn record_retained_batch(&mut self, batch: TickBatch) {
        let cap = self.session.config.retained_batch_history;
        if cap == 0 {
            return;
        }
        self.retained_batches.insert(batch.tick, batch);
        while self.retained_batches.len() > cap {
            self.retained_batches.pop_first();
        }
    }

    pub(super) fn build_host_roster(&self) -> Vec<PeerRosterEntry> {
        let mut acks: BTreeMap<PlayerId, (Tick, u32)> = BTreeMap::new();
        for track in self.host_peers_by_addr.values() {
            acks.insert(
                track.player_id,
                (track.last_acked_tick, track.reported_step_us),
            );
        }
        self.session
            .players
            .values()
            .map(|p| {
                let (last_acked_tick, reported_step_us) = acks
                    .get(&p.player_id)
                    .copied()
                    .unwrap_or((self.session.current_tick, self.local_step_us));
                PeerRosterEntry {
                    player_id: p.player_id,
                    name: p.name.clone(),
                    role: p.role,
                    endpoint_hint: p.endpoint_hint.clone(),
                    mode: p.mode,
                    selected_sim: p.selected_sim,
                    camera_rotation: p.camera_rotation.normalized(),
                    last_acked_tick,
                    reported_step_us,
                }
            })
            .collect()
    }
}
