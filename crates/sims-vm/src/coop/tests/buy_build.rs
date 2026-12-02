//! Co-op Buy and Build: prices, wall styles, emergencies and out-of-bounds edits.

use super::*;

#[test]
fn coop_buy_build_enforces_catalog_prices_wall_styles_and_committed_placement() {
    let (program, catalog, mut world) = run_expr_world();
    for obj in world.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    let mut session = two_player_session(Some(10), Some(20));
    session.players.get_mut(&PlayerId(1)).unwrap().mode = PlayerMode::Build;
    lot.attach_coop_context(
        CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
    )
    .expect("attach");

    // 1. Unpriced built-in floor pattern (id 1) and wallpaper pattern (id 1)
    //    must be refused cleanly when BuildPrices lacks them, and PlaceWall
    //    styles 22 and 23 must be refused!
    let b1 = TickBatch {
        epoch: session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: vec![
            StampedCommand {
                tick: Tick(1),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::BuyBuild(BuyBuildEdit::SetFloorTile {
                    x: 5,
                    y: 5,
                    level: 1,
                    pattern: 1,
                }),
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::BuyBuild(BuyBuildEdit::SetWallpaper {
                    x: 5,
                    y: 5,
                    level: 1,
                    side: 0,
                    pattern: 1,
                }),
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 2,
                issuer: PlayerId(1),
                command: Command::BuyBuild(BuyBuildEdit::PlaceWall {
                    x: 5,
                    y: 5,
                    level: 1,
                    style: 22,
                    pattern: 0,
                }),
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 3,
                issuer: PlayerId(1),
                command: Command::BuyBuild(BuyBuildEdit::PlaceWall {
                    x: 5,
                    y: 5,
                    level: 1,
                    style: 23,
                    pattern: 0,
                }),
            },
        ],
    };
    let a1 = session.apply_batch(&b1).unwrap();
    let r1 = lot.apply_coop_batch(&a1, &mut session).unwrap();
    for (idx, (_, status)) in r1.command_results.iter().enumerate() {
        assert!(
            matches!(status, CoopCommandStatus::Refused(_)),
            "command {idx} should be refused, got {status:?}"
        );
    }

    // 2. Verify post-commit Buy placement validator rejects drifted facing/position/missing.
    let drifted_purchase = BuyPurchase {
        kind: crate::BuyActionKind::Buy,
        object: 40,
        guid: 0x2001,
        position: [160, 320, 1],
        facing: 4, // drifted from requested 2!
        container: None,
        price: 100,
        budget_category: 6,
        placed: true,
        before: None,
        after: None,
    };
    let mut world_check = lot.world().clone();
    assert!(
        verify_committed_buy_placement(
            &mut world_check,
            40,
            &drifted_purchase,
            [160, 320, 1],
            2,
            None,
            "Buy",
        )
        .is_err()
    );
}

