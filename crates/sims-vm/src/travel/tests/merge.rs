//! Merging a trip's changes into the latest neighborhood, and purging deleted visitors.

use super::*;

#[test]
fn live_install_mutations_reconcile_motives_skills_fame_outfits_magicoins_tokens_and_relations() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db_path = std::env::temp_dir().join(format!(
        "sims-vm-travel-mutations-{}.redb",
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
    let goth_members = nh.family_in(5).unwrap().1.members.clone();
    let mortimer_guid = goth_members[0];
    let bella_guid = goth_members[1];
    let cassandra_guid = goth_members[2];

    // Pick a non-household adult townie/neighbor belonging to another family
    // (`person_data[61] != 0`) for Downtown Date & family-friend tests.
    let non_goth_adult_guid = nh
        .neighbors
        .iter()
        .flatten()
        .find(|n| {
            !goth_members.contains(&n.guid)
                && n.person_data.len() > PERSON_KIND
                && n.person_data[61] != 0
                && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
        })
        .expect("Complete Collection UserData has non-Goth adult family neighbors")
        .guid;

    let mut goth =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    for _ in 0..5 {
        goth.step().unwrap();
    }
    let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
    let companion_nid = goth
        .world
        .neighbors
        .first_of(non_goth_adult_guid)
        .unwrap()
        .id;

    // Seed initial MagiCoins (100) on Mortimer before departure.
    set_neighbor_token_count(
        &mut goth.world,
        mortimer_nid,
        MAGICOIN_TOKEN_KIND,
        MAGICOIN_TOKEN_GUID,
        100,
    );

    // The companion is famous, so it arrives with a star (0x447a82).
    // Routine 19 makes it from its record, which holds fame (word 81)
    // from revision 8 (`people::persistent_fields`): a record saved by
    // 0x425a69 has revision 9.
    if let Some(row) = goth
        .world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|row| row.guid == non_goth_adult_guid)
    {
        row.revision = people::SAVED_REVISION;
        row.data[PERSON_FAME_LEVEL] = 15;
    }

    // 1. Downtown Date (Mortimer + non-household adult companion) to House 21.
    let date_req = TravelRequest::downtown_date(21, mortimer_guid, non_goth_adult_guid);
    let dep = depart_to_destination(&root, &store, "UserData", &mut goth, &date_req).unwrap();
    let mut dt = dep.destination_lot;
    let session = dep.session;
    assert_eq!(session.travelers.len(), 2);
    assert!(session.travelers[0].is_household_member);
    assert!(!session.travelers[1].is_household_member);
    assert_eq!(session.magic_coins_at_arrival, 100);

    // The departure makes only the leader. The middle ped marker's
    // Generic Sims Call 19 makes the companion from the leader's kind-1
    // token, places both, and links them (EP3 PedMarkers tree 0x100e):
    // the companion's word 77 names the leader, the leader's names the
    // companion, negated.
    let dt_mortimer_id = session.travelers[0].destination_object_id;
    assert_eq!(session.travelers[1].destination_object_id, 0);
    let companion_of = |dt: &crate::boot::Lot| {
        dt.world
            .people
            .iter()
            .copied()
            .find(|&id| dt.world.objects[&id].guid == non_goth_adult_guid)
    };
    assert_eq!(companion_of(&dt), None, "the departure makes no companion");
    let on_lot = |dt: &crate::boot::Lot, id: u16| {
        let position = dt.world.objects[&id].position;
        position[0] >= 0 && position[1] >= 0
    };
    for _ in 0..220 {
        if companion_of(&dt).is_some_and(|id| on_lot(&dt, id)) && on_lot(&dt, dt_mortimer_id) {
            break;
        }
        dt.step_play().unwrap();
    }
    let dt_companion_id = companion_of(&dt).expect("routine 19 makes the companion");
    assert!(
        on_lot(&dt, dt_companion_id),
        "the marker places the companion"
    );
    let date = |id: u16| dt.world.objects[&id].person.as_ref().unwrap().data[PERSON_DATE];
    assert_eq!(date(dt_companion_id), dt_mortimer_id as i16);
    assert_eq!(date(dt_mortimer_id), -(dt_companion_id as i16));
    assert!(
        !dt.world
            .neighbors
            .inventories
            .iter()
            .any(|inv| inv.neighbor == mortimer_nid
                && inv.items.iter().any(|i| i.kind == COMPANION_TOKEN_KIND)),
        "routine 19 took the companion token"
    );

    // The famous companion is not selected: placing it on the lot puts a
    // pooled star over its head (0x447a57 -> 0x447a82). The leader is
    // selected and has none.
    assert!(!dt.world.objects[&dt_companion_id].selected);
    let star_over = |id: u16| {
        dt.world.objects.values().any(|o| {
            o.guid == crate::placement::STAR_MARKER
                && o.data[2] == id as i16
                && dt.world.objects[&id].slots[2].object == o.id as i16
        })
    };
    assert!(
        star_over(dt_companion_id),
        "the famous companion has a star"
    );
    assert!(!star_over(dt_mortimer_id));

    // Mutate funds, motives, skills, fame, accessories, outfits, made_outfits,
    // MagiCoins, souvenir/gift token, and relationship with the date companion!
    let spent_funds = dt.world.budget.funds - 135;
    dt.world.set_funds(spent_funds).unwrap();
    {
        let person = dt
            .world
            .objects
            .get_mut(&dt_mortimer_id)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        person.motives[5] = 77.5; // Hunger
        person.motives[7] = 66.25; // Energy
        person.data[9] = 600; // Cooking skill
        person.data[10] = 500; // Charisma skill
        person.data[PERSON_FAME_LEVEL] = 25; // 2.5 celebrity stars
        person.accessories.push(Accessory {
            name: "xskin-sunglasses".into(),
            binding: "HEAD".into(),
        });
    }
    let mut custom_outfit = dt
        .world
        .person_outfits
        .get(&dt_mortimer_id)
        .cloned()
        .unwrap_or_default();
    custom_outfit.last_dressed = [2, 1, 0, 0];
    dt.world
        .person_outfits
        .insert(dt_mortimer_id, custom_outfit);
    dt.world
        .made_outfits
        .entry(mortimer_guid)
        .or_default()
        .insert(1, "b300mafitlgt_formal".into());
    set_neighbor_token_count(
        &mut dt.world,
        mortimer_nid,
        MAGICOIN_TOKEN_KIND,
        MAGICOIN_TOKEN_GUID,
        145,
    );
    // Gift/souvenir token (`kind = 0`).
    const GIFT_GUID: u32 = 0xfeed_c0de;
    set_neighbor_token_count(&mut dt.world, mortimer_nid, 0, GIFT_GUID, 2);
    // Raise bidirectional relationship with the Downtown date companion.
    for (from, to, score) in [
        (mortimer_nid, companion_nid, 82),
        (companion_nid, mortimer_nid, 76),
    ] {
        let rec = dt.world.neighbors.get_mut(from).unwrap();
        if let Some(row) = rec
            .relationships
            .iter_mut()
            .find(|r| r.target == i32::from(to))
        {
            if row.values.is_empty() {
                row.values.push(score);
            } else {
                row.values[0] = score;
            }
        } else {
            rec.relationships.push(sims_sim::neighbors::Row {
                target: i32::from(to),
                values: vec![score, score],
            });
        }
    }

    // Return home from Downtown and verify EVERY mutation reconciled!
    let ret =
        return_from_destination(&root, &store, &session, &mut dt, &[3], Frames::default()).unwrap();
    let mut home = ret.home_lot;
    assert_eq!(ret.report.funds_at_return, spent_funds);
    assert_eq!(ret.report.funds_delta, -135);
    assert_eq!(ret.report.magic_coins_at_arrival, 100);
    assert_eq!(ret.report.magic_coins_at_return, 145);
    assert_eq!(ret.report.magic_coins_delta, 45);
    assert_eq!(ret.report.returning_travelers.len(), 1);

    // Non-household companion was NOT spawned on Goth House 5.
    assert!(
        !home
            .world
            .people
            .iter()
            .any(|id| home.world.objects[id].guid == non_goth_adult_guid)
    );
    // Non-traveling Bella and Cassandra remain present.
    assert!(
        home.world
            .people
            .iter()
            .any(|id| home.world.objects[id].guid == bella_guid)
    );
    assert!(
        home.world
            .people
            .iter()
            .any(|id| home.world.objects[id].guid == cassandra_guid)
    );

    let home_mortimer_id = ret.report.returning_travelers[0].1;
    let mort = home.world.objects[&home_mortimer_id]
        .person
        .as_ref()
        .unwrap();
    assert_eq!(mort.motives[5], 77.5);
    assert_eq!(mort.motives[7], 66.25);
    assert_eq!(mort.data[9], 600);
    assert_eq!(mort.data[10], 500);
    assert_eq!(mort.data[PERSON_FAME_LEVEL], 25);
    assert_eq!(mort.data[PERSON_DATE], 0, "date link cleared on return");
    // A famous Sim that is not selected comes home with a star over its
    // head (0x447a57 -> 0x447a82); the selected one has the plumb bob.
    let mortimer_selected = home.world.objects[&home_mortimer_id].selected;
    let star_over_mortimer =
        home.world.objects.values().any(|o| {
            o.guid == crate::placement::STAR_MARKER && o.data[2] == home_mortimer_id as i16
        });
    assert_eq!(star_over_mortimer, !mortimer_selected);
    assert!(
        mort.accessories
            .iter()
            .any(|a| a.name == "xskin-sunglasses" && a.binding == "HEAD"),
        "traveler accessories reconciled on return"
    );
    assert_eq!(
        home.world
            .person_outfits
            .get(&home_mortimer_id)
            .unwrap()
            .last_dressed,
        [2, 1, 0, 0]
    );
    // The home lot boots from the character file the return wrote, so
    // Mortimer reads the row from it.
    let profile = crate::people::profile(&home.program.people, &home.world, mortimer_guid).unwrap();
    assert_eq!(
        crate::outfits::read_character_row(&home.world, mortimer_guid, Some(&profile), 1)
            .as_deref(),
        Some("b300mafitlgt_formal")
    );
    assert_eq!(profile.body.as_deref(), Some("b300mafitlgt_formal"));
    assert_eq!(
        neighbor_token_count(
            &home.world,
            mortimer_nid,
            MAGICOIN_TOKEN_KIND,
            MAGICOIN_TOKEN_GUID
        ),
        145
    );
    assert_eq!(
        neighbor_token_count(&home.world, mortimer_nid, 0, GIFT_GUID),
        2
    );
    // Bidirectional relationship persisted to both live world and REDB!
    let live_rel = home
        .world
        .neighbors
        .get(mortimer_nid)
        .unwrap()
        .relationships
        .iter()
        .find(|r| r.target == i32::from(companion_nid))
        .unwrap();
    assert_eq!(live_rel.values[0], 82);
    let stored_after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(stored_after.families[&5].secondary_house(), 0);
    assert_eq!(stored_after.families[&5].budget, spent_funds);
    // The row the trip wrote went into Mortimer's character file with
    // the return, and the saved home lot keeps none of its own.
    let files = store.load_character_files("UserData").unwrap();
    assert_eq!(
        crate::lifecycle::outfit_rows::stored_row(&files, mortimer_guid, 1).as_deref(),
        Some("b300mafitlgt_formal")
    );
    let saved_home = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let saved_home = Saved::decode(saved_home.saved_lot.as_deref().unwrap()).unwrap();
    assert!(!saved_home.made_outfits().contains_key(&mortimer_guid));
    assert!(stored_after.families[&5].friends >= 1);

    // Switching away from famous Mortimer (`fame=25`) via `select_sim`
    // gives him a star (0x446c15) and keeps his fame.
    let bella_id = home
        .world
        .people
        .iter()
        .copied()
        .find(|id| home.world.objects[id].guid == bella_guid)
        .unwrap();
    select_sim(&mut home, bella_id).unwrap();
    assert_eq!(selected(&home.world), Some(bella_id));
    assert_eq!(
        home.world.objects[&home_mortimer_id]
            .person
            .as_ref()
            .unwrap()
            .data[PERSON_FAME_LEVEL],
        25
    );
    select_sim(&mut home, home_mortimer_id).unwrap();
    assert_eq!(selected(&home.world), Some(home_mortimer_id));

    // Famous Mortimer (fame=25) ticks cleanly at home in strict mode,
    // and now qualifies for a complimentary `$0` Studio Town Limo!
    for _ in 0..20 {
        home.step().unwrap();
    }
    let limo_req = TravelRequest {
        transport: Some(TravelTransport::StudioLimo),
        ..TravelRequest::studio_town(81, mortimer_guid)
    };
    let limo_dep = depart_to_destination(&root, &store, "UserData", &mut home, &limo_req).unwrap();
    assert_eq!(limo_dep.session.fare_paid, STUDIO_LIMO_FARE);
    assert_eq!(limo_dep.destination_lot.world.budget.funds, spent_funds);
    let mut st = limo_dep.destination_lot;
    let ret_st = return_from_destination(
        &root,
        &store,
        &limo_dep.session,
        &mut st,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let mut home_final = ret_st.home_lot;
    for _ in 0..20 {
        home_final.step().unwrap();
    }

    // A follower made famous away comes home with its fame, and as it
    // is not selected, with a star (0x447a57 -> 0x447a82).
    let vac_req = TravelRequest::vacation(40, mortimer_guid, VacationAccommodation::None);
    let vac_dep =
        depart_to_destination(&root, &store, "UserData", &mut home_final, &vac_req).unwrap();
    let mut vac = vac_dep.destination_lot;
    let vac_bella_id = vac_dep
        .session
        .travelers
        .iter()
        .find(|t| t.guid == bella_guid)
        .expect("Bella travels with the family")
        .destination_object_id;
    vac.world
        .objects
        .get_mut(&vac_bella_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[PERSON_FAME_LEVEL] = 15;
    let ret_vac = return_from_destination(
        &root,
        &store,
        &vac_dep.session,
        &mut vac,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let back = ret_vac.home_lot;
    let back_bella_id = ret_vac
        .report
        .returning_travelers
        .iter()
        .find(|&&(guid, _)| guid == bella_guid)
        .expect("Bella returns")
        .1;
    let bella = &back.world.objects[&back_bella_id];
    assert_eq!(bella.person.as_ref().unwrap().data[PERSON_FAME_LEVEL], 15);
    assert!(!bella.selected, "the leader is selected on return");
    let held = bella.slots[2].object;
    assert!(
        held > 0
            && back.world.objects.get(&(held as u16)).is_some_and(|o| {
                o.guid == crate::placement::STAR_MARKER && o.data[2] == back_bella_id as i16
            }),
        "the famous follower has a star over her head"
    );
}

#[test]
fn three_way_merge_preserves_unrelated_writes_and_rejects_conflicts() {
    let (mut dest_world, mut base_stored) = fixture_world_and_nh();
    // Seed StoredNeighborhood with matching NBRS, inventories, and TATT.
    base_stored.neighbors = vec![
        Some(sims_formats::neighborhood::Neighbor {
            version: 10,
            version_extra: Some(1),
            name: "Sim1".into(),
            unknown_zero: 0,
            person_mode: 9,
            person_data: dest_world.neighbors.get(1).unwrap().data.clone(),
            id: 1,
            guid: 0x1001,
            unknown_negative: -1,
            relationships: Vec::new(),
        }),
        Some(sims_formats::neighborhood::Neighbor {
            version: 10,
            version_extra: Some(1),
            name: "Sim2".into(),
            unknown_zero: 0,
            person_mode: 9,
            person_data: dest_world.neighbors.get(2).unwrap().data.clone(),
            id: 2,
            guid: 0x1002,
            unknown_negative: -1,
            relationships: Vec::new(),
        }),
        Some(sims_formats::neighborhood::Neighbor {
            version: 10,
            version_extra: Some(1),
            name: "Pet3".into(),
            unknown_zero: 0,
            person_mode: 9,
            person_data: dest_world.neighbors.get(3).unwrap().data.clone(),
            id: 3,
            guid: 0x1003,
            unknown_negative: -1,
            relationships: Vec::new(),
        }),
        Some(sims_formats::neighborhood::Neighbor {
            version: 10,
            version_extra: Some(1),
            name: "Townie4".into(),
            unknown_zero: 0,
            person_mode: 9,
            person_data: dest_world.neighbors.get(4).unwrap().data.clone(),
            id: 4,
            guid: 0x2001,
            unknown_negative: -1,
            relationships: Vec::new(),
        }),
    ];
    base_stored.inventories = vec![
        Some(sims_formats::neighborhood::Inventory {
            neighbor: 1,
            items: vec![sims_formats::neighborhood::InventoryItem {
                kind: MAGICOIN_TOKEN_KIND,
                guid: MAGICOIN_TOKEN_GUID,
                count: 125,
            }],
        }),
        Some(sims_formats::neighborhood::Inventory {
            neighbor: 2,
            items: vec![sims_formats::neighborhood::InventoryItem {
                kind: MAGICOIN_TOKEN_KIND,
                guid: MAGICOIN_TOKEN_GUID,
                count: 25,
            }],
        }),
    ];
    base_stored.type_attributes = Some(sims_formats::tatt::Tatt {
        version: 0,
        packed: true,
        entries: vec![sims_formats::tatt::Entry {
            guid: 0xaaaa_0001,
            values: vec![1, 2],
            count_end: 0,
            end: 0,
        }],
        count_end: 0,
        consumed: 0,
    });
    base_stored
        .families
        .get_mut(&5)
        .unwrap()
        .set_secondary_house(21);
    base_stored.revision = 10;

    let baseline = DepartureBaseline::from_stored(&base_stored, 10, 5);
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
        fare_paid: 50,
        departure_ticks: 0,
        departure_world_ticks: 0,
        departure_clock: (8, 0, 0),
        funds_before_fare: 2_050,
        funds_at_arrival: 2_000,
        magic_coins_at_arrival: 150,
        leader_guid: 0x1001,
        travelers: vec![TravelerRecord {
            guid: 0x1001,
            neighbor_id: 1,
            is_household_member: true,
            home_object_id: Some(1),
            destination_object_id: 1,
            had_hotel_key_before_trip: false,
        }],
    };

    // Destination mutates Sim 1's cooking skill, relationship with 4, and inventory.
    dest_world.neighbors.get_mut(1).unwrap().data[9] = 700;
    dest_world
        .neighbors
        .get_mut(1)
        .unwrap()
        .relationships
        .push(sims_sim::neighbors::Row {
            target: 4,
            values: vec![80, 80],
        });
    set_neighbor_token_count(&mut dest_world, 1, 0, 0xfeed_0001, 1);

    // Concurrent writer advances revision to 11 and edits Townie 4's skill,
    // Sim 2's inventory, Sim 1's relationship with Sim 2 (disjoint target!),
    // and a TATT entry that destination did not change.
    let mut latest = base_stored.clone();
    latest.revision = 11;
    latest.neighbors[3].as_mut().unwrap().person_data[9] = 450;
    latest.neighbors[0].as_mut().unwrap().relationships.push(
        sims_formats::neighborhood::Relationship {
            target: 2,
            values: vec![95, 95],
        },
    );
    latest.inventories[1].as_mut().unwrap().items[0].count = 99;
    latest.type_attributes.as_mut().unwrap().entries[0].values = vec![9, 9];

    // 1. Disjoint concurrent edits merge cleanly with ZERO overwrites,
    //    including preserving a concurrent writer's family 0 bit-3 flag
    //    when the destination visit did not clear it relative to baseline.
    let mut base_family_flags = BTreeMap::from([(0, 0u32), (5, 0u32)]);
    dest_world.family_flags.insert(0, 0);
    latest.families.insert(
        0,
        sims_formats::neighborhood::Family {
            number: 0,
            version: 9,
            house: 0,
            budget: 0,
            architecture_value: 0,
            friends: 0,
            flags: sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
            members: Vec::new(),
            tail: Vec::new(),
        },
    );
    let merged = merge_destination_into_latest_neighborhood(
        &baseline,
        Some(&base_family_flags),
        &latest,
        &dest_world,
        &session,
        1_850,
        50,
    )
    .unwrap();
    assert_ne!(
        merged.families[&0].flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0,
        "concurrent family 0 bit-3 set in latest must not be erased when baseline was 0"
    );
    // Conversely, when baseline had bit 3 set and the destination visit
    // cleared it to 0, the clear propagates onto `merged`.
    base_family_flags.insert(0, sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3);
    let merged_cleared = merge_destination_into_latest_neighborhood(
        &baseline,
        Some(&base_family_flags),
        &latest,
        &dest_world,
        &session,
        1_850,
        50,
    )
    .unwrap();
    assert_eq!(
        merged_cleared.families[&0].flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0,
        "destination bit-3 clear relative to baseline must propagate"
    );
    assert_eq!(merged.neighbors[0].as_ref().unwrap().person_data[9], 700);
    assert_eq!(
        merged.neighbors[3].as_ref().unwrap().person_data[9],
        450,
        "concurrent Townie 4 edit preserved"
    );
    let sim1_rels = relationship_map(&merged.neighbors[0].as_ref().unwrap().relationships);
    assert_eq!(sim1_rels.get(&4), Some(&vec![80, 80]));
    assert_eq!(
        sim1_rels.get(&2),
        Some(&vec![95, 95]),
        "disjoint concurrent relationship row preserved"
    );
    let invs = inventory_map(&merged.inventories);
    assert_eq!(
        invs[&2][0].count, 99,
        "concurrent Sim 2 inventory preserved"
    );
    assert!(invs[&1].iter().any(|it| it.guid == 0xfeed_0001));
    assert_eq!(
        merged.type_attributes.as_ref().unwrap().entries[0].values,
        vec![9, 9],
        "concurrent TATT edit preserved"
    );
    assert_eq!(merged.families[&5].secondary_house(), 0);
    assert_eq!(merged.families[&5].budget, 1_850);

    // 2. Same-Sim core `person_data` conflict is rejected (never silently lost).
    let mut core_conflict = latest.clone();
    core_conflict.neighbors[0].as_mut().unwrap().person_data[9] = 333;
    assert!(matches!(
        merge_destination_into_latest_neighborhood(
            &baseline,
            None,
            &core_conflict,
            &dest_world,
            &session,
            1_850,
            50,
        ),
        Err(TravelError::StaleNeighborhood { .. })
    ));

    // 3. Same-inventory conflict is rejected.
    let mut inv_conflict = latest.clone();
    inv_conflict.inventories[0].as_mut().unwrap().items[0].count = 500;
    assert!(matches!(
        merge_destination_into_latest_neighborhood(
            &baseline,
            None,
            &inv_conflict,
            &dest_world,
            &session,
            1_850,
            50,
        ),
        Err(TravelError::StaleNeighborhood { .. })
    ));

    // 4. Newly created character neighbor-slot collision is rejected.
    let mut slot_dest_world = dest_world.clone();
    slot_dest_world
        .neighbors
        .slots
        .push(Some(make_neighbor(5, 0x9001, 27, 0, 0)));
    let mut slot_conflict = latest.clone();
    slot_conflict
        .neighbors
        .push(Some(sims_formats::neighborhood::Neighbor {
            version: 10,
            version_extra: Some(1),
            name: "ConcurrentNewSim".into(),
            unknown_zero: 0,
            person_mode: 9,
            person_data: vec![0; PERSON_WORDS],
            id: 5,
            guid: 0x9002,
            unknown_negative: -1,
            relationships: Vec::new(),
        }));
    assert!(matches!(
        merge_destination_into_latest_neighborhood(
            &baseline,
            None,
            &slot_conflict,
            &slot_dest_world,
            &session,
            1_850,
            50,
        ),
        Err(TravelError::StaleNeighborhood { .. })
    ));
}

#[test]
fn deleted_frozen_home_visitor_is_purged_on_return_and_abort() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db_path = std::env::temp_dir().join(format!(
        "sims-vm-travel-deleted-visitor-{}.redb",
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
    let goth_members = nh.family_in(5).unwrap().1.members.clone();
    let mortimer_guid = goth_members[0];
    let newbie_guid = nh.family_in(7).unwrap().1.members[0];

    // Enter Goth House 5 and inject a visiting Newbie Sim onto the home lot
    // before departure so the frozen home snapshot contains that visitor.
    let mut goth =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    {
        let interp = Interpreter::new(&goth.program, &goth.catalog, Stream::Global);
        let visitor_id = interp.create_person(&mut goth.world, newbie_guid).unwrap();
        let anchor = find_arrival_anchor(&goth.world, None);
        let pos = find_free_arrival_position(
            &interp,
            &mut goth.world,
            visitor_id,
            anchor,
            &BTreeSet::new(),
        )
        .unwrap();
        place_person_on_tile(&interp, &mut goth.world, visitor_id, pos).unwrap();
    }
    assert!(
        goth.world
            .people
            .iter()
            .any(|id| goth.world.objects[id].guid == newbie_guid)
    );

    // Depart Mortimer to Downtown House 21 (freezing House 5 WITH the visitor).
    let dep = depart_to_destination(
        &root,
        &store,
        "UserData",
        &mut goth,
        &TravelRequest::downtown(21, mortimer_guid),
    )
    .unwrap();
    let mut dt = dep.destination_lot;

    // While Goth is away, delete the visitor's neighbor record in REDB
    // (simulating bulldozing a lot that owned a tombstone visitor).
    let mut nh_now = store.load_neighborhood("UserData").unwrap().unwrap();
    nh_now.deleted_characters.insert(newbie_guid);
    nh_now.deletion_epoch += 1;
    nh_now
        .deleted_at_epoch
        .insert(newbie_guid, nh_now.deletion_epoch);
    for slot in &mut nh_now.neighbors {
        if slot.as_ref().is_some_and(|n| n.guid == newbie_guid) {
            *slot = None;
        }
    }
    store.save_neighborhood("UserData", &nh_now).unwrap();

    // Return home MUST purge the deleted visitor cleanly instead of failing
    // in `attach_neighbor`!
    let ret = return_from_destination(
        &root,
        &store,
        &dep.session,
        &mut dt,
        &[3],
        Frames::default(),
    )
    .unwrap();
    let mut home_after = ret.home_lot;
    assert!(
        !home_after
            .world
            .people
            .iter()
            .any(|id| home_after.world.objects[id].guid == newbie_guid),
        "deleted visitor was purged during return reconciliation"
    );
    for _ in 0..20 {
        home_after.step().unwrap();
    }
}

/// A trip written before departures left a date's companion token
/// (envelope version 1) is still read, and aborting it leaves the
/// leader's kind-1 tokens as they are: that departure wrote none, so a
/// token there was the leader's own.
#[test]
fn aborting_a_version_1_date_keeps_the_leaders_token() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db_path = std::env::temp_dir().join(format!(
        "sims-vm-travel-v1-abort-{}.redb",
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
    let goth_members = nh.family_in(5).unwrap().1.members.clone();
    let mortimer_guid = goth_members[0];
    let companion_guid = nh
        .neighbors
        .iter()
        .flatten()
        .find(|n| {
            !goth_members.contains(&n.guid)
                && n.person_data.len() > PERSON_KIND
                && n.person_data[61] != 0
                && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
        })
        .expect("a non-Goth adult")
        .guid;
    let mut goth =
        crate::lifecycle::enter_lot(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let mortimer_nid = goth.world.neighbors.first_of(mortimer_guid).unwrap().id;
    let date_req = TravelRequest::downtown_date(21, mortimer_guid, companion_guid);
    depart_to_destination(&root, &store, "UserData", &mut goth, &date_req).unwrap();

    let leader_tokens = |stored: &StoredNeighborhood| {
        stored
            .inventories
            .iter()
            .flatten()
            .filter(|i| i.neighbor == mortimer_nid)
            .flat_map(|i| &i.items)
            .filter(|t| t.kind == COMPANION_TOKEN_KIND && t.guid == companion_guid)
            .count()
    };
    // Rewrite the trip as a version 1 envelope, keeping the token as if
    // the leader had held it before the trip.
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    assert_eq!(leader_tokens(&snapshot.neighborhood), 1);
    let envelope = snapshot.saved_lot.clone().unwrap();
    assert_eq!(envelope[4..8], TRAVEL_ENVELOPE_VERSION.to_le_bytes());
    let envelope = as_version(&envelope, 1);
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

    abort_active_trip(&root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        leader_tokens(&after),
        1,
        "the abort took the leader's own token"
    );
}
