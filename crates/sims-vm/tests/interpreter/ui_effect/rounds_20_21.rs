//! Rounds 20 and 21: grown saves, shared scans, MNC init and commits, and
//! empty suits.

use super::*;

#[test]
fn round_20_global34_grown_saved_shared_scan_empty_retry_mnc_init_leading_g_workwear_case_and_cp1252()
 {
    use sims_content::{ImportWardrobe, Profile, SuitTable};
    use sims_formats::career::Level;
    use sims_formats::saved_objects::Accessory;

    // 1. P2 #1: Set To Next (`0x44eb9d`, ebp-0x18) and Expression (`0x452c85`,
    // ebp-0x04) overwrite `scratch_ptr_set` so UI Effect Global 34 traps even
    // after Random Number previously set a safe slot.
    {
        let (mut fx, _, record) = visitors();
        fx.world.globals[34] = record;
        fx.add(
            LAMP_FILE,
            4099,
            tree(vec![
                ins(8, 1, RETURN_FALSE, [0, 0, 8, 0, 1, 0, 7, 0]),
                ins(31, 2, 2, [0, 0, 0, 0, 0x83, 8, 0, 0]),
                ins(
                    34,
                    RETURN_TRUE,
                    RETURN_FALSE,
                    [1, scope::GLOBAL, 34, 0, 1, 0, 0, 0],
                ),
            ]),
        );
        assert!(
            fx.run_with(LAMP, 4099, 0, &[], 100).is_err(),
            "Set To Next must make subsequent UI Effect Global 34 trap"
        );
        assert!(!fx.world.scratch_ptrs.has(LAMP, sims_sim::SCRATCH_PTR_SET));

        fx.add(
            LAMP_FILE,
            4100,
            tree(vec![
                assign(scope::TEMPS, 0, scope::LITERAL, 1, 1),
                ins(
                    34,
                    RETURN_TRUE,
                    RETURN_FALSE,
                    [1, scope::GLOBAL, 34, 0, 1, 0, 0, 0],
                ),
            ]),
        );
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        fx.program.people.portrait_head.insert(WIDGET, true);
        assert_eq!(
            fx.run_with(LAMP, 4100, 0, &[], 100),
            Ok(true),
            "Expression (`0x452c85`) targets saved EBP restored at `0x452273`, so Global 34 succeeds"
        );
        assert!(fx.world.portraits.contains(&WIDGET));
    }

    // 2. P2 #2: Saved-house loading skips saved appearances & accessories for
    // `GROWN` types (`0x4400ef` -> `0x45cf79` -> `0x591ae2`/`0x591bdc`),
    // opening no indexed `.bcf`, drawing no extra CRT RNG, and not dirtying portraits.
    {
        const GROWN_GUID: u32 = 0x3C08_965F;
        let (mut fx, _, _) = visitors();
        let grown_file = fx.add_type(GROWN_GUID, 2, 4096, 4097);
        fx.words(grown_file)[102] = 0;
        let skel = sims_content::Skeleton {
            name: "adult".into(),
            file: "adult.bcf".into(),
            place: 0,
            scales: vec![vec![1]],
            bones: Vec::new(),
        };
        let app_skel = sims_content::Skeleton {
            name: "lazy_s".into(),
            file: "grown_lazy.bcf".into(),
            place: 0,
            scales: vec![vec![1]],
            bones: Vec::new(),
        };
        fx.program
            .people
            .skeletons_by_name
            .insert("adult".into(), skel);
        fx.program
            .people
            .skeleton_names
            .insert(GROWN_GUID, "adult".into());
        fx.program
            .people
            .indexed_catalogs
            .insert("grown_lazy.bcf".into(), (vec![app_skel], None));
        fx.program.people.indexed_suit_catalogs.insert(
            "grown_lazy.bcf".into(),
            (vec![("grown_body".into(), true)], None),
        );
        fx.program
            .people
            .indexed_suits
            .insert("grown_body".into(), Ok("grown_lazy.bcf".into()));
        fx.program.people.eager_suits.insert("grown_head".into());
        fx.program.people.head_suits.insert("grown_head".into());
        let mut p = person();
        p.appearance[0] = "grown_body".into();
        p.appearance[8] = "grown_head".into();
        p.accessories.push(Accessory {
            name: "grown_head".into(),
            binding: String::new(),
        });
        let inst = sims_formats::saved_objects::Instance {
            id: 1,
            type_id: 0,
            guid: GROWN_GUID,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: vec![0; 8],
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: vec![sims_formats::saved_objects::Slot {
                unknown: 0,
                object: 0,
            }],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: Some(p),
            registry_word: Some(0),
            consumed_bits: 0,
            record: Vec::new(),
        };
        let saved = sims_formats::saved_objects::Objects {
            version: 0x47,
            order: vec![1],
            types_by_id: BTreeMap::new(),
            instances: BTreeMap::from([(1, inst)]),
            tail: Vec::new(),
        };
        let mut world = sims_sim::World::empty();
        world.neighbors.slots.push(Some(Neighbor {
            guid: GROWN_GUID,
            id: 1,
            data: vec![20; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 1,
            stale: false,
        }));
        let read = fx
            .interpreter()
            .read_objects(&mut world, &saved, &fx.program.people)
            .expect("saved read");
        assert_eq!(read.draws, 64);
        assert!(!world.loaded_indexed_suits.contains_key("grown_body"));
        assert!(world.person_outfits[&1].body.is_none());
        assert!(world.person_outfits[&1].head.is_none());
        assert!(world.person_outfits[&1].accessories.is_empty());
        // 0x591acc/0x591ad7 deserialize head strings before `GROWN` skips `0x583541`,
        // so `0x591b01..0x591b53` still dirties the portrait when head is non-empty!
        assert!(world.dirty_portraits.contains(&GROWN_GUID));
    }

    // 3. P2 #3 & #5: Make New Character shares the lazy `0x409255` suit scan
    // with generated dressing (seeing `.bcf` siblings opened before first scan)
    // AND runs `0x409315` (`0x44afc0`) before editing the clone to initialize
    // derived clothing rows (30..=34).
    {
        const TEMPLATE_PERSON: u32 = 0x7fd9_6b54;
        let (mut fx, _, _) = visitors();
        let tpl_file = fx.add_type(TEMPLATE_PERSON, 2, 4096, 4097);
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: TEMPLATE_PERSON,
            id: 2,
            data: vec![0; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 0,
            stale: false,
        }));
        fx.add(
            tpl_file,
            4096,
            tree(vec![assign(
                scope::MY_DATA,
                4,
                scope::LITERAL,
                1,
                RETURN_TRUE,
            )]),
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
        fx.program.people.profiles.insert(
            TEMPLATE_PERSON,
            Profile {
                body: Some("b001mafit_01,BODY=b001mafitlgt_01".into()),
                head: Some("c001ma_01,HEAD-HEAD=c001malgt_01".into()),
                gender: Some("male".into()),
                age: Some("27".into()),
                skin: Some("lgt".into()),
                tones: vec!["lgt".into()],
                ..Default::default()
            },
        );
        let mut table = SuitTable::default();
        for name in [
            "c001ma_01",
            "f100mafit_01",
            "s100mafit_01",
            "l100mafit_01",
            "w100mafit_01",
            "h501mafit_01",
        ] {
            table.insert_name(name.into());
        }
        fx.program.people.suit_table = table;
        fx.program.people.textures = vec![
            "b002mafitlgt_late".into(),
            "c001malgt_01".into(),
            "f100mafitlgt_01".into(),
            "s100mafitlgt_01".into(),
            "l100mafitlgt_01".into(),
            "w100mafitlgt_01".into(),
            "h501mafitlgt_01".into(),
        ];
        fx.program.ordered_wardrobe = Some(Ok(ImportWardrobe::from_ordered_names(
            vec![b"c001ma_01".to_vec()],
            vec![b"b002mafitlgt_late".to_vec(), b"c001malgt_01".to_vec()],
        )));
        fx.world.runtime_added_suits.push("b002mafit_late".into());
        fx.add(
            SIM_FILE,
            4098,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, 27, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
                ins(19, 4, RETURN_FALSE, [0, 1, 2, 0, 0, 0, 0, 0]),
                assign(scope::GLOBAL, 36, scope::STACK_OBJECT, 0, RETURN_TRUE),
            ]),
        );
        assert_eq!(fx.run_with(SIM, 4098, 0, &[], 1000), Ok(true));
        let made_guid = fx.world.neighbors.get(fx.world.globals[36]).unwrap().guid;
        let rows = &fx.world.made_outfits[&made_guid];
        assert!(
            rows.get(&1)
                .is_some_and(|s| s.starts_with("b002mafit_late,")),
            "Make New Character must share the live 0x409255 scan including runtime_added_suits, got: {rows:?}"
        );
        assert!(
            rows.get(&30)
                .is_some_and(|s| s.starts_with("f100mafit_01,BODY=f100mafitlgt_01")),
            "0x44afc0 -> 0x409315 must initialize derived formal row 30 on clone, got: {rows:?}"
        );
        assert!(rows.get(&33).is_some_and(|s| s.starts_with("w100mafit_01")));
    }

    // 4. P2 #4: Empty suit scan (only filtered `suit-` entries) is NOT cached
    // permanently (`0x40922f`), so a later `.bcf` load adding a real costume is found.
    {
        let (mut fx, _, _) = visitors();
        fx.words(SIM_FILE)[102] = 0;
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: SIM_GUID,
            id: 2,
            data: vec![0; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 0,
            stale: false,
        }));
        let sim_record = fx.world.neighbors.slots.len() as i16;
        let mut table = SuitTable::default();
        table.insert_name(b"suit-filtered".to_vec());
        fx.program.people.suit_table = table;
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some("b001fafit_01,BODY=b".into()),
                head: None,
                gender: Some("female".into()),
                age: Some("27".into()),
                ..Default::default()
            },
        );
        {
            let p = fx
                .world
                .objects
                .get_mut(&SIM)
                .unwrap()
                .person
                .as_mut()
                .unwrap();
            p.data[65] = 1;
            p.data[58] = 27;
            p.data[8] = 39;
        }
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(
            fx.world.suit_scan_cache.is_none(),
            "0x40922f must not cache an empty scan permanently"
        );
        fx.world
            .runtime_added_suits
            .push("magicfafit_bluegenie".into());
        fx.program
            .people
            .eager_suits
            .insert("magicfafit_bluegenie".into());
        fx.program
            .people
            .head_suits
            .insert("magicfafit_bluegenie".into());
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert_eq!(
            fx.world.person_outfits[&SIM]
                .body
                .as_ref()
                .map(|b| b.suit.as_str()),
            Some("magicfafit_bluegenie")
        );
        assert!(fx.world.portraits.contains(&SIM_GUID));
    }

    // 5. P2 #6 & #7 & P3 #1..#4:
    // - Leading `$g` (`$gwork`) rejects `uwork` on male profile (`0x4726c5 -> 0x4727f1`);
    // - Workwear literal secondary suit (`CARR strings[4]`, `"HEAD_HAT"`) is byte-exact;
    // - Empty texture template matches `base_tex[17..]` (`"BODY=fresh"`);
    // - Generated body texture descriptor is capped at 63 bytes (`0x40e760`);
    // - `parse_row_descriptor` caps raw row at 255 bytes (`0x5874fa`);
    // - Windows-1252 scoring picks `f100mafit_€` (11 bytes) over `f100mafit_ab` (12 bytes).
    {
        let (mut fx, _, _) = visitors();
        fx.words(SIM_FILE)[102] = 0;
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: SIM_GUID,
            id: 2,
            data: vec![0; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 0,
            stale: false,
        }));
        let sim_record = fx.world.neighbors.slots.len() as i16;
        let mut table = SuitTable::default();
        for name in ["uwork", "tuwork", "f100mafit_\u{20ac}", "f100mafit_ab"] {
            table.insert_name(sims_formats::far::encode_name(name).unwrap());
        }
        fx.program.people.suit_table = table;
        for name in ["uwork", "tuwork", "head_hat"] {
            fx.program.people.eager_suits.insert(name.into());
            fx.program.people.head_suits.insert(name.into());
        }
        let long_tex = format!("t{}", "x".repeat(62));
        fx.program.people.textures = vec!["fresh".into(), long_tex];
        fx.program.careers = Some(
            vec![sims_vm::Career {
                id: 1,
                levels: vec![
                    Level {
                        values: [0; 21],
                        strings: [
                            "L0".into(),
                            "$gwork".into(),
                            String::new(),
                            String::new(),
                            "HEAD_HAT".into(),
                        ],
                    },
                    Level {
                        values: [0; 21],
                        strings: [
                            "L1".into(),
                            "t$gwork".into(),
                            String::new(),
                            "t".into(),
                            String::new(),
                        ],
                    },
                ],
                ..Default::default()
            }]
            .into(),
        );
        let long_row1 = format!("plain,BODY={}", "x".repeat(300));
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some("b001mafit_01,BODY=b001mafitlgtfresh".into()),
                head: None,
                gender: Some("male".into()),
                age: Some("27".into()),
                skin: Some("lgt".into()),
                suit_rows: BTreeMap::from([(15, long_row1)]),
                ..Default::default()
            },
        );
        {
            let p = fx
                .world
                .objects
                .get_mut(&SIM)
                .unwrap()
                .person
                .as_mut()
                .unwrap();
            p.data[65] = 0;
            p.data[58] = 27;
            p.data[56] = 1;
            p.data[57] = 0;
            p.data[8] = 3;
        }
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(
            !fx.world.portraits.contains(&SIM_GUID),
            "leading $gwork must reject uwork and HEAD_HAT must not fold to head_hat"
        );
        assert!(fx.world.person_outfits[&SIM].body_alt.is_none());
        assert_eq!(
            fx.world.person_outfits[&SIM]
                .workwear_cache
                .as_ref()
                .map(|c| c.body_tex.as_str()),
            Some("BODY=fresh"),
            "0x40e6dc must still match base-texture suffix when template is empty"
        );
        assert!(
            fx.world.made_outfits[&SIM_GUID]
                .get(&30)
                .is_some_and(|s| s.starts_with("f100mafit_\u{20ac},BODY=")),
            "0x472a25 must score by Windows-1252 byte length, got: {:?}",
            fx.world.made_outfits[&SIM_GUID].get(&30)
        );

        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[57] = 1;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        let body = fx.world.person_outfits[&SIM].body.as_ref().unwrap();
        assert_eq!(body.suit, "tuwork");
        assert_eq!(body.texture.len(), 63);
        assert!(body.texture.starts_with("BODY=tx"));
        assert!(fx.world.portraits.contains(&SIM_GUID));

        fx.program.people.eager_suits.insert("plain".into());
        fx.world.portraits.remove(&SIM_GUID);
        fx.world.generated_portrait_2002.clear();
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[8] = 1;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        let body = fx.world.person_outfits[&SIM].body.as_ref().unwrap();
        assert_eq!(body.suit, "plain");
        assert_eq!(body.texture.len(), 249);
    }
}

