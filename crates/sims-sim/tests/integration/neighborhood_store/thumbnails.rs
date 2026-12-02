//! Lot thumbnails: checked CRUD, fencing, corruption, purging,
//! compression and the older format.

use super::*;

#[test]
fn lot_thumbnails_checked_crud_fencing_corruption_and_purge() {
    use sims_sim::{
        CheckedCommitError, LOT_THUMBNAIL_FORMAT, MAX_LOT_THUMBNAIL_DIM, StoredLotThumbnail,
        ThumbnailSurface565,
    };

    let db = TempDb::new("lot-thumbnails");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .save_neighborhood("NH1", &sample_neighborhood("NH1"))
        .unwrap();
    store
        .save_neighborhood("NH2", &sample_neighborhood("NH2"))
        .unwrap();
    let nh1 = store.load_neighborhood("NH1").unwrap().unwrap();
    let nh2 = store.load_neighborhood("NH2").unwrap().unwrap();

    assert!(store.load_lot_thumbnail("NH1", 5).unwrap().is_none());
    assert!(store.load_lot_thumbnails("NH1").unwrap().is_empty());

    let thumb5 = StoredLotThumbnail {
        normal: ThumbnailSurface565::new(4, 3, vec![0x1234; 12]).unwrap(),
        roofs_off: Some(ThumbnailSurface565::new(4, 3, vec![0xabcd; 12]).unwrap()),
    };
    let thumb7 = StoredLotThumbnail {
        normal: ThumbnailSurface565::new(2, 2, vec![0xf81f, 0x07e0, 0x001f, 0xffff]).unwrap(),
        roofs_off: None,
    };

    // Save thumbnails; verify StoredNeighborhood::revision is NOT bumped.
    store
        .save_lot_thumbnail_checked("NH1", nh1.instance_id, 5, &thumb5)
        .unwrap()
        .unwrap();
    store
        .save_lot_thumbnail_checked("NH1", nh1.instance_id, 7, &thumb7)
        .unwrap()
        .unwrap();
    store
        .save_lot_thumbnail_checked("NH2", nh2.instance_id, 5, &thumb7)
        .unwrap()
        .unwrap();
    assert_eq!(
        store.load_neighborhood("NH1").unwrap().unwrap().revision,
        nh1.revision
    );

    assert_eq!(
        store.load_lot_thumbnail("NH1", 5).unwrap().as_ref(),
        Some(&thumb5)
    );
    let all_nh1 = store.load_lot_thumbnails("NH1").unwrap();
    assert_eq!(all_nh1.len(), 2);
    assert_eq!(all_nh1.get(&5), Some(&thumb5));
    assert_eq!(all_nh1.get(&7), Some(&thumb7));

    // Stale instance_id is rejected on both save and delete with zero writes.
    let stale = nh1.instance_id ^ 0x55;
    assert_eq!(
        store
            .save_lot_thumbnail_checked("NH1", stale, 5, &thumb7)
            .unwrap(),
        Err(CheckedCommitError::InstanceMismatch {
            expected: stale,
            current: nh1.instance_id,
        })
    );
    assert_eq!(
        store.delete_lot_thumbnail_checked("NH1", stale, 5).unwrap(),
        Err(CheckedCommitError::InstanceMismatch {
            expected: stale,
            current: nh1.instance_id,
        })
    );
    assert_eq!(
        store.load_lot_thumbnail("NH1", 5).unwrap().as_ref(),
        Some(&thumb5)
    );

    // Invalid surfaces and IDs rejected cleanly.
    assert!(ThumbnailSurface565::new(0, 4, vec![]).is_err());
    assert!(
        ThumbnailSurface565::new(
            MAX_LOT_THUMBNAIL_DIM + 1,
            1,
            vec![0; (MAX_LOT_THUMBNAIL_DIM + 1) as usize]
        )
        .is_err()
    );
    assert!(ThumbnailSurface565::new(2, 2, vec![0; 3]).is_err());
    assert!(
        store
            .save_lot_thumbnail_checked("NH1", 0, 5, &thumb5)
            .is_err()
    );
    assert!(
        store
            .save_lot_thumbnail_checked("", nh1.instance_id, 5, &thumb5)
            .is_err()
    );

    // Checked delete removes only the targeted lot.
    assert_eq!(
        store
            .delete_lot_thumbnail_checked("NH1", nh1.instance_id, 7)
            .unwrap(),
        Ok(true)
    );
    assert_eq!(
        store
            .delete_lot_thumbnail_checked("NH1", nh1.instance_id, 7)
            .unwrap(),
        Ok(false)
    );
    assert!(store.load_lot_thumbnail("NH1", 7).unwrap().is_none());

    // Tampering detection (checksum flip + key swap + unsupported future version
    // + pre-allocation mismatched pixel vector + oversized blob + non-destructive
    // overwrite refusal + explicit recovery via delete_lot_thumbnail_checked).
    drop(store);
    {
        use redb::ReadableDatabase;
        use sha2::{Digest, Sha256};

        const THUMB_TABLE: redb::TableDefinition<(&str, u32), &[u8]> =
            redb::TableDefinition::new("neighborhood_lot_thumbnails");
        let raw_db = redb::Database::open(&db.0).unwrap();
        let nh1_lot5_bytes = {
            let r = raw_db.begin_read().unwrap();
            let t = r.open_table(THUMB_TABLE).unwrap();
            t.get(("NH1", 5)).unwrap().unwrap().value().to_vec()
        };
        let mut flipped = nh1_lot5_bytes.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 1;
        let mut future = Vec::new();
        future.extend_from_slice(b"THMB");
        future.extend_from_slice(&(LOT_THUMBNAIL_FORMAT + 1).to_le_bytes());
        future.extend_from_slice(&[0u8; 32]);

        // Validly checksummed current-version row with 1x1 dims and 100,000 pixels.
        #[derive(serde::Serialize)]
        struct BadSurf {
            width: u32,
            height: u32,
            pixels: Vec<u16>,
        }
        #[derive(serde::Serialize)]
        struct BadThumb {
            neighborhood_id: String,
            lot_id: u32,
            normal: BadSurf,
            roofs_off: Option<BadSurf>,
        }
        let bad_body = postcard::to_allocvec(&BadThumb {
            neighborhood_id: "NH1".into(),
            lot_id: 96,
            normal: BadSurf {
                width: 1,
                height: 1,
                pixels: vec![0u16; 100_000],
            },
            roofs_off: None,
        })
        .unwrap();
        let mut hasher = Sha256::new();
        hasher.update(b"sims-sim:lot-thumbnail:v1");
        hasher.update(LOT_THUMBNAIL_FORMAT.to_le_bytes());
        hasher.update(&bad_body);
        let mut bad_framed = Vec::new();
        bad_framed.extend_from_slice(b"THMB");
        bad_framed.extend_from_slice(&LOT_THUMBNAIL_FORMAT.to_le_bytes());
        bad_framed.extend_from_slice(&hasher.finalize());
        bad_framed.extend_from_slice(&bad_body);

        let w = raw_db.begin_write().unwrap();
        {
            let mut t = w.open_table(THUMB_TABLE).unwrap();
            t.insert(("NH1", 99), flipped.as_slice()).unwrap();
            t.insert(("NH1", 98), nh1_lot5_bytes.as_slice()).unwrap(); // key-binding mismatch (lot 5 -> 98)
            t.insert(("NH1", 97), future.as_slice()).unwrap();
            t.insert(("NH1", 96), bad_framed.as_slice()).unwrap();
        }
        w.commit().unwrap();
    }
    let store = NeighborhoodStore::open(&db.0).unwrap();
    assert!(store.load_lot_thumbnail("NH1", 99).is_err());
    assert!(store.load_lot_thumbnail("NH1", 98).is_err());
    assert!(store.load_lot_thumbnail("NH1", 97).is_err());
    assert!(store.load_lot_thumbnail("NH1", 96).is_err());
    // Refuses to silently overwrite unreadable future-version (97) or corrupt (99) rows.
    assert!(
        store
            .save_lot_thumbnail_checked("NH1", nh1.instance_id, 97, &thumb7)
            .is_err()
    );
    assert!(
        store
            .save_lot_thumbnail_checked("NH1", nh1.instance_id, 99, &thumb7)
            .is_err()
    );
    // Still unreadable (untouched on disk), until explicitly deleted for recovery.
    assert!(store.load_lot_thumbnail("NH1", 97).is_err());
    assert_eq!(
        store
            .delete_lot_thumbnail_checked("NH1", nh1.instance_id, 97)
            .unwrap(),
        Ok(true)
    );
    store
        .save_lot_thumbnail_checked("NH1", nh1.instance_id, 97, &thumb7)
        .unwrap()
        .unwrap();
    assert_eq!(
        store.load_lot_thumbnail("NH1", 97).unwrap().as_ref(),
        Some(&thumb7)
    );

    // Subset loading (`load_lot_thumbnails_for`) and byte-budget enforcement.
    let subset = store
        .load_lot_thumbnails_for("NH1", &[5, 97, 1234], 1024)
        .unwrap();
    assert_eq!(subset.len(), 2);
    assert_eq!(subset.get(&5), Some(&thumb5));
    assert_eq!(subset.get(&97), Some(&thumb7));
    // thumb5 has 24 + 24 = 48 pixel bytes, thumb7 has 8 -> 56 total; cap at 50 fails!
    assert!(store.load_lot_thumbnails_for("NH1", &[5, 97], 50).is_err());

    // Intact lot 5 still loads cleanly.
    assert_eq!(
        store.load_lot_thumbnail("NH1", 5).unwrap().as_ref(),
        Some(&thumb5)
    );

    // Deleting NH1 atomically purges all NH1 thumbnails while keeping NH2 intact.
    assert!(store.delete_neighborhood("NH1").unwrap());
    assert!(store.load_lot_thumbnails("NH1").unwrap().is_empty());
    assert_eq!(
        store.load_lot_thumbnail("NH2", 5).unwrap().as_ref(),
        Some(&thumb7)
    );

    // If SIMS_INSTALL is present, verify import_directory also purges thumbnails atomically.
    if let Some(root) = std::env::var_os("SIMS_INSTALL") {
        let user_data = PathBuf::from(root).join("UserData");
        store.import_directory("NH2", &user_data, 0xff).unwrap();
        assert!(store.load_lot_thumbnails("NH2").unwrap().is_empty());
    }

    // Neighborhood IDs longer than 1,024 bytes remain readable and writable.
    let long_id = "UserData_".to_owned() + &"y".repeat(1200);
    store
        .save_neighborhood(&long_id, &sample_neighborhood(&long_id))
        .unwrap();
    let long_nh = store.load_neighborhood(&long_id).unwrap().unwrap();
    store
        .save_lot_thumbnail_checked(&long_id, long_nh.instance_id, 3, &thumb5)
        .unwrap()
        .unwrap();
    assert_eq!(
        store.load_lot_thumbnail(&long_id, 3).unwrap().as_ref(),
        Some(&thumb5)
    );
    assert_eq!(
        store.load_lot_thumbnails(&long_id).unwrap().get(&3),
        Some(&thumb5)
    );
    assert_eq!(
        store
            .delete_lot_thumbnail_checked(&long_id, long_nh.instance_id, 3)
            .unwrap(),
        Ok(true)
    );
    assert!(store.load_lot_thumbnail(&long_id, 3).unwrap().is_none());
}

