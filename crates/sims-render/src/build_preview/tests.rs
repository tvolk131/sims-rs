//! Tests for the terrain, water and roof previews.

use super::lot_geometry::rotate_corner;
use super::roof::strip_bmp_ext;
use super::*;
use crate::camera::{Walls, Zoom};
use crate::canvas::EMPTY_DEPTH;
use crate::cutaway::Focus;
use sims_formats::lot::Array;

fn test_world(size: i16) -> World {
    let mut world = World::empty();
    world.size = size;
    let full = lot::FULL * lot::FULL;
    for (id, stride) in [(0, 4), (1, 1), (2, 8), (101, 1), (102, 8)] {
        world.arrays.insert(
            id,
            Array {
                width: lot::FULL,
                height: lot::FULL,
                stride,
                encoding: 0,
                data: vec![0; full * stride],
            },
        );
    }
    world
}

fn camera_for(lot: &Lot, zoom: Zoom, rotation: u8) -> Camera {
    let mut c = Camera {
        zoom,
        rotation,
        level: 2,
        origin: [0, 0],
        walls: Walls::Up,
        focus: Focus::default(),
    };
    c.center_on(lot.built_center(), [160, 140]);
    c
}

#[test]
fn roof_pitch_presets_match_sims_exe_cwinroofpanel_values() {
    assert_eq!(RoofPitch::Flat.slope(), 0.0);
    assert_eq!(RoofPitch::Shallow.slope(), 0.4);
    assert_eq!(RoofPitch::Medium.slope(), 0.6);
    assert_eq!(RoofPitch::Steep.slope(), 1.0);
    assert_eq!(RoofPitch::from_slope(0.0), RoofPitch::Flat);
    assert_eq!(RoofPitch::from_slope(0.05), RoofPitch::Flat);
    assert_eq!(RoofPitch::from_slope(0.4), RoofPitch::Shallow);
    assert_eq!(RoofPitch::from_slope(0.6), RoofPitch::Medium);
    assert_eq!(RoofPitch::from_slope(1.0), RoofPitch::Steep);
    assert_eq!(RoofPitch::clamp_slope(-1.0), 0.0);
    assert_eq!(RoofPitch::clamp_slope(5.0), MAX_ROOF_SLOPE);
    assert_eq!(RoofPitch::clamp_slope(f32::NAN), 0.6);
}

#[test]
fn terrain_overlay_validates_and_draws_across_sloped_tiles_and_rotations() {
    let mut world = test_world(16);
    // Raise corner (6, 6) to height 2 across its 4 touching tiles.
    let mut lot = Lot::from_world(&world).unwrap();
    lot.heights[Lot::cell(5, 5)][3] = 2;
    lot.heights[Lot::cell(6, 5)][0] = 2;
    lot.heights[Lot::cell(5, 6)][2] = 2;
    lot.heights[Lot::cell(6, 6)][1] = 2;
    // Place a road floor on (8, 8) to verify blocked status.
    lot.levels[0].floors[Lot::cell(8, 8)] = 9;
    world.arrays.get_mut(&1).unwrap().data[Lot::cell(8, 8)] = 9;

    let valid_raise = validate_terrain_overlay(
        &lot,
        Some(&world),
        &TerrainOverlay {
            tool: TerrainTool::Raise,
            target: TerrainTarget::Vertex([6, 6]),
        },
    );
    assert!(valid_raise.valid);
    assert_eq!(valid_raise.cost, 1);
    assert_eq!(valid_raise.anchor_height, 2);
    assert_eq!(valid_raise.tiles.len(), 4);

    let blocked_level = validate_terrain_overlay(
        &lot,
        Some(&world),
        &TerrainOverlay {
            tool: TerrainTool::Level,
            target: TerrainTarget::Rect {
                start: [7, 7],
                end: [8, 8],
            },
        },
    );
    assert!(!blocked_level.valid);
    assert!(
        blocked_level
            .tiles
            .iter()
            .any(|t| t.tile == [8, 8] && t.status == TerrainTileStatus::BlockedByRoad)
    );

    for rot in 0..4u8 {
        let cam = camera_for(&lot, Zoom::Medium, rot);
        let mut canvas = Canvas::new(320, 280, [40, 80, 40]);
        let stats = draw_terrain_overlay(&lot, &cam, &valid_raise, &mut canvas);
        assert_eq!(stats.tiles_drawn, 4);
        assert_eq!(stats.blocked_tiles, 0);
        assert!(stats.pixels_written > 100, "rot {rot} should paint pixels");
    }
}

