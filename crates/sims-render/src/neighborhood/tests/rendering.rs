//! Hover fades, the render cache and viewport framing.

use super::*;

#[test]
fn default_render_options_do_not_highlight_hovered_lot_and_fade_crossblends_565() {
    // Complete Collection 1.91 plain hover does not draw a yellow outline.
    let defaults = RenderOptions::default();
    assert!(!defaults.highlight_hovered);
    assert_eq!(defaults.hover_roof_fade, 1.0);

    // Lot with roof overhang at (0, 0) (opaque in `normal`, keyed in `roofs_off`)
    // and interior pixel at (1, 0) (blue in `normal`, red in `roofs_off`).
    let bg_rgb = [24, 120, 24];
    let roof_rgb = [200, 160, 40];
    let wall_rgb = [40, 80, 200];
    let interior_rgb = [200, 40, 40];

    let mut normal = Surface565::filled(2, 1, COLOR_KEY_565);
    normal.pixels[0] = pack_565(roof_rgb);
    normal.pixels[1] = pack_565(wall_rgb);

    let mut cutaway = Surface565::filled(2, 1, COLOR_KEY_565);
    cutaway.pixels[0] = COLOR_KEY_565;
    cutaway.pixels[1] = pack_565(interior_rgb);

    let mut lot = make_lot(5, [10, 10], normal.clone());
    lot.roofs_off = Some(cutaway.clone());
    let mut map = make_test_map(NeighborhoodKind::Unleashed, vec![lot]);
    map.backdrop = Surface565::filled(800, 600, pack_565(bg_rgb));

    // fade = 0.0 matches roof-on `normal`.
    let c0 = map.render(&RenderOptions {
        hovered_lot: Some(5),
        hover_roof_fade: 0.0,
        ..RenderOptions::default()
    });
    assert_eq!(
        unpack_rgb(c0.color[10 * 800 + 10]),
        widen_565(pack_565(roof_rgb))
    );
    assert_eq!(
        unpack_rgb(c0.color[10 * 800 + 11]),
        widen_565(pack_565(wall_rgb))
    );

    // fade = 1.0 matches `roofs_off` with zero yellow outline pixels.
    let c1 = map.render(&RenderOptions {
        hovered_lot: Some(5),
        hover_roof_fade: 1.0,
        ..RenderOptions::default()
    });
    assert_eq!(
        unpack_rgb(c1.color[10 * 800 + 10]),
        widen_565(pack_565(bg_rgb))
    );
    assert_eq!(
        unpack_rgb(c1.color[10 * 800 + 11]),
        widen_565(pack_565(interior_rgb))
    );
    assert_ne!(
        unpack_rgb(c1.color[10 * 800 + 11]),
        quantize565(DEFAULT_HIGHLIGHT_RGB),
        "default hover must not draw a yellow outline"
    );

    // fade = 0.5 blends interior pixel AND dissolves overhanging roof into backdrop.
    let mid_opts = RenderOptions {
        hovered_lot: Some(5),
        hover_roof_fade: 0.5,
        ..RenderOptions::default()
    };
    let cmid = map.render(&mid_opts);
    let alpha = fade_to_alpha(0.5);
    assert_eq!(
        unpack_rgb(cmid.color[10 * 800 + 10]),
        blend565(
            widen_565(pack_565(bg_rgb)),
            widen_565(pack_565(roof_rgb)),
            alpha
        )
    );
    assert_eq!(
        unpack_rgb(cmid.color[10 * 800 + 11]),
        blend565(
            widen_565(pack_565(interior_rgb)),
            widen_565(pack_565(wall_rgb)),
            alpha
        )
    );
    // Mid-fade picking agrees with Canvas::id_at on both overhanging and interior pixels.
    assert_eq!(cmid.id_at(10, 10), Some(5));
    assert_eq!(map.hit_test_with_options(&mid_opts, [10, 10]), Some(5));
    assert_eq!(cmid.id_at(11, 10), Some(5));
    assert_eq!(map.hit_test_with_options(&mid_opts, [11, 10]), Some(5));
}

