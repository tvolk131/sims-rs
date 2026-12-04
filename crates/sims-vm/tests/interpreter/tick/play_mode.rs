//! Play mode's error recovery, daily rollover and reselection faults, the
//! scheduler cursor and sound events.

use super::*;

pub(super) fn play_update(fx: &mut Fixture, play: &mut Play) -> Update {
    let tuning = tuning();
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter
        .lot_update_with(&mut fx.world, &tuning, &mut answers(&[]), Some(play))
        .expect("play mode carries on past an object's error")
}

/// Play mode catches the error a thread that returns raises (0x3e9),
/// resets the object and stops the pass with the cursor on it, as the
/// original's scheduler does after its error handler (0x439a6f). An
/// object that faults again on its first tick after the reset is parked.
/// A lot whose lamp's Main returns, and whose lamp's Reset (function 3)
/// stores 7 in data word 0.
fn returning_lamp() -> Fixture {
    let mut fx = lot(tree(vec![ins(0, RETURN_TRUE, RETURN_TRUE, [0; 8])]));
    // The lamp's Main is the tree that returns, and its Reset (function
    // 3) stores 7 in data word 0.
    fx.add(
        LAMP_FILE,
        4097,
        tree(vec![assign(
            scope::MY_DATA,
            0,
            scope::LITERAL,
            7,
            RETURN_TRUE,
        )]),
    );
    let callbacks = [4096, 4096, 0, 4097].map(|action| sims_formats::execution::ObjectFunction {
        condition: 0,
        action,
    });
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .callbacks
        .insert(128, callbacks.to_vec());
    fx.thread(LAMP, 4096, &[0]);
    fx
}

#[test]
fn play_mode_resets_an_object_after_its_error_and_parks_one_that_repeats_it() {
    let mut fx = returning_lamp();
    let mut play = Play::default();
    let first = play_update(&mut fx, &mut play);
    assert!(!first.full);
    assert_eq!(first.ticked, vec![LAMP]);
    let [error] = first.errors.as_slice() else {
        panic!("{:?}", first.errors);
    };
    assert_eq!((error.object, error.in_thread, error.tick), (LAMP, true, 1));
    assert!(matches!(
        error.fault.trap.kind(),
        sims_vm::TrapKind::Native { code: 0x3e9, .. }
    ));
    // The original's handling: the Reset tree ran, and the thread
    // restarted at Main.
    assert_eq!(error.recovery, Recovery::Reset);
    assert_eq!(fx.lamp().data[0], 7);
    assert_eq!(fx.lamp().stack.len(), 1);
    assert_eq!(fx.lamp().stack[0].tree, 4096);
    // Flag 4 (the original's virtual function 4) is set, the clock waits
    // and the cursor stays on the lamp.
    assert_eq!(fx.lamp().flags() & 4, 4);
    assert_eq!((fx.world.ticks, fx.world.globals[6]), (1, 0));
    assert_eq!(fx.world.scheduler_cursor, LAMP as i16);

    // The next pass starts at the lamp, clears flag 4 and ticks it; it
    // returns again, so it is parked.
    let second = play_update(&mut fx, &mut play);
    assert_eq!(second.ticked, vec![LAMP]);
    assert!(matches!(
        second.errors.as_slice(),
        [e] if e.recovery == Recovery::Parked(None)
    ));
    assert_eq!(fx.lamp().flags() & 1, 0);

    // A parked object is skipped, and the lot goes on.
    let third = play_update(&mut fx, &mut play);
    assert!(third.full && third.errors.is_empty());
    assert_eq!(third.ticked, vec![SIM]);
    assert_eq!(fx.world.ticks, 2);
}

/// A fault in the rest of a person's tick, outside its thread, is caught
/// too (an approximation: the original has no such error).
#[test]
fn play_mode_catches_a_fault_in_the_rest_of_a_persons_tick() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    // A person with no contained slot fails its animator's carry test
    // (0x589fce), after its thread has run.
    fx.sim_mut().slots.clear();
    let mut play = Play::default();
    let update = play_update(&mut fx, &mut play);
    assert!(!update.full);
    let [error] = update.errors.as_slice() else {
        panic!("{:?}", update.errors);
    };
    assert_eq!((error.object, error.in_thread), (SIM, false));
    assert!(error.fault.to_string().contains("0x589fce"));
}

