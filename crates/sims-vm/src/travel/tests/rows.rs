//! A visit's outfit edits and the home lot's rows.

use super::*;

/// An outfit edit on the visited lot can go into the character file at
/// once: an abort then keeps it, and the trip home still returns as a
/// trip nothing else wrote beside.
#[test]
fn a_visits_outfit_edits_can_be_committed_before_the_trip_is() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    for abort in [true, false] {
        let (store, _guard, mut lot, first, members) = goth_family_on_lot_93(
            &root,
            if abort {
                "travel-visit-outfit-abort"
            } else {
                "travel-visit-outfit"
            },
        );
        let row = || {
            let files = store.load_character_files("UserData").unwrap();
            outfit_rows::stored_row(&files, members[0], 31).unwrap()
        };
        let edited = format!("{};edited", row());
        assert_eq!(
            commit_visit_outfit_edits(&store, &first, &mut lot).unwrap(),
            0
        );
        lot.world
            .made_outfits
            .entry(members[0])
            .or_default()
            .insert(31, edited.clone());
        assert_eq!(
            commit_visit_outfit_edits(&store, &first, &mut lot).unwrap(),
            1
        );
        assert_eq!(row(), edited);
        assert_eq!(
            commit_visit_outfit_edits(&store, &first, &mut lot).unwrap(),
            0
        );
        let home = store
            .load_lot_snapshot("UserData", first.home_house)
            .unwrap()
            .unwrap();
        let envelope = decode_travel_envelope(home.saved_lot.as_deref().unwrap()).unwrap();
        assert_eq!(envelope.baseline.revision, home.neighborhood.revision);
        let home = if abort {
            drop(lot);
            abort_active_trip(
                &root,
                &store,
                "UserData",
                first.home_house,
                &[3],
                Frames::default(),
            )
            .unwrap()
            .home_lot
        } else {
            return_from_destination(&root, &store, &first, &mut lot, &[3], Frames::default())
                .unwrap()
                .home_lot
        };
        assert_eq!(row(), edited);
        let profile =
            crate::people::profile(&home.program.people, &home.world, members[0]).unwrap();
        assert_eq!(
            crate::outfits::read_character_row(&home.world, members[0], Some(&profile), 31),
            Some(edited)
        );
    }
}

/// A home lot frozen before the rows went into the files can hold
/// rows of a person who stayed home. The visited lot's write of one
/// row replaces that row alone, on a trip home and on a trip on.
#[test]
fn a_frozen_home_lots_old_rows_yield_row_by_row() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    for hop in [false, true] {
        let (store, _guard) = live_store(
            &root,
            if hop {
                "travel-legacy-rows-hop"
            } else {
                "travel-legacy-rows"
            },
        );
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let stayed = members[2];
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, members[0]),
        )
        .unwrap();
        let mut lot = departed.destination_lot;
        let mut session = departed.session;

        // The envelope as an older build left it.
        let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
        let mut envelope = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
        let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
        frozen.change_made_outfits(|rows| {
            rows.insert(
                stayed,
                BTreeMap::from([(31, "home 31".to_owned()), (33, "home 33".to_owned())]),
            );
        });
        envelope.frozen_home_bytes = frozen.encode();
        envelope.baseline.revision = snapshot.neighborhood.revision + 1;
        store
            .save_lot_neighborhood_and_characters_checked(
                "UserData",
                5,
                Some((
                    snapshot.neighborhood.instance_id,
                    snapshot.neighborhood.revision,
                )),
                &encode_travel_envelope(&envelope).unwrap(),
                &snapshot.neighborhood,
                &[],
                &[],
            )
            .unwrap()
            .unwrap();

        lot.world
            .made_outfits
            .entry(stayed)
            .or_default()
            .insert(31, "visit 31".to_owned());
        if hop {
            let leader = person_with_guid(&lot.world, members[0]).unwrap();
            ask_for_trip(&mut lot, leader, 22, 0, 30, 0);
            let on = travel_on_from_request(
                &root,
                &store,
                &session,
                &mut lot,
                &TripDeparture {
                    answers: vec![3],
                    ..TripDeparture::default()
                },
            )
            .unwrap();
            lot = on.destination_lot;
            session = on.session;
        }
        let home =
            return_from_destination(&root, &store, &session, &mut lot, &[3], Frames::default())
                .unwrap()
                .home_lot;
        let files = store.load_character_files("UserData").unwrap();
        let profile = crate::people::profile(&home.program.people, &home.world, stayed).unwrap();
        for (idx, text) in [(31, "visit 31"), (33, "home 33")] {
            assert_eq!(
                outfit_rows::stored_row(&files, stayed, idx).as_deref(),
                Some(text),
                "hop {hop}"
            );
            assert_eq!(
                crate::outfits::read_character_row(&home.world, stayed, Some(&profile), idx)
                    .as_deref(),
                Some(text),
                "hop {hop}"
            );
        }
    }
}

