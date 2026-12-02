//! Lot values, decoding, layout migrations, schema upgrades and the
//! order made types keep.

use super::*;

#[test]
fn lot_total_value_and_net_worth_match_sims_exe_191_formula() {
    // Verified against Complete Collection shipped UserData FAMI vs SIMI:
    // House07: lot=6000 obj=6129 arch=7281 -> 6000 + 6129 + trunc(7281 * 0.7f) = 17225
    assert_eq!(
        lot_total_value(6000, 6129, 7281, DEFAULT_ARCH_VALUE_MULTIPLIER),
        17225
    );
    // House56: lot=4500 obj=16252 arch=9639 -> 27499
    assert_eq!(
        lot_total_value(4500, 16252, 9639, DEFAULT_ARCH_VALUE_MULTIPLIER),
        27499
    );
    // House77: lot=7000 obj=78210 arch=66685 -> 131889
    assert_eq!(
        lot_total_value(7000, 78210, 66685, DEFAULT_ARCH_VALUE_MULTIPLIER),
        131889
    );
    // Unoccupied House02: lot=11500 obj=0 arch=56110 -> 11500 + trunc(56110.0f32 * 0.7f32) = 50777
    assert_eq!(
        lot_total_value(11500, 0, 56110, DEFAULT_ARCH_VALUE_MULTIPLIER),
        50777
    );
    // Exact x87 fild + fmul f32 rounding (0x425408): 16_777_217 loses its LSB
    // if prematurely narrowed to f32 before multiplying by 0.7f, and
    // 830_472_197 * 0.7f double-rounds to 581_330_560 via f64 instead of the
    // single-rounded exact product 581_330_496.
    assert_eq!(
        lot_total_value(0, 0, 16_777_217, DEFAULT_ARCH_VALUE_MULTIPLIER),
        11_744_052
    );
    assert_eq!(
        lot_total_value(0, 0, 830_472_197, DEFAULT_ARCH_VALUE_MULTIPLIER),
        581_330_496
    );
    let fam = sample_family(5, 2542, 33116, vec![0x1111]);
    assert_eq!(family_net_worth(&fam), 35658);
}

#[test]
fn stored_neighborhood_decode_rejects_short_corrupt_and_unsupported_versions() {
    assert_eq!(NEIGHBORHOOD_MIN_FORMAT, 1);
    assert_eq!(NEIGHBORHOOD_FORMAT, 6);
    assert_eq!(NEIGHBORHOOD_MIGRATIONS.steps().len(), 5);

    // Truncated header (< 4 bytes).
    assert!(matches!(
        StoredNeighborhood::decode_with_report("bad", &[1, 2]),
        Err(MigrationError::TruncatedHeader { len: 2, .. })
    ));

    // Version 0 and future versions (> NEIGHBORHOOD_FORMAT).
    for unsupported in [0u32, NEIGHBORHOOD_FORMAT + 1, NEIGHBORHOOD_FORMAT + 99] {
        let mut wrong = sample_neighborhood("UserData").encode();
        wrong[0..4].copy_from_slice(&unsupported.to_le_bytes());
        assert!(matches!(
            StoredNeighborhood::decode_with_report("UserData", &wrong),
            Err(MigrationError::UnsupportedVersion {
                found,
                min_supported: 1,
                max_supported: 6,
                ..
            }) if found == unsupported
        ));
    }

    // Tampering a v4 body's header down to v1 fails strict payload decoding
    // (schema mismatch / trailing bytes) instead of silently misreading fields.
    let mut v4_as_v1 = sample_neighborhood("UserData").encode();
    v4_as_v1[0..4].copy_from_slice(&1u32.to_le_bytes());
    assert!(matches!(
        StoredNeighborhood::decode_with_report("UserData", &v4_as_v1),
        Err(MigrationError::CorruptPayload { version: 1, .. })
    ));

    // Truncated payloads fail cleanly at their declared version.
    for ver in [1u32, 2u32, 3u32, 4u32] {
        let mut truncated = ver.to_le_bytes().to_vec();
        truncated.extend_from_slice(&[0xFF, 0xFF, 0xFF]);
        assert!(matches!(
            StoredNeighborhood::decode_with_report("UserData", &truncated),
            Err(MigrationError::CorruptPayload { version, .. }) if version == ver
        ));
    }

    // Trailing garbage appended to a valid v4 payload is rejected.
    let mut with_trailing = sample_neighborhood("UserData").encode();
    with_trailing.push(0xAA);
    assert!(matches!(
        StoredNeighborhood::decode_with_report("UserData", &with_trailing),
        Err(MigrationError::CorruptPayload { version: 6, .. })
    ));
}

