//! Committing outfit edits with and without a save.

use super::*;

#[test]
fn outfit_edits_can_be_committed_without_saving_the_lot() {
    // The original writes the character file at the edit (0x587bbd,
    // flushed at 0x41317c), so the edit outlives a lot that is never
    // saved.
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("outfit-rows-at-edit");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();
    let guid = store
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap()
        .family_in(5)
        .unwrap()
        .1
        .members[0];
    let row = || {
        let files = store.load_character_files("UserData").unwrap();
        outfit_rows::stored_row(&files, guid, 31).expect("a character file row")
    };
    let revision = || {
        store
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .revision
    };
    let before = row();
    let edited = format!("{before};edited");

    let mut lot = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    // With no edit, nothing is written.
    let at_entry = revision();
    assert!(!has_uncommitted_outfit_edits(&lot));
    assert_eq!(
        commit_outfit_edits(&store, "UserData", &mut lot).unwrap(),
        0
    );
    assert_eq!(revision(), at_entry);

    lot.world
        .made_outfits
        .entry(guid)
        .or_default()
        .insert(31, edited.clone());
    assert!(has_uncommitted_outfit_edits(&lot));
    let world = lot.world.hash();
    assert_eq!(
        commit_outfit_edits(&store, "UserData", &mut lot).unwrap(),
        1
    );
    assert_eq!(lot.world.hash(), world, "the world is not changed");
    assert_eq!(row(), edited);
    assert!(!has_uncommitted_outfit_edits(&lot));
    assert_eq!(
        commit_outfit_edits(&store, "UserData", &mut lot).unwrap(),
        0
    );
    assert!(
        store
            .load_lot_snapshot("UserData", 5)
            .unwrap()
            .unwrap()
            .saved_lot
            .is_none(),
        "the lot is not saved"
    );

    // The lot lost here (a crash, or left without saving): the next
    // one reads the edit.
    let again = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    let profile = crate::people::profile(&again.program.people, &again.world, guid).unwrap();
    assert_eq!(
        crate::outfits::read_character_row(&again.world, guid, Some(&profile), 31),
        Some(edited)
    );

    // The live lot followed the revision: an edit back is an edit, and
    // the lot still saves.
    lot.world
        .made_outfits
        .get_mut(&guid)
        .unwrap()
        .insert(31, before.clone());
    assert_eq!(
        commit_outfit_edits(&store, "UserData", &mut lot).unwrap(),
        1
    );
    assert_eq!(row(), before);
    save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();
    assert_eq!(row(), before);

    // A lot another writer passed is refused, and writes nothing.
    let mut stale = again;
    stale
        .world
        .made_outfits
        .entry(guid)
        .or_default()
        .insert(31, "stale".to_owned());
    assert!(matches!(
        commit_outfit_edits(&store, "UserData", &mut stale),
        Err(LifecycleError::StaleNeighborhood { .. })
    ));
    assert_eq!(row(), before);
}

#[test]
fn an_outfit_commit_leaves_what_the_lot_reads_after_a_restore() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("outfit-rows-restore");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let guid = nh.family_in(5).unwrap().1.members[0];
    let no_frames = Frames::parse("none").unwrap();
    let mut lot = enter_lot(&root, &store, "UserData", 5, &[3], no_frames).unwrap();
    let read = |lot: &Lot| {
        let profile = crate::people::profile(&lot.program.people, &lot.world, guid).unwrap();
        crate::outfits::read_character_row(&lot.world, guid, Some(&profile), 31)
    };
    let (earlier, before) = (lot.save().unwrap(), read(&lot));
    lot.world
        .made_outfits
        .entry(guid)
        .or_default()
        .insert(31, "edited".to_owned());
    assert_eq!(
        commit_outfit_edits(&store, "UserData", &mut lot).unwrap(),
        1
    );
    assert_eq!(read(&lot).as_deref(), Some("edited"));
    lot.restore(earlier).unwrap();
    assert_eq!(read(&lot), before);
}

