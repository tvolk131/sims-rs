//! The wall-demolition portal refund, and a refused wall Redo.

use super::*;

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
    // The segment carries the window's style 22, which the wall price
    // table `0x6e5838` does not price: the wall itself refunds nothing.
    assert_eq!(plan.net_cost, 0, "the wall itself refunds nothing");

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

/// The styles of the west and north walls the cell at `[x, y]` owns on
/// the ground floor.
fn west_and_north_styles(world: &World, x: usize, y: usize) -> [Option<u16>; 2] {
    let size = usize::try_from(world.size).unwrap();
    let cell = ExpandedWall::get(&world.arrays[&WALLS[0]].data, size, x, y);
    [cell.styles[0], cell.styles[1]]
}

/// A demolished segment's own refund truncates, `ftol(cost - price *
/// 0.8f)` (`0x4961f3..0x496205`), where the old port rounded: a segment of
/// price 7 gives back 5, not 6.
#[test]
fn a_demolished_segment_refunds_80_percent_truncated() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut world = synthetic_world(16, 500, 10);
    let prices = BuildPrices {
        styles: [(WallStyle::Standard.style_id(), 7)].into(),
        ..BuildPrices::default()
    };
    let drag = |world: &World, mode| {
        plan_wall_drag(world, [3, 3], [3, 4], 1, WallStyle::Standard, mode, &prices)
    };
    let built = drag(&world, WallDragMode::Build);
    assert!(built.valid);
    assert_eq!(built.net_cost, 7);
    interp
        .build_commit_wall(&mut world, &built)
        .unwrap()
        .unwrap();
    let demolished = drag(&world, WallDragMode::Demolish);
    assert!(demolished.valid);
    assert_eq!(demolished.net_cost, -5);
    assert_eq!(sims_vm::wall_segment_refund(7), 5);
    assert_eq!(build_refund(7), 6, "the preview still rounds");
}

/// A wall built over a door's or window's segment sells the portal for
/// 80 % (`0x496016..0x49609d` → `0x496f84`, value read before the take-off
/// at `0x496fdb`, refund `0x49707a..0x497099`) and keeps the wall, which
/// the portal's take-off (`0x4634f2`) gave plain style 1 back. Undo puts the
/// window back, whose put (`0x4630d9` → `0x463159`) gives the wall its
/// style again; Redo sells it again.
#[test]
fn a_wall_built_over_a_window_sells_it_and_keeps_the_wall() {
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
    let styles = |lot: &Lot| {
        [
            west_and_north_styles(lot.world(), 26, 21),
            west_and_north_styles(lot.world(), 26, 22),
        ]
    };
    let before = styles(&lot);
    assert!(
        before
            .iter()
            .flatten()
            .any(|&style| style.is_some_and(|s| s != 1)),
        "window 72's wall has its portal style: {before:?}"
    );
    let value = lot.resale_value(72).unwrap();
    let refund = sims_vm::SellRefund::Scaled.refund(value);
    let plan = plan_wall_drag(
        lot.world(),
        [26, 21],
        [26, 22],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &BuildPrices::default(),
    );
    assert!(plan.valid);
    assert_eq!(plan.removed_objects, vec![72], "the window is sold");
    assert_eq!(plan.net_cost, 0, "the wall is there: nothing is built");

    let funds = lot.world().budget.funds;
    let arch = arch_spend(lot.world());
    let segments = |lot: &Lot| {
        let size = usize::try_from(lot.world().size).unwrap();
        [21, 22]
            .map(|y| ExpandedWall::get(&lot.world().arrays[&WALLS[0]].data, size, 26, y).segments)
    };
    let walls = segments(&lot);
    assert!(lot.build_commit_wall(&plan).unwrap());
    let off_lot = |lot: &Lot| {
        lot.world()
            .objects
            .get(&72)
            .is_none_or(|window| window.position[0] < 0)
    };
    assert!(off_lot(&lot), "window 72 is sold");
    assert_eq!(segments(&lot), walls, "the wall stays");
    // Each slot the window gave its style goes back to plain style 1.
    let plain = styles(&lot);
    let pairs: Vec<_> = before
        .iter()
        .flatten()
        .zip(plain.iter().flatten())
        .collect();
    assert!(pairs.iter().any(|(b, p)| b != p), "{before:?} -> {plain:?}");
    assert!(
        pairs.iter().all(|(b, p)| b == p || **p == Some(1)),
        "the wall is plain again: {before:?} -> {plain:?}"
    );
    let sold = funds + refund;
    assert_eq!(lot.world().budget.funds, sold);
    assert_eq!(arch_spend(lot.world()), arch - refund);

    assert!(lot.undo().unwrap());
    assert_eq!(lot.world().budget.funds, funds);
    assert_eq!(arch_spend(lot.world()), arch);
    assert!(!off_lot(&lot), "Undo puts window 72 back");
    assert_eq!(styles(&lot), before, "and its wall style with it");

    assert!(lot.redo().unwrap());
    assert_eq!(lot.world().budget.funds, sold);
    assert!(off_lot(&lot));
    assert_eq!(styles(&lot), plain);
}

