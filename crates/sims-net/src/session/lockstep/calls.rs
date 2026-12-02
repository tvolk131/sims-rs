//! The caller-facing calls: hello, submitting commands, confirming snapshots,
//! leaving, polling and the host's tick.

use super::*;

impl LockstepNode {
    /// Initiates a peer's `Hello` handshake over `transport`.
    pub fn send_hello<T: Transport>(&mut self, transport: &mut T) -> Result<(), SessionError> {
        if self.role != PlayerRole::Peer {
            return Err(SessionError::NotPeer);
        }
        let Some(host_addr) = self.host_addr.clone() else {
            return Err(SessionError::NotPeer);
        };
        transport.send(
            &host_addr,
            WireMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                player_name: self.local_name.clone(),
                manifest: self.manifest,
                endpoint_hint: self.local_endpoint_hint.clone(),
                build: self.build,
            },
        )?;
        self.hello_sent = true;
        Ok(())
    }

    /// Submits a local player [`Command`].
    ///
    /// - On the host, queues directly into the FIFO command queue (bounded by
    ///   per-peer ingress limit).
    /// - On a peer, sends [`WireMessage::SubmitCommand`] to the host with a
    ///   monotonic [`CommandSeq`].
    pub fn submit_command<T: Transport>(
        &mut self,
        transport: &mut T,
        command: Command,
    ) -> Result<(), SessionError> {
        self.submit_command_tracked(transport, command).map(|_| ())
    }

    /// Like [`Self::submit_command`], returning the peer [`CommandSeq`] assigned
    /// to a peer submission (`None` on host, where ingress enqueue is immediate)
    /// so callers can reconcile [`NodeEvent::CommandDropped`].
    pub fn submit_command_tracked<T: Transport>(
        &mut self,
        transport: &mut T,
        command: Command,
    ) -> Result<Option<CommandSeq>, SessionError> {
        if command.is_system_membership() {
            return Err(SessionError::NotHost);
        }
        match self.role {
            PlayerRole::Host => {
                let id = self.local_player_id.ok_or(SessionError::UnassignedPlayer)?;
                if !self.single_command_fits_batch(id, &command) {
                    let max_batch_bytes = MAX_WIRE_FRAME_BYTES.saturating_sub(BATCH_FRAME_HEADROOM);
                    return Err(TransportError::Protocol(
                        crate::error::ProtocolError::FrameTooLarge {
                            len: MAX_WIRE_FRAME_BYTES,
                            max: max_batch_bytes,
                        },
                    )
                    .into());
                }
                if !self.enqueue_host_command(id, None, command) {
                    return Err(
                        TransportError::Backpressure(format!("host queue full for {id}")).into(),
                    );
                }
                Ok(None)
            }
            PlayerRole::Peer => {
                let Some(id) = self.local_player_id else {
                    return Err(SessionError::UnassignedPlayer);
                };
                if !self.single_command_fits_batch(id, &command) {
                    let max_batch_bytes = MAX_WIRE_FRAME_BYTES.saturating_sub(BATCH_FRAME_HEADROOM);
                    return Err(TransportError::Protocol(
                        crate::error::ProtocolError::FrameTooLarge {
                            len: MAX_WIRE_FRAME_BYTES,
                            max: max_batch_bytes,
                        },
                    )
                    .into());
                }
                let seq = self.next_command_seq;
                self.peer_in_flight_seqs.insert(seq, None);
                if let Err(err) = self.enqueue_peer_to_host(
                    transport,
                    WireMessage::SubmitCommand {
                        epoch: self.session.epoch,
                        seq,
                        command,
                    },
                ) {
                    self.peer_in_flight_seqs.remove(&seq);
                    return Err(err);
                }
                self.next_command_seq = seq.next();
                Ok(Some(seq))
            }
        }
    }

    /// Remaining local command queue slots before backpressure would reject a
    /// new command submission for the local player. Callers submitting
    /// multi-command drags/fills can check this upfront to avoid enqueuing a
    /// partial prefix.
    pub fn local_command_queue_headroom(&self) -> usize {
        match self.role {
            PlayerRole::Host => {
                let Some(id) = self.local_player_id else {
                    return 0;
                };
                let max_queued = self.max_peer_ingress_queue();
                let current = self.host_peer_queued_counts.get(&id).copied().unwrap_or(0);
                max_queued.saturating_sub(current)
            }
            PlayerRole::Peer => {
                if !self.is_ready_for_commands()
                    || self.local_player_id.is_none()
                    || self.host_addr.is_none()
                {
                    return 0;
                }
                let outbound_room =
                    MAX_PEER_OUTBOUND_QUEUE.saturating_sub(self.peer_outbound.len());
                let host_ingress_room = self
                    .max_peer_ingress_queue()
                    .saturating_sub(self.peer_in_flight_seqs.len());
                outbound_room.min(host_ingress_room)
            }
        }
    }

    /// Peer-only: inspects the pending snapshot's authoritative [`SessionState`]
    /// before [`Self::confirm_snapshot_applied`] installs it and sends the
    /// completion ACK, allowing callers to transactionally verify/stage the VM
    /// snapshot first.
    pub fn pending_snapshot_session(&self, snapshot_id: SnapshotId) -> Option<&SessionState> {
        self.pending_snapshot_install
            .as_ref()
            .filter(|p| p.snapshot_id == snapshot_id)
            .map(|p| &p.session)
    }

    /// Clears any staged snapshot install together with any queued
    /// [`NodeEvent::ApplySnapshot`] still sitting in `self.events` from the
    /// same `poll()` pass so a superseded snapshot (e.g. final chunk followed
    /// immediately by `HostTakeover`, promotion, or resync reset) can never
    /// disconnect the peer on a missing pending session.
    pub(super) fn clear_pending_snapshot_install(&mut self) {
        self.pending_snapshot_install = None;
        self.events
            .retain(|ev| !matches!(ev, NodeEvent::ApplySnapshot { .. }));
    }

    /// Confirms that the caller has finished loading the REDB snapshot emitted
    /// via [`NodeEvent::ApplySnapshot`], atomically installing the snapshot's
    /// [`SessionState`], unblocking tick stepping, and acknowledging completion
    /// to the host.
    pub fn confirm_snapshot_applied<T: Transport>(
        &mut self,
        transport: &mut T,
        snapshot_id: SnapshotId,
    ) -> Result<(), SessionError> {
        if self.role != PlayerRole::Peer {
            return Err(SessionError::NotPeer);
        }
        let Some(pending) = self.pending_snapshot_install.as_ref() else {
            return Err(SessionError::UnknownSnapshot(snapshot_id));
        };
        if pending.snapshot_id != snapshot_id {
            return Err(SessionError::UnknownSnapshot(snapshot_id));
        }
        let pending = self
            .pending_snapshot_install
            .take()
            .ok_or(SessionError::UnknownSnapshot(snapshot_id))?;

        let at_tick = pending.at_tick;
        self.session = pending.session;
        self.session.current_tick = at_tick;
        self.applied_peer_seqs = pending.stamped_command_seqs;
        self.applied_peer_focus_acquire_seqs = pending.stamped_focus_acquire_seqs;
        self.last_snapshot_stamped_seq = self
            .local_player_id
            .and_then(|id| self.applied_peer_seqs.get(&id).copied());
        self.last_snapshot_stamped_focus_acquire_seq = self
            .local_player_id
            .and_then(|id| self.applied_peer_focus_acquire_seqs.get(&id).copied());
        // Only retire commands explicitly stamped into this snapshot. Any
        // newer submitted commands may still be sitting in host ingress
        // (`host_pending_commands`) waiting to be stamped on a post-snapshot
        // tick; silently lost commands still age out via `step_next_tick`.
        if let Some(stamped) = self.last_snapshot_stamped_seq {
            self.peer_in_flight_seqs.retain(|&seq, _| seq > stamped);
        }
        // Drop buffered batches at or before `at_tick`; keep strictly newer batches.
        self.pending_batches.retain(|&t, _| t > at_tick);
        // Drop any pre-snapshot `TickAck` still queued in `peer_outbound` so
        // it cannot flush behind the priority `SnapshotAck(complete=true)` and
        // trigger a spurious second drift resync on the host.
        self.peer_outbound
            .retain(|msg| !matches!(msg, WireMessage::TickAck { .. }));
        self.local_fingerprints.clear();
        self.pending_host_fingerprints.clear();
        self.awaiting_snapshot_id = None;
        self.resync_requested = false;
        self.peer_pending_resync = None;
        self.snapshot_retry_count = 0;
        self.primed = false;

        // Queue completion ACK onto the dedicated high-priority peer control
        // slot so even a saturated `peer_outbound` can never drop it and
        // strand the host in Syncing.
        self.queue_peer_snapshot_complete_ack(transport, snapshot_id, pending.total_chunks);
        Ok(())
    }

    /// Peer-only: returns this peer's highest [`CommandSeq`] stamped into any
    /// batch at `<= at_tick` in the most recently confirmed snapshot, if any.
    pub fn last_snapshot_stamped_seq(&self) -> Option<CommandSeq> {
        self.last_snapshot_stamped_seq
    }

    /// Peer-only: returns this peer's highest [`Command::AcquireFocusPause`]
    /// [`CommandSeq`] stamped into any batch at `<= at_tick` in the most
    /// recently confirmed snapshot, if any.
    pub fn last_snapshot_stamped_focus_acquire_seq(&self) -> Option<CommandSeq> {
        self.last_snapshot_stamped_focus_acquire_seq
    }

    /// Returns the local player's highest applied [`Command::AcquireFocusPause`]
    /// [`CommandSeq`] observed up through `session.current_tick`, if any.
    pub fn applied_local_focus_acquire_seq(&self) -> Option<CommandSeq> {
        self.local_player_id
            .and_then(|id| self.applied_peer_focus_acquire_seqs.get(&id).copied())
    }

    /// Peer-only: signals that the currently awaited failover host candidate
    /// could not be reached (e.g. caller timeout), deterministically advancing
    /// to the next surviving host candidate or ending the session.
    pub fn failover_candidate_unreachable<T: Transport>(&mut self, transport: &mut T) {
        if self.role != PlayerRole::Peer {
            return;
        }
        if let PeerConnectionPhase::AwaitingFailover { expected_host, .. } = self.peer_phase {
            self.failed_host_candidates.insert(expected_host);
            self.advance_failover_candidate(transport);
        }
    }

    /// Gracefully leaves the session, notifying peers/host via `Goodbye`.
    pub fn leave_gracefully<T: Transport>(
        &mut self,
        transport: &mut T,
    ) -> Result<(), SessionError> {
        let msg = WireMessage::Goodbye {
            epoch: self.session.epoch,
            reason: if self.role == PlayerRole::Host {
                LeaveReason::HostDisconnected
            } else {
                LeaveReason::Voluntary
            },
        };
        match self.role {
            PlayerRole::Host => {
                let addrs: Vec<PeerAddress> = self.host_peers_by_addr.keys().cloned().collect();
                for addr in addrs {
                    let _ = transport.send(&addr, msg.clone());
                    let _ = transport.disconnect(&addr);
                }
            }
            PlayerRole::Peer => {
                if let Some(host_addr) = self.host_addr.clone() {
                    let _ = transport.send(&host_addr, msg);
                    let _ = transport.disconnect(&host_addr);
                }
            }
        }
        Ok(())
    }

    /// Polls `transport` for incoming events and messages, flushes any pending
    /// outbound retries and active snapshot chunk streams, and queues
    /// [`NodeEvent`]s.
    pub fn poll<T: Transport>(&mut self, transport: &mut T) {
        let incoming = transport.drain_events();
        for event in incoming {
            match event {
                TransportEvent::PeerConnected { peer } => {
                    self.handle_peer_connected(transport, peer);
                }
                TransportEvent::PeerDisconnected { peer, reason } => {
                    self.handle_peer_disconnected(transport, peer, reason);
                }
                TransportEvent::Message { from, message } => {
                    self.handle_message(transport, from, message);
                }
            }
        }
        if self.role == PlayerRole::Host {
            self.pump_snapshot_txs(transport);
            self.flush_all_peer_outbound(transport);
        } else {
            self.flush_peer_to_host(transport);
        }
    }

    /// Host-only: sequences queued commands into the next [`TickBatch`]
    /// (preserving host receipt order and encoded-frame size limits), queues it
    /// on every connected peer's ordered outbound pipeline, and buffers it
    /// locally.
    ///
    /// Respects adaptive pacing: if any ready peer's `last_acked_tick` lags
    /// behind `next_schedule_tick` by more than `max_ticks_ahead_of_slowest`,
    /// returns [`HostStepResult::WaitingForSlowestPeer`] without advancing.
    pub fn advance_host_tick<T: Transport>(
        &mut self,
        transport: &mut T,
    ) -> Result<HostStepResult, SessionError> {
        self.advance_host_tick_with_local_command(transport, None)
            .map(|(res, _)| res)
    }
}
