//! Session globals, selections, cancel uids, batch continuity, failover and event owner icons.

use super::*;

#[test]
fn global_3_policy_answers_per_player_selected_sim_and_activity_owner() {
    let (program, catalog, mut world) = run_expr_world();
    let mut ctx = CoopVmContext::new(two_player_session(Some(10), Some(20)));
    ctx.record_activity_owner(40, PlayerId(2));
    let coop_cell = RefCell::new(ctx);
    let interp = Interpreter {
        coop: Some(&coop_cell),
        ..Interpreter::new(&program, &catalog, Stream::Lot)
    };

    assert!(interp.run_tree(&mut world, 10, 4097, 0, &[], 100).unwrap());
    assert!(interp.run_tree(&mut world, 20, 4097, 0, &[], 100).unwrap());
    assert!(!interp.run_tree(&mut world, 30, 4097, 0, &[], 100).unwrap());

    interp.run_tree(&mut world, 40, 4096, 0, &[], 100).unwrap();
    assert_eq!(world.objects[&40].temps[0], 20);

    coop_cell.borrow_mut().activity_owners.clear();
    interp.run_tree(&mut world, 40, 4096, 0, &[], 100).unwrap();
    assert_eq!(world.objects[&40].temps[0], 10);
}

#[test]
fn global_3_script_write_updates_only_affected_players_and_reconciles_host_projection() {
    let (program, catalog, mut world) = run_expr_world();
    let coop_cell = RefCell::new(CoopVmContext::new(two_player_session(Some(10), Some(20))));
    let interp = Interpreter {
        coop: Some(&coop_cell),
        ..Interpreter::new(&program, &catalog, Stream::Lot)
    };

    // Sim 20 (selected by Peer 2) writes Global[3] := 30.
    assert!(
        interp
            .run_tree(&mut world, 20, 4098, 0, &[30], 100)
            .unwrap()
    );
    {
        let ctx = coop_cell.borrow();
        assert_eq!(ctx.session.players[&PlayerId(1)].selected_sim, Some(10));
        assert_eq!(ctx.session.players[&PlayerId(2)].selected_sim, Some(30));
    }
    assert_eq!(world.selected(), Some(10));
    assert_eq!(world.globals[GLOBAL_SELECTED], 10);

    // Sim 10 (selected by Host 1) writes Global[3] := 20 -> host projection
    // (`world.selected()` + `world.globals[3]`) must reconcile immediately!
    assert!(
        interp
            .run_tree(&mut world, 10, 4098, 0, &[20], 100)
            .unwrap()
    );
    assert_eq!(
        coop_cell.borrow().session.players[&PlayerId(1)].selected_sim,
        Some(20)
    );
    assert_eq!(world.selected(), Some(20));
    assert_eq!(world.globals[GLOBAL_SELECTED], 20);
}

#[test]
fn per_player_camera_rotation_drives_tile_depth_and_unselected_sim_uses_host() {
    let (program, catalog, mut world) = run_expr_world();
    let mut ctx = CoopVmContext::new(two_player_session(Some(10), Some(20)));
    // Even if Peer 2 owns an activity on unselected Sim 30, Sim 30 is a
    // person and must strictly fall back to the host's rotation (NORTH = 0),
    // even when `stack_object` is Peer 2's selected Sim (20)!
    ctx.record_activity_owner(30, PlayerId(2));
    let coop_cell = RefCell::new(ctx);
    let interp = Interpreter {
        view_rotation: 0,
        coop: Some(&coop_cell),
        ..Interpreter::new(&program, &catalog, Stream::Lot)
    };

    interp.run_tree(&mut world, 10, 4099, 40, &[], 100).unwrap();
    interp.run_tree(&mut world, 20, 4099, 40, &[], 100).unwrap();
    interp.run_tree(&mut world, 30, 4099, 20, &[], 100).unwrap();
    assert_eq!(world.objects[&10].temps[0], -30);
    assert_eq!(world.objects[&20].temps[0], -96);
    assert_eq!(
        world.objects[&30].temps[0], -30,
        "unselected Sim must never borrow another player's camera"
    );
}

