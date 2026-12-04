//! Saving lots and households, spliced name lookups, and entering a lot from the store.

use super::*;

#[test]
fn a_lot_save_deletes_characters_of_no_family_and_no_home_that_no_family_lists() {
    // 0x4287cf..0x4287f2: a character's record with words 61 and 67 both
    // 0; 0x42703d: and no family lists it.
    let record = |id: i16, guid: u32, family: i16, home: i16| {
        let mut data = vec![0; 256];
        data[PERSON_FAMILY] = family;
        data[PERSON_HOME] = home;
        sims_sim::neighbors::Neighbor {
            id,
            guid,
            revision: 9,
            data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }
    };
    let mut world = World::empty();
    world.neighbors.slots = vec![
        Some(record(1, 0x10, 0, 0)),
        Some(record(2, 0x20, 0, 0)),
        None,
        Some(record(4, 0x30, 0, 5)),
        Some(record(5, 0x40, 3, 0)),
        Some(record(6, 0x50, 0, 0)),
        Some(record(7, 0x60, 0, 0)),
    ];
    // 0x20 is no character; 0x50 a stored family lists; 0x60 the lot's;
    // 0x70 was made in play.
    world.neighbors.slots.push(Some(record(8, 0x70, 0, 0)));
    world.characters.made.insert(
        0x70,
        sims_sim::characters::Character {
            template: 0x10,
            file: 1,
            strings: BTreeMap::new(),
        },
    );
    let characters = BTreeSet::from([0x10, 0x30, 0x40, 0x50, 0x60, 0x70]);
    world.families.push(sims_sim::neighbors::Family {
        id: 1,
        house: 0,
        members: vec![0x60],
        friends: 0,
        stale: false,
    });
    let listed = BTreeSet::from([0x50]);
    assert_eq!(orphans_of(&characters, &world, &listed), vec![(1, 0x10)]);
    // A GUID goes whole: with a second record of 0x10 that has a home,
    // neither goes (the tombstone would orphan it); with a second
    // orphaned one, both go.
    world.neighbors.slots.push(Some(record(9, 0x10, 0, 2)));
    assert!(orphans_of(&characters, &world, &listed).is_empty());
    world.neighbors.slots[8] = Some(record(9, 0x10, 0, 0));
    assert_eq!(
        orphans_of(&characters, &world, &listed),
        vec![(1, 0x10), (9, 0x10)]
    );
    // A record whose ID names another slot keeps its GUID.
    world.neighbors.slots[8] = Some(record(10, 0x10, 0, 0));
    assert!(orphans_of(&characters, &world, &listed).is_empty());
    // Files: only a loose file all of whose definitions go.
    assert!(
        orphan_character_files(
            &BTreeMap::from([
                ("a.far".to_owned(), Vec::new()),
                ("b.iff".to_owned(), b"not an iff".to_vec()),
            ]),
            &[(1, 0x10)],
        )
        .is_empty()
    );
}

#[test]
fn a_family_whose_members_have_no_record_neither_moves_in_nor_outlives_a_save() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("family-without-records");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let mut ghost = nh.family_in(5).unwrap().1.clone();
    ghost.house = 0;
    ghost.budget = 1_000_000;
    ghost.members = vec![0x7fff_fff1];
    assert!(nh.neighbors.iter().flatten().all(|r| r.guid != 0x7fff_fff1));
    assert!(!nh.families.contains_key(&900));
    nh.families.insert(900, ghost);
    store.save_neighborhood("UserData", &nh).unwrap();
    let before = store.load_neighborhood("UserData").unwrap().unwrap();
    let vacant = (1..=10)
        .find(|&house| before.family_in(house).is_none())
        .unwrap();
    assert!(matches!(
        move_in(&root, &store, "UserData", 900, vacant),
        Err(LifecycleError::FamilyEmpty { family: 900 })
    ));
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(after.revision, before.revision);
    let no_frames = Frames::parse("none").unwrap();
    let mut lot = enter_lot(&root, &store, "UserData", 5, &[3], no_frames).unwrap();
    assert!(lot.world.families.iter().all(|family| family.id != 900));
    save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(!after.families.contains_key(&900));
    assert_eq!(after.families.len(), before.families.len() - 1);

    // The load makes a record for a member whose definition is
    // registered, after it deleted the family for having none.
    let mut nh = after;
    let (other, family) = nh.family_in(7).unwrap();
    let listed = family.clone();
    let members = family.members.clone();
    for slot in &mut nh.neighbors {
        if slot.as_ref().is_some_and(|r| members.contains(&r.guid)) {
            *slot = None;
        }
    }
    store.save_neighborhood("UserData", &nh).unwrap();
    let no_frames = Frames::parse("none").unwrap();
    let mut lot = enter_lot(&root, &store, "UserData", 5, &[3], no_frames).unwrap();
    assert!(lot.world.families.iter().all(|f| f.id != i32::from(other)));
    assert!(lot.world.neighbors.first_of(members[0]).is_some());
    save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(
        after
            .neighbors
            .iter()
            .flatten()
            .any(|r| r.guid == members[0])
    );
    assert!(!after.families.contains_key(&other));

    // So does an eviction's load.
    let mut nh = after;
    nh.families.insert(other, listed);
    for slot in &mut nh.neighbors {
        if slot.as_ref().is_some_and(|r| members.contains(&r.guid)) {
            *slot = None;
        }
    }
    store.save_neighborhood("UserData", &nh).unwrap();
    evict(&root, &store, "UserData", 5).unwrap();
    let after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(
        after
            .neighbors
            .iter()
            .flatten()
            .any(|r| r.guid == members[0])
    );
    assert!(!after.families.contains_key(&other));
}