/// A window's take-off (`0x4634f2`) gives its wall plain style 1 back
/// before the group leaves, and its put (`0x4630d9` → `0x463159`) gives the
/// wall the window's own style (definition word 46) again. Picking window
/// 72 up in Buy Mode takes it off and puts it back at the clicked tile
/// (`0x4215e6`), so its wall keeps its style; hiding the cursor off the
/// lot (`0x487d4e`) leaves the wall plain, and snapping the window back
/// gives the style back.
#[test]
fn picking_a_window_up_and_putting_it_back_restores_its_wall_style() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let house_path = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house_path, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(sims_vm::PanelMode::Buy).unwrap();
    let styles = |lot: &Lot| [21, 22].map(|y| west_and_north_styles(lot.world(), 26, y));
    let before = styles(&lot);
    let mut cursor = lot
        .buy_pick_up(72)
        .unwrap()
        .expect("window 72 can be picked up");
    assert_eq!(styles(&lot), before, "held at its own tile");
    lot.buy_hide(&mut cursor).unwrap();
    let held = styles(&lot);
    let pairs: Vec<_> = before.iter().flatten().zip(held.iter().flatten()).collect();
    assert!(pairs.iter().any(|(b, h)| b != h), "{before:?} -> {held:?}");
    assert!(
        pairs.iter().all(|(b, h)| b == h || **h == Some(1)),
        "{before:?} -> {held:?}"
    );
    lot.buy_snap_back(&cursor).unwrap();
    assert_eq!(styles(&lot), before);
}

/// Sets the style of the west (`slot` 0) or north (1) wall of `[x, y]` on
/// the ground floor, as a portal's put leaves it (`0x463159`).
fn set_style(world: &mut World, [x, y]: [usize; 2], slot: usize, style: u16) {
    let at = cell(x, y) * WALL_CELL + 2 + slot * 2;
    world.arrays.get_mut(&WALLS[0]).unwrap().data[at..at + 2].copy_from_slice(&style.to_le_bytes());
}

/// A plain wall at the west of `[3, 3]`, priced 7 a segment, with the
/// door or window style 22 priced 70 as well.
fn walled_world() -> (World, BuildPrices) {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut world = synthetic_world(16, 500, 10);
    let prices = BuildPrices {
        styles: [(WallStyle::Standard.style_id(), 7), (22, 70)].into(),
        ..BuildPrices::default()
    };
    let built = plan_wall_drag(
        &world,
        [3, 3],
        [3, 4],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &built)
        .unwrap()
        .unwrap();
    (world, prices)
}

/// A portal at `tile` standing against the side its rules (data word 13)
/// name turned by `facing` (data word 1), deletable.
fn portal(world: &mut World, id: u16, tile: [i32; 2], rules: i16, facing: i16) {
    place_dummy_object(world, id, tile, 1);
    let object = world.objects.get_mut(&id).unwrap();
    object.portal = Some(Vec::new());
    object.data[1] = facing;
    object.data[13] = rules;
    object.data[43] = 0x0008;
}

/// The wall tool refunds a demolished segment from the wall price table
/// `0x6e5838` (`0x4961f6`), which only the five built-in styles fill
/// (`0x4cd488`..`0x4cd5d9`): a segment a door or window styled refunds
/// nothing for itself, whatever a style price table says. The old port
/// refunded 80 % of the table's 70.
#[test]
fn a_portal_styled_segment_refunds_nothing_for_itself() {
    let (mut world, prices) = walled_world();
    set_style(&mut world, [3, 3], 0, 22);
    let demolished = plan_wall_drag(
        &world,
        [3, 3],
        [3, 4],
        1,
        WallStyle::Standard,
        WallDragMode::Demolish,
        &prices,
    );
    assert!(demolished.valid);
    assert!(demolished.removed_objects.is_empty());
    assert_eq!(demolished.net_cost, 0);
    assert_eq!(prices.demolish_price(22), 0);
    assert_eq!(prices.demolish_price(1), 7);
}

