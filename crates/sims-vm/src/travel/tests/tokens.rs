//! Departure tokens, the arrival clock, and trip requests with their tails.

use super::*;

/// Only a trip whose departure wrote saved-state tokens takes kind-2
/// tokens back out: a trip to a residential Magic Town lot has no
/// native arrival and writes none, so the abort leaves the ones the
/// leader already held.
#[test]
fn a_trip_that_wrote_no_tokens_leaves_the_travelers_saved_state() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "no-tokens");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let leader_guid = nh.family_in(5).unwrap().1.members[0];
    let mut goth =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let leader_nid = goth.world.neighbors.first_of(leader_guid).unwrap().id;
    set_neighbor_token_count(&mut goth.world, leader_nid, trip::SAVED_STATE_KIND, 3, 7);
    depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut goth,
        &TravelRequest::magic_town(
            90,
            TravelParty::WholeFamily { leader_guid },
            TravelTransport::MagicHole,
        ),
    )
    .unwrap();
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let envelope = snapshot.saved_lot.as_deref().unwrap();
    assert_eq!(envelope[4..8], TRAVEL_ENVELOPE_VERSION.to_le_bytes());
    let record = decode_travel_envelope(envelope).unwrap();
    assert_eq!(record.arrival, ArrivalFamily::Group);
    assert!(
        record.departure_tokens.is_empty(),
        "a trip with no native arrival writes none"
    );

    abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        stored_tokens(&after, leader_nid, trip::SAVED_STATE_KIND),
        [(3, 7)],
        "the abort took a token the trip never wrote"
    );
}

/// The arrival times the destinations' travel trees pass routine 17:
/// fixed delays for Downtown, Studio Town and Old Town, and for Vacation
/// Island and Magic Town one lot draw below 41 that lands on 13:00 to
/// 13:20 or 14:40 to 14:59. A fixed delay draws nothing.
#[test]
fn arrival_times_follow_the_travel_trees() {
    let mut rng = sims_core::GameRng::from_state(0x1234_5678);
    for (destination, time) in [
        (TravelDestination::Downtown, (0, 30)),
        (TravelDestination::StudioTown, (0, 30)),
        (TravelDestination::OldTown, (0, 15)),
    ] {
        assert_eq!(arrival_time(destination, &mut rng), time);
    }
    assert_eq!(rng.state(), 0x1234_5678, "a fixed delay draws nothing");
    let (mut early, mut late) = (false, false);
    for state in 0..200u32 {
        for destination in [
            TravelDestination::VacationIsland,
            TravelDestination::MagicTown,
        ] {
            let mut rng = sims_core::GameRng::from_state(state);
            let draw = (sims_core::GameRng::from_state(state).next_u32() % 41) as i16;
            let time = arrival_time(destination, &mut rng);
            assert_eq!(rng.state(), {
                let mut once = sims_core::GameRng::from_state(state);
                once.next_u32();
                once.state()
            });
            if draw >= 20 {
                assert_eq!(time, (13, draw - 20));
                early = true;
            } else {
                assert_eq!(time, (14, draw + 40));
                late = true;
            }
        }
    }
    assert!(early && late);
}

