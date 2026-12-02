//! Snapshots racing commands, takeovers, failover rollback, superseded
//! transfers and bounded catch-up replay.

use super::*;

#[test]
fn command_dropped_survives_transport_backpressure_and_release_focus_pause_is_gen_guarded() {
    let mesh = MemoryMesh::new(91);
    let manifest = sample_manifest(b"cmd-dropped-bp");
    let mut host_t = mesh.add_node("mem:host-bp");
    let host_addr = host_t.local_address().clone();
    let mut peer_t = mesh.add_node("mem:peer-bp");
    let peer_addr = peer_t.local_address().clone();
    let mut host = LockstepNode::new_host("Host", None, manifest, SessionConfig::default());
    peer_t.connect(&host_addr).unwrap();
    let mut peer = LockstepNode::new_peer("Peer", None, manifest, host_addr.clone());

    for _ in 0..8 {
        peer.poll(&mut peer_t);
        host.poll(&mut host_t);
        mesh.step();
    }
    let host_id = host.local_player_id().expect("host id");
    let peer_id = peer.local_player_id().expect("peer id");
    // Prime tick 1 so peer is Ready and active in session.
    host.advance_host_tick(&mut host_t).unwrap();
    for _ in 0..6 {
        host.poll(&mut host_t);
        peer.poll(&mut peer_t);
        let _ = host.step_next_tick(true).unwrap();
        let _ = peer.step_next_tick(true).unwrap();
        mesh.step();
    }
    let _ = peer.drain_events();

    // 1. Fill peer's 64-command ingress queue on host.
    for i in 0..64u8 {
        peer.submit_command_tracked(
            &mut peer_t,
            Command::SetCameraRotation {
                rotation: CameraRotation::new(i % 4),
            },
        )
        .unwrap();
    }
    for _ in 0..4 {
        mesh.step();
        host.poll(&mut host_t);
    }

    // Submit the 65th command (a focus pause) and deliver it into host's inbox,
    // WITHOUT polling host yet.
    let dropped_seq = peer
        .submit_command_tracked(&mut peer_t, Command::SetPaused { paused: true })
        .unwrap()
        .expect("peer seq");
    mesh.step();

    // Cap the host->peer link to 1 in-flight slot and occupy that slot with a
    // Heartbeat so `CommandDropped` hits TransportError::Backpressure and must
    // be queued in `track.outbound` rather than discarded.
    mesh.set_link_config(
        &host_addr,
        &peer_addr,
        LinkConfig {
            latency_steps: 0,
            max_in_flight_per_direction: 1,
            ..LinkConfig::default()
        },
    );
    host_t
        .send(
            &peer_addr,
            WireMessage::Heartbeat {
                epoch: host.session().epoch,
                tick: host.session().current_tick,
                sender: Some(host_id),
            },
        )
        .unwrap();

    // Host polls: processes the 65th command, drops it at full ingress, and
    // enqueues `CommandDropped` behind the backpressured link.
    host.poll(&mut host_t);

    // Step transport so the Heartbeat delivers and frees the slot, then poll
    // host to flush `track.outbound` and step transport again to deliver
    // `CommandDropped` to peer.
    let mut received_drop = false;
    for _ in 0..6 {
        mesh.step();
        host.poll(&mut host_t);
        peer.poll(&mut peer_t);
        if peer
            .drain_events()
            .contains(&NodeEvent::CommandDropped { seq: dropped_seq })
        {
            received_drop = true;
            break;
        }
    }
    assert!(
        received_drop,
        "CommandDropped({dropped_seq:?}) must survive host->peer backpressure via track.outbound"
    );

    // 2. `Command::ReleaseFocusPause { expected_gen }` only clears a pause
    //    matching `(issuer, expected_gen)` and is ignored when peer supersedes
    //    it earlier in the same batch.
    mesh.set_link_config(&host_addr, &peer_addr, LinkConfig::default());
    // Drain the 64 camera commands first.
    for _ in 0..8 {
        host.advance_host_tick(&mut host_t).unwrap();
        mesh.step();
        host.poll(&mut host_t);
        peer.poll(&mut peer_t);
        while let Some(b) = host.step_next_tick(true).unwrap() {
            host.report_local_tick(&mut host_t, b.tick, 0, None)
                .unwrap();
        }
        while let Some(b) = peer.step_next_tick(true).unwrap() {
            peer.report_local_tick(&mut peer_t, b.tick, 0, None)
                .unwrap();
        }
        mesh.step();
    }

    host.submit_command(
        &mut host_t,
        Command::AcquireFocusPause {
            max_explicit_pause_epoch: None,
        },
    )
    .unwrap();
    host.advance_host_tick(&mut host_t).unwrap();
    let applied = host.step_next_tick(true).unwrap().expect("pause batch");
    host.report_local_tick(&mut host_t, applied.tick, 0, None)
        .unwrap();
    assert!(host.session().time.explicit_pause);
    assert!(host.session().time.explicit_pause_is_focus);
    assert_eq!(host.session().time.explicit_pause_by, Some(host_id));
    let focus_gen = host.session().time.explicit_pause_gen;

    // Peer submits `SetPaused(false)` + `SetPaused(true)` first, then host
    // appends `ReleaseFocusPause { expected_gen: focus_gen }` into the SAME batch.
    peer.submit_command(&mut peer_t, Command::SetPaused { paused: false })
        .unwrap();
    peer.submit_command(&mut peer_t, Command::SetPaused { paused: true })
        .unwrap();
    mesh.step();
    host.poll(&mut host_t);
    let (_, stamped) = host
        .advance_host_tick_with_local_command(
            &mut host_t,
            Some(Command::ReleaseFocusPause {
                expected_gen: focus_gen,
            }),
        )
        .unwrap();
    assert!(stamped);
    let same_batch = host
        .step_next_tick(true)
        .unwrap()
        .expect("same-batch release");
    assert!(
        same_batch.commands.iter().any(|c| matches!(
            (&c.stamped.command, &c.outcome),
            (
                Command::ReleaseFocusPause { expected_gen },
                CommandOutcome::Ignored(sims_net::CommandIgnoreReason::StaleFocusPause)
            ) if *expected_gen == focus_gen
        )),
        "ReleaseFocusPause after peer SetPaused(false)+SetPaused(true) in same batch must be ignored: {:?}",
        same_batch.commands
    );
    assert!(host.session().time.explicit_pause);
    assert!(!host.session().time.explicit_pause_is_focus);
    assert_eq!(host.session().time.explicit_pause_by, Some(peer_id));

    // 3. `AcquireFocusPause` is ignored when a peer's manual pause lands
    //    earlier in the SAME batch (does not steal focus ownership).
    peer.submit_command(&mut peer_t, Command::SetPaused { paused: false })
        .unwrap();
    mesh.step();
    host.poll(&mut host_t);
    host.advance_host_tick(&mut host_t).unwrap();
    let unpaused = host.step_next_tick(true).unwrap().expect("unpause");
    host.report_local_tick(&mut host_t, unpaused.tick, 0, None)
        .unwrap();
    assert!(!host.session().time.explicit_pause);

    peer.submit_command(&mut peer_t, Command::SetPaused { paused: true })
        .unwrap();
    mesh.step();
    host.poll(&mut host_t);
    let (_, acq_stamped) = host
        .advance_host_tick_with_local_command(
            &mut host_t,
            Some(Command::AcquireFocusPause {
                max_explicit_pause_epoch: None,
            }),
        )
        .unwrap();
    assert!(acq_stamped);
    let acq_batch = host.step_next_tick(true).unwrap().expect("acq batch");
    assert!(
        acq_batch.commands.iter().any(|c| matches!(
            (&c.stamped.command, &c.outcome),
            (
                Command::AcquireFocusPause { .. },
                CommandOutcome::Ignored(sims_net::CommandIgnoreReason::StaleFocusPause)
            )
        )),
        "AcquireFocusPause after peer manual pause in same batch must be ignored: {:?}",
        acq_batch.commands
    );
    assert!(host.session().time.explicit_pause);
    assert!(!host.session().time.explicit_pause_is_focus);
    assert_eq!(host.session().time.explicit_pause_by, Some(peer_id));

    // 4. Encoded batch byte budget: when two individually valid commands exceed
    //    `max_batch_bytes` together, `advance_host_tick_with_local_command`
    //    returns `stamped = false` without enqueuing the staged local command.
    let big_text = "x".repeat(sims_net::MAX_WIRE_FRAME_BYTES / 2);
    let make_big = |prompt| Command::AnswerNonModalPrompt {
        prompt,
        caller: 1,
        operands: [0; 8],
        answer: DialogAnswer {
            status: 1,
            bitmap_id: None,
            text: Some(big_text.clone()),
        },
    };
    host.submit_command(&mut host_t, make_big(1)).unwrap();
    host.submit_command(&mut host_t, make_big(2)).unwrap();
    let (_, budget_stamped) = host
        .advance_host_tick_with_local_command(
            &mut host_t,
            Some(Command::ReleaseFocusPause { expected_gen: 99 }),
        )
        .unwrap();
    assert!(
        !budget_stamped,
        "staged local command must not be stamped or enqueued when batch hits byte budget"
    );
    let b1 = host.step_next_tick(true).unwrap().expect("big batch 1");
    host.report_local_tick(&mut host_t, b1.tick, 0, None)
        .unwrap();
    // Next batch with `None` must stamp only the deferred second big command
    // (no lingering uncancelled `ReleaseFocusPause`).
    host.advance_host_tick(&mut host_t).unwrap();
    let b2 = host.step_next_tick(true).unwrap().expect("big batch 2");
    assert!(
        !b2.commands
            .iter()
            .any(|c| matches!(c.stamped.command, Command::ReleaseFocusPause { .. })),
        "uncancelled staged local command must never leak into the next batch: {:?}",
        b2.commands
    );
}

