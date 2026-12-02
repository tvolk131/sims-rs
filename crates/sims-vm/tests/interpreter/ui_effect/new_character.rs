//! Make New Character's wardrobe and head binding driving the UI Effect
//! render and writeback.

use super::*;

#[test]
fn make_new_character_wardrobe_head_binding_drives_ui_effect_render_and_writeback() {
    const TEMPLATE_PERSON: u32 = 0x7fd9_6b54;
    const TEMPLATE_DOG: u32 = 0x4a70_df92;

    let setup = |species: u8,
                 template: u32,
                 suits: &[&str],
                 textures: &[&str],
                 head_suits: &[&str]|
     -> (Fixture, i16, u32) {
        let (mut fx, _, _) = visitors();
        fx.program.expansions = 0xffff;
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        let tpl_file = fx.add_type(template, 2, 4096, 4097);
        fx.add(
            tpl_file,
            4096,
            tree(vec![
                assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
                assign(scope::MY_DATA, 42, scope::LITERAL, 2, RETURN_TRUE),
            ]),
        );
        fx.add(
            tpl_file,
            4097,
            tree(vec![
                assign(scope::PARAMETERS, 0, scope::LITERAL, 10, 1),
                ins(0, 0, 0, [0; 8]),
            ]),
        );
        let skel_name = if species == 1 { "dog" } else { "adult" };
        equip(&mut fx, template, skel_name, 12);
        // TemplatePerson.iff / TemplateDog.iff have empty suit rows (no HEAD
        // binding on the template itself).
        fx.program.people.portrait_head.remove(&template);
        fx.program.people.profiles.get_mut(&template).unwrap().tones = vec!["lgt".into()];
        fx.program.people.head_suits = head_suits.iter().map(|s| s.to_string()).collect();
        fx.program.wardrobe = Some(Wardrobe {
            suits: suits.iter().map(|s| s.to_string()).collect(),
            textures: textures.iter().map(|s| s.to_string()).collect(),
            errors: BTreeMap::new(),
        });

        // Execute opcode 19 (Make New Character): skin=0 ("lgt"), age=27, sex=0 (male),
        // storing the resulting neighbor record (stack object) in global 36.
        fx.add(
            LAMP_FILE,
            4098,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, 27, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
                ins(19, 4, RETURN_FALSE, [0, 1, 2, species, 0, 0, 0, 0]),
                assign(scope::GLOBAL, 36, scope::STACK_OBJECT, 0, RETURN_TRUE),
            ]),
        );
        assert_eq!(fx.run_with(LAMP, 4098, 0, &[], 1000), Ok(true));
        let record = fx.world.globals[36];
        let guid = fx.world.neighbors.get(record).unwrap().guid;
        (fx, record, guid)
    };

    // 1. Human with all matching head suits binding "HEAD": UI Effect renders,
    // caches the portrait, and persists BMP_ 2002 to the made character's file.
    let (mut fx, record, guid) = setup(
        0,
        TEMPLATE_PERSON,
        &["b001mafit_01", "c001ma_bob"],
        &["b001mafitlgt_01.bmp", "c001malgt_bob.bmp"],
        &["c001ma_bob"],
    );
    let made_file = fx.world.characters.made[&guid].file;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [guid].into());
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Made(made_file))
    );

    // 2. Human with NO matching head or body suit binding "HEAD": UI Effect
    // creates and removes the temporary Sim (advancing CRT RNG) and returns
    // true without caching or writing BMP_ 2002.
    let (mut fx, record, guid) = setup(
        0,
        TEMPLATE_PERSON,
        &["b001mafit_01", "c001ma_bob"],
        &["b001mafitlgt_01.bmp", "c001malgt_bob.bmp"],
        &[],
    );
    let crt_before = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_ne!(fx.world.crt_rng, crt_before);
    assert!(!fx.world.portraits.contains(&guid));
    assert!(fx.world.generated_portrait_2002.is_empty());

    // 3. Human with mixed head suits (one binds "HEAD", one does not) and
    // non-HEAD body: Make New Character records the exact picked head/body
    // entry from the RNG draws (0x44b151, 0x44b167), so UI Effect reflects
    // whether THAT chosen suit binds "HEAD" instead of trapping.
    let (mut fx, record, guid) = setup(
        0,
        TEMPLATE_PERSON,
        &["b001mafit_01", "c001ma_bob", "c002ma_nohead"],
        &[
            "b001mafitlgt_01.bmp",
            "c001malgt_bob.bmp",
            "c002malgt_nohead.bmp",
        ],
        &["c001ma_bob"],
    );
    let picked_head_is_bob = fx.world.made_outfits[&guid]
        .get(&2)
        .is_some_and(|r| r.starts_with("c001ma_bob,"));
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits.contains(&guid), picked_head_is_bob);
    let made_file = fx.world.characters.made[&guid].file;
    assert_eq!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Made(made_file)),
        picked_head_is_bob
    );

    // 4. Pet (species 1, TemplateDog) with all matching dog bodies binding
    // "HEAD": opcode 19 calls 0x4e8c5d(index, 0x1f, 1) immediately at 0x44b126,
    // writing BMP_ 2002 on bit 0x01 and then clearing the in-memory portrait
    // cache on the later forced dress passes (`0x58d4e1 -> 0x4e897e`) because
    // the pet's head slot is empty ("NONE"). A following UI Effect call reloads
    // BMP_ 2002 with zero CRT RNG and caches the portrait.
    let (mut fx, record, guid) = setup(
        1,
        TEMPLATE_DOG,
        &["b001dog_01"],
        &["b001dog_01.bmp"],
        &["b001dog_01"],
    );
    let made_file = fx.world.characters.made[&guid].file;
    assert!(
        fx.world.portraits.is_empty(),
        "0x44b126's later forced dresses clear in-memory cache when pet head slot is empty"
    );
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Made(made_file)),
        "0x44b126 should persist BMP_ 2002 during Make New Character"
    );
    let crt_after_make = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [guid].into());
    assert_eq!(
        fx.world.crt_rng, crt_after_make,
        "UI Effect should reload BMP_ 2002 persisted by 0x44b126 without re-rendering"
    );
    fx.world.portraits.remove(&guid);
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [guid].into());
    assert_eq!(
        fx.world.crt_rng, crt_after_make,
        "evicted pet portrait should reload BMP_ 2002 written at 0x44b126"
    );

    // 4b. Pet with a MIXED custom pet wardrobe and explicit picker index
    // (`0x44b07e`): index 0 (`b001dog_01`, binds HEAD) caches and persists
    // BMP_ 2002 immediately at `0x44b126`, while index 1 (`b002dog_nohead`,
    // no HEAD) leaves portrait uncached and UI Effect succeeds without trapping.
    for (picker_idx, expect_portrait) in [(0i16, true), (1i16, false)] {
        let (mut fx, _, _) = visitors();
        fx.program.expansions = 0xffff;
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        let tpl_file = fx.add_type(TEMPLATE_DOG, 2, 4096, 4097);
        fx.add(
            tpl_file,
            4096,
            tree(vec![
                assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
                assign(scope::MY_DATA, 42, scope::LITERAL, 2, RETURN_TRUE),
            ]),
        );
        fx.add(
            tpl_file,
            4097,
            tree(vec![
                assign(scope::PARAMETERS, 0, scope::LITERAL, 10, 1),
                ins(0, 0, 0, [0; 8]),
            ]),
        );
        equip(&mut fx, TEMPLATE_DOG, "dog", 12);
        fx.program.people.portrait_head.remove(&TEMPLATE_DOG);
        fx.program
            .people
            .profiles
            .get_mut(&TEMPLATE_DOG)
            .unwrap()
            .tones = vec!["lgt".into()];
        fx.program.people.head_suits = ["b001dog_01".to_string()].into();
        fx.program.wardrobe = Some(Wardrobe {
            suits: ["b001dog_01".to_string(), "b002dog_nohead".to_string()].into(),
            textures: [
                "b001dog_01.bmp".to_string(),
                "b002dog_nohead.bmp".to_string(),
            ]
            .into(),
            errors: BTreeMap::new(),
        });
        fx.world.dialogs.declined = picker_idx;
        fx.add(
            LAMP_FILE,
            4098,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, 27, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
                ins(19, 4, RETURN_FALSE, [0, 1, 2, 1, 0, 0, 0, 0]),
                assign(scope::GLOBAL, 34, scope::STACK_OBJECT, 0, RETURN_TRUE),
            ]),
        );
        assert_eq!(fx.run_with(LAMP, 4098, 0, &[], 1000), Ok(true));
        let pet_rec = fx.world.globals[34];
        let pet_guid = fx.world.neighbors.get(pet_rec).unwrap().guid;
        let pet_file = fx.world.characters.made[&pet_guid].file;
        // 0x4e8c5d(index, 0x1f, 1) persists BMP_ 2002 on bit 0x01 when `HEAD`
        // binds, then clears the in-memory `portraits` cache on the later
        // forced dress passes because the pet's head slot is empty ("NONE").
        assert!(!fx.world.portraits.contains(&pet_guid));
        assert_eq!(
            fx.world
                .generated_portrait_2002
                .contains(&PortraitFile::Made(pet_file)),
            expect_portrait
        );
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, pet_rec, 1),
            Ok(true)
        );
        assert_eq!(fx.world.portraits.contains(&pet_guid), expect_portrait);
    }

    // 4c. Mixed-wardrobe pet whose placement ALWAYS fails (no valid tile):
    // 0x44b126 removes the pet at 0x4e9706 before reaching 0x4e7824, so
    // `ambiguous_portraits` stays clear and a later UI Effect runs its own
    // placement attempt (Init + CRT RNG) and returns true without trapping!
    let (mut fx, _, _) = visitors();
    fx.program.expansions = 0xffff;
    fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
    let tpl_file = fx.add_type(TEMPLATE_DOG, 2, 4096, 4097);
    fx.add(
        tpl_file,
        4096,
        tree(vec![
            ins(2, 1, 1, expr(scope::GLOBAL, 36, op::ADD, scope::LITERAL, 1)),
            assign(scope::MY_DATA, 4, scope::LITERAL, 1, 2),
            assign(scope::MY_DATA, 42, scope::LITERAL, 0, RETURN_TRUE), // unplaceable
        ]),
    );
    fx.add(
        tpl_file,
        4097,
        tree(vec![
            assign(scope::PARAMETERS, 0, scope::LITERAL, 10, 1),
            ins(0, 0, 0, [0; 8]),
        ]),
    );
    equip(&mut fx, TEMPLATE_DOG, "dog", 12);
    fx.program.people.portrait_head.remove(&TEMPLATE_DOG);
    fx.program
        .people
        .profiles
        .get_mut(&TEMPLATE_DOG)
        .unwrap()
        .tones = vec!["lgt".into()];
    fx.program.people.head_suits = ["b001dog_01".to_string()].into();
    fx.program.wardrobe = Some(Wardrobe {
        suits: ["b001dog_01".to_string(), "b002dog_nohead".to_string()].into(),
        textures: [
            "b001dog_01.bmp".to_string(),
            "b002dog_nohead.bmp".to_string(),
        ]
        .into(),
        errors: BTreeMap::new(),
    });
    fx.add(
        LAMP_FILE,
        4098,
        tree(vec![
            assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
            assign(scope::LOCALS, 1, scope::LITERAL, 27, 2),
            assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
            ins(19, 4, RETURN_FALSE, [0, 1, 2, 1, 0, 0, 0, 0]),
            assign(scope::GLOBAL, 34, scope::STACK_OBJECT, 0, RETURN_TRUE),
        ]),
    );
    assert_eq!(fx.run_with(LAMP, 4098, 0, &[], 1000), Ok(true));
    let unplaceable_pet_rec = fx.world.globals[34];
    let unplaceable_pet_guid = fx.world.neighbors.get(unplaceable_pet_rec).unwrap().guid;
    assert!(!fx.world.ambiguous_portraits.contains(&unplaceable_pet_guid));
    let init_after_make = fx.world.globals[36];
    let crt_after_make = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(
            &mut fx,
            LAMP,
            LAMP_FILE,
            1,
            scope::LITERAL,
            unplaceable_pet_rec,
            1
        ),
        Ok(true)
    );
    assert_eq!(fx.world.globals[36], init_after_make + 2);
    assert_ne!(fx.world.crt_rng, crt_after_make);
    assert!(!fx.world.portraits.contains(&unplaceable_pet_guid));

    // Dialog (0x4363d1 -> 0x4e92a8 -> 0x4e938c -> 0x4e9706) also retries
    // without trapping when placement still fails.
    let init_before_dialog = fx.world.globals[36];
    let crt_before_dialog = fx.world.crt_rng;
    fx.add(
        LAMP_FILE,
        4099,
        tree(vec![ins(
            36,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 0, 0, 0, 0, 0, 5],
        )]),
    );
    assert_eq!(
        fx.run_with(LAMP, 4099, unplaceable_pet_rec, &[], 1000),
        Ok(true)
    );
    assert_eq!(fx.world.globals[36], init_before_dialog + 2);
    assert_ne!(fx.world.crt_rng, crt_before_dialog);
    assert!(!fx.world.portraits.contains(&unplaceable_pet_guid));

    // 5. Invalid pet-picker index (>= bodies) on a template whose ONLY HEAD
    // binding is in row 2 (head) — or whose row 1 has trailing whitespace
    // ("b001dog_01 ,BODY=...", preserved by 0x5874ca and rejected by 0x5a27f2):
    // 0x40d162 leaves body row 1 at the template's value while 0x44b0a3 ->
    // 0x40a5e2 overwrites head row 2 with "NONE", so neither 0x44b126 nor UI
    // Effect caches or persists BMP_ 2002.
    for body_row in [
        "b001dog_nohead,BODY=b001dog_nohead",
        "b001dog_01 ,BODY=b001dog_01",
    ] {
        let (mut fx, _, _) = visitors();
        fx.program.expansions = 0xffff;
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        let tpl_file = fx.add_type(TEMPLATE_DOG, 2, 4096, 4097);
        fx.add(
            tpl_file,
            4096,
            tree(vec![
                assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
                assign(scope::MY_DATA, 42, scope::LITERAL, 2, RETURN_TRUE),
            ]),
        );
        fx.add(
            tpl_file,
            4097,
            tree(vec![
                assign(scope::PARAMETERS, 0, scope::LITERAL, 10, 1),
                ins(0, 0, 0, [0; 8]),
            ]),
        );
        equip(&mut fx, TEMPLATE_DOG, "dog", 12);
        {
            let prof = fx.program.people.profiles.get_mut(&TEMPLATE_DOG).unwrap();
            prof.body = Some(body_row.into());
            prof.head = Some("c001ma_bob,HEAD-HEAD=c001malgt_bob".into());
            prof.tones = vec!["lgt".into()];
        }
        fx.program.people.portrait_head.insert(TEMPLATE_DOG, true);
        fx.program.people.head_suits = ["c001ma_bob".to_string(), "b001dog_01".to_string()].into();
        fx.program.wardrobe = Some(Wardrobe {
            suits: ["b001dog_01".to_string()].into(),
            textures: ["b001dog_01.bmp".to_string()].into(),
            errors: BTreeMap::new(),
        });
        fx.world.dialogs.declined = 99; // invalid index >= bodies (1)
        fx.add(
            LAMP_FILE,
            4098,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, 27, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
                ins(19, 4, RETURN_FALSE, [0, 1, 2, 1, 0, 0, 0, 0]),
                assign(scope::GLOBAL, 36, scope::STACK_OBJECT, 0, RETURN_TRUE),
            ]),
        );
        assert_eq!(fx.run_with(LAMP, 4098, 0, &[], 1000), Ok(true));
        let pet_record = fx.world.globals[36];
        let pet_guid = fx.world.neighbors.get(pet_record).unwrap().guid;
        assert!(
            !fx.world.portraits.contains(&pet_guid),
            "body_row={body_row}"
        );
        assert!(
            fx.world.generated_portrait_2002.is_empty(),
            "body_row={body_row}"
        );
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, pet_record, 1),
            Ok(true)
        );
        assert!(
            !fx.world.portraits.contains(&pet_guid),
            "body_row={body_row}"
        );
        assert!(
            fx.world.generated_portrait_2002.is_empty(),
            "body_row={body_row}"
        );
    }

    // 6. Negative-age copy (0x44b23c): 0x44b2d7 / 0x44b2ef compare the source's
    // body and head rows against the wardrobe via 0x472f92 (using 64-byte fixed
    // buffers capped at 63 text bytes), classifying the 63-byte written suit
    // serialized by 0x4092c5..0x4092e1 -> 0x40d4d7 -> 0x472f41 rather than the
    // raw source suit or an overlong 64-byte registry key.
    let suit_63 = format!("c001fa_{}", "a".repeat(56));
    assert_eq!(suit_63.len(), 63);
    let suit_64 = format!("c001fa_{}", "b".repeat(57));
    assert_eq!(suit_64.len(), 64);
    let long_suit_row = format!("{suit_63}_extra,HEAD-HEAD=c001falgt_alice01");
    let comma_past_255_row = format!("{suit_63}{},HEAD-HEAD=c001falgt_alice01", "x".repeat(194));
    assert_eq!(comma_past_255_row.find(','), Some(257));
    let overlong_64_row = format!("{suit_64},HEAD-HEAD=c001falgt_alice01");
    let long_head_tex = format!("c001falgt_{}_aaa.bmp", "z".repeat(50));
    let long_head_row = format!("c001fa_alice,HEAD-HEAD=c001falgt_{}_bbb", "z".repeat(50));
    // With `c000fa_nohead` at head index 0 (not in `head_suits`), a head miss
    // falls back to index 0 (`0x40ab7f..0x40acbc`, non-HEAD -> false), while
    // valid HEAD matches keep their matched HEAD suit (true). When `has_body`
    // is false (`body_count == 0`), `0x40ac57` clears BOTH body and head to ""
    // (false) even if `head_row` matched or an unrelated `.cmx` failed.
    for (body_row, head_row, has_body, with_wardrobe_err, expect_render) in [
        (
            "b999fafit_npc,BODY=b999fafitlgt_npc",
            "c999fa_masseuse,HEAD-HEAD=c999falgt_masseuse",
            true,
            false,
            false,
        ),
        (
            "b999fafit_npc,BODY=b999fafitlgt_npc",
            "c001fa_alice,HEAD-HEAD=C001FAlgt_Alice01",
            true,
            false,
            true,
        ),
        (
            "b999fafit_npc,BODY=b999fafitlgt_npc",
            long_head_row.as_str(),
            true,
            false,
            true,
        ),
        (
            "b999fafit_npc,BODY=b999fafitlgt_npc",
            long_suit_row.as_str(),
            true,
            false,
            true,
        ),
        // Comma past byte 255 (0x587511..0x58752c caps row at 255 bytes):
        // misses -> falls back to non-HEAD index 0 (`c000fa_nohead`).
        (
            "b999fafit_npc,BODY=b999fafitlgt_npc",
            comma_past_255_row.as_str(),
            true,
            false,
            false,
        ),
        // Comma past byte 255 with empty body textures + `.cmx` error:
        // definite miss + `body_count == 0` -> `0x40ac57` clears both to "".
        (
            "b999fafit_npc,BODY=b999fafitlgt_npc",
            comma_past_255_row.as_str(),
            false,
            true,
            false,
        ),
        // Valid head descriptor whose texture is missing from wardrobe.textures
        // with empty body textures + `.cmx` error: definite miss -> `0x40ac57`.
        (
            "NONE",
            "c001fa_alice,HEAD-HEAD=c001falgt_missing",
            false,
            true,
            false,
        ),
        // 64-byte registered suit whose 63-byte prefix is NOT registered:
        // 0x4092c5..0x4092e1 writes the 63-byte prefix and 0x5a27f9 misses.
        (
            "b999fafit_npc,BODY=b999fafitlgt_npc",
            overlong_64_row.as_str(),
            true,
            false,
            false,
        ),
        // Both rows "NONE" with empty body textures + `.cmx` error -> `0x40ac57`.
        ("NONE", "NONE", false, true, false),
        // Matched head row (`c001fa_alice`) + missed body row when
        // `body_count == 0`: `0x40ac57` clears BOTH body and head to "".
        (
            "b999fafit_npc,BODY=b999fafitlgt_npc",
            "c001fa_alice,HEAD-HEAD=C001FAlgt_Alice01",
            false,
            false,
            false,
        ),
    ] {
        let (mut fx, _, _) = visitors();
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        let tpl_file = fx.add_type(TEMPLATE_PERSON, 2, 4096, 4097);
        fx.add(
            tpl_file,
            4096,
            tree(vec![
                assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
                assign(scope::MY_DATA, 42, scope::LITERAL, 2, RETURN_TRUE),
            ]),
        );
        fx.add(
            tpl_file,
            4097,
            tree(vec![
                assign(scope::PARAMETERS, 0, scope::LITERAL, 10, 1),
                ins(0, 0, 0, [0; 8]),
            ]),
        );
        equip(&mut fx, TEMPLATE_PERSON, "adult", 12);
        fx.program.people.portrait_head.remove(&TEMPLATE_PERSON);
        fx.program.people.profiles.insert(
            SIM_GUID,
            sims_content::Profile {
                body: Some(body_row.into()),
                head: Some(head_row.into()),
                gender: Some("female".into()),
                age: Some("27".into()),
                skin: Some("lgt".into()),
                ..Default::default()
            },
        );
        fx.program.people.portrait_head.insert(SIM_GUID, true);
        fx.program.people.head_suits = [
            "c999fa_masseuse".to_string(),
            "c001fa_alice".to_string(),
            suit_63.clone(),
            suit_64.clone(),
        ]
        .into();
        let mut errors = BTreeMap::new();
        if with_wardrobe_err {
            errors.insert("bad.cmx".to_string(), "corrupt".to_string());
        }
        let mut textures: std::collections::BTreeSet<String> = [
            "c000falgt_nohead.bmp".to_string(),
            "c001falgt_alice01.bmp".to_string(),
            long_head_tex.clone(),
        ]
        .into();
        if has_body {
            textures.insert("b001fafitlgt_01.bmp".to_string());
        }
        fx.program.wardrobe = Some(Wardrobe {
            suits: [
                "b001fafit_01".to_string(),
                "c000fa_nohead".to_string(),
                "c001fa_alice".to_string(),
                suit_63.clone(),
                suit_64.clone(),
            ]
            .into(),
            textures,
            errors,
        });
        fx.add(
            SIM_FILE,
            4098,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, -1, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
                ins(19, 4, RETURN_FALSE, [0, 1, 2, 0, 0, 0, 0, 0]),
                assign(scope::GLOBAL, 36, scope::STACK_OBJECT, 0, RETURN_TRUE),
            ]),
        );
        assert_eq!(fx.run_with(SIM, 4098, 0, &[], 1000), Ok(true));
        let copy_record = fx.world.globals[36];
        let copy_guid = fx.world.neighbors.get(copy_record).unwrap().guid;
        let copy_file = fx.world.characters.made[&copy_guid].file;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, copy_record, 1),
            Ok(true),
            "head_row={head_row}"
        );
        assert_eq!(
            fx.world.portraits.contains(&copy_guid),
            expect_render,
            "head_row={head_row}"
        );
        assert_eq!(
            fx.world
                .generated_portrait_2002
                .contains(&PortraitFile::Made(copy_file)),
            expect_render,
            "head_row={head_row}"
        );
    }

    // 7. Early pet expansion guard (0x440d63..0x440dd8) for a writable off-lot
    // catalog pet whose live STR# body row 0 is "kat" and whose .bcf skeleton
    // is unavailable: refused cleanly (factory 0 -> portrait uncached, returns
    // true) without faulting on the missing skeleton.
    let (mut fx, file, record) = visitors();
    fx.program.expansions = 0;
    fx.program.people.skeletons.remove(&WIDGET);
    fx.program.people.skeleton_names.remove(&WIDGET);
    fx.words(file)[19] = 200;
    fx.program
        .libraries
        .get_mut(&file)
        .unwrap()
        .strings
        .insert(200, vec!["kat".into()]);
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert!(fx.world.portraits.is_empty());

    // 7b. Deleted STR# 200 with row 0 == "kat" must NOT override the live
    // STR# 200 (`loaded_strings` skips deleted chunks per 0x41c542): a non-pet
    // catalog person is NOT refused at 0x440dd5.
    let (mut fx, file, record) = visitors();
    fx.program.expansions = 0;
    fx.words(file)[19] = 200;
    {
        let lib = fx.program.libraries.get_mut(&file).unwrap();
        lib.strings.insert(200, vec!["kat".into()]);
        lib.loaded_strings.insert(200, Some(vec!["widget".into()]));
    }
    let crt_before = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert_ne!(fx.world.crt_rng, crt_before);

    // 7c. Split US-English runs in STR# 200 (`0x470002`–`0x470049`):
    // `loaded_strings` puts the later run ("kat") first even if physical row 0
    // in `people.skeleton_names` was "widget", so 0x440dd5 still refuses the
    // pet without touching CRT RNG when both pet expansions are absent.
    let (mut fx, file, record) = visitors();
    fx.program.expansions = 0;
    fx.program
        .people
        .skeleton_names
        .insert(WIDGET, "widget".into());
    fx.words(file)[19] = 200;
    {
        let lib = fx.program.libraries.get_mut(&file).unwrap();
        lib.strings.insert(200, vec!["widget".into(), "kat".into()]);
        lib.loaded_strings
            .insert(200, Some(vec!["kat".into(), "widget".into()]));
    }
    let crt_before = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert!(fx.world.portraits.is_empty());
    assert_eq!(fx.world.crt_rng, crt_before);

    // 7d. Reverse split US-English runs (`0x470002`–`0x470049`): physical row 0
    // is "kat" (leaving a stale cached "kat" skeleton on WIDGET), while a later
    // US-English run names the human skeleton "adult" (present in
    // `people.skeletons`). With pet expansions absent, the factory passes
    // 0x440d7d, binds "adult" (0x58833c), advances CRT RNG, and caches WIDGET.
    let (mut fx, file, record) = visitors();
    fx.program.expansions = 0;
    let adult_skel = fx.program.people.skeletons[&WIDGET].clone();
    let mut kat_skel = adult_skel.clone();
    kat_skel.name = "kat".into();
    let mut named_adult = adult_skel;
    named_adult.name = "adult".into();
    fx.program.people.skeletons.insert(WIDGET, kat_skel);
    fx.program.people.skeletons.insert(SIM_GUID, named_adult);
    fx.program
        .people
        .skeleton_names
        .insert(WIDGET, "kat".into());
    fx.words(file)[19] = 200;
    {
        let lib = fx.program.libraries.get_mut(&file).unwrap();
        lib.strings.insert(200, vec!["kat".into(), "adult".into()]);
        lib.loaded_strings
            .insert(200, Some(vec!["adult".into(), "kat".into()]));
    }
    let crt_before = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert_ne!(fx.world.crt_rng, crt_before);

    // 7e. Byte-exact skeleton binding (`0x5a280f`): when distinct "adult" and
    // "Adult" skeletons exist and loaded_strings names "Adult", the factory
    // binds "Adult"'s file (not "adult"'s).
    let (mut fx, file, record) = visitors();
    let base_skel = fx.program.people.skeletons[&WIDGET].clone();
    let mut lower_adult = base_skel.clone();
    lower_adult.name = "adult".into();
    lower_adult.file = "lower-adult.bcf".into();
    let mut upper_adult = base_skel;
    upper_adult.name = "Adult".into();
    upper_adult.file = "upper-adult.bcf".into();
    fx.program.people.skeletons.insert(WIDGET, lower_adult);
    fx.program.people.skeletons.insert(SIM_GUID, upper_adult);
    fx.words(file)[19] = 200;
    fx.program
        .libraries
        .get_mut(&file)
        .unwrap()
        .loaded_strings
        .insert(200, Some(vec!["Adult".into()]));
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert!(fx.world.skeleton_files.contains("upper-adult.bcf"));
    assert!(!fx.world.skeleton_files.contains("lower-adult.bcf"));

    // 7e2. Runtime-made character naming "adult" resolves via
    // `people.skeletons_by_name` (`0x5a0384`/`0x5a280f`) even when only
    // "Adult" is referenced by a catalog person in `people.skeletons`.
    let (mut fx, _, _) = visitors();
    fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
    let base_skel = fx.program.people.skeletons[&WIDGET].clone();
    let mut upper_adult = base_skel.clone();
    upper_adult.name = "Adult".into();
    upper_adult.file = "upper-adult.bcf".into();
    let mut lower_adult = base_skel;
    lower_adult.name = "adult".into();
    lower_adult.file = "lower-adult.bcf".into();
    fx.program.people.skeletons.insert(WIDGET, upper_adult);
    fx.program
        .people
        .skeletons_by_name
        .insert("adult".into(), lower_adult);
    let made_guid = 0x5555_9999u32;
    fx.world.characters.made.insert(
        made_guid,
        sims_sim::characters::Character {
            template: WIDGET,
            file: 99,
            strings: [(sims_sim::characters::SKELETON, "adult".to_owned())].into(),
        },
    );
    fx.world.neighbors.slots.push(Some(Neighbor {
        guid: made_guid,
        id: 99,
        data: vec![12; 88],
        relationships: Vec::new(),
        friends: 0,
        revision: 1,
        stale: false,
    }));
    let made_rec = fx.world.neighbors.slots.len() as i16;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, made_rec, 1),
        Ok(true)
    );
    assert!(fx.world.skeleton_files.contains("lower-adult.bcf"));
    assert!(!fx.world.skeleton_files.contains("upper-adult.bcf"));

    // 7e3. Runtime-made character with a valid skeleton override succeeds in
    // BOTH `Interpreter::create_person` and UI Effect even when its template's
    // own rig is missing from `people.skeletons` (template profile retained).
    let (mut fx, _, _) = visitors();
    fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
    let adult_skel = fx.program.people.skeletons.remove(&WIDGET).unwrap();
    let mut named_adult = adult_skel;
    named_adult.name = "adult".into();
    named_adult.file = "override-adult.bcf".into();
    fx.program
        .people
        .skeletons_by_name
        .insert("adult".into(), named_adult);
    let made_guid = 0x5555_999au32;
    fx.world.characters.made.insert(
        made_guid,
        sims_sim::characters::Character {
            template: WIDGET,
            file: 100,
            strings: [(sims_sim::characters::SKELETON, "adult".to_owned())].into(),
        },
    );
    fx.world.neighbors.slots.push(Some(Neighbor {
        guid: made_guid,
        id: 100,
        data: vec![12; 88],
        relationships: Vec::new(),
        friends: 0,
        revision: 1,
        stale: false,
    }));
    let made_rec = fx.world.neighbors.slots.len() as i16;
    let id = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream)
        .create_person(&mut fx.world, made_guid)
        .expect("public create_person should resolve runtime-made override even when template rig is absent");
    assert!(fx.world.objects.contains_key(&id));
    assert!(fx.world.skeleton_files.contains("override-adult.bcf"));
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, made_rec, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [made_guid].into());

    // 7f. Negative-age copy prefers loader-ordered `loaded_strings` head row
    // (`0x470049`) over physically ordered `Profile::head`: when the first run
    // had a matching HEAD suit and the later run placed a comma-past-255 row
    // at index 2, the native copy misses and writes "" (no portrait).
    let (mut fx, _, _) = visitors();
    fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
    let tpl_file = fx.add_type(TEMPLATE_PERSON, 2, 4096, 4097);
    fx.add(
        tpl_file,
        4096,
        tree(vec![
            assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
            assign(scope::MY_DATA, 42, scope::LITERAL, 2, RETURN_TRUE),
        ]),
    );
    fx.add(
        tpl_file,
        4097,
        tree(vec![
            assign(scope::PARAMETERS, 0, scope::LITERAL, 10, 1),
            ins(0, 0, 0, [0; 8]),
        ]),
    );
    equip(&mut fx, TEMPLATE_PERSON, "adult", 12);
    fx.program.people.portrait_head.remove(&TEMPLATE_PERSON);
    fx.program.people.profiles.insert(
        SIM_GUID,
        sims_content::Profile {
            body: Some("NONE".into()),
            head: Some("c001fa_alice,HEAD-HEAD=c001falgt_alice01".into()),
            gender: Some("female".into()),
            age: Some("27".into()),
            skin: Some("lgt".into()),
            ..Default::default()
        },
    );
    fx.program.people.portrait_head.insert(SIM_GUID, true);
    fx.program.people.head_suits = ["c001fa_alice".to_string(), suit_63.clone()].into();
    fx.program.wardrobe = Some(Wardrobe {
        suits: ["c001fa_alice".to_string(), suit_63.clone()].into(),
        textures: ["c001falgt_alice01.bmp".to_string()].into(),
        errors: BTreeMap::new(),
    });
    fx.words(SIM_FILE)[19] = 200;
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .loaded_strings
        .insert(
            200,
            Some(vec![
                "adult".into(),
                "NONE".into(),
                comma_past_255_row.clone(),
            ]),
        );
    fx.add(
        SIM_FILE,
        4098,
        tree(vec![
            assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
            assign(scope::LOCALS, 1, scope::LITERAL, -1, 2),
            assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
            ins(19, 4, RETURN_FALSE, [0, 1, 2, 0, 0, 0, 0, 0]),
            assign(scope::GLOBAL, 36, scope::STACK_OBJECT, 0, RETURN_TRUE),
        ]),
    );
    assert_eq!(fx.run_with(SIM, 4098, 0, &[], 1000), Ok(true));
    let copy_record = fx.world.globals[36];
    let copy_guid = fx.world.neighbors.get(copy_record).unwrap().guid;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, copy_record, 1),
        Ok(true)
    );
    assert!(!fx.world.portraits.contains(&copy_guid));
    assert!(fx.world.generated_portrait_2002.is_empty());
}
