//! Joiners and residents across saves, second trips and concurrent writes.

use super::*;

#[test]
fn existing_offlot_resident_is_not_pulled_to_curb_on_restore() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-existing-offlot-resident-restore");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    assert!(members.len() >= 2);
    let mut lot =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    let other = person_with_guid(&lot.world, members[1]).unwrap();

    // Move an existing household resident off-lot with a single Main frame
    // (sleeping/unscheduled so its own Main does not walk it back on-lot)
    // and push `0x1004` onto the leader WITHOUT adding any new joiner.
    {
        let obj = lot.world.objects.get_mut(&other).unwrap();
        obj.position = [-16, -16, 1];
        obj.stack.truncate(1);
        obj.set_countdown(100);
    }
    push_departure_tail_frame(&mut lot, leader, true);
    assert!(lot.deferred_joiners.is_none());

    // Round-trip through `Saved`: must NOT fabricate `deferred_joiners` or
    // pull the existing off-lot resident to the curb.
    let bytes = lot.save().unwrap().encode();
    let decoded = Saved::decode(&bytes).unwrap();
    assert!(decoded.deferred_joiners.is_none());
    lot.restore(decoded).unwrap();
    assert!(lot.deferred_joiners.is_none());
    lot.world
        .objects
        .get_mut(&leader)
        .unwrap()
        .stack
        .retain(|f| f.tree_id() != 0x1004);
    lot.step_play().unwrap();
    assert!(
        !is_placed_on_lot(&lot.world, members[1]),
        "existing off-lot resident must stay off-lot after restore and tail exit"
    );
}

