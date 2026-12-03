//! Loading and the idle loop: streams, speed, requests, halts, orders and frames.

use super::*;

/// `0x46cfb3`: a residential lot keeps both saved streams; a lot zoned
/// otherwise reseeds the lot stream, then the global one, from the
/// host clock (`0x46d0d3`, `0x46d0db`), which the port reads as the
/// saved tick count. Lot 0 is residential whatever the table says.
#[test]
fn a_lot_not_zoned_residential_reseeds_both_streams_on_load() {
    let mut program = Program {
        global: 0,
        libraries: BTreeMap::new(),
        semi_globals: BTreeMap::new(),
        careers: None,
        career_texts_end: false,
        labels_hold_no_token: false,
        zoning: BTreeMap::from([(1, 1), (21, 2)]),
        animations: Default::default(),
        people: Default::default(),
        icon_frames: None,
        wardrobe: None,
        ordered_wardrobe: None,
        character_files: Default::default(),
        expansions: 0,
        characters: Default::default(),
    };
    let simulator = |lot: i16| {
        let mut globals = vec![0; 32];
        globals[10] = lot;
        sims_formats::lot::Simulator {
            version: 0x49,
            globals,
            ticks: 0x1234_5678,
            scheduler_cursor: 0,
            funds: 0,
            lot_rng: 0xaaaa,
            global_rng: 0xbbbb,
            pending_funds: 0,
            lot_value: 0,
            objects_value: 0,
            architecture_value: 0,
            budget_days: Vec::new(),
            tail: Vec::new(),
        }
    };
    let streams = |lot: i16, program: &Program| {
        let mut world = World::empty();
        super::read_simulator(&mut world, &simulator(lot), program, None);
        (world.lot_rng.state(), world.global_rng.state())
    };
    assert_eq!(streams(1, &program), (0xaaaa, 0xbbbb));
    assert_eq!(streams(0, &program), (0xaaaa, 0xbbbb));
    assert_eq!(streams(21, &program), (0x1234_5678, 0x1234_5678));
    // A lot the table doesn't zone isn't residential either.
    assert_eq!(streams(30, &program), (0x1234_5678, 0x1234_5678));
    program.zoning.insert(21, 1);
    assert_eq!(streams(21, &program), (0xaaaa, 0xbbbb));
}

#[test]
fn the_idle_loop_runs_a_residential_lot_nobody_lives_on_at_1000() {
    let mut world = World::empty();
    world.globals[16] = 760;
    world.globals[18] = -1;
    let mut lot = lot(world, true, Frames::default());
    lot.tuning = Some(tuning());
    assert!(super::residential(&lot.world, &lot.program));
    lot.step().expect("empty residential lot steps cleanly");
    assert_eq!(lot.world.speed(), 1000);
    assert_eq!(lot.world.globals[18], 760);
    // A lot with no zoning is not residential: the idle loop leaves
    // its speed alone.
    lot.world.globals[10] = 7;
    assert!(!super::residential(&lot.world, &lot.program));
}

#[test]
fn the_idle_loops_speed_is_set_between_ticks_and_a_speed_set_after_stands() {
    let mut world = World::empty();
    world.globals[16] = 760;
    world.globals[18] = -1;
    let mut lot = lot(world, true, Frames::default());
    // Between ticks, before any is due: 1000, once.
    assert_eq!(lot.idle_speed(), Ok(true));
    assert_eq!((lot.world.speed(), lot.world.globals[18]), (1000, 760));
    assert_eq!(lot.idle_speed(), Ok(false));
    // The player's speed set after it stands.
    assert_eq!(lot.set_speed(924), Ok(14));
    assert_eq!(lot.idle_speed(), Ok(false));
    assert_eq!((lot.world.speed(), lot.world.globals[18]), (924, 924));
    // A halted lot takes none.
    lot.halted = true;
    assert_eq!(lot.idle_speed(), Err(OrderError::Halted));
}

