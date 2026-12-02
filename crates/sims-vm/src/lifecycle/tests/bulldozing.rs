//! Bulldozing, and deleted characters on other lots.

use super::*;

#[test]
fn pool_byte_0x10_marks_lot_built_at_zero_cost() {
    let mut world = World::empty();
    world.size = 8;
    let full = FULL_SIZE as usize;
    world.arrays.insert(
        TILE_FLAGS[0],
        sims_formats::lot::Array {
            width: full,
            height: full,
            stride: 1,
            encoding: 0,
            data: vec![0u8; full * full],
        },
    );
    world.arrays.insert(
        FLOORS[0],
        sims_formats::lot::Array {
            width: full,
            height: full,
            stride: 2,
            encoding: 0,
            data: vec![0u8; full * full * 2],
        },
    );
    world.arrays.insert(
        WALLS[0],
        sims_formats::lot::Array {
            width: full,
            height: full,
            stride: WALL_CELL,
            encoding: 0,
            data: vec![0u8; full * full * WALL_CELL],
        },
    );
    let mut pool = vec![0xffu8; full * full];
    // Cell (2, 2) has exact 0x10 sentinel (0x47b1cc: built=true, cost=0).
    pool[2 * full + 2] = 0x10;
    world.arrays.insert(
        POOL_ARRAY,
        sims_formats::lot::Array {
            width: full,
            height: full,
            stride: 1,
            encoding: 0,
            data: pool,
        },
    );
    let prices = LotPrices {
        pool: 99,
        ..LotPrices::default()
    };
    let (value, built) = architecture_value_and_built(&world, &prices);
    assert_eq!(value, 0, "pool byte 0x10 adds zero cost");
    assert!(built, "pool byte 0x10 still marks global 22 built");

    // Cell (2, 3) with value < 0x10 adds prices.pool.
    world.arrays.get_mut(&POOL_ARRAY).unwrap().data[2 * full + 3] = 0x05;
    let (value2, built2) = architecture_value_and_built(&world, &prices);
    assert_eq!(value2, 99);
    assert!(built2);
}

