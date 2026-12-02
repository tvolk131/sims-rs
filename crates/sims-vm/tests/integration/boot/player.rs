//! A newbie's route, cancelled snacks, pausing, dialogs, texts and several days of play.

use super::*;

/// The Newbies' house (House07) after 1802 updates, with `--answers 3`.
const NEWBIE_1802: &str = "c48b2f3896ce0bd2dfe1574288d69b62bdedca4ff09d1f1c760e941eb370ad45";
/// The same state's hash under snapshot format 31, which had no dirty
/// portrait types ([`sims_sim::World::dirty_portraits`]) at the end.
const NEWBIE_1802_31: &str = "db81050f8a226c22fda89496a8485387f772ecb33480d53c5e2207532ecd2ac0";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const NEWBIE_1802_30: &str = "87e686fc5db2ece81643b2c87505e4c1589441acf30022c1cb4d977f96a89593";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const NEWBIE_1802_29: &str = "41b1b65f24bb01bf31171825fc963936d786a77ddf8375b860eac46cf8b24ce2";
/// The same state's hash under snapshot format 28, which had no record
/// of the people whose animator was asked to stop its route
/// ([`sims_sim::World::stops_asked`]) at the end.
const NEWBIE_1802_28: &str = "2a2d5d3e9f9bea42598e7efc8b424d84338f16db99682958d71b2b0cb4ac6d42";
/// The same state's hash under snapshot format 27, which had no poses
/// the load left in the skins ([`sims_sim::World::held_poses`]) either.
const NEWBIE_1802_27: &str = "5055fe7a40f7c1ade093d0748e7294bf92251264d4452304a8601eac89d341fc";
/// The same state's hash under snapshot format 26.
const NEWBIE_1802_26: &str = "db8b8f44bbc8273bcfb0b13e6ba1d405d5cfc78b4c6ec70d7483d240289c7af4";
/// The Newbies' house after 4052 updates, the last whose frame strict
/// mode draws.
const NEWBIE_4052: &str = "13bf15702ca5c43185cc4add8972b30668eb79677c4646ad5857dcac3fdca23a";
/// The same state's hash under snapshot format 31.
const NEWBIE_4052_31: &str = "330dc7e29a0fdff17b58601f3f0ff0190430ac430e933757264d8f450cd9b33e";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const NEWBIE_4052_30: &str = "161e7f3ce888e5ff2f4dc3257998cde6ec3ddd3eb2e1c23c728e63dad0de7f65";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const NEWBIE_4052_29: &str = "d98344ac74d997ccd7e795052582aec11ce493fc5ac2a0bf0f9ae78ad349a80b";
/// The same state's hash under snapshot format 28, which had no record
/// of the people whose animator was asked to stop its route
/// ([`sims_sim::World::stops_asked`]) at the end.
const NEWBIE_4052_28: &str = "13c57c305ad63fc916977d987443e251f954254245e6cbaa66916c28768c291e";
/// The same state's hash under snapshot format 27, which had no poses
/// the load left in the skins ([`sims_sim::World::held_poses`]) either.
const NEWBIE_4052_27: &str = "9f09c38494febb26e5951e1e49a1a6fcfd389c19a5d2ffdac219557bd3b69fd2";

