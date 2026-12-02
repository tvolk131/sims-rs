//! Moving sprites, censor passes, UI effects and tier-2 partial restores.

use super::*;

#[test]
fn moving_sprites_render_after_3d_people_and_censor_pass() {
    use sims_vm::{HeadlineIcon, UiEffectEvent};

    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let install = sims_content::Install::detect(&root).expect("detect install");
    let user_dir = install.file("UserData").expect("user data");
    let neighborhood = sims_content::Neighborhood::open(&user_dir).expect("neighborhood");
    let houses = neighborhood.houses().expect("neighborhood houses");
    let house = houses
        .iter()
        .find(|&(&num, _)| neighborhood.family_in(num).is_some())
        .map(|(_, path)| path.clone())
        .expect("an occupied neighborhood house");

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }

    let mut game = Game::open(&Options {
        install: root,
        house,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("open");
    assert!(!game.open_pack_mode, "must exercise the 3D people pipeline");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    let _ = game.apply(Move::ZoomIn);
    let _ = game.apply(Move::ZoomIn);
    let _ = game.run(40);

    let person = game.lot.world().selected().expect("selected Sim");
    if let Some(pos) = game.lot.world().objects.get(&person).map(|o| o.position) {
        game.view.camera.origin = [0, 0];
        let screen = sims_render::object_screen(&game.view.camera, &game.lot_shape, pos);
        game.view.camera.origin = [400 - screen[0], 300 - screen[1]];
    }

    // 1. Baseline 3D render without censor or moving sprites.
    let baseline = game.render().clone();
    let person_bounds = game
        .people_ids
        .bounds_of(person)
        .expect("3D person must draw into people_ids");
    let base_person_id_pixels: usize = (person_bounds[1]..person_bounds[3])
        .flat_map(|y| (person_bounds[0]..person_bounds[2]).map(move |x| (x, y)))
        .filter(|&(x, y)| game.people_ids.id_at(x, y) == Some(person))
        .count();
    assert!(base_person_id_pixels > 0);

    // Pick a real non-person visible object not currently overlapping the person
    // so we can place it in the person's hand slot (`slots[1]`).
    let held_id = game
        .lot
        .world()
        .objects
        .iter()
        .find_map(|(&id, obj)| {
            if id == person || obj.person.is_some() {
                return None;
            }
            let rect = baseline.drawn(id)?;
            if rect[0] < person_bounds[2]
                && rect[2] > person_bounds[0]
                && rect[1] < person_bounds[3]
                && rect[3] > person_bounds[1]
            {
                return None;
            }
            Some(id)
        })
        .expect("non-person visible object to hold");

    // 2. Enable all censor boxes (`data[30] = 0x80` -> mask `0x7f`) without
    // moving sprites yet.
    patch_world(&mut game, |world| {
        let p = world
            .objects
            .get_mut(&person)
            .and_then(|o| o.person.as_mut())
            .expect("person");
        if p.data.len() <= 30 {
            p.data.resize(31, 0);
        }
        p.data[30] = 0x80;
    });
    game.restore_generation += 1;
    let censored_only = game.render().clone();
    assert_ne!(
        censored_only.color, baseline.color,
        "censor mosaic must render over the censored 3D person"
    );

    // 3. Independently verify headline output without moving any lot object.
    game.keep_ui_effects(vec![UiEffectEvent::Headline {
        target: person,
        backdrop: 100,
        icon: HeadlineIcon::Sprite(805),
        overlay: 0,
        always_visible: true,
        frames: 1,
        frame: 0,
        step: 1,
    }]);
    let censored_and_headline = game.render().clone();
    assert_ne!(
        censored_and_headline.color, censored_only.color,
        "person headline must composite in the post-censor moving 2D sprite pass"
    );
    game.hud.clear_overheads();

    // 4. Place `held_id` into the person's hand slot (`slots[1]`) so the
    // post-censor moving 2D sprite pass (`0x4b3532` -> `0x4aa1d7`) draws it
    // over both the 3D person and the censor mosaic.
    patch_world(&mut game, |world| {
        let p_obj = world.objects.get_mut(&person).expect("person obj");
        if p_obj.slots.len() <= 1 {
            p_obj.slots.resize(
                2,
                sims_formats::saved_objects::Slot {
                    unknown: 0,
                    object: 0,
                },
            );
        }
        p_obj.slots[1].object = held_id as i16;
        let held = world.objects.get_mut(&held_id).expect("held obj");
        if held.data.len() <= 3 {
            held.data.resize(4, 0);
        }
        held.data[2] = person as i16;
        held.data[3] = 1;
    });

    // 4a. Full-view redraw (`0x4a8de6`: `!last_restore_was_partial()`): the
    // moving 2D sprite pass (`0x4a94ab` -> `0x4aa1d7`) runs BEFORE the censor
    // mosaic (`0x4a8e42` -> `0x4a8e6c`), so censor depth-tests against
    // `lot_depth` updated with closer moving-sprite depth and averages any
    // moving-sprite pixels behind the censor plane into its 8x8 blocks.
    game.restore_generation += 1;
    let censored_and_held_full = game.render().clone();
    assert!(
        !game.lot_cache.last_restore_was_partial(),
        "first render after world patch must take the full-view redraw path (`0x4a8de6`)"
    );
    let held_rect = censored_and_held_full
        .drawn(held_id)
        .expect("held object must be drawn by the moving 2D sprite pass");
    assert!(
        game.people_ids.bounds_of(held_id).is_none(),
        "people_ids must be captured before moving 2D sprites draw so held sprites never pollute people_ids"
    );
    let post_person_id_pixels: usize = (person_bounds[1]..person_bounds[3])
        .flat_map(|y| (person_bounds[0]..person_bounds[2]).map(move |x| (x, y)))
        .filter(|&(x, y)| game.people_ids.id_at(x, y) == Some(person))
        .count();
    assert_eq!(
        post_person_id_pixels, base_person_id_pixels,
        "moving 2D sprites must not occlude or overwrite 3D person pixels before people_ids capture"
    );

    // 4b. Dirty-rect redraw (`0x4b3489`: `last_restore_was_partial()`): with no
    // static lot change, bumping `restore_generation` re-enters the partial
    // dirty-rect path where censor (`0x4b3510`) runs BEFORE moving 2D sprites
    // (`0x4b3532`), so drawing `held_id` onto the post-censor `censored_only`
    // canvas must match `censored_and_held_dirty` pixel for pixel on overlap.
    game.restore_generation += 1;
    let censored_and_held_dirty = game.render().clone();
    assert!(
        game.lot_cache.last_restore_was_partial(),
        "second render with unchanged static lot must take the dirty-rect redraw path (`0x4b3489`)"
    );
    let attach = game
        .held_attach()
        .get(&person)
        .copied()
        .expect("person attach points");
    let mut expected_post_censor = censored_only.clone();
    let render_options = game.render_options();
    let world = game.lot.world();
    let _ = sims_render::draw_held_by_highlighted(
        world,
        &game.lot_shape,
        &mut game.assets,
        &game.view.camera,
        render_options,
        person,
        attach,
        &std::collections::BTreeSet::new(),
        &sims_render::Highlights::default(),
        &mut expected_post_censor,
    );
    let width = censored_and_held_dirty.width;
    let mut overlap_pixels = 0usize;
    let mut full_vs_dirty_diffs = 0usize;
    for y in held_rect[1].max(0)..held_rect[3].min(censored_and_held_dirty.height as i32) {
        for x in held_rect[0].max(0)..held_rect[2].min(width as i32) {
            if censored_and_held_dirty.id_at(x, y) != Some(held_id) {
                continue;
            }
            let idx = y as usize * width + x as usize;
            if censored_only.color[idx] != baseline.color[idx] {
                overlap_pixels += 1;
                assert_eq!(
                    censored_and_held_dirty.color[idx], expected_post_censor.color[idx],
                    "dirty-rect held sprite pixel ({x}, {y}) overlapping the censor mosaic must render after censor (`0x4b3510` -> `0x4b3532`)"
                );
                if censored_and_held_full.color[idx] != censored_and_held_dirty.color[idx] {
                    full_vs_dirty_diffs += 1;
                }
            }
        }
    }
    assert!(
        overlap_pixels > 0,
        "held object in slots[1] must overlap at least one censored pixel to verify censor-vs-moving-sprite order"
    );
    // In full-view redraws (`0x4a8de6`), censor averages and writes over the
    // canvas after moving 2D sprites (`0x4a94ab` -> `0x4a8e6c`), producing
    // distinct mosaic pixels inside the held-sprite overlap region.
    assert!(
        full_vs_dirty_diffs > 0,
        "full-view (`0x4a8de6`) and dirty-rect (`0x4b3489`) censor orders must produce distinct pixels inside the held-sprite overlap region"
    );
}

#[test]
fn full_view_censor_depth_shadow_mosaics_visible_sim_pixels_and_preserves_foreground_sprites() {
    use sims_render::{Camera, Canvas, Censored, Walls, Zoom, pack_rgb, unpack_rgb};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    let lot = &game.lot_shape;
    let pos = [10 * 16 + 8, 10 * 16 + 8, 1];
    let base_cam = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: sims_render::Focus::default(),
    };
    let screen0 = sims_render::object_screen(&base_cam, lot, pos);
    let camera = Camera {
        origin: [32 - screen0[0], 32 - screen0[1]],
        ..base_cam
    };
    let w = 64usize;
    let h = 64usize;
    let n = w * h;

    // Static lot sits far behind the Sim (`EMPTY_DEPTH - 10`).
    let far_lot = sims_render::EMPTY_DEPTH - 10;
    let lot_depth = vec![far_lot; n];

    // At tile (10, 10) near zoom, the Sim's censor plane depth sits well inside
    // `(100, far_lot - 20)`, so `mesh_depth = 5 < fg_depth = 10 < behind_mesh_fg = 20`
    // are all in front of the censor plane (`<= plane_depth`), while
    // `bg_depth = far_lot - 5` is strictly behind (`> plane_depth`).
    let cy = 32usize;
    let mesh_depth = 5u16;
    let fg_depth = 10u16;
    let behind_mesh_fg = 20u16;
    let bg_depth = far_lot - 5;

    let idx_untouched = cy * w + 32; // untouched 3D person pixel
    let idx_fg_closer = cy * w + 33; // winning moving sprite in front of censor plane
    let idx_behind_mesh_fg = cy * w + 34; // mesh < sprite <= censor_plane < static_lot (Sim pixel stays visible!)
    let idx_color_only = cy * w + 35; // kind-7 color-only draw over 3D person
    let idx_bg_sprite = cy * w + 36; // moving sprite behind censor plane
    let idx_fg_equal = cy * w + 37; // winning equal-depth identical-color foreground sprite

    let person_px = pack_rgb([10, 20, 30]);
    let fg_closer_px = pack_rgb([240, 20, 20]);
    let color_only_px = pack_rgb([240, 240, 20]);
    let bg_sprite_px = pack_rgb([20, 20, 240]);

    let mut canvas = Canvas::new(w, h, [10, 20, 30]);
    canvas.depth.fill(far_lot);
    // Simulate 3D person mesh depth on untouched, behind-mesh-sprite, equal-depth, and color-only pixels.
    canvas.depth[idx_untouched] = mesh_depth;
    canvas.depth[idx_behind_mesh_fg] = mesh_depth;
    canvas.depth[idx_color_only] = mesh_depth;
    canvas.depth[idx_fg_equal] = fg_depth;
    canvas.color[idx_color_only] = color_only_px; // color-only draw: no censor depth write

    canvas.begin_censor_depth_tracking(&lot_depth);
    let dot = |rgb: [u8; 3]| sims_render::Image {
        width: 1,
        height: 1,
        rgba: vec![rgb[0], rgb[1], rgb[2], 255],
        depth: None,
    };
    canvas.draw(&dot([240, 20, 20]), [33, cy as i32], false, |_, _, _| {
        i32::from(fg_depth)
    });
    canvas.draw(&dot([20, 240, 20]), [34, cy as i32], false, |_, _, _| {
        i32::from(behind_mesh_fg)
    });
    canvas.draw(&dot([20, 20, 240]), [36, cy as i32], false, |_, _, _| {
        i32::from(bg_depth)
    });
    canvas.draw(&dot([10, 20, 30]), [37, cy as i32], false, |_, _, _| {
        i32::from(fg_depth)
    });

    let shadow_depth = canvas.take_censor_depth().expect("censor depth");
    assert_eq!(
        shadow_depth[idx_untouched], far_lot,
        "untouched 3D person pixel must stay at static lot depth so censor mosaics it"
    );
    assert_eq!(
        shadow_depth[idx_color_only], far_lot,
        "color-only draw over a 3D person must not promote 3D person depth into censor depth"
    );
    assert_eq!(
        shadow_depth[idx_fg_closer], fg_depth,
        "winning foreground moving sprite must update shadow censor depth"
    );
    assert_eq!(
        shadow_depth[idx_fg_equal], fg_depth,
        "winning equal-depth identical-color foreground sprite must update shadow censor depth"
    );
    assert_eq!(
        shadow_depth[idx_behind_mesh_fg], far_lot,
        "occluded sprite ordered mesh < sprite <= censor_plane must leave shadow censor depth at static lot so the visible Sim pixel is mosaicked"
    );
    assert_eq!(
        canvas.color[idx_behind_mesh_fg], person_px,
        "3D mesh color in front of behind-mesh sprite must stay intact on main canvas before censoring"
    );
    assert_eq!(
        shadow_depth[idx_bg_sprite], bg_depth,
        "background moving sprite must record its sprite depth"
    );

    let censored = [Censored {
        id: 10,
        bounds: Some([28.0, 28.0, 40.0, 40.0]),
        position: [pos[0] as f32, pos[1] as f32, 0.0],
        level: 1,
    }];
    let mut rects = Vec::new();
    sims_render::draw_censor(
        lot,
        &camera,
        (w as u32, h as u32),
        &censored,
        &shadow_depth,
        || 8, // zero noise (`(8 & 15) - 8 == 0`)
        &mut canvas,
        &mut rects,
    );

    assert_eq!(
        unpack_rgb(canvas.color[idx_fg_closer]),
        unpack_rgb(fg_closer_px),
        "strictly-closer foreground moving sprite must remain unmosaicked"
    );
    assert_eq!(
        unpack_rgb(canvas.color[idx_fg_equal]),
        unpack_rgb(person_px),
        "winning equal-depth identical-color foreground sprite must remain unmosaicked"
    );
    assert_ne!(
        unpack_rgb(canvas.color[idx_behind_mesh_fg]),
        unpack_rgb(person_px),
        "visible Sim pixel in front of an occluded sprite must be mosaicked, never left uncensored"
    );
    assert_ne!(
        unpack_rgb(canvas.color[idx_color_only]),
        unpack_rgb(color_only_px),
        "color-only draw over a 3D person must be averaged into the mosaic rather than excluded by 3D person depth"
    );
    assert_ne!(
        unpack_rgb(canvas.color[idx_bg_sprite]),
        unpack_rgb(bg_sprite_px),
        "moving sprite strictly behind the censor plane must be averaged into the mosaic"
    );
}