#[test]
fn second_solo_trip_recovers_saved_offlot_deferred_joiner_on_return() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-second-solo-trip-saved-deferred-joiner");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let home_leader = person_with_guid(&home.world, members[0]).unwrap();
    push_departure_tail_frame(&mut home, home_leader, true);
    ask_for_trip(&mut home, home_leader, 70, 0, 30, 1);
    home.world.trip_request_tail = sims_sim::TripTail::running(&home.world.objects[&home_leader]);
    let departed = depart_from_request_with(
        &root,
        &store,
        "UserData",
        &mut home,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let mut dest = departed.destination_lot;
    let joiner = nh
        .neighbors
        .iter()
        .flatten()
        .find(|n| {
            !members.contains(&n.guid)
                && n.person_data.len() > PERSON_KIND
                && n.person_data[61] != 0
                && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
        })
        .unwrap()
        .guid;
    let family = i32::from(departed.session.home_family);
    let nid = dest.world.neighbors.first_of(joiner).unwrap().id;
    let jid = Interpreter::new(&dest.program, &dest.catalog, Stream::Lot)
        .create_person(&mut dest.world, joiner)
        .unwrap();
    dest.world
        .objects
        .get_mut(&jid)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = family as i16;
    dest.world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|r| r.id == nid)
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = family as i16;
    let hf = dest
        .world
        .families
        .iter_mut()
        .find(|f| f.id == family)
        .unwrap();
    hf.members.push(joiner);
    hf.stale = true;
    let dlead = person_with_guid(&dest.world, members[0]).unwrap();
    ask_for_trip(&mut dest, dlead, -1, 0, 30, 1);
    let mut returned = return_from_request(
        &root,
        &store,
        &departed.session,
        &mut dest,
        &[3],
        Frames::default(),
    )
    .unwrap();

    // Mark all tiles with 0x20 so routine 32 creates the joiner off-lot.
    let flags_id: u16 = 8;
    let orig_flags = returned.home_lot.world.arrays[&flags_id].clone();
    for b in returned
        .home_lot
        .world
        .arrays
        .get_mut(&flags_id)
        .unwrap()
        .data
        .iter_mut()
    {
        *b |= 0x20;
    }
    let rl = person_with_guid(&returned.home_lot.world, members[0]).unwrap();
    let r32_node = {
        let f = returned.home_lot.world.objects[&rl]
            .stack
            .iter()
            .find(|f| f.tree_id() == 0x1004)
            .unwrap();
        let owner_res =
            frame_owner_resource(&returned.home_lot.catalog, &returned.home_lot.world, f).unwrap();
        let crate::program::Tree::Behavior(_, b) =
            returned.home_lot.program.tree(owner_res, 0x1004)
        else {
            panic!("missing 0x1004");
        };
        b.instructions
            .iter()
            .position(|ins| {
                ins.opcode == 1 && u16::from_le_bytes([ins.operands[0], ins.operands[1]]) == 32
            })
            .unwrap() as u16
    };
    returned
        .home_lot
        .world
        .objects
        .get_mut(&rl)
        .unwrap()
        .stack
        .last_mut()
        .unwrap()
        .node = r32_node;
    Interpreter::new(
        &returned.home_lot.program,
        &returned.home_lot.catalog,
        Stream::Global,
    )
    .step(&mut returned.home_lot.world, rl)
    .unwrap();
    let offlot_id = person_with_guid(&returned.home_lot.world, joiner).unwrap();
    assert!(!is_placed_on_lot(&returned.home_lot.world, joiner));

    // Clear the tile marks, remove the departure tail, block the ground
    // grid (`GRIDS[0] = 1`), confirm `step_play()` succeeds while keeping
    // the joiner pending, and THEN depart on a solo trip with the grid
    // still blocked!
    returned.home_lot.world.arrays.insert(flags_id, orig_flags);
    returned
        .home_lot
        .world
        .objects
        .get_mut(&rl)
        .unwrap()
        .stack
        .retain(|f| f.tree_id() != 0x1004);
    let grid_id: u16 = 3;
    let orig_grid = returned.home_lot.world.arrays[&grid_id].clone();
    for b in returned
        .home_lot
        .world
        .arrays
        .get_mut(&grid_id)
        .unwrap()
        .data
        .iter_mut()
    {
        *b = 1;
    }
    returned
        .home_lot
        .step_play()
        .expect("blocked grid must keep home lot running before second trip");
    assert!(returned.home_lot.deferred_joiners.is_some());

    let solo = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut returned.home_lot,
        &TravelRequest::downtown(21, members[0]),
    )
    .unwrap();
    let mut solo_dest = solo.destination_lot;
    let mut back = return_from_destination(
        &root,
        &store,
        &solo.session,
        &mut solo_dest,
        &[3],
        Frames::default(),
    )
    .expect("still-blocked curb must NOT prevent returning home from a second solo trip");
    assert!(
        back.home_lot.deferred_joiners.is_some(),
        "still-blocked curb must carry deferred_joiners onto the returned home lot"
    );
    assert!(!is_placed_on_lot(&back.home_lot.world, joiner));

    // Unblock the grid on the returned home lot and step once -> must place
    // the exact existing off-lot instance on-lot and clear `deferred_joiners`.
    back.home_lot.world.arrays.insert(grid_id, orig_grid);
    back.home_lot.step_play().unwrap();

    let joiner_ids: Vec<u16> = back
        .home_lot
        .world
        .people
        .iter()
        .copied()
        .filter(|id| {
            back.home_lot
                .world
                .objects
                .get(id)
                .is_some_and(|o| o.guid == joiner && o.person.is_some())
        })
        .collect();
    assert_eq!(joiner_ids, vec![offlot_id]);
    assert!(
        is_placed_on_lot(&back.home_lot.world, joiner),
        "second solo trip return must recover previously saved off-lot deferred joiner once curb clears"
    );
    assert!(back.home_lot.deferred_joiners.is_none());
}

