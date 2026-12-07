//! Shared deflated character and base house blobs, deflated saved lots and
//! compaction.

use super::*;
use redb::{ReadableDatabase, ReadableTable, ReadableTableMetadata};
use sha2::{Digest, Sha256};

const BLOBS: redb::TableDefinition<[u8; 32], &[u8]> =
    redb::TableDefinition::new("neighborhood_blobs");
const CHARACTER_REFS: redb::TableDefinition<(&str, &str), [u8; 32]> =
    redb::TableDefinition::new("neighborhood_character_refs");
const HOUSE_REFS: redb::TableDefinition<(&str, u32), [u8; 32]> =
    redb::TableDefinition::new("neighborhood_house_refs");
const LOTS: redb::TableDefinition<(&str, u32), &[u8]> =
    redb::TableDefinition::new("neighborhood_lots");

/// Deterministic bytes that compress, distinct per `seed`.
fn file_bytes(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i / 64) as u8 ^ seed.wrapping_mul(31))
        .collect()
}

/// Deterministic bytes that do not compress.
fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

fn sha(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// The hashes in the blob table of the store file at `path`.
fn blob_keys(path: &std::path::Path) -> Vec<[u8; 32]> {
    let db = redb::Database::open(path).unwrap();
    let txn = db.begin_read().unwrap();
    match txn.open_table(BLOBS) {
        Ok(table) => table
            .iter()
            .unwrap()
            .map(|item| item.unwrap().0.value())
            .collect(),
        Err(redb::TableError::TableDoesNotExist(_)) => Vec::new(),
        Err(error) => panic!("{error}"),
    }
}

/// Runs `f` on a write transaction of the store file at `path`.
fn tamper(path: &std::path::Path, f: impl FnOnce(&redb::WriteTransaction)) {
    let db = redb::Database::open(path).unwrap();
    let txn = db.begin_write().unwrap();
    f(&txn);
    txn.commit().unwrap();
}

#[test]
fn identical_files_are_stored_once_and_freed_with_their_last_reference() {
    let db = TempDb::new("blob-dedup");
    let shared_character = file_bytes(1, 20_000);
    let shared_house = file_bytes(2, 50_000);
    let own_character = file_bytes(3, 9_000);
    {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        for id in ["A", "B"] {
            store
                .save_neighborhood(id, &sample_neighborhood(id))
                .unwrap();
            store
                .save_character_file(id, "User00001.iff", &shared_character)
                .unwrap();
            store.save_character_file(id, "Dir/", &[]).unwrap();
            store.save_base_house(id, 5, &shared_house).unwrap();
        }
        store
            .save_character_file("A", "User00002.iff", &own_character)
            .unwrap();
        assert_eq!(
            store.load_character_files("B").unwrap(),
            BTreeMap::from([
                ("Dir/".to_owned(), Vec::new()),
                ("User00001.iff".to_owned(), shared_character.clone()),
            ])
        );
        assert_eq!(
            store.load_base_house("A", 5).unwrap(),
            Some(shared_house.clone())
        );
        assert_eq!(store.load_base_house("A", 6).unwrap(), None);
    }
    let mut expected = vec![
        sha(&shared_character),
        sha(&shared_house),
        sha(&own_character),
        sha(&[]),
    ];
    expected.sort_unstable();
    assert_eq!(blob_keys(&db.0), expected);

    // Stored deflated: far smaller than the 79,000 bytes written.
    {
        let raw = redb::Database::open(&db.0).unwrap();
        let txn = raw.begin_read().unwrap();
        let blobs = txn.open_table(BLOBS).unwrap();
        let stored: usize = blobs
            .iter()
            .unwrap()
            .map(|item| item.unwrap().1.value().len())
            .sum();
        assert!(stored < 8_000, "{stored}");
    }

    {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        assert!(store.delete_neighborhood("A").unwrap());
        assert_eq!(
            store.load_character_files("B").unwrap()["User00001.iff"],
            shared_character
        );
        assert_eq!(
            store.load_base_house("B", 5).unwrap(),
            Some(shared_house.clone())
        );
    }
    let mut expected = vec![sha(&shared_character), sha(&shared_house), sha(&[])];
    expected.sort_unstable();
    assert_eq!(blob_keys(&db.0), expected);

    {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        assert!(store.delete_neighborhood("B").unwrap());
    }
    assert!(blob_keys(&db.0).is_empty());
}

#[test]
fn replacing_or_removing_a_file_frees_its_unshared_blob() {
    let db = TempDb::new("blob-replace");
    let first = file_bytes(4, 5_000);
    let second = file_bytes(5, 5_000);
    let house_a = file_bytes(6, 7_000);
    let house_b = file_bytes(7, 7_000);
    {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        store
            .save_neighborhood("A", &sample_neighborhood("A"))
            .unwrap();
        store.save_character_file("A", "U1.iff", &first).unwrap();
        store.save_character_file("A", "U1.iff", &second).unwrap();
        store.save_base_house("A", 5, &house_a).unwrap();
        store.save_base_house("A", 5, &house_b).unwrap();
        assert_eq!(store.load_character_files("A").unwrap()["U1.iff"], second);
        assert_eq!(
            store.load_base_house("A", 5).unwrap(),
            Some(house_b.clone())
        );
    }
    let mut expected = vec![sha(&second), sha(&house_b)];
    expected.sort_unstable();
    assert_eq!(blob_keys(&db.0), expected);

    // A lot save that replaces one file and removes another.
    {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        store.save_character_file("A", "U2.iff", &first).unwrap();
        let nh = store.load_neighborhood("A").unwrap().unwrap();
        store
            .save_lot_neighborhood_and_characters_checked(
                "A",
                5,
                Some((nh.instance_id, nh.revision)),
                b"lot",
                &nh,
                &["U2.iff".to_owned()],
                &[("U1.iff".to_owned(), house_a.clone())],
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            store.load_character_files("A").unwrap(),
            BTreeMap::from([("U1.iff".to_owned(), house_a.clone())])
        );
    }
    let mut expected = vec![sha(&house_a), sha(&house_b)];
    expected.sort_unstable();
    assert_eq!(blob_keys(&db.0), expected);

    // A checked character batch replacing the file again.
    {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        let nh = store.load_neighborhood("A").unwrap().unwrap();
        store
            .save_characters_and_neighborhood_checked(
                "A",
                nh.instance_id,
                nh.revision,
                [("U1.iff", first.as_slice()), ("U3.iff", first.as_slice())],
                &nh,
            )
            .unwrap()
            .unwrap();
    }
    let mut expected = vec![sha(&first), sha(&house_b)];
    expected.sort_unstable();
    assert_eq!(blob_keys(&db.0), expected);
}

#[test]
fn tampered_or_missing_blobs_are_refused() {
    let db = TempDb::new("blob-tamper");
    let character = file_bytes(8, 3_000);
    let house = file_bytes(9, 3_000);
    {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        store
            .save_neighborhood("A", &sample_neighborhood("A"))
            .unwrap();
        store
            .save_character_file("A", "U1.iff", &character)
            .unwrap();
        store.save_base_house("A", 5, &house).unwrap();
    }
    let frame_of = |bytes: &[u8]| {
        let raw = redb::Database::open(&db.0).unwrap();
        let txn = raw.begin_read().unwrap();
        let blobs = txn.open_table(BLOBS).unwrap();
        blobs.get(sha(bytes)).unwrap().unwrap().value().to_vec()
    };
    let house_frame = frame_of(&house);
    let character_frame = frame_of(&character);
    let set_character_frame = |value: &[u8]| {
        tamper(&db.0, |txn| {
            txn.open_table(BLOBS)
                .unwrap()
                .insert(sha(&character), value)
                .unwrap();
        });
    };
    let expect_refusal = |needle: &str| {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        let error = store.load_character_files("A").unwrap_err().to_string();
        assert!(error.contains(needle), "{error}");
        let error = store.load_lot_snapshot("A", 5).unwrap_err().to_string();
        assert!(error.contains(needle), "{error}");
    };

    // The house's valid frame under the character's hash.
    set_character_frame(&house_frame);
    expect_refusal("frame digest is not its key");

    // The character's frame with its stream from the house: the digest is
    // the key, the contents are not.
    let mut swapped = character_frame[..40].to_vec();
    swapped.extend_from_slice(&house_frame[40..]);
    set_character_frame(&swapped);
    expect_refusal("contents do not match their SHA-256");

    // Trailing bytes after the stream.
    let mut trailing = character_frame.clone();
    trailing.push(0);
    set_character_frame(&trailing);
    expect_refusal("trailing bytes after the deflate stream");

    // A declared length past the cap.
    let mut too_big = character_frame.clone();
    too_big[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    set_character_frame(&too_big);
    expect_refusal("exceeds the 134217728-byte limit");

    // A stream far longer than its declared length allows, refused before
    // it is copied or inflated.
    let mut padded = character_frame.clone();
    padded.extend_from_slice(&vec![0; 1 << 20]);
    set_character_frame(&padded);
    expect_refusal("longer than any deflate of 3000 bytes");

    // Raw bytes, as an older store held them.
    set_character_frame(&character);
    expect_refusal("bad frame magic");

    // Saving the same file again replaces the damaged blob.
    {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        store
            .save_character_file("A", "U2.iff", &character)
            .unwrap();
        assert_eq!(
            store.load_character_files("A").unwrap()["U1.iff"],
            character
        );
    }
    assert_eq!(frame_of(&character), character_frame);

    // A blob gone from the table.
    tamper(&db.0, |txn| {
        txn.open_table(BLOBS)
            .unwrap()
            .remove(sha(&character))
            .unwrap();
    });
    expect_refusal("blob is missing");

    // The house's own blob still loads.
    let store = NeighborhoodStore::open(&db.0).unwrap();
    assert_eq!(store.load_base_house("A", 5).unwrap(), Some(house));
}

#[test]
fn stores_without_the_current_layout_are_refused() {
    let db = TempDb::new("legacy-layout");
    const META: redb::TableDefinition<&str, &[u8]> =
        redb::TableDefinition::new("neighborhood_meta");
    // An older build's store: an identity and no layout.
    {
        let raw = redb::Database::create(&db.0).unwrap();
        let txn = raw.begin_write().unwrap();
        txn.open_table(META)
            .unwrap()
            .insert("store_id", 7u128.to_le_bytes().as_slice())
            .unwrap();
        txn.commit().unwrap();
    }
    let error = NeighborhoodStore::open(&db.0).err().unwrap().to_string();
    assert!(error.contains("store layout none, expected 1"), "{error}");

    tamper(&db.0, |txn| {
        txn.open_table(META)
            .unwrap()
            .insert("store_layout", 0u32.to_le_bytes().as_slice())
            .unwrap();
    });
    let error = NeighborhoodStore::open(&db.0).err().unwrap().to_string();
    assert!(error.contains("store layout 0, expected 1"), "{error}");

    // A new store gets the current layout, and opens again.
    let fresh = TempDb::new("fresh-layout");
    drop(NeighborhoodStore::open(&fresh.0).unwrap());
    let store = NeighborhoodStore::open(&fresh.0).unwrap();
    assert!(store.list_neighborhoods().unwrap().is_empty());
    assert_eq!(sims_sim::STORE_LAYOUT, 1);
}

#[test]
fn saved_lots_are_deflated_and_tampering_is_refused() {
    let db = TempDb::new("lot-deflate");
    let lot = file_bytes(10, 200_000);
    {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        let nh = sample_neighborhood("A");
        store.save_lot_and_neighborhood("A", 5, &lot, &nh).unwrap();
        let nh = store.load_neighborhood("A").unwrap().unwrap();
        store
            .save_lots_neighborhood_and_characters_checked(
                "A",
                &[(6, b"six".as_slice()), (7, &[])],
                Some((nh.instance_id, nh.revision)),
                &nh,
                &[],
                &[],
            )
            .unwrap()
            .unwrap();
        assert_eq!(store.load_saved_lot("A", 5).unwrap(), Some(lot.clone()));
        assert_eq!(store.load_saved_lot("A", 6).unwrap(), Some(b"six".to_vec()));
        assert_eq!(store.load_saved_lot("A", 7).unwrap(), Some(Vec::new()));
        assert_eq!(store.load_saved_lot("A", 8).unwrap(), None);
        let snapshot = store.load_lot_snapshot("A", 5).unwrap().unwrap();
        assert_eq!(snapshot.saved_lot, Some(lot.clone()));
        assert_eq!(store.list_houses("A").unwrap(), vec![5, 6, 7]);
    }
    let framed = {
        let raw = redb::Database::open(&db.0).unwrap();
        let txn = raw.begin_read().unwrap();
        let lots = txn.open_table(LOTS).unwrap();
        lots.get(("A", 5)).unwrap().unwrap().value().to_vec()
    };
    assert_eq!(&framed[..4], b"NBL1");
    assert!(framed.len() < lot.len() / 10, "{}", framed.len());

    let refuse = |value: &[u8], needle: &str| {
        tamper(&db.0, |txn| {
            txn.open_table(LOTS)
                .unwrap()
                .insert(("A", 5), value)
                .unwrap();
        });
        let store = NeighborhoodStore::open(&db.0).unwrap();
        let error = store.load_saved_lot("A", 5).unwrap_err().to_string();
        assert!(error.contains(needle), "{error}");
        assert!(error.contains("A saved lot 5"), "{error}");
        let error = store.load_lot_snapshot("A", 5).unwrap_err().to_string();
        assert!(error.contains(needle), "{error}");
    };
    refuse(&lot, "bad frame magic");
    refuse(&framed[..framed.len() / 2], "deflate stream");
    let mut trailing = framed.clone();
    trailing.push(7);
    refuse(&trailing, "1 trailing bytes");
    let mut wrong_len = framed.clone();
    wrong_len[4..8].copy_from_slice(&(lot.len() as u32 - 1).to_le_bytes());
    refuse(&wrong_len, "frame declares 199999");
    let mut too_big = framed.clone();
    too_big[4..8].copy_from_slice(&(MAX_STORED_FILE_BYTES as u32 + 1).to_le_bytes());
    refuse(&too_big, "exceeds the 134217728-byte limit");
    refuse(&framed[..3], "shorter than the 40-byte frame header");
}

#[test]
fn open_compacts_a_bloated_store_and_keeps_every_table() {
    use sims_sim::AutosavePolicy;
    let db = TempDb::new("compact");
    let character = file_bytes(11, 30_000);
    let kept_lot = noise(99, 100_000);
    let thumb = sims_sim::StoredLotThumbnail {
        normal: sims_sim::ThumbnailSurface565::new(2, 2, vec![0x1234; 4]).unwrap(),
        roofs_off: None,
    };
    let grown = {
        let store = NeighborhoodStore::open(&db.0).unwrap();
        // 32 MiB of lots that do not compress, then a neighborhood written
        // after them, then the lots deleted: the file keeps its size.
        let doomed = sample_neighborhood("Doomed");
        for house in 0..32u32 {
            store
                .save_lot_and_neighborhood(
                    "Doomed",
                    house,
                    &noise(u64::from(house), 1 << 20),
                    &doomed,
                )
                .unwrap();
        }
        store
            .save_neighborhood("Kept", &sample_neighborhood("Kept"))
            .unwrap();
        store
            .save_character_file("Kept", "U1.iff", &character)
            .unwrap();
        store.save_base_house("Kept", 5, &character).unwrap();
        store
            .save_lot_and_neighborhood("Kept", 5, &kept_lot, &sample_neighborhood("Kept"))
            .unwrap();
        let kept = store.load_neighborhood("Kept").unwrap().unwrap();
        store
            .save_lot_thumbnail_checked("Kept", kept.instance_id, 5, &thumb)
            .unwrap()
            .unwrap();
        assert!(store.delete_neighborhood("Doomed").unwrap());
        let mut handle = store.clone();
        // Shared handles cannot compact.
        assert!(
            handle
                .compact()
                .unwrap_err()
                .to_string()
                .contains("other handles")
        );
        drop(handle);
        let _ = store
            .autosaves_with_policy(AutosavePolicy::default())
            .unwrap();
        std::fs::metadata(&db.0).unwrap().len()
    };
    assert!(grown > 32 << 20, "{grown}");

    let store = NeighborhoodStore::open(&db.0).unwrap();
    let compacted = std::fs::metadata(&db.0).unwrap().len();
    assert!(compacted < grown / 4, "{grown} -> {compacted}");
    assert!(store.load_neighborhood("Doomed").unwrap().is_none());
    assert_eq!(store.list_neighborhoods().unwrap(), vec!["Kept".to_owned()]);
    assert_eq!(
        store.load_character_files("Kept").unwrap()["U1.iff"],
        character
    );
    assert_eq!(
        store.load_base_house("Kept", 5).unwrap(),
        Some(character.clone())
    );
    assert_eq!(store.load_saved_lot("Kept", 5).unwrap(), Some(kept_lot));
    assert_eq!(store.load_lot_thumbnail("Kept", 5).unwrap(), Some(thumb));
    drop(store);

    // An explicit compaction on the only handle succeeds.
    let mut store = NeighborhoodStore::open(&db.0).unwrap();
    store.compact().unwrap();
    assert!(std::fs::metadata(&db.0).unwrap().len() < grown / 4);
    assert_eq!(store.list_neighborhoods().unwrap(), vec!["Kept".to_owned()]);
}

/// Imports the two shipped neighborhoods: the files they share are stored
/// once, every file reads back as on disk, and the store stays small.
#[test]
fn imported_install_neighborhoods_share_blobs_and_read_back_exactly() {
    let Some(root) = install() else {
        return;
    };
    let db = TempDb::new("import-blobs");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    let one = std::fs::metadata(&db.0).unwrap().len();
    store
        .import_directory("UserData2", &root.join("UserData2"), 0xff)
        .unwrap();
    let two = std::fs::metadata(&db.0).unwrap().len();
    eprintln!("store file: one neighborhood {one} bytes, two {two} bytes");
    // Damage one of the first neighborhood's blobs: re-importing it
    // replaces the blob and writes no others.
    drop(store);
    let (house, damaged) = {
        let raw = redb::Database::open(&db.0).unwrap();
        let txn = raw.begin_read().unwrap();
        let refs = txn.open_table(HOUSE_REFS).unwrap();
        let (key, hash) = refs.first().unwrap().unwrap();
        assert_eq!(key.value().0, "UserData");
        (key.value().1, hash.value())
    };
    tamper(&db.0, |txn| {
        let mut blobs = txn.open_table(BLOBS).unwrap();
        let mut value = blobs.get(damaged).unwrap().unwrap().value().to_vec();
        value.push(0);
        blobs.insert(damaged, value.as_slice()).unwrap();
    });
    let store = NeighborhoodStore::open(&db.0).unwrap();
    assert!(store.load_base_house("UserData", house).is_err());
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();

    let mut distinct = BTreeSet::new();
    let mut references = 0usize;
    for id in ["UserData", "UserData2"] {
        let disk = sims_content::Neighborhood::open(&root.join(id)).unwrap();
        let characters = store.load_character_files(id).unwrap();
        let tree = disk.character_tree().unwrap();
        assert_eq!(characters.len(), tree.len(), "{id}");
        for (name, path) in tree {
            let bytes = &characters[&name];
            if !name.ends_with('/') {
                assert_eq!(*bytes, std::fs::read(path).unwrap(), "{id} {name}");
            }
            distinct.insert(sha(bytes));
            references += 1;
        }
        for (house, path) in disk.houses().unwrap() {
            let bytes = store.load_base_house(id, house).unwrap().unwrap();
            assert_eq!(bytes, std::fs::read(path).unwrap(), "{id} house {house}");
            distinct.insert(sha(&bytes));
            references += 1;
        }
    }
    drop(store);
    let keys: BTreeSet<[u8; 32]> = blob_keys(&db.0).into_iter().collect();
    assert_eq!(keys, distinct);
    assert!(keys.len() < references, "{} of {references}", keys.len());
    {
        let raw = redb::Database::open(&db.0).unwrap();
        let txn = raw.begin_read().unwrap();
        let refs = txn.open_table(CHARACTER_REFS).unwrap().len().unwrap()
            + txn.open_table(HOUSE_REFS).unwrap().len().unwrap();
        assert_eq!(refs as usize, references);
    }
    assert!(one < 24 << 20, "{one}");
    assert!(two < one + one / 2, "{one} -> {two}");
}
