//! The chaos soak, bounded catch-up, saturated outboxes, stale acks and
//! partitions.

use super::*;

#[test]
fn multi_peer_chaos_soak_converges_under_latency_drift_mid_join_and_failover() {
    let manifest = ManifestDigest([0xAA; 32]);
    let cfg = SessionConfig {
        tick_delay: 2,
        fingerprint_interval: 3,
        max_ticks_ahead_of_slowest: 8,
        ..SessionConfig::default()
    };
    let mesh = MemoryMesh::new(0xC00B_50A4);
    let t1 = mesh.add_node("p1");
    let mut t2 = mesh.add_node("p2");
    let mut t3 = mesh.add_node("p3");
    let t4 = mesh.add_node("p4");

    // Asymmetric link latencies across the mesh.
    mesh.set_link_config(
        t1.local_address(),
        t2.local_address(),
        LinkConfig {
            latency_steps: 1,
            ..LinkConfig::default()
        },
    );
    mesh.set_link_config(
        t1.local_address(),
        t3.local_address(),
        LinkConfig {
            latency_steps: 2,
            ..LinkConfig::default()
        },
    );

    t2.connect(t1.local_address()).unwrap();
    t3.connect(t1.local_address()).unwrap();
    t2.connect(t3.local_address()).unwrap();

    let mut nodes: Vec<(bool, LockstepNode, MemoryNodeTransport, MockLotWorld)> = vec![
        (
            true,
            LockstepNode::new_host("P1", Some("p1".into()), manifest, cfg),
            t1,
            MockLotWorld::new(),
        ),
        (
            true,
            LockstepNode::new_peer("P2", Some("p2".into()), manifest, PeerAddress("p1".into())),
            t2,
            MockLotWorld::new(),
        ),
        (
            true,
            LockstepNode::new_peer("P3", Some("p3".into()), manifest, PeerAddress("p1".into())),
            t3,
            MockLotWorld::new(),
        ),
    ];

    let mut p4_joined = false;
    let mut drift_injected = false;
    let mut p1_crashed = false;
    let mut p2_crashed = false;
    let mut p4_transport = Some(t4);

    for step in 0..320u64 {
        // Tick 40: mid-game join P4 to current host (P1).
        if !p4_joined && nodes[0].1.session().current_tick >= Tick(20) {
            let mut t4 = p4_transport.take().unwrap();
            let host_addr = nodes[0].2.local_address().clone();
            t4.connect(&host_addr).unwrap();
            t4.connect(&PeerAddress("p2".into())).unwrap();
            t4.connect(&PeerAddress("p3".into())).unwrap();
            nodes.push((
                true,
                LockstepNode::new_peer("P4", Some("p4".into()), manifest, host_addr),
                t4,
                MockLotWorld::new(),
            ));
            p4_joined = true;
        }

        // Inject deliberate drift on P3 once everyone is past tick 32.
        if !drift_injected && nodes[2].1.session().current_tick >= Tick(32) {
            nodes[2].3.corrupt_salt = 0xBAD5_EED0;
            drift_injected = true;
        }

        // Crash P1 once everyone (including P4) is past tick 50.
        if !p1_crashed
            && nodes.len() == 4
            && nodes
                .iter()
                .all(|(_, n, _, _)| n.session().current_tick >= Tick(50) && !n.is_syncing())
        {
            let addrs: Vec<PeerAddress> = nodes[1..]
                .iter()
                .map(|(_, _, t, _)| t.local_address().clone())
                .collect();
            for a in addrs {
                let _ = nodes[0].2.disconnect(&a);
            }
            nodes[0].0 = false;
            p1_crashed = true;
        }

        // Second failover: crash P2 once P2, P3, P4 are past tick 70.
        if p1_crashed
            && !p2_crashed
            && nodes[1..]
                .iter()
                .all(|(_, n, _, _)| n.session().current_tick >= Tick(70) && !n.is_syncing())
        {
            let addrs: Vec<PeerAddress> = nodes[2..]
                .iter()
                .map(|(_, _, t, _)| t.local_address().clone())
                .collect();
            for a in addrs {
                let _ = nodes[1].2.disconnect(&a);
            }
            nodes[1].0 = false;
            p2_crashed = true;
        }

        mesh.step();

        // Poll all live nodes, service snapshots, submit concurrent commands, step ticks.
        let mut host_idx = None;
        for (i, (alive, node, transport, world)) in nodes.iter_mut().enumerate() {
            if !*alive {
                continue;
            }
            node.poll(transport);
            if node.role() == PlayerRole::Host {
                host_idx = Some(i);
            }
            for ev in node.drain_events() {
                match ev {
                    NodeEvent::SnapshotNeeded { snapshot_id, .. } => {
                        let _ = node.send_snapshot(
                            transport,
                            snapshot_id,
                            world.hash(),
                            world.to_redb_bytes(),
                            SnapshotCompression::Deflate,
                            64,
                        );
                    }
                    NodeEvent::ApplySnapshot {
                        snapshot_id,
                        redb_bytes,
                        ..
                    } => {
                        *world = MockLotWorld::from_redb_bytes(&redb_bytes);
                        let _ = node.confirm_snapshot_applied(transport, snapshot_id);
                    }
                    NodeEvent::SessionEnded { reason } => {
                        panic!("surviving node {i} ended unexpectedly: {reason}");
                    }
                    _ => {}
                }
            }

            // Submit periodic concurrent commands from every ready node.
            if step % 5 == (i as u64) % 5
                && node.is_ready_for_commands()
                && node.local_command_queue_headroom() > 0
            {
                let cmd = match (step + i as u64) % 3 {
                    0 => Command::SetCameraRotation {
                        rotation: CameraRotation::new(((step + i as u64) % 4) as u8),
                    },
                    1 => Command::SimActionPick {
                        sim_id: (10 + i) as u16,
                        target_id: 40,
                        menu_index: (step % 4) as i16,
                        joining: false,
                        args: [0; 4],
                    },
                    _ => Command::SetSpeed {
                        speed: if step % 2 == 0 {
                            SimSpeed::NORMAL
                        } else {
                            SimSpeed::FAST
                        },
                    },
                };
                let _ = node.submit_command(transport, cmd);
            }

            while let Some(b) = node.step_next_tick(false).unwrap() {
                world.apply_batch(&b);
                node.report_local_tick(
                    transport,
                    b.tick,
                    300 + (i as u32) * 50,
                    Some(world.hash()),
                )
                .unwrap();
            }
        }

        if let Some(hi) = host_idx {
            let (_, host, transport, _) = &mut nodes[hi];
            let _ = host.advance_host_tick(transport);
        }
    }

    assert!(p4_joined && drift_injected && p1_crashed && p2_crashed);
    // Flush remaining buffered ticks on surviving nodes (P3 host, P4 peer).
    for _ in 0..30 {
        mesh.step();
        for (alive, node, transport, world) in &mut nodes {
            if !*alive {
                continue;
            }
            node.poll(transport);
            for ev in node.drain_events() {
                if let NodeEvent::SnapshotNeeded { snapshot_id, .. } = ev {
                    let _ = node.send_snapshot(
                        transport,
                        snapshot_id,
                        world.hash(),
                        world.to_redb_bytes(),
                        SnapshotCompression::None,
                        4096,
                    );
                } else if let NodeEvent::ApplySnapshot {
                    snapshot_id,
                    redb_bytes,
                    ..
                } = ev
                {
                    *world = MockLotWorld::from_redb_bytes(&redb_bytes);
                    let _ = node.confirm_snapshot_applied(transport, snapshot_id);
                }
            }
            while let Some(b) = node.step_next_tick(true).unwrap() {
                world.apply_batch(&b);
                node.report_local_tick(transport, b.tick, 200, Some(world.hash()))
                    .unwrap();
            }
        }
    }

    assert_eq!(
        nodes[2].1.role(),
        PlayerRole::Host,
        "P3 must be promoted host"
    );
    assert_eq!(
        nodes[3].1.role(),
        PlayerRole::Peer,
        "P4 must remain peer under P3"
    );
    assert!(nodes[2].1.session().current_tick >= Tick(85));
    assert_eq!(
        nodes[2].1.session().current_tick,
        nodes[3].1.session().current_tick,
        "surviving P3 and P4 must converge to exact same tick"
    );
    assert_eq!(
        nodes[2].3, nodes[3].3,
        "surviving P3 and P4 worlds must converge bit-exact after latency + drift + mid-join + double failover"
    );
    assert_eq!(
        nodes[2].1.session().session_fingerprint(),
        nodes[3].1.session().session_fingerprint()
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