/// An update that fails after play mode caught an object's error still
/// hands back the error caught ([`sims_vm::Interpreter::lot_update_kept`]):
/// here the lamp's error is caught, and then a dialog no one answers stops
/// the update at its end.
#[test]
fn a_play_update_that_fails_keeps_the_errors_caught_before() {
    let mut fx = returning_lamp();
    fx.world.dialogs.records.push(Dialog {
        caller: SIM,
        operands: dialog(1, 0),
        status: 0,
    });
    let mut play = Play::default();
    let tuning = tuning();
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let (update, result) =
        interpreter.lot_update_kept(&mut fx.world, &tuning, &mut answers(&[]), Some(&mut play));
    assert!(
        matches!(result, Err(TickError::Unanswered { given: None, .. })),
        "{result:?}"
    );
    assert_eq!(update.ticked, vec![LAMP]);
    let [error] = update.errors.as_slice() else {
        panic!("{:?}", update.errors);
    };
    assert_eq!(
        (error.object, error.recovery.clone()),
        (LAMP, Recovery::Reset)
    );
}

/// An object deleted after play mode reset it is no longer the fresh one,
/// so a later object given its ID is not parked for its first error.
#[test]
fn play_mode_forgets_a_reset_object_once_it_is_deleted() {
    let mut fx = returning_lamp();
    let mut play = Play::default();
    let first = play_update(&mut fx, &mut play);
    assert_eq!(first.errors[0].recovery, Recovery::Reset);
    // The lamp now waits on a countdown, so it is not ticked again, and
    // is queued for removal, which the removal ported so far can take
    // once it holds nothing and is off the lot.
    let lamp = fx.lamp_mut();
    lamp.set_countdown(5);
    lamp.data[2] = 0;
    lamp.slots.truncate(1);
    lamp.position = [-16, -16, 1];
    fx.world.removals = vec![LAMP];
    let second = play_update(&mut fx, &mut play);
    assert!(second.full && second.errors.is_empty());
    assert_eq!(second.counted, vec![LAMP]);
    assert_eq!(second.removed, vec![LAMP]);
    assert_eq!(play, Play::default());
    // A new object with the lamp's ID that returns is reset, not parked.
    let mut fx2 = returning_lamp();
    fx2.world.ticks = fx.world.ticks;
    let third = play_update(&mut fx2, &mut play);
    assert_eq!(third.errors[0].recovery, Recovery::Reset);
}

/// Deleting the object the scheduler's cursor is on moves the cursor to
/// the next ID (signal 0x87 from 0x441009 to the simulator, 0x46d329),
/// and the interface is told of every deletion
/// ([`UiEffectEvent::Removed`]). A play-mode stop leaves the cursor on
/// the object that faulted; a new object given its ID before the next
/// pass waits for the pass after, as the next pass starts past it.
#[test]
fn deleting_the_object_under_the_scheduler_cursor_moves_the_cursor_on() {
    let mut fx = returning_lamp();
    let mut play = Play::default();
    let first = play_update(&mut fx, &mut play);
    assert_eq!(first.errors[0].recovery, Recovery::Reset);
    assert_eq!(fx.world.scheduler_cursor, LAMP as i16);
    // Objects off the lot that hold nothing, which the deletion ported so
    // far can take.
    for id in [LAMP, 3] {
        let object = match id {
            LAMP => fx.lamp_mut(),
            _ => fx.add_object(id),
        };
        object.data[2] = 0;
        object.slots.truncate(1);
        object.position = [-16, -16, 1];
    }
    let effects = RefCell::new(Vec::new());
    let mut vm = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    vm.ui_effects = Some(&effects);
    // Another object's deletion leaves the cursor where it is.
    vm.delete(&mut fx.world, 3).unwrap();
    assert_eq!(fx.world.scheduler_cursor, LAMP as i16);
    vm.delete(&mut fx.world, LAMP).unwrap();
    assert_eq!(fx.world.scheduler_cursor, SIM as i16);
    assert_eq!(
        effects.take(),
        vec![
            UiEffectEvent::Removed { object: 3 },
            UiEffectEvent::Removed { object: LAMP },
        ]
    );
    // A new object takes the lamp's ID before the next pass, ready to
    // run: that pass starts at the Sim, so it does not run.
    fx.add_object(LAMP).registry_word = Some(0x0001_ffff);
    fx.thread(LAMP, 4096, &[0]);
    let second = play_update(&mut fx, &mut play);
    assert_eq!(second.ticked, vec![SIM]);
    assert!(second.errors.is_empty());
    assert_eq!(fx.world.scheduler_cursor, 0);
    // The pass after runs it.
    let third = play_update(&mut fx, &mut play);
    assert_eq!(third.ticked.first(), Some(&LAMP));
}

