//! The placement bypass in the Build tools (`0x4887a4` returns 1 under
//! it) and 1.91's Pool and Water removal rules (`0x48ffa3`, `0x498444`),
//! on a synthetic lot.

use super::*;
use crate::test_support::{build_world, empty_catalog, empty_program, put_on_tile};
use crate::{DEFINITION_WORDS, Library, LibraryData};

/// The tile every test locks.
const LOCKED: [usize; 2] = [7, 7];

fn locked_world() -> World {
    let mut world = build_world(20, 5000);
    lock(&mut world, LOCKED);
    world
}

fn lock(world: &mut World, [x, y]: [usize; 2]) {
    world.arrays.get_mut(&8).unwrap().data[cell_index(x, y)] |= FLAG_LOCKED;
}

fn prices() -> BuildPrices {
    let mut prices = BuildPrices::default();
    prices.floors.insert(1, 10);
    prices.walls.insert(1, 10);
    prices.walls.insert(5, 3);
    prices
}

/// Object definitions: [`FIXTURE`] (build type 7, the ladders, boards
/// and slides) and [`CHAIR`] (build type 0), each its own master, and
/// [`FIXTURE_PART`], a build type 0 part (OBJD 131, word 11 = 0) of group
/// 5, whose master (OBJD 130, word 11 = -1, no object of its own) has
/// build type 7, as the installed ladders and boards are made; and
/// [`PLAIN_PART`], the same part of group 6, whose master (OBJD 132) has
/// build type 0.
const FIXTURE: u32 = 0x0100_0001;
const CHAIR: u32 = 0x0100_0002;
const FIXTURE_PART: u32 = 0x0100_0003;
const PLAIN_PART: u32 = 0x0100_0004;

fn definitions() -> (Program, Catalog) {
    let mut definitions = BTreeMap::new();
    let mut objects = Vec::new();
    let mut by_guid = BTreeMap::new();
    for (guid, chunk, build_type, group, part) in [
        (Some(FIXTURE), 128, 7, 0, 0),
        (Some(CHAIR), 129, 0, 0, 0),
        (None, 130, 7, 5, -1),
        (Some(FIXTURE_PART), 131, 0, 5, 0),
        (None, 132, 0, 6, -1),
        (Some(PLAIN_PART), 133, 0, 6, 0),
    ] {
        let mut words = [0; DEFINITION_WORDS];
        words[9] = 4;
        words[10] = group;
        words[11] = part;
        words[crate::buy::BUILD_MODE_TYPE] = build_type;
        definitions.insert(chunk, words);
        if let Some(guid) = guid {
            by_guid.insert(guid, objects.len());
            objects.push(sims_content::Object {
                guid,
                resource: 0,
                chunk,
                kind: 4,
                master: 0,
            });
        }
    }
    let program = Program {
        libraries: BTreeMap::from([(
            0,
            Library::from(LibraryData {
                definition_order: definitions.keys().copied().collect(),
                definitions,
                ..LibraryData::default()
            }),
        )]),
        ..empty_program()
    };
    let catalog = Catalog {
        objects,
        by_guid,
        ..empty_catalog()
    };
    (program, catalog)
}

fn checks(bypass: bool) -> LandChecks<'static> {
    LandChecks {
        bypass,
        definitions: None,
    }
}

/// Every Build planner refuses a drag over a locked tile without the
/// bypass and plans it with the bypass (`0x4887a4`).
#[test]
fn the_bypass_opens_locked_tiles_to_every_build_planner() {
    let world = locked_world();
    let prices = prices();
    let tools = ToolPrices::default();
    let none = Definitions {
        catalog: None,
        program: None,
    };
    let [x, y] = LOCKED.map(|v| v as i32);
    for bypass in [false, true] {
        let wall = walls::plan(
            &world,
            none,
            [[x, y], [x + 1, y]],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices,
            0,
            bypass,
        );
        assert_eq!(wall.valid, bypass, "wall build, bypass {bypass}");
        // The neighbour across the locked tile's edge (`0x496e3a`).
        let neighbour = walls::plan(
            &world,
            none,
            [[x + 1, y], [x + 1, y + 1]],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices,
            0,
            bypass,
        );
        assert_eq!(neighbour.valid, bypass, "wall neighbour, bypass {bypass}");
        let room = walls::plan(
            &world,
            none,
            [[x, y], [x + 2, y + 2]],
            1,
            WallStyle::Standard,
            WallDragMode::RoomBox,
            &prices,
            0,
            bypass,
        );
        assert_eq!(room.valid, bypass, "room box, bypass {bypass}");
        let floor = floors::plan_floor(
            &world,
            [[x, y], [x, y]],
            1,
            1,
            FloorDragMode::Lay,
            &prices,
            None,
            bypass,
        );
        assert_eq!(floor.valid, bypass, "floor, bypass {bypass}");
        let terrain = terrain::plan_terrain(
            &world,
            [[x + 1, y + 1], [x + 1, y + 1]],
            TerrainMode::Raise,
            &tools,
            bypass,
        );
        assert_eq!(terrain.valid, bypass, "terrain, bypass {bypass}");
        let water = water::plan_water(
            &world,
            [[x, y], [x, y]],
            WaterMode::Paint,
            &tools,
            checks(bypass),
        );
        assert_eq!(water.valid, bypass, "water, bypass {bypass}");
        let pool = pools_roofs::plan_pool(
            &world,
            [[x, y], [x, y]],
            PoolMode::Dig,
            &tools,
            checks(bypass),
        );
        assert_eq!(pool.valid, bypass, "pool, bypass {bypass}");
    }
    // The public planners are the bypass-off ones.
    assert!(
        !plan_floor_edit(
            &world,
            [x, y],
            [x, y],
            1,
            1,
            FloorDragMode::Lay,
            &prices,
            None
        )
        .valid
    );
    assert!(!plan_pool_edit(&world, [x, y], [x, y], PoolMode::Dig, &tools).valid);
}