/// A row another writer changed during the trip is not overwritten by
/// the visit's commit at the edit, which writes nothing.
#[test]
fn a_visits_outfit_commit_refuses_a_row_another_writer_changed() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard, mut lot, first, members) =
        goth_family_on_lot_93(&root, "travel-visit-outfit-stale");
    let row = |guid: u32, idx: usize| {
        let files = store.load_character_files("UserData").unwrap();
        outfit_rows::stored_row(&files, guid, idx).unwrap()
    };
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let (name, bytes) =
        outfit_rows::with_stored_row(&snapshot.character_files, members[0], 31, "newer");
    store
        .save_characters_and_neighborhood_checked(
            "UserData",
            snapshot.neighborhood.instance_id,
            snapshot.neighborhood.revision,
            [(name.as_str(), bytes.as_slice())],
            &snapshot.neighborhood,
        )
        .unwrap()
        .unwrap();
    let untouched = row(members[1], 31);
    for &guid in &members[..2] {
        lot.world
            .made_outfits
            .entry(guid)
            .or_default()
            .insert(31, "visit".to_owned());
    }
    assert!(matches!(
        commit_visit_outfit_edits(&store, &first, &mut lot),
        Err(TravelError::StaleNeighborhood { .. })
    ));
    assert_eq!(row(members[0], 31), "newer");
    assert_eq!(row(members[1], 31), untouched);
    // The person no one else wrote still can be, and another row of
    // the one someone did.
    let rows = lot.world.made_outfits.get_mut(&members[0]).unwrap();
    rows.remove(&31);
    rows.insert(32, "visit".to_owned());
    assert_eq!(
        commit_visit_outfit_edits(&store, &first, &mut lot).unwrap(),
        2
    );
    assert_eq!(row(members[0], 31), "newer");
    assert_eq!(row(members[0], 32), "visit");
    assert_eq!(row(members[1], 31), "visit");
}

/// Rows saved before they went into the files (in the frozen home lot,
/// a traveler's departure state and the visited lot's last save) do
/// not come back over a row the visit committed; the others stay.
#[test]
fn rows_saved_earlier_do_not_undo_a_visits_committed_edit() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-visit-outfit-legacy");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    let (traveler, stayed) = (members[0], members[2]);
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown(21, traveler),
    )
    .unwrap();
    let mut lot = departed.destination_lot;
    let older = [(31, "older 31"), (33, "older 33")];
    rewrite_envelope(&store, 5, |envelope| {
        freeze_rows(envelope, stayed, &older);
        freeze_rows(envelope, traveler, &older);
        let state = envelope
            .departure_snapshots
            .iter_mut()
            .find(|state| state.guid == traveler)
            .unwrap();
        state.made_outfits = Some(
            older
                .iter()
                .map(|&(idx, row)| (idx, row.to_owned()))
                .collect(),
        );
    });
    // The visited lot's last save, with a row of its own.
    let mut visited = lot.save().unwrap();
    visited.change_made_outfits(|made| {
        made.insert(stayed, BTreeMap::from([(31, "older 31".to_owned())]));
    });
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let version = (
        snapshot.neighborhood.instance_id,
        snapshot.neighborhood.revision,
    );
    store
        .save_lot_neighborhood_and_characters_checked(
            "UserData",
            21,
            Some(version),
            &visited.encode(),
            &snapshot.neighborhood,
            &[],
            &[],
        )
        .unwrap()
        .unwrap();

    for guid in [traveler, stayed] {
        lot.world
            .made_outfits
            .entry(guid)
            .or_default()
            .insert(31, "visit 31".to_owned());
    }
    assert_eq!(
        commit_visit_outfit_edits(&store, &departed.session, &mut lot).unwrap(),
        2
    );
    let saved = store.load_lot_snapshot("UserData", 21).unwrap().unwrap();
    let saved = Saved::decode(saved.saved_lot.as_deref().unwrap()).unwrap();
    assert_eq!(saved.made_outfits().get(&stayed), None);
    drop(lot);
    let home = abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default())
        .unwrap()
        .home_lot;
    let files = store.load_character_files("UserData").unwrap();
    for guid in [traveler, stayed] {
        let profile = crate::people::profile(&home.program.people, &home.world, guid).unwrap();
        for (idx, text) in [(31, "visit 31"), (33, "older 33")] {
            assert_eq!(
                outfit_rows::stored_row(&files, guid, idx).as_deref(),
                Some(text)
            );
            assert_eq!(
                crate::outfits::read_character_row(&home.world, guid, Some(&profile), idx)
                    .as_deref(),
                Some(text)
            );
        }
    }
}

