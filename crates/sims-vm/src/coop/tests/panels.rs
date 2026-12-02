//! Special panels in lockstep, and detaching during a blocking dialog.

use super::*;

#[test]
fn coop_special_panel_freezes_resyncs_and_answers_in_lockstep() {
    let (mut program, catalog, mut world) = run_expr_world();
    // Object 40 executes Dialog kind 13 (MagicTownLotPicker) and records the
    // picked lot into MyData[0] when it returns True.
    program.libraries.get_mut(&0).unwrap().behaviors.insert(
        4100,
        Behavior {
            format: 0x8002,
            kind: 0,
            args: 1,
            locals: 0,
            revision: 0,
            instructions: vec![
                // 0: Dialog kind 13 -> 1 on True, 2 on False
                Instruction {
                    opcode: 36,
                    on_true: 1,
                    on_false: 2,
                    operands: [0, 0, 0, 0, 0, 13, 0, 0],
                },
                // 1: MyData[0] := Temp[0] -> 2
                Instruction {
                    opcode: 2,
                    on_true: 2,
                    on_false: 2,
                    operands: [0, 0, 0, 0, 0, 5, 3, 8],
                },
                // 2: Sleep param[0] (yield)
                Instruction {
                    opcode: 0,
                    on_true: 2,
                    on_false: 2,
                    operands: [0; 8],
                },
            ],
        },
    );
    for obj in world.objects.values_mut() {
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
            stack_object: 0,
            parameters: [1].into(),
            locals: Default::default(),
            primitive_state: 0,
            code_owner_type: 4,
        });
    }

    let make_peer = || {
        let mut lot = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::parse("none").unwrap(),
        );
        let session = two_player_session(Some(10), Some(20));
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");
        (lot, session)
    };

    let (mut host, mut host_session) = make_peer();
    let (mut peer, mut peer_session) = make_peer();

    // Batch 1: triggers Dialog kind 13 special panel -> opens & freezes tick!
    let b1 = TickBatch {
        epoch: host_session.epoch,
        tick: Tick(1),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let a1_h = host_session.apply_batch(&b1).unwrap();
    let r1_h = host.apply_coop_batch(&a1_h, &mut host_session).unwrap();
    let a1_p = peer_session.apply_batch(&b1).unwrap();
    let r1_p = peer.apply_coop_batch(&a1_p, &mut peer_session).unwrap();

    assert!(!r1_h.stepped);
    assert!(r1_h.opened_dialog.is_none());
    let (dialog_id, opened_shown) = r1_h
        .opened_special_panel
        .clone()
        .expect("tick 1 must open MagicTownLotPicker special panel");
    assert_eq!(
        opened_shown.request,
        SpecialPanelRequest::MagicTownLotPicker { via_blimp: false }
    );
    assert_eq!(r1_h.state_fingerprint, r1_p.state_fingerprint);
    assert!(host_session.open_dialogs.contains_key(&dialog_id));
    assert!(host.coop().unwrap().frozen_dialog.is_some());

    // Batch 2 (while special panel is open): gameplay commands are ignored and
    // SetFreeWill does NOT mutate pre-tick world.globals[30] before replay!
    let b2 = TickBatch {
        epoch: host_session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: vec![
            StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetFreeWill { enabled: false },
            },
            StampedCommand {
                tick: Tick(2),
                sequence: 1,
                issuer: PlayerId(2),
                command: Command::SimActionPick {
                    sim_id: 20,
                    target_id: 40,
                    menu_index: 0,
                    joining: false,
                    args: [0; 4],
                },
            },
        ],
    };
    let a2_h = host_session.apply_batch(&b2).unwrap();
    let r2_h = host.apply_coop_batch(&a2_h, &mut host_session).unwrap();
    let a2_p = peer_session.apply_batch(&b2).unwrap();
    let r2_p = peer.apply_coop_batch(&a2_p, &mut peer_session).unwrap();
    assert!(!r2_h.stepped);
    assert_eq!(r2_h.command_results[0].1, CoopCommandStatus::Applied);
    assert_eq!(
        r2_h.command_results[1].1,
        CoopCommandStatus::IgnoredWhileDialogPending
    );
    assert_eq!(
        host.world().globals[GLOBAL_FREE_WILL],
        1,
        "pre-tick Free Will must remain frozen while special panel waits"
    );
    assert_eq!(r2_h.state_fingerprint, r2_p.state_fingerprint);

    // Mid-wait snapshot + verified restore onto a joining peer!
    let snap = host
        .coop_snapshot_bytes()
        .expect("encode mid-panel snapshot");
    let host_fp = host.coop_state_fingerprint(&host_session);
    let mut joiner = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::parse("none").unwrap(),
    );
    let mut joiner_session = host_session.clone();
    joiner
        .restore_coop_snapshot_verified(&snap, joiner_session.clone(), host_fp)
        .expect("joiner must verify mid-special-panel snapshot bit-for-bit");
    assert_eq!(
        joiner.asking_special_panel().map(|a| &a.shown),
        Some(&opened_shown)
    );
    assert_eq!(
        joiner.coop().unwrap().active_special_panel,
        Some((dialog_id, opened_shown))
    );

    // Batch 3: wrong-variant answer is Refused (leaving panel open), then valid
    // special_panel_answer_command wins and replays tick 1 across all three peers!
    let b3 = TickBatch {
        epoch: host_session.epoch,
        tick: Tick(3),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: vec![
            StampedCommand {
                tick: Tick(3),
                sequence: 0,
                issuer: PlayerId(1),
                command: special_panel_answer_command(dialog_id, &SpecialPanelResponse::Dismissed),
            },
            StampedCommand {
                tick: Tick(3),
                sequence: 1,
                issuer: PlayerId(2),
                command: special_panel_answer_command(
                    dialog_id,
                    &SpecialPanelResponse::Lot(Some(93)),
                ),
            },
        ],
    };
    let a3_h = host_session.apply_batch(&b3).unwrap();
    let r3_h = host.apply_coop_batch(&a3_h, &mut host_session).unwrap();
    let a3_p = peer_session.apply_batch(&b3).unwrap();
    let r3_p = peer.apply_coop_batch(&a3_p, &mut peer_session).unwrap();
    let a3_j = joiner_session.apply_batch(&b3).unwrap();
    let r3_j = joiner.apply_coop_batch(&a3_j, &mut joiner_session).unwrap();

    assert!(matches!(
        r3_h.command_results[0].1,
        CoopCommandStatus::Refused(_)
    ));
    assert_eq!(
        r3_h.command_results[1].1,
        CoopCommandStatus::DialogAnswered {
            dialog_id,
            winner: PlayerId(2),
        }
    );
    assert!(r3_h.stepped);
    assert_eq!(host.special_panels().magic_lot, 93);
    assert_eq!(
        host.world().globals[GLOBAL_FREE_WILL],
        0,
        "intervening SetFreeWill must apply after replay completes"
    );
    assert_eq!(r3_h.state_fingerprint, r3_p.state_fingerprint);
    assert_eq!(r3_h.state_fingerprint, r3_j.state_fingerprint);

    // Batch 4: object 40 reads magic_lot = 93 into MyData[0] and clears slot!
    let b4 = TickBatch {
        epoch: host_session.epoch,
        tick: Tick(4),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: Vec::new(),
    };
    let a4_h = host_session.apply_batch(&b4).unwrap();
    let r4_h = host.apply_coop_batch(&a4_h, &mut host_session).unwrap();
    let a4_j = joiner_session.apply_batch(&b4).unwrap();
    let r4_j = joiner.apply_coop_batch(&a4_j, &mut joiner_session).unwrap();
    assert_eq!(host.world().objects[&40].data[0], 93);
    assert_eq!(joiner.world().objects[&40].data[0], 93);
    assert_eq!(r4_h.state_fingerprint, r4_j.state_fingerprint);
}