/// The Pool and Water validators test the lock on every tile of the drag,
/// a dry one included, and one locked tile refuses the whole drag
/// (`0x48fbaf`, `0x48ffa3`, `0x49823f`, `0x498444`).
#[test]
fn one_locked_tile_refuses_the_whole_pool_or_water_drag() {
    let mut world = build_world(20, 5000);
    let tools = ToolPrices::default();
    for x in 4..=6 {
        for y in 4..=6 {
            let idx = cell_index(x, y);
            world.arrays.get_mut(&POOL_ARRAY).unwrap().data[idx] = 0;
        }
    }
    for x in 10..=12 {
        for y in 4..=6 {
            let idx = cell_index(x, y);
            world.arrays.get_mut(&WATER_ARRAY).unwrap().data[idx] = 0;
        }
    }
    let open = |world: &World| {
        (
            pools_roofs::plan_pool(
                world,
                [[4, 4], [7, 6]],
                PoolMode::Demolish,
                &tools,
                checks(false),
            ),
            water::plan_water(
                world,
                [[10, 4], [13, 6]],
                WaterMode::Remove,
                &tools,
                checks(false),
            ),
        )
    };
    let (pool, water) = open(&world);
    assert!(pool.valid && water.valid);
    // Lock a dry tile in each drag.
    lock(&mut world, [7, 5]);
    lock(&mut world, [13, 5]);
    let (pool, water) = open(&world);
    assert!(!pool.valid && pool.pool_changes.is_empty());
    assert!(!water.valid);
    for (name, valid) in [
        (
            "pool",
            pools_roofs::plan_pool(
                &world,
                [[4, 4], [7, 6]],
                PoolMode::Demolish,
                &tools,
                checks(true),
            )
            .valid,
        ),
        (
            "water",
            water::plan_water(
                &world,
                [[10, 4], [13, 6]],
                WaterMode::Remove,
                &tools,
                checks(true),
            )
            .valid,
        ),
    ] {
        assert!(valid, "{name} under the bypass");
    }
}

/// Pool removal walks every tile of the drag for a pool fixture (master
/// build type 7, `0x4900a6..0x4900cc`, `0x2d`): one on a dry tile refuses
/// the drag; any other object, on the pool or off it, does not.
#[test]
fn pool_removal_refuses_only_a_pool_fixture_anywhere_in_the_drag() {
    let (program, catalog) = definitions();
    let tools = ToolPrices::default();
    let with = |bypass| LandChecks {
        bypass,
        definitions: Some((&catalog, &program)),
    };
    let mut world = build_world(20, 5000);
    for x in 4..=5 {
        world.arrays.get_mut(&POOL_ARRAY).unwrap().data[cell_index(x, 4)] = 0;
    }
    let plan = |world: &World, bypass| {
        pools_roofs::plan_pool(
            world,
            [[4, 4], [6, 4]],
            PoolMode::Demolish,
            &tools,
            with(bypass),
        )
    };
    // An ordinary object on a pool tile and on the dry tile: removal goes on.
    put_on_tile(&mut world, 50, CHAIR, [4, 4]);
    put_on_tile(&mut world, 51, CHAIR, [6, 4]);
    let ok = plan(&world, false);
    assert!(ok.valid, "a chair does not hold the pool");
    assert_eq!(ok.net_cost, -2 * build_refund(tools.pool));
    // Without definitions the port keeps refusing any object on a pool
    // tile.
    assert!(
        !pools_roofs::plan_pool(
            &world,
            [[4, 4], [6, 4]],
            PoolMode::Demolish,
            &tools,
            checks(false)
        )
        .valid
    );
    // A ladder on the dry tile refuses the drag; the bypass does not lift
    // it (`0x4900a6` reads no bypass).
    put_on_tile(&mut world, 52, FIXTURE, [6, 4]);
    assert!(!plan(&world, false).valid);
    assert!(!plan(&world, true).valid);
    assert!(!pools_roofs::tile_supports_pool_demolish(
        &world,
        6,
        4,
        with(false)
    ));
    // A fixture's part of build type 0, whose group master has build type
    // 7, behind a chair at the head of the dry tile's list: the walk goes
    // past the head and asks the master (`0x4900d1`, `0x45728d`).
    let mut world = build_world(20, 5000);
    for x in 4..=5 {
        world.arrays.get_mut(&POOL_ARRAY).unwrap().data[cell_index(x, 4)] = 0;
    }
    // The control: the same part under a build type 0 master passes, so
    // the refusal is the master's type, not a failed lookup.
    put_on_tile(&mut world, 56, PLAIN_PART, [6, 4]);
    put_on_tile(&mut world, 55, CHAIR, [6, 4]);
    assert_eq!(tile_objects(&world, 6, 4, 1), vec![55, 56]);
    assert!(plan(&world, false).valid);
    put_on_tile(&mut world, 54, FIXTURE_PART, [6, 4]);
    put_on_tile(&mut world, 57, CHAIR, [6, 4]);
    assert_eq!(tile_objects(&world, 6, 4, 1), vec![57, 54, 55, 56]);
    assert!(!plan(&world, false).valid);
    // An object whose definition is not in the catalog refuses too.
    let mut world = build_world(20, 5000);
    world.arrays.get_mut(&POOL_ARRAY).unwrap().data[cell_index(4, 4)] = 0;
    put_on_tile(&mut world, 53, 0x0dead, [4, 4]);
    assert!(!plan(&world, false).valid);
}

/// A Pool removal that leaves a chair on the pool undoes and redoes: Undo
/// puts the pool back under the chair, as 1.91's array restore does
/// (`0x48f304`), while a fresh dig still refuses it.
#[test]
fn a_pool_removed_around_a_chair_undoes_and_redoes() {
    let (program, catalog) = definitions();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let tools = ToolPrices::default();
    let mut world = build_world(20, 5000);
    // Two joined pool tiles: each byte holds its neighbours' bits (+x 8,
    // -x 2).
    let pool_bytes = &mut world.arrays.get_mut(&POOL_ARRAY).unwrap().data;
    pool_bytes[cell_index(4, 4)] = 0x08;
    pool_bytes[cell_index(5, 4)] = 0x02;
    put_on_tile(&mut world, 50, CHAIR, [4, 4]);
    let pool = |world: &World| world.arrays[&POOL_ARRAY].data[cell_index(4, 4)];
    let plan = pools_roofs::plan_pool(
        &world,
        [[4, 4], [5, 4]],
        PoolMode::Demolish,
        &tools,
        interp.land_checks(),
    );
    assert!(plan.valid);
    let mut history = interp
        .build_commit_pool(&mut world, &plan)
        .unwrap()
        .expect("the removal commits around the chair");
    assert!(pool(&world) >= 16);
    assert!(interp.build_undo_entry(&mut world, &mut history).unwrap());
    assert!(pool(&world) < 16, "Undo restores the pool under the chair");
    assert!(world.objects.contains_key(&50));
    assert!(interp.build_redo_entry(&mut world, &mut history).unwrap());
    assert!(pool(&world) >= 16);
    // A fresh dig of the chair's tile is still refused.
    assert!(
        !pools_roofs::plan_pool(
            &world,
            [[4, 4], [4, 4]],
            PoolMode::Dig,
            &tools,
            interp.land_checks()
        )
        .valid
    );
}

