//! Generic calls 21, 19 and 3: restoring a person from its tokens, finding its
//! companion, and the travel picture.

use super::*;

/// Runs Generic Sims Call routine 21 as the Sim, with temp 0 naming
/// `person`.
fn restore(fx: &mut Fixture, person: i16) -> Result<bool, sims_vm::Fault> {
    fx.sim_mut().temps[0] = person;
    sim_runs(fx, 1, [21, 0, 0, 0, 0, 0, 0, 0], 0)
}

/// A token of `kind` with `guid` and `count`.
pub(super) fn token(kind: i32, guid: u32, count: i16) -> Item {
    Item {
        kind,
        guid,
        count: count as u16,
    }
}

#[test]
fn generic_call_21_restores_motives_and_words_from_kind_2_tokens_and_erases_them() {
    let mut fx = neighbors();
    fx.world.neighbors.inventories = vec![Inventory {
        neighbor: 1,
        items: vec![
            token(1, 0, 40),
            token(2, 0, 11),
            token(2, 1, 12),
            token(3, 2, 99),
            token(2, 2, 13),
            token(2, 3, -14),
            token(2, 4, 15),
            token(2, 5, 16),
            token(2, 6, 17),
            token(2, 9, 21),
            token(2, 10, 22),
            token(2, 11, 23),
            token(2, 12, 24),
        ],
    }];
    assert_eq!(restore(&mut fx, SIM as i16), Ok(true));
    let sim = fx.sim().person.as_ref().unwrap();
    // GUIDs 0 to 6 name motives 9, 6, 5, 15, 7, 8 and 14 (0x45d133); the
    // count is signed.
    for (motive, value) in [
        (9, 11.0),
        (6, 12.0),
        (5, 13.0),
        (15, -14.0),
        (7, 15.0),
        (8, 16.0),
        (14, 17.0),
    ] {
        assert_eq!(sim.motives[motive], value, "motive {motive}");
    }
    // GUIDs 9 to 12 name words 8, 80, 82 and 81 (+0x59c, +0x62c, +0x630,
    // +0x62e).
    assert_eq!(
        [sim.data[8], sim.data[80], sim.data[82], sim.data[81]],
        [21, 22, 23, 24]
    );
    // Every kind 2 token is gone; the others stay, in order.
    assert_eq!(
        fx.world.neighbors.inventories[0].items,
        [token(1, 0, 40), token(3, 2, 99)]
    );
}

#[test]
fn generic_call_21_leaves_a_token_that_names_nothing_and_stops_there() {
    let mut fx = neighbors();
    fx.world.neighbors.inventories = vec![Inventory {
        neighbor: 1,
        items: vec![token(2, 0, 30), token(2, 7, 5), token(2, 1, 31)],
    }];
    let before = fx.sim().person.as_ref().unwrap().motives[6];
    assert_eq!(restore(&mut fx, SIM as i16), Ok(true));
    // The first token is restored and erased. Each later pass finds the
    // GUID 7 token first and leaves it, so the third is never reached.
    let sim = fx.sim().person.as_ref().unwrap();
    assert_eq!(sim.motives[9], 30.0);
    assert_eq!(sim.motives[6], before);
    assert_eq!(
        fx.world.neighbors.inventories[0].items,
        [token(2, 7, 5), token(2, 1, 31)]
    );
    // GUIDs 8 and above 12 name nothing either.
    for guid in [8, 13, 0x8000_0000] {
        let mut fx = neighbors();
        let items = vec![token(2, guid, 5)];
        fx.world.neighbors.inventories = vec![Inventory {
            neighbor: 1,
            items: items.clone(),
        }];
        let motives = fx.sim().person.as_ref().unwrap().motives;
        assert_eq!(restore(&mut fx, SIM as i16), Ok(true), "{guid}");
        assert_eq!(fx.world.neighbors.inventories[0].items, items, "{guid}");
        assert_eq!(fx.sim().person.as_ref().unwrap().motives, motives, "{guid}");
    }
}

#[test]
fn generic_call_21_adds_an_empty_inventory_for_a_person_without_one() {
    let mut fx = neighbors();
    fx.world.neighbors.inventories = vec![Inventory {
        neighbor: 7,
        items: vec![token(2, 0, 50)],
    }];
    let motives = fx.sim().person.as_ref().unwrap().motives;
    assert_eq!(restore(&mut fx, SIM as i16), Ok(true));
    assert_eq!(fx.sim().person.as_ref().unwrap().motives, motives);
    // Neighbor 7's tokens are not the Sim's (neighbor 1's).
    assert_eq!(
        fx.world.neighbors.inventories,
        [
            Inventory {
                neighbor: 7,
                items: vec![token(2, 0, 50)],
            },
            Inventory {
                neighbor: 1,
                items: Vec::new(),
            },
        ]
    );
}