/// Every destination with a native arrival writes the travelers'
/// tokens on departure, as its travel tree's routine 17 does: the
/// whole family to Vacation Island and Old Town (mode 1), a lone
/// traveler to Studio Town and a Magic Town community lot (mode 0).
/// The leader's arrival clock tokens (kind 2, GUIDs 7 and 8) hold the
/// arrival time the tree passed added to the clock (taken as the time
/// itself for house 40, 0x45a785), and the return takes every token
/// back out.
#[test]
fn every_destination_with_an_arrival_writes_the_departure_tokens() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "all-destinations");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let leader_guid = members[0];
    let trips = [
        (
            TravelRequest::vacation(40, leader_guid, VacationAccommodation::None),
            members.len(),
        ),
        (TravelRequest::old_town(58, leader_guid), members.len()),
        (TravelRequest::studio_town(81, leader_guid), 1),
        (
            TravelRequest::magic_town(
                93,
                TravelParty::Single {
                    sim_guid: leader_guid,
                },
                TravelTransport::MagicHole,
            ),
            1,
        ),
    ];
    for (request, travelers) in trips {
        let house = request.destination_house;
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
        let destination = TravelDestination::classify(house, &nh.zoning).unwrap();
        let (hour, minute) = arrival_time(destination, &mut home.world.lot_rng.clone());
        let clock = trip::arrival_clock(
            home.world.globals[GLOBAL_HOURS],
            home.world.globals[GLOBAL_MINUTES],
            hour,
            minute,
            house == 40,
        );
        let departed =
            depart_to_destination(&root, &store, "UserData", &mut home, &request).unwrap();
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let record = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
        assert_eq!(
            record.departure_tokens.len(),
            travelers,
            "house {house}: one traveler's tokens each"
        );
        let stored = store.load_neighborhood("UserData").unwrap().unwrap();
        let leader_tokens = stored_tokens(&stored, leader_nid, trip::SAVED_STATE_KIND);
        for (guid, count) in [
            (trip::ARRIVAL_HOUR_GUID, clock.0),
            (trip::ARRIVAL_MINUTE_GUID, clock.1),
        ] {
            // A count of 0 adds no token (0x41f38d).
            let held = leader_tokens
                .iter()
                .find(|&&(g, _)| g == guid)
                .map_or(0, |&(_, c)| c);
            assert_eq!(
                held, count as u16,
                "house {house}: clock token {guid} in {leader_tokens:?}"
            );
        }
        let world = &departed.destination_lot.world;
        for &nid in &record.departure_tokens {
            let tokens = saved_state_tokens(world, nid);
            assert!(!tokens.is_empty(), "house {house}: neighbor {nid} has none");
        }
        let mut lot = departed.destination_lot;
        let returned = return_from_destination(
            &root,
            &store,
            &departed.session,
            &mut lot,
            &[3],
            Frames::default(),
        )
        .unwrap();
        for &nid in &record.departure_tokens {
            assert_eq!(
                saved_state_tokens(&returned.home_lot.world, nid),
                [],
                "house {house}: the return left neighbor {nid}'s tokens"
            );
        }
    }
}

