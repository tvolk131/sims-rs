//! The open pack's objects in ordinary Buy Mode (the `move_objects` cheat
//! off): every buyable object places on a free floor or lawn tile, turns a
//! quarter at a time, and is still turned down on an occupied tile, across
//! a wall or off the lot; the wall phone hangs only with a wall behind it,
//! in co-op Buy too, and the starter house's own phone stands where a
//! player could put it back.

use crate::common::{object_id, open_pack_game, pump, start_coop_pair};
use sims_game::game::Game;
use sims_net::MemoryMesh;
use sims_ui::command::Mode;
use sims_vm::BuyCursor;

/// Every object the open pack sells, with its catalog price.
const BUYABLE: &[(u32, i32)] = &[
    (0x7F00_0001, 120), // bench
    (0x7F00_0002, 210), // cot
    (0x7F00_0003, 280), // basin
    (0x7F00_0012, 680), // double bed (two tiles)
    (0x7F00_0020, 550), // fridge
    (0x7F00_0021, 260), // counter
    (0x7F00_0022, 490), // stove
    (0x7F00_0040, 520), // shower
    (0x7F00_0050, 300), // toilet
    (0x7F00_0051, 420), // sofa
    (0x7F00_0052, 380), // TV
    (0x7F00_0053, 340), // bookshelf
    (0x7F00_0060, 260), // dining table
    (0x7F00_0061, 95),  // dining chair
    (0x7F00_0070, 110), // floor lamp
    (0x7F00_0071, 45),  // trash can
    (0x7F00_0080, 180), // front door
    (0x7F00_0090, 50),  // mailbox
    (0x7F00_00A0, 250), // easel
    (0x7F00_00A1, 450), // chess table
    (0x7F00_00C2, 75),  // fern
];

const DOUBLE_BED: u32 = 0x7F00_0012;
const DOUBLE_BED_TILES: [u32; 2] = [0x7F00_0010, 0x7F00_0011];
const WALL_PHONE: u32 = 0x7F00_0030;
const WALL_PHONE_PRICE: i32 = 95;
const CHESS_TABLE: u32 = 0x7F00_00A1;
const BOOKSHELF: u32 = 0x7F00_0053;
/// The window's one tile (it hangs only on a wall, so it is not bought on
/// the lawn here: `open_pack_windows_and_plants` buys one).
const WINDOW_PANE: u32 = 0x7F00_00C1;
const WINDOW_PRICE: i32 = 160;

/// Facing (data word 1), in eighths of a turn clockwise from north.
const FACING: usize = 1;
const WEST: i16 = 6;

fn funds(game: &Game) -> i32 {
    game.lot().world().budget.funds
}

/// The fine position of tile `[x, y]`'s centre.
fn centre([x, y]: [i32; 2]) -> [i32; 2] {
    [x * 16 + 8, y * 16 + 8]
}

/// The tile `id` stands on, and its level.
fn tile_of(game: &Game, id: u16) -> ([i32; 2], i32) {
    let p = game.lot().world().objects[&id].position;
    ([p[0].div_euclid(16), p[1].div_euclid(16)], p[2])
}

