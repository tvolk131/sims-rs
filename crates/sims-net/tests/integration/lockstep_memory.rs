//! Deterministic in-memory mesh integration tests for `sims-net`.
//!
//! Covers:
//! - 2–4 player lockstep convergence and canonical state fingerprints
//! - Multi-reason pause (explicit, Buy/Build, blocking dialog) & Mode Global 19
//! - Host speed lock & player attribution
//! - Blocking dialog first-answer-wins ordering
//! - Per-player `Selected Person ID` (Global 3) & `camera_rotation` rules
//! - Configurable tick delay buffer & adaptive pacing to slowest machine
//! - File manifest digest & mismatch rejection
//! - Mid-game join with chunked/compressed REDB snapshot transfer
//! - State drift detection & automatic snapshot recovery
//! - Deterministic host failover with epoch fencing
//! - Fault injection: latency, packet reordering, duplicate/corrupted chunks, zip bomb guard

use serde::{Deserialize, Serialize};
use sims_net::manifest::sha256_bytes;
use sims_net::{
    AppliedBatch, BUILD_ID, BuildId, BuyBuildEdit, CameraRotation, Command, CommandIgnoreReason,
    CommandOutcome, CommandRejectReason, DialogAnswer, DialogId, Epoch, FileManifest,
    FileManifestEntry, HostStepResult, LinkConfig, LockstepNode, ManifestDigest, MemoryMesh,
    MemoryNodeTransport, NodeEvent, PeerAddress, PlayerId, PlayerMode, PlayerRole, RejectReason,
    ResyncReason, SessionConfig, SimSpeed, SnapshotChunk, SnapshotCompression, SnapshotEnvelope,
    SnapshotError, SnapshotId, SnapshotReceiver, SnapshotSender, Tick, Transport, WireMessage,
    decode_framed, encode_framed,
};

/// Minimal deterministic toy lot state to stand in for `sims_sim::World`
/// during Part 1 protocol verification (serializes as mock REDB bytes).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct MockLotWorld {
    sim_ticks: u64,
    funds: i32,
    actions: Vec<(u64, u32, String)>,
    corrupt_salt: u64,
}

impl MockLotWorld {
    fn new() -> Self {
        Self {
            sim_ticks: 0,
            funds: 20_000,
            actions: Vec::new(),
            corrupt_salt: 0,
        }
    }

    fn apply_batch(&mut self, batch: &AppliedBatch) {
        if !batch.is_paused {
            self.sim_ticks += 1;
        }
        for cmd in batch.accepted_commands() {
            match &cmd.command {
                Command::SimActionPick {
                    sim_id,
                    target_id,
                    menu_index,
                    ..
                } => {
                    self.actions.push((
                        batch.tick.0,
                        cmd.issuer.0,
                        format!("pick:{sim_id}->{target_id}:{menu_index}"),
                    ));
                }
                Command::SimActionCancel {
                    sim_id,
                    interaction_uid,
                } => {
                    self.actions.push((
                        batch.tick.0,
                        cmd.issuer.0,
                        format!("cancel:{sim_id}:{interaction_uid}"),
                    ));
                }
                Command::BuyBuild(BuyBuildEdit::BuyObject { guid, .. }) => {
                    self.funds -= 250;
                    self.actions
                        .push((batch.tick.0, cmd.issuer.0, format!("buy:{guid}")));
                }
                Command::BuyBuild(BuyBuildEdit::SellObject { object_id }) => {
                    self.funds += 100;
                    self.actions
                        .push((batch.tick.0, cmd.issuer.0, format!("sell:{object_id}")));
                }
                Command::AnswerBlockingDialog { dialog_id, answer } => {
                    self.actions.push((
                        batch.tick.0,
                        cmd.issuer.0,
                        format!("dlg:{}:{}", dialog_id.0, answer.status),
                    ));
                }
                _ => {}
            }
        }
    }

    fn hash(&self) -> [u8; 32] {
        let bytes = postcard::to_allocvec(self).expect("encode mock world");
        sha256_bytes(&bytes)
    }

    fn to_redb_bytes(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("encode mock redb bytes")
    }

    fn from_redb_bytes(bytes: &[u8]) -> Self {
        postcard::from_bytes(bytes).expect("decode mock redb bytes")
    }
}

struct TestPeer {
    node: LockstepNode,
    transport: MemoryNodeTransport,
    world: MockLotWorld,
    step_us: u32,
}

impl TestPeer {
    fn submit(&mut self, command: Command) {
        self.node
            .submit_command(&mut self.transport, command)
            .expect("submit command");
    }

    fn poll_and_apply_snapshots(&mut self) -> Vec<NodeEvent> {
        self.node.poll(&mut self.transport);
        let events = self.node.drain_events();
        for ev in &events {
            if let NodeEvent::ApplySnapshot {
                snapshot_id,
                redb_bytes,
                ..
            } = ev
            {
                self.world = MockLotWorld::from_redb_bytes(redb_bytes);
                self.node
                    .confirm_snapshot_applied(&mut self.transport, *snapshot_id)
                    .expect("confirm snapshot applied");
            }
        }
        events
    }

    fn step_ready(&mut self, flush: bool) -> Vec<AppliedBatch> {
        let mut batches = Vec::new();
        while let Some(batch) = self.node.step_next_tick(flush).expect("step next tick") {
            self.world.apply_batch(&batch);
            self.node
                .report_local_tick(
                    &mut self.transport,
                    batch.tick,
                    self.step_us,
                    Some(self.world.hash()),
                )
                .expect("report local tick");
            batches.push(batch);
        }
        batches
    }
}

fn sample_manifest(tag: &[u8]) -> ManifestDigest {
    let manifest = FileManifest::from_entries([
        FileManifestEntry {
            relative_path: "GameData/Objects/Objects.far".to_string(),
            size_bytes: 1234,
            sha256: sha256_bytes(tag),
        },
        FileManifestEntry {
            relative_path: "ExpansionPack/ExpansionPack.far".to_string(),
            size_bytes: 5678,
            sha256: sha256_bytes(b"ep1-shared"),
        },
    ])
    .expect("valid manifest");
    manifest.digest()
}

#[test]
fn four_player_lockstep_convergence_over_memory_mesh() {
    let mesh = MemoryMesh::new(42);
    let manifest = sample_manifest(b"complete-collection-v1");
    let config = SessionConfig {
        tick_delay: 2,
        fingerprint_interval: 10,
        max_players: 4,
        ..SessionConfig::default()
    };

    let host_addr = PeerAddress::new("mem:host");
    let mut host = TestPeer {
        node: LockstepNode::new_host("Alice", Some("mem:host".to_string()), manifest, config),
        transport: mesh.add_node("mem:host"),
        world: MockLotWorld::new(),
        step_us: 2_000,
    };

    let mut peers = Vec::new();
    for (i, name) in ["Bob", "Carol", "Dave"].iter().enumerate() {
        let addr_str = format!("mem:p{}", i + 2);
        let mut transport = mesh.add_node(&addr_str);
        transport.connect(&host_addr).expect("connect to host");
        let node = LockstepNode::new_peer(*name, Some(addr_str), manifest, host_addr.clone());
        peers.push(TestPeer {
            node,
            transport,
            world: MockLotWorld::new(),
            step_us: 2_500 + (i as u32) * 500,
        });
    }

    // Complete handshake across all 3 peers.
    for _ in 0..4 {
        for peer in &mut peers {
            peer.poll_and_apply_snapshots();
        }
        host.poll_and_apply_snapshots();
        mesh.step();
    }
    for (idx, peer) in peers.iter().enumerate() {
        assert_eq!(
            peer.node.local_player_id(),
            Some(PlayerId((idx + 2) as u32))
        );
    }

    // Run 40 ticks with interleaved commands from all 4 players.
    for t in 1..=40u64 {
        if t == 3 {
            host.submit(Command::SelectPerson { sim_id: Some(10) });
            peers[0].submit(Command::SelectPerson { sim_id: Some(11) });
            peers[1].submit(Command::SetCameraRotation {
                rotation: CameraRotation::WEST,
            });
        }
        if t == 8 {
            peers[2].submit(Command::BuyBuild(BuyBuildEdit::BuyObject {
                guid: 0x1234,
                position: [16, 24, 0],
                facing: 2,
                container: None,
            }));
        }
        if t == 15 {
            peers[0].submit(Command::SimActionPick {
                sim_id: 11,
                target_id: 42,
                menu_index: 3,
                joining: false,
                args: [0; 4],
            });
        }
        if t == 22 {
            peers[1].submit(Command::SetSpeed {
                speed: SimSpeed::FAST,
            });
        }

        mesh.step();
        host.poll_and_apply_snapshots();
        assert!(matches!(
            host.node.advance_host_tick(&mut host.transport).unwrap(),
            HostStepResult::Scheduled(_)
        ));
        host.step_ready(false);

        mesh.step();
        for peer in &mut peers {
            let events = peer.poll_and_apply_snapshots();
            assert!(
                !events
                    .iter()
                    .any(|e| matches!(e, NodeEvent::DriftDetected { .. })),
                "unexpected drift on peer: {events:?}"
            );
            peer.step_ready(false);
        }
    }

    // Flush remaining buffered ticks on peers so all 4 reach tick 40.
    for _ in 0..5 {
        mesh.step();
        host.poll_and_apply_snapshots();
        host.step_ready(true);
        for peer in &mut peers {
            peer.poll_and_apply_snapshots();
            peer.step_ready(true);
        }
    }

    assert_eq!(host.node.session().current_tick, Tick(40));
    assert_eq!(host.node.session().players.len(), 4);
    let host_fp = host.node.session().combined_fingerprint(host.world.hash());
    for peer in &peers {
        assert_eq!(peer.node.session().current_tick, Tick(40));
        assert_eq!(peer.world, host.world);
        assert_eq!(peer.node.session(), host.node.session());
        assert_eq!(
            peer.node.session().combined_fingerprint(peer.world.hash()),
            host_fp
        );
    }
}