#[test]
fn the_idle_loop_serves_and_ages_neighborhood_requests_after_each_update() {
    use sims_sim::{NeighborhoodRequest, NeighborhoodRequestKind, NeighborhoodRequestStatus};
    let request = |subject: i16| NeighborhoodRequest {
        object: 3,
        subject,
        answer: 0,
        kind: NeighborhoodRequestKind::Remake,
        status: NeighborhoodRequestStatus::Pending,
        age: 0,
    };
    let fresh = || {
        let mut world = World::empty();
        world.globals[16] = 760;
        world.globals[18] = -1;
        world.people.push(5);
        let mut lot = lot(world, true, Frames::default());
        lot.tuning = Some(tuning());
        lot
    };
    // A subject that names no person fails (0x42db7c, 0x46dc61), is
    // aged (0x46dbab), and asks for no auto-save.
    let mut lot = fresh();
    let hash = lot.world.hash();
    lot.world.neighborhood_requests.push(request(4));
    assert_eq!(lot.world.hash(), hash);
    lot.step().unwrap();
    assert_eq!(
        lot.world.neighborhood_requests,
        vec![NeighborhoodRequest {
            status: NeighborhoodRequestStatus::Failed,
            age: 1,
            ..request(4)
        }]
    );
    assert!(!lot.auto_save_requested());
    // After an update that showed a special effect the idle call
    // clears global 11 and returns before the pass (0x46da98, 0x46dacc).
    lot.world.globals[super::EFFECT_SHOWN] = 1;
    lot.step().unwrap();
    assert_eq!(lot.world.globals[super::EFFECT_SHOWN], 0);
    assert_eq!(lot.world.neighborhood_requests[0].age, 1);
    lot.step().unwrap();
    assert_eq!(lot.world.neighborhood_requests[0].age, 2);
    // Dropped at age 100, served or not.
    lot.world.neighborhood_requests[0].age = 99;
    lot.world.neighborhood_requests.push(request(-1));
    lot.step().unwrap();
    assert_eq!(lot.world.neighborhood_requests.len(), 1);
    assert_eq!(lot.world.neighborhood_requests[0].age, 1);

    // A person's request needs a service the port lacks: strict mode
    // halts the lot.
    let mut lot = fresh();
    lot.world.neighborhood_requests.push(request(5));
    let Err(StepError::Tick { tick: 1, error, .. }) = lot.step() else {
        panic!("the unported service should stop the tick");
    };
    assert!(error.contains("0x42db51"), "{error}");
    assert_eq!(lot.step().unwrap_err(), StepError::Halted);

    // Play mode fails the request and notes the trap.
    let mut lot = fresh();
    lot.world.neighborhood_requests.push(request(5));
    let update = lot.step_play().unwrap();
    assert_eq!(update.errors.len(), 1);
    assert_eq!(update.errors[0].object, 3);
    assert_eq!(
        lot.world.neighborhood_requests[0].status,
        NeighborhoodRequestStatus::Failed
    );
    assert!(!lot.auto_save_requested());
}

#[test]
fn a_failed_tick_halts_the_lot() {
    // Truncated globals stop the lot update outside any object's tick.
    let mut world = World::empty();
    world.globals.truncate(15);
    let mut lot = lot(world, true, Frames::default());
    lot.tuning = Some(tuning());
    let Err(StepError::Tick { tick: 1, .. }) = lot.step() else {
        panic!("the tick should fail");
    };
    let failed = lot.world().hash_hex();
    for _ in 0..3 {
        assert_eq!(lot.step().unwrap_err(), StepError::Halted);
    }
    assert_eq!(lot.world().hash_hex(), failed);
    assert_eq!(lot.ticks(), 0);
}

#[test]
fn the_view_rotation_is_an_input_taken_modulo_4() {
    let mut lot = lot(World::empty(), true, Frames::default());
    assert_eq!(lot.view_rotation(), 0);
    lot.set_view_rotation(3);
    assert_eq!(lot.view_rotation(), 3);
    lot.set_view_rotation(6);
    assert_eq!(lot.view_rotation(), 2);
    // The lot's state does not hold it.
    assert_eq!(lot.world().hash_hex(), World::empty().hash_hex());
}

