//! Multi-instance deterministic co-op VM integration tests (`crates/sims-vm/src/coop.rs`).
//!
//! Exercises `CoopVmContext`, `Lot::apply_coop_batch`, `Lot::coop_pie_menu`,
//! `Lot::coop_state_fingerprint`, `build_prices_from_install`, and
//! `Lot::coop_snapshot_bytes` / `Lot::restore_coop_snapshot_verified` with
//! `sims_net::MemoryMesh` and `sims_net::LockstepNode` — both on synthetic
//! worlds (always run) and on the real Complete Collection Goth House
//! (`UserData/Houses/House05.iff`, when `SIMS_INSTALL` is set).

use sims_content::{Catalog, Install};
use sims_formats::behavior::{Behavior, Instruction};
use sims_formats::saved_objects::{Interaction, Person};
use sims_net::manifest::sha256_bytes;
use sims_net::{
    BuyBuildEdit, CameraRotation, Command, CommandRejectReason, FileManifest, FileManifestEntry,
    HostStepResult, LockstepNode, ManifestDigest, MemoryMesh, MemoryNodeTransport, NodeEvent,
    PeerAddress, PlayerId, PlayerMode, PlayerRole, SessionConfig, SessionState, SimSpeed,
    SnapshotCompression, StateFingerprint, Tick, Transport,
};
use sims_sim::{Object, World};
use sims_vm::boot::{Frames, Lot};
use sims_vm::{
    CoopBatchReport, CoopCommandStatus, CoopVmContext, Interpreter, PanelMode, Program, Stream,
    available_funds, build_prices_from_install, cancel_uid_to_wire, menu_entry_to_pick_command,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn goth_house() -> Option<(PathBuf, PathBuf)> {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping real-install co-op test");
        return None;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    Some((root, house))
}

fn sample_manifest() -> ManifestDigest {
    let manifest = FileManifest::from_entries([FileManifestEntry {
        relative_path: "GameData/Objects/Objects.far".to_string(),
        size_bytes: 1234,
        sha256: sha256_bytes(b"complete-collection-coop-v1"),
    }])
    .expect("valid manifest");
    manifest.digest()
}

struct CoopPeer {
    node: LockstepNode,
    transport: MemoryNodeTransport,
    lot: Lot,
    step_us: u32,
    drift_events: Vec<(PlayerId, Tick, StateFingerprint, StateFingerprint)>,
}

impl CoopPeer {
    fn connect_and_hello(&mut self, host_addr: &PeerAddress) {
        self.transport.connect(host_addr).expect("connect to host");
        self.node
            .send_hello(&mut self.transport)
            .expect("send Hello");
    }

    fn submit(&mut self, command: Command) {
        self.node
            .submit_command(&mut self.transport, command)
            .expect("submit command");
    }

    fn poll_events(&mut self) -> Vec<NodeEvent> {
        self.node.poll(&mut self.transport);
        let events = self.node.drain_events();
        for ev in &events {
            if let NodeEvent::DriftDetected {
                player_id,
                tick,
                expected,
                actual,
            } = ev
            {
                self.drift_events
                    .push((*player_id, *tick, *expected, *actual));
            }
        }
        events
    }

    fn step_ready(&mut self, flush: bool) -> Vec<CoopBatchReport> {
        let mut reports = Vec::new();
        while let Some(applied) = self.node.step_next_tick(flush).expect("step next tick") {
            let report = self
                .lot
                .apply_coop_batch(&applied, self.node.session_mut())
                .expect("apply coop batch");
            self.node
                .report_local_tick(
                    &mut self.transport,
                    applied.tick,
                    self.step_us,
                    Some(report.world_hash),
                )
                .expect("report local tick");
            assert_eq!(
                report.state_fingerprint,
                self.lot.coop_state_fingerprint(self.node.session()),
                "reported fingerprint must match SessionState::combined_fingerprint"
            );
            reports.push(report);
        }
        reports
    }
}

fn pump_mesh(mesh: &MemoryMesh, peers: &mut [&mut CoopPeer], rounds: usize) {
    for _ in 0..rounds {
        mesh.step();
        for peer in peers.iter_mut() {
            peer.poll_events();
        }
    }
}

fn load_goth_lot_with_frames(root: &Path, house: &Path, frames: Frames) -> Lot {
    Lot::load(root, house, &[], frames).expect("load Goth house")
}

fn load_goth_lot(root: &Path, house: &Path) -> Lot {
    load_goth_lot_with_frames(root, house, Frames::default())
}

/// Runs one lockstep tick on host + all ready peers and returns each peer's
/// `CoopBatchReport` for that tick (in order `[host, peers...]`).
fn step_lockstep_tick(
    mesh: &MemoryMesh,
    host: &mut CoopPeer,
    peers: &mut [&mut CoopPeer],
    flush: bool,
) -> Vec<CoopBatchReport> {
    match host
        .node
        .advance_host_tick(&mut host.transport)
        .expect("advance host tick")
    {
        HostStepResult::Scheduled(_) => {}
        HostStepResult::WaitingForSlowestPeer {
            slowest_peer,
            slowest_tick,
        } => {
            panic!("unexpected pacing stall waiting for {slowest_peer} at {slowest_tick}");
        }
    }
    let mut host_reports = host.step_ready(true);
    assert_eq!(host_reports.len(), 1, "host executes 1 tick per schedule");
    let host_report = host_reports.remove(0);

    for _ in 0..4 {
        mesh.step();
        host.poll_events();
        for peer in peers.iter_mut() {
            peer.poll_events();
        }
    }

    let mut out = vec![host_report];
    for peer in peers.iter_mut() {
        let mut peer_reports = peer.step_ready(flush);
        assert_eq!(
            peer_reports.len(),
            1,
            "peer {:?} expected 1 batch",
            peer.node.local_player_id()
        );
        out.push(peer_reports.remove(0));
    }

    for _ in 0..2 {
        mesh.step();
        host.poll_events();
        for peer in peers.iter_mut() {
            peer.poll_events();
        }
    }
    out
}

fn find_goth_residents(lot: &Lot) -> (u16, u16, u16) {
    let people = &lot.world().people;
    assert!(
        people.len() >= 3,
        "Goth house should have at least 3 household Sims, found {}",
        people.len()
    );
    (people[0], people[1], people[2])
}

#[test]
fn coop_two_players_goth_house_lockstep_convergence_and_throwaway_pie_menu() {
    let Some((root, house)) = goth_house() else {
        return;
    };

    let mesh = MemoryMesh::new(101);
    let manifest = sample_manifest();
    let config = SessionConfig {
        tick_delay: 1,
        min_tick_delay: 1,
        max_tick_delay: 8,
        fingerprint_interval: 10,
        max_players: 4,
        ..SessionConfig::default()
    };

    let mut host_lot = load_goth_lot(&root, &house);
    let mut bob_lot = load_goth_lot(&root, &house);
    // Simulate independent local camera pans on Host vs Bob before attach:
    // local `view_centre` must never leak into the shared co-op simulation.
    host_lot.set_view_centre(Some([12, 14]));
    bob_lot.set_view_centre(Some([48, 52]));
    let (mortimer, bella, cassandra) = find_goth_residents(&host_lot);

    let mut host_node = LockstepNode::new_host(
        "Alice",
        Some("mem:host".to_string()),
        manifest,
        config.clone(),
    );
    host_lot.sync_initial_coop_session(host_node.session_mut());
    host_lot
        .attach_coop(host_node.session().clone())
        .expect("attach host coop");

    let host_addr = PeerAddress::new("mem:host");
    let bob_node = LockstepNode::new_peer(
        "Bob",
        Some("mem:bob".to_string()),
        manifest,
        host_addr.clone(),
    );
    let mut host = CoopPeer {
        node: host_node,
        transport: mesh.add_node("mem:host"),
        lot: host_lot,
        step_us: 1_500,
        drift_events: Vec::new(),
    };
    let mut bob = CoopPeer {
        node: bob_node,
        transport: mesh.add_node("mem:bob"),
        lot: bob_lot,
        step_us: 1_800,
        drift_events: Vec::new(),
    };

    bob.connect_and_hello(&host_addr);
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 6);
    assert_eq!(bob.node.local_player_id(), Some(PlayerId(2)));
    bob.lot
        .attach_coop(bob.node.session().clone())
        .expect("attach bob coop");

    // Tick 1 & Tick 2: Help System is disabled in co-op mode (`docs/vision.md`),
    // so Goth house runs straight through tick 2 with NO Help System modal pause!
    let r1 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert!(r1[0].stepped && r1[1].stepped);
    assert!(r1[0].opened_dialog.is_none());
    assert_eq!(r1[0].state_fingerprint, r1[1].state_fingerprint);
    assert_eq!(host.lot.world().hash(), bob.lot.world().hash());

    let r2 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert!(
        r2[0].stepped && r2[1].stepped && r2[0].opened_dialog.is_none(),
        "single-player Help System must not interrupt co-op on tick 2"
    );
    assert_eq!(r2[0].state_fingerprint, r2[1].state_fingerprint);

    // Alice selects Mortimer + EAST (1); Bob selects Bella + WEST (3).
    host.submit(Command::SelectPerson {
        sim_id: Some(mortimer),
    });
    host.submit(Command::SetCameraRotation {
        rotation: CameraRotation::EAST,
    });
    bob.submit(Command::SelectPerson {
        sim_id: Some(bella),
    });
    bob.submit(Command::SetCameraRotation {
        rotation: CameraRotation::WEST,
    });
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);

    let r3 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert_eq!(r3[0].state_fingerprint, r3[1].state_fingerprint);

    // Verify per-player Global 3 and per-player camera_rotation resolution on both peers.
    for peer in [&host, &bob] {
        let ctx = peer.lot.coop().expect("coop attached");
        assert_eq!(
            ctx.resolve_global_3(peer.lot.world(), mortimer, 0),
            mortimer as i16
        );
        assert_eq!(
            ctx.resolve_global_3(peer.lot.world(), bella, 0),
            bella as i16
        );
        assert_eq!(
            ctx.resolve_global_3(peer.lot.world(), cassandra, 0),
            mortimer as i16,
            "unselected Sim falls back to host selection"
        );
        assert_eq!(
            ctx.resolve_camera_rotation(peer.lot.world(), mortimer, None),
            1
        );
        assert_eq!(
            ctx.resolve_camera_rotation(peer.lot.world(), bella, None),
            3
        );
        assert_eq!(
            ctx.resolve_camera_rotation(peer.lot.world(), cassandra, Some(bella as i16)),
            1,
            "unselected Sim must strictly fall back to host camera rotation"
        );
    }

    // Bob performs multiple throwaway pie-menu checks ONLY on his local machine
    // across several lot objects, verifying zero mutation and zero drift.
    let bob_hash_before = bob.lot.coop_world_hash();
    let bob_raw_before = bob.lot.world().hash();
    let mut picked_cmd = None;
    let candidate_objects: Vec<u16> = bob
        .lot
        .world()
        .order
        .iter()
        .copied()
        .filter(|&id| {
            bob.lot
                .world()
                .objects
                .get(&id)
                // An object parked off the lot is never drawn, and the
                // executor refuses a pick on one.
                .is_some_and(|o| o.person.is_none() && o.position[..2] != PARKED)
        })
        .take(25)
        .collect();
    for obj_id in candidate_objects {
        if let Ok(menu) = bob.lot.coop_pie_menu(PlayerId(2), obj_id)
            && let Some(entry) = menu.entries.first()
            && picked_cmd.is_none()
        {
            picked_cmd = Some(menu_entry_to_pick_command(entry));
        }
    }
    assert_eq!(
        bob.lot.coop_world_hash(),
        bob_hash_before,
        "throwaway pie-menu checks must never mutate shared co-op world hash"
    );
    assert_eq!(
        bob.lot.world().hash(),
        bob_raw_before,
        "throwaway pie-menu checks must never mutate shared World RNG or objects"
    );

    // Submit a forged/unavailable pick AND the real offered pick from Bob.
    let pick_cmd = picked_cmd.expect("Goth house should offer at least one pie-menu interaction");
    let picked_target = match &pick_cmd {
        Command::SimActionPick { target_id, .. } => *target_id,
        _ => unreachable!(),
    };
    bob.submit(Command::SimActionPick {
        sim_id: bella,
        target_id: picked_target,
        menu_index: 999,
        joining: false,
        args: [0; 4],
    });
    bob.submit(pick_cmd);
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);

    let r4 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert_eq!(r4[0].state_fingerprint, r4[1].state_fingerprint);
    assert!(
        r4[0]
            .command_results
            .iter()
            .any(|(_, st)| matches!(st, CoopCommandStatus::Refused(_))),
        "forged/unavailable pick must be refused"
    );
    let queued_uid = r4[0]
        .command_results
        .iter()
        .find_map(|(_, st)| match st {
            CoopCommandStatus::QueuedInteraction { uid: Some(uid) } => Some(*uid),
            _ => None,
        })
        .expect("picked interaction should queue cleanly");
    assert_eq!(
        host.lot
            .coop()
            .unwrap()
            .activity_owners
            .get(&picked_target)
            .copied(),
        Some(PlayerId(2)),
        "activity owner should track Bob as initiator"
    );
    assert_eq!(
        host.lot
            .coop()
            .unwrap()
            .resolve_global_3(host.lot.world(), picked_target, 0),
        bella as i16,
        "non-Sim activity object started by Bob should resolve Global 3 to Bella"
    );

    // Test cancelling the queued interaction via `cancel_uid_to_wire`.
    bob.submit(Command::SimActionCancel {
        sim_id: bella,
        interaction_uid: cancel_uid_to_wire(queued_uid),
    });
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    let r5 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert_eq!(r5[0].state_fingerprint, r5[1].state_fingerprint);
    assert!(
        r5[0]
            .command_results
            .iter()
            .any(|(_, st)| matches!(st, CoopCommandStatus::CancelledInteraction { .. }))
    );

    // Mutate local UI camera centre differently mid-session and advance through tick 120.
    host.lot.set_view_centre(Some([20, 22]));
    bob.lot.set_view_centre(Some([40, 44]));
    for tick in 6..=120 {
        let reports = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
        assert_eq!(
            reports[0].state_fingerprint, reports[1].state_fingerprint,
            "state fingerprint mismatch at lockstep tick {tick}"
        );
        assert_eq!(
            host.lot.world().hash(),
            bob.lot.world().hash(),
            "World::hash mismatch at lockstep tick {tick}"
        );
    }

    assert!(host.drift_events.is_empty(), "host saw unexpected drift");
    assert!(bob.drift_events.is_empty(), "bob saw unexpected drift");
}