#[test]
fn same_poll_snapshot_final_chunk_and_host_takeover_evicts_stale_apply_snapshot() {
    let mesh = MemoryMesh::new(97);
    let manifest = sample_manifest(b"same-poll-snap-takeover");
    let mut t1 = mesh.add_node("mem:sp-p1");
    let addr1 = t1.local_address().clone();
    let mut t2 = mesh.add_node("mem:sp-p2");
    let mut t3 = mesh.add_node("mem:sp-p3");
    let cfg = SessionConfig {
        fingerprint_interval: 1,
        ..SessionConfig::default()
    };
    let mut n1 = LockstepNode::new_host("P1", Some("mem:sp-p1".into()), manifest, cfg);
    t2.connect(&addr1).unwrap();
    t3.connect(&addr1).unwrap();
    let mut n2 = LockstepNode::new_peer("P2", Some("mem:sp-p2".into()), manifest, addr1.clone());
    let mut n3 = LockstepNode::new_peer("P3", Some("mem:sp-p3".into()), manifest, addr1);
    let addr3_direct = t3.local_address().clone();
    t2.connect(&addr3_direct).unwrap();

    for _ in 0..10 {
        n1.poll(&mut t1);
        n2.poll(&mut t2);
        n3.poll(&mut t3);
        mesh.step();
    }
    assert!(n2.local_player_id().is_some());
    assert!(n3.local_player_id().is_some());

    // Advance 3 ticks so all three nodes share identical state + fingerprint.
    let fp_for = |tick: Tick| [tick.0 as u8; 32];
    for _ in 0..3 {
        n1.advance_host_tick(&mut t1).unwrap();
        for _ in 0..4 {
            n1.poll(&mut t1);
            n2.poll(&mut t2);
            n3.poll(&mut t3);
            mesh.step();
            if let Some(b) = n1.step_next_tick(true).unwrap() {
                n1.report_local_tick(&mut t1, b.tick, 0, Some(fp_for(b.tick)))
                    .unwrap();
            }
            if let Some(b) = n2.step_next_tick(true).unwrap() {
                n2.report_local_tick(&mut t2, b.tick, 0, Some(fp_for(b.tick)))
                    .unwrap();
            }
            if let Some(b) = n3.step_next_tick(true).unwrap() {
                n3.report_local_tick(&mut t3, b.tick, 0, Some(fp_for(b.tick)))
                    .unwrap();
            }
        }
    }
    let _ = n1.drain_events();
    let _ = n2.drain_events();
    let _ = n3.drain_events();
    let shared_tick = n1.session().current_tick;
    assert_eq!(n2.session().current_tick, shared_tick);
    assert_eq!(n3.session().current_tick, shared_tick);

    // Trigger a drift snapshot for P3 from P1 by reporting a bogus fingerprint
    // on P3 at the next tick.
    n1.advance_host_tick(&mut t1).unwrap();
    for _ in 0..4 {
        n1.poll(&mut t1);
        n2.poll(&mut t2);
        n3.poll(&mut t3);
        mesh.step();
        if let Some(b) = n1.step_next_tick(true).unwrap() {
            n1.report_local_tick(&mut t1, b.tick, 0, Some(fp_for(b.tick)))
                .unwrap();
        }
        if let Some(b) = n2.step_next_tick(true).unwrap() {
            n2.report_local_tick(&mut t2, b.tick, 0, Some(fp_for(b.tick)))
                .unwrap();
        }
        if let Some(b) = n3.step_next_tick(true).unwrap() {
            n3.report_local_tick(&mut t3, b.tick, 0, Some([0xFF; 32]))
                .unwrap();
        }
    }
    // Wait until P1 emits SnapshotNeeded for P3.
    let mut cap_id = None;
    let mut cap_player = None;
    for _ in 0..8 {
        n1.poll(&mut t1);
        n2.poll(&mut t2);
        n3.poll(&mut t3);
        mesh.step();
        for ev in n1.drain_events() {
            if let NodeEvent::SnapshotNeeded {
                snapshot_id,
                player_id,
                ..
            } = ev
            {
                cap_id = Some(snapshot_id);
                cap_player = Some(player_id);
            }
        }
        if cap_id.is_some() {
            break;
        }
    }
    let sid = cap_id.expect("P1 must request snapshot capture for drifting P3");
    let target_p3 = cap_player.expect("target player");
    assert_eq!(Some(target_p3), n3.local_player_id());
    let _ = n3.drain_events();

    // P1 sends a 1-chunk snapshot to P3 AND immediately leaves so P2 promotes
    // and sends `HostTakeover` to P3 BEFORE P3 polls!
    let world_hash = [0x42u8; 32];
    n1.send_snapshot(
        &mut t1,
        sid,
        world_hash,
        vec![0xAA; 64],
        SnapshotCompression::None,
        4096,
    )
    .unwrap();
    // Deliver P1's snapshot chunk into P3's inbound queue (without polling P3).
    for _ in 0..4 {
        n1.poll(&mut t1);
        mesh.step();
    }
    // Now P1 leaves gracefully -> P2 promotes and sends `HostTakeover` to P3,
    // ALSO queued into P3 before P3 polls!
    n1.leave_gracefully(&mut t1).unwrap();
    let addr2 = t2.local_address().clone();
    let addr3 = t3.local_address().clone();
    let _ = t1.disconnect(&addr2);
    let _ = t1.disconnect(&addr3);
    for _ in 0..10 {
        n2.poll(&mut t2);
        mesh.step();
    }
    assert_eq!(n2.role(), PlayerRole::Host, "P2 must promote to Host");

    // Now P3 executes ONE poll processing BOTH P1's final SnapshotChunk and
    // P2's HostTakeover in the same poll pass.
    n3.poll(&mut t3);
    let events = n3.drain_events();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, NodeEvent::ApplySnapshot { .. })),
        "stale ApplySnapshot from old host must be evicted when HostTakeover clears pending_snapshot_install in the same poll: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, NodeEvent::HostChanged { .. })),
        "P3 must emit HostChanged for P2 takeover: {events:?}"
    );
    assert!(
        n3.pending_snapshot_session(sid).is_none(),
        "superseded old-host snapshot install must be cleared"
    );
}

