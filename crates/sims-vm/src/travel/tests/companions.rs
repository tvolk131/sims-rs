//! Dates and companions: refused, made, kept or taken back.

use super::*;

/// A member whose record did not name its family when the trip began
/// (the lot's load gives the word from the roster, 0x425244) still
/// leaves it on the trip.
#[test]
fn a_member_whose_record_named_no_family_leaves_it_on_a_trip() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, _) =
        goth_family_on_lot_93(&root, "travel-unnamed-family-left");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let others = nh.family_in(7).unwrap().1.members.clone();
    rewrite_envelope(&store, 5, |envelope| {
        for record in envelope.baseline.neighbors.iter_mut().flatten() {
            if others.contains(&record.guid) {
                record.person_data[PERSON_FAMILY] = 0;
            }
        }
    });
    let other = empty_family_in(&store, &mut lot, 7);
    return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(!after.families.contains_key(&other));
}

/// A family the visit leaves empty goes although another writer
/// changed something else meanwhile; one that writer moved to another
/// house, or sent on a trip of its own, is a conflict, and nothing is
/// written.
#[test]
fn a_family_moved_during_a_trip_is_not_deleted_by_its_return() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    for case in [
        "travel-family-not-moved",
        "travel-family-moved",
        "travel-family-away",
    ] {
        let moved = case != "travel-family-not-moved";
        let (store, _guard, mut lot, first, _) = goth_family_on_lot_93(&root, case);
        let other = empty_family_in(&store, &mut lot, 7);
        let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let family = nh.families.get_mut(&other).unwrap();
        match case {
            "travel-family-moved" => {
                family.house = 0;
                family.budget += 1000;
            }
            "travel-family-away" => {
                family.upgrade_to_v9();
                assert!(family.set_secondary_house(21));
            }
            _ => nh.set_family_surname(first.home_family, "Renamed"),
        }
        store.save_neighborhood("UserData", &nh).unwrap();
        let before = store.load_neighborhood("UserData").unwrap().unwrap();
        let returned =
            return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default());
        let after = store.load_neighborhood("UserData").unwrap().unwrap();
        if moved {
            assert!(matches!(
                returned,
                Err(TravelError::StaleNeighborhood { .. })
            ));
            assert_eq!(after.revision, before.revision);
            assert_eq!(after.families[&other], before.families[&other]);
        } else {
            returned.unwrap();
            assert!(!after.families.contains_key(&other));
        }
    }
}

/// A joiner whose record was deleted from the neighborhood while the
/// lot was open cannot go on: it would arrive from a record the trip's
/// commit no longer holds.
#[test]
fn a_trip_on_with_a_companion_deleted_meanwhile_is_refused() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-on-joiner-deleted");
    let (mut goth, leader_guid, outsider) = goth_and_outsider(&root, &store);
    let leader = person_with_guid(&goth.world, leader_guid).unwrap();
    ask_for_trip(&mut goth, leader, 21, 0, 30, 0);
    let departed = depart_from_request(&root, &store, "UserData", &mut goth).unwrap();
    let mut lot = departed.destination_lot;
    let leader_nid = lot.world.neighbors.first_of(leader_guid).unwrap().id;
    set_neighbor_token_count(
        &mut lot.world,
        leader_nid,
        COMPANION_TOKEN_KIND,
        outsider,
        1,
    );
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    nh.deleted_characters.insert(outsider);
    nh.deletion_epoch += 1;
    nh.deleted_at_epoch.insert(outsider, nh.deletion_epoch);
    for slot in &mut nh.neighbors {
        if slot.as_ref().is_some_and(|n| n.guid == outsider) {
            *slot = None;
        }
    }
    store.save_neighborhood("UserData", &nh).unwrap();
    let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
    ask_for_trip(&mut lot, traveler, 22, 0, 30, 0);
    let refused = travel_on_from_request(
        &root,
        &store,
        &departed.session,
        &mut lot,
        &TripDeparture::default(),
    );
    assert!(
        matches!(refused, Err(TravelError::InvalidParty(_))),
        "{refused:?}"
    );
}