#[test]
fn keep_ui_effects_filters_headline_steps_and_tier2_restores_overheads_cleanly() {
    use sims_vm::{HeadlineIcon, UiEffectEvent};

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut partial = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    let mut reference = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    for g in [&mut partial, &mut reference] {
        g.resize([800, 600]);
        g.set_mode(Mode::Live);
    }
    let person = partial
        .lot
        .world()
        .selected()
        .or_else(|| partial.lot.world().people.first().copied())
        .expect("a person in open-pack");

    // Record a headline, then feed 12 HeadlineStep events alongside a real Overhead event:
    // HeadlineStep must advance the animation frame without crowding the bounded ui_effects queue.
    patch_world(&mut partial, |w| {
        w.headlines.insert(
            person,
            sims_sim::Headline {
                priority: 1,
                duration: -1,
            },
        );
    });
    let mut batch = vec![
        UiEffectEvent::Overhead { person, value: -10 },
        UiEffectEvent::Headline {
            target: person,
            backdrop: 0,
            icon: HeadlineIcon::Sprite(805),
            overlay: 0,
            always_visible: true,
            frames: 3,
            frame: 0,
            step: 1,
        },
    ];
    for _ in 0..12 {
        batch.push(UiEffectEvent::HeadlineStep { target: person });
    }
    partial.keep_ui_effects(batch);
    assert_eq!(
        partial.ui_effects.len(),
        2,
        "HeadlineStep must not be stored in the bounded external ui_effects queue"
    );
    assert_eq!(
        partial
            .hud
            .person_headline_for_draw(person, Some(person))
            .and_then(|h| h.icon),
        Some(sims_render::HeadlineIconDraw::Sprite { id: 805, frame: 1 }),
        "12 HeadlineStep events must advance the headline animation frame from 0 to 1"
    );

    // Same-tick overwrite via keep_ui_effects replaces the active headline presentation cleanly.
    partial.keep_ui_effects(vec![
        UiEffectEvent::Headline {
            target: person,
            backdrop: 100,
            icon: HeadlineIcon::Sprite(806),
            overlay: 0,
            always_visible: true,
            frames: 1,
            frame: 0,
            step: 1,
        },
        UiEffectEvent::Headline {
            target: person,
            backdrop: 101,
            icon: HeadlineIcon::Picture(0x1234),
            overlay: 103,
            always_visible: true,
            frames: 1,
            frame: 0,
            step: 1,
        },
    ]);
    assert_eq!(
        partial.hud.person_headline_for_draw(person, Some(person)),
        Some(sims_render::HeadlineDraw {
            backdrop: 101,
            icon: Some(sims_render::HeadlineIconDraw::Picture(0x1234)),
            overlay: 103,
        })
    );

    // Intentional co-op snapshot limitation: clear_overheads() drops indefinite (-1)
    // HUD headline state, subsequent HeadlineStep events are clean no-ops, and a fresh
    // Headline event recreates it without disturbing world.headlines.
    partial.hud.clear_overheads();
    assert_eq!(
        partial.hud.person_headline_for_draw(person, Some(person)),
        None
    );
    partial.keep_ui_effects(vec![UiEffectEvent::HeadlineStep { target: person }]);
    assert_eq!(
        partial.hud.person_headline_for_draw(person, Some(person)),
        None
    );
    partial.keep_ui_effects(vec![UiEffectEvent::Headline {
        target: person,
        backdrop: 0,
        icon: HeadlineIcon::Sprite(805),
        overlay: 0,
        always_visible: true,
        frames: 1,
        frame: 0,
        step: 1,
    }]);
    assert!(
        partial
            .hud
            .person_headline_for_draw(person, Some(person))
            .is_some()
    );

    // Tier-2 partial restore parity as an overhead expense box appears and disappears.
    partial.hud.clear_overheads();
    let baseline = partial.render().clone();
    reference.invalidate_lot_cache_surface();
    let ref_base = reference.render().clone();
    assert_eq!(baseline.color, ref_base.color);
    assert_eq!(baseline.depth, ref_base.depth);

    for g in [&mut partial, &mut reference] {
        g.keep_ui_effects(vec![UiEffectEvent::Overhead { person, value: -10 }]);
    }
    let p_shown = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "showing an overhead box on a steady lot must take the Tier-2 partial restore path"
    );
    reference.invalidate_lot_cache_surface();
    let r_shown = reference.render().clone();
    assert_eq!(p_shown.color, r_shown.color, "color with overhead shown");
    assert_eq!(p_shown.depth, r_shown.depth, "depth with overhead shown");
    assert_eq!(p_shown.ids(), r_shown.ids(), "ids with overhead shown");

    for g in [&mut partial, &mut reference] {
        g.hud.clear_overheads();
    }
    let p_cleared = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "clearing an overhead box on a steady lot must take the Tier-2 partial restore path"
    );
    reference.invalidate_lot_cache_surface();
    let r_cleared = reference.render().clone();
    assert_eq!(
        p_cleared.color, r_cleared.color,
        "Tier-2 restore must leave zero stale pixels after overhead disappears"
    );
    assert_eq!(p_cleared.depth, r_cleared.depth);
    assert_eq!(p_cleared.ids(), r_cleared.ids());
}

