//! Store IDs and revisions, atomic saves, and bulldozing with its
//! thumbnail.

use super::*;

#[test]
fn copied_store_gets_distinct_store_id_and_save_neighborhood_advances_revision() {
    let orig = TempDb::new("copy-orig");
    let copy = TempDb::new("copy-clone");
    let store_orig = NeighborhoodStore::open(&orig.0).unwrap();
    let nh = sample_neighborhood("UserData");
    store_orig.save_neighborhood("UserData", &nh).unwrap();
    assert_eq!(
        store_orig
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .revision,
        0
    );

    // Overwriting via public `save_neighborhood` strictly advances revision.
    store_orig.save_neighborhood("UserData", &nh).unwrap();
    assert_eq!(
        store_orig
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .revision,
        1
    );

    // Copying the `.redb` file on disk yields a distinct file-bound `store_id`,
    // whereas renaming the same file on the same volume preserves `store_id`.
    let orig_id = store_orig.store_id();
    drop(store_orig);
    std::fs::copy(&orig.0, &copy.0).unwrap();
    let reopened_orig = NeighborhoodStore::open(&orig.0).unwrap();
    let opened_copy = NeighborhoodStore::open(&copy.0).unwrap();
    assert_eq!(reopened_orig.store_id(), orig_id);
    assert_ne!(opened_copy.store_id(), orig_id);
    drop(reopened_orig);
    let renamed = TempDb::new("copy-renamed");
    std::fs::rename(&orig.0, &renamed.0).unwrap();
    let reopened_renamed = NeighborhoodStore::open(&renamed.0).unwrap();
    assert_eq!(reopened_renamed.store_id(), orig_id);

    // Checked writers and auxiliary file/base-house writers always strictly
    // advance revision even when callers submit `state.revision == expected`.
    let cur = reopened_renamed
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    assert!(
        reopened_renamed
            .save_neighborhood_checked("UserData", cur.instance_id, cur.revision, &cur)
            .unwrap()
            .is_ok()
    );
    let after_checked = reopened_renamed
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    assert_eq!(after_checked.revision, cur.revision + 1);

    assert!(
        reopened_renamed
            .save_lot_and_neighborhood_checked(
                "UserData",
                5,
                Some((after_checked.instance_id, after_checked.revision)),
                b"lot-bytes",
                &after_checked,
                &[],
            )
            .unwrap()
            .is_ok()
    );
    let after_lot_checked = reopened_renamed
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    assert_eq!(after_lot_checked.revision, after_checked.revision + 1);

    reopened_renamed
        .save_base_house("UserData", 4, b"replaced-base")
        .unwrap();
    assert_eq!(
        reopened_renamed
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .revision,
        after_lot_checked.revision + 1
    );
    reopened_renamed
        .save_character_file("UserData", "User99999.iff", b"extra-char")
        .unwrap();
    assert_eq!(
        reopened_renamed
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap()
            .revision,
        after_lot_checked.revision + 2
    );

    // Submitting `revision = u64::MAX` through checked writers advances only by
    // +1 (cannot fast-forward to saturation), and deleting + recreating via
    // `save_neighborhood` with a retained snapshot always mints a brand-new
    // `instance_id` at `revision = 0`.
    let before_max = reopened_renamed
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    let mut attempted_max = before_max.clone();
    attempted_max.revision = u64::MAX;
    let after_max_ver = reopened_renamed
        .save_neighborhood_checked(
            "UserData",
            before_max.instance_id,
            before_max.revision,
            &attempted_max,
        )
        .unwrap()
        .unwrap();
    let after_max = reopened_renamed
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    assert_eq!(after_max_ver, (after_max.instance_id, after_max.revision));
    assert_eq!(after_max.instance_id, before_max.instance_id);
    assert_eq!(after_max.revision, before_max.revision + 1);

    // Seed a raw `u64::MAX` revision row directly in REDB and verify that
    // `save_lot_and_neighborhood_checked` rolls over to a fresh `instance_id`
    // at `revision = 0` AND returns that exact `(new_instance_id, 0)` token.
    let mut raw_max = after_max.clone();
    raw_max.revision = u64::MAX;
    drop(reopened_renamed);
    {
        let raw_db = redb::Database::open(&renamed.0).unwrap();
        let w = raw_db.begin_write().unwrap();
        {
            const NH_TABLE: redb::TableDefinition<&str, &[u8]> =
                redb::TableDefinition::new("neighborhoods");
            let mut t = w.open_table(NH_TABLE).unwrap();
            let enc = raw_max.encode();
            t.insert("UserData", enc.as_slice()).unwrap();
        }
        w.commit().unwrap();
    }
    let reopened_rollover = NeighborhoodStore::open(&renamed.0).unwrap();
    let (rolled_inst, rolled_rev) = reopened_rollover
        .save_lot_and_neighborhood_checked(
            "UserData",
            5,
            Some((raw_max.instance_id, u64::MAX)),
            b"rolled-lot",
            &raw_max,
            &[],
        )
        .unwrap()
        .unwrap();
    assert_ne!(rolled_inst, raw_max.instance_id);
    assert_eq!(rolled_rev, 0);
    let stored_rolled = reopened_rollover
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    assert_eq!(
        (stored_rolled.instance_id, stored_rolled.revision),
        (rolled_inst, 0)
    );

    assert!(reopened_rollover.delete_neighborhood("UserData").unwrap());
    reopened_rollover
        .save_neighborhood("UserData", &after_max)
        .unwrap();
    let recreated = reopened_rollover
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    assert_ne!(recreated.instance_id, after_max.instance_id);
    assert_eq!(recreated.revision, 0);
}