/// Routine 17's saved-state tokens (kind 2) across a whole-family trip
/// to a Magic Town community lot and back:
///
/// 1. The departure writes each traveler's motives 9, 6, 5, 15, 7, 8
///    and 14 cut toward zero (GUIDs 0 to 6; a motive cut to 0 gets no
///    token), and member 0's inventory gets the arrival clock (GUIDs 7
///    and 8, 0x45a785), in the world and in the stored neighborhood.
/// 2. The arrival (0x4f1ae9, family path 0x4f22b5) takes member 0's
///    clock tokens out as soon as it is made and sets the clock to them
///    (0x46d86f); the stored neighborhood keeps them.
/// 3. The middle ped marker's routine 21 (0x45098a) restores the rest
///    as it places each traveler. A motive with no token keeps the
///    value the traveler was made with.
/// 4. The return brings the motives the travelers have on the
///    destination home and takes every kind-2 token back out, the clock
///    included.
#[test]
fn saved_motives_and_the_arrival_clock_go_there_and_back() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "round-trip-tokens");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    // Token GUID → motive, as 0x45a40a writes them (+0x7b0, +0x7a4,
    // +0x7a0, +0x7c8, +0x7a8, +0x7ac and +0x7c4, the motives starting at
    // +0x78c), written out apart from `trip::SAVED_STATE`.
    let saved_motives = || {
        [
            (0u32, 9usize),
            (1, 6),
            (2, 5),
            (3, 15),
            (4, 7),
            (5, 8),
            (6, 14),
        ]
        .into_iter()
    };
    // Distinct motives with a fraction, some negative; member 2's motive
    // 5 (GUID 2) is 0.6, which cuts to 0.
    let mut expected = Vec::new();
    for (k, &guid) in members.iter().enumerate() {
        let id = person_with_guid(&home.world, guid).unwrap();
        let person = home
            .world
            .objects
            .get_mut(&id)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        let mut tokens = Vec::new();
        for (i, (token, motive)) in saved_motives().enumerate() {
            let value = (k as f32) * 11.0 + (i as f32) * 9.0 - 40.0 + 0.6;
            person.motives[motive] = value;
            let cut = trip::ftol_word(value);
            if cut != 0 {
                tokens.push((token, cut as u16));
            }
        }
        expected.push(tokens);
    }
    assert!(
        !expected[2].iter().any(|&(guid, _)| guid == 2),
        "member 2's motive 5 cuts to 0"
    );
    let destination = TravelDestination::MagicTown;
    let (hour, minute) = arrival_time(destination, &mut home.world.lot_rng.clone());
    let clock = trip::arrival_clock(
        home.world.globals[GLOBAL_HOURS],
        home.world.globals[GLOBAL_MINUTES],
        hour,
        minute,
        false,
    );
    expected[0].push((trip::ARRIVAL_HOUR_GUID, clock.0 as u16));
    expected[0].push((trip::ARRIVAL_MINUTE_GUID, clock.1 as u16));

    let request = TravelRequest::magic_town(
        93,
        TravelParty::WholeFamily {
            leader_guid: members[0],
        },
        TravelTransport::MagicHole,
    );
    let departed = depart_to_destination(&root, &store, "UserData", &mut home, &request).unwrap();
    let mut lot = departed.destination_lot;
    let nids: Vec<i16> = members
        .iter()
        .map(|&guid| lot.world.neighbors.first_of(guid).unwrap().id)
        .collect();
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        (
            lot.world.globals[GLOBAL_HOURS],
            lot.world.globals[GLOBAL_MINUTES]
        ),
        clock,
        "the arrival sets the clock from member 0's tokens"
    );
    for (k, &nid) in nids.iter().enumerate() {
        let arrived: Vec<(u32, u16)> = expected[k]
            .iter()
            .copied()
            .filter(|&(guid, _)| {
                guid != trip::ARRIVAL_HOUR_GUID && guid != trip::ARRIVAL_MINUTE_GUID
            })
            .collect();
        assert_eq!(
            saved_state_tokens(&lot.world, nid),
            arrived,
            "member {k}'s departure tokens, less the clock the arrival took"
        );
        assert_eq!(
            stored_tokens(&stored, nid, trip::SAVED_STATE_KIND),
            expected[k],
            "member {k}'s stored tokens"
        );
    }
    let made: Vec<[f32; 16]> = members
        .iter()
        .map(|&guid| {
            let id = person_with_guid(&lot.world, guid).unwrap();
            lot.world.objects[&id].person.as_ref().unwrap().motives
        })
        .collect();

    let on_lot = |world: &World| {
        members.iter().all(|&guid| {
            let id = person_with_guid(world, guid).unwrap();
            world.objects[&id].position[0] >= 0
        })
    };
    let mut ticks = 0;
    while !on_lot(&lot.world) {
        assert!(ticks < 40, "the marker placed nobody in 40 ticks");
        lot.step_play().unwrap();
        ticks += 1;
    }
    for (k, &guid) in members.iter().enumerate() {
        let id = person_with_guid(&lot.world, guid).unwrap();
        let motives = lot.world.objects[&id].person.as_ref().unwrap().motives;
        for (token, motive) in saved_motives() {
            match expected[k].iter().find(|&&(g, _)| g == token) {
                Some(&(_, count)) => assert_eq!(
                    motives[motive],
                    f32::from(count as i16),
                    "member {k}'s motive {motive}"
                ),
                // Not restored: the made value, as the lot has run it.
                None => assert!(
                    (motives[motive] - made[k][motive]).abs() < 1.0,
                    "member {k}'s motive {motive} is {}, made {}",
                    motives[motive],
                    made[k][motive]
                ),
            }
        }
        assert_eq!(
            saved_state_tokens(&lot.world, nids[k]),
            [],
            "member {k}'s tokens after routine 21"
        );
    }

    for _ in 0..30 {
        lot.step_play().unwrap();
    }
    let live: Vec<[f32; 16]> = members
        .iter()
        .map(|&guid| {
            let id = person_with_guid(&lot.world, guid).unwrap();
            lot.world.objects[&id].person.as_ref().unwrap().motives
        })
        .collect();
    let returned = return_from_destination(
        &root,
        &store,
        &departed.session,
        &mut lot,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let world = &returned.home_lot.world;
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    for (k, &guid) in members.iter().enumerate() {
        let id = person_with_guid(world, guid).unwrap();
        assert_eq!(
            world.objects[&id].person.as_ref().unwrap().motives,
            live[k],
            "member {k} came home with other motives"
        );
        assert_eq!(
            saved_state_tokens(world, nids[k]),
            [],
            "member {k}'s tokens"
        );
        assert_eq!(
            stored_tokens(&stored, nids[k], trip::SAVED_STATE_KIND),
            [],
            "member {k}'s stored tokens"
        );
    }
}

