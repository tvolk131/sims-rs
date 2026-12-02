//! The pie menu: the entries it lists, the actions picked from it, a pet's menu
//! and the objects on the tile.

use super::*;

#[test]
fn the_pie_menu_lists_each_entry_whose_check_passes_in_order() {
    // Menu 5 is refused by its check tree; menu 3 appears twice, and the
    // second makes the first's action (its flags and tree), as find-first
    // does; menu 0x80's flag is only a name prefix.
    let mut second = entry(3, 0);
    second.action = 4201;
    let mut fx = menu_lot(vec![
        with_test(5, 0, 4301),
        entry(3, 0x100),
        entry(9, 0x80),
        second,
        with_test(4, 4, 4300),
    ]);
    temp_writing_check(&mut fx);
    fx.add(
        LAMP_FILE,
        4301,
        tree(vec![ins(0, RETURN_FALSE, RETURN_FALSE, [0; 8])]),
    );
    fx.sim_mut().temps[0] = 11;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, LAMP)
        .unwrap_or_else(|f| panic!("{f}"));
    assert!(listed.iter().all(|e| e.name.is_none()));
    let shown: Vec<_> = listed
        .iter()
        .map(|e| &e.action)
        .map(|a| (a.table_index, a.flags, a.action, a.uid, a.priority))
        .collect();
    assert_eq!(
        shown,
        [
            (3, 0xd, ACTION, 0, 50),
            (9, 0xc, ACTION, 0, 50),
            (3, 0xd, ACTION, 0, 50),
            (4, 0xc, ACTION, 0, 50),
        ]
    );
    // The check trees' temps are put back; nothing is queued or numbered.
    assert_eq!(fx.sim().temps[0], 11);
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
    assert_eq!(fx.world.action_serial, 0);
}

#[test]
fn a_picked_action_is_queued_as_listed() {
    let mut fx = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, listed[0].action.clone()),
        Ok(Some(1))
    );
    let queue = &fx.sim().person.as_ref().unwrap().queue;
    let [queued] = queue.as_slice() else {
        panic!("{queue:?}");
    };
    let mut expected = listed[0].action.clone();
    expected.uid = 1;
    assert_eq!(format!("{queued:?}"), format!("{expected:?}"));
    // The same as an order for the entry.
    let mut ordered = menu_lot(vec![entry(3, 0x100), entry(4, 4)]);
    assert_eq!(
        interpreter.order(&mut ordered.world, SIM, LAMP, 3),
        Ok(Some(1))
    );
    assert_eq!(
        format!("{:?}", ordered.sim().person.as_ref().unwrap().queue),
        format!("{queue:?}")
    );
    // An entry that runs at once is run, not queued: it takes the next
    // number.
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, listed[1].action.clone()),
        Ok(Some(2))
    );
    assert_eq!(fx.sim().person.as_ref().unwrap().queue.len(), 1);
}

