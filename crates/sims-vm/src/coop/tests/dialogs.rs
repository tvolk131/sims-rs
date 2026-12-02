//! Blocking, non-modal and text-entry dialogs in co-op, and frozen dialog replays.

use super::*;

#[test]
fn blocking_dialog_same_batch_valid_answer_frozen_replay_and_snapshot() {
    use sims_sim::Dialog;
    // Build a synthetic non-tutorial lot with a pending 2-button modal
    // dialog record on object 40 (offers statuses [2, 3], kind 1).
    let (mut program, catalog, mut world) = run_expr_world();
    // Give object 40 a definition so scheduler/end-of-update handles it cleanly.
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
    // Push a NEW modal Yes/No dialog (kind 1, modal bit 7 clear, non-inform bit 0 clear).
    world.dialogs.records.push(Dialog {
        caller: 40,
        operands: [0, 0, 0, 0, 0, 1, 0, 0],
        status: 0,
    });

    let mut host_lot = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::parse("none").unwrap(),
    );
    let mut peer_lot = synthetic_coop_lot(
        program,
        catalog,
        world,
        Frames::default(), // intentionally different local schedule!
    );

    let mut session = two_player_session(Some(10), Some(20));
    let host_ctx = CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap());
    host_lot.attach_coop_context(host_ctx).expect("attach host");

    // Tick 1: stepping hits the non-tutorial blocking dialog and freezes `FrozenDialogTick`.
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
    let r1 = host_lot.apply_coop_batch(&a1, &mut session).unwrap();
    assert!(!r1.stepped);
    let (dlg_id, shown) = r1.opened_dialog.expect("blocking dialog opens");
    assert_eq!(shown.answers, &[2, 3]);
    assert!(session.is_paused());

    // Intervening changes while the dialog waits: Free Will + selection + camera rotation.
    let b2 = TickBatch {
        epoch: session.epoch,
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
                command: Command::SelectPerson { sim_id: Some(30) },
            },
            StampedCommand {
                tick: Tick(2),
                sequence: 2,
                issuer: PlayerId(2),
                command: Command::SetCameraRotation {
                    rotation: CameraRotation::WEST,
                },
            },
        ],
    };
    let a2 = session.apply_batch(&b2).unwrap();
    let r2 = host_lot.apply_coop_batch(&a2, &mut session).unwrap();
    assert!(!r2.stepped);
    // Pre-tick world must stay untouched while frozen (Free Will still 0/original!).
    assert_eq!(host_lot.world().globals[GLOBAL_FREE_WILL], 1);

    // Mid-dialog snapshot restore onto peer with DIFFERENT local `Frames`:
    let snap = host_lot.coop_snapshot_bytes().expect("mid-dialog snap");
    let fp2 = host_lot.coop_state_fingerprint(&session);
    peer_lot
        .restore_coop_snapshot_verified(&snap, session.clone(), fp2)
        .expect("verified mid-dialog restore");
    assert!(peer_lot.asking().is_some());
    assert_eq!(
        peer_lot.coop().unwrap().frames,
        Frames::parse("none").unwrap()
    );

    // Tick 3: invalid answer (status 99) from Host followed by VALID answer (status 3)
    // from Peer in the SAME batch, PLUS explicit pause so replay waits!
    let mut peer_session = session.clone();
    let b3 = TickBatch {
        epoch: session.epoch,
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
                command: Command::SetPaused { paused: true },
            },
            StampedCommand {
                tick: Tick(3),
                sequence: 1,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: dlg_id,
                    answer: sims_net::DialogAnswer {
                        status: 99,
                        bitmap_id: None,
                        text: None,
                    },
                },
            },
            StampedCommand {
                tick: Tick(3),
                sequence: 2,
                issuer: PlayerId(2),
                command: Command::AnswerBlockingDialog {
                    dialog_id: dlg_id,
                    answer: sims_net::DialogAnswer {
                        status: 3,
                        bitmap_id: None,
                        text: None,
                    },
                },
            },
        ],
    };
    let a3_h = session.apply_batch(&b3).unwrap();
    let a3_p = peer_session.apply_batch(&b3).unwrap();
    let r3_h = host_lot.apply_coop_batch(&a3_h, &mut session).unwrap();
    let r3_p = peer_lot.apply_coop_batch(&a3_p, &mut peer_session).unwrap();
    assert!(!r3_h.stepped, "explicit pause holds replay until unpaused");
    assert!(matches!(
        r3_h.command_results[1].1,
        CoopCommandStatus::Refused(_)
    ));
    assert!(matches!(
        r3_h.command_results[2].1,
        CoopCommandStatus::DialogAnswered {
            winner: PlayerId(2),
            ..
        }
    ));
    assert_eq!(r3_h.state_fingerprint, r3_p.state_fingerprint);
    assert!(session.open_dialogs.is_empty());

    // Answered-but-paused snapshot restore must also match bit-for-bit!
    let snap_ans = host_lot.coop_snapshot_bytes().expect("answered snap");
    let mut joiner = synthetic_coop_lot(
        host_lot.program.clone(),
        host_lot.catalog.clone(),
        World::empty(),
        Frames::default(),
    );
    joiner
        .restore_coop_snapshot_verified(&snap_ans, session.clone(), r3_h.state_fingerprint)
        .expect("answered-but-paused snapshot restore");

    // Tick 4: unpause -> replay runs with frozen pre-tick context, then applies
    // deferred Free Will (false) and preserves Peer 2's intervening selection (30)!
    let mut joiner_session = session.clone();
    let b4 = TickBatch {
        epoch: session.epoch,
        tick: Tick(4),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: vec![StampedCommand {
            tick: Tick(4),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::SetPaused { paused: false },
        }],
    };
    let a4_h = session.apply_batch(&b4).unwrap();
    let a4_p = peer_session.apply_batch(&b4).unwrap();
    let a4_j = joiner_session.apply_batch(&b4).unwrap();
    let r4_h = host_lot.apply_coop_batch(&a4_h, &mut session).unwrap();
    let r4_p = peer_lot.apply_coop_batch(&a4_p, &mut peer_session).unwrap();
    let r4_j = joiner.apply_coop_batch(&a4_j, &mut joiner_session).unwrap();
    assert!(r4_h.stepped && r4_p.stepped && r4_j.stepped);
    assert_eq!(r4_h.state_fingerprint, r4_p.state_fingerprint);
    assert_eq!(r4_h.state_fingerprint, r4_j.state_fingerprint);
    assert_eq!(
        host_lot.world().globals[GLOBAL_FREE_WILL],
        0,
        "deferred Free Will change must apply once dialog replay completes"
    );
    assert_eq!(
        session.players[&PlayerId(2)].selected_sim,
        Some(30),
        "intervening selection must be preserved after replay"
    );
}