#[test]
fn hover_fade_state_ramps_300ms_reverses_mid_fade_and_tracks_multiple_lots() {
    let mut state = HoverFadeState::new();
    assert_eq!(state.hovered(), None);
    assert!(!state.is_animating(0));

    // Hover lot 5 at t=1000 ms -> ramps 0.0 -> 1.0 over 300 ms.
    state.set_hovered(Some(5), 1000);
    assert_eq!(state.hovered(), Some(5));
    assert!(state.is_animating(1000));
    assert!((state.fade_for(5, 1000) - 0.0).abs() < 1e-6);
    assert!((state.fade_for(5, 1150) - 0.5).abs() < 1e-6);
    assert!((state.fade_for(5, 1300) - 1.0).abs() < 1e-6);
    assert!(!state.is_animating(1300));

    // Switch hover mid-fade: move from lot 5 (fade 1.0) to lot 6 at t=2000,
    // then reverse off lot 6 at t=2120 (fade 0.4) -> lot 6 continues smoothly
    // from 0.4 -> 0.0 over 300 ms without popping.
    state.set_hovered(Some(6), 2000);
    assert!((state.fade_for(5, 2150) - 0.5).abs() < 1e-6);
    assert!((state.fade_for(6, 2150) - 0.5).abs() < 1e-6);

    let mut opts = RenderOptions::default();
    state.apply_to(&mut opts, 2150);
    assert_eq!(opts.hovered_lot, Some(6));
    assert!((opts.hover_roof_fade - 0.5).abs() < 1e-6);
    assert!((opts.lot_roof_fades[&5] - 0.5).abs() < 1e-6);
    assert!((opts.lot_roof_fades[&6] - 0.5).abs() < 1e-6);

    state.set_hovered(None, 2120);
    assert!((state.fade_for(6, 2120) - 0.4).abs() < 1e-5);
    assert!((state.fade_for(6, 2270) - 0.2).abs() < 1e-5);
    assert!((state.fade_for(6, 2420) - 0.0).abs() < 1e-6);
    state.prune(2420);
    assert!(!state.is_animating(2420));
}

#[test]
fn brighten_highlight_lut_matches_uncached_for_all_65536_pixels() {
    let lut = brighten_highlight_lut();
    for p in 0..=u16::MAX {
        assert_eq!(
            lut[usize::from(p)],
            brighten_565_uncached(p, 1.0, HIGHLIGHT_Y_OFFSET),
            "LUT mismatch at 5-6-5 pixel 0x{p:04x}"
        );
    }
}

#[test]
fn render_cache_matches_uncached_across_overhanging_fades_overlaps_and_mutations() {
    let mut lot_a = make_lot(
        1,
        [20, 20],
        Surface565::filled(12, 12, pack_565([200, 40, 40])),
    );
    let mut cutaway_a = Surface565::filled(12, 12, COLOR_KEY_565);
    for y in 4..10 {
        for x in 4..10 {
            cutaway_a.pixels[y * 12 + x] = pack_565([40, 180, 40]);
        }
    }
    lot_a.roofs_off = Some(cutaway_a);

    // Lot B overlaps Lot A in Z-order (drawn after Lot A).
    let lot_b = make_lot(
        2,
        [26, 26],
        Surface565::filled(10, 10, pack_565([40, 60, 220])),
    );
    // Lot C is disjoint from A and B (stays in static base layer).
    let lot_c = make_lot(
        3,
        [100, 100],
        Surface565::filled(10, 10, pack_565([220, 200, 40])),
    );

    let mut map = make_test_map(NeighborhoodKind::Unleashed, vec![lot_a, lot_b, lot_c]);
    let mut cached_canvas = Canvas::new(800, 600, [0, 0, 0]);
    let mut uncached_canvas = Canvas::new(800, 600, [0, 0, 0]);

    for &(fade, highlight) in &[(0.0, false), (0.35, false), (0.65, true), (1.0, true)] {
        let opts = RenderOptions {
            hovered_lot: Some(1),
            hover_roofs_off: true,
            hover_roof_fade: fade,
            highlight_hovered: highlight,
            ..RenderOptions::default()
        };
        map.render_into(&mut cached_canvas, &opts);
        map.render_into_uncached(&mut uncached_canvas, &opts);
        assert_eq!(
            cached_canvas.color, uncached_canvas.color,
            "fade={fade} hl={highlight}"
        );
        assert_eq!(
            cached_canvas.depth, uncached_canvas.depth,
            "fade={fade} hl={highlight}"
        );
        assert_eq!(
            cached_canvas.ids(),
            uncached_canvas.ids(),
            "fade={fade} hl={highlight}"
        );
    }

    // Mutate both a static lot and the hovered lot in place: fingerprints must invalidate.
    map.lots[2].normal.pixels[0] = pack_565([16, 240, 240]);
    map.lots[0].normal.pixels[0] = pack_565([240, 16, 240]);
    let opts = RenderOptions {
        hovered_lot: Some(1),
        hover_roofs_off: true,
        hover_roof_fade: 0.5,
        highlight_hovered: true,
        ..RenderOptions::default()
    };
    map.render_into(&mut cached_canvas, &opts);
    map.render_into_uncached(&mut uncached_canvas, &opts);
    assert_eq!(cached_canvas.color, uncached_canvas.color);
    assert_eq!(cached_canvas.depth, uncached_canvas.depth);
    assert_eq!(cached_canvas.ids(), uncached_canvas.ids());
}

