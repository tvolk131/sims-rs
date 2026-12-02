//! Oversized commands, deferred fingerprints, queue headroom, clamped pacing
//! and host loss during a join.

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
