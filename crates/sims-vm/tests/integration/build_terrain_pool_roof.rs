use sims_content::Install;
use sims_formats::lot::Array;
use sims_sim::World;
use sims_sim::load::{ExpandedWall, FLOORS, WALLS};
use sims_vm::boot::save::Saved;
use sims_vm::boot::{Frames, Lot};
use sims_vm::{
    ARCHITECTURE_BUDGET, BuildPrices, DEFAULT_GRASS_PRICE, DEFAULT_POOL_PRICE,
    DEFAULT_ROOF_PATTERN, DEFAULT_TERRAIN_PRICE, DEFAULT_WATER_PRICE, FLAG_LOCKED, FloorDragMode,
    GRASS_ARRAY, GRASS_RESTORED_VALUE, Interpreter, MAX_TERRAIN_SLOPE, PoolMode, ROOF_META_ARRAY,
    RoofPitch, RoofState, Stream, TARGET_GRASS_ARRAY, TERRAIN_DIRT_GRASS, TerrainMode, ToolPrices,
    WALL_WEST, WallDragMode, WallStyle, WaterMode, build_refund, is_grass_tile_editable,
    is_pool_tile, is_terrain_vertex_editable, is_water_tile, plan_floor_edit, plan_pool_edit,
    plan_roof_edit, plan_roof_edit_with_base, plan_roof_pattern, plan_roof_pattern_with_base,
    plan_roof_pitch, plan_roof_pitch_with_base, plan_terrain_edit, plan_wall_drag, plan_water_edit,
    preview_pool_on_world, preview_roof_on_world, preview_terrain_on_world, preview_water_on_world,
    roof_state, roof_state_with_base, terrain_vertex_height,
};
use std::path::PathBuf;

const FULL: usize = 64;
const WALL_CELL: usize = 14;

fn empty_array(stride: usize, fill: u8) -> Array {
    Array {
        width: FULL,
        height: FULL,
        stride,
        encoding: 0,
        data: vec![fill; FULL * FULL * stride],
    }
}

fn synthetic_world(size: i16, funds: i32, base_height: u8) -> World {
    let mut world = World::empty();
    world.size = size;
    world.budget.funds = funds;
    world.budget.days = vec![Some([0; 8])];
    world.arrays.insert(0, empty_array(4, base_height));
    world.arrays.insert(FLOORS[0], empty_array(2, 0));
    world.arrays.insert(FLOORS[1], empty_array(2, 0));
    world.arrays.insert(WALLS[0], empty_array(WALL_CELL, 0));
    world.arrays.insert(WALLS[1], empty_array(WALL_CELL, 0));
    world.arrays.insert(3, empty_array(2, 0));
    world.arrays.insert(103, empty_array(2, 0));
    world.arrays.insert(GRASS_ARRAY, empty_array(1, 50u8));
    world
        .arrays
        .insert(TARGET_GRASS_ARRAY, empty_array(1, 50u8));
    world.arrays.insert(8, empty_array(1, 0));
    world.arrays.insert(108, empty_array(1, 0));
    world.arrays.insert(9, empty_array(1, 0xff));
    world.arrays.insert(10, empty_array(1, 0xff));
    world.rebuild_rooms().expect("rebuild rooms");
    world
}

fn place_dummy_object(world: &mut World, id: u16, tile: [i32; 2], level: i32) {
    let grid_id = if level <= 1 { 3u16 } else { 103u16 };
    let off = cell(tile[0] as usize, tile[1] as usize) * 2;
    let prev_head = world
        .arrays
        .get(&grid_id)
        .and_then(|a| a.data.get(off..off + 2))
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .unwrap_or(0);
    let mut data = vec![0i16; 64];
    data[14] = 0; // SLOT
    data[26] = 0; // BEFORE
    let slots = vec![sims_formats::saved_objects::Slot {
        unknown: 0,
        object: prev_head as i16,
    }];
    world.objects.insert(
        id,
        sims_sim::Object {
            id,
            guid: 0x1234_5678,
            footprint: [0; 4],
            position: [tile[0] * 16 + 8, tile[1] * 16 + 8, level],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data,
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots,
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        },
    );
    if prev_head != 0
        && let Some(old) = world.objects.get_mut(&prev_head)
    {
        old.data[26] = id as i16;
        old.data[14] = 0;
    }
    if let Some(arr) = world.arrays.get_mut(&grid_id)
        && let Some(dst) = arr.data.get_mut(off..off + 2)
    {
        dst.copy_from_slice(&id.to_le_bytes());
    }
}

fn place_slot_child_object(
    world: &mut World,
    id: u16,
    parent_id: u16,
    position_tile: [i32; 2],
    level: i32,
) {
    let mut data = vec![0i16; 64];
    data[2] = parent_id as i16; // CONTAINER
    data[14] = 1; // SLOT = 1 (surface slot)
    data[26] = parent_id as i16; // BEFORE = parent
    world.objects.insert(
        id,
        sims_sim::Object {
            id,
            guid: 0x1234_5678,
            footprint: [0; 4],
            position: [position_tile[0] * 16 + 8, position_tile[1] * 16 + 8, level],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data,
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: vec![sims_formats::saved_objects::Slot {
                unknown: 0,
                object: 0,
            }],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        },
    );
    let parent = world.objects.get_mut(&parent_id).unwrap();
    while parent.slots.len() < 2 {
        parent.slots.push(sims_formats::saved_objects::Slot {
            unknown: 0,
            object: 0,
        });
    }
    parent.slots[1].object = id as i16;
}

fn remove_dummy_object(world: &mut World, id: u16) {
    let Some(obj) = world.objects.remove(&id) else {
        return;
    };
    let next_id = obj.slots.first().map(|s| s.object as u16).unwrap_or(0);
    let before_id = obj.data.get(26).copied().unwrap_or(0) as u16;
    let slot_idx = obj.data.get(14).copied().unwrap_or(0) as usize;
    if before_id != 0 {
        if let Some(prev) = world.objects.get_mut(&before_id)
            && let Some(slot) = prev.slots.get_mut(slot_idx)
        {
            slot.object = next_id as i16;
        }
    } else {
        let grid_id = if obj.position[2] <= 1 { 3u16 } else { 103u16 };
        let tx = (obj.position[0] >> 4) as usize;
        let ty = (obj.position[1] >> 4) as usize;
        let off = cell(tx, ty) * 2;
        if let Some(arr) = world.arrays.get_mut(&grid_id)
            && let Some(dst) = arr.data.get_mut(off..off + 2)
        {
            dst.copy_from_slice(&next_id.to_le_bytes());
        }
    }
    if next_id != 0
        && let Some(next) = world.objects.get_mut(&next_id)
    {
        next.data[26] = before_id as i16;
    }
}

fn cell(x: usize, y: usize) -> usize {
    x * FULL + y
}

