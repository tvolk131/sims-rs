//! Host failover: takeover messages, choosing and promoting a candidate, and
//! registering peers with it.

use super::*;

impl LockstepNode {
    #[expect(clippy::too_many_arguments)]
    pub(super) fn on_host_takeover<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        new_epoch: Epoch,
        new_host: PlayerId,
        resume_tick: Tick,
        resume_fingerprint: Option<StateFingerprint>,
        new_host_session: SessionState,
    ) {
        if new_host_session.config.validate().is_err() {
            return;
        }
        // Split-brain resolution: if we promoted to Host during an asymmetric
        // partition, a strictly higher epoch OR an equal epoch with a lower
        // authenticated `PlayerId` deterministically wins; demote cleanly back
        // to Peer and resync via snapshot!
        if self.role == PlayerRole::Host {
            let higher_authority = new_epoch > self.session.epoch
                || (new_epoch == self.session.epoch && new_host < self.session.host_id);
            if !higher_authority {
                return;
            }
            let sender_authenticated = new_host_session
                .players
                .get(&new_host)
                .is_some_and(|p| peer_matches_player(&from, p))
                && self
                    .session
                    .players
                    .get(&new_host)
                    .is_none_or(|p| peer_matches_player(&from, p));
            if !sender_authenticated {
                return;
            }
            self.role = PlayerRole::Peer;
            self.host_peers_by_addr.clear();
            self.host_pending_commands.clear();
            self.host_peer_queued_counts.clear();
            self.applied_peer_seqs.clear();
            self.applied_peer_focus_acquire_seqs.clear();
            self.host_system_commands.clear();
            self.pending_snapshots.clear();
            self.active_snapshot_txs.clear();
            self.host_addr = Some(from);
            self.peer_phase = PeerConnectionPhase::Joined;
            self.failed_host_candidates.clear();
            self.peer_outbound.clear();
            self.peer_pending_resync = None;
            self.peer_pending_snapshot_ack = None;
            self.peer_in_flight_seqs.clear();
            self.pending_batches.clear();
            self.pending_host_fingerprints.clear();
            self.session.epoch = new_epoch;
            self.session.host_id = new_host;
            self.awaiting_snapshot_id = None;
            self.highest_received_snapshot_id = None;
            self.active_snapshot_rx = None;
            self.clear_pending_snapshot_install();
            self.last_snapshot_stamped_seq = None;
            self.last_snapshot_stamped_focus_acquire_seq = None;
            self.resync_requested = true;
            self.snapshot_retry_count = 0;
            self.queue_peer_resync_request(transport, ResyncReason::HostFailover);
            self.events.push_back(NodeEvent::HostChanged {
                new_host,
                new_epoch,
            });
            return;
        }

        // Only accept failover from the deterministically expected host and epoch,
        // AND verify the authenticated transport identity of `new_host`.
        let expected_next_host = match self.peer_phase {
            PeerConnectionPhase::AwaitingFailover {
                expected_host,
                expected_epoch,
            } => {
                if new_host != expected_host || new_epoch != expected_epoch {
                    return;
                }
                Some(expected_host)
            }
            PeerConnectionPhase::Joined => {
                if new_epoch == self.session.epoch.next()
                    && self
                        .session
                        .select_next_host_excluding(&self.failed_host_candidates)
                        == Some(new_host)
                {
                    Some(new_host)
                } else {
                    None
                }
            }
            PeerConnectionPhase::Connecting => None,
        };
        let Some(expected_host) = expected_next_host else {
            return;
        };
        let sender_authenticated = self
            .session
            .players
            .get(&expected_host)
            .is_some_and(|p| peer_matches_player(&from, p));
        if !sender_authenticated {
            return;
        }

        let old_host = self.session.host_id;
        self.host_addr = Some(from);
        self.peer_phase = PeerConnectionPhase::Joined;
        self.failed_host_candidates.clear();
        self.peer_outbound.clear();
        self.peer_pending_resync = None;
        self.peer_pending_snapshot_ack = None;
        self.peer_in_flight_seqs.clear();
        self.pending_host_fingerprints.clear();
        self.highest_received_snapshot_id = None;
        // Discard any stale old-epoch batches.
        self.pending_batches.retain(|_, b| b.epoch >= new_epoch);

        // Verify whether the no-snapshot same-tick continuation shortcut is safe:
        // must match tick, adopted SessionState fingerprint, AND (when available)
        // the world+session state fingerprint at `resume_tick`.
        let mut candidate_session = self.session.clone();
        let adopt_ok = candidate_session
            .adopt_failover(new_epoch, new_host, Some(old_host))
            .is_ok();
        let session_matches = adopt_ok
            && candidate_session.current_tick == resume_tick
            && candidate_session.session_fingerprint() == new_host_session.session_fingerprint();
        let world_fp_matches = match resume_fingerprint {
            Some(host_fp) => self.local_fingerprints.get(&resume_tick) == Some(&host_fp),
            None => true,
        };

        if session_matches && world_fp_matches {
            self.session = candidate_session;
            // Clear any stale snapshot-sync state left over from a previous
            // aborted failover so this peer resumes batch stepping and focus
            // recovery immediately at the matching tick.
            self.awaiting_snapshot_id = None;
            self.active_snapshot_rx = None;
            self.clear_pending_snapshot_install();
            self.resync_requested = false;
            self.snapshot_retry_count = 0;
            let _ = self.enqueue_peer_to_host(
                transport,
                WireMessage::TickAck {
                    epoch: new_epoch,
                    tick: self.session.current_tick,
                    sim_step_us: self.local_step_us,
                    fingerprint: self.local_fingerprints.get(&resume_tick).copied(),
                },
            );
        } else {
            // Tick or state mismatch across failover -> fence epoch, pause
            // execution, and request an atomic REDB snapshot from the new host.
            let _ = self
                .session
                .adopt_failover(new_epoch, new_host, Some(old_host));
            self.awaiting_snapshot_id = None;
            self.active_snapshot_rx = None;
            self.clear_pending_snapshot_install();
            self.last_snapshot_stamped_seq = None;
            self.last_snapshot_stamped_focus_acquire_seq = None;
            self.resync_requested = true;
            self.snapshot_retry_count = 0;
            self.queue_peer_resync_request(transport, ResyncReason::HostFailover);
        }

        self.events.push_back(NodeEvent::HostChanged {
            new_host,
            new_epoch,
        });
    }
}

