//! The open pack's windows and houseplant in the starter house.
//!
//! - The cottage's windows hang on its outside walls, each wall in a window's
//!   style, and the four rooms stay rooms of their own, indoors.
//! - Daylight through a window counts in its room's light and score: as
//!   window light, not lamp light, and not as one of the room's lights.
//! - A window is bought and hung on a wall with the cheat off: it is turned
//!   down on the lawn and mid-room, turns to face into the room, and lights
//!   the room. It is picked up and sold back like any object, and its wall
//!   stays standing.
//! - Build Mode sells a starter window with its wall.
//! - The living room's fern dries out, turning thirsty and then wilting. Its
//!   room's score falls with it until a Sim waters the fern back to health,
//!   by hand or of its own accord.

use crate::common::{open_pack_game, patch_world};
use sims_game::game::Game;
use sims_vm::BuyCursor;

/// The window's catalog master and its one tile (the object on the lot), its
/// price, and the light it lets in (data word 51).
const WINDOW: u32 = 0x7F00_00C0;
const WINDOW_PANE: u32 = 0x7F00_00C1;
const WINDOW_PRICE: i32 = 160;
const WINDOW_LIGHT: i32 = 40;
/// The style a starter window's wall takes (`WINDOW_WALL_STYLE`).
const WINDOW_WALL_STYLE: u16 = 22;

/// The fern, its attributes, its room impact by state, and its one
/// interaction.
const FERN: u32 = 0x7F00_00C2;
const FERN_OCCUPIED: usize = 0;
const MOISTURE: usize = 1;
const TIMES_WATERED: usize = 2;
const HEALTHY: i16 = 3;
const THIRSTY: i16 = 0;
const WILTED: i16 = -2;
const WATER: u32 = 0;

/// Object data: the graphic, the facing (in eighths of a turn clockwise
/// from north), the room impact, the light-source flags (`flags2`), the
/// light and the room the object stands in.
const GRAPHIC: usize = 0;
const FACING: usize = 1;
const ROOM_IMPACT: usize = 7;
const FLAGS2: usize = 40;
const LIGHT: usize = 51;
const OBJECT_ROOM: usize = 29;
/// `flags2` light source and window.
const LIGHT_SOURCE: i16 = 0x400;
const WINDOW_FLAG: i16 = 0x4000;

/// A wall segment: the tile whose west (`true`) or north edge it is.
type WallEdge = ([usize; 2], bool);

/// The starter windows, by `starter-house.toml`: the tile each hangs on, the
/// facing it hangs at (away from its wall), and the wall behind it.
const STARTER_WINDOWS: [([i32; 2], i16, WallEdge); 5] = [
    ([22, 29], 2, ([22, 29], true)),  // living room, west wall
    ([23, 30], 0, ([23, 31], false)), // living room, south wall
    ([34, 28], 6, ([35, 28], true)),  // kitchen, east wall
    ([25, 18], 4, ([25, 18], false)), // bedroom, north wall
    ([34, 20], 6, ([35, 20], true)),  // bathroom, east wall
];

/// A tile inside each indoor room, by `starter-house.toml`: living room,
/// kitchen, bedroom and bathroom.
const ROOM_TILES: [[i32; 2]; 4] = [[26, 27], [32, 27], [25, 20], [31, 21]];

/// Motives.
const ENERGY: usize = 5;
const COMFORT: usize = 6;
const HUNGER: usize = 7;
const HYGIENE: usize = 8;
const BLADDER: usize = 9;
const SOCIAL: usize = 14;
const FUN: usize = 15;
/// Person data: the word that stops motives decaying.
const NO_MOTIVE_DECAY: usize = 29;

fn data(game: &Game, id: u16, index: usize) -> i16 {
    game.lot().world().objects[&id].data[index]
}

fn attr(game: &Game, id: u16, index: usize) -> i16 {
    game.lot().world().objects[&id].attributes[index]
}

fn funds(game: &Game) -> i32 {
    game.lot().world().budget.funds
}

/// The tile `id` stands on, and its level.
fn tile_of(game: &Game, id: u16) -> ([i32; 2], i32) {
    let p = game.lot().world().objects[&id].position;
    ([p[0].div_euclid(16), p[1].div_euclid(16)], p[2])
}

/// The objects of `guid` on the lot, by id.
fn all_of(game: &Game, guid: u32) -> Vec<u16> {
    game.lot()
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.guid == guid)
        .map(|(&id, _)| id)
        .collect()
}

