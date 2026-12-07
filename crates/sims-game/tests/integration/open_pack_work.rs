//! The open pack's Sims earn a living: a starter Sim signs on at the
//! clean-room repair co-op on the wall phone, walks out to the front door
//! for an hour-long shift that wears it down, and brings home its pay; the
//! door offers one shift a day, none through a locked door or to a worn-out
//! Sim; enough shifts and Mechanical skill promote the Sim, for more pay;
//! quitting on the phone ends the job; a shift called off on the walk or
//! partway pays nothing; an employed Sim heads out to work on its own in
//! working hours, but not after them; every front door keeps the record, so
//! buying or selling one loses nothing while another stands; and the
//! phone's calls check again once the Sim reaches the phone.
//!
//! The co-op's record of a Sim is the front door's relationship row toward
//! it (`open-pack/common/work.antics`), which these tests read and set up
//! through the world: the `.antics` specs cannot.

use crate::common::{object_id, open_pack_game, patch_world};
use sims_formats::saved_objects::Relationship;
use sims_game::game::Game;

/// The open pack's wall phone and front door.
const PHONE: u32 = 0x7F00_0030;
const DOOR: u32 = 0x7F00_0080;

/// The phone's menu numbers.
const FIND_WORK: u32 = 3;
const QUIT_WORK: u32 = 4;
/// The door's menu number for a shift.
const GO_TO_WORK: u32 = 3;

/// The phone's attributes for the outcome of its last call and the calls
/// made.
const PHONE_LAST_OUTCOME: usize = 1;
const PHONE_COMPLETED_CALLS: usize = 2;

/// The door's attributes counting finished and cut-short shifts, and
/// promotions.
const DOOR_SHIFTS_WORKED: usize = 3;
const DOOR_SHIFTS_CUT_SHORT: usize = 4;
const DOOR_PROMOTIONS: usize = 5;

/// A shift's pay by tier, the promotion bonus, and the budget category they
/// go to.
const WAGES: [i32; 3] = [60, 95, 140];
const PROMOTION_BONUS: i32 = 75;
const WAGE_CATEGORY: usize = 1;

/// A shift: 40 stretches of 45 ticks.
const SHIFT_TICKS: u32 = 1_800;

/// Globals: the hour and the days played.
const HOUR: usize = 0;
const DAYS_PLAYED: usize = 28;

/// Person data: Mechanical skill, and the word that stops motives decaying.
const MECHANICAL: usize = 12;
const NO_MOTIVE_DECAY: usize = 29;

/// Motives.
const ENERGY: usize = 5;
const HUNGER: usize = 7;
const HYGIENE: usize = 8;
const BLADDER: usize = 9;
const SOCIAL: usize = 14;
const FUN: usize = 15;

/// The co-op's record of a Sim: its tier (0 no job), the shifts finished at
/// it, whether it finished one yet (1), and the day of the last one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Record {
    tier: i32,
    shifts: i32,
    worked: i32,
    day: i32,
}

/// The co-op's record of `sim` at `door`: the door's relationship row toward
/// the Sim, a missing row or column reading 0.
fn record(game: &Game, door: u16, sim: u16) -> Record {
    let key = i32::from(sim as i16);
    let values = game.lot().world().objects[&door]
        .relationships
        .iter()
        .find(|r| r.present != 0 && r.target == key)
        .map(|r| r.values.clone())
        .unwrap_or_default();
    let at = |i: usize| values.get(i).copied().unwrap_or(0);
    Record {
        tier: at(0),
        shifts: at(1),
        worked: at(2),
        day: at(3),
    }
}

/// Writes `rec` as the co-op's record of each of `sims` at `door`.
fn set_record(game: &mut Game, door: u16, sims: &[u16], rec: Record) {
    patch_world(game, |world| {
        let rows = &mut world.objects.get_mut(&door).unwrap().relationships;
        for &sim in sims {
            let key = i32::from(sim as i16);
            rows.retain(|r| r.target != key);
            rows.push(Relationship {
                present: 1,
                target: key,
                values: vec![rec.tier, rec.shifts, rec.worked, rec.day],
            });
        }
    });
}

/// The first tier, with no shift worked yet.
const NEW_HIRE: Record = Record {
    tier: 1,
    shifts: 0,
    worked: 0,
    day: 0,
};

fn attr(game: &Game, id: u16, index: usize) -> i16 {
    game.lot().world().objects[&id].attributes[index]
}

fn motive(game: &Game, sim: u16, motive: usize) -> f32 {
    game.lot().world().objects[&sim]
        .person
        .as_ref()
        .expect("a person")
        .motives[motive]
}