#[test]
fn generic_call_21_needs_temp_0_to_name_a_person() {
    // No object, an object that is not a person (the lamp), and IDs of 0
    // or below: native error 0x1c.
    for person in [0, -1, LAMP as i16, 99] {
        let mut fx = neighbors();
        assert_eq!(code(restore(&mut fx, person)), Some(0x1c), "{person}");
    }
}

#[test]
fn generic_call_3_takes_the_true_branch_and_changes_nothing() {
    // Taking down the interface's travel picture is presentation.
    let mut fx = neighbors();
    let mut expected = fx.world.clone();
    assert_eq!(sim_runs(&mut fx, 1, [3, 0, 0, 0, 0, 0, 0, 0], 0), Ok(true));
    expected.objects.get_mut(&SIM).unwrap().last_result = true;
    assert_eq!(fx.world.neighbors, expected.neighbors);
    assert_eq!(fx.world.globals, expected.globals);
    let (now, before) = (
        fx.sim().person.as_ref().unwrap(),
        expected.objects[&SIM].person.as_ref().unwrap(),
    );
    assert_eq!(now.data, before.data);
    assert_eq!(now.motives, before.motives);
}

#[test]
fn generic_call_21_reads_a_token_past_0x7fff_through_its_place_cut_to_a_word() {
    // `at` tokens of kind 1 (the one at 5 with GUID 1 and count 44),
    // then one of kind 2 with GUID 2 and count 9.
    let run = |at: usize| {
        let mut fx = neighbors();
        let mut items = vec![token(1, 0, 3); at];
        items[5] = token(1, 1, 44);
        items.push(token(2, 2, 9));
        fx.world.neighbors.inventories = vec![Inventory { neighbor: 1, items }];
        fx.sim_mut().person.as_mut().unwrap().motives = [50.0; 16];
        assert_eq!(restore(&mut fx, SIM as i16), Ok(true), "{at}");
        let items = &fx.world.neighbors.inventories[0].items;
        let motives = fx.sim().person.as_ref().unwrap().motives;
        (items.len(), items[5].clone(), motives)
    };
    // Place -32768: nothing is read, so GUID 0 and count 1 restore motive
    // 9, and nothing is erased.
    let (len, fifth, motives) = run(0x8000);
    assert_eq!((len, fifth), (0x8001, token(1, 1, 44)));
    assert_eq!((motives[9], motives[5]), (1.0, 50.0));
    // Place -1: not found.
    let (len, _, motives) = run(0xffff);
    assert_eq!((len, motives), (0x10000, [50.0; 16]));
    // Place 5 (index 65541): the kind 1 token there is read (GUID 1,
    // motive 6) and erased.
    let (len, fifth, motives) = run(0x10005);
    assert_eq!((len, fifth), (0x10005, token(1, 0, 3)));
    assert_eq!((motives[6], motives[5]), (44.0, 50.0));
}

/// Runs Generic Sims Call 19 on the Sim with `person` in its temp 0, and
/// gives the Sim's temp 0 after.
fn companion(fx: &mut Fixture, person: i16) -> Result<i16, sims_vm::Fault> {
    fx.sim_mut().temps[0] = person;
    assert!(sim_runs(fx, 1, [19, 0, 0, 0, 0, 0, 0, 0], 0)?);
    Ok(fx.sim().temps[0])
}

#[test]
fn generic_call_19_finds_the_companion_on_the_lot_and_takes_one_from_its_token() {
    // The first kind 1 token names the Sim's own type, which is on the
    // lot: temp 0 takes the Sim's ID, and the token's count drops by one.
    let mut fx = neighbors();
    fx.world.neighbors.inventories = vec![Inventory {
        neighbor: 1,
        items: vec![
            token(2, 0, 5),
            token(1, SIM_GUID, 2),
            token(1, LAMP_GUID, 1),
        ],
    }];
    assert_eq!(companion(&mut fx, SIM as i16), Ok(SIM as i16));
    assert_eq!(
        fx.world.neighbors.inventories[0].items,
        [
            token(2, 0, 5),
            token(1, SIM_GUID, 1),
            token(1, LAMP_GUID, 1)
        ]
    );
    // Again: the count runs out and the token is erased.
    assert_eq!(companion(&mut fx, SIM as i16), Ok(SIM as i16));
    assert_eq!(
        fx.world.neighbors.inventories[0].items,
        [token(2, 0, 5), token(1, LAMP_GUID, 1)]
    );
}

