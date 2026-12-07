//! Terrain, water, pool and roof tools on synthetic lots, with Undo and Redo.

use super::*;

#[test]
fn terrain_raise_lower_level_grass_guards_and_undo_redo() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();
    assert_eq!(prices.terrain_raise, DEFAULT_TERRAIN_PRICE);
    assert_eq!(prices.grass, DEFAULT_GRASS_PRICE);

    let mut world = synthetic_world(20, 1000, 0);

    // Raise vertex (10, 10) step by step up to MAX_TERRAIN_SLOPE (5).
    for step in 1..=MAX_TERRAIN_SLOPE {
        let plan = plan_terrain_edit(&world, [10, 10], [10, 10], TerrainMode::Raise, &prices);
        assert!(plan.valid && plan.affordable, "step {step} must be valid");
        assert_eq!(plan.net_cost, 1);
        assert_eq!(plan.height_changes.len(), 4);

        let mut preview = world.clone();
        preview_terrain_on_world(&mut preview, &plan);
        assert_eq!(terrain_vertex_height(&preview, 10, 10), Some(step));

        let hist = interp
            .build_commit_terrain(&mut world, &plan)
            .unwrap()
            .expect("commit raise");
        assert_eq!(hist.net_cost(), 1);
        assert_eq!(terrain_vertex_height(&world, 10, 10), Some(step));
    }
    assert_eq!(world.budget.funds, 1000 - i32::from(MAX_TERRAIN_SLOPE));
    assert_eq!(arch_spend(&world), i32::from(MAX_TERRAIN_SLOPE));

    // All four incident tiles lost grass to dirt (-100), while target grass stayed 50.
    for (tx, ty) in [(9, 9), (10, 9), (9, 10), (10, 10)] {
        assert_eq!(
            world.arrays[&GRASS_ARRAY].data[cell(tx, ty)] as i8,
            TERRAIN_DIRT_GRASS
        );
        assert_eq!(
            world.arrays[&TARGET_GRASS_ARRAY].data[cell(tx, ty)] as i8,
            50
        );
    }

    // 6th raise must be refused by MAX_TERRAIN_SLOPE against flat neighbors (0).
    let too_steep = plan_terrain_edit(&world, [10, 10], [10, 10], TerrainMode::Raise, &prices);
    assert!(
        !too_steep.valid,
        "exceeding MAX_TERRAIN_SLOPE must be refused"
    );

    // Raising the 4 orthogonal neighbors to 1 unlocks raising (10, 10) to 6.
    for v in [[9, 10], [11, 10], [10, 9], [10, 11]] {
        let p = plan_terrain_edit(&world, v, v, TerrainMode::Raise, &prices);
        assert!(p.valid);
        interp
            .build_commit_terrain(&mut world, &p)
            .unwrap()
            .unwrap();
    }
    let step6 = plan_terrain_edit(&world, [10, 10], [10, 10], TerrainMode::Raise, &prices);
    assert!(step6.valid, "raising neighbors unlocks step 6");
    let mut step6_hist = interp
        .build_commit_terrain(&mut world, &step6)
        .unwrap()
        .unwrap();
    assert_eq!(terrain_vertex_height(&world, 10, 10), Some(6));

    // Undo and Redo step 6.
    assert!(
        interp
            .build_undo_entry(&mut world, &mut step6_hist)
            .unwrap()
    );
    assert_eq!(terrain_vertex_height(&world, 10, 10), Some(5));
    assert!(
        interp
            .build_redo_entry(&mut world, &mut step6_hist)
            .unwrap()
    );
    assert_eq!(terrain_vertex_height(&world, 10, 10), Some(6));

    // Lower (10, 10) back to 5.
    let lower = plan_terrain_edit(&world, [10, 10], [10, 10], TerrainMode::Lower, &prices);
    assert!(lower.valid && lower.net_cost == 1);
    interp
        .build_commit_terrain(&mut world, &lower)
        .unwrap()
        .unwrap();
    assert_eq!(terrain_vertex_height(&world, 10, 10), Some(5));

    // LevelAverage across 3x3 vertex box (9..=11, 9..=11).
    let avg_plan = plan_terrain_edit(&world, [9, 9], [11, 11], TerrainMode::LevelAverage, &prices);
    assert!(avg_plan.valid);
    let mut avg_hist = interp
        .build_commit_terrain(&mut world, &avg_plan)
        .unwrap()
        .unwrap();
    assert_eq!(terrain_vertex_height(&world, 10, 10), Some(1));
    assert!(interp.build_undo_entry(&mut world, &mut avg_hist).unwrap());
    assert_eq!(terrain_vertex_height(&world, 10, 10), Some(5));

    // Level drag anchored at (8, 8) (height 0) flattens (8..=11, 8..=11) back to 0.
    let level_plan = plan_terrain_edit(&world, [8, 8], [11, 11], TerrainMode::Level, &prices);
    assert!(level_plan.valid && level_plan.net_cost == 5);
    let mut level_hist = interp
        .build_commit_terrain(&mut world, &level_plan)
        .unwrap()
        .unwrap();
    for vx in 8..=11 {
        for vy in 8..=11 {
            assert_eq!(terrain_vertex_height(&world, vx, vy), Some(0));
        }
    }

    // Restore grass over (9..=10, 9..=10) (+$4), then Ctrl remove grass ($0).
    let funds_before_grass = world.budget.funds;
    let grass_plan =
        plan_terrain_edit(&world, [9, 9], [10, 10], TerrainMode::RestoreGrass, &prices);
    assert!(grass_plan.valid && grass_plan.net_cost == 4);
    let mut grass_hist = interp
        .build_commit_terrain(&mut world, &grass_plan)
        .unwrap()
        .unwrap();
    assert_eq!(world.budget.funds, funds_before_grass - 4);
    for (tx, ty) in [(9, 9), (10, 9), (9, 10), (10, 10)] {
        assert_eq!(
            world.arrays[&GRASS_ARRAY].data[cell(tx, ty)] as i8,
            GRASS_RESTORED_VALUE
        );
    }
    assert!(
        interp
            .build_undo_entry(&mut world, &mut grass_hist)
            .unwrap()
    );
    assert_eq!(world.budget.funds, funds_before_grass);
    assert_eq!(
        world.arrays[&GRASS_ARRAY].data[cell(9, 9)] as i8,
        TERRAIN_DIRT_GRASS
    );
    assert!(
        interp
            .build_redo_entry(&mut world, &mut grass_hist)
            .unwrap()
    );
    assert_eq!(
        world.arrays[&GRASS_ARRAY].data[cell(9, 9)] as i8,
        GRASS_RESTORED_VALUE
    );

    let strip_grass = plan_terrain_edit(&world, [9, 9], [9, 9], TerrainMode::RemoveGrass, &prices);
    assert!(strip_grass.valid && strip_grass.net_cost == 0);
    let mut strip_hist = interp
        .build_commit_terrain(&mut world, &strip_grass)
        .unwrap()
        .unwrap();
    assert_eq!(
        world.arrays[&GRASS_ARRAY].data[cell(9, 9)] as i8,
        TERRAIN_DIRT_GRASS
    );
    assert!(
        interp
            .build_undo_entry(&mut world, &mut strip_hist)
            .unwrap()
    );
    assert_eq!(
        world.arrays[&GRASS_ARRAY].data[cell(9, 9)] as i8,
        GRASS_RESTORED_VALUE
    );

    // Undo the level operation to verify terrain + buildable flags round-trip.
    assert!(
        interp
            .build_undo_entry(&mut world, &mut grass_hist)
            .unwrap()
    );
    assert!(
        interp
            .build_undo_entry(&mut world, &mut level_hist)
            .unwrap()
    );
    assert_eq!(terrain_vertex_height(&world, 10, 10), Some(5));
}

