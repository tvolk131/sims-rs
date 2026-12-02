//! Walls, trims, lamps and the order walls are drawn in.

use super::*;

#[test]
fn a_trim_along_a_run_is_capped_without_room_0_but_a_corners_is_not() {
    let night = crate::light::brightest(2);
    let (corner, run) = trim_lights(None, night);
    assert_eq!(corner, Light::FULL);
    assert_eq!(run, Light::from_fraction(0.8, 1.0));
    // By day both are full; with room 0 both take its light.
    assert_eq!(trim_lights(None, 1.0), (Light::FULL, Light::FULL));
    let room = Light::from_fraction(0.6, night);
    assert_eq!(trim_lights(Some(0.6), night), (room, room));
}

#[test]
fn the_edge_on_strip_is_lifted_as_the_original_offsets_it() {
    // (92 >> (3 - zoom)) + 1, + 2 at near (0x53eb6d to 0x53ebf5);
    // these put the strip's top row on the original's at each zoom
    // (House02, 2026-11-20).
    assert_eq!(edge_on_strip_lift(Zoom::Far), 24);
    assert_eq!(edge_on_strip_lift(Zoom::Medium), 47);
    assert_eq!(edge_on_strip_lift(Zoom::Near), 94);
}
#[test]
fn trim_frames_follow_the_original_table() {
    assert_eq!(trim_frame(0), None);
    assert_eq!(trim_frame(1), Some(0));
    // A straight wall through a corner, each way.
    assert_eq!(trim_frame(1 | 4), Some(4));
    assert_eq!(trim_frame(2 | 8), Some(9));
    assert_eq!(trim_frame(0x10), Some(15));
    assert_eq!(trim_frame(0x14), Some(16));
    assert_eq!(trim_frame(0x10 | 0x40), Some(29));
    assert_eq!(trim_frame(0xf0), Some(45));
    // No frame for a diagonal with a wall at right angles to it.
    assert_eq!(trim_frame(0x11), None);
    assert_eq!(trim_frame(0xff), None);
}

#[test]
fn a_wall_marks_opposite_bits_at_its_two_ends() {
    for d in [[0, -1], [-1, 0], [-1, -1], [-1, 1]] {
        let (a, b) = (caps::bit(d), caps::bit([-d[0], -d[1]]));
        assert_ne!(a, 0);
        // Both ends of a wall, straight through a corner, have a frame.
        assert!(trim_frame(a | b).is_some(), "{d:?}");
        assert_eq!(a.count_ones() + b.count_ones(), (a | b).count_ones());
    }
    assert_eq!(caps::bit([2, 0]), 0);
}

#[test]
fn a_wall_takes_light_from_the_triangle_touching_it() {
    // Sample points land inside the tile, in the triangle that holds
    // the wall's side (1 SW, 2 SE, 3 NE, 4 NW; see `Lot::room_at`).
    let [west, north, descending, ascending] = segments(3, 5);
    assert_eq!(wall_side(&west, 0), [50, 88]);
    assert_eq!(wall_side(&west, 1), [46, 88]);
    assert_eq!(wall_side(&north, 0), [56, 82]);
    assert_eq!(wall_side(&descending, 0), [58, 90]);
    assert_eq!(wall_side(&descending, 1), [54, 86]);
    assert_eq!(wall_side(&ascending, 0), [58, 86]);
    assert_eq!(wall_side(&ascending, 1), [54, 90]);
}

/// A lamp's offset to a tile turns as the camera turns their
/// positions, so its pool stays centred on it in every view, the
/// off-axis tiles' gradients too.
#[test]
fn lamp_offsets_turn_as_the_camera_turns_positions() {
    for rotation in 0..4 {
        let camera = camera(rotation);
        for (lamp, offset) in [([10, 20], [3, 0]), ([10, 20], [-2, 1]), ([40, 5], [1, -3])] {
            let tile = [lamp[0] + offset[0], lamp[1] + offset[1]];
            let [a, b] = [tile, lamp].map(|t| camera.rotate_fine(t.map(|n| n * 16)));
            let turned = rotate_direction(rotation, offset).map(|n| n * 16);
            assert_eq!([a[0] - b[0], a[1] - b[1]], turned, "{rotation} {offset:?}");
        }
    }
}

