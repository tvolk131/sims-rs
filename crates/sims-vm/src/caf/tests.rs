//! The Create-a-Family tests.

use super::allocate::read_starting_funds_from_iff;
use super::commit::commit_family_with_context_hook;
use super::sim_traits::ZODIAC_PROFILES;
use super::*;
use sims_formats::neighborhood::Neighbors;

fn synthetic_template_iff() -> Iff {
    let mut objd = vec![0u8; 216];
    objd[0..4].copy_from_slice(&138u32.to_le_bytes());
    objd[0x12..0x14].copy_from_slice(&2u16.to_le_bytes());
    objd[0x1c..0x20].copy_from_slice(&TEMPLATE_PERSON_GUID.to_le_bytes());
    objd[0x26..0x28].copy_from_slice(&200u16.to_le_bytes());
    objd[0x52..0x54].copy_from_slice(&2000u16.to_le_bytes());
    let bytes = write_iff(&[
        ChunkData {
            tag: *b"OBJD",
            id: 128,
            flags: CHUNK_CONVERTED,
            label: "TemplatePerson".to_owned(),
            data: objd,
        },
        ChunkData {
            tag: *b"STR#",
            id: 200,
            flags: CHUNK_CONVERTED,
            label: "bodystring".to_owned(),
            data: encode_localized_strings([(1, &b"adult"[..], &[][..])]).unwrap(),
        },
    ])
    .unwrap();
    Iff::parse(bytes).unwrap()
}

#[test]
fn zodiac_matches_alice_oracle_and_all_twelve_profiles() {
    // Alice oracle: Neat=7, Outgoing=5, Active=3, Playful=4, Nice=6 -> Cancer (4).
    let alice = Personality::new(7, 5, 3, 4, 6).unwrap();
    assert_eq!(alice.total(), 25);
    assert_eq!(alice.zodiac(), 4);
    assert_eq!(zodiac_name(alice.zodiac()), "Cancer");

    // Each canonical zodiac profile maps back to its own sign 1..=12.
    for (idx, p) in ZODIAC_PROFILES.iter().enumerate() {
        let pers = Personality {
            outgoing: p[0] as u8,
            nice: p[1] as u8,
            playful: p[2] as u8,
            neat: p[3] as u8,
            active: p[4] as u8,
        };
        assert_eq!(pers.zodiac(), (idx as u8) + 1);
    }
}

#[test]
fn encode_bmp24_round_trips_dimensions_and_pixels() {
    let mut img = Image {
        width: 3,
        height: 2,
        rgba: vec![
            10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, // top row
            11, 22, 33, 255, 44, 55, 66, 255, 77, 88, 99, 255, // bottom row
        ],
    };
    let encoded = encode_bmp24(&img).unwrap();
    // 54 header + 2 rows * ceil(9/4)*4 (12 bytes) = 78 bytes.
    assert_eq!(encoded.len(), 78);
    assert_eq!(&encoded[0..2], b"BM");
    assert_eq!(u32::from_le_bytes(encoded[2..6].try_into().unwrap()), 0);
    assert_eq!(u32::from_le_bytes(encoded[10..14].try_into().unwrap()), 54);
    let decoded = bmp(&encoded).unwrap();
    assert_eq!(decoded, img);
    img.rgba.pop();
    assert!(matches!(
        encode_bmp24(&img),
        Err(CafError::InvalidPortrait(_))
    ));
}