fn facing(game: &Game, id: u16) -> i16 {
    game.lot().world().objects[&id].data[FACING]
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

/// Whether the held object takes tile `at` on the ground floor.
fn takes(game: &mut Game, cursor: &mut BuyCursor, at: [i32; 2]) -> bool {
    game.lot_mut()
        .buy_move(cursor, centre(at), 1)
        .expect("buy_move")
}

/// Buys `guid` onto tile `at` with the cheat off; checks the price paid and
/// the object standing there, and returns it.
#[track_caller]
fn buy_at(game: &mut Game, guid: u32, price: i32, at: [i32; 2]) -> u16 {
    let before = funds(game);
    let mut cursor = arm(game, guid);
    assert!(takes(game, &mut cursor, at), "{guid:#x} takes {at:?}");
    let id = game.lot_mut().buy_commit(&cursor).expect("commit");
    assert_eq!(funds(game), before - price, "{guid:#x}'s price is paid");
    assert_eq!(
        tile_of(game, id),
        (at, 1),
        "{guid:#x} stands where it was put"
    );
    id
}

/// The double bed's two tiles bought most recently: the lead (`lead`) and
/// the other, as tiles.
fn bed_tiles(game: &Game, lead: u16) -> [[i32; 2]; 2] {
    let (lead_tile, _) = tile_of(game, lead);
    let other = game
        .lot()
        .world()
        .objects
        .iter()
        .find(|(id, o)| {
            **id != lead
                && DOUBLE_BED_TILES.contains(&o.guid)
                && o.multipart.as_ref().is_some_and(|m| m.offset != [0; 3])
                && {
                    let p = o.position;
                    let t = [p[0].div_euclid(16), p[1].div_euclid(16)];
                    (t[0] - lead_tile[0]).abs() + (t[1] - lead_tile[1]).abs() == 1
                }
        })
        .map(|(&id, _)| id)
        .expect("the bed's second tile beside its lead");
    [lead_tile, tile_of(game, other).0]
}

/// Every buyable object places on a free tile of the lawn with the cheat
/// off, the double bed across both its tiles; and on a floor indoors.
#[test]
fn every_buyable_open_pack_object_places_without_the_cheat() {
    let mut game = open_pack_game();
    for (k, &(guid, price)) in BUYABLE.iter().enumerate() {
        let k = k as i32;
        // Two rows of lawn in front of the house, three tiles apart.
        let at = [6 + 3 * (k % 10), 42 + 4 * (k / 10)];
        let id = buy_at(&mut game, guid, price, at);
        let placed = game.lot().world().objects[&id].guid;
        if guid == DOUBLE_BED {
            assert_eq!(placed, DOUBLE_BED_TILES[0], "the bed's lead tile");
            let [lead, other] = bed_tiles(&game, id);
            assert_eq!(lead, at);
            assert_ne!(other, at, "the bed covers two tiles");
        } else {
            assert_eq!(placed, guid);
        }
    }
    // Indoors, on the living room's floor.
    buy_at(&mut game, CHESS_TABLE, 450, [25, 28]);
    let bed = buy_at(&mut game, DOUBLE_BED, 680, [32, 27]);
    let [_, other] = bed_tiles(&game, bed);
    assert!(
        (30..=34).contains(&other[0]) && (24..=29).contains(&other[1]),
        "inside the kitchen's walls, not {other:?}"
    );
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// With the cheat off, a tile another object stands on, a tile off the
/// lot, and a double bed whose second tile lands on another object or
/// across a wall are all turned down; the same bed beside them is not.
#[test]
fn occupied_walled_and_off_lot_tiles_are_still_refused() {
    let mut game = open_pack_game();
    let (shelf, _) = tile_of(&game, object_id(&game, BOOKSHELF));

    let mut cursor = arm(&mut game, CHESS_TABLE);
    assert!(
        !takes(&mut game, &mut cursor, shelf),
        "the bookshelf's tile"
    );
    assert!(!takes(&mut game, &mut cursor, [0, 0]), "off the lot");
    assert!(!takes(&mut game, &mut cursor, [63, 63]), "off the lot");
    assert!(takes(&mut game, &mut cursor, [10, 44]), "a free lawn tile");
    game.lot_mut().buy_cancel(&cursor).expect("cancel");

    // A bed on the lawn shows which way its second tile lies.
    let first = buy_at(&mut game, DOUBLE_BED, 680, [10, 44]);
    let [lead, other] = bed_tiles(&game, first);
    let step = [other[0] - lead[0], other[1] - lead[1]];
    let funds_before = funds(&game);
    let mut cursor = arm(&mut game, DOUBLE_BED);
    // Its second tile on the first bed's lead, or its lead on the first
    // bed's second tile.
    let onto_lead = [lead[0] - step[0], lead[1] - step[1]];
    assert!(
        !takes(&mut game, &mut cursor, onto_lead),
        "overlaps the lead"
    );
    assert!(
        !takes(&mut game, &mut cursor, other),
        "overlaps the second tile"
    );
    let beside = [other[0] + step[0], other[1] + step[1]];
    assert!(
        takes(&mut game, &mut cursor, beside),
        "the free tiles beside"
    );
    // Across the house's walls: the living room's east wall, or the wall
    // between the living room and the porch (its doorway is to the west);
    // then the same bed two tiles back, clear of the wall (a bed's long
    // sides may not be against one either).
    let across = match step {
        [1, 0] => [29, 29],
        [-1, 0] => [30, 29],
        [0, 1] => [28, 30],
        [0, -1] => [27, 31],
        other => panic!("a second tile {other:?} off the lead"),
    };
    assert!(!takes(&mut game, &mut cursor, across), "across a wall");
    let back = [across[0] - 2 * step[0], across[1] - 2 * step[1]];
    assert!(takes(&mut game, &mut cursor, back), "clear of the wall");
    game.lot_mut().buy_cancel(&cursor).expect("cancel");
    assert_eq!(funds(&game), funds_before, "nothing more is paid");
}

/// A held object turns a quarter at a time with the cheat off, and stays
/// placeable as it turns.
#[test]
fn a_held_object_turns_a_quarter_at_a_time() {
    let mut game = open_pack_game();
    let mut cursor = arm(&mut game, CHESS_TABLE);
    assert!(takes(&mut game, &mut cursor, [10, 44]));
    let before = facing(&game, cursor.held);
    for turn in 1..=4 {
        assert!(game.lot_mut().buy_turn(&mut cursor, 1).expect("buy_turn"));
        assert_eq!(
            facing(&game, cursor.held),
            (before + 2 * turn).rem_euclid(8),
            "turn {turn}"
        );
    }
    game.lot_mut().buy_cancel(&cursor).expect("cancel");
}

/// The wall phone hangs only with a wall behind it: not on the open lawn,
/// in the middle of a room or in the kitchen's doorway, but against the
/// living room's east wall, turned to face west into the room.
#[test]
fn the_wall_phone_needs_a_wall_behind_it() {
    let mut game = open_pack_game();
    let before = funds(&game);
    let mut cursor = arm(&mut game, WALL_PHONE);
    assert!(!takes(&mut game, &mut cursor, [10, 44]), "the open lawn");
    assert!(!takes(&mut game, &mut cursor, [26, 28]), "mid-room");
    assert!(
        !takes(&mut game, &mut cursor, [29, 27]),
        "the kitchen doorway"
    );
    assert!(takes(&mut game, &mut cursor, [29, 28]), "the east wall");
    assert_eq!(facing(&game, cursor.held), WEST, "facing into the room");
    let phone = game.lot_mut().buy_commit(&cursor).expect("commit");
    assert_eq!(funds(&game), before - WALL_PHONE_PRICE);
    assert_eq!(tile_of(&game, phone), ([29, 28], 1));
    assert_eq!(facing(&game, phone), WEST);
}

/// Every object of the starter house stands where a player could put it:
/// picked up with the cheat off, each goes back onto its own tile (the
/// double bed by its lead, across both its tiles), facing as it did; the
/// phone hangs on the living room's east wall, facing west, and each window
/// on its own wall, facing into its room.
#[test]
fn every_starter_object_goes_back_where_it_stood() {
    let mut game = open_pack_game();
    assert!(!game.lot().move_objects());
    let starter: Vec<u16> = game
        .lot()
        .world()
        .objects
        .iter()
        .filter(|(_, o)| {
            o.person.is_none()
                && (BUYABLE.iter().any(|&(guid, _)| guid == o.guid)
                    || o.guid == WALL_PHONE
                    || o.guid == WINDOW_PANE
                    || o.guid == DOUBLE_BED_TILES[0])
        })
        .map(|(&id, _)| id)
        .collect();
    // The 20 placements and 5 windows of `starter-house.toml`.
    assert_eq!(starter.len(), 25, "{starter:?}");
    let phone = object_id(&game, WALL_PHONE);
    assert_eq!(facing(&game, phone), WEST);
    for id in starter {
        let guid = game.lot().world().objects[&id].guid;
        let (home, level) = tile_of(&game, id);
        let facing_before = facing(&game, id);
        let mut cursor = game
            .lot_mut()
            .buy_pick_up(id)
            .expect("buy_pick_up")
            .unwrap_or_else(|| panic!("{guid:#x} is free to pick up"));
        assert!(
            game.lot_mut()
                .buy_move(&mut cursor, centre(home), level)
                .expect("buy_move"),
            "{guid:#x} goes back onto {home:?}"
        );
        assert_eq!(facing(&game, cursor.held), facing_before, "{guid:#x}");
        let placed = game.lot_mut().buy_commit(&cursor).expect("commit");
        assert_eq!(tile_of(&game, placed), (home, level), "{guid:#x}");
        assert_eq!(facing(&game, placed), facing_before, "{guid:#x}");
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// Every starter object sells back with the cheat off for its full catalog
/// price, as the same object bought from the catalog does the same day: its
/// Init writes the price (data word 41) that only a purchase would.
#[test]
fn every_starter_object_sells_back_for_its_catalog_price() {
    let mut game = open_pack_game();
    let price_of = |guid: u32| match guid {
        WALL_PHONE => Some(WALL_PHONE_PRICE),
        WINDOW_PANE => Some(WINDOW_PRICE),
        g if g == DOUBLE_BED_TILES[0] => Some(680),
        g => BUYABLE.iter().find(|&&(b, _)| b == g).map(|&(_, p)| p),
    };
    let starter: Vec<(u16, u32, i32)> = game
        .lot()
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_none())
        .filter_map(|(&id, o)| price_of(o.guid).map(|price| (id, o.guid, price)))
        .collect();
    assert_eq!(starter.len(), 25, "{starter:?}");
    for (id, guid, price) in starter {
        let before = funds(&game);
        let held = game
            .lot_mut()
            .buy_pick_up(id)
            .expect("buy_pick_up")
            .unwrap_or_else(|| panic!("{guid:#x} is free to pick up"));
        assert!(
            game.lot_mut().buy_sell(&held).expect("buy_sell"),
            "{guid:#x} sells"
        );
        assert_eq!(funds(&game) - before, price, "{guid:#x}'s refund");
    }
    // The same as a sofa bought and sold back the same day.
    let before = funds(&game);
    let sofa = buy_at(&mut game, 0x7F00_0051, 420, [10, 44]);
    let held = game.lot_mut().buy_pick_up(sofa).expect("buy_pick_up");
    let held = held.expect("the bought sofa is free to pick up");
    assert!(game.lot_mut().buy_sell(&held).expect("buy_sell"));
    assert_eq!(funds(&game), before);
    assert!(game.errors().is_empty(), "{:?}", game.errors());
}

/// The tile of the living room's west wall the wall phone hangs on
/// facing east, into the room (the starter phone hangs on the east wall).
const WEST_WALL: [i32; 2] = [22, 26];
const EAST: i16 = 2;

/// The first point of the view over `object`.
#[track_caller]
fn point_over(game: &Game, object: u16) -> [i32; 2] {
    (40..440)
        .step_by(2)
        .flat_map(|y| (40..760).step_by(2).map(move |x| [x, y]))
        .find(|&p| game.under(p) == Some(object))
        .expect("the object is in view")
}

/// Moves the pointer (no button held) until the co-op Buy marker stands
/// on tile `at` of the ground floor; returns the point.
#[track_caller]
fn hover_coop_marker_onto(game: &mut Game, at: [i32; 2]) -> [i32; 2] {
    let want = [centre(at)[0], centre(at)[1], 1];
    for y in (40..440).step_by(2) {
        for x in (40..760).step_by(2) {
            game.hover([x, y]);
            if game.coop_buy_marker().is_some_and(|m| m.2 == want) {
                return [x, y];
            }
        }
    }
    panic!("tile {at:?} is in view");
}

/// In co-op Buy, the wall phone moved with the Hand Tool from the living
/// room's east wall to its west wall turns to face into the room by
/// itself, as it does outside co-op, with no turn by hand: the move is
/// sent facing east, which every peer takes, and the two lots stay the
/// same bytes. (A new phone from the catalog goes the same way: the
/// shell's own tests cover it, as the open pack's catalog lists no
/// object.)
#[test]
fn coop_buy_turns_the_wall_phone_away_from_the_wall() {
    let mut host = open_pack_game();
    let mut peer = open_pack_game();
    let mesh = MemoryMesh::new(8_610);
    start_coop_pair(
        &mesh,
        &mut host,
        &mut peer,
        ["mem://wall-phone-host", "mem://wall-phone-peer"],
        sims_net::ManifestDigest([0x61; 32]),
        "Peer",
        sims_game::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            ..sims_game::coop::CoopStartOptions::default()
        },
    );
    for _ in 0..24 {
        pump(&mesh, &mut host, &mut peer);
        if host.coop_controller().session().unwrap().players.len() == 2
            && peer.coop_controller().snapshot_restore_count() >= 1
        {
            break;
        }
    }
    host.set_mode(Mode::Buy);
    peer.set_mode(Mode::Buy);
    for _ in 0..8 {
        pump(&mesh, &mut host, &mut peer);
    }
    assert_eq!((host.mode(), peer.mode()), (Mode::Buy, Mode::Buy));

    let phone = object_id(&host, WALL_PHONE);
    assert_eq!(facing(&host, phone), WEST, "on the east wall");
    let funds_before = funds(&host);
    // Picked up, carried over to the west wall without a button held (so
    // nothing turns it by hand), and put down there.
    host.render();
    let over_phone = point_over(&host, phone);
    host.press(over_phone);
    host.release(over_phone);
    assert_eq!(
        host.coop_buy_marker().map(|m| m.1),
        Some(Some(phone)),
        "picked up"
    );
    let over_west_wall = hover_coop_marker_onto(&mut host, WEST_WALL);
    assert_eq!(
        host.coop_buy_marker().map(|m| m.3),
        Some(EAST),
        "the marker turns away from the wall"
    );
    host.press(over_west_wall);
    host.release(over_west_wall);
    assert_eq!(host.coop_buy_marker(), None, "put down");
    assert!(
        host.note().is_none_or(|n| !n.starts_with("Co-op")),
        "sent: {:?}",
        host.note()
    );
    for _ in 0..12 {
        pump(&mesh, &mut host, &mut peer);
    }
    assert!(
        host.note().is_none_or(|n| !n.starts_with("Co-op")),
        "taken: {:?}",
        host.note()
    );
    for game in [&host, &peer] {
        assert_eq!(tile_of(game, phone), (WEST_WALL, 1), "moved");
        assert_eq!(facing(game, phone), EAST, "facing into the room");
        assert_eq!(funds(game), funds_before, "a move costs nothing");
        assert!(game.errors().is_empty(), "{:?}", game.errors());
    }
    assert_eq!(host.lot().ticks(), peer.lot().ticks());
    assert!(
        host.lot().world().encode() == peer.lot().world().encode(),
        "the two lots are the same bytes"
    );
    assert_eq!(host.lot().coop_world_hash(), peer.lot().coop_world_hash());
}
