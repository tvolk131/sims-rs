//! Trips that go on, and family members who leave or join on a trip.

use super::*;

/// A destination's Go Somewhere Else (routine 17 for another
/// destination) carries the trip on: the next lot boots with the
/// traveler restored from the tokens routine 17 wrote, the family is
/// away there, and the trip keeps its frozen home lot, so the trip home
/// from the second destination resumes it. The first destination's
/// handle and session stop working.
#[test]
fn a_trip_goes_on_from_one_destination_to_another() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-on");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let leader_guid = nh.family_in(5).unwrap().1.members[0];
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let home_ticks = home.ticks;
    let leader = person_with_guid(&home.world, leader_guid).unwrap();
    let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
    ask_for_trip(&mut home, leader, 21, 0, 30, 0);
    let departed = depart_from_request(&root, &store, "UserData", &mut home).unwrap();
    let first = departed.session;
    let mut downtown = departed.destination_lot;
    let traveler = person_with_guid(&downtown.world, leader_guid).unwrap();

    // A request for the lot it is on, or one the shell cannot carry
    // out, stays.
    ask_for_trip(&mut downtown, traveler, 21, 0, 30, 0);
    let err = travel_on_from_request(
        &root,
        &store,
        &first,
        &mut downtown,
        &TripDeparture::default(),
    )
    .unwrap_err();
    assert!(
        matches!(err, TravelError::SameHouse { house: 21 }),
        "{err:?}"
    );
    downtown.cancel_trip_request().unwrap();

    // What is spent on the first destination stays spent.
    let downtown_funds = downtown.world.budget.funds - 120;
    downtown.world.set_funds(downtown_funds).unwrap();
    ask_for_trip(&mut downtown, traveler, 58, 0, 15, 0);
    let saved = downtown.world.trip_request.clone().unwrap().saved;
    assert_eq!(saved, [leader_nid]);
    let on = travel_on_from_request(
        &root,
        &store,
        &first,
        &mut downtown,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    assert_eq!(downtown.world.trip_request, None);
    assert_eq!(downtown.loaded, [0u8; 32]);
    let second = on.session.clone();
    assert_ne!(second.trip_id, first.trip_id);
    assert_eq!(second.destination_house, 58);
    assert_eq!(second.destination, TravelDestination::OldTown);
    assert_eq!(second.home_house, first.home_house);
    assert_eq!(second.departure_ticks, first.departure_ticks);
    assert_eq!(second.funds_at_arrival, downtown_funds);
    assert_eq!(second.travelers.len(), 1);
    assert_eq!(second.travelers[0].guid, leader_guid);
    assert_eq!(
        second.travelers[0].home_object_id,
        first.travelers[0].home_object_id
    );
    let mut old_town = on.destination_lot;
    assert_eq!(old_town.load.house, 58);
    assert!(person_with_guid(&old_town.world, leader_guid).is_some());
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(stored.families[&first.home_family].secondary_house(), 58);
    assert_eq!(
        inspect_active_trip(&store, "UserData", first.home_house).unwrap(),
        Some(second.clone())
    );

    // The first leg's session and handle are spent.
    assert!(
        return_from_destination(
            &root,
            &store,
            &first,
            &mut downtown,
            &[3],
            Frames::default()
        )
        .is_err()
    );

    let traveler = person_with_guid(&old_town.world, leader_guid).unwrap();
    ask_for_trip(&mut old_town, traveler, -1, 0, 30, 0);
    let returned = return_from_request(
        &root,
        &store,
        &second,
        &mut old_town,
        &[3],
        Frames::default(),
    )
    .unwrap();
    assert_eq!(returned.home_lot.load.house, first.home_house);
    assert_eq!(returned.home_lot.ticks, home_ticks);
    assert!(person_with_guid(&returned.home_lot.world, leader_guid).is_some());
    assert_eq!(returned.report.destination_house, 58);
    assert_eq!(saved_state_tokens(&returned.home_lot.world, leader_nid), []);
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(stored.families[&first.home_family].secondary_house(), 0);
    assert_eq!(
        inspect_active_trip(&store, "UserData", first.home_house).unwrap(),
        None
    );
}

