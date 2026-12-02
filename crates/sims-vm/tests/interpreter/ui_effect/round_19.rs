//! Round 19: global 34's stale refresh, textures, clothing and workwear.

use super::*;

#[test]
fn round_19_global34_stale_refresh_mummy_hashtable_textures_clothing_workwear_npc_and_exact_saved()
{
    use sims_content::{Profile, SuitTable};
    use sims_formats::career::Level;
    use sims_formats::saved_objects::Accessory;

    // 1. P2 #1: Global 34 traps on a fresh object (`[object + 0x128] == NULL`),
    // but succeeds returning `globals[34]` after `Random Number` (`0x451e8d`)
    // populates `scratch_ptr_set`.
    {
        let (mut fx, _, record) = visitors();
        fx.world.globals[34] = record;
        assert!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::GLOBAL, 34, 1).is_err(),
            "fresh object must trap on Global 34"
        );
        // Run Random Number (op 8): dest = temp 0 (scope 8, idx 0), range = literal 1 (scope 7, idx 1).
        fx.add(
            LAMP_FILE,
            4099,
            tree(vec![
                ins(8, 1, RETURN_FALSE, [0, 0, 8, 0, 1, 0, 7, 0]),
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
        assert_eq!(fx.run_with(LAMP, 4099, 0, &[], 100), Ok(true));
        assert!(fx.world.scratch_ptrs.has(LAMP, sims_sim::SCRATCH_PTR_SET));
        assert!(fx.world.portraits.contains(&WIDGET));
    }

    // 2. P2 #2: Stale appearance refresh (`0x5888d3`) detaches slots, dresses
    // BEFORE reloading profile words (observing pre-reload data[65] & suit),
    // clears `person.accessories` + `outfit.accessories`, and resets
    // `last_dressed[0..2]` to `-1`.
    {
        let (mut fx, _, _) = visitors();
        fx.words(SIM_FILE)[102] = 0;
        fx.program.people.eager_suits.insert("pre_body".into());
        fx.program
            .people
            .indexed_suits
            .insert("pre_suit_lazy".into(), Ok("pre.bcf".into()));
        fx.program.people.indexed_suit_catalogs.insert(
            "pre.bcf".into(),
            (vec![("pre_suit_lazy".into(), true)], None),
        );
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some("pre_body,BODY=b".into()),
                head: None,
                gender: Some("female".into()),
                age: Some("27".into()),
                suit_rows: BTreeMap::from([(16, "pre_suit_lazy,BODY=s".into())]),
                ..Default::default()
            },
        );
        let p = fx
            .world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        p.data[65] = 0; // pre-reload: male; profile says female (1)
        p.data[8] = 2; // swim -> binds pre_suit_lazy during 0x588930
        p.data[22] = 7;
        p.data[23] = 9;
        p.accessories.push(Accessory {
            name: "stale_acc".into(),
            binding: String::new(),
        });
        fx.world.objects.get_mut(&SIM).unwrap().position = [32, 32, 0];
        fx.world.size = 16;
        // Leave animator at LOADED (`profile_stale: true`) and call draw_frame:
        // Step 1 runs 0x5888d3 (clears accessories, dresses pre_suit_lazy, reloads
        // gender=1/hands=0, resets last_dressed[0..2]=-1); step 2 runs 0x58a178(0).
        sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream)
            .draw_frame(&mut fx.world, 0)
            .expect("draw_frame");
        let p = fx.world.objects[&SIM].person.as_ref().unwrap();
        assert_eq!(p.data[65], 1);
        assert_eq!(p.data[22], 0);
        assert_eq!(p.data[23], 0);
        assert!(p.accessories.is_empty());
        assert!(fx.world.person_outfits[&SIM].accessories.is_empty());
        assert!(fx.world.loaded_indexed_suits.contains_key("pre_suit_lazy"));
    }

    // 3. P2 #3: Mummy suits 55 & 56 clear live `data[22]` & `data[23]`, and
    // variant 3 binds `nohandl`/`nohandr` BEFORE `0x40e5ce`.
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
        fx.program.people.eager_suits.insert("nohandl".into());
        fx.program.people.eager_suits.insert("nohandr".into());
        fx.program.people.head_suits.insert("nohandl".into());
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
            p.data[8] = 55;
            p.data[21] = 3; // mummy variant 3 -> nohandl / nohandr
            p.data[22] = 4;
            p.data[23] = 5;
        }
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        let p = fx.world.objects[&SIM].person.as_ref().unwrap();
        assert_eq!(p.data[22], 0);
        assert_eq!(p.data[23], 0);
        let outfit = &fx.world.person_outfits[&SIM];
        assert_eq!(
            outfit
                .extra_left
                .as_ref()
                .map(|b| (b.suit.as_str(), b.texture.as_str())),
            Some(("nohandl", "nohand"))
        );
        assert_eq!(
            outfit
                .extra_right
                .as_ref()
                .map(|b| (b.suit.as_str(), b.texture.as_str())),
            Some(("nohandr", "nohand"))
        );
        assert!(fx.world.portraits.contains(&SIM_GUID));
    }

    // 4. P2 #4, #5, #6:
    // - `SuitTable` (`0x409255`) walk order chooses hash-bucket winner (not
    //   alphabetical) and caches on first call (`suit_scan_cache`);
    // - `0x40e674` fuzzy texture matching formats `"BODY={best}"` with
    //   `0x40b75a` suffix tiebreak and returns `""` on miss;
    // - `$g` hand template (`0x40e856`, suit 39 Blue Genie) prepends `"HAND="`;
    // - `0x409315` initializes rows 30..=34 into `World::made_outfits` (and
    //   child `"ADDED"` on rows 30 & 34).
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
        // Two equal-score suits for `Magic$gAFit_BlueGenie` (suit 39 = Blue Genie).
        // Insert both into `SuitTable` so we can verify `SuitTable::scan_names` order wins!
        let mut table = SuitTable::default();
        for name in [
            "magicfafit_bluegenie_a",
            "magicfafit_bluegenie_z",
            "f100fafit_01",
            "s100fafit_01",
            "l100fafit_01",
            "w100fafit_01",
            "h501fafit_01",
        ] {
            table.insert_name(name.into());
        }
        let first_genie = table
            .scan_names()
            .into_iter()
            .find(|s| s.starts_with("magicfafit_bluegenie_"))
            .unwrap();
        fx.program.people.suit_table = table;
        for name in [
            "magicfafit_bluegenie_a",
            "magicfafit_bluegenie_z",
            "hmlo",
            "hmro",
            "f100fafit_01",
            "s100fafit_01",
            "l100fafit_01",
            "w100fafit_01",
            "h501fafit_01",
        ] {
            fx.program.people.eager_suits.insert(name.into());
        }
        fx.program.people.head_suits.insert(first_genie.clone());
        // Add two matching textures differing by suffix `_suf` (`0x40b75a`).
        fx.program.people.textures = vec![
            "bmagicfafit_bluegenie_other".into(),
            "bmagicfafit_bluegenie_suf".into(),
        ];
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                // `BODY=` (5) + 12 chars (`b001fafitlgt`) + `_suf` -> base_tex[17..] == "_suf"
                body: Some("b001fafit_01,BODY=b001fafitlgt_suf".into()),
                head: None,
                gender: Some("female".into()),
                age: Some("27".into()),
                skin: Some("lgt".into()),
                tones: vec!["".into(), "lgt".into()],
                suit_rows: BTreeMap::from([
                    (19, "hmlo,HAND=old".into()),
                    (20, "hmro,HAND=old".into()),
                ]),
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
            p.data[22] = 1; // point hand gesture -> row 19, `$h` -> 'P'
            p.data[23] = 1; // row 20 so 0x58d72e binds both hands
            p.data[8] = 39; // Blue Genie (uses $g in hand template -> "HAND=HfAP_BlueGenie")
        }
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        let outfit = &fx.world.person_outfits[&SIM];
        assert_eq!(
            outfit.body.as_ref().map(|b| b.suit.as_str()),
            Some(first_genie.as_str()),
            "0x40e5ce must follow native cTSHashMap scan order"
        );
        assert_eq!(
            outfit.body.as_ref().map(|b| b.texture.as_str()),
            Some("BODY=bmagicfafit_bluegenie_suf"),
            "0x40e674 must match texture with 0x40b75a suffix tiebreak and BODY= prefix"
        );
        assert_eq!(
            outfit
                .extra_left
                .as_ref()
                .map(|b| (b.suit.as_str(), b.texture.as_str())),
            Some(("hmlo", "HAND=HfAP_BlueGenie")),
            "0x40e856 must prepend HAND= when expanding $g hand template"
        );
        assert!(fx.world.suit_scan_cache.is_some());
        let rows = &fx.world.made_outfits[&SIM_GUID];
        assert!(rows.get(&30).is_some_and(|s| s.starts_with("f100fafit_01")));
        assert!(rows.get(&31).is_some_and(|s| s.starts_with("s100fafit_01")));
        assert!(rows.get(&32).is_some_and(|s| s.starts_with("l100fafit_01")));
        assert!(rows.get(&33).is_some_and(|s| s.starts_with("w100fafit_01")));
        assert!(rows.get(&34).is_some_and(|s| s.starts_with("h501fafit_01")));
    }

    // 5. P2 #7: Workwear (`0x45ee5f`) picks `strings[2]` vs `strings[1]` from
    // live `data[65] & 1` (ignoring profile gender) and caches by `(job_type, job_level)`.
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
        table.insert_name("work_male_suit".into());
        table.insert_name("work_female_suit".into());
        fx.program.people.suit_table = table;
        fx.program
            .people
            .eager_suits
            .insert("work_male_suit".into());
        fx.program
            .people
            .eager_suits
            .insert("work_female_suit".into());
        fx.program
            .people
            .head_suits
            .insert("work_female_suit".into());
        fx.program.careers = Some(
            vec![sims_vm::Career {
                id: 1,
                levels: vec![
                    Level {
                        values: [0; 21],
                        strings: [
                            "L0".into(),
                            "work_male_suit".into(),
                            "work_female_suit".into(),
                            String::new(),
                            String::new(),
                        ],
                    },
                    Level {
                        values: [0; 21],
                        strings: [
                            "L1".into(),
                            "work_male_suit".into(),
                            "work_female_suit".into(),
                            String::new(),
                            String::new(),
                        ],
                    },
                ],
                ..Default::default()
            }]
            .into(),
        );
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some("b001mafit_01,BODY=b".into()),
                head: None,
                gender: Some("male".into()), // profile says male!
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
            p.data[65] = 1; // live word 65 says female -> picks strings[2] ("work_female_suit")
            p.data[58] = 27;
            p.data[56] = 1; // job_type
            p.data[57] = 0; // job_level
            p.data[8] = 3; // workwear
        }
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert_eq!(
            fx.world.person_outfits[&SIM]
                .body
                .as_ref()
                .map(|b| b.suit.as_str()),
            Some("work_female_suit")
        );
        // Flip live gender back to 0 while keeping same (job_type=1, job_level=0):
        // cache hit MUST reuse `work_female_suit`!
        fx.world.portraits.remove(&SIM_GUID);
        fx.world.generated_portrait_2002.clear();
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[65] = 0;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert_eq!(
            fx.world.person_outfits[&SIM]
                .body
                .as_ref()
                .map(|b| b.suit.as_str()),
            Some("work_female_suit"),
            "0x45ee5f must reuse cached workwear when (job_type, job_level) is unchanged"
        );
        // Changing job_level to 1 invalidates the cache and picks male `strings[1]`.
        fx.world.portraits.remove(&SIM_GUID);
        fx.world.generated_portrait_2002.clear();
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
        assert_eq!(
            fx.world.person_outfits[&SIM]
                .body
                .as_ref()
                .map(|b| b.suit.as_str()),
            Some("work_male_suit")
        );
    }

    // 6. P2 #8: Positive NPC suit (`def_flags & 8`, `raw_suit > 0`) repeat guard
    // (`0x58a224`) skips rebinding when `last_dressed[0] == raw_suit` even when
    // `force == true`.
    {
        let (mut fx, _, _) = visitors();
        fx.words(SIM_FILE)[102] = 8;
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
        fx.program.people.eager_suits.insert("npc_first".into());
        fx.program.people.head_suits.insert("npc_first".into());
        fx.program.people.eager_suits.insert("npc_second".into());
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                suit_rows: BTreeMap::from([(15, "npc_first,BODY=1".into())]),
                ..Default::default()
            },
        );
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[8] = 15;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(fx.world.portraits.contains(&SIM_GUID));
        // Now change row 15 to `npc_second` (no HEAD) while keeping `data[8] == 15`:
        // `0x58a224` must skip rebinding even on forced render!
        fx.world.portraits.remove(&SIM_GUID);
        fx.world.generated_portrait_2002.clear();
        fx.program
            .people
            .profiles
            .get_mut(&SIM_GUID)
            .unwrap()
            .suit_rows
            .insert(15, "npc_second,BODY=2".into());
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert_eq!(
            fx.world.person_outfits[&SIM]
                .body
                .as_ref()
                .map(|b| b.suit.as_str()),
            Some("npc_first"),
            "0x58a224 must skip rebinding repeat positive NPC suit even when forced"
        );
    }

    // 7. P2 #9 & #10: Saved-house Pass 2 (`0x591af3`, `0x591bf3`) uses
    // byte-exact lookup, and an accessory whose bind missed does NOT count as
    // worn for portrait rendering even if registered later.
    {
        let (mut fx, _, _) = visitors();
        fx.words(SIM_FILE)[102] = 0;
        let skel = sims_content::Skeleton {
            name: "adult".into(),
            file: "adult.bcf".into(),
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
            .insert(SIM_GUID, "adult".into());
        fx.program.people.eager_suits.insert("saved_head".into());
        fx.program.people.head_suits.insert("saved_head".into());
        let mut p = person();
        p.appearance[8] = "Saved_Head".into(); // mixed case must NOT match "saved_head"
        p.accessories.push(Accessory {
            name: "late_head_acc".into(),
            binding: String::new(),
        });
        let inst = sims_formats::saved_objects::Instance {
            id: 1,
            type_id: 0,
            guid: SIM_GUID,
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
            guid: SIM_GUID,
            id: 1,
            data: vec![20; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 1,
            stale: false,
        }));
        fx.interpreter()
            .read_objects(&mut world, &saved, &fx.program.people)
            .expect("saved read");
        assert!(
            world.person_outfits[&1].head.is_none(),
            "0x591af3 must compare saved appearance names byte-exact"
        );
        assert!(
            world.person_outfits[&1].accessories.is_empty(),
            "0x591bf3 must not mark an unresolved saved accessory as bound"
        );
    }

    // 8. P2 #11: Raw row presence check before descriptor parsing (`0x58a733`):
    // non-empty row 30 `",BODY=x"` takes the row-30 branch (empty suit ->
    // `0x58d494` fallback to row 1), NOT falling back to row 27.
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
        fx.program.people.eager_suits.insert("row1_body".into());
        fx.program.people.eager_suits.insert("row27_head".into());
        fx.program.people.head_suits.insert("row27_head".into());
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some("row1_body,BODY=1".into()),
                head: None,
                age: Some("27".into()),
                suit_rows: BTreeMap::from([
                    (27, "row27_head,BODY=27".into()),
                    (30, ",BODY=x".into()), // raw row 30 is non-empty, parsed suit is ""
                ]),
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
            p.data[8] = 4; // formal
        }
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert_eq!(
            fx.world.person_outfits[&SIM]
                .body
                .as_ref()
                .map(|b| b.suit.as_str()),
            Some("row1_body"),
            "non-empty raw row 30 must take row-30 branch and fall back to row 1 (0x58d494), not row 27"
        );
        assert!(!fx.world.portraits.contains(&SIM_GUID));
    }

    // 9. P3 #1: Shared Dialog portrait path (`dialog.rs:403`) labels
    // "a dialog's portrait" instead of "UI Effect's portrait".
    {
        let (mut fx, file, record) = visitors();
        // Two rooms so `data[40] = 0x400` marks a different room depending on
        // which tile the missing `view_centre` selects.
        fx.world.rooms.rooms.insert(2, Default::default());
        for a in 3..6 {
            for b in 1..5 {
                fx.world.rooms.map[0][a * 64 + b] = 2;
            }
        }
        fx.add(
            file,
            4096,
            tree(vec![
                assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
                assign(scope::MY_DATA, 42, scope::LITERAL, 2, 2),
                assign(scope::MY_DATA, 40, scope::LITERAL, 0x400, RETURN_TRUE),
            ]),
        );
        fx.add(
            LAMP_FILE,
            4098,
            tree(vec![
                assign(scope::STACK_OBJECT, 0, scope::LITERAL, record, 1),
                ins(36, RETURN_TRUE, RETURN_FALSE, [0, 0, 0, 0, 0, 0, 0, 5]),
            ]),
        );
        let err = fx
            .run_with(LAMP, 4098, 0, &[], 100)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("a dialog's portrait") && !err.contains("UI Effect's portrait"),
            "expected dialog label on shared portrait diagnostic, got: {err}"
        );
    }
}
