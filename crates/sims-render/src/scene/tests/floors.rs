//! Floors, split floors, the ground, road dashes, floor shadows and pools.

use super::*;

#[test]
fn within_keeps_only_the_columns_asked_for() {
    let image = Image {
        width: 4,
        height: 2,
        rgba: (0..32).collect(),
        depth: Some((0..8).collect()),
    };
    let (part, skip) = within(&image, 10, [11, 13]).unwrap();
    assert_eq!((part.width, part.height, skip), (2, 2, 1));
    assert_eq!(part.rgba[..8], image.rgba[4..12]);
    assert_eq!(part.depth, Some(vec![1, 2, 5, 6]));
    // Nothing left, and bounds at the integer limits.
    assert_eq!(within(&image, 10, [0, 10]), None);
    assert_eq!(within(&image, i32::MAX, [i32::MIN, i32::MAX]), None);
    let (all, skip) = within(&image, i32::MIN, [i32::MIN, i32::MAX]).unwrap();
    assert_eq!((all.width, skip), (4, 0));
}

#[test]
fn split_floors_keep_complementary_halves() {
    let image = Image {
        width: 127,
        height: 64,
        rgba: [9, 9, 9, 255].repeat(127 * 64),
        depth: None,
    };
    for rotation in 0..4 {
        for segments in [lot::DESCENDING, lot::ASCENDING] {
            let c = camera(rotation);
            let a = split_half(&c, &image, segments, 0);
            let b = split_half(&c, &image, segments, 1);
            let opaque = |i: &Image| {
                (0..i.rgba.len() / 4)
                    .filter(|&n| i.rgba[n * 4 + 3] != 0)
                    .count()
            };
            assert_eq!(opaque(&a) + opaque(&b), 127 * 64);
            assert!(opaque(&a) > 127 * 16 && opaque(&b) > 127 * 16);
        }
    }
}

#[test]
fn a_split_floor_is_cut_straight_along_the_corners_row_or_half_a_tile_in() {
    // As wide as the game's near floor sprites, a pixel short of the
    // tile.
    let image = Image {
        width: 127,
        height: 64,
        rgba: [9, 9, 9, 255].repeat(127 * 64),
        depth: None,
    };
    let shows = |i: &Image, [x, y]: [usize; 2]| i.rgba[(y * i.width + x) * 4 + 3] != 0;
    for rotation in 0..4 {
        let c = camera(rotation);
        for segments in [lot::DESCENDING, lot::ASCENDING] {
            let halves = [0, 1].map(|h| split_half(&c, &image, segments, h));
            // Which half holds the corner it is named for, from a point
            // well inside it: (4, 4) or (4, 12) of the lot tile.
            let inside = if segments & lot::DESCENDING != 0 {
                [4, 4]
            } else {
                [4, 12]
            };
            let view = match rotation {
                1 => [16 - inside[1], inside[0]],
                2 => [16 - inside[0], 16 - inside[1]],
                3 => [inside[1], 16 - inside[0]],
                _ => inside,
            };
            // View sixteenths to pixels: a tile 128 wide and 64 tall
            // placed half a tile left of its top corner.
            let px = [64 + (view[0] - view[1]) * 4, (view[0] + view[1]) * 2];
            let px = px.map(|n| n as usize);
            assert!(
                shows(&halves[0], px),
                "rotation {rotation} segments {segments}"
            );
            assert!(
                !shows(&halves[1], px),
                "rotation {rotation} segments {segments}"
            );
            let level = (segments == lot::DESCENDING) == (rotation % 2 == 0);
            // The upper (or left) half holds the top (or left) corner.
            let corner = if level { [64, 0] } else { [0, 32] };
            let (upper, lower) = if shows(&halves[0], corner) {
                (&halves[0], &halves[1])
            } else {
                (&halves[1], &halves[0])
            };
            for n in 0..127 {
                if level {
                    // The corners' row is wholly the lower half's.
                    assert!(!shows(upper, [n, 32]) && shows(lower, [n, 32]));
                    assert!(shows(upper, [n, 31]) && !shows(lower, [n, 31]));
                } else if n < 64 {
                    // Column 64, half a tile in, is wholly the right
                    // half's; the sprite's middle column 63 the left's.
                    assert!(!shows(upper, [64, n]) && shows(lower, [64, n]));
                    assert!(shows(upper, [63, n]) && !shows(lower, [63, n]));
                }
            }
        }
    }
}

