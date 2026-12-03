//! Where sprites, trims, doors and objects are placed on screen.

use super::*;

#[test]
fn sprite_world_offsets_move_depth_with_the_object_and_camera() {
    let position = [100.0, 200.0];
    let base = 2.0;
    let lot = flat_lot(2);
    let d = Depth::new(&camera(0));
    let at = |c: u8, fine, height| place(&d, &camera(c), camera(c).rotate_fine(fine), 1, height);
    let part = |c: u8, facing, object: [f32; 3]| {
        let fine = part_fine(position, facing, object);
        let total_z = base + sprite_offset(object)[2];
        place_moved(&d, &camera(c), &lot, fine, 1, total_z).1
    };
    assert_eq!(part(0, 0, [0.0; 3]), at(0, [100, 200], base));
    // One height unit up is one terrain step, and nearer.
    assert_eq!(part(0, 0, [0.0, 0.0, 1.0]), at(0, [100, 200], base + 1.0));
    assert!(part(0, 0, [0.0, 0.0, 1.0]).depth < part(0, 0, [0.0; 3]).depth);
    // Sixteen units along x is one tile, at facing 0; at facing 2 (a
    // quarter turn) x becomes y.
    assert_eq!(part(0, 0, [16.0, 0.0, 0.0]), at(0, [116, 200], base));
    assert_eq!(part(0, 2, [16.0, 0.0, 0.0]), at(0, [100, 216], base));
    // The camera's rotation turns the moved point like any other.
    assert_eq!(part(1, 2, [16.0, 0.0, 0.0]), at(1, [100, 216], base));
    // An odd facing leaves the offset out (0x439109).
    assert_eq!(part(0, 1, [16.0, 0.0, 0.0]), at(0, [100, 200], base));
    // Nonsense in a file stays bounded.
    for bad in [f32::NAN, f32::INFINITY, f32::MAX, f32::MIN] {
        let _ = part_fine(position, i16::MIN, [bad, bad, bad]);
        let _ = part(3, i16::MIN, [bad, bad, bad]);
        let _ = sprite_rise([bad, bad, bad], Zoom::Near);
    }
}

#[test]
fn sloped_objects_round_base_altitude_and_interpolate_moved_sprites() {
    let mut lot = flat_lot(0);
    // Tile (10, 12) has corners (0,1)=0, (0,0)=0, (1,0)=0, (1,1)=1.
    // At its center (8, 8), 0x478dfe returns 0.5 (halfway between (0,0)
    // and (1,1)), whereas the four-corner mean is 0.25.
    lot.heights[Lot::cell(10, 12)] = [0, 0, 0, 1];
    let center = [10 * 16 + 8, 12 * 16 + 8];
    assert_eq!(lot.altitude_at(center), 0.5);
    // Off-diagonal point checks (y & 15, x & 15) argument order:
    // tile (10, 13) has (0,1)=4, (0,0)=0, (1,0)=0, (1,1)=0.
    lot.heights[Lot::cell(10, 13)] = [4, 0, 0, 0];
    assert_eq!(lot.altitude_at([10 * 16 + 2, 13 * 16 + 8]), 1.5);
    assert_eq!(lot.altitude_at([10 * 16 + 8, 13 * 16 + 2]), 0.0);
    // Beyond active lot size (e.g. House 09 size 43, tile (1, 43)),
    // 0x478e2a–0x478e4e still samples the raw 64×64 altitude array, while
    // coordinates outside 0..64 return 0.0.
    lot.size = 43;
    lot.heights[Lot::cell(1, 43)] = [0, 0, 0, 2];
    assert_eq!(lot.altitude_at([16 + 8, 43 * 16 + 8]), 1.0);
    assert_eq!(lot.altitude_at([-1, 0]), 0.0);
    assert_eq!(lot.altitude_at([lot::FULL as i32 * 16, 0]), 0.0);
    lot.size = 52;

    // At far zoom, 0x4b97ea rounds altitude 0.5 up to 1 whole step,
    // lifting screen y by 1 << 2 = 4 px relative to flat ground.
    let cam = Camera {
        zoom: Zoom::Far,
        ..camera(0)
    };
    let depth = Depth::new(&cam);
    let flat = flat_lot(0);
    let (sloped_screen, _) = place_base(&depth, &cam, &lot, center, 1, 0.5);
    let (flat_screen, _) = place_base(&depth, &cam, &flat, center, 1, 0.0);
    assert_eq!(sloped_screen[0], flat_screen[0]);
    assert_eq!(flat_screen[1] - sloped_screen[1], 4);

    // Moved sprite (0x4b9991 + 0x4a9dc7) on the sloped tile's center
    // lifts by 0x4a9dc7's integer triangle slope (2 px at far zoom for
    // h1=0, h3=1 at sx=sy=8: ((0 - 1 + 4) << 2) * 8 / 16 = 6 vs 8 flat).
    let (moved_screen, _) = place_moved(&depth, &cam, &lot, center, 1, 0.5);
    assert_eq!(moved_screen[0], flat_screen[0]);
    assert_eq!(flat_screen[1] - moved_screen[1], 2);
    // Adding 1.0 of lift above ground_here raises screen y by 4 more px.
    let (lifted_screen, _) = place_moved(&depth, &cam, &lot, center, 1, 1.5);
    assert_eq!(moved_screen[1] - lifted_screen[1], 4);
}

