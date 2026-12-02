//! Vacant loads, cross-lot round trips, trip requests and reopening lots with answered dialogs.

use super::*;

#[test]
fn vacant_zoned_load_sets_the_clock_and_edit_budget_and_cleans_up() {
    let mut words = [0; DEFINITION_WORDS];
    words[crate::factory::word::ON_ARRIVAL] = 2;
    let program = crate::Program {
        global: 0,
        libraries: BTreeMap::from([(
            0,
            crate::Library::from(crate::LibraryData {
                definitions: BTreeMap::from([(1, words)]),
                ..Default::default()
            }),
        )]),
        semi_globals: BTreeMap::new(),
        careers: None,
        career_texts_end: false,
        labels_hold_no_token: false,
        zoning: BTreeMap::new(),
        animations: Default::default(),
        people: Default::default(),
        icon_frames: None,
        wardrobe: None,
        ordered_wardrobe: None,
        character_files: Default::default(),
        expansions: 0,
        characters: Default::default(),
    };
    let catalog = Catalog {
        global: 0,
        objects: vec![sims_content::Object {
            guid: 1,
            resource: 0,
            chunk: 1,
            kind: 0,
            master: 0,
        }],
        by_guid: BTreeMap::from([(1, 0)]),
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    let interpreter = Interpreter::new(&program, &catalog, Stream::Global);
    let mut world = World::empty();
    world.globals[HOURS] = 21;
    world.globals[MINUTES] = 45;
    world.globals[6] = 37;
    world.globals[TIME_OF_DAY] = 2;
    world.set_speed(i32::from(sims_sim::speed::FAST));
    world.pause();
    world.family_zero_funds = Some(87);
    world.set_funds(12_345).unwrap();
    world.objects.insert(
        1,
        sims_sim::Object {
            id: 1,
            guid: 1,
            footprint: [0; 4],
            position: [-16, -16, 1],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        },
    );

    world.fires.push(1);
    world.globals[10] = 2;
    assert!(!apply_vacant_zoned_load(&interpreter, &mut world).unwrap());
    assert!(world.removals.is_empty());
    assert_eq!(world.fires, [1]);
    // Lot 0 has zoning 1 even without a zoning table.
    world.globals[10] = 0;
    assert!(apply_vacant_zoned_load(&interpreter, &mut world).unwrap());
    assert!(
        world.fires.is_empty(),
        "clear_for_arrival (0x445e2e) must clear stale Load-time fires"
    );
    assert_eq!((world.globals[HOURS], world.globals[MINUTES]), (10, 0));
    assert_eq!(world.globals[6], 37);
    assert_eq!(world.globals[TIME_OF_DAY], 0);
    assert_eq!(world.globals[BUDGET_MODE], 1);
    assert!(!world.paused());
    assert_eq!(world.speed(), sims_sim::speed::NORMAL);
    assert_eq!(world.return_speed(), sims_sim::speed::NORMAL);
    assert_eq!(world.family_zero_funds, Some(0));
    assert_eq!(world.budget.funds, 12_345);
    assert_eq!((world.globals[14], world.globals[13]), (1, 2_345));
    assert_eq!(world.removals, [1]);
    assert!(world.objects[&1].removal_skips_resets);
}

#[test]
fn cross_lot_mutations_propagate_across_goth_newbie_goth_round_trip() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("cross-lot-mutations");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();

    let mut goth = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    for _ in 0..10 {
        goth.step().unwrap();
    }
    let goth_person_id = *goth.world.people.first().unwrap();
    let goth_neighbor_id = goth.world.objects[&goth_person_id]
        .person
        .as_ref()
        .unwrap()
        .data[31];
    let newbie_member_guid = store
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap()
        .family_in(7)
        .unwrap()
        .1
        .members[0];
    let newbie_neighbor_id = goth
        .world
        .neighbors
        .first_of(newbie_member_guid)
        .unwrap()
        .id;

    // Mutate Goth funds, person Cooking skill (word 10), relationship to
    // Newbie, NGBH data[15], and TATT entry, then save & leave.
    goth.world.set_funds(9_876).unwrap();
    goth.world
        .objects
        .get_mut(&goth_person_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[10] = 777;
    goth.world.neighborhood_data[15] = 4321;
    let tatt_guid = goth.world.type_attributes[0].guid;
    if let Some(tatt) = goth.world.type_attributes.first_mut()
        && !tatt.values.is_empty()
    {
        tatt.values[0] = 321;
    }
    {
        let rec = goth.world.neighbors.get_mut(goth_neighbor_id).unwrap();
        if let Some(row) = rec.row_mut(i32::from(newbie_neighbor_id)) {
            row.values[0] = 88;
        } else {
            rec.relationships.push(Row {
                target: i32::from(newbie_neighbor_id),
                values: vec![88, 44],
            });
        }
    }
    goth.world.mark_friends(goth_neighbor_id);
    save_and_leave_lot(&root, &store, "UserData", &mut goth).unwrap();

    // Enter Newbie House 7: Goth's NBRS, relationship, NGBH, and TATT edits
    // must be live immediately.
    let mut newbie = enter_lot(&root, &store, "UserData", 7, &[3], Frames::default()).unwrap();
    assert_eq!(
        newbie.world.neighbors.get(goth_neighbor_id).unwrap().data[10],
        777
    );
    assert_eq!(newbie.world.neighborhood_data[15], 4321);
    assert_eq!(
        newbie
            .world
            .type_attributes
            .iter()
            .find(|t| t.guid == tatt_guid)
            .unwrap()
            .values[0],
        321
    );
    assert_eq!(
        newbie
            .world
            .neighbors
            .get(goth_neighbor_id)
            .unwrap()
            .row(i32::from(newbie_neighbor_id))
            .unwrap()
            .values[0],
        88
    );

    // Mutate Bob Newbie's Mechanical skill (word 9) & relationship back to
    // Goth, then save & leave.
    let newbie_person_id = *newbie
        .world
        .people
        .iter()
        .find(|&&id| newbie.world.objects[&id].guid == newbie_member_guid)
        .unwrap();
    newbie.world.set_funds(4_567).unwrap();
    newbie
        .world
        .objects
        .get_mut(&newbie_person_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[9] = 888;
    {
        let rec = newbie.world.neighbors.get_mut(newbie_neighbor_id).unwrap();
        if let Some(row) = rec.row_mut(i32::from(goth_neighbor_id)) {
            row.values[0] = 91;
        } else {
            rec.relationships.push(Row {
                target: i32::from(goth_neighbor_id),
                values: vec![91, 55],
            });
        }
    }
    newbie.world.mark_friends(newbie_neighbor_id);
    save_and_leave_lot(&root, &store, "UserData", &mut newbie).unwrap();

    // Re-enter Goth House 5: Goth's lot-local state AND Newbie's cross-lot
    // edits must both be present and consistent.
    let goth_again = enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    assert_eq!(goth_again.ticks, 10);
    assert_eq!(goth_again.world.budget.funds, 9_876);
    assert_eq!(
        goth_again.world.objects[&goth_person_id]
            .person
            .as_ref()
            .unwrap()
            .data[10],
        777
    );
    assert_eq!(
        goth_again
            .world
            .neighbors
            .get(newbie_neighbor_id)
            .unwrap()
            .data[9],
        888
    );
    assert_eq!(
        goth_again
            .world
            .neighbors
            .get(newbie_neighbor_id)
            .unwrap()
            .row(i32::from(goth_neighbor_id))
            .unwrap()
            .values[0],
        91
    );
}

/// #539: a lot vacated with a trip request pending, by an eviction or
/// a bulldozing, is saved asking for no trip: the request and the
/// frame that asked are gone from the stored bytes, and the lot
/// reloads and plays on asking for none.
#[test]
fn a_vacated_lot_drops_its_pending_trip_request_through_a_reload() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    const HOUSE: u32 = 5;
    let no_frames = || Frames::parse("none").unwrap();
    let stored = |store: &NeighborhoodStore| {
        let bytes = store
            .load_lot_snapshot("UserData", HOUSE)
            .unwrap()
            .unwrap()
            .saved_lot
            .expect("a saved lot");
        Saved::decode(&bytes).expect("decode")
    };
    for do_bulldoze in [false, true] {
        let db = TempDb::new(if do_bulldoze {
            "vacated-trip-bulldoze"
        } else {
            "vacated-trip-evict"
        });
        let store = NeighborhoodStore::open(&db.0).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();
        let mut lot = enter_lot(&root, &store, "UserData", HOUSE, &[3], no_frames()).unwrap();
        let caller = lot.world.people[0];
        let trip = sims_sim::TripRequest {
            house: 21,
            leader_guid: lot.world.objects[&caller].guid,
            family: 0,
            caller,
            saved: Vec::new(),
        };
        lot.set_trip_request(Some(trip.clone()));
        lot.world.trip_request_tail = Some(sims_sim::TripTail {
            depth: 1,
            tree: lot.world.objects[&caller].stack[0].tree,
        });
        save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();
        // A save keeps a pending request (`Saved` format 12).
        let before = stored(&store);
        assert_eq!(before.world.trip_request.as_ref(), Some(&trip));
        assert_eq!(before.trip_request.as_ref(), Some(&trip));
        assert!(before.world.trip_request_tail.is_some());

        if do_bulldoze {
            bulldoze(&root, &store, "UserData", HOUSE).unwrap();
        } else {
            evict(&root, &store, "UserData", HOUSE).unwrap();
        }
        let after = stored(&store);
        assert_eq!(after.world.trip_request, None);
        assert_eq!(after.world.trip_request_tail, None);
        assert_eq!(after.trip_request, None);
        assert_eq!(after.trip_request_tail, None);

        let mut reloaded = enter_lot(&root, &store, "UserData", HOUSE, &[3], no_frames()).unwrap();
        assert_eq!(reloaded.world.trip_request, None);
        assert_eq!(reloaded.world.trip_request_tail, None);
        for _ in 0..30 {
            reloaded.step().unwrap();
        }
        assert_eq!(reloaded.world.trip_request, None, "nothing asks again");
        save_and_leave_lot(&root, &store, "UserData", &mut reloaded).unwrap();
        assert_eq!(stored(&store).world.trip_request, None);
    }
}

#[test]
fn reopening_answered_dialog_lot_preserves_chosen_answer() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let no_frames = Frames::parse("none").unwrap();

    let save_answered = |label: &str, chosen: u8| -> (TempDb, NeighborhoodStore) {
        let db = TempDb::new(label);
        let store = NeighborhoodStore::open(&db.0).unwrap();
        store
            .import_directory("UserData", &root.join("UserData"), 0xff)
            .unwrap();
        let mut lot = enter_lot(&root, &store, "UserData", 5, &[], no_frames.clone()).unwrap();
        lot.wait_for_answers();
        lot.step().unwrap();
        assert_eq!(
            lot.step().unwrap_err(),
            crate::boot::StepError::Asking { tick: 2 }
        );
        lot.answer(chosen).unwrap();
        save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();
        (db, store)
    };

    // 1. Answered 3, saved before stepping, reopened with `&[]` (baseline).
    let (_db_three, store_three) = save_answered("dialog-answer-three", 3);
    let mut baseline_three =
        enter_lot(&root, &store_three, "UserData", 5, &[], no_frames.clone()).unwrap();
    for _ in 0..4 {
        baseline_three.step().unwrap();
    }
    let hash_three = baseline_three.world.hash();

    // 2. Answered 2, saved before stepping, reopened with `&[]` (contrast).
    let (_db_two, store_two) = save_answered("dialog-answer-two", 2);
    let mut baseline_two =
        enter_lot(&root, &store_two, "UserData", 5, &[], no_frames.clone()).unwrap();
    for _ in 0..4 {
        baseline_two.step().unwrap();
    }
    let hash_two = baseline_two.world.hash();
    assert_ne!(
        hash_three, hash_two,
        "tick-2 Help System answers 3 and 2 must diverge in world state"
    );

    // 3. Answered 3, saved before stepping, reopened with `answers = &[2]`:
    //    replay must apply the saved answer 3 (matching `hash_three`), NOT
    //    overwrite it with 2, and keep 2 staged in `choices_after` behind it.
    let mut reopened = enter_lot(&root, &store_three, "UserData", 5, &[2], no_frames).unwrap();
    assert!(reopened.answered);
    assert_eq!(reopened.player.queue.len(), 1);
    assert_eq!(reopened.player.queue[0].status, 3);
    assert_eq!(
        reopened
            .player
            .choices_after
            .as_ref()
            .map(|q| q.iter().map(|a| a.status).collect::<Vec<_>>()),
        Some(vec![2])
    );
    for _ in 0..4 {
        reopened.step().unwrap();
    }
    assert_eq!(
        reopened.world.hash(),
        hash_three,
        "reopening an already-answered lot with different future answers must replay the saved answer (3), not replace it with 2"
    );
    assert_eq!(
        reopened
            .player
            .choices_after
            .as_ref()
            .map(|q| q.iter().map(|a| a.status).collect::<Vec<_>>()),
        Some(vec![2])
    );

    // 4. Re-entering a saved household whose answered suspended tick
    //    registered a fire before opening its dialog must reconstruct
    //    `has_active_emergency() == true` before replay runs (even when
    //    extra caller answers are supplied).
    let db_fire = TempDb::new("dialog-answer-fire-reenter");
    let store_fire = NeighborhoodStore::open(&db_fire.0).unwrap();
    store_fire
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let mut fire_lot = enter_lot(
        &root,
        &store_fire,
        "UserData",
        5,
        &[],
        Frames::parse("none").unwrap(),
    )
    .unwrap();
    fire_lot.wait_for_answers();
    fire_lot.step().unwrap();
    assert_eq!(
        fire_lot.step().unwrap_err(),
        crate::boot::StepError::Asking { tick: 2 }
    );
    // Find a real BHAV node in the loaded install program that executes
    // `Generic Sims Call 10` (register fire) and returns immediately
    // (`on_true >= 0xfe`), so reloading via `enter_lot` replays the exact
    // same instruction from disk.
    let (owner_type, fire_tree, fire_node) = fire_lot
        .world
        .types
        .iter()
        .find_map(|(&type_idx, &guid)| {
            let &cat_idx = fire_lot.catalog.by_guid.get(&guid)?;
            let res_id = fire_lot.catalog.objects[cat_idx].resource;
            let lib = fire_lot.program.libraries.get(&res_id)?;
            lib.behaviors.iter().find_map(|(&tree_id, bhav)| {
                bhav.instructions
                    .iter()
                    .enumerate()
                    .find(|(_, ins)| {
                        ins.opcode == 1 && ins.operands[0] == 10 && ins.on_true >= 0xfe
                    })
                    .map(|(node_idx, _)| (type_idx, tree_id, node_idx as u16))
            })
        })
        .or_else(|| {
            // Fall back to any `Generic Sims Call 10` node in a loaded
            // object library on the lot.
            fire_lot.world.types.iter().find_map(|(&type_idx, &guid)| {
                let &cat_idx = fire_lot.catalog.by_guid.get(&guid)?;
                let res_id = fire_lot.catalog.objects[cat_idx].resource;
                let lib = fire_lot.program.libraries.get(&res_id)?;
                lib.behaviors.iter().find_map(|(&tree_id, bhav)| {
                    bhav.instructions
                        .iter()
                        .enumerate()
                        .find(|(_, ins)| ins.opcode == 1 && ins.operands[0] == 10)
                        .map(|(node_idx, _)| (type_idx, tree_id, node_idx as u16))
                })
            })
        })
        .expect("loaded install program has a Generic Sims Call 10 node");
    let caller = fire_lot.asking().unwrap().shown.object;
    fire_lot.asking = None;
    fire_lot.replay_view = None;
    let caller_obj = fire_lot.world.objects.get_mut(&caller).unwrap();
    caller_obj.set_countdown(-1);
    caller_obj.stack.push(sims_formats::saved_objects::Frame {
        tree: fire_tree,
        node: fire_node,
        stack_object: caller as i16,
        parameters: [0; 4].into(),
        locals: [0; 8].into(),
        primitive_state: 0,
        code_owner_type: owner_type as i16,
    });
    fire_lot.world.frame_storage.remove(&caller);
    assert_eq!(
        fire_lot.step().unwrap_err(),
        crate::boot::StepError::Asking { tick: 2 }
    );
    assert!(fire_lot.world.fires.is_empty());
    assert!(fire_lot.has_active_emergency());
    fire_lot.answer(3).unwrap();
    assert!(fire_lot.has_active_emergency());
    save_and_leave_lot(&root, &store_fire, "UserData", &mut fire_lot).unwrap();

    let reopened_fire = enter_lot(
        &root,
        &store_fire,
        "UserData",
        5,
        &[2],
        Frames::parse("none").unwrap(),
    )
    .unwrap();
    assert!(reopened_fire.answered);
    assert!(reopened_fire.world.fires.is_empty());
    assert!(
        reopened_fire.has_active_emergency(),
        "re-entering a saved lot after answering a suspended fire tick must reconstruct the emergency lock before replay"
    );
}