fn funds(game: &Game) -> i32 {
    game.lot().world().budget.funds
}

/// Today's budget entry for `category` (income is negative).
fn today(game: &Game, category: usize) -> i32 {
    game.lot().world().budget.days[0].expect("today's entry")[category]
}

fn days_played(game: &Game) -> i32 {
    i32::from(game.lot().world().globals[DAYS_PLAYED])
}

/// The household's Sims, the selected one first.
fn household(game: &Game) -> (u16, u16) {
    let me = game.local_selected_sim().expect("a selected Sim");
    let other = game
        .lot()
        .world()
        .objects
        .iter()
        .find(|(id, o)| **id != me && o.person.is_some())
        .map(|(&id, _)| id)
        .expect("a second Sim");
    (me, other)
}

/// The menu numbers `sim` is offered on `object`.
fn menu(game: &mut Game, sim: u16, object: u16) -> Vec<u32> {
    let mut menus: Vec<u32> = game
        .lot_mut()
        .pie_menu(sim, object)
        .expect("a listing")
        .entries
        .into_iter()
        .map(|e| e.action.table_index as u32)
        .collect();
    menus.sort_unstable();
    menus
}

fn offered(game: &mut Game, sim: u16, object: u16, entry: u32) -> bool {
    menu(game, sim, object).contains(&entry)
}

fn active(game: &Game, sim: u16) -> sims_formats::saved_objects::Interaction {
    game.lot().world().objects[&sim]
        .person
        .as_ref()
        .unwrap()
        .active
        .clone()
}

/// Where object `id` stands, in tiles.
fn tile(game: &Game, id: u16) -> [f64; 2] {
    let p = game.lot().world().objects[&id].position;
    [f64::from(p[0]) / 16.0, f64::from(p[1]) / 16.0]
}

fn tiles_apart(game: &Game, a: u16, b: u16) -> f64 {
    let ([ax, ay], [bx, by]) = (tile(game, a), tile(game, b));
    let (dx, dy) = (ax - bx, ay - by);
    (dx * dx + dy * dy).sqrt()
}

/// Sets `motives` on each of `sims`.
fn set_motives(game: &mut Game, sims: &[u16], motives: &[(usize, f32)]) {
    patch_world(game, |world| {
        for id in sims {
            let person = world.objects.get_mut(id).unwrap().person.as_mut().unwrap();
            for &(motive, value) in motives {
                person.motives[motive] = value;
            }
        }
    });
}

/// Sets person data `word` to `value` on `sim`.
fn set_person(game: &mut Game, sim: u16, word: usize, value: i16) {
    patch_world(game, |world| {
        world
            .objects
            .get_mut(&sim)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[word] = value;
    });
}

/// Every need comfortably met, so nothing pulls a Sim off its work.
fn rested(game: &mut Game, sims: &[u16]) {
    let full: Vec<(usize, f32)> = [ENERGY, HUNGER, HYGIENE, BLADDER, SOCIAL, FUN]
        .into_iter()
        .map(|m| (m, 90.0))
        .collect();
    set_motives(game, sims, &full);
}