#[test]
fn encode_nbrs_round_trips_via_formats_parser() {
    let spec = SimSpec {
        first_name: "Alice".into(),
        bio: "Bio".into(),
        age: Age::Adult,
        gender: Gender::Female,
        skin_tone: SkinTone::Medium,
        body_appearance: "b002fafit_01".into(),
        body_texture: "b002fafitmed_mom02".into(),
        head_appearance: "c809fa_beth".into(),
        head_texture: "c809famed_beth3".into(),
        personality: Personality::new(7, 5, 3, 4, 6).unwrap(),
        portraits: None,
    };
    let mut rng = CrtRng::from_state(12345);
    let neighbor = synthesize_neighbor(&spec, 2, 0x1234_5678, 172, 7, &mut rng);
    let raw = encode_nbrs(&[None, Some(neighbor.clone())]).unwrap();
    let parsed = Neighbors::parse(&raw).unwrap();
    assert_eq!(parsed.version, STREAM_VERSION_COMPLETE_COLLECTION);
    assert_eq!(parsed.entries.len(), 2);
    assert!(parsed.entries[0].is_none());
    assert_eq!(parsed.entries[1].as_ref(), Some(&neighbor));
}

/// A negative person mode keeps its person words, as 0x423e8e tests
/// the mode against 0, and a zero mode writes none.
#[test]
fn encode_nbrs_writes_person_words_for_any_nonzero_mode() {
    let neighbor = |id: i16, person_mode: i32| Neighbor {
        version: 10,
        version_extra: Some(SAVED_REVISION),
        name: format!("user{id:05}"),
        unknown_zero: 0,
        person_mode,
        person_data: if person_mode == 0 {
            Vec::new()
        } else {
            (0..PERSON_WORDS as i16).map(|w| w * 3 - id).collect()
        },
        id,
        guid: 0x5000_0000 + id as u32,
        unknown_negative: -1,
        relationships: Vec::new(),
    };
    let entries = [
        Some(neighbor(1, -1)),
        Some(neighbor(2, -7)),
        Some(neighbor(3, 0)),
        Some(neighbor(4, SAVED_REVISION)),
    ];
    let raw = encode_nbrs(&entries).unwrap();
    let parsed = Neighbors::parse(&raw).unwrap();
    assert_eq!(parsed.entries, entries);
    let with_words = encode_nbrs(&entries[..1]).unwrap();
    let without = encode_nbrs(&[Some(neighbor(1, 0))]).unwrap();
    assert_eq!(with_words.len() - without.len(), PERSON_WORDS * 2);
}

#[test]
fn synthetic_character_iff_patches_objd_ctss_str200_and_portraits() {
    let template = synthetic_template_iff();
    let spec = SimSpec {
        first_name: "Alice".into(),
        bio: "Track 4 Create-a-Family oracle Sim.".into(),
        age: Age::Adult,
        gender: Gender::Female,
        skin_tone: SkinTone::Medium,
        body_appearance: "b002fafit_01".into(),
        body_texture: "b002fafitmed_mom02".into(),
        head_appearance: "c809fa_beth".into(),
        head_texture: "c809famed_beth3".into(),
        personality: Personality::new(7, 5, 3, 4, 6).unwrap(),
        portraits: None,
    };
    let bytes = synthesize_character_iff(&template, &spec, 0xe305_0120, 172, 1, None).unwrap();
    let iff = Iff::parse(bytes).unwrap();
    let objd = iff.get(b"OBJD", 128).unwrap();
    assert_eq!(objd.label, "user00172 - Alice");
    let data = iff.data(objd);
    assert_eq!(
        u32::from_le_bytes(data[0x1c..0x20].try_into().unwrap()),
        0xe305_0120
    );
    assert_eq!(
        u32::from_le_bytes(data[0x8c..0x90].try_into().unwrap()),
        TEMPLATE_PERSON_GUID
    );
    let ctss = StringTable::parse(iff.data(iff.get(b"CTSS", 2000).unwrap())).unwrap();
    assert_eq!(ctss.get(0, 1), Some("Alice"));
    assert_eq!(ctss.get(1, 1), Some("Track 4 Create-a-Family oracle Sim."));
    for kind in PortraitKind::ALL {
        let chunk = iff.get(b"BMP_", kind.chunk_id()).unwrap();
        assert_eq!(chunk.label, kind.label());
        let decoded = bmp(iff.data(chunk)).unwrap();
        assert_eq!([decoded.width, decoded.height], kind.expected_size());
    }
}