/// A straight wall's lamps come from the lot tile beside it that the
/// camera sees, at every rotation; diagonals have none.
#[test]
fn a_wall_reads_the_lamps_of_the_tile_on_its_seen_side() {
    // The west edge of lot tile (10, 20): between tiles (9, 20) and
    // (10, 20). At rotation 0 the view is the lot: the wall runs along
    // y and (10, 20) is on its +x side, the side seen.
    let west = ([10, 20], [10, 21]);
    let north = ([10, 20], [11, 20]);
    let seen = |rotation, (from, to)| seen_tile(&camera(rotation), from, to);
    assert_eq!(seen(0, west), Some((true, [10, 20])));
    assert_eq!(seen(0, north), Some((false, [10, 20])));
    // Turned a quarter, lot +x is view +y, lot +y is view -x: the
    // west wall runs along view x with (10, 20) on its seen side, and
    // the north wall along view y with (10, 19) on its seen side.
    assert_eq!(seen(1, west), Some((false, [10, 20])));
    assert_eq!(seen(1, north), Some((true, [10, 19])));
    assert_eq!(seen(2, west), Some((true, [9, 20])));
    assert_eq!(seen(2, north), Some((false, [10, 19])));
    assert_eq!(seen(3, west), Some((false, [9, 20])));
    assert_eq!(seen(3, north), Some((true, [10, 20])));
    assert_eq!(seen(0, ([10, 20], [11, 21])), None);
    // The tile is beside the wall, on the side whose view tile has the
    // wall on its low edge.
    for rotation in 0..4 {
        let camera = camera(rotation);
        for (from, to) in [west, north] {
            let (along_y, tile) = seen_tile(&camera, from, to).unwrap();
            let view = camera.rotate_tile(tile);
            let [a, b] = [from, to].map(|c| camera.rotate_fine(c.map(|n| n * 16)));
            let edge = if along_y { a[0] } else { a[1] } / 16;
            assert_eq!(view[usize::from(!along_y)], edge, "{rotation}");
            assert_eq!(
                a[usize::from(along_y)].min(b[usize::from(along_y)]) / 16,
                view[usize::from(along_y)]
            );
        }
    }
}

#[test]
fn an_edge_on_diagonal_shows_the_side_facing_view_minus_one_one() {
    // Face-on walls show the side facing the camera.
    assert_eq!(shown_side([1, 0]), 0);
    assert_eq!(shown_side([1, 1]), 0);
    assert_eq!(shown_side([0, -1]), 1);
    assert_eq!(shown_side([-1, -1]), 1);
    // The Goths' bay ends: at rotation 0 the ascending diagonal's
    // normal (1, -1) points away from (-1, 1), so its other side (the
    // shingles) shows; at rotation 1 the descending one's turns to
    // (-1, 1), and its own side shows. Both checked on screen.
    assert_eq!(shown_side(rotate_direction(0, [1, -1])), 1);
    assert_eq!(shown_side(rotate_direction(1, [1, 1])), 0);
}

#[test]
fn view_directions_turn_with_the_camera() {
    assert_eq!(view_direction(0, &camera(0)), 1);
    assert_eq!(view_direction(2, &camera(0)), 4);
    assert_eq!(view_direction(0, &camera(1)), 4);
    assert_eq!(view_direction(6, &camera(1)), 1);
    assert_eq!(view_direction(4, &camera(3)), 4);
}
#[test]
fn wall_corners_are_junctions_ends_or_plain() {
    // One segment: an end.
    assert_eq!(wall_corner(0x04), (false, true));
    // Straight on, either way: plain.
    assert_eq!(wall_corner(0x05), (false, false));
    assert_eq!(wall_corner(0x0a), (false, false));
    assert_eq!(wall_corner(0x50), (false, false));
    assert_eq!(wall_corner(0xa0), (false, false));
    // A turn or a tee: a junction.
    assert_eq!(wall_corner(0x09), (true, false));
    assert_eq!(wall_corner(0x0d), (true, false));
    // A wall and a diagonal leaving on the same side: invalid.
    assert_eq!(wall_corner(0x44), (false, false));
    assert_eq!(wall_corner(0x00), (false, false));
}