#[test]
fn terrain_enforces_road_lock_wall_floor_object_and_stale_guards() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();
    let mut world = synthetic_world(20, 1000, 0);

    // Border vertices (x < 2 or x >= size - 1) are never editable.
    assert!(!is_terrain_vertex_editable(&world, 0, 10));
    assert!(!is_terrain_vertex_editable(&world, 1, 10));
    assert!(!is_terrain_vertex_editable(&world, 19, 10));
    assert!(is_terrain_vertex_editable(&world, 5, 5));

    // Road tile at (4, 4) locks all 4 of its corners (4,4), (5,4), (4,5), (5,5).
    let off = cell(4, 4) * 2;
    world.arrays.get_mut(&FLOORS[0]).unwrap().data[off..off + 2]
        .copy_from_slice(&10u16.to_le_bytes());
    assert!(!is_terrain_vertex_editable(&world, 5, 5));
    assert!(!is_grass_tile_editable(&world, 4, 4));

    // FLAG_LOCKED (0x20) at (7, 7) blocks vertex (8, 8); the grass brush
    // (0x4848ef) tests only the lot bounds, so grass at (7, 7) still paints.
    world.arrays.get_mut(&8).unwrap().data[cell(7, 7)] |= FLAG_LOCKED;
    assert!(!is_terrain_vertex_editable(&world, 8, 8));
    assert!(is_grass_tile_editable(&world, 7, 7));

    // Floor tile at (11, 11) blocks vertex (12, 12) and grass at (11, 11).
    let foff = cell(11, 11) * 2;
    world.arrays.get_mut(&FLOORS[0]).unwrap().data[foff..foff + 2]
        .copy_from_slice(&1u16.to_le_bytes());
    assert!(!is_terrain_vertex_editable(&world, 12, 12));
    assert!(!is_grass_tile_editable(&world, 11, 11));

    // Wall on (14, 14) blocks vertex (15, 15).
    let mut w = ExpandedWall::get(&world.arrays[&WALLS[0]].data, 20, 14, 14);
    w.segments |= WALL_WEST;
    w.styles[0] = Some(1);
    w.put(
        &mut world.arrays.get_mut(&WALLS[0]).unwrap().data,
        20,
        14,
        14,
    )
    .unwrap();
    assert!(!is_terrain_vertex_editable(&world, 15, 15));

    // Plan raise at (16, 16) while clear, then place an object on (16, 16) -> stale commit refused!
    let stale_plan = plan_terrain_edit(&world, [16, 16], [16, 16], TerrainMode::Raise, &prices);
    assert!(stale_plan.valid);
    place_dummy_object(&mut world, 42, [16, 16], 1);
    assert!(!is_terrain_vertex_editable(&world, 16, 16));
    assert!(
        interp
            .build_commit_terrain(&mut world, &stale_plan)
            .unwrap()
            .is_none(),
        "stale terrain plan must be rejected after object placement"
    );
    assert_eq!(world.budget.funds, 1000);
}