#[test]
fn fcns_reads_custom_money_for_new_family_tuning() {
    // Minimal FCNS version 1 payload containing `"money for new family" = 35000.0`
    // (NUL-terminated strings aligned to even stream offsets).
    let mut fcns = Vec::new();
    fcns.extend_from_slice(&0u32.to_le_bytes());
    fcns.extend_from_slice(&1u32.to_le_bytes());
    fcns.extend_from_slice(b"SNCF");
    fcns.extend_from_slice(&1u32.to_le_bytes());
    fcns.extend_from_slice(b"money for new family\0\0");
    fcns.extend_from_slice(&35_000.0f32.to_le_bytes());
    fcns.extend_from_slice(b"\0\0"); // empty comment, aligned
    let iff = Iff::parse(
        write_iff(&[ChunkData {
            tag: *b"FCNS",
            id: NEIGHBORHOOD_TUNING_ID,
            flags: CHUNK_CONVERTED,
            label: "Neighborhood Tuning".to_owned(),
            data: fcns,
        }])
        .unwrap(),
    )
    .unwrap();
    assert_eq!(read_starting_funds_from_iff(&iff), Some(35_000));
}

#[test]
fn collect_used_guids_and_file_numbers_scan_far_archives() {
    let tpl = synthetic_template_iff();
    let spec = SimSpec {
        first_name: "Archived".into(),
        bio: String::new(),
        age: Age::Adult,
        gender: Gender::Female,
        skin_tone: SkinTone::Medium,
        body_appearance: "b002fafit_01".into(),
        body_texture: "b002fafitmed_mom02".into(),
        head_appearance: "c809fa_beth".into(),
        head_texture: "c809famed_beth3".into(),
        personality: Personality::new(5, 5, 5, 5, 5).unwrap(),
        portraits: None,
    };
    let archived_guid = 0x55aa_1234u32;
    let iff_bytes = synthesize_character_iff(&tpl, &spec, archived_guid, 7, 1, None).unwrap();

    // Build a minimal valid FAR 1a archive containing `User00007.iff`.
    let member_name = b"User00007.iff";
    let payload_offset = 16u32;
    let manifest_off = payload_offset + iff_bytes.len() as u32;
    let mut far = Vec::new();
    far.extend_from_slice(b"FAR!byAZ");
    far.extend_from_slice(&1u32.to_le_bytes());
    far.extend_from_slice(&manifest_off.to_le_bytes());
    far.extend_from_slice(&iff_bytes);
    far.extend_from_slice(&1u32.to_le_bytes());
    far.extend_from_slice(&(iff_bytes.len() as u32).to_le_bytes());
    far.extend_from_slice(&(iff_bytes.len() as u32).to_le_bytes());
    far.extend_from_slice(&payload_offset.to_le_bytes());
    far.extend_from_slice(&(member_name.len() as u32).to_le_bytes());
    far.extend_from_slice(member_name);

    let files = BTreeMap::from([("bundle.far".to_owned(), far)]);
    let empty = StoredNeighborhood {
        name: "FarTest".into(),
        families: BTreeMap::new(),
        family_surnames: BTreeMap::new(),
        neighbors: Vec::new(),
        inventories: Vec::new(),
        data: [0; 16],
        options: None,
        type_attributes: None,
        zoning: BTreeMap::new(),
        lot_rows: Vec::new(),
        made_characters: sims_sim::characters::Characters::default(),
        deleted_characters: BTreeSet::new(),
        deletion_epoch: 0,
        deleted_at_epoch: BTreeMap::new(),
        instance_id: 1,
        revision: 0,
    };
    let used = collect_used_guids(&BTreeSet::new(), &files, &empty);
    assert!(used.contains(&archived_guid));
    let reserved: BTreeSet<i32> = (0..7).collect();
    assert_eq!(
        allocate_character_file_number(&files, &empty, &reserved).unwrap(),
        8
    );
}