#[test]
fn background_follows_time_of_day_and_house_99() {
    assert_eq!(background(0, 5), BACKGROUND);
    assert_eq!(background(0, 5), [115, 113, 115]);
    assert_eq!(background(1, 5), [66, 65, 66]);
    assert_eq!(background(2, 5), [24, 24, 24]);
    assert_eq!(background(3, 5), [66, 65, 66]);
    // Any time of day outside 0..=3 keeps the fallback 0x0000ff.
    assert_eq!(background(-1, 5), [0, 0, 255]);
    assert_eq!(background(4, 5), [0, 0, 255]);
    // House 99 overrides every time of day with 0x14148c (5-6-5: 2, 5, 17).
    for time_of_day in [-1, 0, 1, 2, 3, 4] {
        assert_eq!(background(time_of_day, 99), [16, 20, 140], "{time_of_day}");
    }
}

#[test]
fn road_dashes_swap_only_on_level_1_at_odd_parity_from_saved_rotation() {
    for stored in 0..4u8 {
        for camera in 0..4u8 {
            let odd = (camera ^ stored) & 1 != 0;
            // Level 1 swaps 10 <-> 11 when parity differs from stored.
            assert_eq!(
                floor_for_rotation(10, 1, camera, stored),
                if odd { 11 } else { 10 },
                "stored={stored} camera={camera}"
            );
            assert_eq!(
                floor_for_rotation(11, 1, camera, stored),
                if odd { 10 } else { 11 },
                "stored={stored} camera={camera}"
            );
            // Level 2 never swaps (0x4a8080 reads [lot + 0x24] only).
            assert_eq!(floor_for_rotation(10, 2, camera, stored), 10);
            assert_eq!(floor_for_rotation(11, 2, camera, stored), 11);
            // Other floor IDs never swap.
            for other in [0u16, 1, 9, 12, lot::SPLIT_FLOOR, 256] {
                assert_eq!(floor_for_rotation(other, 1, camera, stored), other);
                assert_eq!(floor_for_rotation(other, 2, camera, stored), other);
            }
        }
    }
}