#[test]
fn render_cache_rejects_fingerprint_collisions_and_handles_duplicate_lot_ids() {
    let zeros = Surface565 {
        width: 16,
        height: 1,
        pixels: vec![0u16; 16],
    };
    let colliding = Surface565 {
        width: 16,
        height: 1,
        pixels: vec![1, 0, 0, 0, 42237, 49783, 8413, 2659, 0, 0, 0, 0, 0, 0, 0, 0],
    };
    assert_eq!(
        fingerprint_surface(&zeros),
        fingerprint_surface(&colliding),
        "regression pair must collide on SurfaceFingerprint"
    );

    let mut map = make_test_map(
        NeighborhoodKind::Unleashed,
        vec![
            make_lot(1, [20, 20], zeros.clone()),
            make_lot(1, [20, 30], colliding.clone()),
        ],
    );
    let mut cached = Canvas::new(800, 600, [0, 0, 0]);
    let mut uncached = Canvas::new(800, 600, [0, 0, 0]);

    // Test both unhighlighted static base-layer caching and highlighted surface caching.
    for highlight in [false, true] {
        let mut opts = RenderOptions::default();
        if highlight {
            opts.highlighted_lots.insert(1);
        }
        map.lots[0].normal = zeros.clone();
        map.render_into(&mut cached, &opts);
        map.render_into_uncached(&mut uncached, &opts);
        assert_eq!(cached.color, uncached.color, "initial hl={highlight}");
        assert_eq!(cached.ids(), uncached.ids(), "initial hl={highlight}");

        // Swap lot 0 from `zeros` to the colliding surface: must NOT reuse stale cache.
        map.lots[0].normal = colliding.clone();
        map.render_into(&mut cached, &opts);
        map.render_into_uncached(&mut uncached, &opts);
        assert_eq!(cached.color, uncached.color, "colliding hl={highlight}");
        assert_eq!(cached.ids(), uncached.ids(), "colliding hl={highlight}");
    }
}

#[test]
fn invalid_normal_surface_does_not_hide_valid_cutaway_from_overlap_exclusion() {
    let mut dynamic_lot = make_lot(
        1,
        [20, 20],
        Surface565 {
            width: usize::MAX,
            height: 1,
            pixels: Vec::new(),
        },
    );
    dynamic_lot.roofs_off = Some(Surface565::filled(12, 12, pack_565([40, 200, 40])));

    // Later static lot overlapping dynamic_lot's valid cutaway at [20..32, 20..32].
    let later_static = make_lot(
        2,
        [24, 24],
        Surface565::filled(10, 10, pack_565([220, 40, 40])),
    );

    let map = make_test_map(NeighborhoodKind::Unleashed, vec![dynamic_lot, later_static]);
    let opts = RenderOptions {
        hovered_lot: Some(1),
        hover_roofs_off: true,
        hover_roof_fade: 0.5,
        ..RenderOptions::default()
    };
    let mut cached = Canvas::new(800, 600, [0, 0, 0]);
    let mut uncached = Canvas::new(800, 600, [0, 0, 0]);
    map.render_into(&mut cached, &opts);
    map.render_into_uncached(&mut uncached, &opts);
    assert_eq!(cached.color, uncached.color);
    assert_eq!(cached.depth, uncached.depth);
    assert_eq!(cached.ids(), uncached.ids());
}