#[test]
fn water_pond_paint_masks_guards_refund_and_undo_redo() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();
    assert_eq!(prices.water, DEFAULT_WATER_PRICE);
    assert_eq!(build_refund(prices.water), 12);

    // Start at elevation 3: the pond lies flat at that level (1.91's Water
    // edits only `Arry 10`).
    let mut world = synthetic_world(20, 500, 3);
    // Test optional Arry 10 creation & Undo removal.
    world.arrays.remove(&10);
    // Heights (`Arry 0`) and grass (`Arry 6`) stay byte for byte as they
    // are through every step below.
    let ground = |world: &World| {
        (
            world.arrays[&0].data.clone(),
            world.arrays[&GRASS_ARRAY].data.clone(),
        )
    };
    let untouched = ground(&world);

    let paint = plan_water_edit(&world, [5, 5], [6, 6], WaterMode::Paint, &prices);
    assert!(paint.valid && paint.affordable);
    assert!(paint.created_water_array);
    assert_eq!(paint.net_cost, 4 * 15);
    assert_eq!(paint.reference, [3; 4]);

    let mut preview = world.clone();
    preview_water_on_world(&mut preview, &paint);
    assert!(is_water_tile(&preview, 5, 5));
    assert_eq!(ground(&preview), untouched, "the preview");

    let mut paint_hist = interp
        .build_commit_water(&mut world, &paint)
        .unwrap()
        .expect("commit pond paint");
    assert_eq!(world.budget.funds, 500 - 60);
    assert_eq!(arch_spend(&world), 60);

    // Verify exact Complete Collection 4-bit connectivity masks (N=1, W=2, S=4, E=8).
    let wdata = &world.arrays[&10].data;
    assert_eq!(wdata[cell(5, 5)], 0x0c); // E + S
    assert_eq!(wdata[cell(6, 5)], 0x06); // W + S
    assert_eq!(wdata[cell(5, 6)], 0x09); // E + N
    assert_eq!(wdata[cell(6, 6)], 0x03); // W + N
    assert_eq!(ground(&world), untouched, "the paint");

    // Ctrl-remove half the pond (x=6, y=5..=6) -> 1.91 issues `$0` refund (`0x497dd5`/`0x497aab`) and masks update!
    let rem = plan_water_edit(&world, [6, 5], [6, 6], WaterMode::Remove, &prices);
    assert!(rem.valid && rem.net_cost == 0);
    let mut rem_hist = interp
        .build_commit_water(&mut world, &rem)
        .unwrap()
        .expect("commit pond remove");
    assert_eq!(world.budget.funds, 500 - 60);
    assert_eq!(world.arrays[&10].data[cell(5, 5)], 0x04); // S only
    assert_eq!(world.arrays[&10].data[cell(5, 6)], 0x01); // N only
    assert_eq!(world.arrays[&10].data[cell(6, 5)], 0xff);
    assert_eq!(world.arrays[&10].data[cell(6, 6)], 0xff);
    assert_eq!(ground(&world), untouched, "the removal");

    // Locked river tile refuses removal.
    world.arrays.get_mut(&8).unwrap().data[cell(5, 5)] |= FLAG_LOCKED;
    let locked_rem = plan_water_edit(&world, [5, 5], [5, 5], WaterMode::Remove, &prices);
    assert!(!locked_rem.valid, "locked river tile must refuse removal");
    world.arrays.get_mut(&8).unwrap().data[cell(5, 5)] &= !FLAG_LOCKED;

    // Undo remove -> Undo paint -> Arry 10 removed & funds restored!
    assert!(interp.build_undo_entry(&mut world, &mut rem_hist).unwrap());
    assert_eq!(world.arrays[&10].data[cell(5, 5)], 0x0c);
    assert!(
        interp
            .build_undo_entry(&mut world, &mut paint_hist)
            .unwrap()
    );
    assert!(!world.arrays.contains_key(&10));
    assert_eq!(ground(&world), untouched, "Undo");
    assert_eq!(world.budget.funds, 500);

    // Redo paint -> Redo remove.
    assert!(
        interp
            .build_redo_entry(&mut world, &mut paint_hist)
            .unwrap()
    );
    assert!(is_water_tile(&world, 5, 5));
    assert!(interp.build_redo_entry(&mut world, &mut rem_hist).unwrap());
    assert!(!is_water_tile(&world, 6, 5));
    assert_eq!(ground(&world), untouched, "Redo");
}

