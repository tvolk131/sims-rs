//! Scrolled Tier-2 surfaces ([`CacheHit::Scroll`]) against uncached
//! passes: every zoom, rotation, level and walls mode, pans in every
//! direction and of every row parity, jumps too far to scroll, a viewport
//! shorter than the canvas, night lamps, the floor grid, a cutaway that
//! changes under the pan, partial restores after a scroll, steps right
//! after consecutive misses, and an oscillating edge pan.

use super::*;

mod moving;

const SIZE: [usize; 2] = [320, 240];

/// Draws `camera` through `cache` and uncached, asserting the same stats,
/// pixels, depth, IDs, pen and rectangles, and that the cache's lot depth,
/// when it keeps one, is the pass's. Returns how the cache drew it.
#[allow(clippy::too_many_arguments)]
fn draw_both(
    cache: &mut LotCache,
    world: &World,
    lot: &Lot,
    assets: &mut sims_render::Assets,
    camera: &Camera,
    size: [usize; 2],
    viewport: (u32, u32),
    options: RenderOptions,
    label: &str,
) -> CacheHit {
    draw_both_with(
        cache,
        world,
        lot,
        assets,
        camera,
        size,
        viewport,
        None,
        options,
        &Highlights::default(),
        label,
    )
}

/// [`draw_both`] with a Buy Mode `preview` and `highlights`. The cached
/// canvas starts out tracking censor depth, which every pass stops as
/// clearing the canvas does.
#[allow(clippy::too_many_arguments)]
fn draw_both_with(
    cache: &mut LotCache,
    world: &World,
    lot: &Lot,
    assets: &mut sims_render::Assets,
    camera: &Camera,
    size: [usize; 2],
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    highlights: &Highlights,
    label: &str,
) -> CacheHit {
    let mut cached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
    let mut uncached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
    cached.begin_censor_depth_tracking(&vec![1; size[0] * size[1]]);
    let stats = cache.draw_lot_with_preview_options_and_highlights(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        highlights,
        &mut cached,
    );
    let hit = cache.last_hit();
    let want = draw_lot_with_preview_and_highlights(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        highlights,
        &mut uncached,
    );
    assert!(
        cached.take_censor_depth().is_none(),
        "censor depth tracked on at {label} ({hit:?})"
    );
    assert_eq!(stats, want, "stats at {label} ({hit:?})");
    assert!(cached == uncached, "canvas at {label} ({hit:?})");
    if matches!(hit, CacheHit::Scroll | CacheHit::Patch) {
        assert_eq!(
            cache.last_lot_depth(),
            Some(&uncached.depth[..]),
            "lot depth at {label}"
        );
    }
    hit
}

fn centered(lot: &Lot, zoom: Zoom, rotation: u8, level: i32, walls: Walls) -> Camera {
    centered_in(lot, SIZE, zoom, rotation, level, walls)
}

fn centered_in(
    lot: &Lot,
    size: [usize; 2],
    zoom: Zoom,
    rotation: u8,
    level: i32,
    walls: Walls,
) -> Camera {
    let mut camera = Camera {
        zoom,
        rotation,
        level,
        origin: [0, 0],
        walls,
        focus: Focus::default(),
    };
    camera.center_on(lot.built_center(), [size[0] as i32 / 2, size[1] as i32 / 2]);
    camera
}

fn house05() -> Option<(sims_render::Opened, Lot)> {
    let root = install()?;
    let opened = open_house(&root, &root.join("UserData/Houses/House05.iff")).expect("House05");
    let lot = Lot::from_world(&opened.world)
        .expect("Lot::from_world")
        .with_floor_rotation(opened.rotation);
    Some((opened, lot))
}

/// Pans of every direction and both row parities, then a jump too far to
/// scroll, then one more step.
const PAN: [[i32; 2]; 9] = [
    [10, 6],
    [-14, 4],
    [16, 0],
    [0, -12],
    [7, -9],
    [-3, -3],
    [0, 1],
    [400, 0],
    [2, -2],
];