#[test]
fn arbitrary_viewport_framing_cached_matches_uncached_and_eliminates_black_voids() {
    // Build a synthetic 1024×768 frame mirroring `dlgframe_1024x768.bmp`:
    // royal-blue outer surround, raised bevel, inner drop shadow on right & bottom,
    // and COLOR_KEY_565 magenta inside the [112..912, 84..684) cutout.
    let bg_565 = pack_565([0, 20, 108]);
    let bevel_565 = pack_565([48, 60, 152]);
    let shadow_565 = pack_565([0, 8, 48]);
    let mut frame = Surface565::filled(1024, 768, bg_565);
    for y in 0..768 {
        for x in 0..1024 {
            if !(16..1008).contains(&x) || !(16..752).contains(&y) {
                frame.pixels[y * 1024 + x] = bevel_565;
            } else if (112..912).contains(&x) && (84..684).contains(&y) {
                frame.pixels[y * 1024 + x] = COLOR_KEY_565;
            } else if ((912..936).contains(&x) && (84..708).contains(&y))
                || ((112..936).contains(&x) && (684..708).contains(&y))
            {
                frame.pixels[y * 1024 + x] = shadow_565;
            }
        }
    }

    let lot = make_lot(
        5,
        [40, 40],
        Surface565::filled(20, 20, pack_565([200, 180, 40])),
    );
    let mut map = make_test_map(NeighborhoodKind::StudioTown, vec![lot]);
    map.large_frame = Some(frame);

    let magenta_packed = widen_565_packed(COLOR_KEY_565);
    for viewport in [
        [800, 800],
        [950, 700],
        [1024, 860],
        [1440, 768],
        [1600, 900],
    ] {
        let [vw, vh] = viewport;
        let [ox, oy] = map.map_origin_for(viewport);
        let opts = RenderOptions {
            viewport,
            ..RenderOptions::default()
        };
        let mut cached = Canvas::new(vw as usize, vh as usize, [0, 0, 0]);
        let mut uncached = Canvas::new(vw as usize, vh as usize, [0, 0, 0]);
        map.render_into(&mut cached, &opts);
        map.render_into_uncached(&mut uncached, &opts);
        assert_eq!(
            cached.color, uncached.color,
            "cached != uncached at {viewport:?}"
        );
        assert_eq!(
            cached.depth, uncached.depth,
            "depth mismatch at {viewport:?}"
        );
        assert_eq!(cached.ids(), uncached.ids(), "ids mismatch at {viewport:?}");

        // Every outer margin pixel must be non-black and non-magenta.
        for y in 0..vh as i32 {
            for x in 0..vw as i32 {
                if x >= ox && x < ox + 800 && y >= oy && y < oy + 600 {
                    continue;
                }
                let px = cached.color[y as usize * vw as usize + x as usize];
                assert_ne!(px, 0, "black outer void at ({x}, {y}) in {viewport:?}");
                assert_ne!(
                    px, magenta_packed,
                    "magenta cutout leaked at ({x}, {y}) in {viewport:?}"
                );
            }
        }

        // Inner drop shadow right of map must darken below the outer field.
        if vw >= 950 {
            let shadow_px =
                unpack_rgb(cached.color[(oy + 300) as usize * vw as usize + (ox + 804) as usize]);
            let field_px = unpack_rgb(
                cached.color[(oy + 300) as usize * vw as usize + (ox - 24).max(20) as usize],
            );
            assert!(
                shadow_px[2] < field_px[2],
                "expected drop shadow right of map at {viewport:?}: shadow={shadow_px:?}, field={field_px:?}"
            );
        }

        // Lot hit-test agrees with Canvas::id_at.
        let p = [ox + 45, oy + 45];
        assert_eq!(map.hit_test(viewport, p), Some(5));
        assert_eq!(cached.id_at(p[0], p[1]), Some(5));
    }

    // Cache must invalidate when `large_frame` changes at tall-only 800×800.
    let tall_opts = RenderOptions {
        viewport: [800, 800],
        ..RenderOptions::default()
    };
    let before = map.render(&tall_opts);
    map.large_frame = Some(Surface565::filled(1024, 768, pack_565([40, 80, 160])));
    let after = map.render(&tall_opts);
    assert_ne!(before.color[50 * 800 + 400], after.color[50 * 800 + 400]);

    // Fallback when `large_frame` is None still paints royal-blue surround with 0 black margins.
    map.large_frame = None;
    for viewport in [[800, 800], [1440, 768]] {
        let [vw, vh] = viewport;
        let [ox, oy] = map.map_origin_for(viewport);
        let opts = RenderOptions {
            viewport,
            ..RenderOptions::default()
        };
        let mut cached = Canvas::new(vw as usize, vh as usize, [0, 0, 0]);
        let mut uncached = Canvas::new(vw as usize, vh as usize, [0, 0, 0]);
        map.render_into(&mut cached, &opts);
        map.render_into_uncached(&mut uncached, &opts);
        assert_eq!(cached.color, uncached.color);
        for y in 0..vh as i32 {
            for x in 0..vw as i32 {
                if x >= ox && x < ox + 800 && y >= oy && y < oy + 600 {
                    continue;
                }
                assert_ne!(
                    cached.color[y as usize * vw as usize + x as usize],
                    0,
                    "fallback black void at ({x}, {y}) in {viewport:?}"
                );
            }
        }
    }

    // Truncated/short pixel storage must return cleanly without panicking.
    let mut short_canvas = Canvas::new(800, 800, [0, 0, 0]);
    short_canvas.color.truncate(800 * 700);
    let opts_800x800 = RenderOptions {
        viewport: [800, 800],
        ..RenderOptions::default()
    };
    map.render_into(&mut short_canvas, &opts_800x800);
    map.render_into_uncached(&mut short_canvas, &opts_800x800);
}