#[test]
fn coop_three_players_mid_game_join_redb_snapshot_convergence_across_frame_schedules() {
    let Some((root, house)) = goth_house() else {
        return;
    };

    let mesh = MemoryMesh::new(202);
    let manifest = sample_manifest();
    let config = SessionConfig {
        tick_delay: 1,
        min_tick_delay: 1,
        max_tick_delay: 8,
        fingerprint_interval: 10,
        max_players: 4,
        ..SessionConfig::default()
    };

    let mut host_lot = load_goth_lot(&root, &house);
    // Bob intentionally loads with `Frames::parse("none")` — attaching co-op
    // must normalize Bob to the authoritative `Frames::default()` schedule!
    let bob_lot = load_goth_lot_with_frames(&root, &house, Frames::parse("none").unwrap());
    let (mortimer, bella, cassandra) = find_goth_residents(&host_lot);

    let mut host_node =
        LockstepNode::new_host("Alice", Some("mem:host".to_string()), manifest, config);
    host_lot.sync_initial_coop_session(host_node.session_mut());
    host_lot
        .attach_coop(host_node.session().clone())
        .expect("attach host coop");

    let host_addr = PeerAddress::new("mem:host");
    let mut host = CoopPeer {
        node: host_node,
        transport: mesh.add_node("mem:host"),
        lot: host_lot,
        step_us: 1_500,
        drift_events: Vec::new(),
    };
    let mut bob = CoopPeer {
        node: LockstepNode::new_peer(
            "Bob",
            Some("mem:bob".to_string()),
            manifest,
            host_addr.clone(),
        ),
        transport: mesh.add_node("mem:bob"),
        lot: bob_lot,
        step_us: 1_500,
        drift_events: Vec::new(),
    };

    bob.connect_and_hello(&host_addr);
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 6);
    bob.lot
        .attach_coop(bob.node.session().clone())
        .expect("attach bob coop");

    host.submit(Command::SelectPerson {
        sim_id: Some(mortimer),
    });
    bob.submit(Command::SelectPerson {
        sim_id: Some(bella),
    });
    bob.submit(Command::SetCameraRotation {
        rotation: CameraRotation::WEST,
    });
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);

    // Advance to tick 20 (BEFORE tick 33's `Frames::default()` animator draw!).
    for tick in 1..=20 {
        let reps = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
        assert_eq!(
            reps[0].state_fingerprint, reps[1].state_fingerprint,
            "pre-join tick {tick}"
        );
    }

    // Mid-game join: Carol loads with `Frames::parse("none")` and joins at tick 20!
    // Restoring Alice's snapshot MUST adopt Alice's authoritative `Frames::default()`
    // so Carol does NOT diverge at tick 33 when person 259's animator is drawn!
    let mut carol = CoopPeer {
        node: LockstepNode::new_peer(
            "Carol",
            Some("mem:carol".to_string()),
            manifest,
            host_addr.clone(),
        ),
        transport: mesh.add_node("mem:carol"),
        lot: load_goth_lot_with_frames(&root, &house, Frames::parse("none").unwrap()),
        step_us: 1_500,
        drift_events: Vec::new(),
    };
    carol.connect_and_hello(&host_addr);

    let mut snap_sent = false;
    let mut snap_applied = false;
    for _ in 0..30 {
        mesh.step();
        for ev in host.poll_events() {
            if let NodeEvent::SnapshotNeeded { snapshot_id, .. } = ev {
                let snap_bytes = host.lot.coop_snapshot_bytes().expect("encode coop snap");
                let wh = host.lot.coop_world_hash();
                host.node
                    .send_snapshot(
                        &mut host.transport,
                        snapshot_id,
                        wh,
                        snap_bytes,
                        SnapshotCompression::Deflate,
                        16 * 1024,
                    )
                    .expect("host send snapshot");
                snap_sent = true;
            }
        }
        bob.poll_events();
        for ev in carol.poll_events() {
            if let NodeEvent::ApplySnapshot {
                snapshot_id,
                at_tick,
                state_fingerprint,
                redb_bytes,
            } = ev
            {
                assert_eq!(at_tick, Tick(20));
                carol
                    .node
                    .confirm_snapshot_applied(&mut carol.transport, snapshot_id)
                    .expect("confirm snapshot applied");
                carol
                    .lot
                    .restore_coop_snapshot_verified(
                        &redb_bytes,
                        carol.node.session().clone(),
                        state_fingerprint,
                    )
                    .expect("verified restore coop snapshot");
                assert_eq!(carol.lot.coop().unwrap().frames, Frames::default());
                snap_applied = true;
            }
        }
        if snap_sent && snap_applied {
            break;
        }
    }
    assert!(snap_sent, "host should have sent snapshot");
    assert!(snap_applied, "carol should have installed snapshot");
    pump_mesh(&mesh, &mut [&mut host, &mut bob, &mut carol], 4);

    // Tick 21 stamps PlayerJoined(Carol) across all 3 peers identically!
    let r21 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob, &mut carol], true);
    assert_eq!(r21[0].state_fingerprint, r21[1].state_fingerprint);
    assert_eq!(r21[0].state_fingerprint, r21[2].state_fingerprint);

    carol.submit(Command::SelectPerson {
        sim_id: Some(cassandra),
    });
    carol.submit(Command::SetCameraRotation {
        rotation: CameraRotation::SOUTH,
    });
    pump_mesh(&mesh, &mut [&mut host, &mut bob, &mut carol], 4);

    // Cross tick 33 and tick 63 (`Frames::default()` draw ticks) through tick 100!
    for tick in 22..=100 {
        let reps = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob, &mut carol], true);
        assert_eq!(
            reps[0].state_fingerprint, reps[1].state_fingerprint,
            "alice vs bob mismatch at tick {tick}"
        );
        assert_eq!(
            reps[0].state_fingerprint, reps[2].state_fingerprint,
            "alice vs carol mismatch at tick {tick}"
        );
        assert_eq!(
            host.lot.world().hash(),
            carol.lot.world().hash(),
            "World::hash mismatch after mid-game join at tick {tick}"
        );
    }
    assert!(host.drift_events.is_empty());
    assert!(bob.drift_events.is_empty());
    assert!(carol.drift_events.is_empty());
}