#[test]
fn failover_rollback_snapshot_buffers_intermediate_batches_without_deadlock() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 0,
        max_ticks_ahead_of_slowest: 6,
        fingerprint_interval: 2,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9101);
    let mut t1 = mesh.add_node("p1");
    let mut t2 = mesh.add_node("p2");
    let mut t3 = mesh.add_node("p3");

    t2.connect(t1.local_address()).unwrap();
    t3.connect(t1.local_address()).unwrap();
    t2.connect(t3.local_address()).unwrap();

    let mut n1 = LockstepNode::new_host("P1", Some("p1".into()), manifest, cfg);
    let mut n2 = LockstepNode::new_peer(
        "P2",
        Some("p2".into()),
        manifest,
        t1.local_address().clone(),
    );
    let mut n3 = LockstepNode::new_peer(
        "P3",
        Some("p3".into()),
        manifest,
        t1.local_address().clone(),
    );

    let mut w1 = MockLotWorld::new();
    let mut w2 = MockLotWorld::new();
    let mut w3 = MockLotWorld::new();

    // Handshake and step all 3 nodes to tick 8.
    for _ in 0..10 {
        mesh.step();
        n1.poll(&mut t1);
        n2.poll(&mut t2);
        n3.poll(&mut t3);
    }
    for _ in 0..8 {
        n1.advance_host_tick(&mut t1).unwrap();
        for _ in 0..4 {
            mesh.step();
            n1.poll(&mut t1);
            n2.poll(&mut t2);
            n3.poll(&mut t3);
            if let Some(b) = n1.step_next_tick(true).unwrap() {
                w1.apply_batch(&b);
                n1.report_local_tick(&mut t1, b.tick, 500, Some(w1.hash()))
                    .unwrap();
            }
            if let Some(b) = n2.step_next_tick(true).unwrap() {
                w2.apply_batch(&b);
                n2.report_local_tick(&mut t2, b.tick, 500, Some(w2.hash()))
                    .unwrap();
            }
            if let Some(b) = n3.step_next_tick(true).unwrap() {
                w3.apply_batch(&b);
                n3.report_local_tick(&mut t3, b.tick, 500, Some(w3.hash()))
                    .unwrap();
            }
        }
    }
    assert_eq!(n1.session().current_tick, Tick(8));
    assert_eq!(n2.session().current_tick, Tick(8));
    assert_eq!(n3.session().current_tick, Tick(8));

    // Advance P1 and P3 to tick 10 while holding P2 back at tick 8!
    for _ in 0..2 {
        n1.advance_host_tick(&mut t1).unwrap();
        for _ in 0..4 {
            mesh.step();
            n1.poll(&mut t1);
            n3.poll(&mut t3);
            if let Some(b) = n1.step_next_tick(true).unwrap() {
                w1.apply_batch(&b);
                n1.report_local_tick(&mut t1, b.tick, 500, Some(w1.hash()))
                    .unwrap();
            }
            if let Some(b) = n3.step_next_tick(true).unwrap() {
                w3.apply_batch(&b);
                n3.report_local_tick(&mut t3, b.tick, 500, Some(w3.hash()))
                    .unwrap();
            }
        }
    }
    assert_eq!(n2.session().current_tick, Tick(8));
    assert_eq!(n3.session().current_tick, Tick(10));

    // P1 disconnects -> P2 promotes at tick 8 (epoch 2).
    n1.leave_gracefully(&mut t1).unwrap();
    let _ = t1.disconnect(t2.local_address());
    let _ = t1.disconnect(t3.local_address());
    for _ in 0..10 {
        mesh.step();
        n2.poll(&mut t2);
        n3.poll(&mut t3);
    }
    assert_eq!(n2.role(), PlayerRole::Host);
    assert!(
        n3.is_syncing(),
        "P3 ahead of promoted host P2 must request failover snapshot"
    );

    // Capture P2's SnapshotNeeded for P3, then have P2 schedule ticks 9 and 10
    // BEFORE delivering the snapshot chunks so TickBatch(9) and TickBatch(10)
    // arrive at P3 while P3's `current_tick` is still 10!
    let sid = n2
        .drain_events()
        .into_iter()
        .find_map(|ev| match ev {
            NodeEvent::SnapshotNeeded { snapshot_id, .. } => Some(snapshot_id),
            _ => None,
        })
        .expect("P2 must emit SnapshotNeeded for P3");

    let snap_bytes = w2.to_redb_bytes();
    let snap_hash = w2.hash();

    // Schedule tick 9 and tick 10 on P2 BEFORE sending snapshot (or while syncing)
    // and deliver those epoch-2 batches to P3 while P3 is still at tick 10.
    n2.send_snapshot(
        &mut t2,
        sid,
        snap_hash,
        snap_bytes,
        SnapshotCompression::Deflate,
        16, // tiny chunks so batches interleave while syncing
    )
    .unwrap();
    // Advance P2 to tick 11 and step P2.
    for _ in 0..3 {
        n2.advance_host_tick(&mut t2).unwrap();
        if let Some(b) = n2.step_next_tick(true).unwrap() {
            w2.apply_batch(&b);
            n2.report_local_tick(&mut t2, b.tick, 500, Some(w2.hash()))
                .unwrap();
        }
        mesh.step();
        n2.poll(&mut t2);
        n3.poll(&mut t3);
    }

    // Pump until P3 receives ApplySnapshot, installs it, and steps 9 -> 10 -> 11.
    let mut installed = false;
    for _ in 0..40 {
        mesh.step();
        n2.poll(&mut t2);
        n3.poll(&mut t3);
        for ev in n3.drain_events() {
            if let NodeEvent::ApplySnapshot {
                snapshot_id,
                redb_bytes,
                ..
            } = ev
            {
                w3 = MockLotWorld::from_redb_bytes(&redb_bytes);
                n3.confirm_snapshot_applied(&mut t3, snapshot_id).unwrap();
                installed = true;
            }
        }
        while let Some(b) = n3.step_next_tick(true).unwrap() {
            w3.apply_batch(&b);
            n3.report_local_tick(&mut t3, b.tick, 500, Some(w3.hash()))
                .unwrap();
        }
    }
    assert!(installed, "P3 must install P2's failover rollback snapshot");
    assert_eq!(
        n3.session().current_tick,
        Tick(11),
        "P3 must NOT deadlock on rolled-back TickBatch(9..10) and must catch up to tick 11"
    );
    assert_eq!(w2, w3);
    assert_eq!(
        n2.session().session_fingerprint(),
        n3.session().session_fingerprint()
    );
}