#[test]
fn pool_preview_detects_invalid_slopes_and_draws_coping_and_water() {
    let world = test_world(16);
    let mut lot = Lot::from_world(&world).unwrap();
    let cam = camera_for(&lot, Zoom::Medium, 0);

    let flat_plan = validate_water_overlay(
        &lot,
        Some(&world),
        &WaterOverlay {
            tool: WaterTool::Pool,
            action: WaterAction::Dig,
            start: [5, 5],
            end: [7, 6],
        },
    );
    assert!(flat_plan.valid);
    assert_eq!(flat_plan.tiles.len(), 6);
    assert_eq!(flat_plan.cost, 6 * 75);
    // 3x2 pool has a 5x4 bounding box -> 20 - 6 = 14 coping border tiles.
    assert_eq!(flat_plan.coping_tiles.len(), 14);

    let mut canvas = Canvas::new(320, 280, [40, 90, 40]);
    let stats = draw_water_overlay(&lot, &cam, &flat_plan, &mut canvas);
    assert_eq!(stats.tiles_drawn, 20);
    assert_eq!(stats.blocked_tiles, 0);
    assert!(stats.pixels_written > 400);

    // Introduce a slope on one tile -> pool must fail with InvalidSlope.
    lot.heights[Lot::cell(6, 5)][2] = 3;
    let sloped_plan = validate_water_overlay(
        &lot,
        Some(&world),
        &WaterOverlay {
            tool: WaterTool::Pool,
            action: WaterAction::Dig,
            start: [5, 5],
            end: [7, 6],
        },
    );
    assert!(!sloped_plan.valid);
    assert_eq!(sloped_plan.cost, 0);
    assert!(
        sloped_plan
            .tiles
            .iter()
            .any(|t| t.tile == [6, 5] && t.status == WaterTileStatus::InvalidSlope)
    );

    // Native Arry 9 / Arry 10 dry tiles store 0xFF (`>= 16`); wet tiles store `0..16`.
    let mut water_world = test_world(16);
    let mut pond_arr = vec![0xFFu8; lot::FULL * lot::FULL];
    pond_arr[Lot::cell(5, 5)] = 0; // isolated pond tile
    water_world.arrays.insert(
        WATER_ARRAY_ID,
        Array {
            width: lot::FULL,
            height: lot::FULL,
            stride: 1,
            encoding: 0,
            data: pond_arr,
        },
    );
    let flat_lot = Lot::from_world(&water_world).unwrap();
    let on_dry = validate_water_overlay(
        &flat_lot,
        Some(&water_world),
        &WaterOverlay {
            tool: WaterTool::Pool,
            action: WaterAction::Dig,
            start: [8, 8],
            end: [9, 9],
        },
    );
    assert!(on_dry.valid, "0xFF entries in Arry 10 are dry land");
    let on_pond = validate_water_overlay(
        &flat_lot,
        Some(&water_world),
        &WaterOverlay {
            tool: WaterTool::Pool,
            action: WaterAction::Dig,
            start: [5, 5],
            end: [6, 6],
        },
    );
    assert!(!on_pond.valid);
    assert!(
        on_pond
            .tiles
            .iter()
            .any(|t| t.tile == [5, 5] && t.status == WaterTileStatus::BlockedByWater)
    );
}

#[test]
fn water_overlay_respects_foreground_depth_occlusion() {
    let world = test_world(16);
    let lot = Lot::from_world(&world).unwrap();
    let cam = camera_for(&lot, Zoom::Near, 0);
    let plan = validate_water_overlay(
        &lot,
        Some(&world),
        &WaterOverlay {
            tool: WaterTool::Pond,
            action: WaterAction::Dig,
            start: [7, 7],
            end: [8, 8],
        },
    );
    assert!(plan.valid);
    assert_eq!(plan.cost, 4 * 15);

    // Pre-fill entire depth buffer with a near foreground wall (depth 0).
    let mut occluded = Canvas::new(320, 280, [10, 10, 10]);
    occluded.depth.fill(0);
    let stats = draw_water_overlay(&lot, &cam, &plan, &mut occluded);
    assert_eq!(
        stats.pixels_written, 0,
        "foreground wall at depth 0 must occlude overlay"
    );
    assert!(occluded.color.iter().all(|&c| c == pack_rgb([10, 10, 10])));
}

