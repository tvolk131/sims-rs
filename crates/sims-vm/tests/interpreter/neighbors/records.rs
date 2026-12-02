//! An expression's neighbor person data (scope 32) and neighbor fields
//! (scope 24), and Relationship between records.

use super::*;

#[test]
fn an_expression_reads_the_person_data_of_the_stack_objects_record() {
    let mut fx = Fixture::new();
    // The lamp's tree has the Sim (2) as stack object: it names the
    // record in slot 2, whatever that record's own ID.
    fx.world.neighbors.slots = vec![None, Some(record(40, SIM_GUID))];
    assert_eq!(
        fx.expression(32, 5, op::EQUAL, scope::LITERAL, 1005),
        Ok(true)
    );
    assert_eq!(
        code(fx.expression(32, 256, op::EQUAL, scope::LITERAL, 0)),
        Some(0x21)
    );
    assert_eq!(
        code(fx.expression(32, -1, op::EQUAL, scope::LITERAL, 0)),
        Some(0x21)
    );
    fx.world.neighbors.slots.truncate(1);
    assert_eq!(
        code(fx.expression(32, 5, op::EQUAL, scope::LITERAL, 0)),
        Some(0x37)
    );
}

/// Gives record `from` a row for record `to` whose first value is
/// `value`.
fn like(fx: &mut Fixture, from: i16, to: i16, value: i32) {
    let target = i32::from(fx.world.neighbors.get(to).unwrap().id);
    let record = fx.world.neighbors.get_mut(from).unwrap();
    record.relationships.retain(|r| r.target != target);
    record.relationships.push(Row {
        target,
        values: vec![value, -100],
    });
}

pub(super) const ANNE: u32 = 0xa;
const BOB: u32 = 0xb;

/// The family of Anne (record 1) and Bob (record 2, which the lamp's
/// stack object, the Sim, names), with their friends. The friendship
/// threshold is the default, 25.
///
/// - 3 likes Anne and Anne likes 3 (25 and 30): a friend.
/// - 4 is the same but in no family (word 61 is 0): not counted.
/// - 5 is the same but its word 65 is 2: not counted.
/// - 6 and Anne like each other 30 and 24, but 6 and Bob 26 and 40: a
///   friend, through Bob.
/// - 7 is friends with both: counted once.
/// - 8 is a second record of Anne's type, friends with Bob: a member's
///   type, not counted.
/// - 9 has a row for Anne with no values, and Anne one for 9: not
///   counted.
/// - 10 likes Anne 90 and Anne likes 10 only 24; 11 likes Bob 24 and Bob
///   likes 11 90; 12 likes Anne 90 and Anne has no row for 12: none is
///   counted.
fn friends() -> Fixture {
    let mut fx = Fixture::new();
    let mut slots = vec![Some(member(1, ANNE, 5)), Some(member(2, BOB, 5))];
    slots.extend((3..=12).map(|id| Some(member(id, 0x100 + id as u32, 7))));
    fx.world.neighbors.slots = slots;
    let set = |fx: &mut Fixture, id: i16, word: usize, value: i16| {
        fx.world.neighbors.get_mut(id).unwrap().data[word] = value;
    };
    set(&mut fx, 4, FAMILY, 0);
    set(&mut fx, 5, KIND, 2);
    fx.world.neighbors.get_mut(8).unwrap().guid = ANNE;
    for (a, b, ab, ba) in [
        (3, 1, 25, 30),
        (4, 1, 90, 90),
        (5, 1, 90, 90),
        (6, 1, 30, 24),
        (6, 2, 26, 40),
        (7, 1, 50, 50),
        (7, 2, 50, 50),
        (8, 2, 90, 90),
        (10, 1, 90, 24),
        (11, 2, 24, 90),
    ] {
        like(&mut fx, a, b, ab);
        like(&mut fx, b, a, ba);
    }
    like(&mut fx, 12, 1, 90);
    fx.world
        .neighbors
        .get_mut(9)
        .unwrap()
        .relationships
        .push(Row {
            target: 1,
            values: Vec::new(),
        });
    like(&mut fx, 1, 9, 90);
    fx.world.families = vec![family(7, 0, &[0x107]), family(5, 12, &[ANNE, BOB])].into();
    fx
}