#[test]
fn multi_reason_pause_mode_global_19_speed_lock_and_first_answer_wins() {
    let mesh = MemoryMesh::new(7);
    let manifest = sample_manifest(b"v1");
    let config = SessionConfig {
        tick_delay: 1,
        ..SessionConfig::default()
    };

    let host_addr = PeerAddress::new("mem:host");
    let mut host = TestPeer {
        node: LockstepNode::new_host("Host", Some("mem:host".to_string()), manifest, config),
        transport: mesh.add_node("mem:host"),
        world: MockLotWorld::new(),
        step_us: 1_000,
    };
    let mut p2_t = mesh.add_node("mem:p2");
    let mut p3_t = mesh.add_node("mem:p3");
    p2_t.connect(&host_addr).unwrap();
    p3_t.connect(&host_addr).unwrap();
    let mut p2 = TestPeer {
        node: LockstepNode::new_peer(
            "P2",
            Some("mem:p2".to_string()),
            manifest,
            host_addr.clone(),
        ),
        transport: p2_t,
        world: MockLotWorld::new(),
        step_us: 1_000,
    };
    let mut p3 = TestPeer {
        node: LockstepNode::new_peer("P3", Some("mem:p3".to_string()), manifest, host_addr),
        transport: p3_t,
        world: MockLotWorld::new(),
        step_us: 1_000,
    };

    // Handshake + tick 1 joins P2 and P3.
    for _ in 0..4 {
        p2.poll_and_apply_snapshots();
        p3.poll_and_apply_snapshots();
        host.poll_and_apply_snapshots();
        mesh.step();
    }
    host.node.advance_host_tick(&mut host.transport).unwrap();
    host.step_ready(true);
    mesh.step();
    p2.poll_and_apply_snapshots();
    p3.poll_and_apply_snapshots();
    p2.step_ready(true);
    p3.step_ready(true);

    // 1. Multi-reason pause & Mode Global 19 aggregation.
    assert!(!host.node.session().is_paused());
    assert_eq!(host.node.session().effective_mode(), PlayerMode::Live);
    assert_eq!(host.node.session().mode_global_19(), 2);

    // P2 enters Buy, P3 enters Build -> Mode Global 19 must be Build (0), paused!
    p2.node
        .submit_command(
            &mut p2.transport,
            Command::SetMode {
                mode: PlayerMode::Buy,
            },
        )
        .unwrap();
    p3.node
        .submit_command(
            &mut p3.transport,
            Command::SetMode {
                mode: PlayerMode::Build,
            },
        )
        .unwrap();
    mesh.step();
    host.poll_and_apply_snapshots();
    host.node.advance_host_tick(&mut host.transport).unwrap();
    host.step_ready(true);

    assert!(host.node.session().is_paused());
    assert_eq!(host.node.session().effective_mode(), PlayerMode::Build);
    assert_eq!(host.node.session().mode_global_19(), 0);
    assert_eq!(
        host.node.session().pause_reasons().players_in_buy_or_build,
        vec![
            (PlayerId(2), PlayerMode::Buy),
            (PlayerId(3), PlayerMode::Build)
        ]
    );

    // P3 disconnects while in Build -> Mode Global 19 drops to Buy (1), still paused by P2!
    mesh.crash_node(&PeerAddress::new("mem:p3"));
    host.poll_and_apply_snapshots();
    host.node.advance_host_tick(&mut host.transport).unwrap();
    host.step_ready(true);

    assert!(host.node.session().is_paused());
    assert_eq!(host.node.session().effective_mode(), PlayerMode::Buy);
    assert_eq!(host.node.session().mode_global_19(), 1);

    // P2 returns to Live, AND host enables explicit pause -> still paused by explicit pause!
    p2.node
        .submit_command(
            &mut p2.transport,
            Command::SetMode {
                mode: PlayerMode::Live,
            },
        )
        .unwrap();
    host.node
        .submit_command(&mut host.transport, Command::SetPaused { paused: true })
        .unwrap();
    mesh.step();
    host.poll_and_apply_snapshots();
    host.node.advance_host_tick(&mut host.transport).unwrap();
    host.step_ready(true);

    assert_eq!(host.node.session().effective_mode(), PlayerMode::Live);
    assert!(host.node.session().is_paused());
    assert_eq!(
        host.node.session().time.explicit_pause_by,
        Some(PlayerId(1))
    );

    // 2. Host speed lock & attribution.
    host.node
        .submit_command(
            &mut host.transport,
            Command::SetHostSpeedLock { locked: true },
        )
        .unwrap();
    p2.node
        .submit_command(
            &mut p2.transport,
            Command::SetSpeed {
                speed: SimSpeed::ULTRA,
            },
        )
        .unwrap();
    p2.node
        .submit_command(&mut p2.transport, Command::SetPaused { paused: false })
        .unwrap();
    mesh.step();
    host.poll_and_apply_snapshots();
    host.node.advance_host_tick(&mut host.transport).unwrap();
    let applied = host.step_ready(true);
    let outcomes: Vec<_> = applied[0]
        .commands
        .iter()
        .map(|c| (c.stamped.issuer, &c.outcome))
        .collect();
    assert!(outcomes.iter().any(|(issuer, outcome)| {
        *issuer == PlayerId(2)
            && matches!(
                outcome,
                CommandOutcome::Rejected(CommandRejectReason::SpeedLockedByHost)
            )
    }));
    // Speed stayed NORMAL and explicit pause stayed true!
    assert_eq!(host.node.session().time.speed, SimSpeed::NORMAL);
    assert!(host.node.session().time.explicit_pause);

    // Host unpauses and opens a blocking dialog -> still paused due to dialog!
    host.node
        .submit_command(&mut host.transport, Command::SetPaused { paused: false })
        .unwrap();
    host.node
        .session_mut()
        .open_blocking_dialog(DialogId(99), 50, Tick(5));
    host.node.advance_host_tick(&mut host.transport).unwrap();
    host.step_ready(true);
    assert!(!host.node.session().time.explicit_pause);
    assert!(host.node.session().is_paused());
    assert_eq!(
        host.node.session().pause_reasons().unanswered_dialogs,
        vec![DialogId(99)]
    );

    // 3. First-answer-wins: both Host (P1) and P2 answer DialogId(99) in the same tick.
    // Host sequences commands in deterministic PlayerId order (P1 before P2), so P1 wins!
    host.node
        .submit_command(
            &mut host.transport,
            Command::AnswerBlockingDialog {
                dialog_id: DialogId(99),
                answer: DialogAnswer {
                    status: 2,
                    bitmap_id: None,
                    text: None,
                },
            },
        )
        .unwrap();
    p2.node
        .submit_command(
            &mut p2.transport,
            Command::AnswerBlockingDialog {
                dialog_id: DialogId(99),
                answer: DialogAnswer {
                    status: 3,
                    bitmap_id: None,
                    text: None,
                },
            },
        )
        .unwrap();
    mesh.step();
    host.poll_and_apply_snapshots();
    host.node.advance_host_tick(&mut host.transport).unwrap();
    let applied = host.step_ready(true);
    assert_eq!(applied[0].commands.len(), 2);
    assert!(matches!(
        applied[0].commands[0].outcome,
        CommandOutcome::DialogWon {
            dialog_id: DialogId(99),
            winner: PlayerId(1),
            ..
        }
    ));
    assert_eq!(
        applied[0].commands[1].outcome,
        CommandOutcome::Ignored(CommandIgnoreReason::DialogAlreadyAnswered)
    );
    // Dialog closed -> simulation unpaused!
    assert!(!host.node.session().is_paused());
}