#[test]
fn walls_are_drawn_run_by_run_in_view_order() {
    let mut lot = flat_lot(0);
    // A room's north wall from (10, 10) to (13, 10), its west wall
    // from (10, 10) to (10, 12), and a lone diagonal.
    walled(
        &mut lot,
        &[
            (10, 10, lot::NORTH),
            (11, 10, lot::NORTH),
            (12, 10, lot::NORTH),
            (10, 10, lot::WEST),
            (10, 11, lot::WEST),
            (20, 20, lot::ASCENDING),
        ],
    );
    // Both runs start at the room's corner; the east one was inserted
    // before the south one, and the sort keeps them so.
    assert_eq!(
        order(&lot, 0),
        vec![
            (10, 10, lot::NORTH),
            (11, 10, lot::NORTH),
            (12, 10, lot::NORTH),
            (10, 10, lot::WEST),
            (10, 11, lot::WEST),
            (20, 20, lot::ASCENDING),
        ]
    );
    // Half a turn: each run starts from its other end, and its
    // segments go backwards. The north run's far end, (13, 10), turns
    // to key (105, -3), before the west run's (10, 12) at (106, 2).
    assert_eq!(
        order(&lot, 2),
        vec![
            (20, 20, lot::ASCENDING),
            (12, 10, lot::NORTH),
            (11, 10, lot::NORTH),
            (10, 10, lot::NORTH),
            (10, 11, lot::WEST),
            (10, 10, lot::WEST),
        ]
    );
    for rotation in 0..4 {
        let mut got = order(&lot, rotation);
        got.sort();
        let mut want = order(&lot, 0);
        want.sort();
        assert_eq!(got, want, "rotation {rotation}");
    }
}