#[test]
fn a_menu_listed_for_one_not_a_person_fails() {
    // Not a person.
    let mut fx = menu_lot(vec![entry(3, 0)]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let fault = interpreter.pie_menu(&mut fx.world, LAMP, LAMP).unwrap_err();
    assert!(
        matches!(fault.trap.kind(), sims_vm::TrapKind::Invalid(_)),
        "{fault}"
    );
}

#[test]
fn a_pets_menu_lists_only_a_marker() {
    // A pet (person word 65 bit 1 or 2) is offered nothing on the lamp
    // (0x4585b1), even on an entry for cats and dogs.
    let mut fx = menu_lot(vec![entry(3, 0x600)]);
    fx.sim_mut().person.as_mut().unwrap().data[65] = 4;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert!(
        interpreter
            .pie_menu(&mut fx.world, SIM, LAMP)
            .unwrap()
            .is_empty()
    );
    // A lamp of the marker type (0x7c4) offers the pet its entries for
    // dogs (flag 0x400).
    let mut fx = menu_lot(vec![entry(3, 0x400), entry(4, 0)]);
    fx.sim_mut().person.as_mut().unwrap().data[65] = 2;
    let definition = fx.catalog.by_guid[&LAMP_GUID];
    fx.catalog.by_guid.insert(0x7c4, definition);
    fx.world.objects.get_mut(&LAMP).unwrap().guid = 0x7c4;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    let shown: Vec<_> = listed
        .iter()
        .map(|e| (e.action.target, e.action.table_index))
        .collect();
    assert_eq!(shown, [(LAMP as i16, 3)]);
}

#[test]
fn a_pets_menu_checks_the_tile_its_entries_target() {
    use sims_formats::saved_objects::Multipart;
    // The lamp is the lead tile of a group whose other tile, 90, is of
    // the marker type and is the group's interaction target (definition
    // word 8: 1 on the lamp, -1 on the marker; word 10 makes a group).
    // Listed on the lamp, the pet is offered the marker's entries
    // (0x4582cf before 0x4585b1).
    let mut fx = menu_lot(vec![entry(3, 0x400), entry(4, 0)]);
    fx.sim_mut().person.as_mut().unwrap().data[65] = 2;
    let lamp = fx.catalog.by_guid[&LAMP_GUID];
    let mut marker = fx.catalog.objects[lamp].clone();
    (marker.guid, marker.chunk) = (0x7c4, 129);
    fx.catalog.objects.push(marker);
    fx.catalog
        .by_guid
        .insert(0x7c4, fx.catalog.objects.len() - 1);
    let mut words = *fx.words(LAMP_FILE);
    (words[8], words[10]) = (-1, 1);
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .definitions
        .insert(129, words);
    (fx.words(LAMP_FILE)[8], fx.words(LAMP_FILE)[10]) = (1, 1);
    let mut tile = fx.lamp().clone();
    (tile.id, tile.guid) = (90, 0x7c4);
    tile.multipart = Some(Box::new(Multipart {
        parent: LAMP as i16,
        group: [1, 0, 0],
        offset: [1, 0, 0],
    }));
    fx.lamp_mut().multipart = Some(Box::new(Multipart {
        parent: 0,
        group: [0; 3],
        offset: [0; 3],
    }));
    fx.world.objects.insert(90, tile);
    fx.world.order.push(90);
    fx.world.next_parts.insert(LAMP, 90);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    let shown: Vec<_> = listed
        .iter()
        .map(|e| (e.action.target, e.action.table_index))
        .collect();
    assert_eq!(shown, [(90, 3)]);
}

#[test]
fn a_picked_action_whose_entry_is_gone_is_not_queued() {
    let mut fx = menu_lot(vec![entry(3, 0x100)]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    // Its menu number is no longer in the table, or its target has no
    // table: nothing is queued and no number is used (0x45d22a).
    let mut renumbered = listed[0].action.clone();
    renumbered.table_index = 9;
    let mut on_sim = listed[0].action.clone();
    on_sim.target = SIM as i16;
    for action in [renumbered, on_sim] {
        assert_eq!(interpreter.pick(&mut fx.world, SIM, action), Ok(None));
    }
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
    assert_eq!(fx.world.action_serial, 0);
}

/// An action without a target has no entry: the queue's lookup finds
/// none for a null target (0x41f10a), so nothing is queued, no number is
/// used and the lot is left as it was (0x45d22c), rather than a fault.
#[test]
fn a_picked_action_without_a_target_is_not_queued() {
    let mut fx = menu_lot(vec![entry(3, 0x100)]);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    let mut targetless = listed[0].action.clone();
    targetless.target = 0;
    let before = format!("{:?}", fx.world.objects);
    assert_eq!(interpreter.pick(&mut fx.world, SIM, targetless), Ok(None));
    assert_eq!(format!("{:?}", fx.world.objects), before);
    assert_eq!(fx.world.action_serial, 0);
    // The listed action itself still queues.
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, listed[0].action.clone()),
        Ok(Some(1))
    );
}