#[test]
fn bulldoze_off_lot_ignores_flag_0x10_and_removes_group_from_non_lead_tile() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("bulldoze-edge-predicates");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();
    let mut goth = enter_lot(&root, &store, "UserData", 5, &[3], no_frames).unwrap();

    // 1. Off-lot non-controller (`words[42] == 0`) with `FLAG_NOT_VALUED`
    //    (0x10) set must still be marked removable on bulldoze (`0x4274e2`).
    let interp = Interpreter::new(&goth.program, &goth.catalog, Stream::Global);
    let off_lot_non_ctrl = goth
        .world
        .order
        .iter()
        .copied()
        .find(|&id| {
            !goth.world.indicators.contains(&id)
                && goth.world.objects[&id].person.is_none()
                && goth.world.objects[&id].multipart.is_none()
                && interp
                    .words(&goth.world, id)
                    .is_ok_and(|w| w[DEF_GLOBAL_CONTROLLER] == 0)
        })
        .expect("Goth lot has a single-tile non-controller object");
    {
        let obj = goth.world.objects.get_mut(&off_lot_non_ctrl).unwrap();
        obj.position = [-16, -16, 1];
        obj.data[DATA_FLAGS] |= FLAG_NOT_VALUED;
    }
    assert!(
        should_remove_on_evict_or_bulldoze(&interp, &mut goth.world, off_lot_non_ctrl, true),
        "off-lot non-controller with flag 0x10 must be removed on bulldoze (0x4274e2)"
    );

    // 2. Multi-tile group whose lead tile is marked `FLAG_NOT_VALUED` (0x10)
    //    while a non-lead tile is unlocked & unflagged must still be
    //    deleted as a whole group when `bulldoze` scans all registered IDs.
    let (lead_id, non_lead_id) = goth
        .world
        .order
        .iter()
        .copied()
        .find_map(|id| {
            let obj = goth.world.objects.get(&id)?;
            let part = obj.multipart.as_ref()?;
            if part.parent != 0 && !goth.world.indicators.contains(&id) {
                Some((u16::try_from(part.parent).ok()?, id))
            } else {
                None
            }
        })
        .expect("Goth lot has a multi-tile object");
    let lead_guid = goth.world.objects[&lead_id].guid;
    // Make the lead tile fail both `valued` (set FLAG_NOT_VALUED) and the
    // on-lot check while leaving the non-lead tile removable on bulldoze.
    goth.world.objects.get_mut(&lead_id).unwrap().data[DATA_FLAGS] |= FLAG_NOT_VALUED;
    goth.world.objects.get_mut(&non_lead_id).unwrap().data[DATA_FLAGS] &= !FLAG_NOT_VALUED;
    // Also test Magic Controller (`0xb6c90029`) writeback on the same save.
    if let Some(ctrl_id) = goth
        .world
        .order
        .iter()
        .copied()
        .find(|&id| goth.world.objects[&id].guid == 0xb6c9_0029)
    {
        let attrs = &mut goth.world.objects.get_mut(&ctrl_id).unwrap().attributes;
        if attrs.len() >= 6 {
            for (i, slot) in attrs.iter_mut().take(6).enumerate() {
                *slot = 1000 + i as i16;
            }
        }
    }
    save_and_leave_lot(&root, &store, "UserData", &mut goth).unwrap();

    let nh_saved = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(
        nh_saved.families[&5].magic_history().unwrap(),
        Some([1000, 1001, 1002, 1003, 1004, 1005]),
        "Magic Controller attributes 0..6 must merge into FAMI v9 magic_history on save"
    );

    let _ = bulldoze(&root, &store, "UserData", 5).unwrap();
    let after_doze = enter_lot(
        &root,
        &store,
        "UserData",
        5,
        &[3],
        Frames::parse("none").unwrap(),
    )
    .unwrap();
    assert!(
        after_doze
            .world
            .objects
            .values()
            .all(|o| o.id != lead_id && o.id != non_lead_id && o.guid != lead_guid),
        "multi-tile group whose non-lead tile qualifies must be removed on bulldoze"
    );
}

#[test]
fn bulldozing_lot_allows_another_imported_lot_with_unused_deleted_objt_to_open() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("unused-deleted-objt");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();

    // Append an unused `objt` entry for Goth House 5 tombstone `0x7757D9EE`
    // to House 7's imported base `House07.iff`.
    let orig_bytes = store.load_base_house("UserData", 7).unwrap().unwrap();
    let iff = sims_formats::iff::Iff::parse(orig_bytes).unwrap();
    let mut rebuilt = Vec::new();
    rebuilt.extend_from_slice(b"IFF FILE 2.5:TYPE FOLLOWED BY SIZE\0 JAMIE DOORNBOS & MAXIS 1");
    rebuilt.extend_from_slice(&0u32.to_be_bytes()); // no rsmp offset
    for chunk in &iff.chunks {
        if &chunk.tag == b"rsmp" {
            continue;
        }
        let mut payload = iff.data(chunk).to_vec();
        if &chunk.tag == b"objt" {
            let parsed = sims_formats::lot::ObjectTypes::parse(&payload).unwrap();
            let new_id = parsed
                .entries
                .iter()
                .map(|e| e.id)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            payload.extend_from_slice(&0x7757_D9EEu32.to_le_bytes());
            payload.extend_from_slice(&0u32.to_le_bytes());
            payload.extend_from_slice(&0u32.to_le_bytes());
            payload.extend_from_slice(&new_id.to_le_bytes());
            payload.extend_from_slice(&2u16.to_le_bytes());
            payload.extend_from_slice(b"tomb\0\0");
            if parsed.version == 3 {
                payload.extend_from_slice(&0u32.to_le_bytes());
            }
        }
        let total_size = (76 + payload.len()) as u32;
        rebuilt.extend_from_slice(&chunk.tag);
        rebuilt.extend_from_slice(&total_size.to_be_bytes());
        rebuilt.extend_from_slice(&chunk.id.to_be_bytes());
        rebuilt.extend_from_slice(&chunk.flags.to_be_bytes());
        let mut label = [0u8; 64];
        let raw_label = chunk.label.as_bytes();
        let n = raw_label.len().min(63);
        label[..n].copy_from_slice(&raw_label[..n]);
        rebuilt.extend_from_slice(&label);
        rebuilt.extend_from_slice(&payload);
    }
    store.save_base_house("UserData", 7, &rebuilt).unwrap();

    let no_frames = Frames::parse("none").unwrap();
    // Opens cleanly before Bulldozing House 5.
    let _before = enter_lot(&root, &store, "UserData", 7, &[3], no_frames.clone()).unwrap();
    // Bulldoze House 5: deletes `0x7757D9EE` character file from REDB.
    let report = bulldoze(&root, &store, "UserData", 5).unwrap();
    assert!(report.deleted_tombstones >= 1);
    // Must STILL open cleanly after Bulldozing House 5!
    let mut after = enter_lot(&root, &store, "UserData", 7, &[3], no_frames).unwrap();
    after.step().unwrap();
}