#[test]
fn lot_thumbnail_v2_roundtrip_compression_and_v1_backwards_compatibility() {
    use redb::ReadableDatabase;
    use sha2::{Digest, Sha256};
    use sims_sim::{StoredLotThumbnail, ThumbnailSurface565};

    let db = TempDb::new("thumb_v1_v2_compat");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .save_neighborhood("NH1", &sample_neighborhood("NH1"))
        .unwrap();
    let nh1 = store.load_neighborhood("NH1").unwrap().unwrap();

    // 128x96 RGB565 thumbnail with magenta 0xf81f color key (3-byte varint in V1).
    let mut pixels = Vec::with_capacity(128 * 96);
    for y in 0..96u16 {
        for x in 0..128u16 {
            pixels.push(if !(32..96).contains(&x) {
                0xf81f
            } else {
                0x4208 + ((x + y) & 0x1f)
            });
        }
    }
    let normal = ThumbnailSurface565::new(128, 96, pixels.clone()).unwrap();
    let roofs_off = ThumbnailSurface565::new(128, 96, pixels).unwrap();
    let thumb = StoredLotThumbnail {
        normal: normal.clone(),
        roofs_off: Some(roofs_off.clone()),
    };
    store
        .save_lot_thumbnail_checked("NH1", nh1.instance_id, 5, &thumb)
        .unwrap()
        .unwrap();
    assert_eq!(
        store.load_lot_thumbnail("NH1", 5).unwrap().as_ref(),
        Some(&thumb)
    );
    drop(store);

    const THUMB_TABLE: redb::TableDefinition<(&str, u32), &[u8]> =
        redb::TableDefinition::new("neighborhood_lot_thumbnails");

    #[derive(serde::Serialize)]
    struct LegacyThumbV1 {
        neighborhood_id: String,
        lot_id: u32,
        normal: ThumbnailSurface565,
        roofs_off: Option<ThumbnailSurface565>,
    }
    let v1_body = postcard::to_allocvec(&LegacyThumbV1 {
        neighborhood_id: "NH1".into(),
        lot_id: 6,
        normal,
        roofs_off: Some(roofs_off),
    })
    .unwrap();
    let mut h = Sha256::new();
    h.update(b"sims-sim:lot-thumbnail:v1");
    h.update(1u32.to_le_bytes());
    h.update(&v1_body);
    let mut v1_framed = Vec::new();
    v1_framed.extend_from_slice(b"THMB");
    v1_framed.extend_from_slice(&1u32.to_le_bytes());
    v1_framed.extend_from_slice(&h.finalize());
    v1_framed.extend_from_slice(&v1_body);

    let raw_db = redb::Database::open(&db.0).unwrap();
    let v2_len = {
        let r = raw_db.begin_read().unwrap();
        let t = r.open_table(THUMB_TABLE).unwrap();
        t.get(("NH1", 5)).unwrap().unwrap().value().len()
    };
    assert!(
        v2_len * 4 < v1_framed.len(),
        "expected V2 ({v2_len} B) to be >4x smaller than V1 ({} B)",
        v1_framed.len()
    );
    {
        let w = raw_db.begin_write().unwrap();
        {
            let mut t = w.open_table(THUMB_TABLE).unwrap();
            t.insert(("NH1", 6), v1_framed.as_slice()).unwrap();
        }
        w.commit().unwrap();
    }
    drop(raw_db);

    let store = NeighborhoodStore::open(&db.0).unwrap();
    assert_eq!(
        store.load_lot_thumbnail("NH1", 5).unwrap().as_ref(),
        Some(&thumb)
    );
    assert_eq!(
        store.load_lot_thumbnail("NH1", 6).unwrap().as_ref(),
        Some(&thumb)
    );
    drop(store);

    // Trailing junk bytes after a valid V2 deflate stream (with valid outer
    // checksum) must be rejected.
    #[derive(serde::Serialize)]
    struct RawThumbSurfaceV2 {
        width: u32,
        height: u32,
        deflated_rgb565_le: Vec<u8>,
    }
    #[derive(serde::Serialize)]
    struct RawThumbV2 {
        neighborhood_id: String,
        lot_id: u32,
        normal: RawThumbSurfaceV2,
        roofs_off: Option<RawThumbSurfaceV2>,
    }
    let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut enc, &[0x1f; 8 * 8 * 2]).unwrap();
    let mut with_trailing = enc.finish().unwrap();
    with_trailing.extend_from_slice(b"EXTRA");
    let bad_body = postcard::to_allocvec(&RawThumbV2 {
        neighborhood_id: "NH1".into(),
        lot_id: 7,
        normal: RawThumbSurfaceV2 {
            width: 8,
            height: 8,
            deflated_rgb565_le: with_trailing,
        },
        roofs_off: None,
    })
    .unwrap();
    let mut h = Sha256::new();
    h.update(b"sims-sim:lot-thumbnail:v1");
    h.update(2u32.to_le_bytes());
    h.update(&bad_body);
    let mut bad_framed = Vec::new();
    bad_framed.extend_from_slice(b"THMB");
    bad_framed.extend_from_slice(&2u32.to_le_bytes());
    bad_framed.extend_from_slice(&h.finalize());
    bad_framed.extend_from_slice(&bad_body);
    {
        let raw_db = redb::Database::open(&db.0).unwrap();
        let w = raw_db.begin_write().unwrap();
        {
            let mut t = w.open_table(THUMB_TABLE).unwrap();
            t.insert(("NH1", 7), bad_framed.as_slice()).unwrap();
        }
        w.commit().unwrap();
    }
    let store = NeighborhoodStore::open(&db.0).unwrap();
    assert!(store.load_lot_thumbnail("NH1", 7).is_err());
}