/// Field `index` of the record the lamp's stack object names, read into
/// the lamp's temp 0.
fn field(fx: &mut Fixture, index: i16) -> i16 {
    fx.expression(scope::TEMPS, 0, op::ASSIGN, 24, index)
        .unwrap_or_else(|f| panic!("{f}"));
    fx.lamp().temps[0]
}

#[test]
fn scope_24_field_9_counts_the_records_family_friends_and_keeps_the_count() {
    let mut fx = friends();
    assert_eq!(field(&mut fx, 9), 3);
    let goths = &fx.world.families[1];
    assert_eq!((goths.friends, goths.stale), (3, false));
    // The other family is left as it was.
    assert_eq!(
        (fx.world.families[0].friends, fx.world.families[0].stale),
        (0, true)
    );
    // A change the count reads that is not a relationship write leaves
    // the cached count: 3 leaves its family, and Anne's row for 3 drops.
    fx.world.neighbors.get_mut(3).unwrap().data[FAMILY] = 0;
    like(&mut fx, 1, 3, 0);
    assert_eq!(field(&mut fx, 9), 3);
    // A relationship write of one of the family's people puts it out of
    // date, and the next read counts again.
    fx.sim_mut().person.as_mut().unwrap().data[31] = 7;
    assert_eq!(
        sim_runs(&mut fx, 26, [0, 0, 6, 0, scope::LITERAL, 0, 50, 0], 2),
        Ok(true)
    );
    assert!(fx.world.families[1].stale);
    assert_eq!(field(&mut fx, 9), 2);
}

#[test]
fn scope_24_field_9_reads_the_friendship_threshold_truncated() {
    let mut fx = friends();
    let library = fx.program.libraries.get_mut(&GLOBAL).unwrap();
    library.tuning.insert(
        2,
        sims_formats::tuning::Constants {
            version: 1,
            entries: vec![sims_formats::tuning::Constant {
                name: "Friendship Threshold".into(),
                value: 25.9,
                comment: String::new(),
            }],
        },
    );
    assert_eq!(field(&mut fx, 9), 3, "25.9 is 25");
    let mut fx = friends();
    let library = fx.program.libraries.get_mut(&GLOBAL).unwrap();
    library.tuning.insert(
        2,
        sims_formats::tuning::Constants {
            version: 1,
            entries: vec![sims_formats::tuning::Constant {
                name: "friendship threshold".into(),
                value: 26.0,
                comment: String::new(),
            }],
        },
    );
    // 3 likes Anne only 25: 6 (through Bob) and 7 remain.
    assert_eq!(field(&mut fx, 9), 2);
}

#[test]
fn scope_24_field_9_reads_the_first_family_of_the_records_id() {
    // A family with no house is counted all the same (0x425cfa does not
    // read the house).
    let mut fx = friends();
    fx.world.families[1].house = 0;
    assert_eq!(field(&mut fx, 9), 3);
    assert!(!fx.world.families[1].stale);
    // The record's word 61 names no family.
    let mut fx = friends();
    fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 6;
    assert_eq!(field(&mut fx, 9), 0);
    // Word 61 is 0, even with a family 0.
    let mut fx = friends();
    fx.world.families.push(family(0, 3, &[]));
    fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 0;
    assert_eq!(field(&mut fx, 9), 0);
    assert!(fx.world.families[2].stale);
    // The first family of an ID is the one read, with or without a house.
    let mut fx = friends();
    fx.world.families.insert(0, family(5, 0, &[ANNE, BOB]));
    assert_eq!(field(&mut fx, 9), 3);
    assert!(!fx.world.families[0].stale);
    assert!(fx.world.families[2].stale);
}

