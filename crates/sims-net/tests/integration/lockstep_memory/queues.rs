//! Oversized commands, deferred fingerprints, queue headroom, clamped pacing,
//! host loss during a join, saturated outboxes, stale acks and partitions.

use super::*;

#[test]
fn oversized_single_peer_command_is_dropped_without_head_of_line_blocking() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 0,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9104);
    let mut t1 = mesh.add_node("h");
    let mut t2 = mesh.add_node("p");
    let host_addr = t1.local_address().clone();

    let mut host = LockstepNode::new_host("Host", Some("h".into()), manifest, cfg);
    let mut peer = LockstepNode::new_peer("Peer", Some("p".into()), manifest, host_addr.clone());
    t2.connect(&host_addr).unwrap();

    for _ in 0..8 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
    }
    host.advance_host_tick(&mut t1).unwrap();
    let _ = host.step_next_tick(true).unwrap();
    for _ in 0..4 {
        mesh.step();
        peer.poll(&mut t2);
        let _ = peer.step_next_tick(true).unwrap();
    }
    let _ = peer.drain_events();

    // Construct a command whose SubmitCommand fits under MAX_WIRE_FRAME_BYTES
    // (4 MiB) on the wire, yet exceeds `max_batch_bytes` (MAX_WIRE_FRAME_BYTES - 1024).
    let oversized = Command::AnswerBlockingDialog {
        dialog_id: DialogId(1),
        answer: DialogAnswer {
            status: 2,
            bitmap_id: None,
            text: Some("x".repeat(sims_net::MAX_WIRE_FRAME_BYTES - 512)),
        },
    };
    assert!(
        host.submit_command(&mut t1, oversized.clone()).is_err(),
        "host local submission must reject oversized single command"
    );
    assert!(
        peer.submit_command(&mut t2, oversized.clone()).is_err(),
        "peer local submission must reject oversized single command"
    );

    // Now inject the oversized command directly on the wire as a peer
    // SubmitCommand, followed immediately by a legitimate SetPaused(true).
    t2.send(
        &host_addr,
        WireMessage::SubmitCommand {
            epoch: host.session().epoch,
            seq: sims_net::CommandSeq(1),
            command: oversized,
        },
    )
    .unwrap();
    let good_seq = peer
        .submit_command_tracked(&mut t2, Command::SetPaused { paused: true })
        .unwrap()
        .unwrap();

    let mut saw_dropped_seq1 = false;
    for _ in 0..8 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
        for ev in peer.drain_events() {
            if ev
                == (NodeEvent::CommandDropped {
                    seq: sims_net::CommandSeq(1),
                })
            {
                saw_dropped_seq1 = true;
            }
        }
    }
    assert!(
        saw_dropped_seq1,
        "host must drop oversized peer command with CommandDropped"
    );

    // Advance one tick: the subsequent valid command MUST commit with zero
    // head-of-line blocking!
    let _ = good_seq;
    host.advance_host_tick(&mut t1).unwrap();
    let applied = host.step_next_tick(true).unwrap().expect("tick 2");
    assert!(
        applied
            .commands
            .iter()
            .any(|c| matches!(c.stamped.command, Command::SetPaused { paused: true })),
        "valid command after oversized command must not be head-of-line blocked"
    );
    assert!(host.session().time.explicit_pause);
}