#[test]
fn a_row_saved_earlier_does_not_undo_a_committed_edit() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("outfit-rows-legacy-save");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let guid = nh.family_in(5).unwrap().1.members[0];
    let no_frames = Frames::parse("none").unwrap();
    let mut lot = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();
    // The save as a build from before rows went into the files left it.
    let snapshot = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let mut saved = Saved::decode(snapshot.saved_lot.as_deref().unwrap()).unwrap();
    saved.change_made_outfits(|made| {
        made.insert(guid, BTreeMap::from([(31, "older 31".to_owned())]));
    });
    let version = (
        snapshot.neighborhood.instance_id,
        snapshot.neighborhood.revision,
    );
    store
        .save_lot_neighborhood_and_characters_checked(
            "UserData",
            5,
            Some(version),
            &saved.encode(),
            &snapshot.neighborhood,
            &[],
            &[],
        )
        .unwrap()
        .unwrap();
    let read = |lot: &Lot| {
        let profile = crate::people::profile(&lot.program.people, &lot.world, guid).unwrap();
        crate::outfits::read_character_row(&lot.world, guid, Some(&profile), 31)
    };
    let mut lot = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    assert_eq!(read(&lot).as_deref(), Some("older 31"));
    lot.world
        .made_outfits
        .get_mut(&guid)
        .unwrap()
        .insert(31, "edited".to_owned());
    assert_eq!(
        commit_outfit_edits(&store, "UserData", &mut lot).unwrap(),
        1
    );
    // The lot is lost without another save.
    let again = enter_lot(&root, &store, "UserData", 5, &[3], no_frames).unwrap();
    assert_eq!(read(&again).as_deref(), Some("edited"));
}

#[test]
fn edited_outfit_rows_go_into_the_character_file_at_lot_save() {
    // The outfit editor writes a person's body strings into its
    // character file (0x409315, 0x409492(1) → 0x587bbd), so an edit
    // outlives the lot. The port carries the rows into the store's
    // character file when the lot is saved, and the saved lot keeps
    // none of its own.
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let db = TempDb::new("outfit-rows");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let no_frames = Frames::parse("none").unwrap();
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    let guid = stored.family_in(5).unwrap().1.members[0];
    let files = store.load_character_files("UserData").unwrap();
    let before = outfit_rows::stored_row(&files, guid, 31).expect("a character file row");
    let edited = format!("{before};edited");

    let mut lot = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    lot.world
        .made_outfits
        .entry(guid)
        .or_default()
        .insert(31, edited.clone());
    save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();

    let files = store.load_character_files("UserData").unwrap();
    assert_eq!(
        outfit_rows::stored_row(&files, guid, 31),
        Some(edited.clone())
    );
    let saved = store.load_lot_snapshot("UserData", 5).unwrap().unwrap();
    let saved = Saved::decode(saved.saved_lot.as_deref().unwrap()).unwrap();
    assert!(
        !saved.world.made_outfits.contains_key(&guid),
        "the saved lot keeps no rows the file holds"
    );
    // The lot stays live; an edit back to the first row is an edit
    // against what the save wrote, and goes in at the next save.
    lot.world
        .made_outfits
        .get_mut(&guid)
        .unwrap()
        .insert(31, before.clone());
    save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();
    let files = store.load_character_files("UserData").unwrap();
    assert_eq!(outfit_rows::stored_row(&files, guid, 31), Some(before));
    lot.world
        .made_outfits
        .get_mut(&guid)
        .unwrap()
        .insert(31, edited.clone());
    save_and_leave_lot(&root, &store, "UserData", &mut lot).unwrap();

    let again = enter_lot(&root, &store, "UserData", 5, &[3], no_frames.clone()).unwrap();
    let profile = crate::people::profile(&again.program.people, &again.world, guid).unwrap();
    assert_eq!(
        crate::outfits::read_character_row(&again.world, guid, Some(&profile), 31),
        Some(edited.clone())
    );
    // Another lot reads the file's row too.
    let newbie = enter_lot(&root, &store, "UserData", 7, &[3], no_frames).unwrap();
    let profile = crate::people::profile(&newbie.program.people, &newbie.world, guid).unwrap();
    assert_eq!(profile.suit_rows.get(&31), Some(&edited));
}