fn empty_interpreter() -> (sims_vm::Program, sims_content::Catalog) {
    use std::collections::BTreeMap;
    let mut lib = sims_vm::LibraryData::default();
    let mut normal_words = [0i16; sims_vm::DEFINITION_WORDS];
    normal_words[9] = 4; // object_type = Normal
    let mut portal_words = [0i16; sims_vm::DEFINITION_WORDS];
    portal_words[9] = 8; // object_type = Portal
    lib.definitions.insert(1, normal_words);
    lib.definitions.insert(2, portal_words);
    lib.definition_order = vec![1, 2];
    let mut libraries = BTreeMap::new();
    libraries.insert(1, sims_vm::Library::from(lib));
    let program = sims_vm::Program {
        global: 0,
        libraries,
        semi_globals: BTreeMap::new(),
        careers: None,
        career_texts_end: true,
        labels_hold_no_token: true,
        zoning: BTreeMap::new(),
        animations: Default::default(),
        people: Default::default(),
        icon_frames: None,
        wardrobe: None,
        ordered_wardrobe: None,
        character_files: Default::default(),
        expansions: 0,
        characters: Default::default(),
    };
    let objects = vec![
        sims_content::Object {
            guid: 0x1234_5678,
            resource: 1,
            chunk: 1,
            kind: 4,
            master: 0,
        },
        sims_content::Object {
            guid: 0x1234_5679,
            resource: 1,
            chunk: 2,
            kind: 8,
            master: 0,
        },
    ];
    let mut by_guid = BTreeMap::new();
    by_guid.insert(0x1234_5678, 0);
    by_guid.insert(0x1234_5679, 1);
    let catalog = sims_content::Catalog {
        global: 0,
        objects,
        by_guid,
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    (program, catalog)
}

fn arch_spend(world: &World) -> i32 {
    world.budget.days[0].unwrap_or([0; 8])[usize::from(ARCHITECTURE_BUDGET)]
}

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

    // FLAG_LOCKED (0x20) at (7, 7) blocks vertex (8, 8) and grass at (7, 7).
    world.arrays.get_mut(&8).unwrap().data[cell(7, 7)] |= FLAG_LOCKED;
    assert!(!is_terrain_vertex_editable(&world, 8, 8));
    assert!(!is_grass_tile_editable(&world, 7, 7));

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
fn water_pond_paint_depression_masks_guards_refund_and_undo_redo() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();
    assert_eq!(prices.water, DEFAULT_WATER_PRICE);
    assert_eq!(build_refund(prices.water), 12);

    // Start at elevation 3 so pond depression is visible.
    let mut world = synthetic_world(20, 500, 3);
    // Test optional Arry 10 creation & Undo removal.
    world.arrays.remove(&10);

    let paint = plan_water_edit(&world, [5, 5], [6, 6], WaterMode::Paint, &prices);
    assert!(paint.valid && paint.affordable);
    assert!(paint.created_water_array);
    assert_eq!(paint.net_cost, 4 * 15);
    assert!(
        !paint.height_changes.is_empty(),
        "pond should depress elevated basin"
    );

    let mut preview = world.clone();
    preview_water_on_world(&mut preview, &paint);
    assert!(is_water_tile(&preview, 5, 5));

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
    assert_eq!(terrain_vertex_height(&world, 6, 6), Some(2));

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

    // Locked river tile refuses removal.
    world.arrays.get_mut(&8).unwrap().data[cell(5, 5)] |= FLAG_LOCKED;
    let locked_rem = plan_water_edit(&world, [5, 5], [5, 5], WaterMode::Remove, &prices);
    assert!(!locked_rem.valid, "locked river tile must refuse removal");
    world.arrays.get_mut(&8).unwrap().data[cell(5, 5)] &= !FLAG_LOCKED;

    // Undo remove -> Undo paint -> Arry 10 removed & elevation + funds restored!
    assert!(interp.build_undo_entry(&mut world, &mut rem_hist).unwrap());
    assert_eq!(world.arrays[&10].data[cell(5, 5)], 0x0c);
    assert!(
        interp
            .build_undo_entry(&mut world, &mut paint_hist)
            .unwrap()
    );
    assert!(!world.arrays.contains_key(&10));
    assert_eq!(terrain_vertex_height(&world, 6, 6), Some(3));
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

#[test]
fn live_goth_lot_terrain_water_pool_roof_undo_redo_and_save_restore() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let house_path = root.join("UserData/Houses/House05.iff");
    let frames = Frames {
        after: Vec::new(),
        every: Vec::new(),
    };
    let mut lot = Lot::load(&root, &house_path, &[], frames.clone()).expect("load Goth house");
    let prices = ToolPrices::default();
    let initial_funds = lot.world().budget.funds;
    let initial_arch = arch_spend(lot.world());

    // Find a clean 4x4 open flat backyard block (away from walls/objects/roads).
    let mut anchor = None;
    let size = usize::try_from(lot.world().size).unwrap();
    'search: for x in 4..size.saturating_sub(8) {
        for y in 4..size.saturating_sub(8) {
            let ok_pool = plan_pool_edit(
                lot.world(),
                [x as i32, y as i32],
                [x as i32 + 1, y as i32 + 1],
                PoolMode::Dig,
                &prices,
            )
            .valid;
            let ok_water = plan_water_edit(
                lot.world(),
                [x as i32 + 3, y as i32],
                [x as i32 + 4, y as i32 + 1],
                WaterMode::Paint,
                &prices,
            )
            .valid;
            let ok_terr = is_terrain_vertex_editable(lot.world(), x + 4, y + 4);
            if ok_pool && ok_water && ok_terr {
                anchor = Some((x, y));
                break 'search;
            }
        }
    }
    let (ax, ay) = anchor.expect("Goth backyard must have an open flat area");
    let tx = (ax + 4) as i32;
    let ty = (ay + 4) as i32;
    let initial_h = terrain_vertex_height(lot.world(), ax + 4, ay + 4).unwrap();

    // 1. Raise terrain (+$1)
    let raise_plan =
        plan_terrain_edit(lot.world(), [tx, ty], [tx, ty], TerrainMode::Raise, &prices);
    assert!(lot.build_commit_terrain(&raise_plan).unwrap());
    assert_eq!(
        terrain_vertex_height(lot.world(), ax + 4, ay + 4),
        Some(initial_h + 1)
    );

    // 2. Restore grass on disturbed tile (+$1)
    let grass_plan = plan_terrain_edit(
        lot.world(),
        [tx, ty],
        [tx, ty],
        TerrainMode::RestoreGrass,
        &prices,
    );
    assert!(lot.build_commit_terrain(&grass_plan).unwrap());
    assert_eq!(
        lot.world().arrays[&GRASS_ARRAY].data[cell(ax + 4, ay + 4)] as i8,
        GRASS_RESTORED_VALUE
    );

    // 3. Paint 2x2 pond (+$60)
    let pond_plan = plan_water_edit(
        lot.world(),
        [ax as i32 + 3, ay as i32],
        [ax as i32 + 4, ay as i32 + 1],
        WaterMode::Paint,
        &prices,
    );
    assert!(lot.build_commit_water(&pond_plan).unwrap());
    assert!(is_water_tile(lot.world(), ax + 3, ay));

    // 4. Dig 2x2 swimming pool (+$300)
    let pool_plan = plan_pool_edit(
        lot.world(),
        [ax as i32, ay as i32],
        [ax as i32 + 1, ay as i32 + 1],
        PoolMode::Dig,
        &prices,
    );
    assert!(lot.build_commit_pool(&pool_plan).unwrap());
    assert!(is_pool_tile(lot.world(), ax, ay));
    assert!(lot.world().rooms.rooms.values().any(|r| r.pool));

    // 5. Switch roof pitch preserving House05's HOUS 0 baseline (`r3_`, `Steep`),
    // then switch pattern to `r1_` (must not be treated as a no-op!).
    let goth_house = sims_content::House::load(&house_path, lot.catalog()).expect("parse House05");
    let goth_base = RoofState::from_house_view(goth_house.view.as_ref().expect("House05 HOUS 0"));
    assert_eq!(
        goth_base,
        RoofState {
            pattern: "r3_".to_owned(),
            pitch: RoofPitch::Steep,
        }
    );
    assert_eq!(lot.roof_state_with_base(&goth_base), goth_base);
    let roof_pitch_plan = plan_roof_pitch_with_base(lot.world(), &goth_base, RoofPitch::Shallow);
    assert!(roof_pitch_plan.valid);
    assert_eq!(roof_pitch_plan.after.pattern, "r3_");
    assert!(lot.build_commit_roof(&roof_pitch_plan).unwrap());
    assert_eq!(
        lot.roof_state_with_base(&goth_base),
        RoofState {
            pattern: "r3_".to_owned(),
            pitch: RoofPitch::Shallow,
        }
    );
    let roof_pat_plan = plan_roof_pattern_with_base(lot.world(), &goth_base, "r1_");
    assert!(roof_pat_plan.valid);
    assert!(lot.build_commit_roof(&roof_pat_plan).unwrap());
    assert_eq!(
        lot.roof_state_with_base(&goth_base),
        RoofState {
            pattern: "r1_".to_owned(),
            pitch: RoofPitch::Shallow,
        }
    );

    // Check exact Architecture budget accounting (+1 + 1 + 60 + 300 = +362).
    assert_eq!(lot.world().budget.funds, initial_funds - 362);
    assert_eq!(arch_spend(lot.world()), initial_arch + 362);

    // Undo all 6 steps in chronological reverse order!
    for _ in 0..6 {
        assert!(lot.undo().unwrap());
    }
    assert!(!lot.can_undo());
    assert!(lot.can_redo());
    assert_eq!(lot.world().budget.funds, initial_funds);
    assert_eq!(arch_spend(lot.world()), initial_arch);
    assert_eq!(
        terrain_vertex_height(lot.world(), ax + 4, ay + 4),
        Some(initial_h)
    );
    assert!(!is_water_tile(lot.world(), ax + 3, ay));
    assert!(!is_pool_tile(lot.world(), ax, ay));
    assert!(!lot.world().arrays.contains_key(&ROOF_META_ARRAY));
    assert_eq!(lot.roof_state_with_base(&goth_base), goth_base);

    // Redo all 6 steps!
    for _ in 0..6 {
        assert!(lot.redo().unwrap());
    }
    assert!(!lot.can_redo());
    assert_eq!(lot.world().budget.funds, initial_funds - 362);
    assert_eq!(lot.roof_state_with_base(&goth_base).pattern, "r1_");
    assert_eq!(
        lot.roof_state_with_base(&goth_base).pitch,
        RoofPitch::Shallow
    );
    assert!(is_pool_tile(lot.world(), ax, ay));
    assert!(is_water_tile(lot.world(), ax + 3, ay));

    // Save -> encode -> decode -> restore into a fresh Goth Lot!
    let encoded = lot.save().expect("save lot").encode();
    let decoded = Saved::decode(&encoded).expect("decode saved lot");
    let mut restored = Lot::load(&root, &house_path, &[], frames).expect("reload Goth");
    restored.restore(decoded).expect("restore saved lot");
    assert_eq!(restored.world().budget.funds, initial_funds - 362);
    assert_eq!(
        terrain_vertex_height(restored.world(), ax + 4, ay + 4),
        Some(initial_h + 1)
    );
    assert!(is_water_tile(restored.world(), ax + 3, ay));
    assert!(is_pool_tile(restored.world(), ax, ay));
    assert!(restored.world().rooms.rooms.values().any(|r| r.pool));
    assert_eq!(
        restored.roof_state_with_base(&goth_base),
        RoofState {
            pattern: "r1_".to_owned(),
            pitch: RoofPitch::Shallow,
        }
    );

    // Verify native HOUS 0 roof parsing across real Complete Collection houses.
    let install = Install::detect(&root).expect("detect install");
    for (rel, expected_pitch, expected_pat) in [
        ("UserData/Houses/House01.iff", RoofPitch::Medium, "r1_"),
        ("UserData/Houses/House02.iff", RoofPitch::Steep, "r4_"),
        ("UserData/Houses/House05.iff", RoofPitch::Steep, "r3_"),
        ("UserData/Houses/House07.iff", RoofPitch::Shallow, "r1_"),
    ] {
        let p = install.file(rel).expect("house file");
        let h = sims_content::House::load(&p, lot.catalog()).expect("parse house");
        let view = h.view.as_ref().expect("HOUS 0");
        assert_eq!(
            RoofState::from_house_view(view),
            RoofState {
                pattern: expected_pat.to_owned(),
                pitch: expected_pitch,
            },
            "{rel} HOUS 0 roof mismatch"
        );
    }
}