#[test]
fn recreating_deleted_made_character_guid_leaves_neighborhood_loadable() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("reuse-deleted-made-guid");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();

    // 1. Add a runtime-made character `0x61520029` homed on House 5
    //    (non-member), save House 5, then bulldoze House 5 (deleting it).
    let guid = 0x6152_0029u32;
    let mut house5 = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    let template_guid = house5.world.objects[&house5.world.people[0]].guid;
    let next_file = house5
        .world
        .characters
        .made
        .values()
        .map(|c| c.file)
        .max()
        .unwrap_or(900)
        + 1;
    house5.world.characters.made.insert(
        guid,
        sims_sim::characters::Character {
            template: template_guid,
            file: next_file,
            strings: BTreeMap::new(),
        },
    );
    let new_nbr_id = (house5.world.neighbors.slots.len() as i16) + 1;
    let mut data = vec![0i16; sims_sim::neighbors::PERSON_WORDS];
    data[PERSON_HOME] = 5;
    house5
        .world
        .neighbors
        .slots
        .push(Some(sims_sim::neighbors::Neighbor {
            id: new_nbr_id,
            guid,
            revision: 9,
            data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }));
    save_and_leave_lot(&root, &store, "UserData", &mut house5).unwrap();

    let dozed = bulldoze(&root, &store, "UserData", 5).unwrap();
    assert!(dozed.deleted_tombstones >= 1);
    assert!(
        store
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .deleted_characters
            .contains(&guid)
    );

    // 2. Recreate the exact same GUID `0x61520029` on House 7 and save.
    let mut house7 = enter_lot(&root, &store, "UserData", 7, &[3], no_frames.clone()).unwrap();
    house7.world.characters.made.insert(
        guid,
        sims_sim::characters::Character {
            template: template_guid,
            file: next_file + 1,
            strings: BTreeMap::new(),
        },
    );
    let nbr_id2 = (house7.world.neighbors.slots.len() as i16) + 1;
    let mut data2 = vec![0i16; sims_sim::neighbors::PERSON_WORDS];
    data2[PERSON_HOME] = 7;
    house7
        .world
        .neighbors
        .slots
        .push(Some(sims_sim::neighbors::Neighbor {
            id: nbr_id2,
            guid,
            revision: 9,
            data: data2,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }));
    save_and_leave_lot(&root, &store, "UserData", &mut house7).unwrap();

    // 3. `deleted_characters` no longer suppresses `guid`, and unrelated
    //    House 4 opens cleanly!
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(!nh.deleted_characters.contains(&guid));
    assert!(nh.made_characters.made.contains_key(&guid));
    let _house4 = enter_lot(&root, &store, "UserData", 4, &[3], no_frames).unwrap();
}