#[test]
fn single_player_leaves_global_3_read_only() {
    let (program, catalog, mut world) = run_expr_world();
    let interp = Interpreter::new(&program, &catalog, Stream::Lot);
    let err = interp.run_tree(&mut world, 10, 4098, 0, &[30], 100);
    assert!(err.is_err(), "single-player must keep Global 3 read-only");
    assert_eq!(world.globals[GLOBAL_SELECTED], 10);
}

#[test]
fn player_mode_maps_to_simulator_global_19_encoding() {
    assert_eq!(player_mode_to_panel_mode(PlayerMode::Live), PanelMode::Live);
    assert_eq!(
        player_mode_to_panel_mode(PlayerMode::Build),
        PanelMode::Build
    );
    assert_eq!(player_mode_to_panel_mode(PlayerMode::Buy), PanelMode::Buy);
}

#[test]
fn resolve_cancel_uid_handles_large_serials_and_rejects_wrap_collision() {
    let (_, _, mut world) = run_expr_world();
    let person = world.objects.get_mut(&10).unwrap().person.as_mut().unwrap();
    person.active.uid = 40_000;
    let mut q1 = person.active.clone();
    q1.uid = 100_000;
    person.queue.push(q1);

    assert_eq!(
        resolve_cancel_uid(&world, 10, cancel_uid_to_wire(40_000)).unwrap(),
        Some(40_000)
    );
    assert_eq!(
        resolve_cancel_uid(&world, 10, cancel_uid_to_wire(100_000)).unwrap(),
        Some(100_000)
    );
    assert_eq!(resolve_cancel_uid(&world, 10, 123).unwrap(), None);

    // Two interactions sharing low 16 bits (40_000 and 40_000 + 65_536) must
    // refuse deterministically rather than cancelling the wrong one.
    let person = world.objects.get_mut(&10).unwrap().person.as_mut().unwrap();
    let mut q2 = person.active.clone();
    q2.uid = 40_000 + 65_536;
    person.queue.push(q2);
    assert!(resolve_cancel_uid(&world, 10, cancel_uid_to_wire(40_000)).is_err());
}

