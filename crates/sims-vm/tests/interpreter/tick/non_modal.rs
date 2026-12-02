//! Non-modal and presented dialogs, and orphaned dialogs.

use super::*;

#[test]
fn play_mode_non_modal_choice_dialog_advances_caller_on_next_tick() {
    // LAMP tree:
    //   0: Dialog(kind = 0, flags = 0x80 => non-modal, !informs) -> true: 1, false: ERROR
    //   1: temps[0] := 42 -> 2
    //   2: Sleep(param 0) -> 2
    let non_modal_choice = [0, 0, 0, 0, 0, 0, 0, 0x80];
    let mut fx = lot(tree(vec![
        ins(36, 1, ERROR, non_modal_choice),
        assign(scope::TEMPS, 0, scope::LITERAL, 42, 2),
        ins(0, 2, ERROR, [0, 0, 0, 0, 0, 0, 0, 0]),
    ]));

    let mut play = Play::default();
    // Tick 1: LAMP yields on the non-modal dialog; end_of_update records ONE
    // Unsupported error and marks the record `FIRST` (2) so LAMP can consume it.
    let u1 = play_update(&mut fx, &mut play);
    assert!(u1.full);
    assert_eq!(u1.errors.len(), 1);
    assert_eq!(u1.errors[0].recovery, Recovery::Reset);
    assert_eq!(fx.world.dialogs.records.len(), 1);
    assert_eq!(fx.world.dialogs.records[0].status, 2); // FIRST

    // Tick 2: LAMP consumes `FIRST`, branches true, writes temps[0] = 42, and
    // marks the record `DONE` (cleaned up at end_of_update); zero new errors!
    let u2 = play_update(&mut fx, &mut play);
    assert!(u2.full, "{:?}", u2.errors);
    assert!(u2.errors.is_empty(), "{:?}", u2.errors);
    assert_eq!(fx.lamp().temps[0], 42);
    assert!(fx.world.dialogs.records.is_empty());
}

/// Play mode answers a non-modal text-entry dialog at once with an empty
/// text, kept at its own record's place: a modal text-entry dialog of the
/// same caller ahead of it keeps the text typed into it, read first.
#[test]
fn play_mode_keeps_an_empty_text_for_a_non_modal_text_entry_after_a_modal_one() {
    let mut fx = lot(asking(3, 0));
    let mut non_modal = dialog(3, 0);
    non_modal[7] |= 0x80;
    fx.world.dialogs.records = vec![
        Dialog {
            caller: LAMP,
            operands: dialog(3, 0),
            status: 0,
        },
        Dialog {
            caller: LAMP,
            operands: non_modal,
            status: 0,
        },
    ];
    let mut player = Answers::replay(&[Answer {
        status: 2,
        bitmap_id: None,
        text: Some("first".into()),
    }]);
    let tuning = tuning();
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let u = interpreter
        .lot_update_with(
            &mut fx.world,
            &tuning,
            &mut player,
            Some(&mut Play::default()),
        )
        .expect("play mode carries on");
    assert_eq!(u.errors.len(), 1, "the non-modal one is not presented");
    assert_eq!(
        fx.world.dialogs.texts,
        BTreeMap::from([(LAMP, vec!["first".to_owned(), String::new()])])
    );
    assert_eq!(fx.world.dialogs.take_text(LAMP).as_deref(), Some("first"));
}

/// Play mode with `SpecialPanels::present_non_modal` set and no co-op, as
/// `Lot::present_non_modal_dialogs` steps it.
fn presenting_update(fx: &mut Fixture, play: &mut Play) -> Update {
    let tuning = tuning();
    let panels = RefCell::new(SpecialPanels {
        present_non_modal: true,
        ..SpecialPanels::default()
    });
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.special_panels = Some(&panels);
    interpreter
        .lot_update_with(&mut fx.world, &tuning, &mut answers(&[]), Some(play))
        .expect("play mode carries on")
}

