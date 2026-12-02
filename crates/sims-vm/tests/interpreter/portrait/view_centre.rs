//! Searching from the view centre, the callbacks the search runs, the room
//! marks and indicators a put touches, a build that fails, and the
//! bounds-checked, unrotated pick.

use super::*;

#[test]
fn a_portrait_searches_from_the_view_centre_when_it_is_given() {
    // On the fixture's lot, 6 tiles wide, tiles with a first coordinate
    // below 3 are outdoors (room 2), the rest an indoor room nobody is in
    // (1). A person of kind 0 put indoors
    // marks the room as occupied (0x45e43d), which its removal leaves. The
    // person's kind comes from its neighbor record (word 65).
    let rooms = indoors_and_out;
    // With no centre, some start ends indoors and others outdoors.
    let (mut fx, _, record) = visitors();
    rooms(&mut fx);
    let fault = inform_from(&mut fx, 2, record, None)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x4e96dd"), "{fault}");
    // From an in-bounds centre outdoors the search ends outdoors, in the
    // start's room, and the lot ends the same. An out-of-bounds pick like
    // [0, 0] or [2, 60] falls back to the lot midpoint [3, 3] (0x434891),
    // which is indoors and marks room 1 occupied natively.
    let mut ends = Vec::new();
    for centre in [[1, 1], [2, 4]] {
        let (mut fx, _, record) = visitors();
        rooms(&mut fx);
        assert_eq!(inform_from(&mut fx, 2, record, Some(centre)), Ok(true));
        assert_eq!(fx.world.portraits, [WIDGET].into());
        ends.push(hash_without_frames(&fx.world));
    }
    assert!(ends.windows(2).all(|w| w[0] == w[1]));
    for centre in [[0, 0], [2, 60], [4, 2]] {
        let (mut fx, _, record) = visitors();
        rooms(&mut fx);
        assert_eq!(
            inform_from(&mut fx, 2, record, Some(centre)),
            Ok(true),
            "{centre:?}"
        );
        assert_eq!(fx.world.portraits, [WIDGET].into(), "{centre:?}");
        assert!(fx.world.rooms.rooms[&1].occupied, "{centre:?}");
    }
    // From a centre no tile is found from, the original removes the temporary
    // person unput (0x4e9706), leaves the portrait uncached, keeps Init/RNG
    // side effects, and completes the dialog nonfatally.
    let (mut fx, _, record) = visitors();
    fx.world.size = 2;
    let before_rng = fx.world.crt_rng.state();
    assert_eq!(inform_from(&mut fx, 2, record, Some([7, 7])), Ok(true));
    assert!(fx.world.portraits.is_empty());
    assert_ne!(fx.world.crt_rng.state(), before_rng);
}

/// An object type with a function 5 (may overlap, 0x4337f6), tree 4300.
const OBSTACLE: u32 = 0x7777;

/// What the obstacle's function 5 does.
#[derive(Clone, Copy)]
enum Callback {
    Writes,
    Plays,
    Silent,
}