#[test]
fn terrain_level_clamps_asymmetric_fixed_neighbors() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();
    let mut clamp_world = synthetic_world(16, 500, 10);
    for vx in 0..=16usize {
        let h = if vx <= 4 {
            15u8
        } else if vx >= 8 {
            5u8
        } else {
            10u8
        };
        for vy in 0..=16usize {
            if vx > 0 && vy > 0 {
                clamp_world.arrays.get_mut(&0).unwrap().data[cell(vx - 1, vy - 1) * 4 + 3] = h;
            }
            if vx < 16 && vy > 0 {
                clamp_world.arrays.get_mut(&0).unwrap().data[cell(vx, vy - 1) * 4] = h;
            }
            if vx > 0 && vy < 16 {
                clamp_world.arrays.get_mut(&0).unwrap().data[cell(vx - 1, vy) * 4 + 2] = h;
            }
            if vx < 16 && vy < 16 {
                clamp_world.arrays.get_mut(&0).unwrap().data[cell(vx, vy) * 4 + 1] = h;
            }
        }
    }
    let clamped = plan_terrain_edit(&clamp_world, [4, 6], [7, 6], TerrainMode::Level, &prices);
    assert!(clamped.valid);
    interp
        .build_commit_terrain(&mut clamp_world, &clamped)
        .unwrap()
        .unwrap();
    let h5 = terrain_vertex_height(&clamp_world, 5, 6).unwrap();
    let h6 = terrain_vertex_height(&clamp_world, 6, 6).unwrap();
    let h7 = terrain_vertex_height(&clamp_world, 7, 6).unwrap();
    assert!(
        h7 <= 10,
        "vertex bordering fixed height 5 must clamp to <= 10, got {h7}"
    );
    assert!(h5.abs_diff(h6) <= MAX_TERRAIN_SLOPE);
    assert!(h6.abs_diff(h7) <= MAX_TERRAIN_SLOPE);
}

#[test]
fn undo_and_redo_enforce_live_terrain_pond_and_pool_guards() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();
    let mut world = synthetic_world(20, 1000, 3);

    // 1. Pool demolish -> Sim moves onto dry tile -> Undo MUST refuse without changing world/funds!
    let dig = plan_pool_edit(&world, [6, 6], [7, 7], PoolMode::Dig, &prices);
    let mut dig_hist = interp.build_commit_pool(&mut world, &dig).unwrap().unwrap();
    let demo = plan_pool_edit(&world, [6, 6], [7, 7], PoolMode::Demolish, &prices);
    let mut demo_hist = interp
        .build_commit_pool(&mut world, &demo)
        .unwrap()
        .unwrap();
    let funds_after_demo = world.budget.funds;
    place_dummy_object(&mut world, 50, [6, 6], 1);
    let snapshot_with_sim = world.clone();
    assert!(
        !interp.build_undo_entry(&mut world, &mut demo_hist).unwrap(),
        "undoing pool demolition under an occupant must be refused"
    );
    assert_eq!(world.budget.funds, funds_after_demo);
    assert!(!is_pool_tile(&world, 6, 6));
    assert_eq!(world.arrays[&9].data, snapshot_with_sim.arrays[&9].data);

    // Removing the occupant allows Undo to succeed.
    remove_dummy_object(&mut world, 50);
    assert!(interp.build_undo_entry(&mut world, &mut demo_hist).unwrap());
    assert!(is_pool_tile(&world, 6, 6));

    // Undo pool dig, then place a floor / lock / object -> Redo pool dig MUST refuse!
    assert!(interp.build_undo_entry(&mut world, &mut dig_hist).unwrap());
    let foff = cell(6, 6) * 2;
    world.arrays.get_mut(&FLOORS[0]).unwrap().data[foff..foff + 2]
        .copy_from_slice(&1u16.to_le_bytes());
    let funds_before_redo = world.budget.funds;
    assert!(
        !interp.build_redo_entry(&mut world, &mut dig_hist).unwrap(),
        "redoing pool dig over a newly laid floor must be refused"
    );
    assert_eq!(world.budget.funds, funds_before_redo);
    assert!(!is_pool_tile(&world, 6, 6));
    world.arrays.get_mut(&FLOORS[0]).unwrap().data[foff..foff + 2].copy_from_slice(&[0, 0]);
    world.arrays.get_mut(&8).unwrap().data[cell(6, 6)] |= FLAG_LOCKED;
    assert!(
        !interp.build_redo_entry(&mut world, &mut dig_hist).unwrap(),
        "redoing pool dig over a locked tile must be refused"
    );
    world.arrays.get_mut(&8).unwrap().data[cell(6, 6)] &= !FLAG_LOCKED;
    assert!(interp.build_redo_entry(&mut world, &mut dig_hist).unwrap());
    assert!(is_pool_tile(&world, 6, 6));

    // 2. Terrain Undo/Redo refused if an incident tile gains an object.
    let raise = plan_terrain_edit(&world, [12, 12], [12, 12], TerrainMode::Raise, &prices);
    let mut raise_hist = interp
        .build_commit_terrain(&mut world, &raise)
        .unwrap()
        .unwrap();
    place_dummy_object(&mut world, 51, [12, 12], 1);
    assert!(
        !interp
            .build_undo_entry(&mut world, &mut raise_hist)
            .unwrap(),
        "undoing terrain raise under an object must be refused"
    );
    assert_eq!(terrain_vertex_height(&world, 12, 12), Some(4));
    remove_dummy_object(&mut world, 51);
    assert!(
        interp
            .build_undo_entry(&mut world, &mut raise_hist)
            .unwrap()
    );
    assert_eq!(terrain_vertex_height(&world, 12, 12), Some(3));

    // 3. Pond Paint Undo refused if a tile becomes locked or occupied.
    let pond = plan_water_edit(&world, [15, 15], [15, 15], WaterMode::Paint, &prices);
    let mut pond_hist = interp
        .build_commit_water(&mut world, &pond)
        .unwrap()
        .unwrap();
    world.arrays.get_mut(&8).unwrap().data[cell(15, 15)] |= FLAG_LOCKED;
    assert!(
        !interp.build_undo_entry(&mut world, &mut pond_hist).unwrap(),
        "undoing pond paint on a locked tile must be refused"
    );
    assert!(is_water_tile(&world, 15, 15));
    world.arrays.get_mut(&8).unwrap().data[cell(15, 15)] &= !FLAG_LOCKED;
    assert!(interp.build_undo_entry(&mut world, &mut pond_hist).unwrap());
    assert!(!is_water_tile(&world, 15, 15));
}

#[test]
fn roof_baseline_preserves_untouched_hous0_fields_and_avoids_double_strip() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut world = synthetic_world(16, 500, 0);
    let base = RoofState {
        pattern: "r3_".to_owned(),
        pitch: RoofPitch::Steep,
    };

    assert_eq!(roof_state_with_base(&world, &base), base);
    assert!(!world.arrays.contains_key(&ROOF_META_ARRAY));

    // Pitch-only edit preserves `r3_` from `HOUS 0` baseline.
    let pitch_only = plan_roof_pitch_with_base(&world, &base, RoofPitch::Shallow);
    assert!(pitch_only.valid);
    assert_eq!(pitch_only.before, base);
    assert_eq!(pitch_only.after.pattern, "r3_");
    assert_eq!(pitch_only.after.pitch, RoofPitch::Shallow);
    let mut pitch_hist = interp
        .build_commit_roof(&mut world, &pitch_only)
        .unwrap()
        .unwrap();
    assert_eq!(roof_state_with_base(&world, &base).pattern, "r3_");
    assert_eq!(
        roof_state_with_base(&world, &base).pitch,
        RoofPitch::Shallow
    );

    // Undo removes `ROOF_META_ARRAY` and resolves back to `HOUS 0` baseline.
    assert!(
        interp
            .build_undo_entry(&mut world, &mut pitch_hist)
            .unwrap()
    );
    assert!(!world.arrays.contains_key(&ROOF_META_ARRAY));
    assert_eq!(roof_state_with_base(&world, &base), base);

    // Selecting `r1_` on a house whose baseline is `r3_` is valid (not a no-op).
    let select_r1 = plan_roof_pattern_with_base(&world, &base, "r1_");
    assert!(select_r1.valid);
    assert_eq!(select_r1.after.pattern, "r1_");
    assert_eq!(select_r1.after.pitch, RoofPitch::Steep);

    // Normalization strips `.bmp` once: `tile.bmp.bmp` -> `tile.bmp` and reads back identically.
    let dbl = plan_roof_edit_with_base(&world, &base, Some("tile.bmp.bmp"), None);
    assert!(dbl.valid);
    assert_eq!(dbl.after.pattern, "tile.bmp");
    interp.build_commit_roof(&mut world, &dbl).unwrap().unwrap();
    assert_eq!(roof_state_with_base(&world, &base).pattern, "tile.bmp");
}