#[test]
fn floor_shadows_project_tile_center_at_rounded_altitude() {
    let mut lot = flat_lot(0);
    // Sloped tile (10, 12) has corners (0,1)=0, (0,0)=0, (1,0)=0, (1,1)=1;
    // center altitude is 0.5, which 0x4b97ea rounds up to 1 terrain step.
    lot.heights[Lot::cell(10, 12)] = [0, 0, 0, 1];
    let flat = flat_lot(0);
    for zoom in Zoom::ALL {
        let floor_w = (zoom.tile_width() - 1) as usize;
        for rotation in 0..4 {
            let cam = Camera {
                zoom,
                rotation,
                ..camera(rotation)
            };
            let depth = Depth::new(&cam);
            let view = cam.rotate_tile([10, 12]);
            for level in [1, 2] {
                let flat_at = shadow_origin(&cam, &flat, [10, 12], level, floor_w);
                let sloped_at = shadow_origin(&cam, &lot, [10, 12], level, floor_w);
                // On a flat tile, shadow_origin matches the top corner minus
                // half floor_w identically across all zooms, rotations, and levels.
                let top_p = cam.project(view, level, 0);
                assert_eq!(flat_at, [top_p[0] - floor_w as i32 / 2, top_p[1]]);
                // On the sloped tile, the shadow lifts by 1 terrain step
                // (2 << zoom pixels) with x unchanged.
                assert_eq!(sloped_at[0], flat_at[0]);
                assert_eq!(flat_at[1] - sloped_at[1], 2 << zoom.level());
                // Depth anchors from the top corner with level offset and
                // rebases from the mask's own first row (0x4ae93e..0x4ae9ab).
                let (base_d, first_row) = depth.floor_base(view, 0, level, sloped_at[1]);
                assert_eq!(
                    depth
                        .floor_row(base_d, first_row, sloped_at[1])
                        .saturating_sub(65),
                    depth.shadow(view, 0, level, sloped_at[1], sloped_at[1]),
                );
            }
            // Level 2 lifts by one storey height and shifts depth nearer by LEVEL_DEPTH.
            let l1 = shadow_origin(&cam, &flat, [10, 12], 1, floor_w);
            let l2 = shadow_origin(&cam, &flat, [10, 12], 2, floor_w);
            assert_eq!(l2[0], l1[0]);
            assert!(l2[1] < l1[1]);
            let (b1, f1) = depth.floor_base(view, 0, 1, l1[1]);
            let (b2, f2) = depth.floor_base(view, 0, 2, l2[1]);
            assert_eq!(
                depth.floor_row(b2, f2, l2[1]) - depth.floor_row(b1, f1, l1[1]),
                -967
            );
        }
    }
}
#[test]
fn the_ground_is_left_out_only_under_floors_ringed_by_floored_water() {
    let mut lot = flat_lot(0);
    let at = |x: usize, y: usize| Lot::cell(x, y);
    assert!(ground_shows(&lot, [5, 5]));
    for [x, y] in [[5, 5], [4, 5], [6, 5], [5, 4], [5, 6]] {
        lot.levels[0].floors[at(x, y)] = 1;
    }
    // Floored all round, but no water: the ground shows.
    assert!(ground_shows(&lot, [5, 5]));
    for [x, y] in [[4, 5], [6, 5], [5, 4], [5, 6]] {
        lot.water[at(x, y)] = 0;
    }
    assert!(!ground_shows(&lot, [5, 5]));
    // One neighbour without water, or without a floor, shows it.
    lot.water[at(5, 6)] = 0xff;
    assert!(ground_shows(&lot, [5, 5]));
    lot.water[at(5, 6)] = 0;
    lot.levels[0].floors[at(4, 5)] = 0;
    assert!(ground_shows(&lot, [5, 5]));
    // The tile's own floor counts too.
    lot.levels[0].floors[at(4, 5)] = 1;
    lot.levels[0].floors[at(5, 5)] = 0;
    assert!(ground_shows(&lot, [5, 5]));
}
#[test]
fn rotate_cardinal_mask_cycles_low_nibble_and_preserves_deck_bit() {
    // 0x4614d6 right-rotates bits 0..3 (N=1 -> E=8 -> S=4 -> W=2 -> N=1)
    // and leaves the high nibble (including 0x10 pool deck) untouched.
    assert_eq!(rotate_cardinal_mask(1, 0), 1);
    assert_eq!(rotate_cardinal_mask(1, 1), 8);
    assert_eq!(rotate_cardinal_mask(1, 2), 4);
    assert_eq!(rotate_cardinal_mask(1, 3), 2);
    assert_eq!(rotate_cardinal_mask(0x0f, 1), 0x0f);
    assert_eq!(rotate_cardinal_mask(0x00, 3), 0x00);
    for rot in 0..4 {
        assert_eq!(rotate_cardinal_mask(0x10, rot), 0x10);
    }
}