#[test]
fn per_player_selection_and_camera_rotation_policies() {
    let mut state = sims_net::SessionState::new("Host", None, SessionConfig::default());
    let batch = sims_net::TickBatch {
        epoch: Epoch::INITIAL,
        tick: Tick(1),
        pacing_hint_ms: 42,
        host_fingerprint: None,
        stamped_command_seqs: std::collections::BTreeMap::new(),
        stamped_focus_acquire_seqs: std::collections::BTreeMap::new(),
        commands: vec![
            sims_net::StampedCommand {
                tick: Tick(1),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::PlayerJoined {
                    player_id: PlayerId(2),
                    name: "Guest".to_string(),
                    selected_sim: Some(20),
                    camera_rotation: CameraRotation::EAST,
                    endpoint_hint: None,
                    transport_addr: None,
                },
            },
            sims_net::StampedCommand {
                tick: Tick(1),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::SelectPerson { sim_id: Some(10) },
            },
            sims_net::StampedCommand {
                tick: Tick(1),
                sequence: 2,
                issuer: PlayerId(1),
                command: Command::SetCameraRotation {
                    rotation: CameraRotation::SOUTH,
                },
            },
        ],
    };
    state.apply_batch(&batch).unwrap();

    // Global 3 "Am I selected?"
    assert!(state.is_sim_selected_by_any(10));
    assert!(state.is_sim_selected_by_any(20));
    assert!(!state.is_sim_selected_by_any(30));

    // Global 3 "Who is the player's Sim?"
    assert_eq!(state.selected_sim_for_activity(Some(PlayerId(2))), Some(20));
    assert_eq!(state.selected_sim_for_activity(None), Some(10));

    // Per-player camera_rotation (falls back to host's SOUTH for unselected Sim 30).
    assert_eq!(state.camera_rotation_for_sim(20), CameraRotation::EAST);
    assert_eq!(state.camera_rotation_for_sim(10), CameraRotation::SOUTH);
    assert_eq!(state.camera_rotation_for_sim(30), CameraRotation::SOUTH);

    // Script-driven selection change applies only to players who had Sim 20 selected.
    let updated = state.apply_script_selection_change(20, Some(21));
    assert_eq!(updated, vec![PlayerId(2)]);
    assert!(!state.is_sim_selected_by_any(20));
    assert!(state.is_sim_selected_by_any(21));
    assert!(state.is_sim_selected_by_any(10));
}

#[test]
fn adaptive_pacing_stalls_for_slow_peer_and_raises_pacing_hint() {
    let mesh = MemoryMesh::new(99);
    let manifest = sample_manifest(b"v1");
    let config = SessionConfig {
        tick_delay: 2,
        max_ticks_ahead_of_slowest: 4,
        ..SessionConfig::default()
    };

    let host_addr = PeerAddress::new("mem:host");
    let mut host = TestPeer {
        node: LockstepNode::new_host("Host", Some("mem:host".to_string()), manifest, config),
        transport: mesh.add_node("mem:host"),
        world: MockLotWorld::new(),
        step_us: 2_000,
    };
    let mut slow_t = mesh.add_node("mem:slow");
    slow_t.connect(&host_addr).unwrap();
    let mut slow_peer = TestPeer {
        node: LockstepNode::new_peer("Slow", Some("mem:slow".to_string()), manifest, host_addr),
        transport: slow_t,
        world: MockLotWorld::new(),
        step_us: 80_000, // 80 ms/tick machine -> needs 100 ms pacing hint!
    };

    // Handshake.
    for _ in 0..4 {
        slow_peer.poll_and_apply_snapshots();
        host.poll_and_apply_snapshots();
        mesh.step();
    }

    // Host schedules 4 ticks while slow peer hasn't acked tick 1 yet -> 5th stalls!
    for expected in 1..=4u64 {
        let res = host.node.advance_host_tick(&mut host.transport).unwrap();
        assert!(matches!(res, HostStepResult::Scheduled(b) if b.tick == Tick(expected)));
    }
    let stalled = host.node.advance_host_tick(&mut host.transport).unwrap();
    assert_eq!(
        stalled,
        HostStepResult::WaitingForSlowestPeer {
            slowest_peer: PlayerId(2),
            slowest_tick: Tick(0),
        }
    );

    // Deliver batches to slow peer, execute them, and deliver TickAck back to host.
    mesh.step();
    slow_peer.poll_and_apply_snapshots();
    slow_peer.step_ready(false);
    mesh.step();
    host.poll_and_apply_snapshots();

    // Host can now schedule tick 5 and adapts pacing_hint_ms to >= 100 ms (80ms * 1.25).
    let res = host.node.advance_host_tick(&mut host.transport).unwrap();
    match res {
        HostStepResult::Scheduled(batch) => {
            assert_eq!(batch.tick, Tick(5));
            assert!(
                batch.pacing_hint_ms >= 100,
                "expected adaptive pacing >= 100ms, got {}",
                batch.pacing_hint_ms
            );
        }
        other => panic!("expected Scheduled(5), got {other:?}"),
    }
}

#[test]
fn manifest_directory_hashing_diff_and_mismatch_rejection() {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();

    std::fs::create_dir_all(dir_a.path().join("GameData/Objects")).unwrap();
    std::fs::write(
        dir_a.path().join("GameData/Objects/Objects.far"),
        b"same-bytes",
    )
    .unwrap();
    std::fs::write(dir_a.path().join("Downloads/CustomChair.iff"), b"chair-v1").unwrap_or_else(
        |_| {
            std::fs::create_dir_all(dir_a.path().join("Downloads")).unwrap();
            std::fs::write(dir_a.path().join("Downloads/CustomChair.iff"), b"chair-v1").unwrap();
        },
    );

    // Different casing on directory B should produce the exact same digest if files match.
    std::fs::create_dir_all(dir_b.path().join("gamedata/objects")).unwrap();
    std::fs::create_dir_all(dir_b.path().join("downloads")).unwrap();
    std::fs::write(
        dir_b.path().join("gamedata/objects/objects.far"),
        b"same-bytes",
    )
    .unwrap();
    std::fs::write(dir_b.path().join("downloads/customchair.iff"), b"chair-v1").unwrap();

    let man_a = FileManifest::from_directory(dir_a.path(), |_| true).unwrap();
    let man_b = FileManifest::from_directory(dir_b.path(), |_| true).unwrap();
    assert_eq!(man_a.digest(), man_b.digest());
    assert!(man_a.diff(&man_b).is_empty());

    // Mutate custom content on B -> digest mismatches and diff names the file.
    std::fs::write(
        dir_b.path().join("downloads/customchair.iff"),
        b"chair-v2-mod",
    )
    .unwrap();
    let man_b_mod = FileManifest::from_directory(dir_b.path(), |_| true).unwrap();
    assert_ne!(man_a.digest(), man_b_mod.digest());
    let diff = man_b_mod.diff(&man_a);
    assert_eq!(diff.mismatched, vec!["downloads/customchair.iff"]);

    // Verify LockstepNode rejects mismatched manifest cleanly on join.
    let mesh = MemoryMesh::new(11);
    let host_addr = PeerAddress::new("mem:host");
    let mut host_t = mesh.add_node("mem:host");
    let mut host = LockstepNode::new_host("Host", None, man_a.digest(), SessionConfig::default());

    let mut bad_t = mesh.add_node("mem:bad");
    bad_t.connect(&host_addr).unwrap();
    let mut bad_peer = LockstepNode::new_peer("Bad", None, man_b_mod.digest(), host_addr);

    for _ in 0..4 {
        bad_peer.poll(&mut bad_t);
        host.poll(&mut host_t);
        mesh.step();
    }
    let events = bad_peer.drain_events();
    assert!(
        events.contains(&NodeEvent::JoinRejected(RejectReason::ManifestMismatch {
            expected: man_a.digest(),
            actual: man_b_mod.digest(),
        }))
    );
}