#[test]
fn peer_defers_host_fingerprint_drift_check_under_tick_delay() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 2,
        fingerprint_interval: 2,
        max_ticks_ahead_of_slowest: 6,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9105);
    let mut t1 = mesh.add_node("h");
    let mut t2 = mesh.add_node("p");
    let host_addr = t1.local_address().clone();

    let mut host = LockstepNode::new_host("Host", Some("h".into()), manifest, cfg);
    let mut peer = LockstepNode::new_peer("Peer", Some("p".into()), manifest, host_addr.clone());
    t2.connect(&host_addr).unwrap();
    for _ in 0..8 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
    }

    let mut w1 = MockLotWorld::new();
    let mut w2 = MockLotWorld::new();

    // Host schedules and steps ticks 1, 2, 3. Tick 3 carries host_fingerprint for Tick(2)!
    for _ in 0..3 {
        host.advance_host_tick(&mut t1).unwrap();
        let b = host.step_next_tick(true).unwrap().unwrap();
        w1.apply_batch(&b);
        host.report_local_tick(&mut t1, b.tick, 200, Some(w1.hash()))
            .unwrap();
    }
    // Deliver TickBatch(1..=3) to peer BEFORE peer executes tick 2!
    for _ in 0..4 {
        mesh.step();
        peer.poll(&mut t2);
    }
    assert_eq!(peer.session().current_tick, Tick(0));

    // Step tick 1 cleanly on peer.
    let b1 = peer.step_next_tick(false).unwrap().expect("tick 1");
    w2.apply_batch(&b1);
    peer.report_local_tick(&mut t2, b1.tick, 200, Some(w2.hash()))
        .unwrap();

    // Corrupt peer world before stepping tick 2!
    w2.corrupt_salt = 0xDEAD_BEEF;
    let b2 = peer.step_next_tick(false).unwrap().expect("tick 2");
    w2.apply_batch(&b2);
    peer.report_local_tick(&mut t2, b2.tick, 200, Some(w2.hash()))
        .unwrap();

    let events = peer.drain_events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, NodeEvent::DriftDetected { tick: Tick(2), .. })),
        "peer must detect deferred host_fingerprint drift immediately upon executing tick 2: {events:?}"
    );
    assert!(
        peer.is_syncing(),
        "peer must immediately request snapshot recovery on deferred drift detection"
    );
}

#[test]
fn peer_local_command_queue_headroom_tracks_host_ingress_and_recovers() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 0,
        max_commands_per_peer_per_tick: 8, // host ingress cap = max(8*4, 32) = 32
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9106);
    let mut t1 = mesh.add_node("h");
    let mut t2 = mesh.add_node("p");
    let host_addr = t1.local_address().clone();

    let mut host = LockstepNode::new_host("Host", Some("h".into()), manifest, cfg);
    let mut peer = LockstepNode::new_peer("Peer", Some("p".into()), manifest, host_addr.clone());
    assert_eq!(peer.local_command_queue_headroom(), 0);
    t2.connect(&host_addr).unwrap();
    for _ in 0..8 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
    }
    assert_eq!(
        peer.local_command_queue_headroom(),
        32,
        "ready peer headroom must match host per-peer ingress cap (32), not 256"
    );

    // Submit 32 commands: headroom drops to 0.
    for i in 0..32u8 {
        peer.submit_command_tracked(
            &mut t2,
            Command::SetCameraRotation {
                rotation: CameraRotation::new(i % 4),
            },
        )
        .unwrap();
    }
    assert_eq!(peer.local_command_queue_headroom(), 0);

    // Deliver and step 1 host tick (stamps 8 commands) -> peer steps -> headroom recovers to 8!
    for _ in 0..4 {
        mesh.step();
        host.poll(&mut t1);
    }
    host.advance_host_tick(&mut t1).unwrap();
    let _ = host.step_next_tick(true).unwrap();
    for _ in 0..4 {
        mesh.step();
        peer.poll(&mut t2);
        let _ = peer.step_next_tick(true).unwrap();
    }
    assert_eq!(
        peer.local_command_queue_headroom(),
        8,
        "stepping 8 stamped commands must restore exactly 8 headroom slots"
    );
}

