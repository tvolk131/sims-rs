//! Peers connecting and disconnecting, and handling hello, welcome, command,
//! batch, ack, heartbeat and goodbye messages, including checking a batch's
//! host fingerprint.

use super::*;

impl LockstepNode {
    // -------------------------------------------------------------------------
    // Internal transport & message handlers
    // -------------------------------------------------------------------------

    pub(super) fn handle_peer_connected<T: Transport>(
        &mut self,
        transport: &mut T,
        peer: PeerAddress,
    ) {
        match self.role {
            PlayerRole::Peer => {
                if self.peer_phase == PeerConnectionPhase::Connecting
                    && self
                        .host_addr
                        .as_ref()
                        .is_some_and(|h| peer_matches_hint(&peer, h.as_str()))
                    && !self.hello_sent
                {
                    self.host_addr = Some(peer);
                    let _ = self.send_hello(transport);
                } else if let PeerConnectionPhase::AwaitingFailover {
                    expected_host,
                    expected_epoch,
                } = self.peer_phase
                    && self
                        .session
                        .players
                        .get(&expected_host)
                        .is_some_and(|p| peer_matches_player(&peer, p))
                {
                    // Prompt the newly promoted host to send `HostTakeover`.
                    let _ = transport.send(
                        &peer,
                        WireMessage::Heartbeat {
                            epoch: expected_epoch,
                            tick: self.session.current_tick,
                            sender: self.local_player_id,
                        },
                    );
                }
            }
            PlayerRole::Host => {
                // If an authenticated surviving peer reconnected after host
                // failover, register it and send `HostTakeover`.
                if let Some(player) = self
                    .session
                    .players
                    .values()
                    .find(|p| p.player_id != self.session.host_id && peer_matches_player(&peer, p))
                    .cloned()
                {
                    self.register_failover_peer(transport, peer, player.player_id);
                }
            }
        }
    }

    pub(super) fn handle_peer_disconnected<T: Transport>(
        &mut self,
        transport: &mut T,
        peer: PeerAddress,
        _reason: String,
    ) {
        match self.role {
            PlayerRole::Host => {
                self.remove_host_peer(peer, LeaveReason::Disconnected);
            }
            PlayerRole::Peer => match self.peer_phase {
                PeerConnectionPhase::AwaitingFailover { expected_host, .. } => {
                    if self.host_addr.as_ref() == Some(&peer)
                        || self
                            .session
                            .players
                            .get(&expected_host)
                            .is_some_and(|p| peer_matches_player(&peer, p))
                    {
                        self.failed_host_candidates.insert(expected_host);
                        self.advance_failover_candidate(transport);
                    }
                }
                PeerConnectionPhase::Connecting | PeerConnectionPhase::Joined => {
                    if self
                        .host_addr
                        .as_ref()
                        .is_some_and(|h| peer_matches_hint(&peer, h.as_str()))
                    {
                        self.initiate_host_failover(transport);
                    }
                }
            },
        }
    }

