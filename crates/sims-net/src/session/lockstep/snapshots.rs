//! Snapshot transfer: queuing a peer's resync, and sending, receiving,
//! retrying and acknowledging chunked snapshots.

use super::*;

impl LockstepNode {
    /// Host-only: validates, compresses, and begins streaming a chunked REDB
    /// snapshot for a pending [`NodeEvent::SnapshotNeeded`] request.
    ///
    /// If the peer's transport hits backpressure, remaining chunks stay queued
    /// in an active transfer cursor and resume automatically on subsequent
    /// [`Self::poll`] / [`Self::advance_host_tick`] calls without losing the
    /// transfer.
    pub fn send_snapshot<T: Transport>(
        &mut self,
        transport: &mut T,
        snapshot_id: SnapshotId,
        world_hash: [u8; 32],
        redb_bytes: Vec<u8>,
        compression: SnapshotCompression,
        chunk_size: u32,
    ) -> Result<(), SessionError> {
        if self.role != PlayerRole::Host {
            return Err(SessionError::NotHost);
        }
        let req = self
            .pending_snapshots
            .get(&snapshot_id)
            .cloned()
            .ok_or(SessionError::UnknownSnapshot(snapshot_id))?;

        let at_tick = self.session.current_tick;
        let state_fingerprint = self.session.combined_fingerprint(world_hash);
        let envelope = SnapshotEnvelope {
            session: self.session.clone(),
            redb_bytes,
            stamped_command_seqs: self.applied_peer_seqs.clone(),
            stamped_focus_acquire_seqs: self.applied_peer_focus_acquire_seqs.clone(),
        };
        // Validate and compress BEFORE consuming the pending request.
        let sender = SnapshotSender::from_envelope(
            snapshot_id,
            self.session.epoch,
            at_tick,
            state_fingerprint,
            &envelope,
            compression,
            if chunk_size == 0 {
                DEFAULT_SNAPSHOT_CHUNK_BYTES
            } else {
                chunk_size
            },
        )?;

        self.pending_snapshots.remove(&snapshot_id);

        // Record snapshot tick and, if this peer's `PlayerJoined` has not yet
        // been queued (including retries after an earlier mid-game join snapshot
        // overflowed or failed), emit `PlayerJoined` strictly after `at_tick`
        // so joiners load `at_tick` and replay identically.
        if let Some(track) = self.host_peers_by_addr.get_mut(&req.peer) {
            if let PeerStatus::Syncing { snapshot_tick, .. } = &mut track.status {
                *snapshot_tick = Some(at_tick);
            }
            if let JoinLifecycle::PendingSnapshot {
                name,
                endpoint_hint,
                transport_addr,
            } = &track.join_lifecycle
            {
                let cmd = Command::PlayerJoined {
                    player_id: req.player_id,
                    name: name.clone(),
                    selected_sim: None,
                    camera_rotation: CameraRotation::NORTH,
                    endpoint_hint: endpoint_hint.clone(),
                    transport_addr: Some(transport_addr.clone()),
                };
                track.join_lifecycle = JoinLifecycle::JoinQueued;
                self.host_system_commands.push_back(cmd);
            }
        }

        // Stage any current-epoch batches already scheduled strictly after
        // `at_tick` (not yet executed locally by the host) onto the bounded
        // snapshot stream cursor so `pump_snapshot_txs` drains them strictly
        // AFTER `SnapshotHeader` and chunks under `SNAPSHOT_OUTBOUND_HIGH_WATER`
        // without risking a `MAX_PEER_OUTBOUND_QUEUE` overflow disconnect.
        let catchup_batches: VecDeque<TickBatch> = self
            .pending_batches
            .range(at_tick.next()..)
            .filter(|(_, b)| b.epoch == self.session.epoch)
            .map(|(_, b)| b.clone())
            .collect();
        self.active_snapshot_txs.retain(|_, tx| tx.peer != req.peer);
        self.active_snapshot_txs.insert(
            snapshot_id,
            ActiveSnapshotTx {
                peer: req.peer,
                sender,
                header_sent: false,
                next_chunk: 0,
                catchup_batches,
            },
        );
        self.pump_snapshot_txs(transport);
        self.flush_all_peer_outbound(transport);

        Ok(())
    }

    /// Host-only: aborts an in-progress or pending snapshot transfer.
    pub fn abort_snapshot(&mut self, snapshot_id: SnapshotId) -> bool {
        let a = self.pending_snapshots.remove(&snapshot_id).is_some();
        let b = self.active_snapshot_txs.remove(&snapshot_id).is_some();
        a || b
    }