/// The visitors' lot ([`visitors`]) with an [`OBSTACLE`] at 3,3 whose
/// function 5 does `callback`: the lot, the widget's file, the neighbor
/// record and the obstacle.
fn obstacle(callback: Callback) -> (Fixture, usize, i16, u16) {
    let (mut fx, widget, record) = visitors();
    let file = fx.add_type(OBSTACLE, 4, 4096, 4097);
    fx.add(
        file,
        4096,
        tree(vec![
            assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
            assign(scope::MY_DATA, 42, scope::LITERAL, 2, RETURN_TRUE),
        ]),
    );
    fx.add(file, 4097, sleeper());
    crate::visits::function(&mut fx, file, 5, 4300);
    fx.program
        .libraries
        .get_mut(&file)
        .unwrap()
        .sounds
        .insert(5, "bump".into());
    fx.add(
        file,
        4300,
        tree(vec![match callback {
            Callback::Writes => assign(scope::MY_DATA, 50, scope::LITERAL, 1, RETURN_FALSE),
            Callback::Plays => ins(23, RETURN_TRUE, ERROR, [5, 0, 0, 0, 0, 0, 0, 0]),
            Callback::Silent => ins(23, RETURN_TRUE, ERROR, [6, 0, 0, 0, 0, 0, 0, 0]),
        }]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let id = interpreter.create(&mut fx.world, OBSTACLE).unwrap();
    let cell = (3 * 64 + 3) * 2;
    let grid = &mut fx.world.arrays.get_mut(&3).unwrap().data;
    grid[cell..cell + 2].copy_from_slice(&id.to_le_bytes());
    let position = [3 * 16 + 8, 3 * 16 + 8, 1];
    let room = fx.world.room_at(position).unwrap();
    let obstacle = fx.world.objects.get_mut(&id).unwrap();
    obstacle.position = position;
    obstacle.data[29] = room;
    (fx, widget, record, id)
}

#[test]
fn a_callback_the_search_runs_must_change_nothing_when_no_centre_is_given() {
    // The obstacle stands at 3,3; the search's place test beside it asks
    // its function 5 (0x433a1a), which changes the lot. Which tiles the
    // original tries depends on the start, so with no view centre the
    // portrait fails, and leaves the lot as it was.
    // Its function 5 sets its data word 50 (and returns false, which the
    // object keeps as its last result), or plays a sound and returns true
    // as its last result was, or plays one its library does not have and
    // returns true. Even that last one changes the lot: a run leaves its
    // frame's words in the object's stack storage (`FrameStorage`), so
    // with no view centre any callback the search runs stops it, unless
    // the storage held the same words already (when only the cells, such
    // as a sound, can show it).
    let setup = |callback: Callback| {
        let (fx, _, record, id) = obstacle(callback);
        (fx, record, id)
    };
    let (mut fx, record, id) = setup(Callback::Writes);
    let objects: Vec<u16> = fx.world.objects.keys().copied().collect();
    let fault = inform_from(&mut fx, 2, record, None)
        .unwrap_err()
        .to_string();
    assert!(
        fault.contains(&format!("object {id}'s function 5 (tree 4300)")),
        "{fault}"
    );
    assert_eq!(
        fx.world.objects.keys().copied().collect::<Vec<_>>(),
        objects
    );
    assert_eq!(fx.world.objects[&id].data[50], 0);
    // From a centre beside it, the search asks it as the original does,
    // and what it does stays.
    let (mut fx, record, id) = setup(Callback::Writes);
    assert_eq!(inform_from(&mut fx, 2, record, Some([3, 4])), Ok(true));
    assert_eq!(fx.world.objects[&id].data[50], 1);
    // A sound is a change to the machine's cells: the same.
    let (mut fx, record, id) = setup(Callback::Plays);
    let heard = Default::default();
    let fault = inform_hearing(&mut fx, 2, record, None, &heard)
        .unwrap_err()
        .to_string();
    assert!(
        fault.contains(&format!("object {id}'s function 5 (tree 4300)")),
        "{fault}"
    );
    assert!(heard.borrow().is_empty());
    let (mut fx, record, id) = setup(Callback::Plays);
    let heard = Default::default();
    assert_eq!(
        inform_hearing(&mut fx, 2, record, Some([3, 4]), &heard),
        Ok(true)
    );
    // (Other sounds the inform makes, such as a stop, come after it.)
    assert_eq!(
        heard.into_inner().first(),
        Some(&sims_vm::SoundEvent::Play {
            object: id as i16,
            name: "bump".into()
        })
    );
    // A callback that plays nothing and returns its last result still
    // leaves its frame in the obstacle's stack storage.
    let (mut fx, record, id) = setup(Callback::Silent);
    assert!(fx.world.objects[&id].last_result);
    let storage = fx.world.frame_storage[&id].clone();
    let fault = inform_from(&mut fx, 2, record, None)
        .unwrap_err()
        .to_string();
    assert!(
        fault.contains(&format!("object {id}'s function 5 (tree 4300)")),
        "{fault}"
    );
    assert_eq!(
        format!("{:?}", fx.world.frame_storage[&id]),
        format!("{storage:?}")
    );
    // With the storage holding the words its run leaves already, only the
    // sound it plays shows the change.
    let (mut fx, record, id) = setup(Callback::Plays);
    let heard = Default::default();
    assert_eq!(
        inform_hearing(&mut fx, 2, record, Some([3, 4]), &heard),
        Ok(true)
    );
    let used = fx.world.frame_storage[&id].clone();
    let (mut fx, record, id) = setup(Callback::Plays);
    fx.world.frame_storage.insert(id, used);
    let heard = Default::default();
    let fault = inform_hearing(&mut fx, 2, record, None, &heard)
        .unwrap_err()
        .to_string();
    assert!(
        fault.contains(&format!("object {id}'s function 5 (tree 4300)")),
        "{fault}"
    );
    assert!(heard.borrow().is_empty());
    let (mut fx, record, id) = setup(Callback::Silent);
    assert_eq!(inform_from(&mut fx, 2, record, Some([3, 4])), Ok(true));
    assert_ne!(
        format!("{:?}", fx.world.frame_storage[&id]),
        format!("{storage:?}")
    );
}

/// Gives the person's function `function` tree `tree`, in every callback
/// table of the widget's file.
fn widget_function(fx: &mut Fixture, file: usize, function: usize, tree: u16) {
    let library = fx.program.libraries.get_mut(&file).unwrap();
    for table in library.callbacks.values_mut() {
        if table.len() <= function {
            table.resize(
                27,
                sims_formats::execution::ObjectFunction {
                    condition: 0,
                    action: 0,
                },
            );
        }
        table[function].action = tree;
    }
}

#[test]
fn with_a_view_centre_the_persons_own_function_5_runs_and_its_words_are_read_after() {
    // The person's function 5 is the search's to ask, with the object in
    // its way as the stack object (0x433a1a): from a centre beside the
    // obstacle it runs as in the original, then the obstacle's.
    let (mut fx, widget, record, id) = obstacle(Callback::Writes);
    fx.add(
        widget,
        4200,
        tree(vec![assign(
            scope::MY_DATA,
            50,
            scope::LITERAL,
            1,
            RETURN_FALSE,
        )]),
    );
    widget_function(&mut fx, widget, 5, 4200);
    assert_eq!(inform_from(&mut fx, 2, record, Some([3, 4])), Ok(true));
    assert_eq!(fx.world.objects[&id].data[50], 1);
    assert_eq!(fx.world.portraits, [WIDGET].into());
    // What it does is read after the search: with a view centre given,
    // `put_person` runs natively and marks the room via `move_tree` (word 7)
    // and `put_one` (word 40 bit 0x400).
    for (word, value) in [(7, 1), (40, 0x400)] {
        let (mut fx, widget, record, _) = obstacle(Callback::Writes);
        fx.add(
            widget,
            4200,
            tree(vec![assign(
                scope::MY_DATA,
                word,
                scope::LITERAL,
                value,
                RETURN_FALSE,
            )]),
        );
        widget_function(&mut fx, widget, 5, 4200);
        assert_eq!(inform_from(&mut fx, 2, record, Some([3, 4])), Ok(true));
        assert_eq!(fx.world.portraits, [WIDGET].into());
    }
}

#[test]
fn a_portrait_put_that_takes_the_mark_off_the_room_it_was_last_seen_in_fails_loudly() {
    // The person's Init names room 1 in its data word 29, and its first
    // tick, which the factory runs, notes that as the room it was last
    // seen in (0x45e43d). Put outdoors with a view centre, `put_person` runs
    // `note_room` natively and clears room 1's occupied mark when nobody else
    // was last seen there (0x46886c, 0x468802). With no view centre across
    // indoors and outdoors, the outcome depends on the unknown centre and
    // fails loudly.
    let setup = |others: bool| {
        let (mut fx, file, record) = visitors();
        indoors_and_out(&mut fx);
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        fx.add(
            file,
            4096,
            tree(vec![
                assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
                assign(scope::MY_DATA, 42, scope::LITERAL, 2, 2),
                assign(scope::MY_DATA, 29, scope::LITERAL, 1, RETURN_TRUE),
            ]),
        );
        if others {
            fx.world.person_ticks.insert(
                SIM,
                sims_sim::PersonTick {
                    room: 1,
                    ..sims_sim::PersonTick::CONSTRUCTED
                },
            );
        }
        (fx, record)
    };
    let (mut fx, record) = setup(false);
    assert_eq!(inform_from(&mut fx, 2, record, Some([1, 1])), Ok(true));
    assert!(!fx.world.rooms.rooms[&1].occupied);
    // With no centre, indoors keeps room 1 occupied while outdoors clears it.
    let (mut fx, record) = setup(false);
    let rooms = fx.world.rooms.clone();
    let fault = inform_from(&mut fx, 2, record, None)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x4e96dd"), "{fault}");
    assert_eq!(fx.world.rooms, rooms);
    // Someone else last seen in room 1 keeps its mark.
    let (mut fx, record) = setup(true);
    assert_eq!(inform_from(&mut fx, 2, record, Some([1, 1])), Ok(true));
    assert!(fx.world.rooms.rooms[&1].occupied);
}

#[test]
fn a_portrait_put_on_a_lot_with_no_indicators_fails_loudly() {
    // With a view centre (or invariant across tiles), `put_person` creates
    // the lot's indicators natively (`0x445e4a`) while the temporary person
    // stands on its tile.
    let (mut fx, _, record) = visitors();
    for guid in [0x2f72_6fff, 0x0baa_71c5] {
        let file = fx.add_type(guid, 4, 4096, 4097);
        fx.add(
            file,
            4096,
            tree(vec![ins(0, RETURN_TRUE, RETURN_TRUE, [0; 8])]),
        );
        fx.add(
            file,
            4097,
            tree(vec![ins(0, RETURN_TRUE, RETURN_TRUE, [0; 8])]),
        );
    }
    assert_ne!(fx.world.indicators[0], 0);
    fx.world.indicators = [0, 0];
    assert_eq!(inform_from(&mut fx, 2, record, Some([2, 2])), Ok(true));
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert_ne!(fx.world.indicators[0], 0);
    assert_ne!(fx.world.indicators[1], 0);
}

#[test]
fn a_portrait_build_that_fails_leaves_the_machines_cells_as_they_were() {
    // The person's Init plays a sound, and the put then fails across two
    // rooms when no view centre is given (data word 40 bit 0x400, 0x433340):
    // the sound is not kept, as the person is not. Without the bit the build
    // is kept, the sound with it.
    for bit in [0x400, 0] {
        let (mut fx, file, record) = visitors();
        indoors_and_out(&mut fx);
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        fx.program
            .libraries
            .get_mut(&file)
            .unwrap()
            .sounds
            .insert(5, "hello".into());
        fx.add(
            file,
            4096,
            tree(vec![
                assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
                assign(scope::MY_DATA, 42, scope::LITERAL, 2, 2),
                ins(23, 3, ERROR, [5, 0, 0, 0, 0, 0, 0, 0]),
                assign(scope::MY_DATA, 40, scope::LITERAL, bit, RETURN_TRUE),
            ]),
        );
        let heard = Default::default();
        let ran = inform_hearing(&mut fx, 2, record, None, &heard);
        let heard = heard.into_inner();
        if bit != 0 {
            let fault = ran.unwrap_err().to_string();
            assert!(fault.contains("0x4e96dd"), "{fault}");
            assert!(heard.is_empty(), "{heard:?}");
        } else {
            assert_eq!(ran, Ok(true));
            assert!(
                heard.iter().any(|event| matches!(
                    event,
                    sims_vm::SoundEvent::Play { name, .. } if name == "hello"
                )),
                "{heard:?}"
            );
        }
    }
}

#[test]
fn a_portrait_view_centre_pick_is_bounds_checked_and_unrotated() {
    // On a 6-tile lot, tiles with x < 3 are outdoors (room 2) and x >= 3
    // are indoors (room 1). At view rotation 1, lot tile (x, y) rotates to
    // (63 - y, x) so the rotated interior is [59..=62, 1..=4].
    // View-rotated pick [60, 2] un-rotates to lot tile (2, 3) (outdoors -> Ok).
    // View-rotated pick [60, 4] un-rotates to lot tile (4, 3) (indoors -> fails).
    // Out-of-bounds pick [2, 2] falls back to rotated midpoint (61, 3), which
    // un-rotates to lot tile (3, 2) (indoors -> fails).
    for (rot, pick, should_pass) in [
        (1u8, [60i8, 2], true),
        (1, [60, 4], false),
        (1, [2, 2], false),
        (3, [2, 60], false), // un-rotates to (3, 2), indoors
        (3, [2, 61], true),  // un-rotates to (2, 2), outdoors
        (3, [2, 2], true),   // out-of-bounds fallback (3, 61) -> un-rotates to (2, 3), outdoors
    ] {
        let (mut fx, _, record) = visitors();
        indoors_and_out(&mut fx);
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![ins(
                DIALOG,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 0, 0, 0, 0, 0, 1 | (2 << 1)],
            )]),
        );
        let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.view_rotation = rot;
        interpreter.view_centre = Some(pick);
        let res = interpreter.run_tree(&mut fx.world, LAMP, 4096, record, &[], 1000);
        assert_eq!(res, Ok(true), "rot {rot} pick {pick:?}");
        assert_eq!(
            fx.world.rooms.rooms[&1].occupied, !should_pass,
            "rot {rot} pick {pick:?}"
        );
    }
}