/// Water removal refuses a drag with any object on any of its tiles, a
/// dry one included (`0x498444` → `0x49846a`, `0x2d`/`0x23`).
#[test]
fn water_removal_refuses_any_object_on_any_tile() {
    let tools = ToolPrices::default();
    let mut world = build_world(20, 5000);
    world.arrays.get_mut(&WATER_ARRAY).unwrap().data[cell_index(4, 4)] = 0;
    let plan = |world: &World, bypass| {
        water::plan_water(
            world,
            [[4, 4], [5, 4]],
            WaterMode::Remove,
            &tools,
            checks(bypass),
        )
    };
    assert!(plan(&world, false).valid);
    put_on_tile(&mut world, 50, CHAIR, [5, 4]);
    assert!(!plan(&world, false).valid, "an object on the dry tile");
    assert!(!plan(&world, true).valid, "the object test reads no bypass");
    assert!(
        !plan_water_edit(&world, [4, 4], [5, 4], WaterMode::Remove, &tools).valid,
        "the public planner"
    );
}

/// The press's check (`0x48f15b..0x48f190`, `0x4978d4..0x497909`) is the
/// validator of a one-tile drag, which tells a refusal from a drag that
/// changes no tile: both plans are invalid, but only the refusal stops the
/// press. A removal on dry land and a dig or paint over a tile already dug
/// pass; a locked tile refuses either way without the bypass, a removal
/// refuses over an object the validator refuses, and a tile off the inner
/// edge refuses.
#[test]
fn the_press_check_tells_a_refused_drag_from_one_that_changes_nothing() {
    let (program, catalog) = definitions();
    let tools = ToolPrices::default();
    let mut world = build_world(20, 5000);
    let (pool, water, dry) = ([4, 4], [10, 4], [14, 14]);
    world.arrays.get_mut(&POOL_ARRAY).unwrap().data[cell_index(4, 4)] = 0;
    world.arrays.get_mut(&WATER_ARRAY).unwrap().data[cell_index(10, 4)] = 0;
    let with = |bypass| LandChecks {
        bypass,
        definitions: Some((&catalog, &program)),
    };
    let pool_refused = |world: &World, t: [i32; 2], mode, bypass| {
        pools_roofs::pool_drag_refused(world, [t, t], mode, with(bypass))
    };
    let water_refused = |world: &World, t: [i32; 2], mode, bypass| {
        water::water_drag_refused(world, [t, t], mode, with(bypass))
    };
    let pool_plan = |world: &World, t: [i32; 2], mode| {
        pools_roofs::plan_pool(world, [t, t], mode, &tools, with(false))
    };
    let water_plan = |world: &World, t: [i32; 2], mode| {
        water::plan_water(world, [t, t], mode, &tools, with(false))
    };

    // Accepted, though nothing changes: the plans are invalid all the same.
    for (t, mode) in [(dry, PoolMode::Demolish), (pool, PoolMode::Dig)] {
        assert!(!pool_refused(&world, t, mode, false), "{t:?} {mode:?}");
        assert!(!pool_plan(&world, t, mode).valid, "{t:?} {mode:?}");
    }
    for (t, mode) in [(dry, WaterMode::Remove), (water, WaterMode::Paint)] {
        assert!(!water_refused(&world, t, mode, false), "{t:?} {mode:?}");
        assert!(!water_plan(&world, t, mode).valid, "{t:?} {mode:?}");
    }
    // Accepted and changing: the plans are valid.
    assert!(pool_plan(&world, pool, PoolMode::Demolish).valid);
    assert!(water_plan(&world, water, WaterMode::Remove).valid);

    // Off the inner edge.
    assert!(pool_refused(&world, [0, 5], PoolMode::Demolish, true));
    assert!(water_refused(&world, [19, 5], WaterMode::Remove, true));

    // A locked tile refuses every press without the bypass, and passes the
    // tile gate with it.
    let mut locked = world.clone();
    for t in [pool, water, dry] {
        lock(&mut locked, t.map(|n| n as usize));
    }
    for (t, mode) in [
        (pool, PoolMode::Demolish),
        (pool, PoolMode::Dig),
        (dry, PoolMode::Demolish),
    ] {
        assert!(pool_refused(&locked, t, mode, false), "{t:?} {mode:?}");
        assert!(!pool_refused(&locked, t, mode, true), "{t:?} {mode:?}");
    }
    for (t, mode) in [
        (water, WaterMode::Remove),
        (water, WaterMode::Paint),
        (dry, WaterMode::Remove),
    ] {
        assert!(water_refused(&locked, t, mode, false), "{t:?} {mode:?}");
        assert!(!water_refused(&locked, t, mode, true), "{t:?} {mode:?}");
    }

    // The removals' object tests, on a dry tile and under the bypass too:
    // Water refuses any object, Pool only a fixture.
    let mut held = world.clone();
    put_on_tile(&mut held, 50, CHAIR, [14, 14]);
    put_on_tile(&mut held, 51, FIXTURE, [15, 14]);
    assert!(water_refused(&held, dry, WaterMode::Remove, true));
    assert!(!pool_refused(&held, dry, PoolMode::Demolish, true));
    assert!(pool_refused(&held, [15, 14], PoolMode::Demolish, true));
}

/// Grass paints a locked tile with or without the bypass (`0x4848ef`
/// tests only the bounds).
#[test]
fn grass_paints_a_locked_tile() {
    let world = locked_world();
    let [x, y] = LOCKED;
    assert!(is_grass_tile_editable(&world, x, y));
    assert!(!is_buildable_tile(&world, x, y, 1));
    let plan = plan_terrain_edit(
        &world,
        [x as i32, y as i32],
        [x as i32, y as i32],
        TerrainMode::RemoveGrass,
        &ToolPrices::default(),
    );
    assert!(plan.valid);
}