/// `0x436da0` with byte `0x69` clear: a non-modal choice dialog stays
/// shown while the game goes on. Its caller's next `Dialog` closes it and
/// makes it again (`0x437058`), so it is shown afresh every tick, until
/// the player's answer (`0x4370be`) reaches the caller.
#[test]
fn a_presented_non_modal_choice_waits_for_the_player_and_is_shown_again_each_tick() {
    let non_modal_two_buttons = [0, 0, 0, 0, 0, 1, 0, 0x80];
    let mut fx = lot(tree(vec![
        ins(36, 1, 2, non_modal_two_buttons),
        assign(scope::MY_DATA, 0, scope::LITERAL, 1, 3),
        assign(scope::MY_DATA, 0, scope::LITERAL, 2, 3),
        ins(0, 3, 3, [0; 8]),
    ]));
    let mut play = Play::default();
    for tick in 0..3 {
        let u = presenting_update(&mut fx, &mut play);
        assert!(u.errors.is_empty(), "tick {tick}: {:?}", u.errors);
        assert!(u.answered.is_empty(), "nothing answers it");
        assert_eq!(u.non_modal_shown, vec![LAMP], "tick {tick}");
        assert_eq!(
            fx.world.dialogs.records,
            vec![Dialog {
                caller: LAMP,
                operands: non_modal_two_buttons,
                status: 1,
            }],
            "tick {tick}: one shown record, made again"
        );
        assert_eq!(fx.lamp().stack[0].node, 0, "the lamp still waits");
        assert_eq!(fx.lamp().data[0], 0);
    }
    // The player presses the second button between updates
    // (`Lot::answer_non_modal`): the lamp takes the false branch.
    fx.world.dialogs.records[0].status = 3;
    let u = presenting_update(&mut fx, &mut play);
    assert!(u.non_modal_shown.is_empty());
    assert_eq!(fx.lamp().data[0], 2);
    assert!(fx.world.dialogs.records.is_empty());
}

/// Without the setting, play mode answers a non-modal dialog at once, and
/// strict mode stops at one, as before; co-op keeps answering it at once
/// with the setting on.
#[test]
fn without_presenting_a_non_modal_dialog_is_handled_as_before() {
    let non_modal_choice = [0, 0, 0, 0, 0, 0, 0, 0x80];
    let program = || {
        tree(vec![
            ins(36, 1, ERROR, non_modal_choice),
            ins(0, 1, ERROR, [0; 8]),
        ])
    };
    // Strict, with the setting on: still unsupported.
    let mut fx = lot(program());
    let panels = RefCell::new(SpecialPanels {
        present_non_modal: true,
        ..SpecialPanels::default()
    });
    assert!(matches!(
        update_with_panels(&mut fx, &panels, &mut answers(&[])),
        Err(TickError::Unsupported(_))
    ));
    // Play, setting off: answered at once with the first button.
    let mut fx = lot(program());
    let u = play_update(&mut fx, &mut Play::default());
    assert!(u.non_modal_shown.is_empty());
    assert_eq!(u.errors.len(), 1);
    assert_eq!(fx.world.dialogs.records[0].status, 2);
    // Play with co-op attached and the setting off: shown, as every
    // peer must do the same whatever its own setting.
    let mut fx = lot(program());
    let tuning = tuning();
    let coop = RefCell::new(sims_vm::CoopVmContext::new(sims_net::SessionState::new(
        "Host",
        None,
        sims_net::SessionConfig::default(),
    )));
    let off = RefCell::new(SpecialPanels::default());
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.special_panels = Some(&off);
    interpreter.coop = Some(&coop);
    let u = interpreter
        .lot_update_with(
            &mut fx.world,
            &tuning,
            &mut answers(&[]),
            Some(&mut Play::default()),
        )
        .unwrap();
    assert_eq!(u.non_modal_shown, vec![LAMP]);
    assert_eq!(fx.world.dialogs.records[0].status, 1);
}