#[test]
fn coop_mode_global_19_multi_reason_pause_fixed_globals_and_catalog_build_prices() {
    let Some((root, house)) = goth_house() else {
        return;
    };

    let install = Install::detect(&root).expect("detect install");
    let mesh = MemoryMesh::new(303);
    let manifest = sample_manifest();
    let config = SessionConfig {
        machine_level: 77,
        sim_language: 3,
        free_will: false,
        host_speed_lock: false,
        tick_delay: 1,
        min_tick_delay: 1,
        max_tick_delay: 8,
        fingerprint_interval: 5,
        max_players: 4,
        ..SessionConfig::default()
    };

    let mut host_lot = load_goth_lot(&root, &house);
    let bob_lot = load_goth_lot(&root, &house);
    let build_prices = build_prices_from_install(&install, host_lot.surfaces());
    assert!(
        !build_prices.floors.is_empty() && !build_prices.walls.is_empty(),
        "catalog BuildPrices should load built-in & plug-in floor/wall prices"
    );

    let mut host_node =
        LockstepNode::new_host("Alice", Some("mem:host".to_string()), manifest, config);
    host_node
        .session_mut()
        .players
        .get_mut(&PlayerId(1))
        .unwrap()
        .selected_sim = host_lot.world().selected();
    host_lot
        .attach_coop_context(
            CoopVmContext::new(host_node.session().clone()).with_build_prices(build_prices.clone()),
        )
        .expect("attach host coop");

    // Verify fixed session globals synced immediately on attach!
    assert_eq!(host_lot.world().globals[33], 77);
    assert_eq!(host_lot.world().globals[15], 3);
    assert_eq!(host_lot.world().globals[30], 0);

    let host_addr = PeerAddress::new("mem:host");
    let mut host = CoopPeer {
        node: host_node,
        transport: mesh.add_node("mem:host"),
        lot: host_lot,
        step_us: 1_000,
        drift_events: Vec::new(),
    };
    let mut bob = CoopPeer {
        node: LockstepNode::new_peer(
            "Bob",
            Some("mem:bob".to_string()),
            manifest,
            host_addr.clone(),
        ),
        transport: mesh.add_node("mem:bob"),
        lot: bob_lot,
        step_us: 1_000,
        drift_events: Vec::new(),
    };
    bob.connect_and_hello(&host_addr);
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 6);
    bob.lot
        .attach_coop_with_install(bob.node.session().clone(), &install)
        .expect("attach bob coop with install");

    // Tick 1 & 2 run cleanly in Live mode (no Help System interruption!).
    step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    let ticks_before_pause = host.lot.world().ticks;

    // 1. Bob enters Buy mode -> Global 19 = 2 (Buy), paused!
    bob.submit(Command::SetMode {
        mode: PlayerMode::Buy,
    });
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    let r3 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert!(!r3[0].stepped && !r3[1].stepped);
    assert_eq!(host.lot.mode(), PanelMode::Buy);
    assert_eq!(host.lot.world().globals[19], 2);
    assert_eq!(host.lot.world().globals[17], 1);
    assert_eq!(host.lot.world().ticks, ticks_before_pause);
    assert_eq!(r3[0].state_fingerprint, r3[1].state_fingerprint);

    // A sale's deletion (0x87) reaches every peer's interface through
    // `Lot::take_removed`; a refused sale deletes nothing.
    let candidates: Vec<u16> = host
        .lot
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_none() && o.position[0] >= 0)
        .map(|(&id, _)| id)
        .collect();
    let mut sold = None;
    for object_id in candidates {
        bob.submit(Command::BuyBuild(BuyBuildEdit::SellObject { object_id }));
        pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
        let reports = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
        let removed = host.lot.take_removed();
        assert_eq!(removed, bob.lot.take_removed());
        assert_eq!(reports[0].state_fingerprint, reports[1].state_fingerprint);
        if reports[0].command_results[0].1 == CoopCommandStatus::BuyBuildApplied {
            assert!(removed.contains(&object_id), "{removed:?}");
            assert!(!host.lot.world().objects.contains_key(&object_id));
            sold = Some(object_id);
            break;
        }
        assert!(removed.is_empty());
    }
    assert!(sold.is_some(), "an object on the reference house sells");

    // 2. Alice enters Build mode while Bob is in Buy -> Global 19 = 1 (Build)!
    //    Also test Build edit fidelity in the SAME batch:
    //    - Unknown wall style (999) is refused cleanly without changing funds/world.
    //    - Paid floor tile edit charges real catalog price from `BuildPrices`!
    let paid_floor = build_prices
        .floors
        .iter()
        .find_map(|(&k, &p)| (p > 0).then_some((k, p)))
        .expect("catalog should have at least one paid floor pattern");
    let buildable_tile = (2i16..60)
        .flat_map(|x| (2i16..60).map(move |y| (x, y)))
        .find(|&(x, y)| {
            let plan = sims_vm::plan_floor_edit(
                host.lot.world(),
                [i32::from(x), i32::from(y)],
                [i32::from(x), i32::from(y)],
                1,
                paid_floor.0,
                sims_vm::FloorDragMode::Lay,
                &build_prices,
                None,
            );
            plan.valid && plan.affordable && plan.net_cost > 0
        })
        .expect("Goth lot should have a buildable tile for a paid floor");
    let paid_wall = build_prices
        .walls
        .iter()
        .find_map(|(&k, &p)| (p > 0).then_some(k))
        .expect("catalog should have at least one paid wallpaper pattern");
    let funds_before_build = available_funds(host.lot.world());

    host.submit(Command::SetMode {
        mode: PlayerMode::Build,
    });
    host.submit(Command::BuyBuild(BuyBuildEdit::PlaceWall {
        x: buildable_tile.0,
        y: buildable_tile.1,
        level: 1,
        style: 999,
        pattern: 0,
    }));
    // Border north wall at y = 1 with non-zero wallpaper must refuse atomically
    // because `(x, 0)` is unbuildable and cannot be painted!
    host.submit(Command::BuyBuild(BuyBuildEdit::PlaceWall {
        x: buildable_tile.0,
        y: 1,
        level: 1,
        style: 1,
        pattern: paid_wall,
    }));
    host.submit(Command::BuyBuild(BuyBuildEdit::SetFloorTile {
        x: buildable_tile.0,
        y: buildable_tile.1,
        level: 1,
        pattern: paid_floor.0,
    }));
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    let r4 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert!(!r4[0].stepped);
    assert_eq!(host.lot.mode(), PanelMode::Build);
    assert_eq!(host.lot.world().globals[19], 1);
    assert_eq!(bob.lot.world().globals[19], 1);
    assert!(matches!(
        r4[0].command_results[1].1,
        CoopCommandStatus::Refused(_)
    ));
    assert!(matches!(
        r4[0].command_results[2].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(
        r4[0].command_results[3].1,
        CoopCommandStatus::BuyBuildApplied
    );
    assert!(
        available_funds(host.lot.world()) < funds_before_build,
        "paid floor pattern (cost {}) must deduct funds via catalog BuildPrices",
        paid_floor.1
    );
    assert_eq!(r4[0].state_fingerprint, r4[1].state_fingerprint);

    // 3. Alice returns to Live, Bob stays in Buy -> Global 19 = 2 (Buy), STILL paused!
    host.submit(Command::SetMode {
        mode: PlayerMode::Live,
    });
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    let r5 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert!(!r5[0].stepped);
    assert_eq!(host.lot.mode(), PanelMode::Buy);
    assert_eq!(host.lot.world().globals[19], 2);
    assert_eq!(r5[0].state_fingerprint, r5[1].state_fingerprint);

    // 4. Alice sets explicit pause, Bob leaves Buy -> Global 19 = 0 (Live), STILL paused!
    host.submit(Command::SetPaused { paused: true });
    bob.submit(Command::SetMode {
        mode: PlayerMode::Live,
    });
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    let r6 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert!(!r6[0].stepped);
    assert_eq!(host.lot.mode(), PanelMode::Live);
    assert_eq!(host.lot.world().globals[19], 0);
    assert_eq!(host.lot.world().globals[17], 1);
    assert_eq!(host.lot.world().ticks, ticks_before_pause);

    // 5. Toggle Free Will on, enable host speed lock, test speed rejection for Bob & success for Alice.
    bob.submit(Command::SetFreeWill { enabled: true });
    host.submit(Command::SetHostSpeedLock { locked: true });
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    let r7 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert_eq!(host.lot.world().globals[30], 1);
    assert_eq!(bob.lot.world().globals[30], 1);
    assert_eq!(r7[0].state_fingerprint, r7[1].state_fingerprint);

    bob.submit(Command::SetSpeed {
        speed: SimSpeed::ULTRA,
    });
    host.submit(Command::SetSpeed {
        speed: SimSpeed::FAST,
    });
    host.submit(Command::SetPaused { paused: false });
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    let r8 = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert!(r8[0].stepped && r8[1].stepped);
    assert!(r8[0].command_results.iter().any(|(_, st)| matches!(
        st,
        CoopCommandStatus::RejectedBySession(CommandRejectReason::SpeedLockedByHost)
    )));
    assert_eq!(host.lot.world().speed(), SimSpeed::FAST.value());
    assert_eq!(bob.lot.world().speed(), SimSpeed::FAST.value());
    assert_eq!(host.lot.world().globals[17], 0);
    assert_eq!(host.lot.world().ticks, ticks_before_pause + 1);
    assert_eq!(r8[0].state_fingerprint, r8[1].state_fingerprint);
}

#[test]
fn single_player_goth_house_tick_33_bit_for_bit_unchanged() {
    let Some((root, house)) = goth_house() else {
        return;
    };
    const TICK_33: &str = "7fc16846136f3dd5b18a941d4173446d42a799451883d990ed10534b5e994e6d";
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load Goth house");
    assert!(lot.coop().is_none());
    for _ in 0..33 {
        lot.step().expect("step");
    }
    let hex: String = lot
        .world()
        .hash()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(hex, TICK_33);
}

fn synthetic_person(id: u16, guid: u32, pos: [i32; 3]) -> Object {
    let idle = Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: -1,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    };
    let mut data = vec![0; 128];
    data[11] = id as i16;
    Object {
        id,
        guid,
        footprint: [0; 4],
        position: pos,
        unknown_short: 0,
        attributes: vec![0; 8],
        temps: [0; 8].into(),
        data,
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: 0,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: Some(Box::new(Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: Default::default(),
            routing_state: 0,
            floats: [0.0; 9],
            previous_motives: [0.0; 16],
            motives: [0.0; 16],
            data: vec![0; sims_sim::neighbors::PERSON_WORDS],
            routing_frames: 0,
            active: idle.clone(),
            last: idle,
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        })),
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    }
}

