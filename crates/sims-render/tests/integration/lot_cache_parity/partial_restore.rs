//! Partial tier-2 restores and deferred pans against full restores.

use super::*;

#[test]
fn partial_tier2_restore_and_deferred_pan_match_full_restore_byte_for_byte() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).expect("open house");
    let world = opened.world;
    let lot = Lot::from_world(&world)
        .expect("Lot::from_world")
        .with_floor_rotation(opened.rotation);
    let assets = &mut opened.assets;
    let options = RenderOptions::default();

    let mut partial_cache = LotCache::new();
    let mut full_cache = LotCache::new();
    let mut camera = Camera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Cutaway,
        focus: Focus::default(),
    };
    let p = camera.project_fine(camera.rotate_fine(lot.built_center()), 1, 0);
    camera.origin = [400 - p[0], 300 - p[1]];

    let mut partial_canvas = Canvas::new(800, 600, [0, 0, 0]);
    let mut full_canvas = Canvas::new(800, 600, [0, 0, 0]);
    let none = Highlights::default();

    // 1. Cold miss populates Tier-2.
    partial_cache.draw_lot_with_preview_options_highlights_and_dirty(
        &world,
        &lot,
        assets,
        &camera,
        (800, 500),
        None,
        options,
        &none,
        None,
        &mut partial_canvas,
    );
    full_cache.draw_lot_with_preview_options_and_highlights(
        &world,
        &lot,
        assets,
        &camera,
        (800, 500),
        None,
        options,
        &none,
        &mut full_canvas,
    );
    assert_eq!(partial_cache.last_hit(), CacheHit::Miss);
    assert_eq!(partial_canvas, full_canvas);

    // 2. Simulate moving characters (full_rects) + bottom HUD overlay
    //    (color_only_rects) across 3 steady frames, verifying byte-for-byte
    //    parity across color, depth, ids, pen, and rects.
    let mut prev_full_rects: Vec<[i32; 4]> = Vec::new();
    let hud_color_rects = [[0, 417, 220, 600], [0, 500, 800, 600]];
    for step in 0..3i32 {
        let char_rect = [
            180 + step * 35,
            160 + step * 20,
            240 + step * 35,
            290 + step * 20,
        ];
        let dirty = sims_render::DirtyRestore {
            full_rects: &prev_full_rects,
            color_only_rects: if step == 0 { &[] } else { &hud_color_rects },
        };
        partial_cache.draw_lot_with_preview_options_highlights_and_dirty(
            &world,
            &lot,
            assets,
            &camera,
            (800, 500),
            None,
            options,
            &none,
            Some(dirty),
            &mut partial_canvas,
        );
        full_cache.draw_lot_with_preview_options_and_highlights(
            &world,
            &lot,
            assets,
            &camera,
            (800, 500),
            None,
            options,
            &none,
            &mut full_canvas,
        );
        assert_eq!(partial_cache.last_hit(), CacheHit::Full);
        assert_eq!(
            partial_canvas.color, full_canvas.color,
            "steady color step {step}"
        );
        assert_eq!(
            partial_canvas.depth, full_canvas.depth,
            "steady depth step {step}"
        );
        assert_eq!(
            partial_canvas.ids(),
            full_canvas.ids(),
            "steady ids step {step}"
        );
        assert_eq!(
            partial_canvas, full_canvas,
            "steady full canvas step {step}"
        );

        // Dirty `partial_canvas` as people + HUD would after Pass::Lot.
        partial_canvas.set_id(Some(555));
        for y in char_rect[1]..char_rect[3] {
            for x in char_rect[0]..char_rect[2] {
                partial_canvas.plot(x, y, 42, [0xde, 0xad, step as u8]);
            }
        }
        partial_canvas.set_id(None);
        for &[x0, y0, x1, y1] in &hud_color_rects {
            for y in y0..y1 {
                for x in x0..x1 {
                    partial_canvas.color[y as usize * 800 + x as usize] = 0x0012_3456;
                }
            }
        }
        prev_full_rects = vec![char_rect];
    }

    // 3. A highlight transition patches the Tier-2 surface, restores what
    //    it patched and what was dirty, and matches a full restore
    //    byte-for-byte.
    let shown = (0..800 * 600)
        .filter_map(|i| full_canvas.id_at(i % 800, i / 800))
        .find(|id| world.objects[id].person.is_none())
        .expect("visible non-person object");
    let mut pointed = Highlights::default();
    pointed.point(&world, shown, false);
    partial_cache.draw_lot_with_preview_options_highlights_and_dirty(
        &world,
        &lot,
        assets,
        &camera,
        (800, 500),
        None,
        options,
        &pointed,
        Some(sims_render::DirtyRestore {
            full_rects: &prev_full_rects,
            color_only_rects: &hud_color_rects,
        }),
        &mut partial_canvas,
    );
    full_cache.draw_lot_with_preview_options_and_highlights(
        &world,
        &lot,
        assets,
        &camera,
        (800, 500),
        None,
        options,
        &pointed,
        &mut full_canvas,
    );
    assert_eq!(partial_cache.last_hit(), CacheHit::Patch);
    assert_eq!(full_cache.last_hit(), CacheHit::Patch);
    assert!(
        !partial_cache.last_restore_was_partial(),
        "a patch stands in for a full repaint"
    );
    assert_eq!(partial_canvas, full_canvas, "highlight transition");

    // 4. Consecutive pan misses (jumps too far to scroll) defer snapshots
    //    while keeping pixel parity, then re-cache once the camera settles
    //    for 1 frame.
    for pan in 1..=4 {
        camera.origin[0] += 412;
        partial_cache.draw_lot_with_preview_options_highlights_and_dirty(
            &world,
            &lot,
            assets,
            &camera,
            (800, 500),
            None,
            options,
            &none,
            None,
            &mut partial_canvas,
        );
        full_cache.draw_lot_with_preview_options_and_highlights(
            &world,
            &lot,
            assets,
            &camera,
            (800, 500),
            None,
            options,
            &none,
            &mut full_canvas,
        );
        assert_eq!(partial_cache.last_hit(), CacheHit::Miss);
        if pan >= 2 {
            assert!(
                partial_cache.last_lot_depth().is_none(),
                "consecutive pan frame {pan} must defer snapshot"
            );
        }
        assert_eq!(partial_canvas, full_canvas, "pan frame {pan}");
    }
    // Settle for 1 frame -> snapshots populate; next frame hits Tier-2.
    partial_cache.draw_lot_with_preview_options_and_highlights(
        &world,
        &lot,
        assets,
        &camera,
        (800, 500),
        None,
        options,
        &none,
        &mut partial_canvas,
    );
    assert_eq!(partial_cache.last_hit(), CacheHit::Miss);
    assert!(
        partial_cache.last_lot_depth().is_some(),
        "settled frame must populate Tier-2 snapshot"
    );
    assert_eq!(partial_canvas, full_canvas, "settled frame");

    partial_cache.draw_lot_with_preview_options_highlights_and_dirty(
        &world,
        &lot,
        assets,
        &camera,
        (800, 500),
        None,
        options,
        &none,
        Some(sims_render::DirtyRestore::default()),
        &mut partial_canvas,
    );
    assert_eq!(partial_cache.last_hit(), CacheHit::Full);
    assert_eq!(partial_canvas, full_canvas, "post-settle Tier-2 hit");

    // 5. Zoom transition + canvas resize stay bit-for-bit identical.
    camera.zoom = Zoom::Near;
    let mut partial_resized = Canvas::new(640, 480, [0, 0, 0]);
    let mut full_resized = Canvas::new(640, 480, [0, 0, 0]);
    partial_cache.draw_lot_with_preview_options_highlights_and_dirty(
        &world,
        &lot,
        assets,
        &camera,
        (640, 380),
        None,
        options,
        &none,
        Some(sims_render::DirtyRestore {
            full_rects: &prev_full_rects,
            color_only_rects: &hud_color_rects,
        }),
        &mut partial_resized,
    );
    full_cache.draw_lot_with_preview_options_and_highlights(
        &world,
        &lot,
        assets,
        &camera,
        (640, 380),
        None,
        options,
        &none,
        &mut full_resized,
    );
    assert_eq!(partial_cache.last_hit(), CacheHit::Miss);
    assert_eq!(partial_resized, full_resized, "zoom + resize");
}