#[test]
fn clamped_sim_step_us_prevents_pacing_freeze_and_wire_hygiene_rejects_malformed_hello_welcome() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 0,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9107);
    let mut t_host = mesh.add_node("h");
    let mut t_bad_name = mesh.add_node("bad");
    let mut t_peer = mesh.add_node("p");
    let host_addr = t_host.local_address().clone();

    let mut host = LockstepNode::new_host("Host", Some("h".into()), manifest, cfg);
    t_bad_name.connect(&host_addr).unwrap();
    let mut bad_peer =
        LockstepNode::new_peer("Bad\nName", Some("bad".into()), manifest, host_addr.clone());

    let mut rejected = None;
    for _ in 0..8 {
        mesh.step();
        host.poll(&mut t_host);
        bad_peer.poll(&mut t_bad_name);
        for ev in bad_peer.drain_events() {
            if let NodeEvent::JoinRejected(reason) = ev {
                rejected = Some(reason);
            }
        }
    }
    assert_eq!(rejected, Some(RejectReason::InvalidPlayerName));

    // Spoofed Welcome with assigned_player == host_id must be rejected with InvalidConfig.
    let mut t_fake_host = mesh.add_node("fake");
    let mut t_victim = mesh.add_node("victim");
    let fake_addr = t_fake_host.local_address().clone();
    let victim_addr = t_victim.local_address().clone();
    t_victim.connect(&fake_addr).unwrap();
    let mut victim =
        LockstepNode::new_peer("Victim", Some("victim".into()), manifest, fake_addr.clone());
    mesh.step();
    victim.poll(&mut t_victim);
    t_fake_host
        .send(
            &victim_addr,
            WireMessage::Welcome {
                epoch: Epoch(1),
                assigned_player: PlayerId(1),
                host_id: PlayerId(1),
                config: SessionConfig::default(),
                current_tick: Tick(0),
                session_state: Box::new(host.session().clone()),
                snapshot_id: None,
                roster: Vec::new(),
            },
        )
        .unwrap();
    mesh.step();
    victim.poll(&mut t_victim);
    assert!(
        victim
            .drain_events()
            .contains(&NodeEvent::JoinRejected(RejectReason::InvalidConfig)),
        "Welcome assigning host_id to peer must be rejected"
    );

    // Peer sends malformed u32::MAX sim_step_us in TickAck -> pacing stays bounded <= 1250 ms!
    t_peer.connect(&host_addr).unwrap();
    let mut peer = LockstepNode::new_peer("Peer", Some("p".into()), manifest, host_addr.clone());
    for _ in 0..8 {
        mesh.step();
        host.poll(&mut t_host);
        peer.poll(&mut t_peer);
    }
    host.advance_host_tick(&mut t_host).unwrap();
    let _ = host.step_next_tick(true).unwrap();
    mesh.step();
    peer.poll(&mut t_peer);
    let _ = peer.step_next_tick(true).unwrap();
    t_peer
        .send(
            &host_addr,
            WireMessage::TickAck {
                epoch: host.session().epoch,
                tick: Tick(1),
                sim_step_us: u32::MAX,
                fingerprint: None,
            },
        )
        .unwrap();
    mesh.step();
    host.poll(&mut t_host);
    host.advance_host_tick(&mut t_host).unwrap();
    assert!(
        host.pacing_hint_ms() <= 1_250,
        "malformed u32::MAX sim_step_us must be clamped (got {} ms)",
        host.pacing_hint_ms()
    );
}

