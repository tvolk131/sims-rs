//! Manage Inventory: finding, walking, adding, decrementing, removing and
//! replacing tokens.

use super::*;

/// Operation 3 for token kind 2 of the lamp's type, the count into temp
/// 1 and the place into temp 2.
const FIND: [u8; 8] = [3, 2, 0x20, 0x10, 0x11, 0x11, 0, 0];

fn inventories() -> Fixture {
    let mut fx = neighbors();
    let item = |kind, count| Item {
        kind,
        guid: LAMP_GUID,
        count,
    };
    fx.world.neighbors.inventories = vec![
        Inventory {
            neighbor: 7,
            items: Vec::new(),
        },
        Inventory {
            neighbor: 1,
            items: vec![item(1, 3), item(2, 5), item(2, 6)],
        },
    ];
    fx
}

#[test]
fn manage_inventory_finds_the_first_token_of_a_kind_in_the_owners_inventory() {
    let mut fx = inventories();
    assert_eq!(sim_runs(&mut fx, 51, FIND, 0), Ok(true));
    assert_eq!(fx.sim().temps[1..3], [5, 1]);
    // GUID 0 is the stack object's (the lamp's).
    fx.sim_mut().temps = vec![0; 8].into();
    let mut stack_objects = FIND;
    stack_objects[4..].fill(0);
    assert_eq!(sim_runs(&mut fx, 51, stack_objects, LAMP as i16), Ok(true));
    assert_eq!(fx.sim().temps[1..3], [5, 1]);
    // A kind it does not hold, or a count of 0: false, nothing written.
    fx.sim_mut().temps = vec![0; 8].into();
    let mut other = FIND;
    other[1] = 3;
    assert_eq!(sim_runs(&mut fx, 51, other, 0), Ok(false));
    fx.world.neighbors.inventories[1].items[1].count = 0;
    assert_eq!(sim_runs(&mut fx, 51, FIND, 0), Ok(false));
    assert_eq!(fx.sim().temps, [0; 8]);
}

/// Operation 4 for token kind 2: after the place in temp 3, the count
/// into temp 1 and the place into temp 2; flag 0x1 off, so any GUID.
const WALK: [u8; 8] = [4, 2, 0x20, 0x13, 0x11, 0x11, 0, 0];

/// Runs operation 4 with temp 3 holding `after`: the branch, and temps 1
/// and 2.
fn walk(fx: &mut Fixture, operands: [u8; 8], after: i16) -> (bool, [i16; 2]) {
    fx.sim_mut().temps = vec![0; 8].into();
    fx.sim_mut().temps[3] = after;
    let found = sim_runs(fx, 51, operands, 0).unwrap_or_else(|f| panic!("{f}"));
    (found, [fx.sim().temps[1], fx.sim().temps[2]])
}