/// Wallpaper on a locked tile's wall face, and a Shift fill over it, pass
/// only under the bypass (`0x49374d`, `0x48a4b9`, `0x48a51b`).
#[test]
fn the_bypass_opens_a_locked_wall_face_to_wallpaper() {
    let mut world = locked_world();
    let [x, y] = LOCKED;
    let walls = world.arrays.get_mut(&WALLS[0]).unwrap();
    let mut wall = ExpandedWall::get(&walls.data, 20, x, y);
    wall.segments |= WALL_WEST;
    wall.styles[0] = Some(1);
    wall.put(&mut walls.data, 20, x, y).unwrap();
    let face = WallFace {
        tile: [x as u8, y as u8],
        bit: WALL_WEST,
        side: 0,
    };
    let prices = prices();
    for bypass in [false, true] {
        let plan = wallpaper::plan_wallpaper(
            &world,
            &[face],
            1,
            5,
            WallpaperDragMode::Apply,
            &prices,
            bypass,
        );
        assert_eq!(plan.valid, bypass, "bypass {bypass}");
        let fill = wallpaper::plan_wallpaper(
            &world,
            &[face],
            1,
            5,
            WallpaperDragMode::RoomFillApply,
            &prices,
            bypass,
        );
        assert_eq!(
            fill.changed_faces.contains(&face),
            bypass,
            "room fill, bypass {bypass}"
        );
    }
}

/// The commits re-check the locks with the interpreter's bypass: a plan
/// made under the bypass commits only while the interpreter has it.
#[test]
fn the_commits_recheck_the_lock_with_the_interpreters_bypass() {
    let program = empty_program();
    let catalog = empty_catalog();
    let prices = prices();
    let tools = ToolPrices::default();
    let [x, y] = LOCKED.map(|v| v as i32);
    for bypass in [false, true] {
        let mut world = locked_world();
        let mut interp = Interpreter::new(&program, &catalog, Stream::Global);
        interp.move_objects = bypass;
        let floor = floors::plan_floor(
            &world,
            [[x, y], [x, y]],
            1,
            1,
            FloorDragMode::Lay,
            &prices,
            None,
            true,
        );
        assert!(floor.valid);
        assert_eq!(
            interp
                .build_commit_floor(&mut world, &floor)
                .unwrap()
                .is_some(),
            bypass,
            "floor, bypass {bypass}"
        );
        let wall = walls::plan(
            &world,
            Definitions {
                catalog: None,
                program: None,
            },
            [[x, y + 2], [x, y + 3]],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices,
            0,
            true,
        );
        // The wall's tile is open; lock it after planning.
        assert!(wall.valid);
        lock(&mut world, [LOCKED[0], LOCKED[1] + 2]);
        assert_eq!(
            interp
                .build_commit_wall(&mut world, &wall)
                .unwrap()
                .is_some(),
            bypass,
            "wall, bypass {bypass}"
        );
        // A pool on a locked tile the floor left bare.
        lock(&mut world, [LOCKED[0] + 3, LOCKED[1]]);
        let pool = pools_roofs::plan_pool(
            &world,
            [[x + 3, y], [x + 3, y]],
            PoolMode::Dig,
            &tools,
            checks(true),
        );
        assert!(pool.valid);
        assert_eq!(
            interp
                .build_commit_pool(&mut world, &pool)
                .unwrap()
                .is_some(),
            bypass,
            "pool, bypass {bypass}"
        );
        let terrain = terrain::plan_terrain(
            &world,
            [[x + 5, y + 5], [x + 5, y + 5]],
            TerrainMode::Raise,
            &tools,
            true,
        );
        lock(&mut world, [LOCKED[0] + 5, LOCKED[1] + 5]);
        assert!(terrain.valid);
        assert_eq!(
            interp
                .build_commit_terrain(&mut world, &terrain)
                .unwrap()
                .is_some(),
            bypass,
            "terrain, bypass {bypass}"
        );
    }
}

/// The Pool and Water commits re-run the validator over the plan's whole
/// drag, not only the tiles it turns wet or dry. A plan made earlier does
/// not commit when a tile of its drag that it leaves as it is (a dry tile
/// of a removal, an existing pool tile of a dig) has since locked with the
/// bypass gone, or taken a pool fixture or (Water) any object. A fresh
/// plan of the same drag still commits.
#[test]
fn the_pool_and_water_commits_recheck_the_whole_drag() {
    let (program, catalog) = definitions();
    let tools = ToolPrices::default();
    let interp = |bypass| {
        let mut interp = Interpreter::new(&program, &catalog, Stream::Global);
        interp.move_objects = bypass;
        interp
    };
    let pool_world = || {
        let mut world = build_world(20, 5000);
        let pool = &mut world.arrays.get_mut(&POOL_ARRAY).unwrap().data;
        pool[cell_index(4, 4)] = 0x08;
        pool[cell_index(5, 4)] = 0x02;
        world
    };
    let pool_plan = |world: &World, rect, mode, bypass| {
        pools_roofs::plan_pool(world, rect, mode, &tools, interp(bypass).land_checks())
    };
    let removal = [[4, 4], [6, 4]];

    // 1. A removal planned under the bypass over a locked dry tile (6, 4)
    //    commits only while the bypass holds.
    for bypass in [false, true] {
        let mut world = pool_world();
        lock(&mut world, [6, 4]);
        let plan = pool_plan(&world, removal, PoolMode::Demolish, true);
        assert!(plan.valid);
        assert!(
            !plan
                .pool_changes
                .iter()
                .any(|&(i, ..)| i == cell_index(6, 4))
        );
        assert_eq!(
            interp(bypass)
                .build_commit_pool(&mut world, &plan)
                .unwrap()
                .is_some(),
            bypass,
            "pool removal over a locked dry tile, bypass {bypass}"
        );
    }

    // 2. A ladder placed on the removal's dry tile after planning.
    let mut world = pool_world();
    let plan = pool_plan(&world, removal, PoolMode::Demolish, false);
    assert!(plan.valid);
    put_on_tile(&mut world, 60, FIXTURE, [6, 4]);
    assert!(
        interp(true)
            .build_commit_pool(&mut world, &plan)
            .unwrap()
            .is_none(),
        "a pool fixture on the dry tile refuses the stale removal"
    );
    assert!(is_pool_tile(&world, 4, 4));
    // A chair there does not: a fresh plan and the stale one both commit.
    let mut world = pool_world();
    let plan = pool_plan(&world, removal, PoolMode::Demolish, false);
    put_on_tile(&mut world, 61, CHAIR, [6, 4]);
    assert_eq!(pool_plan(&world, removal, PoolMode::Demolish, false), plan);
    assert!(
        interp(false)
            .build_commit_pool(&mut world, &plan)
            .unwrap()
            .is_some()
    );

    // 3. A dig planned under the bypass over a locked existing pool tile,
    //    whose connectivity byte alone it rewrites.
    for bypass in [false, true] {
        let mut world = pool_world();
        lock(&mut world, [5, 4]);
        let plan = pool_plan(&world, [[4, 4], [6, 4]], PoolMode::Dig, true);
        assert!(plan.valid);
        assert!(plan.pool_changes.contains(&(cell_index(5, 4), 0x02, 0x0a)));
        assert_eq!(
            interp(bypass)
                .build_commit_pool(&mut world, &plan)
                .unwrap()
                .is_some(),
            bypass,
            "pool dig over a locked pool tile, bypass {bypass}"
        );
    }

    // 4. Water: a removal planned under the bypass over a locked dry tile,
    //    and one planned before a chair came onto its dry tile.
    let water_world = || {
        let mut world = build_world(20, 5000);
        world.arrays.get_mut(&WATER_ARRAY).unwrap().data[cell_index(4, 4)] = 0;
        world
    };
    let water_plan = |world: &World, bypass| {
        water::plan_water(
            world,
            [[4, 4], [5, 4]],
            WaterMode::Remove,
            &tools,
            interp(bypass).land_checks(),
        )
    };
    for bypass in [false, true] {
        let mut world = water_world();
        lock(&mut world, [5, 4]);
        let plan = water_plan(&world, true);
        assert!(plan.valid);
        assert_eq!(
            interp(bypass)
                .build_commit_water(&mut world, &plan)
                .unwrap()
                .is_some(),
            bypass,
            "water removal over a locked dry tile, bypass {bypass}"
        );
    }
    let mut world = water_world();
    let plan = water_plan(&world, false);
    assert!(plan.valid);
    put_on_tile(&mut world, 62, CHAIR, [5, 4]);
    assert!(
        interp(true)
            .build_commit_water(&mut world, &plan)
            .unwrap()
            .is_none(),
        "an object on the dry tile refuses the stale water removal"
    );
    assert!(is_water_tile(&world, 4, 4));
}

