//! The open pack's appliances wear out and its Sims fix them: the sixth
//! sitting breaks the television, which then drags its room down and is no
//! longer watched; a Sim ordered to repair it walks over, works on it until
//! it is fixed (tiring it, and training Mechanical), and the set is watched
//! again; a repair called off partway leaves the set broken; a Sim near a
//! critical need is not offered one; and, left alone, the household mends a
//! broken television and shower by itself.

use crate::common::{object_id, open_pack_game, patch_world};
use sims_game::game::Game;

/// The open pack's television and shower.
const TV: u32 = 0x7F00_0052;
const SHOWER: u32 = 0x7F00_0040;

/// The television's menu numbers (after Turn On and Turn Off).
const WATCH_TV: u32 = 2;
const REPAIR_TV: u32 = 4;

/// The television's attributes: whether someone holds it, the sitting's
/// cycles, whether it is broken, its wear, and the stretches of its last
/// repair.
const TV_OCCUPIED: usize = 0;
const TV_WATCH_CYCLES: usize = 2;
const TV_BROKEN: usize = 3;
const TV_WEAR: usize = 5;
const TV_REPAIR_CYCLES: usize = 6;
/// Sittings before the set breaks.
const TV_WEAR_LIMIT: i16 = 6;

/// The shower's menu number for a shower.
const TAKE_SHOWER: u32 = 0;

/// The shower's attributes: its wear and whether it is broken.
const SHOWER_WEAR: usize = 1;
const SHOWER_BROKEN: usize = 2;

/// Object data word 7, an object's room impact, and what a broken set and
/// a leaking stall give.
const ROOM_IMPACT: usize = 7;
const TV_BROKEN_IMPACT: i16 = -5;
/// Object data: the room the object stands in.
const OBJECT_ROOM: usize = 29;
const SHOWER_LEAK_IMPACT: i16 = -10;

/// Person data: Mechanical skill, and the word that stops motives decaying.
const MECHANICAL: usize = 12;
const NO_MOTIVE_DECAY: usize = 29;

/// Motives.
const ENERGY: usize = 5;
const COMFORT: usize = 6;
const HUNGER: usize = 7;
const HYGIENE: usize = 8;
const BLADDER: usize = 9;
const SOCIAL: usize = 14;
const FUN: usize = 15;

fn attr(game: &Game, id: u16, index: usize) -> i16 {
    game.lot().world().objects[&id].attributes[index]
}

fn data(game: &Game, id: u16, word: usize) -> i16 {
    game.lot().world().objects[&id].data[word]
}

fn motive(game: &Game, sim: u16, motive: usize) -> f32 {
    game.lot().world().objects[&sim]
        .person
        .as_ref()
        .expect("a person")
        .motives[motive]
}