#[test]
fn roof_preview_renders_all_styles_and_pitches_with_depth_writes() {
    let world = test_world(16);
    let mut lot = Lot::from_world(&world).unwrap();
    let mut rooms = vec![0i16; lot::FULL * lot::FULL];
    for x in 5..=9 {
        for y in 5..=8 {
            rooms[Lot::cell(x, y)] = 1;
        }
    }
    lot.outdoor_rooms.insert(0);
    lot.levels[0].rooms = Some(rooms);

    let [l1, l2] = detect_roof_footprints(&lot);
    assert_eq!(l1.len(), 20);
    assert!(l2.is_empty());

    let pattern = RoofPattern::solid("test_slate", [140, 110, 96]);
    let mut cam = camera_for(&lot, Zoom::Far, 0);
    cam.center_on([7 * 16 + 8, 7 * 16], [160, 210]);

    let mut steep_canvas = Canvas::new(320, 280, [115, 113, 115]);
    let mut flat_canvas = Canvas::new(320, 280, [115, 113, 115]);

    for style in RoofStyle::ALL {
        for pitch in RoofPitch::ALL {
            let mut canvas = Canvas::new(320, 280, [115, 113, 115]);
            let cfg = RoofPreviewConfig {
                style,
                pitch,
                ..RoofPreviewConfig::default()
            };
            let stats = draw_roof_preview(&lot, &cam, &pattern, &cfg, &mut canvas);
            assert_eq!(stats.footprint_tiles, 20);
            assert!(stats.triangles_drawn > 0);
            assert!(stats.pixels_written > 200, "{style:?} {pitch:?}");
            assert!(
                canvas.depth.iter().any(|&d| d < EMPTY_DEPTH),
                "roof should write 16-bit depth"
            );
            if style == RoofStyle::Hip && pitch == RoofPitch::Steep {
                steep_canvas = canvas;
            } else if style == RoofStyle::Hip && pitch == RoofPitch::Flat {
                flat_canvas = canvas;
            }
        }
    }
    // Steep roof must rise visibly higher on screen than a flat roof.
    let top_row = |c: &Canvas| {
        (0..c.height)
            .find(|&y| (0..c.width).any(|x| c.depth[y * c.width + x] < EMPTY_DEPTH))
            .unwrap()
    };
    assert!(
        top_row(&steep_canvas) < top_row(&flat_canvas),
        "steep roof peak ({}) should project higher on screen than flat roof ({})",
        top_row(&steep_canvas),
        top_row(&flat_canvas)
    );
}

#[test]
fn strip_bmp_ext_and_sample_rgb_handle_utf8_and_non_finite_safely() {
    assert_eq!(strip_bmp_ext("r1_.BMP"), "r1_");
    assert_eq!(strip_bmp_ext("café.bmp"), "café");
    assert_eq!(strip_bmp_ext("é.bp"), "é.bp");
    assert_eq!(strip_bmp_ext("🔥🔥"), "🔥🔥");

    let p = RoofPattern::solid("test", [100, 120, 140]);
    assert_eq!(p.sample_rgb(f32::NAN, 0.5), [128, 128, 128]);
    assert_eq!(p.sample_rgb(0.5, f32::INFINITY), [128, 128, 128]);
    assert_eq!(p.sample_rgb(-0.25, 1.75), [100, 120, 140]);

    // Oversized manual pattern must never overflow byte indexing.
    let huge = RoofPattern {
        name: "huge".into(),
        file_name: "huge.bmp".into(),
        width: u32::MAX,
        height: u32::MAX,
        rgba: vec![255; 16],
    };
    assert_eq!(huge.sample_rgb(0.99, 0.99), [128, 128, 128]);
}

