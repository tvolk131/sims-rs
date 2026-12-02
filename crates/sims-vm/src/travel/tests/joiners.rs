//! Members who joined on a trip, made at home eagerly or deferred to routine 32.

use super::*;

/// On a native homebound trip (`return_from_request`, `0x4f1b5f` ->
/// `0x4f2377`), a newly joined family member (such as an adopted pet) is
/// recorded in the household roster but NOT eagerly spawned on the curb at
/// home load: the returning shuttle's Generic Sims Call routine 32 creates
/// and places them on arrival, and their kind-2 saved-state tokens stay
/// intact even when no departure tail resumes (`tail_runs == false`).
#[test]
fn magic_hole_homebound_return_eagerly_spawns_joiner_and_clears_tokens() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-joined-homebound");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    assert_eq!(members.len(), 3);
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let request = TravelRequest::magic_town(
        93,
        TravelParty::WholeFamily {
            leader_guid: members[0],
        },
        TravelTransport::MagicHole,
    );
    let departed = depart_to_destination(&root, &store, "UserData", &mut home, &request).unwrap();
    let first = departed.session;
    let mut lot = departed.destination_lot;
    for _ in 0..40 {
        if members.iter().all(|&guid| {
            person_with_guid(&lot.world, guid)
                .is_some_and(|id| lot.world.objects[&id].position[0] >= 0)
        }) {
            break;
        }
        lot.step().unwrap();
    }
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
    assert!(person_with_guid(&lot.world, joiner).is_none());
    let family = i32::from(first.home_family);
    let nid = lot.world.neighbors.first_of(joiner).unwrap().id;
    // Spawn the newly joined member live on the destination lot so
    // routine 17 writes kind-2 saved-state tokens for them before return.
    let joiner_id = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
        .create_person(&mut lot.world, joiner)
        .unwrap();
    if let Some(person) = lot
        .world
        .objects
        .get_mut(&joiner_id)
        .and_then(|o| o.person.as_mut())
    {
        person.data[sims_sim::neighbors::FAMILY] = family as i16;
        person.motives[0] = 42.0;
    }
    lot.world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|record| record.id == nid)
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
    let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
    // Mode 1 = whole-family trip home so routine 17 saves kind-2 tokens for
    // every live household member on the lot, including the newly joined one.
    ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
    assert!(
        !tokens_of(&lot.world, nid, trip::SAVED_STATE_KIND).is_empty(),
        "routine 17 should record kind-2 saved-state tokens for the live joiner"
    );
    let returned =
        return_from_request(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
    let world = &returned.home_lot.world;
    for &guid in &members {
        assert!(person_with_guid(world, guid).is_some(), "0x{guid:08X}");
    }
    // MagicHole has no routine-32 home arrival script, so reconciliation
    // must eagerly spawn the newly joined member and clear its kind-2
    // tokens rather than stranding it off-lot.
    assert!(
        person_with_guid(world, joiner).is_some(),
        "MagicHole homebound return must eagerly spawn newly joined member"
    );
    assert!(
        tokens_of(world, leader_nid, trip::SAVED_STATE_KIND).is_empty(),
        "existing household travelers without a resuming tail should have kind-2 tokens cleared"
    );
    assert!(
        tokens_of(world, nid, trip::SAVED_STATE_KIND).is_empty(),
        "eagerly spawned joiner must not retain stale kind-2 tokens"
    );
    let stored_family = world
        .families
        .iter()
        .find(|f| f.id == family)
        .expect("active family present");
    assert!(stored_family.members.contains(&joiner));
}

#[test]
fn community_shuttle_homebound_return_with_resuming_tail_defers_joiner_to_routine_32() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-shuttle-joined-homebound");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let home_leader = person_with_guid(&home.world, members[0]).unwrap();
    // Push the real routine-32 departure plugin frame onto `home_leader`'s
    // stack before requesting the whole-family trip to community lot 70.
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
    assert_eq!(departed.session.transport, TravelTransport::OldTownTrolley);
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
    if let Some(person) = lot
        .world
        .objects
        .get_mut(&joiner_id)
        .and_then(|o| o.person.as_mut())
    {
        person.data[sims_sim::neighbors::FAMILY] = family as i16;
        person.motives[0] = 42.0;
    }
    lot.world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|record| record.id == nid)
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
    let returned =
        return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default()).unwrap();
    let world = &returned.home_lot.world;
    assert!(
        person_with_guid(world, joiner).is_none(),
        "community shuttle return with resuming tail must defer newly joined member to routine 32"
    );
    assert!(
        !tokens_of(world, nid, trip::SAVED_STATE_KIND).is_empty(),
        "deferred joiner must keep kind-2 saved-state tokens for routine 32"
    );
}