#[test]
fn pool_inner_corners_detects_l_shaped_inside_corners_and_rotates() {
    let mut lot = flat_lot(0);
    // Build an L-shaped pool:
    // (10,10)=pool  (11,10)=pool
    // (10,11)=pool  (11,11)=empty  <-- inner corner on tile (10,10) facing (+x,+y)
    let pool_coords = [(10usize, 10usize), (11, 10), (10, 11)];
    let is_pool = |x: usize, y: usize| pool_coords.contains(&(x, y));
    for &(x, y) in &pool_coords {
        let mut m = 0u8;
        if is_pool(x, y - 1) {
            m |= 1;
        }
        if is_pool(x - 1, y) {
            m |= 2;
        }
        if is_pool(x, y + 1) {
            m |= 4;
        }
        if is_pool(x + 1, y) {
            m |= 8;
        }
        lot.pool[Lot::cell(x, y)] = m;
    }
    // Tile (10,10) has S(4) and E(8) neighbors, whose shared corner (11,11) is dry ->
    // rule 4 emits bit 4 (index 2) at rotation 0, cycling 4 -> 2 -> 1 -> 8.
    assert_eq!(pool_inner_corners(&lot, 10, 10, 0), 4);
    assert_eq!(pool_inner_corners(&lot, 10, 10, 1), 2);
    assert_eq!(pool_inner_corners(&lot, 10, 10, 2), 1);
    assert_eq!(pool_inner_corners(&lot, 10, 10, 3), 8);
    // The two outer arms have no inner corners.
    assert_eq!(pool_inner_corners(&lot, 11, 10, 0), 0);
    assert_eq!(pool_inner_corners(&lot, 10, 11, 0), 0);

    // Lot::exact_eq detects edits to pool and water arrays (invalidating LotCache).
    let base = flat_lot(0);
    assert!(!base.exact_eq(&lot));
    let mut pond = flat_lot(0);
    pond.water[Lot::cell(12, 12)] = 0;
    assert!(!base.exact_eq(&pond));
}
#[test]
fn floors_interleave_grass_and_floor_back_to_front_per_tile() {
    // Native `0x4ad4bd` -> `0x4aee4c` draws terrain grass and floors
    // tile-by-tile in view back-to-front diagonal order (`vx + vy`
    // ascending): a floor tile behind an unfloored grass tile receives
    // unconditional grass blades from the nearer tile on their seam,
    // while a floor tile in front covers grass from the tile behind it.
    let mut lot = flat_lot(0);
    let rear_tile = [5usize, 5usize];
    let front_grass = [5usize, 6usize]; // vx+vy = 11 > 10 (in front of rear_tile)
    let front_floor = [5usize, 7usize]; // vx+vy = 12 > 11 (in front of front_grass)
    lot.levels[0].floors[Lot::cell(rear_tile[0], rear_tile[1])] = 77;
    lot.levels[0].floors[Lot::cell(front_floor[0], front_floor[1])] = 77;

    let mut assets = Assets::synthetic_for_tests();
    let floor_rgb = [240u8, 40, 240]; // distinct magenta so grass vs floor is unmistakable
    // Diamond-masked 128x64 floor sprite matching a real isometric tile
    // (`|dx|/64 + |dy|/32 <= 1`) so pixels inside `rear_tile`'s diamond
    // are strictly painted by `rear_tile` unless overwritten by blades
    // from the adjoining nearer tile `front_grass`.
    let mut diamond_rgba = vec![0u8; 128 * 64 * 4];
    let in_diamond = |x: usize, y: usize| -> bool {
        let dx = (x as i32 * 2 - 127).abs();
        let dy = (y as i32 * 2 - 63).abs();
        dx + dy * 2 <= 126
    };
    for y in 0..64 {
        for x in 0..128 {
            if in_diamond(x, y) {
                let off = (y * 128 + x) * 4;
                diamond_rgba[off..off + 4].copy_from_slice(&[
                    floor_rgb[0],
                    floor_rgb[1],
                    floor_rgb[2],
                    255,
                ]);
            }
        }
    }
    assets.insert_test_floor(
        77,
        Zoom::Near,
        crate::canvas::Image {
            width: 128,
            height: 64,
            rgba: diamond_rgba,
            depth: None,
        },
    );
    let base_cam = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::cutaway::Focus::default(),
    };
    let center = base_cam.project_fine(
        base_cam.rotate_fine([front_grass[0] as i32 * 16, front_grass[1] as i32 * 16]),
        1,
        0,
    );
    let camera = Camera {
        origin: [128 - center[0], 128 - center[1]],
        ..base_cam
    };
    let world = World::empty();
    let mut canvas = Canvas::new(256, 256, [0, 0, 0]);
    draw_lot_with_preview_and_options(
        &world,
        &lot,
        &mut assets,
        &camera,
        (256, 256),
        None,
        RenderOptions::default(),
        &mut canvas,
    );
    // The nearer floor (`front_floor`) must overwrite any grass drawn on
    // the earlier tile (`front_grass`): verify its interior pixel is magenta.
    let fp = camera.project_fine(
        camera.rotate_fine([front_floor[0] as i32 * 16, front_floor[1] as i32 * 16]),
        1,
        0,
    );
    let fx = fp[0] as usize;
    let fy = (fp[1] + 32) as usize;
    let px = canvas.color[fy * 256 + fx];
    let [r, g, b] = [
        ((px >> 16) & 0xff) as u8,
        ((px >> 8) & 0xff) as u8,
        (px & 0xff) as u8,
    ];
    assert!(
        r > 150 && b > 150 && g < 80,
        "nearer floor tile must cover grass from tiles behind it, got rgb=({r},{g},{b})"
    );
    // Compare pixels strictly inside `rear_tile`'s diamond against a control
    // render where `front_grass` is also floored: any pixel that switches from
    // magenta to green strictly inside `rear_tile`'s diamond comes directly
    // from unconditional grass blades on `front_grass` overlapping the seam.
    let mut control_lot = lot.clone();
    control_lot.levels[0].floors[Lot::cell(front_grass[0], front_grass[1])] = 77;
    let mut control = Canvas::new(256, 256, [0, 0, 0]);
    draw_lot_with_preview_and_options(
        &world,
        &control_lot,
        &mut assets,
        &camera,
        (256, 256),
        None,
        RenderOptions::default(),
        &mut control,
    );
    let rp = camera.project_fine(
        camera.rotate_fine([rear_tile[0] as i32 * 16, rear_tile[1] as i32 * 16]),
        1,
        0,
    );
    let mut blades_from_front_grass = 0usize;
    for dy in 0..64usize {
        for dx in 0..128usize {
            if !in_diamond(dx, dy) {
                continue;
            }
            let x = (rp[0] - 64 + dx as i32) as usize;
            let y = (rp[1] + dy as i32) as usize;
            let idx = y * 256 + x;
            let cc = control.color[idx];
            let cr0 = ((cc >> 16) & 0xff) as u8;
            let cg0 = ((cc >> 8) & 0xff) as u8;
            let cb0 = (cc & 0xff) as u8;
            let c = canvas.color[idx];
            let cr = ((c >> 16) & 0xff) as u8;
            let cg = ((c >> 8) & 0xff) as u8;
            let cb = (c & 0xff) as u8;
            if cr0 > 150 && cb0 > 150 && cg0 < 80 && cg > cr && cg > cb {
                blades_from_front_grass += 1;
            }
        }
    }
    assert!(
        blades_from_front_grass > 0,
        "unconditional grass blades on adjoining front_grass tile must overwrite rear_tile diamond seam pixels"
    );
}

