//! Fame progression, friend star power and the dialog career and fame helpers.

use super::*;

#[test]
fn fame_progression_and_friend_star_power_follow_disassembly() {
    let mut panel: Vec<String> = vec!["Fame".into()];
    panel.extend((0..11).map(|i| format!("Rank{i}")));
    panel.push("%s (Need %d)".into());
    let friend_needed: Vec<String> = ["0", "0", "0", "0", "2", "4", "7", "11", "14", "18", "0"]
        .into_iter()
        .map(String::from)
        .collect();
    let score_needed: Vec<String> = [
        "2", "9", "21", "35", "52", "78", "156", "300", "550", "900", "0",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let skills_needed: Vec<String> = [
        "0,0,0,0,0,0",
        "0,0,1,0,0,1",
        "0,0,2,1,0,2",
        "0,0,3,2,0,3",
        "0,0,4,3,0,4",
        "0,0,6,4,0,4",
        "0,0,6,5,0,6",
        "0,0,7,6,0,7",
        "0,0,8,7,0,8",
        "0,0,10,8,0,9",
        "0,0,0,0,0,0",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let fame = Fame::from_tables(&panel, &friend_needed, &score_needed, &skills_needed);
    assert_eq!(fame.level_title(0), "Rank0");
    assert_eq!(fame.level_title(10), "Rank10");
    // Out of range falls back to initial level 1 title (0x52c014 / 0x52d402).
    assert_eq!(fame.level_title(11), "Rank1");
    assert_eq!(fame.level_title(-1), "Rank1");
    // Skill needs (`0x405190`): compares person skill < req * 100.
    assert_eq!(
        fame.skill_needs(2, &[0, 0, 200, 99, 0, 150]),
        [0, 0, 0, 1, 0, 2]
    );
    // Friend star power formatting (`0x40529c`, `0x404dde`, `0x52d1af`).
    assert_eq!(fame.format_friend_star_power(0, 0), "0.0");
    assert_eq!(fame.format_friend_star_power(4, 3), "1.5 (Need 2)");
    assert_eq!(fame.format_friend_star_power(4, 4), "2.0");
    assert_eq!(fame.format_friend_star_power(4, 5), "2.5");
    assert_eq!(fame.format_friend_star_power(0, -1), "-1.0 (Need 0)");

    // `friend_star_power` (`0x427237`): sums word 81 of mutual-friend
    // neighborhood characters in a different non-zero family.
    let mut world = World::empty();
    let make_neighbor = |id: i16, guid: u32, family: i16, fame_lvl: i16, rows: &[(i32, i32)]| {
        let mut n = record(id, guid, rows);
        n.data[sims_sim::neighbors::FAMILY] = family;
        n.data[FAME] = fame_lvl;
        n
    };
    world.neighbors.slots = vec![
        Some(make_neighbor(
            1,
            0x100,
            1,
            2,
            &[(2, 80), (3, 80), (4, 80), (5, 80), (6, 80)],
        )),
        Some(make_neighbor(2, 0x200, 2, 5, &[(1, 60)])),
        Some(make_neighbor(3, 0x300, 1, 7, &[(1, 60)])), // same family
        Some(make_neighbor(4, 0x400, 0, 9, &[(1, 60)])), // family 0
        Some(make_neighbor(5, 0x500, 3, 6, &[(1, 20)])), // one-way (< 50)
        Some(make_neighbor(6, 0x600, 4, 8, &[(1, 80)])), // non-character
    ];
    let known = Acquaintances {
        friendship: 50,
        characters: [0x100, 0x200, 0x300, 0x400, 0x500].into_iter().collect(),
        superstar: true,
        portraits: Vec::new(),
    };
    // Only `star_friend` (5 half-stars) qualifies.
    assert_eq!(friend_star_power(&world, 0x100, &known), 5);

    // 0x427272..0x4272aa reads family and fame directly from each
    // neighborhood record, NOT live person data, and handles duplicate GUIDs
    // independently per record; 0x423f30 also counts runtime-created
    // characters in `world.characters.made`.
    let make_person_obj = |id: u16, guid: u32, family: i16, fame_lvl: i16| {
        use sims_formats::saved_objects::{Interaction, Person};
        let idle = Interaction {
            join: 0,
            uid: 0,
            caller: 0,
            target: 0,
            icon: 0,
            table_index: -1,
            args: [0; 4],
            priority: 0,
            action: 0,
            attenuation: 0.0,
            flags: 0,
        };
        let mut data = vec![0; sims_sim::neighbors::PERSON_WORDS];
        data[sims_sim::neighbors::FAMILY] = family;
        data[FAME] = fame_lvl;
        sims_sim::Object {
            id,
            guid,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data: vec![0; 128],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: Some(Box::new(Person {
                animation_events: 0,
                engaged: 0,
                appearance: Default::default(),
                accessories: Vec::new(),
                animations: Default::default(),
                routing_state: 0,
                floats: [0.0; 9],
                previous_motives: [0.0; 16],
                motives: [0.0; 16],
                data,
                routing_frames: 0,
                active: idle.clone(),
                last: idle,
                queue: Vec::new(),
                object_uses: Vec::new(),
                motive_deltas: Vec::new(),
            })),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    };
    world.objects.insert(10, make_person_obj(10, 0x100, 99, 99));
    world.people.push(10);
    world.objects.insert(11, make_person_obj(11, 0x200, 2, 99));
    world.people.push(11);
    // Add a second record with the same GUID `0x200` but its own fame (3),
    // and a runtime-created character `0x700` present only in `world.characters.made` (4).
    world.neighbors.slots[0]
        .as_mut()
        .unwrap()
        .relationships
        .push(sims_sim::neighbors::Row {
            target: 7,
            values: vec![80],
        });
    world.neighbors.slots[0]
        .as_mut()
        .unwrap()
        .relationships
        .push(sims_sim::neighbors::Row {
            target: 8,
            values: vec![80],
        });
    world
        .neighbors
        .slots
        .push(Some(make_neighbor(7, 0x200, 3, 3, &[(1, 70)])));
    world
        .neighbors
        .slots
        .push(Some(make_neighbor(8, 0x700, 4, 4, &[(1, 70)])));
    world.characters.made.insert(
        0x700,
        sims_sim::characters::Character {
            template: 0x100,
            file: 99,
            strings: Default::default(),
        },
    );
    // 5 (record 2) + 3 (duplicate-GUID record 7) + 4 (runtime record 8) = 12.
    assert_eq!(friend_star_power(&world, 0x100, &known), 12);
}
#[test]
fn dialog_career_and_fame_helpers_match_191_rules() {
    let mut lvl0 = Level {
        values: [0; 21],
        strings: ["", "", "", "", ""].map(str::to_owned),
    };
    lvl0.strings[0] = "Fallback Title".into();
    let mut careers = Careers::default();
    careers.insert(1, vec![lvl0.clone()]);
    careers.insert_offers(1, ["Offer Male".into(), "Offer Female".into()]);
    careers.insert_titles(1, vec![["Lead M".into(), "Lead F".into()]]);
    careers.insert_descriptions(1, vec![String::new()]);
    // Career 2 has only a male offer and no STR# titles (uses CARR strings[0]).
    careers.insert(2, vec![lvl0]);
    careers.insert_offers(2, ["Solo Offer".into(), String::new()]);

    // `$JobOffer` (`0x4035d0`, `0x44cab9`): female selects entry 2 if non-empty
    // else entry 1; valid career/level with empty offer returns `Some("")`;
    // invalid level returns None.
    assert_eq!(careers.dialog_offer(1, 0, false), Some("Offer Male"));
    assert_eq!(careers.dialog_offer(1, 0, true), Some("Offer Female"));
    assert_eq!(careers.dialog_offer(1, 1, false), None);
    assert_eq!(careers.dialog_offer(2, 0, true), Some("Solo Offer"));
    let mut empty_offer_careers = careers.clone();
    empty_offer_careers.insert_offers(1, [String::new(), String::new()]);
    assert_eq!(empty_offer_careers.dialog_offer(1, 0, true), Some(""));
    assert_eq!(empty_offer_careers.dialog_offer(1, 1, true), None);
    // `$JobDesc`: empty description returns `Some("")`, not `None`.
    assert_eq!(careers.dialog_description(1, 0), Some(""));
    assert_eq!(careers.dialog_description(2, 0), Some(""));
    assert_eq!(careers.dialog_description(1, 1), None);
    // `$Job`: falls back to CARR `strings[0]` when no STR# title table exists.
    assert_eq!(careers.dialog_title(1, 0, true), Some("Lead F"));
    assert_eq!(careers.dialog_title(2, 0, true), Some("Fallback Title"));
    assert_eq!(careers.dialog_title(2, 1, false), None);

    // `Fame::dialog_title` (`0x405241`): `0..=10` only, empty outside range.
    let panel: Vec<String> = std::iter::once("Panel".to_owned())
        .chain((0..=10).map(|i| format!("Tier {i}")))
        .collect();
    let fame = Fame::from_tables(&panel, &[], &[], &[]);
    assert_eq!(fame.dialog_title(0), "Tier 0");
    assert_eq!(fame.dialog_title(10), "Tier 10");
    assert_eq!(fame.dialog_title(-1), "");
    assert_eq!(fame.dialog_title(11), "");
    // Panel button helper still falls back to level 1 (`0x52c014`).
    assert_eq!(fame.level_title(-1), "Tier 1");
    assert_eq!(fame.level_title(11), "Tier 1");

    // 127-byte career title truncation (`0x40413b`, `0x46f748`).
    let long_raw = vec![b'A'; 140];
    let long_entry = sims_formats::strings::TextEntry {
        language: sims_content::ui_graphics::US_ENGLISH,
        text: "A".repeat(140),
        comment: String::new(),
        raw_text: long_raw,
        raw_comment: Vec::new(),
    };
    assert_eq!(
        decode_bounded_entry(&long_entry, CAREER_TITLE_MAX_BYTES).len(),
        127
    );

    // `Faces::load` matches `CatalogText::read` for both `CATS`+`CTSS` and
    // multi-run US-English `CTSS` (`0x457d3b`, `0x4061e3`, `0x46ffcc`).
    let str_table = |entries: &[(u8, &str)]| {
        let mut out = Vec::new();
        out.extend_from_slice(&(-3i16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for &(lang, text) in entries {
            out.push(lang);
            out.extend_from_slice(text.as_bytes());
            out.push(0);
            out.push(0);
        }
        out
    };
    let objd = |guid: u32, ctss: u16| {
        let mut d = vec![0u8; 0x60];
        d[0x12..0x14].copy_from_slice(&PERSON_KIND.to_le_bytes());
        d[0x1e..0x22].copy_from_slice(&guid.to_le_bytes());
        d[0x52..0x54].copy_from_slice(&ctss.to_le_bytes());
        d
    };
    let mk_chunk = |tag: [u8; 4], id: u16, data: Vec<u8>| sims_formats::iff::ChunkData {
        tag,
        id,
        flags: 0x10,
        label: String::new(),
        data,
    };
    const G_CATS: u32 = 0x1200_0001;
    const G_MULTI: u32 = 0x1200_0002;
    let cats_iff = sims_formats::iff::write(&[
        mk_chunk(*b"OBJD", 1, objd(G_CATS, 200)),
        mk_chunk(*b"CATS", 200, b"Cats Bio\0Cats Name\0".to_vec()),
        mk_chunk(
            *b"CTSS",
            200,
            str_table(&[(1, "Ignored Ctss"), (1, "Ignored Bio")]),
        ),
    ])
    .unwrap();
    let multi_iff = sims_formats::iff::write(&[
        mk_chunk(*b"OBJD", 2, objd(G_MULTI, 201)),
        mk_chunk(
            *b"CTSS",
            201,
            str_table(&[
                (1, "Older Name"),
                (1, "Older Bio"),
                (2, "Other Lang"),
                (1, "Latest Run Name"),
                (1, "Latest Run Bio"),
            ]),
        ),
    ])
    .unwrap();
    let mut files = BTreeMap::new();
    files.insert("a_cats.iff".into(), cats_iff);
    files.insert("b_multi.iff".into(), multi_iff);
    let mut index = Index {
        root: std::path::PathBuf::new(),
        mounts: Vec::new(),
        resources: Vec::new(),
        diagnostics: Vec::new(),
    };
    index.add_character_files(&files).unwrap();
    let mut objects = Vec::new();
    let mut by_guid = BTreeMap::new();
    for (res_idx, res) in index.resources.iter().enumerate() {
        let iff = Iff::parse(res.read().unwrap()).unwrap();
        for c in &iff.chunks {
            if &c.tag == b"OBJD" {
                let d = iff.data(c);
                let guid = u32::from_le_bytes([d[0x1e], d[0x1f], d[0x20], d[0x21]]);
                let slot = objects.len();
                objects.push(sims_content::Object {
                    guid,
                    resource: res_idx,
                    chunk: c.id,
                    kind: PERSON_KIND,
                    master: 0,
                });
                by_guid.insert(guid, slot);
            }
        }
    }
    let catalog = Catalog {
        global: 0,
        objects,
        by_guid,
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    let faces = Faces::load(&index, &catalog, &[G_CATS, G_MULTI]).unwrap();
    assert_eq!(faces.name(G_CATS), Some("Cats Name"));
    assert_eq!(faces.bio(G_CATS), Some("Cats Bio"));
    assert_eq!(faces.name(G_MULTI), Some("Latest Run Name"));
    assert_eq!(faces.bio(G_MULTI), Some("Latest Run Bio"));
}