#[test]
fn flat_trim_depth_offsets_match_binary_table() {
    assert_eq!(flat_trim_offset(true, true, 0x10, 1), 900);
    assert_eq!(flat_trim_offset(true, true, 0x10, 2), 900);
    assert_eq!(flat_trim_offset(true, true, 0x40, 1), 770);
    assert_eq!(flat_trim_offset(true, true, 0x40, 2), 700);
    // 0x40 overrides 0x10 when both diagonal bits are set (0x53c497).
    assert_eq!(flat_trim_offset(true, true, 0x50, 1), 770);
    assert_eq!(flat_trim_offset(true, true, 0x50, 2), 700);
    // Standing corner trims only apply -100 for bit 0x40 on level 2.
    assert_eq!(flat_trim_offset(false, true, 0x40, 2), -100);
    assert_eq!(flat_trim_offset(false, true, 0x40, 1), 0);
    assert_eq!(flat_trim_offset(false, true, 0x10, 2), 0);
    // Non-record wall-run trims (standing or cut diagonal) always pass 0.
    assert_eq!(flat_trim_offset(false, false, 0x40, 2), 0);
    assert_eq!(flat_trim_offset(true, false, 0x50, 1), 0);
    assert_eq!(flat_trim_offset(true, false, 0x50, 2), 0);
    assert_eq!(flat_trim_offset(true, false, 0x10, 1), 0);
}

#[test]
fn diagonal_cut_trim_lift_matches_corner_and_run_tables() {
    // Corner record with lone 0x10 lifts [0, 2, 5] (0x53c47a–0x53c496).
    assert_eq!(Zoom::ALL.map(|z| trim_lift(true, true, 0x10, z)), [0, 2, 5]);
    assert_eq!(Zoom::ALL.map(|z| trim_lift(true, true, 0x50, z)), [0, 0, 0]);
    // Non-record cut run along view (1, 1) (bits 0x50 / 0x10 / 0x40) lifts
    // 2 >> (3 - zoom) = [0, 1, 2] before 0x4c8b1f (0x53e300–0x53e313).
    for bits in [0x50, 0x10, 0x40] {
        assert_eq!(
            Zoom::ALL.map(|z| trim_lift(true, false, bits, z)),
            [0, 1, 2]
        );
        assert_eq!(
            Zoom::ALL.map(|z| trim_lift(false, false, bits, z)),
            [0, 0, 0]
        );
    }
    // Runs along view (1, -1) (0xa0) or straight edges (0x05) get no lift.
    assert_eq!(
        Zoom::ALL.map(|z| trim_lift(true, false, 0xa0, z)),
        [0, 0, 0]
    );
    assert_eq!(
        Zoom::ALL.map(|z| trim_lift(true, false, 0x05, z)),
        [0, 0, 0]
    );
}