#[test]
fn a_newbie_gives_up_on_a_route_with_its_failure_feedback() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House07.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    for _ in 1..=1472 {
        lot.step().unwrap();
    }
    let person = |lot: &Lot| lot.world().objects[&105].person.as_ref().unwrap().data[62];
    assert_eq!(person(&lot), 0);
    // Tick 1473: person 105's tree 0x1017, on object 64, routes to a slot
    // it may end near and gives up with result 3 (step 16). It runs
    // the Route failure feedback tree (0x18e) on object 64 with the
    // result, which returns in the same update; then the route ends
    // failed (step 17) and the person's tree goes on.
    lot.step().unwrap();
    assert_eq!(person(&lot), 3);
    let tail: Vec<_> = lot.world().objects[&105]
        .stack
        .iter()
        .rev()
        .take(2)
        .map(|f| (f.tree, f.node, f.stack_object))
        .collect();
    assert_eq!(tail, [(8300, 5, 105), (8233, 9, 64)]);
    for _ in 1474..=1802 {
        lot.step().unwrap();
    }
    assert_eq!(lot.world().hash_hex(), NEWBIE_1802);
    assert_eq!(digest(&format_31_bytes(lot.world())), NEWBIE_1802_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), NEWBIE_1802_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), NEWBIE_1802_29);
    assert_eq!(digest(&format_28_bytes(lot.world())), NEWBIE_1802_28);
    assert_eq!(digest(&format_27_bytes(lot.world())), NEWBIE_1802_27);
    assert_eq!(digest(&format_26_bytes(lot.world())), NEWBIE_1802_26);
    // Tick 1803: object 290 (tree 0x1022) makes two neighbors' people off
    // the lot (Create New Object Instance mode 6, flag 0x4) and removes
    // them, as the Goths' object 354 does at tick 3603. Neither is of the
    // Newbies' family, so the factory's signal 0xe2 makes each a visitor
    // and each runs "init visitor" (see
    // docs/decisions/20261118-new-person-works-out-visitors-again.md).
    // Unverified: the recording (`house07-ticks-20261115`) ends at update
    // 1000.
    let tick = lot.step().unwrap();
    assert_eq!(tick.removed.len(), 2);
    for _ in 1804..=4052 {
        lot.step().unwrap();
    }
    assert_eq!(lot.world().hash_hex(), NEWBIE_4052);
    assert_eq!(digest(&format_31_bytes(lot.world())), NEWBIE_4052_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), NEWBIE_4052_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), NEWBIE_4052_29);
    assert_eq!(digest(&format_28_bytes(lot.world())), NEWBIE_4052_28);
    assert_eq!(digest(&format_27_bytes(lot.world())), NEWBIE_4052_27);
    // The frame drawn after tick 4053 draws newly arrived person 142 for the
    // first time (`undrawn` / byte +0xdb): step 3 (`0x5893a9` → `0x589361` at
    // `0x58939e`) sets byte +0xd9 unconditionally, so `0x590d26` runs
    // `update_skin` (`0x5992b3`) and tick 4053 now completes cleanly.
    let tick4053 = lot.step().unwrap();
    assert!(tick4053.errors.is_empty());
    assert!(tick4053.frame_errors.is_empty());
}