#[test]
fn coop_refuses_buy_and_build_mode_during_active_fire() {
    let (program, catalog, mut world) = run_expr_world();
    for obj in world.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    world.fires.push(777);
    let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    let mut session = two_player_session(Some(10), Some(20));
    lot.attach_coop_context(
        CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
    )
    .expect("attach");

    let batch = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![
            StampedCommand {
                tick: Tick(1),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetMode {
                    mode: PlayerMode::Buy,
                },
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 1,
                issuer: PlayerId(2),
                command: Command::SetMode {
                    mode: PlayerMode::Build,
                },
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 2,
                issuer: PlayerId(1),
                command: Command::BuyBuild(BuyBuildEdit::SellObject { object_id: 10 }),
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 3,
                issuer: PlayerId(1),
                command: Command::SetMode {
                    mode: PlayerMode::Live,
                },
            },
        ],
    };
    let applied = session.apply_batch(&batch).expect("apply batch");
    let report = lot
        .apply_coop_batch(&applied, &mut session)
        .expect("step batch");
    assert!(matches!(
        report.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert!(matches!(
        report.command_results[1].1,
        CoopCommandStatus::Refused(_)
    ));
    assert!(matches!(
        report.command_results[2].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(report.command_results[3].1, CoopCommandStatus::Applied);
    assert_eq!(lot.mode(), PanelMode::Live);
    assert_eq!(session.players[&PlayerId(1)].mode, PlayerMode::Live);
    assert_eq!(session.players[&PlayerId(2)].mode, PlayerMode::Live);

    // Once fires clear, entering Buy mode succeeds immediately.
    lot.world.fires.clear();
    let batch2 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(2),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SetMode {
                mode: PlayerMode::Buy,
            },
        }],
    };
    let applied2 = session.apply_batch(&batch2).expect("apply batch 2");
    let report2 = lot
        .apply_coop_batch(&applied2, &mut session)
        .expect("step batch 2");
    assert_eq!(report2.command_results[0].1, CoopCommandStatus::Applied);
    assert_eq!(lot.mode(), PanelMode::Buy);
    assert_eq!(session.players[&PlayerId(1)].mode, PlayerMode::Buy);
}