/// A menu lot whose lamp heads tile (2, 2) of level 1, with a second
/// lamp (object 3) linked from its slot 0. Menu 5's check passes for the
/// lamp as stack object 3 only, and only while temp 0 is 99; menu 6's
/// sets temp 0 to 99 and refuses.
fn tile_lot() -> Fixture {
    let mut fx = menu_lot(vec![with_test(5, 0, 4302), with_test(6, 0, 4303)]);
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![
            ins(
                2,
                1,
                RETURN_FALSE,
                expr(scope::TEMPS, 0, op::EQUAL, scope::LITERAL, 99),
            ),
            ins(
                2,
                RETURN_TRUE,
                RETURN_FALSE,
                expr(scope::STACK_DATA, 11, op::EQUAL, scope::LITERAL, 3),
            ),
        ]),
    );
    fx.add(
        LAMP_FILE,
        4303,
        tree(vec![
            assign(scope::TEMPS, 0, scope::LITERAL, 99, 1),
            ins(0, RETURN_FALSE, RETURN_FALSE, [0; 8]),
        ]),
    );
    let mut grid = vec![0; 64 * 64 * 2];
    grid[(2 * 64 + 2) * 2..][..2].copy_from_slice(&(LAMP as i16).to_le_bytes());
    fx.world.arrays.insert(
        3,
        sims_formats::lot::Array {
            width: 64,
            height: 64,
            stride: 2,
            encoding: 0,
            data: grid,
        },
    );
    let lamp = fx.lamp_mut();
    lamp.position = [40, 40, 1];
    lamp.data[14] = -1;
    lamp.data[26] = 0;
    lamp.slots = vec![sims_formats::saved_objects::Slot {
        unknown: 0,
        object: 3,
    }];
    let mut other = fx.lamp().clone();
    other.id = 3;
    other.data[11] = 3;
    other.data[14] = 0;
    other.data[26] = LAMP as i16;
    other.slots.clear();
    fx.world.objects.insert(3, other);
    fx.world.order.push(3);
    fx.world.size = 64;
    fx.sim_mut().temps[0] = 11;
    fx
}

#[test]
fn a_menu_that_offers_nothing_lists_the_other_objects_on_the_tile() {
    let mut fx = tile_lot();
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, LAMP)
        .unwrap_or_else(|f| panic!("{f}"));
    // The lamp offers nothing; object 3's menu 5 passes, because the
    // lamp's own temps are not yet put back when object 3 is listed.
    let shown: Vec<_> = listed
        .iter()
        .map(|e| (e.action.target, e.action.table_index))
        .collect();
    assert_eq!(shown, [(3, 5)]);
    // All the temps are put back in the end.
    assert_eq!(fx.sim().temps[0], 11);
    // Listed from object 3 directly, it offers nothing: menu 5 sees temp
    // 0 as 11 and the lamp on its tile is refused too. The menu is empty.
    let mut fx = tile_lot();
    let listed = interpreter.pie_menu(&mut fx.world, SIM, 3).unwrap();
    assert!(listed.is_empty());
    assert_eq!(fx.sim().temps[0], 11);
}

#[test]
fn the_tiles_listing_leaves_out_type_8_and_objects_without_word_91_bit_0() {
    for (word, value) in [(9, 8), (91, 0x0442)] {
        let mut fx = tile_lot();
        fx.words(LAMP_FILE)[word] = value;
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
        assert!(listed.is_empty(), "word {word}: {listed:?}");
    }
}

#[test]
fn the_tiles_listing_finds_nothing_outside_the_lots_size() {
    // Tile (2, 2) is outside a lot of size 2.
    let mut fx = tile_lot();
    fx.world.size = 2;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    assert!(listed.is_empty(), "{listed:?}");
}

#[test]
fn each_listing_on_the_tile_checks_again_for_a_pet() {
    // Menu 6's check makes me a dog (person data word 65) as it refuses;
    // the next listing, on object 3, is a pet's, and object 3 is not a
    // marker, so it offers nothing. Listed by a person, object 3 offers
    // menu 5 (`a_menu_that_offers_nothing_lists_the_other_objects_on_the_tile`).
    let mut fx = tile_lot();
    fx.add(
        LAMP_FILE,
        4303,
        tree(vec![
            assign(scope::TEMPS, 0, scope::LITERAL, 99, 1),
            assign(18, 65, scope::LITERAL, 2, 2),
            ins(0, RETURN_FALSE, RETURN_FALSE, [0; 8]),
        ]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    assert!(listed.is_empty(), "{listed:?}");
    assert_eq!(fx.sim().person.as_ref().unwrap().data[65], 2);
}
