//! Buy Mode history records on synthetic lots.

use super::*;

/// Data word 20, which the normal type's `USER_PICKUP` tree sets to 99.
const PICKED_UP: usize = 20;

/// [`empty_interpreter`] with the normal type (definition 1) running, as
/// `USER_PICKUP` (OBJf 12), a tree that sets its data word 20 to 99.
fn pickup_marking_interpreter() -> (sims_vm::Program, sims_content::Catalog) {
    use sims_formats::behavior::{Behavior, Instruction};
    use sims_formats::execution::ObjectFunction;
    interpreter_with(|library| {
        let mut callbacks = vec![
            ObjectFunction {
                condition: 0,
                action: 0,
            };
            13
        ];
        callbacks[12].action = 4096;
        library.callbacks.insert(1, callbacks);
        let [word0, word1] = (PICKED_UP as i16).to_le_bytes();
        library.behaviors.insert(
            4096,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 4,
                locals: 0,
                revision: 0,
                // Expression: my data word 20 (scope 3) := literal (scope 7)
                // 99, then return true.
                instructions: vec![Instruction {
                    opcode: 2,
                    on_true: 254,
                    on_false: 254,
                    operands: [word0, word1, 99, 0, 0, 5, 3, 7],
                }],
            },
        );
    })
}

/// Redo of a Buy Mode sale (`0x48bdfe`, kind 3 at `0x48be20`) redoes the
/// record's own occupant records (`0x48be25..0x48be37`), then picks the
/// object up again through `0x48c0ea`. That asks only that the record
/// placed it (`+0x20`) and that the object is still registered
/// (`0x48c17c`), then runs `UserPickup(1)` (`0x48c112` → `0x435751`):
/// `USER_PICKUP` on the object and on each object in its slots, then the
/// take-off (virtual function `0x50` with 1, `0x435835`), which carries
/// the occupants off with it. There is no `CanDelete`, so a desk that
/// holds a lamp the sale never saw is sold again, lamp and all, and the
/// record's price comes back (`0x48be4b`). The occupied state is built
/// directly here.
#[test]
fn redoing_a_sale_takes_an_unrecorded_occupant_off_with_its_container() {
    let (program, catalog) = pickup_marking_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut world = synthetic_world(16, 500, 10);
    world.types.insert(1, 0x1234_5678);
    place_dummy_object(&mut world, 201, [5, 5], 1);
    // Buy Mode may pick it up (0x02) and delete it (0x08).
    world.objects.get_mut(&201).unwrap().data[43] = 0x000a;
    assert!(interp.can_delete(&world, 201).unwrap());
    place_slot_child_object(&mut world, 202, 201, [5, 5], 1);
    world.objects.get_mut(&202).unwrap().data[43] = 0x000a;
    // Occupied, it fails `CanDelete` (`0x423135`: every slot empty).
    assert!(!interp.can_delete(&world, 201).unwrap());

    let desk = sims_vm::BuyPlacement {
        object: 201,
        guid: 0x1234_5678,
        position: world.objects[&201].position,
        facing: 0,
        container: None,
        children: Vec::new(),
    };
    let mut sale = sims_vm::BuyPurchase {
        kind: sims_vm::BuyActionKind::Sell,
        object: 201,
        guid: 0x1234_5678,
        position: desk.position,
        facing: 0,
        container: None,
        price: 40,
        budget_category: 7,
        placed: true,
        before: Some(desk),
        after: None,
    };
    assert!(interp.buy_redo_purchase(&mut world, &mut sale).unwrap());
    for id in [201, 202] {
        let object = &world.objects[&id];
        assert!(object.position[0] < 0, "{id} is off the lot");
        assert_eq!(object.data[PICKED_UP], 99, "{id} ran USER_PICKUP");
    }
    assert_eq!(
        world.objects[&202].data[2], 201,
        "the lamp stays in the desk"
    );
    assert_eq!(world.objects[&201].slots[1].object, 202);
    assert_eq!(world.budget.funds, 540);
    // Port bookkeeping: 1.91 leaves the record's placed byte set.
    assert!(!sale.placed);
}

/// Redo of a Buy (`0x48bdfe`, kind 0) puts the object back (`0x48c053`)
/// and charges its price again (`0x48be6b` → `0x48bdbd`) with no test of
/// the funds, so the household may go below zero.
#[test]
fn a_buy_redo_charges_its_price_with_no_test_of_the_funds() {
    let (program, catalog) = empty_interpreter();
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    let mut world = synthetic_world(16, 500, 10);
    world.types.insert(1, 0x1234_5678);
    world.indicators = [900, 901];
    place_dummy_object(&mut world, 201, [5, 5], 1);
    // It may stand on the ground floor's bare ground (placement data word
    // 42: 0x800 off a pool, 2 without a floor; level data word 4 bit 0).
    let object = world.objects.get_mut(&201).unwrap();
    object.data[42] = 0x0802;
    object.data[4] = 1;
    let position = world.objects[&201].position;
    let mut purchase = sims_vm::BuyPurchase {
        kind: sims_vm::BuyActionKind::Buy,
        object: 201,
        guid: 0x1234_5678,
        position,
        facing: 0,
        container: None,
        price: 400,
        budget_category: 7,
        placed: true,
        before: None,
        after: None,
    };
    assert!(interp.buy_undo_purchase(&mut world, &mut purchase).unwrap());
    assert!(world.objects[&201].position[0] < 0);
    assert_eq!(world.budget.funds, 900);
    world.budget.funds = 100;
    assert!(interp.buy_redo_purchase(&mut world, &mut purchase).unwrap());
    assert_eq!(world.objects[&201].position, position);
    assert_eq!(world.budget.funds, -300);
}