/// The player cancels the snack from its icon in the queue
/// (`Lot::cancel`, 0x45d5f8): queued, then running.
#[test]
fn the_player_cancels_the_snack_queued_and_running() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let sim = lot.load_report().finished.unwrap().sim.unwrap();
    let person = |lot: &Lot| lot.world().objects[&sim].person.clone().unwrap();
    for _ in 0..50 {
        assert!(lot.step_play().unwrap().errors.is_empty());
    }
    // Queued: it is taken off, and the fridge runs its function 4 (it has
    // no tree there). A second press finds nothing to take.
    let uid = lot.queue_interaction(sim, 118, 1).unwrap().unwrap();
    assert_eq!(person(&lot).queue.len(), 1);
    let cancelled = lot.cancel(sim, uid).unwrap();
    assert!(cancelled.counts);
    assert!(person(&lot).queue.is_empty());
    assert!(!lot.cancel(sim, uid).unwrap().counts);
    // Running: Mortimer takes the order in step 150.
    let uid = lot.queue_interaction(sim, 118, 1).unwrap().unwrap();
    let mut step = 50;
    while person(&lot).active.uid != uid {
        step += 1;
        assert!(lot.step_play().unwrap().errors.is_empty(), "step {step}");
    }
    assert_eq!(step, 150);
    let before = person(&lot);
    assert_eq!(before.active.flags & 0x100, 0);
    assert_ne!(before.data[33], 0);
    assert!(lot.cancel(sim, uid).unwrap().counts);
    // The running action is flagged and its priority word cleared; he
    // would not be interrupted anyway, so his own menu 33 is queued, with
    // no icon.
    let after = person(&lot);
    assert_eq!(after.active.uid, uid);
    assert_eq!(after.active.flags, before.active.flags | 0x100);
    assert_eq!(after.data[33], 0);
    let [queued] = &after.queue[..] else {
        panic!("{:?}", after.queue);
    };
    assert_eq!(
        (
            queued.caller,
            queued.target,
            queued.icon,
            queued.table_index
        ),
        (sim as i16, sim as i16, 0, 33)
    );
    assert_eq!((queued.priority, queued.uid), (50, uid + 1));
    // He is walking to the fridge. Step 182: his route, asked to stop
    // while its animator is under way, stops at the walk's next step
    // (+0x284), at (433, 392); step 183: the cancelled action ends, his
    // menu 33 with it, and he is free. Unverified.
    for at in step + 1..=182 {
        let update = lot.step_play().unwrap();
        assert!(update.errors.is_empty(), "step {at}: {:?}", update.errors);
        assert_eq!(person(&lot).active.uid, uid, "step {at}");
    }
    assert_eq!(lot.world().objects[&sim].position, [433, 392, 1]);
    let update = lot.step_play().unwrap();
    assert!(update.errors.is_empty(), "{:?}", update.errors);
    let free = person(&lot);
    assert_eq!(free.active.uid, 0);
    assert!(free.queue.is_empty());
    assert_eq!(lot.world().objects[&sim].position, [433, 392, 1]);
}

/// The player cancels the snack Mortimer is eating (play mode, the snack
/// order, cancelled at step 900): his trees see the cancel and he puts
/// the snack down with Drop (opcode 5, 0x454430), one tile in front of
/// him, then stops.
#[test]
fn a_cancelled_snack_is_put_down_in_front_of_the_eater() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let sim = lot.load_report().finished.unwrap().sim.unwrap();
    let snack = 263;
    for _ in 0..50 {
        assert!(lot.step_play().unwrap().errors.is_empty());
    }
    assert!(lot.queue_interaction(sim, 118, 1).unwrap().is_some());
    for step in 51..900 {
        let update = lot.step_play().unwrap();
        assert!(update.errors.is_empty(), "step {step}: {:?}", update.errors);
    }
    let person = |lot: &Lot| lot.world().objects[&sim].person.clone().unwrap();
    // He eats the snack he holds in his first container slot.
    let eating = person(&lot).active;
    assert_eq!((eating.uid, eating.target), (5, snack as i16));
    let held = |lot: &Lot| lot.world().objects[&sim].slots[1].object;
    assert_eq!(held(&lot), snack as i16);
    assert!(lot.cancel(sim, eating.uid).unwrap().counts);
    for step in 900..1009 {
        let update = lot.step_play().unwrap();
        assert!(update.errors.is_empty(), "step {step}: {:?}", update.errors);
        assert_eq!(held(&lot), snack as i16, "step {step}");
    }
    // Step 1009: his tree 0x0139 (node 14) drops it. He stands at (296,
    // 456) facing 6, so it goes to (280, 456), on his level: the step's
    // first word goes to +0xf4, our second coordinate (0x4544ab).
    let update = lot.step_play().unwrap();
    assert!(update.errors.is_empty(), "{:?}", update.errors);
    assert_eq!(held(&lot), 0);
    let me = &lot.world().objects[&sim];
    assert_eq!((me.position, me.data[1]), ([296, 456, 1], 6));
    assert_eq!(lot.world().objects[&snack].position, [280, 456, 1]);
    // Step 1028: the cancelled action ends, and he is free.
    for step in 1010..1028 {
        let update = lot.step_play().unwrap();
        assert!(update.errors.is_empty(), "step {step}: {:?}", update.errors);
        assert_eq!(person(&lot).active.uid, 5, "step {step}");
    }
    let update = lot.step_play().unwrap();
    assert!(update.errors.is_empty(), "{:?}", update.errors);
    let free = person(&lot);
    assert_eq!(free.active.uid, 0);
    assert!(free.queue.is_empty());
}