impl LockstepNode {
    // -------------------------------------------------------------------------
    // Failover, outbound pipeline & helper routines
    // -------------------------------------------------------------------------

    pub(super) fn initiate_host_failover<T: Transport>(&mut self, transport: &mut T) {
        if self.role != PlayerRole::Peer {
            return;
        }
        let Some(local_id) = self.local_player_id else {
            self.events.push_back(NodeEvent::SessionEnded {
                reason: "host disconnected before join completed".to_string(),
            });
            return;
        };
        if !self.session.players.contains_key(&local_id) {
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
                reason: "host disconnected before join completed".to_string(),
            });
            return;
        }
        // Immediately fence all unexecuted old-epoch batches when failover starts.
        let old_epoch = self.session.epoch;
        self.pending_batches.retain(|_, b| b.epoch > old_epoch);
        self.pending_host_fingerprints.clear();
        self.peer_pending_resync = None;
        self.peer_pending_snapshot_ack = None;
        self.peer_in_flight_seqs.clear();
        self.failed_host_candidates.clear();
        self.advance_failover_candidate(transport);
    }

    pub(super) fn advance_failover_candidate<T: Transport>(&mut self, transport: &mut T) {
        let Some(local_id) = self.local_player_id else {
            self.events.push_back(NodeEvent::SessionEnded {
                reason: "host disconnected before join completed".to_string(),
            });
            return;
        };
        if !self.session.players.contains_key(&local_id) {
            self.events.push_back(NodeEvent::SessionEnded {
                reason: "host disconnected before join completed".to_string(),
            });
            return;
        }

        loop {
            let Some(next_host) = self
                .session
                .select_next_host_excluding(&self.failed_host_candidates)
            else {
                self.events.push_back(NodeEvent::SessionEnded {
                    reason: "no surviving host candidate".to_string(),
                });
                return;
            };

            let new_epoch = self.session.epoch.next();
            if next_host == local_id {
                // Promote at the already-executed simulation tick so SessionState
                // and World stay atomically aligned; discard old-epoch batches.
                self.pending_batches.clear();
                // Remove any failed candidates that were unreachable ahead of us.
                let unreachable: Vec<PlayerId> =
                    self.failed_host_candidates.iter().copied().collect();
                if self.session.promote_host(local_id).is_err() {
                    self.events.push_back(NodeEvent::SessionEnded {
                        reason: "failed to promote local host".to_string(),
                    });
                    return;
                }
                for gone in unreachable {
                    self.session.players.remove(&gone);
                    self.session.clear_focus_pause_owned_by(gone);
                }
                self.role = PlayerRole::Host;
                self.host_addr = None;
                self.peer_phase = PeerConnectionPhase::Joined;
                self.failed_host_candidates.clear();
                self.primed = true;
                self.pending_host_fingerprints.clear();
                self.peer_pending_resync = None;
                self.peer_pending_snapshot_ack = None;
                self.peer_in_flight_seqs.clear();
                self.awaiting_snapshot_id = None;
                self.highest_received_snapshot_id = None;
                self.active_snapshot_rx = None;
                self.clear_pending_snapshot_install();
                self.last_snapshot_stamped_seq = None;
                self.last_snapshot_stamped_focus_acquire_seq = None;
                // Preserve surviving peers' already-applied `CommandSeq`s across
                // promotion so takeover snapshots report exact per-peer cutoffs.
                self.applied_peer_seqs
                    .retain(|pid, _| self.session.players.contains_key(pid));
                self.applied_peer_focus_acquire_seqs
                    .retain(|pid, _| self.session.players.contains_key(pid));
                self.resync_requested = false;
                self.snapshot_retry_count = 0;
                self.host_next_player_id = self.session.next_player_id;
                self.next_schedule_tick = self.session.current_tick.next();

                // Notify any already-connected surviving peers immediately; unconnected
                // surviving peers proactively dial the newly promoted host.
                let surviving: Vec<(PlayerId, Option<String>)> = self
                    .session
                    .players
                    .values()
                    .filter(|p| p.player_id != local_id)
                    .map(|p| {
                        (
                            p.player_id,
                            p.transport_addr.clone().or_else(|| {
                                p.endpoint_hint
                                    .as_deref()
                                    .map(canonical_addr_string_from_hint)
                            }),
                        )
                    })
                    .collect();

                for (pid, addr_opt) in surviving {
                    if let Some(addr_str) = addr_opt {
                        let canonical = PeerAddress(addr_str);
                        if transport.connected_peers().contains(&canonical) {
                            self.register_failover_peer(transport, canonical, pid);
                        }
                    }
                }

                self.events.push_back(NodeEvent::HostPromoted {
                    new_host: local_id,
                    new_epoch: self.session.epoch,
                });
                return;
            }

            // Candidate is another player: check if we have a dialable hint/address.
            let dial_hint = self
                .session
                .players
                .get(&next_host)
                .and_then(|p| p.endpoint_hint.clone().or_else(|| p.transport_addr.clone()));
            let Some(hint) = dial_hint else {
                // No reachable address for this candidate; advance deterministically.
                self.failed_host_candidates.insert(next_host);
                continue;
            };

            let dial_addr = PeerAddress(hint.clone());
            let canonical = canonical_addr_from_hint(&hint);
            self.peer_phase = PeerConnectionPhase::AwaitingFailover {
                expected_host: next_host,
                expected_epoch: new_epoch,
            };
            self.host_addr = Some(canonical.clone());

            if transport.connected_peers().contains(&canonical) {
                if transport
                    .send(
                        &canonical,
                        WireMessage::Heartbeat {
                            epoch: new_epoch,
                            tick: self.session.current_tick,
                            sender: self.local_player_id,
                        },
                    )
                    .is_err()
                {
                    self.failed_host_candidates.insert(next_host);
                    continue;
                }
                return;
            }

            // Synchronous connect errors (e.g. crashed MemoryMesh node) immediately
            // advance to the next deterministic candidate!
            if transport.connect(&dial_addr).is_err() {
                self.failed_host_candidates.insert(next_host);
                continue;
            }
            return;
        }
    }

    pub(super) fn register_failover_peer<T: Transport>(
        &mut self,
        transport: &mut T,
        addr: PeerAddress,
        player_id: PlayerId,
    ) {
        let last_command_seq = self.applied_peer_seqs.get(&player_id).copied();
        self.host_peers_by_addr
            .entry(addr.clone())
            .or_insert_with(|| HostPeerTrack {
                player_id,
                status: PeerStatus::Ready,
                join_lifecycle: JoinLifecycle::Active,
                last_sent_tick: self.session.current_tick,
                last_acked_tick: self.session.current_tick,
                last_command_seq,
                reported_step_us: 0,
                outbound: VecDeque::new(),
            });
        let resume_tick = self.session.current_tick;
        let takeover = WireMessage::HostTakeover {
            new_epoch: self.session.epoch,
            new_host: self.session.host_id,
            resume_tick,
            resume_fingerprint: self.local_fingerprints.get(&resume_tick).copied(),
            session_state: Box::new(self.session.clone()),
            roster: self.build_host_roster(),
        };
        self.enqueue_peer_message(transport, &addr, takeover);
    }
}