#[test]
fn scrolled_passes_match_uncached_passes_in_every_view() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let options = RenderOptions::default();
    let mut scrolls = 0;
    for zoom in Zoom::ALL {
        for rotation in 0..4u8 {
            for walls in [Walls::Up, Walls::Cutaway, Walls::Down] {
                for level in [1, 2] {
                    // Half the views stop the floors short of the canvas.
                    let short = (rotation + level as u8) % 2 == 1;
                    let viewport = (SIZE[0] as u32, SIZE[1] as u32 - if short { 50 } else { 0 });
                    let mut camera = centered(&lot, zoom, rotation, level, walls);
                    let mut cache = LotCache::new();
                    let label = format!("{zoom:?} r{rotation} {walls:?} L{level}");
                    draw_both(
                        &mut cache,
                        &opened.world,
                        &lot,
                        &mut opened.assets,
                        &camera,
                        SIZE,
                        viewport,
                        options,
                        &label,
                    );
                    for (step, [dx, dy]) in PAN.into_iter().enumerate() {
                        camera.origin = [camera.origin[0] + dx, camera.origin[1] + dy];
                        let hit = draw_both(
                            &mut cache,
                            &opened.world,
                            &lot,
                            &mut opened.assets,
                            &camera,
                            SIZE,
                            viewport,
                            options,
                            &format!("{label} step {step}"),
                        );
                        if [dx, dy] == [400, 0] {
                            assert_ne!(hit, CacheHit::Scroll, "{label}: a jump cannot scroll");
                        }
                        scrolls += usize::from(hit == CacheHit::Scroll);
                    }
                }
            }
        }
    }
    assert!(scrolls > 72 * 3, "scrolled only {scrolls} times");
}

#[test]
fn long_pans_scroll_at_night_with_lamps_and_the_grid() {
    let Some((mut opened, mut lot)) = house05() else {
        return;
    };
    // Night, a few lamps, and the floor grid.
    if opened.world.globals.len() < 20 {
        opened.world.globals.resize(20, 0);
    }
    opened.world.globals[4] = 2;
    opened.world.globals[19] = 1;
    lot.time_of_day = 2;
    for cell in [Lot::cell(25, 25), Lot::cell(30, 28), Lot::cell(20, 33)] {
        lot.lamps[0][cell] = Lamps([Some([0, 0]), Some([1, -1])]);
    }
    let options = RenderOptions::default();
    let viewport = (SIZE[0] as u32, SIZE[1] as u32 - 30);
    for walls in [Walls::Up, Walls::Down] {
        let mut camera = centered(&lot, Zoom::Medium, 1, 1, walls);
        let mut cache = LotCache::new();
        let mut scrolls = 0;
        // 48 steps: a slow drift each way, then rapid uneven steps.
        let steps = (0..48).map(|i: i32| match i / 12 {
            0 => [3, 1],
            1 => [-2, -3],
            2 => [[5, -1], [-1, 4], [0, -1]][(i % 3) as usize],
            _ => [[-9, 7], [11, -6], [-4, -5], [6, 2]][(i % 4) as usize],
        });
        for (step, [dx, dy]) in std::iter::once([0, 0]).chain(steps).enumerate() {
            camera.origin = [camera.origin[0] + dx, camera.origin[1] + dy];
            let hit = draw_both(
                &mut cache,
                &opened.world,
                &lot,
                &mut opened.assets,
                &camera,
                SIZE,
                viewport,
                options,
                &format!("night {walls:?} step {step}"),
            );
            scrolls += usize::from(hit == CacheHit::Scroll);
        }
        // A new scroll phase costs one repaint; the pan scrolls otherwise.
        assert!(
            scrolls >= 36,
            "{walls:?}: scrolled only {scrolls} of 48 steps"
        );
    }
}

