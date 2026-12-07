//! The open pack's Sims earn a living: a starter Sim signs on at the
//! clean-room repair co-op on the wall phone, walks out to the front door
//! for a shift that wears it down, and brings home its pay; the door offers
//! one shift a day; quitting on the phone ends the job; and an employed Sim
//! heads out to work on its own in working hours, but not after them.

use crate::common::{object_id, open_pack_game, patch_world};
use sims_game::game::Game;

/// The open pack's wall phone and front door.
const PHONE: u32 = 0x7F00_0030;
const DOOR: u32 = 0x7F00_0080;

/// The phone's menu numbers.
const FIND_WORK: u32 = 3;
const QUIT_WORK: u32 = 4;
/// The door's menu number for a shift.
const GO_TO_WORK: u32 = 3;

/// The Sim's own attributes that hold its job (`open-pack/common/work.antics`):
/// its tier (0 no job), the shifts finished at it, and the day of its last
/// finished shift plus one.
const TIER: usize = 0;
const SHIFTS: usize = 1;
const LAST_SHIFT: usize = 2;
/// The door's attributes counting finished and cut-short shifts.
const DOOR_SHIFTS_WORKED: usize = 3;
const DOOR_SHIFTS_CUT_SHORT: usize = 4;

/// The first tier's pay for a shift, and the budget category it goes to.
const TIER_1_WAGE: i32 = 60;
const WAGE_CATEGORY: usize = 1;

/// Globals: the hour and the days played.
const HOUR: usize = 0;
const DAYS_PLAYED: usize = 28;

/// Motives.
const ENERGY: usize = 5;
const HUNGER: usize = 7;
const HYGIENE: usize = 8;
const BLADDER: usize = 9;
const SOCIAL: usize = 14;
const FUN: usize = 15;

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

#[test]
fn a_starter_sim_signs_on_works_a_shift_and_brings_home_pay() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let phone = object_id(&game, PHONE);
    let door = object_id(&game, DOOR);
    assert!(menu(&mut game, me, phone).contains(&FIND_WORK));
    assert!(!menu(&mut game, me, phone).contains(&QUIT_WORK));
    assert!(
        !menu(&mut game, me, door).contains(&GO_TO_WORK),
        "no shift without a job"
    );

    // Signing on, at the phone.
    rested(&mut game, &[me, other]);
    start(&mut game, me, phone, FIND_WORK);
    run_until(&mut game, 1_000, |g| attr(g, me, TIER) == 1);
    assert_eq!(
        attr(&game, me, TIER),
        1,
        "the Sim signs on at the first tier"
    );
    assert!(
        tiles_apart(&game, me, phone) < 1.6,
        "it called from the phone"
    );
    assert_eq!(attr(&game, other, TIER), 0, "the other Sim has no job");
    assert!(menu(&mut game, me, phone).contains(&QUIT_WORK));
    assert!(!menu(&mut game, me, phone).contains(&FIND_WORK));
    assert!(menu(&mut game, me, door).contains(&GO_TO_WORK));
    assert!(
        !menu(&mut game, other, door).contains(&GO_TO_WORK),
        "the job is the Sim's own"
    );

    // A shift, out at the front door.
    rested(&mut game, &[me, other]);
    let day = game.lot().world().globals[DAYS_PLAYED];
    let (funds_before, income_before) = (funds(&game), today(&game, WAGE_CATEGORY));
    let others_before: i32 = (0..8)
        .filter(|&c| c != WAGE_CATEGORY)
        .map(|c| today(&game, c))
        .sum();
    let energy_before = motive(&game, me, ENERGY);
    let uid = start(&mut game, me, door, GO_TO_WORK);
    let mut nearest = f64::MAX;
    let ran = run_until(&mut game, 4_000, |g| {
        nearest = nearest.min(tiles_apart(g, me, door));
        active(g, me).uid != uid
    });
    assert_ne!(active(&game, me).uid, uid, "the shift ends ({ran} ticks)");
    assert!(ran >= 1_800, "a shift is an hour of work, not {ran} ticks");
    assert!(
        nearest < 2.0,
        "the Sim worked at the door ({nearest} tiles)"
    );
    assert_eq!(attr(&game, door, DOOR_SHIFTS_WORKED), 1);
    assert_eq!(attr(&game, door, DOOR_SHIFTS_CUT_SHORT), 0);
    assert_eq!(attr(&game, me, SHIFTS), 1);
    assert_eq!(attr(&game, me, LAST_SHIFT), day + 1);
    assert_eq!(
        today(&game, WAGE_CATEGORY),
        income_before - TIER_1_WAGE,
        "the wage is booked as income"
    );
    let others_after: i32 = (0..8)
        .filter(|&c| c != WAGE_CATEGORY)
        .map(|c| today(&game, c))
        .sum();
    assert_eq!(
        funds(&game),
        funds_before + TIER_1_WAGE - (others_after - others_before),
        "the household is paid, whatever else it spent meanwhile"
    );
    assert!(
        motive(&game, me, ENERGY) < energy_before - 20.0,
        "the shift wore the Sim down: {energy_before} -> {}",
        motive(&game, me, ENERGY)
    );

    // One shift a day.
    assert!(!menu(&mut game, me, door).contains(&GO_TO_WORK));
    patch_world(&mut game, |world| world.globals[DAYS_PLAYED] += 1);
    rested(&mut game, &[me]);
    assert!(
        menu(&mut game, me, door).contains(&GO_TO_WORK),
        "a new day, a new shift"
    );

    // Quitting, at the phone, after saying so.
    start(&mut game, me, phone, QUIT_WORK);
    let mut ran = 0;
    while ran < 1_000 && game.asking().is_none() {
        game.run(1);
        ran += 1;
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
    let asking = game.asking().expect("the phone asks first").shown.object;
    game.answer(asking, 0);
    run_until(&mut game, 200, |g| attr(g, me, TIER) == 0);
    assert_eq!(attr(&game, me, TIER), 0, "the Sim quit");
    assert_eq!(attr(&game, me, SHIFTS), 0);
    assert!(menu(&mut game, me, phone).contains(&FIND_WORK));
    assert!(!menu(&mut game, me, door).contains(&GO_TO_WORK));
}

/// Gives both Sims the first tier with no shift today.
fn employ(game: &mut Game, sims: &[u16]) {
    patch_world(game, |world| {
        for id in sims {
            let o = world.objects.get_mut(id).unwrap();
            o.attributes[TIER] = 1;
            o.attributes[SHIFTS] = 0;
            o.attributes[LAST_SHIFT] = 0;
        }
    });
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
    employ(&mut game, &[me, other]);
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

    // In working hours, they do.
    employ(&mut game, &[me, other]);
    rested(&mut game, &[me, other]);
    patch_world(&mut game, |world| world.globals[HOUR] = 9);
    let ran = run_until(&mut game, 1_800, |g| {
        at_work(g, me, door) || at_work(g, other, door)
    });
    let worker = [me, other]
        .into_iter()
        .find(|&s| at_work(&game, s, door))
        .unwrap_or_else(|| panic!("nobody headed out to work within {ran} ticks"));
    let worked = |g: &Game| attr(g, worker, SHIFTS) == 1;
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
    employ(&mut game, &[me]);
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
    assert_eq!(attr(&game, me, SHIFTS), 0);
    assert_eq!(attr(&game, me, LAST_SHIFT), 0);
    assert_eq!(today(&game, WAGE_CATEGORY), income_before, "no pay");
    rested(&mut game, &[me]);
    assert!(
        menu(&mut game, me, door).contains(&GO_TO_WORK),
        "the day's shift is still to work"
    );
}