/// The Goths' lot after 60 updates.
fn goth_lot() -> Option<Lot> {
    let root = std::env::var_os("SIMS_INSTALL").map(PathBuf::from)?;
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    Some(lot)
}

/// The first object on `lot` that holds a one-tile object in a slot, not a
/// person, and that `CanDelete` refuses only for that (it may be picked
/// up): `(container, occupant)`.
fn occupied_container(lot: &Lot) -> (u16, u16) {
    let world = lot.world();
    world
        .objects
        .iter()
        .find_map(|(&id, object)| {
            if object.person.is_some() || object.multipart.is_some() || object.position[0] < 0 {
                return None;
            }
            let occupant = object
                .slots
                .iter()
                .skip(1)
                .find_map(|slot| u16::try_from(slot.object).ok().filter(|&o| o != 0))?;
            let held = world.objects.get(&occupant)?;
            (held.person.is_none()
                && held.multipart.is_none()
                && lot.pick_up_check(id).unwrap().is_ok())
            .then_some((id, occupant))
        })
        .expect("the Goths' lot has an object holding another in a slot")
}

/// Whether `occupant` stands on the lot at `at`, in a slot of `container`.
fn held_in(world: &World, container: u16, occupant: u16, at: [i32; 3]) -> bool {
    world.objects[&occupant].position == at
        && world.objects[&occupant].data[2] == container as i16
        && world.objects[&container]
            .slots
            .iter()
            .skip(1)
            .any(|slot| slot.object == occupant as i16)
}

/// The Hand Tool's sale (`0x487e18`) of an object holding another in a
/// slot. Without the placement bypass `CanDelete` refuses it (`0x435440`:
/// every slot empty), and nothing changes. With the bypass it passes at
/// once (`0x43544c`): the held object goes off the lot with its occupant
/// still in its slot, and only the held object's value is refunded
/// (`0x43219a`). The sale's record keeps the pickup's slot tree
/// (`0x48ba19` → `0x48bb79`, kind 3 by `0x48bcc2`), so Undo (`0x48bd45`
/// → `0x48bfab`) puts both back where they were and charges the value
/// back, and Redo (`0x48be4b`) sells both again.
#[test]
fn the_placement_bypass_sells_an_occupied_object_and_undo_puts_its_occupant_back() {
    let Some(mut lot) = goth_lot() else {
        return;
    };
    lot.set_mode(sims_vm::PanelMode::Buy).unwrap();
    let (container, occupant) = occupied_container(&lot);
    let placed = lot.world().objects[&container].position;
    let held_at = lot.world().objects[&occupant].position;
    assert!(held_in(lot.world(), container, occupant, held_at));
    assert!(!lot.can_delete(container).unwrap());

    // Without the bypass: no sale, nothing changes.
    let cursor = lot.buy_pick_up(container).unwrap().expect("picked up");
    let before = lot.world().hash();
    assert!(!lot.buy_sell(&cursor).unwrap());
    assert_eq!(lot.world().hash(), before);
    lot.buy_snap_back(&cursor).unwrap();
    assert!(held_in(lot.world(), container, occupant, held_at));
    assert!(!lot.can_buy_undo());

    lot.set_move_objects(true);
    assert!(lot.can_delete(container).unwrap());
    let funds = lot.world().budget.funds;
    let (refund, _) = lot.sell_refund(container).unwrap();
    let cursor = lot.buy_pick_up(container).unwrap().expect("picked up");
    assert_eq!(cursor.origin.as_ref().unwrap().children.len(), 1);
    assert!(lot.buy_sell(&cursor).unwrap());
    let off = |lot: &Lot| {
        [container, occupant]
            .iter()
            .all(|id| lot.world().objects[id].position[0] < 0)
    };
    assert!(off(&lot), "both go off the lot");
    assert_eq!(
        lot.world().objects[&occupant].data[2],
        container as i16,
        "the occupant stays in its slot"
    );
    assert_eq!(lot.world().budget.funds, funds + refund);

    for round in 0..2 {
        assert!(lot.buy_undo().unwrap(), "round {round}");
        assert_eq!(lot.world().objects[&container].position, placed);
        assert!(
            held_in(lot.world(), container, occupant, held_at),
            "round {round}"
        );
        assert_eq!(lot.world().budget.funds, funds, "round {round}");
        assert!(lot.buy_redo().unwrap(), "round {round}");
        assert!(off(&lot), "round {round}");
        // The occupant's own record is redone first (`0x48be25..0x48be37`):
        // it is picked up out of the slot before the object goes.
        assert!(
            !lot.world().objects[&container]
                .slots
                .iter()
                .any(|slot| slot.object == occupant as i16),
            "round {round}: the slot is empty"
        );
        assert_ne!(
            lot.world().objects[&occupant].data[2],
            container as i16,
            "round {round}: the occupant left the slot"
        );
        assert_eq!(lot.world().budget.funds, funds + refund, "round {round}");
    }
    assert!(lot.buy_undo().unwrap());
    assert!(held_in(lot.world(), container, occupant, held_at));
    // Undo and Redo replay the record without the bypass as well.
    lot.set_move_objects(false);
    assert!(lot.buy_redo().unwrap());
    assert!(off(&lot));
    assert!(lot.buy_undo().unwrap());
    assert!(held_in(lot.world(), container, occupant, held_at));
    assert_eq!(lot.world().budget.funds, funds);
    lot.save().unwrap();
    // Sold again, the record holds both off the lot until Live Mode drops
    // the history and deletes what it held (`0x48c20e`).
    assert!(lot.buy_redo().unwrap());
    lot.save().unwrap();
    lot.set_mode(sims_vm::PanelMode::Live).unwrap();
    for id in [container, occupant] {
        assert!(!lot.world().objects.contains_key(&id), "{id} is deleted");
    }
    lot.save().unwrap();
}