#[test]
fn play_mode_still_halts_on_a_failure_outside_an_objects_tick() {
    let mut world = World::empty();
    world.globals.truncate(15);
    let mut lot = lot(world, true, Frames::default());
    lot.tuning = Some(tuning());
    let Err(StepError::Tick {
        tick: 1,
        update: Some(update),
        ..
    }) = lot.step_play()
    else {
        panic!("the tick should fail, with what came before it");
    };
    // Nothing was caught or skipped before the clock failed.
    assert!(update.errors.is_empty() && update.frame_errors.is_empty());
    assert_eq!(lot.step_play().unwrap_err(), StepError::Halted);
    assert_eq!(lot.play, Play::default());
}

#[test]
fn an_order_that_fails_changes_nothing_and_a_halted_lot_takes_none() {
    let mut lot = lot(World::empty(), true, Frames::default());
    let before = lot.world().hash_hex();
    assert!(matches!(
        lot.queue_interaction(1, 2, 3),
        Err(OrderError::Refused(_))
    ));
    assert_eq!(lot.world().hash_hex(), before);
    assert!(!lot.halted);
    lot.halted = true;
    assert_eq!(lot.queue_interaction(1, 2, 3), Err(OrderError::Halted));
    let mut unloaded = super::tests::lot(World::empty(), false, Frames::default());
    assert_eq!(
        unloaded.queue_interaction(1, 2, 3),
        Err(OrderError::Incomplete)
    );
}

#[test]
fn missing_motive_constants_fail_only_a_step() {
    // The load does not need them; the step says so, changes nothing,
    // and does not halt (a later step fails the same way).
    let mut lot = lot(World::empty(), true, Frames::default());
    let before = lot.world().hash_hex();
    for _ in 0..2 {
        let Err(StepError::Tuning(error)) = lot.step() else {
            panic!("the step should want the motive constants");
        };
        assert!(error.contains("tuning table"), "{error}");
    }
    assert_eq!(lot.world().hash_hex(), before);
    assert!(!lot.halted);
}

#[test]
fn an_incomplete_load_runs_no_tick() {
    let mut lot = lot(World::empty(), false, Frames::default());
    lot.tuning = Some(tuning());
    let before = lot.world().hash_hex();
    assert_eq!(lot.step().unwrap_err(), StepError::Incomplete);
    assert_eq!(lot.world().hash_hex(), before);
}

#[test]
fn a_frame_list_reads_ticks_and_repeats() {
    let frames = Frames::parse("0,2,10+5").unwrap();
    let drawn: Vec<u32> = (0..=21).filter(|&t| frames.after(t)).collect();
    assert_eq!(drawn, [0, 2, 10, 15, 20]);
    let every = Frames::parse("3+").unwrap();
    let drawn: Vec<u32> = (0..=6).filter(|&t| every.after(t)).collect();
    assert_eq!(drawn, [3, 4, 5, 6]);
    assert_eq!(Frames::parse("none").unwrap().every, []);
    assert_eq!(Frames::parse("4+0"), None);
    assert_eq!(Frames::parse("x"), None);
    let default = Frames::default();
    let drawn: Vec<u32> = (0..=100).filter(|&t| default.after(t)).collect();
    assert_eq!(drawn, [0, 1, 2, 3, 33, 63, 93]);
    assert_eq!(Frames::parse("0,1,2,3,33+30"), Some(default));
}

#[test]
fn a_frame_list_keeps_every_repeating_schedule() {
    let frames = Frames::parse("0+2,1+3").unwrap();
    let drawn: Vec<u32> = (0..=10).filter(|&t| frames.after(t)).collect();
    assert_eq!(drawn, [0, 1, 2, 4, 6, 7, 8, 10]);
}

/// `0x46ceb9`: every house the game builds gets a new simulator whose
/// init zeroes global 25 (`0x46cf37`), and the load keeps that 0, so the
/// next lot's load is given 0 whatever the lot left held. Free will, the
/// game's option, is carried.
#[test]
fn the_next_lot_loads_global_25_at_zero_and_keeps_free_will() {
    let mut world = World::empty();
    world.globals[25] = 7;
    world.globals[30] = 0;
    let left = lot(world, true, Frames::parse("none").unwrap());
    let context = crate::travel::HeldGame::of(&left).context();
    assert_eq!(context.global25, 0);
    assert_eq!(context.free_will, 0);
    assert_eq!(
        context.global25,
        sims_sim::load::Context::COMPLETE_COLLECTION.global25
    );
}
