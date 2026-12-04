//! Renders the Goth house (`UserData/Houses/House05.iff`) at every zoom and
//! rotation and pins a digest of each image, so any change to what is drawn
//! shows up. Needs the game: set `SIMS_INSTALL` to the install folder.
//!
//! The digests pin this renderer's output, not the original's. What was
//! compared with the original is in `docs/decisions/`.

use sha2::{Digest, Sha256};
use sims_render::{
    CacheHit, Camera, Canvas, Focus, Highlights, Lot, LotCache, RenderOptions, Walls, Zoom, draw,
    draw_lot_with_preview, draw_lot_with_preview_and_highlights, draw_with, multi_tile_group,
    open_house,
};
use std::path::PathBuf;

/// SHA-256 prefixes of the 16-bit-color images, by zoom, rotation and wall
/// mode.
const DIGESTS: &[(u32, u8, &str, &str)] = &[
    (1, 0, "up", "d9fab0796638f4e7"),
    (1, 0, "cutaway", "905d92cf7859ca25"),
    (1, 1, "up", "2a34cb5b0172fe6b"),
    (1, 1, "cutaway", "b6eda32d5b79d281"),
    (1, 2, "up", "a04c027a4ce9f0d3"),
    (1, 2, "cutaway", "d52753652a16c08d"),
    (1, 3, "up", "97ae708dd0c79b42"),
    (1, 3, "cutaway", "fe31d21e54a27f1d"),
    (2, 0, "up", "05116b4bdf73c830"),
    (2, 0, "cutaway", "0fad7a22e4a68aad"),
    (2, 1, "up", "f2ac49d9955f711b"),
    (2, 1, "cutaway", "bb47a2398aaf781f"),
    (2, 2, "up", "ec0b5a7211ede3b1"),
    (2, 2, "cutaway", "968a0da66322441f"),
    (2, 3, "up", "602de8e202fe08ec"),
    (2, 3, "cutaway", "8be9165e103eeb1b"),
    (3, 0, "up", "83522815a8355fb6"),
    (3, 0, "cutaway", "650bc5f0f66acb7d"),
    (3, 1, "up", "4aa47d188bdab023"),
    (3, 1, "cutaway", "cdd27beba0720a5e"),
    (3, 2, "up", "072fc5fc8d53bfae"),
    (3, 2, "cutaway", "072fc5fc8d53bfae"),
    (3, 3, "up", "ffd2ddb9fe18940e"),
    (3, 3, "cutaway", "ffd2ddb9fe18940e"),
];

fn install() -> Option<PathBuf> {
    match std::env::var_os("SIMS_INSTALL") {
        Some(path) => Some(PathBuf::from(path)),
        None => {
            eprintln!("skipping: set SIMS_INSTALL to render the Goth house");
            None
        }
    }
}

#[test]
fn goth_house_renders_the_same_at_every_zoom_and_rotation() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).unwrap();
    // The house asks for a lot 52 tiles on a side; the grass's random
    // streams depend on it.
    assert_eq!(opened.world.size, 52);
    let lot = Lot::from_world(&opened.world)
        .unwrap()
        .with_floor_rotation(opened.rotation);
    let before = opened.world.hash();
    let upstairs: std::collections::BTreeSet<i16> = lot.levels[1]
        .rooms
        .iter()
        .flatten()
        .copied()
        .filter(|r| *r >= 0 && !lot.outdoor_rooms.contains(r))
        .collect();
    let mut found = Vec::new();
    for zoom in Zoom::ALL {
        for rotation in 0..4u8 {
            for (walls, name) in [(Walls::Up, "up"), (Walls::Cutaway, "cutaway")] {
                let mut camera = Camera {
                    zoom,
                    rotation,
                    level: 2,
                    origin: [0, 0],
                    walls,
                    focus: Focus::default(),
                };
                camera.center_on([22 * 16, 26 * 16], [200, 150]);
                // The cutaway looks at three rooms upstairs.
                for room in upstairs.iter().take(3) {
                    camera.focus.visit(*room);
                }
                let mut canvas = Canvas::new(400, 300, [0, 0, 0]);
                let stats = draw(
                    &opened.world,
                    &lot,
                    &mut opened.assets,
                    &camera,
                    &mut canvas,
                );
                assert_eq!(stats.missing_walls, 0, "zoom {zoom:?} rotation {rotation}");
                assert!(stats.walls > 0 && stats.floors > 0 && stats.objects > 100);
                let bytes: Vec<u8> = canvas.rgb565().into_iter().flatten().collect();
                let digest = Sha256::digest(&bytes);
                let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
                found.push((zoom.level(), rotation, name, hex));
            }
        }
    }
    // Drawing never changes the world.
    assert_eq!(opened.world.hash(), before);
    // The cutaway cuts something in every view that shows the whole house
    // (the near zoom's window shows only part of it).
    for pair in found.chunks(2).filter(|p| p[0].0 < 3) {
        assert_ne!(pair[0].3, pair[1].3, "{pair:?}");
    }
    for (zoom, rotation, name, hex) in &found {
        eprintln!("    ({zoom}, {rotation}, \"{name}\", \"{hex}\"),");
    }
    let expected: Vec<_> = DIGESTS
        .iter()
        .map(|&(z, r, n, h)| (z, r, n, h.to_string()))
        .collect();
    assert_eq!(found, expected);
}