#[test]
fn a_cutaway_that_changes_under_the_pan_patches_the_scrolled_surface() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let options = RenderOptions::default();
    let viewport = (SIZE[0] as u32, SIZE[1] as u32);
    let mut camera = centered(&lot, Zoom::Medium, 0, 1, Walls::Cutaway);
    camera.focus.selected = Some(Selected {
        tile: [25, 25],
        level: 1,
        room: 1,
    });
    let mut cache = LotCache::new();
    let mut hits = Vec::new();
    for step in 0..16 {
        let [dx, dy] = [[6, 4], [-8, 2], [4, -6], [2, 2]][step % 4];
        camera.origin = [camera.origin[0] + dx, camera.origin[1] + dy];
        // The pointer sweeps the lot, moving the cutaway with it.
        let snapshot = camera;
        camera.focus.point(
            &lot,
            &snapshot,
            [80 + 12 * step as i32, 60 + 9 * step as i32],
        );
        hits.push(draw_both(
            &mut cache,
            &opened.world,
            &lot,
            &mut opened.assets,
            &camera,
            SIZE,
            viewport,
            options,
            &format!("cutaway step {step}"),
        ));
    }
    // A cutaway that changes under a scroll patches the scrolled surface
    // rather than repainting it whole.
    assert!(
        hits.contains(&CacheHit::Scroll) && hits.contains(&CacheHit::Patch),
        "{hits:?}"
    );
}

#[test]
fn partial_restores_after_a_scroll_match_full_restores() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let options = RenderOptions::default();
    let none = Highlights::default();
    let viewport = (SIZE[0] as u32, SIZE[1] as u32 - 40);
    let mut camera = centered(&lot, Zoom::Medium, 2, 1, Walls::Down);
    let mut partial_cache = LotCache::new();
    let mut partial = Canvas::new(SIZE[0], SIZE[1], [0, 0, 0]);
    let draw = |cache: &mut LotCache,
                camera: &Camera,
                assets: &mut sims_render::Assets,
                dirty: Option<sims_render::DirtyRestore<'_>>,
                canvas: &mut Canvas| {
        cache.draw_lot_with_preview_options_highlights_and_dirty(
            &opened.world,
            &lot,
            assets,
            camera,
            viewport,
            None,
            options,
            &none,
            dirty,
            canvas,
        );
        cache.last_hit()
    };
    let full_rects = [[40, 30, 120, 150]];
    let color_rects = [[0, 180, 320, 240]];
    // Something drawn over the lot after it: a person and the panel.
    let scribble = |canvas: &mut Canvas| {
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let inside = |[x0, y0, x1, y1]: [i32; 4]| {
                    (x0..x1).contains(&(x as i32)) && (y0..y1).contains(&(y as i32))
                };
                let i = y * SIZE[0] + x;
                if inside(full_rects[0]) {
                    canvas.color[i] = 0x010203;
                    canvas.depth[i] = 7;
                } else if inside(color_rects[0]) {
                    canvas.color[i] = 0x040506;
                }
            }
        }
    };
    draw(
        &mut partial_cache,
        &camera,
        &mut opened.assets,
        None,
        &mut partial,
    );
    let mut scrolls = 0;
    for step in 0..6 {
        camera.origin = [camera.origin[0] + 8, camera.origin[1] - 4];
        let hit = draw(
            &mut partial_cache,
            &camera,
            &mut opened.assets,
            None,
            &mut partial,
        );
        scrolls += usize::from(hit == CacheHit::Scroll);
        scribble(&mut partial);
        let dirty = sims_render::DirtyRestore {
            full_rects: &full_rects,
            color_only_rects: &color_rects,
        };
        let hit = draw(
            &mut partial_cache,
            &camera,
            &mut opened.assets,
            Some(dirty),
            &mut partial,
        );
        assert_eq!(hit, CacheHit::Full, "step {step}");
        assert!(partial_cache.last_restore_was_partial(), "step {step}");
        let mut fresh = Canvas::new(SIZE[0], SIZE[1], [0, 0, 0]);
        draw_lot_with_preview_and_options(
            &opened.world,
            &lot,
            &mut opened.assets,
            &camera,
            viewport,
            None,
            options,
            &mut fresh,
        );
        assert!(
            partial == fresh,
            "step {step}: partial restore after {hit:?}"
        );
    }
    assert!(scrolls >= 4, "scrolled only {scrolls} of 6 steps");
}

