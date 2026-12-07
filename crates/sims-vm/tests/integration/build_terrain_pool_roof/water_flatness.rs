//! Water flatness (1.91's paint validator `0x498310`): a pond lies on flat
//! ground at the press tile's level, and Water edits only `Arry 10`.

use super::*;

/// Raises grid vertex `v` by one step with the Terrain tool, sloping its
/// four tiles.
#[track_caller]
fn raise(world: &mut World, v: [i32; 2]) {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let plan = plan_terrain_edit(world, v, v, TerrainMode::Raise, &ToolPrices::default());
    assert!(plan.valid, "raise {v:?}");
    interp
        .build_commit_terrain(world, &plan)
        .unwrap()
        .expect("the raise commits");
}

/// Tile `(x, y)`'s four corner heights in `Arry 0`.
fn corners(world: &World, x: usize, y: usize) -> [u8; 4] {
    world.arrays[&0].data[cell(x, y) * 4..cell(x, y) * 4 + 4]
        .try_into()
        .unwrap()
}

fn paint(world: &World, from: [i32; 2], to: [i32; 2]) -> sims_vm::WaterPlan {
    plan_water_edit(world, from, to, WaterMode::Paint, &ToolPrices::default())
}

/// A paint whose drag crosses a sloped tile is refused whole
/// (`0x49849f..0x4984cf`), wet or dry, and nothing is painted; the same
/// drag stopped short of it paints. A plan made before the slope does not
/// commit after it.
#[test]
fn a_sloped_tile_refuses_the_whole_water_drag() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut world = synthetic_world(20, 5000, 3);
    let before_slope = paint(&world, [4, 5], [6, 5]);
    assert!(before_slope.valid);
    // Vertex (8, 6) is a corner of tiles (7..=8, 5..=6).
    raise(&mut world, [8, 6]);
    assert_ne!(corners(&world, 7, 5), [3; 4]);

    let across = paint(&world, [4, 5], [9, 5]);
    assert!(!across.valid && across.water_changes.is_empty());
    assert!(paint(&world, [4, 5], [6, 5]).valid, "short of the slope");

    // A wet sloped tile refuses too: the corner test runs before the
    // pool-byte test.
    world.arrays.get_mut(&10).unwrap().data[cell(7, 5)] = 0;
    assert!(!paint(&world, [5, 5], [7, 5]).valid, "a wet sloped tile");
    world.arrays.get_mut(&10).unwrap().data[cell(7, 5)] = 0xff;

    // The commit re-checks the drag: slope a tile of a plan made flat.
    raise(&mut world, [6, 6]);
    let water = world.arrays[&10].data.clone();
    assert!(
        interp
            .build_commit_water(&mut world, &before_slope)
            .unwrap()
            .is_none(),
        "a plan made before the slope"
    );
    assert_eq!(world.arrays[&10].data, water);
    assert_eq!(world.budget.funds, 5000 - 2 * DEFAULT_TERRAIN_PRICE);
}

/// A flat tile at another level than the press tile refuses the drag: the
/// corners must be exactly the reference, not merely flat.
#[test]
fn a_flat_tile_at_another_height_refuses_the_whole_water_drag() {
    let mut world = synthetic_world(20, 5000, 3);
    // 1.91 compares each tile's own four bytes, so one tile flat at 4 among
    // tiles flat at 3 is enough.
    world.arrays.get_mut(&0).unwrap().data[cell(7, 5) * 4..cell(7, 5) * 4 + 4]
        .copy_from_slice(&[4; 4]);
    assert!(!paint(&world, [5, 5], [9, 5]).valid, "pressed at 3");
    assert!(!paint(&world, [7, 5], [8, 5]).valid, "pressed at 4");
    let alone = paint(&world, [7, 5], [7, 5]);
    assert!(alone.valid, "the raised tile on its own");
    assert_eq!(alone.reference, [4; 4]);
    assert!(paint(&world, [5, 5], [6, 5]).valid);
}

/// A press on a sloped tile records a reference that is not flat, which
/// refuses every drag from it (`0x49838e..0x4983a6`), even one onto flat
/// ground. A press outside the edit bounds records zeros
/// (`0x497592..0x497599`), and the tile gate refuses its drag.
#[test]
fn a_sloped_press_tile_refuses_the_water_drag() {
    let mut world = synthetic_world(20, 5000, 3);
    raise(&mut world, [8, 6]);
    let sloped = paint(&world, [7, 5], [7, 5]);
    assert!(!sloped.valid);
    assert_eq!(sloped.reference, corners(&world, 7, 5));
    assert!(
        !paint(&world, [7, 5], [4, 5]).valid,
        "dragged onto flat ground"
    );
    assert!(!paint(&world, [7, 5], [7, 5]).valid);

    let outside = paint(&world, [0, 5], [3, 5]);
    assert_eq!(outside.reference, [0; 4]);
    assert!(!outside.valid);
    let last = paint(&world, [18, 5], [17, 5]);
    assert_eq!(last.reference, [3; 4], "size - 2 is the last tile inside");
    assert!(last.valid);
    let far = paint(&world, [19, 5], [17, 5]);
    assert_eq!(far.reference, [0; 4], "size - 1 is outside");
    assert!(!far.valid);
}