#[test]
fn manage_inventory_walks_the_tokens_of_a_kind_after_a_place() {
    let mut fx = inventories();
    // Tokens: kind 1 (3), kind 2 (5), kind 2 (6).
    assert_eq!(walk(&mut fx, WALK, -1), (true, [5, 1]));
    assert_eq!(walk(&mut fx, WALK, 1), (true, [6, 2]));
    // None after: count 0, place -1, false.
    assert_eq!(walk(&mut fx, WALK, 2), (false, [0, -1]));
    assert_eq!(walk(&mut fx, WALK, 40), (false, [0, -1]));
    // A place after 0x7fff wraps negative and finds nothing (0x41f746).
    assert_eq!(walk(&mut fx, WALK, 0x7fff), (false, [0, -1]));
    // Unlike operation 3, a count of 0 is found.
    fx.world.neighbors.inventories[1].items[2].count = 0;
    assert_eq!(walk(&mut fx, WALK, 1), (true, [0, 2]));
    // Without flag 0x1 the GUID is not compared; with it, it is.
    fx.world.neighbors.inventories[1].items[1].guid = 0x9999;
    assert_eq!(walk(&mut fx, WALK, -1), (true, [5, 1]));
    let mut guid = WALK;
    guid[2] |= 1;
    assert_eq!(walk(&mut fx, guid, -1), (true, [0, 2]));
    // A place past 0x7fff is cut to a word: at 32768 it is -32768, and at
    // 65535 it is -1, which is false with the count written.
    let far = |at: usize| {
        let mut items = vec![
            Item {
                kind: 1,
                guid: LAMP_GUID,
                count: 1,
            };
            at
        ];
        items.push(Item {
            kind: 2,
            guid: LAMP_GUID,
            count: 7,
        });
        items
    };
    let mut wide = inventories();
    wide.world.neighbors.inventories[1].items = far(32768);
    assert_eq!(walk(&mut wide, WALK, -1), (true, [7, -32768]));
    wide.world.neighbors.inventories[1].items = far(65535);
    assert_eq!(walk(&mut wide, WALK, -1), (false, [7, -1]));
    // Operation 3 cuts it the same way.
    wide.sim_mut().temps = vec![0; 8].into();
    assert_eq!(sim_runs(&mut wide, 51, FIND, 0), Ok(true));
    assert_eq!(wide.sim().temps[1..3], [7, -1]);
    // The place is written after the count when both name one temp.
    let mut same = WALK;
    same[3] = 0x0b;
    fx.sim_mut().temps = vec![0; 8].into();
    fx.sim_mut().temps[3] = -1;
    assert_eq!(sim_runs(&mut fx, 51, same, 0), Ok(true));
    assert_eq!(fx.sim().temps[1], 1);
}

/// Operation 0 for token kind 2 of the lamp's type: one token, or with
/// flag 0x2 the count in temp `(flags >> 2) & 3`.
const ADD: [u8; 8] = [0, 2, 0, 0, 0x11, 0x11, 0, 0];

/// The owner's tokens: (kind, count) of each.
fn tokens(fx: &Fixture) -> Vec<(i32, i16)> {
    fx.world.neighbors.inventories[1]
        .items
        .iter()
        .map(|i| (i.kind, i.count as i16))
        .collect()
}

#[test]
fn manage_inventory_adds_tokens_to_the_first_of_a_kind_or_at_the_end() {
    let mut fx = inventories();
    // 0x41f38d: the first token of kind 2 (count 5) takes one more.
    assert_eq!(sim_runs(&mut fx, 51, ADD, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 6), (2, 6)]);
    // Flag 0x2: the count is in temp 3 ((0x0e >> 2) & 3).
    let mut from_temp = ADD;
    from_temp[2] = 0x0e;
    fx.sim_mut().temps[3] = 10;
    assert_eq!(sim_runs(&mut fx, 51, from_temp, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 16), (2, 6)]);
    // A count of 0 adds nothing and is true.
    fx.sim_mut().temps[3] = 0;
    assert_eq!(sim_runs(&mut fx, 51, from_temp, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 16), (2, 6)]);
    // 0x41f3f6: a sum of 0x7fff or more is 0x7fff.
    fx.sim_mut().temps[3] = 0x7ff0;
    assert_eq!(sim_runs(&mut fx, 51, from_temp, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 0x7fff), (2, 6)]);
    // The counts are signed words: a negative count takes some away.
    fx.sim_mut().temps[3] = -7;
    assert_eq!(sim_runs(&mut fx, 51, from_temp, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 0x7ff8), (2, 6)]);
    // A kind it does not hold: a token of that kind, GUID and count is
    // added at the end (0x41f7c8). The GUID must match too.
    let mut other = ADD;
    other[1] = 3;
    assert_eq!(sim_runs(&mut fx, 51, other, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 0x7ff8), (2, 6), (3, 1)]);
    let mut guid = ADD;
    guid[4] = 0x22;
    assert_eq!(sim_runs(&mut fx, 51, guid, 0), Ok(true));
    let last = fx.world.neighbors.inventories[1].items.last().unwrap();
    assert_eq!((last.kind, last.guid, last.count), (2, 0x1122, 1));
}