#[test]
fn mid_game_join_with_chunked_redb_snapshot_converges_bit_for_bit() {
    let mesh = MemoryMesh::new(123);
    let manifest = sample_manifest(b"v1");
    let config = SessionConfig {
        tick_delay: 2,
        fingerprint_interval: 5,
        ..SessionConfig::default()
    };

    let host_addr = PeerAddress::new("mem:host");
    let mut host = TestPeer {
        node: LockstepNode::new_host("Host", Some("mem:host".to_string()), manifest, config),
        transport: mesh.add_node("mem:host"),
        world: MockLotWorld::new(),
        step_us: 1_000,
    };

    // Advance host to tick 15 before any peer joins.
    for t in 1..=15u64 {
        if t % 3 == 0 {
            host.node
                .submit_command(
                    &mut host.transport,
                    Command::BuyBuild(BuyBuildEdit::BuyObject {
                        guid: t as u32,
                        position: [t as i32, 0, 0],
                        facing: 0,
                        container: None,
                    }),
                )
                .unwrap();
        }
        host.node.advance_host_tick(&mut host.transport).unwrap();
        host.step_ready(true);
    }
    assert_eq!(host.node.session().current_tick, Tick(15));

    // Late joiner connects mid-game.
    let mut late_t = mesh.add_node("mem:late");
    late_t.connect(&host_addr).unwrap();
    let mut late = TestPeer {
        node: LockstepNode::new_peer("Late", Some("mem:late".to_string()), manifest, host_addr),
        transport: late_t,
        world: MockLotWorld::new(),
        step_us: 1_000,
    };

    // Exchange Hello -> Welcome + SnapshotNeeded.
    let mut snapshot_id = None;
    for _ in 0..4 {
        late.poll_and_apply_snapshots();
        for ev in host.poll_and_apply_snapshots() {
            if let NodeEvent::SnapshotNeeded {
                snapshot_id: sid,
                reason: ResyncReason::MidGameJoin,
                ..
            } = ev
            {
                snapshot_id = Some(sid);
            }
        }
        mesh.step();
    }
    let sid = snapshot_id.expect("host must request mid-game snapshot");

    // Host sends chunked deflated snapshot (small 64-byte chunks to exercise multi-chunk framing!)
    // AND schedules ticks 16..=20 concurrently while joiner is receiving chunks.
    host.node
        .send_snapshot(
            &mut host.transport,
            sid,
            host.world.hash(),
            host.world.to_redb_bytes(),
            SnapshotCompression::Deflate,
            64,
        )
        .unwrap();

    for t in 16..=20u64 {
        if t == 18 {
            host.node
                .submit_command(
                    &mut host.transport,
                    Command::SimActionPick {
                        sim_id: 1,
                        target_id: 2,
                        menu_index: 1,
                        joining: false,
                        args: [0; 4],
                    },
                )
                .unwrap();
        }
        host.node.advance_host_tick(&mut host.transport).unwrap();
        host.step_ready(true);
        mesh.step();
        late.poll_and_apply_snapshots();
        late.step_ready(false);
    }

    // Flush late joiner to tick 20.
    for _ in 0..5 {
        mesh.step();
        host.poll_and_apply_snapshots();
        late.poll_and_apply_snapshots();
        late.step_ready(true);
    }

    assert_eq!(late.node.session().current_tick, Tick(20));
    assert_eq!(late.world, host.world);
    assert_eq!(late.node.session(), host.node.session());
    assert_eq!(
        late.node.session().combined_fingerprint(late.world.hash()),
        host.node.session().combined_fingerprint(host.world.hash())
    );
}

#[test]
fn drift_detection_triggers_automatic_snapshot_resync() {
    let mesh = MemoryMesh::new(555);
    let manifest = sample_manifest(b"v1");
    let config = SessionConfig {
        tick_delay: 1,
        fingerprint_interval: 5,
        ..SessionConfig::default()
    };

    let host_addr = PeerAddress::new("mem:host");
    let mut host = TestPeer {
        node: LockstepNode::new_host("Host", Some("mem:host".to_string()), manifest, config),
        transport: mesh.add_node("mem:host"),
        world: MockLotWorld::new(),
        step_us: 1_000,
    };
    let mut peer_t = mesh.add_node("mem:p2");
    peer_t.connect(&host_addr).unwrap();
    let mut peer = TestPeer {
        node: LockstepNode::new_peer("P2", Some("mem:p2".to_string()), manifest, host_addr),
        transport: peer_t,
        world: MockLotWorld::new(),
        step_us: 1_000,
    };

    for _ in 0..4 {
        peer.poll_and_apply_snapshots();
        host.poll_and_apply_snapshots();
        mesh.step();
    }

    // Run ticks 1..=3 cleanly, then inject synthetic state drift on peer before tick 5!
    let mut drift_seen = false;
    let mut resync_sid = None;
    for t in 1..=12u64 {
        if t == 4 {
            peer.world.corrupt_salt = 0xDEAD_BEEF;
        }
        host.node.advance_host_tick(&mut host.transport).unwrap();
        host.step_ready(true);
        mesh.step();
        peer.poll_and_apply_snapshots();
        peer.step_ready(true);
        mesh.step();

        for ev in host.poll_and_apply_snapshots() {
            match ev {
                NodeEvent::DriftDetected {
                    player_id: PlayerId(2),
                    tick: Tick(5),
                    ..
                } => drift_seen = true,
                NodeEvent::SnapshotNeeded {
                    snapshot_id,
                    reason: ResyncReason::DriftDetected,
                    ..
                } => resync_sid = Some(snapshot_id),
                _ => {}
            }
        }
        if let Some(sid) = resync_sid.take() {
            host.node
                .send_snapshot(
                    &mut host.transport,
                    sid,
                    host.world.hash(),
                    host.world.to_redb_bytes(),
                    SnapshotCompression::Deflate,
                    128,
                )
                .unwrap();
        }
    }

    for _ in 0..5 {
        mesh.step();
        host.poll_and_apply_snapshots();
        peer.poll_and_apply_snapshots();
        peer.step_ready(true);
    }

    assert!(drift_seen, "expected host to detect peer drift at tick 5");
    assert_eq!(peer.world.corrupt_salt, 0);
    assert_eq!(peer.world, host.world);
    assert_eq!(peer.node.session(), host.node.session());
}