    /// Host-only: aborts a failed snapshot transfer AND disconnects the
    /// affected peer cleanly with `Goodbye(SessionClosed)` so the peer exits
    /// its sync screen with an explicit error instead of stalling forever.
    pub fn fail_snapshot<T: Transport>(
        &mut self,
        transport: &mut T,
        snapshot_id: SnapshotId,
    ) -> bool {
        let peer = self
            .pending_snapshots
            .remove(&snapshot_id)
            .map(|req| req.peer)
            .or_else(|| {
                self.active_snapshot_txs
                    .remove(&snapshot_id)
                    .map(|tx| tx.peer)
            });
        let Some(peer) = peer else {
            return false;
        };
        let _ = transport.send(
            &peer,
            WireMessage::Goodbye {
                epoch: self.session.epoch,
                reason: LeaveReason::SessionClosed,
            },
        );
        let _ = transport.disconnect(&peer);
        self.handle_peer_disconnected(transport, peer, "snapshot transfer failed".to_owned());
        true
    }

    pub(super) fn on_request_snapshot(
        &mut self,
        from: PeerAddress,
        epoch: Epoch,
        reason: ResyncReason,
        _last_known_tick: Tick,
    ) {
        if self.role != PlayerRole::Host || epoch != self.session.epoch {
            return;
        }
        let Some(track) = self.host_peers_by_addr.get(&from) else {
            return;
        };
        // Deduplicate if an unanswered SnapshotNeeded request is already pending
        // for this peer; if an earlier transfer is actively streaming chunks
        // (e.g. peer overflowed or dropped its receiver), cancel the stale stream
        // and queue a fresh snapshot request!
        if let PeerStatus::Syncing { snapshot_id, .. } = track.status {
            if self.pending_snapshots.contains_key(&snapshot_id) {
                return;
            }
            self.active_snapshot_txs.remove(&snapshot_id);
        }
        let player_id = track.player_id;
        self.queue_host_resync(from, player_id, reason);
    }