#[test]
fn only_a_diagonal_wall_splits_a_tile_and_a_whole_split_floor_draws_nothing() {
    // `0x4af4a7` (segments byte 0) and `0x4afae4..0x4afaef` (no diagonal)
    // send a tile to the whole-tile path `0x4aff8d`, which looks its floor
    // up as is (`0x4c6383`): floor `SPLIT_FLOOR` there finds no sprite, so
    // the halves kept in the wall cell are never drawn. With a diagonal the
    // same cell draws both halves.
    let tile = [5usize, 5usize];
    let cell = Lot::cell(tile[0], tile[1]);
    let camera = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::cutaway::Focus::default(),
    };
    let p = camera.project_fine(camera.rotate_fine([5 * 16, 5 * 16]), 1, 0);
    let centered = Camera {
        origin: [96 - p[0], 96 - p[1]],
        ..camera
    };
    let at = centered.project_fine(centered.rotate_fine([5 * 16, 5 * 16]), 1, 0);
    let red = [248, 0, 0];
    let blue = [0, 0, 248];
    let render = |segments: u8, floor: u16| {
        let mut lot = flat_lot(0);
        lot.levels[0].floors[cell] = floor;
        lot.levels[0].walls[cell] = crate::lot::WallCell {
            segments,
            // The halves' floors: +8 (`styles[0]`) then +0x14 (`patterns[0]`).
            styles: [42, 0],
            patterns: [43, 0, 0, 0],
            ..Default::default()
        };
        let mut assets = Assets::synthetic_for_tests();
        for (id, [r, g, b]) in [(42, red), (43, blue)] {
            assets.insert_test_floor(
                id,
                Zoom::Near,
                crate::canvas::Image {
                    width: 128,
                    height: 64,
                    rgba: [r, g, b, 255].repeat(128 * 64),
                    depth: None,
                },
            );
        }
        let mut canvas = Canvas::new(192, 192, [0, 0, 0]);
        draw_lot_with_preview_and_options(
            &World::empty(),
            &lot,
            &mut assets,
            &centered,
            (192, 192),
            None,
            RenderOptions {
                lighting: false,
                ..RenderOptions::default()
            },
            &mut canvas,
        );
        let rgb = |row: i32| {
            let px = canvas.color[(at[1] + row) as usize * 192 + at[0] as usize];
            [(px >> 16) as u8, (px >> 8) as u8, px as u8]
        };
        [rgb(16), rgb(48)]
    };
    // Descending: half 0 (corner (0, 0), the top of the view) takes 42.
    assert_eq!(render(lot::DESCENDING, lot::SPLIT_FLOOR), [red, blue]);
    // No diagonal (a straight wall, or none): the split floor draws nothing.
    for segments in [0, lot::WEST, lot::NORTH | lot::WEST] {
        let [top, bottom] = render(segments, lot::SPLIT_FLOOR);
        for got in [top, bottom] {
            assert!(got != red && got != blue, "segments {segments}: {got:?}");
        }
    }
    // A plain floor on a tile without a diagonal draws whole.
    assert_eq!(render(lot::WEST, 43), [blue, blue]);
}