#[test]
fn deterministic_host_failover_promotes_lowest_player_id_and_fences_old_epoch() {
    let mesh = MemoryMesh::new(777);
    let manifest = sample_manifest(b"v1");
    let config = SessionConfig {
        tick_delay: 1,
        ..SessionConfig::default()
    };

    let host_addr = PeerAddress::new("mem:host");
    let mut p1 = TestPeer {
        node: LockstepNode::new_host("P1", Some("mem:host".to_string()), manifest, config),
        transport: mesh.add_node("mem:host"),
        world: MockLotWorld::new(),
        step_us: 1_000,
    };

    let mut p2_t = mesh.add_node("mem:p2");
    let mut p3_t = mesh.add_node("mem:p3");
    p2_t.connect(&host_addr).unwrap();
    p3_t.connect(&host_addr).unwrap();
    let mut p2 = TestPeer {
        node: LockstepNode::new_peer(
            "P2",
            Some("mem:p2".to_string()),
            manifest,
            host_addr.clone(),
        ),
        transport: p2_t,
        world: MockLotWorld::new(),
        step_us: 1_000,
    };
    let mut p3 = TestPeer {
        node: LockstepNode::new_peer("P3", Some("mem:p3".to_string()), manifest, host_addr),
        transport: p3_t,
        world: MockLotWorld::new(),
        step_us: 1_000,
    };

    // Handshake + run 6 ticks so all 3 players are synchronized at tick 6.
    for _ in 0..4 {
        p2.poll_and_apply_snapshots();
        p3.poll_and_apply_snapshots();
        p1.poll_and_apply_snapshots();
        mesh.step();
    }
    for _ in 1..=6 {
        p1.node.advance_host_tick(&mut p1.transport).unwrap();
        p1.step_ready(true);
        mesh.step();
        p2.poll_and_apply_snapshots();
        p3.poll_and_apply_snapshots();
        p2.step_ready(true);
        p3.step_ready(true);
        mesh.step();
        p1.poll_and_apply_snapshots();
    }
    assert_eq!(p2.node.session().current_tick, Tick(6));
    assert_eq!(p3.node.session().current_tick, Tick(6));

    // Crash original host P1!
    mesh.crash_node(&PeerAddress::new("mem:host"));

    let mut p2_promoted = false;
    let mut p3_adopted = false;
    for _ in 0..6 {
        for ev in p2.poll_and_apply_snapshots() {
            if ev
                == (NodeEvent::HostPromoted {
                    new_host: PlayerId(2),
                    new_epoch: Epoch(2),
                })
            {
                p2_promoted = true;
            }
        }
        for ev in p3.poll_and_apply_snapshots() {
            if ev
                == (NodeEvent::HostChanged {
                    new_host: PlayerId(2),
                    new_epoch: Epoch(2),
                })
            {
                p3_adopted = true;
            }
        }
        mesh.step();
    }

    assert!(p2_promoted, "P2 must deterministically become Host");
    assert!(p3_adopted, "P3 must deterministically adopt P2 as Host");
    assert_eq!(p2.node.role(), PlayerRole::Host);
    assert_eq!(p2.node.session().epoch, Epoch(2));
    assert_eq!(p3.node.session().epoch, Epoch(2));
    assert_eq!(p3.node.session().host_id, PlayerId(2));

    // P3 submits a command to the new host P2 and both advance ticks 7..=10 cleanly.
    p3.node
        .submit_command(
            &mut p3.transport,
            Command::BuyBuild(BuyBuildEdit::SellObject { object_id: 77 }),
        )
        .unwrap();
    for _ in 7..=10 {
        mesh.step();
        p2.poll_and_apply_snapshots();
        p2.node.advance_host_tick(&mut p2.transport).unwrap();
        p2.step_ready(true);
        mesh.step();
        p3.poll_and_apply_snapshots();
        p3.step_ready(true);
    }

    assert_eq!(p2.node.session().current_tick, Tick(10));
    assert_eq!(p3.node.session().current_tick, Tick(10));
    assert_eq!(p2.world, p3.world);
    assert_eq!(p2.world.funds, 20_100);
    assert_eq!(p2.node.session(), p3.node.session());
}

#[test]
fn memory_mesh_latency_reordering_and_snapshot_integrity_guards() {
    // 1. Verify MemoryMesh latency + reordering still delivers valid framed TickBatches
    // and LockstepNode orders them strictly by Tick via BTreeMap.
    let mesh = MemoryMesh::new(2026);
    let host_addr = PeerAddress::new("mem:host");
    let peer_addr = PeerAddress::new("mem:peer");
    let mut host_t = mesh.add_node("mem:host");
    let mut peer_t = mesh.add_node("mem:peer");
    mesh.set_link_config(
        &host_addr,
        &peer_addr,
        LinkConfig {
            latency_steps: 2,
            drop_ppm: 0,
            reorder_jitter_steps: 3,
            partitioned: false,
            max_in_flight_per_direction: 0,
        },
    );
    peer_t.connect(&host_addr).unwrap();

    let manifest = sample_manifest(b"v1");
    let mut host = LockstepNode::new_host("Host", None, manifest, SessionConfig::default());
    let mut peer = LockstepNode::new_peer("Peer", None, manifest, host_addr);

    for _ in 0..15 {
        peer.poll(&mut peer_t);
        host.poll(&mut host_t);
        mesh.step();
    }
    assert_eq!(peer.local_player_id(), Some(PlayerId(2)));

    for _ in 1..=8 {
        host.advance_host_tick(&mut host_t).unwrap();
        host.drain_ready_ticks(true).unwrap();
    }
    for _ in 0..15 {
        mesh.step();
        peer.poll(&mut peer_t);
    }
    let applied = peer.drain_ready_ticks(true).unwrap();
    assert_eq!(applied.len(), 8);
    assert_eq!(peer.session().current_tick, Tick(8));

    // 2. Verify SnapshotReceiver handles out-of-order + duplicate chunks and rejects
    // corrupted chunks and mismatched wire frames.
    let env = SnapshotEnvelope {
        session: host.session().clone(),
        redb_bytes: vec![0xAB; 5000],
        stamped_command_seqs: std::collections::BTreeMap::new(),
        stamped_focus_acquire_seqs: std::collections::BTreeMap::new(),
    };
    let sender = SnapshotSender::from_envelope(
        SnapshotId(42),
        Epoch::INITIAL,
        Tick(8),
        host.session().session_fingerprint(),
        &env,
        SnapshotCompression::Deflate,
        32,
    )
    .unwrap();
    let chunks: Vec<SnapshotChunk> = sender.chunks().collect();
    assert!(chunks.len() > 2);

    // Out-of-order + duplicate identical chunk succeeds.
    let mut rx = SnapshotReceiver::new(sender.header().clone()).unwrap();
    for chunk in chunks.iter().rev() {
        rx.push_chunk(chunk.clone()).unwrap();
    }
    assert!(rx.push_chunk(chunks[0].clone()).unwrap());
    let completed = rx.finish_envelope().unwrap();
    assert_eq!(completed.envelope, env);

    // Conflicting duplicate chunk rejected.
    let mut rx_bad = SnapshotReceiver::new(sender.header().clone()).unwrap();
    rx_bad.push_chunk(chunks[0].clone()).unwrap();
    let mut tampered = chunks[0].clone();
    tampered.data[0] ^= 0xFF;
    assert_eq!(
        rx_bad.push_chunk(tampered),
        Err(SnapshotError::ConflictingDuplicateChunk { index: 0 })
    );

    // Corrupted final digest rejected.
    let mut rx_corrupt = SnapshotReceiver::new(sender.header().clone()).unwrap();
    for (idx, mut chunk) in chunks.into_iter().enumerate() {
        if idx == 0 {
            chunk.data[0] ^= 0xFF;
        }
        rx_corrupt.push_chunk(chunk).unwrap();
    }
    assert_eq!(
        rx_corrupt.finish_raw(),
        Err(SnapshotError::CompressedDigestMismatch)
    );

    // Wire framing round-trip check.
    let msg = WireMessage::Heartbeat {
        epoch: Epoch(3),
        tick: Tick(99),
        sender: Some(PlayerId(2)),
    };
    let framed = encode_framed(&msg).unwrap();
    assert_eq!(decode_framed(&framed).unwrap(), msg);
}

#[test]
fn sim_speed_periods_match_original_and_snapshot_guards_reject_zip_bomb() {
    // Exact parity with crates/sims-sim/src/speed.rs:period_ms.
    assert_eq!(SimSpeed::NORMAL.period_ms(), 42);
    assert_eq!(SimSpeed::FAST.period_ms(), 14);
    assert_eq!(SimSpeed::ULTRA.period_ms(), 2);
    assert_eq!(SimSpeed::new(0).period_ms(), 172);
    assert_eq!(SimSpeed::new(1000).period_ms(), 1);
    assert_eq!(SimSpeed::new(-5).period_ms(), 172);
    assert_eq!(SimSpeed::new(2000).period_ms(), 1);

    // Craft a deflate payload that decompresses to 8192 bytes while claiming uncompressed_len = 128.
    let big_payload = vec![0x41u8; 8192];
    let sender = SnapshotSender::from_raw_bytes(
        SnapshotId(7),
        Epoch::INITIAL,
        Tick(1),
        sims_net::StateFingerprint([0u8; 32]),
        &big_payload,
        SnapshotCompression::Deflate,
        1024,
    )
    .unwrap();
    let mut forged_header = sender.header().clone();
    forged_header.uncompressed_len = 128;

    let mut rx = SnapshotReceiver::new(forged_header).unwrap();
    for chunk in sender.chunks() {
        rx.push_chunk(chunk).unwrap();
    }
    assert_eq!(
        rx.finish_raw(),
        Err(SnapshotError::UncompressedLengthMismatch {
            expected: 128,
            actual: 129,
        })
    );
}