/// The snack order cancelled at step 825, as Mortimer walks away from
/// the fridge with the snack: his route, asked to stop while its
/// animator is under way (0x45b3eb), stops at the walk's next step, the
/// tile's centre at (296, 456). There he puts the snack down in front of
/// him at step 894, as when he is cancelled eating it, and he is free at
/// step 913. Unverified.
#[test]
fn a_snack_cancelled_on_the_way_to_the_chair_is_put_down_at_the_next_tile() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let sim = lot.load_report().finished.unwrap().sim.unwrap();
    for _ in 0..50 {
        assert!(lot.step_play().unwrap().errors.is_empty());
    }
    assert!(lot.queue_interaction(sim, 118, 1).unwrap().is_some());
    for step in 51..825 {
        let update = lot.step_play().unwrap();
        assert!(update.errors.is_empty(), "step {step}: {:?}", update.errors);
    }
    let me = &lot.world().objects[&sim];
    let snack = me.person.as_ref().unwrap().active.uid;
    assert_eq!((snack, me.slots[1].object), (5, 263));
    assert!(lot.cancel(sim, snack).unwrap().counts);
    let held = |lot: &Lot| lot.world().objects[&sim].slots[1].object;
    for step in 825..894 {
        let update = lot.step_play().unwrap();
        assert!(update.errors.is_empty(), "step {step}: {:?}", update.errors);
        assert_eq!(held(&lot), 263, "step {step}");
    }
    assert_eq!(lot.world().objects[&sim].position, [296, 456, 1]);
    let update = lot.step_play().unwrap();
    assert!(update.errors.is_empty(), "{:?}", update.errors);
    assert_eq!(held(&lot), 0);
    assert_eq!(lot.world().objects[&263].position, [280, 456, 1]);
    let person = |lot: &Lot| lot.world().objects[&sim].person.clone().unwrap();
    for step in 895..913 {
        let update = lot.step_play().unwrap();
        assert!(update.errors.is_empty(), "step {step}: {:?}", update.errors);
        assert_eq!(person(&lot).active.uid, 5, "step {step}");
    }
    let update = lot.step_play().unwrap();
    assert!(update.errors.is_empty(), "{:?}", update.errors);
    let free = person(&lot);
    assert_eq!(free.active.uid, 0);
    assert!(free.queue.is_empty());
}

#[test]
fn a_paused_goth_house_goes_on_updating_with_its_clock_standing() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    // The house loads at normal speed, with no speed to go back to.
    assert_eq!(lot.world().speed(), sims_sim::speed::NORMAL);
    assert_eq!(lot.world().globals[18], -1);
    for _ in 0..40 {
        lot.step().unwrap();
    }
    assert_eq!(lot.set_speed(924), Ok(14));
    assert_eq!(lot.world().speed(), 924);
    assert_eq!(lot.world().globals[18], -1);
    assert_eq!(lot.pause(), Ok(true));
    assert_eq!(lot.pause(), Ok(false));
    let clock = |lot: &Lot| {
        let g = &lot.world().globals;
        (lot.world().ticks, g[0], g[5], g[6])
    };
    let before = clock(&lot);
    for tick in 41..=240 {
        let update = lot.step().unwrap();
        assert!(!update.full, "tick {tick}");
        assert_eq!(lot.ticks(), tick);
    }
    assert_eq!(clock(&lot), before);
    assert_eq!(lot.unpause(), Ok(true));
    for _ in 0..100 {
        assert!(lot.step().unwrap().full);
    }
    assert_eq!(lot.world().ticks, before.0.wrapping_add(100));
}