#[test]
fn leveling_preexisting_cliff_never_creates_new_slope_above_five() {
    let prices = ToolPrices::default();
    let set_v = |world: &mut World, vx: usize, vy: usize, h: u8| {
        if vx > 0 && vy > 0 {
            world.arrays.get_mut(&0).unwrap().data[cell(vx - 1, vy - 1) * 4 + 3] = h;
        }
        if vx < 64 && vy > 0 {
            world.arrays.get_mut(&0).unwrap().data[cell(vx, vy - 1) * 4] = h;
        }
        if vx > 0 && vy < 64 {
            world.arrays.get_mut(&0).unwrap().data[cell(vx - 1, vy) * 4 + 2] = h;
        }
        if vx < 64 && vy < 64 {
            world.arrays.get_mut(&0).unwrap().data[cell(vx, vy) * 4 + 1] = h;
        }
    };
    let check_mode = |mode: TerrainMode| {
        let (program, catalog) = empty_interpreter();
        let interp = Interpreter::new(&program, &catalog, Stream::Global);
        let mut world = synthetic_world(16, 500, 15);
        // Set up Sol's fixture: three editable vertices along y=6 at x=5,6,7
        // with heights [0, 25, 25], and fixed neighbors at y=5/y=7 holding 15
        // and x=4 holding 0, x=8 holding 20 so old internal slope on (5,6)-(6,6)
        // is 25 and (6,6)-(7,6) is 0.
        for vx in 0..=16usize {
            for vy in 0..=16usize {
                let h = if vy == 6 && vx == 5 {
                    0
                } else if vy == 6 && (vx == 6 || vx == 7) {
                    25
                } else if vy == 6 && vx == 4 {
                    0
                } else if vy == 6 && vx == 8 {
                    20
                } else {
                    15
                };
                set_v(&mut world, vx, vy, h);
            }
        }
        // Snapshot every original orthogonal edge difference in the area.
        let mut orig = [[0u8; 17]; 17];
        for (vx, col) in orig.iter_mut().enumerate() {
            for (vy, slot) in col.iter_mut().enumerate() {
                *slot = terrain_vertex_height(&world, vx, vy).unwrap();
            }
        }
        let plan = plan_terrain_edit(&world, [5, 6], [7, 6], mode, &prices);
        if plan.valid {
            interp
                .build_commit_terrain(&mut world, &plan)
                .unwrap()
                .unwrap();
        }
        for vx in 4..=8usize {
            for vy in 5..=7usize {
                let h = terrain_vertex_height(&world, vx, vy).unwrap();
                for (nx, ny) in [(vx + 1, vy), (vx, vy + 1)] {
                    if nx <= 8 && ny <= 7 {
                        let nh = terrain_vertex_height(&world, nx, ny).unwrap();
                        let old_d = orig[vx][vy].abs_diff(orig[nx][ny]);
                        let new_d = h.abs_diff(nh);
                        assert!(
                            new_d <= MAX_TERRAIN_SLOPE.max(old_d),
                            "{mode:?} steepened edge ({vx},{vy})-({nx},{ny}) from {old_d} to {new_d}"
                        );
                    }
                }
            }
        }
    };
    check_mode(TerrainMode::Level);
    check_mode(TerrainMode::LevelAverage);
}

#[test]
fn stale_adjacent_pool_pond_plans_rejected_and_undo_preserves_distant_edits() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();
    let mut world = synthetic_world(20, 1000, 2);

    // Preserve a distant `0x10` sentinel in Arry 9 across edits.
    world.arrays.get_mut(&9).unwrap().data[cell(14, 14)] = 0x10;

    // Plan two adjacent 1-tile pool digs on an existing dry array.
    let p1 = plan_pool_edit(&world, [5, 5], [5, 5], PoolMode::Dig, &prices);
    let p2 = plan_pool_edit(&world, [6, 5], [6, 5], PoolMode::Dig, &prices);
    assert!(p1.valid && p2.valid);
    assert!(interp.build_commit_pool(&mut world, &p1).unwrap().is_some());
    assert_eq!(world.arrays[&9].data[cell(14, 14)], 0x10);
    // Committing stale p2 must be rejected so disconnected `0x00` masks cannot form!
    assert!(
        interp.build_commit_pool(&mut world, &p2).unwrap().is_none(),
        "stale adjacent pool plan must be rejected to prevent disconnected masks"
    );
    assert!(!is_pool_tile(&world, 6, 5));

    // Same stale adjacent check for Pond/Water.
    let w1 = plan_water_edit(&world, [10, 5], [10, 5], WaterMode::Paint, &prices);
    let w2 = plan_water_edit(&world, [11, 5], [11, 5], WaterMode::Paint, &prices);
    assert!(w1.valid && w2.valid);
    assert!(
        interp
            .build_commit_water(&mut world, &w1)
            .unwrap()
            .is_some()
    );
    assert!(
        interp
            .build_commit_water(&mut world, &w2)
            .unwrap()
            .is_none(),
        "stale adjacent pond plan must be rejected to prevent disconnected masks"
    );
    assert!(!is_water_tile(&world, 11, 5));

    // Array creation Undo refuses if a distant tile or `0x10` sentinel was added later.
    world.arrays.remove(&9);
    let create_pool = plan_pool_edit(&world, [5, 10], [5, 10], PoolMode::Dig, &prices);
    assert!(create_pool.valid && create_pool.created_pool_array);
    let mut create_hist = interp
        .build_commit_pool(&mut world, &create_pool)
        .unwrap()
        .unwrap();
    world.arrays.get_mut(&9).unwrap().data[cell(14, 14)] = 0x10;
    assert!(
        !interp
            .build_undo_entry(&mut world, &mut create_hist)
            .unwrap(),
        "undoing array-creation entry must refuse when a distant 0x10 sentinel exists"
    );
    assert_eq!(world.arrays[&9].data[cell(14, 14)], 0x10);
    world.arrays.get_mut(&9).unwrap().data[cell(14, 14)] = 0xff;
    world.arrays.get_mut(&9).unwrap().data[cell(12, 12)] = 0x00;
    assert!(
        !interp
            .build_undo_entry(&mut world, &mut create_hist)
            .unwrap(),
        "undoing array-creation entry must refuse when a distant pool tile exists"
    );
    assert!(is_pool_tile(&world, 12, 12));
    world.arrays.get_mut(&9).unwrap().data[cell(12, 12)] = 0xff;
    assert!(
        interp
            .build_undo_entry(&mut world, &mut create_hist)
            .unwrap()
    );
    assert!(!world.arrays.contains_key(&9));
}

#[test]
fn removing_entire_pond_fills_center_back_to_dry_bank() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();
    let mut world = synthetic_world(20, 500, 3);

    // Paint a 2x2 pond at (5..=6, 5..=6) on flat height 3 -> all 9 vertices drop to 2.
    let paint = plan_water_edit(&world, [5, 5], [6, 6], WaterMode::Paint, &prices);
    assert!(paint.valid);
    interp
        .build_commit_water(&mut world, &paint)
        .unwrap()
        .unwrap();
    for vx in 5..=7 {
        for vy in 5..=7 {
            assert_eq!(terrain_vertex_height(&world, vx, vy), Some(2));
        }
    }

    // Ordinary Remove of all 4 tiles restores EVERY vertex including center (6, 6) to 3!
    let remove_all = plan_water_edit(&world, [5, 5], [6, 6], WaterMode::Remove, &prices);
    assert!(remove_all.valid);
    interp
        .build_commit_water(&mut world, &remove_all)
        .unwrap()
        .unwrap();
    for vx in 5..=7 {
        for vy in 5..=7 {
            assert_eq!(
                terrain_vertex_height(&world, vx, vy),
                Some(3),
                "vertex ({vx}, {vy}) should refill back to surrounding dry bank height 3"
            );
        }
    }

    // Partial removal pins vertices bordering surviving water at 2 while raising dry outer rim.
    let paint2 = plan_water_edit(&world, [5, 5], [6, 6], WaterMode::Paint, &prices);
    interp
        .build_commit_water(&mut world, &paint2)
        .unwrap()
        .unwrap();
    let remove_half = plan_water_edit(&world, [6, 5], [6, 6], WaterMode::Remove, &prices);
    interp
        .build_commit_water(&mut world, &remove_half)
        .unwrap()
        .unwrap();
    assert_eq!(terrain_vertex_height(&world, 6, 6), Some(2));
    assert_eq!(terrain_vertex_height(&world, 7, 6), Some(3));
}