/// A joiner deleted during the trip whose GUID and record a later
/// character took is refused too: the token names the one deleted.
#[test]
fn a_trip_on_with_a_companion_replaced_meanwhile_is_refused() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-on-joiner-replaced");
    let (mut goth, leader_guid, outsider) = goth_and_outsider(&root, &store);
    let leader = person_with_guid(&goth.world, leader_guid).unwrap();
    ask_for_trip(&mut goth, leader, 21, 0, 30, 0);
    let departed = depart_from_request(&root, &store, "UserData", &mut goth).unwrap();
    let mut lot = departed.destination_lot;
    let leader_nid = lot.world.neighbors.first_of(leader_guid).unwrap().id;
    set_neighbor_token_count(
        &mut lot.world,
        leader_nid,
        COMPANION_TOKEN_KIND,
        outsider,
        1,
    );
    // Deleted and replaced: the record stays where it was, under the
    // same GUID, with only the epoch of the deletion to tell.
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    nh.deletion_epoch += 1;
    nh.deleted_at_epoch.insert(outsider, nh.deletion_epoch);
    store.save_neighborhood("UserData", &nh).unwrap();
    let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
    ask_for_trip(&mut lot, traveler, 22, 0, 30, 0);
    let refused = travel_on_from_request(
        &root,
        &store,
        &departed.session,
        &mut lot,
        &TripDeparture::default(),
    );
    assert!(
        matches!(refused, Err(TravelError::InvalidParty(_))),
        "{refused:?}"
    );
}

/// A trip on may take a Sim who is not a traveler: the native handler
/// (0x4fc59c) has no travelers and reads who arrives from the
/// neighborhood, so a date the leader's kind-1 token names goes on with
/// the leader. The companion joins the trip as a departure takes one
/// who is not on its lot, not a member of the household.
#[test]
fn a_trip_on_takes_a_companion_who_did_not_travel() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-on-joiner");
    let (mut goth, leader_guid, outsider) = goth_and_outsider(&root, &store);
    let leader = person_with_guid(&goth.world, leader_guid).unwrap();
    ask_for_trip(&mut goth, leader, 21, 0, 30, 0);
    let departed = depart_from_request(&root, &store, "UserData", &mut goth).unwrap();
    assert_eq!(departed.session.travelers.len(), 1);
    let mut lot = departed.destination_lot;
    let leader_nid = lot.world.neighbors.first_of(leader_guid).unwrap().id;
    set_neighbor_token_count(
        &mut lot.world,
        leader_nid,
        COMPANION_TOKEN_KIND,
        outsider,
        1,
    );
    let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
    ask_for_trip(&mut lot, traveler, 22, 0, 30, 0);
    let on = travel_on_from_request(
        &root,
        &store,
        &departed.session,
        &mut lot,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let session = on.session;
    assert_eq!(session.destination_house, 22);
    assert_eq!(
        session
            .travelers
            .iter()
            .map(|t| (t.guid, t.is_household_member))
            .collect::<Vec<_>>(),
        [(leader_guid, true), (outsider, false)]
    );
    let joiner = &session.travelers[1];
    assert_eq!(
        joiner.neighbor_id,
        on.destination_lot
            .world
            .neighbors
            .first_of(outsider)
            .unwrap()
            .id
    );
}

/// A joiner must have a neighborhood record to arrive from: a party
/// naming a GUID the neighborhood does not hold is refused.
#[test]
fn a_trip_on_with_a_companion_who_has_no_record_is_refused() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-on-joiner-norecord");
    let (mut goth, leader_guid, _) = goth_and_outsider(&root, &store);
    let leader = person_with_guid(&goth.world, leader_guid).unwrap();
    ask_for_trip(&mut goth, leader, 21, 0, 30, 0);
    let departed = depart_from_request(&root, &store, "UserData", &mut goth).unwrap();
    let mut lot = departed.destination_lot;
    let leader_nid = lot.world.neighbors.first_of(leader_guid).unwrap().id;
    let stranger = 0x7fff_0123;
    assert!(lot.world.neighbors.first_of(stranger).is_none());
    set_neighbor_token_count(
        &mut lot.world,
        leader_nid,
        COMPANION_TOKEN_KIND,
        stranger,
        1,
    );
    let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
    ask_for_trip(&mut lot, traveler, 22, 0, 30, 0);
    let refused = travel_on_from_request(
        &root,
        &store,
        &departed.session,
        &mut lot,
        &TripDeparture::default(),
    );
    assert!(
        matches!(refused, Err(TravelError::InvalidParty(_))),
        "{refused:?}"
    );
    assert!(lot.world.trip_request.is_some(), "a refused request stays");
}