    pub(super) fn on_snapshot_header<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        header: crate::snapshot::SnapshotHeader,
    ) {
        if self.role != PlayerRole::Peer || self.peer_phase != PeerConnectionPhase::Joined {
            return;
        }
        if self.host_addr.as_ref() != Some(&from) || header.epoch != self.session.epoch {
            return;
        }
        let sid = header.snapshot_id;
        // Ignore delayed duplicate or older headers from transfers that were
        // already accepted, retried, or superseded in this epoch.
        if self
            .highest_received_snapshot_id
            .is_some_and(|hi| sid <= hi)
        {
            return;
        }
        if let Some(expected_id) = self.awaiting_snapshot_id
            && sid < expected_id
        {
            return;
        }
        self.highest_received_snapshot_id = Some(sid);
        // A strictly newer authenticated snapshot header supersedes any older
        // in-flight receiver or staged install.
        if self.active_snapshot_rx.is_some() || self.pending_snapshot_install.is_some() {
            self.active_snapshot_rx = None;
            self.clear_pending_snapshot_install();
        }
        match SnapshotReceiver::new(header) {
            Ok(rx) => {
                let at_tick = rx.header().at_tick;
                let complete = rx.is_complete();
                self.pending_batches.retain(|&t, _| t > at_tick);
                self.peer_pending_resync = None;
                self.awaiting_snapshot_id = Some(sid);
                self.active_snapshot_rx = Some(rx);
                if complete {
                    self.finalize_active_snapshot(transport, sid);
                }
            }
            Err(error) => {
                self.events.push_back(NodeEvent::SnapshotFailed {
                    snapshot_id: sid,
                    error,
                });
                self.retry_or_abort_snapshot(transport, "invalid snapshot header");
            }
        }
    }

    pub(super) fn on_snapshot_chunk<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        chunk: crate::snapshot::SnapshotChunk,
    ) {
        if self.role != PlayerRole::Peer || self.peer_phase != PeerConnectionPhase::Joined {
            return;
        }
        if self.host_addr.as_ref() != Some(&from) {
            return;
        }
        let Some(rx) = self.active_snapshot_rx.as_mut() else {
            return;
        };
        let sid = rx.header().snapshot_id;
        // Silently ignore delayed chunks belonging to an older superseded
        // snapshot transfer so they cannot abort the newer active transfer.
        if chunk.snapshot_id < sid {
            return;
        }
        match rx.push_chunk(chunk) {
            Ok(complete) => {
                let received = rx.received_chunks();
                // Progress ACK only (`complete: false`): completion ACK is sent
                // ONLY after digest verification AND caller installation via
                // `confirm_snapshot_applied`.
                if let Some(host_addr) = self.host_addr.clone() {
                    let _ = transport.send(
                        &host_addr,
                        WireMessage::SnapshotAck {
                            epoch: self.session.epoch,
                            snapshot_id: sid,
                            received_chunks: received,
                            complete: false,
                        },
                    );
                }
                if complete {
                    self.finalize_active_snapshot(transport, sid);
                }
            }
            Err(error) => {
                self.active_snapshot_rx = None;
                self.awaiting_snapshot_id = None;
                self.events.push_back(NodeEvent::SnapshotFailed {
                    snapshot_id: sid,
                    error,
                });
                self.retry_or_abort_snapshot(transport, "invalid snapshot chunk");
            }
        }
    }

    fn finalize_active_snapshot<T: Transport>(&mut self, transport: &mut T, sid: SnapshotId) {
        let Some(rx) = self.active_snapshot_rx.take() else {
            return;
        };
        let total_chunks = rx.header().total_chunks;
        match rx.finish_envelope() {
            Ok(completed) => {
                if let Err(cfg_err) = completed.envelope.session.config.validate() {
                    self.awaiting_snapshot_id = None;
                    self.events.push_back(NodeEvent::SnapshotFailed {
                        snapshot_id: sid,
                        error: SnapshotError::Envelope(crate::error::ProtocolError::Decode(
                            cfg_err.to_string(),
                        )),
                    });
                    self.retry_or_abort_snapshot(transport, "invalid session config in snapshot");
                    return;
                }
                let at_tick = completed.at_tick;
                let state_fingerprint = completed.state_fingerprint;
                // Keep peer syncing until caller installs `redb_bytes` and calls
                // `confirm_snapshot_applied`.
                self.pending_snapshot_install = Some(PendingSnapshotInstall {
                    snapshot_id: sid,
                    at_tick,
                    session: completed.envelope.session,
                    stamped_command_seqs: completed.envelope.stamped_command_seqs,
                    stamped_focus_acquire_seqs: completed.envelope.stamped_focus_acquire_seqs,
                    total_chunks,
                });
                self.events.push_back(NodeEvent::ApplySnapshot {
                    snapshot_id: sid,
                    at_tick,
                    state_fingerprint,
                    redb_bytes: completed.envelope.redb_bytes,
                });
            }
            Err(error) => {
                self.awaiting_snapshot_id = None;
                self.events.push_back(NodeEvent::SnapshotFailed {
                    snapshot_id: sid,
                    error,
                });
                // Keep peer syncing and re-request a valid snapshot instead of
                // unblocking stale state!
                self.retry_or_abort_snapshot(transport, "snapshot verification failed");
            }
        }
    }

    pub(super) fn retry_or_abort_snapshot<T: Transport>(
        &mut self,
        transport: &mut T,
        reason: &str,
    ) {
        self.resync_requested = true;
        self.awaiting_snapshot_id = None;
        self.snapshot_retry_count = self.snapshot_retry_count.saturating_add(1);
        if self.snapshot_retry_count > MAX_SNAPSHOT_RETRIES {
            self.peer_pending_resync = None;
            self.peer_pending_snapshot_ack = None;
            if let Some(host_addr) = self.host_addr.clone() {
                let _ = transport.disconnect(&host_addr);
            }
            self.events.push_back(NodeEvent::SessionEnded {
                reason: format!("snapshot recovery failed after retries: {reason}"),
            });
            return;
        }
        self.queue_peer_resync_request(transport, ResyncReason::DriftDetected);
    }

    pub(super) fn on_snapshot_ack(
        &mut self,
        from: PeerAddress,
        epoch: Epoch,
        snapshot_id: SnapshotId,
        complete: bool,
    ) {
        if self.role != PlayerRole::Host || epoch != self.session.epoch || !complete {
            return;
        }
        if let Some(track) = self.host_peers_by_addr.get_mut(&from)
            && let PeerStatus::Syncing {
                snapshot_id: sid,
                snapshot_tick,
                ..
            } = track.status
            && sid == snapshot_id
        {
            track.status = PeerStatus::Ready;
            let at = snapshot_tick.unwrap_or(self.session.current_tick);
            track.last_acked_tick = at;
            if track.last_sent_tick < at {
                track.last_sent_tick = at;
            }
        }
    }

    pub(super) fn pump_snapshot_txs<T: Transport>(&mut self, transport: &mut T) {
        let sids: Vec<SnapshotId> = self.active_snapshot_txs.keys().copied().collect();
        let mut completed = Vec::new();
        for sid in sids {
            let Some(mut tx) = self.active_snapshot_txs.remove(&sid) else {
                continue;
            };
            if !self.host_peers_by_addr.contains_key(&tx.peer) {
                continue;
            }
            // First flush existing outbound frames so we have maximum room.
            self.flush_peer_outbound(transport, &tx.peer);
            if !self.host_peers_by_addr.contains_key(&tx.peer) {
                continue;
            }

            if !tx.header_sent {
                let can_queue = self
                    .host_peers_by_addr
                    .get(&tx.peer)
                    .is_some_and(|t| t.outbound.len() < SNAPSHOT_OUTBOUND_HIGH_WATER);
                if can_queue {
                    let hdr = tx.sender.header().clone();
                    tx.header_sent = true;
                    self.enqueue_peer_message(
                        transport,
                        &tx.peer,
                        WireMessage::SnapshotHeader(hdr),
                    );
                }
            }

            if tx.header_sent {
                let total_chunks = tx.sender.header().total_chunks;
                while tx.next_chunk < total_chunks {
                    let can_queue = self
                        .host_peers_by_addr
                        .get(&tx.peer)
                        .is_some_and(|t| t.outbound.len() < SNAPSHOT_OUTBOUND_HIGH_WATER);
                    if !can_queue {
                        break;
                    }
                    let Some(chunk) = tx.sender.chunk(tx.next_chunk) else {
                        break;
                    };
                    tx.next_chunk = tx.next_chunk.saturating_add(1);
                    self.enqueue_peer_message(
                        transport,
                        &tx.peer,
                        WireMessage::SnapshotChunk(chunk),
                    );
                    if !self.host_peers_by_addr.contains_key(&tx.peer) {
                        break;
                    }
                }
                if tx.next_chunk >= total_chunks {
                    while let Some(batch) = tx.catchup_batches.front() {
                        let can_queue = self
                            .host_peers_by_addr
                            .get(&tx.peer)
                            .is_some_and(|t| t.outbound.len() < SNAPSHOT_OUTBOUND_HIGH_WATER);
                        if !can_queue {
                            break;
                        }
                        let tick = batch.tick;
                        let batch = tx.catchup_batches.pop_front().expect("checked front");
                        if let Some(track) = self.host_peers_by_addr.get_mut(&tx.peer)
                            && tick > track.last_sent_tick
                        {
                            track.last_sent_tick = tick;
                        }
                        self.enqueue_peer_message(
                            transport,
                            &tx.peer,
                            WireMessage::TickBatch(batch),
                        );
                        if !self.host_peers_by_addr.contains_key(&tx.peer) {
                            break;
                        }
                    }
                    if tx.catchup_batches.is_empty() {
                        completed.push(sid);
                        continue;
                    }
                }
            }

            if self.host_peers_by_addr.contains_key(&tx.peer) {
                self.active_snapshot_txs.insert(sid, tx);
            }
        }
        let _ = completed;
    }

    pub(super) fn queue_host_resync(
        &mut self,
        peer: PeerAddress,
        player_id: PlayerId,
        reason: ResyncReason,
    ) {
        self.active_snapshot_txs.retain(|_, tx| tx.peer != peer);
        self.pending_snapshots.retain(|_, req| req.peer != peer);
        let sid = self.allocate_snapshot_id();
        if let Some(track) = self.host_peers_by_addr.get_mut(&peer) {
            track.status = PeerStatus::Syncing {
                snapshot_id: sid,
                reason,
                snapshot_tick: None,
            };
        }
        self.pending_snapshots.insert(
            sid,
            PendingSnapshotRequest {
                peer: peer.clone(),
                player_id,
            },
        );
        self.events.push_back(NodeEvent::SnapshotNeeded {
            peer,
            player_id,
            snapshot_id: sid,
            reason,
        });
    }

    pub(super) fn allocate_snapshot_id(&mut self) -> SnapshotId {
        let id = SnapshotId(self.next_snapshot_id);
        self.next_snapshot_id = self.next_snapshot_id.saturating_add(1);
        id
    }
}