#[test]
fn send_snapshot_replays_already_scheduled_unapplied_batches_without_tick_gap() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 0,
        max_ticks_ahead_of_slowest: 8,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9102);
    let mut t1 = mesh.add_node("h");
    let mut t2 = mesh.add_node("p");
    let mut host = LockstepNode::new_host("Host", Some("h".into()), manifest, cfg);
    let mut w1 = MockLotWorld::new();

    // Advance host to tick 5.
    for _ in 0..5 {
        host.advance_host_tick(&mut t1).unwrap();
        let b = host.step_next_tick(true).unwrap().unwrap();
        w1.apply_batch(&b);
        host.report_local_tick(&mut t1, b.tick, 100, Some(w1.hash()))
            .unwrap();
    }
    assert_eq!(host.session().current_tick, Tick(5));

    // Schedule tick 6 and tick 7 on host WITHOUT stepping them yet!
    host.advance_host_tick(&mut t1).unwrap();
    host.advance_host_tick(&mut t1).unwrap();
    assert_eq!(host.session().current_tick, Tick(5));

    // Mid-game joiner connects NOW while ticks 6 and 7 are scheduled-but-unapplied.
    t2.connect(t1.local_address()).unwrap();
    let mut peer = LockstepNode::new_peer(
        "Joiner",
        Some("p".into()),
        manifest,
        t1.local_address().clone(),
    );
    let mut w2 = MockLotWorld::new();

    let mut snap_id = None;
    for _ in 0..10 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
        for ev in host.drain_events() {
            if let NodeEvent::SnapshotNeeded { snapshot_id, .. } = ev {
                snap_id = Some(snapshot_id);
            }
        }
        if snap_id.is_some() {
            break;
        }
    }
    let sid = snap_id.expect("host must request mid-game join snapshot");
    host.send_snapshot(
        &mut t1,
        sid,
        w1.hash(),
        w1.to_redb_bytes(),
        SnapshotCompression::None,
        4096,
    )
    .unwrap();

    // Now host steps 6 and 7 and schedules + steps 8 (which includes PlayerJoined!).
    while let Some(b) = host.step_next_tick(true).unwrap() {
        w1.apply_batch(&b);
        host.report_local_tick(&mut t1, b.tick, 100, Some(w1.hash()))
            .unwrap();
    }
    host.advance_host_tick(&mut t1).unwrap();
    let b8 = host.step_next_tick(true).unwrap().unwrap();
    w1.apply_batch(&b8);
    host.report_local_tick(&mut t1, b8.tick, 100, Some(w1.hash()))
        .unwrap();
    assert_eq!(host.session().current_tick, Tick(8));

    // Peer installs snapshot at 5 and MUST have received replayed ticks 6 and 7
    // so it steps 6 -> 7 -> 8 with zero tick gap!
    for _ in 0..20 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
        for ev in peer.drain_events() {
            if let NodeEvent::ApplySnapshot {
                snapshot_id,
                redb_bytes,
                ..
            } = ev
            {
                w2 = MockLotWorld::from_redb_bytes(&redb_bytes);
                peer.confirm_snapshot_applied(&mut t2, snapshot_id).unwrap();
            }
        }
        while let Some(b) = peer.step_next_tick(true).unwrap() {
            w2.apply_batch(&b);
            peer.report_local_tick(&mut t2, b.tick, 100, Some(w2.hash()))
                .unwrap();
        }
    }
    assert_eq!(
        peer.session().current_tick,
        Tick(8),
        "joiner must receive replayed unapplied batches 6..7 and converge at tick 8"
    );
    assert_eq!(host.session().players.len(), 2);
    assert_eq!(peer.session().players.len(), 2);
    assert_eq!(
        host.session().session_fingerprint(),
        peer.session().session_fingerprint()
    );
}