/// A traveler's rows go over the frozen home lot's row by row: one the
/// visit held none of stays the home lot's.
#[test]
fn a_returning_traveler_keeps_the_home_lots_other_rows() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let (store, _guard) = live_store(&root, "travel-traveler-legacy-rows");
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let traveler = nh.family_in(5).unwrap().1.members[0];
    let mut home =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let departed = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut home,
        &TravelRequest::downtown(21, traveler),
    )
    .unwrap();
    let mut lot = departed.destination_lot;
    rewrite_envelope(&store, 5, |envelope| {
        freeze_rows(envelope, traveler, &[(31, "home 31"), (33, "home 33")]);
    });
    lot.world
        .made_outfits
        .entry(traveler)
        .or_default()
        .insert(31, "visit 31".to_owned());
    let home = return_from_destination(
        &root,
        &store,
        &departed.session,
        &mut lot,
        &[3],
        Frames::default(),
    )
    .unwrap()
    .home_lot;
    let files = store.load_character_files("UserData").unwrap();
    let profile = crate::people::profile(&home.program.people, &home.world, traveler).unwrap();
    for (idx, text) in [(31, "visit 31"), (33, "home 33")] {
        assert_eq!(
            outfit_rows::stored_row(&files, traveler, idx).as_deref(),
            Some(text)
        );
        assert_eq!(
            crate::outfits::read_character_row(&home.world, traveler, Some(&profile), idx)
                .as_deref(),
            Some(text)
        );
    }
}

/// A row the frozen home lot still held goes into the file when the
/// trip ends, and an edit back to what the file held before is an
/// edit for the resumed lot.
#[test]
fn a_resumed_home_lot_knows_the_rows_the_trips_end_wrote() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    for abort in [false, true] {
        let label = if abort {
            "travel-resumed-rows-abort"
        } else {
            "travel-resumed-rows-return"
        };
        let (store, _guard) = live_store(&root, label);
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let members = nh.family_in(5).unwrap().1.members.clone();
        let (traveler, stayed) = (members[0], members[2]);
        let row = || {
            let files = store.load_character_files("UserData").unwrap();
            outfit_rows::stored_row(&files, stayed, 31).unwrap()
        };
        let first = row();
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, traveler),
        )
        .unwrap();
        let mut lot = departed.destination_lot;
        rewrite_envelope(&store, 5, |envelope| {
            freeze_rows(envelope, stayed, &[(31, "home 31")]);
        });
        let mut home = if abort {
            abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default())
        } else {
            return_from_destination(
                &root,
                &store,
                &departed.session,
                &mut lot,
                &[3],
                Frames::default(),
            )
        }
        .unwrap()
        .home_lot;
        assert_eq!(row(), "home 31");
        assert!(!crate::lifecycle::has_uncommitted_outfit_edits(&home));
        home.world
            .made_outfits
            .entry(stayed)
            .or_default()
            .insert(31, first.clone());
        assert!(crate::lifecycle::has_uncommitted_outfit_edits(&home));
        crate::lifecycle::commit_outfit_edits(&store, "UserData", &mut home).unwrap();
        assert_eq!(row(), first, "abort: {abort}");
    }
}

/// A family none of whose members has a record is deleted by the lot's
/// load, which then makes records for them. Neither the departure's
/// commit nor the return's brings the family back.
#[test]
fn a_family_without_records_does_not_come_back_with_a_trip() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    for during in [false, true] {
        let label = if during {
            "travel-no-records-during"
        } else {
            "travel-no-records-before"
        };
        let (store, _guard) = live_store(&root, label);
        let nh = store.load_neighborhood("UserData").unwrap().unwrap();
        let traveler = nh.family_in(5).unwrap().1.members[0];
        let (other, family) = nh.family_in(7).unwrap();
        let members = family.members.clone();
        let drop_records = || {
            let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
            for slot in &mut nh.neighbors {
                if slot.as_ref().is_some_and(|r| members.contains(&r.guid)) {
                    *slot = None;
                }
            }
            store.save_neighborhood("UserData", &nh).unwrap();
        };
        let listed = || {
            let nh = store.load_neighborhood("UserData").unwrap().unwrap();
            nh.families.contains_key(&other)
        };
        if !during {
            drop_records();
        }
        let mut home =
            crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default())
                .unwrap();
        let departed = depart_to_destination(
            &root,
            &store,
            "UserData",
            &mut home,
            &TravelRequest::downtown(21, traveler),
        )
        .unwrap();
        assert_eq!(listed(), during);
        if during {
            // The trip's own revision, so the visit's records replace
            // the neighborhood's.
            drop_records();
            let nh = store.load_neighborhood("UserData").unwrap().unwrap();
            rewrite_envelope(&store, 5, |envelope| {
                envelope.baseline.revision = nh.revision + 1;
            });
        }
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
        assert!(!listed());
    }
}