#[test]
fn an_ascending_wall_beside_another_segment_splits_only_at_rotation_0() {
    // The floor pass tests the view record (0x4af4d5 -> 0x467690), whose
    // turn (0x53bc11) walks the segment bits only up to 0x20
    // (0x53be39..0x53be4b). A cell with an ascending wall and a straight
    // one keeps its diagonal at rotation 0, which turns nothing, and loses
    // it at 1 to 3, where its floor 255 takes the whole-tile path
    // `0x4aff8d` and draws nothing. A lone ascending wall splits at every
    // rotation, and so does a descending one beside a straight one.
    let tile = [5usize, 5usize];
    let cell = Lot::cell(tile[0], tile[1]);
    let red = [248, 0, 0];
    let blue = [0, 0, 248];
    let render = |segments: u8, rotation: u8| {
        let camera = Camera {
            zoom: Zoom::Near,
            rotation,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: crate::cutaway::Focus::default(),
        };
        let p = camera.project_fine(camera.rotate_fine([5 * 16 + 8, 5 * 16 + 8]), 1, 0);
        let centered = Camera {
            origin: [96 - p[0], 96 - p[1]],
            ..camera
        };
        let mut lot = flat_lot(0);
        lot.levels[0].floors[cell] = lot::SPLIT_FLOOR;
        lot.levels[0].walls[cell] = crate::lot::WallCell {
            segments,
            styles: [42, 0],
            patterns: [43, 0, 0, 0],
            ..Default::default()
        };
        let mut assets = Assets::synthetic_for_tests();
        for (id, [r, g, b]) in [(42, red), (43, blue)] {
            assets.insert_test_floor(
                id,
                Zoom::Near,
                crate::canvas::Image {
                    width: 128,
                    height: 64,
                    rgba: [r, g, b, 255].repeat(128 * 64),
                    depth: None,
                },
            );
        }
        let mut canvas = Canvas::new(192, 192, [0, 0, 0]);
        draw_lot_with_preview_and_options(
            &World::empty(),
            &lot,
            &mut assets,
            &centered,
            (192, 192),
            None,
            RenderOptions {
                lighting: false,
                ..RenderOptions::default()
            },
            &mut canvas,
        );
        let count = |[r, g, b]: [u8; 3]| {
            let packed = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
            canvas
                .color
                .iter()
                .filter(|&&px| px & 0x00ff_ffff == packed)
                .count()
        };
        [count(red), count(blue)]
    };
    let split = |[r, b]: [usize; 2]| r > 0 && b > 0;
    let whole = |[r, b]: [usize; 2]| r == 0 && b == 0;
    for rotation in 0..4 {
        assert!(
            split(render(lot::ASCENDING, rotation)),
            "rotation {rotation}"
        );
        assert!(
            split(render(lot::DESCENDING | lot::EAST, rotation)),
            "rotation {rotation}"
        );
        for other in [lot::WEST, lot::EAST, lot::SOUTH | lot::NORTH] {
            let got = render(lot::ASCENDING | other, rotation);
            if rotation == 0 {
                assert!(split(got), "segments {other:#x}: {got:?}");
            } else {
                assert!(
                    whole(got),
                    "rotation {rotation} segments {other:#x}: {got:?}"
                );
            }
        }
    }
}