/// Water removal (`0x498127`) reads no heights: pond water on sloped
/// ground or at several levels is removed whole, and the ground stays as
/// it was.
#[test]
fn water_removal_ignores_heights() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut world = synthetic_world(20, 5000, 3);
    raise(&mut world, [8, 6]);
    world.arrays.get_mut(&0).unwrap().data[cell(5, 5) * 4..cell(5, 5) * 4 + 4]
        .copy_from_slice(&[1; 4]);
    let wet = &mut world.arrays.get_mut(&10).unwrap().data;
    wet[cell(5, 5)] = 0x08;
    wet[cell(6, 5)] = 0x0a;
    wet[cell(7, 5)] = 0x02;
    let heights = world.arrays[&0].data.clone();
    let removal = plan_water_edit(
        &world,
        [7, 5],
        [5, 5],
        WaterMode::Remove,
        &ToolPrices::default(),
    );
    assert!(removal.valid, "pressed on the sloped tile");
    assert_eq!(removal.water_changes.len(), 3);
    interp
        .build_commit_water(&mut world, &removal)
        .unwrap()
        .expect("the removal commits");
    for x in 5..=7 {
        assert!(!is_water_tile(&world, x, 5));
    }
    assert_eq!(world.arrays[&0].data, heights);
}

/// A second paint extends the first pond: pressed on the pond and dragged
/// out over dry ground, or pressed beside it and dragged onto it, since
/// the pond lies at the ground's own level. Neither paint moves a height.
#[test]
fn a_second_water_paint_extends_the_first_pond() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut world = synthetic_world(20, 5000, 3);
    let heights = world.arrays[&0].data.clone();
    let commit = |world: &mut World, plan: &sims_vm::WaterPlan| {
        assert!(plan.valid);
        interp
            .build_commit_water(world, plan)
            .unwrap()
            .expect("the paint commits");
    };
    let first = paint(&world, [5, 5], [6, 6]);
    commit(&mut world, &first);
    // Pressed on pond tile (6, 5), dragged out over dry (7, 5) and (8, 5).
    let out = paint(&world, [6, 5], [8, 5]);
    assert_eq!(out.net_cost, 2 * DEFAULT_WATER_PRICE);
    commit(&mut world, &out);
    // Pressed on dry (8, 6), dragged back onto pond tile (6, 6).
    let back = paint(&world, [8, 6], [6, 6]);
    assert_eq!(back.net_cost, 2 * DEFAULT_WATER_PRICE);
    commit(&mut world, &back);
    let wet = &world.arrays[&10].data;
    assert_eq!(wet[cell(6, 5)], 0x0e, "W + S + E");
    assert_eq!(wet[cell(8, 5)], 0x06, "W + S");
    assert_eq!(wet[cell(8, 6)], 0x03, "W + N");
    assert_eq!(world.arrays[&0].data, heights);
    assert_eq!(world.budget.funds, 5000 - 8 * DEFAULT_WATER_PRICE);
}

/// A height array present but too short for the whole grid, though it
/// still holds the press tile's bytes, or of another stride refuses a
/// paint at the planner, as a malformed `Arry 10` does. Removal reads no
/// heights and still plans. A lot with no height array reads every corner
/// as 0.
#[test]
fn malformed_heights_refuse_a_water_paint_at_the_planner() {
    let removal = |world: &World| {
        plan_water_edit(
            world,
            [5, 5],
            [5, 5],
            WaterMode::Remove,
            &ToolPrices::default(),
        )
    };
    let mut short = synthetic_world(20, 5000, 0);
    short.arrays.get_mut(&10).unwrap().data[cell(5, 5)] = 0;
    let heights = &mut short.arrays.get_mut(&0).unwrap().data;
    heights.truncate((cell(5, 6) + 2) * 4);
    let refused = paint(&short, [5, 6], [5, 6]);
    assert_eq!(refused.reference, [0; 4], "a malformed array reads as none");
    assert!(!refused.valid, "a short array");
    assert!(removal(&short).valid);

    let mut strided = synthetic_world(20, 5000, 0);
    strided.arrays.get_mut(&10).unwrap().data[cell(5, 5)] = 0;
    strided.arrays.get_mut(&0).unwrap().stride = 2;
    assert!(!paint(&strided, [5, 6], [5, 6]).valid, "another stride");
    assert!(removal(&strided).valid);

    let mut absent = synthetic_world(20, 5000, 0);
    absent.arrays.remove(&0);
    let flat = paint(&absent, [5, 6], [5, 6]);
    assert_eq!(flat.reference, [0; 4]);
    assert!(flat.valid, "no height array");
}