#[test]
fn segments_no_run_covers_are_drawn_last() {
    let mut lot = flat_lot(0);
    // A wall and a diagonal leave (5, 5) southwards: the corner is
    // invalid, so neither starts a run there.
    walled(
        &mut lot,
        &[
            (5, 5, lot::WEST),
            (5, 5, lot::ASCENDING),
            (2, 2, lot::NORTH),
        ],
    );
    assert_eq!(
        order(&lot, 0),
        vec![
            (2, 2, lot::NORTH),
            (5, 5, lot::WEST),
            (5, 5, lot::ASCENDING)
        ]
    );
}
#[test]
fn wall_draw_key_orders_back_to_front_at_every_rotation() {
    // At corner (26, 24), tile (26, 24)'s WEST wall runs (26,24)-(26,25)
    // and tile (25, 24)'s NORTH wall runs (25,24)-(26,24).
    let west = ([26, 24], [26, 25]);
    let north = ([25, 24], [26, 24]);
    // Rotation 0: north's start (49, 1) < west's start (50, 2).
    let cam0 = camera(0);
    assert!(wall_draw_key(&cam0, north.0, north.1) < wall_draw_key(&cam0, west.0, west.1));
    // Rotation 1: west's start (65, 13) < north's start (65, 15).
    let cam1 = camera(1);
    assert!(wall_draw_key(&cam1, west.0, west.1) < wall_draw_key(&cam1, north.0, north.1));
    // Rotation 2: west's start (77, -1) < north's start (78, -2).
    let cam2 = camera(2);
    assert!(wall_draw_key(&cam2, west.0, west.1) < wall_draw_key(&cam2, north.0, north.1));
    // Rotation 3: both share start (62, -14); endpoint tie-break orders
    // north's far end (63, -15) before west's far end (63, -13).
    let cam3 = camera(3);
    let k_north = wall_draw_key(&cam3, north.0, north.1);
    let k_west = wall_draw_key(&cam3, west.0, west.1);
    assert_eq!(k_north.0, k_west.0);
    assert!(k_north < k_west);
    // Regardless of endpoint order, the key is invariant at every rotation.
    for rot in 0..4 {
        let cam = camera(rot);
        assert_eq!(
            wall_draw_key(&cam, west.0, west.1),
            wall_draw_key(&cam, west.1, west.0)
        );
    }
}
#[test]
fn diagonal_wall_uniform_floor_splits_lighting_and_filters_room_lamps() {
    // Native `0x4af4e7` / `0x4afae4` split any floored tile carrying a
    // diagonal wall into two halves (falling back to `[floor, floor]` when
    // `split_floors` are 0) so each half samples its own room light and
    // filters tile lamps by each lamp source tile's room (`0x4aec34` ->
    // `0x4899d5` -> `0x4aeca9`), while aliasing a missing secondary room
    // to the primary room (`0x467297..0x4672cb`).
    let mut lot = flat_lot(0);
    lot.time_of_day = 2; // night: low base light allows lamp pools to brighten
    let mut rooms = vec![0i16; 64 * 64];
    let tile = [5usize, 5usize];
    let cell = Lot::cell(tile[0], tile[1]);
    rooms[cell] = sims_sim::rooms::NO_ROOM;
    rooms[Lot::cell(4, 5)] = 0; // tile in room 0 (offset [+1, 0])
    rooms[Lot::cell(6, 5)] = 1; // lamp in room 1 (offset [-1, 0])
    lot.levels[0].rooms = Some(rooms);
    // Descending diagonal (`lot::DESCENDING`): half 0 at `[4, 4]` (triangle 4,
    // NW) in room 0, half 1 at `[12, 12]` (triangle 2, SE) in room 1.
    lot.halves
        .insert([1, tile[0] as u8, tile[1] as u8], [(4, 0), (2, 1)]);
    // Both rooms start at the SAME base light (64); only room 1 has a lamp.
    lot.room_lights.insert(0, 64);
    lot.room_lights.insert(1, 64);
    lot.lamps[0][cell] = crate::lot::Lamps([Some([-1, 0]), None]);

    let camera = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::cutaway::Focus::default(),
    };

    // Direct helper check: lamp at `[-1, 0]` belongs to room 1 only.
    assert_eq!(
        Painter::lamps_at_filtered(&lot, &camera, 0, [5, 5], Some(0)),
        [None, None]
    );
    assert_eq!(
        Painter::lamps_at_filtered(&lot, &camera, 0, [5, 5], Some(1)),
        [Some([-1, 0]), None]
    );

    // End-to-end render with real synthetic lamp pool tables: room 1's half
    // must be brighter than room 0's half even with identical base lights!
    lot.levels[0].floors[cell] = 42;
    lot.levels[0].walls[cell] = crate::lot::WallCell {
        segments: lot::DESCENDING,
        ..Default::default()
    };
    let mut assets = Assets::synthetic_for_tests();
    assets.set_test_pools(crate::pools::Pools::synthetic_uniform(140));
    assets.insert_test_floor(
        42,
        Zoom::Near,
        crate::canvas::Image {
            width: 128,
            height: 64,
            rgba: [220, 220, 220, 255].repeat(128 * 64),
            depth: None,
        },
    );
    let p = camera.project_fine(camera.rotate_fine([5 * 16, 5 * 16]), 1, 0);
    let centered = Camera {
        origin: [96 - p[0], 96 - p[1]],
        ..camera
    };
    let world = World::empty();
    let luma = |px: u32| ((px >> 16) & 0xff) + ((px >> 8) & 0xff) + (px & 0xff);
    let mut canvas = Canvas::new(192, 192, [0, 0, 0]);
    draw_lot_with_preview_and_options(
        &world,
        &lot,
        &mut assets,
        &centered,
        (192, 192),
        None,
        RenderOptions::default(),
        &mut canvas,
    );
    let at = centered.project_fine(centered.rotate_fine([5 * 16, 5 * 16]), 1, 0);
    let top_px = canvas.color[(at[1] + 16) as usize * 192 + at[0] as usize];
    let bottom_px = canvas.color[(at[1] + 48) as usize * 192 + at[0] as usize];
    assert!(
        luma(bottom_px) > luma(top_px),
        "room 1 lamp pool must brighten lower half without bleeding into room 0 upper half (top={top_px:#x}, bottom={bottom_px:#x})"
    );

    // Incomplete split-room record (`[(4, 0), (2, -1)]`): missing secondary
    // room must alias to primary room 0 (`0x467297..0x4672cb`), giving both
    // halves identical dark lighting rather than `255` on the missing half.
    lot.halves
        .insert([1, tile[0] as u8, tile[1] as u8], [(4, 0), (2, -1)]);
    lot.lamps[0][cell] = crate::lot::Lamps([None, None]);
    let mut aliased = Canvas::new(192, 192, [0, 0, 0]);
    draw_lot_with_preview_and_options(
        &world,
        &lot,
        &mut assets,
        &centered,
        (192, 192),
        None,
        RenderOptions::default(),
        &mut aliased,
    );
    let a_top = aliased.color[(at[1] + 16) as usize * 192 + at[0] as usize];
    let a_bot = aliased.color[(at[1] + 48) as usize * 192 + at[0] as usize];
    assert_eq!(
        a_top, a_bot,
        "missing secondary split room must alias to primary room light"
    );
    assert_eq!(
        a_top, top_px,
        "aliased halves must match primary room 0's dark light rather than full light 255"
    );
}