/// Runs ticks until `done` holds (at most `limit`), failing on an error or
/// a stop; returns how many ran.
#[track_caller]
fn run_until(game: &mut Game, limit: u32, mut done: impl FnMut(&Game) -> bool) -> u32 {
    let mut ran = 0;
    while ran < limit && !done(game) {
        assert_eq!(game.run(1), 1, "the lot stopped: {:?}", game.stopped());
        ran += 1;
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
    ran
}

/// Queues `menu` of `target` on `sim` and runs until it has started;
/// returns its uid.
#[track_caller]
fn start(game: &mut Game, sim: u16, target: u16, menu: u32) -> i32 {
    let uid = game
        .lot_mut()
        .queue_interaction(sim, target, menu)
        .expect("an order")
        .expect("the queue takes it");
    run_until(game, 300, |g| active(g, sim).uid == uid);
    assert_eq!(active(game, sim).uid, uid, "menu {menu} starts");
    uid
}

/// Sends `sim` out for a shift and runs until it is over; returns the
/// ticks it took.
#[track_caller]
fn work_a_shift(game: &mut Game, sim: u16, door: u16) -> u32 {
    rested(game, &[sim]);
    let uid = start(game, sim, door, GO_TO_WORK);
    let ran = run_until(game, 4_000, |g| active(g, sim).uid != uid);
    assert_ne!(active(game, sim).uid, uid, "the shift ends ({ran} ticks)");
    ran
}

/// Answers the dialog the lot is waiting on with its first button, once it
/// asks.
#[track_caller]
fn answer_first_button(game: &mut Game) {
    let mut ran = 0;
    while ran < 1_000 && game.asking().is_none() {
        game.run(1);
        ran += 1;
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
    let asking = game.asking().expect("a question").shown.object;
    game.answer(asking, 0);
}

#[test]
fn a_starter_sim_signs_on_works_a_shift_and_brings_home_pay() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let phone = object_id(&game, PHONE);
    let door = object_id(&game, DOOR);
    assert!(offered(&mut game, me, phone, FIND_WORK));
    assert!(!offered(&mut game, me, phone, QUIT_WORK));
    assert!(
        !offered(&mut game, me, door, GO_TO_WORK),
        "no shift without a job"
    );

    // Signing on, at the phone.
    rested(&mut game, &[me, other]);
    start(&mut game, me, phone, FIND_WORK);
    run_until(&mut game, 1_000, |g| record(g, door, me).tier == 1);
    assert_eq!(
        record(&game, door, me),
        NEW_HIRE,
        "the Sim signs on at the first tier"
    );
    assert!(
        tiles_apart(&game, me, phone) < 1.6,
        "it called from the phone"
    );
    assert_eq!(
        record(&game, door, other),
        Record::default(),
        "the other Sim has no job"
    );
    assert!(offered(&mut game, me, phone, QUIT_WORK));
    assert!(!offered(&mut game, me, phone, FIND_WORK));
    assert!(offered(&mut game, me, door, GO_TO_WORK));
    assert!(
        !offered(&mut game, other, door, GO_TO_WORK),
        "the job is the Sim's own"
    );

    // A shift, out at the front door. With the Sim's motives held still,
    // what changes them is the shift alone.
    rested(&mut game, &[me, other]);
    set_motives(&mut game, &[me], &[(SOCIAL, 10.0)]);
    set_person(&mut game, me, NO_MOTIVE_DECAY, 1);
    let day = days_played(&game);
    let (funds_before, income_before) = (funds(&game), today(&game, WAGE_CATEGORY));
    let others_before: i32 = (0..8)
        .filter(|&c| c != WAGE_CATEGORY)
        .map(|c| today(&game, c))
        .sum();
    let before = |m| motive(&game, me, m);
    let (energy, hunger, hygiene, fun, social) = (
        before(ENERGY),
        before(HUNGER),
        before(HYGIENE),
        before(FUN),
        before(SOCIAL),
    );
    let uid = start(&mut game, me, door, GO_TO_WORK);
    let walk = run_until(&mut game, 1_000, |g| motive(g, me, ENERGY) != energy);
    assert!(
        tiles_apart(&game, me, door) < 2.0,
        "the shift starts at the door, after a {walk}-tick walk"
    );
    assert_eq!(funds(&game), funds_before, "nothing is paid up front");
    let shift = run_until(&mut game, 2_000, |g| {
        today(g, WAGE_CATEGORY) != income_before
    });
    assert!(
        (SHIFT_TICKS..SHIFT_TICKS + 40).contains(&shift),
        "a shift is an hour of work (1800 ticks), paid at its end, not after {shift}"
    );
    assert_eq!(
        attr(&game, door, DOOR_SHIFTS_WORKED),
        1,
        "the pay comes as the shift is counted"
    );
    run_until(&mut game, 100, |g| active(g, me).uid != uid);
    assert_ne!(active(&game, me).uid, uid, "the shift is over");
    assert_eq!(attr(&game, door, DOOR_SHIFTS_CUT_SHORT), 0);
    let after = |m| motive(&game, me, m);
    assert_eq!(
        [
            after(ENERGY),
            after(HUNGER),
            after(HYGIENE),
            after(FUN),
            after(SOCIAL)
        ],
        [
            energy - 40.0,
            hunger - 20.0,
            hygiene - 20.0,
            fun - 10.0,
            social + 80.0
        ],
        "40 stretches: Energy and two Social each, Hunger and Hygiene every other, Fun every fourth"
    );
    assert_eq!(
        record(&game, door, me),
        Record {
            tier: 1,
            shifts: 1,
            worked: 1,
            day
        }
    );
    assert_eq!(
        today(&game, WAGE_CATEGORY),
        income_before - WAGES[0],
        "the wage is booked as income"
    );
    let others_after: i32 = (0..8)
        .filter(|&c| c != WAGE_CATEGORY)
        .map(|c| today(&game, c))
        .sum();
    assert_eq!(
        funds(&game),
        funds_before + WAGES[0] - (others_after - others_before),
        "the household is paid, whatever else it spent meanwhile"
    );
    set_person(&mut game, me, NO_MOTIVE_DECAY, 0);

    // One shift a day.
    rested(&mut game, &[me]);
    assert!(!offered(&mut game, me, door, GO_TO_WORK));
    patch_world(&mut game, |world| world.globals[DAYS_PLAYED] += 1);
    assert!(
        offered(&mut game, me, door, GO_TO_WORK),
        "a new day, a new shift"
    );

    // Quitting, at the phone, after saying so. The day's shift stays
    // counted, so signing on again buys no second shift today.
    start(&mut game, me, phone, QUIT_WORK);
    answer_first_button(&mut game);
    run_until(&mut game, 200, |g| record(g, door, me).tier == 0);
    assert_eq!(
        record(&game, door, me),
        Record {
            tier: 0,
            shifts: 0,
            worked: 1,
            day
        },
        "the Sim quit"
    );
    assert!(offered(&mut game, me, phone, FIND_WORK));
    assert!(!offered(&mut game, me, door, GO_TO_WORK));
}

/// The door's guards with a job on record: once a day, never through a
/// locked door, never for a Sim worn down to the floor.
#[test]
fn the_door_offers_a_shift_once_a_day_through_an_unlocked_door_to_a_fit_sim() {
    let mut game = open_pack_game();
    let (me, _) = household(&game);
    let door = object_id(&game, DOOR);
    patch_world(&mut game, |world| world.globals[DAYS_PLAYED] = 3);
    let today = days_played(&game);
    set_record(&mut game, door, &[me], NEW_HIRE);
    rested(&mut game, &[me]);
    assert!(offered(&mut game, me, door, GO_TO_WORK));

    // A shift worked today or yesterday.
    for (day, offer) in [(today, false), (today - 1, true)] {
        let worked = Record {
            tier: 1,
            shifts: 1,
            worked: 1,
            day,
        };
        set_record(&mut game, door, &[me], worked);
        assert_eq!(
            offered(&mut game, me, door, GO_TO_WORK),
            offer,
            "worked on day {day}"
        );
    }
    // On day 0 a new hire's record also reads day 0: with no shift worked
    // yet, that is no shift worked today.
    patch_world(&mut game, |world| world.globals[DAYS_PLAYED] = 0);
    set_record(&mut game, door, &[me], NEW_HIRE);
    assert!(
        offered(&mut game, me, door, GO_TO_WORK),
        "a first shift on day 0 is offered"
    );
    patch_world(&mut game, |world| world.globals[DAYS_PLAYED] = today as i16);

    // Worn down to the floor of -50, or just above it.
    for need in [HUNGER, BLADDER, ENERGY] {
        rested(&mut game, &[me]);
        set_motives(&mut game, &[me], &[(need, -50.0)]);
        assert!(
            !offered(&mut game, me, door, GO_TO_WORK),
            "motive {need} at -50"
        );
        set_motives(&mut game, &[me], &[(need, -49.0)]);
        assert!(
            offered(&mut game, me, door, GO_TO_WORK),
            "motive {need} at -49"
        );
    }

    // Locked, then unlocked.
    rested(&mut game, &[me]);
    patch_world(&mut game, |world| {
        world.objects.get_mut(&door).unwrap().attributes[2] = 1;
    });
    assert!(!offered(&mut game, me, door, GO_TO_WORK), "locked");
    patch_world(&mut game, |world| {
        world.objects.get_mut(&door).unwrap().attributes[2] = 0;
    });
    assert!(offered(&mut game, me, door, GO_TO_WORK), "unlocked");
}

/// Three shifts at a tier with enough Mechanical skill move the Sim up, with
/// a bonus, and the next tier pays more; the top tier stays the top.
#[test]
fn shifts_and_mechanical_skill_promote_a_sim_to_better_pay() {
    let mut game = open_pack_game();
    let (me, _) = household(&game);
    let door = object_id(&game, DOOR);
    let next_day = |game: &mut Game| patch_world(game, |world| world.globals[DAYS_PLAYED] += 1);

    // Two shifts in at the first tier, one short of the Mechanical skill: the
    // third shift pays the first tier's wage and promotes nobody.
    set_person(&mut game, me, MECHANICAL, 199);
    set_record(
        &mut game,
        door,
        &[me],
        Record {
            tier: 1,
            shifts: 2,
            ..Record::default()
        },
    );
    let income = today(&game, WAGE_CATEGORY);
    work_a_shift(&mut game, me, door);
    assert_eq!(today(&game, WAGE_CATEGORY), income - WAGES[0]);
    assert_eq!(record(&game, door, me).tier, 1);
    assert_eq!(record(&game, door, me).shifts, 3);
    assert_eq!(attr(&game, door, DOOR_PROMOTIONS), 0);

    // With the skill, the next shift promotes the Sim, with the bonus.
    set_person(&mut game, me, MECHANICAL, 200);
    next_day(&mut game);
    let income = today(&game, WAGE_CATEGORY);
    work_a_shift(&mut game, me, door);
    assert_eq!(
        today(&game, WAGE_CATEGORY),
        income - WAGES[0] - PROMOTION_BONUS,
        "the shift's pay at the old tier, and the bonus"
    );
    assert_eq!(record(&game, door, me).tier, 2);
    assert_eq!(
        record(&game, door, me).shifts,
        0,
        "shifts count again from the new tier"
    );
    assert_eq!(attr(&game, door, DOOR_PROMOTIONS), 1);

    // The second tier pays more.
    next_day(&mut game);
    let income = today(&game, WAGE_CATEGORY);
    work_a_shift(&mut game, me, door);
    assert_eq!(today(&game, WAGE_CATEGORY), income - WAGES[1]);

    // The top tier asks for 400 Mechanical; then it pays most, and nothing
    // promotes past it.
    let day = days_played(&game);
    set_record(
        &mut game,
        door,
        &[me],
        Record {
            tier: 2,
            shifts: 2,
            worked: 1,
            day,
        },
    );
    set_person(&mut game, me, MECHANICAL, 400);
    next_day(&mut game);
    let income = today(&game, WAGE_CATEGORY);
    work_a_shift(&mut game, me, door);
    assert_eq!(
        today(&game, WAGE_CATEGORY),
        income - WAGES[1] - PROMOTION_BONUS
    );
    assert_eq!(record(&game, door, me).tier, 3);
    let day = days_played(&game);
    set_record(
        &mut game,
        door,
        &[me],
        Record {
            tier: 3,
            shifts: 5,
            worked: 1,
            day,
        },
    );
    set_person(&mut game, me, MECHANICAL, 1_000);
    next_day(&mut game);
    let income = today(&game, WAGE_CATEGORY);
    work_a_shift(&mut game, me, door);
    assert_eq!(today(&game, WAGE_CATEGORY), income - WAGES[2]);
    assert_eq!(record(&game, door, me).tier, 3);
    assert_eq!(attr(&game, door, DOOR_PROMOTIONS), 2);
}

/// Whether `sim` is running the door's Go to Work.
fn at_work(game: &Game, sim: u16, door: u16) -> bool {
    let a = active(game, sim);
    a.uid != 0 && a.target == door as i16 && a.table_index == GO_TO_WORK as i32
}

#[test]
fn employed_sims_head_out_to_work_on_their_own_in_working_hours() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let door = object_id(&game, DOOR);
    set_record(&mut game, door, &[me, other], NEW_HIRE);
    rested(&mut game, &[me, other]);

    // After hours, nobody heads out.
    patch_world(&mut game, |world| world.globals[HOUR] = 19);
    for tick in 0..1_500 {
        assert_eq!(game.run(1), 1, "the lot stopped: {:?}", game.stopped());
        for sim in [me, other] {
            assert!(
                !at_work(&game, sim, door),
                "tick {tick}: Sim {sim} went to work after hours"
            );
        }
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
    assert_eq!(attr(&game, door, DOOR_SHIFTS_WORKED), 0);

    // In working hours, but tired: they rest first.
    rested(&mut game, &[me, other]);
    set_motives(&mut game, &[me, other], &[(ENERGY, -25.0)]);
    patch_world(&mut game, |world| world.globals[HOUR] = 9);
    for tick in 0..600 {
        assert_eq!(game.run(1), 1, "the lot stopped: {:?}", game.stopped());
        for sim in [me, other] {
            assert!(
                !at_work(&game, sim, door) || motive(&game, sim, ENERGY) > -20.0,
                "tick {tick}: Sim {sim} went to work too tired"
            );
        }
    }

    // In working hours and rested, they do.
    set_record(&mut game, door, &[me, other], NEW_HIRE);
    rested(&mut game, &[me, other]);
    patch_world(&mut game, |world| world.globals[HOUR] = 9);
    let ran = run_until(&mut game, 1_800, |g| {
        at_work(g, me, door) || at_work(g, other, door)
    });
    let worker = [me, other]
        .into_iter()
        .find(|&s| at_work(&game, s, door))
        .unwrap_or_else(|| panic!("nobody headed out to work within {ran} ticks"));
    let worked = |g: &Game| record(g, door, worker).shifts == 1;
    let ran = run_until(&mut game, 4_000, worked);
    assert!(
        worked(&game),
        "Sim {worker} finished its shift ({ran} ticks)"
    );
    assert_eq!(attr(&game, door, DOOR_SHIFTS_CUT_SHORT), 0);
}

/// A shift the player calls off partway pays nothing and is not counted:
/// the Sim may head out again the same day.
#[test]
fn a_shift_called_off_partway_pays_nothing_and_can_be_worked_again() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let door = object_id(&game, DOOR);
    set_record(&mut game, door, &[me], NEW_HIRE);
    rested(&mut game, &[me, other]);
    let income_before = today(&game, WAGE_CATEGORY);
    let uid = start(&mut game, me, door, GO_TO_WORK);
    // Well into the shift, at the door.
    run_until(&mut game, 1_500, |g| tiles_apart(g, me, door) < 2.0);
    run_until(&mut game, 300, |_| false);
    assert_eq!(active(&game, me).uid, uid, "still at work");
    assert!(game.lot_mut().cancel(me, uid).expect("the cancel").counts);
    let stopped = run_until(&mut game, 120, |g| active(g, me).uid != uid);
    assert!(
        stopped < 60,
        "the shift ends soon after the cancel, not after {stopped} ticks"
    );
    assert_eq!(attr(&game, door, DOOR_SHIFTS_CUT_SHORT), 1);
    assert_eq!(attr(&game, door, DOOR_SHIFTS_WORKED), 0);
    assert_eq!(record(&game, door, me), NEW_HIRE, "nothing counted");
    assert_eq!(today(&game, WAGE_CATEGORY), income_before, "no pay");
    rested(&mut game, &[me]);
    assert!(
        offered(&mut game, me, door, GO_TO_WORK),
        "the day's shift is still to work"
    );
}