#[test]
fn coop_emergency_clears_stale_build_pause_on_attach_restore_and_public_lot_api() {
    let (program, catalog, mut world) = run_expr_world();
    for obj in world.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    world.fires.push(777);

    // Public `Lot` API refuses Buy/Build mode and Build commits during an
    // active emergency while still allowing `PanelMode::Live`.
    let mut plain_lot = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::parse("none").unwrap(),
    );
    assert!(matches!(
        plain_lot.set_mode(PanelMode::Buy),
        Err(OrderError::Refused(_))
    ));
    assert!(matches!(
        plain_lot.set_mode(PanelMode::Build),
        Err(OrderError::Refused(_))
    ));
    assert!(matches!(
        plain_lot.build_commit_wall(&crate::WallPlan {
            level: 0,
            wall_changes: Vec::new(),
            floor_changes: Vec::new(),
            net_cost: 0,
            valid: true,
            affordable: true,
            removed_objects: Vec::new(),
            view_rotation: 0,
            sold_segments: Vec::new(),
        }),
        Err(OrderError::Refused(_))
    ));
    assert!(plain_lot.set_mode(PanelMode::Live).is_ok());

    // Existing Buy/Build cursor mutation methods must also refuse while an
    // emergency is active (so a cursor created before a fire cannot mutate
    // the lot while the fire is burning).
    let mut buy_cursor = crate::BuyCursor {
        cursor: 100,
        held: 40,
        guid: 0x2001,
        price: 0,
        budget_category: 6,
        facing_offset: 0,
        keep_buying: false,
        valid: true,
        position: [160, 320, 1],
        container: None,
        origin: None,
        placed_via_override: false,
        token: 1,
    };
    assert!(matches!(
        plain_lot.buy_move(&mut buy_cursor, [176, 320], 1),
        Err(OrderError::Refused(_))
    ));
    assert!(matches!(
        plain_lot.buy_turn(&mut buy_cursor, 1),
        Err(OrderError::Refused(_))
    ));
    assert!(matches!(
        plain_lot.buy_rotate(&mut buy_cursor, 2),
        Err(OrderError::Refused(_))
    ));
    assert!(matches!(
        plain_lot.buy_hide(&mut buy_cursor),
        Err(OrderError::Refused(_))
    ));
    assert!(matches!(
        plain_lot.buy_recheck(&mut buy_cursor, 1),
        Err(OrderError::Refused(_))
    ));
    assert!(matches!(
        plain_lot.buy_put_if_fits(&mut buy_cursor, 1),
        Err(OrderError::Refused(_))
    ));
    let mut wall_cursor = crate::WallCursor {
        id: 101,
        mode: 0,
        facing: 0,
        position: [160, 320, 1],
        token: 1,
    };
    assert!(matches!(
        plain_lot.build_cursor_move(&mut wall_cursor, [176, 320, 1], None, None),
        Err(OrderError::Refused(_))
    ));
    assert!(matches!(
        plain_lot.build_cursor_hide(&mut wall_cursor),
        Err(OrderError::Refused(_))
    ));

    // `clear_load_emergencies()` must refuse to clear emergencies on an
    // occupied lot (or any lot after boot ticks have elapsed).
    assert!(
        !plain_lot.clear_load_emergencies(),
        "occupied residential lot must not clear active fire registry"
    );
    assert!(plain_lot.has_active_emergency());
    assert!(matches!(
        plain_lot.set_mode(PanelMode::Build),
        Err(OrderError::Refused(_))
    ));

    // Attaching a session where a player is already in `PlayerMode::Build`
    // over an active fire must deterministically clear Build mode back to
    // Live so an empty lockstep batch advances instead of staying paused.
    let mut lot = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::parse("none").unwrap(),
    );
    let mut session = two_player_session(Some(10), Some(20));
    session.players.get_mut(&PlayerId(1)).unwrap().mode = PlayerMode::Build;
    lot.attach_coop_context(
        CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
    )
    .expect("attach");
    assert_eq!(lot.mode(), PanelMode::Live);

    let empty_b1 = TickBatch {
        epoch: session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let a1 = session.apply_batch(&empty_b1).expect("apply empty batch 1");
    let r1 = lot
        .apply_coop_batch(&a1, &mut session)
        .expect("step empty batch 1");
    assert!(
        r1.stepped,
        "empty batch must step once emergency clears Build pause"
    );
    assert_eq!(lot.mode(), PanelMode::Live);
    assert_eq!(session.players[&PlayerId(1)].mode, PlayerMode::Live);
    assert!(!session.is_paused());

    // Restoring a verified snapshot carrying an active fire alongside a
    // stale Build session mode must NOT mutate state after fingerprint
    // verification (keeping host and peer fingerprints identical), and the
    // next empty lockstep batch must drop Build -> Live and step on both.
    let mut build_world = world.clone();
    build_world.globals[19] = 1; // saved in Build mode with active fire
    let raw_saved = plain_lot
        .save()
        .unwrap()
        .with_world(build_world.clone())
        .encode();
    let mut host_session = two_player_session(Some(10), Some(20));
    host_session.players.get_mut(&PlayerId(1)).unwrap().mode = PlayerMode::Build;
    let mut host_lot = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        build_world,
        Frames::parse("none").unwrap(),
    );
    host_lot
        .restore_coop_snapshot(&raw_saved, host_session.clone())
        .expect("restore host snapshot");
    host_lot.coop.as_mut().unwrap().frames = Frames::parse("none").unwrap();
    let host_snap = host_lot
        .coop_snapshot_bytes()
        .expect("encode host co-op snapshot");
    let host_fp = host_lot.coop_state_fingerprint(&host_session);

    let mut peer_session = host_session.clone();
    let mut peer_lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    peer_lot
        .restore_coop_snapshot_verified(&host_snap, peer_session.clone(), host_fp)
        .expect("verified restore preserves exact host fingerprint");
    assert_eq!(
        peer_lot.coop_state_fingerprint(&peer_session),
        host_fp,
        "verified restore must keep host and peer fingerprints identical"
    );

    let empty_b2 = TickBatch {
        epoch: host_session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let a2_h = host_session
        .apply_batch(&empty_b2)
        .expect("apply empty batch 2 on host");
    let a2_p = peer_session
        .apply_batch(&empty_b2)
        .expect("apply empty batch 2 on peer");
    let r2_h = host_lot
        .apply_coop_batch(&a2_h, &mut host_session)
        .expect("step empty batch 2 on host");
    let r2_p = peer_lot
        .apply_coop_batch(&a2_p, &mut peer_session)
        .expect("step empty batch 2 on peer");
    assert!(r2_h.stepped);
    assert!(r2_p.stepped);
    assert_eq!(host_lot.mode(), PanelMode::Live);
    assert_eq!(peer_lot.mode(), PanelMode::Live);
    assert_eq!(host_session.players[&PlayerId(1)].mode, PlayerMode::Live);
    assert_eq!(peer_session.players[&PlayerId(1)].mode, PlayerMode::Live);
    assert_eq!(
        host_lot.coop_state_fingerprint(&host_session),
        peer_lot.coop_state_fingerprint(&peer_session),
        "host and peer must stay in lockstep after emergency clears Build"
    );
}