#[test]
fn a_paused_goth_house_wakes_counter_117_at_idle_20000() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    // On Complete Collection, Counter - Kitchen - Moderate (0x91767a36, IDs
    // 114..=117) resets on load (0x43a516 -> 0x431fbe) to data[0] = 0
    // (straight DGRP #100) with data[60] = 1 (scheduler bit 17: runs in
    // paused partial passes, 0x46d553) and enters Main -> Idle(20000).
    for id in 114..=117 {
        let counter = &lot.world().objects[&id];
        assert_eq!(counter.data[0], 0, "counter {id} starts at DGRP #100");
        assert_eq!(counter.data[60], 1, "counter {id} runs while paused");
        assert_ne!(counter.flags() & 2, 0, "counter {id} has scheduler flag 2");
    }
    for _ in 0..3189 {
        assert!(lot.step().unwrap().full);
    }
    assert_eq!(lot.world().objects[&117].data[0], 0);
    assert_eq!(lot.pause(), Ok(true));
    let clock = |lot: &Lot| {
        let g = &lot.world().globals;
        (lot.world().ticks, g[0], g[5], g[6])
    };
    let frozen = clock(&lot);
    for paused_tick in 1..16817u32 {
        let update = lot.step().unwrap();
        assert!(!update.full, "paused tick {paused_tick}");
        assert_eq!(
            lot.world().objects[&117].data[0],
            0,
            "counter 117 still sleeping at paused tick {paused_tick}"
        );
    }
    let wake = lot.step().unwrap();
    assert!(!wake.full, "paused tick 16817");
    assert_eq!(clock(&lot), frozen, "clock stands still while paused");
    assert_eq!(
        lot.world().objects[&117].data[0],
        1,
        "counter 117 wakes from Idle(20000) while paused and selects corner DGRP #101"
    );
    for id in [114, 115, 116] {
        assert_eq!(
            lot.world().objects[&id].data[0],
            0,
            "straight counter {id} stays at DGRP #100"
        );
    }
}

#[test]
fn the_player_answers_a_dialog_when_it_is_shown() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    // Answered at load, as `sims boot --answers 3` does.
    let mut listed = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    // Answered when it is shown, as the window does.
    let mut asked = Lot::load(&root, &house, &[], Frames::default()).unwrap();
    asked.wait_for_answers();
    listed.step().unwrap();
    asked.step().unwrap();
    // Tick 2 shows the Help System dialog, which offers two answers.
    let before = asked.world().hash();
    assert_eq!(asked.step().unwrap_err(), StepError::Asking { tick: 2 });
    let asking = asked.asking().expect("a dialog waits");
    assert_eq!(asking.shown.answers, [2, 3]);
    assert!(
        asking.world.dialogs.records.iter().any(|r| r.status == 1),
        "the dialog's record, shown"
    );
    // The lot is as it was before the tick, and stays so: it is not
    // halted, a step asks again, and it takes no orders.
    assert_eq!(asked.ticks(), 1);
    assert_eq!(asked.world().hash(), before);
    assert_eq!(asked.step().unwrap_err(), StepError::Asking { tick: 2 });
    let person = asked.world().selected().unwrap();
    assert_eq!(
        asked.queue_interaction(person, person, 0).unwrap_err(),
        sims_vm::boot::OrderError::Asking
    );
    assert_eq!(asked.world().hash(), before);
    // Only an answer it offers is taken.
    assert!(matches!(
        asked.answer(4),
        Err(sims_vm::boot::AnswerError::NotOffered { answer: 4, .. })
    ));
    asked.answer(3).unwrap();
    assert!(asked.asking().is_none());
    assert_eq!(asked.answer(3), Err(sims_vm::boot::AnswerError::NotAsked));
    // Until the tick runs again, the lot is as it was before it, and an
    // order would be given to that lot: it takes none.
    assert_eq!(
        asked.pie_menu(person, person).unwrap_err(),
        sims_vm::boot::OrderError::Asking
    );
    assert_eq!(asked.world().hash(), before);
    // From there the two lots are the same, tick for tick.
    for tick in 2..=200 {
        let a = listed.step().unwrap();
        let b = asked.step().unwrap();
        assert_eq!(asked.ticks(), tick);
        assert_eq!(asked.world().hash(), listed.world().hash(), "tick {tick}");
        assert_eq!(a.answered, b.answered, "tick {tick}");
        assert_eq!(a.sounds, b.sounds, "tick {tick}");
    }
}