fn person(game: &Game, sim: u16, word: usize) -> i16 {
    game.lot().world().objects[&sim]
        .person
        .as_ref()
        .expect("a person")
        .data[word]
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

fn tiles_apart(game: &Game, a: u16, b: u16) -> f64 {
    let at = |id: u16| {
        let p = game.lot().world().objects[&id].position;
        [f64::from(p[0]) / 16.0, f64::from(p[1]) / 16.0]
    };
    let ([ax, ay], [bx, by]) = (at(a), at(b));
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

/// Every need comfortably met.
fn rested(game: &mut Game, sims: &[u16]) {
    let full: Vec<(usize, f32)> = [ENERGY, COMFORT, HUNGER, HYGIENE, BLADDER, SOCIAL, FUN]
        .into_iter()
        .map(|m| (m, 90.0))
        .collect();
    set_motives(game, sims, &full);
}

/// Breaks the television as its last sitting does: worn out, broken, and
/// dragging its room down.
fn break_tv(game: &mut Game, tv: u16) {
    patch_world(game, |world| {
        let tv = world.objects.get_mut(&tv).unwrap();
        tv.attributes[TV_WEAR] = TV_WEAR_LIMIT;
        tv.attributes[TV_BROKEN] = 1;
        tv.data[ROOM_IMPACT] = TV_BROKEN_IMPACT;
    });
}

/// How many times `room` lists the tile `id` stands on (the partition may
/// reach a tile more than once, and the original counts what stands on it
/// each time).
fn listed(game: &Game, room: &sims_sim::rooms::Room, id: u16) -> i32 {
    let p = game.lot().world().objects[&id].position;
    let at = [p[0].div_euclid(16), p[1].div_euclid(16), p[2]];
    let count = room
        .tiles
        .iter()
        .filter(|t| [i32::from(t[0]), i32::from(t[1]), i32::from(t[2])] == at)
        .count();
    assert!(count > 0, "the room lists the tile of object {id}");
    count as i32
}

/// Room `room` once its count of object room impacts reads `impact` (the
/// lot recounts a marked room before it draws a frame, every 30 ticks
/// here).
#[track_caller]
fn counted_room(game: &mut Game, room: i16, impact: i32) -> sims_sim::rooms::Room {
    run_until(game, 90, |g| {
        g.lot().world().rooms.rooms[&room].impact == impact
    });
    let now = game.lot().world().rooms.rooms[&room].clone();
    assert_eq!(now.impact, impact, "room {room} counts {impact}");
    now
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
fn a_worn_out_tv_breaks_and_a_routed_repair_makes_it_watchable_again() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let tv = object_id(&game, TV);
    let shower = object_id(&game, SHOWER);
    assert!(!offered(&mut game, me, tv, REPAIR_TV), "a working set");

    // The last sitting the set can take: it breaks, fizzles to static and
    // drags its room down.
    patch_world(&mut game, |world| {
        world.objects.get_mut(&tv).unwrap().attributes[TV_WEAR] = TV_WEAR_LIMIT - 1;
    });
    // The set's room is indoors, where what a broken set takes away counts.
    let room = data(&game, tv, OBJECT_ROOM);
    assert!(room > 0, "the set stands in a room, not {room}");
    run_until(&mut game, 31, |_| false);
    let working = game.lot().world().rooms.rooms[&room].clone();
    assert!(!working.outdoors, "the living room is indoors");
    let listed = listed(&game, &working, tv);
    rested(&mut game, &[me, other]);
    set_motives(&mut game, &[me], &[(FUN, 80.0)]);
    let uid = start(&mut game, me, tv, WATCH_TV);
    run_until(&mut game, 1_000, |g| active(g, me).uid != uid);
    assert_eq!(attr(&game, tv, TV_WEAR), TV_WEAR_LIMIT);
    assert_eq!(attr(&game, tv, TV_BROKEN), 1, "the sixth sitting breaks it");
    assert!(attr(&game, tv, TV_WATCH_CYCLES) > 0, "the sitting ran");
    assert_eq!(data(&game, tv, ROOM_IMPACT), TV_BROKEN_IMPACT);
    let static_room = counted_room(
        &mut game,
        room,
        working.impact + i32::from(TV_BROKEN_IMPACT) * listed,
    );
    assert!(
        static_room.score.to_f32() < working.score.to_f32(),
        "the static drags the room's score down: {:?} → {:?}",
        working.score,
        static_room.score
    );

    // Broken: not watched, but repaired.
    set_motives(&mut game, &[me], &[(FUN, 0.0)]);
    assert!(!offered(&mut game, me, tv, WATCH_TV), "a broken set");
    assert!(offered(&mut game, me, tv, REPAIR_TV));

    // The repair, by a novice across the lot: the Sim showers at the far end
    // first, with the repair queued behind it. The other Sim is held a
    // little hungry, too hungry to take the repair up on its own. With the
    // repairer's motives held still from the shower's end, what changes
    // them is the repair alone.
    rested(&mut game, &[me, other]);
    set_motives(&mut game, &[me], &[(HYGIENE, 50.0)]);
    set_motives(&mut game, &[other], &[(HUNGER, -40.0)]);
    set_person(&mut game, other, NO_MOTIVE_DECAY, 1);
    set_person(&mut game, me, MECHANICAL, 0);
    start(&mut game, me, shower, TAKE_SHOWER);
    let uid = game
        .lot_mut()
        .queue_interaction(me, tv, REPAIR_TV)
        .expect("an order")
        .expect("the queue takes it");
    run_until(&mut game, 2_000, |g| active(g, me).uid == uid);
    assert_eq!(active(&game, me).uid, uid, "the repair follows the shower");
    let from = tiles_apart(&game, me, tv);
    assert!(
        from > 6.0,
        "the repair starts across the lot, {from} tiles off"
    );
    set_person(&mut game, me, NO_MOTIVE_DECAY, 1);
    let before = |g: &Game, m| motive(g, me, m);
    let (energy, hygiene, comfort) = (
        before(&game, ENERGY),
        before(&game, HYGIENE),
        before(&game, COMFORT),
    );
    let walk = run_until(&mut game, 1_000, |g| motive(g, me, ENERGY) != energy);
    assert!(
        tiles_apart(&game, me, tv) < 2.0,
        "the Sim walked {from} tiles to the set ({walk} ticks) before its first stretch"
    );
    run_until(&mut game, 1_000, |g| attr(g, tv, TV_BROKEN) == 0);
    run_until(&mut game, 100, |g| active(g, me).uid != uid);
    assert_ne!(active(&game, me).uid, uid, "the repair is over");
    assert_eq!(attr(&game, tv, TV_BROKEN), 0, "the set is fixed");
    assert_eq!(attr(&game, tv, TV_WEAR), 0, "and its wear cleared");
    assert_eq!(
        attr(&game, tv, TV_REPAIR_CYCLES),
        12,
        "a novice's twelve stretches"
    );
    assert_eq!(data(&game, tv, ROOM_IMPACT), 0, "the static is gone");
    let fixed_room = counted_room(&mut game, room, working.impact);
    assert!(
        fixed_room.score.to_f32() > static_room.score.to_f32(),
        "and the room's score recovers: {:?} → {:?}",
        static_room.score,
        fixed_room.score
    );
    assert_eq!(person(&game, me, MECHANICAL), 20, "Mechanical is trained");
    let after = |m| motive(&game, me, m);
    assert_eq!(
        [after(ENERGY), after(HYGIENE), after(COMFORT)],
        // Hygiene and Comfort are read whole (rounded to the nearest, half
        // to even) and written back whole, so a fraction is dropped.
        [
            energy - 24.0,
            hygiene.round_ties_even() - 12.0,
            comfort.round_ties_even() - 12.0
        ],
        "a novice's stretch costs two Energy, one Hygiene and one Comfort"
    );
    set_person(&mut game, me, NO_MOTIVE_DECAY, 0);
    set_person(&mut game, other, NO_MOTIVE_DECAY, 0);

    // Watched again, once whoever took the fixed set first is done with it.
    run_until(&mut game, 2_000, |g| attr(g, tv, TV_OCCUPIED) == 0);
    rested(&mut game, &[me]);
    set_motives(&mut game, &[me], &[(FUN, 80.0)]);
    assert!(!offered(&mut game, me, tv, REPAIR_TV));
    assert!(offered(&mut game, me, tv, WATCH_TV));
    let wear = attr(&game, tv, TV_WEAR);
    assert!(wear < TV_WEAR_LIMIT - 1, "the repair cleared the wear");
    let uid = start(&mut game, me, tv, WATCH_TV);
    run_until(&mut game, 1_000, |g| active(g, me).uid != uid);
    assert_eq!(
        attr(&game, tv, TV_WEAR),
        wear + 1,
        "a new sitting on the fixed set"
    );
    assert_eq!(attr(&game, tv, TV_BROKEN), 0);
    assert!(attr(&game, tv, TV_WATCH_CYCLES) > 0);
}

#[test]
fn a_repair_called_off_partway_leaves_the_set_broken() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let tv = object_id(&game, TV);
    break_tv(&mut game, tv);
    rested(&mut game, &[me, other]);
    set_person(&mut game, me, MECHANICAL, 0);
    let energy = motive(&game, me, ENERGY);
    let uid = start(&mut game, me, tv, REPAIR_TV);
    run_until(&mut game, 1_000, |g| motive(g, me, ENERGY) < energy - 1.5);
    assert!(
        game.lot_mut().cancel(me, uid).expect("the cancel").counts,
        "the repair is called off"
    );
    let stopped = run_until(&mut game, 100, |g| active(g, me).uid != uid);
    assert!(
        stopped < 10,
        "the stretch under way runs out, not {stopped} ticks"
    );
    assert_eq!(attr(&game, tv, TV_BROKEN), 1, "still broken");
    assert_eq!(attr(&game, tv, TV_WEAR), TV_WEAR_LIMIT);
    assert_eq!(data(&game, tv, ROOM_IMPACT), TV_BROKEN_IMPACT);
    assert_eq!(person(&game, me, MECHANICAL), 0, "nothing learned");
    assert!(
        offered(&mut game, me, tv, REPAIR_TV),
        "still to be repaired"
    );
}

#[test]
fn a_sim_near_a_critical_need_is_not_offered_a_repair() {
    let mut game = open_pack_game();
    let (me, _) = household(&game);
    let tv = object_id(&game, TV);
    break_tv(&mut game, tv);
    for need in [HUNGER, BLADDER, ENERGY] {
        rested(&mut game, &[me]);
        set_motives(&mut game, &[me], &[(need, -85.0)]);
        assert!(
            !offered(&mut game, me, tv, REPAIR_TV),
            "motive {need} near critical"
        );
        set_motives(&mut game, &[me], &[(need, -60.0)]);
        assert!(
            offered(&mut game, me, tv, REPAIR_TV),
            "motive {need} low, but not critical"
        );
    }
}

/// A need that slips to the floor while the Sim works a stretch ends the
/// repair there, and that stretch counts for nothing.
#[test]
fn a_need_that_slips_to_the_floor_mid_stretch_ends_the_repair() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let tv = object_id(&game, TV);
    break_tv(&mut game, tv);
    rested(&mut game, &[me, other]);
    set_person(&mut game, me, MECHANICAL, 0);
    set_person(&mut game, me, NO_MOTIVE_DECAY, 1);
    let energy = motive(&game, me, ENERGY);
    let uid = start(&mut game, me, tv, REPAIR_TV);
    // The first stretch is paid for as it ends, and the second begins in
    // the same turn; a tick later the Sim is partway through it.
    run_until(&mut game, 1_000, |g| motive(g, me, ENERGY) != energy);
    assert_eq!(attr(&game, tv, TV_REPAIR_CYCLES), 0, "still under way");
    assert_eq!(game.run(1), 1);
    set_motives(&mut game, &[me], &[(HUNGER, -80.0)]);
    let ended = run_until(&mut game, 100, |g| active(g, me).uid != uid);
    assert!(ended <= 4, "the stretch runs out, and the repair with it");
    assert_eq!(
        attr(&game, tv, TV_REPAIR_CYCLES),
        1,
        "only the stretch before the slip counts"
    );
    assert_eq!(
        motive(&game, me, ENERGY),
        energy - 2.0,
        "one stretch paid for"
    );
    assert_eq!(attr(&game, tv, TV_BROKEN), 1, "the set is still broken");
    assert_eq!(person(&game, me, MECHANICAL), 0, "nothing learned");
    assert!(
        !offered(&mut game, me, tv, REPAIR_TV),
        "nor is it offered again until the Sim has eaten"
    );
}