#[test]
fn swimming_pool_dig_expand_demolish_rooms_guards_and_undo_redo() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();
    assert_eq!(prices.pool, DEFAULT_POOL_PRICE);
    assert_eq!(build_refund(prices.pool), 60);

    let mut world = synthetic_world(20, 1000, 0);

    // Dig a 2x2 swimming pool ($300).
    let dig = plan_pool_edit(&world, [8, 8], [9, 9], PoolMode::Dig, &prices);
    assert!(dig.valid && dig.affordable && dig.net_cost == 300);

    let mut preview = world.clone();
    preview_pool_on_world(&mut preview, &dig);
    assert!(is_pool_tile(&preview, 8, 8));

    let mut dig_hist = interp
        .build_commit_pool(&mut world, &dig)
        .unwrap()
        .expect("commit pool dig");
    assert_eq!(world.budget.funds, 700);
    assert_eq!(arch_spend(&world), 300);
    let pdata = &world.arrays[&9].data;
    assert_eq!(pdata[cell(8, 8)], 0x0c);
    assert_eq!(pdata[cell(9, 8)], 0x06);
    assert_eq!(pdata[cell(8, 9)], 0x09);
    assert_eq!(pdata[cell(9, 9)], 0x03);

    // Rebuild rooms must mark the pool tiles as a pool room (`room.pool == true`).
    let pool_room_id = world.rooms.map[0][cell(8, 8)];
    assert!(
        world.rooms.rooms.get(&pool_room_id).is_some_and(|r| r.pool),
        "pool tiles must belong to a rebuilt pool room"
    );

    // Expanding over (8..=10, 8..=9) charges only the 2 new tiles ($150).
    let expand = plan_pool_edit(&world, [8, 8], [10, 9], PoolMode::Dig, &prices);
    assert!(expand.valid && expand.net_cost == 150);
    let mut expand_hist = interp
        .build_commit_pool(&mut world, &expand)
        .unwrap()
        .expect("commit pool expand");
    assert_eq!(world.arrays[&9].data[cell(9, 8)], 0x0e);
    assert_eq!(world.arrays[&9].data[cell(10, 8)], 0x06);
    assert_eq!(world.budget.funds, 550);

    // Guards: sloped tile refuses pool dig!
    let raise = plan_terrain_edit(&world, [14, 14], [14, 14], TerrainMode::Raise, &prices);
    interp
        .build_commit_terrain(&mut world, &raise)
        .unwrap()
        .unwrap();
    let sloped_pool = plan_pool_edit(&world, [13, 13], [14, 14], PoolMode::Dig, &prices);
    assert!(!sloped_pool.valid, "sloped tile must refuse pool digging");

    // Guards: wall, floor, water, and object refuse pool dig!
    let build_prices = BuildPrices::default();
    let wplan = plan_wall_drag(
        &world,
        [3, 3],
        [3, 5],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &build_prices,
    );
    interp
        .build_commit_wall(&mut world, &wplan)
        .unwrap()
        .unwrap();
    assert!(!plan_pool_edit(&world, [3, 3], [4, 4], PoolMode::Dig, &prices).valid);

    let fplan = plan_floor_edit(
        &world,
        [5, 3],
        [5, 3],
        1,
        1,
        FloorDragMode::Lay,
        &build_prices,
        None,
    );
    interp
        .build_commit_floor(&mut world, &fplan)
        .unwrap()
        .unwrap();
    assert!(!plan_pool_edit(&world, [5, 3], [5, 3], PoolMode::Dig, &prices).valid);

    place_dummy_object(&mut world, 77, [5, 14], 1);
    assert!(!plan_pool_edit(&world, [5, 14], [5, 14], PoolMode::Dig, &prices).valid);

    // Demolish guard: object standing inside pool tile blocks demolishing that tile.
    place_dummy_object(&mut world, 88, [10, 9], 1);
    assert!(
        !plan_pool_edit(&world, [10, 8], [10, 9], PoolMode::Demolish, &prices).valid,
        "object/Sim inside pool tile must block demolition"
    );
    remove_dummy_object(&mut world, 88);

    // Ctrl-demolish the 2 expanded tiles -> 80% refund (-$120).
    let funds_before_demolish = world.budget.funds;
    let demo = plan_pool_edit(&world, [10, 8], [10, 9], PoolMode::Demolish, &prices);
    assert!(demo.valid && demo.net_cost == -120);
    let mut demo_hist = interp
        .build_commit_pool(&mut world, &demo)
        .unwrap()
        .expect("commit pool demolish");
    assert_eq!(world.budget.funds, funds_before_demolish + 120);
    assert!(!is_pool_tile(&world, 10, 8));
    assert_eq!(world.arrays[&9].data[cell(9, 8)], 0x06);

    // Undo demolish -> Undo expand -> Undo dig -> pool completely gone & no pool room!
    assert!(interp.build_undo_entry(&mut world, &mut demo_hist).unwrap());
    assert!(is_pool_tile(&world, 10, 8));
    assert!(
        interp
            .build_undo_entry(&mut world, &mut expand_hist)
            .unwrap()
    );
    assert!(!is_pool_tile(&world, 10, 8));
    assert!(interp.build_undo_entry(&mut world, &mut dig_hist).unwrap());
    assert!(!is_pool_tile(&world, 8, 8));
    assert!(
        !world.rooms.rooms.values().any(|r| r.pool),
        "undoing pool dig must remove pool room"
    );

    // Redo dig restores pool room.
    assert!(interp.build_redo_entry(&mut world, &mut dig_hist).unwrap());
    assert!(is_pool_tile(&world, 8, 8));
    assert!(world.rooms.rooms.values().any(|r| r.pool));
}