#[test]
fn pointed_objects_draw_through_the_pointer_palette_and_nothing_else_changes() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).unwrap();
    let lot = Lot::from_world(&opened.world)
        .unwrap()
        .with_floor_rotation(opened.rotation);
    let mut camera = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Cutaway,
        focus: Focus::default(),
    };
    camera.center_on(lot.built_center(), [400, 300]);
    let mut plain = Canvas::new(800, 600, [0, 0, 0]);
    draw(&opened.world, &lot, &mut opened.assets, &camera, &mut plain);
    // No highlights: the same picture as `draw`.
    let mut same = Canvas::new(800, 600, [0, 0, 0]);
    draw_with(
        &opened.world,
        &lot,
        &mut opened.assets,
        &camera,
        RenderOptions::default(),
        &Highlights::default(),
        &mut same,
    );
    assert_eq!(plain, same);
    // Point at the object that covers the most pixels, and at a tile of
    // a multi-tile object if one shows.
    let mut counts = std::collections::BTreeMap::<u16, usize>::new();
    for y in 0..600 {
        for x in 0..800 {
            if let Some(id) = plain.id_at(x, y) {
                *counts.entry(id).or_default() += 1;
            }
        }
    }
    let drawn = |id: &u16| {
        opened
            .world
            .objects
            .get(id)
            .is_some_and(|o| o.person.is_none())
    };
    let biggest = *counts
        .iter()
        .filter(|(id, _)| drawn(id))
        .max_by_key(|&(id, n)| (*n, std::cmp::Reverse(*id)))
        .unwrap()
        .0;
    let multi = counts
        .keys()
        .copied()
        .filter(drawn)
        .find(|&id| multi_tile_group(&opened.world, id).len() > 1);
    let mut highlights = Highlights::default();
    highlights.point(&opened.world, biggest, false);
    if let Some(id) = multi {
        highlights.point(&opened.world, id, false);
        assert!(multi_tile_group(&opened.world, id).is_subset(&highlights.pointed));
    }
    let mut pointed = Canvas::new(800, 600, [0, 0, 0]);
    draw_with(
        &opened.world,
        &lot,
        &mut opened.assets,
        &camera,
        RenderOptions::default(),
        &highlights,
        &mut pointed,
    );
    // What changed is the pointed objects' pixels, and the few that a
    // sprite's soft edge drawn after blends over them.
    let (mut changed, mut over) = (0, 0);
    for y in 0..600 {
        for x in 0..800 {
            let at = (x as usize, y as usize);
            if plain.pixel_rgb(at.0, at.1) != pointed.pixel_rgb(at.0, at.1) {
                changed += 1;
                if !pointed
                    .id_at(x, y)
                    .is_some_and(|id| highlights.pointed.contains(&id))
                {
                    over += 1;
                }
            }
        }
    }
    eprintln!("{changed} pixels changed, {over} under other objects");
    assert!(changed > 100, "{changed} pixels changed");
    assert!(
        over * 20 < changed,
        "{over} of {changed} under other objects"
    );
    // Held as a blocked Buy Mode preview at another object's tile, the
    // pointed object stays red: the blocked palette comes first.
    let cursor = *counts
        .iter()
        .filter(|(id, _)| drawn(id) && !highlights.pointed.contains(id))
        .max_by_key(|&(id, n)| (*n, std::cmp::Reverse(*id)))
        .unwrap()
        .0;
    let mut held = Highlights::default();
    held.point(&opened.world, biggest, false);
    // The preview draws an object in the hand, off the lot.
    let mut world = opened.world.clone();
    for id in &held.pointed {
        let o = world.objects.get_mut(id).unwrap();
        o.position[0] = -16;
        o.position[1] = -16;
    }
    let draw_preview = |assets: &mut _, preview, highlights: &Highlights| {
        let mut canvas = Canvas::new(800, 600, [0, 0, 0]);
        draw_lot_with_preview_and_highlights(
            &world,
            &lot,
            assets,
            &camera,
            (800, 600),
            preview,
            RenderOptions::default(),
            highlights,
            &mut canvas,
        );
        canvas
    };
    let none = Highlights::default();
    let red = draw_preview(&mut opened.assets, Some((cursor, biggest)), &none);
    let without = draw_preview(&mut opened.assets, None, &none);
    assert_ne!(red, without, "the preview draws");
    let pointed_red = draw_preview(&mut opened.assets, Some((cursor, biggest)), &held);
    assert_eq!(pointed_red, red);
}