/// Go Somewhere Else for one member of a whole family asks in mode 0
/// and takes that member alone. The others stay with the lot: their
/// state goes into the neighborhood as the lot is left (0x4fc59c saves
/// it, 0x428843), their inventories are left as they are, and they
/// leave the trip. The traveler arrives alone (family 0), and the
/// arrival sets the clock from its tokens (0x4f1ae9 → 0x46d86f). Back
/// home the members who stayed are where the home lot froze them,
/// attached from their records again.
#[test]
fn a_member_goes_on_alone_and_the_family_stays() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) = goth_family_on_lot_93(&root, "travel-on-alone");
    let frozen = Saved::decode(
        &decode_travel_envelope(
            store
                .load_lot_snapshot("UserData", first.home_house)
                .unwrap()
                .unwrap()
                .saved_lot
                .as_deref()
                .unwrap(),
        )
        .unwrap()
        .frozen_home_bytes,
    )
    .unwrap();
    let frozen_place = |guid: u32| {
        let id = person_with_guid(&frozen.world, guid).unwrap();
        frozen.world.objects[&id].position
    };
    let stayer = members[1];
    let stayer_id = person_with_guid(&lot.world, stayer).unwrap();
    let stayer_nid = lot.world.neighbors.first_of(stayer).unwrap().id;
    // A persistent word (a skill, 0x423827's table) the stayer gained
    // on the lot, and a saved-state token nothing has read yet.
    lot.world
        .objects
        .get_mut(&stayer_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[2] = 777;
    set_neighbor_token_count(&mut lot.world, stayer_nid, trip::SAVED_STATE_KIND, 9, 4);

    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
    let clock = trip::arrival_clock(
        lot.world.globals[GLOBAL_HOURS],
        lot.world.globals[GLOBAL_MINUTES],
        0,
        30,
        false,
    );
    ask_for_trip(&mut lot, leader, 21, 0, 30, 0);
    assert_eq!(lot.world.trip_request.as_ref().unwrap().saved, [leader_nid]);
    let on = travel_on_from_request(
        &root,
        &store,
        &first,
        &mut lot,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let second = on.session.clone();
    let mut downtown = on.destination_lot;
    assert_eq!(second.destination_house, 21);
    assert_eq!(
        second.travelers.iter().map(|t| t.guid).collect::<Vec<_>>(),
        [members[0]]
    );
    assert_eq!(downtown.load.family, 0, "the traveler arrives alone");
    for &guid in &members[1..] {
        assert!(person_with_guid(&downtown.world, guid).is_none());
    }
    assert_eq!(
        (
            downtown.world.globals[GLOBAL_HOURS],
            downtown.world.globals[GLOBAL_MINUTES]
        ),
        clock,
        "the arrival sets the clock from the traveler's tokens"
    );
    assert_eq!(
        tokens_of(&downtown.world, leader_nid, trip::SAVED_STATE_KIND)
            .iter()
            .filter(
                |&&(guid, _)| guid == trip::ARRIVAL_HOUR_GUID || guid == trip::ARRIVAL_MINUTE_GUID
            )
            .count(),
        0,
        "the arrival took the clock tokens"
    );
    assert_eq!(
        downtown.world.neighbors.first_of(stayer).unwrap().data[2],
        777
    );
    assert_eq!(
        tokens_of(&downtown.world, stayer_nid, trip::SAVED_STATE_KIND),
        [(9, 4)],
        "the stayer's inventory is left as it was"
    );
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(stored.families[&first.home_family].secondary_house(), 21);

    let traveler = person_with_guid(&downtown.world, members[0]).unwrap();
    ask_for_trip(&mut downtown, traveler, -1, 0, 30, 0);
    let returned = return_from_request(
        &root,
        &store,
        &second,
        &mut downtown,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let world = &returned.home_lot.world;
    assert_eq!(
        returned
            .report
            .returning_travelers
            .iter()
            .map(|&(guid, _)| guid)
            .collect::<Vec<_>>(),
        [members[0]]
    );
    for &guid in &members[1..] {
        let id = person_with_guid(world, guid).expect("the member who stayed is home");
        assert_eq!(world.objects[&id].position, frozen_place(guid));
    }
    let id = person_with_guid(world, stayer).unwrap();
    assert_eq!(
        world.objects[&id].person.as_ref().unwrap().data[2],
        777,
        "attached from the record the hop wrote"
    );
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(stored.families[&first.home_family].secondary_house(), 0);
}

/// A family arrival makes every member of the family (0x4f2253 ..
/// 0x4f235c), not only those who traveled: after one member went on
/// alone, that member's whole-family trip on (mode 1) brings the
/// members who stayed on the earlier lot back from their records, and
/// they join the trip, so the trip home brings all of them.
#[test]
fn a_family_arrival_makes_the_members_left_on_another_lot() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-on-family-again");
    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    ask_for_trip(&mut lot, leader, 21, 0, 30, 0);
    let on = travel_on_from_request(
        &root,
        &store,
        &first,
        &mut lot,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let second = on.session.clone();
    let mut downtown = on.destination_lot;
    assert_eq!(second.travelers.len(), 1);

    let traveler = person_with_guid(&downtown.world, members[0]).unwrap();
    ask_for_trip(&mut downtown, traveler, 93, 0, 30, 1);
    let on = travel_on_from_request(
        &root,
        &store,
        &second,
        &mut downtown,
        &TripDeparture {
            transport: Some(TravelTransport::MagicHole),
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let third = on.session.clone();
    let magic = on.destination_lot;
    assert_eq!(magic.load.family, first.home_family);
    assert_eq!(
        third.travelers.iter().map(|t| t.guid).collect::<Vec<_>>(),
        members,
        "every member, in the family's order"
    );
    for traveler in &third.travelers {
        assert!(traveler.is_household_member);
        assert_eq!(
            person_with_guid(&magic.world, traveler.guid),
            Some(traveler.destination_object_id)
        );
    }
    // The arrival markers bring every member in, those made from
    // their records too.
    let mut magic = magic;
    let on_lot = |lot: &Lot| {
        third.travelers.iter().all(|t| {
            let position = lot.world.objects[&t.destination_object_id].position;
            crate::placement::on_lot([position[0], position[1]])
        })
    };
    for _ in 0..600 {
        if on_lot(&magic) {
            break;
        }
        magic.step_play().unwrap();
    }
    assert!(on_lot(&magic), "every member reached the lot");
    let returned =
        return_from_destination(&root, &store, &third, &mut magic, &[3], Frames::default())
            .unwrap();
    let mut home: Vec<u32> = returned
        .report
        .returning_travelers
        .iter()
        .map(|&(guid, _)| guid)
        .collect();
    home.sort_unstable();
    let mut expected = members.clone();
    expected.sort_unstable();
    assert_eq!(home, expected);
}

/// A member who leaves the family on the visited lot is no member when
/// the trip comes home: the native trip saves the neighborhood from the
/// live families (0x4fc59c → 0x428843 → 0x4286a0), so the household's
/// roster loses it, and the home lot, which makes the family's members,
/// does not bring it back. Its record stays in the neighborhood.
#[test]
fn a_member_who_leaves_the_family_on_a_trip_does_not_come_home() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-leave-family-home");
    let leaver = members[2];
    leave_family_on(&mut lot, leaver);
    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    ask_for_trip(&mut lot, leader, -1, 0, 30, 1);
    let returned =
        return_from_request(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
    let mut home: Vec<u32> = returned
        .report
        .returning_travelers
        .iter()
        .map(|&(guid, _)| guid)
        .collect();
    home.sort_unstable();
    let mut expected = members[..2].to_vec();
    expected.sort_unstable();
    assert_eq!(home, expected, "the member who left does not come home");
    assert!(person_with_guid(&returned.home_lot.world, leaver).is_none());
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        stored.families[&first.home_family].members,
        members[..2].to_vec()
    );
    let record = stored
        .neighbors
        .iter()
        .flatten()
        .find(|n| n.guid == leaver)
        .expect("the neighborhood keeps the record");
    assert_eq!(record.person_data[sims_sim::neighbors::FAMILY], 0);
}

/// The roster a visit changed reaches the neighborhood with a trip on
/// too, so a later family arrival (0x4f2253, which makes every member
/// of the family) does not make again a member who left the family on
/// an earlier lot.
#[test]
fn a_family_arrival_does_not_remake_a_member_who_left_the_family() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-leave-family-on");
    let leaver = members[2];
    leave_family_on(&mut lot, leaver);
    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    ask_for_trip(&mut lot, leader, 21, 0, 30, 0);
    let on = travel_on_from_request(
        &root,
        &store,
        &first,
        &mut lot,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let second = on.session.clone();
    let mut downtown = on.destination_lot;
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        stored.families[&first.home_family].members,
        members[..2].to_vec()
    );

    let traveler = person_with_guid(&downtown.world, members[0]).unwrap();
    ask_for_trip(&mut downtown, traveler, 93, 0, 30, 1);
    let on = travel_on_from_request(
        &root,
        &store,
        &second,
        &mut downtown,
        &TripDeparture {
            transport: Some(TravelTransport::MagicHole),
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    assert_eq!(
        on.session
            .travelers
            .iter()
            .map(|t| t.guid)
            .collect::<Vec<_>>(),
        members[..2],
        "the members the family has now"
    );
    assert!(person_with_guid(&on.destination_lot.world, leaver).is_none());

    // Home does not make it either: its person frozen there goes.
    let third = on.session.clone();
    let mut magic = on.destination_lot;
    let returned =
        return_from_destination(&root, &store, &third, &mut magic, &[3], Frames::default())
            .unwrap();
    assert!(person_with_guid(&returned.home_lot.world, leaver).is_none());
    for &guid in &members[..2] {
        assert!(person_with_guid(&returned.home_lot.world, guid).is_some());
    }
}

/// A traveler who left the family on the lot and goes on as the
/// leader's date goes as one who is not a member: the next leg's
/// envelope says so, and an abort does not bring it home.
#[test]
fn a_former_member_goes_on_as_a_date_and_an_abort_leaves_it() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-leaver-date-abort");
    let leaver = members[2];
    leave_family_on(&mut lot, leaver);
    let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
    set_neighbor_token_count(&mut lot.world, leader_nid, COMPANION_TOKEN_KIND, leaver, 1);
    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    ask_for_trip(&mut lot, leader, 21, 0, 30, 0);
    let on = travel_on_from_request(
        &root,
        &store,
        &first,
        &mut lot,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    assert_eq!(
        on.session
            .travelers
            .iter()
            .map(|t| (t.guid, t.is_household_member))
            .collect::<Vec<_>>(),
        [(members[0], true), (leaver, false)]
    );
    let aborted = abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let world = &aborted.home_lot.world;
    assert!(person_with_guid(world, leaver).is_none());
    assert!(person_with_guid(world, members[0]).is_some());
}

/// A traveler who left the family and whom the caller's kind-3 token
/// names does not come home as a member, so the token stays for the
/// home lot's routine 20, which finds or makes it there.
#[test]
fn a_former_member_the_trip_home_asks_for_is_brought_home_by_routine_20() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-leaver-homebound");
    let leaver = members[2];
    leave_family_on(&mut lot, leaver);
    let leader_nid = lot.world.neighbors.first_of(members[0]).unwrap().id;
    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    ask_for_trip(&mut lot, leader, -1, 0, 30, 0);
    set_neighbor_token_count(
        &mut lot.world,
        leader_nid,
        trip::HOMEBOUND_COMPANION_KIND,
        leaver,
        2,
    );
    let returned =
        return_from_request(&root, &store, &first, &mut lot, &[3], Frames::default()).unwrap();
    let world = &returned.home_lot.world;
    assert!(
        person_with_guid(world, leaver).is_some(),
        "routine 20 brings it home"
    );
    assert_eq!(
        tokens_of(world, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
        [(leaver, 1)]
    );
}

/// A Sim who joined the family on the trip and stayed on the lot is a
/// member the home lot makes (0x4f2253) from its record.
#[test]
fn a_member_who_joined_the_family_on_a_trip_is_made_at_home() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-joined-family");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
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
    // The routine 6 inverse: into the family's roster, its record's
    // family word naming the family.
    let family = i32::from(first.home_family);
    let nid = lot.world.neighbors.first_of(joiner).unwrap().id;
    lot.world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|record| record.id == nid)
        .unwrap()
        .data[sims_sim::neighbors::FAMILY] = family as i16;
    let home = lot
        .world
        .families
        .iter_mut()
        .find(|f| f.id == family)
        .unwrap();
    home.members.push(joiner);
    home.stale = true;

    let leader = person_with_guid(&lot.world, members[0]).unwrap();
    ask_for_trip(&mut lot, leader, 21, 0, 30, 0);
    let on = travel_on_from_request(
        &root,
        &store,
        &first,
        &mut lot,
        &TripDeparture {
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    let mut downtown = on.destination_lot;
    let returned = return_from_destination(
        &root,
        &store,
        &on.session,
        &mut downtown,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let world = &returned.home_lot.world;
    for &guid in members.iter().chain([&joiner]) {
        assert!(person_with_guid(world, guid).is_some(), "0x{guid:08X}");
    }
}