#[test]
fn a_lot_that_does_not_wait_halts_at_an_unanswered_dialog() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[], Frames::default()).unwrap();
    lot.step().unwrap();
    let stopped = lot.step().unwrap_err();
    assert!(
        matches!(stopped, StepError::Tick { tick: 2, .. }),
        "{stopped}"
    );
    assert!(lot.asking().is_none());
    assert_eq!(lot.step().unwrap_err(), StepError::Halted);
}

#[test]
fn the_default_button_labels_hold_no_token() {
    // A dialog's string that is number 0, missing or empty is the default
    // its caller gives, a button's label from STR# 142 of
    // `GameData/UIText.iff` (0x435fee, 0x43600a, 0x436a21), and the
    // formatter (0x44bf1a) reads it as it reads the others. The port
    // leaves those strings out of the formatter's work
    // (`Machine::dialog_strings`) only when the link finds no table of
    // them holding a `$` (`Program::labels_hold_no_token`), and fails
    // loudly otherwise. The install's labels, in US English (language 1),
    // hold no `$`, so no token.
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let path = PathBuf::from(root).join("GameData/UIText.iff");
    let iff = sims_formats::iff::Iff::parse(std::fs::read(path).unwrap()).unwrap();
    let chunk = iff.get(b"STR#", 142).unwrap();
    let table = sims_formats::strings::StringTable::parse(iff.data(chunk)).unwrap();
    let labels: Vec<&str> = (0..table.entries.len())
        .filter_map(|i| table.get(i, 1))
        .collect();
    assert_eq!(labels[..4], ["OK", "Cancel", "Yes", "No"]);
    for label in labels {
        assert!(!label.contains('$'), "{label:?}");
    }
    // And the boot finds so.
    let root = PathBuf::from(std::env::var_os("SIMS_INSTALL").unwrap());
    let house = root.join("UserData/Houses/House05.iff");
    let lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    assert!(lot.program().labels_hold_no_token);
}

#[test]
fn the_installs_career_texts_hold_no_career_token() {
    // A person's dialog with a career token writes career texts
    // (0x44c966), and a pass searches again from one past the place it
    // wrote (0x44ca9f to 0x44cad3): the port runs them only when no string
    // of `work.iff` holds a career token past its first character
    // (`Program::career_texts_end`). The install's do not; its career
    // levels' strings hold a `$` (in the names of suits), but not a token.
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    assert!(lot.program().career_texts_end);
    // The formatter's tables load as the loader reads them: the string and
    // title tables of every career but the one at place 10, which the
    // loader skips (0x403f8f) and whose ID is -1 here (0x403fe5,
    // 0x40404a), the grades (0x403f43) and the fame titles (0x404e74,
    // entries 1 to 11).
    let careers = lot.program().careers.as_ref().unwrap();
    assert!(careers.len() >= 11, "{}", careers.len());
    assert!(!careers.list_unknown);
    let loaded = |strings: &sims_vm::LoadedStrings| match strings {
        sims_vm::LoadedStrings::Loaded(table) => table.len(),
        other => panic!("{other:?}"),
    };
    for (place, career) in careers.iter().enumerate() {
        assert!(career.levels.len() >= 10, "career {}", career.id);
        if place == 10 {
            assert_eq!(career.id, -1);
            continue;
        }
        assert!(loaded(&career.strings) > 32, "career {}", career.id);
        assert!(loaded(&career.titles) > 32, "career {}", career.id);
        // And every text the loader copies into a fixed buffer fits it, so
        // the career tokens write (the name's 64 bytes, the titles' 128).
        let (sims_vm::LoadedStrings::Loaded(table), sims_vm::LoadedStrings::Loaded(titles)) =
            (&career.strings, &career.titles)
        else {
            unreachable!()
        };
        assert!(table[0].chars().count() < 0x3f, "career {}", career.id);
        for k in 0..10 {
            for text in [
                &table[3 + 2 * k],
                &table[23 + k],
                &titles[3 + 2 * k],
                &titles[23 + k],
            ] {
                assert!(text.chars().count() < 0x7f, "career {}", career.id);
            }
        }
    }
    assert!(loaded(&careers.grades) > 0);
    assert!(loaded(&careers.fame) > 11);
}