#[test]
fn from_raw_bmps_normalizes_top_down_bmp_to_canonical_24bit_bottom_up() {
    let make_top_down = |kind: PortraitKind| -> Vec<u8> {
        let [w, h] = kind.expected_size();
        let mut img = Image {
            width: w,
            height: h,
            rgba: vec![0; (w * h * 4) as usize],
        };
        for y in 0..h {
            for x in 0..w {
                let p = ((y * w + x) * 4) as usize;
                img.rgba[p] = (x & 0xff) as u8;
                img.rgba[p + 1] = (y & 0xff) as u8;
                img.rgba[p + 2] = 0x55;
                img.rgba[p + 3] = 255;
            }
        }
        let mut canonical = encode_bmp24(&img).unwrap();
        // Flip to top-down (negative biHeight) and set non-zero bfSize.
        let total = canonical.len() as u32;
        canonical[2..6].copy_from_slice(&total.to_le_bytes());
        canonical[22..26].copy_from_slice(&(-(h as i32)).to_le_bytes());
        let row_bytes = (w as usize) * 3;
        let stride = row_bytes.div_ceil(4) * 4;
        for y in 0..(h as usize / 2) {
            let a = 54 + y * stride;
            let b = 54 + (h as usize - 1 - y) * stride;
            for i in 0..stride {
                canonical.swap(a + i, b + i);
            }
        }
        canonical
    };
    let normalized = PortraitBitmaps::from_raw_bmps(
        make_top_down(PortraitKind::Faces2002),
        make_top_down(PortraitKind::Relationship2003),
        make_top_down(PortraitKind::NewImage2004),
        make_top_down(PortraitKind::SpeechMed2005),
        make_top_down(PortraitKind::SpeechLarge2006),
        make_top_down(PortraitKind::WebImage2007),
    )
    .unwrap();
    for kind in PortraitKind::ALL {
        let bytes = normalized.chunk_bytes(kind);
        // Normalized header must have bfSize = 0, positive biHeight, 24-bit BI_RGB.
        assert_eq!(u32::from_le_bytes(bytes[2..6].try_into().unwrap()), 0);
        assert!(i32::from_le_bytes(bytes[22..26].try_into().unwrap()) > 0);
        assert_eq!(u16::from_le_bytes(bytes[28..30].try_into().unwrap()), 24);
    }
}

#[test]
fn language_round_trip_rejects_mismatched_code_page_and_accepts_western() {
    // 'é' round-trips in French (3) and US English (1), but would become 'й' in Russian (13).
    assert!(encode_fams("René", 1).is_ok());
    assert!(encode_fams("René", 3).is_ok());
    assert!(matches!(
        encode_fams("René", 13),
        Err(CafError::InvalidText(_))
    ));
    // Pure ASCII round-trips in Russian (13).
    assert!(encode_fams("Alice", 13).is_ok());
}

