//! A suspended fire dialog refusing Build until it is answered.

use super::*;

#[test]
fn coop_suspended_fire_dialog_refuses_build_and_advances_after_answer() {
    use sims_sim::Dialog;

    let build_fire_dialog_lot = || {
        let (mut program, catalog, mut world) = run_expr_world();
        // Tree 4100: `Generic Sims Call 10` (register fire on self) then
        // `Sleep` so object 40 registers an emergency in the same tick a
        // blocking Yes/No dialog opens.
        let lib_data = program.libraries.get_mut(&0).unwrap();
        lib_data.behaviors.insert(
            4100,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 0,
                revision: 0,
                instructions: vec![
                    Instruction {
                        opcode: 1,
                        on_true: 1,
                        on_false: 1,
                        operands: [10, 0, 0, 0, 0, 0, 0, 0],
                    },
                    Instruction {
                        opcode: 0,
                        on_true: 1,
                        on_false: 1,
                        operands: [0; 8],
                    },
                ],
            },
        );
        for chunk in 1..=4 {
            lib_data
                .definitions
                .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.registry_word = Some(0);
            obj.set_flags(SCHEDULER_READY, false);
        }
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            obj40.stack.push(Frame {
                tree: 4100,
                node: 0,
                stack_object: 40,
                parameters: [5].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }
        // Pending modal Yes/No dialog on object 40 in the same tick.
        world.dialogs.records.push(Dialog {
            caller: 40,
            operands: [0, 0, 0, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let mut session = two_player_session(Some(10), Some(20));
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");
        let b1 = TickBatch {
            epoch: session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let a1 = session.apply_batch(&b1).expect("apply tick 1");
        let r1 = lot
            .apply_coop_batch(&a1, &mut session)
            .expect("step tick 1");
        assert!(!r1.stepped);
        let (dlg_id, _) = r1.opened_dialog.expect("blocking dialog opens");
        assert!(
            lot.world().fires.is_empty(),
            "rolled-back world should not yet contain the fire"
        );
        assert!(
            lot.has_active_emergency(),
            "suspended asking tick must report active emergency"
        );
        // Even on an unoccupied unzoned destination lot (family 0, lot 21)
        // with `ticks == 0`, `clear_load_emergencies()` must refuse while
        // a suspended dialog tick holds an active emergency.
        {
            let saved_g9 = lot.world.globals[9];
            let saved_g10 = lot.world.globals[10];
            lot.world.globals[9] = 0;
            lot.world.globals[10] = 21;
            assert!(
                !lot.clear_load_emergencies(),
                "clear_load_emergencies must not erase an emergency from a suspended first tick"
            );
            assert!(lot.has_active_emergency());
            lot.world.globals[9] = saved_g9;
            lot.world.globals[10] = saved_g10;
        }
        assert!(matches!(
            lot.set_mode(PanelMode::Build),
            Err(OrderError::Asking | OrderError::Refused(_))
        ));
        (lot, session, dlg_id)
    };

    // Case 1 & 2: `SetMode(Build)` before or after `AnswerBlockingDialog`
    // in the same tick batch.
    for build_before_answer in [true, false] {
        let (mut lot, mut session, dlg_id) = build_fire_dialog_lot();
        let build_cmd = Command::SetMode {
            mode: PlayerMode::Build,
        };
        let answer_cmd = Command::AnswerBlockingDialog {
            dialog_id: dlg_id,
            answer: sims_net::DialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        };
        let commands = if build_before_answer {
            vec![
                StampedCommand {
                    tick: Tick(2),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: build_cmd,
                },
                StampedCommand {
                    tick: Tick(2),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: answer_cmd,
                },
            ]
        } else {
            vec![
                StampedCommand {
                    tick: Tick(2),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: answer_cmd,
                },
                StampedCommand {
                    tick: Tick(2),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: build_cmd,
                },
            ]
        };
        let b2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands,
        };
        let a2 = session.apply_batch(&b2).expect("apply tick 2");
        let r2 = lot
            .apply_coop_batch(&a2, &mut session)
            .expect("step tick 2");
        let build_idx = if build_before_answer { 0 } else { 1 };
        let answer_idx = if build_before_answer { 1 } else { 0 };
        assert!(
            matches!(
                r2.command_results[build_idx].1,
                CoopCommandStatus::Refused(_)
            ),
            "SetMode(Build) must be refused during suspended fire tick (build_before_answer={build_before_answer})"
        );
        assert!(
            matches!(
                r2.command_results[answer_idx].1,
                CoopCommandStatus::DialogAnswered { .. }
            ),
            "AnswerBlockingDialog must succeed (build_before_answer={build_before_answer})"
        );
        assert!(
            r2.stepped,
            "tick must advance once dialog is answered (build_before_answer={build_before_answer})"
        );
        assert_eq!(lot.mode(), PanelMode::Live);
        assert_eq!(session.players[&PlayerId(1)].mode, PlayerMode::Live);
        assert!(!session.is_paused());
        assert!(
            lot.world().fires.contains(&40),
            "replayed fire registration must commit into world.fires"
        );
    }

    // Case 3: `SetPaused(true)` + `AnswerBlockingDialog` defers replay to a
    // later tick; `SetMode(Build)` sent while paused waiting to replay must
    // be ignored so unpausing still replays and commits the fire.
    let (mut lot, mut session, dlg_id) = build_fire_dialog_lot();
    let b2 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![
            StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: true },
            },
            StampedCommand {
                tick: Tick(2),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: dlg_id,
                    answer: sims_net::DialogAnswer {
                        status: 2,
                        bitmap_id: None,
                        text: None,
                    },
                },
            },
        ],
    };
    let a2 = session.apply_batch(&b2).expect("apply tick 2");
    let r2 = lot
        .apply_coop_batch(&a2, &mut session)
        .expect("step tick 2");
    assert!(!r2.stepped, "explicit pause defers replay");
    assert!(matches!(
        r2.command_results[1].1,
        CoopCommandStatus::DialogAnswered { .. }
    ));
    assert!(
        lot.has_active_emergency(),
        "answered fire tick must keep emergency active until replay commits"
    );

    // Restoring a co-op snapshot taken while paused after answering the
    // fire dialog must reconstruct `answered_emergency` on the peer so
    // both host and peer report `has_active_emergency() == true`, keep
    // identical fingerprints, and both return `Refused(_)` for Build.
    let host_snap = lot.coop_snapshot_bytes().expect("paused answered snap");
    let host_fp = lot.coop_state_fingerprint(&session);
    let (mut peer_lot, _, _) = build_fire_dialog_lot();
    let mut peer_session = session.clone();
    peer_lot
        .restore_coop_snapshot_verified(&host_snap, peer_session.clone(), host_fp)
        .expect("verified restore of paused answered fire tick");
    assert!(
        peer_lot.has_active_emergency(),
        "restored peer must preserve emergency lock before replay"
    );
    assert_eq!(
        peer_lot.coop_state_fingerprint(&peer_session),
        host_fp,
        "restored peer fingerprint must match host"
    );

    let b3 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: session.epoch,
        tick: Tick(3),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(3),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SetMode {
                mode: PlayerMode::Build,
            },
        }],
    };
    let a3 = session.apply_batch(&b3).expect("apply tick 3");
    let a3_p = peer_session.apply_batch(&b3).expect("apply tick 3 on peer");
    let r3 = lot
        .apply_coop_batch(&a3, &mut session)
        .expect("step tick 3");
    let r3_p = peer_lot
        .apply_coop_batch(&a3_p, &mut peer_session)
        .expect("step tick 3 on peer");
    assert!(matches!(
        r3.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert!(matches!(
        r3_p.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(session.players[&PlayerId(1)].mode, PlayerMode::Live);
    assert_eq!(peer_session.players[&PlayerId(1)].mode, PlayerMode::Live);
    assert_eq!(
        lot.coop_state_fingerprint(&session),
        peer_lot.coop_state_fingerprint(&peer_session)
    );

    let b4 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: session.epoch,
        tick: Tick(4),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(4),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SetPaused { paused: false },
        }],
    };
    let a4 = session.apply_batch(&b4).expect("apply tick 4");
    let a4_p = peer_session.apply_batch(&b4).expect("apply tick 4 on peer");
    let r4 = lot
        .apply_coop_batch(&a4, &mut session)
        .expect("step tick 4");
    let r4_p = peer_lot
        .apply_coop_batch(&a4_p, &mut peer_session)
        .expect("step tick 4 on peer");
    assert!(r4.stepped, "unpausing must replay the answered fire tick");
    assert!(r4_p.stepped, "unpausing must replay on peer");
    assert_eq!(lot.mode(), PanelMode::Live);
    assert_eq!(peer_lot.mode(), PanelMode::Live);
    assert!(lot.world().fires.contains(&40));
    assert!(peer_lot.world().fires.contains(&40));
    assert_eq!(
        lot.coop_state_fingerprint(&session),
        peer_lot.coop_state_fingerprint(&peer_session)
    );

    // Case 4 (Round 6): script registers a fire (GSC 10), opens an inline
    // special panel (Dialog kind 12), then UNREGISTERS the fire
    // (GSC 11) before sleeping. After pausing and answering the panel, a
    // restored peer must probe the prompt state (BEFORE GSC 11 runs) so
    // both host and peer report `has_active_emergency() == true`, keep
    // matching fingerprints, and both return `Refused(_)` for Build until
    // unpausing replays GSC 11 and clears the fire.
    let build_special_panel_fire_clear_lot = || {
        let (mut program, catalog, mut world) = run_expr_world();
        let lib_data = program.libraries.get_mut(&0).unwrap();
        lib_data.behaviors.insert(
            4101,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 0,
                revision: 0,
                instructions: vec![
                    // 0: GSC 10 (register fire on self)
                    Instruction {
                        opcode: 1,
                        on_true: 1,
                        on_false: 1,
                        operands: [10, 0, 0, 0, 0, 0, 0, 0],
                    },
                    // 1: Dialog kind 12 (inline special panel)
                    Instruction {
                        opcode: 36,
                        on_true: 2,
                        on_false: 2,
                        operands: [0, 0, 0, 0, 0, 12, 0, 0],
                    },
                    // 2: GSC 11 (unregister fire on self)
                    Instruction {
                        opcode: 1,
                        on_true: 3,
                        on_false: 3,
                        operands: [11, 0, 0, 0, 0, 0, 0, 0],
                    },
                    // 3: Sleep
                    Instruction {
                        opcode: 0,
                        on_true: 3,
                        on_false: 3,
                        operands: [0; 8],
                    },
                ],
            },
        );
        for chunk in 1..=4 {
            lib_data
                .definitions
                .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.registry_word = Some(0);
            obj.set_flags(SCHEDULER_READY, false);
        }
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            obj40.stack.push(Frame {
                tree: 4101,
                node: 0,
                stack_object: 40,
                parameters: [5].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let session = two_player_session(Some(10), Some(20));
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");
        (lot, session)
    };
    let (mut sp_host, mut sp_session) = build_special_panel_fire_clear_lot();
    let (mut sp_peer, _) = build_special_panel_fire_clear_lot();
    let sp_b1 = TickBatch {
        epoch: sp_session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let sp_a1 = sp_session.apply_batch(&sp_b1).expect("sp tick 1");
    let sp_r1 = sp_host
        .apply_coop_batch(&sp_a1, &mut sp_session)
        .expect("sp step 1");
    let (sp_dlg_id, _) = sp_r1
        .opened_special_panel
        .expect("inline special panel opens");
    assert!(sp_host.has_active_emergency());

    let sp_b2 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: sp_session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![
            StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: true },
            },
            StampedCommand {
                tick: Tick(2),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: sp_dlg_id,
                    answer: special_panel_response_to_dialog_answer(
                        &crate::SpecialPanelResponse::Dismissed,
                    ),
                },
            },
        ],
    };
    let sp_a2 = sp_session.apply_batch(&sp_b2).expect("sp tick 2");
    let sp_r2 = sp_host
        .apply_coop_batch(&sp_a2, &mut sp_session)
        .expect("sp step 2");
    assert!(!sp_r2.stepped);
    assert!(sp_host.has_active_emergency());

    let sp_snap = sp_host.coop_snapshot_bytes().expect("sp paused snap");
    let sp_fp = sp_host.coop_state_fingerprint(&sp_session);
    let mut sp_peer_session = sp_session.clone();
    sp_peer
        .restore_coop_snapshot_verified(&sp_snap, sp_peer_session.clone(), sp_fp)
        .expect("sp verified restore");
    assert!(
        sp_peer.has_active_emergency(),
        "restored peer must reconstruct prompt-time emergency even when replay later unregisters the fire"
    );

    let sp_b3 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: sp_session.epoch,
        tick: Tick(3),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(3),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SetMode {
                mode: PlayerMode::Build,
            },
        }],
    };
    let sp_a3_h = sp_session.apply_batch(&sp_b3).expect("sp tick 3 h");
    let sp_a3_p = sp_peer_session.apply_batch(&sp_b3).expect("sp tick 3 p");
    let sp_r3_h = sp_host
        .apply_coop_batch(&sp_a3_h, &mut sp_session)
        .expect("sp step 3 h");
    let sp_r3_p = sp_peer
        .apply_coop_batch(&sp_a3_p, &mut sp_peer_session)
        .expect("sp step 3 p");
    assert!(matches!(
        sp_r3_h.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert!(matches!(
        sp_r3_p.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(
        sp_host.coop_state_fingerprint(&sp_session),
        sp_peer.coop_state_fingerprint(&sp_peer_session)
    );

    let sp_b4 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: sp_session.epoch,
        tick: Tick(4),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(4),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SetPaused { paused: false },
        }],
    };
    let sp_a4_h = sp_session.apply_batch(&sp_b4).expect("sp tick 4 h");
    let sp_a4_p = sp_peer_session.apply_batch(&sp_b4).expect("sp tick 4 p");
    let sp_r4_h = sp_host
        .apply_coop_batch(&sp_a4_h, &mut sp_session)
        .expect("sp step 4 h");
    let sp_r4_p = sp_peer
        .apply_coop_batch(&sp_a4_p, &mut sp_peer_session)
        .expect("sp step 4 p");
    assert!(sp_r4_h.stepped);
    assert!(sp_r4_p.stepped);
    assert!(sp_host.world().fires.is_empty());
    assert!(sp_peer.world().fires.is_empty());
    assert!(!sp_host.has_active_emergency());
    assert!(!sp_peer.has_active_emergency());
    assert_eq!(
        sp_host.coop_state_fingerprint(&sp_session),
        sp_peer.coop_state_fingerprint(&sp_peer_session)
    );

    // Case 5 (Round 7): mixed prompts in a single tick — (5a) an inline
    // special panel (Dialog kind 12) answered BEFORE `GSC 10` (register fire),
    // followed in the same tick by an ordinary blocking dialog, AND (5b)
    // an ordinary blocking dialog answered BEFORE a `CallNeighbor` special
    // panel in the same tick with fire active. Restoring a paused snapshot
    // after both prompts are answered must probe the exact LAST prompt
    // (checking drained `player` & `special_panel_responses` before
    // rollback), never measuring the earlier prompt.
    let build_mixed_panel_then_dialog_lot = || {
        let (mut program, catalog, mut world) = run_expr_world();
        program.labels_hold_no_token = true;
        let lib_data = program.libraries.get_mut(&0).unwrap();
        lib_data.behaviors.insert(
            4102,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 0,
                revision: 0,
                instructions: vec![
                    // 0: Inline special panel (Dialog kind 12, before fire)
                    Instruction {
                        opcode: 36,
                        on_true: 1,
                        on_false: 1,
                        operands: [0, 0, 0, 0, 0, 12, 0, 0],
                    },
                    // 1: GSC 10 (register fire on self)
                    Instruction {
                        opcode: 1,
                        on_true: 2,
                        on_false: 2,
                        operands: [10, 0, 0, 0, 0, 0, 0, 0],
                    },
                    // 2: Sleep
                    Instruction {
                        opcode: 0,
                        on_true: 2,
                        on_false: 2,
                        operands: [0; 8],
                    },
                ],
            },
        );
        for chunk in 1..=4 {
            lib_data
                .definitions
                .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.registry_word = Some(0);
            obj.set_flags(SCHEDULER_READY, false);
        }
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            obj40.stack.push(Frame {
                tree: 4102,
                node: 0,
                stack_object: 40,
                parameters: [5].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }
        // Ordinary blocking Yes/No dialog shown at end-of-update AFTER
        // `GSC 10` in the same tick.
        world.dialogs.records.push(Dialog {
            caller: 40,
            operands: [0, 0, 0, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let session = two_player_session(Some(10), Some(20));
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");
        (lot, session)
    };
    let (mut mx_host, mut mx_session) = build_mixed_panel_then_dialog_lot();
    let (mut mx_peer, _) = build_mixed_panel_then_dialog_lot();
    let mx_b1 = TickBatch {
        epoch: mx_session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let mx_a1 = mx_session.apply_batch(&mx_b1).expect("mx tick 1");
    let mx_r1 = mx_host
        .apply_coop_batch(&mx_a1, &mut mx_session)
        .expect("mx step 1");
    let (mx_sp_id, _) = mx_r1
        .opened_special_panel
        .expect("inline special panel opens first");
    assert!(
        !mx_host.has_active_emergency(),
        "fire has not registered yet at the earlier special panel"
    );
    let mx_b2 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: mx_session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(2),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::AnswerBlockingDialog {
                dialog_id: mx_sp_id,
                answer: special_panel_response_to_dialog_answer(
                    &crate::SpecialPanelResponse::Dismissed,
                ),
            },
        }],
    };
    let mx_a2 = mx_session.apply_batch(&mx_b2).expect("mx tick 2");
    let mx_r2 = mx_host
        .apply_coop_batch(&mx_a2, &mut mx_session)
        .expect("mx step 2");
    let (mx_dlg1, mx_shown1) = mx_r2
        .opened_dialog
        .expect("ordinary dialog opens after GSC 10 fire");
    assert!(mx_host.has_active_emergency());
    let mx_b3 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: mx_session.epoch,
        tick: Tick(3),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![
            StampedCommand {
                tick: Tick(3),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: true },
            },
            StampedCommand {
                tick: Tick(3),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: mx_dlg1,
                    answer: DialogAnswer {
                        status: mx_shown1.answers[0],
                        bitmap_id: None,
                        text: None,
                    },
                },
            },
        ],
    };
    let mx_a3 = mx_session.apply_batch(&mx_b3).expect("mx tick 3");
    let mx_r3 = mx_host
        .apply_coop_batch(&mx_a3, &mut mx_session)
        .expect("mx step 3");
    assert!(!mx_r3.stepped);
    assert!(mx_host.has_active_emergency());
    let mx_snap = mx_host.coop_snapshot_bytes().expect("mx snap");
    let mx_fp = mx_host.coop_state_fingerprint(&mx_session);
    let mut mx_peer_session = mx_session.clone();
    mx_peer
        .restore_coop_snapshot_verified(&mx_snap, mx_peer_session.clone(), mx_fp)
        .expect("mx verified restore");
    assert!(
        mx_peer.has_active_emergency(),
        "mixed special panel + fire + ordinary dialog restore must probe the ordinary dialog, not the earlier fire-free special panel"
    );
    let mx_b4 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: mx_session.epoch,
        tick: Tick(4),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(4),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SetMode {
                mode: PlayerMode::Build,
            },
        }],
    };
    let mx_a4_h = mx_session.apply_batch(&mx_b4).expect("mx tick 4 h");
    let mx_a4_p = mx_peer_session.apply_batch(&mx_b4).expect("mx tick 4 p");
    let mx_r4_h = mx_host
        .apply_coop_batch(&mx_a4_h, &mut mx_session)
        .expect("mx step 4 h");
    let mx_r4_p = mx_peer
        .apply_coop_batch(&mx_a4_p, &mut mx_peer_session)
        .expect("mx step 4 p");
    assert!(matches!(
        mx_r4_h.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert!(matches!(
        mx_r4_p.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(
        mx_host.coop_state_fingerprint(&mx_session),
        mx_peer.coop_state_fingerprint(&mx_peer_session)
    );

    // Case 5b (Round 7): ordinary blocking dialog answered BEFORE a
    // `CallNeighbor` special panel in the same tick (`GSC 10` fire active).
    // Withholding the panel response drains `self.player` to empty before
    // `Stop::AsksSpecialPanel`, so `probe_answered_emergency` takes the
    // first branch without rolling back to the ordinary dialog.
    let build_dialog_then_panel_lot = || {
        let (mut program, catalog, mut world) = run_expr_world();
        program.labels_hold_no_token = true;
        let lib_data = program.libraries.get_mut(&0).unwrap();
        lib_data.behaviors.insert(
            4104,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 0,
                locals: 0,
                revision: 0,
                instructions: vec![
                    // 0: GSC 10 (register fire on self)
                    Instruction {
                        opcode: 1,
                        on_true: 1,
                        on_false: 1,
                        operands: [10, 0, 0, 0, 0, 0, 0, 0],
                    },
                    // 1: Sleep
                    Instruction {
                        opcode: 0,
                        on_true: 1,
                        on_false: 1,
                        operands: [0; 8],
                    },
                ],
            },
        );
        for chunk in 1..=4 {
            lib_data
                .definitions
                .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.registry_word = Some(0);
            obj.set_flags(SCHEDULER_READY, false);
        }
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            obj40.stack.push(Frame {
                tree: 4104,
                node: 0,
                stack_object: 40,
                parameters: [5].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }
        world.dialogs.records.push(Dialog {
            caller: 40,
            operands: [0, 0, 0, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        lot.special_panels.call_neighbor = -1;
        let session = two_player_session(Some(10), Some(20));
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");
        (lot, session)
    };
    let (mut dp_host, mut dp_session) = build_dialog_then_panel_lot();
    let (mut dp_peer, _) = build_dialog_then_panel_lot();
    let dp_b1 = TickBatch {
        epoch: dp_session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let dp_a1 = dp_session.apply_batch(&dp_b1).expect("dp tick 1");
    let dp_r1 = dp_host
        .apply_coop_batch(&dp_a1, &mut dp_session)
        .expect("dp step 1");
    let (dp_dlg, dp_shown) = dp_r1
        .opened_dialog
        .expect("ordinary dialog opens first in end-of-update");
    assert!(dp_host.has_active_emergency());
    let dp_b2 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: dp_session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(2),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::AnswerBlockingDialog {
                dialog_id: dp_dlg,
                answer: DialogAnswer {
                    status: dp_shown.answers[0],
                    bitmap_id: None,
                    text: None,
                },
            },
        }],
    };
    let dp_a2 = dp_session.apply_batch(&dp_b2).expect("dp tick 2");
    let dp_r2 = dp_host
        .apply_coop_batch(&dp_a2, &mut dp_session)
        .expect("dp step 2");
    let (dp_sp_id, _) = dp_r2
        .opened_special_panel
        .expect("CallNeighbor special panel opens after ordinary dialog");
    assert!(dp_host.has_active_emergency());
    let dp_b3 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: dp_session.epoch,
        tick: Tick(3),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![
            StampedCommand {
                tick: Tick(3),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: true },
            },
            StampedCommand {
                tick: Tick(3),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: dp_sp_id,
                    answer: special_panel_response_to_dialog_answer(
                        &crate::SpecialPanelResponse::Neighbor(None),
                    ),
                },
            },
        ],
    };
    let dp_a3 = dp_session.apply_batch(&dp_b3).expect("dp tick 3");
    let dp_r3 = dp_host
        .apply_coop_batch(&dp_a3, &mut dp_session)
        .expect("dp step 3");
    assert!(!dp_r3.stepped);
    assert!(dp_host.has_active_emergency());
    let dp_snap = dp_host.coop_snapshot_bytes().expect("dp snap");
    let dp_fp = dp_host.coop_state_fingerprint(&dp_session);
    dp_peer
        .restore_coop_snapshot_verified(&dp_snap, dp_session.clone(), dp_fp)
        .expect("dp verified restore");
    assert!(
        dp_peer.has_active_emergency(),
        "ordinary dialog + CallNeighbor special panel restore must preserve emergency lock"
    );

    // Case 6 (Round 7): single-player `Lot::restore` on a play-mode save
    // that skipped a tick-0 frame error (person definition word 101 bit 1)
    // before reaching `GSC 10` + blocking dialog. Restoring must probe in
    // play mode so it skips the same tick-0 frame error and reconstructs
    // `has_active_emergency() == true`.
    let build_play_mode_frame_error_lot = || {
        let (mut program, catalog, mut world) = run_expr_world();
        program.labels_hold_no_token = true;
        let lib_data = program.libraries.get_mut(&0).unwrap();
        lib_data.behaviors.insert(
            4103,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 0,
                locals: 0,
                revision: 0,
                instructions: vec![
                    // 0: GSC 10 (register fire on self)
                    Instruction {
                        opcode: 1,
                        on_true: 1,
                        on_false: 1,
                        operands: [10, 0, 0, 0, 0, 0, 0, 0],
                    },
                    // 1: Ordinary blocking Yes/No dialog
                    Instruction {
                        opcode: 36,
                        on_true: 2,
                        on_false: 2,
                        operands: [0, 0, 0, 0, 0, 1, 0, 0],
                    },
                    // 2: GSC 11 (unregister fire on self)
                    Instruction {
                        opcode: 1,
                        on_true: 3,
                        on_false: 3,
                        operands: [11, 0, 0, 0, 0, 0, 0, 0],
                    },
                    // 3: Sleep
                    Instruction {
                        opcode: 0,
                        on_true: 3,
                        on_false: 3,
                        operands: [0; 8],
                    },
                ],
            },
        );
        for chunk in 1..=4 {
            let mut words = [0i16; crate::DEFINITION_WORDS];
            if chunk == 1 {
                // Definition word 101 bit 1 triggers a tick-0 frame error
                // in strict mode that `step_play` skips.
                words[101] = 2;
            }
            lib_data.definitions.insert(chunk, words);
        }
        for obj in world.objects.values_mut() {
            obj.registry_word = Some(0);
            obj.set_flags(SCHEDULER_READY, false);
        }
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            obj40.stack.push(Frame {
                tree: 4103,
                node: 0,
                stack_object: 40,
                parameters: [5].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("0").unwrap());
        lot.wait_for_answers();
        lot
    };
    let mut play_lot = build_play_mode_frame_error_lot();
    assert_eq!(
        play_lot.step_play().unwrap_err(),
        crate::boot::StepError::Asking { tick: 1 }
    );
    assert!(play_lot.world().fires.is_empty());
    assert!(play_lot.has_active_emergency());
    let play_answer = play_lot.asking().unwrap().shown.answers[0];
    play_lot
        .answer(play_answer)
        .expect("answer play-mode dialog");
    assert!(play_lot.has_active_emergency());
    let saved_play = play_lot.save().expect("save play-mode lot");
    let mut restored_play = build_play_mode_frame_error_lot();
    restored_play
        .restore(saved_play)
        .expect("restore play-mode save");
    assert!(restored_play.world().fires.is_empty());
    assert!(
        restored_play.has_active_emergency(),
        "single-player restore must reconstruct emergency lock for play-mode saves that skipped a tick-0 frame error"
    );

    // Case 7 (Round 8): multi-prompt tick where an earlier prompt had fire
    // active (`GSC 10 -> inline special panel -> GSC 11 -> ordinary dialog`).
    // Both (7a) single-player save with a pre-queued later response and
    // (7b) co-op paused snapshot after answering both prompts must keep
    // `has_active_emergency() == true` across restore and stay in lockstep
    // until replay clears the fire.
    let build_fire_clear_between_prompts_lot = || {
        let (mut program, catalog, mut world) = run_expr_world();
        program.labels_hold_no_token = true;
        let lib_data = program.libraries.get_mut(&0).unwrap();
        lib_data.behaviors.insert(
            4105,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 0,
                revision: 0,
                instructions: vec![
                    // 0: GSC 10 (register fire on self)
                    Instruction {
                        opcode: 1,
                        on_true: 1,
                        on_false: 1,
                        operands: [10, 0, 0, 0, 0, 0, 0, 0],
                    },
                    // 1: Inline special panel (fire IS active here)
                    Instruction {
                        opcode: 36,
                        on_true: 2,
                        on_false: 2,
                        operands: [0, 0, 0, 0, 0, 12, 0, 0],
                    },
                    // 2: GSC 11 (unregister fire on self)
                    Instruction {
                        opcode: 1,
                        on_true: 3,
                        on_false: 3,
                        operands: [11, 0, 0, 0, 0, 0, 0, 0],
                    },
                    // 3: Sleep
                    Instruction {
                        opcode: 0,
                        on_true: 3,
                        on_false: 3,
                        operands: [0; 8],
                    },
                ],
            },
        );
        for chunk in 1..=4 {
            lib_data
                .definitions
                .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.registry_word = Some(0);
            obj.set_flags(SCHEDULER_READY, false);
        }
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            obj40.stack.push(Frame {
                tree: 4105,
                node: 0,
                stack_object: 40,
                parameters: [5].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }
        world.dialogs.records.push(Dialog {
            caller: 40,
            operands: [0, 0, 0, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let session = two_player_session(Some(10), Some(20));
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");
        (lot, session)
    };
    let (mut fc_host, mut fc_session) = build_fire_clear_between_prompts_lot();
    let (mut fc_peer, _) = build_fire_clear_between_prompts_lot();
    let fc_b1 = TickBatch {
        epoch: fc_session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let fc_a1 = fc_session.apply_batch(&fc_b1).expect("fc tick 1");
    let fc_r1 = fc_host
        .apply_coop_batch(&fc_a1, &mut fc_session)
        .expect("fc step 1");
    let (fc_sp_id, _) = fc_r1
        .opened_special_panel
        .expect("inline special panel opens while fire is active");
    assert!(fc_host.has_active_emergency());
    let fc_b2 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: fc_session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(2),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::AnswerBlockingDialog {
                dialog_id: fc_sp_id,
                answer: special_panel_response_to_dialog_answer(
                    &crate::SpecialPanelResponse::Dismissed,
                ),
            },
        }],
    };
    let fc_a2 = fc_session.apply_batch(&fc_b2).expect("fc tick 2");
    let fc_r2 = fc_host
        .apply_coop_batch(&fc_a2, &mut fc_session)
        .expect("fc step 2");
    let (fc_dlg_id, fc_dlg_shown) = fc_r2
        .opened_dialog
        .expect("ordinary dialog opens after GSC 11 clears fire");
    let fc_b3 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: fc_session.epoch,
        tick: Tick(3),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![
            StampedCommand {
                tick: Tick(3),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: true },
            },
            StampedCommand {
                tick: Tick(3),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: fc_dlg_id,
                    answer: DialogAnswer {
                        status: fc_dlg_shown.answers[0],
                        bitmap_id: None,
                        text: None,
                    },
                },
            },
        ],
    };
    let fc_a3 = fc_session.apply_batch(&fc_b3).expect("fc tick 3");
    let fc_r3 = fc_host
        .apply_coop_batch(&fc_a3, &mut fc_session)
        .expect("fc step 3");
    assert!(!fc_r3.stepped);
    assert!(
        fc_host.has_active_emergency(),
        "host preserves emergency lock across multi-prompt tick until replay finishes"
    );
    let fc_snap = fc_host.coop_snapshot_bytes().expect("fc snap");
    let fc_fp = fc_host.coop_state_fingerprint(&fc_session);
    let mut fc_peer_session = fc_session.clone();
    fc_peer
        .restore_coop_snapshot_verified(&fc_snap, fc_peer_session.clone(), fc_fp)
        .expect("fc verified restore");
    assert!(
        fc_peer.has_active_emergency(),
        "restored peer must match host emergency lock across multi-prompt tick before replay"
    );
    let fc_b4 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: fc_session.epoch,
        tick: Tick(4),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(4),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SetMode {
                mode: PlayerMode::Build,
            },
        }],
    };
    let fc_a4_h = fc_session.apply_batch(&fc_b4).expect("fc tick 4 h");
    let fc_a4_p = fc_peer_session.apply_batch(&fc_b4).expect("fc tick 4 p");
    let fc_r4_h = fc_host
        .apply_coop_batch(&fc_a4_h, &mut fc_session)
        .expect("fc step 4 h");
    let fc_r4_p = fc_peer
        .apply_coop_batch(&fc_a4_p, &mut fc_peer_session)
        .expect("fc step 4 p");
    assert!(matches!(
        fc_r4_h.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert!(matches!(
        fc_r4_p.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(
        fc_host.coop_state_fingerprint(&fc_session),
        fc_peer.coop_state_fingerprint(&fc_peer_session)
    );

    // Case 7b (Round 8): single-player lot with a pre-queued response for
    // a later CallNeighbor special panel (`queue_special_panel_responses`),
    // where `GSC 10` registers a fire and opens an ordinary blocking dialog
    // before the later panel. Saving immediately after answering the
    // ordinary dialog and restoring must still reconstruct the emergency
    // lock even though `special_panel_responses` is non-empty.
    let (mut preq_lot, _) = build_dialog_then_panel_lot();
    preq_lot.coop = None;
    preq_lot.wait_for_answers();
    preq_lot
        .queue_special_panel_responses(&[crate::SpecialPanelResponse::Neighbor(None)])
        .expect("pre-queue later special panel response");
    assert_eq!(
        preq_lot.step().unwrap_err(),
        crate::boot::StepError::Asking { tick: 1 }
    );
    assert!(preq_lot.has_active_emergency());
    let preq_ans = preq_lot.asking().unwrap().shown.answers[0];
    preq_lot.answer(preq_ans).expect("answer ordinary dialog");
    assert!(preq_lot.has_active_emergency());
    let preq_saved = preq_lot.save().expect("save preq lot");
    let (mut preq_restored, _) = build_dialog_then_panel_lot();
    preq_restored.coop = None;
    preq_restored
        .restore(preq_saved)
        .expect("restore preq saved lot");
    assert!(
        preq_restored.has_active_emergency(),
        "restoring with a pre-queued later special panel response must still preserve the ordinary-dialog emergency lock"
    );

    // Case 8a (Round 9): co-op snapshot taken BETWEEN prompts in a
    // multi-prompt tick (`GSC 10 -> special panel (answered) -> GSC 11 ->
    // ordinary dialog OPEN`). Restoring mid-tick must reconstruct the
    // earlier prompt's `answered_emergency = true` alongside the open
    // dialog so answering that dialog under pause keeps host and peer in
    // lockstep (both `Refused(_)` on `SetMode(Build)`).
    let (mut mid_host, mut mid_session) = build_fire_clear_between_prompts_lot();
    let (mut mid_peer, _) = build_fire_clear_between_prompts_lot();
    let mid_b1 = TickBatch {
        epoch: mid_session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let mid_a1 = mid_session.apply_batch(&mid_b1).expect("mid tick 1");
    let mid_r1 = mid_host
        .apply_coop_batch(&mid_a1, &mut mid_session)
        .expect("mid step 1");
    let (mid_sp_id, _) = mid_r1
        .opened_special_panel
        .expect("special panel opens while fire is active");
    let mid_b2 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: mid_session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(2),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::AnswerBlockingDialog {
                dialog_id: mid_sp_id,
                answer: special_panel_response_to_dialog_answer(
                    &crate::SpecialPanelResponse::Dismissed,
                ),
            },
        }],
    };
    let mid_a2 = mid_session.apply_batch(&mid_b2).expect("mid tick 2");
    let mid_r2 = mid_host
        .apply_coop_batch(&mid_a2, &mut mid_session)
        .expect("mid step 2");
    let (mid_dlg_id, mid_dlg_shown) = mid_r2
        .opened_dialog
        .expect("ordinary dialog opens after GSC 11");
    // Snapshot taken while the ordinary dialog is STILL OPEN.
    let mid_snap = mid_host.coop_snapshot_bytes().expect("mid snap");
    let mid_fp = mid_host.coop_state_fingerprint(&mid_session);
    let mut mid_peer_session = mid_session.clone();
    mid_peer
        .restore_coop_snapshot_verified(&mid_snap, mid_peer_session.clone(), mid_fp)
        .expect("mid verified restore");
    let mid_b3 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: mid_session.epoch,
        tick: Tick(3),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![
            StampedCommand {
                tick: Tick(3),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: true },
            },
            StampedCommand {
                tick: Tick(3),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: mid_dlg_id,
                    answer: DialogAnswer {
                        status: mid_dlg_shown.answers[0],
                        bitmap_id: None,
                        text: None,
                    },
                },
            },
        ],
    };
    let mid_a3_h = mid_session.apply_batch(&mid_b3).expect("mid tick 3 h");
    let mid_a3_p = mid_peer_session.apply_batch(&mid_b3).expect("mid tick 3 p");
    let _ = mid_host
        .apply_coop_batch(&mid_a3_h, &mut mid_session)
        .expect("mid step 3 h");
    let _ = mid_peer
        .apply_coop_batch(&mid_a3_p, &mut mid_peer_session)
        .expect("mid step 3 p");
    assert!(mid_host.has_active_emergency());
    assert!(
        mid_peer.has_active_emergency(),
        "peer restored between prompts must retain earlier prompt emergency once open dialog is answered under pause"
    );
    let mid_b4 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: mid_session.epoch,
        tick: Tick(4),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(4),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SetMode {
                mode: PlayerMode::Build,
            },
        }],
    };
    let mid_a4_h = mid_session.apply_batch(&mid_b4).expect("mid tick 4 h");
    let mid_a4_p = mid_peer_session.apply_batch(&mid_b4).expect("mid tick 4 p");
    let mid_r4_h = mid_host
        .apply_coop_batch(&mid_a4_h, &mut mid_session)
        .expect("mid step 4 h");
    let mid_r4_p = mid_peer
        .apply_coop_batch(&mid_a4_p, &mut mid_peer_session)
        .expect("mid step 4 p");
    assert!(matches!(
        mid_r4_h.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert!(matches!(
        mid_r4_p.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(
        mid_host.coop_state_fingerprint(&mid_session),
        mid_peer.coop_state_fingerprint(&mid_peer_session)
    );

    // Case 8b (Round 9): answering a fire-free first prompt while paused
    // when a fire + second prompt occur LATER in the same tick
    // (`special panel (no fire) -> GSC 10 -> ordinary dialog`). Restore must
    // NOT probe ahead into the unreached second prompt that no saved answer
    // covers, so both host and restored peer keep `has_active_emergency() == false`.
    let (mut fut_host, mut fut_session) = build_mixed_panel_then_dialog_lot();
    let (mut fut_peer, _) = build_mixed_panel_then_dialog_lot();
    let fut_b1 = TickBatch {
        epoch: fut_session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let fut_a1 = fut_session.apply_batch(&fut_b1).expect("fut tick 1");
    let fut_r1 = fut_host
        .apply_coop_batch(&fut_a1, &mut fut_session)
        .expect("fut step 1");
    let (fut_sp_id, _) = fut_r1
        .opened_special_panel
        .expect("fire-free special panel opens first");
    assert!(!fut_host.has_active_emergency());
    let fut_b2 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: fut_session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![
            StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: true },
            },
            StampedCommand {
                tick: Tick(2),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: fut_sp_id,
                    answer: special_panel_response_to_dialog_answer(
                        &crate::SpecialPanelResponse::Dismissed,
                    ),
                },
            },
        ],
    };
    let fut_a2 = fut_session.apply_batch(&fut_b2).expect("fut tick 2");
    let fut_r2 = fut_host
        .apply_coop_batch(&fut_a2, &mut fut_session)
        .expect("fut step 2");
    assert!(!fut_r2.stepped);
    assert!(!fut_host.has_active_emergency());
    let fut_snap = fut_host.coop_snapshot_bytes().expect("fut snap");
    let fut_fp = fut_host.coop_state_fingerprint(&fut_session);
    let fut_peer_session = fut_session.clone();
    fut_peer
        .restore_coop_snapshot_verified(&fut_snap, fut_peer_session.clone(), fut_fp)
        .expect("fut verified restore");
    assert!(
        !fut_peer.has_active_emergency(),
        "restored peer must not acquire an emergency from an unreached future prompt"
    );
    assert_eq!(
        fut_host.coop_state_fingerprint(&fut_session),
        fut_peer.coop_state_fingerprint(&fut_peer_session)
    );

    // Case 9 (Round 10 & 11): Case 8b with a pre-queued valid answer for
    // the second, ordinary dialog AND fire registration gated on Global 3
    // returning the peer-selected Sim (`20`, via `activity_owners[40] = PlayerId(2)`).
    // Answering special panel inside `apply_coop_batch` while paused must run
    // the live probe WITH `CoopVmContext` attached (not single-player
    // semantics where Global 3 is host Sim `10`), so BOTH live host and
    // restored peer register the fire (`has_active_emergency() == true`)
    // and BOTH return `Refused(_)` on `SetMode(Build)`.
    let build_global3_gated_fire_lot = || {
        let (mut program, catalog, mut world) = run_expr_world();
        program.labels_hold_no_token = true;
        let lib_data = program.libraries.get_mut(&0).unwrap();
        lib_data.behaviors.insert(
            4106,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 0,
                revision: 0,
                instructions: vec![
                    // 0: Inline special panel (before fire)
                    Instruction {
                        opcode: 36,
                        on_true: 1,
                        on_false: 1,
                        operands: [0, 0, 0, 0, 0, 12, 0, 0],
                    },
                    // 1: Expression `Global[3] == Literal(20)` — true on
                    //    object 40 (owned by PlayerId(2)) ONLY when
                    //    `CoopVmContext` is attached.
                    Instruction {
                        opcode: 2,
                        on_true: 2,
                        on_false: 3,
                        operands: [3, 0, 20, 0, 0, 2, 6, 7],
                    },
                    // 2: GSC 10 (register fire on self)
                    Instruction {
                        opcode: 1,
                        on_true: 3,
                        on_false: 3,
                        operands: [10, 0, 0, 0, 0, 0, 0, 0],
                    },
                    // 3: Sleep
                    Instruction {
                        opcode: 0,
                        on_true: 3,
                        on_false: 3,
                        operands: [0; 8],
                    },
                ],
            },
        );
        for chunk in 1..=4 {
            lib_data
                .definitions
                .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.registry_word = Some(0);
            obj.set_flags(SCHEDULER_READY, false);
        }
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            obj40.stack.push(Frame {
                tree: 4106,
                node: 0,
                stack_object: 40,
                parameters: [5].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }
        world.dialogs.records.push(Dialog {
            caller: 40,
            operands: [0, 0, 0, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let session = two_player_session(Some(10), Some(20));
        let mut ctx =
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap());
        ctx.record_activity_owner(40, PlayerId(2));
        lot.attach_coop_context(ctx).expect("attach");
        (lot, session)
    };
    let (mut pq_host, mut pq_session) = build_global3_gated_fire_lot();
    let (mut pq_peer, _) = build_global3_gated_fire_lot();
    pq_host.player = crate::tick::Answers::choices(&[2]);
    let pq_b1 = TickBatch {
        epoch: pq_session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let pq_a1 = pq_session.apply_batch(&pq_b1).expect("pq tick 1");
    let pq_r1 = pq_host
        .apply_coop_batch(&pq_a1, &mut pq_session)
        .expect("pq step 1");
    let (pq_sp_id, _) = pq_r1
        .opened_special_panel
        .expect("special panel opens first before pre-queued ordinary dialog");
    let pq_b2 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: pq_session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![
            StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: true },
            },
            StampedCommand {
                tick: Tick(2),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: pq_sp_id,
                    answer: special_panel_response_to_dialog_answer(
                        &crate::SpecialPanelResponse::Dismissed,
                    ),
                },
            },
        ],
    };
    let pq_a2 = pq_session.apply_batch(&pq_b2).expect("pq tick 2");
    let _ = pq_host
        .apply_coop_batch(&pq_a2, &mut pq_session)
        .expect("pq step 2");
    let pq_snap = pq_host.coop_snapshot_bytes().expect("pq snap");
    let pq_fp = pq_host.coop_state_fingerprint(&pq_session);
    let mut pq_peer_session = pq_session.clone();
    pq_peer
        .restore_coop_snapshot_verified(&pq_snap, pq_peer_session.clone(), pq_fp)
        .expect("pq verified restore");
    assert!(
        pq_host.has_active_emergency(),
        "live host probe must run with CoopVmContext so Global 3 matches peer Sim 20"
    );
    assert!(
        pq_peer.has_active_emergency(),
        "restored peer probe must match live host emergency lock"
    );
    let pq_b3 = TickBatch {
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        epoch: pq_session.epoch,
        tick: Tick(3),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        commands: vec![StampedCommand {
            tick: Tick(3),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SetMode {
                mode: PlayerMode::Build,
            },
        }],
    };
    let pq_a3_h = pq_session.apply_batch(&pq_b3).expect("pq tick 3 h");
    let pq_a3_p = pq_peer_session.apply_batch(&pq_b3).expect("pq tick 3 p");
    let pq_r3_h = pq_host
        .apply_coop_batch(&pq_a3_h, &mut pq_session)
        .expect("pq step 3 h");
    let pq_r3_p = pq_peer
        .apply_coop_batch(&pq_a3_p, &mut pq_peer_session)
        .expect("pq step 3 p");
    assert!(matches!(
        pq_r3_h.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(
        pq_r3_h.command_results[0].1, pq_r3_p.command_results[0].1,
        "host and restored peer must return identical Refused status on SetMode(Build)"
    );
    assert_eq!(
        pq_host.coop_state_fingerprint(&pq_session),
        pq_peer.coop_state_fingerprint(&pq_peer_session)
    );
}