#[test]
fn round_21_old_rel_mnc_commit_empty_suit_freeze_pet_0x1f_and_p3_limits() {
    use sims_content::{ImportWardrobe, Profile, SuitTable};
    use sims_formats::career::Level;

    // 1. P2 #2: Old Relationship (opcode 24, `0x44d593`) does NOT populate
    // `[object + 0x128]`, so subsequent UI Effect Global 34 still traps.
    {
        let (mut fx, _, record) = visitors();
        fx.world.globals[34] = record;
        // Opcode 24 (Old Relationship): read (0), col 0, param 0, dir 0, flags 0 -> UI Effect Global 34
        fx.add(
            LAMP_FILE,
            4099,
            tree(vec![
                ins(24, 1, 1, [0, 0, 0, 0, 0, 0, 0, 0]),
                ins(
                    34,
                    RETURN_TRUE,
                    RETURN_FALSE,
                    [1, scope::GLOBAL, 34, 0, 1, 0, 0, 0],
                ),
            ]),
        );
        assert!(
            fx.run_with(LAMP, 4099, 0, &[0], 100).is_err(),
            "Old Relationship (opcode 24) must leave scratch_ptr_set unset so Global 34 traps"
        );
        assert!(!fx.world.scratch_ptrs.has(LAMP, sims_sim::SCRATCH_PTR_SET));
    }

    // 2. P2 #4: Make New Character final commit (`0x44b185` -> `0x40a588` ->
    // `0x40af5b`) regenerates rows 30..=34 and rows 15, 16, 27 for the clone's
    // NEW gender/age/skin rather than keeping the template's original male rows.
    {
        const TEMPLATE_PERSON: u32 = 0x7fd9_6b54;
        let (mut fx, _, _) = visitors();
        let tpl_file = fx.add_type(TEMPLATE_PERSON, 2, 4096, 4097);
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: TEMPLATE_PERSON,
            id: 2,
            data: vec![0; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 0,
            stale: false,
        }));
        fx.add(
            tpl_file,
            4096,
            tree(vec![assign(
                scope::MY_DATA,
                4,
                scope::LITERAL,
                1,
                RETURN_TRUE,
            )]),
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
        fx.program.people.profiles.insert(
            TEMPLATE_PERSON,
            Profile {
                body: Some("b001mafit_01,BODY=b001mafitlgt_01".into()),
                head: Some("c001ma_01,HEAD-HEAD=c001malgt_01".into()),
                gender: Some("male".into()), // template is male!
                age: Some("27".into()),
                skin: Some("lgt".into()),
                tones: vec!["lgt".into()],
                ..Default::default()
            },
        );
        let mut table = SuitTable::default();
        for name in [
            "b001fafit_01",
            "c001fa_01",
            "f100mafit_01",
            "s100mafit_01",
            "l100mafit_01",
            "w100mafit_01",
            "h501mafit_01",
            "f100fafit_01",
            "s100fafit_01",
            "l100fafit_01",
            "w100fafit_01",
            "h501fafit_01",
            "nffit_01",
            "fffit_01",
        ] {
            table.insert_name(name.into());
        }
        fx.program.people.suit_table = table;
        fx.program.people.textures = vec![
            "b001fafitlgt_01".into(),
            "c001falgt_01".into(),
            "f100mafitlgt_01".into(),
            "s100mafitlgt_01".into(),
            "l100mafitlgt_01".into(),
            "w100mafitlgt_01".into(),
            "h501mafitlgt_01".into(),
            "f100fafitlgt_01".into(),
            "s100fafitlgt_01".into(),
            "l100fafitlgt_01".into(),
            "w100fafitlgt_01".into(),
            "h501fafitlgt_01".into(),
            "nffitlgt_01".into(),
            "uffitlgt_01".into(),
            "fffitlgt_01".into(),
        ];
        fx.program.ordered_wardrobe = Some(Ok(ImportWardrobe::from_ordered_names(
            vec![],
            fx.program
                .people
                .textures
                .iter()
                .map(|s| s.as_bytes().to_vec())
                .collect(),
        )));
        // Create FEMALE adult (sex=1, age=27, skin=0) from MALE template:
        fx.add(
            SIM_FILE,
            4098,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, 27, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 1, 3),
                ins(19, 4, RETURN_FALSE, [0, 1, 2, 0, 0, 0, 0, 0]),
                assign(scope::GLOBAL, 36, scope::STACK_OBJECT, 0, RETURN_TRUE),
            ]),
        );
        assert_eq!(fx.run_with(SIM, 4098, 0, &[], 1000), Ok(true));
        let made_guid = fx.world.neighbors.get(fx.world.globals[36]).unwrap().guid;
        let rows = &fx.world.made_outfits[&made_guid];
        assert!(
            rows.get(&30)
                .is_some_and(|s| s.starts_with("f100fafit_01,BODY=f100fafitlgt_01")),
            "0x40a588 must regenerate formal row 30 for new female clone, got: {rows:?}"
        );
        assert!(
            rows.get(&33)
                .is_some_and(|s| s.starts_with("w100fafit_01,BODY=w100fafitlgt_01")),
            "0x40a588 must regenerate winter row 33 for new female clone, got: {rows:?}"
        );
        assert!(
            rows.get(&15)
                .is_some_and(|s| s.starts_with("nffit_01,BODY=nffitlgt_01")),
            "0x40af5b must rebuild naked row 15 for new female clone, got: {rows:?}"
        );
    }

    // 3. P2 #5: Empty workwear suit template still invokes `0x40922f` at `0x40e60e`,
    // freezing `world.suit_scan_cache` so later `.bcf` registrations are excluded.
    {
        let (mut fx, _, _) = visitors();
        fx.words(SIM_FILE)[102] = 0;
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: SIM_GUID,
            id: 2,
            data: vec![0; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 0,
            stale: false,
        }));
        let sim_record = fx.world.neighbors.slots.len() as i16;
        let mut table = SuitTable::default();
        table.insert_name(b"existing_suit".to_vec());
        fx.program.people.suit_table = table;
        fx.program.careers = Some(
            vec![sims_vm::Career {
                id: 1,
                levels: vec![Level {
                    values: [0; 21],
                    strings: [
                        "L0".into(),
                        String::new(), // empty workwear suit template!
                        String::new(),
                        String::new(),
                        String::new(),
                    ],
                }],
                ..Default::default()
            }]
            .into(),
        );
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: None, // empty row 1 so init_clothing_rows returns early
                head: None,
                gender: Some("male".into()),
                age: Some("27".into()),
                ..Default::default()
            },
        );
        {
            let p = fx
                .world
                .objects
                .get_mut(&SIM)
                .unwrap()
                .person
                .as_mut()
                .unwrap();
            p.data[65] = 0;
            p.data[58] = 27;
            p.data[56] = 1;
            p.data[57] = 0;
            p.data[8] = 3;
        }
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(
            fx.world.suit_scan_cache.is_some(),
            "0x40e60e must call 0x40922f and freeze suit_scan_cache even on empty template"
        );
    }

    // 4. P2 #6: Pet creation (`0x44b126` -> `0x4e8c5d(index, 0x1f, 1)`) renders
    // bit 0x01 (persisting BMP_ 2002), then runs additional forced dresses that
    // clear `world.portraits` via `0x58d4e1 -> 0x4eb0cc -> 0x4e897e` when the
    // pet's head slot is empty (body-mounted HEAD mesh).
    {
        const TEMPLATE_DOG: u32 = 0x4a70_df92;
        let (mut fx, _, _) = visitors();
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        fx.program.expansions = 0x20;
        let pet_file = fx.add_type(TEMPLATE_DOG, 2, 4096, 4097);
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: TEMPLATE_DOG,
            id: 2,
            data: vec![0; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 0,
            stale: false,
        }));
        fx.add(
            pet_file,
            4096,
            tree(vec![
                assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
                assign(scope::MY_DATA, 42, scope::LITERAL, 2, RETURN_TRUE),
            ]),
        );
        fx.add(
            pet_file,
            4097,
            tree(vec![
                assign(scope::PARAMETERS, 0, scope::LITERAL, 10, 1),
                ins(0, 0, 0, [0; 8]),
            ]),
        );
        equip(&mut fx, TEMPLATE_DOG, "dog", 12);
        fx.program
            .people
            .profiles
            .get_mut(&TEMPLATE_DOG)
            .unwrap()
            .tones = vec!["lgt".into()];
        fx.program.people.eager_suits.insert("b001dog_01".into());
        fx.program.people.head_suits.insert("b001dog_01".into());
        fx.program.wardrobe = Some(Wardrobe {
            suits: ["b001dog_01".into()].into(),
            textures: ["b001dog_01.bmp".into()].into(),
            errors: BTreeMap::new(),
        });
        fx.add(
            SIM_FILE,
            4098,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, 27, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
                ins(19, 4, RETURN_FALSE, [0, 1, 2, 1, 0, 0, 0, 0]),
                assign(scope::GLOBAL, 36, scope::STACK_OBJECT, 0, RETURN_TRUE),
            ]),
        );
        assert_eq!(fx.run_with(SIM, 4098, 0, &[], 1000), Ok(true));
        let pet_guid = fx.world.neighbors.get(fx.world.globals[36]).unwrap().guid;
        let pet_file_num = fx.world.characters.made[&pet_guid].file;
        assert!(
            fx.world
                .generated_portrait_2002
                .contains(&sims_sim::PortraitFile::Made(pet_file_num)),
            "bit 0x01 must still persist BMP_ 2002 for body-mounted HEAD pet"
        );
        assert!(
            !fx.world.portraits.contains(&pet_guid),
            "later passes in 0x4e8c5d(index, 0x1f, 1) must clear cache via 0x58d4e1 -> 0x4e897e when head slot is empty"
        );
    }

    // 5. P3 #2, #3, #4, #5, #6, #7, #8:
    // - 63-byte base_tex cap before `[17..]` suffix (`0x472ed2`);
    // - 255-byte head texture destination (`0x58c7c9`);
    // - 63-byte CARR secondary suit cap (`0x45ef75`);
    // - Windows-1252 byte offset `6..9` for body_type (`b00émafat` -> `fat`);
    // - Windows-1252 bytes `0x81/0x8d/0x8f/0x90/0x9d` stay 1 byte;
    // - 15-byte age buffer cap (`"               18"` -> child in `0x40cbdd`);
    // - Decoded zero-bone skeleton (`scales: vec![vec![]], bones: vec![]`) returns false!
    {
        let (mut fx, _, _) = visitors();
        fx.words(SIM_FILE)[102] = 0;
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: SIM_GUID,
            id: 2,
            data: vec![0; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 0,
            stale: false,
        }));
        let sim_record = fx.world.neighbors.slots.len() as i16;
        let long_sec = format!("{}_tail", "s".repeat(63));
        let sec_63 = "s".repeat(63);
        let long_head_tex = format!("cmagicmafat_donkey_{}", "y".repeat(44)); // 63 bytes -> HEAD-HEAD= + 63 = 73 bytes
        let mut table = SuitTable::default();
        for name in [
            "cmagicmafat_donkey",
            "f100mafat_01",
            "s100mcchd_01",
            "w100mcchd_01",
            "mwork_fat",
            "mwork_\u{0081}",
        ] {
            table.insert_name(name.chars().map(|c| c as u8).collect::<Vec<u8>>());
        }
        fx.program.people.suit_table = table;
        fx.program.people.eager_suits.insert(sec_63.clone());
        fx.program.people.eager_suits.insert("mwork_fat".into());
        fx.program
            .people
            .eager_suits
            .insert("cmagicmafat_donkey".into());
        fx.program
            .people
            .head_suits
            .insert("cmagicmafat_donkey".into());
        fx.program.people.textures = vec![
            format!("t{}", "z".repeat(46)), // matches 63-byte capped suffix (46 bytes)
            long_head_tex.clone(),
        ];
        fx.program.careers = Some(
            vec![sims_vm::Career {
                id: 1,
                levels: vec![Level {
                    values: [0; 21],
                    strings: [
                        "L0".into(),
                        "mwork_$b".into(),
                        String::new(),
                        "t".into(),
                        long_sec,
                    ],
                }],
                ..Default::default()
            }]
            .into(),
        );
        // Body suit `b00émafat`: UTF-8 offset 6..9 would be `afa`, cp1252 offset 6..9 is `fat`!
        // Age `"               18"` (15 spaces + "18"): 15-byte cap at `0x40cbdd` -> child (`"ADDED"` on row 30)!
        // Base tex: 17-byte prefix + 46 `'z'` + `"extra"`: 63-byte cap drops `"extra"` so `t` + 46 `'z'` matches!
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some(format!(
                    "b00\u{00e9}mafat,BODY=b001mafatlgt{}extra",
                    "z".repeat(46)
                )),
                head: None,
                gender: Some("male".into()),
                age: Some("               18".into()),
                skin: Some("lgt".into()),
                ..Default::default()
            },
        );
        {
            let p = fx
                .world
                .objects
                .get_mut(&SIM)
                .unwrap()
                .person
                .as_mut()
                .unwrap();
            p.data[65] = 0;
            p.data[58] = 27;
            p.data[56] = 1;
            p.data[57] = 0;
            p.data[8] = 3; // workwear
        }
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        let outfit = &fx.world.person_outfits[&SIM];
        assert_eq!(
            outfit.body.as_ref().map(|b| b.suit.as_str()),
            Some("mwork_fat"),
            "cp1252 offset 6..9 of b00émafat must be fat"
        );
        assert_eq!(
            outfit.body_alt.as_ref().map(|b| b.suit.as_str()),
            Some(sec_63.as_str()),
            "0x45ef75 must cap CARR secondary suit at 63 bytes"
        );
        assert_eq!(
            outfit.body.as_ref().map(|b| b.texture.as_str()),
            Some(format!("BODY=t{}", "z".repeat(46)).as_str()),
            "0x472ed2 must cap base_tex to 63 bytes before slicing [17..]"
        );
        assert_eq!(
            fx.world.made_outfits[&SIM_GUID]
                .get(&30)
                .map(String::as_str),
            Some("ADDED"),
            "0x40cbdd 15-byte age cap must treat 15 spaces + 18 as child"
        );

        // Suit 57 (Donkey Head) -> head texture keeps full 73-byte `HEAD-HEAD=` + 63-byte stem (`0x58c7c9`).
        fx.world.portraits.remove(&SIM_GUID);
        fx.world.generated_portrait_2002.clear();
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[8] = 57;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert_eq!(
            fx.world.person_outfits[&SIM]
                .head
                .as_ref()
                .map(|b| b.texture.len()),
            Some("HEAD-HEAD=".len() + long_head_tex.len()),
            "0x58c7c9 head texture must allow up to 255 bytes (not 63)"
        );
        assert!(fx.world.portraits.contains(&SIM_GUID));

        // Decoded zero-bone skeleton (`scales: vec![vec![]], bones: vec![]`) must NOT render portrait!
        fx.world.portraits.remove(&SIM_GUID);
        fx.world.generated_portrait_2002.clear();
        fx.program.people.skeletons.insert(
            SIM_GUID,
            sims_content::Skeleton {
                name: "empty_rig".into(),
                file: "empty.bcf".into(),
                place: 0,
                scales: vec![vec![]],
                bones: Vec::new(),
            },
        );
        fx.program
            .people
            .skeleton_names
            .insert(SIM_GUID, "empty_rig".into());
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(
            !fx.world.portraits.contains(&SIM_GUID),
            "decoded zero-bone skeleton has no HEAD bone and must fail portrait render"
        );
    }
}