#[test]
fn manage_inventory_adds_no_token_to_a_full_inventory() {
    // 0x41f3cb: with 0x7fff tokens and none of the kind, the branch is
    // false and nothing is added; one of the kind still takes the count.
    let mut fx = inventories();
    fx.world.neighbors.inventories[1].items = vec![
        Item {
            kind: 1,
            guid: LAMP_GUID,
            count: 1,
        };
        0x7fff
    ];
    let mut other = ADD;
    other[1] = 3;
    assert_eq!(sim_runs(&mut fx, 51, other, 0), Ok(false));
    assert_eq!(fx.world.neighbors.inventories[1].items.len(), 0x7fff);
    let mut ones = ADD;
    ones[1] = 1;
    assert_eq!(sim_runs(&mut fx, 51, ones, 0), Ok(true));
    assert_eq!(fx.world.neighbors.inventories[1].items[0].count, 2);
}

#[test]
fn manage_inventory_makes_an_inventory_for_an_owner_without_one() {
    let mut fx = inventories();
    fx.world.neighbors.inventories.remove(1);
    assert_eq!(sim_runs(&mut fx, 51, FIND, 0), Ok(false));
    let inventories = &fx.world.neighbors.inventories;
    assert_eq!(inventories.len(), 2);
    assert_eq!(
        (inventories[1].neighbor, inventories[1].items.len()),
        (1, 0)
    );
}

#[test]
fn manage_inventory_needs_a_person_and_fails_loudly_elsewhere() {
    let mut fx = inventories();
    // The lamp is no person, unless flag 0x2000 names one in temp 4.
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(51, RETURN_TRUE, RETURN_FALSE, FIND)]),
    );
    assert_eq!(code(fx.run_with(LAMP, 4096, 0, &[], BUDGET)), Some(0x1c));
    let mut through_temp = FIND;
    through_temp[3] |= 0x20;
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(51, RETURN_TRUE, RETURN_FALSE, through_temp)]),
    );
    fx.lamp_mut().temps[4] = SIM as i16;
    assert_eq!(fx.run_with(LAMP, 4096, 0, &[], BUDGET), Ok(true));
    assert_eq!(fx.lamp().temps[1..3], [5, 1]);
    // Operations 5 and 6 fail loudly when temp 0 names no neighbor record.
    for (op, addr) in [(5, "0x45544b"), (6, "0x4553fc")] {
        let mut ops = FIND;
        ops[0] = op;
        fx.sim_mut().temps[0] = 2; // empty slot
        assert!(
            matches!(trap(sim_runs(&mut fx, 51, ops, 0)), sims_vm::TrapKind::Unsupported(m) if m.contains(addr))
        );
    }
    // Operand GUID 0 resolves the stack object's GUID (0x455397) after
    // getting or creating the owner's inventory (0x455386), before
    // dispatch, even for operations 2, 5, 6 and 7+.
    fx.sim_mut().temps[0] = 1; // valid slot so ops 5 and 6 cannot trap there
    for op in [0, 1, 2, 3, 4, 5, 6, 7] {
        fx.world.neighbors.inventories.retain(|i| i.neighbor != 1);
        let no_guid = [op, 2, 0, 0, 0, 0, 0, 0];
        assert!(
            matches!(
                trap(sim_runs(&mut fx, 51, no_guid, 0)),
                sims_vm::TrapKind::Unsupported(m) if m.contains("no stack object")
            ),
            "op {op}"
        );
        assert!(
            fx.world
                .neighbors
                .inventories
                .iter()
                .any(|i| i.neighbor == 1),
            "op {op} should create the owner's empty inventory before reading stack object"
        );
    }
    // A person type with no record.
    fx.world.neighbors.slots[0] = None;
    assert!(matches!(
        trap(sim_runs(&mut fx, 51, FIND, 0)),
        sims_vm::TrapKind::Unsupported(_)
    ));
}