#[test]
fn save_characters_and_neighborhood_checked_is_atomic_and_handles_rollover() {
    let db = TempDb::new("atomic-chars-commit");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    let nh = sample_neighborhood("UserData");
    store.save_neighborhood("UserData", &nh).unwrap();
    let initial = store.load_neighborhood("UserData").unwrap().unwrap();

    // 1. Happy path commits multiple character files + neighborhood in one +1 revision step.
    let mut updated = initial.clone();
    updated.data[0] = 42;
    let (inst1, rev1) = store
        .save_characters_and_neighborhood_checked(
            "UserData",
            initial.instance_id,
            initial.revision,
            [
                ("User00001.iff", b"char-1-bytes".as_slice()),
                ("User00002.iff", b"char-2-bytes".as_slice()),
            ],
            &updated,
        )
        .unwrap()
        .unwrap();
    assert_eq!(inst1, initial.instance_id);
    assert_eq!(rev1, initial.revision + 1);
    let loaded_nh = store.load_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(loaded_nh.data[0], 42);
    assert_eq!(loaded_nh.revision, rev1);
    let chars = store.load_character_files("UserData").unwrap();
    assert_eq!(chars.get("User00001.iff").unwrap(), b"char-1-bytes");
    assert_eq!(chars.get("User00002.iff").unwrap(), b"char-2-bytes");

    // 2. Stale revision aborts with ZERO character files written and neighborhood untouched.
    let mut stale_state = loaded_nh.clone();
    stale_state.data[0] = 99;
    let rev_err = store
        .save_characters_and_neighborhood_checked(
            "UserData",
            initial.instance_id,
            initial.revision, // stale!
            [("User00003.iff", b"must-not-appear".as_slice())],
            &stale_state,
        )
        .unwrap()
        .unwrap_err();
    assert_eq!(
        rev_err,
        sims_sim::CheckedCommitError::RevisionMismatch {
            expected: initial.revision,
            current: rev1,
        }
    );
    assert!(
        !store
            .load_character_files("UserData")
            .unwrap()
            .contains_key("User00003.iff")
    );
    assert_eq!(
        store.load_neighborhood("UserData").unwrap().unwrap().data[0],
        42
    );

    // 3. Stale instance_id aborts with ZERO partial writes.
    let inst_err = store
        .save_characters_and_neighborhood_checked(
            "UserData",
            initial.instance_id ^ 1,
            rev1,
            [("User00004.iff", b"must-not-appear".as_slice())],
            &stale_state,
        )
        .unwrap()
        .unwrap_err();
    assert_eq!(
        inst_err,
        sims_sim::CheckedCommitError::InstanceMismatch {
            expected: initial.instance_id ^ 1,
            current: inst1,
        }
    );
    assert!(
        !store
            .load_character_files("UserData")
            .unwrap()
            .contains_key("User00004.iff")
    );

    // 4. Empty or duplicate filenames are rejected up front with zero mutations.
    assert!(
        store
            .save_characters_and_neighborhood_checked(
                "UserData",
                inst1,
                rev1,
                [("", b"bad".as_slice())],
                &stale_state,
            )
            .is_err()
    );
    assert!(
        store
            .save_characters_and_neighborhood_checked(
                "UserData",
                inst1,
                rev1,
                [
                    ("User00005.iff", b"a".as_slice()),
                    ("User00005.iff", b"b".as_slice()),
                ],
                &stale_state,
            )
            .is_err()
    );
    assert!(
        !store
            .load_character_files("UserData")
            .unwrap()
            .contains_key("User00005.iff")
    );

    // 5. u64::MAX revision rolls over to a fresh instance_id at revision 0 atomically.
    let mut raw_max = store.load_neighborhood("UserData").unwrap().unwrap();
    raw_max.revision = u64::MAX;
    drop(store);
    {
        let raw_db = redb::Database::open(&db.0).unwrap();
        let w = raw_db.begin_write().unwrap();
        {
            const NH_TABLE: redb::TableDefinition<&str, &[u8]> =
                redb::TableDefinition::new("neighborhoods");
            let mut t = w.open_table(NH_TABLE).unwrap();
            let enc = raw_max.encode();
            t.insert("UserData", enc.as_slice()).unwrap();
        }
        w.commit().unwrap();
    }
    let store = NeighborhoodStore::open(&db.0).unwrap();
    let (rolled_inst, rolled_rev) = store
        .save_characters_and_neighborhood_checked(
            "UserData",
            raw_max.instance_id,
            u64::MAX,
            [("User00009.iff", b"rolled-char".as_slice())],
            &raw_max,
        )
        .unwrap()
        .unwrap();
    assert_ne!(rolled_inst, raw_max.instance_id);
    assert_eq!(rolled_rev, 0);
    assert_eq!(
        store
            .load_character_files("UserData")
            .unwrap()
            .get("User00009.iff")
            .unwrap(),
        b"rolled-char"
    );
}