#[test]
fn historical_0c25ad21_and_1719402e_layouts_migrate_losslessly() {
    let base = sample_neighborhood("UserData");

    // 1. Historical commit `0c25ad21` wrote header `1` with the extended v2
    //    body (`deleted_characters` + `instance_id` + `revision`).
    let legacy_v1_ext = StoredNeighborhoodV2 {
        name: "HistV1".to_owned(),
        families: base.families.clone(),
        neighbors: base.neighbors.clone(),
        inventories: base.inventories.clone(),
        data: base.data,
        options: base.options,
        type_attributes: base.type_attributes.clone(),
        zoning: base.zoning.clone(),
        lot_rows: base.lot_rows.clone(),
        made_characters: base.made_characters.clone(),
        deleted_characters: BTreeSet::from([0xAAAA_0001, 0xBBBB_0002]),
        instance_id: 0xCAFE_BABE_1234_5678,
        revision: 5,
    };
    let mut hist_0c25ad21 = 1u32.to_le_bytes().to_vec();
    hist_0c25ad21.extend(postcard::to_allocvec(&legacy_v1_ext).unwrap());

    let (decoded_0c, rep_0c) =
        StoredNeighborhood::decode_with_report("HistV1", &hist_0c25ad21).unwrap();
    assert_eq!(rep_0c.original_version, 1);
    assert_eq!(rep_0c.final_version, 6);
    assert_eq!(rep_0c.steps_applied, 5);
    assert_eq!(decoded_0c.instance_id, 0xCAFE_BABE_1234_5678);
    assert_eq!(decoded_0c.revision, 5);
    assert_eq!(
        decoded_0c.deleted_characters,
        BTreeSet::from([0xAAAA_0001, 0xBBBB_0002])
    );
    assert_eq!(decoded_0c.deletion_epoch, 1);
    assert_eq!(
        decoded_0c.deleted_at_epoch,
        BTreeMap::from([(0xAAAA_0001, 1), (0xBBBB_0002, 1)])
    );
    assert!(decoded_0c.family_surnames.is_empty());

    // 2. Historical commit `1719402e` wrote header `2` with the full v3 body
    //    (`deletion_epoch` + `deleted_at_epoch` already populated).
    let legacy_v2_epochs_v3 = StoredNeighborhoodV3 {
        name: "HistV2".to_owned(),
        families: base.families.clone(),
        neighbors: base.neighbors.clone(),
        inventories: base.inventories.clone(),
        data: base.data,
        options: base.options,
        type_attributes: base.type_attributes.clone(),
        zoning: base.zoning.clone(),
        lot_rows: base.lot_rows.clone(),
        made_characters: base.made_characters.clone(),
        deleted_characters: BTreeSet::from([0xCCCC_0003]),
        deletion_epoch: 4,
        deleted_at_epoch: BTreeMap::from([(0xCCCC_0003, 4), (0xDDDD_0004, 2)]),
        instance_id: 0xFEED_FACE_8765_4321,
        revision: 9,
    };
    let expected_v2_epochs = StoredNeighborhood {
        name: "HistV2".to_owned(),
        deleted_characters: BTreeSet::from([0xCCCC_0003]),
        deletion_epoch: 4,
        deleted_at_epoch: BTreeMap::from([(0xCCCC_0003, 4), (0xDDDD_0004, 2)]),
        instance_id: 0xFEED_FACE_8765_4321,
        revision: 9,
        ..base.clone()
    };
    let mut hist_1719402e = 2u32.to_le_bytes().to_vec();
    hist_1719402e.extend(postcard::to_allocvec(&legacy_v2_epochs_v3).unwrap());

    let (decoded_17, rep_17) =
        StoredNeighborhood::decode_with_report("HistV2", &hist_1719402e).unwrap();
    assert_eq!(rep_17.original_version, 2);
    assert_eq!(rep_17.final_version, 6);
    assert_eq!(rep_17.steps_applied, 4);
    assert_eq!(decoded_17, expected_v2_epochs);

    // 3. Both historical layouts migrate cleanly inside `migrate_all`.
    let db = TempDb::new("hist-layouts");
    {
        let raw_db = redb::Database::create(&db.0).unwrap();
        let w = raw_db.begin_write().unwrap();
        {
            const NH_TABLE: redb::TableDefinition<&str, &[u8]> =
                redb::TableDefinition::new("neighborhoods");
            let mut t = w.open_table(NH_TABLE).unwrap();
            t.insert("HistV1", hist_0c25ad21.as_slice()).unwrap();
            t.insert("HistV2", hist_1719402e.as_slice()).unwrap();
        }
        w.commit().unwrap();
    }

    let store = NeighborhoodStore::open(&db.0).unwrap();
    let report = store.migrate_all().unwrap();
    assert_eq!(report.inspected, 2);
    assert_eq!(report.migrated.len(), 2);
    assert_eq!(
        store.load_neighborhood("HistV1").unwrap().unwrap(),
        decoded_0c
    );
    assert_eq!(
        store.load_neighborhood("HistV2").unwrap().unwrap(),
        expected_v2_epochs
    );
}