#[test]
fn mid_join_peer_ends_cleanly_when_host_disconnects_before_join_commits() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 0,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9108);
    let mut t1 = mesh.add_node("p1");
    let mut t2 = mesh.add_node("p2");
    let mut t3 = mesh.add_node("p3");

    let mut n1 = LockstepNode::new_host("P1", Some("p1".into()), manifest, cfg);
    t2.connect(t1.local_address()).unwrap();
    let mut n2 = LockstepNode::new_peer(
        "P2",
        Some("p2".into()),
        manifest,
        t1.local_address().clone(),
    );
    for _ in 0..8 {
        mesh.step();
        n1.poll(&mut t1);
        n2.poll(&mut t2);
    }
    // Step tick 1 so P2 is active in `session.players`.
    n1.advance_host_tick(&mut t1).unwrap();
    let _ = n1.step_next_tick(true).unwrap();
    for _ in 0..6 {
        mesh.step();
        n1.poll(&mut t1);
        n2.poll(&mut t2);
        let _ = n2.step_next_tick(true).unwrap();
    }
    assert_eq!(n2.session().players.len(), 2);

    // P3 starts mid-game join (receives Welcome with assigned_player=3, snapshot_id=Some(1)),
    // so P3 has local_player_id == Some(3) but is NOT yet in session.players!
    t3.connect(t1.local_address()).unwrap();
    t3.connect(t2.local_address()).unwrap();
    let mut n3 = LockstepNode::new_peer(
        "P3",
        Some("p3".into()),
        manifest,
        t1.local_address().clone(),
    );
    for _ in 0..8 {
        mesh.step();
        n1.poll(&mut t1);
        n3.poll(&mut t3);
    }
    assert_eq!(n3.local_player_id(), Some(PlayerId(3)));
    assert!(n3.is_syncing());
    let _ = n3.drain_events();

    // P1 disconnects BEFORE P3's PlayerJoined commits!
    n1.leave_gracefully(&mut t1).unwrap();
    let _ = t1.disconnect(t2.local_address());
    let _ = t1.disconnect(t3.local_address());
    for _ in 0..8 {
        mesh.step();
        n2.poll(&mut t2);
        n3.poll(&mut t3);
    }
    assert_eq!(n2.role(), PlayerRole::Host, "P2 must promote cleanly");
    let p3_events = n3.drain_events();
    assert!(
        p3_events
            .iter()
            .any(|e| matches!(e, NodeEvent::SessionEnded { .. })),
        "mid-join P3 must emit SessionEnded instead of hanging in AwaitingFailover: {p3_events:?}"
    );
}

