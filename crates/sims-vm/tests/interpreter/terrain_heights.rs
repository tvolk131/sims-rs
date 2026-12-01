//! Signal 0x85 after a height edit: the object module's sweep (0x443045
//! -> 0x443499) runs every person's virtual function 0x74 (0x45e519).
//! Synthetic; no game data.

use crate::support::*;
use sims_core::F32;
use sims_formats::lot::Array;
use sims_sim::World;
use sims_sim::animator::{LOADED, UNSET};
use sims_vm::{
    GRASS_ARRAY, TARGET_GRASS_ARRAY, TerrainMode, ToolPrices, plan_terrain_edit,
    terrain_vertex_height,
};

/// Person word 64: whether the person stands on a pool tile.
const SPECIAL: usize = 64;
/// The pool array (0x478f76: a byte below 0x10 is a pool's).
const POOL: u16 = 9;
/// The Sim's tile, away from the edit.
const TILE: [usize; 2] = [3, 4];

fn array(stride: usize, fill: u8) -> Array {
    Array {
        width: 64,
        height: 64,
        stride,
        encoding: 0,
        data: vec![fill; 64 * 64 * stride],
    }
}

/// A flat 20-tile lot with funds, the lamp off it and the Sim standing on
/// a pool tile, with a placed animator and a stale pool word.
fn lot() -> Fixture {
    let mut fx = Fixture::new();
    let world = &mut fx.world;
    world.size = 20;
    world.budget.funds = 1000;
    world.budget.days = vec![Some([0; 8])];
    world.arrays.insert(0, array(4, 0));
    for (floors, walls, flags) in [(1, 2, 8), (101, 102, 108)] {
        world.arrays.insert(floors, array(2, 0));
        world.arrays.insert(walls, array(14, 0));
        world.arrays.insert(flags, array(1, 0));
    }
    world.arrays.insert(3, array(2, 0));
    world.arrays.insert(103, array(2, 0));
    world.arrays.insert(GRASS_ARRAY, array(1, 50));
    world.arrays.insert(TARGET_GRASS_ARRAY, array(1, 50));
    world.arrays.insert(POOL, array(1, 0xff));
    world.arrays.insert(10, array(1, 0xff));
    world.arrays.get_mut(&POOL).unwrap().data[TILE[0] * 64 + TILE[1]] = 0;
    world.rebuild_rooms().unwrap();
    fx.lamp_mut().position = [-16, -16, 1];
    fx.sim_mut().position = [TILE[0] as i32 * 16 + 8, TILE[1] as i32 * 16 + 8, 1];
    stale(&mut fx.world);
    fx
}

/// Places the Sim's animator and clears its pool word.
fn stale(world: &mut World) {
    let mut animator = LOADED;
    animator.position = [F32::ZERO; 3];
    world.animators.insert(SIM, animator);
    pool_word(world, 0);
}

fn pool_word(world: &mut World, value: i16) {
    let sim = world.objects.get_mut(&SIM).unwrap();
    sim.person.as_mut().unwrap().data[SPECIAL] = value;
}

fn refreshed(world: &World) -> bool {
    world.animators[&SIM].position == [UNSET; 3]
        && world.objects[&SIM].person.as_ref().unwrap().data[SPECIAL] == 1
}

#[test]
fn a_height_edit_and_its_undo_and_redo_refresh_every_person() {
    let mut fx = lot();
    let prices = ToolPrices::default();
    let raise = plan_terrain_edit(&fx.world, [10, 10], [10, 10], TerrainMode::Raise, &prices);
    assert!(raise.valid && raise.affordable);
    let vm = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let mut history = vm
        .build_commit_terrain(&mut fx.world, &raise)
        .unwrap()
        .expect("the raise commits");
    assert_eq!(terrain_vertex_height(&fx.world, 10, 10), Some(1));
    // 0x491f5e: the animator's position is unset (0x5893a9) and the pool
    // word says the Sim stands in the pool (0x478f76).
    assert!(refreshed(&fx.world));

    // The terrain undo record sends 0x85 on undo and redo (0x492204).
    stale(&mut fx.world);
    assert!(vm.build_undo_entry(&mut fx.world, &mut history).unwrap());
    assert_eq!(terrain_vertex_height(&fx.world, 10, 10), Some(0));
    assert!(refreshed(&fx.world));
    stale(&mut fx.world);
    assert!(vm.build_redo_entry(&mut fx.world, &mut history).unwrap());
    assert_eq!(terrain_vertex_height(&fx.world, 10, 10), Some(1));
    assert!(refreshed(&fx.world));
}

#[test]
fn a_grass_edit_sends_no_0x85() {
    let mut fx = lot();
    fx.world
        .arrays
        .get_mut(&GRASS_ARRAY)
        .unwrap()
        .data
        .fill((-100i8) as u8);
    let prices = ToolPrices::default();
    let grass = plan_terrain_edit(
        &fx.world,
        [10, 10],
        [11, 11],
        TerrainMode::RestoreGrass,
        &prices,
    );
    assert!(grass.valid && grass.height_changes.is_empty() && !grass.grass_changes.is_empty());
    let vm = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    vm.build_commit_terrain(&mut fx.world, &grass)
        .unwrap()
        .expect("the grass commits");
    // The grass tool keeps no terrain undo record and sends no 0x85.
    assert_eq!(fx.world.animators[&SIM].position, [F32::ZERO; 3]);
    assert_eq!(fx.sim().person.as_ref().unwrap().data[SPECIAL], 0);
}

/// The person's "on the lot" test is 0x422632's, against the lot's own
/// size, not the arrays' 64 tiles: on a 20-tile lot, a pool byte under
/// tile 19 (the lot's border) is not the person's pool.
#[test]
fn the_refresh_tests_the_lot_border_by_the_lot_size() {
    const BORDER: [usize; 2] = [19, 4];
    let mut fx = lot();
    fx.world.arrays.get_mut(&POOL).unwrap().data[BORDER[0] * 64 + BORDER[1]] = 0;
    fx.sim_mut().position = [BORDER[0] as i32 * 16 + 8, BORDER[1] as i32 * 16 + 8, 1];
    pool_word(&mut fx.world, 1);
    let prices = ToolPrices::default();
    let raise = plan_terrain_edit(&fx.world, [10, 10], [10, 10], TerrainMode::Raise, &prices);
    let vm = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    vm.build_commit_terrain(&mut fx.world, &raise)
        .unwrap()
        .expect("the raise commits");
    assert_eq!(fx.world.animators[&SIM].position, [UNSET; 3]);
    assert_eq!(fx.sim().person.as_ref().unwrap().data[SPECIAL], 0);
}