/// The build branch runs the occupied check (`0x495330` → `0x496cd6`)
/// before it asks whether the segment exists, so an object in use beside
/// an existing wall refuses a drag over it. The old port skipped existing
/// segments first.
#[test]
fn an_object_in_use_beside_an_existing_wall_refuses_a_drag_over_it() {
    let (mut world, prices) = walled_world();
    let drag = |world: &World| {
        plan_wall_drag(
            world,
            [3, 3],
            [3, 5],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices,
        )
    };
    assert!(drag(&world).valid, "[3, 4] is built");
    place_dummy_object(&mut world, 50, [2, 3], 1);
    world.objects.get_mut(&50).unwrap().data[62] = 1;
    assert!(!drag(&world).valid);
}

/// The wall tool finds the portal it sells on the tile that owns the
/// segment in the camera's frame (`0x496fcc`, `0x434f58`): in rotation 2
/// a world west wall is the camera's west side of the tile to its west, so
/// a portal standing only on the east tile is not sold, and one on the
/// west tile is.
#[test]
fn building_over_a_door_finds_it_in_the_cameras_frame() {
    let (mut world, prices) = walled_world();
    set_style(&mut world, [3, 3], 0, 3);
    // Rules 1 (front) turned by facing 6 stand against the west side.
    portal(&mut world, 104, [3, 3], 1, 6);
    let drag = |world: &World, rotation| {
        sims_vm::plan_wall_drag_in_view(
            world,
            None,
            [[3, 3], [3, 4]],
            1,
            WallStyle::Standard,
            WallDragMode::Build,
            &prices,
            rotation,
        )
    };
    for rotation in [0, 1] {
        assert_eq!(
            drag(&world, rotation).removed_objects,
            vec![104],
            "{rotation}"
        );
    }
    for rotation in [2, 3] {
        let plan = drag(&world, rotation);
        assert!(plan.removed_objects.is_empty(), "{rotation}");
        assert!(!plan.valid, "{rotation}: nothing changes");
    }
    // Facing 2 turns the front to the east side of [2, 3]: the same wall.
    portal(&mut world, 105, [2, 3], 1, 2);
    for rotation in [2, 3] {
        assert_eq!(
            drag(&world, rotation).removed_objects,
            vec![105],
            "{rotation}"
        );
    }
}

/// A sold portal's take-off gives every wall its tiles stand against plain
/// style 1 back (`0x4634f2`), so a plan over one of a two-tile window's
/// segments shows both walls plain. The old plan changed only the dragged
/// segment's cell.
#[test]
fn building_over_one_segment_of_a_wide_window_plans_both_walls_plain() {
    let (world, prices) = wide_window();
    let plan = plan_wall_drag(
        &world,
        [3, 3],
        [3, 4],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert_eq!(plan.removed_objects, vec![104]);
    assert_eq!(plan.sold_segments, vec![([3, 3], WALL_WEST)]);
    assert_eq!(plan.net_cost, 0);
    let mut after = world.clone();
    sims_vm::preview_wall_on_world(&mut after, &plan);
    assert_eq!(west_and_north_styles(&after, 3, 3)[0], Some(1));
    assert_eq!(west_and_north_styles(&after, 3, 4)[0], Some(1));
}

/// Undo writes the wall's recorded before-cells back and puts the window
/// back, whose put gives its wall the window's own style (`0x463159`).
/// The recorded style wins: a wall the lot saved at style 3 under window 72
/// is style 3 again after Undo, not the window's 22.
#[test]
fn undoing_a_wall_built_over_a_window_keeps_the_saved_wall_style() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let house_path = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house_path, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    let saved = lot.save().unwrap();
    let mut world = saved.world().clone();
    assert_eq!(west_and_north_styles(&world, 26, 21)[0], Some(22));
    set_style(&mut world, [26, 21], 0, 3);
    lot.restore(saved.with_world(world)).unwrap();
    lot.set_mode(sims_vm::PanelMode::Build).unwrap();

    let plan = plan_wall_drag(
        lot.world(),
        [26, 21],
        [26, 22],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &BuildPrices::default(),
    );
    assert_eq!(plan.removed_objects, vec![72]);
    assert!(lot.build_commit_wall(&plan).unwrap());
    assert_eq!(west_and_north_styles(lot.world(), 26, 21)[0], Some(1));
    assert!(lot.undo().unwrap());
    assert_eq!(west_and_north_styles(lot.world(), 26, 21)[0], Some(3));
    assert!(lot.redo().unwrap());
    assert_eq!(west_and_north_styles(lot.world(), 26, 21)[0], Some(1));
}