#[test]
fn saturated_peer_outbox_delivers_deferred_drift_resync_and_snapshot_completion_ack() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 2,
        fingerprint_interval: 2,
        max_ticks_ahead_of_slowest: 6,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9111);
    let mut t1 = mesh.add_node("h");
    let mut t2 = mesh.add_node("p");
    let host_addr = t1.local_address().clone();
    let peer_addr = t2.local_address().clone();

    let mut host = LockstepNode::new_host("Host", Some("h".into()), manifest, cfg);
    let mut peer = LockstepNode::new_peer("Peer", Some("p".into()), manifest, host_addr.clone());
    t2.connect(&host_addr).unwrap();
    for _ in 0..8 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
    }

    let mut w1 = MockLotWorld::new();
    let mut w2 = MockLotWorld::new();

    // Host schedules & steps ticks 1, 2, 3 (tick 3 carries host_fingerprint for Tick(2)).
    for _ in 0..3 {
        host.advance_host_tick(&mut t1).unwrap();
        let b = host.step_next_tick(true).unwrap().unwrap();
        w1.apply_batch(&b);
        host.report_local_tick(&mut t1, b.tick, 100, Some(w1.hash()))
            .unwrap();
    }
    for _ in 0..4 {
        mesh.step();
        peer.poll(&mut t2);
    }

    // Step tick 1 cleanly on peer.
    let b1 = peer.step_next_tick(false).unwrap().unwrap();
    w2.apply_batch(&b1);
    peer.report_local_tick(&mut t2, b1.tick, 100, Some(w2.hash()))
        .unwrap();

    // Saturate peer->host link (`max_in_flight = 1`) and fill `peer_outbound` to 256!
    mesh.set_link_config(
        &peer_addr,
        &host_addr,
        LinkConfig {
            latency_steps: 0,
            max_in_flight_per_direction: 1,
            ..LinkConfig::default()
        },
    );
    let mut queued = 0usize;
    while peer
        .submit_command(
            &mut t2,
            Command::SetCameraRotation {
                rotation: CameraRotation::new((queued % 4) as u8),
            },
        )
        .is_ok()
    {
        queued += 1;
        if queued > 300 {
            panic!("peer_outbound should saturate at 256 + 1 in-flight");
        }
    }
    assert!(queued >= 256);

    // Corrupt peer world and step tick 2 while `peer_outbound` is 100% full!
    w2.corrupt_salt = 0xBAD0_1234;
    let b2 = peer.step_next_tick(false).unwrap().unwrap();
    w2.apply_batch(&b2);
    peer.report_local_tick(&mut t2, b2.tick, 100, Some(w2.hash()))
        .unwrap();
    assert!(
        peer.is_syncing(),
        "peer must enter syncing on deferred drift even with full outbox"
    );

    // Unblock peer->host link: priority `peer_pending_resync` MUST reach host
    // immediately and trigger SnapshotNeeded!
    mesh.set_link_config(&peer_addr, &host_addr, LinkConfig::default());
    let mut sid = None;
    for _ in 0..10 {
        mesh.step();
        peer.poll(&mut t2);
        host.poll(&mut t1);
        for ev in host.drain_events() {
            if let NodeEvent::SnapshotNeeded { snapshot_id, .. } = ev {
                sid = Some(snapshot_id);
            }
        }
        if sid.is_some() {
            break;
        }
    }
    let sid = sid.expect("RequestSnapshot must survive peer_outbound saturation");
    host.send_snapshot(
        &mut t1,
        sid,
        w1.hash(),
        w1.to_redb_bytes(),
        SnapshotCompression::None,
        4096,
    )
    .unwrap();

    // Deliver snapshot to peer.
    let mut apply_ev = None;
    for _ in 0..8 {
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
                apply_ev = Some((snapshot_id, redb_bytes));
            }
        }
        if apply_ev.is_some() {
            break;
        }
    }
    let (apply_sid, redb_bytes) = apply_ev.expect("peer must receive ApplySnapshot");

    // Re-saturate peer_outbound to 256 right before `confirm_snapshot_applied`!
    mesh.set_link_config(
        &peer_addr,
        &host_addr,
        LinkConfig {
            latency_steps: 0,
            max_in_flight_per_direction: 1,
            ..LinkConfig::default()
        },
    );
    while peer
        .submit_command(
            &mut t2,
            Command::SetCameraRotation {
                rotation: CameraRotation::NORTH,
            },
        )
        .is_ok()
    {}

    w2 = MockLotWorld::from_redb_bytes(&redb_bytes);
    peer.confirm_snapshot_applied(&mut t2, apply_sid).unwrap();

    // Unblock peer->host link and verify host receives SnapshotAck(complete=true)
    // and transitions peer back from Syncing to Ready!
    mesh.set_link_config(&peer_addr, &host_addr, LinkConfig::default());
    for _ in 0..10 {
        mesh.step();
        peer.poll(&mut t2);
        host.poll(&mut t1);
    }
    // Drain any queued camera commands and advance enough ticks for the host's
    // per-peer ingress queue to empty.
    for _ in 0..10 {
        let _ = host.advance_host_tick(&mut t1).unwrap();
        if let Some(b) = host.step_next_tick(true).unwrap() {
            w1.apply_batch(&b);
            host.report_local_tick(&mut t1, b.tick, 100, Some(w1.hash()))
                .unwrap();
        }
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
        while let Some(b) = peer.step_next_tick(true).unwrap() {
            w2.apply_batch(&b);
            peer.report_local_tick(&mut t2, b.tick, 100, Some(w2.hash()))
                .unwrap();
        }
    }
    // Drain earlier events, then submit a fresh peer command (`SetPaused`) and
    // verify host accepts and stamps it (NOT dropped with PeerSyncing!),
    // directly proving host transitioned peer back to `PeerStatus::Ready`.
    let _ = host.drain_events();
    let _ = peer.drain_events();
    peer.submit_command(&mut t2, Command::SetPaused { paused: true })
        .unwrap();
    for _ in 0..6 {
        mesh.step();
        peer.poll(&mut t2);
        host.poll(&mut t1);
        let _ = host.advance_host_tick(&mut t1).unwrap();
        if let Some(b) = host.step_next_tick(true).unwrap() {
            w1.apply_batch(&b);
            host.report_local_tick(&mut t1, b.tick, 100, Some(w1.hash()))
                .unwrap();
        }
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
        while let Some(b) = peer.step_next_tick(true).unwrap() {
            w2.apply_batch(&b);
            peer.report_local_tick(&mut t2, b.tick, 100, Some(w2.hash()))
                .unwrap();
        }
    }
    for ev in peer.drain_events() {
        assert!(
            !matches!(ev, NodeEvent::CommandDropped { .. }),
            "fresh peer command after SnapshotAck must not be dropped as PeerSyncing: {ev:?}"
        );
    }
    for ev in host.drain_events() {
        assert!(
            !matches!(
                ev,
                NodeEvent::SnapshotNeeded { .. } | NodeEvent::DriftDetected { .. }
            ),
            "no spurious resync should occur after snapshot recovery: {ev:?}"
        );
    }
    assert!(
        host.session().time.explicit_pause,
        "host must accept and commit fresh peer SetPaused after SnapshotAck"
    );
    assert!(peer.session().time.explicit_pause);
    assert_eq!(w1, w2);
    assert_eq!(host.session().current_tick, peer.session().current_tick);
}