#[test]
fn grow_grass_allows_undo_commits_are_transactional_and_extreme_coords_never_panic() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();
    let mut world = synthetic_world(20, 500, 3);

    // Terrain raise followed by natural `grow_grass` still undoes cleanly.
    let raise = plan_terrain_edit(&world, [10, 10], [10, 10], TerrainMode::Raise, &prices);
    let mut raise_hist = interp
        .build_commit_terrain(&mut world, &raise)
        .unwrap()
        .unwrap();
    world.grow_grass(5).expect("grow grass");
    assert!(
        (world.arrays[&GRASS_ARRAY].data[cell(10, 10)] as i8) > TERRAIN_DIRT_GRASS,
        "grow_grass should advance Arry 6 toward target"
    );
    assert!(
        interp
            .build_undo_entry(&mut world, &mut raise_hist)
            .unwrap(),
        "normal lawn regrowth must not strand terrain undo"
    );
    assert_eq!(terrain_vertex_height(&world, 10, 10), Some(3));
    assert_eq!(world.budget.funds, 500);

    // Pond paint followed by `grow_grass` still undoes cleanly.
    let pond = plan_water_edit(&world, [6, 6], [6, 6], WaterMode::Paint, &prices);
    let mut pond_hist = interp
        .build_commit_water(&mut world, &pond)
        .unwrap()
        .unwrap();
    world.grow_grass(5).expect("grow grass");
    assert!(
        interp.build_undo_entry(&mut world, &mut pond_hist).unwrap(),
        "normal lawn regrowth must not strand pond undo"
    );
    assert!(!is_water_tile(&world, 6, 6));
    assert_eq!(world.budget.funds, 500);

    // Direct interpreter commits stage transactionally: missing budget day faults without mutating world!
    let mut no_budget = synthetic_world(20, 500, 3);
    no_budget.budget.days.clear();
    let before_fault = no_budget.clone();
    let tp = plan_terrain_edit(&no_budget, [8, 8], [8, 8], TerrainMode::Raise, &prices);
    assert!(interp.build_commit_terrain(&mut no_budget, &tp).is_err());
    assert_eq!(no_budget.arrays[&0].data, before_fault.arrays[&0].data);
    let wp = plan_water_edit(&no_budget, [8, 8], [8, 8], WaterMode::Paint, &prices);
    assert!(interp.build_commit_water(&mut no_budget, &wp).is_err());
    assert_eq!(no_budget.arrays[&10].data, before_fault.arrays[&10].data);
    let pp = plan_pool_edit(&no_budget, [8, 8], [8, 8], PoolMode::Dig, &prices);
    assert!(interp.build_commit_pool(&mut no_budget, &pp).is_err());
    assert_eq!(no_budget.arrays[&9].data, before_fault.arrays[&9].data);

    // Extreme i32::MAX / i32::MIN coordinates never panic with overflow checks enabled.
    assert!(
        !plan_terrain_edit(
            &world,
            [i32::MAX, i32::MAX],
            [i32::MAX, i32::MAX],
            TerrainMode::Raise,
            &prices
        )
        .valid
    );
    assert!(
        !plan_water_edit(
            &world,
            [i32::MAX, 5],
            [i32::MAX, 5],
            WaterMode::Paint,
            &prices
        )
        .valid
    );
    assert!(
        !plan_water_edit(
            &world,
            [i32::MIN, i32::MIN],
            [5, 5],
            WaterMode::Paint,
            &prices
        )
        .valid
    );
    assert!(!plan_pool_edit(&world, [5, i32::MAX], [5, i32::MAX], PoolMode::Dig, &prices).valid);
    assert!(!plan_pool_edit(&world, [i32::MIN, 5], [5, 5], PoolMode::Dig, &prices).valid);
}

#[test]
fn round2_disconnected_pool_demolish_undo_multistroke_pond_fill_and_stale_mask_repair() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = ToolPrices::default();

    // 1. Two disconnected pools at different flat elevations (0 and 2) demolished
    // in one drag rectangle MUST undo cleanly!
    let mut world = synthetic_world(20, 2000, 0);
    // Raise a flat 4x4 terrace (vertices 10..=13, 4..=7 -> flat tiles 10..=12, 4..=6) to height 2.
    for _ in 0..2 {
        for vx in 10..=13 {
            for vy in 4..=7 {
                let p = plan_terrain_edit(&world, [vx, vy], [vx, vy], TerrainMode::Raise, &prices);
                assert!(p.valid);
                interp
                    .build_commit_terrain(&mut world, &p)
                    .unwrap()
                    .unwrap();
            }
        }
    }
    let low_pool = plan_pool_edit(&world, [5, 5], [5, 5], PoolMode::Dig, &prices);
    let high_pool = plan_pool_edit(&world, [11, 5], [11, 5], PoolMode::Dig, &prices);
    assert!(low_pool.valid && high_pool.valid);
    interp
        .build_commit_pool(&mut world, &low_pool)
        .unwrap()
        .unwrap();
    interp
        .build_commit_pool(&mut world, &high_pool)
        .unwrap()
        .unwrap();
    assert!(is_pool_tile(&world, 5, 5));
    assert!(is_pool_tile(&world, 11, 5));

    let funds_before_demo = world.budget.funds;
    let demo_both = plan_pool_edit(&world, [5, 5], [11, 5], PoolMode::Demolish, &prices);
    assert!(demo_both.valid && demo_both.net_cost == -120);
    let mut demo_hist = interp
        .build_commit_pool(&mut world, &demo_both)
        .unwrap()
        .unwrap();
    assert!(!is_pool_tile(&world, 5, 5));
    assert!(!is_pool_tile(&world, 11, 5));
    assert!(
        interp.build_undo_entry(&mut world, &mut demo_hist).unwrap(),
        "undoing single-drag demolition of two disconnected pools at distinct elevations must succeed"
    );
    assert!(is_pool_tile(&world, 5, 5));
    assert!(is_pool_tile(&world, 11, 5));
    assert_eq!(world.budget.funds, funds_before_demo);

    // 2. Multi-stroke pond paint lowers shared vertices from 3 -> 1; removing
    // both tiles together refills ALL 6 vertices cleanly back to dry bank 3!
    let mut pond_world = synthetic_world(20, 1000, 3);
    let s1 = plan_water_edit(&pond_world, [5, 5], [5, 5], WaterMode::Paint, &prices);
    interp
        .build_commit_water(&mut pond_world, &s1)
        .unwrap()
        .unwrap();
    let s2 = plan_water_edit(&pond_world, [6, 5], [6, 5], WaterMode::Paint, &prices);
    interp
        .build_commit_water(&mut pond_world, &s2)
        .unwrap()
        .unwrap();
    assert_eq!(terrain_vertex_height(&pond_world, 6, 5), Some(1));
    assert_eq!(terrain_vertex_height(&pond_world, 6, 6), Some(1));
    let rem_both = plan_water_edit(&pond_world, [5, 5], [6, 5], WaterMode::Remove, &prices);
    assert!(rem_both.valid);
    interp
        .build_commit_water(&mut pond_world, &rem_both)
        .unwrap()
        .unwrap();
    for vx in 5..=7 {
        for vy in 5..=6 {
            assert_eq!(
                terrain_vertex_height(&pond_world, vx, vy),
                Some(3),
                "multi-stroke pond vertex ({vx}, {vy}) must refill all the way back to bank height 3"
            );
        }
    }

    // 3. Fresh edit that repairs an existing stale/disconnected mask (two
    // adjacent wet tiles both at `0x00`) must succeed cleanly!
    let mut repair_world = synthetic_world(20, 1000, 0);
    repair_world.arrays.get_mut(&10).unwrap().data[cell(5, 5)] = 0x00;
    repair_world.arrays.get_mut(&10).unwrap().data[cell(6, 5)] = 0x00;
    let repair_rem = plan_water_edit(&repair_world, [6, 5], [6, 5], WaterMode::Remove, &prices);
    assert!(repair_rem.valid);
    assert!(
        interp
            .build_commit_water(&mut repair_world, &repair_rem)
            .unwrap()
            .is_some(),
        "removing one tile of an existing stale 0x00/0x00 pair must succeed"
    );
    assert_eq!(repair_world.arrays[&10].data[cell(5, 5)], 0x00);
    assert_eq!(repair_world.arrays[&10].data[cell(6, 5)], 0xff);
}