#[test]
fn export_family_fam_rejects_colliding_ctss_chunk_ids() {
    let tpl = synthetic_template_iff();
    let spec = SimSpec {
        first_name: "Collider".into(),
        bio: String::new(),
        age: Age::Adult,
        gender: Gender::Female,
        skin_tone: SkinTone::Light,
        body_appearance: "b002fafit_01".into(),
        body_texture: "b002fafitlgt_mom02".into(),
        head_appearance: "c809fa_beth".into(),
        head_texture: "c809falgt_beth3".into(),
        personality: Personality::new(5, 5, 5, 5, 5).unwrap(),
        portraits: None,
    };
    let mut rng = CrtRng::from_state(99);
    let guid = 0x7777_0001u32;
    let iff_bytes = synthesize_character_iff(&tpl, &spec, guid, 1, 1, None).unwrap();
    let mut neighbors = vec![None; 1000];
    neighbors[999] = Some(synthesize_neighbor(&spec, 1000, guid, 1, 1, &mut rng));
    let mut families = BTreeMap::new();
    families.insert(
        1,
        Family {
            version: 9,
            house: 0,
            number: 1,
            budget: 20_000,
            architecture_value: 0,
            friends: 0,
            flags: CAF_INITIAL_FAMILY_FLAGS,
            members: vec![guid],
            tail: vec![0; 16],
        },
    );
    let stored = StoredNeighborhood {
        name: "Collide".into(),
        families,
        family_surnames: BTreeMap::new(),
        neighbors,
        inventories: Vec::new(),
        data: [0; 16],
        options: None,
        type_attributes: None,
        zoning: BTreeMap::new(),
        lot_rows: Vec::new(),
        made_characters: sims_sim::characters::Characters::default(),
        deleted_characters: BTreeSet::new(),
        deletion_epoch: 0,
        deleted_at_epoch: BTreeMap::new(),
        instance_id: 1,
        revision: 0,
    };
    let chars = BTreeMap::from([("User00001.iff".to_owned(), iff_bytes)]);
    assert!(matches!(
        export_family_fam(&stored, &chars, 1, "Collide", 1, true),
        Err(CafError::TemplateInvalid(_))
    ));
}

#[test]
fn parse_finv_rejects_duplicate_owner_rows() {
    let mut raw = Vec::new();
    raw.extend_from_slice(&0u32.to_le_bytes());
    raw.extend_from_slice(&STREAM_VERSION_COMPLETE_COLLECTION.to_le_bytes());
    raw.extend_from_slice(b"VNIF");
    raw.extend_from_slice(&2u32.to_le_bytes());
    for item_guid in [0x1111_1111u32, 0x2222_2222u32] {
        raw.extend_from_slice(&1i32.to_le_bytes());
        raw.extend_from_slice(&5i16.to_le_bytes()); // duplicate neighbor 5
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&1i32.to_le_bytes());
        raw.extend_from_slice(&item_guid.to_le_bytes());
        raw.extend_from_slice(&1u16.to_le_bytes());
    }
    assert!(matches!(
        parse_finv(&raw),
        Err(CafError::TemplateInvalid(_))
    ));
}

