//! The Dialog primitive answered at the end of the update: buttons, text
//! entry and informing dialogs.

use super::*;

#[test]
fn a_one_button_dialog_yields_is_answered_at_the_end_of_the_update_and_then_returns_true() {
    let mut fx = lot(asking(0, 0));
    let mut player = answers(&[]);
    let first = update(&mut fx, &mut player).unwrap();
    // The lamp asked and yielded on the Dialog; the registry showed the
    // record and the only button answered it.
    assert_eq!(first.answered, vec![(LAMP, 2)]);
    assert_eq!(fx.lamp().stack[0].node, 0);
    assert_eq!(
        fx.world.dialogs.records,
        vec![Dialog {
            caller: LAMP,
            operands: dialog(0, 0),
            status: 2
        }]
    );
    // Next tick the Dialog reads the answer, takes the true branch, and
    // the record is done; the registry destroys it.
    let second = update(&mut fx, &mut player).unwrap();
    assert!(second.answered.is_empty());
    assert_eq!(fx.lamp().data[0], 1);
    assert!(fx.world.dialogs.records.is_empty());
}

#[test]
fn the_second_button_takes_the_false_branch_and_marks_the_registry() {
    let mut fx = lot(asking(1, 0));
    fx.world.dialogs.declined = 5;
    let mut player = answers(&[3]);
    assert_eq!(
        update(&mut fx, &mut player).unwrap().answered,
        vec![(LAMP, 3)]
    );
    update(&mut fx, &mut player).unwrap();
    assert_eq!(fx.lamp().data[0], 2);
    assert_eq!(fx.world.dialogs.declined, -1);
}

#[test]
fn a_dialog_click_publishes_its_bitmap_until_the_next_poll() {
    for (bitmap_id, expected) in [(Some(17), 17), (None, 42), (Some(0), 0)] {
        let mut fx = lot(asking(1, 0));
        fx.world.globals[12] = 42;
        let mut player = Answers::replay(&[Answer {
            status: 2,
            bitmap_id,
            text: None,
        }]);
        assert_eq!(update(&mut fx, &mut player).unwrap().answered, [(LAMP, 2)]);
        assert_eq!(fx.world.globals[12], expected);
        let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.before_frame(&mut fx.world).unwrap();
        assert_eq!(fx.world.globals[12], 0);
    }
}

#[test]
fn a_text_entry_dialog_captures_entered_text_and_takes_true_branch() {
    // `Answers::choices` must wait for an explicit player answer on kind 3
    // rather than auto-accepting it as a 1-button notice.
    let mut waiting = lot(asking(3, 0));
    match update(&mut waiting, &mut answers(&[])) {
        Err(TickError::Unanswered { shown, given }) => {
            assert_eq!(
                shown,
                Shown {
                    tick: 2,
                    object: LAMP,
                    answers: &[2],
                    text_entry: true,
                }
            );
            assert_eq!(given, None);
        }
        other => panic!("expected kind 3 to wait for text input, got {other:?}"),
    }

    let mut fx = lot(asking(3, 0));
    let mut player = Answers::replay(&[Answer {
        status: 2,
        bitmap_id: Some(17),
        text: Some("Bella".into()),
    }]);
    let first = update(&mut fx, &mut player).unwrap();
    assert_eq!(first.answered, [(LAMP, 2)]);
    assert_eq!(first.dialog_text.as_deref(), Some("Bella"));
    assert_eq!(fx.world.globals[12], 17);
    update(&mut fx, &mut player).unwrap();
    assert_eq!(fx.lamp().data[0], 1);
}

/// Two text-entry dialogs asked in the same tick keep their own text
/// until each caller reads its answer (`0x451a6b..0x451a85` copies the
/// record's +0x44 to the global the game reads): the lamp held back from
/// the next tick still gets its own text, not the one read after it.
#[test]
fn two_text_entry_dialogs_each_deliver_their_own_text() {
    const OTHER: u16 = 3;
    let mut fx = lot(asking(3, 0));
    fx.add_object(OTHER).registry_word = Some(0x0001_ffff);
    fx.world.objects.get_mut(&OTHER).unwrap().data[25] = 0;
    fx.thread(OTHER, 4096, &[5, 0, 0, 0]);
    let mut player = Answers::replay(&[
        Answer {
            status: 2,
            bitmap_id: None,
            text: Some("Ann".into()),
        },
        Answer {
            status: 2,
            bitmap_id: None,
            text: Some("Bob".into()),
        },
    ]);
    let slot = RefCell::new(String::new());
    let tuning = tuning();
    let step = |fx: &mut Fixture, player: &mut Answers| {
        let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.dialog_text = Some(&slot);
        interpreter
            .lot_update(&mut fx.world, &tuning, player)
            .unwrap()
    };
    let first = step(&mut fx, &mut player);
    assert_eq!(first.answered, [(LAMP, 2), (OTHER, 2)]);
    assert_eq!(
        fx.world.dialogs.texts,
        BTreeMap::from([
            (LAMP, vec!["Ann".to_owned()]),
            (OTHER, vec!["Bob".to_owned()])
        ])
    );
    assert_eq!(*slot.borrow(), "", "not read until a caller reads it");

    // Only the lamp runs: it reads its own text; the other's waits.
    fx.world
        .objects
        .get_mut(&OTHER)
        .unwrap()
        .set_flags(1, false);
    step(&mut fx, &mut player);
    assert_eq!(fx.lamp().data[0], 1);
    assert_eq!(*slot.borrow(), "Ann");
    assert_eq!(
        fx.world.dialogs.texts,
        BTreeMap::from([(OTHER, vec!["Bob".to_owned()])])
    );

    // Then the other reads its own.
    fx.world.objects.get_mut(&OTHER).unwrap().set_flags(1, true);
    step(&mut fx, &mut player);
    assert_eq!(fx.world.objects[&OTHER].data[0], 1);
    assert_eq!(*slot.borrow(), "Bob");
    assert!(fx.world.dialogs.texts.is_empty());
    assert!(fx.world.dialogs.records.is_empty());
}