#[test]
fn homebound_return_spawns_joiner_when_routine_32_tail_exits_without_calling_it() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-r32-tail-exits-without-calling");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let home_leader = person_with_guid(&home.world, members[0]).unwrap();

    // Push the real community-shuttle departure tree (`0x1004`), but place
    // `frame.node` at the instruction AFTER its routine-32 node so the tail
    // exits without ever executing routine 32.
    push_departure_tail_frame(&mut home, home_leader, true);
    let owner_type = home.world.objects[&home_leader]
        .stack
        .last()
        .unwrap()
        .code_owner_type as u16;
    let owner_guid = home.world.types[&owner_type];
    let owner_res = home
        .catalog
        .objects
        .iter()
        .find(|def| def.guid == owner_guid)
        .unwrap()
        .resource;
    let post_r32_node = match home.program.tree(owner_res, 0x1004) {
        crate::program::Tree::Behavior(_, b) => b
            .instructions
            .iter()
            .find(|ins| {
                ins.opcode == 1 && u16::from_le_bytes([ins.operands[0], ins.operands[1]]) == 32
            })
            .map(|ins| u16::from(ins.on_true))
            .expect("routine 32 node in community shuttle tree 0x1004"),
        _ => panic!("missing 0x1004 behavior"),
    };
    home.world
        .objects
        .get_mut(&home_leader)
        .unwrap()
        .stack
        .last_mut()
        .unwrap()
        .node = post_r32_node;
    assert!(
        frozen_tail_calls_routine_32(&home.program, &home.catalog, &home.world, members[0])
            .is_none(),
        "tail positioned after routine 32 must not report routine 32 reachable"
    );

    ask_for_trip(&mut home, home_leader, 70, 0, 30, 1);
    home.world.trip_request_tail = sims_sim::TripTail::running(&home.world.objects[&home_leader]);
    let departed = depart_from_request_with(
        &root,
        &store,
        "UserData",
        &mut home,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let session = departed.session;
    let mut lot = departed.destination_lot;

    let joiner = nh
        .neighbors
        .iter()
        .flatten()
        .find(|n| {
            !members.contains(&n.guid)
                && n.person_data.len() > PERSON_KIND
                && n.person_data[61] != 0
                && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
        })
        .unwrap()
        .guid;
    let family = i32::from(session.home_family);
    let nid = lot.world.neighbors.first_of(joiner).unwrap().id;
    let joiner_id = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
        .create_person(&mut lot.world, joiner)
        .unwrap();
    lot.world
        .objects
        .get_mut(&joiner_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = family as i16;
    lot.world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|r| r.id == nid)
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = family as i16;
    let home_family = lot
        .world
        .families
        .iter_mut()
        .find(|f| f.id == family)
        .unwrap();
    home_family.members.push(joiner);
    home_family.stale = true;

    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
    assert!(!tokens_of(&lot.world, nid, trip::SAVED_STATE_KIND).is_empty());

    let mut returned =
        return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default()).unwrap();
    assert!(
        person_with_guid(&returned.home_lot.world, joiner).is_some(),
        "joiner must arrive on the home lot when the resuming tail exits without calling routine 32"
    );
    assert!(
        tokens_of(&returned.home_lot.world, nid, trip::SAVED_STATE_KIND).is_empty(),
        "joiner's kind-2 saved-state tokens must be cleared in live world"
    );
    let stored_after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(
        stored_tokens(&stored_after, nid, trip::SAVED_STATE_KIND).is_empty(),
        "joiner's kind-2 saved-state tokens must be cleared in committed store"
    );
    // Step the returned lot so the tail exits cleanly with the joiner on-lot.
    for _ in 0..30 {
        returned.home_lot.step_play().unwrap();
    }
    assert!(person_with_guid(&returned.home_lot.world, joiner).is_some());
}