#[test]
fn transport_identity_binding_config_validation_and_trailing_byte_rejection() {
    // 1. SessionConfig::validate rejects invalid delay/lead combinations that would deadlock.
    let bad_cfg = SessionConfig {
        tick_delay: 12,
        max_tick_delay: 12,
        max_ticks_ahead_of_slowest: 10,
        ..SessionConfig::default()
    };
    assert!(bad_cfg.validate().is_err());
    let bad_bounds = SessionConfig {
        min_tick_delay: 8,
        max_tick_delay: 4,
        ..SessionConfig::default()
    };
    assert!(bad_bounds.validate().is_err());

    // 2. Spoofed Welcome from non-host is ignored, and spoofed endpoint_hint on Hello is rejected.
    let mesh = MemoryMesh::new(301);
    let manifest = sample_manifest(b"auth-v1");
    let host_addr = PeerAddress::new("mem:host");
    let peer_addr = PeerAddress::new("mem:peer");

    let mut host_t = mesh.add_node("mem:host");
    let mut attacker_t = mesh.add_node("mem:attacker");
    let mut peer_t = mesh.add_node("mem:peer");
    attacker_t.connect(&host_addr).unwrap();
    attacker_t.connect(&peer_addr).unwrap();
    peer_t.connect(&host_addr).unwrap();

    let mut host = LockstepNode::new_host(
        "Host",
        Some("mem:host".to_string()),
        manifest,
        SessionConfig::default(),
    );
    let mut peer = LockstepNode::new_peer(
        "Peer",
        Some("mem:peer".to_string()),
        manifest,
        host_addr.clone(),
    );

    // Attacker tries to spoof Welcome to peer before real host responds.
    attacker_t
        .send(
            &peer_addr,
            WireMessage::Welcome {
                epoch: Epoch::INITIAL,
                assigned_player: PlayerId(99),
                host_id: PlayerId(1),
                config: SessionConfig::default(),
                current_tick: Tick::ZERO,
                session_state: Box::new(host.session().clone()),
                snapshot_id: None,
                roster: Vec::new(),
            },
        )
        .unwrap();
    // Attacker sends Hello claiming victim's endpoint_hint.
    attacker_t
        .send(
            &host_addr,
            WireMessage::Hello {
                protocol_version: sims_net::PROTOCOL_VERSION,
                player_name: "Attacker".to_string(),
                manifest,
                endpoint_hint: Some("mem:peer".to_string()),
                build: BUILD_ID,
            },
        )
        .unwrap();
    mesh.step();

    peer.poll(&mut peer_t);
    host.poll(&mut host_t);
    // Peer must ignore spoofed Welcome from attacker.
    assert_eq!(peer.local_player_id(), None);
    mesh.step();

    // Attacker receives InvalidEndpointHint rejection from host.
    let attacker_events = attacker_t.drain_events();
    assert!(attacker_events.iter().any(|ev| matches!(
        ev,
        sims_net::TransportEvent::Message {
            message: WireMessage::Reject {
                reason: RejectReason::InvalidEndpointHint
            },
            ..
        }
    )));

    // 3. Trailing bytes rejected in decode_payload and SnapshotEnvelope::decode,
    //    and rooted/drive paths rejected by FileManifest::from_entries.
    let mut payload = sims_net::encode_payload(&WireMessage::Heartbeat {
        epoch: Epoch::INITIAL,
        tick: Tick(1),
        sender: None,
    })
    .unwrap();
    payload.push(0x99);
    assert!(sims_net::decode_payload(&payload).is_err());

    let env = SnapshotEnvelope {
        session: host.session().clone(),
        redb_bytes: vec![1, 2, 3],
        stamped_command_seqs: std::collections::BTreeMap::new(),
        stamped_focus_acquire_seqs: std::collections::BTreeMap::new(),
    };
    let mut env_bytes = env.encode().unwrap();
    env_bytes.push(0x00);
    assert!(SnapshotEnvelope::decode(&env_bytes).is_err());

    for bad_path in [
        "/gamedata/a.iff",
        "\\gamedata\\a.iff",
        "C:a.iff",
        "C:\\a.iff",
        "../a.iff",
    ] {
        let res = FileManifest::from_entries([FileManifestEntry {
            relative_path: bad_path.to_string(),
            size_bytes: 1,
            sha256: [0; 32],
        }]);
        assert!(res.is_err(), "expected {bad_path} to be rejected");
    }
}

#[test]
fn resumable_snapshot_and_batch_delivery_under_transport_backpressure() {
    let mesh = MemoryMesh::new(404);
    let manifest = sample_manifest(b"bp-v1");
    let host_addr = PeerAddress::new("mem:host");
    let late_addr = PeerAddress::new("mem:late");

    let mut host = TestPeer {
        node: LockstepNode::new_host(
            "Host",
            Some("mem:host".to_string()),
            manifest,
            SessionConfig {
                tick_delay: 1,
                ..SessionConfig::default()
            },
        ),
        transport: mesh.add_node("mem:host"),
        world: MockLotWorld::new(),
        step_us: 1_000,
    };

    // Advance host to tick 3.
    for _ in 1..=3 {
        host.node.advance_host_tick(&mut host.transport).unwrap();
        host.step_ready(true);
    }

    // Impose tiny in-flight cap (2 frames) so multi-chunk snapshot hits Backpressure!
    let mut late_t = mesh.add_node("mem:late");
    late_t.connect(&host_addr).unwrap();
    mesh.set_link_config(
        &host_addr,
        &late_addr,
        LinkConfig {
            latency_steps: 0,
            drop_ppm: 0,
            reorder_jitter_steps: 0,
            partitioned: false,
            max_in_flight_per_direction: 2,
        },
    );
    let mut late = TestPeer {
        node: LockstepNode::new_peer("Late", Some("mem:late".to_string()), manifest, host_addr),
        transport: late_t,
        world: MockLotWorld::new(),
        step_us: 1_000,
    };

    let mut sid = None;
    for _ in 0..8 {
        late.poll_and_apply_snapshots();
        for ev in host.poll_and_apply_snapshots() {
            if let NodeEvent::SnapshotNeeded { snapshot_id, .. } = ev {
                sid = Some(snapshot_id);
            }
        }
        mesh.step();
    }
    let sid = sid.expect("SnapshotNeeded");

    // 4 KiB payload in 64-byte chunks -> > 10 chunks over a 2-frame link cap!
    let big_world_bytes = vec![0x77u8; 4096];
    host.node
        .send_snapshot(
            &mut host.transport,
            sid,
            host.world.hash(),
            big_world_bytes.clone(),
            SnapshotCompression::None,
            64,
        )
        .unwrap();
    // Advance tick 4 (PlayerJoined) while snapshot is still draining under backpressure.
    host.node.advance_host_tick(&mut host.transport).unwrap();
    host.step_ready(true);

    // Pump mesh + poll until all chunks resume and arrive cleanly.
    let mut applied_bytes = None;
    for _ in 0..120 {
        host.node.poll(&mut host.transport);
        mesh.step();
        late.node.poll(&mut late.transport);
        for ev in late.node.drain_events() {
            if let NodeEvent::ApplySnapshot {
                snapshot_id,
                redb_bytes,
                ..
            } = ev
            {
                // Verify peer stays syncing BEFORE confirm_snapshot_applied!
                assert!(late.node.is_syncing());
                assert!(!late.node.can_step_tick(true));
                applied_bytes = Some(redb_bytes);
                late.node
                    .confirm_snapshot_applied(&mut late.transport, snapshot_id)
                    .unwrap();
                assert!(!late.node.is_syncing());
            }
        }
        let _ = late.node.drain_ready_ticks(true);
        if applied_bytes.is_some() && late.node.session().current_tick == Tick(4) {
            break;
        }
    }

    assert_eq!(applied_bytes.as_deref(), Some(big_world_bytes.as_slice()));
    assert_eq!(host.node.active_snapshot_tx_count(), 0);
    assert_eq!(late.node.session(), host.node.session());
}

