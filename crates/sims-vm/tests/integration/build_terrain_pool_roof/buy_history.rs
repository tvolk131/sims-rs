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