/// A companion the caller's kind-3 token names who did not travel is
/// the home lot's routine 20 (0x45087d) to find or make, and routine
/// 21's to restore from its own saved-state tokens, which the trip
/// home leaves for it. Both write into the neighborhood the return
/// commits.
#[test]
fn a_trip_home_makes_a_companion_that_stayed_behind_at_home() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "request-home-companion");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let leader_guid = nh.family_in(5).unwrap().1.members[0];
    let companion_guid = nh.family_in(7).unwrap().1.members[0];
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    assert_eq!(person_with_guid(&home.world, companion_guid), None);
    let leader = person_with_guid(&home.world, leader_guid).unwrap();
    let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
    let companion_nid = home.world.neighbors.first_of(companion_guid).unwrap().id;
    ask_for_trip(&mut home, leader, 21, 0, 30, 0);
    let departed = depart_from_request(&root, &store, "UserData", &mut home).unwrap();
    let session = departed.session;
    let mut lot = departed.destination_lot;
    let traveler = person_with_guid(&lot.world, leader_guid).unwrap();

    ask_for_trip(&mut lot, traveler, -1, 0, 30, 0);
    set_neighbor_token_count(
        &mut lot.world,
        leader_nid,
        trip::HOMEBOUND_COMPANION_KIND,
        companion_guid,
        2,
    );
    // Motive 6 (+0x7a4) at 42.
    set_neighbor_token_count(&mut lot.world, companion_nid, trip::SAVED_STATE_KIND, 1, 42);
    let returned =
        return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default()).unwrap();
    let world = &returned.home_lot.world;
    let companion = person_with_guid(world, companion_guid).expect("made at home");
    let person = world.objects[&companion].person.as_ref().unwrap();
    assert_eq!(person.motives[6], 42.0);
    assert_eq!(saved_state_tokens(world, leader_nid), []);
    assert_eq!(saved_state_tokens(world, companion_nid), []);
    assert_eq!(
        tokens_of(world, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
        [(companion_guid, 1)]
    );
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        stored_tokens(&stored, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
        [(companion_guid, 1)]
    );
    assert_eq!(
        stored_tokens(&stored, companion_nid, trip::SAVED_STATE_KIND),
        []
    );
}

/// A group trip writes no departure tokens (0x4f1ae9 makes no
/// arrival), so only the trip home's own takeback clears what its
/// routine 17 wrote. The caller's record is the persisted roster's,
/// not the one in the session the shell hands in.
#[test]
fn a_trip_home_from_a_group_trip_takes_back_its_own_tokens() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "request-home-group");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let leader_guid = members[0];
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::magic_town(
            90,
            TravelParty::Single {
                sim_guid: leader_guid,
            },
            TravelTransport::MagicHole,
        ),
    )
    .unwrap();
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let record = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
    assert!(
        record.departure_tokens.is_empty(),
        "a group trip writes none"
    );
    let session = departed.session;
    let mut lot = departed.destination_lot;
    let traveler = person_with_guid(&lot.world, leader_guid).unwrap();
    ask_for_trip(&mut lot, traveler, -1, 0, 30, 0);
    assert!(!saved_state_tokens(&lot.world, leader_nid).is_empty());

    // The shell's session names another neighbor record for the
    // caller; the persisted roster's is the one routine 20 takes from.
    let companion = members[2 % members.len()];
    let other_nid = lot.world.neighbors.first_of(members[1]).unwrap().id;
    for nid in [leader_nid, other_nid] {
        set_neighbor_token_count(
            &mut lot.world,
            nid,
            trip::HOMEBOUND_COMPANION_KIND,
            companion,
            2,
        );
    }
    let mut forged = session.clone();
    forged.travelers[0].neighbor_id = other_nid;
    let returned =
        return_from_request(&root, &store, &forged, &mut lot, &[3], Frames::default()).unwrap();
    let world = &returned.home_lot.world;
    assert_eq!(saved_state_tokens(world, leader_nid), []);
    assert_eq!(
        tokens_of(world, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
        [(companion, 1)]
    );
    assert_eq!(
        tokens_of(world, other_nid, trip::HOMEBOUND_COMPANION_KIND),
        [(companion, 2)]
    );
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        stored_tokens(&stored, leader_nid, trip::SAVED_STATE_KIND),
        []
    );
}