/// A shift called off on the walk out never starts: nothing is paid,
/// counted or cut short.
#[test]
fn a_shift_called_off_on_the_walk_out_never_starts() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let door = object_id(&game, DOOR);
    set_record(&mut game, door, &[me], NEW_HIRE);
    rested(&mut game, &[me, other]);
    let income_before = today(&game, WAGE_CATEGORY);
    let far = tiles_apart(&game, me, door);
    assert!(far > 3.0, "the Sim starts {far} tiles from the door");
    let uid = start(&mut game, me, door, GO_TO_WORK);
    run_until(&mut game, 10, |_| false);
    assert!(
        tiles_apart(&game, me, door) > 2.0,
        "still on its way to the door"
    );
    assert!(game.lot_mut().cancel(me, uid).expect("the cancel").counts);
    let stopped = run_until(&mut game, 120, |g| active(g, me).uid != uid);
    assert!(
        stopped < 60,
        "the walk ends soon after the cancel ({stopped} ticks)"
    );
    assert_eq!(attr(&game, door, DOOR_SHIFTS_CUT_SHORT), 0);
    assert_eq!(attr(&game, door, DOOR_SHIFTS_WORKED), 0);
    assert_eq!(record(&game, door, me), NEW_HIRE);
    assert_eq!(today(&game, WAGE_CATEGORY), income_before, "no pay");
}