/// The Goths' lot, the bypass on, with `(container, occupant)` sold by the
/// Hand Tool: the interpreter, the world and the sale's record.
fn sold_occupied(lot: &Lot) -> (Interpreter<'_>, World, sims_vm::BuyPurchase, u16, u16) {
    let (container, occupant) = occupied_container(lot);
    let mut interp = Interpreter::new(lot.program(), lot.catalog(), Stream::Global);
    interp.move_objects = true;
    let mut world = lot.world().clone();
    let cursor = interp
        .buy_pick_up(&mut world, container)
        .unwrap()
        .expect("picked up");
    let record = interp
        .buy_sell(&mut world, &cursor)
        .unwrap()
        .expect("the bypass sells it")
        .expect("an existing object's sale has a record");
    assert_eq!(record.before.as_ref().unwrap().children[0].object, occupant);
    (interp, world, record, container, occupant)
}

/// An Undo of that sale whose occupant cannot go back (here its record
/// names a level the lot does not have) still puts the sold object back
/// and charges its value: `0x48bd45` restores the record's own object,
/// and the occupant's record is undone on its own after it
/// (`0x48bd95..0x48bda8`), its refusal ignored. `0x48bfab` picks the
/// occupant up before refusing and `0x48c0ea` again, so it stays off the
/// lot. Redo sells the object again and leaves the occupant where it is.
#[test]
fn an_undo_whose_occupant_is_refused_puts_the_object_back_alone() {
    let Some(lot) = goth_lot() else {
        return;
    };
    let (interp, mut world, mut record, container, occupant) = sold_occupied(&lot);
    let placed = lot.world().objects[&container].position;
    let funds = world.budget.funds;
    record.before.as_mut().unwrap().children[0].position[2] = 3;
    assert!(interp.buy_undo_purchase(&mut world, &mut record).unwrap());
    assert!(record.placed);
    assert_eq!(world.objects[&container].position, placed);
    assert_eq!(world.budget.funds, funds - record.price);
    assert!(
        world.objects[&occupant].position[0] < 0,
        "the occupant stays off"
    );
    assert!(
        world.objects[&container]
            .slots
            .iter()
            .all(|slot| slot.object != occupant as i16),
        "and out of the slot"
    );
    let off_at = world.objects[&occupant].position;
    assert!(interp.buy_redo_purchase(&mut world, &mut record).unwrap());
    assert!(world.objects[&container].position[0] < 0);
    assert_eq!(world.objects[&occupant].position, off_at);
    assert_eq!(world.budget.funds, funds);
}

/// An attached co-op lot asks `CanDelete` without the local placement
/// bypass (as lockstep `SellObject` does), so the Hand Tool's sale on it
/// refuses an occupied object just as `Lot::can_delete` does.
#[test]
fn an_attached_lot_sells_no_occupied_object_with_the_local_bypass() {
    let Some(mut lot) = goth_lot() else {
        return;
    };
    lot.set_mode(sims_vm::PanelMode::Buy).unwrap();
    let (container, _) = occupied_container(&lot);
    lot.set_move_objects(true);
    let cursor = lot.buy_pick_up(container).unwrap().expect("picked up");
    lot.attach_coop(sims_net::SessionState::new(
        "Host",
        None,
        sims_net::SessionConfig::default(),
    ))
    .unwrap();
    assert!(!lot.can_delete(container).unwrap());
    let before = lot.world().hash();
    assert!(!lot.buy_sell(&cursor).unwrap());
    assert_eq!(lot.world().hash(), before);
}