/// The original's cursor is a dword: deleting the last possible ID under
/// it makes it 32768, past every ID, so the next pass ends at once, even
/// when a new object has taken the ID meanwhile.
#[test]
fn deleting_the_last_id_under_the_scheduler_cursor_ends_the_next_pass() {
    const LAST: u16 = i16::MAX as u16;
    let mut fx = returning_lamp();
    let mut play = Play::default();
    play_update(&mut fx, &mut play);
    // The lamp, whose tick faults, goes, and an object with the last ID
    // comes.
    for id in [LAMP, LAST] {
        let object = match id {
            LAMP => fx.lamp_mut(),
            _ => fx.add_object(id),
        };
        object.data[2] = 0;
        object.slots.truncate(1);
        object.position = [-16, -16, 1];
    }
    let vm = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    vm.delete(&mut fx.world, LAMP).unwrap();
    // As a play-mode stop on it would leave the cursor.
    fx.world.scheduler_cursor = LAST as i16;
    vm.delete(&mut fx.world, LAST).unwrap();
    assert_eq!(fx.world.scheduler_cursor, i16::MIN);
    fx.add_object(LAST).registry_word = Some(0x0001_ffff);
    fx.thread(LAST, 4096, &[0]);
    let next = play_update(&mut fx, &mut play);
    assert!(next.ticked.is_empty(), "{:?}", next.ticked);
    assert!(next.errors.is_empty(), "{:?}", next.errors);
    assert_eq!(fx.world.scheduler_cursor, 0);
    let after = play_update(&mut fx, &mut play);
    assert_eq!(after.ticked, vec![SIM, LAST]);
}

/// A fault in the rest of a person's tick after one caught in its thread
/// is noted with it, and the person is dealt with once.
#[test]
fn play_mode_keeps_a_thread_fault_that_a_later_one_follows() {
    let mut fx = lot(sleeper());
    fx.thread(LAMP, 4096, &[3]);
    fx.add(
        SIM_FILE,
        4097,
        tree(vec![ins(0, RETURN_TRUE, RETURN_TRUE, [0; 8])]),
    );
    fx.thread(SIM, 4097, &[0]);
    // A person with no contained slot fails its animator's carry test
    // (0x589fce), after its thread has run.
    fx.sim_mut().slots.clear();
    let mut play = Play::default();
    let update = play_update(&mut fx, &mut play);
    let [error] = update.errors.as_slice() else {
        panic!("{:?}", update.errors);
    };
    assert_eq!((error.object, error.in_thread), (SIM, true));
    assert!(matches!(
        error.fault.trap.kind(),
        sims_vm::TrapKind::Native { code: 0x3e9, .. }
    ));
    let then = error.then.as_ref().expect("the later fault is kept");
    assert!(then.to_string().contains("0x589fce"), "{then}");
}

/// Without an error, play mode's update is strict mode's, and so is the
/// lot it leaves.
#[test]
fn play_mode_without_an_error_is_strict_mode() {
    let mut strict = lot(sleeper());
    strict.thread(LAMP, 4096, &[3]);
    let mut played = lot(sleeper());
    played.thread(LAMP, 4096, &[3]);
    let mut play = Play::default();
    for _ in 0..3 {
        let a = update(&mut strict, &mut answers(&[])).unwrap();
        let b = play_update(&mut played, &mut play);
        assert_eq!(a, b);
    }
    assert_eq!(strict.world.hash_hex(), played.world.hash_hex());
}