#[test]
fn the_family_panel_caches_the_selected_familys_count_for_later_reads() {
    // The Goths (family 5) are the selected family on a residential lot.
    let mut fx = friends();
    let lot = fx.world.globals[10];
    fx.program.zoning.insert(lot, 1);
    fx.world.globals[9] = 5;
    let refresh = |fx: &mut Fixture| {
        Interpreter::new(&fx.program, &fx.catalog, fx.stream).refresh_family_panel(&mut fx.world)
    };
    refresh(&mut fx);
    assert_eq!(
        (fx.world.families[1].friends, fx.world.families[1].stale),
        (3, false)
    );
    // The other family is not counted.
    assert!(fx.world.families[0].stale);
    // A change the count reads that is not a relationship write (as a row
    // a relationship read makes) leaves the count the panel worked out.
    like(&mut fx, 1, 3, 0);
    assert_eq!(field(&mut fx, 9), 3);
    // A relationship write puts it out of date; the panel counts again,
    // and a later change is not seen.
    fx.world.families[1].stale = true;
    refresh(&mut fx);
    assert_eq!(
        (fx.world.families[1].friends, fx.world.families[1].stale),
        (2, false)
    );
    like(&mut fx, 1, 3, 90);
    assert_eq!(field(&mut fx, 9), 2);
    // An empty lot counts nothing.
    fx.world.globals[9] = 0;
    fx.world.families[1].stale = true;
    refresh(&mut fx);
    assert!(fx.world.families[1].stale);
}

#[test]
fn scope_24_reads_other_fields_of_the_record() {
    let mut fx = friends();
    // Word 58 of the record.
    assert_eq!(field(&mut fx, 2), 1058);
    assert_eq!(field(&mut fx, 3), 0);
    assert_eq!(field(&mut fx, 4), 0);
    // The house of the first family whose members include the record's
    // type, whatever its word 61 says.
    fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 7;
    assert_eq!(field(&mut fx, 6), 12);
    fx.world.families[0].members.push(BOB);
    fx.world.families[0].house = 40;
    assert_eq!(field(&mut fx, 6), 40);
    fx.world.families.iter_mut().for_each(|f| f.members.clear());
    assert_eq!(field(&mut fx, 6), 0);
    // A field above 9, compared unsigned.
    for index in [10, 300, -1] {
        assert_eq!(field(&mut fx, index), 0);
    }
    // The value has no word pointer: a write finds none (0x13).
    assert_eq!(
        code(fx.expression(24, 2, op::ASSIGN, scope::LITERAL, 1)),
        Some(0x13)
    );
    // Fields 7 (0x425c5e) and 8 (0x425cb4) read bits 0 and 1 of the neighbor's
    // family's flags (+0x138) when the family lives in a house (house != 0),
    // and return 0 when unhoused or missing. Writes fail with native error 0x13.
    fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 7;
    assert_eq!(field(&mut fx, 7), 0);
    assert_eq!(field(&mut fx, 8), 0);
    fx.world.family_flags.insert(7, 0x1);
    assert_eq!(field(&mut fx, 7), 1);
    assert_eq!(field(&mut fx, 8), 0);
    fx.world.family_flags.insert(7, 0x2);
    assert_eq!(field(&mut fx, 7), 0);
    assert_eq!(field(&mut fx, 8), 1);
    fx.world.family_flags.insert(7, 0x3);
    assert_eq!(field(&mut fx, 7), 1);
    assert_eq!(field(&mut fx, 8), 1);
    let saved_house = fx.world.families[0].house;
    fx.world.families[0].house = 0;
    assert_eq!(field(&mut fx, 7), 0);
    assert_eq!(field(&mut fx, 8), 0);
    fx.world.families[0].house = saved_house;
    for index in [7, 8] {
        assert_eq!(
            code(fx.expression(24, index, op::ASSIGN, scope::LITERAL, 0)),
            Some(0x13)
        );
    }
    // No record in the stack object's slot: every field is 0.
    fx.world.neighbors.slots.truncate(1);
    for index in [0, 1, 2, 5, 7, 8, 9] {
        assert_eq!(field(&mut fx, index), 0);
    }
}