/// One caller can hold two answered text-entry records: a caller whose
/// first record is a shown inform closes it and makes a new record
/// (0x44435c finds no record), so a caller that posted two informs and
/// then asks a text-entry dialog makes one record per inform it closes.
/// Both answered, its reads take the first record's text first, as the
/// original's read of the caller's first record does.
#[test]
fn one_caller_with_two_answered_text_records_reads_them_in_order() {
    let mut fx = lot(asking(3, 0));
    let record = Dialog {
        caller: LAMP,
        operands: dialog(3, 0),
        status: 0,
    };
    fx.world.dialogs.records = vec![record.clone(), record];
    let mut player = Answers::replay(&[
        Answer {
            status: 2,
            bitmap_id: None,
            text: Some("A".into()),
        },
        Answer {
            status: 2,
            bitmap_id: None,
            text: Some("B".into()),
        },
    ]);
    let slot = RefCell::new(String::new());
    let tuning = tuning();
    let step = |fx: &mut Fixture, player: &mut Answers| {
        let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.dialog_text = Some(&slot);
        interpreter
            .lot_update(&mut fx.world, &tuning, player)
            .unwrap()
    };
    let first = step(&mut fx, &mut player);
    assert_eq!(first.answered, [(LAMP, 2), (LAMP, 2)]);
    assert_eq!(
        fx.world.dialogs.texts,
        BTreeMap::from([(LAMP, vec!["A".to_owned(), "B".to_owned()])])
    );

    // The first read takes the first record's text; the second's waits.
    step(&mut fx, &mut player);
    assert_eq!(fx.lamp().data[0], 1);
    assert_eq!(*slot.borrow(), "A");
    assert_eq!(
        fx.world.dialogs.texts,
        BTreeMap::from([(LAMP, vec!["B".to_owned()])])
    );

    // Woken from its Sleep and run again, its next read takes the
    // second's.
    fx.thread(LAMP, 4096, &[5, 0, 0, 0]);
    fx.lamp_mut().set_countdown(-1);
    fx.lamp_mut().data[0] = 0;
    step(&mut fx, &mut player);
    assert_eq!(fx.lamp().data[0], 1);
    assert_eq!(*slot.borrow(), "B");
    assert!(fx.world.dialogs.texts.is_empty());
}

#[test]
fn a_three_button_dialog_writes_its_temp() {
    for (answer, data, temp) in [(2, 1, 9), (3, 2, 0), (4, 2, 1)] {
        let mut fx = lot(asking(2, 5));
        fx.world.dialogs.declined = 5;
        fx.lamp_mut().temps[5] = 9;
        let mut player = answers(&[answer]);
        update(&mut fx, &mut player).unwrap();
        update(&mut fx, &mut player).unwrap();
        assert_eq!((fx.lamp().data[0], fx.lamp().temps[5]), (data, temp));
        assert_eq!(fx.world.dialogs.declined, if answer == 3 { -1 } else { 5 });
    }
}

#[test]
fn a_dialog_that_only_informs_goes_on_at_once() {
    let mut operands = dialog(0, 0);
    operands[7] = 1;
    let mut fx = lot(tree(vec![
        ins(36, 1, 2, operands),
        assign(scope::MY_DATA, 0, scope::LITERAL, 1, 3),
        assign(scope::MY_DATA, 0, scope::LITERAL, 2, 3),
        ins(0, 3, 3, [0; 8]),
    ]));
    let tick = update(&mut fx, &mut answers(&[])).unwrap();
    assert_eq!(fx.lamp().data[0], 1);
    // Shown and answered, it is done at once, and the registry's pass,
    // which starts over after each record it acts on, destroys it.
    assert_eq!(tick.answered, vec![(LAMP, 2)]);
    assert!(fx.world.dialogs.records.is_empty());
}

#[test]
fn a_choice_without_an_answer_and_unported_dialogs_fail_loudly() {
    let mut fx = lot(asking(1, 0));
    match update(&mut fx, &mut answers(&[])) {
        Err(TickError::Unanswered { shown, given }) => {
            assert_eq!(
                shown,
                Shown {
                    tick: 2,
                    object: LAMP,
                    answers: &[2, 3],
                    text_entry: false,
                }
            );
            assert_eq!(given, None);
        }
        other => panic!("{other:?}"),
    }
    // An answer the dialog does not offer.
    let mut fx = lot(asking(1, 0));
    assert!(matches!(
        update(&mut fx, &mut answers(&[4])),
        Err(TickError::Unanswered { given: Some(4), .. })
    ));
    // A dialog that does not stop the game.
    let mut operands = dialog(0, 0);
    operands[7] = 0x80;
    let mut fx = lot(tree(vec![ins(36, 1, 1, operands), ins(0, 1, 1, [0; 8])]));
    assert!(matches!(
        update(&mut fx, &mut answers(&[])),
        Err(TickError::Unsupported(_))
    ));
    // Unknown Dialog kinds (> 15) fail loudly; stateful special panels also
    // fail loudly when `Interpreter::special_panels` is not attached.
    for kind in [5, 16, 127] {
        let mut fx = lot(asking(kind, 0));
        assert!(matches!(
            update(&mut fx, &mut answers(&[])),
            Err(TickError::Fault(_))
        ));
    }
}