#[test]
fn saving_empty_household_does_not_block_unrelated_lots() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("empty-household-save");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();

    // Move single-member Bachelor family (id=2) into House 4, clear its
    // sole member (mirroring Generic Sims Call 6 removing the last member),
    // and Save & Leave.
    move_in(&root, &store, "UserData", 2, 4).unwrap();
    let mut house4 = enter_lot(&root, &store, "UserData", 4, &[3], no_frames.clone()).unwrap();
    if let Some(fam2) = house4.world.families.iter_mut().find(|f| f.id == 2) {
        fam2.members.clear();
    }
    save_and_leave_lot(&root, &store, "UserData", &mut house4).unwrap();

    // The empty household must be pruned from stored families, leaving
    // House 4 unoccupied and unrelated Goth House 5 both loadable and
    // bulldozable!
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(!nh.families.contains_key(&2));
    assert!(nh.family_in(4).is_none());

    let mut goth = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    goth.step().unwrap();
    let _ = bulldoze(&root, &store, "UserData", 5).unwrap();
    let _reopened4 = enter_lot(&root, &store, "UserData", 4, &[3], no_frames).unwrap();
}

#[test]
fn enter_lot_in_game_preserves_store_only_character_and_persisted_outfit_across_save() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("enter-lot-in-game-store-roundtrip");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();

    // Enter house 5, persist a store-only runtime-made character and an
    // outfit edit on an existing resident, then save & leave house 5.
    let mut lot5 = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    let resident_guid = lot5
        .world
        .people
        .iter()
        .filter_map(|id| lot5.world.objects.get(id).map(|o| o.guid))
        .find(|g| lot5.program.people.profiles.contains_key(g))
        .expect("house 5 should have a resident with a profile");
    let made_guid = 0x7777_0001u32;
    let next_file = lot5
        .world
        .characters
        .made
        .values()
        .map(|c| c.file)
        .max()
        .unwrap_or(100)
        + 1;
    lot5.world.characters.made.insert(
        made_guid,
        sims_sim::characters::Character {
            template: resident_guid,
            file: next_file,
            strings: BTreeMap::new(),
        },
    );
    let edited_outfit = "store-persisted-outfit-row31".to_owned();
    lot5.world
        .made_outfits
        .entry(resident_guid)
        .or_default()
        .insert(31, edited_outfit.clone());
    assert_eq!(
        commit_outfit_edits(&store, "UserData", &mut lot5).unwrap(),
        1
    );
    let handoff = crate::boot::Handoff {
        game: Some(crate::travel::HeldGame::of(&lot5)),
        indicators_made: true,
        ..Default::default()
    };
    save_and_leave_lot(&root, &store, "UserData", &mut lot5).unwrap();

    // Enter unsaved base house 7 via `enter_lot_in_game`, verify it loads
    // both the store-only character metadata and the store-persisted
    // outfit from `snapshot.character_files`, and save & leave house 7.
    let mut lot7 = enter_lot_in_game(
        &root,
        &store,
        "UserData",
        7,
        &[3],
        no_frames.clone(),
        CrtRng::from_state(1),
        &BTreeSet::new(),
        &handoff,
    )
    .unwrap();
    assert!(
        lot7.world.characters.made.contains_key(&made_guid),
        "enter_lot_in_game must load store-backed made_characters into world.characters"
    );
    assert_eq!(
        lot7.program
            .people
            .profiles
            .get(&resident_guid)
            .and_then(|profile| profile.suit_rows.get(&31))
            .map(String::as_str),
        Some(edited_outfit.as_str()),
        "enter_lot_in_game must load character definitions from snapshot.character_files"
    );
    save_and_leave_lot(&root, &store, "UserData", &mut lot7).unwrap();

    // Neither the store-only character nor the persisted outfit was erased.
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(
        nh.made_characters.made.contains_key(&made_guid),
        "saving a lot opened via enter_lot_in_game must preserve store-only made_characters"
    );
    let files = store.load_character_files("UserData").unwrap();
    assert_eq!(
        outfit_rows::stored_row(&files, resident_guid, 31).as_deref(),
        Some(edited_outfit.as_str()),
        "persisted outfit in store character_files must survive save_and_leave_lot"
    );
    let reopened5 = enter_lot(&root, &store, "UserData", 5, &[3], no_frames).unwrap();
    assert_eq!(
        reopened5
            .program
            .people
            .profiles
            .get(&resident_guid)
            .and_then(|profile| profile.suit_rows.get(&31))
            .map(String::as_str),
        Some(edited_outfit.as_str()),
        "persisted outfit must still load on subsequent lot entry"
    );
}

#[test]
fn boot_from_saved_lot_preserves_deferred_offline_sync_for_occupied_lot() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("deferred-offline-sync-reload");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();
    let mut lot5 = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    let pending = crate::boot::DeferredOfflineSync {
        manual_pause: true,
        mode: Some(crate::PanelMode::Buy),
    };
    lot5.deferred_offline_sync = Some(pending);
    save_and_leave_lot(&root, &store, "UserData", &mut lot5).unwrap();

    let reopened = enter_lot(&root, &store, "UserData", 5, &[3], no_frames).unwrap();
    assert_eq!(
        reopened.deferred_offline_sync,
        Some(pending),
        "neighborhood reload via boot_from_saved_lot must preserve deferred_offline_sync"
    );
}