#[test]
fn wall_leftovers_follow_a_wide_scroll() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    // Far, turned once: a wall's row-buffer leftovers land elsewhere once
    // the view moves half its width.
    let size = [640, 480];
    let viewport = (640, 480);
    let options = RenderOptions::default();
    for level in [1, 2] {
        let mut camera = centered_in(&lot, size, Zoom::Far, 1, level, Walls::Up);
        let mut cache = LotCache::new();
        let pan = [
            [0, 0],
            [0, 2],
            [0, -12],
            [10, 6],
            [0, 4],
            [16, 0],
            [300, 0],
            [0, 6],
        ];
        let mut scrolls = 0;
        for (step, [dx, dy]) in pan.into_iter().enumerate() {
            camera.origin = [camera.origin[0] + dx, camera.origin[1] + dy];
            let hit = draw_both(
                &mut cache,
                &opened.world,
                &lot,
                &mut opened.assets,
                &camera,
                size,
                viewport,
                options,
                &format!("L{level} step {step}"),
            );
            scrolls += usize::from(hit == CacheHit::Scroll);
        }
        assert!(scrolls >= 5, "L{level}: scrolled only {scrolls} of 7 steps");
    }
}

/// A patched surface (another pointed object) and a Tier-1 repaint (the
/// Buy Mode cursor moved) with a preview both scroll on with the pan.
#[test]
fn patched_and_tier_one_repaints_with_a_preview_and_a_pointed_object_scroll_on() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let options = RenderOptions::default();
    let viewport = (SIZE[0] as u32, SIZE[1] as u32);
    let mut camera = centered(&lot, Zoom::Medium, 0, 1, Walls::Up);
    let mut first = Canvas::new(SIZE[0], SIZE[1], [0, 0, 0]);
    draw_lot_with_preview_and_options(
        &opened.world,
        &lot,
        &mut opened.assets,
        &camera,
        viewport,
        None,
        options,
        &mut first,
    );
    // Visible level-1 objects that shape no wall: the cursor's, the one it
    // holds (moved off the lot, as Buy Mode holds it), and two to point at.
    let mut shown: Vec<u16> = Vec::new();
    for i in 0..SIZE[0] * SIZE[1] {
        if let Some(id) = first.id_at((i % SIZE[0]) as i32, (i / SIZE[0]) as i32)
            && !shown.contains(&id)
            && opened.world.objects.get(&id).is_some_and(|o| {
                o.person.is_none()
                    && o.position[2] == 1
                    && opened
                        .assets
                        .definition(o.guid)
                        .is_none_or(|d| !d.shapes_wall())
            })
        {
            shown.push(id);
        }
    }
    let [cursor, held, pointed_first, ..] = shown[..] else {
        panic!("too few visible objects: {shown:?}");
    };
    let pointing = |id: u16| {
        let mut pointed = Highlights::default();
        pointed.point(&opened.world, id, false);
        pointed
    };
    // Another object, not a tile of the first one's group.
    let pointed_next = shown[3..]
        .iter()
        .copied()
        .find(|&id| pointing(id) != pointing(pointed_first))
        .expect("a second object to point at");
    opened.world.objects.get_mut(&held).expect("held").position = [-16, -16, 1];
    let preview = Some((cursor, held));
    let mut pointed = Highlights::default();
    let mut cache = LotCache::new();
    let mut hits = Vec::new();
    let mut draw =
        |opened: &mut sims_render::Opened, camera: &Camera, pointed: &Highlights, label: &str| {
            draw_both_with(
                &mut cache,
                &opened.world,
                &lot,
                &mut opened.assets,
                camera,
                SIZE,
                viewport,
                preview,
                options,
                pointed,
                label,
            )
        };
    hits.push(draw(&mut opened, &camera, &pointed, "cold"));
    for (step, id) in [pointed_first, pointed_next].into_iter().enumerate() {
        // Pointing patches the surface, then the pan scrolls it.
        pointed = Highlights::default();
        pointed.point(&opened.world, id, false);
        hits.push(draw(
            &mut opened,
            &camera,
            &pointed,
            &format!("point {step}"),
        ));
        // Sideways first: only the origin's row decides the scroll phase.
        for (pan, [dx, dy]) in [[6, 0], [-8, 2], [4, -6]].into_iter().enumerate() {
            camera.origin = [camera.origin[0] + dx, camera.origin[1] + dy];
            hits.push(draw(
                &mut opened,
                &camera,
                &pointed,
                &format!("point {step} pan {pan}"),
            ));
        }
        // The cursor moves: a repaint at the new origin seeds the next
        // environment, which the next move repaints from, and the pan
        // scrolls that surface.
        for again in 0..2 {
            let cursor = opened.world.objects.get_mut(&cursor).expect("cursor");
            cursor.position[0] += 16;
            hits.push(draw(
                &mut opened,
                &camera,
                &pointed,
                &format!("move {step} {again}"),
            ));
        }
        camera.origin[0] += 6;
        hits.push(draw(
            &mut opened,
            &camera,
            &pointed,
            &format!("move {step} pan"),
        ));
    }
    let then_scroll = |hit| {
        hits.windows(2)
            .filter(|w| w == &[hit, CacheHit::Scroll])
            .count()
    };
    assert_eq!(then_scroll(CacheHit::Patch), 2, "{hits:?}");
    assert_eq!(then_scroll(CacheHit::Environment), 2, "{hits:?}");
    assert!(
        hits.iter().filter(|&&h| h == CacheHit::Scroll).count() >= 5,
        "{hits:?}"
    );
}