/// Left alone, a household whose television and shower are broken mends
/// both: each Sim takes up a repair on its own once its needs are met,
/// the shower's from across the lot, for the Hygiene a working shower gives.
#[test]
fn the_household_mends_a_broken_tv_and_shower_on_its_own() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let tv = object_id(&game, TV);
    let shower = object_id(&game, SHOWER);
    break_tv(&mut game, tv);
    patch_world(&mut game, |world| {
        let shower = world.objects.get_mut(&shower).unwrap();
        shower.attributes[SHOWER_WEAR] = 6;
        shower.attributes[SHOWER_BROKEN] = 1;
        shower.data[ROOM_IMPACT] = SHOWER_LEAK_IMPACT;
    });
    rested(&mut game, &[me, other]);
    let skill = |g: &Game| person(g, me, MECHANICAL) + person(g, other, MECHANICAL);
    let trained = skill(&game);
    let ran = run_until(&mut game, 4_000, |g| {
        attr(g, tv, TV_BROKEN) == 0 && attr(g, shower, SHOWER_BROKEN) == 0
    });
    assert_eq!(
        attr(&game, tv, TV_BROKEN),
        0,
        "the set mended ({ran} ticks)"
    );
    assert_eq!(
        attr(&game, shower, SHOWER_BROKEN),
        0,
        "the stall mended ({ran} ticks)"
    );
    assert_eq!(data(&game, tv, ROOM_IMPACT), 0);
    assert_eq!(data(&game, shower, ROOM_IMPACT), 0);
    assert!(skill(&game) > trained, "the repairs trained Mechanical");
    assert!(game.asking().is_none(), "a Sim's own repair asks nothing");
}