/// A bulldozed lot's thumbnail goes in the commit that clears the lot: a
/// fenced save that commits removes it (and only it) with the lot, the
/// neighborhood and the removed character files; one refused by its fence
/// leaves all of them as they were. A picture rendered for the lot's
/// earlier save cannot come back after the bulldoze.
#[test]
fn bulldoze_commit_removes_the_lot_thumbnail_in_the_same_transaction() {
    use sims_sim::{CheckedCommitError, StoredLotThumbnail, ThumbnailSurface565};

    let db = TempDb::new("bulldoze-thumbnail");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .save_lot_and_neighborhood("NH1", 5, b"house", &sample_neighborhood("NH1"))
        .unwrap();
    store
        .save_character_file("NH1", "User00042.iff", b"tombstone")
        .unwrap();
    let has_character = |store: &NeighborhoodStore| {
        store
            .load_character_files("NH1")
            .unwrap()
            .contains_key("User00042.iff")
    };
    let nh = store.load_neighborhood("NH1").unwrap().unwrap();
    let removed = ["User00042.iff".to_owned()];
    let thumb = StoredLotThumbnail {
        normal: ThumbnailSurface565::new(2, 2, vec![0x1234; 4]).unwrap(),
        roofs_off: None,
    };
    for lot in [5, 6] {
        store
            .save_lot_thumbnail_checked("NH1", nh.instance_id, lot, &thumb)
            .unwrap()
            .unwrap();
    }

    // A stale fence refuses the whole commit, the thumbnail and the
    // character file included.
    let stale = (nh.instance_id, nh.revision + 1);
    assert_eq!(
        store
            .save_lot_and_neighborhood_removing_thumbnail_checked(
                "NH1",
                5,
                Some(stale),
                b"cleared",
                &nh,
                &removed,
            )
            .unwrap(),
        Err(CheckedCommitError::RevisionMismatch {
            expected: nh.revision + 1,
            current: nh.revision,
        })
    );
    assert_eq!(store.load_saved_lot("NH1", 5).unwrap().unwrap(), b"house");
    assert_eq!(
        store.load_neighborhood("NH1").unwrap().unwrap().revision,
        nh.revision
    );
    assert_eq!(
        store.load_lot_thumbnail("NH1", 5).unwrap(),
        Some(thumb.clone())
    );
    assert!(has_character(&store));

    // The fenced commit clears the lot, removes the character file and
    // drops lot 5's thumbnail alone.
    let (_, revision) = store
        .save_lot_and_neighborhood_removing_thumbnail_checked(
            "NH1",
            5,
            Some((nh.instance_id, nh.revision)),
            b"cleared",
            &nh,
            &removed,
        )
        .unwrap()
        .unwrap();
    assert!(revision > nh.revision);
    assert_eq!(store.load_saved_lot("NH1", 5).unwrap().unwrap(), b"cleared");
    assert!(store.load_lot_thumbnail("NH1", 5).unwrap().is_none());
    assert_eq!(
        store.load_lot_thumbnail("NH1", 6).unwrap(),
        Some(thumb.clone())
    );
    assert!(!has_character(&store));

    // A thumbnail rendered for the lot's save before the bulldoze is
    // refused by that save's revision; one for the current revision lands.
    assert_eq!(
        store
            .save_lot_thumbnail_at_revision_checked("NH1", nh.instance_id, nh.revision, 5, &thumb)
            .unwrap(),
        Err(CheckedCommitError::RevisionMismatch {
            expected: nh.revision,
            current: revision,
        })
    );
    assert!(store.load_lot_thumbnail("NH1", 5).unwrap().is_none());
    store
        .save_lot_thumbnail_at_revision_checked("NH1", nh.instance_id, revision, 5, &thumb)
        .unwrap()
        .unwrap();
    assert!(store.load_lot_thumbnail("NH1", 5).unwrap().is_some());

    // A plain checked save keeps the thumbnails it does not name.
    let nh = store.load_neighborhood("NH1").unwrap().unwrap();
    store
        .save_lot_and_neighborhood_checked(
            "NH1",
            6,
            Some((nh.instance_id, nh.revision)),
            b"saved",
            &nh,
            &[],
        )
        .unwrap()
        .unwrap();
    assert!(store.load_lot_thumbnail("NH1", 6).unwrap().is_some());
}