#[test]
fn hidden_objects_are_not_drawn() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).unwrap();
    let lot = Lot::from_world(&opened.world)
        .unwrap()
        .with_floor_rotation(opened.rotation);
    let mut camera = Camera {
        zoom: Zoom::Far,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: Focus::default(),
    };
    camera.center_on(lot.built_center(), [200, 150]);
    let mut shown = Canvas::new(400, 300, [0, 0, 0]);
    let before = draw(&opened.world, &lot, &mut opened.assets, &camera, &mut shown);
    assert!(before.objects > 100);
    // Data word 34 hides an object (the simulation's HIDDEN).
    for object in opened.world.objects.values_mut() {
        if object.data.len() > 34 {
            object.data[34] = 1;
        }
    }
    let mut hidden = Canvas::new(400, 300, [0, 0, 0]);
    let after = draw(
        &opened.world,
        &lot,
        &mut opened.assets,
        &camera,
        &mut hidden,
    );
    assert_eq!(after.objects, 0);
    assert_ne!(shown, hidden);
}

/// With the Door or Window Tool in Build Mode (`0x4cea33`) the walls down
/// or cut away hide none of the objects that hide with them: the frame
/// draws as many objects as with the walls up.
#[test]
fn the_door_and_window_tools_keep_walled_objects_drawn() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).unwrap();
    let lot = Lot::from_world(&opened.world)
        .unwrap()
        .with_floor_rotation(opened.rotation);
    let mut camera = Camera {
        zoom: Zoom::Far,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: Focus::default(),
    };
    camera.center_on(lot.built_center(), [200, 150]);
    let mut objects = |walls: Walls, tool: bool| {
        let camera = Camera {
            walls,
            focus: Focus {
                door_or_window_tool: tool,
                ..camera.focus
            },
            ..camera
        };
        let mut canvas = Canvas::new(400, 300, [0, 0, 0]);
        draw(
            &opened.world,
            &lot,
            &mut opened.assets,
            &camera,
            &mut canvas,
        )
        .objects
    };
    let up = objects(Walls::Up, false);
    assert!(up > 100);
    // The tool changes nothing with the walls up.
    assert_eq!(objects(Walls::Up, true), up);
    // Walls down hides the walled objects; with the tool none hides.
    assert!(objects(Walls::Down, false) < up);
    assert_eq!(objects(Walls::Down, true), up);
    // The cutaway here, with no pointer rooms or selected Sim, may cut
    // nothing; with the tool it hides nothing either way.
    assert!(objects(Walls::Cutaway, false) <= up);
    assert_eq!(objects(Walls::Cutaway, true), up);

    // The lot cache does not reuse a frame across the tool (1.91 flushes it
    // at `0x4cf10a`): each draw matches an uncached one.
    let mut cache = LotCache::new();
    for (tool, hit) in [
        (false, CacheHit::Miss),
        (false, CacheHit::Full),
        (true, CacheHit::Environment),
        (true, CacheHit::Full),
        (false, CacheHit::Environment),
    ] {
        let camera = Camera {
            walls: Walls::Down,
            focus: Focus {
                door_or_window_tool: tool,
                ..camera.focus
            },
            ..camera
        };
        let mut cached = Canvas::new(400, 300, [0, 0, 0]);
        let mut uncached = Canvas::new(400, 300, [0, 0, 0]);
        let stats = cache.draw_lot_with_preview(
            &opened.world,
            &lot,
            &mut opened.assets,
            &camera,
            (400, 300),
            None,
            &mut cached,
        );
        assert_eq!(cache.last_hit(), hit, "tool {tool}");
        draw_lot_with_preview(
            &opened.world,
            &lot,
            &mut opened.assets,
            &camera,
            (400, 300),
            None,
            &mut uncached,
        );
        assert_eq!(stats.objects == up, tool, "tool {tool}");
        assert!(cached == uncached, "tool {tool}");
    }
}