#[test]
fn play_mode_goth_multi_day_stability() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load_viewed(
        &root,
        &house,
        &[],
        Frames::default(),
        Some(GOTH_VIEW_CENTRE),
    )
    .unwrap();
    lot.wait_for_answers();
    assert_eq!(lot.world().indicators[0], 383);

    // Run 50,000 Play Mode ticks (> 1.15 full Sim days, well past tick 16,407
    // and midnight rollover at tick 31,478) answering any interactive dialogs
    // or special panels without ever halting the lot.
    const TARGET_TICKS: u32 = 50_000;
    while lot.ticks() < TARGET_TICKS {
        match lot.step_play() {
            Ok(_) => {}
            Err(StepError::Asking { .. }) => {
                if let Some(asking) = lot.asking() {
                    let choice = *asking.shown.answers.last().unwrap_or(&2);
                    lot.answer(choice).unwrap();
                } else if let Some(asking_sp) = lot.asking_special_panel() {
                    let resp = match asking_sp.shown.request {
                        sims_vm::SpecialPanelRequest::CallNeighbor { .. } => {
                            sims_vm::SpecialPanelResponse::Neighbor(None)
                        }
                        sims_vm::SpecialPanelRequest::DowntownLotPicker
                        | sims_vm::SpecialPanelRequest::VacationLotPicker { .. }
                        | sims_vm::SpecialPanelRequest::OldTownLotPicker { .. }
                        | sims_vm::SpecialPanelRequest::StudioTownLotPicker { .. }
                        | sims_vm::SpecialPanelRequest::MagicTownLotPicker { .. } => {
                            sims_vm::SpecialPanelResponse::Lot(None)
                        }
                        sims_vm::SpecialPanelRequest::WardrobeShop { .. }
                        | sims_vm::SpecialPanelRequest::CharmTransform { .. }
                        | sims_vm::SpecialPanelRequest::PetPicker { .. } => {
                            sims_vm::SpecialPanelResponse::Selection {
                                accepted: false,
                                index: 0,
                            }
                        }
                        sims_vm::SpecialPanelRequest::SpellBook { .. }
                        | sims_vm::SpecialPanelRequest::CookBook { .. } => {
                            sims_vm::SpecialPanelResponse::Dismissed
                        }
                    };
                    lot.answer_special_panel(resp).unwrap();
                } else {
                    panic!("StepError::Asking with neither dialog nor special panel");
                }
            }
            Err(other) => {
                panic!(
                    "Play Mode halted on Goth at tick {} (world.ticks={}): {other}",
                    lot.ticks(),
                    lot.world().ticks
                );
            }
        }
    }
    assert_eq!(lot.ticks(), TARGET_TICKS);
    assert!(
        lot.world().globals[28] >= 1,
        "expected midnight day rollover (days_played={})",
        lot.world().globals[28]
    );
    let plumb_bob = lot.world().indicators[0];
    assert_eq!(plumb_bob, 383);
    assert!(
        lot.world().objects.contains_key(&plumb_bob),
        "plumb bob (object 383) must remain registered after 50,000 Play Mode ticks"
    );
}