/// `Command::AnswerNonModalDialog`: co-op play mode shows a dialog that
/// does not stop the game, and every peer answers the same record, once,
/// between the same two ticks.
#[test]
fn a_non_modal_dialog_is_shown_in_co_op_and_answered_once_by_command() {
    use sims_sim::Dialog;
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
    // A NEW non-modal Yes/No dialog (kind 1, operand 7 bit 7 set).
    let operands = [0, 0, 0, 0, 0, 1, 0, 0x80];
    world.dialogs.records.push(Dialog {
        caller: 40,
        operands,
        status: 0,
    });
    let frames = || Frames::parse("none").unwrap();
    let mut host_lot =
        synthetic_coop_lot(program.clone(), catalog.clone(), world.clone(), frames());
    let mut peer_lot = synthetic_coop_lot(program, catalog, world, frames());
    let mut session = two_player_session(Some(10), Some(20));
    let mut peer_session = session.clone();
    for lot in [&mut host_lot, &mut peer_lot] {
        lot.attach_coop_context(
            CoopVmContext::new(session.clone())
                .with_frames(frames())
                .with_play_mode(true),
        )
        .expect("attach");
    }
    let epoch = session.epoch;
    let batch = |tick: u64, commands: Vec<(u32, Command)>| TickBatch {
        epoch,
        tick: Tick(tick),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: commands
            .into_iter()
            .enumerate()
            .map(|(sequence, (player, command))| StampedCommand {
                tick: Tick(tick),
                sequence: sequence as u32,
                issuer: PlayerId(player),
                command,
            })
            .collect(),
    };
    let answer = |operands: [u8; 8], status: u8| Command::AnswerNonModalDialog {
        caller: 40,
        operands,
        answer: sims_net::DialogAnswer {
            status,
            bitmap_id: None,
            text: None,
        },
    };

    // Tick 1 shows it and goes on: no blocking dialog opens.
    let b1 = batch(1, Vec::new());
    let r1_h = host_lot
        .apply_coop_batch(&session.apply_batch(&b1).unwrap(), &mut session)
        .unwrap();
    let r1_p = peer_lot
        .apply_coop_batch(&peer_session.apply_batch(&b1).unwrap(), &mut peer_session)
        .unwrap();
    assert!(r1_h.stepped && r1_h.opened_dialog.is_none());
    assert_eq!(r1_h.update.as_ref().unwrap().non_modal_shown, vec![40]);
    assert_eq!(r1_h.state_fingerprint, r1_p.state_fingerprint);
    assert_eq!(host_lot.non_modal_dialogs().len(), 1);
    // Outside the command, a peer cannot answer it alone.
    assert_eq!(
        host_lot.answer_non_modal(40, 2, None),
        Err(NonModalAnswerError::Coop)
    );

    // Tick 2: an answer for other operands (a record since replaced) is
    // ignored, one the dialog does not offer is refused, the peer's
    // answer wins, and the host's later one finds it answered.
    let stale = [0, 0, 0, 0, 7, 1, 0, 0x80];
    let b2 = batch(
        2,
        vec![
            (1, answer(stale, 2)),
            (1, answer(operands, 4)),
            (2, answer(operands, 3)),
            (1, answer(operands, 2)),
        ],
    );
    let r2_h = host_lot
        .apply_coop_batch(&session.apply_batch(&b2).unwrap(), &mut session)
        .unwrap();
    let r2_p = peer_lot
        .apply_coop_batch(&peer_session.apply_batch(&b2).unwrap(), &mut peer_session)
        .unwrap();
    let statuses: Vec<_> = r2_h
        .command_results
        .iter()
        .map(|(_, s)| s.clone())
        .collect();
    assert_eq!(
        statuses[0],
        CoopCommandStatus::IgnoredBySession(CommandIgnoreReason::DialogAlreadyAnswered)
    );
    assert!(matches!(statuses[1], CoopCommandStatus::Refused(_)));
    assert_eq!(statuses[2], CoopCommandStatus::Applied);
    assert_eq!(
        statuses[3],
        CoopCommandStatus::IgnoredBySession(CommandIgnoreReason::DialogAlreadyAnswered)
    );
    assert_eq!(
        statuses,
        r2_p.command_results
            .iter()
            .map(|(_, s)| s.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(r2_h.state_fingerprint, r2_p.state_fingerprint);
    assert!(host_lot.non_modal_dialogs().is_empty());
    assert!(
        host_lot
            .world()
            .dialogs
            .records
            .iter()
            .all(|r| r.status != 1),
        "the peer's answer took the record"
    );
}

/// Two text-entry dialogs that do not stop the game, answered by
/// command with different text: every peer keeps each caller's own
/// text, the fingerprint holds them, and a joiner's snapshot carries
/// them (`Saved` format 14).
#[test]
fn each_text_entry_answer_in_co_op_keeps_its_own_text_on_every_peer() {
    use sims_sim::Dialog;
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
    // Two NEW non-modal text fields (kind 3, operand 7 bit 7 set).
    let operands = [0, 0, 0, 0, 0, 3, 0, 0x80];
    for caller in [30, 40] {
        world.dialogs.records.push(Dialog {
            caller,
            operands,
            status: 0,
        });
    }
    let frames = || Frames::parse("none").unwrap();
    let mut host_lot =
        synthetic_coop_lot(program.clone(), catalog.clone(), world.clone(), frames());
    let mut peer_lot = synthetic_coop_lot(program.clone(), catalog.clone(), world, frames());
    let mut session = two_player_session(Some(10), Some(20));
    let mut peer_session = session.clone();
    for lot in [&mut host_lot, &mut peer_lot] {
        lot.attach_coop_context(
            CoopVmContext::new(session.clone())
                .with_frames(frames())
                .with_play_mode(true),
        )
        .expect("attach");
    }
    let epoch = session.epoch;
    let batch = |tick: u64, commands: Vec<(u32, Command)>| TickBatch {
        epoch,
        tick: Tick(tick),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: commands
            .into_iter()
            .enumerate()
            .map(|(sequence, (player, command))| StampedCommand {
                tick: Tick(tick),
                sequence: sequence as u32,
                issuer: PlayerId(player),
                command,
            })
            .collect(),
    };
    let answer = |caller: u16, text: &str| Command::AnswerNonModalDialog {
        caller,
        operands,
        answer: sims_net::DialogAnswer {
            status: 2,
            bitmap_id: None,
            text: Some(text.to_owned()),
        },
    };
    let mut step = |tick: u64, commands: Vec<(u32, Command)>| {
        let b = batch(tick, commands);
        let h = host_lot
            .apply_coop_batch(&session.apply_batch(&b).unwrap(), &mut session)
            .unwrap();
        let p = peer_lot
            .apply_coop_batch(&peer_session.apply_batch(&b).unwrap(), &mut peer_session)
            .unwrap();
        assert_eq!(h.state_fingerprint, p.state_fingerprint);
        h.command_results
            .into_iter()
            .map(|(_, s)| s)
            .collect::<Vec<_>>()
    };
    assert!(step(1, Vec::new()).is_empty());
    assert_eq!(
        step(2, vec![(2, answer(40, "Bob")), (1, answer(30, "Ann"))]),
        [CoopCommandStatus::Applied, CoopCommandStatus::Applied]
    );
    let texts = BTreeMap::from([(30, vec!["Ann".to_owned()]), (40, vec!["Bob".to_owned()])]);
    assert_eq!(host_lot.world().dialogs.texts, texts);
    assert_eq!(peer_lot.world().dialogs.texts, texts);
    // The global is untouched until a caller reads its answer.
    assert_eq!(host_lot.last_dialog_text(), "");

    // A joiner restores both texts from the snapshot, and the
    // fingerprint holds them: one text changed, it differs.
    let fingerprint = host_lot.coop_state_fingerprint(&session);
    let snap = host_lot.coop_snapshot_bytes().expect("snapshot");
    let mut joiner = synthetic_coop_lot(program.clone(), catalog.clone(), World::empty(), frames());
    joiner
        .restore_coop_snapshot_verified(&snap, session.clone(), fingerprint)
        .expect("restore with the texts");
    assert_eq!(joiner.world().dialogs.texts, texts);
    let hash = joiner.coop_world_hash();
    joiner
        .world
        .dialogs
        .texts
        .insert(40, vec!["Bea".to_owned()]);
    assert_ne!(joiner.coop_world_hash(), hash, "the fingerprint holds them");
}

/// `Command::AnswerNonModalPrompt`: a prompt keeps its identity while
/// it is shown, the same record asked again after an answer is a new
/// prompt, a late answer to the old one is ignored on every peer, and
/// the table travels in the co-op snapshot and the fingerprint.
#[test]
fn a_late_answer_does_not_reach_the_same_prompt_asked_again() {
    use sims_sim::Dialog;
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
    // The same non-modal Yes/No prompt twice: once answered, the
    // second is what its caller asking again leaves shown.
    let operands = [0, 0, 0, 0, 0, 1, 0, 0x80];
    for _ in 0..2 {
        world.dialogs.records.push(Dialog {
            caller: 40,
            operands,
            status: 0,
        });
    }
    let frames = || Frames::parse("none").unwrap();
    let mut host_lot =
        synthetic_coop_lot(program.clone(), catalog.clone(), world.clone(), frames());
    let mut peer_lot = synthetic_coop_lot(program.clone(), catalog.clone(), world, frames());
    let mut session = two_player_session(Some(10), Some(20));
    let mut peer_session = session.clone();
    for lot in [&mut host_lot, &mut peer_lot] {
        lot.attach_coop_context(
            CoopVmContext::new(session.clone())
                .with_frames(frames())
                .with_play_mode(true),
        )
        .expect("attach");
        assert_eq!(
            lot.coop_non_modal_prompt(40, operands),
            None,
            "not shown yet"
        );
    }
    let epoch = session.epoch;
    let batch = |tick: u64, commands: Vec<(u32, Command)>| TickBatch {
        epoch,
        tick: Tick(tick),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: commands
            .into_iter()
            .enumerate()
            .map(|(sequence, (player, command))| StampedCommand {
                tick: Tick(tick),
                sequence: sequence as u32,
                issuer: PlayerId(player),
                command,
            })
            .collect(),
    };
    let answer = |prompt: u64, status: u8| Command::AnswerNonModalPrompt {
        prompt,
        caller: 40,
        operands,
        answer: sims_net::DialogAnswer {
            status,
            bitmap_id: None,
            text: None,
        },
    };
    type Peer<'a> = (&'a mut Lot, &'a mut SessionState);
    let run = |host: Peer<'_>, peer: Peer<'_>, tick: u64, commands: Vec<(u32, Command)>| {
        let (host_lot, session) = host;
        let (peer_lot, peer_session) = peer;
        let b = batch(tick, commands);
        let h = host_lot
            .apply_coop_batch(&session.apply_batch(&b).unwrap(), session)
            .unwrap();
        let p = peer_lot
            .apply_coop_batch(&peer_session.apply_batch(&b).unwrap(), peer_session)
            .unwrap();
        assert_eq!(h.state_fingerprint, p.state_fingerprint);
        let statuses: Vec<_> = h.command_results.iter().map(|(_, s)| s.clone()).collect();
        let peer: Vec<_> = p.command_results.iter().map(|(_, s)| s.clone()).collect();
        assert_eq!(statuses, peer);
        (
            statuses,
            host_lot.coop_non_modal_prompt(40, operands),
            host_lot.world().dialogs.records.clone(),
        )
    };
    let ignored = CoopCommandStatus::IgnoredBySession(CommandIgnoreReason::DialogAlreadyAnswered);

    // Tick 1 shows both; the caller's first is its prompt.
    let (_, first, _) = run(
        (&mut host_lot, &mut session),
        (&mut peer_lot, &mut peer_session),
        1,
        Vec::new(),
    );
    let first = first.expect("a prompt");
    // Tick 2: a prompt never given is ignored; the shown one keeps its
    // identity across a tick that answers nothing.
    let (statuses, kept, _) = run(
        (&mut host_lot, &mut session),
        (&mut peer_lot, &mut peer_session),
        2,
        vec![(2, answer(first + 7, 3))],
    );
    assert_eq!(statuses, vec![ignored.clone()]);
    assert_eq!(kept, Some(first));
    // Tick 3: the host's answer wins; the peer's in the same batch, for
    // the prompt it saw, finds it answered; the record asked again is
    // a new prompt once the tick runs.
    let (statuses, second, records) = run(
        (&mut host_lot, &mut session),
        (&mut peer_lot, &mut peer_session),
        3,
        vec![(1, answer(first, 2)), (2, answer(first, 3))],
    );
    assert_eq!(statuses, vec![CoopCommandStatus::Applied, ignored.clone()]);
    let second = second.expect("the prompt asked again");
    assert_ne!(second, first);
    assert_eq!(records.iter().map(|r| r.status).collect::<Vec<_>>(), [2, 1]);
    // Tick 4: the peer's late answer to the first prompt does not
    // answer the same record asked again.
    let (statuses, still, records) = run(
        (&mut host_lot, &mut session),
        (&mut peer_lot, &mut peer_session),
        4,
        vec![(2, answer(first, 3))],
    );
    assert_eq!(statuses, vec![ignored]);
    assert_eq!(still, Some(second));
    assert_eq!(records.iter().map(|r| r.status).collect::<Vec<_>>(), [2, 1]);

    // A joiner restores the table from the snapshot, and the
    // fingerprint (which holds it) matches.
    let fingerprint = host_lot.coop_state_fingerprint(&session);
    let snap = host_lot.coop_snapshot_bytes().expect("snapshot");
    let mut joiner = synthetic_coop_lot(program.clone(), catalog.clone(), World::empty(), frames());
    joiner
        .restore_coop_snapshot_verified(&snap, session.clone(), fingerprint)
        .expect("restore with the prompt table");
    assert_eq!(joiner.coop_non_modal_prompt(40, operands), Some(second));
    // Without the table (a snapshot written before it), it is rebuilt
    // from the shown records, with numbers of its own.
    let envelope_len = snap.len()
        - postcard::to_allocvec(&host_lot.coop.as_ref().unwrap().non_modal_prompts)
            .unwrap()
            .len();
    let mut old = synthetic_coop_lot(program, catalog, World::empty(), frames());
    old.restore_coop_snapshot(&snap[..envelope_len], session.clone())
        .expect("restore without the prompt table");
    assert_eq!(old.coop_non_modal_prompt(40, operands), Some(1));
    assert_ne!(
        old.coop_world_hash(),
        joiner.coop_world_hash(),
        "the fingerprint holds the table"
    );

    // The answer to the prompt shown is taken.
    let (statuses, gone, records) = run(
        (&mut host_lot, &mut session),
        (&mut peer_lot, &mut peer_session),
        5,
        vec![(2, answer(second, 3))],
    );
    assert_eq!(statuses, vec![CoopCommandStatus::Applied]);
    assert_eq!(gone, None);
    assert_eq!(records.iter().map(|r| r.status).collect::<Vec<_>>(), [2, 3]);
}

#[test]
fn frozen_dialog_replay_preserves_intervening_reselection_and_idle_speed() {
    use sims_sim::Dialog;
    let (mut program, catalog, mut world) = run_expr_world();
    // Residential zoning so `World::idle_speed(true)` transitions
    // `(globals[16], globals[18])` from `(760, -1)` to `(1000, 760)` when
    // all Sims are sleeping (`motives[11] < 0`).
    world.globals[10] = 5;
    world.globals[18] = -1;
    program.zoning.insert(5, 1);
    // Tree 4100 on Sim 20:
    //   0: `Global[3] := 30` (script rewrites everyone who had Sim 20 selected -> Sim 30)
    //   1: `Sleep(Parameter[0])` (yield cleanly so the outermost thread never returns)
    program.libraries.get_mut(&0).unwrap().behaviors.insert(
        4100,
        Behavior {
            format: 0x8002,
            kind: 0,
            args: 1,
            locals: 0,
            revision: 0,
            instructions: vec![
                Instruction {
                    opcode: 2,
                    on_true: 1,
                    on_false: 0xff,
                    operands: [3, 0, 30, 0, 0, 5, 6, 7],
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
        program
            .libraries
            .get_mut(&0)
            .unwrap()
            .definitions
            .insert(chunk, [0; crate::DEFINITION_WORDS]);
    }
    for obj in world.objects.values_mut() {
        obj.registry_word = Some(0);
        obj.set_flags(SCHEDULER_READY, false);
        if let Some(person) = obj.person.as_mut() {
            person.motives[11] = -10.0;
        }
    }
    // Object 40 runs Tree 4100 (with `stack_object = 20`) during the tick
    // that also opens a dialog.
    {
        let obj40 = world.objects.get_mut(&40).unwrap();
        obj40.registry_word = Some(0);
        obj40.set_countdown(-1);
        obj40.set_flags(SCHEDULER_READY, true);
        assert_ne!(obj40.flags() & SCHEDULER_READY, 0);
        obj40.stack.push(Frame {
            tree: 4100,
            node: 0,
            stack_object: 20,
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

    let mut host_lot = synthetic_coop_lot(
        program.clone(),
        catalog.clone(),
        world.clone(),
        Frames::parse("none").unwrap(),
    );
    let mut peer_lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());

    // Both Peer 2 and Peer 3 start on Sim 20.
    let mut session = two_player_session(Some(10), Some(20));
    session.players.insert(
        PlayerId(3),
        sims_net::PerPlayerState {
            player_id: PlayerId(3),
            name: "Carol".to_string(),
            role: PlayerRole::Peer,
            mode: PlayerMode::Live,
            selected_sim: Some(20),
            camera_rotation: CameraRotation::EAST,
            endpoint_hint: None,
            transport_addr: None,
        },
    );
    host_lot
        .attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");
    assert_eq!(host_lot.world().globals[16], 760);

    // Tick 1: dialog opens -> pre-tick context frozen.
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
    let r1 = host_lot.apply_coop_batch(&a1, &mut session).unwrap();
    let (dlg_id, _) = r1.opened_dialog.expect("dialog opens");

    // Tick 2: Peer 2 switches 20 -> 30 -> 20 (back to original `pre_sel == Some(20)`!),
    // Peer 3 issues NO SelectPerson, and NO SetSpeed command is issued.
    let b2 = TickBatch {
        epoch: session.epoch,
        tick: Tick(2),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: vec![
            StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(2),
                command: Command::SelectPerson { sim_id: Some(30) },
            },
            StampedCommand {
                tick: Tick(2),
                sequence: 1,
                issuer: PlayerId(2),
                command: Command::SelectPerson { sim_id: Some(20) },
            },
        ],
    };
    let a2 = session.apply_batch(&b2).unwrap();
    let r2 = host_lot.apply_coop_batch(&a2, &mut session).unwrap();
    assert!(!r2.stepped);

    // Snapshot mid-dialog -> joiner must preserve `intervening_selections`.
    let snap = host_lot.coop_snapshot_bytes().unwrap();
    peer_lot
        .restore_coop_snapshot_verified(&snap, session.clone(), r2.state_fingerprint)
        .expect("mid-dialog snapshot restore with intervening_selections");

    // Tick 3: answer dialog -> tick replays Tree 4100 (rewriting Global 3 -> 30)
    // and runs `World::idle_speed(true)` (`globals[16] = 1000`, `globals[18] = 760`).
    let mut peer_session = session.clone();
    let b3 = TickBatch {
        epoch: session.epoch,
        tick: Tick(3),
        pacing_hint_ms: 0,
        host_fingerprint: None,
        stamped_command_seqs: BTreeMap::new(),
        stamped_focus_acquire_seqs: BTreeMap::new(),
        commands: vec![StampedCommand {
            tick: Tick(3),
            sequence: 0,
            issuer: PlayerId(1),
            command: Command::AnswerBlockingDialog {
                dialog_id: dlg_id,
                answer: sims_net::DialogAnswer {
                    status: 2,
                    bitmap_id: None,
                    text: None,
                },
            },
        }],
    };
    let a3_h = session.apply_batch(&b3).unwrap();
    let a3_p = peer_session.apply_batch(&b3).unwrap();
    let r3_h = host_lot.apply_coop_batch(&a3_h, &mut session).unwrap();
    let r3_p = peer_lot.apply_coop_batch(&a3_p, &mut peer_session).unwrap();
    assert!(r3_h.stepped && r3_p.stepped);
    assert_eq!(r3_h.state_fingerprint, r3_p.state_fingerprint);
    assert_eq!(
        session.players[&PlayerId(2)].selected_sim,
        Some(20),
        "replayed script must NOT overwrite Peer 2's explicit intervening re-selection of Sim 20"
    );
    assert_eq!(
        session.players[&PlayerId(3)].selected_sim,
        Some(30),
        "replayed script MUST still update Peer 3 who issued no intervening SelectPerson"
    );
    assert_eq!(
        host_lot.world().globals[16],
        1000,
        "replay without SetSpeed must preserve residential idle-speed Global 16 (1000)"
    );
    assert_eq!(
        host_lot.world().globals[18],
        760,
        "replay without SetSpeed must preserve residential idle-speed return Global 18 (760)"
    );
}