/// An informing non-modal dialog does not hold its caller: the record
/// stays shown until the player closes it (`0x4370be` sets it done).
#[test]
fn a_presented_informing_non_modal_dialog_stays_until_closed() {
    let informs = [0, 0, 0, 0, 0, 0, 0, 0x81];
    let mut fx = lot(tree(vec![
        ins(36, 1, ERROR, informs),
        assign(scope::MY_DATA, 0, scope::LITERAL, 5, 2),
        ins(0, 2, 2, [0; 8]),
    ]));
    let mut play = Play::default();
    let u = presenting_update(&mut fx, &mut play);
    assert_eq!(u.non_modal_shown, vec![LAMP]);
    assert_eq!(fx.lamp().data[0], 5, "the caller went on");
    let u = presenting_update(&mut fx, &mut play);
    assert!(u.non_modal_shown.is_empty(), "not shown again");
    assert_eq!(fx.world.dialogs.records[0].status, 1);
    fx.world.dialogs.records[0].status = 5;
    presenting_update(&mut fx, &mut play);
    assert!(fx.world.dialogs.records.is_empty());
}

#[test]
fn play_mode_cleans_orphaned_dialogs_from_held_children_and_removal_callbacks() {
    use sims_formats::execution::ObjectFunction;
    use sims_formats::saved_objects::Slot;

    let mut fx = lot(sleeper());
    fx.world.size = 64;
    let empty_grid = || sims_formats::lot::Array {
        width: 64,
        height: 64,
        stride: 2,
        encoding: 0,
        data: vec![0; 64 * 64 * 2],
    };
    fx.world.arrays.insert(3, empty_grid());
    fx.world.arrays.insert(103, empty_grid());
    fx.world.rooms.map = [vec![0; 64 * 64], vec![0; 64 * 64]];
    fx.world.rooms.rooms.insert(
        0,
        sims_sim::rooms::Room {
            outdoors: true,
            ..Default::default()
        },
    );
    // LAMP's Reset tree (4097) posts an informing dialog owned by LAMP itself
    // (operand 7 bit 0 = 1) and succeeds cleanly (`RETURN_TRUE`).
    fx.add(
        LAMP_FILE,
        4097,
        tree(vec![ins(36, RETURN_TRUE, ERROR, [0, 0, 0, 0, 0, 0, 0, 1])]),
    );
    let callbacks = [0, 4096, 0, 4097].map(|action| ObjectFunction {
        condition: 0,
        action,
    });
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .callbacks
        .insert(128, callbacks.to_vec());

    // Held child 91 sits in LAMP's slot 1 and owns an unanswered NEW dialog.
    let mut child = fx.lamp().clone();
    child.id = 91;
    child.position = [-16, -16, 1];
    child.data[2] = LAMP as i16;
    child.data[3] = 0;
    child.data[14] = 1;
    child.data[26] = LAMP as i16;
    child.slots = vec![Slot {
        unknown: 0,
        object: 0,
    }];
    child.set_countdown(5);
    fx.world.objects.insert(91, child);
    fx.world.order.push(91);

    let lamp = fx.lamp_mut();
    lamp.set_countdown(5);
    lamp.position = [-16, -16, 1];
    lamp.data[2] = 0;
    lamp.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 91,
        },
    ];
    // Pre-existing SHOWN dialog on held child 91 (not LAMP!) plus an already-
    // orphaned dialog on non-existent object 999.
    fx.world.dialogs.records.push(Dialog {
        caller: 91,
        operands: dialog(0, 0),
        status: 1, // SHOWN
    });
    fx.world.dialogs.records.push(Dialog {
        caller: 999,
        operands: dialog(0, 0),
        status: 0, // NEW
    });
    fx.world.removals = vec![LAMP];

    let mut play = Play::default();
    let u1 = play_update(&mut fx, &mut play);
    assert!(u1.full);
    assert!(u1.errors.is_empty(), "{:?}", u1.errors);
    assert!(!fx.world.objects.contains_key(&LAMP));
    assert!(!fx.world.objects.contains_key(&91));
    // All orphaned dialogs (from 999, held child 91, and LAMP's own RESET
    // callback) must be gone so the next tick never prompts for a dead object.
    assert!(
        fx.world.dialogs.records.is_empty(),
        "orphaned dialogs survived: {:?}",
        fx.world.dialogs.records
    );
    let u2 = play_update(&mut fx, &mut play);
    assert!(u2.full && u2.errors.is_empty());
}
