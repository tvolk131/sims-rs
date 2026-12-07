//! The envelope's version and layout, its arrival family, and the game state it carries.

use super::*;

/// The arrival's clean-up (0x445cd7) runs on Vacation 40–49, a lot
/// zoned 2 and Magic Town 93–99, and never on Downtown 21–30 or
/// Studio Town 81–89, whatever their zoning (0x4f1ae9).
#[test]
fn the_arrival_clears_vacation_community_and_magic_town_lots() {
    let zoned = |lots: &[i16]| lots.iter().map(|&lot| (lot, 2)).collect();
    let none = BTreeMap::new();
    for house in [40, 49, 93, 96, 99] {
        assert!(arrival_clears_lot(house, &none), "{house}");
    }
    for house in [5, 21, 30, 39, 50, 81, 89, 92, 100] {
        assert!(!arrival_clears_lot(house, &none), "{house}");
    }
    // Zoning 2 brings an Old Town lot in, but not a lot the Downtown
    // or Studio Town branches take first.
    let community = zoned(&[69, 25, 85]);
    assert!(arrival_clears_lot(69, &community));
    assert!(!arrival_clears_lot(25, &community));
    assert!(!arrival_clears_lot(85, &community));
    assert!(!arrival_clears_lot(69, &zoned(&[70])));
}