/// A lone traveler holding a companion's kind-1 token would have
/// routine 17 rewrite that companion's saved state too (0x45a34b), so
/// the API refuses the trip and changes nothing.
#[test]
fn a_lone_traveler_holding_a_companion_token_is_refused() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "stray-companion");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let (leader_guid, other_guid) = (members[0], members[1]);
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
    let other_nid = home.world.neighbors.first_of(other_guid).unwrap().id;
    set_neighbor_token_count(
        &mut home.world,
        leader_nid,
        COMPANION_TOKEN_KIND,
        other_guid,
        1,
    );
    set_neighbor_token_count(&mut home.world, other_nid, trip::SAVED_STATE_KIND, 3, 7);
    let rng_before = home.world.lot_rng;
    let revision_before = store
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap()
        .revision;
    // Magic Town draws the arrival minute before routine 17 runs.
    let Err(err) = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::magic_town(
            93,
            TravelParty::Single {
                sim_guid: leader_guid,
            },
            TravelTransport::MagicHole,
        ),
    ) else {
        panic!("the trip is refused");
    };
    assert!(
        matches!(&err, TravelError::InvalidParty(text) if text.contains("kind-1 token")),
        "{err:?}"
    );
    assert_eq!(saved_state_tokens(&home.world, other_nid), [(3, 7)]);
    assert_eq!(home.world.lot_rng, rng_before, "the refused trip drew");
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(stored.revision, revision_before, "the refused trip saved");
    assert_eq!(
        stored_tokens(&stored, other_nid, trip::SAVED_STATE_KIND),
        []
    );
    let after = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    assert!(
        after
            .saved_lot
            .as_deref()
            .is_none_or(|lot| decode_travel_envelope(lot).is_err()),
        "the refused trip wrote a travel envelope"
    );
}

/// The Downtown departure keeps the motives a traveler is made with
/// where routine 21 restores the saved state: a motive cut to 0 has no
/// token, so the live fraction must not come along.
#[test]
fn a_downtown_traveler_is_not_given_its_live_motives() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "motives");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let mortimer_guid = nh.family_in(5).unwrap().1.members[0];
    let mut goth =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let mortimer = person_with_guid(&goth.world, mortimer_guid).unwrap();
    let person = goth
        .world
        .objects
        .get_mut(&mortimer)
        .unwrap()
        .person
        .as_mut()
        .unwrap();
    // Token GUID 0 is motive 9: 0.75 cuts to 0, so it gets no token.
    person.motives[9] = 0.75;
    person.motives[6] = 41.9;
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut goth,
        &TravelRequest::downtown(21, mortimer_guid),
    )
    .unwrap();
    let world = &departed.destination_lot.world;
    let nid = world.neighbors.first_of(mortimer_guid).unwrap().id;
    let tokens: Vec<(u32, u16)> = world
        .neighbors
        .inventories
        .iter()
        .filter(|i| i.neighbor == nid)
        .flat_map(|i| &i.items)
        .filter(|t| t.kind == trip::SAVED_STATE_KIND)
        .map(|t| (t.guid, t.count))
        .collect();
    assert!(!tokens.iter().any(|&(guid, _)| guid == 0), "{tokens:?}");
    assert!(tokens.contains(&(1, 41)), "{tokens:?}");
    let traveler = person_with_guid(world, mortimer_guid).unwrap();
    let motives = world.objects[&traveler].person.as_ref().unwrap().motives;
    assert!(
        (motives[9] - 0.75).abs() > 0.01 && (motives[6] - 41.9).abs() > 0.01,
        "the traveler was given its live motives: {motives:?}"
    );
}

/// Going home before the middle ped marker brings the date's companion
/// in: the companion comes home as it left, and the leader's kind-1
/// token goes back with the trip.
#[test]
fn returning_before_the_date_arrives_keeps_the_companion_as_it_left() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "early-return");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let (mortimer_guid, bella_guid) = (members[0], members[1]);
    let mut goth =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let bella = person_with_guid(&goth.world, bella_guid).unwrap();
    let bella_person = goth
        .world
        .objects
        .get_mut(&bella)
        .unwrap()
        .person
        .as_mut()
        .unwrap();
    bella_person.motives[9] = 33.25;
    let bella_before = bella_person.motives;
    let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut goth,
        &TravelRequest::downtown_date(21, mortimer_guid, bella_guid),
    )
    .unwrap();
    let mut downtown = departed.destination_lot;
    assert_eq!(person_with_guid(&downtown.world, bella_guid), None);

    let returned = return_from_destination(
        &root,
        &store,
        &departed.session,
        &mut downtown,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let home = &returned.home_lot.world;
    let bella = person_with_guid(home, bella_guid).unwrap();
    assert_eq!(
        home.objects[&bella].person.as_ref().unwrap().motives,
        bella_before,
        "Bella came home with made-up motives"
    );
    assert_eq!(
        neighbor_token_count(home, mortimer_nid, COMPANION_TOKEN_KIND, bella_guid),
        0,
        "the companion's token stayed behind"
    );
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(stored_tokens(&after, mortimer_nid, COMPANION_TOKEN_KIND).is_empty());
}