/// The commits refuse a plan the walk accepts but would now make
/// differently: a Water paint planned while a lock beside it pinned two of
/// its basin vertices depresses them too once the lock is gone, so the
/// stale plan, whose tiles and diffs all still match, does not commit and a
/// fresh one does. A Pool removal from the free planner, which cannot see a
/// ladder on a dry tile of the drag, is refused by the commit's fixture
/// test. A Water plan committed against a world whose height array is
/// short does not panic and changes nothing.
#[test]
fn the_pool_and_water_commits_refuse_a_walk_that_plans_differently() {
    let (program, catalog) = definitions();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let tools = ToolPrices::default();
    let mut world = build_world(20, 5000);
    for h in world
        .arrays
        .get_mut(&HEIGHTS_ARRAY)
        .unwrap()
        .data
        .iter_mut()
    {
        *h = 3;
    }
    lock(&mut world, [6, 5]);
    let paint = |world: &World| plan_water_edit(world, [5, 5], [5, 5], WaterMode::Paint, &tools);
    let pinned = paint(&world);
    assert!(pinned.valid);
    world.arrays.get_mut(&8).unwrap().data[cell_index(6, 5)] &= !FLAG_LOCKED;
    let free = paint(&world);
    assert!(free.valid);
    assert_eq!(free.water_changes, pinned.water_changes);
    assert_ne!(
        free.height_changes, pinned.height_changes,
        "the freed vertices are depressed too"
    );
    assert!(
        interp
            .build_commit_water(&mut world, &pinned)
            .unwrap()
            .is_none(),
        "the stale plan"
    );
    assert!(
        interp
            .build_commit_water(&mut world, &free)
            .unwrap()
            .is_some(),
        "the fresh plan"
    );

    let mut world = build_world(20, 5000);
    let pool = &mut world.arrays.get_mut(&POOL_ARRAY).unwrap().data;
    pool[cell_index(4, 4)] = 0x08;
    pool[cell_index(5, 4)] = 0x02;
    put_on_tile(&mut world, 60, FIXTURE, [6, 4]);
    let plan = plan_pool_edit(&world, [4, 4], [6, 4], PoolMode::Demolish, &tools);
    assert!(plan.valid, "the free planner does not see the ladder");
    assert!(
        interp
            .build_commit_pool(&mut world, &plan)
            .unwrap()
            .is_none(),
        "the commit does"
    );
    assert!(is_pool_tile(&world, 4, 4));

    let world = build_world(20, 5000);
    let plan = plan_water_edit(&world, [5, 5], [5, 5], WaterMode::Paint, &tools);
    assert!(plan.valid);
    let mut short = world.clone();
    short
        .arrays
        .get_mut(&HEIGHTS_ARRAY)
        .unwrap()
        .data
        .truncate(16);
    let before = short.clone();
    let result = interp.build_commit_water(&mut short, &plan);
    assert!(!matches!(result, Ok(Some(_))), "{result:?}");
    assert_eq!(short.arrays, before.arrays, "nothing changed");
}