#[test]
fn forward_schema_migrations_v1_and_v2_to_v3_and_atomic_store_upgrade() {
    let base = sample_neighborhood("UserData");

    // 1. Authentic v1 fixture -> migrates v1 -> v2 -> v3 -> v4 losslessly & deterministically.
    let v1 = StoredNeighborhoodV1 {
        name: base.name.clone(),
        families: base.families.clone(),
        neighbors: base.neighbors.clone(),
        inventories: base.inventories.clone(),
        data: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
        options: base.options,
        type_attributes: base.type_attributes.clone(),
        zoning: base.zoning.clone(),
        lot_rows: base.lot_rows.clone(),
        made_characters: base.made_characters.clone(),
        revision: 7,
    };
    let v1_bytes = v1.encode();
    assert!(matches!(
        StoredNeighborhood::decode_strict("UserData", &v1_bytes),
        Err(MigrationError::UnsupportedVersion {
            found: 1,
            min_supported: 6,
            max_supported: 6,
            ..
        })
    ));
    let (migrated_v1, report_v1) =
        StoredNeighborhood::decode_with_report("UserData", &v1_bytes).unwrap();
    assert_eq!(report_v1.original_version, 1);
    assert_eq!(report_v1.final_version, 6);
    assert_eq!(report_v1.steps_applied, 5);
    assert!(report_v1.was_migrated());
    assert_eq!(migrated_v1.name, v1.name);
    assert_eq!(migrated_v1.families, v1.families);
    assert!(migrated_v1.family_surnames.is_empty());
    assert_eq!(migrated_v1.data, v1.data);
    assert_eq!(migrated_v1.options, v1.options);
    assert_eq!(migrated_v1.zoning, v1.zoning);
    assert_eq!(migrated_v1.lot_rows, v1.lot_rows);
    assert_eq!(migrated_v1.revision, 7);
    assert!(migrated_v1.deleted_characters.is_empty());
    assert_eq!(migrated_v1.deletion_epoch, 0);
    assert!(migrated_v1.deleted_at_epoch.is_empty());
    assert_ne!(migrated_v1.instance_id, 0);
    assert_eq!(
        migrated_v1.instance_id,
        derive_legacy_instance_id("UserData", &v1_bytes[4..])
    );

    // 2. Authentic v2 fixture with deleted_characters -> migrates v2 -> v3 -> v4,
    //    preserving instance_id and backfilling deletion_epoch = 1.
    let v2 = StoredNeighborhoodV2 {
        name: "UserData2".to_owned(),
        families: base.families.clone(),
        neighbors: base.neighbors.clone(),
        inventories: base.inventories.clone(),
        data: base.data,
        options: base.options,
        type_attributes: base.type_attributes.clone(),
        zoning: base.zoning.clone(),
        lot_rows: base.lot_rows.clone(),
        made_characters: base.made_characters.clone(),
        deleted_characters: BTreeSet::from([0xDEAD_0001, 0xBEEF_0002]),
        instance_id: 0x1234_5678_9ABC_DEF0,
        revision: 11,
    };
    let v2_bytes = v2.encode();
    let (migrated_v2, report_v2) =
        StoredNeighborhood::decode_with_report("UserData2", &v2_bytes).unwrap();
    assert_eq!(report_v2.original_version, 2);
    assert_eq!(report_v2.final_version, 6);
    assert_eq!(report_v2.steps_applied, 4);
    assert_eq!(migrated_v2.instance_id, 0x1234_5678_9ABC_DEF0);
    assert_eq!(migrated_v2.revision, 11);
    assert_eq!(
        migrated_v2.deleted_characters,
        BTreeSet::from([0xDEAD_0001, 0xBEEF_0002])
    );
    assert_eq!(migrated_v2.deletion_epoch, 1);
    assert_eq!(
        migrated_v2.deleted_at_epoch,
        BTreeMap::from([(0xDEAD_0001, 1), (0xBEEF_0002, 1)])
    );
    assert!(migrated_v2.family_surnames.is_empty());

    // 2b. Authentic v3 fixture -> migrates v3 -> v4 cleanly with empty family_surnames.
    let v3 = StoredNeighborhoodV3 {
        name: "UserDataV3".to_owned(),
        families: base.families.clone(),
        neighbors: base.neighbors.clone(),
        inventories: base.inventories.clone(),
        data: base.data,
        options: base.options,
        type_attributes: base.type_attributes.clone(),
        zoning: base.zoning.clone(),
        lot_rows: base.lot_rows.clone(),
        made_characters: base.made_characters.clone(),
        deleted_characters: BTreeSet::from([0xCAFE_0001]),
        deletion_epoch: 3,
        deleted_at_epoch: BTreeMap::from([(0xCAFE_0001, 3)]),
        instance_id: 0x0BAD_F00D_1234_5678,
        revision: 14,
    };
    let v3_fixture_bytes = v3.encode();
    let (migrated_v3, report_v3) =
        StoredNeighborhood::decode_with_report("UserDataV3", &v3_fixture_bytes).unwrap();
    assert_eq!(report_v3.original_version, 3);
    assert_eq!(report_v3.final_version, 6);
    assert_eq!(report_v3.steps_applied, 3);
    assert_eq!(migrated_v3.instance_id, 0x0BAD_F00D_1234_5678);
    assert_eq!(migrated_v3.deletion_epoch, 3);
    assert_eq!(migrated_v3.revision, 14);
    assert!(migrated_v3.family_surnames.is_empty());

    // 3. v2 fixture with instance_id == 0 and no deleted_characters -> normalizes
    //    instance_id to deterministic non-zero and keeps deletion_epoch == 0.
    let v2_zero_id = StoredNeighborhoodV2 {
        deleted_characters: BTreeSet::new(),
        instance_id: 0,
        ..v2.clone()
    };
    let v2_zero_bytes = v2_zero_id.encode();
    let (migrated_v2_zero, _) =
        StoredNeighborhood::decode_with_report("ZeroId", &v2_zero_bytes).unwrap();
    assert_ne!(migrated_v2_zero.instance_id, 0);
    assert_eq!(migrated_v2_zero.deletion_epoch, 0);
    assert!(migrated_v2_zero.deleted_at_epoch.is_empty());

    // 4. Atomic REDB migration: a single bad/future record aborts `migrate_all`
    //    with zero partial mutations across all rows.
    let db = TempDb::new("atomic-migrations");
    let current_bytes = sample_neighborhood("UserData3").encode();
    let mut future_bytes = sample_neighborhood("UserData4").encode();
    future_bytes[0..4].copy_from_slice(&99u32.to_le_bytes());

    {
        let raw_db = redb::Database::create(&db.0).unwrap();
        let w = raw_db.begin_write().unwrap();
        {
            const NH_TABLE: redb::TableDefinition<&str, &[u8]> =
                redb::TableDefinition::new("neighborhoods");
            let mut t = w.open_table(NH_TABLE).unwrap();
            t.insert("UserData", v1_bytes.as_slice()).unwrap();
            t.insert("UserData2", v2_bytes.as_slice()).unwrap();
            t.insert("UserData3", current_bytes.as_slice()).unwrap();
            t.insert("UserData4", future_bytes.as_slice()).unwrap();
        }
        w.commit().unwrap();
    }

    let store = NeighborhoodStore::open(&db.0).unwrap();
    let inspected = store.inspect_schema().unwrap();
    assert_eq!(
        inspected,
        vec![
            NeighborhoodSchemaStatus::NeedsMigration {
                id: "UserData".to_owned(),
                from_version: 1,
                target_version: 6,
            },
            NeighborhoodSchemaStatus::NeedsMigration {
                id: "UserData2".to_owned(),
                from_version: 2,
                target_version: 6,
            },
            NeighborhoodSchemaStatus::Current {
                id: "UserData3".to_owned(),
                version: 6,
            },
            NeighborhoodSchemaStatus::Invalid {
                id: "UserData4".to_owned(),
                error: MigrationError::UnsupportedVersion {
                    record: "UserData4".to_owned(),
                    found: 99,
                    min_supported: 1,
                    max_supported: 6,
                },
            },
        ]
    );

    // `migrate_all` fails atomically on "UserData4" and mutates NOTHING.
    let err = store.migrate_all().unwrap_err();
    assert!(matches!(
        err,
        StoreMigrationError::Migration(MigrationError::UnsupportedVersion {
            ref record,
            found: 99,
            ..
        }) if record == "UserData4"
    ));
    assert_eq!(store.recorded_schema_version().unwrap(), None);

    // `save_neighborhood` refuses to silently overwrite the future-version row.
    assert!(store.save_neighborhood("UserData4", &base).is_err());

    // Confirm raw bytes on disk were NOT mutated by the aborted `migrate_all`.
    drop(store);
    {
        let raw_db = redb::Database::open(&db.0).unwrap();
        let r = raw_db.begin_read().unwrap();
        const NH_TABLE: redb::TableDefinition<&str, &[u8]> =
            redb::TableDefinition::new("neighborhoods");
        let t = r.open_table(NH_TABLE).unwrap();
        assert_eq!(
            t.get("UserData").unwrap().unwrap().value(),
            v1_bytes.as_slice()
        );
        assert_eq!(
            t.get("UserData2").unwrap().unwrap().value(),
            v2_bytes.as_slice()
        );
        assert_eq!(
            t.get("UserData3").unwrap().unwrap().value(),
            current_bytes.as_slice()
        );
        assert_eq!(
            t.get("UserData4").unwrap().unwrap().value(),
            future_bytes.as_slice()
        );
    }

    // Reopen: read-time decode works on v1/v2, single-record migration upgrades
    // only "UserData", and checked save works seamlessly on an unmigrated v2 row.
    let store = NeighborhoodStore::open(&db.0).unwrap();
    assert_eq!(
        store.load_neighborhood("UserData").unwrap().unwrap(),
        migrated_v1
    );
    let single = store.migrate_neighborhood("UserData").unwrap().unwrap();
    assert_eq!(single.from_version, 1);
    assert_eq!(single.to_version, 6);
    assert_eq!(single.steps_applied, 5);

    // Checked save on unmigrated v2 row succeeds because read-time and write-time
    // migration derive the exact same (instance_id, revision).
    let loaded_v2 = store.load_neighborhood("UserData2").unwrap().unwrap();
    assert_eq!(loaded_v2, migrated_v2);
    let (new_inst, new_rev) = store
        .save_neighborhood_checked(
            "UserData2",
            loaded_v2.instance_id,
            loaded_v2.revision,
            &loaded_v2,
        )
        .unwrap()
        .unwrap();
    assert_eq!(new_inst, loaded_v2.instance_id);
    assert_eq!(new_rev, loaded_v2.revision + 1);

    // Explicitly delete the future-version row, re-seed UserData2 as v2, and
    // verify `migrate_all` upgrades everything atomically and is idempotent.
    assert!(store.delete_neighborhood("UserData4").unwrap());
    drop(store);
    {
        let raw_db = redb::Database::open(&db.0).unwrap();
        let w = raw_db.begin_write().unwrap();
        {
            const NH_TABLE: redb::TableDefinition<&str, &[u8]> =
                redb::TableDefinition::new("neighborhoods");
            let mut t = w.open_table(NH_TABLE).unwrap();
            t.insert("UserData2", v2_bytes.as_slice()).unwrap();
        }
        w.commit().unwrap();
    }

    let store = NeighborhoodStore::open(&db.0).unwrap();
    let report = store.migrate_all().unwrap();
    assert_eq!(report.target_version, 6);
    assert_eq!(report.inspected, 3);
    assert_eq!(report.already_current, 2);
    assert_eq!(report.migrated.len(), 1);
    assert_eq!(report.migrated[0].id, "UserData2");
    assert_eq!(report.migrated[0].from_version, 2);
    assert_eq!(report.migrated[0].to_version, 6);
    assert_eq!(store.recorded_schema_version().unwrap(), Some(6));

    // Second `migrate_all` is a clean idempotent no-op.
    let second = store.migrate_all().unwrap();
    assert_eq!(second.inspected, 3);
    assert_eq!(second.already_current, 3);
    assert!(second.migrated.is_empty());

    // Raw rows on disk are now strictly the current format.
    drop(store);
    {
        let raw_db = redb::Database::open(&db.0).unwrap();
        let r = raw_db.begin_read().unwrap();
        const NH_TABLE: redb::TableDefinition<&str, &[u8]> =
            redb::TableDefinition::new("neighborhoods");
        let t = r.open_table(NH_TABLE).unwrap();
        for id in ["UserData", "UserData2", "UserData3"] {
            let raw = t.get(id).unwrap().unwrap();
            assert!(StoredNeighborhood::decode_strict(id, raw.value()).is_ok());
        }
    }
}