#[test]
fn coming_back_to_a_kept_origin_restores_it_whole_then_partly() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let options = RenderOptions::default();
    let none = Highlights::default();
    let viewport = (SIZE[0] as u32, SIZE[1] as u32);
    let mut camera = centered(&lot, Zoom::Medium, 3, 1, Walls::Down);
    let home = camera.origin;
    let mut cache = LotCache::new();
    let mut canvas = Canvas::new(SIZE[0], SIZE[1], [0, 0, 0]);
    let full_rects = [[40, 30, 120, 150]];
    let color_rects = [[0, 180, 320, 240]];
    // Something drawn over the lot after it: a person and the panel.
    let scribble = |canvas: &mut Canvas| {
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let inside = |[x0, y0, x1, y1]: [i32; 4]| {
                    (x0..x1).contains(&(x as i32)) && (y0..y1).contains(&(y as i32))
                };
                let i = y * SIZE[0] + x;
                if inside(full_rects[0]) {
                    canvas.color[i] = 0x010203;
                    canvas.depth[i] = 7;
                } else if inside(color_rects[0]) {
                    canvas.color[i] = 0x040506;
                }
            }
        }
    };
    let mut draw = |camera: &Camera, opened: &mut sims_render::Opened, canvas: &mut Canvas| {
        cache.draw_lot_with_preview_options_highlights_and_dirty(
            &opened.world,
            &lot,
            &mut opened.assets,
            camera,
            viewport,
            None,
            options,
            &none,
            Some(sims_render::DirtyRestore {
                full_rects: &full_rects,
                color_only_rects: &color_rects,
            }),
            canvas,
        );
        (cache.last_hit(), cache.last_restore_was_partial())
    };
    let fresh = |camera: &Camera, opened: &mut sims_render::Opened| {
        let mut fresh = Canvas::new(SIZE[0], SIZE[1], [0, 0, 0]);
        draw_lot_with_preview_and_options(
            &opened.world,
            &lot,
            &mut opened.assets,
            camera,
            viewport,
            None,
            options,
            &mut fresh,
        );
        fresh
    };
    assert_eq!(
        draw(&camera, &mut opened, &mut canvas),
        (CacheHit::Miss, false)
    );
    // One row down is the other scroll phase: a repaint that keeps the
    // surface at home.
    camera.origin[1] += 1;
    assert_eq!(
        draw(&camera, &mut opened, &mut canvas),
        (CacheHit::Miss, false)
    );
    scribble(&mut canvas);
    // Back home, the kept surface is the one to draw. `canvas` holds the
    // other origin's pass, so it must come back whole.
    camera.origin = home;
    assert_eq!(
        draw(&camera, &mut opened, &mut canvas),
        (CacheHit::Full, false)
    );
    assert!(canvas == fresh(&camera, &mut opened), "back home");
    scribble(&mut canvas);
    // Now it holds home's pass: only what was drawn over it comes back.
    assert_eq!(
        draw(&camera, &mut opened, &mut canvas),
        (CacheHit::Full, true)
    );
    assert!(canvas == fresh(&camera, &mut opened), "steady at home");
}