#[test]
fn roof_pattern_pitch_switching_house_view_parsing_and_undo_redo() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut world = synthetic_world(20, 500, 0);

    // Default roof state without touching world.arrays.
    assert!(!world.arrays.contains_key(&ROOF_META_ARRAY));
    assert_eq!(
        roof_state(&world),
        RoofState {
            pattern: DEFAULT_ROOF_PATTERN.to_owned(),
            pitch: RoofPitch::Medium,
        }
    );

    // No-op, empty stem, and non-ASCII UTF-8 stem safety.
    assert!(!plan_roof_pattern(&world, "r1_").valid);
    assert!(!plan_roof_pattern(&world, "   ").valid);
    assert!(!plan_roof_pitch(&world, RoofPitch::Medium).valid);
    assert_eq!(plan_roof_pattern(&world, "café").after.pattern, "café");
    assert_eq!(plan_roof_pattern(&world, "café.BMP").after.pattern, "café");

    // Switch pattern (with .bmp suffix normalized) -> $0 cost.
    let pat_plan = plan_roof_pattern(&world, "MMSuburban2Roof.bmp");
    assert!(pat_plan.valid);
    let mut preview = world.clone();
    preview_roof_on_world(&mut preview, &pat_plan);
    assert_eq!(roof_state(&preview).pattern, "MMSuburban2Roof");

    let mut pat_hist = interp
        .build_commit_roof(&mut world, &pat_plan)
        .unwrap()
        .expect("commit roof pattern");
    assert_eq!(pat_hist.net_cost(), 0);
    assert_eq!(world.budget.funds, 500);
    assert_eq!(roof_state(&world).pattern, "MMSuburban2Roof");
    assert_eq!(roof_state(&world).pitch, RoofPitch::Medium);

    // Switch pitch -> Steep (1.0).
    let pitch_plan = plan_roof_pitch(&world, RoofPitch::Steep);
    assert!(pitch_plan.valid);
    let mut pitch_hist = interp
        .build_commit_roof(&mut world, &pitch_plan)
        .unwrap()
        .expect("commit roof pitch");
    assert_eq!(roof_state(&world).pitch, RoofPitch::Steep);
    assert_eq!(roof_state(&world).pitch.as_f32(), 1.0);

    // Combined edit -> Flat + gravel1.
    let both = plan_roof_edit(&world, Some("gravel1"), Some(RoofPitch::Flat));
    assert!(both.valid);
    let mut both_hist = interp
        .build_commit_roof(&mut world, &both)
        .unwrap()
        .expect("commit combined roof edit");
    assert_eq!(roof_state(&world).pattern, "gravel1");
    assert_eq!(roof_state(&world).pitch, RoofPitch::Flat);

    // Undo all 3 -> ROOF_META_ARRAY removed completely!
    assert!(interp.build_undo_entry(&mut world, &mut both_hist).unwrap());
    assert_eq!(roof_state(&world).pattern, "MMSuburban2Roof");
    assert_eq!(roof_state(&world).pitch, RoofPitch::Steep);
    assert!(
        interp
            .build_undo_entry(&mut world, &mut pitch_hist)
            .unwrap()
    );
    assert_eq!(roof_state(&world).pitch, RoofPitch::Medium);
    assert!(interp.build_undo_entry(&mut world, &mut pat_hist).unwrap());
    assert!(!world.arrays.contains_key(&ROOF_META_ARRAY));
    assert_eq!(roof_state(&world).pattern, DEFAULT_ROOF_PATTERN);

    // Redo restores pattern + pitch.
    assert!(interp.build_redo_entry(&mut world, &mut pat_hist).unwrap());
    assert!(
        interp
            .build_redo_entry(&mut world, &mut pitch_hist)
            .unwrap()
    );
    assert_eq!(roof_state(&world).pattern, "MMSuburban2Roof");
    assert_eq!(roof_state(&world).pitch, RoofPitch::Steep);

    // Test HouseView native pitch (`unknown_word` f32 bits) + stem parsing.
    let view_steep = sims_formats::lot::HouseView {
        version: 62,
        fields: [0; 4],
        camera_direction: 0,
        unknown_shorts: [0; 2],
        unknown_word: 1.0f32.to_bits(),
        roof: "r4_".to_owned(),
        tail: Vec::new(),
    };
    assert_eq!(
        RoofState::from_house_view(&view_steep),
        RoofState {
            pattern: "r4_".to_owned(),
            pitch: RoofPitch::Steep,
        }
    );
}