/// Two spans of plain wall at the west of `[3, 3]` and `[3, 4]`, both at
/// style 3 under a two-tile window: lead 104 on `[3, 3]` and its second
/// tile 105 on `[3, 4]`, each standing against its west wall.
fn wide_window() -> (World, BuildPrices) {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let (mut world, prices) = walled_world();
    let more = plan_wall_drag(
        &world,
        [3, 4],
        [3, 5],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    interp
        .build_commit_wall(&mut world, &more)
        .unwrap()
        .unwrap();
    set_style(&mut world, [3, 3], 0, 3);
    set_style(&mut world, [3, 4], 0, 3);
    portal(&mut world, 104, [3, 3], 1, 6);
    portal(&mut world, 105, [3, 4], 1, 6);
    world.next_parts.insert(104, 105);
    (world, prices)
}

/// Demolishing both spans of a two-tile window sells it off the first
/// (`0x4960dc` → `0x496f84`), whose take-off gives both walls plain style
/// 1 (`0x4634f2`). The second span's cell is read afresh (`0x495f41`), so
/// it sells nothing and refunds the plain wall's price (`0x4961f6`); the
/// first refunds nothing for its door style. The old plan read both spans
/// before any take-off and refunded neither.
#[test]
fn demolishing_both_spans_of_a_wide_window_refunds_the_second_as_plain_wall() {
    let (world, prices) = wide_window();
    let plan = plan_wall_drag(
        &world,
        [3, 3],
        [3, 5],
        1,
        WallStyle::Standard,
        WallDragMode::Demolish,
        &prices,
    );
    assert!(plan.valid);
    assert_eq!(plan.removed_objects, vec![104]);
    assert_eq!(plan.sold_segments, vec![([3, 3], WALL_WEST)]);
    assert_eq!(plan.net_cost, -sims_vm::wall_segment_refund(7));
}

/// The demolition's `CanDelete` asks the portals of the tile that owns the
/// segment in the camera's frame (`0x4950d9`, `0x495128`) and passes over
/// those of the tile across the wall (`0x49529f`). An undeletable door on
/// `[3, 3]`, standing against its north wall, refuses demolishing the west
/// wall of `[3, 3]` in rotation 0, where `[3, 3]` owns it, and not in
/// rotation 2, where `[2, 3]` does. The old check always asked `[3, 3]`.
#[test]
fn a_rotated_demolition_asks_the_cameras_owner_tile_to_delete_its_portals() {
    let (mut world, prices) = walled_world();
    portal(&mut world, 106, [3, 3], 1, 0);
    world.objects.get_mut(&106).unwrap().data[43] = 0;
    let demolish = |rotation| {
        sims_vm::plan_wall_drag_in_view(
            &world,
            None,
            [[3, 3], [3, 4]],
            1,
            WallStyle::Standard,
            WallDragMode::Demolish,
            &prices,
            rotation,
        )
    };
    assert!(!demolish(0).valid);
    assert!(!demolish(1).valid);
    assert!(demolish(2).valid);
    assert!(demolish(3).valid);
}

/// The build branch sells a door or window without Buy Mode's pick-up and
/// delete checks: only the occupied check runs before it (`0x495330`),
/// and the sale takes the portal off directly (`0x496f84`, `0x4970ee`).
/// Window 72 with its deletable flag cleared is still sold. The old commit
/// asked Buy Mode's `CanDelete` and refused.
#[test]
fn a_wall_built_over_an_undeletable_window_still_sells_it() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let house_path = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house_path, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    let saved = lot.save().unwrap();
    let mut world = saved.world().clone();
    for id in [72, 73] {
        world.objects.get_mut(&id).unwrap().data[43] &= !0x0008;
    }
    lot.restore(saved.with_world(world)).unwrap();
    lot.set_mode(sims_vm::PanelMode::Build).unwrap();
    assert!(!lot.can_delete(72).unwrap(), "Buy Mode may not delete it");

    let plan = plan_wall_drag(
        lot.world(),
        [26, 21],
        [26, 22],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &BuildPrices::default(),
    );
    assert_eq!(plan.removed_objects, vec![72]);
    assert!(lot.build_commit_wall(&plan).unwrap());
    assert!(
        lot.world()
            .objects
            .get(&72)
            .is_none_or(|window| window.position[0] < 0),
        "window 72 is sold"
    );
}