#[test]
fn out_of_bounds_buy_build_edits_are_refused_deterministically() {
    let make_lot = || {
        let (mut program, catalog, mut world) = run_expr_world();
        let lib_data = program.libraries.get_mut(&0).unwrap();
        for chunk in 1..=4 {
            lib_data
                .definitions
                .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
        }
        world.globals[19] = 2; // Live
        for obj in world.objects.values_mut() {
            obj.registry_word = Some(0);
            obj.set_flags(SCHEDULER_READY, false);
        }
        synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap())
    };

    let mut host = make_lot();
    let mut peer = make_lot();
    let mut host_session = two_player_session(Some(10), Some(20));
    host_session.players.get_mut(&PlayerId(1)).unwrap().mode = PlayerMode::Buy;
    host_session.players.get_mut(&PlayerId(2)).unwrap().mode = PlayerMode::Build;
    let mut peer_session = host_session.clone();
    host.attach_coop_context(
        CoopVmContext::new(host_session.clone())
            .with_frames(Frames::parse("none").unwrap())
            .with_play_mode(true),
    )
    .expect("host attach");
    peer.attach_coop_context(
        CoopVmContext::new(peer_session.clone())
            .with_frames(Frames::parse("none").unwrap())
            .with_play_mode(true),
    )
    .expect("peer attach");

    let batch = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: host_session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![
            StampedCommand {
                tick: Tick(1),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::BuyBuild(BuyBuildEdit::BuyObject {
                    guid: 0x2001,
                    position: [-128, 320, 1],
                    facing: 0,
                    container: None,
                }),
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::BuyBuild(BuyBuildEdit::MoveObject {
                    object_id: 40,
                    position: [320, 320, 3],
                    facing: 0,
                    container: None,
                }),
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 2,
                issuer: PlayerId(2),
                command: Command::BuyBuild(BuyBuildEdit::PlaceWall {
                    x: -1,
                    y: 5,
                    level: 1,
                    style: 1,
                    pattern: 0,
                }),
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 3,
                issuer: PlayerId(2),
                command: Command::BuyBuild(BuyBuildEdit::SetFloorTile {
                    x: 5,
                    y: 5,
                    level: 0,
                    pattern: 1,
                }),
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 4,
                issuer: PlayerId(2),
                command: Command::BuyBuild(BuyBuildEdit::SetTerrainHeight {
                    x: 500,
                    y: 500,
                    height: 10,
                }),
            },
        ],
    };
    let a_h = host_session.apply_batch(&batch).expect("host batch");
    let a_p = peer_session.apply_batch(&batch).expect("peer batch");
    let r_h = host
        .apply_coop_batch(&a_h, &mut host_session)
        .expect("host step");
    let r_p = peer
        .apply_coop_batch(&a_p, &mut peer_session)
        .expect("peer step");

    assert_eq!(r_h.command_results.len(), 5);
    for (i, (_, status)) in r_h.command_results.iter().enumerate() {
        assert!(
            matches!(status, CoopCommandStatus::Refused(_)),
            "out-of-bounds edit #{i} must be Refused, got {status:?}"
        );
        assert_eq!(status, &r_p.command_results[i].1);
    }
    assert_eq!(r_h.world_hash, r_p.world_hash);
    assert_eq!(r_h.state_fingerprint, r_p.state_fingerprint);
}