#[test]
fn scope_24_field_5_counts_the_records_own_friends_of_a_character_type() {
    // 0x427148, for Bob (record 2): of his mutual friends at the
    // threshold 25 in a family (6, 7 and the second record of Anne's
    // type, 8; not 11), those whose type is registered from the
    // Characters folder.
    let mut fx = friends();
    fx.program.characters = [ANNE, 0x106, 0x107].into();
    fx.world.neighbors.get_mut(2).unwrap().stale = true;
    assert_eq!(field(&mut fx, 5), 3);
    // The count is kept, and the record stays out of date, so the next
    // read works it out again.
    let bob = fx.world.neighbors.get(2).unwrap();
    assert_eq!((bob.friends, bob.stale), (3, true));
    fx.program.characters.remove(&ANNE);
    assert_eq!(field(&mut fx, 5), 2);
    // An up-to-date record's kept count is read as it is.
    fx.world.neighbors.get_mut(2).unwrap().stale = false;
    fx.world.neighbors.get_mut(2).unwrap().friends = 41;
    assert_eq!(field(&mut fx, 5), 41);
    // The value has no word pointer either.
    assert_eq!(
        code(fx.expression(24, 5, op::ASSIGN, scope::LITERAL, 1)),
        Some(0x13)
    );
}

#[test]
fn scope_24_field_0_is_the_first_person_on_the_lot_of_the_records_type() {
    let mut fx = Fixture::new();
    fx.world.neighbors.slots = vec![None, Some(record(40, SIM_GUID))];
    // The first in the lot's list of people, not the lowest ID.
    fx.add_sim(9);
    fx.world.people = vec![9, SIM];
    assert_eq!(field(&mut fx, 0), 9);
    // No person on the lot has the record's type.
    fx.world.neighbors.slots[1].as_mut().unwrap().guid = LAMP_GUID;
    assert_eq!(field(&mut fx, 0), 0);
    // A type with two definitions: which the record is linked to is not
    // kept.
    let again = fx.catalog.objects[0].clone();
    fx.catalog.objects.push(again);
    let fault = fx
        .expression(scope::TEMPS, 0, op::ASSIGN, 24, 0)
        .unwrap_err();
    let sims_vm::TrapKind::Unsupported(text) = fault.trap.kind() else {
        panic!("{fault}");
    };
    assert!(text.contains("0x425baa"), "{text}");
}

#[test]
fn scope_24_field_1_is_whether_the_selected_family_has_the_records_type() {
    let mut fx = Fixture::new();
    fx.world.neighbors.slots = vec![None, Some(record(40, SIM_GUID))];
    fx.world.families = vec![family(5, 1, &[LAMP_GUID, SIM_GUID]), family(6, 2, &[])].into();
    // The selected family is the one whose ID global 9 holds.
    fx.world.globals[9] = 5;
    assert_eq!(field(&mut fx, 1), 1);
    fx.world.globals[9] = 6;
    assert_eq!(field(&mut fx, 1), 0);
    // Global 9 at 0 names the family numbered 0 (0x428041), which a solo
    // traveler leads; with no family 0 kept, the family is not known.
    fx.world.globals[9] = 0;
    let fault = fx
        .expression(scope::TEMPS, 0, op::ASSIGN, 24, 1)
        .unwrap_err();
    let sims_vm::TrapKind::Unsupported(text) = fault.trap.kind() else {
        panic!("{fault}");
    };
    assert!(text.contains("global 9 at 0"), "{text}");
    fx.world.families.push(family(0, 0, &[SIM_GUID]));
    assert_eq!(field(&mut fx, 1), 1);
    fx.world.families.last_mut().unwrap().members = vec![LAMP_GUID];
    assert_eq!(field(&mut fx, 1), 0);
    fx.world.families.pop();
    // Global 9 naming no family.
    fx.world.globals[9] = 7;
    assert!(matches!(
        fx.expression(scope::TEMPS, 0, op::ASSIGN, 24, 1)
            .unwrap_err()
            .trap
            .kind(),
        sims_vm::TrapKind::Invalid(_)
    ));
    // A record of a type with no definition.
    fx.world.globals[9] = 5;
    fx.world.neighbors.slots[1].as_mut().unwrap().guid = 0x9999;
    let fault = fx
        .expression(scope::TEMPS, 0, op::ASSIGN, 24, 1)
        .unwrap_err();
    let sims_vm::TrapKind::Unsupported(text) = fault.trap.kind() else {
        panic!("{fault}");
    };
    assert!(text.contains("0x425be2"), "{text}");
}

