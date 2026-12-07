//! The open pack's last two skill objects, bought from the Buy catalog in
//! ordinary Buy Mode (the `move_objects` cheat off) and used in the starter
//! house: the wall mirror hangs only with a wall behind it, turned to face
//! into the room, and a Sim rehearses a speech at it (training Charisma and
//! lifting Fun) and freshens up (a little Hygiene and Comfort); and a Sim
//! dances at the stereo (putting the music on, which lifts its room and
//! plays a bar of music every two seconds until it is switched off, and
//! training Body and lifting Fun) while the other Sim joins the dance, both
//! sharing Social once both are dancing, the partner stopping when the
//! dance ends.

use crate::common::{open_pack_game, patch_world};
use sims_game::game::Game;
use sims_vm::{BuyCursor, SoundEvent};

/// The open pack's mirror and stereo, and their catalog prices.
const MIRROR: u32 = 0x7F00_00A2;
const STEREO: u32 = 0x7F00_00A3;
const MIRROR_PRICE: i32 = 180;
const STEREO_PRICE: i32 = 350;

/// The mirror's menu numbers and attributes.
const PRACTICE_SPEECH: u32 = 0;
const FRESHEN_UP: u32 = 1;
const MIRROR_OCCUPIED: usize = 0;
const LINES: usize = 1;
const SPEECHES: usize = 2;
const FRESHEN_CYCLES: usize = 3;
/// The stretches of a whole speech.
const MAX_LINES: i16 = 20;

/// The stereo's menu numbers and attributes.
const TURN_ON: u32 = 0;
const TURN_OFF: u32 = 1;
const DANCE: u32 = 2;
const JOIN_DANCE: u32 = 3;
const STEREO_OCCUPIED: usize = 0;
const PARTNER_JOINED: usize = 1;
const PLAYING: usize = 2;
const STEPS: usize = 3;
const DANCES: usize = 4;
const DANCES_TOGETHER: usize = 5;
const DANCER_PRESENT: usize = 6;
const PARTNER_PRESENT: usize = 7;
const SESSION: usize = 8;
/// The steps of a whole dance.
const MAX_STEPS: i16 = 24;

/// Object data: facing (in eighths of a turn clockwise from north), the
/// room impact the room score counts (the starter house's living room is a
/// room of its own, indoors, so the music counts in its score), and the
/// room the object stands in.
const FACING: usize = 1;
const ROOM_IMPACT: usize = 7;
const OBJECT_ROOM: usize = 29;
const EAST: i16 = 2;
/// The stereo's room impact while the music plays.
const PLAYING_ROOM_IMPACT: i16 = 4;
/// The sound event of a bar of the stereo's music, and the ticks a bar lasts
/// at normal speed (42 ms a tick: its main loop plays the next one as the
/// last ends).
const MUSIC: &str = "open_stereo_music";
const MUSIC_BAR_TICKS: u32 = 48;

/// Person data: Charisma and Body skill, and the word that stops motives
/// decaying.
const CHARISMA: usize = 11;
const BODY: usize = 17;
const NO_MOTIVE_DECAY: usize = 29;

/// Motives.
const ENERGY: usize = 5;
const COMFORT: usize = 6;
const HUNGER: usize = 7;
const HYGIENE: usize = 8;
const BLADDER: usize = 9;
const SOCIAL: usize = 14;
const FUN: usize = 15;

/// The tile of the living room's west wall the mirror hangs on, facing
/// east into the room.
const WEST_WALL: [i32; 2] = [22, 26];

fn attr(game: &Game, id: u16, index: usize) -> i16 {
    game.lot().world().objects[&id].attributes[index]
}