/// Format 5 keeps the made person types in the order made, with format 4's
/// layout, so a format-4 build refuses it rather than saving the types back
/// by GUID. A format-4 record reads them back by GUID.
#[test]
fn made_types_keep_the_order_made_and_format_4_reads_them_by_guid() {
    let made = |guid: u32, file: i32| {
        (
            guid,
            Character {
                template: 0x1234,
                file,
                strings: BTreeMap::new(),
            },
        )
    };
    let mut neighborhood = sample_neighborhood("UserData");
    neighborhood.made_characters.made = [made(0x0005_7000, 1), made(0x0005_1000, 2)]
        .into_iter()
        .collect();
    let keys = |n: &StoredNeighborhood| n.made_characters.made.keys().copied().collect::<Vec<_>>();

    let bytes = neighborhood.encode();
    assert_eq!(bytes[..4], 6u32.to_le_bytes());
    let back = StoredNeighborhood::decode("UserData", &bytes).unwrap();
    assert_eq!(keys(&back), [0x0005_7000, 0x0005_1000]);

    let mut v4 = bytes;
    v4[..4].copy_from_slice(&4u32.to_le_bytes());
    let (old, report) = StoredNeighborhood::decode_with_report("UserData", &v4).unwrap();
    assert_eq!(report.original_version, 4);
    assert_eq!(report.steps_applied, 2);
    assert_eq!(keys(&old), [0x0005_1000, 0x0005_7000]);
}