fn row(fx: &Fixture, id: i16, target: i32) -> Option<Vec<i32>> {
    let record = fx.world.neighbors.get(id).unwrap();
    record.row(target).map(|r| r.values.clone())
}

#[test]
fn relationship_between_records_keys_the_row_by_the_targets_own_id() {
    let mut fx = neighbors();
    // Write column 1, from me (neighbor 1) to the stack object (neighbor
    // 3): record 1 keeps the row, under record 3's own ID, 7.
    assert_eq!(
        sim_runs(&mut fx, 26, [1, 0, 6, 0, scope::LITERAL, 0, 9, 0], 3),
        Ok(true)
    );
    assert_eq!(row(&fx, 1, 7), Some(vec![0, 9]));
    assert_eq!(row(&fx, 1, 3), None);
    // The write marked both records, each record's family and the
    // registry byte.
    assert!(fx.world.neighbors.get(1).unwrap().stale);
    assert!(fx.world.neighbors.get(3).unwrap().stale);
    assert!(fx.world.neighbors.relationships_changed);
    let marked: Vec<(i32, bool)> = fx.world.families.iter().map(|f| (f.id, f.stale)).collect();
    assert_eq!(
        marked,
        [
            (1000, false),
            (1001, true),
            (1002, false),
            (1001, false),
            (1006, true)
        ]
    );
    // The other way round: record 3 keeps it, under my record's ID.
    assert_eq!(
        sim_runs(&mut fx, 26, [0, 1, 6, 0, scope::LITERAL, 0, 4, 0], 3),
        Ok(true)
    );
    assert_eq!(row(&fx, 3, 1), Some(vec![4]));
    // Read back into temp 2.
    assert_eq!(
        sim_runs(&mut fx, 26, [0, 1, 2, 0, scope::TEMPS, 0, 2, 0], 3),
        Ok(true)
    );
    assert_eq!(fx.sim().temps[2], 4);
}

#[test]
fn relationship_between_records_from_a_local() {
    let mut fx = neighbors();
    // Direction 2: from the stack object (neighbor 3) to the neighbor
    // local 0 names (1).
    fx.add(
        SIM_FILE,
        4096,
        tree(vec![
            assign(scope::LOCALS, 0, scope::LITERAL, 1, 1),
            ins(
                26,
                RETURN_TRUE,
                RETURN_FALSE,
                [2, 2, 6, 0, scope::LITERAL, 0, 3, 0],
            ),
        ]),
    );
    assert_eq!(fx.run_with(SIM, 4096, 3, &[], BUDGET), Ok(true));
    assert_eq!(row(&fx, 3, 1), Some(vec![0, 0, 3]));
}

#[test]
fn relationship_between_records_with_flag_1_and_missing_records() {
    let mut fx = neighbors();
    // Reading a missing number with flag 1 is false and makes nothing.
    assert_eq!(
        sim_runs(&mut fx, 26, [5, 0, 3, 0, scope::TEMPS, 0, 2, 0], 3),
        Ok(false)
    );
    assert_eq!(row(&fx, 1, 7), None);
    assert!(!fx.world.neighbors.relationships_changed);
    // A write with flag 1 marks the records before it finds the number
    // missing.
    assert_eq!(
        sim_runs(&mut fx, 26, [5, 0, 7, 0, scope::LITERAL, 0, 1, 0], 3),
        Ok(false)
    );
    assert_eq!(row(&fx, 1, 7), None);
    assert!(fx.world.neighbors.get(3).unwrap().stale);
    assert!(fx.world.neighbors.relationships_changed);
    // The stack object names an empty slot.
    assert_eq!(
        code(sim_runs(
            &mut fx,
            26,
            [0, 0, 2, 0, scope::TEMPS, 0, 2, 0],
            2
        )),
        Some(0x15)
    );
    // So does my neighbor ID.
    fx.sim_mut().person.as_mut().unwrap().data[31] = 9;
    assert_eq!(
        code(sim_runs(
            &mut fx,
            26,
            [0, 0, 2, 0, scope::TEMPS, 0, 2, 0],
            3
        )),
        Some(0x15)
    );
}
