//! The lot cache's two tiers, its hits and the environment.

use super::*;

#[test]
fn lot_cache_two_tier_hits_environment_and_matches_uncached() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = open_house(&root, &house).expect("open House05");
    let mut world = opened.world;
    let mut lot = Lot::from_world(&world)
        .expect("Lot::from_world")
        .with_floor_rotation(opened.rotation);
    let assets = &mut opened.assets;
    let mut cache = LotCache::new();

    let size = [400, 300];
    let origin = {
        let c = lot.built_center();
        let cam = Camera {
            zoom: Zoom::Medium,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: Walls::Cutaway,
            focus: Focus::default(),
        };
        let p = cam.project_fine(cam.rotate_fine(c), 1, 0);
        [200 - p[0], 150 - p[1]]
    };
    let mut camera = Camera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin,
        walls: Walls::Cutaway,
        focus: Focus::default(),
    };

    // 1. Cold draw populates both Tier 1 (environment) and Tier 2 (full lot).
    let baseline = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Miss,
        "tier2 cold draw",
    );
    assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Full,
        "tier2 steady hit",
    );

    // Find visible level-1 objects whose mutations visibly change pixels:
    // - `anim_id`: non-wall object with multiple graphics frames (or any visible
    //   non-wall object whose `data[0] + 1` changes rendered pixels),
    // - `door_id`: visible wall-shaping object (door/window) whose `data[0]`
    //   changes pixels and whose wall cutout changes pixels when moved off-lot.
    let anim_id = world
        .objects
        .iter()
        .find(|&(&id, o)| {
            if o.person.is_none()
                && o.position[2] == 1
                && baseline.drawn(id).is_some()
                && assets
                    .definition(o.guid)
                    .is_some_and(|d| !d.shapes_wall() && d.graphics > 1)
            {
                let mut probe_world = world.clone();
                if let Some(obj) = probe_world.objects.get_mut(&id) {
                    if obj.data.is_empty() {
                        obj.data.push(0);
                    }
                    obj.data[0] = obj.data[0].wrapping_add(1);
                }
                let mut probe = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
                draw_lot_with_preview(
                    &probe_world,
                    &lot,
                    assets,
                    &camera,
                    (400, 300),
                    None,
                    &mut probe,
                );
                probe.color != baseline.color
            } else {
                false
            }
        })
        .map(|(&id, _)| id)
        .expect("visible non-wall level-1 object with visibly distinct graphic frame");
    let door_id = world
        .objects
        .iter()
        .find(|&(&id, o)| {
            if o.person.is_none()
                && o.position[2] == 1
                && baseline.drawn(id).is_some()
                && matches!(o.data.get(13).copied().unwrap_or(0) as u16 & 5, 1 | 4)
                && assets.definition(o.guid).is_some_and(|d| d.shapes_wall())
            {
                let mut probe_world = world.clone();
                if let Some(door) = probe_world.objects.get_mut(&id) {
                    if door.data.is_empty() {
                        door.data.push(0);
                    }
                    door.data[0] = door.data[0].wrapping_add(1);
                }
                let mut probe = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
                draw_lot_with_preview(
                    &probe_world,
                    &lot,
                    assets,
                    &camera,
                    (400, 300),
                    None,
                    &mut probe,
                );
                probe.color != baseline.color
            } else {
                false
            }
        })
        .map(|(&id, _)| id)
        .expect("visible wall-shaping level-1 object with distinct graphic frame");

    // 2. Non-wall object graphic animation (`data[0]`) hits Tier 1 (`Environment`),
    //    genuinely changing rendered pixels, then next steady frame hits Tier 2 (`Full`).
    {
        let obj = world.objects.get_mut(&anim_id).unwrap();
        if obj.data.len() <= 51 {
            obj.data.resize(52, 0);
        }
        obj.data[0] = obj.data[0].wrapping_add(1);
    }
    let after_anim = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Environment,
        "animated non-wall object graphic frame",
    );
    assert_ne!(
        after_anim.color, baseline.color,
        "non-wall graphic animation must visibly change pixels"
    );
    assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Full,
        "steady after animated object",
    );

    // 3. Door opening/closing (`data[0]` on a wall-shaping object) leaves its
    //    wall aperture untouched -> Tier 1 hit (`Environment`) + exact parity!
    {
        let door = world.objects.get_mut(&door_id).unwrap();
        if door.data.is_empty() {
            door.data.resize(2, 0);
        }
        door.data[0] = door.data[0].wrapping_add(1);
    }
    let after_door = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Environment,
        "door graphic frame open/close",
    );
    assert_ne!(
        after_door.color, after_anim.color,
        "door graphic animation must visibly change pixels"
    );

    // 4. Moving all parts of a wall-shaping object off-lot removes its wall
    //    aperture -> Tier 1 MUST miss (`Miss`) so walls repaint without the cutout!
    let door_parent = world
        .objects
        .get(&door_id)
        .and_then(|o| o.multipart.as_ref().map(|m| m.parent))
        .filter(|&p| p > 0)
        .unwrap_or(door_id as i16);
    let door_group: Vec<(u16, [i32; 3])> = world
        .objects
        .iter()
        .filter(|&(&id, o)| {
            id == door_id
                || id as i16 == door_parent
                || o.multipart
                    .as_ref()
                    .is_some_and(|m| m.parent == door_parent)
        })
        .map(|(&id, o)| (id, o.position))
        .collect();
    for &(id, _) in &door_group {
        world.objects.get_mut(&id).unwrap().position = [-16, -16, 1];
    }
    let after_door_removed = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Miss,
        "wall-shaper removed off-lot invalidates tier 1",
    );
    assert_ne!(
        after_door_removed.color, after_door.color,
        "removing wall-shaper must visibly change pixels"
    );
    for &(id, pos) in &door_group {
        world.objects.get_mut(&id).unwrap().position = pos;
    }
    let after_door_restored = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Miss,
        "wall-shaper restored",
    );
    assert_eq!(after_door_restored.color, after_door.color);

    // 5. At night with dimmed room light, toggling object glow (`data[51]`)
    //    visibly brightens a non-window object via Tier 1 (`Environment`),
    //    while adding a `lot.lamps` pool visibly illuminates a floored tile
    //    via Tier 1 miss (`Miss`).
    if world.globals.len() < 20 {
        world.globals.resize(20, 0);
    }
    world.globals[4] = 2;
    let _ = world.rebuild_rooms();
    lot = Lot::from_world(&world)
        .expect("Lot::from_world after rebuild_rooms")
        .with_floor_rotation(opened.rotation);
    lot.time_of_day = 2;
    for v in lot.room_lights.values_mut() {
        *v = (*v).min(60);
    }
    for v in lot.room_fractions.values_mut() {
        *v = (*v).min(0.25);
    }
    let night_base = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Miss,
        "nighttime dim room baseline",
    );
    let glow_id = world
        .objects
        .iter()
        .find(|&(&id, o)| {
            if o.person.is_none()
                && o.position[2] == 1
                && night_base.drawn(id).is_some()
                && assets.definition(o.guid).is_none_or(|d| !d.shapes_wall())
            {
                let mut probe_world = world.clone();
                if let Some(obj) = probe_world.objects.get_mut(&id) {
                    if obj.data.len() <= 51 {
                        obj.data.resize(52, 0);
                    }
                    obj.data[51] = if obj.data[51] == 0 { 100 } else { 0 };
                }
                let mut probe = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
                draw_lot_with_preview(
                    &probe_world,
                    &lot,
                    assets,
                    &camera,
                    (400, 300),
                    None,
                    &mut probe,
                );
                probe.color != night_base.color
            } else {
                false
            }
        })
        .map(|(&id, _)| id)
        .expect("visible non-wall object whose glow word visibly changes night pixels");
    {
        let obj = world.objects.get_mut(&glow_id).unwrap();
        if obj.data.len() <= 51 {
            obj.data.resize(52, 0);
        }
        obj.data[51] = if obj.data[51] == 0 { 100 } else { 0 };
    }
    let after_glow = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Environment,
        "lamp glow word toggle at night",
    );
    assert_ne!(
        after_glow.color, night_base.color,
        "glow word toggle at night must visibly change object pixels"
    );
    // Pick a floored tile under `glow_id` (known on-screen and dimmed at night)
    // so the lamp pool visibly illuminates its floor tile.
    let glow_tile = world.objects.get(&glow_id).unwrap().position;
    let lamp_cell = Lot::cell(
        (glow_tile[0] / 16).clamp(0, lot.size as i32 - 1) as usize,
        (glow_tile[1] / 16).clamp(0, lot.size as i32 - 1) as usize,
    );
    lot.levels[0].floors[lamp_cell] = lot.levels[0].floors[lamp_cell].max(1);
    lot.lamps[0][lamp_cell] = Lamps([Some([0, 0]), None]);
    let after_lamp_pool = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Miss,
        "lot lamp pool change invalidates tier 1",
    );
    assert_ne!(
        after_lamp_pool.color, after_glow.color,
        "adding lamp pool on visible night floor must visibly change pixels"
    );

    // 6. TV / appliance dynamic sprite animation (`dynamic_sprites`) hits Tier 1
    //    and visibly changes pixels on a real dynamic-sprite object on House05.
    let (dyn_id, dyn_cam, dyn_target) = world
        .objects
        .iter()
        .find_map(|(&id, o)| {
            if o.person.is_some()
                || o.position[2] != 1
                || o.position[0] < 0
                || o.position[1] < 0
                || !assets
                    .definition(o.guid)
                    .is_some_and(|d| !d.shapes_wall() && d.dynamic_base > 0)
            {
                return None;
            }
            let mut cam = camera;
            cam.origin = [0, 0];
            let p = cam.project_fine(cam.rotate_fine([o.position[0], o.position[1]]), 1, 0);
            cam.origin = [size[0] as i32 / 2 - p[0], size[1] as i32 / 2 - p[1]];
            let mut before = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
            draw_lot_with_preview(&world, &lot, assets, &cam, (400, 300), None, &mut before);
            for candidate in [vec![0i16; 16], vec![1i16; 16]] {
                if o.dynamic_sprites == candidate {
                    continue;
                }
                let mut probe_world = world.clone();
                probe_world.objects.get_mut(&id).unwrap().dynamic_sprites = candidate.clone();
                let mut probe = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
                draw_lot_with_preview(
                    &probe_world,
                    &lot,
                    assets,
                    &cam,
                    (400, 300),
                    None,
                    &mut probe,
                );
                if probe.color != before.color {
                    return Some((id, cam, candidate));
                }
            }
            None
        })
        .expect("placed House05 dynamic-sprite object whose dynamic_sprites visibly change pixels");
    let before_dyn = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &dyn_cam,
        (400, 300),
        None,
        size,
        CacheHit::Miss,
        "dynamic-sprite object framed cold",
    );
    world.objects.get_mut(&dyn_id).unwrap().dynamic_sprites = dyn_target;
    let after_dyn_framed = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &dyn_cam,
        (400, 300),
        None,
        size,
        CacheHit::Environment,
        "appliance dynamic_sprites toggle",
    );
    assert_ne!(
        after_dyn_framed.color, before_dyn.color,
        "dynamic_sprites toggle must visibly change pixels"
    );
    let after_dyn = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Miss,
        "restore main camera after dynamic-sprite check",
    );

    // 7. Buy Mode preview moving (cursor + visible off-lot held object, no
    //    shadow/wall change) hits Tier 1 (`Environment`) and visibly moves the
    //    rendered preview pixels!
    let preview_held_id = world
        .objects
        .iter()
        .find(|&(&id, o)| {
            id != anim_id
                && id != door_id
                && o.person.is_none()
                && o.position[2] == 1
                && night_base.drawn(id).is_some()
                && assets.definition(o.guid).is_none_or(|d| !d.shapes_wall())
        })
        .map(|(&id, _)| id)
        .expect("visible non-wall object for buy preview");
    let saved_held_pos = world.objects.get(&preview_held_id).unwrap().position;
    let saved_anim_pos = world.objects.get(&anim_id).unwrap().position;
    world.objects.get_mut(&preview_held_id).unwrap().position = [-16, -16, 1];
    let after_preview = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        Some((anim_id, preview_held_id)),
        size,
        CacheHit::Environment,
        "buy preview active",
    );
    assert_ne!(
        after_preview.color, after_dyn.color,
        "activating buy preview must visibly change pixels"
    );
    world.objects.get_mut(&anim_id).unwrap().position[0] += 16;
    world.objects.get_mut(&anim_id).unwrap().position[1] += 16;
    let after_preview_move = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        Some((anim_id, preview_held_id)),
        size,
        CacheHit::Environment,
        "buy preview moved",
    );
    assert_ne!(
        after_preview_move.color, after_preview.color,
        "moving buy preview must visibly change pixels"
    );
    world.objects.get_mut(&preview_held_id).unwrap().position = saved_held_pos;
    world.objects.get_mut(&anim_id).unwrap().position = saved_anim_pos;

    // 8. Padded canvas on a Tier-1 hit must match uncached bit-for-bit including
    //    trailing padded elements.
    world.objects.get_mut(&anim_id).unwrap().data[0] =
        world.objects.get(&anim_id).unwrap().data[0].wrapping_add(1);
    {
        let mut padded_cached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
        padded_cached
            .color
            .push(sims_render::pack_rgb([0x11, 0x22, 0x33]));
        padded_cached.depth.push(42);
        let mut padded_uncached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
        padded_uncached
            .color
            .push(sims_render::pack_rgb([0x11, 0x22, 0x33]));
        padded_uncached.depth.push(42);
        let sc = cache.draw_lot_with_preview(
            &world,
            &lot,
            assets,
            &camera,
            (400, 300),
            None,
            &mut padded_cached,
        );
        assert_eq!(cache.last_hit(), CacheHit::Environment);
        let su = draw_lot_with_preview(
            &world,
            &lot,
            assets,
            &camera,
            (400, 300),
            None,
            &mut padded_uncached,
        );
        assert_eq!(sc, su);
        assert_eq!(padded_cached, padded_uncached);
    }

    // 9. Level 2 (`camera.level == 2`): place visible level-2 walls on the
    //    centered tile so toggling `camera.walls` from `Down` to `Up` visibly
    //    raises level-2 walls while still hitting Tier 1 (`Environment`) for
    //    level 1 (which stands full height under both wall modes).
    lot.levels[1].walls[lamp_cell].segments |= WEST | NORTH;
    lot.levels[1].walls[lamp_cell].styles = [1, 1];
    lot.levels[1].walls[lamp_cell].patterns = [2, 2, 2, 2];
    camera.level = 2;
    camera.walls = Walls::Down;
    let level2_cold = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Miss,
        "level 2 cold",
    );
    assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Full,
        "level 2 steady",
    );
    let mut level2_visible = std::collections::BTreeSet::new();
    for y in 0..size[1] as i32 {
        for x in 0..size[0] as i32 {
            if let Some(id) = level2_cold.id_at(x, y) {
                level2_visible.insert(id);
            }
        }
    }
    let level2_vis_id = world
        .objects
        .iter()
        .find(|&(&id, o)| {
            o.person.is_none()
                && o.position[2] == 1
                && level2_visible.contains(&id)
                && assets.definition(o.guid).is_none_or(|d| !d.shapes_wall())
        })
        .map(|(&id, _)| id)
        .expect("level-1 object with visible pixels in level-2 view");
    {
        let obj = world.objects.get_mut(&level2_vis_id).unwrap();
        if obj.data.len() <= 34 {
            obj.data.resize(35, 0);
        }
        obj.data[34] = 1;
    }
    let level2_anim = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Environment,
        "level 2 with level-1 object hidden toggle",
    );
    assert_ne!(
        level2_anim.color, level2_cold.color,
        "level-1 object mutation on level 2 must visibly change pixels"
    );
    camera.walls = Walls::Up;
    let level2_walls_up = assert_parity_with_hit(
        &mut cache,
        &world,
        &lot,
        assets,
        &camera,
        (400, 300),
        None,
        size,
        CacheHit::Environment,
        "level 2 walls mode switch keeps level-1 tier 1",
    );
    assert_ne!(
        level2_walls_up.color, level2_anim.color,
        "raising level-2 walls must visibly change pixels while reusing level-1 tier 1"
    );
    world.objects.get_mut(&level2_vis_id).unwrap().data[34] = 0;

    // 10. `RenderOptions` (`shadows` and `lighting`) must invalidate BOTH Tier 2
    //     and Tier 1 (`CacheHit::Miss`), visibly change pixels, and preserve
    //     Tier-1 hits and bit-for-bit parity when objects subsequently animate.
    camera.level = 1;
    camera.walls = Walls::Cutaway;
    let assert_options_parity = |cache: &mut LotCache,
                                 world: &World,
                                 lot: &Lot,
                                 assets: &mut sims_render::Assets,
                                 options: RenderOptions,
                                 expected_hit: CacheHit,
                                 label: &str|
     -> Canvas {
        let mut cached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
        let mut uncached = Canvas::new(size[0], size[1], [0xaa, 0xbb, 0xcc]);
        let sc = cache.draw_lot_with_preview_and_options(
            world,
            lot,
            assets,
            &camera,
            (400, 300),
            None,
            options,
            &mut cached,
        );
        let actual_hit = cache.last_hit();
        let su = draw_lot_with_preview_and_options(
            world,
            lot,
            assets,
            &camera,
            (400, 300),
            None,
            options,
            &mut uncached,
        );
        assert_eq!(
            actual_hit, expected_hit,
            "cache hit tier mismatch at {label}"
        );
        assert_eq!(sc, su, "stats mismatch at {label}");
        assert_eq!(cached, uncached, "canvas mismatch at {label}");
        cached
    };

    let opt_both = RenderOptions {
        shadows: true,
        lighting: true,
        ..RenderOptions::default()
    };
    let both_canvas = assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        opt_both,
        CacheHit::Miss,
        "render options shadows=true lighting=true cold",
    );
    assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        opt_both,
        CacheHit::Full,
        "render options shadows=true lighting=true steady",
    );

    // Turning off lighting hides the night lamp pool added in step 5.
    let opt_no_lighting = RenderOptions {
        shadows: true,
        lighting: false,
        ..RenderOptions::default()
    };
    let no_lighting_canvas = assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        opt_no_lighting,
        CacheHit::Miss,
        "render options lighting=false invalidates tier 1 and tier 2",
    );
    assert_ne!(
        no_lighting_canvas.color, both_canvas.color,
        "toggling lighting off must visibly remove floor lamp pool"
    );
    assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        opt_no_lighting,
        CacheHit::Full,
        "render options lighting=false steady",
    );

    // Turning off shadows removes object floor shadows.
    let opt_neither = RenderOptions {
        shadows: false,
        lighting: false,
        ..RenderOptions::default()
    };
    let neither_canvas = assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        opt_neither,
        CacheHit::Miss,
        "render options shadows=false invalidates tier 1 and tier 2",
    );
    assert_ne!(
        neither_canvas.color, no_lighting_canvas.color,
        "toggling shadows off must visibly remove floor shadows"
    );

    // Animating an object while shadows/lighting are off still hits Tier 1 (`Environment`)
    // and matches uncached rendering bit-for-bit.
    {
        let obj = world.objects.get_mut(&glow_id).unwrap();
        obj.data[51] = if obj.data[51] == 0 { 100 } else { 0 };
    }
    let anim_neither_canvas = assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        opt_neither,
        CacheHit::Environment,
        "object glow toggle with shadows=false lighting=false hits tier 1",
    );
    assert_ne!(
        anim_neither_canvas.color, neither_canvas.color,
        "object glow toggle must visibly change pixels under shadows=false lighting=false"
    );

    // 11. Terrain Detail (`RenderOptions::terrain_detail`) sets the grass
    //     blades: each change invalidates both tiers and the grass tables,
    //     changes pixels, and High again draws what High drew before.
    let high_canvas = assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        opt_neither,
        CacheHit::Full,
        "terrain detail high steady",
    );
    let at = |terrain_detail| RenderOptions {
        terrain_detail,
        ..opt_neither
    };
    let medium_canvas = assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        at(TerrainDetail::Medium),
        CacheHit::Miss,
        "terrain detail medium invalidates tier 1 and tier 2",
    );
    assert_ne!(
        medium_canvas.color, high_canvas.color,
        "Medium terrain detail must draw fewer grass blades"
    );
    assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        at(TerrainDetail::Medium),
        CacheHit::Full,
        "terrain detail medium steady",
    );
    let low_canvas = assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        at(TerrainDetail::Low),
        CacheHit::Miss,
        "terrain detail low invalidates tier 1 and tier 2",
    );
    assert_ne!(
        low_canvas.color, medium_canvas.color,
        "Low terrain detail must draw no grass blades"
    );
    assert_ne!(low_canvas.color, high_canvas.color);
    let high_again = assert_options_parity(
        &mut cache,
        &world,
        &lot,
        assets,
        at(TerrainDetail::High),
        CacheHit::Miss,
        "terrain detail high again invalidates tier 1 and tier 2",
    );
    assert_eq!(
        high_again, high_canvas,
        "High again must draw what High drew"
    );
}