#[test]
fn manage_inventory_op_1_decrements_by_one_and_erases_at_zero_or_minus_one() {
    // 0x45569d → 0x41f427: default count 1 subtracts 1 from the first
    // matching (kind, guid).
    let mut fx = inventories();
    let remove = [1, 2, 0, 0, 0x11, 0x11, 0, 0];
    assert_eq!(sim_runs(&mut fx, 51, remove, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 4), (2, 6)]);

    // Flag 0x2 reads count from temp 3 ((0x0e >> 2) & 3). Even a count of
    // 3 only subtracts 1 in the original (0x41f447 pushes 1 into 0x41f471).
    let mut from_temp = remove;
    from_temp[2] = 0x0e;
    fx.sim_mut().temps[3] = 3;
    assert_eq!(sim_runs(&mut fx, 51, from_temp, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 3), (2, 6)]);

    // Any negative count other than -1 also subtracts 1 without erasing
    // while the remaining count stays positive (a token whose signed
    // count is 1 or less is still erased).
    fx.sim_mut().temps[3] = -2;
    assert_eq!(sim_runs(&mut fx, 51, from_temp, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 2), (2, 6)]);

    // Count 0 returns true without searching or modifying anything, even
    // for a kind that is not in the inventory.
    let mut missing_kind = from_temp;
    missing_kind[1] = 9;
    fx.sim_mut().temps[3] = 0;
    assert_eq!(sim_runs(&mut fx, 51, missing_kind, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 2), (2, 6)]);
    // With nonzero count, a missing kind or GUID returns false.
    fx.sim_mut().temps[3] = 1;
    assert_eq!(sim_runs(&mut fx, 51, missing_kind, 0), Ok(false));

    // Count -1 erases the first matching token even when its count > 1.
    fx.sim_mut().temps[3] = -1;
    assert_eq!(sim_runs(&mut fx, 51, from_temp, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 6)]);

    // Reaching 0 erases the token; a token whose signed count is <= 1
    // (including 0 or negative) is clamped to 0 and erased.
    fx.world.neighbors.inventories[1].items[0].count = 1;
    let mut kind1 = remove;
    kind1[1] = 1;
    assert_eq!(sim_runs(&mut fx, 51, kind1, 0), Ok(true));
    assert_eq!(tokens(&fx), [(2, 6)]);

    fx.world.neighbors.inventories[1].items[0].count = (-3i16) as u16;
    assert_eq!(sim_runs(&mut fx, 51, remove, 0), Ok(true));
    assert!(tokens(&fx).is_empty());
}

#[test]
fn manage_inventory_op_2_removes_by_index() {
    // 0x45560c → 0x41f56b: index in temp (flags >> 8) & 3 (temp 2 here),
    // count in temp (flags >> 2) & 3 (temp 3 here) when flag 0x2 is set.
    let mut fx = inventories();
    let by_index = [2, 0, 0x0e, 0x02, 0x11, 0x11, 0, 0];

    // Count 0 returns true without checking the index (even out of range).
    fx.sim_mut().temps[2] = -1;
    fx.sim_mut().temps[3] = 0;
    assert_eq!(sim_runs(&mut fx, 51, by_index, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 5), (2, 6)]);

    // Negative or past-the-end index returns false with nonzero count.
    fx.sim_mut().temps[3] = 1;
    assert_eq!(sim_runs(&mut fx, 51, by_index, 0), Ok(false));
    fx.sim_mut().temps[2] = 3;
    assert_eq!(sim_runs(&mut fx, 51, by_index, 0), Ok(false));

    // Positive count subtracts that count from the indexed token.
    fx.sim_mut().temps[2] = 1;
    fx.sim_mut().temps[3] = 3;
    assert_eq!(sim_runs(&mut fx, 51, by_index, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 2), (2, 6)]);

    // Subtracting to 0 or below erases the token.
    fx.sim_mut().temps[2] = 1;
    fx.sim_mut().temps[3] = 2;
    assert_eq!(sim_runs(&mut fx, 51, by_index, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3), (2, 6)]);

    // Any negative count (not just -1) erases the indexed token.
    fx.sim_mut().temps[2] = 1;
    fx.sim_mut().temps[3] = -5;
    assert_eq!(sim_runs(&mut fx, 51, by_index, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 3)]);

    // Without flag 0x2, default count is 1.
    let default_one = [2, 0, 0, 0x02, 0x11, 0x11, 0, 0];
    fx.sim_mut().temps[2] = 0;
    assert_eq!(sim_runs(&mut fx, 51, default_one, 0), Ok(true));
    assert_eq!(tokens(&fx), [(1, 2)]);
}