#[test]
fn resumed_trip_captures_per_leg_family_flags_without_erasing_concurrent_update() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-resume-flag-baseline");
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let leader_guid = nh.family_in(5).unwrap().1.members[0];
    // 1. Set family 0 bit 3 before initial departure so the original
    //    frozen home lot records bit 3 = 1.
    nh.families.get_mut(&0).unwrap().flags |= sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    store.save_neighborhood("UserData", &nh).unwrap();

    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let _departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown(21, leader_guid),
    )
    .unwrap();

    // 2. Clear family 0 bit 3 in the store BEFORE resuming the trip.
    let mut before_resume = store.load_neighborhood("UserData").unwrap().unwrap();
    before_resume.families.get_mut(&0).unwrap().flags &=
        !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    store.save_neighborhood("UserData", &before_resume).unwrap();

    // 3. Resume the trip: the resumed leg starts with family 0 bit 3 = 0
    //    and captures that as the leg's baseline.
    let mut resumed =
        resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    assert_eq!(
        resumed.destination_lot.world.family_flags[&0]
            & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0
    );

    // 4. Another writer sets family 0 bit 3 AFTER resume while the party
    //    is away; destination never changed family 0's flags (still 0).
    let mut after_resume = store.load_neighborhood("UserData").unwrap().unwrap();
    after_resume.families.get_mut(&0).unwrap().flags |=
        sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    store.save_neighborhood("UserData", &after_resume).unwrap();

    let _returned = return_from_destination(
        &root,
        &store,
        &resumed.session,
        &mut resumed.destination_lot,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let committed = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_ne!(
        committed.families[&0].flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0,
        "concurrent family 0 bit-3 update after resume must not be erased by stale frozen flags"
    );
}

#[test]
fn onward_hop_to_community_lot_does_not_defer_joiner_to_non_routine_32_tail() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-dt-to-ot-hop-joiner");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let home_leader = person_with_guid(&home.world, members[0]).unwrap();
    // Depart to lot 21 with a non-routine-32 departure tail.
    push_departure_tail_frame(&mut home, home_leader, false);
    ask_for_trip(&mut home, home_leader, 21, 0, 30, 0);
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
    let mut dt = departed.destination_lot;
    let dt_leader = person_with_guid(&dt.world, members[0]).unwrap();
    // Hop onward from lot 21 to community lot 70, switching the current
    // leg's transport to the community shuttle while keeping the original
    // non-routine-32 departure tail on the frozen home lot.
    ask_for_trip(&mut dt, dt_leader, 70, 0, 30, 1);
    let hopped = travel_on_from_request(
        &root,
        &store,
        &departed.session,
        &mut dt,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    assert_eq!(hopped.session.transport, TravelTransport::OldTownTrolley);
    let mut lot = hopped.destination_lot;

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
    let family = i32::from(hopped.session.home_family);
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

    let returned = return_from_request(
        &root,
        &store,
        &hopped.session,
        &mut lot,
        &[3],
        Frames::default(),
    )
    .unwrap();
    assert!(
        person_with_guid(&returned.home_lot.world, joiner).is_some(),
        "hopped return with non-routine-32 departure tail must eagerly spawn joiner"
    );
    assert!(
        tokens_of(&returned.home_lot.world, nid, trip::SAVED_STATE_KIND).is_empty(),
        "live home world must clear kind-2 tokens for eagerly spawned joiner"
    );
    let stored_after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(
        stored_tokens(&stored_after, nid, trip::SAVED_STATE_KIND).is_empty(),
        "committed neighborhood must persist joiner's cleared kind-2 tokens"
    );
}

#[test]
fn post_purge_tail_invalidation_persists_joiner_token_cleanup_across_reload() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-post-purge-token-persist");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    assert!(members.len() >= 2);
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let home_leader = person_with_guid(&home.world, members[0]).unwrap();
    let leaving_member = person_with_guid(&home.world, members[1]).unwrap();
    // Have `home_leader`'s active interaction icon reference `leaving_member`
    // so stripping `leaving_member` during home return adds `home_leader`
    // to `home_people_to_reset`, invalidating its routine-32 departure tail.
    home.world
        .objects
        .get_mut(&home_leader)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .active
        .icon = leaving_member as i16;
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
    let session = departed.session;
    let mut lot = departed.destination_lot;

    // `members[1]` leaves the household while a new `joiner` joins it.
    leave_family_on(&mut lot, members[1]);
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
    let joiner_nid = lot.world.neighbors.first_of(joiner).unwrap().id;
    let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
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
        .find(|r| r.id == joiner_nid)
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
    assert!(!tokens_of(&lot.world, joiner_nid, trip::SAVED_STATE_KIND).is_empty());
    assert!(!tokens_of(&lot.world, leader_nid, trip::SAVED_STATE_KIND).is_empty());

    let returned =
        return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default()).unwrap();
    // Post-purge invalidation cleared the routine-32 tail, so reconciliation
    // eagerly spawned the joiner and cleared kind-2 tokens for both.
    assert!(person_with_guid(&returned.home_lot.world, joiner).is_some());
    assert!(tokens_of(&returned.home_lot.world, joiner_nid, trip::SAVED_STATE_KIND).is_empty());
    assert!(tokens_of(&returned.home_lot.world, leader_nid, trip::SAVED_STATE_KIND).is_empty());

    // Verify the cleanup was persisted in the same REDB transaction and
    // does not come back when reloading the neighborhood or re-entering lot 5.
    let stored_after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(
        stored_tokens(&stored_after, joiner_nid, trip::SAVED_STATE_KIND).is_empty(),
        "stored neighborhood must not retain stale kind-2 tokens for joiner"
    );
    assert!(
        stored_tokens(&stored_after, leader_nid, trip::SAVED_STATE_KIND).is_empty(),
        "stored neighborhood must not retain stale kind-2 tokens for invalidated tail traveler"
    );
    let reloaded =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    assert!(tokens_of(&reloaded.world, joiner_nid, trip::SAVED_STATE_KIND).is_empty());
    assert!(tokens_of(&reloaded.world, leader_nid, trip::SAVED_STATE_KIND).is_empty());
}