#[test]
fn an_update_returns_its_sound_events_in_order_without_changing_the_lot() {
    // The lamp plays sound 5, stops its sounds, then sleeps.
    let lamp = tree(vec![
        ins(23, 1, 1, [5, 0, 0, 0, 0, 0, 0, 0]),
        ins(48, 2, 2, [0; 8]),
        ins(0, 2, 2, [0; 8]),
    ]);
    let mut fx = lot(lamp.clone());
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .sounds
        .insert(5, "lamp_on".into());
    let mut quiet = lot(lamp.clone());
    let mut player = answers(&[]);
    let first = update(&mut fx, &mut player).unwrap();
    assert_eq!(
        first.sounds,
        [
            SoundEvent::Play {
                object: LAMP as i16,
                name: "lamp_on".into()
            },
            SoundEvent::Stop {
                object: LAMP as i16
            },
        ]
    );
    // A lot whose sound plays nothing ends the same.
    let second = update(&mut quiet, &mut player).unwrap();
    assert_eq!(
        second.sounds,
        [SoundEvent::Stop {
            object: LAMP as i16
        }]
    );
    assert_eq!(fx.world.hash(), quiet.world.hash());
    // An interpreter with its own sink gets them instead.
    let mut own = lot(lamp);
    let sink = std::cell::RefCell::new(Vec::new());
    let tuning = tuning();
    let mut interpreter = sims_vm::Interpreter::new(&own.program, &own.catalog, own.stream);
    interpreter.sounds = Some(&sink);
    let third = interpreter
        .lot_update(&mut own.world, &tuning, &mut player)
        .unwrap();
    assert!(third.sounds.is_empty());
    assert_eq!(
        sink.into_inner(),
        [SoundEvent::Stop {
            object: LAMP as i16
        }]
    );
}

#[test]
fn play_mode_reselection_fault_reconciles_global_3_with_selected_sim() {
    use sims_formats::saved_objects::Slot;

    let mut fx = lot(sleeper());
    fx.world.size = 64;
    fx.world.globals[9] = 1; // FAMILY = 1
    fx.world.globals[3] = 0; // SELECTED = 0
    fx.world.families.push(sims_sim::neighbors::Family {
        id: 1,
        house: 1,
        members: vec![SIM_GUID],
        friends: 0,
        stale: false,
    });
    // Put indicator objects 383 and 384 in the world; SIM stands off-lot so
    // `move_indicators` skips head-slot placement and faults on the missing
    // second indicator its date asks for (`person::DATE = 77` below 0,
    // 0x446996) AFTER `select` already set `SIM.selected = true`!
    let mut ind0 = fx.lamp().clone();
    ind0.id = 383;
    ind0.guid = sims_vm::INDICATORS[0];
    ind0.position = [-16, -16, 1];
    ind0.data[2] = 0;
    ind0.slots = vec![Slot {
        unknown: 0,
        object: 0,
    }];
    ind0.set_countdown(5);
    let mut ind1 = ind0.clone();
    ind1.id = 384;
    ind1.guid = sims_vm::INDICATORS[1];
    fx.world.objects.insert(383, ind0);
    fx.world.objects.insert(384, ind1);
    fx.world.order.extend([383, 384]);
    // The second indicator is gone from the lot, but the interface still
    // names it.
    fx.world.indicators = [383, 385];

    let sim = fx.sim_mut();
    sim.selected = false;
    sim.position = [-16, -16, 1];
    sim.person.as_mut().unwrap().data[77] = -1; // a date -> the missing indicator faults

    let mut play = Play::default();
    let u1 = play_update(&mut fx, &mut play);
    assert!(u1.full);
    assert_eq!(u1.errors.len(), 1);
    assert_eq!(u1.errors[0].recovery, Recovery::Reset);
    assert!(fx.world.objects[&SIM].selected);
    // Global 3 MUST be reconciled with `selected(world)` == Some(SIM) so it is
    // not left out of sync at 0!
    assert_eq!(fx.world.globals[3], SIM as i16);

    // Next tick sees SIM selected (resident) and does not re-fault on reselect!
    let u2 = play_update(&mut fx, &mut play);
    assert!(u2.full && u2.errors.is_empty(), "{:?}", u2.errors);
}