#[test]
fn manage_inventory_ops_5_and_6_replace_kind_1_or_3_with_temp_0_neighbor_guid() {
    let mut fx = inventories();
    fx.world.neighbors.inventories[1].items.push(Item {
        kind: 1,
        guid: 0xdead,
        count: 9,
    });
    fx.world.neighbors.inventories[1].items.push(Item {
        kind: 3,
        guid: 0xbeef,
        count: 4,
    });

    // Op 5 (0x455437): clears all kind 1 tokens and adds (1, slot3.guid, 1).
    // Slot 3 holds LAMP_GUID (record ID 7).
    fx.sim_mut().temps[0] = 3;
    let op5 = [5, 0, 0, 0, 0x11, 0x11, 0, 0];
    assert_eq!(sim_runs(&mut fx, 51, op5, 0), Ok(true));
    let items: Vec<_> = fx.world.neighbors.inventories[1]
        .items
        .iter()
        .map(|i| (i.kind, i.guid, i.count))
        .collect();
    assert_eq!(
        items,
        [
            (2, LAMP_GUID, 5),
            (2, LAMP_GUID, 6),
            (3, 0xbeef, 4),
            (1, LAMP_GUID, 1),
        ]
    );

    // Op 6 (0x4553e8): clears all kind 3 tokens and adds (3, slot1.guid, 1).
    // Run from the lamp with OWNER_IN_TEMP_4 (0x2000) to confirm temp 0
    // is read from the caller (the lamp), not the owner (the Sim).
    let op6 = [6, 0, 0, 0x20, 0x11, 0x11, 0, 0];
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(51, RETURN_TRUE, RETURN_FALSE, op6)]),
    );
    fx.lamp_mut().temps[0] = 1; // slot 1 holds SIM_GUID
    fx.lamp_mut().temps[4] = SIM as i16;
    fx.sim_mut().temps[0] = 99; // invalid slot on owner: must not be read
    assert_eq!(fx.run_with(LAMP, 4096, 0, &[], BUDGET), Ok(true));
    let items: Vec<_> = fx.world.neighbors.inventories[1]
        .items
        .iter()
        .map(|i| (i.kind, i.guid, i.count))
        .collect();
    assert_eq!(
        items,
        [
            (2, LAMP_GUID, 5),
            (2, LAMP_GUID, 6),
            (1, LAMP_GUID, 1),
            (3, SIM_GUID, 1),
        ]
    );

    // Full inventory (0x7fff tokens of another kind): op 5/6 still return
    // true (0x455418 ignores 0x41f38d's false) without exceeding 0x7fff.
    fx.world.neighbors.inventories[1].items = vec![
        Item {
            kind: 2,
            guid: LAMP_GUID,
            count: 1,
        };
        0x7fff
    ];
    fx.sim_mut().temps[0] = 1;
    assert_eq!(sim_runs(&mut fx, 51, op5, 0), Ok(true));
    assert_eq!(fx.world.neighbors.inventories[1].items.len(), 0x7fff);
}

#[test]
fn manage_inventory_unknown_operations_return_true_after_setup() {
    // 0x4553e6 → 0x455418: operations 7 and above still create the owner's
    // inventory if missing and return true.
    let mut fx = inventories();
    fx.world.neighbors.inventories.remove(1);
    let op7 = [7, 2, 0, 0, 0x11, 0x11, 0, 0];
    assert_eq!(sim_runs(&mut fx, 51, op7, 0), Ok(true));
    assert_eq!(fx.world.neighbors.inventories.len(), 2);
    assert_eq!(fx.world.neighbors.inventories[1].neighbor, 1);
}