    pub(super) fn handle_message<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        message: WireMessage,
    ) {
        match message {
            WireMessage::Hello {
                protocol_version,
                player_name,
                manifest,
                endpoint_hint,
                build,
            } => self.on_hello(
                transport,
                from,
                protocol_version,
                player_name,
                manifest,
                endpoint_hint,
                build,
            ),
            WireMessage::Welcome {
                epoch,
                assigned_player,
                host_id,
                config,
                current_tick,
                session_state,
                snapshot_id,
                roster: _,
            } => self.on_welcome(
                from,
                epoch,
                assigned_player,
                host_id,
                config,
                current_tick,
                *session_state,
                snapshot_id,
            ),
            WireMessage::Reject { reason } => {
                if self.role == PlayerRole::Peer
                    && self.peer_phase == PeerConnectionPhase::Connecting
                    && self
                        .host_addr
                        .as_ref()
                        .is_some_and(|h| peer_matches_hint(&from, h.as_str()))
                {
                    self.events.push_back(NodeEvent::JoinRejected(reason));
                }
            }
            WireMessage::SubmitCommand {
                epoch,
                seq,
                command,
            } => self.on_submit_command(transport, from, epoch, seq, command),
            WireMessage::TickBatch(batch) => self.on_tick_batch(transport, from, batch),
            WireMessage::TickAck {
                epoch,
                tick,
                sim_step_us,
                fingerprint,
            } => self.on_tick_ack(from, epoch, tick, sim_step_us, fingerprint),
            WireMessage::RequestSnapshot {
                epoch,
                reason,
                last_known_tick,
            } => self.on_request_snapshot(from, epoch, reason, last_known_tick),
            WireMessage::SnapshotHeader(header) => self.on_snapshot_header(transport, from, header),
            WireMessage::SnapshotChunk(chunk) => self.on_snapshot_chunk(transport, from, chunk),
            WireMessage::SnapshotAck {
                epoch,
                snapshot_id,
                received_chunks: _,
                complete,
            } => self.on_snapshot_ack(from, epoch, snapshot_id, complete),
            WireMessage::HostTakeover {
                new_epoch,
                new_host,
                resume_tick,
                resume_fingerprint,
                session_state,
                roster: _,
            } => self.on_host_takeover(
                transport,
                from,
                new_epoch,
                new_host,
                resume_tick,
                resume_fingerprint,
                *session_state,
            ),
            WireMessage::Heartbeat {
                epoch,
                tick,
                sender,
            } => self.on_heartbeat(transport, from, epoch, tick, sender),
            WireMessage::Goodbye { epoch, reason } => {
                self.on_goodbye(transport, from, epoch, reason);
            }
            WireMessage::CommandDropped { epoch, seq } => {
                if self.role == PlayerRole::Peer
                    && self.peer_phase == PeerConnectionPhase::Joined
                    && self.host_addr.as_ref() == Some(&from)
                    && epoch == self.session.epoch
                {
                    self.peer_in_flight_seqs.remove(&seq);
                    self.events.push_back(NodeEvent::CommandDropped { seq });
                }
            }
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn on_hello<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        protocol_version: u32,
        player_name: String,
        manifest: ManifestDigest,
        endpoint_hint: Option<String>,
        build: BuildId,
    ) {
        if self.role != PlayerRole::Host {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::NotHost {
                        current_host: self.session.host_id,
                    },
                },
            );
            return;
        }
        if protocol_version != PROTOCOL_VERSION {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::ProtocolVersionMismatch {
                        expected: PROTOCOL_VERSION,
                        actual: protocol_version,
                    },
                },
            );
            return;
        }
        if build != self.build {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::BuildMismatch {
                        expected: self.build,
                        actual: build,
                    },
                },
            );
            return;
        }
        if !self.manifest.matches(manifest) {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::ManifestMismatch {
                        expected: self.manifest,
                        actual: manifest,
                    },
                },
            );
            return;
        }
        if player_name.trim().is_empty()
            || player_name.len() > MAX_PLAYER_NAME_BYTES
            || player_name.chars().any(char::is_control)
        {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::InvalidPlayerName,
                },
            );
            return;
        }
        // Bind `endpoint_hint` to the cryptographically authenticated sender and cap its size.
        if let Some(hint) = endpoint_hint.as_deref()
            && (hint.len() > MAX_ENDPOINT_HINT_BYTES || !peer_matches_hint(&from, hint))
        {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::InvalidEndpointHint,
                },
            );
            return;
        }
        if self.host_peers_by_addr.contains_key(&from) {
            return;
        }
        let active_and_reserved = self.session.players.len() + self.reserved_unapplied_joins();
        if active_and_reserved >= usize::from(self.session.config.max_players) {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::SessionFull {
                        max_players: self.session.config.max_players,
                    },
                },
            );
            return;
        }

        // Allocate provisionally in host bookkeeping WITHOUT mutating hashed `SessionState`.
        let assigned_player = self.allocate_provisional_player_id();
        let needs_snapshot =
            self.session.current_tick > Tick::ZERO || self.next_schedule_tick > Tick(1);

        let snapshot_id = if needs_snapshot {
            let sid = self.allocate_snapshot_id();
            self.pending_snapshots.insert(
                sid,
                PendingSnapshotRequest {
                    peer: from.clone(),
                    player_id: assigned_player,
                },
            );
            self.host_peers_by_addr.insert(
                from.clone(),
                HostPeerTrack {
                    player_id: assigned_player,
                    status: PeerStatus::Syncing {
                        snapshot_id: sid,
                        reason: ResyncReason::MidGameJoin,
                        snapshot_tick: None,
                    },
                    join_lifecycle: JoinLifecycle::PendingSnapshot {
                        name: player_name.clone(),
                        endpoint_hint,
                        transport_addr: from.0.clone(),
                    },
                    last_sent_tick: self.session.current_tick,
                    last_acked_tick: self.session.current_tick,
                    last_command_seq: None,
                    reported_step_us: 0,
                    outbound: VecDeque::new(),
                },
            );
            self.events.push_back(NodeEvent::SnapshotNeeded {
                peer: from.clone(),
                player_id: assigned_player,
                snapshot_id: sid,
                reason: ResyncReason::MidGameJoin,
            });
            Some(sid)
        } else {
            self.host_peers_by_addr.insert(
                from.clone(),
                HostPeerTrack {
                    player_id: assigned_player,
                    status: PeerStatus::Ready,
                    join_lifecycle: JoinLifecycle::JoinQueued,
                    last_sent_tick: Tick::ZERO,
                    last_acked_tick: Tick::ZERO,
                    last_command_seq: None,
                    reported_step_us: 0,
                    outbound: VecDeque::new(),
                },
            );
            self.host_system_commands.push_back(Command::PlayerJoined {
                player_id: assigned_player,
                name: player_name.clone(),
                selected_sim: None,
                camera_rotation: CameraRotation::NORTH,
                endpoint_hint,
                transport_addr: Some(from.0.clone()),
            });
            None
        };

        let welcome = WireMessage::Welcome {
            epoch: self.session.epoch,
            assigned_player,
            host_id: self.session.host_id,
            config: self.session.config.clone(),
            current_tick: self.session.current_tick,
            session_state: Box::new(self.session.clone()),
            snapshot_id,
            roster: self.build_host_roster(),
        };
        self.enqueue_peer_message(transport, &from, welcome);

        self.events.push_back(NodeEvent::PeerAccepted {
            peer: from,
            player_id: assigned_player,
            name: player_name,
        });
    }

    #[expect(clippy::too_many_arguments)]
    fn on_welcome(
        &mut self,
        from: PeerAddress,
        epoch: Epoch,
        assigned_player: PlayerId,
        host_id: PlayerId,
        config: SessionConfig,
        _current_tick: Tick,
        session_state: SessionState,
        snapshot_id: Option<SnapshotId>,
    ) {
        if self.role != PlayerRole::Peer || self.peer_phase != PeerConnectionPhase::Connecting {
            return;
        }
        // Only accept Welcome from the invited host transport identity.
        if !self
            .host_addr
            .as_ref()
            .is_some_and(|h| peer_matches_hint(&from, h.as_str()))
        {
            return;
        }
        // Validate untrusted SessionConfig and identity fields before using
        // them (prevents clamp panic / deadlock / self-host peer corruption).
        if config.validate().is_err()
            || assigned_player == PlayerId(0)
            || host_id == PlayerId(0)
            || assigned_player == host_id
        {
            self.events
                .push_back(NodeEvent::JoinRejected(RejectReason::InvalidConfig));
            return;
        }

        // Keep authenticated host address in `self.host_addr` WITHOUT mutating
        // `session_state.players` so peer and host `SessionState` fingerprints stay identical.
        self.host_addr = Some(from);
        self.local_player_id = Some(assigned_player);
        self.target_buffer_delay = config.tick_delay;
        self.session = session_state;
        self.session.epoch = epoch;
        self.session.host_id = host_id;
        self.session.config = config;
        self.peer_phase = PeerConnectionPhase::Joined;
        self.peer_pending_resync = None;
        self.peer_pending_snapshot_ack = None;
        self.peer_in_flight_seqs.clear();
        self.pending_host_fingerprints.clear();
        self.awaiting_snapshot_id = snapshot_id;
        self.highest_received_snapshot_id = None;
        self.primed = snapshot_id.is_none() && self.target_buffer_delay == 0;
        self.resync_requested = snapshot_id.is_some();
        self.snapshot_retry_count = 0;

        self.events.push_back(NodeEvent::Joined {
            player_id: assigned_player,
            host_id,
            epoch,
            awaiting_snapshot: snapshot_id.is_some(),
        });
    }

    fn on_submit_command<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        epoch: Epoch,
        seq: CommandSeq,
        command: Command,
    ) {
        if self.role != PlayerRole::Host || epoch != self.session.epoch {
            return;
        }
        if command.is_system_membership() {
            return;
        }
        let Some(track) = self.host_peers_by_addr.get_mut(&from) else {
            return;
        };
        if !matches!(track.status, PeerStatus::Ready) {
            self.enqueue_peer_message(
                transport,
                &from,
                WireMessage::CommandDropped {
                    epoch: self.session.epoch,
                    seq,
                },
            );
            return;
        }
        if let Some(prev) = track.last_command_seq
            && seq <= prev
        {
            return;
        }
        let player_id = track.player_id;
        if !self.single_command_fits_batch(player_id, &command)
            || !self.enqueue_host_command(player_id, Some(seq), command)
        {
            self.enqueue_peer_message(
                transport,
                &from,
                WireMessage::CommandDropped {
                    epoch: self.session.epoch,
                    seq,
                },
            );
            return;
        }
        if let Some(track) = self.host_peers_by_addr.get_mut(&from) {
            track.last_command_seq = Some(seq);
        }
    }

    fn on_tick_batch<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        batch: TickBatch,
    ) {
        if self.role != PlayerRole::Peer {
            return;
        }
        if self.peer_phase != PeerConnectionPhase::Joined {
            return;
        }
        if self.host_addr.as_ref() != Some(&from) {
            return;
        }
        if batch.epoch != self.session.epoch {
            return;
        }

        // Check host-supplied fingerprint against our local history, or defer
        // until `report_local_tick` executes `fp_tick` (common when tick_delay >= 2).
        if let Some((fp_tick, host_fp)) = batch.host_fingerprint {
            self.check_host_fingerprint(transport, fp_tick, host_fp);
        }

        // While syncing a failover or split-brain snapshot, the incoming
        // snapshot's `at_tick` may be behind our current local tick. Keep
        // batches strictly above the snapshot's known `at_tick` (or all
        // current-epoch batches until `SnapshotHeader` arrives, which prunes
        // `<= header.at_tick`) so rollback resyncs never drop intermediate ticks.
        let keep_batch = if self.is_syncing() {
            if let Some(pending) = self.pending_snapshot_install.as_ref() {
                batch.tick > pending.at_tick
            } else if let Some(rx) = self.active_snapshot_rx.as_ref() {
                batch.tick > rx.header().at_tick
            } else {
                true
            }
        } else {
            batch.tick > self.session.current_tick
        };

        if keep_batch {
            let max_buffered = self.session.config.max_buffered_batches();
            if self.pending_batches.len() >= max_buffered
                && !self.pending_batches.contains_key(&batch.tick)
            {
                if self.is_syncing() {
                    // Syncing peer fell too far behind to catch up via buffered batches.
                    self.pending_batches.clear();
                    self.active_snapshot_rx = None;
                    self.clear_pending_snapshot_install();
                    self.awaiting_snapshot_id = None;
                    self.retry_or_abort_snapshot(transport, "syncing tick buffer overflow");
                }
                return;
            }
            self.pending_batches.entry(batch.tick).or_insert(batch);
        }
    }

    fn on_tick_ack(
        &mut self,
        from: PeerAddress,
        epoch: Epoch,
        tick: Tick,
        sim_step_us: u32,
        fingerprint: Option<StateFingerprint>,
    ) {
        if self.role != PlayerRole::Host || epoch != self.session.epoch {
            return;
        }
        let Some(track) = self.host_peers_by_addr.get_mut(&from) else {
            return;
        };
        // Reject forged future ACKs beyond what was actually sent to this peer,
        // and ignore stale out-of-order ACKs before updating pacing state.
        if tick > track.last_sent_tick || tick < track.last_acked_tick {
            return;
        }
        track.last_acked_tick = tick;
        track.reported_step_us = sim_step_us.min(MAX_PACING_STEP_US);
        let player_id = track.player_id;
        let already_syncing = matches!(track.status, PeerStatus::Syncing { .. });

        if let Some(peer_fp) = fingerprint
            && let Some(&host_fp) = self.local_fingerprints.get(&tick)
            && host_fp != peer_fp
        {
            self.events.push_back(NodeEvent::DriftDetected {
                player_id,
                tick,
                expected: host_fp,
                actual: peer_fp,
            });
            if !already_syncing {
                self.queue_host_resync(from, player_id, ResyncReason::DriftDetected);
            }
        }
    }

    fn on_heartbeat<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        epoch: Epoch,
        _tick: Tick,
        sender: Option<PlayerId>,
    ) {
        if self.role == PlayerRole::Host && epoch == self.session.epoch {
            if self.host_peers_by_addr.contains_key(&from) {
                return;
            }
            // Authenticate strictly against `PerPlayerState` transport identity;
            // never trust an unauthenticated `sender` ID alone.
            let matched = self
                .session
                .players
                .values()
                .find(|p| {
                    p.player_id != self.session.host_id
                        && peer_matches_player(&from, p)
                        && sender.is_none_or(|claimed| claimed == p.player_id)
                })
                .cloned();
            if let Some(player) = matched {
                self.register_failover_peer(transport, from, player.player_id);
            }
        }
    }

    fn on_goodbye<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        epoch: Epoch,
        reason: LeaveReason,
    ) {
        if epoch != self.session.epoch {
            return;
        }
        match self.role {
            PlayerRole::Host => {
                self.remove_host_peer(from, reason);
            }
            PlayerRole::Peer => {
                if self
                    .host_addr
                    .as_ref()
                    .is_some_and(|h| peer_matches_hint(&from, h.as_str()))
                {
                    if reason == LeaveReason::SessionClosed {
                        // Terminal host closure / snapshot-resync abort for this peer:
                        // fence failover so an already-rostered peer never promotes
                        // itself into a split-brain second host while the original
                        // host continues serving the session.
                        self.host_addr = None;
                        self.local_player_id = None;
                        self.peer_phase = PeerConnectionPhase::Connecting;
                        self.pending_batches.clear();
                        self.pending_host_fingerprints.clear();
                        self.peer_pending_resync = None;
                        self.peer_pending_snapshot_ack = None;
                        self.peer_in_flight_seqs.clear();
                        self.clear_pending_snapshot_install();
                        self.active_snapshot_rx = None;
                        self.awaiting_snapshot_id = None;
                        self.highest_received_snapshot_id = None;
                        self.resync_requested = false;
                        self.events.push_back(NodeEvent::SessionEnded {
                            reason: "session closed by host (snapshot/resync aborted)".to_string(),
                        });
                        let _ = transport.disconnect(&from);
                    } else {
                        self.initiate_host_failover(transport);
                    }
                }
            }
        }
    }

    fn reserved_unapplied_joins(&self) -> usize {
        self.host_peers_by_addr
            .values()
            .filter(|t| !self.session.players.contains_key(&t.player_id))
            .count()
    }

    fn allocate_provisional_player_id(&mut self) -> PlayerId {
        if self.host_next_player_id < self.session.next_player_id {
            self.host_next_player_id = self.session.next_player_id;
        }
        let id = PlayerId(self.host_next_player_id);
        self.host_next_player_id = self.host_next_player_id.saturating_add(1);
        id
    }

    fn check_host_fingerprint<T: Transport>(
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
}
