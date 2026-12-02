//! The envelope's versions, its arrival family, and the game state it carries.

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

/// A trip's baseline keeps its made types in the order made (envelope
/// version 3 on); an envelope of an older version reads them in GUID
/// order. Version 4 adds the arrival family after the payload.
#[test]
fn a_trip_envelope_keeps_made_types_in_the_order_made() {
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
        version: TRAVEL_ENVELOPE_VERSION,
        arrival: Some(ArrivalFamily::Solo),
        departure_tokens: vec![7, -3],
        departure_tail: Some(0x1001),
        departure_inputs: Some(ArrivalInputs {
            host_clock: Some(0x0123_4567),
            crt: CrtRng::from_state(0x89ab),
            skeleton_files: BTreeSet::from(["adult-skeleton".to_owned()]),
            avatar: Some(AvatarCaches {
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
            }),
            action_serial: Some(189),
        }),
        instance_types: Some(BTreeSet::from([0x0000_7001, 0x0000_7002])),
        baseline_family_flags: Some(BTreeMap::from([(0, 8), (5, 0x15)])),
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

    let mut bytes = encode_travel_envelope(&record).unwrap();
    assert_eq!(bytes[4..8], 12u32.to_le_bytes());
    let now = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(keys(&now), [0x0005_7000, 0x0005_1000]);
    assert_eq!(now.version, 12);
    assert!(!now.origin_is_residential);
    assert_eq!(now.arrival, Some(ArrivalFamily::Solo));
    assert_eq!(now.departure_tokens, [7, -3]);
    assert_eq!(now.departure_tail, Some(0x1001));
    assert_eq!(now.departure_inputs, record.departure_inputs);
    assert_eq!(now.instance_types, record.instance_types);
    assert_eq!(
        now.departure_snapshots[0].outfit.as_ref(),
        Some(&traveler_outfit),
        "version 12 envelope must preserve traveler attachment order, catalog, and initialized"
    );
    assert_eq!(now.baseline_family_flags, record.baseline_family_flags);
    // A trip resumed after a commit keeps no inputs, and so no avatar
    // state, but keeps the game's instance list types, traveler outfit
    // meta, baseline family flags, and origin_is_residential.
    let without = PersistedTravelRecord {
        departure_inputs: None,
        ..record.clone()
    };
    let none = decode_travel_envelope(&encode_travel_envelope(&without).unwrap()).unwrap();
    assert_eq!((none.version, none.departure_inputs), (12, None));
    assert!(!none.origin_is_residential);
    assert_eq!(none.instance_types, record.instance_types);
    assert_eq!(
        none.departure_snapshots[0].outfit.as_ref(),
        Some(&traveler_outfit)
    );
    assert_eq!(none.baseline_family_flags, record.baseline_family_flags);
    // Version 11 has no origin_is_residential tail; stripping it defaults to true.
    let origin_len = postcard::to_allocvec(&record.origin_is_residential)
        .unwrap()
        .len();
    bytes.truncate(bytes.len() - origin_len);
    assert!(
        decode_travel_envelope(&bytes).is_err(),
        "a version 12 envelope without its origin_is_residential byte is corrupt"
    );
    bytes[4..8].copy_from_slice(&11u32.to_le_bytes());
    let v11 = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(v11.version, 11);
    assert!(v11.origin_is_residential);
    assert_eq!(v11.baseline_family_flags, record.baseline_family_flags);
    // Baseline family flags are written in key order, each once; anything
    // else is corrupt.
    let flags_vec: Option<Vec<(i32, u32)>> = record
        .baseline_family_flags
        .as_ref()
        .map(|m| m.iter().map(|(&id, &f)| (id, f)).collect());
    let flags_len = postcard::to_allocvec(&flags_vec).unwrap().len();
    for unsorted in [vec![(5i32, 0u32), (0, 8)], vec![(0, 8), (0, 0)]] {
        let mut bad = bytes.clone();
        bad.truncate(bad.len() - flags_len);
        bad.extend(postcard::to_allocvec(&Some(unsorted)).unwrap());
        assert!(decode_travel_envelope(&bad).is_err());
    }

    // Version 10 has no baseline family flags after the outfit metadata tail.
    bytes.truncate(bytes.len() - flags_len);
    assert!(
        decode_travel_envelope(&bytes).is_err(),
        "a version 11 envelope without its baseline family flags is corrupt"
    );
    bytes[4..8].copy_from_slice(&10u32.to_le_bytes());
    let v10 = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(v10.version, 10);
    assert_eq!(v10.baseline_family_flags, None);
    assert_eq!(v10.instance_types, record.instance_types);
    assert_eq!(
        v10.departure_snapshots[0].outfit.as_ref(),
        Some(&traveler_outfit),
        "version 10 envelope must preserve traveler attachment order, catalog, and initialized"
    );
    // A version 10 trip written again stays version 10.
    assert_eq!(encode_travel_envelope(&v10).unwrap(), bytes);
    let record = v10;

    // Version 9 has no outfit/catalog metadata tail after instance list types.
    let outfit_metas: Vec<Option<sims_sim::PersonOutfitMeta>> = record
        .departure_snapshots
        .iter()
        .map(|snap| snap.outfit.as_ref().map(PersonOutfit::meta))
        .collect();
    let suit_catalogs = record
        .departure_inputs
        .as_ref()
        .and_then(|inputs| inputs.avatar.as_ref().map(|a| &a.suit_catalogs));
    let meta_len = postcard::to_allocvec(&(outfit_metas, suit_catalogs))
        .unwrap()
        .len();
    bytes.truncate(bytes.len() - meta_len);
    assert!(
        decode_travel_envelope(&bytes).is_err(),
        "a version 10 envelope without its outfit metadata tail is corrupt"
    );
    bytes[4..8].copy_from_slice(&9u32.to_le_bytes());
    let v9 = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(v9.version, 9);
    assert_eq!(v9.baseline_family_flags, None);
    assert_eq!(v9.instance_types, record.instance_types);
    assert_eq!(
        v9.departure_snapshots[0]
            .outfit
            .as_ref()
            .unwrap()
            .head
            .as_ref()
            .unwrap()
            .order,
        0
    );
    assert!(
        v9.departure_inputs
            .as_ref()
            .unwrap()
            .avatar
            .as_ref()
            .unwrap()
            .suit_catalogs
            .is_empty()
    );
    // A version 9 trip written again (a resume) stays version 9.
    assert_eq!(encode_travel_envelope(&v9).unwrap(), bytes);
    let record = v9;

    // The types are written in key order, each once; anything else is
    // corrupt.
    let types_len = postcard::to_allocvec(&record.instance_types).unwrap().len();
    for unsorted in [vec![0x7002u32, 0x7001], vec![0x7001, 0x7001]] {
        let mut bad = bytes.clone();
        bad.truncate(bad.len() - types_len);
        bad.extend(postcard::to_allocvec(&Some(unsorted)).unwrap());
        assert!(decode_travel_envelope(&bad).is_err());
    }

    // Version 8 has no instance list types after the avatar state.
    bytes.truncate(bytes.len() - types_len);
    assert!(
        decode_travel_envelope(&bytes).is_err(),
        "a version 9 envelope without its instance list types is corrupt"
    );
    bytes[4..8].copy_from_slice(&8u32.to_le_bytes());
    let v8 = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(v8.version, 8);
    assert_eq!(
        v8.instance_types, None,
        "a version 8 trip has no instance list types"
    );
    assert_eq!(
        v8.departure_inputs.as_ref().unwrap().action_serial,
        Some(189)
    );
    // A version 8 trip written again (a resume) stays version 8.
    assert_eq!(encode_travel_envelope(&v8).unwrap(), bytes);
    let record = v8;

    // Version 7 has no avatar state or serial after the inputs.
    let avatar = record.departure_inputs.as_ref().and_then(|inputs| {
        inputs
            .avatar
            .as_ref()
            .map(|avatar| (avatar, inputs.action_serial))
    });
    let avatar_len = postcard::to_allocvec(&avatar).unwrap().len();
    bytes.truncate(bytes.len() - avatar_len);
    assert!(
        decode_travel_envelope(&bytes).is_err(),
        "a version 8 envelope without its avatar state is corrupt"
    );
    bytes[4..8].copy_from_slice(&7u32.to_le_bytes());
    let v7 = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(v7.version, 7);
    let inputs = v7.departure_inputs.as_ref().unwrap();
    assert_eq!(inputs.avatar, None, "a version 7 trip has no avatar state");
    assert_eq!(inputs.action_serial, None, "nor the game's action serial");
    assert_eq!(inputs.crt, CrtRng::from_state(0x89ab));
    // A version 7 trip written again (a resume) stays version 7.
    assert_eq!(encode_travel_envelope(&v7).unwrap(), bytes);
    let record = v7;

    // Version 6 has no inputs after the tail.
    let inputs_len = postcard::to_allocvec(&record.departure_inputs)
        .unwrap()
        .len();
    bytes.truncate(bytes.len() - inputs_len);
    assert!(
        decode_travel_envelope(&bytes).is_err(),
        "a version 7 envelope without its inputs is corrupt"
    );
    bytes[4..8].copy_from_slice(&6u32.to_le_bytes());
    let v6 = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(v6.version, 6);
    assert_eq!(v6.departure_tail, Some(0x1001));
    assert_eq!(v6.departure_inputs, None, "a version 6 trip has no inputs");
    // A version 6 trip written again (a resume) stays version 6.
    assert_eq!(encode_travel_envelope(&v6).unwrap(), bytes);
    let record = PersistedTravelRecord {
        version: 6,
        departure_inputs: None,
        ..record
    };
    // A trip an API asked for has no tail.
    let untailed = PersistedTravelRecord {
        departure_tail: None,
        ..record.clone()
    };
    let api = decode_travel_envelope(&encode_travel_envelope(&untailed).unwrap()).unwrap();
    assert_eq!(api.departure_tail, None);

    // Version 5 has no tail after the departure tokens (here a Some
    // tag and a two-byte varint).
    bytes.truncate(bytes.len() - 3);
    assert!(
        decode_travel_envelope(&bytes).is_err(),
        "a version 6 envelope without its tail is corrupt"
    );
    bytes[4..8].copy_from_slice(&5u32.to_le_bytes());
    let v5 = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(v5.version, 5);
    assert_eq!(v5.departure_tokens, [7, -3]);
    assert_eq!(v5.departure_tail, None, "a version 5 trip has no tail");
    let record = PersistedTravelRecord {
        version: 5,
        ..untailed
    };
    // A trip that wrote no tokens says so.
    let none = decode_travel_envelope(
        &encode_travel_envelope(&PersistedTravelRecord {
            departure_tokens: Vec::new(),
            ..record.clone()
        })
        .unwrap(),
    )
    .unwrap();
    assert!(none.departure_tokens.is_empty());

    // Version 4 has no departure tokens after the arrival family (here
    // a length and two zig-zag varints).
    bytes.truncate(bytes.len() - 3);
    bytes[4..8].copy_from_slice(&4u32.to_le_bytes());
    let v4 = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(keys(&v4), [0x0005_7000, 0x0005_1000]);
    assert_eq!(v4.version, 4);
    assert_eq!(v4.arrival, Some(ArrivalFamily::Solo));
    assert!(
        v4.departure_tokens.is_empty(),
        "a version 4 trip wrote no tokens"
    );
    // A version 5 envelope without them is corrupt, not version 4.
    let mut short = bytes.clone();
    short[4..8].copy_from_slice(&5u32.to_le_bytes());
    assert!(decode_travel_envelope(&short).is_err());

    // Versions before 4 have no arrival family after the payload.
    bytes.pop();
    bytes[4..8].copy_from_slice(&3u32.to_le_bytes());
    let v3 = decode_travel_envelope(&bytes).unwrap();
    assert_eq!(keys(&v3), [0x0005_7000, 0x0005_1000]);
    assert_eq!(v3.arrival, None);

    for old in [1u32, 2] {
        bytes[4..8].copy_from_slice(&old.to_le_bytes());
        let then = decode_travel_envelope(&bytes).unwrap();
        assert_eq!(keys(&then), [0x0005_1000, 0x0005_7000]);
        assert_eq!(then.version, old);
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

/// A trip written before envelope version 4 recorded no arrival
/// family; it is worked out from who traveled.
#[test]
fn a_trip_from_before_version_4_derives_its_arrival_family() {
    use ArrivalFamily::{Family, Group, Solo};
    use TravelDestination::{Downtown, MagicTown, OldTown, StudioTown, VacationIsland};
    let household = [1, 2, 3];
    let zoning = BTreeMap::from([(90, 1)]);
    let derived = |destination, house, is_date, travelers: &[u32], household: &[u32]| {
        ArrivalFamily::derived(destination, house, &zoning, is_date, travelers, household)
    };
    // Magic Town's community lots: from who traveled.
    assert_eq!(derived(MagicTown, 93, true, &[1, 9], &household), Solo);
    assert_eq!(derived(MagicTown, 93, false, &[2], &household), Solo);
    assert_eq!(
        derived(MagicTown, 93, false, &[3, 1, 2], &household),
        Family
    );
    assert_eq!(derived(MagicTown, 93, false, &[1, 2], &household), Group);
    assert_eq!(derived(MagicTown, 93, false, &[1], &[1]), Family);
    // Magic Town's residential lots have no native arrival.
    assert_eq!(derived(MagicTown, 90, false, &[2], &household), Group);
    // The destination decides where the plan allows one party.
    assert_eq!(derived(Downtown, 21, false, &[1], &[1]), Solo);
    assert_eq!(derived(StudioTown, 81, false, &[1], &[1]), Solo);
    assert_eq!(
        derived(VacationIsland, 40, false, &[1, 2], &household),
        Family
    );
    assert_eq!(derived(OldTown, 58, false, &[1], &household), Family);
}

/// The departure records the arrival family after the payload
/// (version 4), and a resumed trip, whether written as version 4 or
/// rewritten as version 3, holds the solo traveler's family 0 with
/// global 9 at 0 (0x4f1c87..0x4f1cec).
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
    assert_eq!(record.arrival, Some(ArrivalFamily::Solo));
    drop(check("version 5"));

    let older = as_version(&envelope, 3);
    store
        .save_lot_and_neighborhood_checked("UserData", 5, None, &older, &snapshot.neighborhood, &[])
        .unwrap()
        .unwrap();
    assert_eq!(decode_travel_envelope(&older).unwrap().arrival, None);
    let mut resumed = check("version 3");
    // The return checks the destination's family against the same
    // derived arrival, and the funds come home.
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