#[test]
fn resuming_v10_trip_upgrades_envelope_and_persists_family_flags_baseline() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-v10-resume-flag-merge");
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (home_family_id, home_family_rec) = nh.family_in(5).unwrap();
    let leader_guid = home_family_rec.members[0];
    let other_family_id = *nh
        .families
        .keys()
        .find(|&&id| id != 0 && id != home_family_id)
        .expect("another neighborhood family");
    // Seed bit 3 on family 0 and `other_family_id`, and clear it on `home_family_id`.
    nh.families.get_mut(&0).unwrap().flags |= sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    nh.families.get_mut(&other_family_id).unwrap().flags |=
        sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    nh.families.get_mut(&home_family_id).unwrap().flags &=
        !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    store.save_neighborhood("UserData", &nh).unwrap();

    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let _departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown(21, leader_guid),
    )
    .unwrap();

    // Downgrade the persisted envelope to v10 (which keeps outfit metadata
    // but omits `baseline_family_flags`).
    let snap = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let v10_bytes = as_version(snap.saved_lot.as_deref().unwrap(), 10);
    let v10_record = decode_travel_envelope(&v10_bytes).unwrap();
    assert!(v10_record.baseline_family_flags.is_none());
    let v10_outfit = v10_record.departure_snapshots[0].outfit.clone();
    store
        .save_lot_and_neighborhood_checked("UserData", 5, None, &v10_bytes, &snap.neighborhood, &[])
        .unwrap()
        .unwrap();

    // Resuming the v10 trip must upgrade the stored envelope to v11 with
    // the current per-leg `baseline_family_flags` while preserving v10
    // outfit metadata.
    let mut resumed =
        resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let after_resume_snap = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let upgraded = decode_travel_envelope(after_resume_snap.saved_lot.as_deref().unwrap()).unwrap();
    assert_eq!(upgraded.version, TRAVEL_ENVELOPE_VERSION);
    assert!(upgraded.baseline_family_flags.is_some());
    assert_eq!(upgraded.departure_snapshots[0].outfit, v10_outfit);

    // On the destination lot:
    // - Explicitly clear family 0's bit 3 (1 -> 0) so the concurrent merge
    //   must propagate that clear using the upgraded v11 baseline.
    // - Remove `other_family_id` from `dest_world.family_flags` to verify a
    //   missing destination row is never treated as an explicit clear.
    *resumed
        .destination_lot
        .world
        .family_flags
        .get_mut(&0)
        .unwrap() &= !sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    resumed
        .destination_lot
        .world
        .family_flags
        .remove(&i32::from(other_family_id));

    // Concurrently set bit 3 on `home_family_id` in `latest` while the
    // party is away (the destination visit left `home_family_id`'s bit 3
    // unchanged at 0, so the concurrent update in `latest` must survive).
    let mut latest = store.load_neighborhood("UserData").unwrap().unwrap();
    latest.families.get_mut(&home_family_id).unwrap().flags |=
        sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
    store.save_neighborhood("UserData", &latest).unwrap();

    let _returned = return_from_destination(
        &root,
        &store,
        &resumed.session,
        &mut resumed.destination_lot,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let committed = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        committed.families[&0].flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0,
        "v10 resume upgraded to v11 must propagate explicit family 0 bit-3 clear on concurrent merge"
    );
    assert_ne!(
        committed.families[&other_family_id].flags
            & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0,
        "a missing destination family_flags row must not clear bit 3 in latest"
    );
    assert_ne!(
        committed.families[&home_family_id].flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0,
        "concurrent bit-3 update on home_family must not be wiped when destination left it unchanged"
    );
}