#[test]
fn superseded_snapshot_stale_header_and_chunks_do_not_deadlock_or_abort_newer_transfer() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 0,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9103);
    let mut t1 = mesh.add_node("h");
    let mut t2 = mesh.add_node("p");
    let host_addr = t1.local_address().clone();
    let peer_addr = t2.local_address().clone();

    let mut host = LockstepNode::new_host("Host", Some("h".into()), manifest, cfg);
    let mut w1 = MockLotWorld::new();
    host.advance_host_tick(&mut t1).unwrap();
    let b1 = host.step_next_tick(true).unwrap().unwrap();
    w1.apply_batch(&b1);
    host.report_local_tick(&mut t1, b1.tick, 100, Some(w1.hash()))
        .unwrap();

    t2.connect(&host_addr).unwrap();
    let mut peer = LockstepNode::new_peer("Peer", Some("p".into()), manifest, host_addr.clone());

    let mut sid1 = None;
    for _ in 0..8 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
        for ev in host.drain_events() {
            if let NodeEvent::SnapshotNeeded { snapshot_id, .. } = ev {
                sid1 = Some(snapshot_id);
            }
        }
    }
    let sid1 = sid1.expect("first snapshot id");
    let _ = peer.drain_events();

    // Build two valid SnapshotSenders manually: sid1 (old) and sid2 (newer).
    let env = SnapshotEnvelope {
        session: host.session().clone(),
        redb_bytes: vec![0x5A; 128],
        stamped_command_seqs: std::collections::BTreeMap::new(),
        stamped_focus_acquire_seqs: std::collections::BTreeMap::new(),
    };
    let fp = host.session().combined_fingerprint(w1.hash());
    let sender1 = SnapshotSender::from_envelope(
        sid1,
        host.session().epoch,
        host.session().current_tick,
        fp,
        &env,
        SnapshotCompression::None,
        32,
    )
    .unwrap();
    let sid2 = SnapshotId(sid1.0 + 1);
    let sender2 = SnapshotSender::from_envelope(
        sid2,
        host.session().epoch,
        host.session().current_tick,
        fp,
        &env,
        SnapshotCompression::None,
        32,
    )
    .unwrap();

    // Deliver sid1 header + chunk 0, then supersede with sid2 header, THEN
    // inject a delayed stale sid1 header AND a delayed stale sid1 chunk 1
    // BEFORE delivering sid2's chunks!
    t1.send(
        &peer_addr,
        WireMessage::SnapshotHeader(sender1.header().clone()),
    )
    .unwrap();
    t1.send(
        &peer_addr,
        WireMessage::SnapshotChunk(sender1.chunk(0).unwrap()),
    )
    .unwrap();
    t1.send(
        &peer_addr,
        WireMessage::SnapshotHeader(sender2.header().clone()),
    )
    .unwrap();
    t1.send(
        &peer_addr,
        WireMessage::SnapshotHeader(sender1.header().clone()),
    )
    .unwrap();
    t1.send(
        &peer_addr,
        WireMessage::SnapshotChunk(sender1.chunk(1).unwrap()),
    )
    .unwrap();
    for i in 0..sender2.header().total_chunks {
        t1.send(
            &peer_addr,
            WireMessage::SnapshotChunk(sender2.chunk(i).unwrap()),
        )
        .unwrap();
    }

    let mut applied_sid = None;
    let mut failed_events = Vec::new();
    for _ in 0..10 {
        mesh.step();
        peer.poll(&mut t2);
        for ev in peer.drain_events() {
            match ev {
                NodeEvent::ApplySnapshot { snapshot_id, .. } => {
                    applied_sid = Some(snapshot_id);
                    peer.confirm_snapshot_applied(&mut t2, snapshot_id).unwrap();
                }
                NodeEvent::SnapshotFailed { snapshot_id, error } => {
                    failed_events.push((snapshot_id, error));
                }
                _ => {}
            }
        }
    }
    assert_eq!(
        applied_sid,
        Some(sid2),
        "newer snapshot {sid2:?} must supersede stale {sid1:?} and complete cleanly"
    );
    assert!(
        failed_events.is_empty(),
        "stale chunks/headers from superseded transfer must never trigger SnapshotFailed: {failed_events:?}"
    );
}