#[test]
fn floor_shadows_fit_the_floor_tile_and_every_code_has_a_mask() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).unwrap();
    let guids: std::collections::BTreeSet<u32> =
        opened.world.objects.values().map(|o| o.guid).collect();
    let codes: std::collections::BTreeSet<u8> = guids
        .iter()
        .filter_map(|&g| opened.assets.definition(g)?.shadow)
        .collect();
    // Plants cast the first hand-drawn shadow; the bench, a group of two,
    // casts worked-out ones across its shared side.
    assert!(codes.contains(&0), "{codes:?}");
    assert!(codes.iter().any(|&c| c != 0 && c != 16), "{codes:?}");
    for zoom in 0..3 {
        let tile = opened.assets.floor(0, zoom).unwrap();
        let size = (tile.width, tile.height);
        for &code in &codes {
            for turns in 0..4 {
                let code = sims_render::shadows::rotate(code, turns);
                let mask = opened.assets.shadow_mask(zoom, code);
                let mask = mask.unwrap_or_else(|| panic!("code {code} zoom {zoom}"));
                assert_eq!((mask.width, mask.height), size, "code {code} zoom {zoom}");
            }
        }
    }
}

#[test]
fn off_lot_void_colour_follows_time_of_day_and_house_99() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).unwrap();
    // Camera at the night ratchet's scroll: (10, 10) and (790, 10) are off the lot.
    let camera = Camera {
        zoom: Zoom::Far,
        rotation: 0,
        level: 1,
        origin: [527, -16],
        walls: Walls::Cutaway,
        focus: Focus::default(),
    };
    let cases = [
        (0, 5, [115, 113, 115]),
        (1, 5, [66, 65, 66]),
        (2, 5, [24, 24, 24]),
        (3, 5, [66, 65, 66]),
        (4, 5, [0, 0, 255]),
        (2, 99, [16, 20, 140]),
    ];
    // Build `Lot` once at daytime; `draw` reads live globals 4 and 10 on each
    // clear (0x4aa9bd) so changes to globals take effect without rebuilding `Lot`.
    let lot = Lot::from_world(&opened.world)
        .unwrap()
        .with_floor_rotation(opened.rotation);
    for (time_of_day, house_no, want) in cases {
        let mut world = opened.world.clone();
        if world.globals.len() <= 10 {
            world.globals.resize(11, 0);
        }
        world.globals[4] = time_of_day;
        world.globals[10] = house_no;
        let mut canvas = Canvas::new(800, 600, [0, 0, 0]);
        draw(&world, &lot, &mut opened.assets, &camera, &mut canvas);
        // Assert against raw `canvas.color` (not `rgb565()`) so the clear
        // colour used for blending is verified to be 5-6-5 quantized.
        for [x, y] in [[10usize, 10], [790, 10]] {
            assert_eq!(
                canvas.pixel_rgb(x, y),
                want,
                "time_of_day={time_of_day} house={house_no} at ({x}, {y})"
            );
        }
    }
}