/// A trip's envelope reads back as written: the baseline's made types in
/// the order made, and every field after the payload.
#[test]
fn a_trip_envelope_round_trips_its_current_version() {
    let made = |guid: u32, file: i32| {
        (
            guid,
            sims_sim::characters::Character {
                template: 0x1234,
                file,
                strings: Default::default(),
            },
        )
    };
    let session = TravelSession {
        store_id: 1,
        instance_id: 1,
        trip_id: 42,
        neighborhood_id: "UserData".into(),
        home_house: 5,
        home_family: 5,
        destination_house: 21,
        destination: TravelDestination::Downtown,
        transport: TravelTransport::DowntownCab,
        accommodation: VacationAccommodation::None,
        fare_paid: 0,
        departure_ticks: 0,
        departure_world_ticks: 0,
        departure_clock: (8, 0, 0),
        funds_before_fare: 0,
        funds_at_arrival: 0,
        magic_coins_at_arrival: 0,
        leader_guid: 0x1001,
        travelers: vec![],
    };
    let mut traveler_outfit = PersonOutfit::new();
    traveler_outfit.initialized = true;
    let acc_order = traveler_outfit.next_order();
    let head_order = traveler_outfit.next_order();
    traveler_outfit.accessories.push(sims_sim::BoundSlot {
        suit: "hat_acc".into(),
        texture: String::new(),
        has_head: Some(true),
        order: acc_order,
        catalog: Some("gamedata/skins/hat.cmx".into()),
    });
    traveler_outfit.head = Some(sims_sim::BoundSlot {
        suit: "head_swap".into(),
        texture: "HEAD-HEAD=h".into(),
        has_head: Some(true),
        order: head_order,
        catalog: Some("expansionpack/expansionpack.far/skins/head.cmx.bcf".into()),
    });
    let record = PersistedTravelRecord {
        trip_id: 42,
        is_date: false,
        view_centre: None,
        session,
        baseline: DepartureBaseline {
            revision: 0,
            neighbors: vec![],
            inventories: vec![],
            type_attributes: None,
            made_characters: Characters {
                made: [made(0x0005_7000, 1), made(0x0005_1000, 2)]
                    .into_iter()
                    .collect(),
                next_file: 3,
            },
            home_family_members: vec![],
            home_family_budget: 0,
        },
        departure_snapshots: vec![LiveTravelerSnapshot {
            guid: 0x1001,
            neighbor_id: 1,
            is_household_member: true,
            home_object_id: Some(10),
            motives: [0.0; 16],
            previous_motives: [0.0; 16],
            person_data: Vec::new(),
            accessories: Vec::new(),
            outfit: Some(traveler_outfit.clone()),
            made_outfits: None,
            had_hotel_key_before_trip: false,
        }],
        frozen_home_bytes: vec![],
        arrival: ArrivalFamily::Solo,
        departure_tokens: vec![7, -3],
        departure_tail: Some(0x1001),
        departure_inputs: Some(ArrivalInputs {
            host_clock: Some(0x0123_4567),
            crt: CrtRng::from_state(0x89ab),
            skeleton_files: BTreeSet::from(["adult-skeleton".to_owned()]),
            avatar: AvatarCaches {
                skeletons: BTreeMap::from([("adult".to_owned(), Some("cat".to_owned()))]).into(),
                suits: BTreeMap::from([("suit".to_owned(), None)]).into(),
                suit_bones: BTreeMap::new().into(),
                suit_catalogs: BTreeMap::from([(
                    "head_swap".to_owned(),
                    "expansionpack/expansionpack.far/skins/head.cmx.bcf".to_owned(),
                )])
                .into(),
                added_suits: vec!["added".to_owned()],
                suit_scan: Some(vec![].into()),
            },
            action_serial: 189,
        }),
        instance_types: BTreeSet::from([0x0000_7001, 0x0000_7002]),
        baseline_family_flags: BTreeMap::from([(0, 8), (5, 0x15)]),
        origin_is_residential: false,
    };
    let keys = |record: &PersistedTravelRecord| {
        record
            .baseline
            .made_characters
            .made
            .keys()
            .copied()
            .collect::<Vec<_>>()
    };

    let bytes = encode_travel_envelope(&record).unwrap();
    assert_eq!(bytes[0..4], *b"TRVL");
    assert_eq!(bytes[4..8], TRAVEL_ENVELOPE_VERSION.to_le_bytes());
    let now = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(keys(&now), [0x0005_7000, 0x0005_1000]);
    assert!(!now.origin_is_residential);
    assert_eq!(now.arrival, ArrivalFamily::Solo);
    assert_eq!(now.departure_tokens, [7, -3]);
    assert_eq!(now.departure_tail, Some(0x1001));
    assert_eq!(now.departure_inputs, record.departure_inputs);
    assert_eq!(now.instance_types, record.instance_types);
    assert_eq!(
        now.departure_snapshots[0].outfit.as_ref(),
        Some(&traveler_outfit),
        "the envelope must preserve traveler attachment order, catalog, and initialized"
    );
    assert_eq!(now.baseline_family_flags, record.baseline_family_flags);
    // Written again, it is the same bytes.
    assert_eq!(encode_travel_envelope(&now).unwrap(), bytes);

    // A trip resumed after a commit keeps no inputs, and so no avatar
    // state, but keeps the game's instance list types, traveler outfit
    // meta, baseline family flags, and origin_is_residential.
    let without = PersistedTravelRecord {
        departure_inputs: None,
        ..record.clone()
    };
    let without_bytes = encode_travel_envelope(&without).unwrap();
    let none = decode_travel_envelope(&without_bytes).unwrap();
    assert_eq!(none.departure_inputs, None);
    assert!(!none.origin_is_residential);
    assert_eq!(none.instance_types, record.instance_types);
    assert_eq!(
        none.departure_snapshots[0].outfit.as_ref(),
        Some(&traveler_outfit)
    );
    assert_eq!(none.baseline_family_flags, record.baseline_family_flags);
    // A trip an API asked for has no tail; a trip that wrote no tokens
    // says so.
    let api = decode_travel_envelope(
        &encode_travel_envelope(&PersistedTravelRecord {
            departure_tail: None,
            departure_tokens: Vec::new(),
            ..record.clone()
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(api.departure_tail, None);
    assert!(api.departure_tokens.is_empty());

    // The tail's last items, as the encoder writes them, so they can be
    // cut off and replaced.
    let origin_len = postcard::to_allocvec(&record.origin_is_residential)
        .unwrap()
        .len();
    let flags_vec: Vec<(i32, u32)> = record
        .baseline_family_flags
        .iter()
        .map(|(&id, &f)| (id, f))
        .collect();
    let flags_len = postcard::to_allocvec(&Some(&flags_vec)).unwrap().len();
    let outfit_metas: Vec<Option<sims_sim::PersonOutfitMeta>> = record
        .departure_snapshots
        .iter()
        .map(|snap| snap.outfit.as_ref().map(PersonOutfit::meta))
        .collect();
    let inputs = record.departure_inputs.as_ref().unwrap();
    let meta_len = postcard::to_allocvec(&(&outfit_metas, Some(&inputs.avatar.suit_catalogs)))
        .unwrap()
        .len();
    let types_vec: Vec<u32> = record.instance_types.iter().copied().collect();
    let types_len = postcard::to_allocvec(&Some(&types_vec)).unwrap().len();
    let avatar_len = postcard::to_allocvec(&Some((&inputs.avatar, Some(inputs.action_serial))))
        .unwrap()
        .len();
    let after_flags = origin_len;
    let after_meta = after_flags + flags_len;
    let after_types = after_meta + meta_len;
    let after_avatar = after_types + types_len;
    // `bytes` with the item ending `from_end` bytes before its end, of
    // `len` bytes, replaced by `with`.
    let splice = |from_end: usize, len: usize, with: Vec<u8>| {
        let end = bytes.len() - from_end;
        let mut out = bytes[..end - len].to_vec();
        out.extend(with);
        out.extend_from_slice(&bytes[end..]);
        out
    };
    let err = |bytes: &[u8]| match decode_travel_envelope(bytes) {
        Err(TravelError::SessionMismatch(message)) => message,
        other => panic!("expected a refusal, got {other:?}"),
    };

    // Every tail item is required: a cut-short envelope is corrupt, and so
    // is one with bytes after the last.
    for cut in [1, after_meta, after_avatar, bytes.len() - 9] {
        assert!(
            err(&bytes[..bytes.len() - cut]).starts_with("corrupt travel envelope"),
            "cut {cut}"
        );
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(
        err(&trailing),
        "corrupt travel envelope: 1 trailing byte(s)"
    );

    // The family flags and instance list types are written in key order,
    // each once, and always present; anything else is corrupt.
    for unsorted in [vec![(5i32, 0u32), (0, 8)], vec![(0, 8), (0, 0)]] {
        let bad = splice(
            after_flags,
            flags_len,
            postcard::to_allocvec(&Some(unsorted)).unwrap(),
        );
        assert!(err(&bad).contains("family flags out of order"));
    }
    let bad = splice(
        after_flags,
        flags_len,
        postcard::to_allocvec(&None::<Vec<(i32, u32)>>).unwrap(),
    );
    assert!(err(&bad).contains("missing baseline family flags"));
    for unsorted in [vec![0x7002u32, 0x7001], vec![0x7001, 0x7001]] {
        let bad = splice(
            after_types,
            types_len,
            postcard::to_allocvec(&Some(unsorted)).unwrap(),
        );
        assert!(err(&bad).contains("instance list types out of order"));
    }
    let bad = splice(
        after_types,
        types_len,
        postcard::to_allocvec(&None::<Vec<u32>>).unwrap(),
    );
    assert!(err(&bad).contains("missing instance list types"));
    // The avatar state and action serial come exactly with the inputs.
    for avatar in [
        postcard::to_allocvec(&None::<(AvatarCaches, Option<i32>)>).unwrap(),
        postcard::to_allocvec(&Some((&inputs.avatar, None::<i32>))).unwrap(),
    ] {
        let bad = splice(after_avatar, avatar_len, avatar);
        assert!(err(&bad).contains("avatar state does not match the arrival inputs"));
    }

    // Only the current version is read; the same bytes under any other
    // version are refused.
    for other in [0, 1, 2, 3, 11, TRAVEL_ENVELOPE_VERSION + 1, u32::MAX] {
        let mut other_bytes = bytes.clone();
        other_bytes[4..8].copy_from_slice(&other.to_le_bytes());
        assert_eq!(
            err(&other_bytes),
            format!(
                "unsupported travel envelope version {other} (expected {TRAVEL_ENVELOPE_VERSION})"
            )
        );
    }
}

#[test]
fn a_trip_carries_the_games_instance_lists_in_registration_order() {
    // The lot left made lists for two types; the next lot's read gives
    // them its objects in registration order, not ID order, all but a
    // stripped person's, and makes no list for a third type.
    let mut left = World::empty();
    left.instances = BTreeMap::from([(0x7001, vec![9]), (0x7002, vec![])]).into();
    let types = instance_types(&left);
    assert_eq!(types, BTreeSet::from([0x7001, 0x7002]));

    let mut next = World::empty();
    for (id, guid) in [
        (3, 0x7001),
        (5, 0x7001),
        (4, 0x7002),
        (7, 0x7003),
        (8, 0x7001),
    ] {
        next.objects
            .insert(id, make_person_obj(id, guid, 0, 0, 0, 0));
    }
    next.order = vec![5, 8, 3, 7, 4];
    // A list the lot held of its own (a snapshot saved in another
    // game) is not the running game's.
    next.instances = BTreeMap::from([(0x7003, vec![7])]).into();
    carry_instance_lists(&mut next, &types, &[8]);
    assert_eq!(
        next.instances,
        BTreeMap::from([(0x7001, vec![5, 3]), (0x7002, vec![4])]).into()
    );

    // A lot not read yet gets the lists empty, for its read to fill.
    let mut fresh = World::empty();
    carry_instance_lists(&mut fresh, &types, &[]);
    assert_eq!(
        fresh.instances,
        BTreeMap::from([(0x7001, vec![]), (0x7002, vec![])]).into()
    );
}

/// Magic Town's residential lots get no native arrival, so a trip there
/// keeps the portal placement.
#[test]
fn a_departure_asks_for_its_destinations_arrival() {
    use TravelDestination::{Downtown, MagicTown};
    let single = TravelParty::Single { sim_guid: 1 };
    let family = TravelParty::WholeFamily { leader_guid: 1 };
    let residential = BTreeMap::from([(90, 1), (92, 1)]);
    let of = |party, destination, house| ArrivalFamily::of(party, destination, house, &residential);
    assert_eq!(of(&single, Downtown, 21), ArrivalFamily::Solo);
    assert_eq!(of(&single, MagicTown, 93), ArrivalFamily::Solo);
    assert_eq!(of(&family, MagicTown, 93), ArrivalFamily::Family);
    assert_eq!(of(&single, MagicTown, 90), ArrivalFamily::Group);
    assert_eq!(of(&family, MagicTown, 92), ArrivalFamily::Group);
    // A lot below 93 zoned community takes the arrival (0x4f1f9d).
    let community = BTreeMap::from([(90, 2)]);
    assert_eq!(
        ArrivalFamily::of(&single, MagicTown, 90, &community),
        ArrivalFamily::Solo
    );
}

/// The departure records the arrival family after the payload, and a
/// resumed trip holds the solo traveler's family 0 with global 9 at 0
/// (0x4f1c87..0x4f1cec).
#[test]
fn a_resumed_solo_trip_keeps_its_arrival_family() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db_path = std::env::temp_dir().join(format!(
        "sims-vm-travel-arrival-family-{}.redb",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db_path);
    struct Guard(PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _guard = Guard(db_path.clone());

    let store = NeighborhoodStore::open(&db_path).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (goth_family, goth) = nh.family_in(5).unwrap();
    let (goth_members, goth_budget) = (goth.members.clone(), goth.budget);
    let traveler = goth_members[1];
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
    let fare = departed.session.fare_paid;
    drop(departed);

    let check = |label: &str| {
        let resumed =
            resume_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
        let world = &resumed.destination_lot.world;
        assert_eq!(world.globals[9], 0, "{label}: global 9");
        let family_zero = world.families.iter().find(|f| f.id == 0).unwrap();
        assert_eq!(family_zero.members, vec![traveler], "{label}: family 0");
        assert_eq!(world.budget.funds, goth_budget - fare, "{label}: funds");
        assert_eq!(
            resumed.session.home_family, goth_family,
            "{label}: home family"
        );
        resumed
    };
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let envelope = snapshot.saved_lot.clone().unwrap();
    assert_eq!(envelope[4..8], TRAVEL_ENVELOPE_VERSION.to_le_bytes());
    let record = decode_travel_envelope(&envelope).unwrap();
    assert_eq!(record.arrival, ArrivalFamily::Solo);
    drop(check("first resume"));
    // The resume wrote the trip again with the same arrival family.
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let rewritten = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
    assert_eq!(rewritten.arrival, ArrivalFamily::Solo);
    let mut resumed = check("second resume");
    // The return checks the destination's family against the recorded
    // arrival, and the funds come home.
    let returned = return_from_destination(
        &root,
        &store,
        &resumed.session,
        &mut resumed.destination_lot,
        &[3],
        Frames::default(),
    )
    .unwrap();
    assert_eq!(returned.home_lot.world.globals[9], goth_family as i16);
    assert_eq!(returned.home_lot.world.budget.funds, goth_budget - fare);
}