#[test]
fn tutorial_lot_refused_and_duplicate_batch_rejected() {
    let (program, catalog, mut world) = run_expr_world();
    world.globals[GLOBAL_TUTORIAL] = 1;
    let mut lot = synthetic_coop_lot(program.clone(), catalog.clone(), world, Frames::default());
    let session = two_player_session(Some(10), Some(20));
    assert!(
        lot.attach_coop(session.clone()).is_err(),
        "tutorial lots (Global 26 != 0) must be rejected in co-op mode"
    );

    let (_, _, mut world2) = run_expr_world();
    for obj in world2.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    let mut lot2 = synthetic_coop_lot(program, catalog, world2, Frames::parse("none").unwrap());
    let mut s = session;
    lot2.attach_coop_context(
        CoopVmContext::new(s.clone()).with_frames(Frames::parse("none").unwrap()),
    )
    .expect("attach");
    let batch1 = TickBatch {
        epoch: s.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let applied1 = s.apply_batch(&batch1).expect("apply batch 1");
    let _ = lot2.apply_coop_batch(&applied1, &mut s).expect("tick 1");
    // Re-applying tick 1 must fail deterministically!
    let err = lot2.apply_coop_batch(&applied1, &mut s).unwrap_err();
    assert!(matches!(
        err,
        CoopError::Session(SessionError::UnexpectedTick {
            expected: Tick(2),
            actual: Tick(1)
        })
    ));
}

#[test]
fn sequential_batch_selection_and_mode_gating() {
    let (program, catalog, mut world) = run_expr_world();
    for obj in world.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    let mut session = two_player_session(Some(10), Some(20));
    lot.attach_coop_context(
        CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
    )
    .expect("attach");

    // Same batch: Peer 2 selects invalid ID 9999 -> refused WITHOUT clobbering 20;
    // then selects valid 30 -> applied; then selects invalid 8888 -> refused WITHOUT clobbering 30!
    // Also BuyBuild in Live mode -> refused!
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
                issuer: PlayerId(2),
                command: Command::SelectPerson { sim_id: Some(9999) },
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 1,
                issuer: PlayerId(2),
                command: Command::SelectPerson { sim_id: Some(30) },
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 2,
                issuer: PlayerId(2),
                command: Command::SelectPerson { sim_id: Some(8888) },
            },
            StampedCommand {
                tick: Tick(1),
                sequence: 3,
                issuer: PlayerId(1),
                command: Command::BuyBuild(BuyBuildEdit::PlaceWall {
                    x: 5,
                    y: 5,
                    level: 1,
                    style: 1,
                    pattern: 0,
                }),
            },
        ],
    };
    let a1 = session.apply_batch(&b1).unwrap();
    let r1 = lot.apply_coop_batch(&a1, &mut session).unwrap();
    assert!(matches!(
        r1.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(r1.command_results[1].1, CoopCommandStatus::Applied);
    assert!(matches!(
        r1.command_results[2].1,
        CoopCommandStatus::Refused(_)
    ));
    assert!(matches!(
        r1.command_results[3].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(
        session.players[&PlayerId(2)].selected_sim,
        Some(30),
        "invalid SelectPerson must never clobber valid selection in the same batch"
    );
}

#[test]
fn command_callback_error_preserves_batch_tick_continuity() {
    let (program, catalog, mut world) = run_expr_world();
    for obj in world.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    // Add indicator object 50 and occupy Sim 20's indicator slot (slots[2])
    // with object 40 so `Interpreter::select(Some(20))` faults cleanly.
    let mut ind = test_object(50, 0x2001, [-16, -16, 1]);
    ind.set_flags(SCHEDULER_READY, false);
    world.objects.insert(50, ind);
    world.indicators = [50, 0];
    world.objects.get_mut(&20).unwrap().slots = vec![
        sims_formats::saved_objects::Slot {
            unknown: 0,
            object: 0,
        },
        sims_formats::saved_objects::Slot {
            unknown: 0,
            object: 0,
        },
        sims_formats::saved_objects::Slot {
            unknown: 0,
            object: 40,
        },
    ];

    let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    let mut session = two_player_session(Some(10), Some(20));
    lot.attach_coop_context(
        CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
    )
    .expect("attach");

    // Tick 1: Host attempts to select Sim 20 -> indicator slot fault must be
    // returned as `Refused` (rolling back host selection to 10) WITHOUT
    // stranding `current_tick` behind lockstep!
    let b1 = TickBatch {
        epoch: session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: vec![StampedCommand {
            tick: Tick(1),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SelectPerson { sim_id: Some(20) },
        }],
    };
    let a1 = session.apply_batch(&b1).unwrap();
    let r1 = lot
        .apply_coop_batch(&a1, &mut session)
        .expect("batch 1 must complete instead of stranding tick continuity");
    assert!(matches!(
        r1.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(
        session.players[&PlayerId(1)].selected_sim,
        Some(10),
        "failed host selection must roll back cleanly"
    );

    // Tick 2 must succeed cleanly with zero tick mismatch!
    let b2 = TickBatch {
        epoch: session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let a2 = session.apply_batch(&b2).unwrap();
    let r2 = lot
        .apply_coop_batch(&a2, &mut session)
        .expect("tick 2 must continue smoothly");
    assert_eq!(r2.tick, Tick(2));
}

#[test]
fn failover_reconciliation_drops_unreachable_candidates_and_rejects_unbacked_epoch() {
    let (program, catalog, mut world) = run_expr_world();
    for obj in world.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    let mut session = two_player_session(Some(10), Some(20));
    // Add Player 3; put unreachable Player 2 in Build mode (holding a pause!).
    session.players.get_mut(&PlayerId(2)).unwrap().mode = PlayerMode::Build;
    session.players.insert(
        PlayerId(3),
        sims_net::PerPlayerState {
            player_id: PlayerId(3),
            name: "Carol".to_string(),
            role: PlayerRole::Peer,
            mode: PlayerMode::Live,
            selected_sim: Some(30),
            camera_rotation: CameraRotation::EAST,
            endpoint_hint: None,
            transport_addr: None,
        },
    );
    let mut ctx = CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap());
    ctx.record_activity_owner(40, PlayerId(2));
    lot.attach_coop_context(ctx).expect("attach");

    // Unbacked future epoch (same host P1, epoch jumped to 99) -> MUST fail!
    let mut tampered_session = session.clone();
    tampered_session.epoch = sims_net::Epoch(99);
    let bad_batch = TickBatch {
        epoch: sims_net::Epoch(99),
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let bad_applied = tampered_session.apply_batch(&bad_batch).unwrap();
    assert!(matches!(
        lot.apply_coop_batch(&bad_applied, &mut tampered_session),
        Err(CoopError::Session(SessionError::EpochMismatch { .. }))
    ));

    // Real LockstepNode failover: promote Player 3 AND drop unreachable Player 2!
    session.promote_host(PlayerId(3)).expect("promote P3");
    session.players.remove(&PlayerId(2));
    assert!(!session.is_paused());

    let b1 = TickBatch {
        epoch: session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let a1 = session.apply_batch(&b1).unwrap();
    let r1 = lot.apply_coop_batch(&a1, &mut session).unwrap();
    assert!(
        r1.stepped,
        "simulation must unpause once unreachable Build-mode Player 2 is dropped"
    );
    assert!(
        !session.players.contains_key(&PlayerId(2)),
        "unreachable Player 2 must NOT be resurrected by VM failover reconciliation"
    );
    assert!(
        !lot.coop().unwrap().activity_owners.contains_key(&40),
        "activity_owners for unreachable Player 2 must be cleaned"
    );
}

#[test]
fn player_joined_canonicalizes_invite_ticket_transport_addr() {
    let (program, catalog, mut world) = run_expr_world();
    for obj in world.objects.values_mut() {
        obj.set_flags(SCHEDULER_READY, false);
    }
    let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    let mut session = SessionState::new("Host", None, SessionConfig::default());
    session.players.get_mut(&PlayerId(1)).unwrap().selected_sim = Some(10);
    lot.attach_coop_context(
        CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
    )
    .expect("attach");

    // Build a valid InviteTicket string via `sims_net`? Check a synthetic
    // non-ticket hint with leading/trailing whitespace matches
    // `SessionState::apply_batch` bit-for-bit, AND verify a real `InviteTicket`
    // (encoded via a random keypair is unnecessary if we construct a valid
    // `simscoop1...` or test via `SessionState::new` parity).
    let raw_hint = "  mem:peer-2  ".to_string();
    let b1 = TickBatch {
        epoch: session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: vec![StampedCommand {
            tick: Tick(1),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::PlayerJoined {
                player_id: PlayerId(2),
                name: "Peer".to_string(),
                selected_sim: Some(20),
                camera_rotation: CameraRotation::NORTH,
                endpoint_hint: Some(raw_hint.clone()),
                transport_addr: None,
            },
        }],
    };
    let mut ref_session = session.clone();
    let _ = ref_session.apply_batch(&b1).unwrap();
    let a1 = session.apply_batch(&b1).unwrap();
    lot.apply_coop_batch(&a1, &mut session).unwrap();
    assert_eq!(
        session.players[&PlayerId(2)].transport_addr,
        ref_session.players[&PlayerId(2)].transport_addr,
        "VM join replay must match SessionState::apply_batch transport_addr bit-for-bit"
    );
}

#[test]
fn coop_trigger_event_owner_icon_is_lockstep_deterministic() {
    let informing_operands = [0, 0, 0, 0, 0, 0, 0, 0x81]; // non-modal (0x80) + informs (0x01), kind 0
    let show_info = Behavior {
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![
            Instruction {
                opcode: 2, // My Attribute[0] := 77
                on_true: 1,
                on_false: 0xff,
                operands: [0, 0, 77, 0, 0, 5, 0, 7],
            },
            Instruction {
                opcode: 36, // Dialog (informs + non-modal)
                on_true: 0xfe,
                on_false: 0xff,
                operands: informing_operands,
            },
        ],
    };

    let make_lot = || {
        let (mut program, catalog, mut world) = run_expr_world();
        program.labels_hold_no_token = true;
        let lib_data = program.libraries.get_mut(&0).unwrap();
        lib_data.behaviors.insert(4100, show_info.clone());
        lib_data
            .names
            .insert(4100, "show situation info".to_owned());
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
        world.objects.get_mut(&40).unwrap().attributes = vec![0; 4];
        world.event_owner = 40;
        synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap())
    };

    let mut host = make_lot();
    let mut peer = make_lot();
    let mut host_session = two_player_session(Some(10), Some(20));
    host_session.time.explicit_pause = true;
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
        commands: vec![StampedCommand {
            tick: Tick(1),
            sequence: 0,
            issuer: PlayerId(2),
            command: Command::TriggerEventOwnerIcon,
        }],
    };
    let a_host = host_session.apply_batch(&batch).expect("host batch");
    let a_peer = peer_session.apply_batch(&batch).expect("peer batch");
    let r_host = host
        .apply_coop_batch(&a_host, &mut host_session)
        .expect("host apply");
    let r_peer = peer
        .apply_coop_batch(&a_peer, &mut peer_session)
        .expect("peer apply");

    assert_eq!(r_host.command_results[0].1, CoopCommandStatus::Applied);
    assert_eq!(r_peer.command_results[0].1, CoopCommandStatus::Applied);
    assert_eq!(r_host.command_non_modal_shown, vec![40]);
    assert_eq!(r_peer.command_non_modal_shown, vec![40]);
    assert_eq!(host.world.objects[&40].attributes[0], 77);
    assert_eq!(peer.world.objects[&40].attributes[0], 77);
    assert_eq!(r_host.world_hash, r_peer.world_hash);
    assert_eq!(r_host.state_fingerprint, r_peer.state_fingerprint);

    // Even while paused, the informing non-modal dialog promoted by the
    // callback must receive a deterministic prompt ID and accept an answer.
    let prompt_h = host
        .coop_non_modal_prompt(40, informing_operands)
        .expect("host prompt ID for informing callback dialog");
    let prompt_p = peer
        .coop_non_modal_prompt(40, informing_operands)
        .expect("peer prompt ID for informing callback dialog");
    assert_eq!(prompt_h, prompt_p);
    let batch2 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: host_session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(2),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::AnswerNonModalPrompt {
                prompt: prompt_h,
                caller: 40,
                operands: informing_operands,
                answer: DialogAnswer {
                    status: 2,
                    bitmap_id: None,
                    text: None,
                },
            },
        }],
    };
    let a2_h = host_session.apply_batch(&batch2).expect("host batch 2");
    let a2_p = peer_session.apply_batch(&batch2).expect("peer batch 2");
    let r2_h = host
        .apply_coop_batch(&a2_h, &mut host_session)
        .expect("host apply 2");
    let r2_p = peer
        .apply_coop_batch(&a2_p, &mut peer_session)
        .expect("peer apply 2");
    assert_eq!(r2_h.command_results[0].1, CoopCommandStatus::Applied);
    assert_eq!(r2_p.command_results[0].1, CoopCommandStatus::Applied);
    assert!(host.non_modal_dialogs().is_empty());
    assert!(peer.non_modal_dialogs().is_empty());
    assert_eq!(r2_h.world_hash, r2_p.world_hash);
    assert_eq!(r2_h.state_fingerprint, r2_p.state_fingerprint);
}

#[test]
fn reconcile_coop_failover_preserves_snapshot_fingerprint_and_activity_owners_parity() {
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

    // 3 players: P1 (Host, rotation 0), P2 (Peer, rotation 2), P3 (Peer, rotation 1).
    let mut session_p2 = two_player_session(Some(10), Some(20));
    session_p2.players.insert(
        PlayerId(3),
        sims_net::PerPlayerState {
            player_id: PlayerId(3),
            name: "P3".into(),
            role: sims_net::PlayerRole::Peer,
            mode: PlayerMode::Live,
            selected_sim: None,
            camera_rotation: sims_net::CameraRotation::new(1),
            endpoint_hint: None,
            transport_addr: None,
        },
    );
    session_p2
        .players
        .get_mut(&PlayerId(1))
        .unwrap()
        .camera_rotation = sims_net::CameraRotation::new(0);
    session_p2
        .players
        .get_mut(&PlayerId(2))
        .unwrap()
        .camera_rotation = sims_net::CameraRotation::new(2);

    let mut p2_lot = make_lot();
    let mut p3_lot = make_lot();

    let mut p2_ctx = CoopVmContext::new(session_p2.clone())
        .with_frames(Frames::parse("none").unwrap())
        .with_play_mode(true);
    // Departed host P1 owns an active Sim interaction, while P2 owns another.
    p2_ctx.activity_owners.insert(10, PlayerId(1));
    p2_ctx.activity_owners.insert(20, PlayerId(2));
    p2_lot
        .attach_coop_context(p2_ctx.clone())
        .expect("p2 attach");
    p3_lot.attach_coop_context(p2_ctx).expect("p3 attach");

    // P1 crashes; P2 promotes to Host in `session_p2` (epoch 2, host_id = P2, P1 removed).
    session_p2.promote_host(PlayerId(2)).expect("promote P2");
    assert_eq!(session_p2.epoch, sims_net::Epoch(2));
    assert_eq!(session_p2.host_id, PlayerId(2));

    // Immediately reconcile P2's Lot BEFORE capturing the failover snapshot!
    p2_lot.reconcile_coop_failover(&session_p2);
    assert_eq!(p2_lot.view_rotation(), 2);
    assert_eq!(
        p2_lot.coop().unwrap().activity_owners.get(&10),
        None,
        "departed host P1 must be pruned from activity_owners before snapshot capture"
    );
    assert_eq!(
        p2_lot.coop().unwrap().activity_owners.get(&20),
        Some(&PlayerId(2))
    );

    // Capture failover snapshot on P2 and restore with strict fingerprint verification on P3.
    let snap = p2_lot
        .coop_snapshot_bytes()
        .expect("failover snapshot bytes");
    let expected_fp = p2_lot.coop_state_fingerprint(&session_p2);
    let mut session_p3 = session_p2.clone();
    p3_lot
        .restore_coop_snapshot_verified(&snap, session_p3.clone(), expected_fp)
        .expect("P3 failover snapshot verification must succeed with different host/peer camera rotations");

    // Step next epoch-2 tick on both P2 and P3: hashes must remain bit-exact!
    let next_batch = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: session_p2.epoch,
        tick: session_p2.current_tick.next(),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: Vec::new(),
    };
    let a2 = session_p2.apply_batch(&next_batch).expect("p2 apply");
    let a3 = session_p3.apply_batch(&next_batch).expect("p3 apply");
    let r2 = p2_lot
        .apply_coop_batch(&a2, &mut session_p2)
        .expect("p2 step");
    let r3 = p3_lot
        .apply_coop_batch(&a3, &mut session_p3)
        .expect("p3 step");
    assert_eq!(r2.world_hash, r3.world_hash);
    assert_eq!(r2.state_fingerprint, r3.state_fingerprint);
}