#[test]
fn play_mode_survives_daily_rollover_faults_while_strict_mode_fails() {
    let make_midnight_base = || {
        let mut fx = lot(sleeper());
        // Clock at 23:59:58 so the next full update triggers midnight rollover.
        fx.world.globals[0] = 23; // HOURS
        fx.world.globals[5] = 59; // MINUTES
        fx.world.globals[6] = 58; // SECONDS
        fx.world.globals[1] = 10; // DAY
        fx.world.globals[7] = 6; // MONTH
        fx.world.globals[8] = 1997; // YEAR
        fx.world.globals[28] = 0; // DAYS_PLAYED
        fx
    };

    // 1. Unsaved budget day ONLY (no missing object in `world.order`), so the
    // budget fallback diagnostic and shifted day arrays are verified directly.
    let make_budget_fx = || {
        let mut fx = make_midnight_base();
        fx.world.budget.days = vec![Some([7, 0, 0, 0, 0, 0, 0, 0]), None, None, None, None, None];
        fx
    };
    let mut strict_budget = make_budget_fx();
    let strict_budget_err = update(&mut strict_budget, &mut answers(&[])).unwrap_err();
    assert!(
        matches!(
            strict_budget_err,
            TickError::Fault(ref f) if matches!(f.trap.kind(), sims_vm::TrapKind::Unsupported(msg) if msg.contains("0x46d417"))
        ),
        "strict mode must fail on unsaved budget day: {strict_budget_err:?}"
    );
    let mut played_budget = make_budget_fx();
    let mut play_budget = Play::default();
    let ub1 = play_update(&mut played_budget, &mut play_budget);
    assert!(ub1.full);
    assert!(
        ub1.errors.iter().any(|e| matches!(e.fault.trap.kind(), sims_vm::TrapKind::Unsupported(msg) if msg.contains("0x46d417")
        ) && e.recovery == Recovery::Reset),
        "expected unsaved budget diagnostic with Recovery::Reset, got {:?}",
        ub1.errors
    );
    assert_eq!(played_budget.world.budget.days[0], Some([0; 8]));
    assert_eq!(
        played_budget.world.budget.days[1],
        Some([7, 0, 0, 0, 0, 0, 0, 0])
    );
    for day in &played_budget.world.budget.days[2..] {
        assert_eq!(*day, Some([0; 8]));
    }
    assert_eq!(
        (
            played_budget.world.globals[0],
            played_budget.world.globals[5],
            played_budget.world.globals[6],
            played_budget.world.globals[1],
            played_budget.world.globals[28],
        ),
        (0, 0, 0, 11, 1)
    );
    let ub2 = play_update(&mut played_budget, &mut play_budget);
    assert!(ub2.full && ub2.errors.is_empty());

    // 2. Missing object ID in `world.order` triggers per-object faults in both
    // `daily::turn_day_play` and `day_statistics_play` without halting.
    let make_missing_fx = || {
        let mut fx = make_midnight_base();
        fx.world.budget.days = vec![Some([0; 8]); 6];
        fx.world.order.push(777);
        fx
    };
    let mut strict = make_missing_fx();
    let strict_err = update(&mut strict, &mut answers(&[])).unwrap_err();
    assert!(
        matches!(strict_err, TickError::Fault(ref f) if f.object == 777),
        "strict mode must fail on missing object 777 during daily rollover: {strict_err:?}"
    );

    let mut played = make_missing_fx();
    let mut play = Play::default();
    let u1 = play_update(&mut played, &mut play);
    assert!(u1.full);
    assert!(
        u1.errors
            .iter()
            .any(|e| e.object == 777 && e.recovery == Recovery::Reset),
        "expected missing-object 777 diagnostic, got {:?}",
        u1.errors
    );
    assert_eq!(
        (
            played.world.globals[0],
            played.world.globals[5],
            played.world.globals[6],
            played.world.globals[1],
            played.world.globals[28],
        ),
        (0, 0, 0, 11, 1)
    );
    let u2 = play_update(&mut played, &mut play);
    assert!(u2.full && u2.errors.is_empty());
}