/// A trip a script asked for with Generic Sims Call 17 goes with the
/// party its mode names, as the trees ask for them: a lone traveler
/// (mode 0) to Vacation Island and Old Town, whose phone plugins pass
/// their dialog's choice and which the API sends only whole families
/// to, and a whole family (mode 1) to a Magic Town community lot, as
/// the Magic Town phone plugin asks.
#[test]
fn a_requested_trip_takes_the_party_its_mode_names() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "requested-parties");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let leader_guid = members[0];
    for (house, hour, minute, mode, travelers) in [
        (40, 14, 41, 0, 1),
        (58, 0, 15, 0, 1),
        (93, 14, 0, 1, members.len()),
    ] {
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let leader = person_with_guid(&home.world, leader_guid).unwrap();
        let asked = Interpreter::new(&home.program, &home.catalog, Stream::Lot)
            .machine(&mut home.world, leader, 0, true)
            .request_trip(house, hour, minute, mode)
            .unwrap()
            .expect("routine 17 asks for the trip");
        home.world.trip_request = Some(asked.clone());
        let departed = depart_from_request(&root, &store, "UserData", &mut home).unwrap();
        assert_eq!(home.world.trip_request, None, "house {house}");
        assert_eq!(departed.session.travelers.len(), travelers, "house {house}");
        assert_eq!(asked.saved.len(), travelers, "house {house}");
        assert_eq!(departed.session.fare_paid, 0, "house {house}");
        let mut lot = departed.destination_lot;
        return_from_destination(
            &root,
            &store,
            &departed.session,
            &mut lot,
            &[3],
            Frames::default(),
        )
        .unwrap();
    }
}

/// A trip request the shell will not carry out is dropped with the
/// saved-state tokens routine 17 wrote, and the Sim can ask again on
/// the same lot.
#[test]
fn a_cancelled_trip_request_takes_back_its_tokens() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "cancel-request");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let leader_guid = nh.family_in(5).unwrap().1.members[0];
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let leader = person_with_guid(&home.world, leader_guid).unwrap();
    let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
    assert_eq!(home.cancel_trip_request(), None);
    ask_for_trip(&mut home, leader, 21, 0, 30, 0);
    assert!(!saved_state_tokens(&home.world, leader_nid).is_empty());
    let dropped = home.cancel_trip_request().expect("a request was pending");
    assert_eq!(dropped.saved, [leader_nid]);
    assert_eq!(home.world.trip_request, None);
    assert_eq!(saved_state_tokens(&home.world, leader_nid), []);
    // Asking again goes as the first ask would have.
    ask_for_trip(&mut home, leader, 21, 0, 30, 0);
    let departed = depart_from_request(&root, &store, "UserData", &mut home).unwrap();
    assert_eq!(departed.session.travelers.len(), 1);
}

/// Both direct purges of an orphaned person (on a lot's load, and as a
/// trip strips one) drop a pending trip's asking frame along with the
/// person, so a person later given the same ID, running the same tree
/// at the same depth, is not taken for the asker.
#[test]
fn purging_the_asker_forgets_its_trip_tail() {
    let (program, catalog) = crate::interpreter::bare_program_and_catalog();
    let interpreter = Interpreter::new(&program, &catalog, Stream::Lot);
    for on_load in [false, true] {
        let (mut world, _) = fixture_world_and_nh();
        // The tile grid the purges repair.
        world.size = 10;
        for (id, stride) in [(0, 4), (3, 2), (103, 2)] {
            world.arrays.insert(
                id,
                sims_formats::lot::Array {
                    width: 64,
                    height: 64,
                    stride,
                    encoding: 0,
                    data: vec![0; 64 * 64 * stride],
                },
            );
        }
        world.trip_request = Some(sims_sim::TripRequest {
            house: 21,
            leader_guid: 0x1001,
            family: 0,
            caller: 1,
            saved: vec![],
        });
        world.trip_request_tail = Some(sims_sim::TripTail {
            depth: 1,
            tree: 0x1000,
        });
        // Another person's purge keeps it.
        if on_load {
            crate::lifecycle::purge_orphaned_person(&interpreter, &mut world, 2).unwrap();
        } else {
            strip_person_for_travel_deferred(&interpreter, &mut world, 2).unwrap();
        }
        assert!(world.trip_request_tail.is_some());
        if on_load {
            crate::lifecycle::purge_orphaned_person(&interpreter, &mut world, 1).unwrap();
        } else {
            strip_person_for_travel_deferred(&interpreter, &mut world, 1).unwrap();
        }
        assert!(!world.objects.contains_key(&1));
        assert_eq!(world.trip_request_tail, None, "on load: {on_load}");
    }
}