/// Buys another front door in ordinary Buy Mode (the `move_objects` cheat
/// off), on the first tile near the lot's own that takes it; returns it.
#[track_caller]
fn buy_door(game: &mut Game) -> u16 {
    let near = tile(game, object_id(game, DOOR));
    let (x0, y0) = (near[0] as i32, near[1] as i32);
    assert!(!game.lot().move_objects(), "the cheat is off");
    let mut cursor = game
        .lot_mut()
        .buy_start(DOOR, 1, 0)
        .expect("buy_start")
        .expect("a cursor");
    for reach in 1..10 {
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                let fine = [(x0 + dx) * 16 + 8, (y0 + dy) * 16 + 8];
                if game
                    .lot_mut()
                    .buy_move(&mut cursor, fine, 1)
                    .expect("buy_move")
                {
                    return game.lot_mut().buy_commit(&cursor).expect("commit");
                }
            }
        }
    }
    panic!("no free tile for a second door");
}

/// Sells `object` back from the lot, with the `move_objects` cheat's
/// bypass (as a player may, even with a Sim busy on the lot).
#[track_caller]
fn sell(game: &mut Game, object: u16) {
    game.lot_mut().set_move_objects(true);
    let held = game
        .lot_mut()
        .buy_pick_up(object)
        .expect("buy_pick_up")
        .expect("picked up");
    assert!(game.lot_mut().buy_sell(&held).expect("buy_sell"), "sold");
    game.lot_mut().set_move_objects(false);
}