#[test]
fn build_parity_locked_tiles_sloped_fences_upper_perimeter_and_wall_object_blocking() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut prices = BuildPrices::default();
    prices.floors.insert(1, 10);
    prices.walls.insert(1, 10);
    let mut world = synthetic_world(20, 5000, 0);

    // 1. FLAG_LOCKED (0x20) blocks walls (including unlocked neighbors sharing the
    //    cardinal edge, `0x496e3a`), floors, and wallpaper (`0x4887a4`).
    world.arrays.get_mut(&8).unwrap().data[cell(5, 5)] |= FLAG_LOCKED;
    assert!(!sims_vm::is_buildable_tile(&world, 5, 5, 1));
    assert!(!sims_vm::is_buildable_tile(&world, 5, 5, 2));
    assert!(
        !plan_wall_drag(
            &world,
            [5, 5],
            [6, 5],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid
    );
    assert!(
        !plan_wall_drag(
            &world,
            [6, 5],
            [6, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "locked cardinal neighbor must block shared WEST wall edge"
    );
    assert!(
        !plan_floor_edit(
            &world,
            [5, 5],
            [5, 5],
            1,
            1,
            FloorDragMode::Lay,
            &prices,
            None
        )
        .valid
    );
    world.arrays.get_mut(&8).unwrap().data[cell(5, 5)] &= !FLAG_LOCKED;

    // 2. Sloped terrain on level 1: standard walls refuse (`0x494efc`),
    //    while fences (`styles 2, 12, 13, 14`) succeed (`0x49533d..0x4953fe`).
    let tool_prices = ToolPrices::default();
    let raise = plan_terrain_edit(&world, [10, 10], [10, 10], TerrainMode::Raise, &tool_prices);
    interp
        .build_commit_terrain(&mut world, &raise)
        .unwrap()
        .unwrap();
    // Tile (10, 10) is now sloped (NW corner = 1, others = 0).
    let std_on_slope = plan_wall_drag(
        &world,
        [10, 10],
        [11, 10],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        !std_on_slope.valid,
        "standard wall must refuse sloped ground"
    );
    // Standard wall on flat (11, 10) adjacent to sloped (10, 10) along WEST edge
    // must also refuse because both sides must be flat at equal elevation (`0x494efc`).
    let std_adjacent_slope = plan_wall_drag(
        &world,
        [11, 10],
        [11, 11],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        !std_adjacent_slope.valid,
        "standard wall adjacent to sloped tile must refuse"
    );
    let fence_on_slope = plan_wall_drag(
        &world,
        [10, 10],
        [11, 10],
        1,
        WallStyle::WhitePicket,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        fence_on_slope.valid,
        "level-1 fence must allow sloped terrain"
    );
    assert!(
        interp
            .build_commit_wall(&mut world, &fence_on_slope)
            .unwrap()
            .is_some()
    );

    // 3. Level-2 cardinal walls on East/South perimeter edges of an upper-story
    //    room must be allowed (`0x49543f..0x4954b9`).
    let room_box = plan_wall_drag(
        &world,
        [4, 4],
        [7, 7],
        1,
        WallStyle::Standard,
        WallDragMode::RoomBox,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &room_box)
        .unwrap()
        .unwrap();
    // Room covers tiles x=4..=6, y=4..=6, so level-2 perimeter East wall lives on
    // tile (7, 4..=6) WALL_WEST and South wall lives on tile (4..=6, 7) WALL_NORTH!
    let l2_east = plan_wall_drag(
        &world,
        [7, 4],
        [7, 7],
        2,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        l2_east.valid,
        "level-2 East perimeter wall must be supported by adjacent indoor tile"
    );
    assert!(
        interp
            .build_commit_wall(&mut world, &l2_east)
            .unwrap()
            .is_some()
    );
    let l2_south = plan_wall_drag(
        &world,
        [4, 7],
        [7, 7],
        2,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        l2_south.valid,
        "level-2 South perimeter wall must be supported by adjacent indoor tile"
    );
    assert!(
        interp
            .build_commit_wall(&mut world, &l2_south)
            .unwrap()
            .is_some()
    );

    // 4. Diagonal wall blocked by ANY non-cursor furniture object (`0x495543..0x495578`).
    place_dummy_object(&mut world, 101, [14, 14], 1);
    let diag_blocked = plan_wall_drag(
        &world,
        [14, 14],
        [15, 15],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        !diag_blocked.valid,
        "non-person furniture object must block diagonal wall across its tile"
    );

    // 5. Cardinal wall blocked by object `data[13]` forbid bits (`0x100..=0x800`,
    //    `0x4955bb..0x4957a7`) on both sides of the edge across rotations.
    place_dummy_object(&mut world, 102, [14, 6], 1);
    // Facing 0 (North), forbid local NORTH (`0x0100`) -> blocks WALL_NORTH on (14, 6).
    world.objects.get_mut(&102).unwrap().data[1] = 0;
    world.objects.get_mut(&102).unwrap().data[13] = 0x0100;
    let north_blocked = plan_wall_drag(
        &world,
        [14, 6],
        [15, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        !north_blocked.valid,
        "object with 0x100 forbid bit facing 0 must block North wall"
    );
    // Rotating object to facing 4 (South, +180°) rotates local NORTH to world SOUTH,
    // so world WALL_NORTH on (14, 6) is now allowed while WALL_NORTH on (14, 7)
    // (which is SOUTH of (14, 6)) is blocked!
    world.objects.get_mut(&102).unwrap().data[1] = 4;
    let north_allowed = plan_wall_drag(
        &world,
        [14, 6],
        [15, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        north_allowed.valid,
        "rotated object must allow opposite North edge"
    );
    let south_blocked = plan_wall_drag(
        &world,
        [14, 7],
        [15, 7],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(
        !south_blocked.valid,
        "rotated object must block its South edge (`(14, 7) WALL_NORTH`)"
    );

    // 6. In-use object (`data[62] > 0`, `0x496ea8..0x496f4b`) AND multipart
    //    sibling in-use (`0x496ee0..0x496eff`) block adjacent cardinal walls.
    world.objects.get_mut(&102).unwrap().data[13] = 0;
    world.objects.get_mut(&102).unwrap().data[62] = 1;
    assert!(
        !plan_wall_drag(
            &world,
            [14, 6],
            [15, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "in-use object (data[62] > 0) must block adjacent cardinal wall"
    );
    world.objects.get_mut(&102).unwrap().data[62] = 0;
    // Place a multipart sibling on a THIRD tile (14, 8) and mark the sibling in use.
    place_dummy_object(&mut world, 103, [14, 8], 1);
    world.objects.get_mut(&102).unwrap().multipart =
        Some(Box::new(sims_formats::saved_objects::Multipart {
            offset: [0, 0, 0],
            group: [0, 0, 0],
            parent: 102,
        }));
    world.objects.get_mut(&103).unwrap().multipart =
        Some(Box::new(sims_formats::saved_objects::Multipart {
            offset: [0, 2, 0],
            group: [0, 0, 0],
            parent: 102,
        }));
    world.objects.get_mut(&103).unwrap().data[62] = 1;
    assert!(
        !plan_wall_drag(
            &world,
            [14, 6],
            [15, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "in-use multipart sibling on a third tile must block cardinal wall (`0x496ee0`)"
    );
    world.objects.get_mut(&103).unwrap().data[62] = 0;
    assert!(
        plan_wall_drag(
            &world,
            [14, 6],
            [15, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "clearing in-use count allows adjacent cardinal wall again"
    );

    // 7. Lot-border neighbor bounds (`0x496dcb..0x496dee`): cardinal wall at
    //    `x == 1` (`WALL_WEST`) or `y == 1` (`WALL_NORTH`) has neighbor at `0`
    //    (outside editable bounds) and must refuse even if tile 0 is unlocked.
    assert!(
        !plan_wall_drag(
            &world,
            [1, 5],
            [1, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "WEST wall at x == 1 must refuse because neighbor x == 0 is out of editable bounds"
    );
    assert!(
        !plan_wall_drag(
            &world,
            [5, 1],
            [6, 1],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "NORTH wall at y == 1 must refuse because neighbor y == 0 is out of editable bounds"
    );

    // 8. Upper-level standard wall refuses sloped owner even when cardinal
    //    neighbor is flat and has upper support (`0x49533d..0x495364`).
    //    Raise corner (7, 4) -> wait: raise a separate flat room on (4..6, 14..16)
    //    and slope tile (6, 14) on the East perimeter.
    let slope_room = plan_wall_drag(
        &world,
        [4, 14],
        [6, 16],
        1,
        WallStyle::Standard,
        WallDragMode::RoomBox,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &slope_room)
        .unwrap()
        .unwrap();
    // Slope outer NE corner of tile (6, 14) (`Arry 0` corner index 2 = NE of (6, 14),
    // shared with NW of (7, 14)) so tile (6, 14) (East perimeter) is sloped while
    // interior tile (5, 14) remains flat and supported!
    world.arrays.get_mut(&0).unwrap().data[cell(6, 14) * 4 + 2] = 1;
    world.arrays.get_mut(&0).unwrap().data[cell(7, 14) * 4 + 1] = 1;
    assert!(
        !plan_wall_drag(
            &world,
            [6, 14],
            [6, 15],
            2,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices
        )
        .valid,
        "upper-level standard wall on sloped owner must refuse (`0x49533d`)"
    );

    // 9. Cardinal wall demolition refuses when an ordinary non-portal object
    //    on either side requires that edge (`0x49512f..0x49531c`), and live
    //    `build_commit_wall` rejects stale demolition plans after a lock or
    //    wall-dependent object appears.
    let demo_wall = plan_wall_drag(
        &world,
        [14, 6],
        [15, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &demo_wall)
        .unwrap()
        .unwrap();
    // Pre-plan a valid demolition BEFORE placing a wall-requiring object.
    let stale_demo = plan_wall_drag(
        &world,
        [14, 6],
        [15, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Demolish,
        &prices,
    );
    assert!(stale_demo.valid);
    // Ordinary non-portal object 102 on (14, 6) facing North (`0`) requiring North wall (`0x0001`).
    world.objects.get_mut(&102).unwrap().data[1] = 0;
    world.objects.get_mut(&102).unwrap().data[13] = 0x0001;
    assert!(
        !plan_wall_drag(
            &world,
            [14, 6],
            [15, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Demolish,
            &prices
        )
        .valid,
        "cardinal wall demolition must refuse when ordinary furniture requires that edge"
    );
    assert!(
        interp
            .build_commit_wall(&mut world, &stale_demo)
            .unwrap()
            .is_none(),
        "live build_commit_wall must reject stale demolition after wall-requiring object appears"
    );
    assert!(
        world.objects.contains_key(&102),
        "refused demolition must NOT sell ordinary furniture"
    );
    world.objects.get_mut(&102).unwrap().data[13] = 0;
    // Locking the tile must also reject the stale demolition plan on live commit.
    world.arrays.get_mut(&8).unwrap().data[cell(14, 6)] |= FLAG_LOCKED;
    assert!(
        interp
            .build_commit_wall(&mut world, &stale_demo)
            .unwrap()
            .is_none(),
        "live build_commit_wall must reject stale demolition after tile becomes locked"
    );
    world.arrays.get_mut(&8).unwrap().data[cell(14, 6)] &= !FLAG_LOCKED;

    // 10. Portal demolition CanDelete preflight (`0x49511f..0x49512d` -> `0x435457`):
    //     An idle, undeletable portal (`data[43] & 0x08 == 0`) on the owning tile
    //     refuses demolition even if it is attached to a perpendicular edge, AND
    //     a stale demolition plan whose planned portal moved to another wall is
    //     rejected on live commit (`live_removed != planned_removed`).
    place_dummy_object(&mut world, 104, [14, 6], 1);
    world.objects.get_mut(&104).unwrap().guid = 0x1234_5679;
    world.objects.get_mut(&104).unwrap().portal = Some(Vec::new());
    world.objects.get_mut(&104).unwrap().data[13] = 0x0008; // requires WEST, not NORTH
    world.objects.get_mut(&104).unwrap().data[43] = 0; // NOT deletable!
    assert!(
        !plan_wall_drag(
            &world,
            [14, 6],
            [15, 6],
            1,
            WallStyle::Standard,
            WallDragMode::Demolish,
            &prices
        )
        .valid,
        "idle undeletable portal on owning tile must block cardinal wall demolition (`0x49511f`)"
    );
    // Make portal 104 deletable and require NORTH (`0x0001`), plan demolition
    // (putting 104 in `removed_objects`), then move 104 to a different tile!
    world.objects.get_mut(&104).unwrap().data[43] = 0x0008;
    world.objects.get_mut(&104).unwrap().data[13] = 0x0001;
    let portal_demo = plan_wall_drag(
        &world,
        [14, 6],
        [15, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Demolish,
        &prices,
    );
    assert!(portal_demo.valid && portal_demo.removed_objects == vec![104]);
    remove_dummy_object(&mut world, 104);
    place_dummy_object(&mut world, 104, [16, 16], 1);
    world.objects.get_mut(&104).unwrap().guid = 0x1234_5679;
    world.objects.get_mut(&104).unwrap().portal = Some(Vec::new());
    world.objects.get_mut(&104).unwrap().data[43] = 0x0008;
    assert!(
        interp
            .build_commit_wall(&mut world, &portal_demo)
            .unwrap()
            .is_none(),
        "stale demolition plan must be rejected when a planned portal has since moved"
    );
    assert!(
        world.objects.contains_key(&104),
        "rejected stale demolition must not sell moved portal 104"
    );
}

#[test]
fn build_parity_floor_object_flags_split_removal_exterior_wallpaper_and_pool_swimmer() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut prices = BuildPrices::default();
    prices.floors.insert(1, 10);
    prices.walls.insert(1, 10);
    let tool_prices = ToolPrices::default();
    let mut world = synthetic_world(20, 5000, 0);

    // 1. Floor lay/remove object `data[42]` guards (`0x488d18`, `0x489007`, `0x43f379`).
    //    `cTileObjectIterator` visits BOTH root and slot-contained objects (`data[2] != 0`).
    place_dummy_object(&mut world, 201, [5, 5], 1);
    world.objects.get_mut(&201).unwrap().data[42] = 0x0002; // bare ground only, no 0x0001
    assert!(
        !plan_floor_edit(
            &world,
            [5, 5],
            [5, 5],
            1,
            1,
            FloorDragMode::Lay,
            &prices,
            None
        )
        .valid,
        "object lacking data[42] & 0x0001 must block laying floor"
    );
    // Allow floor lay (`0x0001`), forbid floor remove (`!0x0002`).
    world.objects.get_mut(&201).unwrap().data[42] = 0x0001;
    // A slot-linked surface child with `data[42] == 0` MUST block (`Cursor::on_tile`
    // follows `parent.slots[1]`, `0x43f379`), even when its own position is on
    // another tile!
    place_slot_child_object(&mut world, 202, 201, [9, 9], 1);
    world.objects.get_mut(&202).unwrap().data[42] = 0;
    assert!(
        !plan_floor_edit(
            &world,
            [5, 5],
            [5, 5],
            1,
            1,
            FloorDragMode::Lay,
            &prices,
            None
        )
        .valid,
        "contained slot child lacking data[42] & 0x0001 must block floor lay (`0x43f379`)"
    );
    world.objects.get_mut(&202).unwrap().data[42] = 0x0003;
    let lay_ok = plan_floor_edit(
        &world,
        [5, 5],
        [5, 5],
        1,
        1,
        FloorDragMode::Lay,
        &prices,
        None,
    );
    assert!(lay_ok.valid);
    interp
        .build_commit_floor(&mut world, &lay_ok)
        .unwrap()
        .unwrap();
    assert!(
        !plan_floor_edit(
            &world,
            [5, 5],
            [5, 5],
            1,
            0,
            FloorDragMode::Remove,
            &prices,
            None
        )
        .valid,
        "object lacking data[42] & 0x0002 must block whole-tile floor removal on level 1"
    );
    // Native `0x488d18`: whole-tile removal ALSO requires `0x0001` (`CanLayFloor`),
    // so an object carrying ONLY `0x0002` must refuse whole-tile removal!
    world.objects.get_mut(&201).unwrap().data[42] = 0x0002;
    assert!(
        !plan_floor_edit(
            &world,
            [5, 5],
            [5, 5],
            1,
            0,
            FloorDragMode::Remove,
            &prices,
            None
        )
        .valid,
        "object with only 0x0002 (lacking 0x0001) must refuse whole-tile floor removal (`0x488d18`)"
    );
    world.objects.get_mut(&201).unwrap().data[42] = 0x0003;

    // Build a 2x2 room so level 2 has support at (4, 4), lay L2 floor, and test `0x0200`.
    let room_box = plan_wall_drag(
        &world,
        [4, 4],
        [6, 6],
        1,
        WallStyle::Standard,
        WallDragMode::RoomBox,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &room_box)
        .unwrap()
        .unwrap();
    let l2_lay = plan_floor_edit(
        &world,
        [4, 4],
        [4, 4],
        2,
        1,
        FloorDragMode::Lay,
        &prices,
        None,
    );
    interp
        .build_commit_floor(&mut world, &l2_lay)
        .unwrap()
        .unwrap();
    place_dummy_object(&mut world, 203, [4, 4], 2);
    world.objects.get_mut(&203).unwrap().data[42] = 0x0003; // L1 remove ok, but NO 0x0200!
    assert!(
        !plan_floor_edit(
            &world,
            [4, 4],
            [4, 4],
            2,
            0,
            FloorDragMode::Remove,
            &prices,
            None
        )
        .valid,
        "level-2 object lacking data[42] & 0x0200 must block removing upper floor"
    );
    world.objects.get_mut(&203).unwrap().data[42] = 0x0203;
    assert!(
        plan_floor_edit(
            &world,
            [4, 4],
            [4, 4],
            2,
            0,
            FloorDragMode::Remove,
            &prices,
            None
        )
        .valid
    );

    // 2. Split-diagonal half removal yields `$0` refund (`0x488e2f`) AND bypasses
    //    `CanRemoveFloor` (`0x0002`), requiring only `CanLayFloor` (`0x0001`).
    let diag = plan_wall_drag(
        &world,
        [10, 4],
        [11, 5],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &diag)
        .unwrap()
        .unwrap();
    let split_lay = plan_floor_edit(
        &world,
        [10, 4],
        [10, 4],
        1,
        1,
        FloorDragMode::Lay,
        &prices,
        Some(0),
    );
    assert!(split_lay.valid && split_lay.net_cost == 5);
    interp
        .build_commit_floor(&mut world, &split_lay)
        .unwrap()
        .unwrap();
    place_dummy_object(&mut world, 204, [10, 4], 1);
    world.objects.get_mut(&204).unwrap().data[42] = 0x0001; // ONLY 0x0001, no 0x0002
    let split_rem = plan_floor_edit(
        &world,
        [10, 4],
        [10, 4],
        1,
        0,
        FloorDragMode::Remove,
        &prices,
        Some(0),
    );
    assert!(
        split_rem.valid,
        "split-half removal with 0x0001-only object must succeed (`0x488d18` -> `0x488e2f`)"
    );
    assert_eq!(
        split_rem.net_cost, 0,
        "1.91 split-half floor removal (`0x488e2f`) yields $0 refund"
    );
    assert!(
        interp
            .build_commit_floor(&mut world, &split_rem)
            .unwrap()
            .is_some()
    );
    remove_dummy_object(&mut world, 204);

    // 3. Exterior `Shift` room-fill wallpaper (`0x48a933..0x48ad67`) paints ALL
    //    exterior faces of the 2x2 room (8 faces) plus both faces of the
    //    freestanding outdoor diagonal (2 faces) = 10 faces, skipping fences!
    let ext_face = sims_vm::WallFace {
        tile: [4, 3],
        bit: sims_vm::WALL_SOUTH,
        side: 0,
    };
    let ext_fill = sims_vm::plan_wallpaper_edit(
        &world,
        &[ext_face],
        1,
        1,
        sims_vm::WallpaperDragMode::RoomFillApply,
        &prices,
    );
    assert!(ext_fill.valid && ext_fill.affordable);
    assert_eq!(
        ext_fill.net_cost,
        10 * 10,
        "Shift-clicking an exterior wall must wallpaper all exterior room faces"
    );

    // 3A. Shift floor room-fill on a room containing a freestanding diagonal
    //     (both triangles in the same room -> no `rooms.halves` entry) MUST emit
    //     split-half `wall_changes` (`SPLIT_FLOOR_ID = 255`) rather than a raw
    //     whole-tile floor diff!
    let free_room = plan_wall_drag(
        &world,
        [14, 4],
        [17, 7],
        1,
        WallStyle::Standard,
        WallDragMode::RoomBox,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &free_room)
        .unwrap()
        .unwrap();
    let free_diag = plan_wall_drag(
        &world,
        [15, 5],
        [16, 6],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &free_diag)
        .unwrap()
        .unwrap();
    assert!(
        !world.rooms.halves.contains_key(&[1, 15, 5]),
        "freestanding diagonal inside one room has no split record in rooms.halves"
    );
    let free_shift_floor = plan_floor_edit(
        &world,
        [14, 4],
        [14, 4],
        1,
        1,
        FloorDragMode::RoomFillLay,
        &prices,
        None,
    );
    assert!(free_shift_floor.valid);
    assert!(
        !free_shift_floor.wall_changes.is_empty(),
        "Shift floor fill over freestanding diagonal must record split-half wall_changes"
    );
    assert!(
        free_shift_floor
            .floor_changes
            .iter()
            .any(|&(idx, _, after)| idx == cell(15, 5) && after == sims_vm::SPLIT_FLOOR_ID),
        "freestanding diagonal tile must receive SPLIT_FLOOR_ID (255)"
    );

    // 3B. Enclosing diagonal wall (`0x48ab9c..0x48ac42`): construct a chamfered
    //     2x2 room covering (7,7), (8,7), (7,8) with `WALL_DESCENDING` on (8,8)
    //     (`[9,8]->[8,9]`). NW triangle (`triangle == 4`, geometric `side == 0`)
    //     is INDOORS and SE triangle (`triangle == 2`, geometric `side == 1`) is
    //     OUTDOORS. Outdoor flood reaches SE (`triangle == 2`) FIRST, so
    //     `rooms.halves[0]` is geometric side 1 while `rooms.halves[1]` is side 0!
    for (a, b) in [
        ([7, 7], [9, 7]),
        ([7, 7], [7, 9]),
        ([9, 7], [9, 8]),
        ([7, 9], [8, 9]),
        ([9, 8], [8, 9]),
    ] {
        let seg = plan_wall_drag(
            &world,
            a,
            b,
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices,
        );
        interp.build_commit_wall(&mut world, &seg).unwrap().unwrap();
    }
    let halves = world.rooms.halves[&[1, 8, 8]];
    assert_eq!(
        halves[0].triangle, 2,
        "outdoor flood must populate halves[0] with SE triangle 2 (geometric side 1)"
    );
    assert_eq!(
        halves[1].triangle, 4,
        "indoor room must populate halves[1] with NW triangle 4 (geometric side 0)"
    );
    // Shift-clicking geometric side 0 (NW interior) must paint ONLY the 7 interior
    // faces of the chamfered room, including DESCENDING side 0 and NOT side 1!
    let inner_diag_fill = sims_vm::plan_wallpaper_edit(
        &world,
        &[sims_vm::WallFace {
            tile: [8, 8],
            bit: sims_vm::WALL_DESCENDING,
            side: 0,
        }],
        1,
        1,
        sims_vm::WallpaperDragMode::RoomFillApply,
        &prices,
    );
    assert!(inner_diag_fill.valid);
    assert_eq!(
        inner_diag_fill.changed_faces.len(),
        7,
        "Shift-clicking interior geometric side 0 must fill only the 7 interior chamfered faces"
    );
    assert!(
        inner_diag_fill.changed_faces.contains(&sims_vm::WallFace {
            tile: [8, 8],
            bit: sims_vm::WALL_DESCENDING,
            side: 0,
        }),
        "interior fill must paint geometric side 0, not side 1"
    );
    assert!(
        !inner_diag_fill.changed_faces.contains(&sims_vm::WallFace {
            tile: [8, 8],
            bit: sims_vm::WALL_DESCENDING,
            side: 1,
        }),
        "interior fill must not paint exterior geometric side 1"
    );

    // 4. Pool demolition refused when ANY registered person (`world.people`) is
    //    assigned to that pool room (`0x49000b..0x490085`), enforced on BOTH
    //    planning and live `build_commit_pool`!
    let pool = plan_pool_edit(&world, [12, 12], [13, 13], PoolMode::Dig, &tool_prices);
    interp
        .build_commit_pool(&mut world, &pool)
        .unwrap()
        .unwrap();
    let pool_room_id = world.rooms.map[0][cell(12, 12)];
    assert!(world.rooms.rooms[&pool_room_id].pool);
    // Pre-plan a valid demolition BEFORE the swimmer enters the pool room.
    let stale_demo = plan_pool_edit(&world, [13, 13], [13, 13], PoolMode::Demolish, &tool_prices);
    assert!(stale_demo.valid && stale_demo.net_cost == -60);

    place_dummy_object(&mut world, 300, [12, 12], 1);
    let swimmer = world.objects.get_mut(&300).unwrap();
    let empty_interaction = sims_formats::saved_objects::Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: 0,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    };
    swimmer.person = Some(Box::new(sims_formats::saved_objects::Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data: vec![0; 90],
        routing_frames: 0,
        active: empty_interaction.clone(),
        last: empty_interaction,
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    }));
    swimmer.data[29] = pool_room_id;
    world.people.push(300);
    // Try demolishing tile (13, 13) — swimmer is on (12, 12) in the SAME pool room!
    let demo_blocked = plan_pool_edit(&world, [13, 13], [13, 13], PoolMode::Demolish, &tool_prices);
    assert!(
        !demo_blocked.valid,
        "pool demolition planner must refuse while a registered Sim is in the pool room"
    );
    assert!(
        interp
            .build_commit_pool(&mut world, &stale_demo)
            .unwrap()
            .is_none(),
        "live build_commit_pool must refuse stale demolition once a swimmer enters the pool"
    );
    // Once swimmer leaves the pool room, demolition planning & commit succeed.
    world.objects.get_mut(&300).unwrap().data[29] = 0;
    let demo_ok = plan_pool_edit(&world, [13, 13], [13, 13], PoolMode::Demolish, &tool_prices);
    assert!(demo_ok.valid && demo_ok.net_cost == -60);
    assert!(
        interp
            .build_commit_pool(&mut world, &demo_ok)
            .unwrap()
            .is_some()
    );
}

/// A wall demolition sells each portal on a demolished segment through the
/// wall tool (`0x4960dc` → `0x496f84`): `ftol(value * 0.8f + 0.5f)`
/// (`0x49707a..0x497099`) whatever its build list, added to the segment's
/// cost (`0x49622d`), with an Undo record of price 0 (`0x4970c5`). The wall's
/// cost alone carries the refund, so Undo and Redo move exactly what the
/// demolition did.
#[test]
fn a_wall_demolition_sells_its_window_for_80_percent_in_the_walls_cost() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let house_path = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house_path, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(sims_vm::PanelMode::Build).unwrap();

    // Goth window 72 stands on the wall at [26,21]..[26,22].
    let value = lot.resale_value(72).unwrap();
    let refund = sims_vm::SellRefund::Scaled.refund(value);
    assert!(value > 2 && refund < value, "value {value}");
    let plan = plan_wall_drag(
        lot.world(),
        [26, 21],
        [26, 22],
        1,
        WallStyle::Standard,
        WallDragMode::Demolish,
        &BuildPrices::default(),
    );
    assert!(plan.valid);
    assert_eq!(plan.removed_objects, vec![72]);
    assert!(
        plan.net_cost < 0,
        "the wall itself refunds: {}",
        plan.net_cost
    );

    let funds = lot.world().budget.funds;
    let arch = arch_spend(lot.world());
    assert!(lot.build_commit_wall(&plan).unwrap());
    let off_lot = |lot: &Lot| {
        lot.world()
            .objects
            .get(&72)
            .is_none_or(|window| window.position[0] < 0)
    };
    assert!(off_lot(&lot), "window 72 is sold");
    let demolished = funds - plan.net_cost + refund;
    assert_eq!(lot.world().budget.funds, demolished);
    assert_eq!(arch_spend(lot.world()), arch + plan.net_cost - refund);

    // Undo charges back the wall's cost, refund included, and nothing more.
    assert!(lot.undo().unwrap());
    assert_eq!(lot.world().budget.funds, funds);
    assert_eq!(arch_spend(lot.world()), arch);
    assert!(!off_lot(&lot), "Undo puts window 72 back");

    assert!(lot.redo().unwrap());
    assert_eq!(lot.world().budget.funds, demolished);
    assert_eq!(arch_spend(lot.world()), arch + plan.net_cost - refund);
    assert!(off_lot(&lot));
}

#[test]
fn a_refused_wall_redo_leaves_every_portal_record_as_it_was() {
    // The wall's cost carries every portal's refund, so a Redo that one
    // portal refuses must not leave an earlier portal marked as sold: a
    // retry would then skip it, keep it on the lot and still refund it.
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let house_path = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house_path, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(sims_vm::PanelMode::Build).unwrap();
    let interp = Interpreter::new(lot.program(), lot.catalog(), Stream::Global);
    let mut world = lot.world().clone();
    let plan = plan_wall_drag(
        &world,
        [26, 21],
        [26, 22],
        1,
        WallStyle::Standard,
        WallDragMode::Demolish,
        &BuildPrices::default(),
    );
    assert_eq!(plan.removed_objects, vec![72]);
    let mut history = interp
        .build_commit_wall(&mut world, &plan)
        .unwrap()
        .expect("the demolition commits");
    assert!(interp.build_undo_entry(&mut world, &mut history).unwrap());
    let sims_vm::BuildHistory::Wall {
        removed_objects, ..
    } = &mut history
    else {
        panic!("a wall entry");
    };
    assert_eq!(removed_objects.len(), 1);
    assert!(removed_objects[0].placed, "Undo put window 72 back");
    // A second record whose object is gone refuses after window 72's sale.
    let mut gone = removed_objects[0].clone();
    gone.object = u16::MAX;
    removed_objects.push(gone);
    let before = history.clone();
    let mut staged = world.clone();
    assert!(!interp.build_redo_entry(&mut staged, &mut history).unwrap());
    assert_eq!(history, before);
}