/// The room of tile `[x, y]` on the ground floor.
fn room_of(game: &Game, [x, y]: [i32; 2]) -> i16 {
    game.lot()
        .world()
        .room_at([x * 16 + 8, y * 16 + 8, 1])
        .expect("the lot's rooms")
}

fn room(game: &Game, room: i16) -> sims_sim::rooms::Room {
    game.lot().world().rooms.rooms[&room].clone()
}

/// How many times room `room` lists tile `[x, y]` of the ground floor (an
/// object there counts that many times in it).
fn listings(game: &Game, room_id: i16, [x, y]: [i32; 2]) -> i32 {
    room(game, room_id)
        .tiles
        .iter()
        .filter(|t| [i32::from(t[0]), i32::from(t[1]), i32::from(t[2])] == [x, y, 1])
        .count() as i32
}

/// The ground floor's wall segment on the west (`west`) or north edge of
/// tile `[x, y]`: whether it stands, and its style.
fn wall(game: &Game, [x, y]: [usize; 2], west: bool) -> (bool, u16) {
    let walls = &game.lot().world().arrays[&sims_sim::load::WALLS[0]];
    let cell = walls.cell(x, y).expect("a wall cell");
    let (bit, at) = if west { (1, 2) } else { (2, 4) };
    (
        cell[0] & bit != 0,
        u16::from_le_bytes([cell[at], cell[at + 1]]),
    )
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

/// Room `room_id` once the lot has recounted it with `done` holding (the
/// lot recounts a marked room before it draws a frame, every 30 ticks here).
#[track_caller]
fn recounted(
    game: &mut Game,
    room_id: i16,
    what: &str,
    done: impl Fn(&sims_sim::rooms::Room) -> bool,
) -> sims_sim::rooms::Room {
    run_until(game, 90, |g| done(&room(g, room_id)));
    let now = room(game, room_id);
    assert!(done(&now), "room {room_id}: {what}: {now:?}");
    now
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

/// The starter window hanging on tile `tile`.
#[track_caller]
fn window_on(game: &Game, tile: [i32; 2]) -> u16 {
    all_of(game, WINDOW_PANE)
        .into_iter()
        .find(|&id| tile_of(game, id) == (tile, 1))
        .unwrap_or_else(|| panic!("a window on {tile:?}"))
}

/// The cottage's windows hang on its outside walls, facing into their
/// rooms, each wall in a window's style, and the four rooms stay rooms of
/// their own, indoors; each room counts its windows' daylight as window
/// light (not lamp light, and not among its lights), which brightens it.
#[test]
fn the_starter_windows_hang_on_window_walls_and_light_their_rooms() {
    let mut game = open_pack_game();
    // A frame's recount of every room.
    run_until(&mut game, 31, |_| false);
    assert_eq!(all_of(&game, WINDOW_PANE).len(), STARTER_WINDOWS.len());
    let rooms: Vec<i16> = ROOM_TILES.iter().map(|&t| room_of(&game, t)).collect();
    let distinct: std::collections::BTreeSet<_> = rooms.iter().collect();
    assert_eq!(distinct.len(), 4, "four rooms, not fewer: {rooms:?}");
    for (tile, facing, (edge, west)) in STARTER_WINDOWS {
        let id = window_on(&game, tile);
        assert_eq!(data(&game, id, FACING), facing, "{tile:?} faces in");
        assert_eq!(data(&game, id, FLAGS2) & LIGHT_SOURCE, LIGHT_SOURCE);
        assert_eq!(data(&game, id, FLAGS2) & WINDOW_FLAG, WINDOW_FLAG);
        assert_eq!(i32::from(data(&game, id, LIGHT)), WINDOW_LIGHT);
        assert_eq!(
            wall(&game, edge, west),
            (true, WINDOW_WALL_STYLE),
            "the wall behind {tile:?} stands, in a window's style"
        );
        let in_room = data(&game, id, OBJECT_ROOM);
        assert!(rooms.contains(&in_room), "{tile:?} is in room {in_room}");
        assert!(!room(&game, in_room).outdoors, "room {in_room} is indoors");
    }
    // Every room counts exactly its windows' light as window light. The
    // kitchen, with no lamp, counts no lamp light and no lights.
    for &room_id in &rooms {
        let expected: i32 = STARTER_WINDOWS
            .iter()
            .filter(|(tile, ..)| room_of(&game, *tile) == room_id)
            .map(|&(tile, ..)| WINDOW_LIGHT * listings(&game, room_id, tile))
            .sum();
        assert!(expected > 0, "room {room_id} has a window");
        assert_eq!(
            room(&game, room_id).window_light,
            expected,
            "room {room_id}"
        );
    }
    let kitchen = room(&game, rooms[1]);
    assert_eq!((kitchen.lamp_light, kitchen.lights), (0, 0), "{kitchen:?}");
    assert!(
        kitchen.light.to_f32() > 0.0,
        "the kitchen is lit by its window: {kitchen:?}"
    );

    // With its window sold, the kitchen's light and score fall; its wall
    // stays, and so the kitchen stays a room of its own, indoors.
    let window = window_on(&game, [34, 28]);
    let before = funds(&game);
    let held = game
        .lot_mut()
        .buy_pick_up(window)
        .expect("buy_pick_up")
        .expect("the window is free to pick up");
    assert!(
        game.lot_mut().buy_sell(&held).expect("buy_sell"),
        "it sells"
    );
    assert_eq!(funds(&game) - before, WINDOW_PRICE, "for its price");
    let dark = recounted(&mut game, rooms[1], "no window light", |r| {
        r.window_light == 0
    });
    assert!(
        dark.light.to_f32() < kitchen.light.to_f32(),
        "the kitchen's light falls: {:?} → {:?}",
        kitchen.light,
        dark.light
    );
    assert!(
        dark.score.to_f32() < kitchen.score.to_f32(),
        "and its score: {:?} → {:?}",
        kitchen.score,
        dark.score
    );
    assert_eq!(wall(&game, [35, 28], true), (true, WINDOW_WALL_STYLE));
    assert_eq!(room_of(&game, [32, 27]), rooms[1], "still the kitchen");
    assert!(!dark.outdoors, "still indoors");
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// A window bought with the cheat off is turned down on the lawn and in the
/// middle of a room, and hangs on a wall turned to face into the room; it
/// lights the room, and the room stays a room of its own, indoors.
#[test]
fn a_window_is_bought_and_hung_on_a_wall_and_lights_the_room() {
    let mut game = open_pack_game();
    run_until(&mut game, 31, |_| false);
    let kitchen = room_of(&game, [32, 27]);
    let lit = room(&game, kitchen);
    let before = funds(&game);
    let mut cursor = arm(&mut game, WINDOW);
    assert!(!takes(&mut game, &mut cursor, [10, 44]), "the open lawn");
    assert!(!takes(&mut game, &mut cursor, [32, 27]), "mid-room");
    // The kitchen's south wall, an outside one.
    let south_wall = [32, 29];
    assert!(takes(&mut game, &mut cursor, south_wall), "the south wall");
    assert_eq!(data(&game, cursor.held, FACING), 0, "turned away from it");
    let id = game.lot_mut().buy_commit(&cursor).expect("commit");
    assert_eq!(funds(&game), before - WINDOW_PRICE, "the price is paid");
    assert_eq!(game.lot().world().objects[&id].guid, WINDOW_PANE);
    assert_eq!(tile_of(&game, id), (south_wall, 1));
    assert_eq!(data(&game, id, OBJECT_ROOM), kitchen);
    let listed = listings(&game, kitchen, south_wall);
    assert!(listed > 0, "the kitchen lists the window's tile");
    let brighter = recounted(&mut game, kitchen, "a second window's light", |r| {
        r.window_light == lit.window_light + WINDOW_LIGHT * listed
    });
    assert_eq!((brighter.lamp_light, brighter.lights), (0, 0));
    assert!(
        brighter.light.to_f32() >= lit.light.to_f32(),
        "no darker: {:?} → {:?}",
        lit.light,
        brighter.light
    );
    assert!(!brighter.outdoors, "still indoors");
    // A window bought and hung keeps its wall plain (the style a window
    // gives its wall is not set by the pack yet).
    assert_eq!(wall(&game, [32, 30], false), (true, 1));
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// Build Mode takes a starter window out with its wall, as it does a door:
/// a demolition of the window's wall sells the window, and so does a wall
/// drawn over it. The wall tool reads a segment from the tile on the
/// camera's side of it (`0x496f84`), so a window is found in the two views
/// that face the side of the wall it hangs on: its room's west and north
/// walls from rotations 0 and 1 or 0 and 3, its east and south walls from
/// rotations 2 and 3 or 1 and 2.
#[test]
fn build_mode_sells_a_starter_window_with_its_wall() {
    use sims_vm::{BuildPrices, WallDragMode, WallStyle};
    let mut game = open_pack_game();
    for (tile, facing, ([x, y], west)) in STARTER_WINDOWS {
        let window = window_on(&game, tile);
        let (x, y) = (x as i32, y as i32);
        let corners = if west {
            [[x, y], [x, y + 1]]
        } else {
            [[x, y], [x + 1, y]]
        };
        // The views facing the window's side of its wall, by its facing.
        let views = match facing {
            2 => [0, 1], // west wall
            4 => [0, 3], // north wall
            6 => [2, 3], // east wall
            _ => [1, 2], // south wall
        };
        for view in views {
            game.lot_mut().set_view_rotation(view);
            for mode in [WallDragMode::Demolish, WallDragMode::Build] {
                let plan = game.lot().plan_wall_drag(
                    corners,
                    1,
                    WallStyle::Standard,
                    mode,
                    &BuildPrices::default(),
                );
                assert!(plan.valid, "{mode:?} over {corners:?}: {plan:?}");
                assert_eq!(
                    plan.removed_objects,
                    [window],
                    "{mode:?} over {corners:?} in view {view} sells the window: {plan:?}"
                );
            }
        }
    }

    // A wall drawn over the kitchen's window sells it, and the wall stays:
    // the kitchen stays a room of its own, indoors.
    game.lot_mut().set_view_rotation(2);
    let window = window_on(&game, [34, 28]);
    let before = funds(&game);
    let plan = game.lot().plan_wall_drag(
        [[35, 28], [35, 29]],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &BuildPrices::default(),
    );
    assert!(game.lot_mut().build_commit_wall(&plan).expect("the commit"));
    // Sold, it is off the lot (kept for Undo, in no room).
    assert!(
        game.lot()
            .world()
            .objects
            .get(&window)
            .is_none_or(|o| o.data[OBJECT_ROOM] < 0),
        "the window is sold"
    );
    assert!(funds(&game) > before, "for a refund");
    // The wall stands. It keeps a window's style (the take-off gives style 1
    // back only to the walls a window's definition styled, which the pack's
    // does not yet), and the pack's wall art draws that style as a plain wall.
    assert_eq!(
        wall(&game, [35, 28], true),
        (true, WINDOW_WALL_STYLE),
        "the wall stands"
    );
    run_until(&mut game, 31, |_| false);
    let kitchen = room_of(&game, [32, 27]);
    assert_eq!(room_of(&game, [34, 28]), kitchen);
    assert!(!room(&game, kitchen).outdoors, "the kitchen is indoors");
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// Every need of `sims` comfortably met, Fun and Social too, and held there.
fn content(game: &mut Game, sims: &[u16]) {
    patch_world(game, |world| {
        for id in sims {
            let person = world.objects.get_mut(id).unwrap().person.as_mut().unwrap();
            for motive in [ENERGY, COMFORT, HUNGER, HYGIENE, BLADDER, SOCIAL, FUN] {
                person.motives[motive] = 90.0;
            }
            person.data[NO_MOTIVE_DECAY] = 1;
        }
    });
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

fn offered(game: &mut Game, sim: u16, object: u16, entry: u32) -> bool {
    game.lot_mut()
        .pie_menu(sim, object)
        .expect("a listing")
        .entries
        .iter()
        .any(|e| e.action.table_index as u32 == entry)
}

/// Sets the fern's moisture.
fn set_moisture(game: &mut Game, fern: u16, moisture: i16) {
    patch_world(game, |world| {
        world.objects.get_mut(&fern).unwrap().attributes[MOISTURE] = moisture;
    });
}

/// The living room's fern dries out: once thirsty it adds nothing to its
/// room and once wilted it takes from it, the room's score falling each
/// time; a Sim waters it back to health (by hand), and the score recovers.
#[test]
fn the_fern_dries_out_and_its_room_recovers_once_a_sim_waters_it() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    content(&mut game, &[me, other]);
    let [fern] = all_of(&game, FERN)[..] else {
        panic!("one fern in the starter house");
    };
    let (tile, _) = tile_of(&game, fern);
    let living = room_of(&game, [26, 27]);
    assert_eq!(data(&game, fern, OBJECT_ROOM), living, "in the living room");
    assert_eq!(attr(&game, fern, MOISTURE), 100, "watered");
    assert_eq!(data(&game, fern, ROOM_IMPACT), HEALTHY);
    assert!(!offered(&mut game, me, fern, WATER), "a healthy fern");
    run_until(&mut game, 31, |_| false);
    let listed = listings(&game, living, tile);
    assert!(listed > 0, "the living room lists the fern's tile");
    let healthy = room(&game, living);

    // Thirsty: a point drier, at the fern's next drying.
    set_moisture(&mut game, fern, 50);
    run_until(&mut game, 301, |g| attr(g, fern, MOISTURE) < 50);
    assert_eq!(attr(&game, fern, MOISTURE), 49);
    assert_eq!(data(&game, fern, ROOM_IMPACT), THIRSTY);
    assert_eq!(data(&game, fern, GRAPHIC), 1);
    let thirsty = recounted(&mut game, living, "the fern adds nothing", |r| {
        r.impact == healthy.impact - i32::from(HEALTHY - THIRSTY) * listed
    });
    assert!(
        thirsty.score.to_f32() < healthy.score.to_f32(),
        "the score falls: {:?} → {:?}",
        healthy.score,
        thirsty.score
    );

    // Wilted.
    set_moisture(&mut game, fern, 20);
    run_until(&mut game, 301, |g| attr(g, fern, MOISTURE) < 20);
    assert_eq!(data(&game, fern, ROOM_IMPACT), WILTED);
    assert_eq!(data(&game, fern, GRAPHIC), 2);
    let wilted = recounted(&mut game, living, "the fern takes from it", |r| {
        r.impact == healthy.impact - i32::from(HEALTHY - WILTED) * listed
    });
    assert!(
        wilted.score.to_f32() < thirsty.score.to_f32(),
        "the score falls again: {:?} → {:?}",
        thirsty.score,
        wilted.score
    );

    // Watered by hand: the fern is held while the Sim waters it.
    assert!(offered(&mut game, me, fern, WATER), "a wilted fern");
    let uid = game
        .lot_mut()
        .queue_interaction(me, fern, WATER)
        .expect("an order")
        .expect("the queue takes it");
    let active = |g: &Game| {
        g.lot().world().objects[&me]
            .person
            .as_ref()
            .unwrap()
            .active
            .uid
    };
    run_until(&mut game, 300, |g| active(g) == uid);
    assert_eq!(active(&game), uid, "the watering starts");
    assert_eq!(attr(&game, fern, FERN_OCCUPIED), 1, "the fern is held");
    assert!(!offered(&mut game, other, fern, WATER), "one Sim at a time");
    run_until(&mut game, 1_000, |g| active(g) != uid);
    assert_ne!(active(&game), uid, "the watering is over");
    assert_eq!(attr(&game, fern, MOISTURE), 100, "watered to full");
    assert_eq!(attr(&game, fern, TIMES_WATERED), 1);
    assert_eq!(attr(&game, fern, FERN_OCCUPIED), 0, "the fern is free");
    assert_eq!(data(&game, fern, ROOM_IMPACT), HEALTHY);
    assert_eq!(data(&game, fern, GRAPHIC), 0);
    let recovered = recounted(&mut game, living, "the fern counts again", |r| {
        r.impact == healthy.impact
    });
    assert!(
        recovered.score.to_f32() > wilted.score.to_f32(),
        "the score recovers: {:?} → {:?}",
        wilted.score,
        recovered.score
    );
    assert!(!offered(&mut game, me, fern, WATER), "healthy again");
}

/// A wilted fern is watered by a Sim of its own accord: left to live, the
/// household waters it back to health once a Sim in the living room finds
/// it (a fern in another room advertises nothing for the room motive).
#[test]
fn a_sim_waters_a_wilted_fern_of_its_own_accord() {
    let mut game = open_pack_game();
    let [fern] = all_of(&game, FERN)[..] else {
        panic!("one fern in the starter house");
    };
    // Bone dry: the watering takes every pour it has, the fern drying a
    // point meanwhile.
    set_moisture(&mut game, fern, 0);
    run_until(&mut game, 301, |g| data(g, fern, ROOM_IMPACT) == WILTED);
    run_until(&mut game, 6_000, |g| attr(g, fern, TIMES_WATERED) > 0);
    assert_eq!(attr(&game, fern, TIMES_WATERED), 1, "watered unasked");
    assert_eq!(attr(&game, fern, MOISTURE), 100);
    assert_eq!(data(&game, fern, ROOM_IMPACT), HEALTHY);
    run_until(&mut game, 30, |g| attr(g, fern, FERN_OCCUPIED) == 0);
    assert_eq!(attr(&game, fern, FERN_OCCUPIED), 0, "the fern is free");
}

/// Queues `Water` on the fern for `sim` by hand, and runs until it starts;
/// returns the order's id and a probe for `sim`'s current order.
fn start_watering(game: &mut Game, sim: u16, fern: u16) -> (i32, impl Fn(&Game) -> i32 + use<>) {
    assert!(offered(game, sim, fern, WATER), "a dry fern is offered");
    let uid = game
        .lot_mut()
        .queue_interaction(sim, fern, WATER)
        .expect("an order")
        .expect("the queue takes it");
    let active = move |g: &Game| {
        g.lot().world().objects[&sim]
            .person
            .as_ref()
            .unwrap()
            .active
            .uid
    };
    run_until(game, 300, |g| active(g) == uid);
    assert_eq!(active(game), uid, "the watering starts");
    (uid, active)
}

/// A fern turned to face the wall it stands against (as Buy Mode allows) is
/// still watered: the Sim waters it from any free tile beside it.
#[test]
fn a_fern_facing_its_wall_is_watered_from_beside_it() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    content(&mut game, &[me, other]);
    let [fern] = all_of(&game, FERN)[..] else {
        panic!("one fern in the starter house");
    };
    // The starter fern stands in the living room's north-west corner; facing
    // 0 its front is the tile north of it, beyond the wall.
    assert_eq!(tile_of(&game, fern).0, [22, 24]);
    assert_eq!(
        wall(&game, [22, 24], false),
        (true, 1),
        "a wall north of it"
    );
    patch_world(&mut game, |world| {
        world.objects.get_mut(&fern).unwrap().data[FACING] = 0;
    });
    set_moisture(&mut game, fern, 10);
    let (uid, active) = start_watering(&mut game, me, fern);
    run_until(&mut game, 1_000, |g| active(g) != uid);
    assert_ne!(active(&game), uid, "the watering is over");
    assert_eq!(attr(&game, fern, MOISTURE), 100, "watered to full");
    assert_eq!(attr(&game, fern, TIMES_WATERED), 1);
    assert_eq!(attr(&game, fern, FERN_OCCUPIED), 0, "the fern is free");
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// A watering called off after its first pour, while the Sim waits to pour
/// again, keeps what it poured, pours no more, does not count, and lets go
/// of the fern. (Left thirsty, the fern may then be watered again of a
/// Sim's own accord, which is a new order.)
#[test]
fn a_watering_called_off_midway_keeps_its_first_pour() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    content(&mut game, &[me, other]);
    let [fern] = all_of(&game, FERN)[..] else {
        panic!("one fern in the starter house");
    };
    set_moisture(&mut game, fern, 10);
    let (uid, active) = start_watering(&mut game, me, fern);
    run_until(&mut game, 300, |g| attr(g, fern, MOISTURE) > 10);
    let poured = attr(&game, fern, MOISTURE);
    assert_eq!(poured, 35, "one pour");
    // Midway through the moment between pours.
    run_until(&mut game, 2, |_| false);
    assert_eq!(attr(&game, fern, MOISTURE), poured);
    assert_eq!(attr(&game, fern, FERN_OCCUPIED), 1, "the fern is held");
    assert!(
        game.lot_mut().cancel(me, uid).expect("the cancel").counts,
        "the watering is called off"
    );
    let mut most = poured;
    run_until(&mut game, 300, |g| {
        most = most.max(attr(g, fern, MOISTURE));
        active(g) != uid
    });
    assert_ne!(active(&game), uid, "the watering is over");
    assert_eq!(most, poured, "no more pours");
    assert_eq!(attr(&game, fern, MOISTURE), poured);
    assert_eq!(attr(&game, fern, TIMES_WATERED), 0, "not watered to full");
    assert_eq!(attr(&game, fern, FERN_OCCUPIED), 0, "the fern is free");
    assert_eq!(data(&game, fern, ROOM_IMPACT), THIRSTY, "thirsty");
}