/// The visit's save writes every live family's friend count: with no
/// other commit during the trip, the count the visit wrote, one a
/// script refreshed during the visit (no longer out of date) included.
/// With another commit during the trip, every live family is counted
/// again from the merged relationships, one both sides left at the
/// same cached count too, and family 0 over the visit's travelers,
/// whom the latest's roster need not list.
#[test]
fn the_visit_carries_every_live_familys_friend_count() {
    let (mut dest_world, stored) = fixture_world_and_nh();
    let family = |friends| Family {
        friends,
        ..stored.families[&5].clone()
    };
    let mut merged = stored.clone();
    // The household's first member and a townie are friends.
    let neighbor = |id: i16, guid: u32, friend: i16| sims_formats::neighborhood::Neighbor {
        version: 0,
        version_extra: None,
        name: String::new(),
        unknown_zero: 0,
        person_mode: 0,
        person_data: {
            let mut data = vec![0i16; PERSON_WORDS];
            data[61] = 1;
            data
        },
        id,
        guid,
        unknown_negative: 0,
        relationships: vec![sims_formats::neighborhood::Relationship {
            target: i32::from(friend),
            values: vec![80],
        }],
    };
    merged.neighbors = vec![Some(neighbor(1, 0x1001, 9)), Some(neighbor(9, 0x2001, 1))];
    merged.families.insert(7, family(1));
    merged.families.insert(8, family(6));
    merged.families.insert(
        0,
        Family {
            members: vec![],
            ..family(0)
        },
    );
    let mut written = merged.clone();
    written.families.get_mut(&7).unwrap().friends = 4;
    written.families.get_mut(&5).unwrap().friends = 9;
    written.families.insert(0, family(3));
    dest_world.families = [(5, true), (7, false), (8, false), (0, false)]
        .into_iter()
        .map(|(id, stale)| sims_sim::neighbors::Family {
            id,
            house: 0,
            members: vec![],
            friends: 0,
            stale,
        })
        .collect();
    let friends = |n: &StoredNeighborhood| [5, 7, 8, 0].map(|id| n.families[&id].friends);

    // No other commit: the visit's counts go in; the household's is
    // the merge's own.
    let mut fast = merged.clone();
    carry_visit_friend_counts(&mut fast, &written, &dest_world, 5, None);
    assert_eq!(friends(&fast), [0, 4, 6, 3]);

    // Another commit: each family is counted again from the merged
    // relationships, family 8, whose cached counts agree, included,
    // and family 0 over the visit's roster.
    let mut concurrent = merged.clone();
    carry_visit_friend_counts(&mut concurrent, &written, &dest_world, 5, Some(70));
    assert_eq!(count_stored_family_friends(&merged, 5, 70), 1);
    assert_eq!(friends(&concurrent), [0, 1, 1, 1]);
    assert!(concurrent.families[&0].members.is_empty());
}

/// A lot saved between a tree's routine 17 and the departure keeps the
/// request and the frame that asked (Saved format 12): restored from
/// its bytes, or saved to the neighborhood and entered again, it
/// departs with the asker's tail, and the frozen home the departure
/// stores asks for no trip.
#[test]
fn a_trip_request_and_its_tail_survive_a_save_and_reload() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "request-saved");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let leader_guid = nh.family_in(5).unwrap().1.members[0];
    let enter = || {
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap()
    };
    let mut home = enter();
    let leader = person_with_guid(&home.world, leader_guid).unwrap();
    ask_for_trip(&mut home, leader, 21, 0, 30, 0);
    let asked = home.world.trip_request.clone().unwrap();
    home.world.trip_request_tail = sims_sim::TripTail::running(&home.world.objects[&leader]);
    let tail = home
        .world
        .trip_request_tail
        .expect("the leader runs a tree");

    let bytes = home.save().unwrap().encode();
    let mut copy = enter();
    assert_eq!(copy.world.trip_request, None);
    copy.restore(Saved::decode(&bytes).unwrap()).unwrap();
    assert_eq!(copy.world.trip_request.as_ref(), Some(&asked));
    assert_eq!(copy.world.trip_request_tail, Some(tail));

    crate::lifecycle::save_and_leave_lot(&root, &store, "UserData", &mut home).unwrap();
    let mut again = enter();
    assert_eq!(again.world.trip_request.as_ref(), Some(&asked));
    assert_eq!(again.world.trip_request_tail, Some(tail));
    let leader = person_with_guid(&again.world, leader_guid).unwrap();
    assert!(tail.held_by(&again.world.objects[&leader]));

    depart_from_request(&root, &store, "UserData", &mut again).unwrap();
    assert_eq!(again.world.trip_request, None);
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let envelope = snapshot.saved_lot.as_deref().unwrap();
    assert_eq!(envelope[4..8], TRAVEL_ENVELOPE_VERSION.to_le_bytes());
    let record = decode_travel_envelope(envelope).unwrap();
    assert_eq!(record.departure_tail, Some(leader_guid));
    let frozen = Saved::decode(&record.frozen_home_bytes).unwrap();
    assert_eq!(
        (&frozen.trip_request, frozen.trip_request_tail),
        (&None, None)
    );
    assert_eq!(
        (&frozen.world.trip_request, frozen.world.trip_request_tail),
        (&None, None)
    );
}