#[test]
fn concurrent_source_family_member_departure_preserves_latest_bit_3_update() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-drop-member-concurrent-bit3");
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (home_family_id, home_family_rec) = nh.family_in(5).unwrap();
    let leader_guid = home_family_rec.members[0];
    let (&source_family_id, mover_guid) = nh
        .families
        .iter()
        .find_map(|(id, fam)| {
            (*id != 0 && *id != home_family_id && fam.members.len() >= 2)
                .then(|| (id, fam.members[0]))
        })
        .expect("another multi-member family");
    // Baseline has `source_family_id` bit 3 = 0.
    nh.families.get_mut(&source_family_id).unwrap().flags &=
        !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    store.save_neighborhood("UserData", &nh).unwrap();

    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown(21, leader_guid),
    )
    .unwrap();
    let session = departed.session;
    let mut lot = departed.destination_lot;

    // On the destination lot, `mover_guid` leaves `source_family_id` and
    // joins `home_family_id`; destination `source_family_id` still has bit 3 = 0.
    let mover_nid = lot.world.neighbors.first_of(mover_guid).unwrap().id;
    lot.world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|r| r.id == mover_nid)
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = home_family_id as i16;
    lot.world
        .families
        .iter_mut()
        .find(|f| f.id == i32::from(source_family_id))
        .unwrap()
        .members
        .retain(|&g| g != mover_guid);
    let home_fam = lot
        .world
        .families
        .iter_mut()
        .find(|f| f.id == i32::from(home_family_id))
        .unwrap();
    home_fam.members.push(mover_guid);
    home_fam.stale = true;

    // A concurrent writer sets bit 3 = 1 on `source_family_id` in `latest`
    // while the household is away.
    let mut latest = store.load_neighborhood("UserData").unwrap().unwrap();
    latest.families.get_mut(&source_family_id).unwrap().flags |=
        sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    store.save_neighborhood("UserData", &latest).unwrap();

    let _returned =
        return_from_destination(&root, &store, &session, &mut lot, &[3], Frames::default())
            .unwrap();
    let committed = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(
        !committed.families[&source_family_id]
            .members
            .contains(&mover_guid),
        "source family must drop the member who joined the visiting household"
    );
    assert_ne!(
        committed.families[&source_family_id].flags
            & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0,
        "drop_members_who_left must not erase a concurrent writer's bit-3 update when baseline and destination both had bit 3 clear"
    );
}

#[test]
fn duplicate_stored_inventory_rows_all_clear_kind_2_tokens() {
    let mut stored = StoredNeighborhood {
        name: "UserData".into(),
        families: BTreeMap::new(),
        family_surnames: BTreeMap::new(),
        neighbors: Vec::new(),
        inventories: vec![
            Some(sims_formats::neighborhood::Inventory {
                neighbor: 42,
                items: vec![
                    sims_formats::neighborhood::InventoryItem {
                        kind: trip::SAVED_STATE_KIND,
                        guid: 1,
                        count: 5,
                    },
                    sims_formats::neighborhood::InventoryItem {
                        kind: 1,
                        guid: 99,
                        count: 1,
                    },
                ],
            }),
            Some(sims_formats::neighborhood::Inventory {
                neighbor: 42,
                items: vec![sims_formats::neighborhood::InventoryItem {
                    kind: trip::SAVED_STATE_KIND,
                    guid: 2,
                    count: 9,
                }],
            }),
        ],
        data: [0; 16],
        options: None,
        type_attributes: None,
        zoning: BTreeMap::new(),
        lot_rows: Vec::new(),
        made_characters: Default::default(),
        deleted_characters: BTreeSet::new(),
        deletion_epoch: 0,
        deleted_at_epoch: BTreeMap::new(),
        instance_id: 1,
        revision: 1,
    };

    clear_stored_saved_state_tokens(&mut stored, 42);
    assert!(
        stored_tokens(&stored, 42, trip::SAVED_STATE_KIND).is_empty(),
        "kind-2 tokens must be cleared from every duplicate inventory row for the neighbor"
    );
    assert_eq!(
        stored_tokens(&stored, 42, 1),
        [(99, 1)],
        "non-kind-2 tokens must be preserved"
    );
}