#[test]
fn join_capacity_ghost_prevention_dialog_receipt_order_and_failover_fallback() {
    // 1. Tick-0 capacity enforcement & disconnect before tick 1 leaves zero ghost player.
    let mesh = MemoryMesh::new(808);
    let manifest = sample_manifest(b"cap-v1");
    let host_addr = PeerAddress::new("mem:host");
    let mut host_t = mesh.add_node("mem:host");
    let mut host = LockstepNode::new_host(
        "Host",
        Some("mem:host".to_string()),
        manifest,
        SessionConfig {
            max_players: 2,
            tick_delay: 2,
            ..SessionConfig::default()
        },
    );

    let mut p2_t = mesh.add_node("mem:p2");
    let mut p3_t = mesh.add_node("mem:p3");
    p2_t.connect(&host_addr).unwrap();
    p3_t.connect(&host_addr).unwrap();
    let mut p2 = LockstepNode::new_peer(
        "P2",
        Some("mem:p2".to_string()),
        manifest,
        host_addr.clone(),
    );
    let mut p3 = LockstepNode::new_peer(
        "P3",
        Some("mem:p3".to_string()),
        manifest,
        host_addr.clone(),
    );

    // Both P2 and P3 send Hello at tick 0 -> P2 accepted, P3 rejected SessionFull!
    p2.poll(&mut p2_t);
    p3.poll(&mut p3_t);
    mesh.step();
    host.poll(&mut host_t);
    mesh.step();
    p2.poll(&mut p2_t);
    p3.poll(&mut p3_t);
    assert_eq!(p2.local_player_id(), Some(PlayerId(2)));
    assert!(
        p3.drain_events()
            .contains(&NodeEvent::JoinRejected(RejectReason::SessionFull {
                max_players: 2
            }))
    );

    // Verify P2's pending join did NOT mutate host's SessionState fingerprint before tick 1!
    let fresh_session = sims_net::SessionState::new(
        "Host",
        Some("mem:host".to_string()),
        SessionConfig {
            max_players: 2,
            tick_delay: 2,
            ..SessionConfig::default()
        },
    );
    assert_eq!(
        host.session().session_fingerprint(),
        fresh_session.session_fingerprint()
    );

    // P2 disconnects BEFORE tick 1 is scheduled -> queued PlayerJoined cancelled, zero ghost player!
    p2_t.disconnect(&host_addr).unwrap();
    host.poll(&mut host_t);
    host.advance_host_tick(&mut host_t).unwrap();
    host.drain_ready_ticks(true).unwrap();
    assert_eq!(host.session().players.len(), 1);
    assert!(!host.session().players.contains_key(&PlayerId(2)));

    // 2. Blocking dialog first-answer-wins follows host RECEIPT order (P3 before P2 -> P3 wins!).
    let mesh2 = MemoryMesh::new(909);
    let mut h2_t = mesh2.add_node("mem:host");
    let mut h2 = LockstepNode::new_host(
        "Host",
        Some("mem:host".to_string()),
        manifest,
        SessionConfig {
            max_players: 4,
            tick_delay: 2,
            ..SessionConfig::default()
        },
    );
    let mut a_t = mesh2.add_node("mem:a");
    let mut b_t = mesh2.add_node("mem:b");
    a_t.connect(&host_addr).unwrap();
    b_t.connect(&host_addr).unwrap();
    let mut a = LockstepNode::new_peer("A", Some("mem:a".to_string()), manifest, host_addr.clone());
    let mut b = LockstepNode::new_peer("B", Some("mem:b".to_string()), manifest, host_addr.clone());
    for _ in 0..4 {
        a.poll(&mut a_t);
        b.poll(&mut b_t);
        h2.poll(&mut h2_t);
        mesh2.step();
    }
    let a_id = a.local_player_id().unwrap();
    let b_id = b.local_player_id().unwrap();
    let higher_is_b = b_id > a_id;
    assert!(higher_is_b);

    // Tick 1 joins A and B; tick 2 opens dialog.
    h2.advance_host_tick(&mut h2_t).unwrap();
    h2.drain_ready_ticks(true).unwrap();
    h2.session_mut()
        .open_blocking_dialog(DialogId(5), 10, Tick(1));

    // Higher PlayerId (B = P3) sends answer BEFORE lower PlayerId (A = P2) in the same tick!
    b.submit_command(
        &mut b_t,
        Command::AnswerBlockingDialog {
            dialog_id: DialogId(5),
            answer: DialogAnswer {
                status: 3,
                bitmap_id: None,
                text: None,
            },
        },
    )
    .unwrap();
    mesh2.step();
    h2.poll(&mut h2_t);
    a.submit_command(
        &mut a_t,
        Command::AnswerBlockingDialog {
            dialog_id: DialogId(5),
            answer: DialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        },
    )
    .unwrap();
    mesh2.step();
    h2.poll(&mut h2_t);

    h2.advance_host_tick(&mut h2_t).unwrap();
    let applied = h2.step_next_tick(true).unwrap().unwrap();
    assert!(matches!(
        applied.commands[0].outcome,
        CommandOutcome::DialogWon {
            dialog_id: DialogId(5),
            winner,
            ..
        } if winner == b_id
    ));
    assert_eq!(
        applied.commands[1].outcome,
        CommandOutcome::Ignored(CommandIgnoreReason::DialogAlreadyAnswered)
    );

    // 3. Failover candidate fallback: both Host (P1) AND primary successor (A = P2) crash
    //    before B (P3) receives PlayerLeft(P2) -> B skips unreachable P2 and promotes itself!
    mesh2.step();
    b.poll(&mut b_t);
    b.drain_ready_ticks(true).unwrap();
    assert_eq!(b.session().players.len(), 3);

    mesh2.crash_node(&PeerAddress::new("mem:a"));
    mesh2.crash_node(&host_addr);
    b.poll(&mut b_t);
    let b_events = b.drain_events();
    assert!(
        b_events.contains(&NodeEvent::HostPromoted {
            new_host: b_id,
            new_epoch: Epoch(2),
        }),
        "expected B to skip crashed P2 and promote itself: {b_events:?}"
    );
    assert_eq!(b.role(), PlayerRole::Host);
}

#[test]
fn round2_host_without_hint_delay_cap_split_brain_and_peer_ack_backpressure() {
    // 1. Host without endpoint_hint produces identical SessionState fingerprint on joiner.
    let mesh = MemoryMesh::new(1111);
    let manifest = sample_manifest(b"nohint-v1");
    let host_addr = PeerAddress::new("mem:host");
    let mut host_t = mesh.add_node("mem:host");
    let mut peer_t = mesh.add_node("mem:peer");
    peer_t.connect(&host_addr).unwrap();
    let mut host = LockstepNode::new_host("Host", None, manifest, SessionConfig::default());
    let mut peer = LockstepNode::new_peer("Peer", None, manifest, host_addr.clone());
    for _ in 0..4 {
        peer.poll(&mut peer_t);
        host.poll(&mut host_t);
        mesh.step();
    }
    assert_eq!(
        host.session().session_fingerprint(),
        peer.session().session_fingerprint()
    );

    // 2. SessionConfig rejects tick_delay exceeding peer receive buffer capacity.
    let too_deep = SessionConfig {
        tick_delay: 129,
        max_tick_delay: 129,
        max_ticks_ahead_of_slowest: 129,
        retained_batch_history: 64,
        ..SessionConfig::default()
    };
    assert!(too_deep.validate().is_err());
    assert!(too_deep.sanitized().validate().is_ok());

    // 3. Split-brain resolution: if P2 and P3 both promote to Host in Epoch(2),
    //    P3 deterministically demotes to Peer when P2's HostTakeover arrives!
    let mesh_sb = MemoryMesh::new(2222);
    let mut p2_t = mesh_sb.add_node("mem:p2");
    let mut p3_t = mesh_sb.add_node("mem:p3");
    let p2_addr = PeerAddress::new("mem:p2");
    let p3_addr = PeerAddress::new("mem:p3");
    p2_t.connect(&p3_addr).unwrap();

    // Construct two hosts in Epoch 2 (simulating asymmetric failover split-brain).
    let mut h_p2 = LockstepNode::new_host(
        "P2",
        Some("mem:p2".to_string()),
        manifest,
        SessionConfig::default(),
    );
    let mut h_p3 = LockstepNode::new_host(
        "P3",
        Some("mem:p3".to_string()),
        manifest,
        SessionConfig::default(),
    );
    h_p2.session_mut().epoch = Epoch(2);
    h_p2.session_mut().host_id = PlayerId(2);
    h_p2.session_mut().players.clear();
    h_p2.session_mut().players.insert(
        PlayerId(2),
        sims_net::PerPlayerState {
            player_id: PlayerId(2),
            name: "P2".to_string(),
            role: PlayerRole::Host,
            mode: PlayerMode::Live,
            selected_sim: None,
            camera_rotation: CameraRotation::NORTH,
            endpoint_hint: Some("mem:p2".to_string()),
            transport_addr: Some("mem:p2".to_string()),
        },
    );
    h_p3.session_mut().epoch = Epoch(2);
    h_p3.session_mut().host_id = PlayerId(3);

    p2_t.send(
        &p3_addr,
        WireMessage::HostTakeover {
            new_epoch: Epoch(2),
            new_host: PlayerId(2),
            resume_tick: Tick::ZERO,
            resume_fingerprint: None,
            session_state: Box::new(h_p2.session().clone()),
            roster: Vec::new(),
        },
    )
    .unwrap();
    mesh_sb.step();
    h_p3.poll(&mut p3_t);
    assert_eq!(h_p3.role(), PlayerRole::Peer);
    assert_eq!(h_p3.session().host_id, PlayerId(2));
    assert!(h_p3.is_syncing());
    let _ = p2_addr;
}