#[test]
fn generic_call_19_with_no_kind_1_token_sets_temp_0_to_minus_1() {
    // No inventory: an empty one is added, and temp 0 is -1.
    let mut fx = neighbors();
    fx.world.neighbors.inventories = vec![Inventory {
        neighbor: 7,
        items: vec![token(1, SIM_GUID, 1)],
    }];
    assert_eq!(companion(&mut fx, SIM as i16), Ok(-1));
    assert_eq!(
        fx.world.neighbors.inventories,
        [
            Inventory {
                neighbor: 7,
                items: vec![token(1, SIM_GUID, 1)],
            },
            Inventory {
                neighbor: 1,
                items: Vec::new(),
            },
        ]
    );
    // Tokens of other kinds are left alone.
    let mut fx = neighbors();
    let items = vec![token(2, SIM_GUID, 1), token(3, SIM_GUID, 1)];
    fx.world.neighbors.inventories = vec![Inventory {
        neighbor: 1,
        items: items.clone(),
    }];
    assert_eq!(companion(&mut fx, SIM as i16), Ok(-1));
    assert_eq!(fx.world.neighbors.inventories[0].items, items);
}

#[test]
fn generic_call_19_takes_the_token_even_when_its_type_is_no_person() {
    // A GUID missing from the table of person types (0x4e9753 gives -1),
    // whether no type at all or the lamp's: nothing is made, temp 0 is
    // -1, and the token is still taken.
    for guid in [0xDEAD_BEEF, LAMP_GUID] {
        let mut fx = neighbors();
        fx.world.neighbors.inventories = vec![Inventory {
            neighbor: 1,
            items: vec![token(1, guid, 1), token(1, SIM_GUID, 1)],
        }];
        let objects: Vec<u16> = fx.world.objects.keys().copied().collect();
        assert_eq!(companion(&mut fx, SIM as i16), Ok(-1), "{guid:08x}");
        assert_eq!(
            fx.world.neighbors.inventories[0].items,
            [token(1, SIM_GUID, 1)]
        );
        assert_eq!(
            fx.world.objects.keys().copied().collect::<Vec<_>>(),
            objects
        );
    }
}

#[test]
fn generic_call_19_makes_the_companion_when_none_is_on_the_lot() {
    // The widget is a person type with nobody of it on the lot: the
    // factory makes one (0x4e9719), off the lot, and temp 0 takes its ID.
    let (mut fx, _, _) = crate::create_person::visitors();
    fx.sim_mut().person.as_mut().unwrap().data[31] = 5;
    fx.sim_mut().temps = vec![0; 8].into();
    fx.world.neighbors.inventories = vec![Inventory {
        neighbor: 5,
        items: vec![token(1, crate::factory::WIDGET, 1)],
    }];
    assert!(
        !fx.world
            .people
            .iter()
            .any(|id| fx.world.objects[id].guid == crate::factory::WIDGET)
    );
    let made = companion(&mut fx, SIM as i16).expect("routine 19 runs");
    let made = u16::try_from(made).expect("a companion was made");
    assert_eq!(fx.world.objects[&made].guid, crate::factory::WIDGET);
    assert!(fx.world.objects[&made].person.is_some());
    assert!(fx.world.people.contains(&made));
    assert_eq!(fx.world.neighbors.inventories[0].items, []);
}

#[test]
fn generic_call_19_needs_temp_0_to_name_a_person() {
    for person in [0, -1, LAMP as i16, 99] {
        let mut fx = neighbors();
        fx.sim_mut().temps[0] = person;
        let result = sim_runs(&mut fx, 1, [19, 0, 0, 0, 0, 0, 0, 0], 0);
        assert_eq!(code(result), Some(0x1c), "{person}");
    }
}

#[test]
fn generic_call_19_reads_a_token_past_0x7fff_through_its_place_cut_to_a_word() {
    // `at` tokens of kind 3 (the one at 5 names the Sim's type, count 2),
    // then one of kind 1 naming the Sim's type, count 1.
    let run = |at: usize| {
        let mut fx = neighbors();
        let mut items = vec![token(3, 0, 1); at];
        items[5] = token(3, SIM_GUID, 2);
        items.push(token(1, SIM_GUID, 1));
        fx.world.neighbors.inventories = vec![Inventory { neighbor: 1, items }];
        let found = companion(&mut fx, SIM as i16).expect("routine 19 runs");
        let items = &fx.world.neighbors.inventories[0].items;
        (found, items.len(), items[5].clone())
    };
    // Place -32768 or -1: as if none were found; nothing is taken.
    assert_eq!(run(0x8000), (-1, 0x8001, token(3, SIM_GUID, 2)));
    assert_eq!(run(0xffff), (-1, 0x10000, token(3, SIM_GUID, 2)));
    // Place 5 (index 65541): the kind 3 token there is read and one is
    // taken from it.
    assert_eq!(run(0x10005), (SIM as i16, 0x10006, token(3, SIM_GUID, 1)));
}
