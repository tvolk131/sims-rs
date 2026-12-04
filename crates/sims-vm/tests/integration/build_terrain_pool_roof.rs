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

mod buy_history;
mod parity;
mod portal_purchase;
mod regressions;
mod tools;
mod wall_press;
mod wall_refunds;
mod wall_sale;
mod wall_snap;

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
    interpreter_with(|_| {})
}

/// [`empty_interpreter`] with its one library changed by `edit`.
fn interpreter_with(
    edit: impl FnOnce(&mut sims_vm::LibraryData),
) -> (sims_vm::Program, sims_content::Catalog) {
    use std::collections::BTreeMap;
    let mut lib = sims_vm::LibraryData::default();
    let mut normal_words = [0i16; sims_vm::DEFINITION_WORDS];
    normal_words[9] = 4; // object_type = Normal
    let mut portal_words = [0i16; sims_vm::DEFINITION_WORDS];
    portal_words[9] = 8; // object_type = Portal
    lib.definitions.insert(1, normal_words);
    lib.definitions.insert(2, portal_words);
    lib.definition_order = vec![1, 2];
    edit(&mut lib);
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