#[test]
fn export_family_fam_prefers_loose_iff_over_shadowed_far_member() {
    let tpl = synthetic_template_iff();
    let make_spec = |name: &str| SimSpec {
        first_name: name.into(),
        bio: String::new(),
        age: Age::Adult,
        gender: Gender::Female,
        skin_tone: SkinTone::Light,
        body_appearance: "b002fafit_01".into(),
        body_texture: "b002fafitlgt_mom02".into(),
        head_appearance: "c809fa_beth".into(),
        head_texture: "c809falgt_beth3".into(),
        personality: Personality::new(5, 5, 5, 5, 5).unwrap(),
        portraits: None,
    };
    let guid = 0x7777_0042u32;
    let stale_iff =
        synthesize_character_iff(&tpl, &make_spec("StaleFar"), guid, 1, 1, None).unwrap();
    let loose_iff =
        synthesize_character_iff(&tpl, &make_spec("FreshLoose"), guid, 1, 1, None).unwrap();

    // Put `stale_iff` inside `zzz_archive.far` (sorts lexicographically AFTER `User00001.iff`).
    let member_name = b"User00001.iff";
    let payload_offset = 16u32;
    let manifest_off = payload_offset + stale_iff.len() as u32;
    let mut far = Vec::new();
    far.extend_from_slice(b"FAR!byAZ");
    far.extend_from_slice(&1u32.to_le_bytes());
    far.extend_from_slice(&manifest_off.to_le_bytes());
    far.extend_from_slice(&stale_iff);
    far.extend_from_slice(&1u32.to_le_bytes());
    far.extend_from_slice(&(stale_iff.len() as u32).to_le_bytes());
    far.extend_from_slice(&(stale_iff.len() as u32).to_le_bytes());
    far.extend_from_slice(&payload_offset.to_le_bytes());
    far.extend_from_slice(&(member_name.len() as u32).to_le_bytes());
    far.extend_from_slice(member_name);

    let mut rng = CrtRng::from_state(7);
    let neighbor = synthesize_neighbor(&make_spec("FreshLoose"), 1, guid, 1, 1, &mut rng);
    let stored = StoredNeighborhood {
        name: "Precedence".into(),
        family_surnames: BTreeMap::new(),
        families: BTreeMap::from([(
            1,
            Family {
                version: 9,
                house: 0,
                number: 1,
                budget: 20_000,
                architecture_value: 0,
                friends: 0,
                flags: CAF_INITIAL_FAMILY_FLAGS,
                members: vec![guid],
                tail: vec![0; 16],
            },
        )]),
        neighbors: vec![Some(neighbor)],
        inventories: Vec::new(),
        data: [0; 16],
        options: None,
        type_attributes: None,
        zoning: BTreeMap::new(),
        lot_rows: Vec::new(),
        made_characters: sims_sim::characters::Characters::default(),
        deleted_characters: BTreeSet::new(),
        deletion_epoch: 0,
        deleted_at_epoch: BTreeMap::new(),
        instance_id: 1,
        revision: 0,
    };
    let chars = BTreeMap::from([
        ("User00001.iff".to_owned(), loose_iff),
        ("zzz_archive.far".to_owned(), far),
    ]);
    let fam_bytes = export_family_fam(&stored, &chars, 1, "Precedence", 1, false).unwrap();
    let parsed = FamilyFile::parse(&fam_bytes).unwrap();
    let ctss =
        StringTable::parse(parsed.members.get(&1).unwrap().ctss.as_deref().unwrap()).unwrap();
    assert_eq!(ctss.get(0, 1), Some("FreshLoose"));
}