/// The blue preset's rim tiles take grass color 0 through the scene's
/// banded draw (0x49cf26): every pixel of a rim tile comes from the
/// blue's color 0, and an inner tile is drawn as on an ordinary lot.
#[test]
fn the_blue_presets_rim_draws_in_color_0_through_the_scene() {
    use crate::grass::{Ground, palette_of, widen};
    let mut lot = flat_lot(0);
    lot.grass.fill(100);
    let mut blue = lot.clone();
    blue.house = 99;
    let mut assets = Assets::synthetic_for_tests();
    let base = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::cutaway::Focus::default(),
    };
    let center = base.project_fine(base.rotate_fine([5 * 16, 16]), 1, 0);
    let camera = Camera {
        origin: [256 - center[0], 128 - center[1]],
        ..base
    };
    let world = World::empty();
    let mut render = |lot: &Lot| {
        let mut canvas = Canvas::new(512, 256, [0, 0, 0]);
        draw_lot_with_preview_and_options(
            &world,
            lot,
            &mut assets,
            &camera,
            (512, 256),
            None,
            RenderOptions::default(),
            &mut canvas,
        );
        canvas.color
    };
    let rimmed = render(&blue);
    let ordinary = render(&lot);
    let row = |color: usize| -> std::collections::BTreeSet<u32> {
        palette_of(Ground::Blue)[color]
            .iter()
            .flatten()
            .map(|&p| crate::canvas::pack_rgb(widen(p)))
            .collect()
    };
    // Grass 100 is color 28.
    let (color_0, color_28) = (row(0), row(28));
    // A pixel strictly inside a tile's diamond: tile (5, 1) is on the rim,
    // (5, 2) is not.
    let inside = |tile: [i32; 2]| {
        let p = camera.project_fine(camera.rotate_fine([tile[0] * 16, tile[1] * 16]), 1, 0);
        (p[1] + 32) as usize * 512 + p[0] as usize
    };
    assert!(color_0.contains(&rimmed[inside([5, 1])]));
    assert!(!color_0.contains(&ordinary[inside([5, 1])]));
    assert!(color_28.contains(&rimmed[inside([5, 2])]));
    assert_ne!(rimmed, ordinary);
}