/// Pool and Water Undo/Redo test no lock, whatever the interpreter's
/// bypass: 1.91's (`0x48f2a7`, `0x48f36c`, `0x497a4b`, `0x497ae2`) copy
/// the saved array back and read neither the lock nor `0x6e4ad4`. A `Lot`
/// replays with `placement_bypass()`, so a replay without the bypass is
/// also the co-op case. Each edit below was made under the bypass over a
/// locked tile and undoes and redoes without it; an edit made with no
/// bypass undoes and redoes over a tile locked since, the heights of its
/// pond's basin included. The port's own guards stay: a chair on a tile a dig's Redo makes pool still refuses
/// it, as it did before this change.
#[test]
fn pool_and_water_undo_and_redo_read_no_lock_or_bypass() {
    let (program, catalog) = definitions();
    let tools = ToolPrices::default();
    let interp = |bypass| {
        let mut interp = Interpreter::new(&program, &catalog, Stream::Global);
        interp.move_objects = bypass;
        interp
    };
    let [x, y] = LOCKED.map(|v| v as i32);
    let pool_bytes = |world: &World| world.arrays[&POOL_ARRAY].data.clone();
    let water_bytes = |world: &World| world.arrays[&WATER_ARRAY].data.clone();

    for replay in [false, true] {
        // 1. A Pool dig and then its removal, each made under the bypass
        //    over the locked tile.
        let mut world = locked_world();
        let dry = pool_bytes(&world);
        let dig = pools_roofs::plan_pool(
            &world,
            [[x, y], [x + 1, y]],
            PoolMode::Dig,
            &tools,
            interp(true).land_checks(),
        );
        assert!(dig.valid);
        let mut dug = interp(true)
            .build_commit_pool(&mut world, &dig)
            .unwrap()
            .expect("the dig commits under the bypass");
        let wet = pool_bytes(&world);
        assert!(is_pool_tile(&world, LOCKED[0], LOCKED[1]));
        assert!(
            interp(replay)
                .build_undo_entry(&mut world, &mut dug)
                .unwrap(),
            "Pool dig Undo, replay bypass {replay}"
        );
        assert_eq!(pool_bytes(&world), dry);
        assert!(
            interp(replay)
                .build_redo_entry(&mut world, &mut dug)
                .unwrap(),
            "Pool dig Redo, replay bypass {replay}"
        );
        assert_eq!(pool_bytes(&world), wet);
        let removal = pools_roofs::plan_pool(
            &world,
            [[x, y], [x + 1, y]],
            PoolMode::Demolish,
            &tools,
            interp(true).land_checks(),
        );
        assert!(removal.valid);
        let mut removed = interp(true)
            .build_commit_pool(&mut world, &removal)
            .unwrap()
            .expect("the removal commits under the bypass");
        assert_eq!(pool_bytes(&world), dry);
        assert!(
            interp(replay)
                .build_undo_entry(&mut world, &mut removed)
                .unwrap(),
            "Pool removal Undo, replay bypass {replay}"
        );
        assert_eq!(pool_bytes(&world), wet);
        assert!(
            interp(replay)
                .build_redo_entry(&mut world, &mut removed)
                .unwrap(),
            "Pool removal Redo, replay bypass {replay}"
        );
        assert_eq!(pool_bytes(&world), dry);

        // 2. A Water paint and then its removal, each made under the
        //    bypass over the locked tile.
        let mut world = locked_world();
        let dry = water_bytes(&world);
        let paint = water::plan_water(
            &world,
            [[x, y], [x + 1, y]],
            WaterMode::Paint,
            &tools,
            interp(true).land_checks(),
        );
        assert!(paint.valid);
        let mut painted = interp(true)
            .build_commit_water(&mut world, &paint)
            .unwrap()
            .expect("the paint commits under the bypass");
        let wet = water_bytes(&world);
        assert!(is_water_tile(&world, LOCKED[0], LOCKED[1]));
        assert!(
            interp(replay)
                .build_undo_entry(&mut world, &mut painted)
                .unwrap(),
            "Water paint Undo, replay bypass {replay}"
        );
        assert_eq!(water_bytes(&world), dry);
        assert!(
            interp(replay)
                .build_redo_entry(&mut world, &mut painted)
                .unwrap(),
            "Water paint Redo, replay bypass {replay}"
        );
        assert_eq!(water_bytes(&world), wet);
        let removal = water::plan_water(
            &world,
            [[x, y], [x + 1, y]],
            WaterMode::Remove,
            &tools,
            interp(true).land_checks(),
        );
        assert!(removal.valid);
        let mut removed = interp(true)
            .build_commit_water(&mut world, &removal)
            .unwrap()
            .expect("the water removal commits under the bypass");
        assert!(!is_water_tile(&world, LOCKED[0], LOCKED[1]));
        assert!(
            interp(replay)
                .build_undo_entry(&mut world, &mut removed)
                .unwrap(),
            "Water removal Undo, replay bypass {replay}"
        );
        assert_eq!(water_bytes(&world), wet);
        assert!(
            interp(replay)
                .build_redo_entry(&mut world, &mut removed)
                .unwrap(),
            "Water removal Redo, replay bypass {replay}"
        );
        assert!(!is_water_tile(&world, LOCKED[0], LOCKED[1]));
    }

    // 3. Edits made with no bypass on open tiles, the tiles locked
    //    afterwards; another object and lock elsewhere on the lot change
    //    nothing either.
    let mut world = build_world(20, 5000);
    for h in world
        .arrays
        .get_mut(&HEIGHTS_ARRAY)
        .unwrap()
        .data
        .iter_mut()
    {
        *h = 3;
    }
    let dig = plan_pool_edit(&world, [4, 4], [5, 4], PoolMode::Dig, &tools);
    let mut dug = interp(false)
        .build_commit_pool(&mut world, &dig)
        .unwrap()
        .expect("the dig commits");
    let heights = |world: &World| world.arrays[&HEIGHTS_ARRAY].data.clone();
    let flat = heights(&world);
    let paint = plan_water_edit(&world, [10, 10], [10, 10], WaterMode::Paint, &tools);
    let mut painted = interp(false)
        .build_commit_water(&mut world, &paint)
        .unwrap()
        .expect("the paint commits");
    let sunk = heights(&world);
    assert_ne!(
        terrain_vertex_height(&world, 11, 10),
        Some(3),
        "the basin sinks the vertex the pond shares with dry tile (11, 10)"
    );
    // The pond's own tile stays open, so only the basin's vertex test sees
    // the lock on its dry neighbour (11, 10).
    for tile in [[4, 4], [5, 4], [11, 10], [15, 15]] {
        lock(&mut world, tile);
    }
    assert!(!terrain::is_terrain_vertex_editable_inner(
        &world, 11, 10, true, false
    ));
    put_on_tile(&mut world, 70, CHAIR, [15, 15]);
    assert!(
        interp(false)
            .build_undo_entry(&mut world, &mut painted)
            .unwrap(),
        "the pond's Undo over a basin vertex locked since"
    );
    assert!(!is_water_tile(&world, 10, 10));
    assert_eq!(heights(&world), flat, "Undo raises the basin back");
    assert!(
        interp(false)
            .build_undo_entry(&mut world, &mut dug)
            .unwrap()
    );
    assert!(!is_pool_tile(&world, 4, 4));

    // 4. The port's object guard on a dig's Redo stays.
    put_on_tile(&mut world, 71, CHAIR, [4, 4]);
    assert!(
        !interp(true).build_redo_entry(&mut world, &mut dug).unwrap(),
        "a chair on the tile the Redo makes pool"
    );
    assert!(!is_pool_tile(&world, 4, 4));
    assert!(
        interp(false)
            .build_redo_entry(&mut world, &mut painted)
            .unwrap(),
        "the pond's Redo over a basin vertex locked since"
    );
    assert!(is_water_tile(&world, 10, 10));
    assert_eq!(heights(&world), sunk, "Redo sinks the basin again");
}