/// Pan frames that miss (jumps too far to scroll) each keep their surface,
/// so the very next step scrolls from the last of them however many came
/// before: a pan never locks the cache out of scrolling.
#[test]
fn a_step_after_consecutive_pan_misses_scrolls_at_once() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let options = RenderOptions::default();
    let viewport = (SIZE[0] as u32, SIZE[1] as u32);
    for walls in [Walls::Up, Walls::Cutaway] {
        let mut camera = centered(&lot, Zoom::Medium, 0, 1, walls);
        let mut cache = LotCache::new();
        let mut draw = |camera: &Camera, label: String| {
            draw_both(
                &mut cache,
                &opened.world,
                &lot,
                &mut opened.assets,
                camera,
                SIZE,
                viewport,
                options,
                &label,
            )
        };
        draw(&camera, format!("{walls:?} start"));
        for round in 0..3 {
            let jump = if round % 2 == 0 { 400 } else { -400 };
            for miss in 0..4 {
                camera.origin[0] += jump;
                let hit = draw(&camera, format!("{walls:?} round {round} jump {miss}"));
                assert_eq!(hit, CacheHit::Miss, "{walls:?} round {round}: a jump");
            }
            for step in 0..2 {
                camera.origin[0] -= 5;
                let hit = draw(&camera, format!("{walls:?} round {round} step {step}"));
                // A cutaway that moved with the view patches the scroll.
                let want: &[CacheHit] = match walls {
                    Walls::Cutaway => &[CacheHit::Scroll, CacheHit::Patch],
                    _ => &[CacheHit::Scroll],
                };
                assert!(
                    want.contains(&hit),
                    "{walls:?} round {round} step {step}: {hit:?} after the misses"
                );
            }
        }
    }
}

/// An edge pan of 5 pixels a frame while a held arrow key jumps the view
/// 64 pixels back every tenth frame, in Walls Up and in Cutaway, whose
/// walls follow the pointer as it sweeps the lot.
/// Every frame matches an uncached pass, and none after the first repaints
/// whole: a cutaway that changes under a scroll patches the scrolled
/// surface to the new mask.
#[test]
fn an_oscillating_edge_pan_scrolls_or_patches_every_frame() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let options = RenderOptions::default();
    let viewport = (SIZE[0] as u32, SIZE[1] as u32);
    let mut remasks = 0;
    for zoom in [Zoom::Medium, Zoom::Near] {
        for walls in [Walls::Up, Walls::Cutaway] {
            let mut camera = centered(&lot, zoom, 0, 1, walls);
            camera.focus.selected = Some(Selected {
                tile: [25, 25],
                level: 1,
                room: 1,
            });
            let mut cache = LotCache::new();
            let mut hits = Vec::new();
            for frame in 0..60 {
                if frame > 0 {
                    camera.origin[0] += if frame % 10 == 1 { 64 } else { -5 };
                }
                // The pointer sweeps the lot, moving the cutaway with it.
                let snapshot = camera;
                camera.focus.point(
                    &lot,
                    &snapshot,
                    [30 + frame * 11 % 260, 40 + frame * 7 % 170],
                );
                hits.push(draw_both(
                    &mut cache,
                    &opened.world,
                    &lot,
                    &mut opened.assets,
                    &camera,
                    SIZE,
                    viewport,
                    options,
                    &format!("{zoom:?} {walls:?} frame {frame}"),
                ));
            }
            let count = |want: CacheHit| hits.iter().filter(|&&hit| hit == want).count();
            eprintln!(
                "{zoom:?} {walls:?}: {} scrolled, {} patched, {} missed",
                count(CacheHit::Scroll),
                count(CacheHit::Patch),
                count(CacheHit::Miss)
            );
            assert!(
                !hits[1..].contains(&CacheHit::Miss),
                "{zoom:?} {walls:?}: {hits:?}"
            );
            if walls == Walls::Cutaway {
                remasks += count(CacheHit::Patch);
            }
        }
    }
    assert!(remasks > 0, "the cutaway never changed under the pan");
}

