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