/// 1.91's Terrain Undo and Redo (`TerrainUndoable`, `0x492217`,
/// `0x492241`) swap every tile's heights and grass with the entry's copy
/// (`0x4920f5`) and run no validator: they read neither the lock bit nor
/// the placement bypass. The port's object guard stays.
#[test]
fn terrain_undo_and_redo_read_no_lock_or_bypass() {
    let program = empty_program();
    let catalog = empty_catalog();
    let tools = ToolPrices::default();
    let interp = |bypass| {
        let mut interp = Interpreter::new(&program, &catalog, Stream::Global);
        interp.move_objects = bypass;
        interp
    };
    let heights = |world: &World| world.arrays[&HEIGHTS_ARRAY].data.clone();
    let [x, y] = LOCKED.map(|v| v as i32);

    // 1. A raise made under the bypass at a corner of the locked tile.
    for replay in [false, true] {
        let mut world = locked_world();
        let flat = heights(&world);
        let raise =
            terrain::plan_terrain(&world, [[x, y], [x, y]], TerrainMode::Raise, &tools, true);
        assert!(raise.valid);
        let mut raised = interp(true)
            .build_commit_terrain(&mut world, &raise)
            .unwrap()
            .expect("the raise commits under the bypass");
        let up = heights(&world);
        assert_ne!(up, flat);
        assert!(
            interp(replay)
                .build_undo_entry(&mut world, &mut raised)
                .unwrap(),
            "Terrain Undo, replay bypass {replay}"
        );
        assert_eq!(heights(&world), flat);
        assert!(
            interp(replay)
                .build_redo_entry(&mut world, &mut raised)
                .unwrap(),
            "Terrain Redo, replay bypass {replay}"
        );
        assert_eq!(heights(&world), up);
    }

    // 2. A raise made with no bypass on open tiles, one of the vertex's
    //    tiles locked since; a lock elsewhere changes nothing either.
    let mut world = build_world(20, 5000);
    let flat = heights(&world);
    let raise = plan_terrain_edit(&world, [12, 12], [12, 12], TerrainMode::Raise, &tools);
    let mut raised = interp(false)
        .build_commit_terrain(&mut world, &raise)
        .unwrap()
        .expect("the raise commits");
    let up = heights(&world);
    lock(&mut world, [11, 11]);
    lock(&mut world, [15, 15]);
    assert!(!terrain::is_terrain_vertex_editable_inner(
        &world, 12, 12, false, false
    ));
    assert!(
        interp(false)
            .build_undo_entry(&mut world, &mut raised)
            .unwrap(),
        "Terrain Undo over a tile locked since"
    );
    assert_eq!(heights(&world), flat);
    assert!(
        interp(false)
            .build_redo_entry(&mut world, &mut raised)
            .unwrap(),
        "Terrain Redo over a tile locked since"
    );
    assert_eq!(heights(&world), up);

    // 3. The port's object guard stays, with or without the bypass.
    put_on_tile(&mut world, 70, CHAIR, [12, 12]);
    for bypass in [false, true] {
        assert!(
            !interp(bypass)
                .build_undo_entry(&mut world, &mut raised)
                .unwrap(),
            "a chair on a tile of the vertex, bypass {bypass}"
        );
        assert_eq!(heights(&world), up);
    }
}

/// No Build Undo or Redo tests the funds. 1.91's undoables (Wall
/// `0x493e5f`/`0x49409a`, Floor `0x4881e6`/`0x488230`, Wallpaper
/// `0x493547`/`0x49359c`, Terrain `0x492217`/`0x492241`, Pool
/// `0x48f2a7`/`0x48f36c`, Water `0x497a4b`/`0x497ae2`) spend through the
/// tool (`0x4929fb` → `0x46d91c`) and never call the affordability test
/// (`0x4929b8`): a Redo that charges, or an Undo that takes back a refund,
/// goes through with no money and takes the household below zero.
#[test]
fn build_undo_and_redo_never_test_the_funds() {
    let program = empty_program();
    let catalog = empty_catalog();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let tools = ToolPrices::default();
    let prices = prices();
    let broke = |world: &mut World| world.budget.funds = 0;

    // Terrain: a raise's Redo charges its cost.
    let mut world = build_world(20, 5000);
    let raise = plan_terrain_edit(&world, [12, 12], [12, 12], TerrainMode::Raise, &tools);
    assert!(raise.net_cost > 0);
    let mut raised = interp
        .build_commit_terrain(&mut world, &raise)
        .unwrap()
        .expect("the raise commits");
    assert!(interp.build_undo_entry(&mut world, &mut raised).unwrap());
    broke(&mut world);
    assert!(
        interp.build_redo_entry(&mut world, &mut raised).unwrap(),
        "Terrain Redo with no money"
    );
    assert_eq!(world.budget.funds, -raise.net_cost);
    assert_eq!(terrain_vertex_height(&world, 12, 12), Some(1));

    // Pool: a removal's Undo takes its refund back.
    let mut world = build_world(20, 5000);
    let dig = plan_pool_edit(&world, [4, 4], [5, 5], PoolMode::Dig, &tools);
    interp
        .build_commit_pool(&mut world, &dig)
        .unwrap()
        .expect("the dig commits");
    let removal = plan_pool_edit(&world, [4, 4], [5, 5], PoolMode::Demolish, &tools);
    assert!(removal.net_cost < 0, "a removal refunds");
    let mut removed = interp
        .build_commit_pool(&mut world, &removal)
        .unwrap()
        .expect("the removal commits");
    broke(&mut world);
    assert!(
        interp.build_undo_entry(&mut world, &mut removed).unwrap(),
        "Pool removal Undo with no money"
    );
    assert_eq!(world.budget.funds, removal.net_cost);
    assert!(is_pool_tile(&world, 4, 4));

    // Water: a pond's Redo charges its cost.
    let mut world = build_world(20, 5000);
    let paint = plan_water_edit(&world, [10, 10], [10, 10], WaterMode::Paint, &tools);
    assert!(paint.net_cost > 0);
    let mut painted = interp
        .build_commit_water(&mut world, &paint)
        .unwrap()
        .expect("the paint commits");
    assert!(interp.build_undo_entry(&mut world, &mut painted).unwrap());
    broke(&mut world);
    assert!(
        interp.build_redo_entry(&mut world, &mut painted).unwrap(),
        "Water Redo with no money"
    );
    assert_eq!(world.budget.funds, -paint.net_cost);
    assert!(is_water_tile(&world, 10, 10));

    // Floor: a tile's Redo charges its cost.
    let mut world = build_world(20, 5000);
    let floor = floors::plan_floor(
        &world,
        [[4, 4], [4, 4]],
        1,
        1,
        FloorDragMode::Lay,
        &prices,
        None,
        false,
    );
    assert!(floor.valid && floor.net_cost > 0);
    let mut laid = interp
        .build_commit_floor(&mut world, &floor)
        .unwrap()
        .expect("the floor commits");
    assert!(interp.build_undo_entry(&mut world, &mut laid).unwrap());
    broke(&mut world);
    assert!(
        interp.build_redo_entry(&mut world, &mut laid).unwrap(),
        "Floor Redo with no money"
    );
    assert_eq!(world.budget.funds, -floor.net_cost);

    // Wall: a segment's Redo charges its cost.
    let mut world = build_world(20, 5000);
    let wall = walls::plan(
        &world,
        Definitions {
            catalog: None,
            program: None,
        },
        [[4, 8], [4, 10]],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
        0,
        false,
    );
    assert!(wall.valid && wall.net_cost > 0);
    let mut built = interp
        .build_commit_wall(&mut world, &wall)
        .unwrap()
        .expect("the wall commits");
    assert!(interp.build_undo_entry(&mut world, &mut built).unwrap());
    broke(&mut world);
    assert!(
        interp.build_redo_entry(&mut world, &mut built).unwrap(),
        "Wall Redo with no money"
    );
    assert_eq!(world.budget.funds, -wall.net_cost);

    // Wall: a demolition's Undo takes its refund back.
    let mut world = build_world(20, 5000);
    interp
        .build_commit_wall(&mut world, &wall)
        .unwrap()
        .expect("the wall commits");
    let demolition = walls::plan(
        &world,
        Definitions {
            catalog: None,
            program: None,
        },
        [[4, 8], [4, 10]],
        1,
        WallStyle::Standard,
        WallDragMode::Demolish,
        &prices,
        0,
        false,
    );
    assert!(
        demolition.valid && demolition.net_cost < 0,
        "a demolition refunds"
    );
    let mut demolished = interp
        .build_commit_wall(&mut world, &demolition)
        .unwrap()
        .expect("the demolition commits");
    broke(&mut world);
    assert!(
        interp
            .build_undo_entry(&mut world, &mut demolished)
            .unwrap(),
        "Wall demolition Undo with no money"
    );
    assert_eq!(world.budget.funds, demolition.net_cost);

    // Wallpaper: a face's Redo charges its cost.
    let mut world = papered_world();
    let paper = wallpaper::plan_wallpaper_edit(
        &world,
        &[PAPERED_FACE],
        1,
        5,
        WallpaperDragMode::Apply,
        &prices,
    );
    assert!(paper.valid && paper.net_cost > 0);
    let mut papered = interp
        .build_commit_wallpaper(&mut world, &paper)
        .unwrap()
        .expect("the wallpaper commits");
    assert!(interp.build_undo_entry(&mut world, &mut papered).unwrap());
    broke(&mut world);
    assert!(
        interp.build_redo_entry(&mut world, &mut papered).unwrap(),
        "Wallpaper Redo with no money"
    );
    assert_eq!(world.budget.funds, -paper.net_cost);
}

