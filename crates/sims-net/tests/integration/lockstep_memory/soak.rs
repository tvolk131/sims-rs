//! The multi-peer chaos soak.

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
