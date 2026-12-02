//! Removing peers, and the per-peer and peer-to-host outbound queues.

use super::*;

impl LockstepNode {
    pub(super) fn remove_host_peer(&mut self, peer: PeerAddress, reason: LeaveReason) {
        let Some(track) = self.host_peers_by_addr.remove(&peer) else {
            return;
        };
        let pid = track.player_id;
        self.host_pending_commands.retain(|(p, _, _)| *p != pid);
        self.host_peer_queued_counts.remove(&pid);
        self.pending_snapshots.retain(|_, req| req.peer != peer);
        self.active_snapshot_txs.retain(|_, tx| tx.peer != peer);

        match track.join_lifecycle {
            JoinLifecycle::PendingSnapshot { .. } => {
                // `PlayerJoined` was never queued; clean drop with zero ghost player.
                self.applied_peer_seqs.remove(&pid);
                self.applied_peer_focus_acquire_seqs.remove(&pid);
            }
            JoinLifecycle::JoinQueued => {
                // Cancel the unscheduled `PlayerJoined` in `host_system_commands`.
                self.host_system_commands.retain(|cmd| {
                    !matches!(cmd, Command::PlayerJoined { player_id, .. } if *player_id == pid)
                });
                self.applied_peer_seqs.remove(&pid);
                self.applied_peer_focus_acquire_seqs.remove(&pid);
            }
            JoinLifecycle::JoinStamped | JoinLifecycle::Active => {
                // Already stamped or active: keep `applied_peer_seqs` and
                // `applied_peer_focus_acquire_seqs` intact until `PlayerLeft`
                // commits in `step_next_tick`, so any snapshot captured while
                // `pid` is still in `session.players` preserves their sequence
                // history across host failover.
                self.host_system_commands.push_back(Command::PlayerLeft {
                    player_id: pid,
                    reason,
                });
            }
        }
        self.events.push_back(NodeEvent::PeerDisconnected {
            peer,
            player_id: pid,
            reason,
        });
    }

    pub(super) fn enqueue_peer_message<T: Transport>(
        &mut self,
        transport: &mut T,
        peer: &PeerAddress,
        msg: WireMessage,
    ) {
        let overflowed = if let Some(track) = self.host_peers_by_addr.get_mut(peer) {
            if track.outbound.len() >= MAX_PEER_OUTBOUND_QUEUE {
                true
            } else {
                track.outbound.push_back(msg);
                false
            }
        } else {
            return;
        };
        if overflowed {
            let _ = transport.disconnect(peer);
            self.remove_host_peer(peer.clone(), LeaveReason::Disconnected);
            return;
        }
        self.flush_peer_outbound(transport, peer);
    }

    pub(super) fn flush_peer_outbound<T: Transport>(
        &mut self,
        transport: &mut T,
        peer: &PeerAddress,
    ) {
        let mut disconnect_peer = false;
        if let Some(track) = self.host_peers_by_addr.get_mut(peer) {
            while let Some(msg) = track.outbound.pop_front() {
                match transport.send(peer, msg.clone()) {
                    Ok(()) => {}
                    Err(TransportError::Backpressure(_)) => {
                        track.outbound.push_front(msg);
                        break;
                    }
                    Err(_) => {
                        disconnect_peer = true;
                        break;
                    }
                }
            }
        }
        if disconnect_peer {
            let _ = transport.disconnect(peer);
            self.remove_host_peer(peer.clone(), LeaveReason::Disconnected);
        }
    }

    pub(super) fn flush_all_peer_outbound<T: Transport>(&mut self, transport: &mut T) {
        let peers: Vec<PeerAddress> = self.host_peers_by_addr.keys().cloned().collect();
        for peer in peers {
            self.flush_peer_outbound(transport, &peer);
        }
    }
}

impl LockstepNode {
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

    pub(super) fn enqueue_peer_to_host<T: Transport>(
        &mut self,
        transport: &mut T,
        msg: WireMessage,
    ) -> Result<(), SessionError> {
        let Some(host_addr) = self.host_addr.clone() else {
            return Err(SessionError::NotPeer);
        };
        if self.peer_outbound.len() >= MAX_PEER_OUTBOUND_QUEUE {
            return Err(TransportError::Backpressure(host_addr.0).into());
        }
        self.peer_outbound.push_back(msg);
        self.flush_peer_to_host(transport);
        Ok(())
    }

    pub(super) fn queue_peer_resync_request<T: Transport>(
        &mut self,
        transport: &mut T,
        reason: ResyncReason,
    ) {
        self.peer_pending_resync = Some((self.session.epoch, reason, self.session.current_tick));
        self.flush_peer_to_host(transport);
    }

    pub(super) fn queue_peer_snapshot_complete_ack<T: Transport>(
        &mut self,
        transport: &mut T,
        snapshot_id: SnapshotId,
        total_chunks: u32,
    ) {
        self.peer_pending_snapshot_ack = Some((self.session.epoch, snapshot_id, total_chunks));
        self.flush_peer_to_host(transport);
    }

    pub(super) fn flush_peer_to_host<T: Transport>(&mut self, transport: &mut T) {
        let Some(host_addr) = self.host_addr.clone() else {
            return;
        };
        if let Some((epoch, snapshot_id, received_chunks)) = self.peer_pending_snapshot_ack {
            if epoch != self.session.epoch {
                self.peer_pending_snapshot_ack = None;
            } else {
                match transport.send(
                    &host_addr,
                    WireMessage::SnapshotAck {
                        epoch,
                        snapshot_id,
                        received_chunks,
                        complete: true,
                    },
                ) {
                    Ok(()) => {
                        self.peer_pending_snapshot_ack = None;
                    }
                    Err(TransportError::Backpressure(_)) => return,
                    Err(_) => {
                        if !transport.connected_peers().contains(&host_addr) {
                            self.peer_pending_snapshot_ack = None;
                        }
                        return;
                    }
                }
            }
        }
        if let Some((epoch, reason, last_known_tick)) = self.peer_pending_resync {
            if epoch != self.session.epoch {
                self.peer_pending_resync = None;
            } else {
                match transport.send(
                    &host_addr,
                    WireMessage::RequestSnapshot {
                        epoch,
                        reason,
                        last_known_tick,
                    },
                ) {
                    Ok(()) => {
                        self.peer_pending_resync = None;
                    }
                    Err(TransportError::Backpressure(_)) => return,
                    Err(_) => {
                        if !transport.connected_peers().contains(&host_addr) {
                            self.peer_pending_resync = None;
                        }
                        return;
                    }
                }
            }
        }
        while let Some(msg) = self.peer_outbound.pop_front() {
            match transport.send(&host_addr, msg.clone()) {
                Ok(()) => {
                    if let WireMessage::SubmitCommand { seq, .. } = msg
                        && let Some(sent_tick) = self.peer_in_flight_seqs.get_mut(&seq)
                    {
                        *sent_tick = Some(self.session.current_tick);
                    }
                }
                Err(TransportError::Backpressure(_)) => {
                    self.peer_outbound.push_front(msg);
                    break;
                }
                Err(_) => {
                    // Preserve un-sent message only if still connected; otherwise clear.
                    if transport.connected_peers().contains(&host_addr) {
                        self.peer_outbound.push_front(msg);
                    } else if let WireMessage::SubmitCommand { seq, .. } = msg {
                        self.peer_in_flight_seqs.remove(&seq);
                    }
                    break;
                }
            }
        }
    }
}