/// A version 1 date's departure wrote no kind-1 token, so the marker
/// has nothing to make the companion from: resuming it makes the
/// companion on arrival, with the mutual date links, as that build did.
#[test]
fn a_tokenless_version_1_date_makes_its_companion_on_arrival() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "v1-date");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let (mortimer_guid, bella_guid) = (members[0], members[1]);
    let mut goth =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
    depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut goth,
        &TravelRequest::downtown_date(21, mortimer_guid, bella_guid),
    )
    .unwrap();

    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let mut stored = snapshot.neighborhood.clone();
    for inv in stored.inventories.iter_mut().flatten() {
        if inv.neighbor == mortimer_nid {
            inv.items.retain(|t| t.kind != COMPANION_TOKEN_KIND);
        }
    }
    let envelope = as_version(snapshot.saved_lot.as_deref().unwrap(), 1);
    store
        .save_lot_and_neighborhood_checked("UserData", 5, None, &envelope, &stored, &[])
        .unwrap()
        .unwrap();

    let resumed =
        resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let world = &resumed.destination_lot.world;
    let companion = resumed
        .session
        .travelers
        .iter()
        .find(|t| t.guid == bella_guid)
        .unwrap()
        .destination_object_id;
    assert_ne!(companion, 0, "the companion was not made");
    assert_eq!(person_with_guid(world, bella_guid), Some(companion));
    let leader = person_with_guid(world, mortimer_guid).unwrap();
    let date = |id: u16| world.objects[&id].person.as_ref().unwrap().data[PERSON_DATE];
    assert_eq!(
        (date(leader), date(companion)),
        (companion as i16, leader as i16)
    );
}
/// Routine 17 saves only a companion on the lot, so a date with an
/// outsider records the leader alone, and the abort leaves the
/// outsider's own kind-2 tokens.
#[test]
fn a_date_abort_leaves_the_tokens_of_a_companion_routine_17_did_not_save() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "outsider-abort");
    let (mut goth, mortimer_guid, outsider) = goth_and_outsider(&root, &store);
    let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
    let outsider_nid = goth.world.neighbors.first_of(outsider).unwrap().id;
    set_neighbor_token_count(&mut goth.world, outsider_nid, trip::SAVED_STATE_KIND, 3, 7);
    depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut goth,
        &TravelRequest::downtown_date(21, mortimer_guid, outsider),
    )
    .unwrap();
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let record = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
    assert_eq!(record.departure_tokens, [mortimer_nid]);

    abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        stored_tokens(&after, outsider_nid, trip::SAVED_STATE_KIND),
        [(3, 7)]
    );
    assert!(stored_tokens(&after, mortimer_nid, trip::SAVED_STATE_KIND).is_empty());
}

/// A version 1 date whose leader held the companion's token before the
/// trip: the token was the leader's own, so the companion is made on
/// arrival and the trip home leaves the token.
#[test]
fn a_version_1_date_keeps_the_leaders_own_token_through_resume_and_return() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "v1-own-token");
    let (mut goth, mortimer_guid, outsider) = goth_and_outsider(&root, &store);
    let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
    depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut goth,
        &TravelRequest::downtown_date(21, mortimer_guid, outsider),
    )
    .unwrap();
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let envelope = as_version(snapshot.saved_lot.as_deref().unwrap(), 1);
    store
        .save_lot_and_neighborhood_checked(
            "UserData",
            5,
            None,
            &envelope,
            &snapshot.neighborhood,
            &[],
        )
        .unwrap()
        .unwrap();
    let token =
        |world: &World| neighbor_token_count(world, mortimer_nid, COMPANION_TOKEN_KIND, outsider);

    let mut resumed =
        resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let companion = resumed.session.travelers[1].destination_object_id;
    assert_ne!(companion, 0, "a version 1 companion is made on arrival");
    assert_eq!(token(&resumed.destination_lot.world), 1);
    let returned = return_from_destination(
        &root,
        &store,
        &resumed.session,
        &mut resumed.destination_lot,
        &[3],
        Frames::default(),
    )
    .unwrap();
    assert_eq!(token(&returned.home_lot.world), 1, "the return took it");
}