#[test]
fn multi_dialog_and_replay_mode_answers_preserve_queue_and_auto_answer_notices() {
    use crate::Player;
    use crate::tick::Shown;

    // 1. Explicit `Answers::replay` queue with appended choices must consume
    //    the saved replay answer first, then switch to choice-only mode so a
    //    later one-button notice auto-answers WITHOUT consuming the choice!
    let mut player = Answers::replay(&[crate::Answer::from(2)]);
    player.extend_choices_after(&[3]);
    let choice_dialog = Shown {
        tick: 1,
        object: 1,
        answers: &[2, 3],
        text_entry: false,
    };
    let one_button_notice = Shown {
        tick: 2,
        object: 1,
        answers: &[2],
        text_entry: false,
    };
    assert_eq!(player.answer(&choice_dialog).map(|a| a.status), Some(2));
    assert_eq!(
        player.answer(&one_button_notice).map(|a| a.status),
        Some(2),
        "one-button notice after drained replay queue must auto-answer without consuming choice 3"
    );
    assert_eq!(
        player.answer(&choice_dialog).map(|a| a.status),
        Some(3),
        "appended choice 3 must still be available for the next multi-button dialog"
    );
    assert_eq!(
        player.answer(&one_button_notice).map(|a| a.status),
        Some(2),
        "subsequent one-button notice must continue to auto-answer in choice mode"
    );

    // 2. Saving a lot while paused on a second dialog (`answered == false`,
    //    `replay_view.is_some()`, first answer `2` already in `saved.answers`)
    //    and reopening with `[3, 3]` must keep `2` at the front and stage
    //    `[3, 3]` behind it (`[2, 3]` instead of `[3, 3]`).
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("multi-dialog-replay-view");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();
    let mut lot = enter_lot(&root, &store, "UserData", 5, &[], no_frames.clone()).unwrap();
    // Simulate a tick paused on a second dialog after answering the first
    // dialog with `2` (`answered = false`, `replay_view = Some(...)`,
    // `player = Answers::replay([2])`).
    lot.player = Answers::replay(&[crate::Answer::from(2)]);
    lot.answered = false;
    lot.replay_view = Some((lot.view_rotation, lot.view_centre));
    save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();

    let mut reopened = enter_lot(&root, &store, "UserData", 5, &[3, 3], no_frames).unwrap();
    assert_eq!(
        reopened.player.answer(&choice_dialog).map(|a| a.status),
        Some(2),
        "first already-chosen answer must be preserved when replay_view is active"
    );
    assert_eq!(
        reopened.player.answer(&one_button_notice).map(|a| a.status),
        Some(2),
        "one-button notice after saved replay answer must auto-answer"
    );
    assert_eq!(
        reopened.player.answer(&choice_dialog).map(|a| a.status),
        Some(3),
        "second dialog must receive caller-supplied choice 3"
    );

    // 3. Interactive `push_back_answer` after reopening an explicit-replay
    //    save with `[3]` must append onto `choices_after` (NOT `queue`),
    //    so retrying `[Choice1, Notice, Choice2, Choice3]` applies
    //    `[2, 2, 3, 3]` cleanly instead of feeding `3` into `Notice`.
    let mut replay_plus_interactive = Answers::replay(&[crate::Answer::from(2)]);
    replay_plus_interactive.extend_choices_after(&[3]);
    replay_plus_interactive.push_back_answer(crate::Answer::from(3));
    assert_eq!(
        replay_plus_interactive
            .answer(&choice_dialog)
            .map(|a| a.status),
        Some(2)
    );
    assert_eq!(
        replay_plus_interactive
            .answer(&one_button_notice)
            .map(|a| a.status),
        Some(2),
        "interactive answer appended after replay+choices must NOT intercept the earlier one-button notice"
    );
    assert_eq!(
        replay_plus_interactive
            .answer(&choice_dialog)
            .map(|a| a.status),
        Some(3)
    );
    assert_eq!(
        replay_plus_interactive
            .answer(&choice_dialog)
            .map(|a| a.status),
        Some(3)
    );
}