#[test]
fn grass_clips_to_active_house_viewport_height() {
    let lot = flat_lot(0);
    // Place a flat near-zoom tile (10, 10) so its columns cross row 500
    // with an odd unclipped end (row 505): clipping to an 800×500 house
    // viewport flips dither parity above row 500 and draws no grass or
    // blades in rows >= 500.
    let cam = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [400, -199],
        walls: Walls::Up,
        focus: crate::cutaway::Focus::default(),
    };
    let grass = Grass::new(&lot, &cam);
    let depth = Depth::new(&cam);
    let bg = background(0, 0);
    let mut full = Canvas::new(800, 600, bg);
    draw_grass_tile(&lot, &grass, &depth, &cam, [10, 10], 600, &mut full);
    let mut strip = Canvas::new(800, 600, bg);
    draw_grass_tile(&lot, &grass, &depth, &cam, [10, 10], 500, &mut strip);
    // Columns crossing row 500 clip to 500 (even) instead of 505 (odd),
    // changing pixels just above row 500, and draw no grass at row >= 500.
    let diff_above = (470..500)
        .flat_map(|y| (336..464).map(move |x| (x, y)))
        .any(|(x, y)| full.color[y * 800 + x] != strip.color[y * 800 + x]);
    assert!(
        diff_above,
        "viewport clip at 500 should change grass dither parity above 500"
    );
    assert!(
        (500..600)
            .flat_map(|y| (0..800).map(move |x| (x, y)))
            .all(|(x, y)| strip.color[y * 800 + x] == crate::canvas::pack_rgb(bg)),
        "viewport clip at 500 should draw no grass or blades in rows 500..600"
    );
}

/// A tile the build tools flag draws from its highlight palette and
/// grows no blades (0x49dad8, 0x49d8fb); its neighbors draw as before.
#[test]
fn a_flagged_grass_tile_draws_in_its_highlight_color() {
    use crate::grass::{Ground, TerrainFlags, highlight_palette_of, widen};
    let mut lot = flat_lot(0);
    lot.grass.fill(100);
    let cam = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [400, -199],
        walls: Walls::Up,
        focus: crate::cutaway::Focus::default(),
    };
    let mut flags = TerrainFlags::new();
    flags.set(cam.rotate_tile([10, 10]), 2);
    let flagged = Grass::with_flags(&lot, &cam, TerrainDetail::High, &flags);
    let plain = Grass::new(&lot, &cam);
    let depth = Depth::new(&cam);
    let bg = background(0, 0);
    let draw = |grass: &Grass, tile| {
        let mut canvas = Canvas::new(800, 600, bg);
        draw_grass_tile(&lot, grass, &depth, &cam, tile, 600, &mut canvas);
        canvas.color
    };
    let red: std::collections::BTreeSet<u32> = highlight_palette_of(Ground::Grass)[1]
        .iter()
        .flatten()
        .map(|&p| crate::canvas::pack_rgb(widen(p)))
        .collect();
    let back = crate::canvas::pack_rgb(bg);
    let drawn = |pixels: &[u32]| {
        pixels
            .iter()
            .copied()
            .filter(|&c| c != back)
            .collect::<Vec<_>>()
    };
    let highlighted = drawn(&draw(&flagged, [10, 10]));
    assert!(!highlighted.is_empty());
    assert!(highlighted.iter().all(|c| red.contains(c)));
    let ordinary = drawn(&draw(&plain, [10, 10]));
    assert!(ordinary.iter().all(|c| !red.contains(c)));
    // Without blades the flagged tile covers fewer pixels.
    assert!(highlighted.len() < ordinary.len());
    assert_eq!(draw(&flagged, [11, 10]), draw(&plain, [11, 10]));
}

/// A dining chair scooted in to the table draws its graphic 5, whose
/// sprite sits 4 units back along the chair's own y. The original
/// moves the drawn sprite by that, not only its depth (0x437b7e).
#[test]
fn a_sprite_offset_moves_the_fine_position_it_is_drawn_at() {
    let position = [100.0, 200.0];
    let scooted = [0.0, -4.0, 0.0];
    assert_eq!(part_fine(position, 0, scooted), [100, 196]);
    // Each two steps of facing turn (x, y) to (-y, x).
    assert_eq!(part_fine(position, 2, scooted), [104, 200]);
    assert_eq!(part_fine(position, 4, scooted), [100, 204]);
    assert_eq!(part_fine(position, 6, scooted), [96, 200]);
    assert_eq!(part_fine(position, 3, scooted), [100, 200]);
    // Rounded by adding a half and dropping the fraction.
    assert_eq!(part_fine(position, 0, [0.0, -0.8, 0.0]), [100, 199]);
    assert_eq!(part_fine(position, 0, [0.0, -2.4, 0.0]), [100, 198]);
    assert_eq!(part_fine(position, 0, [0.5, 0.0, 0.0]), [101, 200]);
    // A held object's slot offset is added exactly, then rounded with
    // the sprite's: 100.4 + 0.4 is 101, where rounding each first
    // would give 100.
    assert_eq!(part_fine([100.4, 200.0], 0, [0.4, 0.0, 0.0]), [101, 200]);
    // Rounding drops the fraction towards zero, as the original does.
    assert_eq!(part_fine([-1.0, 0.0], 0, [0.0, 0.0, 1.0]), [0, 0]);
    // It moves where the sprite is drawn on the screen: a quarter tile
    // back along y is 16 pixels right and 8 up at the near zoom.
    let camera = camera(0);
    let screen = |object| part_screen(&camera, position, 0, object, 1, 0);
    let [moved, still] = [screen(scooted), screen([0.0; 3])];
    assert_eq!([moved[0] - still[0], moved[1] - still[1]], [16, -8]);
    assert_eq!(
        still,
        camera.project_fine(camera.rotate_fine([100, 200]), 1, 0)
    );
}