#[test]
fn coop_camera_rotation_affects_look_towards_and_gsc_12_per_player() {
    // Always runs without SIMS_INSTALL.
    let mut behaviors = BTreeMap::new();
    // Tree 4096: Generic Sims Call 12 (tile_depth -> Temp[0])
    behaviors.insert(
        4096,
        Behavior {
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions: vec![Instruction {
                opcode: 1,
                on_true: 0xfe,
                on_false: 0xff,
                operands: [12, 0, 0, 0, 0, 0, 0, 0],
            }],
        },
    );
    let mut libraries = BTreeMap::new();
    libraries.insert(
        0,
        sims_vm::Library::from(sims_vm::LibraryData {
            behaviors,
            ..sims_vm::LibraryData::default()
        }),
    );
    let program = Program {
        global: 0,
        libraries,
        semi_globals: BTreeMap::new(),
        careers: None,
        career_texts_end: false,
        labels_hold_no_token: false,
        zoning: BTreeMap::new(),
        animations: Default::default(),
        people: Default::default(),
        icon_frames: None,
        wardrobe: None,
        ordered_wardrobe: None,
        character_files: Default::default(),
        expansions: 0,
        characters: Default::default(),
    };
    let objects_catalog = vec![
        sims_content::Object {
            guid: 0xA001,
            resource: 0,
            chunk: 1,
            kind: 2,
            master: 0,
        },
        sims_content::Object {
            guid: 0xA002,
            resource: 0,
            chunk: 2,
            kind: 2,
            master: 0,
        },
    ];
    let by_guid = objects_catalog
        .iter()
        .enumerate()
        .map(|(i, o)| (o.guid, i))
        .collect();
    let catalog = Catalog {
        global: 0,
        objects: objects_catalog,
        by_guid,
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };

    let mut world = World::empty();
    world.size = 64;
    world.globals = vec![0; 64];
    world.types.insert(1, 0xA001);
    world.types.insert(2, 0xA002);
    world
        .objects
        .insert(10, synthetic_person(10, 0xA001, [160, 320, 1]));
    world
        .objects
        .insert(20, synthetic_person(20, 0xA002, [160, 320, 1]));
    world.order = vec![10, 20];
    world.people = vec![10, 20];

    let mut session = SessionState::new("Host", None, SessionConfig::default());
    session.players.get_mut(&PlayerId(1)).unwrap().selected_sim = Some(10);
    session
        .players
        .get_mut(&PlayerId(1))
        .unwrap()
        .camera_rotation = CameraRotation::EAST; // 1: (63-20, 10) = (43, 10) -> -53
    session.players.insert(
        PlayerId(2),
        sims_net::PerPlayerState {
            player_id: PlayerId(2),
            name: "Peer".into(),
            role: PlayerRole::Peer,
            mode: PlayerMode::Live,
            selected_sim: Some(20),
            camera_rotation: CameraRotation::WEST, // 3: (20, 63-10) = (20, 53) -> -73
            endpoint_hint: None,
            transport_addr: None,
        },
    );

    let coop = RefCell::new(CoopVmContext::new(session));
    let mut interp = Interpreter::new(&program, &catalog, Stream::Lot);
    interp.view_rotation = 0;
    interp.coop = Some(&coop);

    interp.run_tree(&mut world, 10, 4096, 10, &[], 100).unwrap();
    interp.run_tree(&mut world, 20, 4096, 20, &[], 100).unwrap();
    assert_eq!(world.objects[&10].temps[0], -53);
    assert_eq!(world.objects[&20].temps[0], -73);
}