/// Every front door keeps the co-op's record: a door bought after signing
/// on hides nothing and catches up at the next change, and selling a door
/// takes nothing with it while another stands.
#[test]
fn a_door_bought_or_sold_after_signing_on_keeps_the_job_and_the_days_shift() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let phone = object_id(&game, PHONE);
    let door = object_id(&game, DOOR);
    rested(&mut game, &[me, other]);
    start(&mut game, me, phone, FIND_WORK);
    run_until(&mut game, 1_000, |g| record(g, door, me).tier == 1);

    // A new door takes a copy of the record as it is bought.
    let second = buy_door(&mut game);
    assert_eq!(record(&game, second, me), NEW_HIRE);
    assert_eq!(record(&game, second, other), Record::default(), "no job");
    rested(&mut game, &[me]);
    assert!(offered(&mut game, me, second, GO_TO_WORK), "the new door");
    assert!(offered(&mut game, me, door, GO_TO_WORK), "the old door");
    assert!(!offered(&mut game, me, phone, FIND_WORK), "still employed");

    // A shift through the new door counts at both, paid once.
    let income_before = today(&game, WAGE_CATEGORY);
    work_a_shift(&mut game, me, second);
    let worked = Record {
        tier: 1,
        shifts: 1,
        worked: 1,
        day: days_played(&game),
    };
    assert_eq!(record(&game, second, me), worked, "the new door caught up");
    assert_eq!(record(&game, door, me), worked);
    assert_eq!(today(&game, WAGE_CATEGORY), income_before - WAGES[0]);
    rested(&mut game, &[me]);
    assert!(!offered(&mut game, me, door, GO_TO_WORK), "one shift a day");

    // Selling the first door leaves the record on the second: the Sim is
    // still employed, with the day's shift worked, and cannot sign on again.
    sell(&mut game, door);
    rested(&mut game, &[me]);
    assert_eq!(record(&game, second, me), worked);
    assert!(
        !offered(&mut game, me, second, GO_TO_WORK),
        "today's shift is done"
    );
    assert!(
        !offered(&mut game, me, phone, FIND_WORK),
        "no second job today"
    );
    assert!(offered(&mut game, me, phone, QUIT_WORK));
    patch_world(&mut game, |world| world.globals[DAYS_PLAYED] += 1);
    assert!(offered(&mut game, me, second, GO_TO_WORK), "a new day");
}