/// A joiner from a build before protocol 3 sends a `Hello` of the old
/// shape (no build identity), which does not decode as a whole. The host
/// still reads its version, turns it away before the snapshot, and names
/// both versions.
#[test]
fn a_hello_of_an_older_shape_is_rejected_with_a_clear_message() {
    assert_eq!(sims_net::PROTOCOL_VERSION, 12);
    let manifest = sample_manifest(b"protocol-v5");
    /// `WireMessage::Hello` as protocol 2 wrote it.
    #[derive(Serialize)]
    enum Protocol2 {
        Hello {
            protocol_version: u32,
            player_name: String,
            manifest: ManifestDigest,
            endpoint_hint: Option<String>,
        },
    }
    let old = postcard::to_allocvec(&Protocol2::Hello {
        protocol_version: 2,
        player_name: "Old build".to_string(),
        manifest,
        endpoint_hint: Some("mem:old".to_string()),
    })
    .unwrap();
    let hello = sims_net::decode_payload(&old).expect("an old Hello reads as its version");
    assert_eq!(
        hello,
        WireMessage::Hello {
            protocol_version: 2,
            player_name: String::new(),
            manifest: ManifestDigest::default(),
            endpoint_hint: None,
            build: BuildId::default(),
        }
    );
    // A Hello of this version with bytes over, or anything else that does
    // not decode, is still refused.
    // The Hellos of protocols 3 and 4 have this one's shape (4 added a
    // command; 5 a command and the lot's save format), so they read whole
    // and the version check refuses them.
    for version in [3, 4] {
        let older = WireMessage::Hello {
            protocol_version: version,
            player_name: "Older".to_string(),
            manifest,
            endpoint_hint: None,
            build: BUILD_ID,
        };
        let bytes = sims_net::encode_payload(&older).unwrap();
        assert_eq!(sims_net::decode_payload(&bytes).unwrap(), older);
    }
    let mut current = sims_net::encode_payload(&WireMessage::Hello {
        protocol_version: sims_net::PROTOCOL_VERSION,
        player_name: "New".to_string(),
        manifest,
        endpoint_hint: None,
        build: BUILD_ID,
    })
    .unwrap();
    current.push(0);
    assert!(sims_net::decode_payload(&current).is_err());
    assert!(sims_net::decode_payload(&[2, 3]).is_err());

    let mesh = MemoryMesh::new(407);
    let host_addr = PeerAddress::new("mem:host");
    let mut host_t = mesh.add_node("mem:host");
    let mut old_t = mesh.add_node("mem:old");
    old_t.connect(&host_addr).unwrap();
    let mut host = LockstepNode::new_host(
        "Host",
        Some("mem:host".to_string()),
        manifest,
        SessionConfig::default(),
    );
    old_t.send(&host_addr, hello).unwrap();
    mesh.step();
    host.poll(&mut host_t);
    mesh.step();

    let replies: Vec<_> = old_t
        .drain_events()
        .into_iter()
        .filter_map(|event| match event {
            sims_net::TransportEvent::Message { message, .. } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(
        replies,
        [WireMessage::Reject {
            reason: RejectReason::ProtocolVersionMismatch {
                expected: 12,
                actual: 2
            }
        }],
        "the host sends the reject and nothing else"
    );
    assert_eq!(host.session().players.len(), 1, "nobody joined");
    assert_eq!(
        sims_net::protocol_mismatch_message(5, 2),
        "Join rejected: the host runs a different sims-rs build (co-op protocol v5, \
         this build v2). Both players need the same version."
    );
}

/// Protocol 5 appends `Command::AnswerNonModalPrompt` after every earlier
/// variant, so their postcard tags (and bytes) are unchanged, and the new
/// command, carrying its prompt identity, survives the wire.
#[test]
fn the_prompt_answer_is_appended_and_round_trips() {
    let answer = DialogAnswer {
        status: 3,
        bitmap_id: None,
        text: Some("typed".to_string()),
    };
    let older = Command::AnswerNonModalDialog {
        caller: 7,
        operands: [1, 2, 3, 4, 5, 6, 7, 0x80],
        answer: answer.clone(),
    };
    // `AnswerNonModalDialog` keeps tag 14, the last before protocol 5.
    assert_eq!(postcard::to_allocvec(&older).unwrap()[0], 14);
    let prompt = Command::AnswerNonModalPrompt {
        prompt: 300,
        caller: 7,
        operands: [1, 2, 3, 4, 5, 6, 7, 0x80],
        answer,
    };
    let bytes = postcard::to_allocvec(&prompt).unwrap();
    assert_eq!(bytes[0], 15, "appended after every earlier variant");
    assert_eq!(postcard::from_bytes::<Command>(&bytes).unwrap(), prompt);
    let message = WireMessage::SubmitCommand {
        epoch: Epoch(1),
        seq: sims_net::CommandSeq(9),
        command: prompt,
    };
    let wire = sims_net::encode_payload(&message).unwrap();
    assert_eq!(sims_net::decode_payload(&wire).unwrap(), message);
}

/// Two builds that speak the same protocol but run different simulation
/// code (a forgotten [`sims_net::PROTOCOL_VERSION`] bump) are told apart by
/// their build identities: the host turns the joiner away before the
/// snapshot, and the joiner's player is told both builds.
#[test]
fn a_hello_from_another_build_is_rejected_with_a_clear_message() {
    let mesh = MemoryMesh::new(408);
    let manifest = sample_manifest(b"build-id");
    let host_addr = PeerAddress::new("mem:host");
    let mut host_t = mesh.add_node("mem:host");
    let mut host = LockstepNode::new_host("Host", None, manifest, SessionConfig::default());
    assert_eq!(host.build_id(), BUILD_ID);
    let other = BuildId([0xab; 16]);
    assert_ne!(other, BUILD_ID);

    let mut peer_t = mesh.add_node("mem:other");
    peer_t.connect(&host_addr).unwrap();
    let mut peer = LockstepNode::new_peer("Other", None, manifest, host_addr);
    peer.set_build_id(other);
    for _ in 0..4 {
        peer.poll(&mut peer_t);
        host.poll(&mut host_t);
        mesh.step();
    }
    let reason = RejectReason::BuildMismatch {
        expected: BUILD_ID,
        actual: other,
    };
    assert!(
        peer.drain_events()
            .contains(&NodeEvent::JoinRejected(reason.clone())),
        "the joiner hears why"
    );
    assert_eq!(host.session().players.len(), 1, "nobody joined");
    assert_eq!(peer.local_player_id(), None);
    assert_eq!(
        sims_net::build_mismatch_message(BUILD_ID, other),
        format!(
            "Join rejected: the host runs a different sims-rs build (build {BUILD_ID}, this \
             build abababababab). Both players need the same build of the game."
        )
    );
    // The same builds join.
    let mut same_t = mesh.add_node("mem:same");
    same_t.connect(&PeerAddress::new("mem:host")).unwrap();
    let mut same = LockstepNode::new_peer("Same", None, manifest, PeerAddress::new("mem:host"));
    for _ in 0..4 {
        same.poll(&mut same_t);
        host.poll(&mut host_t);
        mesh.step();
    }
    assert!(
        !same
            .drain_events()
            .iter()
            .any(|e| matches!(e, NodeEvent::JoinRejected(_)))
    );
    assert!(
        same.local_player_id().is_some(),
        "the same build is welcomed"
    );
}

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