#[test]
fn sol_r1_parity_pond_flatness_pool_edge_billing_height_cap_sloped_grass_and_roofs() {
    // 1. Pond rejects sloped tiles `[0, 0, 0, 1]` matching `0x49838e`..`0x4984cf`.
    let world = test_world(16);
    let mut lot = Lot::from_world(&world).unwrap();
    lot.heights[Lot::cell(5, 5)] = [0, 0, 0, 1];
    let pond_sloped = validate_water_overlay(
        &lot,
        Some(&world),
        &WaterOverlay {
            tool: WaterTool::Pond,
            action: WaterAction::Dig,
            start: [5, 5],
            end: [5, 5],
        },
    );
    assert!(!pond_sloped.valid);
    assert_eq!(pond_sloped.tiles[0].status, WaterTileStatus::InvalidSlope);

    // 2. Pool starting at interior edge `x = 1` is valid even though visual
    //    coping reaches `x = 0`, and billing skips already-wet pool tiles.
    let mut pool_world = test_world(16);
    let mut pool_arr = vec![0xFFu8; lot::FULL * lot::FULL];
    pool_arr[Lot::cell(1, 2)] = 0; // already excavated pool tile
    pool_world.arrays.insert(
        POOL_ARRAY_ID,
        Array {
            width: lot::FULL,
            height: lot::FULL,
            stride: 1,
            encoding: 0,
            data: pool_arr,
        },
    );
    let flat_lot = Lot::from_world(&pool_world).unwrap();
    let edge_pool = validate_water_overlay(
        &flat_lot,
        Some(&pool_world),
        &WaterOverlay {
            tool: WaterTool::Pool,
            action: WaterAction::Dig,
            start: [1, 2],
            end: [2, 2],
        },
    );
    assert!(
        edge_pool.valid,
        "pool at x=1 must not fail on coping at x=0"
    );
    assert_eq!(edge_pool.cost, 75, "only 1 newly excavated tile is billed");

    // 3. Raise Terrain rejects vertex already at native ceiling 64 (`0x40`).
    let mut high_lot = flat_lot.clone();
    high_lot.heights.fill([MAX_TERRAIN_HEIGHT; 4]);
    let capped = validate_terrain_overlay(
        &high_lot,
        None,
        &TerrainOverlay {
            tool: TerrainTool::Raise,
            target: TerrainTarget::Vertex([6, 6]),
        },
    );
    assert!(!capped.valid);
    assert_eq!(capped.cost, 0);
    assert!(
        capped
            .tiles
            .iter()
            .all(|t| t.status == TerrainTileStatus::HeightLimit)
    );

    // 4. Extreme coordinates never overflow.
    let extreme_v = validate_terrain_overlay(
        &flat_lot,
        None,
        &TerrainOverlay {
            tool: TerrainTool::Raise,
            target: TerrainTarget::Vertex([i32::MIN, i32::MAX]),
        },
    );
    assert!(!extreme_v.valid);
    let extreme_pool = validate_water_overlay(
        &flat_lot,
        None,
        &WaterOverlay {
            tool: WaterTool::Pool,
            action: WaterAction::Dig,
            start: [i32::MIN, i32::MIN],
            end: [i32::MAX, i32::MAX],
        },
    );
    assert!(!extreme_pool.valid);

    // 5. Sloped 5-step grass tile must not self-occlude its own preview overlay.
    let mut sloped_lot = flat_lot.clone();
    // Corner (0,0) = 5 (view-top at rot 0), side corners = 0 -> 5-step drop.
    sloped_lot.heights[Lot::cell(6, 6)] = [0, 5, 0, 0];
    let mut cam = camera_for(&sloped_lot, Zoom::Near, 0);
    cam.center_on([6 * 16 + 8, 6 * 16 + 8], [160, 140]);
    let d = Depth::new(&cam);
    let grass_z = clamp_depth(d.grass(rotate_corner(cam.rotation, [6, 6]), 5));
    let mut grass_canvas = Canvas::new(320, 280, [40, 90, 40]);
    grass_canvas.depth.fill(grass_z);
    let mut empty_canvas = Canvas::new(320, 280, [40, 90, 40]);
    let plan = validate_terrain_overlay(
        &sloped_lot,
        None,
        &TerrainOverlay {
            tool: TerrainTool::Grass,
            target: TerrainTarget::Brush {
                center: [6, 6],
                radius: 0,
            },
        },
    );
    let s_grass = draw_terrain_overlay(&sloped_lot, &cam, &plan, &mut grass_canvas);
    let s_empty = draw_terrain_overlay(&sloped_lot, &cam, &plan, &mut empty_canvas);
    assert_eq!(
        s_grass.pixels_written, s_empty.pixels_written,
        "sloped grass depth must not clip any pixels of its own overlay"
    );

    // 6. Roofs on separate terraces sit at their own terrain heights, and
    //    split-diagonal indoor halves are included in detect_roof_footprints.
    let mut terrace_lot = flat_lot.clone();
    for x in 2..=4 {
        for y in 9..=11 {
            terrace_lot.heights[Lot::cell(x, y)] = [0; 4];
        }
    }
    for x in 9..=11 {
        for y in 2..=4 {
            terrace_lot.heights[Lot::cell(x, y)] = [8; 4];
        }
    }
    let mut rooms = vec![0i16; lot::FULL * lot::FULL];
    rooms[Lot::cell(3, 10)] = 1;
    rooms[Lot::cell(10, 3)] = 2;
    rooms[Lot::cell(6, 6)] = sims_sim::rooms::NO_ROOM;
    terrace_lot.outdoor_rooms.insert(0);
    terrace_lot.levels[0].rooms = Some(rooms);
    terrace_lot.levels[0].walls[Lot::cell(6, 6)].segments = lot::DESCENDING;
    terrace_lot.halves.insert([1, 6, 6], [(4, 1), (2, 0)]);
    let [l1, _] = detect_roof_footprints(&terrace_lot);
    assert!(
        l1.contains(&[6, 6]),
        "split tile with indoor half must be included in automatic roof footprint"
    );
    let pattern = RoofPattern::solid("terrace", [150, 120, 100]);
    let mut c_low = Canvas::new(320, 320, [115, 113, 115]);
    let mut c_high = Canvas::new(320, 320, [115, 113, 115]);
    let mut cam_low = camera_for(&terrace_lot, Zoom::Far, 0);
    cam_low.center_on([3 * 16 + 8, 10 * 16 + 8], [160, 220]);
    let mut cam_high = camera_for(&terrace_lot, Zoom::Far, 0);
    cam_high.center_on([10 * 16 + 8, 3 * 16 + 8], [160, 220]);
    let cfg_flat = RoofPreviewConfig {
        style: RoofStyle::Flat,
        pitch: RoofPitch::Flat,
        ..RoofPreviewConfig::default()
    };
    draw_roof_preview(&terrace_lot, &cam_low, &pattern, &cfg_flat, &mut c_low);
    draw_roof_preview(&terrace_lot, &cam_high, &pattern, &cfg_flat, &mut c_high);
    let top_at_center = |c: &Canvas| {
        (0..c.height)
            .find(|&y| c.depth[y * c.width + 160] < EMPTY_DEPTH)
            .unwrap()
    };
    // 8 terrain steps at Far zoom = 8 * 4 = 32 px higher on screen.
    let diff = top_at_center(&c_low) as i32 - top_at_center(&c_high) as i32;
    assert!(
        (diff - 32).abs() <= 2,
        "8-step higher terrace roof should sit ~32 px higher at Far zoom (got {diff})"
    );

    // 7. Split-diagonal roof tiles clip to the exact indoor triangle (for
    //    both ascending (0,0)-(1,1) and descending (1,0)-(0,1) diagonals),
    //    including probes inside the diagonal-crossed half-cells and a
    //    nonzero-pitch Gable roof where Sol's `fx > fy` ascending case must
    //    not emit a gable-end wall across the outdoor half.
    let cfg_zero_elev = RoofPreviewConfig {
        style: RoofStyle::Hip,
        pitch: RoofPitch::Flat,
        ..RoofPreviewConfig::default()
    };
    for (halves, indoor_offs, outdoor_offs) in [
        // Ascending diagonal: triangle 1 (fy >= fx) indoor, triangle 3 (fx > fy) outdoor.
        // Probes include (2, 6) vs (6, 2) inside the diagonal-crossed (0,0) half-cell
        // and (10, 14) vs (14, 10) inside the (1,1) half-cell.
        (
            [(1u8, 1i16), (3u8, 0i16)],
            [[3, 13], [2, 6], [10, 14]],
            [[13, 3], [6, 2], [14, 10]],
        ),
        // Ascending diagonal flipped: triangle 3 (fx > fy) indoor, triangle 1 (fy >= fx) outdoor.
        (
            [(3u8, 1i16), (1u8, 0i16)],
            [[13, 3], [6, 2], [14, 10]],
            [[3, 13], [2, 6], [10, 14]],
        ),
        // Descending diagonal: triangle 4 (fx + fy <= 16) indoor, triangle 2 (fx + fy > 16) outdoor.
        // Probes include (10, 2) vs (14, 6) inside the (1,0) half-cell and (2, 10) vs (6, 14) inside (0,1).
        (
            [(4u8, 1i16), (2u8, 0i16)],
            [[3, 3], [10, 2], [2, 10]],
            [[13, 13], [14, 6], [6, 14]],
        ),
    ] {
        let mut diag_lot = flat_lot.clone();
        let mut diag_rooms = vec![0i16; lot::FULL * lot::FULL];
        diag_rooms[Lot::cell(6, 6)] = sims_sim::rooms::NO_ROOM;
        diag_lot.outdoor_rooms.insert(0);
        diag_lot.levels[0].rooms = Some(diag_rooms);
        // The diagonal the halves' triangles part (0x467482 reads it).
        diag_lot.levels[0].walls[Lot::cell(6, 6)].segments = if halves[0].0 % 2 == 0 {
            lot::DESCENDING
        } else {
            lot::ASCENDING
        };
        diag_lot.halves.insert([1, 6, 6], halves);
        let mut diag_cam = camera_for(&diag_lot, Zoom::Near, 0);
        // Roof sits on level 2 (232 px above level 1 at Near zoom), so anchor
        // level 1 near the bottom of the canvas so the roof falls near y = 58.
        diag_cam.center_on([6 * 16 + 8, 6 * 16 + 8], [160, 290]);
        let mut diag_canvas = Canvas::new(320, 320, [115, 113, 115]);
        let diag_stats = draw_roof_preview(
            &diag_lot,
            &diag_cam,
            &pattern,
            &cfg_zero_elev,
            &mut diag_canvas,
        );
        assert!(
            diag_stats.pixels_written > 0,
            "indoor triangle {halves:?} should draw roof pixels"
        );
        for indoor_off in indoor_offs {
            let indoor_pt =
                diag_cam.project_fine([6 * 16 + indoor_off[0], 6 * 16 + indoor_off[1]], 2, 0);
            assert!(
                diag_canvas.depth
                    [indoor_pt[1] as usize * diag_canvas.width + indoor_pt[0] as usize]
                    < EMPTY_DEPTH,
                "indoor diagonal probe {indoor_off:?} for {halves:?} must be covered"
            );
        }
        for outdoor_off in outdoor_offs {
            let outdoor_pt =
                diag_cam.project_fine([6 * 16 + outdoor_off[0], 6 * 16 + outdoor_off[1]], 2, 0);
            assert_eq!(
                diag_canvas.depth
                    [outdoor_pt[1] as usize * diag_canvas.width + outdoor_pt[0] as usize],
                EMPTY_DEPTH,
                "outdoor diagonal probe {outdoor_off:?} for {halves:?} must have zero overhang"
            );
        }
    }

    // Nonzero-pitch Gable roof on a single ascending split tile (`fx > fy`
    // indoors) must not emit a gable-end wall across the outdoor `(fy > fx)` half.
    let mut gable_diag_lot = flat_lot.clone();
    let mut gable_rooms = vec![0i16; lot::FULL * lot::FULL];
    gable_rooms[Lot::cell(6, 6)] = sims_sim::rooms::NO_ROOM;
    gable_diag_lot.outdoor_rooms.insert(0);
    gable_diag_lot.levels[0].rooms = Some(gable_rooms);
    gable_diag_lot.levels[0].walls[Lot::cell(6, 6)].segments = lot::ASCENDING;
    gable_diag_lot.halves.insert([1, 6, 6], [(3, 1), (1, 0)]);
    let mut gable_cam = camera_for(&gable_diag_lot, Zoom::Near, 0);
    gable_cam.center_on([6 * 16 + 8, 6 * 16 + 8], [160, 290]);
    let cfg_gable = RoofPreviewConfig {
        style: RoofStyle::Gable,
        pitch: RoofPitch::Medium,
        ..RoofPreviewConfig::default()
    };
    let mut gable_canvas = Canvas::new(320, 320, [115, 113, 115]);
    let gable_stats = draw_roof_preview(
        &gable_diag_lot,
        &gable_cam,
        &pattern,
        &cfg_gable,
        &mut gable_canvas,
    );
    assert!(gable_stats.pixels_written > 0);
    for outdoor_off in [[3, 13], [2, 6], [4, 10]] {
        let outdoor_pt =
            gable_cam.project_fine([6 * 16 + outdoor_off[0], 6 * 16 + outdoor_off[1]], 2, 0);
        assert_eq!(
            gable_canvas.depth
                [outdoor_pt[1] as usize * gable_canvas.width + outdoor_pt[0] as usize],
            EMPTY_DEPTH,
            "nonzero-pitch split Gable roof must not leak wall/roof pixels onto outdoor probe {outdoor_off:?}"
        );
    }
}