/// The shell's picked transport goes with a requested trip: the Magic
/// Town hole is recorded in the session instead of the blimp, and a
/// transport that does not serve the destination is refused with the
/// request kept.
#[test]
fn a_requested_trip_takes_the_shells_transport() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "request-transport");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let leader_guid = nh.family_in(5).unwrap().1.members[0];
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let leader = person_with_guid(&home.world, leader_guid).unwrap();
    ask_for_trip(&mut home, leader, 93, 14, 0, 0);
    let Err(err) = depart_from_request_with(
        &root,
        &store,
        "UserData",
        &mut home,
        &TripDeparture {
            transport: Some(TravelTransport::DowntownCab),
            answers: vec![3],
            ..TripDeparture::default()
        },
    ) else {
        panic!("a cab does not go to Magic Town");
    };
    assert!(
        matches!(err, TravelError::IncompatibleTransport { .. }),
        "{err:?}"
    );
    assert!(home.world.trip_request.is_some(), "the request was dropped");
    let departed = depart_from_request_with(
        &root,
        &store,
        "UserData",
        &mut home,
        &TripDeparture {
            transport: Some(TravelTransport::MagicHole),
            answers: vec![3],
            ..TripDeparture::default()
        },
    )
    .unwrap();
    assert_eq!(departed.session.transport, TravelTransport::MagicHole);
    assert_eq!(departed.session.fare_paid, 0);
    assert_eq!(home.world.trip_request, None);
}

/// The trip home a script on the destination asks for (Go Home: house
/// -1, which routine 17 makes the family's house) is carried out and
/// takes back what routine 17 wrote: no saved-state tokens, and one
/// kind-3 token taken from the caller as routine 20 would. A trip to
/// another destination is refused, and can be cancelled first.
#[test]
fn a_trip_home_a_script_asks_for_takes_back_its_tokens() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "request-home");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let leader_guid = members[0];
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let leader = person_with_guid(&home.world, leader_guid).unwrap();
    let leader_nid = home.world.neighbors.first_of(leader_guid).unwrap().id;
    ask_for_trip(&mut home, leader, 21, 0, 30, 0);
    let departed = depart_from_request(&root, &store, "UserData", &mut home).unwrap();
    let session = departed.session;
    let mut lot = departed.destination_lot;
    let traveler = person_with_guid(&lot.world, leader_guid).unwrap();

    ask_for_trip(&mut lot, traveler, 58, 0, 15, 0);
    let Err(err) = return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default())
    else {
        panic!("a hop to Old Town is not a trip home");
    };
    assert!(matches!(err, TravelError::SessionMismatch(_)), "{err:?}");
    assert!(lot.world.trip_request.is_some());
    lot.cancel_trip_request().unwrap();

    ask_for_trip(&mut lot, traveler, -1, 0, 30, 0);
    let asked = lot.world.trip_request.clone().unwrap();
    assert_eq!(i64::from(asked.house), i64::from(session.home_house));
    assert!(!saved_state_tokens(&lot.world, leader_nid).is_empty());
    set_neighbor_token_count(
        &mut lot.world,
        leader_nid,
        trip::HOMEBOUND_COMPANION_KIND,
        members[1],
        2,
    );
    let returned =
        return_from_request(&root, &store, &session, &mut lot, &[3], Frames::default()).unwrap();
    assert_eq!(lot.world.trip_request, None);
    let world = &returned.home_lot.world;
    assert_eq!(saved_state_tokens(world, leader_nid), []);
    assert_eq!(
        tokens_of(world, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
        [(members[1], 1)]
    );
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        stored_tokens(&stored, leader_nid, trip::SAVED_STATE_KIND),
        []
    );
    assert_eq!(
        stored_tokens(&stored, leader_nid, trip::HOMEBOUND_COMPANION_KIND),
        [(members[1], 1)]
    );
}