#[test]
fn lot_mixed_dialog_and_special_panel_double_wait_guards_and_headless_book() {
    let (mut program, catalog, mut world) = run_expr_world();
    program.labels_hold_no_token = true;
    {
        let lib = program.libraries.get_mut(&0).unwrap();
        lib.definitions.insert(1, [0; 108]);
        lib.definitions.insert(4, [0; 108]);
    }
    // Object 10 (person): inline Spellbook (kind 12) then ordinary Dialog (kind 0).
    program.libraries.get_mut(&0).unwrap().behaviors.insert(
        4101,
        Behavior {
            format: 0x8002,
            kind: 0,
            args: 1,
            locals: 0,
            revision: 0,
            instructions: vec![
                Instruction {
                    opcode: 36,
                    on_true: 1,
                    on_false: 1,
                    operands: [0, 0, 0, 0, 0, 12, 0, 0],
                },
                Instruction {
                    opcode: 36,
                    on_true: 2,
                    on_false: 2,
                    operands: [0, 0, 0, 0, 0, 1, 0, 0],
                },
                Instruction {
                    opcode: 0,
                    on_true: 2,
                    on_false: 2,
                    operands: [0; 8],
                },
            ],
        },
    );
    // Object 40: Dialog kind 13 (MagicTownLotPicker).
    program.libraries.get_mut(&0).unwrap().behaviors.insert(
        4102,
        Behavior {
            format: 0x8002,
            kind: 0,
            args: 1,
            locals: 0,
            revision: 0,
            instructions: vec![
                Instruction {
                    opcode: 36,
                    on_true: 1,
                    on_false: 1,
                    operands: [0, 0, 0, 0, 0, 13, 0, 0],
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
    world
        .objects
        .insert(41, test_object(41, 0x2001, [160, 320, 1]));
    world.order.push(41);
    for obj in world.objects.values_mut() {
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
            stack_object: 0,
            parameters: [1].into(),
            locals: Default::default(),
            primitive_state: 0,
            code_owner_type: 4,
        });
    }
    {
        let obj41 = world.objects.get_mut(&41).unwrap();
        obj41.registry_word = Some(0);
        obj41.set_countdown(-1);
        obj41.set_flags(SCHEDULER_READY, true);
        obj41.stack.push(Frame {
            tree: 4102,
            node: 0,
            stack_object: 0,
            parameters: [1].into(),
            locals: Default::default(),
            primitive_state: 0,
            code_owner_type: 4,
        });
    }

    // 1. Headless mode (`asks = false`): queued `Lot(Some(93))` MUST NOT be consumed
    //    by the preceding Spellbook (kind 12); the book auto-dismisses and kind 13
    //    receives `Lot(Some(93))` on the same tick!
    let mut headless = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::parse("none").unwrap(),
    );
    headless.player = Answers::choices(&[2]);
    headless
        .queue_special_panel_responses(&[SpecialPanelResponse::Lot(Some(93))])
        .unwrap();
    let u_headless = headless
        .step()
        .expect("headless step must complete cleanly");
    assert_eq!(
        u_headless.special_panels_answered,
        vec![
            (
                SpecialPanelRequest::SpellBook { caller: None },
                SpecialPanelResponse::Dismissed
            ),
            (
                SpecialPanelRequest::MagicTownLotPicker { via_blimp: false },
                SpecialPanelResponse::Lot(Some(93))
            ),
        ]
    );
    assert_eq!(headless.special_panels().magic_lot, 93);

    // 2. Interactive mode (`wait_for_answers`): tick 1 waits THREE times
    //    (wait #1: inline Spellbook from object 40, wait #2: ordinary dialog
    //    from object 40, wait #3: special panel kind 13 from object 41) across
    //    rollback, v9 save/restore, and build/travel pending-input guards!
    let mut interactive = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::parse("none").unwrap(),
    );
    interactive.wait_for_answers();

    // Wait #1: inline Spellbook (kind 12).
    assert_eq!(
        interactive.step().unwrap_err(),
        StepError::Asking { tick: 1 }
    );
    assert!(interactive.asking().is_none());
    assert_eq!(
        interactive
            .asking_special_panel()
            .expect("first wait must be inline Spellbook")
            .shown
            .request,
        SpecialPanelRequest::SpellBook { caller: None }
    );
    interactive
        .answer_special_panel(SpecialPanelResponse::Dismissed)
        .unwrap();

    // Wait #2: ordinary dialog (kind 0).
    assert_eq!(
        interactive.step().unwrap_err(),
        StepError::Asking { tick: 1 }
    );
    assert!(interactive.asking().is_some());
    assert!(interactive.asking_special_panel().is_none());

    // Answer ordinary dialog #2 -> replaying tick 1 now pauses at Wait #3 (special panel kind 13)!
    interactive.answer(2).unwrap();
    assert_eq!(
        interactive.step().unwrap_err(),
        StepError::Asking { tick: 1 }
    );
    assert!(interactive.asking().is_none());
    let sp = interactive
        .asking_special_panel()
        .expect("third wait in same tick must be MagicTownLotPicker");
    assert_eq!(
        sp.shown.request,
        SpecialPanelRequest::MagicTownLotPicker { via_blimp: false }
    );

    // Verify Build commit and Travel depart/return are blocked while special panel waits!
    assert!(matches!(
        interactive.build_commit_roof(&crate::build::RoofPlan {
            before_raw: None,
            before: crate::build::RoofState::default(),
            after: crate::build::RoofState::default(),
            valid: true,
        }),
        Err(OrderError::Asking)
    ));
    let db_path = std::env::temp_dir().join(format!(
        "sims-vm-special-panel-guard-{}.redb",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db_path);
    struct TempDbGuard(std::path::PathBuf);
    impl Drop for TempDbGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _db_guard = TempDbGuard(db_path.clone());
    let dummy_store = sims_sim::neighborhood_store::NeighborhoodStore::open(&db_path).unwrap();
    assert!(matches!(
        crate::travel::depart_to_destination(
            std::path::Path::new("."),
            &dummy_store,
            "UserData",
            &mut interactive,
            &crate::travel::TravelRequest::downtown(21, 0x1001),
        ),
        Err(crate::travel::TravelError::Lot(msg)) if msg.contains("special panel")
    ));
    let dummy_session = crate::travel::TravelSession {
        store_id: dummy_store.store_id(),
        neighborhood_id: "UserData".to_owned(),
        instance_id: 1,
        trip_id: 1,
        home_house: 5,
        home_family: 1,
        destination_house: 21,
        destination: crate::travel::TravelDestination::Downtown,
        transport: crate::travel::TravelTransport::DowntownCab,
        accommodation: crate::travel::VacationAccommodation::None,
        fare_paid: 50,
        departure_ticks: 0,
        departure_world_ticks: 0,
        departure_clock: (8, 0, 0),
        funds_before_fare: 1000,
        funds_at_arrival: 950,
        magic_coins_at_arrival: 0,
        leader_guid: 0x1001,
        travelers: Vec::new(),
    };
    assert!(matches!(
        crate::travel::return_from_destination(
            std::path::Path::new("."),
            &dummy_store,
            &dummy_session,
            &mut interactive,
            &[],
            Frames::parse("none").unwrap(),
        ),
        Err(crate::travel::TravelError::Lot(msg)) if msg.contains("special panel")
    ));

    // Save/restore v9 mid-second-wait and verify replay reproduces wait #2 & converges!
    let saved_bytes = interactive
        .save()
        .expect("v9 save mid-second-wait")
        .encode();
    let decoded = Saved::decode(&saved_bytes).expect("decode v9 save");
    let mut restored = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    restored.wait_for_answers();
    restored.restore(decoded).unwrap();
    assert_eq!(restored.step().unwrap_err(), StepError::Asking { tick: 1 });
    assert_eq!(
        restored.asking_special_panel().unwrap().shown.request,
        SpecialPanelRequest::MagicTownLotPicker { via_blimp: false }
    );

    interactive
        .answer_special_panel(SpecialPanelResponse::Lot(Some(93)))
        .unwrap();
    restored
        .answer_special_panel(SpecialPanelResponse::Lot(Some(93)))
        .unwrap();
    let u_live = interactive.step().unwrap();
    let u_restored = restored.step().unwrap();
    assert_eq!(
        u_live.special_panels_answered,
        u_restored.special_panels_answered
    );
    assert_eq!(interactive.world().hash(), restored.world().hash());
    assert_eq!(interactive.world().hash(), headless.world().hash());
}

#[test]
fn detach_coop_during_blocking_dialog_defers_manual_pause_mode_and_survives_failed_restore() {
    use sims_sim::Dialog;

    for (manual_pause, committed_buy, answer_before_detach) in [
        (true, true, false),
        (false, true, false),
        (true, false, true),
    ] {
        let (mut program, catalog, mut world) = run_expr_world();
        for chunk in 1..=4 {
            program
                .libraries
                .get_mut(&0)
                .unwrap()
                .definitions
                .insert(chunk, [0; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        world.dialogs.records.push(Dialog {
            caller: 40,
            operands: [0, 0, 0, 0, 0, 1, 0, 0],
            status: 0,
        });

        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let mut session = two_player_session(Some(10), Some(20));
        let ctx = CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap());
        lot.attach_coop_context(ctx).expect("attach");

        // Tick 1 opens the blocking dialog and freezes the VM on pre-tick state.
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
        assert!(!r1.stepped);
        let (dlg_id, _) = r1.opened_dialog.expect("blocking dialog opens");
        assert!(lot.asking().is_some());

        // Capture a valid snapshot blob while attached so we can later test
        // a failed snapshot restore (bad fingerprint) after detach.
        let snap_bytes = lot.coop_snapshot_bytes().expect("capture snapshot");
        let snap_session = session.clone();

        // Tick 2 commits manual pause, optional Buy switch, and optional
        // dialog answer while the blocking dialog keeps VM sync deferred.
        let mut cmds = Vec::new();
        let mut seq = 0u32;
        if manual_pause {
            cmds.push(StampedCommand {
                tick: Tick(2),
                sequence: seq,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: true },
            });
            seq += 1;
        }
        if committed_buy {
            cmds.push(StampedCommand {
                tick: Tick(2),
                sequence: seq,
                issuer: PlayerId(1),
                command: Command::SetMode {
                    mode: PlayerMode::Buy,
                },
            });
            seq += 1;
        }
        if answer_before_detach {
            cmds.push(StampedCommand {
                tick: Tick(2),
                sequence: seq,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: dlg_id,
                    answer: DialogAnswer {
                        status: 2,
                        bitmap_id: None,
                        text: None,
                    },
                },
            });
        }
        let b2 = TickBatch {
            epoch: session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: cmds,
        };
        let a2 = session.apply_batch(&b2).unwrap();
        let _ = lot.apply_coop_batch(&a2, &mut session).unwrap();
        assert_eq!(session.time.explicit_pause, manual_pause);
        assert_eq!(lot.mode(), PanelMode::Live);
        assert!(
            !lot.world().paused(),
            "global 17 must remain deferred while blocking dialog waits"
        );

        // Detach co-op carrying the local player's committed mode.
        let local_mode = Some(if committed_buy {
            PanelMode::Buy
        } else {
            PanelMode::Live
        });
        let _ = lot.detach_coop_with_local_mode(local_mode);
        assert!(lot.coop().is_none());
        assert!(
            !lot.world().paused(),
            "pre-tick world must stay unpaused so offline dialog replay executes"
        );
        assert_eq!(lot.has_answered_dialog(), answer_before_detach);

        // A failed rejoin snapshot restore (mismatched fingerprint) must
        // roll back cleanly WITHOUT erasing `deferred_offline_sync`.
        let bad_fp = StateFingerprint([0xEE; 32]);
        assert!(
            lot.restore_coop_snapshot_verified(&snap_bytes, snap_session, bad_fp)
                .is_err(),
            "mismatched fingerprint must fail and roll back"
        );
        assert!(lot.coop().is_none());

        // Saving and restoring before the interrupted dialog tick replays
        // must preserve `deferred_offline_sync` (both manual pause and mode).
        let pre_replay_saved = lot.save().expect("save before deferred replay").encode();
        lot.restore(
            crate::boot::save::Saved::decode(&pre_replay_saved).expect("decode pre-replay save"),
        )
        .expect("restore pre-replay save");
        assert_eq!(lot.has_answered_dialog(), answer_before_detach);
        assert!(!lot.world().paused());

        // Answer offline (if not already answered in co-op) and replay the
        // interrupted tick: deferred mode + manual pause must apply cleanly.
        if !answer_before_detach {
            // Restoring a save taken while `asking()` starts before the
            // asking tick, so stepping once re-opens the dialog (leaving
            // `deferred_offline_sync` intact) before answering.
            assert!(matches!(
                lot.step(),
                Err(crate::boot::StepError::Asking { .. })
            ));
            lot.answer(crate::Answer {
                status: 2,
                bitmap_id: None,
                text: None,
            })
            .expect("answer dialog offline");
        }
        assert!(lot.has_answered_dialog());
        let ticks_before = lot.ticks();
        lot.step().expect("replay answered dialog tick offline");
        assert!(!lot.has_answered_dialog());
        assert_eq!(
            lot.ticks(),
            ticks_before + 1,
            "answered dialog tick must replay cleanly offline"
        );
        assert_eq!(
            lot.world().paused(),
            manual_pause,
            "deferred manual pause={manual_pause} must apply right after dialog replay"
        );
        assert_eq!(
            lot.mode(),
            if committed_buy {
                PanelMode::Buy
            } else {
                PanelMode::Live
            },
            "deferred local mode (buy={committed_buy}) must apply right after dialog replay"
        );
        // Lot must now accept offline mode changes (no `OrderError::Asking`).
        lot.set_mode(PanelMode::Live)
            .expect("lot must be ready after answered dialog replay");
    }
}