#[test]
fn a_cut_trim_is_anchored_at_the_middle_of_the_tile_below_its_corner() {
    let camera = camera(1);
    let depth = Depth::new(&camera);
    // Lot tile (20, 53), which view tile (10, 20) is at this rotation,
    // has corners (0, 1), (0, 0), (1, 0) and (1, 1) at 10, 2, 6 and 5
    // steps; any other tile is flat.
    let heights = |tile: [i32; 2]| {
        if tile == [20, 53] {
            [10, 2, 6, 5]
        } else {
            [0; 4]
        }
    };
    let view = [10, 20];
    assert_eq!(camera.unrotate_tile(view), [20, 53]);
    // Its middle, fine view position (168, 328), is halfway between
    // corners (0, 0) and (1, 1): 3.5 steps, not the corners' mean.
    let anchor = trim_anchor(&depth, &camera, view, 1, heights);
    assert_eq!(anchor, place(&depth, &camera, [168, 328], 1, 3.5));
    assert_ne!(anchor, place(&depth, &camera, [168, 328], 1, 5.75));
}

#[test]
fn a_sprite_rises_by_its_height_at_each_zoom() {
    // 2 << zoom pixels per height unit, rounded half up toward zero.
    assert_eq!(sprite_rise([0.0, 0.0, 0.25], Zoom::Near), 4);
    assert_eq!(sprite_rise([0.0, 0.0, 0.25], Zoom::Medium), 2);
    assert_eq!(sprite_rise([0.0, 0.0, 0.25], Zoom::Far), 1);
    assert_eq!(sprite_rise([0.0, 0.0, 0.4082483], Zoom::Near), 7);
    assert_eq!(sprite_rise([5.0, -3.0, 0.0], Zoom::Near), 0);
    // __ftol truncates after adding a half: -0.25 at the near zoom is
    // -4 + 0.5 = -3.5, which truncates to -3.
    assert_eq!(sprite_rise([0.0, 0.0, -0.25], Zoom::Near), -3);
}

#[test]
fn dynamic_sprites_hide_only_when_their_word_is_zero() {
    assert!(sprite_visible(10, 20, &[0, 0]));
    assert!(!sprite_visible(20, 20, &[0, 1]));
    assert!(sprite_visible(21, 20, &[0, 1]));
    assert!(sprite_visible(22, 20, &[0, 1]));
    assert!(sprite_visible(20, 20, &[]));
}

#[test]
fn doors_stand_in_the_wall_their_placement_names() {
    let at = [5 * 16 + 8, 7 * 16 + 8, 1];
    let mut data = vec![0; 14];
    data[13] = 1;
    assert_eq!(object_edge(at, &data), Some([[5, 7], [6, 7]]));
    data[1] = 2;
    assert_eq!(object_edge(at, &data), Some([[6, 7], [6, 8]]));
    data[13] = 4;
    data[1] = 0;
    assert_eq!(object_edge(at, &data), Some([[5, 8], [6, 8]]));
    data[13] = 0;
    assert_eq!(object_edge(at, &data), None);
}
#[test]
fn object_screen_includes_object_column_across_rotations_and_zooms() {
    let lot = flat_lot(0);
    let pos = [20 * 16 + 7, 15 * 16 + 11, 0];
    for zoom in [Zoom::Far, Zoom::Medium, Zoom::Near] {
        for rotation in 0..4u8 {
            let camera = Camera {
                zoom,
                rotation,
                level: 1,
                origin: [120, -45],
                walls: Walls::Up,
                focus: crate::Focus::default(),
            };
            let base = project_fine_terrain(
                &camera,
                &lot,
                camera.rotate_fine([pos[0], pos[1]]),
                pos[2],
                Some(0),
            );
            assert_eq!(
                object_screen(&camera, &lot, pos),
                [base[0] + OBJECT_COLUMN, base[1]],
                "zoom={zoom:?} rotation={rotation}"
            );
        }
    }
}