/// Where a factory or a removal parks an object off the lot.
const PARKED: [i32; 2] = [-16, -16];

/// #458: a pie-menu entry on an object parked off the lot at [-16, -16],
/// picked and run, faults (a Scold whose stack object is 0), which halts a
/// strict lot. No player can click such an object, but a peer's `Pick`
/// arrives over the wire: the co-op executor refuses it before listing its
/// menu, the same on every peer, and the lot goes on.
#[test]
fn coop_refuses_a_peer_pick_on_an_object_parked_off_the_lot() {
    let Some((root, house)) = goth_house() else {
        return;
    };

    // Reproduce the fault the single-player way: list a parked object's
    // menu, pick an entry, and step strictly until the lot halts.
    let mut plain = Lot::load(&root, &house, &[], Frames::default()).unwrap();
    let boot = plain.save().unwrap();
    let people: Vec<u16> = plain
        .world()
        .people
        .iter()
        .copied()
        .filter(|id| plain.world().objects[id].position[..2] != PARKED)
        .collect();
    let parked: Vec<u16> = plain
        .world()
        .objects
        .values()
        .filter(|o| o.position[..2] == PARKED)
        .map(|o| o.id)
        .collect();
    assert!(!parked.is_empty(), "the Goth lot parks helpers off the lot");
    let mut fault = None;
    'search: for &sim in &people {
        for &target in &parked {
            plain.restore(boot.clone()).unwrap();
            let Ok(menu) = plain.pie_menu(sim, target) else {
                continue;
            };
            for entry in menu.entries {
                plain.restore(boot.clone()).unwrap();
                // Listing changes the lot as the original's does: list again
                // on the restored lot before the pick, as a player would.
                if plain.pie_menu(sim, target).is_err()
                    || !matches!(plain.pick(sim, entry.action.clone()), Ok(Some(_)))
                {
                    continue;
                }
                for _ in 0..60 {
                    match plain.step() {
                        Ok(_) => {}
                        Err(error) => {
                            // Other parked menus fault in other ways (a
                            // dialog waiting for an answer, a Find Location
                            // For with no object): look for #458's.
                            let error = format!("{error:?}");
                            if error.contains("native error 0x34") {
                                fault = Some((sim, target, entry, error));
                                break 'search;
                            }
                            break;
                        }
                    }
                }
            }
        }
    }
    let (sim, target, entry, error) =
        fault.expect("some parked object's menu entry faults when picked (#458)");
    eprintln!("#458 fault: Sim {sim} on parked object {target}: {error}");
    assert!(
        matches!(plain.step(), Err(sims_vm::boot::StepError::Halted)),
        "the fault halts a strict lot"
    );

    // The same pick, sent to a strict co-op lot, is refused cleanly.
    let mut lot = Lot::load(&root, &house, &[], Frames::default()).unwrap();
    let mut session = SessionState::new("Host", None, SessionConfig::default());
    lot.sync_initial_coop_session(&mut session);
    lot.attach_coop_context(CoopVmContext::new(session))
        .unwrap();
    let before = lot.world().hash();
    let host = lot.coop().unwrap().session.host_id;
    let batch = |lot: &Lot, commands: Vec<sims_net::Command>| {
        let session = &lot.coop().unwrap().session;
        let tick = session.current_tick.next();
        sims_net::TickBatch {
            epoch: session.epoch,
            tick,
            commands: commands
                .into_iter()
                .enumerate()
                .map(|(sequence, command)| sims_net::StampedCommand {
                    tick,
                    sequence: sequence as u32,
                    issuer: host,
                    command,
                })
                .collect(),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: std::collections::BTreeMap::new(),
            stamped_focus_acquire_seqs: std::collections::BTreeMap::new(),
        }
    };
    let pick = menu_entry_to_pick_command(&entry);
    let report = lot
        .apply_coop_tick_batch(&batch(&lot, vec![pick]))
        .expect("the tick runs");
    assert_eq!(report.command_results.len(), 1);
    match &report.command_results[0].1 {
        CoopCommandStatus::Refused(why) => {
            assert!(why.contains("parked off the lot"), "{why}");
            assert!(why.contains(&target.to_string()), "{why}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_ne!(lot.world().hash(), before, "the tick still ran");
    for _ in 0..60 {
        lot.apply_coop_tick_batch(&batch(&lot, Vec::new()))
            .expect("the lot goes on after the refusal");
    }
}

#[test]
fn live_pip_is_a_single_player_input_and_on_in_coop() {
    // Special Effect reads the Options panel's live picture-in-picture box
    // (options +4, 0x4cfe18, at 0x44ab49). Turned off, the reference day's
    // effects without flag 8 (tick 2747, flags 0x43) are not shown, so
    // their scripts wait a turn less. A co-op lot runs with it on whatever
    // it is given, so every player's lot stays the same.
    let Some((root, house)) = goth_house() else {
        return;
    };
    const TICKS: usize = 2760;
    let single = |live_pip: bool| {
        // The answers are the reference day's first two dialogs'.
        let mut lot = Lot::load(&root, &house, &[3, 3], Frames::default()).expect("load");
        lot.set_live_pip(live_pip);
        let mut effects = 0;
        for _ in 0..TICKS {
            let update = lot.step().expect("step");
            effects += update
                .ui_effects
                .iter()
                .filter(|e| matches!(e, sims_vm::UiEffectEvent::SpecialEffect(_)))
                .count();
        }
        (lot.world().hash(), effects)
    };
    let (on, on_effects) = single(true);
    let (off, off_effects) = single(false);
    assert!(
        on_effects > 0,
        "the reference day shows an effect by tick {TICKS}"
    );
    assert!(off_effects < on_effects, "{off_effects} vs {on_effects}");
    assert_ne!(on, off, "the input changes the single-player lot");

    let coop = |live_pip: bool| {
        let mut lot = load_goth_lot(&root, &house);
        lot.set_live_pip(live_pip);
        let mut session = SessionState::new("Host", None, SessionConfig::default());
        lot.sync_initial_coop_session(&mut session);
        lot.attach_coop_context(CoopVmContext::new(session))
            .unwrap();
        let mut effects = 0;
        for _ in 0..TICKS {
            let session = &lot.coop().unwrap().session;
            let batch = sims_net::TickBatch {
                epoch: session.epoch,
                tick: session.current_tick.next(),
                commands: Vec::new(),
                stamped_command_seqs: Default::default(),
                stamped_focus_acquire_seqs: Default::default(),
                pacing_hint_ms: 0,
                host_fingerprint: None,
            };
            let report = lot.apply_coop_tick_batch(&batch).expect("the tick runs");
            effects += report
                .update
                .iter()
                .flat_map(|u| &u.ui_effects)
                .filter(|e| matches!(e, sims_vm::UiEffectEvent::SpecialEffect(_)))
                .count();
        }
        (lot.world().hash(), effects)
    };
    let (coop_off, coop_off_effects) = coop(false);
    assert!(
        coop_off_effects > 0,
        "co-op shows the effects with the box off"
    );
    assert_eq!(
        (coop_off, coop_off_effects),
        coop(true),
        "co-op pins the box on"
    );
}

/// Control-click with the Door or Window Tool (`Lot::buy_sell_wall_object`)
/// holds a cursor a co-op peer does not have in the shared world, so a lot
/// with a session attached refuses it; a peer sends the sale as
/// `BuyBuildEdit::SellObject`. The cursor and the shared world stay as
/// they were.
#[test]
fn coop_refuses_the_local_wall_object_sale() {
    let Some((root, house)) = goth_house() else {
        return;
    };
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(PanelMode::Build).unwrap();
    // Window 72 on the wall at [26, 21]..[26, 22], and window 74 picked
    // up: the tool holds a window.
    let mut cursor = lot
        .buy_pick_up(74)
        .unwrap()
        .expect("window 74 is picked up");
    let mut node = LockstepNode::new_host(
        "Alice",
        Some("mem:host".to_string()),
        sample_manifest(),
        SessionConfig::default(),
    );
    lot.sync_initial_coop_session(node.session_mut());
    lot.attach_coop(node.session().clone())
        .expect("attach host coop");
    let before = lot.coop_state_fingerprint(node.session());
    let held = cursor.clone();
    let position = lot.world().objects[&72].position;
    let at = sims_vm::PickPoint {
        depth: None,
        ground: [position[0], position[1]],
        level: 1,
        rotation: 0,
        point: [0, 0],
    };
    let rect = |id: u16| (id == 72).then_some([-1, -1, 1, 1]);
    assert!(lot.buy_sell_wall_object(&mut cursor, &at, rect).is_err());
    assert_eq!(cursor, held);
    assert_eq!(lot.coop_state_fingerprint(node.session()), before);
    assert!(lot.world().objects[&72].position[0] >= 0, "72 stays");
}

/// The `/` slot key (`Lot::buy_cycle_slot`) has no co-op command, so a lot
/// with a session attached refuses it, even with a Buy cursor left from
/// before the attach, and the shared world stays as it was.
#[test]
fn coop_refuses_the_local_slot_cycle_key() {
    let Some((root, house)) = goth_house() else {
        return;
    };
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(PanelMode::Buy).unwrap();
    let mut ids: Vec<u16> = lot.world().objects.keys().copied().collect();
    ids.sort_unstable();
    let mut found = None;
    for id in ids {
        if !lot.can_pick_up(id).unwrap() {
            continue;
        }
        let Some(held) = lot.buy_pick_up(id).unwrap() else {
            continue;
        };
        if let Some((container, _)) = held.container
            && lot.world().objects[&container].slots.len() > 2
        {
            found = Some(held);
            break;
        }
        lot.buy_cancel(&held).unwrap();
    }
    let mut held = found.expect("an object on a surface with two or more slots");

    let mut node = LockstepNode::new_host(
        "Alice",
        Some("mem:host".to_string()),
        sample_manifest(),
        SessionConfig::default(),
    );
    lot.sync_initial_coop_session(node.session_mut());
    lot.attach_coop(node.session().clone())
        .expect("attach host coop");
    let before = lot.coop_state_fingerprint(node.session());
    let cursor = held.clone();
    assert!(lot.buy_cycle_slot(&mut held).is_err());
    assert_eq!(held, cursor);
    assert_eq!(lot.coop_state_fingerprint(node.session()), before);
}

/// A co-op `PlaceWall` over a north wall a door or window stands on is the
/// wall tool's build-over (`0x496016..0x49609d` → `0x496f84`): every peer
/// plans it with the portals' definitions in view rotation 0, sells the
/// portal for 80 % (`0x49707a..0x497099`), keeps the wall, gives it plain
/// style 1 back (`0x496088`, `0x4634f2`), and ends on the same lot and the
/// same funds.
#[test]
fn coop_place_wall_over_a_portal_sells_it_and_keeps_the_wall_on_every_peer() {
    let Some((root, house)) = goth_house() else {
        return;
    };
    let install = Install::detect(&root).expect("detect install");
    let mesh = MemoryMesh::new(4302);
    let config = SessionConfig {
        free_will: false,
        tick_delay: 1,
        min_tick_delay: 1,
        max_tick_delay: 8,
        fingerprint_interval: 1,
        ..SessionConfig::default()
    };
    let mut host_lot = load_goth_lot(&root, &house);
    let bob_lot = load_goth_lot(&root, &house);
    let build_prices = build_prices_from_install(&install, host_lot.surfaces());
    let mut host_node = LockstepNode::new_host(
        "Alice",
        Some("mem:host".to_string()),
        sample_manifest(),
        config,
    );
    host_node
        .session_mut()
        .players
        .get_mut(&PlayerId(1))
        .unwrap()
        .selected_sim = host_lot.world().selected();
    host_lot
        .attach_coop_context(
            CoopVmContext::new(host_node.session().clone()).with_build_prices(build_prices.clone()),
        )
        .expect("attach host coop");
    let host_addr = PeerAddress::new("mem:host");
    let mut host = CoopPeer {
        node: host_node,
        transport: mesh.add_node("mem:host"),
        lot: host_lot,
        step_us: 1_000,
        drift_events: Vec::new(),
    };
    let mut bob = CoopPeer {
        node: LockstepNode::new_peer(
            "Bob",
            Some("mem:bob".to_string()),
            sample_manifest(),
            host_addr.clone(),
        ),
        transport: mesh.add_node("mem:bob"),
        lot: bob_lot,
        step_us: 1_000,
        drift_events: Vec::new(),
    };
    bob.connect_and_hello(&host_addr);
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 6);
    bob.lot
        .attach_coop_with_install(bob.node.session().clone(), &install)
        .expect("attach bob coop with install");
    step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    host.submit(Command::SetMode {
        mode: PlayerMode::Build,
    });
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    assert_eq!(host.lot.mode(), PanelMode::Build);

    // The first north wall whose one-segment build-over sells a door or
    // window, planned as every peer plans the command.
    const WALLS: u16 = 2;
    let cell = |x: usize, y: usize| (x * 64 + y) * 14;
    let world = host.lot.world();
    let size = world.size as usize;
    let (x, y, plan) = (1..size - 1)
        .flat_map(|x| (1..size - 1).map(move |y| (x, y)))
        .filter(|&(x, y)| world.arrays[&WALLS].data[cell(x, y)] & sims_vm::WALL_NORTH != 0)
        .find_map(|(x, y)| {
            let plan = sims_vm::plan_wall_drag_with_definitions(
                world,
                host.lot.catalog(),
                host.lot.program(),
                [[x as i32, y as i32], [x as i32 + 1, y as i32]],
                1,
                sims_vm::WallStyle::Standard,
                sims_vm::WallDragMode::Build,
                &build_prices,
                0,
            );
            (plan.valid && plan.affordable && !plan.removed_objects.is_empty())
                .then_some((x, y, plan))
        })
        .expect("a Goth north wall holds a door or window");
    assert_eq!(plan.removed_objects.len(), 1, "{:?}", plan.removed_objects);
    let portal = plan.removed_objects[0];
    let style = |lot: &Lot| {
        let at = cell(x, y) + 2 + 2;
        u16::from_le_bytes([
            lot.world().arrays[&WALLS].data[at],
            lot.world().arrays[&WALLS].data[at + 1],
        ])
    };
    assert_ne!(style(&host.lot), 1, "the portal styles its wall");
    let refund = sims_vm::SellRefund::Scaled.refund(host.lot.resale_value(portal).unwrap());
    assert!(refund > 0);
    let funds = available_funds(host.lot.world());
    assert_eq!(funds, available_funds(bob.lot.world()));
    host.lot.take_removed();
    bob.lot.take_removed();

    host.submit(Command::BuyBuild(BuyBuildEdit::PlaceWall {
        x: x as i16,
        y: y as i16,
        level: 1,
        style: 1,
        pattern: 0,
    }));
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    let reports = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    for report in &reports {
        assert_eq!(
            report.command_results[0].1,
            CoopCommandStatus::BuyBuildApplied
        );
    }
    assert_eq!(reports[0].state_fingerprint, reports[1].state_fingerprint);
    assert_eq!(reports[0].world_hash, reports[1].world_hash);
    let removed = host.lot.take_removed();
    assert!(removed.contains(&portal), "{removed:?}");
    assert_eq!(removed, bob.lot.take_removed());
    for lot in [&host.lot, &bob.lot] {
        let world = lot.world();
        assert!(!world.objects.contains_key(&portal));
        // The wall stays, plain again.
        assert_ne!(
            world.arrays[&WALLS].data[cell(x, y)] & sims_vm::WALL_NORTH,
            0
        );
        assert_eq!(style(lot), 1);
        // The sale's 80 % is the edit's whole price.
        assert_eq!(available_funds(world), funds + refund);
    }
    assert_eq!(
        host.lot.world().arrays[&WALLS].data,
        bob.lot.world().arrays[&WALLS].data
    );
    assert_eq!(
        host.lot.world().objects.keys().collect::<Vec<_>>(),
        bob.lot.world().objects.keys().collect::<Vec<_>>()
    );
    assert!(host.drift_events.is_empty() && bob.drift_events.is_empty());
}

/// A catalog door bought over the co-op wire (`BuyBuildEdit::BuyObject`,
/// Protocol 12 unchanged) is made as portal tiles (`0x463050`) on every
/// peer, styles the same walls and costs the same, and the peers agree.
/// The command still needs its issuer in Buy mode, where it arms the
/// master as a Buy catalog row: the door's cost and class come from its
/// definition, not from the list.
#[test]
fn coop_buys_a_catalog_door_as_portal_tiles_on_every_peer() {
    let Some((root, house)) = goth_house() else {
        return;
    };
    // The first one-tile door the Build lists hold, and the first spot on
    // the lot it fits, found on a lot of its own.
    let mut probe = load_goth_lot(&root, &house);
    probe.set_mode(PanelMode::Build).unwrap();
    let catalog = probe.catalog();
    let words_of = |guid: u32| {
        let object = &catalog.objects[*catalog.by_guid.get(&guid)?];
        probe.program().definition(object.resource, object.chunk)
    };
    let (door, price) = catalog
        .by_guid
        .keys()
        .find_map(|&guid| {
            let w = words_of(guid)?;
            (w[9] == 8 && w[10] != 0 && w[11] == -1 && w[0x4e / 2] == 0 && w[69] == 1)
                .then_some((guid, i32::from(w[18])))
        })
        .expect("a catalog door");
    let mut cursor = probe
        .buy_start_from(door, 1, 0, sims_vm::CatalogSource::Build)
        .unwrap()
        .expect("armed");
    let size = probe.world().size as i32;
    let (facing, fine) = [0i16, 2, 4, 6]
        .into_iter()
        .find_map(|facing| {
            probe.buy_rotate(&mut cursor, facing).unwrap();
            (1..size - 1)
                .flat_map(|x| (1..size - 1).map(move |y| [x * 16 + 8, y * 16 + 8]))
                .find(|&fine| probe.buy_move(&mut cursor, fine, 1).unwrap())
        })
        .map(|fine| {
            // The wall's turn (0x48736b) may have turned it to fit: the
            // command names the facing it fits at, data word 1.
            (probe.world().objects[&cursor.held].data[1], fine)
        })
        .expect("the door fits somewhere");
    probe.buy_cancel(&cursor).unwrap();
    drop(probe);

    let install = Install::detect(&root).expect("detect install");
    let mesh = MemoryMesh::new(4303);
    let config = SessionConfig {
        free_will: false,
        tick_delay: 1,
        min_tick_delay: 1,
        max_tick_delay: 8,
        fingerprint_interval: 1,
        ..SessionConfig::default()
    };
    let mut host_lot = load_goth_lot(&root, &house);
    let bob_lot = load_goth_lot(&root, &house);
    let build_prices = build_prices_from_install(&install, host_lot.surfaces());
    let mut host_node = LockstepNode::new_host(
        "Alice",
        Some("mem:host".to_string()),
        sample_manifest(),
        config,
    );
    host_node
        .session_mut()
        .players
        .get_mut(&PlayerId(1))
        .unwrap()
        .selected_sim = host_lot.world().selected();
    host_lot
        .attach_coop_context(
            CoopVmContext::new(host_node.session().clone()).with_build_prices(build_prices),
        )
        .expect("attach host coop");
    let host_addr = PeerAddress::new("mem:host");
    let mut host = CoopPeer {
        node: host_node,
        transport: mesh.add_node("mem:host"),
        lot: host_lot,
        step_us: 1_000,
        drift_events: Vec::new(),
    };
    let mut bob = CoopPeer {
        node: LockstepNode::new_peer(
            "Bob",
            Some("mem:bob".to_string()),
            sample_manifest(),
            host_addr.clone(),
        ),
        transport: mesh.add_node("mem:bob"),
        lot: bob_lot,
        step_us: 1_000,
        drift_events: Vec::new(),
    };
    bob.connect_and_hello(&host_addr);
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 6);
    bob.lot
        .attach_coop_with_install(bob.node.session().clone(), &install)
        .expect("attach bob coop with install");
    step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    host.submit(Command::SetMode {
        mode: PlayerMode::Buy,
    });
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    let walls = |lot: &Lot| sims_sim::load::WALLS.map(|id| lot.world().arrays[&id].data.clone());
    let plain = walls(&host.lot);
    assert_eq!(plain, walls(&bob.lot));
    let funds = available_funds(host.lot.world());
    let plain_ids: Vec<u16> = host.lot.world().objects.keys().copied().collect();

    host.submit(Command::BuyBuild(BuyBuildEdit::BuyObject {
        guid: door,
        position: [fine[0], fine[1], 1],
        facing,
        container: None,
    }));
    pump_mesh(&mesh, &mut [&mut host, &mut bob], 4);
    let reports = step_lockstep_tick(&mesh, &mut host, &mut [&mut bob], true);
    for report in &reports {
        assert_eq!(
            report.command_results[0].1,
            CoopCommandStatus::BuyBuildApplied
        );
    }
    assert_eq!(reports[0].state_fingerprint, reports[1].state_fingerprint);
    assert_eq!(reports[0].world_hash, reports[1].world_hash);
    for lot in [&host.lot, &bob.lot] {
        assert_eq!(available_funds(lot.world()), funds - price);
        assert_ne!(walls(lot), plain, "the door styles its wall");
        // The door's tiles stand on the lot, each a portal tile with no
        // route costs yet.
        let new: Vec<_> = lot
            .world()
            .objects
            .keys()
            .filter(|id| !plain_ids.contains(id))
            .map(|id| &lot.world().objects[id])
            .collect();
        assert!(new.len() >= 2, "{} new objects", new.len());
        assert!(
            new.iter()
                .all(|o| o.position[0] >= 0 && o.portal.as_deref() == Some(&[][..])),
            "every new tile is a portal tile on the lot"
        );
    }
    assert_eq!(walls(&host.lot), walls(&bob.lot));
    assert_eq!(
        host.lot.world().objects.keys().collect::<Vec<_>>(),
        bob.lot.world().objects.keys().collect::<Vec<_>>()
    );
    assert!(host.drift_events.is_empty() && bob.drift_events.is_empty());
}