#[test]
fn paused_caf_commit_returns_mismatch_and_preserves_replacement_byte_for_byte() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;

    static NEXT_PAUSE_DB: AtomicU64 = AtomicU64::new(0);
    let db_path = std::env::temp_dir().join(format!(
        "sims-vm-caf-paused-{}-{}.redb",
        std::process::id(),
        NEXT_PAUSE_DB.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_file(&db_path);
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _cleanup = Cleanup(db_path.clone());

    let store = NeighborhoodStore::open(&db_path).unwrap();
    let make_nh = |marker: i16| StoredNeighborhood {
        name: "PauseNH".into(),
        family_surnames: BTreeMap::new(),
        families: BTreeMap::from([(
            0,
            Family {
                version: 9,
                house: 0,
                number: -1,
                budget: 0,
                architecture_value: 0,
                friends: 0,
                flags: 0,
                members: Vec::new(),
                tail: vec![0; 16],
            },
        )]),
        neighbors: Vec::new(),
        inventories: Vec::new(),
        data: [marker; 16],
        options: None,
        type_attributes: None,
        zoning: BTreeMap::from([(4, 1)]),
        lot_rows: vec![4],
        made_characters: sims_sim::characters::Characters::default(),
        deleted_characters: BTreeSet::new(),
        deletion_epoch: 0,
        deleted_at_epoch: BTreeMap::new(),
        instance_id: 1,
        revision: 0,
    };
    store.save_neighborhood("PauseNH", &make_nh(1)).unwrap();

    let ctx = CafContext::synthetic(
        synthetic_template_iff(),
        BTreeSet::from([TEMPLATE_PERSON_GUID]),
        DEFAULT_STARTING_FUNDS,
    );
    let spec = FamilySpec::new(
        "Stale",
        "",
        vec![SimSpec {
            first_name: "Alice".into(),
            bio: String::new(),
            age: Age::Adult,
            gender: Gender::Female,
            skin_tone: SkinTone::Light,
            body_appearance: "b002fafit_01".into(),
            body_texture: "b002fafitlgt_mom02".into(),
            head_appearance: "c809fa_beth".into(),
            head_texture: "c809falgt_beth3".into(),
            personality: Personality::new(5, 5, 5, 5, 5).unwrap(),
            portraits: None,
        }],
    );

    // Case 1: Pause CAF right after snapshot capture, replace the
    // neighborhood (simulating concurrent `import_directory`), resume CAF,
    // and assert deterministic `NeighborhoodMismatch` + byte-for-byte
    // preservation of the replacement neighborhood and zero leaked files.
    let ctx_ref = &ctx;
    let store_ref = &store;
    let spec_ref = &spec;
    let mut replacement_encoded = Vec::new();
    let mut replacement_chars = BTreeMap::new();
    let err = std::thread::scope(|scope| {
        let (snap_tx, snap_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let h = scope.spawn(move || {
            let mut rng = CrtRng::from_state(0x1122_3344);
            commit_family_with_context_hook(
                ctx_ref,
                store_ref,
                "PauseNH",
                spec_ref,
                &mut rng,
                || {
                    let _ = snap_tx.send(());
                    let _ = resume_rx.recv();
                },
            )
        });
        snap_rx.recv().unwrap();
        assert!(store.delete_neighborhood("PauseNH").unwrap());
        store.save_neighborhood("PauseNH", &make_nh(77)).unwrap();
        store
            .save_character_file("PauseNH", "User00099.iff", b"replacement-char")
            .unwrap();
        replacement_encoded = store
            .load_neighborhood("PauseNH")
            .unwrap()
            .unwrap()
            .encode();
        replacement_chars = store.load_character_files("PauseNH").unwrap();
        resume_tx.send(()).unwrap();
        h.join().unwrap().unwrap_err()
    });
    assert!(
        matches!(err, CafError::NeighborhoodMismatch { .. }),
        "expected NeighborhoodMismatch, got {err}"
    );
    assert_eq!(
        store
            .load_neighborhood("PauseNH")
            .unwrap()
            .unwrap()
            .encode(),
        replacement_encoded
    );
    assert_eq!(
        store.load_character_files("PauseNH").unwrap(),
        replacement_chars
    );

    // Case 2: Pause CAF right after snapshot capture, bump same-instance
    // revision via `save_neighborhood_checked`, resume CAF, and assert
    // deterministic `StaleNeighborhood` + byte-for-byte preservation.
    let mut bumped_encoded = Vec::new();
    let err2 = std::thread::scope(|scope| {
        let (snap_tx2, snap_rx2) = mpsc::channel();
        let (resume_tx2, resume_rx2) = mpsc::channel();
        let h = scope.spawn(move || {
            let mut rng = CrtRng::from_state(0x5566_7788);
            commit_family_with_context_hook(
                ctx_ref,
                store_ref,
                "PauseNH",
                spec_ref,
                &mut rng,
                || {
                    let _ = snap_tx2.send(());
                    let _ = resume_rx2.recv();
                },
            )
        });
        snap_rx2.recv().unwrap();
        let mut cur = store.load_neighborhood("PauseNH").unwrap().unwrap();
        cur.data[1] = 88;
        store
            .save_neighborhood_checked("PauseNH", cur.instance_id, cur.revision, &cur)
            .unwrap()
            .unwrap();
        bumped_encoded = store
            .load_neighborhood("PauseNH")
            .unwrap()
            .unwrap()
            .encode();
        resume_tx2.send(()).unwrap();
        h.join().unwrap().unwrap_err()
    });
    assert!(
        matches!(err2, CafError::StaleNeighborhood { .. }),
        "expected StaleNeighborhood, got {err2}"
    );
    assert_eq!(
        store
            .load_neighborhood("PauseNH")
            .unwrap()
            .unwrap()
            .encode(),
        bumped_encoded
    );
    assert_eq!(
        store.load_character_files("PauseNH").unwrap(),
        replacement_chars
    );
}