#[test]
fn bulldozing_lot_strips_deleted_character_instance_from_another_imported_base_house() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("bulldoze-strips-base-instance");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();

    // Remove Bob Newbie (`0x32AA2056`) from family 1 and set his NBRS home
    // to House 5 while leaving imported base `House07.iff` untouched.
    let bob_guid = 0x32AA_2056u32;
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    nh.families
        .get_mut(&1)
        .unwrap()
        .members
        .retain(|&g| g != bob_guid);
    for nbr in nh.neighbors.iter_mut().flatten() {
        if nbr.guid == bob_guid {
            nbr.person_data[PERSON_HOME] = 5;
        }
    }
    store.save_neighborhood("UserData", &nh).unwrap();

    // House 7 opens before bulldozing House 5.
    let _before = enter_lot(&root, &store, "UserData", 7, &[3], no_frames.clone()).unwrap();

    // Bulldoze House 5: deletes Bob Newbie's loose `.iff` and NBRS record.
    let _ = bulldoze(&root, &store, "UserData", 5).unwrap();
    let nh_after = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(nh_after.deleted_characters.contains(&bob_guid));

    // Base `House07.iff` (still containing Bob's `ObjM` instance) must
    // strip Bob cleanly and open + step without error!
    let mut after = enter_lot(&root, &store, "UserData", 7, &[3], no_frames.clone()).unwrap();
    assert!(after.world.objects.values().all(|o| o.guid != bob_guid));
    after.step().unwrap();

    // Now save a runtime-made replacement reusing Bob's deleted loose GUID
    // (`0x32AA2056`) on House 4 (clearing `deleted_characters` while
    // `deleted_at_epoch` retains the deletion epoch): untouched imported
    // base `House07.iff` MUST STILL parse, strip the stale base instance,
    // and open + step cleanly!
    move_in(&root, &store, "UserData", 2, 4).unwrap();
    let mut house4 = enter_lot(&root, &store, "UserData", 4, &[3], no_frames.clone()).unwrap();
    let template_guid = house4.world.objects[&house4.world.people[0]].guid;
    house4.world.characters.made.insert(
        bob_guid,
        sims_sim::characters::Character {
            template: template_guid,
            file: 905,
            strings: BTreeMap::new(),
        },
    );
    let new_nbr_id = (house4.world.neighbors.slots.len() as i16) + 1;
    let mut new_data = vec![0i16; sims_sim::neighbors::PERSON_WORDS];
    new_data[PERSON_HOME] = 4;
    new_data[61] = 2;
    house4
        .world
        .neighbors
        .slots
        .push(Some(sims_sim::neighbors::Neighbor {
            id: new_nbr_id,
            guid: bob_guid,
            revision: 9,
            data: new_data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }));
    save_and_leave_lot(&root, &store, "UserData", &mut house4).unwrap();

    let mut after_reuse = enter_lot(&root, &store, "UserData", 7, &[3], no_frames).unwrap();
    assert!(
        after_reuse
            .world
            .objects
            .values()
            .all(|o| o.guid != bob_guid)
    );
    after_reuse.step().unwrap();
}