#[test]
fn cut_doorways_draw_no_wall_stub_and_cap_both_flanking_ends() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).unwrap();
    // Clear objects so the test checks only floors, walls and mid-run caps
    // (load scripts that mark style-3 doors hidden have not run here).
    opened.world.objects.clear();
    let lot = Lot::from_world(&opened.world)
        .unwrap()
        .with_floor_rotation(opened.rotation);
    // Control lot with every wall removed, giving the bare floor beneath.
    let mut no_walls = lot.clone();
    for cell in &mut no_walls.levels[0].walls {
        cell.segments = 0;
    }
    // Control lot with door-like styles turned into plain walls, giving the
    // stub that used to cover every cut doorway.
    let mut plain_walls = lot.clone();
    for cell in &mut plain_walls.levels[0].walls {
        for style in &mut cell.styles {
            if matches!(*style, 3 | 5 | 6 | 15 | 23) {
                *style = 1;
            }
        }
    }
    // `near-r3-down-0816` camera: bathroom-to-kitchen doorway sits between
    // its two flanking wall ends around (676, 193) and (729, 161), with the
    // open doorway threshold around (706, 177).
    let camera = Camera {
        zoom: Zoom::Near,
        rotation: 3,
        level: 1,
        origin: [1759, -1968],
        walls: Walls::Down,
        focus: Focus::default(),
    };
    let mut actual = Canvas::new(800, 600, [0, 0, 0]);
    let mut bare = Canvas::new(800, 600, [0, 0, 0]);
    let mut stubbed = Canvas::new(800, 600, [0, 0, 0]);
    let actual_stats = draw(
        &opened.world,
        &lot,
        &mut opened.assets,
        &camera,
        &mut actual,
    );
    draw(
        &opened.world,
        &no_walls,
        &mut opened.assets,
        &camera,
        &mut bare,
    );
    let stubbed_stats = draw(
        &opened.world,
        &plain_walls,
        &mut opened.assets,
        &camera,
        &mut stubbed,
    );
    // Skipping cut door-like walls draws strictly fewer wall faces than
    // turning them into plain walls (exact count of level-1 door segments).
    let door_segments = lot.levels[0]
        .walls
        .iter()
        .map(|cell| {
            use sims_render::lot::{ASCENDING, DESCENDING, NORTH, WEST};
            let mut count = 0usize;
            if cell.segments & WEST != 0 && matches!(cell.styles[0], 3 | 5 | 6 | 15 | 23) {
                count += 1;
            }
            for bit in [NORTH, DESCENDING, ASCENDING] {
                if cell.segments & bit != 0 && matches!(cell.styles[1], 3 | 5 | 6 | 15 | 23) {
                    count += 1;
                }
            }
            count
        })
        .sum::<usize>();
    assert!(door_segments > 0);
    assert_eq!(stubbed_stats.walls - actual_stats.walls, door_segments);

    let at = |c: &Canvas, x: usize, y: usize| c.color[y * 800 + x];
    // Open doorway shows bare floor, not a plain-wall stub.
    assert_eq!(at(&actual, 706, 177), at(&bare, 706, 177));
    assert_ne!(at(&actual, 706, 177), at(&stubbed, 706, 177));
    // Both flanking wall ends are closed by cut-height mid-run caps (drawn
    // at cut height, not standing height above them).
    for ([x, y], [above_x, above_y]) in [([676usize, 193], [676, 150]), ([729, 161], [729, 120])] {
        assert_ne!(
            at(&actual, x, y),
            at(&bare, x, y),
            "flanking end ({x}, {y}) should be capped"
        );
        assert_eq!(
            at(&actual, above_x, above_y),
            at(&bare, above_x, above_y),
            "standing height ({above_x}, {above_y}) above cut cap should stay bare"
        );
    }

    // Repainting only door-like wall segments must not change either
    // flanking cap, whereas repainting non-door walls must change both
    // caps — verifying each cap owns the surviving solid wall's slot
    // rather than the cut doorway's opposite slot.
    let mut repainted_doors = lot.clone();
    let mut repainted_solids = lot.clone();
    let size = lot.size;
    for x in 0..size {
        for y in 0..size {
            let idx = sims_render::Lot::cell(x, y);
            let cell = lot.levels[0].walls[idx];
            let repaint = |target: &mut sims_render::Lot, west: bool| {
                if west {
                    target.levels[0].walls[idx].patterns[0] = 10;
                    if x > 0 {
                        target.levels[0].walls[sims_render::Lot::cell(x - 1, y)].patterns[3] = 10;
                    }
                } else {
                    target.levels[0].walls[idx].patterns[1] = 10;
                    if y > 0 {
                        target.levels[0].walls[sims_render::Lot::cell(x, y - 1)].patterns[2] = 10;
                    }
                }
            };
            if cell.segments & 1 != 0 {
                if matches!(cell.styles[0], 3 | 5 | 6 | 15 | 23) {
                    repaint(&mut repainted_doors, true);
                } else {
                    repaint(&mut repainted_solids, true);
                }
            }
            if cell.segments & 2 != 0 {
                if matches!(cell.styles[1], 3 | 5 | 6 | 15 | 23) {
                    repaint(&mut repainted_doors, false);
                } else {
                    repaint(&mut repainted_solids, false);
                }
            }
        }
    }
    let mut with_door_paint = Canvas::new(800, 600, [0, 0, 0]);
    let mut with_solid_paint = Canvas::new(800, 600, [0, 0, 0]);
    draw(
        &opened.world,
        &repainted_doors,
        &mut opened.assets,
        &camera,
        &mut with_door_paint,
    );
    draw(
        &opened.world,
        &repainted_solids,
        &mut opened.assets,
        &camera,
        &mut with_solid_paint,
    );
    for [x, y] in [[676usize, 193], [729, 161]] {
        assert_eq!(
            at(&with_door_paint, x, y),
            at(&actual, x, y),
            "cap ({x}, {y}) must read the surviving wall's pattern, not the cut door's"
        );
        assert_ne!(
            at(&with_solid_paint, x, y),
            at(&actual, x, y),
            "cap ({x}, {y}) should change when its surviving wall is repainted"
        );
    }
}