#[test]
fn tier2_partial_restore_parity_for_headlines_and_overhead_money_boxes() {
    use sims_vm::{HeadlineIcon, UiEffectEvent};

    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let install = sims_content::Install::detect(&root).expect("detect install");
    let user_dir = install.file("UserData").expect("user data");
    let neighborhood = sims_content::Neighborhood::open(&user_dir).expect("neighborhood");
    let houses = neighborhood.houses().expect("neighborhood houses");
    let house = houses
        .iter()
        .find(|&(&num, _)| neighborhood.family_in(num).is_some())
        .map(|(_, path)| path.clone())
        .expect("an occupied neighborhood house");

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }

    let opts = || Options {
        install: root.clone(),
        house: house.clone(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    };
    let mut partial = Game::open(&opts()).expect("open partial");
    let mut reference = Game::open(&opts()).expect("open reference");
    for g in [&mut partial, &mut reference] {
        g.resize([800, 600]);
        g.set_mode(Mode::Live);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.run(40);
        // Center directly on the selected Sim so both skill bar and overhead box are on screen.
        if let Some(id) = g.lot.world().selected()
            && let Some(pos) = g.lot.world().objects.get(&id).map(|o| o.position)
        {
            g.view.camera.origin = [0, 0];
            let screen = sims_render::object_screen(&g.view.camera, &g.lot_shape, pos);
            g.view.camera.origin = [400 - screen[0], 300 - screen[1]];
        }
    }
    let person = partial.lot.world().selected().expect("selected Sim");

    // 1. Warm Tier-2 cache baseline before showing either headline or overhead.
    let baseline = partial.render().clone();
    reference.invalidate_lot_cache_surface();
    let ref_baseline = reference.render().clone();
    assert_eq!(baseline.color, ref_baseline.color);
    assert_eq!(baseline.depth, ref_baseline.depth);
    assert_eq!(baseline.ids(), ref_baseline.ids());

    // 2. Show ONLY the floating skill-progress bar (SPR# 805) with short duration (10 ticks):
    // must draw visible color AND depth pixels on its own while taking Tier-2 partial restore.
    for g in [&mut partial, &mut reference] {
        patch_world(g, |w| {
            w.headlines.insert(
                person,
                sims_sim::Headline {
                    priority: 1,
                    duration: 10,
                },
            );
        });
        g.keep_ui_effects(vec![UiEffectEvent::Headline {
            target: person,
            backdrop: 0,
            icon: HeadlineIcon::Sprite(805),
            overlay: 0,
            always_visible: true,
            frames: 1,
            frame: 0,
            step: 1,
        }]);
    }
    let p_headline = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "showing a skill-progress bar on a steady lot must use Tier-2 partial restore"
    );
    reference.invalidate_lot_cache_surface();
    let r_headline = reference.render().clone();
    assert_ne!(
        p_headline.color, baseline.color,
        "skill-progress bar alone must draw visible color pixels"
    );
    assert_ne!(
        p_headline.depth, baseline.depth,
        "skill-progress bar alone must write visible depth pixels"
    );
    assert_eq!(
        p_headline.color, r_headline.color,
        "color parity (headline alone)"
    );
    assert_eq!(
        p_headline.depth, r_headline.depth,
        "depth parity (headline alone)"
    );
    assert_eq!(
        p_headline.ids(),
        r_headline.ids(),
        "ids parity (headline alone)"
    );

    // 2b. Verify steady-frame present_damage includes the old headline bounds when
    // the headline is cleared on a steady lot, and Tier-2 partial restore cleans every pixel.
    let mut hx0 = i32::MAX;
    let mut hy0 = i32::MAX;
    let mut hx1 = i32::MIN;
    let mut hy1 = i32::MIN;
    for y in 0..p_headline.height {
        for x in 0..p_headline.width {
            let idx = y * p_headline.width + x;
            if p_headline.color[idx] != baseline.color[idx] {
                hx0 = hx0.min(x as i32);
                hy0 = hy0.min(y as i32);
                hx1 = hx1.max(x as i32 + 1);
                hy1 = hy1.max(y as i32 + 1);
            }
        }
    }
    assert!(
        hx0 < hx1 && hy0 < hy1,
        "headline must produce a non-empty changed region"
    );
    // Render one steady frame with the headline visible so `prev_steady_key` matches,
    // then clear the headline and check `peek_present_damage()`.
    let _ = partial.render();
    partial.on_presented();
    partial.hud.clear_overheads();
    let p_steady_clear = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "steady headline removal must use Tier-2 partial restore"
    );
    let damage = partial
        .peek_present_damage()
        .expect("steady headline removal must emit bounded present_damage");
    for y in hy0..hy1 {
        for x in hx0..hx1 {
            let idx = y as usize * p_headline.width + x as usize;
            if p_headline.color[idx] != baseline.color[idx] {
                let covered = damage
                    .iter()
                    .any(|&[x0, y0, x1, y1]| x >= x0 && x < x1 && y >= y0 && y < y1);
                assert!(
                    covered,
                    "old headline pixel ({x}, {y}) missing from present_damage {damage:?}"
                );
            }
        }
    }
    assert_eq!(
        p_steady_clear.color, baseline.color,
        "steady Tier-2 restore after headline removal must restore baseline color"
    );
    assert_eq!(
        p_steady_clear.depth, baseline.depth,
        "steady Tier-2 restore after headline removal must restore baseline depth"
    );

    // 3. Re-install a short-lived (1-tick) skill bar alongside a floating expense box (-10):
    // overhead money box must draw additional visible pixels while taking Tier-2 partial restore.
    for g in [&mut partial, &mut reference] {
        patch_world(g, |w| {
            w.headlines.insert(
                person,
                sims_sim::Headline {
                    priority: 1,
                    duration: 1,
                },
            );
        });
        g.keep_ui_effects(vec![
            UiEffectEvent::Headline {
                target: person,
                backdrop: 0,
                icon: HeadlineIcon::Sprite(805),
                overlay: 0,
                always_visible: true,
                frames: 1,
                frame: 0,
                step: 1,
            },
            UiEffectEvent::Overhead { person, value: -10 },
        ]);
    }
    let p_both = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "adding an overhead money box over an active headline must use Tier-2 partial restore"
    );
    reference.invalidate_lot_cache_surface();
    let r_both = reference.render().clone();
    assert_ne!(
        p_both.color, p_headline.color,
        "overhead money box alone must draw visible color pixels"
    );
    assert_eq!(
        p_both.color, r_both.color,
        "color parity (headline + overhead)"
    );
    assert_eq!(
        p_both.depth, r_both.depth,
        "depth parity (headline + overhead)"
    );
    assert_eq!(
        p_both.ids(),
        r_both.ids(),
        "ids parity (headline + overhead)"
    );

    // 4. Advance exactly 1 tick via the VM (without advancing the presentation
    // clock through `advance`, which could run extra ticks) so the 1-tick
    // headline expires naturally through `count_headline` on this exact frame;
    // verify exact 1-tick delta, Tier-2 partial restore, AND pixel parity.
    let ticks_before = partial.lot.ticks();
    for g in [&mut partial, &mut reference] {
        let _ = g.run(1);
    }
    let p_expired = partial.render().clone();
    reference.invalidate_lot_cache_surface();
    let r_expired = reference.render().clone();
    assert_eq!(
        partial.lot.ticks(),
        ticks_before + 1,
        "expiry step must advance exactly one simulation tick"
    );
    assert!(
        !partial.lot.world().headlines.contains_key(&person),
        "1-tick headline must expire naturally through VM count_headline"
    );
    assert_eq!(
        partial.hud.person_headline_for_draw(person, Some(person)),
        None,
        "expired headline must be pruned from HUD on the expiry frame"
    );
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "the exact frame the headline expires must exercise Tier-2 partial restore (last_hit={:?})",
        partial.lot_cache.last_hit()
    );
    assert_eq!(
        p_expired.color, r_expired.color,
        "color parity on the exact headline expiry frame"
    );
    assert_eq!(
        p_expired.depth, r_expired.depth,
        "depth parity on the exact headline expiry frame"
    );
    assert_eq!(
        p_expired.ids(),
        r_expired.ids(),
        "ids parity on the exact headline expiry frame"
    );

    // 4b. Verify live 3D portrait regeneration produces both native speech sizes
    // (`SpeechMed2005` 16x16 and `SpeechLarge2006` 32x32) for a Sim on the lot.
    let person_guid = partial.lot.world().objects[&person].guid;
    let world_clone = partial.lot.world().clone();
    let regen_med = partial
        .people
        .render_speech_portrait(&world_clone, person_guid, sims_render::Zoom::Medium)
        .expect("regenerated 16x16 Medium speech portrait");
    assert_eq!((regen_med.width, regen_med.height), (16, 16));
    let regen_near = partial
        .people
        .render_speech_portrait(&world_clone, person_guid, sims_render::Zoom::Near)
        .expect("regenerated 32x32 Near speech portrait");
    assert_eq!((regen_near.width, regen_near.height), (32, 32));

    // 5. Clear the remaining overhead box on a steady frame: Tier-2 partial restore must
    // leave zero stale pixels relative to a full repaint.
    for g in [&mut partial, &mut reference] {
        g.hud.clear_overheads();
    }
    let p_cleared = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "clearing the overhead box on a steady lot must use Tier-2 partial restore"
    );
    reference.invalidate_lot_cache_surface();
    let r_cleared = reference.render().clone();
    assert_eq!(
        p_cleared.color, r_cleared.color,
        "color parity after natural headline expiry and overhead clear"
    );
    assert_eq!(
        p_cleared.depth, r_cleared.depth,
        "depth parity after natural headline expiry and overhead clear"
    );
    assert_eq!(
        p_cleared.ids(),
        r_cleared.ids(),
        "ids parity after natural headline expiry and overhead clear"
    );
}