/// After a scroll whose cutaway changed, and so was patched to the new
/// mask, the cache keeps the frame's lot depth, and a redraw at the same
/// origin restores only what was drawn over the lot, matching an uncached
/// pass.
#[test]
fn a_remasked_scroll_keeps_its_depth_and_restores_partly() {
    let Some((mut opened, lot)) = house05() else {
        return;
    };
    let options = RenderOptions::default();
    let none = Highlights::default();
    let viewport = (SIZE[0] as u32, SIZE[1] as u32);
    let mut camera = centered(&lot, Zoom::Medium, 0, 1, Walls::Cutaway);
    camera.focus.selected = Some(Selected {
        tile: [25, 25],
        level: 1,
        room: 1,
    });
    let mut cache = LotCache::new();
    let mut canvas = Canvas::new(SIZE[0], SIZE[1], [0, 0, 0]);
    let full_rects = [[40, 30, 120, 150]];
    let color_rects = [[0, 180, 320, 240]];
    let draw = |cache: &mut LotCache,
                camera: &Camera,
                assets: &mut sims_render::Assets,
                dirty: Option<sims_render::DirtyRestore<'_>>,
                canvas: &mut Canvas| {
        cache.draw_lot_with_preview_options_highlights_and_dirty(
            &opened.world,
            &lot,
            assets,
            camera,
            viewport,
            None,
            options,
            &none,
            dirty,
            canvas,
        );
        cache.last_hit()
    };
    let mut remasks = 0;
    for frame in 0..60 {
        if frame > 0 {
            camera.origin[0] += if frame % 10 == 1 { 64 } else { -5 };
        }
        let snapshot = camera;
        camera.focus.point(
            &lot,
            &snapshot,
            [30 + frame * 11 % 260, 40 + frame * 7 % 170],
        );
        if draw(&mut cache, &camera, &mut opened.assets, None, &mut canvas) != CacheHit::Patch {
            continue;
        }
        remasks += 1;
        let mut fresh = Canvas::new(SIZE[0], SIZE[1], [0, 0, 0]);
        draw_lot_with_preview_and_options(
            &opened.world,
            &lot,
            &mut opened.assets,
            &camera,
            viewport,
            None,
            options,
            &mut fresh,
        );
        assert!(canvas == fresh, "frame {frame}: the remasked scroll");
        assert_eq!(
            cache.last_lot_depth(),
            Some(&fresh.depth[..]),
            "frame {frame}: lot depth"
        );
        // Something drawn over the lot after it: a person and the panel.
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let inside = |[x0, y0, x1, y1]: [i32; 4]| {
                    (x0..x1).contains(&(x as i32)) && (y0..y1).contains(&(y as i32))
                };
                let i = y * SIZE[0] + x;
                if inside(full_rects[0]) {
                    canvas.color[i] = 0x010203;
                    canvas.depth[i] = 7;
                } else if inside(color_rects[0]) {
                    canvas.color[i] = 0x040506;
                }
            }
        }
        let dirty = sims_render::DirtyRestore {
            full_rects: &full_rects,
            color_only_rects: &color_rects,
        };
        assert_eq!(
            draw(
                &mut cache,
                &camera,
                &mut opened.assets,
                Some(dirty),
                &mut canvas
            ),
            CacheHit::Full,
            "frame {frame}"
        );
        assert!(cache.last_restore_was_partial(), "frame {frame}");
        assert!(canvas == fresh, "frame {frame}: partial restore");
    }
    assert!(remasks > 0, "the cutaway never changed under the pan");
}