#[test]
fn send_snapshot_bounded_catchup_replay_survives_backpressure_with_many_unapplied_batches() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 0,
        max_ticks_ahead_of_slowest: 200,
        // Peer receive buffer capacity = 100 * 2 = 200 batches. Staging 150
        // catch-up batches + 80 live ticks scheduled DURING backpressured
        // streaming would overflow and permanently strand the peer if live
        // ticks overtook `ActiveSnapshotTx::catchup_batches`.
        retained_batch_history: 100,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9110);
    let mut t1 = mesh.add_node("h");
    let mut t2 = mesh.add_node("p");
    let host_addr = t1.local_address().clone();
    let peer_addr = t2.local_address().clone();

    let mut host = LockstepNode::new_host("Host", Some("h".into()), manifest, cfg);
    let mut w1 = MockLotWorld::new();
    // Advance host to tick 2.
    for _ in 0..2 {
        host.advance_host_tick(&mut t1).unwrap();
        let b = host.step_next_tick(true).unwrap().unwrap();
        w1.apply_batch(&b);
        host.report_local_tick(&mut t1, b.tick, 100, Some(w1.hash()))
            .unwrap();
    }
    // Schedule 150 unapplied batches (ticks 3..=152) before the joiner connects!
    for _ in 0..150 {
        host.advance_host_tick(&mut t1).unwrap();
    }
    assert_eq!(host.session().current_tick, Tick(2));

    // Constrain host->peer link to tight backpressure so both snapshot chunks
    // and the 150 catch-up batches MUST stream under SNAPSHOT_OUTBOUND_HIGH_WATER.
    mesh.set_link_config(
        &host_addr,
        &peer_addr,
        LinkConfig {
            latency_steps: 0,
            max_in_flight_per_direction: 4,
            ..LinkConfig::default()
        },
    );
    t2.connect(&host_addr).unwrap();
    let mut peer = LockstepNode::new_peer("Joiner", Some("p".into()), manifest, host_addr.clone());
    let mut w2 = MockLotWorld::new();

    let mut sid = None;
    for _ in 0..16 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
        for ev in host.drain_events() {
            if let NodeEvent::SnapshotNeeded { snapshot_id, .. } = ev {
                sid = Some(snapshot_id);
            }
        }
        if sid.is_some() {
            break;
        }
    }
    let sid = sid.expect("host must emit SnapshotNeeded");
    // Multi-chunk payload + 150 unapplied batches would overflow 256 if enqueued
    // synchronously; bounded cursor in ActiveSnapshotTx must keep peer connected.
    let mut large_world = w1.to_redb_bytes();
    large_world.resize(4096, 0x3C);
    host.send_snapshot(
        &mut t1,
        sid,
        w1.hash(),
        large_world,
        SnapshotCompression::None,
        64,
    )
    .unwrap();

    // Host steps its 150 scheduled batches + schedules 80 MORE live ticks
    // while `ActiveSnapshotTx` is still actively backpressured! Every live tick
    // must append behind `catchup_batches` so live ticks can never overtake
    // snapshot chunks or earlier catch-up batches and strand the peer.
    assert!(
        host.active_snapshot_tx_count() > 0,
        "snapshot transfer must still be active under tight backpressure"
    );
    while let Some(b) = host.step_next_tick(true).unwrap() {
        w1.apply_batch(&b);
        host.report_local_tick(&mut t1, b.tick, 100, Some(w1.hash()))
            .unwrap();
    }
    for _ in 0..80 {
        host.advance_host_tick(&mut t1).unwrap();
        let b_live = host.step_next_tick(true).unwrap().unwrap();
        w1.apply_batch(&b_live);
        host.report_local_tick(&mut t1, b_live.tick, 100, Some(w1.hash()))
            .unwrap();
    }
    assert_eq!(host.session().current_tick, Tick(232));

    // Pump mesh until peer drains all chunks + all 150 catch-up + all 80 live
    // batches in strict monotonic order without disconnecting or stalling.
    for _ in 0..400 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
        for ev in peer.drain_events() {
            match ev {
                NodeEvent::ApplySnapshot {
                    snapshot_id,
                    redb_bytes,
                    ..
                } => {
                    w2 = MockLotWorld::from_redb_bytes(&redb_bytes);
                    peer.confirm_snapshot_applied(&mut t2, snapshot_id).unwrap();
                }
                NodeEvent::SessionEnded { reason } => {
                    panic!(
                        "healthy joiner must not disconnect under bounded catchup replay: {reason}"
                    );
                }
                _ => {}
            }
        }
        while let Some(b) = peer.step_next_tick(true).unwrap() {
            w2.apply_batch(&b);
            peer.report_local_tick(&mut t2, b.tick, 100, Some(w2.hash()))
                .unwrap();
        }
        if peer.session().current_tick == Tick(232) {
            break;
        }
    }
    assert_eq!(peer.session().current_tick, Tick(232));
    assert_eq!(host.session().players.len(), 2);
    assert_eq!(peer.session().players.len(), 2);
    assert_eq!(
        host.session().session_fingerprint(),
        peer.session().session_fingerprint()
    );
}