#[test]
fn homebound_return_clears_tokens_for_companion_who_joins_and_persists_source_bit_3_clear() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-companion-joins-homebound");
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (home_family_id, home_family_rec) = nh.family_in(5).unwrap();
    let leader_guid = home_family_rec.members[0];
    // Pick an adult human companion from another multi-member family so
    // that family survives with remaining members after the companion
    // leaves it.
    let (&source_family_id, companion_guid) = nh
        .families
        .iter()
        .find_map(|(id, fam)| {
            if *id == 0 || *id == home_family_id || fam.members.len() < 2 {
                return None;
            }
            let adult = fam.members.iter().copied().find(|&guid| {
                nh.neighbors.iter().flatten().any(|n| {
                    n.guid == guid
                        && n.person_data.len() > PERSON_KIND
                        && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
                })
            })?;
            Some((id, adult))
        })
        .expect("multi-member neighbor family with an adult");
    // Set FAMILY_FLAG_BIT_3 on the source family in the store before
    // departure so we can verify routine 4/6's clear survives travel merge.
    nh.families.get_mut(&source_family_id).unwrap().flags |=
        sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    store.save_neighborhood("UserData", &nh).unwrap();

    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown_date(21, leader_guid, companion_guid),
    )
    .unwrap();
    let session = departed.session;
    let mut lot = departed.destination_lot;
    // Wait for lot 21's ped marker (routine 19) to spawn the date companion.
    for _ in 0..220 {
        if person_with_guid(&lot.world, companion_guid).is_some() {
            break;
        }
        lot.step_play().unwrap();
    }
    assert!(person_with_guid(&lot.world, companion_guid).is_some());
    let companion_nid = lot.world.neighbors.first_of(companion_guid).unwrap().id;
    let source_id_i32 = i32::from(source_family_id);
    let home_id_i32 = i32::from(home_family_id);
    assert_ne!(
        lot.world.family_flags[&source_id_i32] & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0
    );

    // Simulate routine 4 joining the companion into the home family on the
    // destination lot: leave source family (clearing its bit 3) and join
    // home family.
    let companion_id = person_with_guid(&lot.world, companion_guid).unwrap();
    lot.world
        .objects
        .get_mut(&companion_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = home_family_id as i16;
    lot.world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|r| r.id == companion_nid)
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = home_family_id as i16;
    lot.world
        .families
        .iter_mut()
        .find(|f| f.id == source_id_i32)
        .unwrap()
        .members
        .retain(|&m| m != companion_guid);
    *lot.world.family_flags.get_mut(&source_id_i32).unwrap() &=
        !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    let home_fam = lot
        .world
        .families
        .iter_mut()
        .find(|f| f.id == home_id_i32)
        .unwrap();
    home_fam.members.push(companion_guid);
    home_fam.stale = true;

    // Request whole-family return home (mode = 1) with no resuming tail so
    // routine 17 writes kind-2 saved-state tokens for both leader and the
    // newly joined companion.
    lot.world.globals[9] = home_family_id as i16;
    let leader = person_with_guid(&lot.world, leader_guid).unwrap();
    ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
    assert!(
        !tokens_of(&lot.world, companion_nid, trip::SAVED_STATE_KIND).is_empty(),
        "routine 17 should write kind-2 tokens for the newly joined companion"
    );

    let returned =
        return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default()).unwrap();
    assert!(
        person_with_guid(&returned.home_lot.world, companion_guid).is_some(),
        "traveling companion who joined the household is spawned by home reconciliation"
    );
    assert!(
        tokens_of(
            &returned.home_lot.world,
            companion_nid,
            trip::SAVED_STATE_KIND
        )
        .is_empty(),
        "companion spawned by reconciliation must not retain stale kind-2 tokens"
    );
    let reloaded = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        reloaded.families[&source_family_id].flags
            & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0,
        "source family bit-3 clear must persist across travel merge and reload"
    );
}