#[test]
fn confirm_snapshot_applied_prunes_stale_tick_ack_and_preserves_host_queued_in_flight_commands() {
    let manifest = ManifestDigest([0xBB; 32]);
    let cfg = SessionConfig {
        tick_delay: 1,
        fingerprint_interval: 2,
        max_commands_per_peer_per_tick: 8, // host ingress cap = 32
        max_ticks_ahead_of_slowest: 6,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9113);
    let mut t1 = mesh.add_node("h");
    let mut t2 = mesh.add_node("p");
    let host_addr = t1.local_address().clone();
    let peer_addr = t2.local_address().clone();

    let mut host = LockstepNode::new_host("Host", Some("h".into()), manifest, cfg);
    let mut peer = LockstepNode::new_peer("Peer", Some("p".into()), manifest, host_addr.clone());
    t2.connect(&host_addr).unwrap();
    for _ in 0..8 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
    }

    let mut w1 = MockLotWorld::new();
    let mut w2 = MockLotWorld::new();

    // Advance host and peer cleanly to Tick(1).
    host.advance_host_tick(&mut t1).unwrap();
    let b1 = host.step_next_tick(true).unwrap().unwrap();
    w1.apply_batch(&b1);
    host.report_local_tick(&mut t1, b1.tick, 100, Some(w1.hash()))
        .unwrap();
    for _ in 0..4 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
    }
    let pb1 = peer.step_next_tick(true).unwrap().unwrap();
    w2.apply_batch(&pb1);
    peer.report_local_tick(&mut t2, pb1.tick, 100, Some(w2.hash()))
        .unwrap();

    // Submit 10 peer commands into host ingress (`host_pending_commands`)
    // BEFORE Tick(2): Tick(2) stamps 8 (`max_commands_per_peer_per_tick = 8`)
    // and leaves 2 queued on host across the Tick(2) snapshot.
    for i in 0..10u8 {
        peer.submit_command(
            &mut t2,
            Command::SetCameraRotation {
                rotation: CameraRotation::new(i % 4),
            },
        )
        .unwrap();
    }
    for _ in 0..4 {
        mesh.step();
        peer.poll(&mut t2);
        host.poll(&mut t1);
    }
    assert_eq!(peer.local_command_queue_headroom(), 22);

    // Host schedules & steps Tick(2): stamps 8 of the 10 commands (leaving 2 in
    // `host_pending_commands`) and records host fingerprint for Tick(2).
    host.advance_host_tick(&mut t1).unwrap();
    let b2 = host.step_next_tick(true).unwrap().unwrap();
    w1.apply_batch(&b2);
    host.report_local_tick(&mut t1, b2.tick, 100, Some(w1.hash()))
        .unwrap();
    for _ in 0..4 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
    }

    // Backpressure peer->host (`max_in_flight = 1`) and queue 20 filler commands
    // BEFORE `report_local_tick(Tick(2))` so the diverged `TickAck(tick=2)` is
    // guaranteed to sit deep inside `peer_outbound` when `confirm_snapshot_applied`
    // runs (even after priority `RequestSnapshot` jumps ahead and completes).
    mesh.set_link_config(
        &peer_addr,
        &host_addr,
        LinkConfig {
            latency_steps: 0,
            max_in_flight_per_direction: 1,
            ..LinkConfig::default()
        },
    );
    for i in 0..20u8 {
        peer.submit_command(
            &mut t2,
            Command::SetCameraRotation {
                rotation: CameraRotation::new(i % 4),
            },
        )
        .unwrap();
    }
    // Corrupt peer world and step Tick(2): queues diverged `TickAck(tick=2)` at
    // the back of `peer_outbound` behind the 19 queued filler commands.
    w2.corrupt_salt = 0xDEAD_BEEF;
    let pb2 = peer.step_next_tick(true).unwrap().unwrap();
    w2.apply_batch(&pb2);
    peer.report_local_tick(&mut t2, pb2.tick, 100, Some(w2.hash()))
        .unwrap();

    // Host schedules Tick(3) (carrying host_fingerprint(Tick(2))) WITHOUT
    // stepping Tick(3), so host stays at `current_tick == Tick(2)`.
    host.advance_host_tick(&mut t1).unwrap();
    for _ in 0..4 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
    }
    assert!(
        peer.is_syncing(),
        "peer must detect drift at Tick(2) from Tick(3)'s host_fingerprint while host is still at Tick(2)"
    );

    // Priority `RequestSnapshot` jumps ahead of the remaining queued fillers
    // and the stale `TickAck(tick=2)` still sitting in `peer_outbound`.
    let mut sid = None;
    for _ in 0..6 {
        mesh.step();
        peer.poll(&mut t2);
        host.poll(&mut t1);
        for ev in host.drain_events() {
            if let NodeEvent::SnapshotNeeded { snapshot_id, .. } = ev {
                sid = Some(snapshot_id);
            }
        }
        if sid.is_some() {
            break;
        }
    }
    let sid = sid.expect("host must emit SnapshotNeeded at Tick(2)");
    assert_eq!(host.session().current_tick, Tick(2));

    // Host sends snapshot at `at_tick = Tick(2)` (which stamped only the first
    // 8 commands; commands 9 & 10 are STILL sitting in host ingress, and the
    // stale `TickAck(tick=2)` is still queued behind fillers in `peer_outbound`).
    host.send_snapshot(
        &mut t1,
        sid,
        w1.hash(),
        w1.to_redb_bytes(),
        SnapshotCompression::None,
        4096,
    )
    .unwrap();
    let mut apply_ev = None;
    for _ in 0..8 {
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
                apply_ev = Some((snapshot_id, redb_bytes));
            }
        }
        if apply_ev.is_some() {
            break;
        }
    }
    let (apply_sid, redb_bytes) = apply_ev.expect("peer must receive ApplySnapshot");
    w2 = MockLotWorld::from_redb_bytes(&redb_bytes);
    peer.confirm_snapshot_applied(&mut t2, apply_sid).unwrap();

    // Verify P2 #2: un-stamped host-queued commands (commands 9 & 10 sent at
    // Tick(1) <= at_tick) plus still-queued fillers were NOT prematurely
    // retired by `confirm_snapshot_applied`!
    assert!(
        peer.local_command_queue_headroom() <= 20,
        "confirm_snapshot_applied must preserve in-flight tracking for commands not yet stamped into at_tick (got headroom {})",
        peer.local_command_queue_headroom()
    );

    // Unblock peer->host link completely and drain everything.
    mesh.set_link_config(&peer_addr, &host_addr, LinkConfig::default());
    let _ = host.drain_events();
    for _ in 0..10 {
        mesh.step();
        peer.poll(&mut t2);
        host.poll(&mut t1);
    }

    // Verify P2 #1: the pruned pre-snapshot diverged `TickAck(tick=2)` did NOT
    // flush behind `SnapshotAck(complete=true)` and trigger a second resync!
    for ev in host.drain_events() {
        assert!(
            !matches!(
                ev,
                NodeEvent::SnapshotNeeded { .. } | NodeEvent::DriftDetected { .. }
            ),
            "stale pre-snapshot TickAck must be pruned so it never triggers a second resync: {ev:?}"
        );
    }

    // Step host's Tick(3) and advance enough ticks to stamp every queued command,
    // verifying peer converges and headroom returns to full 32!
    let b3 = host.step_next_tick(true).unwrap().unwrap();
    w1.apply_batch(&b3);
    host.report_local_tick(&mut t1, b3.tick, 100, Some(w1.hash()))
        .unwrap();
    for _ in 0..10 {
        let _ = host.advance_host_tick(&mut t1).unwrap();
        if let Some(b) = host.step_next_tick(true).unwrap() {
            w1.apply_batch(&b);
            host.report_local_tick(&mut t1, b.tick, 100, Some(w1.hash()))
                .unwrap();
        }
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
        while let Some(b) = peer.step_next_tick(true).unwrap() {
            w2.apply_batch(&b);
            peer.report_local_tick(&mut t2, b.tick, 100, Some(w2.hash()))
                .unwrap();
        }
    }
    assert_eq!(peer.local_command_queue_headroom(), 32);
    assert_eq!(w1, w2);
}