fn data(game: &Game, id: u16, index: usize) -> i16 {
    game.lot().world().objects[&id].data[index]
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

fn funds(game: &Game) -> i32 {
    game.lot().world().budget.funds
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

/// The tile `id` stands on, and its level.
fn tile_of(game: &Game, id: u16) -> ([i32; 2], i32) {
    let p = game.lot().world().objects[&id].position;
    ([p[0].div_euclid(16), p[1].div_euclid(16)], p[2])
}

/// Sets attribute `index` of `object` to `value`.
fn set_attr(game: &mut Game, object: u16, index: usize, value: i16) {
    patch_world(game, |world| {
        world.objects.get_mut(&object).unwrap().attributes[index] = value;
    });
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

/// Every need comfortably met, and Fun and Social low enough to want more;
/// motives held where they are set.
fn rested(game: &mut Game, sims: &[u16]) {
    let full: Vec<(usize, f32)> = [ENERGY, COMFORT, HUNGER, HYGIENE, BLADDER]
        .into_iter()
        .map(|m| (m, 90.0))
        .chain([(SOCIAL, 0.0), (FUN, 0.0)])
        .collect();
    set_motives(game, sims, &full);
    for &sim in sims {
        set_person(game, sim, NO_MOTIVE_DECAY, 1);
    }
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

/// Runs until `sim` is done with the interaction `uid`.
#[track_caller]
fn finish(game: &mut Game, sim: u16, uid: i32, limit: u32) {
    run_until(game, limit, |g| active(g, sim).uid != uid);
    assert_ne!(active(game, sim).uid, uid, "the interaction is over");
}

/// Arms `guid` from the Buy catalog, with the cheat off.
#[track_caller]
fn arm(game: &mut Game, guid: u32) -> BuyCursor {
    assert!(!game.lot().move_objects(), "the cheat is off");
    game.lot_mut()
        .buy_start(guid, 1, 0)
        .expect("buy_start")
        .unwrap_or_else(|| panic!("the catalog sells {guid:#x}"))
}

/// Whether the held object takes tile `[x, y]` on the ground floor.
fn takes(game: &mut Game, cursor: &mut BuyCursor, [x, y]: [i32; 2]) -> bool {
    game.lot_mut()
        .buy_move(cursor, [x * 16 + 8, y * 16 + 8], 1)
        .expect("buy_move")
}

/// The starter house's living room, inside its walls, in tiles.
const LIVING_ROOM: ([i32; 2], [i32; 2]) = ([23, 25], [28, 29]);

/// Whether nothing but a person stands on tile `[x, y]` of the ground
/// floor.
fn tile_free(game: &Game, x: i32, y: i32) -> bool {
    !game.lot().world().objects.values().any(|o| {
        o.person.is_none()
            && o.position[2] == 1
            && o.position[0].div_euclid(16) == x
            && o.position[1].div_euclid(16) == y
    })
}

/// Buys the stereo and places it in the living room with the cheat off, on
/// the first tile that is free with every tile beside it free too (so a
/// Sim reaches it from any side); checks the household paid its price.
#[track_caller]
fn buy_stereo(game: &mut Game) -> u16 {
    let before = funds(game);
    let ([x0, y0], [x1, y1]) = LIVING_ROOM;
    let tile = (y0..=y1)
        .flat_map(|y| (x0..=x1).map(move |x| [x, y]))
        .find(|&[x, y]| (-1..=1).all(|dx| (-1..=1).all(|dy| tile_free(game, x + dx, y + dy))))
        .expect("a free spot in the living room");
    let mut cursor = arm(game, STEREO);
    assert!(takes(game, &mut cursor, tile), "placed at {tile:?}");
    let id = game.lot_mut().buy_commit(&cursor).expect("commit");
    assert_eq!(funds(game), before - STEREO_PRICE, "the price is paid");
    assert_eq!(game.lot().world().objects[&id].guid, STEREO);
    assert_eq!(tile_of(game, id), (tile, 1));
    id
}

/// Buys the mirror with the cheat off: it is turned down on the open lawn
/// and in the middle of a room, and hangs on the living room's west wall,
/// turned by itself to face east into the room.
#[track_caller]
fn buy_mirror(game: &mut Game) -> u16 {
    let before = funds(game);
    let mut cursor = arm(game, MIRROR);
    assert!(!takes(game, &mut cursor, [10, 44]), "the open lawn");
    assert!(!takes(game, &mut cursor, [26, 28]), "mid-room");
    assert!(takes(game, &mut cursor, WEST_WALL), "the west wall");
    let held = game.lot().world().objects[&cursor.held].data[FACING];
    assert_eq!(held, EAST, "turned away from the wall");
    let id = game.lot_mut().buy_commit(&cursor).expect("commit");
    assert_eq!(funds(game), before - MIRROR_PRICE, "the price is paid");
    assert_eq!(game.lot().world().objects[&id].guid, MIRROR);
    assert_eq!(tile_of(game, id), (WEST_WALL, 1));
    assert_eq!(data(game, id, FACING), EAST, "facing into the room");
    id
}

/// A mirror bought and hung on a wall: a Sim rehearses a few stretches of a
/// speech and is called away, then gives a whole one (Charisma, Fun, a
/// little Energy), and freshens up (Hygiene and Comfort).
#[test]
fn a_wall_mirror_is_bought_and_trains_charisma_and_freshens_a_sim_up() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let mirror = buy_mirror(&mut game);
    assert!(offered(&mut game, me, mirror, PRACTICE_SPEECH));
    assert!(offered(&mut game, me, mirror, FRESHEN_UP));

    // A few stretches, then called away. The other Sim is held still and
    // wants nothing, so the mirror is the speaker's.
    rested(&mut game, &[me, other]);
    set_motives(&mut game, &[other], &[(FUN, 100.0), (SOCIAL, 100.0)]);
    set_person(&mut game, me, CHARISMA, 0);
    let (fun, energy) = (motive(&game, me, FUN), motive(&game, me, ENERGY));
    let uid = start(&mut game, me, mirror, PRACTICE_SPEECH);
    assert_eq!(
        attr(&game, mirror, MIRROR_OCCUPIED),
        1,
        "the mirror is held"
    );
    assert!(
        !offered(&mut game, other, mirror, FRESHEN_UP),
        "one Sim at the glass at a time"
    );
    run_until(&mut game, 1_000, |g| attr(g, mirror, LINES) >= 3);
    let apart = tiles_apart(&game, me, mirror);
    assert!(apart <= 2.0, "at the mirror, not {apart} tiles off");
    assert!(
        game.lot_mut().cancel(me, uid).expect("the cancel").counts,
        "the speech is called off"
    );
    finish(&mut game, me, uid, 100);
    let lines = attr(&game, mirror, LINES);
    assert!((3..MAX_LINES).contains(&lines), "cut short: {lines}");
    assert_eq!(attr(&game, mirror, SPEECHES), 1);
    assert_eq!(
        attr(&game, mirror, MIRROR_OCCUPIED),
        0,
        "the mirror is free"
    );
    assert_eq!(
        person(&game, me, CHARISMA),
        lines * 5,
        "Charisma is trained"
    );
    assert_eq!(motive(&game, me, FUN), fun + 2.0 * f32::from(lines));
    assert_eq!(motive(&game, me, ENERGY), energy - f32::from(lines));

    // A whole speech.
    rested(&mut game, &[me]);
    let charisma = person(&game, me, CHARISMA);
    let uid = start(&mut game, me, mirror, PRACTICE_SPEECH);
    finish(&mut game, me, uid, 2_000);
    assert_eq!(attr(&game, mirror, LINES), MAX_LINES, "given in full");
    assert_eq!(attr(&game, mirror, SPEECHES), 2);
    assert_eq!(person(&game, me, CHARISMA), charisma + MAX_LINES * 5);
    assert_eq!(motive(&game, me, FUN), 2.0 * f32::from(MAX_LINES));
    assert_eq!(motive(&game, me, ENERGY), 90.0 - f32::from(MAX_LINES));

    // A speech whose speaker's Hunger slips near critical partway through
    // a stretch: that stretch counts for nothing, and the speech stops.
    rested(&mut game, &[me]);
    let uid = start(&mut game, me, mirror, PRACTICE_SPEECH);
    run_until(&mut game, 1_000, |g| attr(g, mirror, LINES) >= 1);
    run_until(&mut game, 5, |_| false);
    let (charisma, fun) = (person(&game, me, CHARISMA), motive(&game, me, FUN));
    let lines = attr(&game, mirror, LINES);
    set_motives(&mut game, &[me], &[(HUNGER, -85.0)]);
    finish(&mut game, me, uid, 100);
    assert_eq!(attr(&game, mirror, LINES), lines, "no stretch more");
    assert_eq!(person(&game, me, CHARISMA), charisma, "no Charisma for it");
    assert_eq!(motive(&game, me, FUN), fun, "nor Fun");
    assert_eq!(attr(&game, mirror, MIRROR_OCCUPIED), 0);

    // A freshen-up.
    rested(&mut game, &[me]);
    set_motives(&mut game, &[me], &[(HYGIENE, 10.0), (COMFORT, 20.0)]);
    let uid = start(&mut game, me, mirror, FRESHEN_UP);
    run_until(&mut game, 1_000, |g| attr(g, mirror, FRESHEN_CYCLES) >= 1);
    let apart = tiles_apart(&game, me, mirror);
    assert!(apart <= 2.0, "at the mirror, not {apart} tiles off");
    finish(&mut game, me, uid, 500);
    assert_eq!(attr(&game, mirror, FRESHEN_CYCLES), 4);
    assert_eq!(motive(&game, me, HYGIENE), 26.0, "a little Hygiene");
    assert_eq!(motive(&game, me, COMFORT), 28.0, "and Comfort");
    assert_eq!(attr(&game, mirror, MIRROR_OCCUPIED), 0);
}

/// A Sim near a critical need is not offered a speech or a dance, and is
/// once the need is only low.
#[test]
fn a_sim_near_a_critical_need_is_not_offered_a_speech_or_a_dance() {
    let mut game = open_pack_game();
    let (me, _) = household(&game);
    let mirror = buy_mirror(&mut game);
    let stereo = buy_stereo(&mut game);
    for need in [HUNGER, BLADDER, ENERGY] {
        rested(&mut game, &[me]);
        set_motives(&mut game, &[me], &[(need, -85.0)]);
        assert!(!offered(&mut game, me, mirror, PRACTICE_SPEECH), "{need}");
        assert!(!offered(&mut game, me, stereo, DANCE), "{need}");
        assert!(
            offered(&mut game, me, mirror, FRESHEN_UP),
            "freshening up is no hobby"
        );
        set_motives(&mut game, &[me], &[(need, -60.0)]);
        assert!(offered(&mut game, me, mirror, PRACTICE_SPEECH), "{need}");
        assert!(offered(&mut game, me, stereo, DANCE), "{need}");
    }
}

/// A bought stereo: the music goes on and off by hand, the stereo counting
/// toward its room's score while it plays.
#[test]
fn a_stereo_is_bought_and_its_music_goes_on_and_off() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let stereo = buy_stereo(&mut game);
    assert_eq!(attr(&game, stereo, PLAYING), 0, "a new stereo is silent");
    assert_eq!(data(&game, stereo, ROOM_IMPACT), 0);
    assert!(offered(&mut game, me, stereo, TURN_ON));
    assert!(!offered(&mut game, me, stereo, TURN_OFF));
    assert!(
        !offered(&mut game, other, stereo, JOIN_DANCE),
        "no dance on"
    );

    rested(&mut game, &[me, other]);
    // The living room is a room of its own, indoors, and the stereo's room
    // impact counts in its score.
    let room = data(&game, stereo, OBJECT_ROOM);
    assert!(room > 0, "the stereo stands in a room, not {room}");
    // A frame's recount first (the stereo just bought and put down).
    run_until(&mut game, 31, |_| false);
    let before = game.lot().world().rooms.rooms[&room].impact;

    let silent = living_room(&mut game, room, before);
    assert!(!silent.outdoors, "the living room is indoors");
    let uid = start(&mut game, me, stereo, TURN_ON);
    finish(&mut game, me, uid, 1_000);
    assert_eq!(attr(&game, stereo, PLAYING), 1, "the music is on");
    assert_eq!(data(&game, stereo, ROOM_IMPACT), PLAYING_ROOM_IMPACT);
    // The music counts in the room, once for each time the room lists the
    // stereo's tile (the partition may reach a tile more than once, and the
    // original counts it each time).
    let ([x, y], level) = tile_of(&game, stereo);
    let listed = silent
        .tiles
        .iter()
        .filter(|t| [i32::from(t[0]), i32::from(t[1]), i32::from(t[2])] == [x, y, level])
        .count();
    assert!(listed > 0, "the room lists the stereo's tile");
    let playing = living_room(
        &mut game,
        room,
        silent.impact + i32::from(PLAYING_ROOM_IMPACT) * listed as i32,
    );
    assert!(
        playing.score.to_f32() > silent.score.to_f32(),
        "the living room's score rises with the music: {:?} → {:?}",
        silent.score,
        playing.score
    );
    let apart = tiles_apart(&game, me, stereo);
    assert!(
        apart <= 2.0,
        "switched on at the stereo, not {apart} tiles off"
    );
    assert!(!offered(&mut game, me, stereo, TURN_ON));
    assert!(offered(&mut game, me, stereo, TURN_OFF));
    // The music plays on, a bar as the last one ends (both Sims held still,
    // wanting nothing, so neither dances to it on its own meanwhile).
    set_motives(&mut game, &[me, other], &[(FUN, 100.0), (SOCIAL, 100.0)]);
    assert_eq!(
        music_bars(&mut game, stereo, 3 * MUSIC_BAR_TICKS),
        3,
        "three bars in three bars' time"
    );

    let uid = start(&mut game, me, stereo, TURN_OFF);
    finish(&mut game, me, uid, 1_000);
    assert_eq!(attr(&game, stereo, PLAYING), 0, "the music is off");
    assert_eq!(data(&game, stereo, ROOM_IMPACT), 0);
    assert_eq!(
        music_bars(&mut game, stereo, 3 * MUSIC_BAR_TICKS),
        0,
        "no bar plays once the music is off"
    );
    // And no longer counts once it stops.
    let off = living_room(&mut game, room, silent.impact);
    assert!(
        off.score.to_f32() < playing.score.to_f32(),
        "the score falls back: {:?} → {:?}",
        playing.score,
        off.score
    );
    assert!(offered(&mut game, me, stereo, TURN_ON));
}

/// The bars of music the stereo `stereo` plays in the next `ticks` ticks.
#[track_caller]
fn music_bars(game: &mut Game, stereo: u16, ticks: u32) -> usize {
    game.take_sounds();
    assert_eq!(run_until(game, ticks, |_| false), ticks);
    let object = i16::try_from(stereo).expect("an object id");
    game.take_sounds()
        .iter()
        .filter(|event| {
            matches!(event, SoundEvent::Play { object: o, name } if *o == object && name == MUSIC)
        })
        .count()
}

/// Room `room` of the lot once its count of object room impacts reads
/// `impact` (the lot recounts a marked room before it draws a frame, every 30
/// ticks here; the room's light may mark it again at once, so waiting for it
/// to be unmarked is no test).
#[track_caller]
fn living_room(game: &mut Game, room: i16, impact: i32) -> sims_sim::rooms::Room {
    let counted = |g: &Game| g.lot().world().rooms.rooms[&room].impact == impact;
    run_until(game, 90, counted);
    let now = game.lot().world().rooms.rooms[&room].clone();
    assert_eq!(now.impact, impact, "room {room} counts {impact}");
    now
}

/// One Sim dances at a silent stereo (which puts the music on); the other
/// joins the dance; both train Body and gain Fun, and Social once both are
/// dancing, and the partner stops when the dance ends.
#[test]
fn a_stereo_is_bought_and_two_sims_dance_together() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let stereo = buy_stereo(&mut game);
    assert!(offered(&mut game, me, stereo, DANCE), "a silent stereo");
    rested(&mut game, &[me, other]);
    for sim in [me, other] {
        set_person(&mut game, sim, BODY, 0);
    }
    // The other Sim is held still, wanting nothing (no social of its own
    // with the dancer on its way), until it is sent to join.
    set_motives(&mut game, &[other], &[(FUN, 100.0), (SOCIAL, 100.0)]);

    let dancer = start(&mut game, me, stereo, DANCE);
    assert_eq!(attr(&game, stereo, STEREO_OCCUPIED), 1);
    assert!(!offered(&mut game, other, stereo, DANCE), "one dancer");
    assert!(
        !offered(&mut game, other, stereo, TURN_OFF),
        "the music is not cut from under a dance"
    );
    // The dancer holds the stereo from the moment it sets off, but the
    // dance is on only once it reaches the stereo.
    assert_eq!(attr(&game, stereo, DANCER_PRESENT), 0, "still on the way");
    assert!(
        !offered(&mut game, other, stereo, JOIN_DANCE),
        "no dance on until its dancer reaches the stereo"
    );
    run_until(&mut game, 1_000, |g| attr(g, stereo, DANCER_PRESENT) == 1);
    assert_eq!(attr(&game, stereo, PLAYING), 1, "the dance puts music on");
    assert_eq!(data(&game, stereo, ROOM_IMPACT), PLAYING_ROOM_IMPACT);
    assert!(
        !offered(&mut game, me, stereo, JOIN_DANCE),
        "the dancer is not offered its own dance"
    );
    assert!(
        offered(&mut game, other, stereo, JOIN_DANCE),
        "a dance to join"
    );
    set_motives(&mut game, &[other], &[(FUN, 0.0), (SOCIAL, 0.0)]);
    let partner = start(&mut game, other, stereo, JOIN_DANCE);
    assert_eq!(attr(&game, stereo, PARTNER_JOINED), 1);
    // Neither gains Social while the partner walks over.
    assert_eq!(attr(&game, stereo, PARTNER_PRESENT), 0, "still on the way");
    assert_eq!(motive(&game, me, SOCIAL), 0.0, "no company yet");
    run_until(&mut game, 1_000, |g| person(g, other, BODY) > 0);
    assert_eq!(attr(&game, stereo, PARTNER_PRESENT), 1, "dancing along");
    let apart = tiles_apart(&game, other, stereo);
    assert!(apart <= 2.0, "at the stereo, not {apart} tiles off");
    assert!(motive(&game, other, SOCIAL) > 0.0, "company");

    // The whole dance: the dancer's steps end it, and the partner stops
    // with it.
    finish(&mut game, me, dancer, 2_000);
    finish(&mut game, other, partner, 100);
    assert_eq!(attr(&game, stereo, STEREO_OCCUPIED), 0);
    assert_eq!(attr(&game, stereo, PARTNER_JOINED), 0);
    assert_eq!(attr(&game, stereo, DANCER_PRESENT), 0);
    assert_eq!(attr(&game, stereo, PARTNER_PRESENT), 0);
    assert_eq!(attr(&game, stereo, STEPS), MAX_STEPS, "danced to its end");
    assert_eq!(attr(&game, stereo, DANCES), 1);
    assert_eq!(attr(&game, stereo, DANCES_TOGETHER), 1);
    assert_eq!(person(&game, me, BODY), MAX_STEPS * 5, "Body every step");
    let joined = person(&game, other, BODY);
    assert!(
        joined > 0 && joined < MAX_STEPS * 5,
        "the partner danced the steps after it arrived: {joined}"
    );
    assert_eq!(
        motive(&game, me, FUN),
        3.0 * f32::from(MAX_STEPS),
        "Fun every step"
    );
    assert_eq!(motive(&game, me, ENERGY), 90.0 - f32::from(MAX_STEPS));
    assert_eq!(motive(&game, me, HYGIENE), 90.0 - f32::from(MAX_STEPS));
    for sim in [me, other] {
        assert!(
            motive(&game, sim, SOCIAL) > 10.0,
            "Sim {sim} shared some Social"
        );
    }
    assert_eq!(
        motive(&game, other, SOCIAL),
        2.0 * f32::from(joined / 5),
        "the partner's Social, step for step"
    );
    assert_eq!(attr(&game, stereo, PLAYING), 1, "the music plays on");
    assert!(offered(&mut game, me, stereo, TURN_OFF));
}

/// A Sim sets off to join a dance; before it arrives, that dance gives way
/// to another (here, the session number moves on under it): it joins
/// neither, and gains nothing.
#[test]
fn a_partner_does_not_join_a_dance_that_gave_way_to_another_on_the_way() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let stereo = buy_stereo(&mut game);
    rested(&mut game, &[me, other]);
    for sim in [me, other] {
        set_person(&mut game, sim, BODY, 0);
    }
    // Held still until it is sent to join, as above.
    set_motives(&mut game, &[other], &[(FUN, 100.0), (SOCIAL, 100.0)]);
    let dancer = start(&mut game, me, stereo, DANCE);
    run_until(&mut game, 1_000, |g| attr(g, stereo, DANCER_PRESENT) == 1);
    set_motives(&mut game, &[other], &[(FUN, 0.0), (SOCIAL, 0.0)]);
    let partner = start(&mut game, other, stereo, JOIN_DANCE);
    assert_eq!(attr(&game, stereo, PARTNER_PRESENT), 0, "still on the way");
    let session = attr(&game, stereo, SESSION);
    set_attr(&mut game, stereo, SESSION, session + 1);
    let mut arrived = false;
    run_until(&mut game, 1_000, |g| {
        arrived |= attr(g, stereo, PARTNER_PRESENT) == 1;
        active(g, other).uid != partner
    });
    assert_ne!(active(&game, other).uid, partner, "the partner gives up");
    assert!(!arrived, "it never danced along");
    assert_eq!(attr(&game, stereo, PARTNER_JOINED), 0, "the spot is free");
    assert_eq!(person(&game, other, BODY), 0, "no Body");
    assert_eq!(motive(&game, other, SOCIAL), 0.0, "no Social");
    assert_eq!(active(&game, me).uid, dancer, "the dancer dances on");
    assert!(
        offered(&mut game, other, stereo, JOIN_DANCE),
        "the dance on now can still be joined"
    );
}