/// A door bought after signing on takes its copy of the record as it is
/// bought, so selling the starter door straight away, before any shift or
/// other change writes the record again, leaves the Sim employed: it still
/// goes to work through the new door, and is paid there.
#[test]
fn selling_the_starter_door_right_after_buying_another_keeps_the_job() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let phone = object_id(&game, PHONE);
    let door = object_id(&game, DOOR);
    rested(&mut game, &[me, other]);
    start(&mut game, me, phone, FIND_WORK);
    run_until(&mut game, 1_000, |g| record(g, door, me).tier == 1);
    assert_eq!(record(&game, door, me), NEW_HIRE);

    let second = buy_door(&mut game);
    sell(&mut game, door);
    assert!(game.lot().world().objects[&door].data[29] < 0, "sold");
    rested(&mut game, &[me]);
    assert_eq!(record(&game, second, me), NEW_HIRE, "the job survives");
    assert!(!has_row(&game, second, other), "no job, no row");
    assert!(!offered(&mut game, me, phone, FIND_WORK), "still employed");
    assert!(offered(&mut game, me, phone, QUIT_WORK));
    assert!(offered(&mut game, me, second, GO_TO_WORK), "the new door");

    let income_before = today(&game, WAGE_CATEGORY);
    work_a_shift(&mut game, me, second);
    assert_eq!(attr(&game, second, DOOR_SHIFTS_WORKED), 1);
    assert_eq!(today(&game, WAGE_CATEGORY), income_before - WAGES[0]);
    assert_eq!(
        record(&game, second, me),
        Record {
            tier: 1,
            shifts: 1,
            worked: 1,
            day: days_played(&game),
        }
    );
}

/// Whether `door` keeps any row toward `sim` (a Sim with no job has none).
fn has_row(game: &Game, door: u16, sim: u16) -> bool {
    let key = i32::from(sim as i16);
    game.lot().world().objects[&door]
        .relationships
        .iter()
        .any(|r| r.present != 0 && r.target == key)
}