/// The west wall face of tile `[6, 6]`, which [`papered_world`] builds.
const PAPERED_FACE: WallFace = WallFace {
    tile: [6, 6],
    bit: WALL_WEST,
    side: 0,
};

/// A lot with a west wall on tile `[6, 6]`, styled 1, to paper.
fn papered_world() -> World {
    let mut world = build_world(20, 5000);
    let walls = world.arrays.get_mut(&WALLS[0]).unwrap();
    let mut wall = ExpandedWall::get(&walls.data, 20, 6, 6);
    wall.segments |= WALL_WEST;
    wall.styles[0] = Some(1);
    wall.put(&mut walls.data, 20, 6, 6).unwrap();
    world
}

/// A replay that faults part way, after it has written its cells (here
/// the spend, with the lot's globals cut short), leaves the world as it
/// was: Undo and Redo stage it whole, as a refusal does.
#[test]
fn a_replay_that_faults_part_way_leaves_the_world_as_it_was() {
    let program = empty_program();
    let catalog = empty_catalog();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let prices = prices();
    let cut = |world: &mut World| world.globals.truncate(14);
    let unchanged = |interp: &Interpreter<'_>,
                     mut world: World,
                     entry: &mut BuildHistory,
                     undo: bool,
                     what: &str| {
        cut(&mut world);
        let before = world.clone();
        let kept = entry.clone();
        let replay = if undo {
            interp.build_undo_entry(&mut world, entry)
        } else {
            interp.build_redo_entry(&mut world, entry)
        };
        assert!(replay.is_err(), "{what}: the spend faults");
        assert!(world.arrays == before.arrays, "{what}: the cells");
        assert_eq!(world.budget.funds, before.budget.funds, "{what}");
        assert_eq!(*entry, kept, "{what}: the entry");
    };

    let mut world = build_world(20, 5000);
    let floor = floors::plan_floor(
        &world,
        [[4, 4], [4, 4]],
        1,
        1,
        FloorDragMode::Lay,
        &prices,
        None,
        false,
    );
    let mut laid = interp
        .build_commit_floor(&mut world, &floor)
        .unwrap()
        .expect("the floor commits");
    unchanged(&interp, world.clone(), &mut laid, true, "Floor Undo");
    assert!(interp.build_undo_entry(&mut world, &mut laid).unwrap());
    unchanged(&interp, world, &mut laid, false, "Floor Redo");

    let mut world = build_world(20, 5000);
    let wall = walls::plan(
        &world,
        Definitions {
            catalog: None,
            program: None,
        },
        [[4, 8], [4, 10]],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
        0,
        false,
    );
    let mut built = interp
        .build_commit_wall(&mut world, &wall)
        .unwrap()
        .expect("the wall commits");
    unchanged(&interp, world.clone(), &mut built, true, "Wall Undo");
    assert!(interp.build_undo_entry(&mut world, &mut built).unwrap());
    unchanged(&interp, world, &mut built, false, "Wall Redo");

    let mut world = papered_world();
    let paper = wallpaper::plan_wallpaper_edit(
        &world,
        &[PAPERED_FACE],
        1,
        5,
        WallpaperDragMode::Apply,
        &prices,
    );
    let mut papered = interp
        .build_commit_wallpaper(&mut world, &paper)
        .unwrap()
        .expect("the wallpaper commits");
    unchanged(&interp, world.clone(), &mut papered, true, "Wallpaper Undo");
    assert!(interp.build_undo_entry(&mut world, &mut papered).unwrap());
    unchanged(&interp, world, &mut papered, false, "Wallpaper Redo");
}