#[test]
fn partition_dropped_peer_commands_age_out_and_recover_build_headroom() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 1,
        max_commands_per_peer_per_tick: 8, // host ingress cap = 32
        max_ticks_ahead_of_slowest: 6,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(9112);
    let mut t1 = mesh.add_node("h");
    let mut t2 = mesh.add_node("p");
    let host_addr = t1.local_address().clone();
    let peer_addr = t2.local_address().clone();

    let mut host = LockstepNode::new_host("Host", Some("h".into()), manifest, cfg);
    let mut peer = LockstepNode::new_peer("Peer", Some("p".into()), manifest, host_addr.clone());
    t2.connect(&host_addr).unwrap();
    for _ in 0..8 {
        mesh.step();
        host.poll(&mut t1);
        peer.poll(&mut t2);
    }
    host.advance_host_tick(&mut t1).unwrap();
    let _ = host.step_next_tick(true).unwrap();
    for _ in 0..4 {
        mesh.step();
        peer.poll(&mut t2);
        if let Some(b) = peer.step_next_tick(true).unwrap() {
            peer.report_local_tick(&mut t2, b.tick, 100, None).unwrap();
        }
    }
    assert_eq!(peer.local_command_queue_headroom(), 32);

    // Partition peer->host without disconnecting so MemoryMesh silently drops
    // all 32 submitted commands while returning Ok(()).
    mesh.set_link_config(
        &peer_addr,
        &host_addr,
        LinkConfig {
            partitioned: true,
            ..LinkConfig::default()
        },
    );
    for i in 0..32u8 {
        peer.submit_command_tracked(
            &mut t2,
            Command::SetCameraRotation {
                rotation: CameraRotation::new(i % 4),
            },
        )
        .unwrap();
    }
    assert_eq!(peer.local_command_queue_headroom(), 0);

    // Heal partition and advance ticks cleanly with no new commands ->
    // silently dropped in-flight seqs age out instead of stranding headroom at 0!
    mesh.set_link_config(&peer_addr, &host_addr, LinkConfig::default());
    for _ in 0..25 {
        let _ = host.advance_host_tick(&mut t1).unwrap();
        if let Some(b) = host.step_next_tick(true).unwrap() {
            host.report_local_tick(&mut t1, b.tick, 100, None).unwrap();
        }
        for _ in 0..3 {
            mesh.step();
            host.poll(&mut t1);
            peer.poll(&mut t2);
            while let Some(b) = peer.step_next_tick(true).unwrap() {
                peer.report_local_tick(&mut t2, b.tick, 100, None).unwrap();
            }
        }
    }
    assert_eq!(
        peer.local_command_queue_headroom(),
        32,
        "silently dropped commands during partition must age out and restore full headroom"
    );
}