/// A door bought onto the lot takes, column by column, the highest of the
/// records the doors on the lot keep (a shift count from one, a later day
/// from another), never one from a door already sold, and makes no row for
/// a Sim with no job.
#[test]
fn a_bought_door_takes_the_highest_record_of_the_doors_on_the_lot() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let door = object_id(&game, DOOR);
    let starter = Record {
        tier: 2,
        shifts: 5,
        worked: 0,
        day: 3,
    };
    set_record(&mut game, door, &[me], starter);

    let second = buy_door(&mut game);
    assert_eq!(record(&game, second, me), starter, "a copy of the one door");
    assert!(!has_row(&game, second, other), "no job, no row");

    let newer = Record {
        tier: 1,
        shifts: 7,
        worked: 1,
        day: 6,
    };
    set_record(&mut game, second, &[me], newer);
    let third = buy_door(&mut game);
    let highest = Record {
        tier: 2,
        shifts: 7,
        worked: 1,
        day: 6,
    };
    assert_eq!(record(&game, third, me), highest, "the highest of each");
    assert!(!has_row(&game, third, other));

    // The starter door, sold with a record above every other, is off the
    // lot: the next door bought takes nothing from it.
    set_record(
        &mut game,
        door,
        &[me],
        Record {
            tier: 3,
            shifts: 9,
            worked: 1,
            day: 9,
        },
    );
    sell(&mut game, door);
    assert!(game.lot().world().objects[&door].data[29] < 0, "sold");
    let fourth = buy_door(&mut game);
    assert_eq!(
        record(&game, fourth, me),
        highest,
        "nothing from a sold door"
    );
    assert!(!has_row(&game, fourth, other));
}

/// A fresh lot with `menu` of the phone queued on the selected Sim and the
/// Sim still walking over; returns the game, the Sim, the phone, the door
/// and the call's uid.
#[track_caller]
fn calling_the_co_op(menu: u32, rec: Record) -> (Game, u16, u16, u16, i32) {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let phone = object_id(&game, PHONE);
    let door = object_id(&game, DOOR);
    set_record(&mut game, door, &[me], rec);
    rested(&mut game, &[me, other]);
    let far = tiles_apart(&game, me, phone);
    assert!(far > 3.0, "the Sim starts {far} tiles from the phone");
    let uid = start(&mut game, me, phone, menu);
    assert!(tiles_apart(&game, me, phone) > 1.6, "still on its way");
    (game, me, phone, door, uid)
}

/// The phone's outcome of its last call, and the calls made.
fn calls(game: &Game, phone: u16) -> (i16, i16) {
    (
        attr(game, phone, PHONE_LAST_OUTCOME),
        attr(game, phone, PHONE_COMPLETED_CALLS),
    )
}

/// The phone's co-op calls check again once the Sim reaches the phone: a
/// job taken or left meanwhile, or the last front door sold, calls them off
/// without a word.
#[test]
fn a_co_op_call_goes_ahead_only_if_it_still_can_when_the_sim_reaches_the_phone() {
    // Signed on while walking over: the call is off.
    let (mut game, me, phone, door, uid) = calling_the_co_op(FIND_WORK, Record::default());
    let promoted = Record {
        tier: 2,
        shifts: 2,
        worked: 0,
        day: 0,
    };
    set_record(&mut game, door, &[me], promoted);
    run_until(&mut game, 1_000, |g| active(g, me).uid != uid);
    assert_eq!(record(&game, door, me), promoted, "not signed on again");
    assert_eq!(calls(&game, phone), (0, 0), "no call made");

    // The job left while walking over: no question asked.
    let (mut game, me, phone, door, uid) = calling_the_co_op(QUIT_WORK, NEW_HIRE);
    set_record(&mut game, door, &[me], Record::default());
    run_until(&mut game, 1_000, |g| {
        active(g, me).uid != uid || g.asking().is_some()
    });
    assert!(game.asking().is_none(), "nothing to quit");
    assert_ne!(active(&game, me).uid, uid, "the call ended");
    assert_eq!(calls(&game, phone), (0, 0));

    // The last front door sold while walking over: nobody is told of a job.
    let (mut game, me, phone, door, uid) = calling_the_co_op(FIND_WORK, Record::default());
    sell(&mut game, door);
    run_until(&mut game, 1_000, |g| active(g, me).uid != uid);
    assert_eq!(calls(&game, phone), (0, 0), "no job without a door");
    assert!(!offered(&mut game, me, phone, FIND_WORK));
}