#[test]
fn road_dashes_swap_on_odd_rotations_and_respect_saved_rotation_level_and_splits() {
    let Some(root) = install() else {
        return;
    };

    // 1. House05 is saved at rotation 0 with a Y-road storing floor 11 at
    //    (46, 5). At rotation 1 (odd parity from 0), it must draw sprite 10;
    //    at rotation 2 (even parity), it must keep sprite 11.
    let house05 = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house05).unwrap();
    assert_eq!(opened.rotation, 0);
    let lot = Lot::from_world(&opened.world)
        .unwrap()
        .with_floor_rotation(opened.rotation);
    let cell = Lot::cell(46, 5);
    assert_eq!(lot.levels[0].floors[cell], 11);

    let render_tile = |assets: &mut sims_render::Assets,
                       world: &sims_sim::World,
                       lot: &Lot,
                       rotation: u8,
                       level: i32,
                       tile: [i32; 2]| {
        let mut camera = Camera {
            zoom: Zoom::Near,
            rotation,
            level,
            origin: [0, 0],
            walls: Walls::Down,
            focus: Focus::default(),
        };
        let fine = [tile[0] * 16 + 8, tile[1] * 16 + 8];
        let elev = i32::from(lot.heights[Lot::cell(tile[0] as usize, tile[1] as usize)][0]) * 16;
        let p = camera.project_fine(camera.rotate_fine(fine), level, elev);
        camera.origin = [80 - p[0], 50 - p[1]];
        let mut canvas = Canvas::new(160, 100, [0, 0, 0]);
        draw(world, lot, assets, &camera, &mut canvas);
        canvas
    };

    let swap_all_level1 = |base: &Lot, floor_rotation: u8| {
        let mut out = base.clone().with_floor_rotation(floor_rotation);
        for id in &mut out.levels[0].floors {
            if matches!(*id, 10 | 11) {
                *id ^= 1;
            }
        }
        out
    };

    // Reference at rotation 1 with floor_rotation = 1 (no swap): swapping
    // every level-1 road dash in place must match `lot` drawn at rotation 1,
    // while leaving them unswapped must differ.
    let ref_swapped = swap_all_level1(&lot, 1);
    let ref_unswapped = lot.clone().with_floor_rotation(1);

    let actual_r1 = render_tile(&mut opened.assets, &opened.world, &lot, 1, 1, [46, 5]);
    let expected_10 = render_tile(
        &mut opened.assets,
        &opened.world,
        &ref_swapped,
        1,
        1,
        [46, 5],
    );
    let wrong_11 = render_tile(
        &mut opened.assets,
        &opened.world,
        &ref_unswapped,
        1,
        1,
        [46, 5],
    );
    assert_eq!(actual_r1, expected_10);
    assert_ne!(actual_r1, wrong_11);

    // Rotation 2 (even parity from 0) must keep sprite 11.
    let ref_r2_same = lot.clone().with_floor_rotation(2);
    let ref_r2_swapped = swap_all_level1(&lot, 2);
    let actual_r2 = render_tile(&mut opened.assets, &opened.world, &lot, 2, 1, [46, 5]);
    assert_eq!(
        actual_r2,
        render_tile(
            &mut opened.assets,
            &opened.world,
            &ref_r2_same,
            2,
            1,
            [46, 5]
        )
    );
    assert_ne!(
        actual_r2,
        render_tile(
            &mut opened.assets,
            &opened.world,
            &ref_r2_swapped,
            2,
            1,
            [46, 5]
        )
    );

    // 2. Level 2 never swaps 10 <-> 11 (0x4a8080 walks [lot + 0x24] only).
    let mut upstairs = lot.clone().with_floor_rotation(0);
    let up_tile = [30, 10];
    let up_cell = Lot::cell(up_tile[0] as usize, up_tile[1] as usize);
    upstairs.levels[1].floors[up_cell] = 10;
    let upstairs_no_swap = upstairs.clone().with_floor_rotation(1);
    let mut upstairs_swapped = upstairs.clone().with_floor_rotation(1);
    upstairs_swapped.levels[1].floors[up_cell] = 11;
    let actual_up = render_tile(&mut opened.assets, &opened.world, &upstairs, 1, 2, up_tile);
    assert_eq!(
        actual_up,
        render_tile(
            &mut opened.assets,
            &opened.world,
            &upstairs_no_swap,
            1,
            2,
            up_tile
        )
    );
    assert_ne!(
        actual_up,
        render_tile(
            &mut opened.assets,
            &opened.world,
            &upstairs_swapped,
            1,
            2,
            up_tile
        )
    );

    // 3. A level-1 split tile (floor == SPLIT_FLOOR) holding 10 in its wall
    //    cell never swaps at odd parity (0x4a8089 tests the floor grid only).
    let split_tile = [30, 10];
    let split_cell = Lot::cell(split_tile[0] as usize, split_tile[1] as usize);
    let mut split = lot.clone().with_floor_rotation(0);
    split.levels[0].floors[split_cell] = sims_render::lot::SPLIT_FLOOR;
    split.levels[0].walls[split_cell].segments = sims_render::lot::DESCENDING;
    split.levels[0].walls[split_cell].styles[0] = 10;
    split.levels[0].walls[split_cell].patterns[0] = 10;
    let split_no_swap = split.clone().with_floor_rotation(1);
    let mut split_swapped = split.clone().with_floor_rotation(1);
    split_swapped.levels[0].walls[split_cell].styles[0] = 11;
    split_swapped.levels[0].walls[split_cell].patterns[0] = 11;
    let actual_split = render_tile(&mut opened.assets, &opened.world, &split, 1, 1, split_tile);
    assert_eq!(
        actual_split,
        render_tile(
            &mut opened.assets,
            &opened.world,
            &split_no_swap,
            1,
            1,
            split_tile
        )
    );
    assert_ne!(
        actual_split,
        render_tile(
            &mut opened.assets,
            &opened.world,
            &split_swapped,
            1,
            1,
            split_tile
        )
    );

    // 4. House24 is saved at odd rotation (camera_direction = 1) with a Y-road
    //    already storing floor 10 at (39, 6). At rotation 1 it must keep
    //    sprite 10; at rotation 0 it must swap to sprite 11.
    let house24 = root.join("UserData/Houses/House24.iff");
    let mut h24 = open_house(&root, &house24).unwrap();
    assert_eq!(h24.rotation, 1);
    let lot24 = Lot::from_world(&h24.world)
        .unwrap()
        .with_floor_rotation(h24.rotation);
    let c24 = Lot::cell(39, 6);
    assert_eq!(lot24.levels[0].floors[c24], 10);

    let h24_ref_same = lot24.clone().with_floor_rotation(0);
    let h24_ref_swapped = swap_all_level1(&lot24, 0);

    let at_r0 = render_tile(&mut h24.assets, &h24.world, &lot24, 0, 1, [39, 6]);
    assert_eq!(
        at_r0,
        render_tile(&mut h24.assets, &h24.world, &h24_ref_swapped, 0, 1, [39, 6])
    );
    assert_ne!(
        at_r0,
        render_tile(&mut h24.assets, &h24.world, &h24_ref_same, 0, 1, [39, 6])
    );

    let h24_r1_same = lot24.clone().with_floor_rotation(1);
    let h24_r1_swapped = swap_all_level1(&lot24, 1);
    let at_r1 = render_tile(&mut h24.assets, &h24.world, &lot24, 1, 1, [39, 6]);
    assert_eq!(
        at_r1,
        render_tile(&mut h24.assets, &h24.world, &h24_r1_same, 1, 1, [39, 6])
    );
    assert_ne!(
        at_r1,
        render_tile(&mut h24.assets, &h24.world, &h24_r1_swapped, 1, 1, [39, 6])
    );
}
