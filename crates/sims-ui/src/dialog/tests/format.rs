//! The text formatter's tokens, passes and portraits.

use super::*;

#[test]
fn token_parsers_and_formatters_handle_edge_cases() {
    assert_eq!(parse_token_numbers(b"$Local:3:12x", 6), (3, 12, 11));
    assert_eq!(parse_token_numbers(b"$Local:0!", 6), (0, -1, 8));
    assert_eq!(parse_token_numbers(b"$Local ", 6), (-1, -1, 6));
    assert_eq!(format_hour(0), "12:00 am");
    assert_eq!(format_hour(9), " 9:00 am");
    assert_eq!(format_hour(12), "12:00 pm");
    assert_eq!(format_hour(13), " 1:00 pm");
    assert_eq!(format_hour(23), "11:00 pm");
    // Replacement containing the token itself must not loop.
    assert_eq!(
        replace_token_safe("Hi $Me and $Me!", "$Me", "$Me$"),
        "Hi $Me$ and $Me$!"
    );
}

/// Builds a clean-room synthetic `STR#` / `CTSS` version -3 chunk from `(language, text)` pairs.
fn synthetic_str_table(entries: &[(u8, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(-3i16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for &(lang, text) in entries {
        out.push(lang);
        out.extend_from_slice(text.as_bytes());
        out.push(0);
        out.push(0); // empty comment
    }
    out
}

/// Builds a minimal synthetic `OBJD` payload with `guid`, `kind`, and `ctss_id`.
fn synthetic_objd(guid: u32, kind: u16, ctss_id: u16) -> Vec<u8> {
    let mut data = vec![0u8; 0x60];
    data[0x12..0x14].copy_from_slice(&kind.to_le_bytes());
    data[0x1e..0x22].copy_from_slice(&guid.to_le_bytes());
    data[0x52..0x54].copy_from_slice(&ctss_id.to_le_bytes());
    data
}

/// Builds an in-memory `Index` + `Catalog` from `(filename, iff_bytes)` pairs
/// without touching the filesystem.
fn synthetic_catalog(files: &[(&str, Vec<u8>)]) -> (Index, Catalog) {
    let mut map = std::collections::BTreeMap::new();
    for (name, bytes) in files {
        map.insert((*name).to_owned(), bytes.clone());
    }
    let mut index = Index {
        root: std::path::PathBuf::new(),
        mounts: Vec::new(),
        resources: Vec::new(),
        diagnostics: Vec::new(),
    };
    index.add_character_files(&map).expect("inline index");
    let mut objects = Vec::new();
    let mut by_guid = std::collections::BTreeMap::new();
    for (res_idx, res) in index.resources.iter().enumerate() {
        let iff = Iff::parse(res.read().expect("read inline")).expect("parse inline iff");
        for chunk in &iff.chunks {
            if &chunk.tag == b"OBJD" {
                let data = iff.data(chunk);
                let kind = u16::from_le_bytes([data[0x12], data[0x13]]);
                let guid = u32::from_le_bytes([data[0x1e], data[0x1f], data[0x20], data[0x21]]);
                let slot = objects.len();
                objects.push(sims_content::Object {
                    guid,
                    resource: res_idx,
                    chunk: chunk.id,
                    kind,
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
        semi_globals: std::collections::BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    (index, catalog)
}

#[allow(clippy::too_many_arguments)]
fn synthetic_person_obj(
    id: u16,
    guid: u32,
    neighbor_id: i16,
    career: i16,
    level: i16,
    female: bool,
    stack_object: i16,
    locals: Vec<i16>,
    code_owner_type: i16,
) -> sims_sim::Object {
    let mut obj = crate::house::tests::object(id, guid, 0, 0);
    let mut data = vec![0i16; 88];
    data[31] = neighbor_id;
    data[56] = career;
    data[57] = level;
    data[65] = i16::from(female);
    let idle = sims_formats::saved_objects::Interaction {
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
    obj.person = Some(Box::new(sims_formats::saved_objects::Person {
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
    }));
    obj.stack.push(sims_formats::saved_objects::Frame {
        stack_object,
        tree: 4096,
        node: 0,
        parameters: Default::default(),
        locals: locals.into(),
        primitive_state: 0,
        code_owner_type,
    });
    obj
}

#[test]
fn format_dialog_text_matches_191_all_passes_order_empty_strings_and_portraits() {
    const GUID_CALLER: u32 = 0x1100_0001;
    const GUID_PROP: u32 = 0x1100_0002;
    const GUID_TOKEN: u32 = 0x1100_0003;
    const GUID_LEGACY_CATS: u32 = 0x1100_0004;
    const GUID_EMPTY_DESC: u32 = 0x1100_0005;
    const GUID_NEIGHBOR_A: u32 = 0x1100_0006;
    const GUID_NEIGHBOR_B: u32 = 0x1100_0007;
    const GUID_UNLISTED: u32 = 0x1100_0008;
    const GUID_MADE: u32 = 0x1100_0099;

    let make_iff = |chunks: &[sims_formats::iff::ChunkData]| {
        sims_formats::iff::write(chunks).expect("write iff")
    };
    let chunk = |tag: [u8; 4], id: u16, label: &str, data: Vec<u8>| sims_formats::iff::ChunkData {
        tag,
        id,
        flags: 0x10,
        label: label.to_owned(),
        data,
    };

    // Caller person file also serves as code owner with a multi-run STR# 301
    // (testing 1.91 loader order: second US English run inserts at the front!).
    let caller_iff = make_iff(&[
        chunk(
            *b"OBJD",
            100,
            "caller_obj",
            synthetic_objd(GUID_CALLER, 2, 200),
        ),
        chunk(
            *b"CTSS",
            200,
            "",
            synthetic_str_table(&[(1, "River"), (1, "Traveler bio")]),
        ),
        chunk(
            *b"STR#",
            STRINGS,
            "",
            synthetic_str_table(&[
                (1, "OLD_1"),
                (2, "NON_US"),
                (1, "Btn:$TokenNameLocal:0"),
                (1, "Title:$CatalogLocal:1|$FameTitleLocal:2|$Grade:3"),
                (1, "Body:$Object/$NeighborLocal:4/$JobOffer/$JobDesc/$Job"),
                (1, "gz 17"),
            ]),
        ),
    ]);
    // Prop object with CTSS name + description.
    let prop_iff = make_iff(&[
        chunk(*b"OBJD", 101, "prop_obj", synthetic_objd(GUID_PROP, 4, 201)),
        chunk(
            *b"CTSS",
            201,
            "",
            synthetic_str_table(&[(1, "Stone Lantern"), (1, "Warm glow on dusk paths.")]),
        ),
    ]);
    // Inventory token object.
    let token_iff = make_iff(&[
        chunk(
            *b"OBJD",
            102,
            "token_obj",
            synthetic_objd(GUID_TOKEN, 4, 202),
        ),
        chunk(
            *b"CTSS",
            202,
            "",
            synthetic_str_table(&[(1, "Pocket Compass"), (1, "Points north.")]),
        ),
    ]);
    // Legacy CATS object: first C-string is description, second is name (`0x40631f..0x406352`).
    let legacy_iff = make_iff(&[
        chunk(
            *b"OBJD",
            103,
            "legacy_obj",
            synthetic_objd(GUID_LEGACY_CATS, 4, 203),
        ),
        chunk(
            *b"CATS",
            203,
            "",
            b"Legacy description.\0Legacy Name\0".to_vec(),
        ),
    ]);
    // Object with name and empty description (writes `""` for `$CatalogLocal`).
    let empty_desc_iff = make_iff(&[
        chunk(
            *b"OBJD",
            104,
            "empty_desc_obj",
            synthetic_objd(GUID_EMPTY_DESC, 4, 204),
        ),
        chunk(
            *b"CTSS",
            204,
            "",
            synthetic_str_table(&[(1, "Plain Crate"), (1, "")]),
        ),
    ]);
    // Two listed neighbors (OBJD kind 2) and one non-person object (kind 4).
    let neighbor_a_iff = make_iff(&[
        chunk(
            *b"OBJD",
            105,
            "nb_a",
            synthetic_objd(GUID_NEIGHBOR_A, 2, 205),
        ),
        chunk(*b"CTSS", 205, "", synthetic_str_table(&[(1, "Sage")])),
    ]);
    let neighbor_b_iff = make_iff(&[
        chunk(
            *b"OBJD",
            106,
            "nb_b",
            synthetic_objd(GUID_NEIGHBOR_B, 2, 206),
        ),
        chunk(*b"CTSS", 206, "", synthetic_str_table(&[(1, "Pine")])),
    ]);
    let unlisted_iff = make_iff(&[
        chunk(
            *b"OBJD",
            107,
            "unlisted",
            synthetic_objd(GUID_UNLISTED, 4, 207),
        ),
        chunk(*b"CTSS", 207, "", synthetic_str_table(&[(1, "Statue")])),
    ]);

    let (index, catalog) = synthetic_catalog(&[
        ("caller.iff", caller_iff),
        ("prop.iff", prop_iff),
        ("token.iff", token_iff),
        ("legacy.iff", legacy_iff),
        ("empty_desc.iff", empty_desc_iff),
        ("nb_a.iff", neighbor_a_iff),
        ("nb_b.iff", neighbor_b_iff),
        ("unlisted.iff", unlisted_iff),
    ]);

    let mut world = World::empty();
    world.types.insert(1, GUID_CALLER);
    // Objects: 10 = caller (female, career 1 level 0), 20 = prop (attrs=[30, 77]),
    // 30 = legacy CATS, 40 = empty desc, 50 = runtime-made character.
    let mut prop = crate::house::tests::object(20, GUID_PROP, 0, 0);
    prop.attributes = vec![30, 77];
    world.objects.insert(20, prop);
    world
        .objects
        .insert(30, crate::house::tests::object(30, GUID_LEGACY_CATS, 0, 0));
    world
        .objects
        .insert(40, crate::house::tests::object(40, GUID_EMPTY_DESC, 0, 0));
    world
        .objects
        .insert(50, crate::house::tests::object(50, GUID_MADE, 0, 0));
    world.characters.made.insert(
        GUID_MADE,
        sims_sim::characters::Character {
            template: GUID_CALLER,
            file: 1,
            strings: Default::default(),
        },
    );

    // Neighbors: slot 1 = caller (id 1), slot 2 = Sage (id 2, fam 7),
    // slot 3 = Pine (id 3, fam 8), slot 4 = unlisted non-person (id 4).
    let make_nb = |id: i16, guid: u32, fam: i16| {
        let mut data = vec![0i16; 88];
        data[61] = fam;
        sims_sim::neighbors::Neighbor {
            id,
            guid,
            revision: 0,
            friends: 0,
            stale: false,
            data,
            relationships: Vec::new(),
        }
    };
    world.neighbors.slots = vec![
        Some(make_nb(1, GUID_CALLER, 7)),
        Some(make_nb(2, GUID_NEIGHBOR_A, 7)),
        Some(make_nb(3, GUID_NEIGHBOR_B, 8)),
        Some(make_nb(4, GUID_UNLISTED, 7)),
    ];
    // Caller's inventory (neighbor 1): item 0 = Pocket Compass.
    world
        .neighbors
        .inventories
        .push(sims_sim::neighbors::Inventory {
            neighbor: 1,
            items: vec![sims_sim::neighbors::Item {
                kind: 0,
                guid: GUID_TOKEN,
                count: 1,
            }],
        });

    // Locals:
    // [0] = 0 (inventory slot 0 -> Pocket Compass)
    // [1] = 20 (prop -> "Warm glow on dusk paths.")
    // [2] = 1 (fame rank 1 -> "Tier 1")
    // [3] = 7 (family id 7 -> assets 4200; also grade index 3 -> out of table -> "")
    // [4] = 2 (neighbor 2 -> Sage)
    // [5] = 4 (unlisted neighbor 4 -> breaks $NeighborLocal!)
    // [6] = 3 (neighbor 3 -> Pine)
    // [7] = 30 (legacy CATS object)
    // [8] = 40 (empty desc object)
    // [9] = 99 (out-of-range fame rank -> "")
    // [10] = 50 (made character object)
    // [11] = 2 (career 2)
    // [12] = 0 (level 0)
    // [13] = 0 (career 0 for stored-level test)
    let locals = vec![0, 20, 1, 7, 2, 4, 3, 30, 40, 99, 50, 2, 0, 0];
    let caller = synthetic_person_obj(10, GUID_CALLER, 1, 1, 0, true, 20, locals, 1);
    world.objects.insert(10, caller);

    let mut careers = Careers::default();
    let make_level = |carr_title: &str| sims_formats::career::Level {
        values: [0; 21],
        strings: [
            carr_title.to_owned(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ],
    };
    careers.insert(0, vec![make_level("Zero L0"), make_level("Zero L1")]);
    careers.insert(1, vec![make_level("C1 L0"), make_level("C1 L1")]);
    careers.insert_offers(1, ["Offer M".into(), "Offer F".into()]);
    careers.insert_titles(
        1,
        vec![
            ["Lead M".into(), "Lead F".into()],
            ["Chief M".into(), "Chief F".into()],
        ],
    );
    careers.insert_descriptions(1, vec!["Sort forms.".into(), String::new()]);
    // Career 2: male-only offer, no STR# title table (falls back to CARR strings[0]).
    careers.insert(2, vec![make_level("Carr Fallback")]);
    careers.insert_offers(2, ["Male Only Offer".into(), String::new()]);
    careers.insert_grades(vec!["A+".into(), "A".into(), "B".into()]);

    let fame_panel: Vec<String> = std::iter::once("Fame".to_owned())
        .chain((0..=10).map(|i| format!("Tier {i}")))
        .collect();
    let fame = Fame::from_tables(&fame_panel, &[], &[], &[]);

    let mut families = std::collections::BTreeMap::new();
    families.insert(
        7,
        FamilyInfo {
            name: "Cedar".into(),
            assets: 4200,
        },
    );
    families.insert(
        8,
        FamilyInfo {
            name: String::new(),
            assets: 100,
        },
    );
    let mut char_names = std::collections::BTreeMap::new();
    char_names.insert(GUID_MADE, "Acorn".into());

    let ctx = DialogContext {
        character_names: Some(&char_names),
        careers: Some(&careers),
        fame: Some(&fame),
        families: Some(&families),
        ..Default::default()
    };

    // 1. `$TokenNameLocal`, `$CatalogLocal` (CTSS, CATS, empty desc), `$NameAttrib`, `$Attrib`, `$NameLocal` (including made character).
    assert_eq!(
        format_text(
            "tok=$TokenNameLocal:0 miss=$TokenNameLocal:9 cat=$CatalogLocal:1 cats=$CatalogLocal:7 empty=$CatalogLocal:8 na=$NameAttrib:0 a=$Attrib:1 nl=$NameLocal:7 made=$NameLocal:10",
            10,
            &world,
            &index,
            &catalog,
            &ctx,
        ),
        "tok=Pocket Compass miss=$TokenNameLocal:9 cat=Warm glow on dusk paths. cats=Legacy description. empty= na=Legacy Name a=77 nl=Legacy Name made=Acorn"
    );

    // 2. `$FameTitleLocal` & `$Grade`: out-of-range values write `""` (not raw token or level 1);
    //    adjacent empty `$Grade:3$Grade:0` follows 1.91 `inc` rescanning (`0x44c8b6`).
    assert_eq!(
        format_text(
            "f1=$FameTitleLocal:2 fbad=$FameTitleLocal:9 fout=$FameTitleLocal:99 g0=$Grade:0 gpast=$Grade:3 gout=$Grade:99 adj=$Grade:3$Grade:0",
            10,
            &world,
            &index,
            &catalog,
            &ctx,
        ),
        "f1=Tier 1 fbad= fout=$FameTitleLocal:99 g0=A+ gpast= gout=$Grade:99 adj=$Grade:0"
    );
    // Even with `fame: None` and `careers: None`, in-range `$FameTitleLocal` and `$Grade` replace with `""`.
    let empty_ctx = DialogContext::default();
    assert_eq!(
        format_text(
            "[$FameTitleLocal:2][$Grade:0]",
            10,
            &world,
            &index,
            &catalog,
            &empty_ctx,
        ),
        "[][]"
    );

    // 3. `$JobOffer` (female vs male fallback, never falls back to title), `$JobDesc` (empty writes `""`),
    //    `$Job` (female title, CARR strings[0] fallback, and out-of-range dual suffixes reusing `stored_level` on career 0).
    assert_eq!(
        format_text(
            "off=$JobOffer off2=$JobOffer:11:12 desc=$JobDesc job=$Job job2=$Job:11:12 reuse=$Job:99:99",
            10,
            &world,
            &index,
            &catalog,
            &ctx,
        ),
        "off=Offer F off2=Male Only Offer desc=Sort forms. job=Lead F job2=Carr Fallback reuse=Zero L0"
    );
    // Career with empty offer replaces `$JobOffer` with `""` on a valid
    // career/level (`0x4035d0`, `0x44cab9`), never leaking into `$Job`;
    // an invalid career/level leaves `$JobOffer` / `$JobDesc` intact for
    // Pass 18 (`$Job`) to match when the caller has a valid career.
    let mut no_offer_careers = careers.clone();
    no_offer_careers.insert_offers(1, [String::new(), String::new()]);
    let no_offer_ctx = DialogContext {
        careers: Some(&no_offer_careers),
        ..Default::default()
    };
    assert_eq!(
        format_text(
            "[$JobOffer]|$JobOffer:1:1|$JobDesc:1:1",
            10,
            &world,
            &index,
            &catalog,
            &no_offer_ctx
        ),
        "[]|Lead FOffer:1:1|Lead FDesc:1:1"
    );
    let mut unemployed_world = world.clone();
    unemployed_world
        .objects
        .get_mut(&10)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[56] = 0;
    assert_eq!(
        format_text(
            "$JobOffer:11:12|$JobDesc:1:1",
            10,
            &unemployed_world,
            &index,
            &catalog,
            &no_offer_ctx,
        ),
        "Male Only Offer|Zero L0Desc:1:1"
    );
    // With no career 0 and unemployed caller, invalid `$JobOffer` and `$JobDesc` stay literal.
    let mut no_zero_careers = no_offer_careers.clone();
    no_zero_careers.insert(0, Vec::new());
    let no_zero_ctx = DialogContext {
        careers: Some(&no_zero_careers),
        ..Default::default()
    };
    assert_eq!(
        format_text(
            "$JobOffer|$JobDesc:1:1",
            10,
            &unemployed_world,
            &index,
            &catalog,
            &no_zero_ctx,
        ),
        "$JobOffer|$JobDesc:1:1"
    );
    // Level 1 of career 1 has empty description: `$JobDesc` replaces it with `""`.
    let mut level1_world = world.clone();
    level1_world
        .objects
        .get_mut(&10)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[57] = 1;
    assert_eq!(
        format_text(
            "[$JobDesc][$Job]",
            10,
            &level1_world,
            &index,
            &catalog,
            &ctx
        ),
        "[][Chief F]"
    );

    // 4. `$NeighborLocal` joins catalog name + `" " + family.name` (`0x4e9c46`),
    //    does NOT write `portrait_guid`, breaks on unlisted person (`0x44c616`),
    //    and leaves later `$NeighborLocal` tokens intact (where `$Neighbor` can
    //    match if stack_object is a neighbor).
    let mut portrait = None;
    let out = format_dialog_text(
        "$NeighborLocal:4|$NeighborLocal:5|$NeighborLocal:6",
        10,
        &world,
        &index,
        &catalog,
        None,
        Some(&char_names),
        Some(&careers),
        Some(&fame),
        Some(&families),
        &mut portrait,
    );
    assert_eq!(out, "Sage Cedar|$NeighborLocal:5|$NeighborLocal:6");
    assert_eq!(
        portrait, None,
        "$NeighborLocal must NOT write portrait_guid (0x44c590)"
    );
    // Without a matching family in `families`, `$NeighborLocal` omits the surname;
    // with an empty surname in `families` (`fam 8`), `0x4e9d26` still appends `' '`.
    let no_fam_ctx = DialogContext {
        character_names: Some(&char_names),
        ..Default::default()
    };
    assert_eq!(
        format_text(
            "$NeighborLocal:4",
            10,
            &world,
            &index,
            &catalog,
            &no_fam_ctx
        ),
        "Sage"
    );
    assert_eq!(
        format_text("[$NeighborLocal:6]", 10, &world, &index, &catalog, &ctx),
        "[Pine ]"
    );

    // `$Object` writes portrait_guid, and `$Neighbor` overwrites it when stack_object is a neighbor.
    let mut nb_stack_world = world.clone();
    nb_stack_world.objects.get_mut(&10).unwrap().stack[0].stack_object = 2;
    // Also insert an object with ID 2 so BOTH `$Object` and `$Neighbor` match!
    nb_stack_world
        .objects
        .insert(2, crate::house::tests::object(2, GUID_PROP, 0, 0));
    let mut portrait = None;
    let out = format_dialog_text(
        "fam=$Family assets=$FamilyAssets:3 left=$FamilyAssets:99 obj=$Object nb=$Neighbor",
        10,
        &nb_stack_world,
        &index,
        &catalog,
        None,
        Some(&char_names),
        Some(&careers),
        Some(&fame),
        Some(&families),
        &mut portrait,
    );
    assert_eq!(
        out,
        "fam=Cedar assets=4200 left=CedarAssets:99 obj=Stone Lantern nb=Sage"
    );
    assert_eq!(
        portrait,
        Some(GUID_NEIGHBOR_A),
        "$Neighbor runs after $Object and wins portrait_guid"
    );

    // Empty family name still replaces `$Family` with `""`.
    nb_stack_world.objects.get_mut(&10).unwrap().stack[0].stack_object = 3;
    assert_eq!(
        format_text("[$Family]", 10, &nb_stack_world, &index, &catalog, &ctx),
        "[]"
    );

    // 5. Pass-order chaining (`$Me` expanding to `$Local:0` is expanded by Pass 5) + `never_ends` loop guard.
    let mut chain_names = std::collections::BTreeMap::new();
    chain_names.insert(GUID_CALLER, "Val=$Local:1".into());
    let chain_ctx = DialogContext {
        character_names: Some(&chain_names),
        ..Default::default()
    };
    assert_eq!(
        format_text("$Me", 10, &world, &index, &catalog, &chain_ctx),
        "Val=20"
    );
    let mut self_ref_names = std::collections::BTreeMap::new();
    self_ref_names.insert(GUID_CALLER, "loop_$Me".into());
    let self_ref_ctx = DialogContext {
        character_names: Some(&self_ref_names),
        ..Default::default()
    };
    assert_eq!(
        format_text("$Me!", 10, &world, &index, &catalog, &self_ref_ctx),
        "loop_$Me!"
    );

    // 6. Full `Message::read_with_context`: multi-run STR# 301 loader order,
    //    button -> title -> body formatting, and icon mode 4 (`gz 17`).
    let mut art = art();
    art.insert(
        17,
        Image {
            width: 16,
            height: 4,
            rgba: vec![200; 16 * 4 * 4],
        },
    );
    let mut msg_ctx = DialogContext {
        character_names: Some(&char_names),
        art: Some(&art),
        careers: Some(&careers),
        fame: Some(&fame),
        families: Some(&families),
        ..Default::default()
    };
    // STR# 301 loaded_order puts the second US English run first:
    // [0] = "Btn:$TokenNameLocal:0" (op3 = 1)
    // [1] = "Title:$CatalogLocal:1|$FameTitleLocal:2|$Grade:3" (op6 = 2)
    // [2] = "Body:$Object/$NeighborLocal:4/$JobOffer/$JobDesc/$Job" (op2 = 3)
    // [3] = "gz 17" (op1 = 4, icon mode 4)
    let record = Dialog {
        caller: 10,
        operands: [0, 4, 3, 1, 0, 0, 2, 4 << 1],
        status: 0,
    };
    let labels = Labels::new(vec!["OK".into()]);
    let msg = Message::read_with_context(&world, &index, &catalog, &labels, &record, &mut msg_ctx)
        .expect("read_with_context")
        .expect("dialog message");
    assert_eq!(msg.buttons, vec!["Btn:Pocket Compass"]);
    assert_eq!(msg.title, "Title:Warm glow on dusk paths.|Tier 1|");
    assert_eq!(
        msg.text,
        "Body:Stone Lantern/Sage Cedar/Offer F/Sort forms./Lead F"
    );
    assert_eq!(
        msg.icon.as_ref().map(|i| (i.width, i.height)),
        Some((4, 4)),
        "mode 4 `gz 17` crops first quarter of 16x4 strip"
    );

    // 7. Runtime-made character as frame `code_owner_type` resolves through
    //    `world.characters.definition(guid)` (`Message::read_with_context` does
    //    not drop the dialog while the VM waits on it).
    let mut made_owner_world = world.clone();
    made_owner_world.types.insert(2, GUID_MADE);
    made_owner_world.objects.get_mut(&10).unwrap().stack[0].code_owner_type = 2;
    let made_msg = Message::read_with_context(
        &made_owner_world,
        &index,
        &catalog,
        &labels,
        &record,
        &mut msg_ctx,
    )
    .expect("read_with_context for made code owner")
    .expect("modal owned by runtime-made character must still render");
    assert_eq!(made_msg.buttons, vec!["Btn:Pocket Compass"]);
    assert_eq!(
        made_msg.text,
        "Body:Stone Lantern/Sage Cedar/Offer F/Sort forms./Lead F"
    );

    // 8. Legacy `\0CST 301` fallback (`0x4702c7`, `0x470178..0x470209`) works
    //    for buttons, title, body, AND icon mode 4.
    let cst_iff = make_iff(&[
        chunk(*b"OBJD", 108, "cst_obj", synthetic_objd(0x1100_0009, 4, 0)),
        chunk(
            *b"\0CST",
            STRINGS,
            "",
            b"^OK $Local:0\0tail^^Title $Me^^Body $Object^^gz 17\0padding^".to_vec(),
        ),
    ]);
    let (cst_index, cst_catalog) = synthetic_catalog(&[
        ("cst.iff", cst_iff),
        (
            "prop.iff",
            make_iff(&[
                chunk(*b"OBJD", 101, "prop_obj", synthetic_objd(GUID_PROP, 4, 201)),
                chunk(
                    *b"CTSS",
                    201,
                    "",
                    synthetic_str_table(&[(1, "Stone Lantern"), (1, "Warm glow.")]),
                ),
            ]),
        ),
    ]);
    let mut cst_world = World::empty();
    cst_world.types.insert(1, 0x1100_0009);
    cst_world
        .objects
        .insert(20, crate::house::tests::object(20, GUID_PROP, 0, 0));
    let mut cst_caller = crate::house::tests::object(10, GUID_PROP, 0, 0);
    cst_caller.stack.push(sims_formats::saved_objects::Frame {
        stack_object: 20,
        tree: 4096,
        node: 0,
        parameters: Default::default(),
        locals: vec![42].into(),
        primitive_state: 0,
        code_owner_type: 1,
    });
    cst_world.objects.insert(10, cst_caller);
    let cst_rec = Dialog {
        caller: 10,
        operands: [0, 4, 3, 1, 0, 0, 2, 4 << 1],
        status: 0,
    };
    let mut cst_ctx = DialogContext {
        art: Some(&art),
        ..Default::default()
    };
    let cst_msg = Message::read_with_context(
        &cst_world,
        &cst_index,
        &cst_catalog,
        &labels,
        &cst_rec,
        &mut cst_ctx,
    )
    .expect("read_with_context on legacy CST")
    .expect("legacy CST dialog");
    assert_eq!(cst_msg.buttons, vec!["OK 42"]);
    assert_eq!(cst_msg.title, "Title Stone Lantern");
    assert_eq!(cst_msg.text, "Body Stone Lantern");
    assert_eq!(
        cst_msg.icon.as_ref().map(|i| (i.width, i.height)),
        Some((4, 4))
    );
}

#[test]
fn a_persons_dialog_icon_is_its_portrait_or_none_never_a_picture() {
    // 0x436399..0x436403: a person type (0x4575d2) looks itself up in the
    // interface's table (0x4e9753) and shows the top-left 45 by 45 cell
    // (0x4363e8) of the entry's portrait atlas (0x4e92a8, 0x4e7082), its
    // face read from `BMP_` 2002 alone (0x4e9260 with 0x7d2); an unlisted
    // type or a missing face leaves the icon empty, and only a type that
    // is not a person reaches the 120 by 120 picture (0x436408).
    const LISTED: u32 = 0x2200_0001;
    const FACELESS: u32 = 0x2200_0002;
    const UNLISTED: u32 = 0x2200_0003;
    const THING: u32 = 0x2200_0004;
    const SHADOWED: u32 = 0x2200_0005;
    const CALLER: u32 = 0x2200_0006;
    let bmp = |id: u16, side: u16| {
        let row = (usize::from(side) * 3).div_ceil(4) * 4;
        let size = 54 + row * usize::from(side);
        let mut data = Vec::new();
        data.extend_from_slice(b"BM");
        data.extend_from_slice(&(size as u32).to_le_bytes());
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(&54u32.to_le_bytes());
        data.extend_from_slice(&40u32.to_le_bytes());
        data.extend_from_slice(&i32::from(side).to_le_bytes());
        data.extend_from_slice(&i32::from(side).to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&24u16.to_le_bytes());
        data.extend_from_slice(&[0; 24]);
        data.resize(size, 0x40);
        sims_formats::iff::ChunkData {
            tag: *b"BMP_",
            id,
            flags: 0x10,
            label: String::new(),
            data,
        }
    };
    // A 6 by 4 24-bit strip whose thirds differ: the first is a gradient
    // (red 10 + 40x, green 20 + 50y), the others solid.
    let strip = {
        let (width, height) = (6usize, 4usize);
        let row = (width * 3).div_ceil(4) * 4;
        let size = 54 + row * height;
        let mut data = Vec::new();
        data.extend_from_slice(b"BM");
        data.extend_from_slice(&(size as u32).to_le_bytes());
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(&54u32.to_le_bytes());
        data.extend_from_slice(&40u32.to_le_bytes());
        data.extend_from_slice(&(width as i32).to_le_bytes());
        data.extend_from_slice(&(height as i32).to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&24u16.to_le_bytes());
        data.extend_from_slice(&[0; 24]);
        // Bottom-up rows of blue, green, red.
        for y in (0..height).rev() {
            for x in 0..width {
                let bgr = match x / 2 {
                    0 => [30, (20 + 50 * y) as u8, (10 + 40 * x) as u8],
                    1 => [200, 200, 200],
                    _ => [100, 100, 100],
                };
                data.extend_from_slice(&bgr);
            }
            data.resize(data.len() + row - width * 3, 0);
        }
        data
    };
    let decoded = sims_formats::bitmap::bmp(&strip).unwrap();
    assert_eq!((decoded.width, decoded.height), (6, 4));
    let objd = |guid: u32, kind: u16| sims_formats::iff::ChunkData {
        tag: *b"OBJD",
        id: 128,
        flags: 0x10,
        label: String::new(),
        data: synthetic_objd(guid, kind, 0),
    };
    let file = |chunks: &[sims_formats::iff::ChunkData]| sims_formats::iff::write(chunks).unwrap();
    let (index, catalog) = synthetic_catalog(&[
        (
            "listed.iff",
            file(&[
                objd(LISTED, 2),
                sims_formats::iff::ChunkData {
                    tag: *b"BMP_",
                    id: 2002,
                    flags: 0x10,
                    label: String::new(),
                    data: strip,
                },
            ]),
        ),
        // A person whose file has the neighbouring IDs but not 2002.
        (
            "faceless.iff",
            file(&[objd(FACELESS, 2), bmp(2001, 8), bmp(2000, 8)]),
        ),
        ("thing.iff", file(&[objd(THING, 4)])),
        // A person definition a later one of another kind shadows: the
        // table keeps its entry, but the type is no person's.
        ("shadow_a.iff", file(&[objd(SHADOWED, 4)])),
        ("shadow_b.iff", file(&[objd(SHADOWED, 2), bmp(2002, 8)])),
        (
            "caller.iff",
            file(&[
                objd(CALLER, 2),
                sims_formats::iff::ChunkData {
                    tag: *b"STR#",
                    id: STRINGS,
                    flags: 0x10,
                    label: String::new(),
                    data: synthetic_str_table(&[(1, "Hello")]),
                },
            ]),
        ),
    ]);
    assert_eq!(catalog.object(SHADOWED).map(|o| o.kind), Some(4));
    // The portrait template: four 45 by 45 cells, cell `k` filled with
    // `[10 * k + 1, 2, 3]`.
    let mut art = Art::default();
    art.insert(
        crate::household::TEMPLATE,
        Image {
            width: 180,
            height: 45,
            rgba: (0..180 * 45)
                .flat_map(|i| [10 * (i % 180 / 45) as u8 + 1, 2, 3, 255])
                .collect(),
        },
    );
    let mut world = World::empty();
    // A live person of a type the catalog does not list.
    world.objects.insert(
        20,
        synthetic_person_obj(20, UNLISTED, 1, 0, 0, false, 0, Vec::new(), 1),
    );
    // Neighbour records: 1 of a type the catalog does not list, 2 of an
    // object kind (0x436399 tests the record's definition), 3 listed, 4
    // a listed person with no face.
    world.neighbors.slots = [UNLISTED, THING, LISTED, FACELESS]
        .into_iter()
        .zip(1..)
        .map(|(guid, id)| {
            Some(sims_sim::neighbors::Neighbor {
                id,
                guid,
                revision: 0,
                friends: 0,
                stale: false,
                data: vec![0; 88],
                relationships: Vec::new(),
            })
        })
        .collect();
    // Every type has a picture ready, so a person falling back to one
    // would show it.
    let mut thumbnails = Thumbnails::default();
    for guid in [LISTED, FACELESS, UNLISTED, THING, SHADOWED] {
        thumbnails.insert(guid, Some(crate::thumbnail::Item { thumbnail: None }));
        let zoom = Image {
            width: 10,
            height: 10,
            rgba: vec![255; 400],
        };
        thumbnails.insert_dialog_preview(
            guid,
            Some([zoom.clone(), zoom.clone(), zoom].map(crate::thumbnail::Rendered::Picture)),
        );
    }
    let mut icon = |guid| {
        resolve_guid_icon(
            guid,
            &world,
            &index,
            &catalog,
            None,
            Some(&mut thumbnails),
            Some(&art),
        )
        .map(|image| (image.width, image.height))
    };
    assert_eq!(icon(LISTED), Some((45, 45)));
    assert_eq!(icon(FACELESS), None);
    assert_eq!(icon(UNLISTED), None);
    assert_eq!(icon(THING), Some((120, 120)));
    assert_eq!(icon(SHADOWED), Some((120, 120)));
    assert!(in_portrait_table(SHADOWED, &world, &catalog));
    assert!(!in_portrait_table(THING, &world, &catalog));
    // Icon mode 2 takes the stack object's neighbour record (0x4362f4) and
    // joins mode 0 at 0x436399.
    world.types.insert(1, CALLER);
    for (neighbor, expected) in [
        (1, None),
        (2, Some((120, 120))),
        (3, Some((45, 45))),
        (4, None),
    ] {
        let caller = synthetic_person_obj(10, CALLER, 0, 0, 0, false, neighbor, Vec::new(), 1);
        world.objects.insert(10, caller);
        let record = Dialog {
            caller: 10,
            operands: [0, 0, 1, 0, 0, 0, 0, 2 << 1],
            status: 0,
        };
        let mut ctx = DialogContext {
            thumbnails: Some(&mut thumbnails),
            art: Some(&art),
            ..Default::default()
        };
        let msg = Message::read_with_context(
            &world,
            &index,
            &catalog,
            &Labels::default(),
            &record,
            &mut ctx,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            msg.icon.map(|image| (image.width, image.height)),
            expected,
            "mode 2, neighbour {neighbor}"
        );
    }
    // The interface's face comes first, as the table's bitmap does.
    let mut faces = Faces::default();
    faces.insert(
        FACELESS,
        Image {
            width: 45,
            height: 45,
            rgba: vec![9; 45 * 45 * 4],
        },
    );
    let face = resolve_guid_icon(
        FACELESS,
        &world,
        &index,
        &catalog,
        Some(&faces),
        None,
        Some(&art),
    )
    .unwrap();
    // The template's first cell, with the face in the 35 by 41 rect at
    // (5, 2) (0x6f2658..0x6f2664).
    assert_eq!(face.pixel(0, 0), Some([1, 2, 3, 255]));
    assert_eq!(face.pixel(5, 2), Some([9; 4]));
    assert_eq!(face.pixel(39, 42), Some([9; 4]));
    assert_eq!(face.pixel(40, 2), Some([1, 2, 3, 255]));
    assert_eq!(face.pixel(39, 43), Some([1, 2, 3, 255]));
    // The type file's strip is 6 by 4: its first third, 2 by 4, is
    // stretched over the same rect, nearest, and nothing of the other
    // thirds shows.
    let listed =
        resolve_guid_icon(LISTED, &world, &index, &catalog, None, None, Some(&art)).unwrap();
    assert_eq!(listed.pixel(4, 1), Some([1, 2, 3, 255]));
    for y in 0..41 {
        for x in 0..35 {
            let expected = decoded.pixel(x * 2 / 35, y * 4 / 41);
            assert_eq!(listed.pixel(5 + x, 2 + y), expected, "({x}, {y})");
        }
    }
    assert_eq!(listed.pixel(5, 2), Some([10, 20, 30, 255]));
    assert_eq!(listed.pixel(39, 42), Some([50, 170, 30, 255]));
    // Without the template 1.91 never makes the atlas (0x4e9360): no icon.
    let bare = resolve_guid_icon(FACELESS, &world, &index, &catalog, Some(&faces), None, None);
    assert!(bare.is_none());
    let empty = Art::default();
    let bare = resolve_guid_icon(LISTED, &world, &index, &catalog, None, None, Some(&empty));
    assert!(bare.is_none());
}