/// A two-storey house: a 5×4 ground floor whose west 3×4 carries an upper
/// storey. From the ground floor, 1.91 draws the roof layer of floor 1
/// only (`0x4ad41b..0x4ad44c`), so the upper storey's roof never floats
/// over the open ground floor; from floor 2 it draws both.
#[test]
fn roof_preview_draws_the_roofs_of_the_floors_shown_only() {
    let world = test_world(16);
    let mut lot = Lot::from_world(&world).unwrap();
    let mut ground = vec![0i16; lot::FULL * lot::FULL];
    let mut upper = vec![0i16; lot::FULL * lot::FULL];
    for x in 5..=9 {
        for y in 5..=8 {
            ground[Lot::cell(x, y)] = 1;
            if x <= 7 {
                upper[Lot::cell(x, y)] = 2;
            }
        }
    }
    lot.outdoor_rooms.insert(0);
    lot.levels[0].rooms = Some(ground);
    lot.levels[1].rooms = Some(upper);
    let [l1, l2] = detect_roof_footprints(&lot);
    assert_eq!((l1.len(), l2.len()), (8, 12));

    let pattern = RoofPattern::solid("test_slate", [140, 110, 96]);
    let draw = |camera: &Camera, cfg: &RoofPreviewConfig| {
        let mut canvas = Canvas::new(320, 280, [115, 113, 115]);
        let stats = draw_roof_preview(&lot, camera, &pattern, cfg, &mut canvas);
        (stats, canvas)
    };
    for rotation in 0..4 {
        let mut camera = camera_for(&lot, Zoom::Far, rotation);
        camera.center_on([7 * 16 + 8, 7 * 16], [160, 210]);
        let every = draw(&camera, &RoofPreviewConfig::default());
        let floor = |top: i32| RoofPreviewConfig {
            top_level: Some(top),
            ..RoofPreviewConfig::default()
        };
        let only = |level: i32| RoofPreviewConfig {
            level: Some(level),
            ..RoofPreviewConfig::default()
        };
        // Floor 2 shows both roofs, as before.
        let second = draw(&camera, &floor(2));
        assert_eq!(second.0, every.0, "rotation {rotation}");
        assert_eq!(second.1.color, every.1.color, "rotation {rotation}");
        // Floor 1 shows the ground floor's roof alone.
        let first = draw(&camera, &floor(1));
        let ground_only = draw(&camera, &only(1));
        assert_eq!(first.0.footprint_tiles, 8, "rotation {rotation}");
        assert_eq!(first.0, ground_only.0, "rotation {rotation}");
        assert_eq!(first.1.color, ground_only.1.color, "rotation {rotation}");
        assert_eq!(first.1.depth, ground_only.1.depth, "rotation {rotation}");
        // The upper roof's own pixels stay empty from floor 1.
        let upper_only = draw(&camera, &only(2));
        let floating = (0..first.1.depth.len())
            .filter(|&i| {
                upper_only.1.depth[i] < EMPTY_DEPTH && ground_only.1.depth[i] == EMPTY_DEPTH
            })
            .collect::<Vec<_>>();
        assert!(
            floating.len() > 200,
            "rotation {rotation}: {}",
            floating.len()
        );
        assert!(
            floating.iter().all(|&i| first.1.depth[i] == EMPTY_DEPTH),
            "rotation {rotation}: the upper roof floats over floor 1"
        );
        // An explicit level or footprint is not capped by the floor shown.
        let capped_level = RoofPreviewConfig {
            level: Some(2),
            top_level: Some(1),
            ..RoofPreviewConfig::default()
        };
        assert_eq!(draw(&camera, &capped_level).0, upper_only.0);
    }
}