#[test]
fn reusing_deleted_guid_purges_stale_visitor_on_older_saved_lot() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("reuse-guid-purges-stale-visitor");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();

    // 1. Create runtime-made character `0x61520029` homed on House 5
    //    (non-member) and save House 5.
    let guid = 0x6152_0029u32;
    let mut house5 = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    let template_guid = house5.world.objects[&house5.world.people[0]].guid;
    house5.world.characters.made.insert(
        guid,
        sims_sim::characters::Character {
            template: template_guid,
            file: 901,
            strings: BTreeMap::new(),
        },
    );
    let old_nbr_id = (house5.world.neighbors.slots.len() as i16) + 1;
    let mut data = vec![0i16; sims_sim::neighbors::PERSON_WORDS];
    data[PERSON_HOME] = 5;
    house5
        .world
        .neighbors
        .slots
        .push(Some(sims_sim::neighbors::Neighbor {
            id: old_nbr_id,
            guid,
            revision: 9,
            data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }));
    save_and_leave_lot(&root, &store, "UserData", &mut house5).unwrap();

    // 2. Save House 7 containing a live visitor instance of `0x61520029`
    //    BEFORE House 5 is bulldozed.
    let mut house7 = enter_lot(&root, &store, "UserData", 7, &[3], no_frames.clone()).unwrap();
    let template_id = house7.world.people[0];
    let stale_visitor_id = house7.world.objects.keys().copied().max().unwrap_or(100) + 1;
    let next_type = house7.world.types.keys().copied().max().unwrap_or(0) + 1;
    house7.world.types.insert(next_type, guid);
    let mut visitor = house7.world.objects[&template_id].clone();
    visitor.id = stale_visitor_id;
    visitor.guid = guid;
    visitor.selected = false;
    if let Some(person) = visitor.person.as_mut() {
        person.data[31] = old_nbr_id;
        person.data[PERSON_HOME] = 5;
        person.data[61] = 0;
    }
    house7.world.objects.insert(stale_visitor_id, visitor);
    house7.world.order.push(stale_visitor_id);
    house7.world.people.push(stale_visitor_id);
    // An outfit the visitor was dressed in there (routine 29). A type
    // made on a lot keeps its rows with the lot.
    let stale_row = "f100mafit_x,BODY=f100mafitlgt_stale".to_owned();
    house7
        .world
        .made_outfits
        .entry(guid)
        .or_default()
        .insert(30, stale_row.clone());
    save_and_leave_lot(&root, &store, "UserData", &mut house7).unwrap();
    let saved7 = store.load_lot_snapshot("UserData", 7).unwrap().unwrap();
    let saved7 = Saved::decode(saved7.saved_lot.as_deref().unwrap()).unwrap();
    assert_eq!(
        saved7
            .world
            .made_outfits
            .get(&guid)
            .and_then(|r| r.get(&30)),
        Some(&stale_row)
    );

    // 3. Bulldoze House 5: deletes `0x61520029` (advancing `deletion_epoch`).
    let dozed = bulldoze(&root, &store, "UserData", 5).unwrap();
    assert!(dozed.deleted_tombstones >= 1);

    // 4. Create a replacement character reusing `0x61520029` in family 2 on
    //    House 4 and save House 4.
    move_in(&root, &store, "UserData", 2, 4).unwrap();
    let mut house4 = enter_lot(&root, &store, "UserData", 4, &[3], no_frames.clone()).unwrap();
    house4.world.characters.made.insert(
        guid,
        sims_sim::characters::Character {
            template: template_guid,
            file: 902,
            strings: BTreeMap::new(),
        },
    );
    let new_nbr_id = (house4.world.neighbors.slots.len() as i16) + 1;
    let mut new_data = vec![0i16; sims_sim::neighbors::PERSON_WORDS];
    new_data[PERSON_HOME] = 4;
    new_data[61] = 2;
    house4
        .world
        .neighbors
        .slots
        .push(Some(sims_sim::neighbors::Neighbor {
            id: new_nbr_id,
            guid,
            revision: 9,
            data: new_data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }));
    save_and_leave_lot(&root, &store, "UserData", &mut house4).unwrap();

    // 5. Reopening older saved House 7 MUST purge the stale pre-bulldoze
    //    visitor `stale_visitor_id` instead of reviving it attached to the
    //    replacement's NBRS record!
    let mut house7_after =
        enter_lot(&root, &store, "UserData", 7, &[3], no_frames.clone()).unwrap();
    assert!(
        !house7_after.world.objects.contains_key(&stale_visitor_id),
        "stale pre-bulldoze visitor must be purged when reopening House 7 after GUID reuse"
    );
    assert!(
        house7_after.world.objects.values().all(|o| o.guid != guid),
        "reused GUID must not revive the deleted visitor on older saved House 7"
    );
    assert!(
        !house7_after.world.made_outfits.contains_key(&guid),
        "the deleted visitor's outfit rows go with it, not to the replacement"
    );
    house7_after.step().unwrap();
    // And House 4 (saved at the newer epoch) still opens cleanly!
    let mut house4_after = enter_lot(&root, &store, "UserData", 4, &[3], no_frames).unwrap();
    assert!(house4_after.world.neighbors.first_of(guid).is_some());
    house4_after.step().unwrap();
}

#[test]
fn bulldozing_lot_strips_far_archived_deleted_character_from_imported_base_house() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("bulldoze-far-archived-base-instance");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();

    // Replace Bob Newbie's loose `User00000.iff` with a FAR archive
    // containing `User00000.iff` (so bulldozing House 5 cannot delete the
    // FAR and Bob's OBJD stays in `catalog`).
    let bob_guid = 0x32AA_2056u32;
    let bob_bytes = std::fs::read(root.join("UserData/Characters/User00000.iff")).unwrap();
    let member_name = b"User00000.iff";
    let data_offset = 16u32;
    let manifest_offset = data_offset + bob_bytes.len() as u32;
    let mut far = Vec::new();
    far.extend_from_slice(b"FAR!byAZ");
    far.extend_from_slice(&1u32.to_le_bytes());
    far.extend_from_slice(&manifest_offset.to_le_bytes());
    far.extend_from_slice(&bob_bytes);
    far.extend_from_slice(&1u32.to_le_bytes());
    far.extend_from_slice(&(bob_bytes.len() as u32).to_le_bytes());
    far.extend_from_slice(&(bob_bytes.len() as u32).to_le_bytes());
    far.extend_from_slice(&data_offset.to_le_bytes());
    far.extend_from_slice(&(member_name.len() as u32).to_le_bytes());
    far.extend_from_slice(member_name);

    // Save the FAR into REDB and remove the loose `User00000.iff` key.
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    nh.families
        .get_mut(&1)
        .unwrap()
        .members
        .retain(|&g| g != bob_guid);
    for nbr in nh.neighbors.iter_mut().flatten() {
        if nbr.guid == bob_guid {
            nbr.person_data[PERSON_HOME] = 5;
        }
    }
    store
        .save_character_file("UserData", "bob.far", &far)
        .unwrap();
    // Remove loose `User00000.iff` via `save_lot_and_neighborhood_checked`
    // (saving House 5? No, remove only the character file via neighborhood
    // store update — wait: just overwrite `User00000.iff`? No, removing it
    // leaves ONLY `bob.far`!).
    let cur = store.load_neighborhood("UserData").unwrap().unwrap();
    let house9_bytes = store.load_base_house("UserData", 9).unwrap().unwrap();
    nh.instance_id = cur.instance_id;
    nh.revision = cur.revision;
    let _ = store
        .save_lot_and_neighborhood_checked(
            "UserData",
            9,
            Some((cur.instance_id, cur.revision)),
            &house9_bytes,
            &nh,
            &["User00000.iff".to_owned()],
        )
        .unwrap()
        .unwrap();

    // Bulldoze House 5: deletes Bob from NBRS and marks him in
    // `deleted_characters`, while `bob.far` remains in REDB & `catalog`.
    let _ = bulldoze(&root, &store, "UserData", 5).unwrap();
    assert!(
        store
            .load_character_files("UserData")
            .unwrap()
            .contains_key("bob.far")
    );

    // Untouched base `House07.iff` (still containing Bob object 105) must
    // strip Bob cleanly even though his OBJD is still in `catalog` via FAR!
    let mut after = enter_lot(&root, &store, "UserData", 7, &[3], no_frames).unwrap();
    assert!(after.world.objects.values().all(|o| o.guid != bob_guid));
    after.step().unwrap();
}
