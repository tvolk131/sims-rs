//! Rounds 16 and 17: unified BCF lazy loads, dress-time accessories,
//! appearance BCF and the RNG.

use super::*;

#[test]
fn round_16_unified_bcf_lazy_loads_dress_time_accessories_pet_reset_formal_extras_and_dialog_refusal()
 {
    use sims_content::{Bone, Profile, Skeleton};
    const MY_PERSON_DATA: u8 = 18;
    const STACK_OBJECT_PERSON_DATA: u8 = 19;
    const TEMPLATE_PERSON: u32 = 0x7fd9_6b54;
    const TEMPLATE_DOG: u32 = 0x4a70_df92;
    let mk_skel =
        |name: &str, file: &str, place: usize, scales: Vec<Vec<i32>>, bones: Vec<Bone>| Skeleton {
            name: name.to_owned(),
            file: file.to_owned(),
            place,
            scales,
            bones,
        };

    // 1. P2 #1 & #2 & #3: Unified `.bcf` lazy load populates BOTH skeletons
    // AND appearances; failed decode marks the appearance attempted (`0x5a3965`)
    // so later catalogs cannot overwrite it; Change Suit (opcode 6) resolves
    // `.ndx` accessories at dress time (`0x58d903`); and a HEAD-binding head
    // row does NOT skip resolving the body suit.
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
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[65] = 0;

        // Mixed catalog `mixed.bcf` defines skeleton `shared_rig` (scale 7) AND
        // appearance `shared_acc` (HEAD=true) AND `sib_body` (HEAD=true).
        // `broken.bcf` stops decoding with an error before defining `broken_suit`.
        fx.program
            .people
            .indexed_skeletons
            .insert("shared_rig".into(), Ok("other_rig.bcf".into()));
        fx.program
            .people
            .indexed_suits
            .insert("shared_acc".into(), Ok("mixed.bcf".into()));
        fx.program
            .people
            .indexed_suits
            .insert("sib_body".into(), Ok("other_body.bcf".into()));
        fx.program
            .people
            .indexed_suits
            .insert("broken_suit".into(), Ok("broken.bcf".into()));
        fx.program.people.indexed_catalogs.insert(
            "mixed.bcf".into(),
            (
                vec![mk_skel("shared_rig", "mixed.bcf", 0, vec![vec![7]], vec![])],
                None,
            ),
        );
        fx.program.people.indexed_catalogs.insert(
            "other_rig.bcf".into(),
            (
                vec![mk_skel(
                    "shared_rig",
                    "other_rig.bcf",
                    0,
                    vec![vec![9]],
                    vec![],
                )],
                None,
            ),
        );
        fx.program.people.indexed_suit_catalogs.insert(
            "mixed.bcf".into(),
            (
                vec![
                    ("shared_acc".into(), true),
                    ("sib_body".into(), true),
                    ("broken_suit".into(), true),
                ],
                None,
            ),
        );
        fx.program.people.indexed_suit_catalogs.insert(
            "other_body.bcf".into(),
            (vec![("sib_body".into(), false)], None),
        );
        fx.program
            .people
            .indexed_suit_catalogs
            .insert("broken.bcf".into(), (Vec::new(), Some("corrupt".into())));
        fx.program
            .people
            .suit_errors
            .insert("broken.bcf".into(), "corrupt".into());

        // Attempt `broken_suit` via Change Suit -> traps on decode error AND
        // records `loaded_indexed_suits["broken_suit"] = None` (`0x5a3965`).
        fx.program
            .libraries
            .get_mut(&SIM_FILE)
            .unwrap()
            .strings
            .insert(304, vec!["broken_suit".into(), "shared_acc".into()]);
        fx.add(
            SIM_FILE,
            4098,
            tree(vec![ins(
                6,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 2, 0, 0, 0, 0, 0, 0],
            )]),
        );
        assert!(fx.run_with(SIM, 4098, 0, &[], 100).is_err());
        assert_eq!(
            fx.world.loaded_indexed_suits.get("broken_suit"),
            Some(&None)
        );

        // Now dress `shared_acc` via Change Suit (opcode 6): loads `mixed.bcf`
        // at dress time, populating BOTH `loaded_indexed_skeletons["shared_rig"]`
        // AND `loaded_indexed_suits["sib_body"]`, while leaving `broken_suit`
        // as `None` (`0x59f34c`)!
        fx.add(
            SIM_FILE,
            4099,
            tree(vec![ins(
                6,
                RETURN_TRUE,
                RETURN_FALSE,
                [1, 2, 0, 0, 0, 0, 0, 0],
            )]),
        );
        assert_eq!(fx.run_with(SIM, 4099, 0, &[], 100), Ok(true));
        assert_eq!(
            fx.world.loaded_indexed_skeletons.get("shared_rig"),
            Some(&Some("mixed.bcf".to_owned()))
        );
        assert_eq!(
            fx.world.loaded_indexed_suits.get("sib_body"),
            Some(&Some(true))
        );
        assert_eq!(
            fx.world.loaded_indexed_suits.get("broken_suit"),
            Some(&None),
            "0x5a3965 failed appearance must not be overwritten by later mixed.bcf"
        );

        // Non-short-circuiting outfit lookup: a Sim with an eager HEAD row
        // STILL resolves its indexed body suit `body_trigger` during portrait
        // rendering, populating `body_trigger.bcf`'s sibling `body_sib`.
        fx.program.people.eager_suits.insert("eager_head".into());
        fx.program.people.head_suits.insert("eager_head".into());
        fx.program
            .people
            .indexed_suits
            .insert("body_trigger".into(), Ok("body_trigger.bcf".into()));
        fx.program.people.indexed_suit_catalogs.insert(
            "body_trigger.bcf".into(),
            (
                vec![("body_trigger".into(), false), ("body_sib".into(), true)],
                None,
            ),
        );
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some("body_trigger,BODY=b".into()),
                head: Some("eager_head,HEAD-HEAD=h".into()),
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
            .data[8] = 0;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert_eq!(
            fx.world.loaded_indexed_suits.get("body_sib"),
            Some(&Some(true)),
            "HEAD-binding head row must not skip resolving the outfit body suit"
        );
    }

    // 2. P2 #4: Pet `data[8] = 0` mutation runs BEFORE skeleton HEAD bone check,
    // and definitions with `def_flags & 8 != 0` and negative suit do NOT reset
    // `person.data[8]` to 0.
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
        fx.program.people.skeletons.insert(
            SIM_GUID,
            mk_skel(
                "nohead_skel",
                "nohead.bcf",
                0,
                vec![vec![]],
                vec![Bone {
                    name: "PELVIS".into(),
                    parent: None,
                    translation: [0; 3],
                    rotation: [0, 0, 0, 1.0f32.to_bits()],
                    blends: false,
                }],
            ),
        );
        let person = fx
            .world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        person.data[65] = 2; // dogmale
        person.data[8] = 4;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(!fx.world.portraits.contains(&SIM_GUID));
        assert_eq!(
            fx.world.objects[&SIM].person.as_ref().unwrap().data[8],
            0,
            "0x4e7801 -> 0x58a2e5 must clear pet data[8] even when skeleton lacks HEAD bone"
        );

        // With def_flags & 8 set and negative suit: bypasses 0x58a2e5.
        fx.words(SIM_FILE)[102] = 8;
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[8] = -2;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert_eq!(
            fx.world.objects[&SIM].person.as_ref().unwrap().data[8],
            -2,
            "0x58a1e4 -> 0x58a1f8 must NOT reset data[8] when def_flags & 8 != 0 and suit <= 0"
        );
    }

    // 3. P2 #5: Adult formalwear with empty row 30 (`0x58a73e`) binds rows 28 &
    // 29 (`0x58d742`/`0x58d759`) ONLY when BOTH have non-empty suit names.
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
        fx.program.people.head_suits.insert("extra28_head".into());
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some("plain_body,BODY=b".into()),
                head: None,
                age: Some("27".into()),
                suit_rows: BTreeMap::from([
                    (27, "formal27_nohead,BODY=f".into()),
                    (28, "extra28_head,HEAD-HEAD=e".into()),
                    (29, "extra29_nohead,BODY=e".into()),
                ]),
                ..Default::default()
            },
        );
        let person = fx
            .world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        person.data[65] = 0;
        person.data[8] = 4;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(
            fx.world.portraits.contains(&SIM_GUID),
            "0x58a73e -> 0x58d742 must bind row 28 when row 30 is empty and both rows 28 & 29 are non-empty"
        );

        // Removing row 29 on a freshly dressed Sim makes `0x58d72e` skip BOTH rows 28 and 29!
        fx.world.portraits.remove(&SIM_GUID);
        fx.world.generated_portrait_2002.clear();
        fx.world.person_outfits.clear();
        fx.program
            .people
            .profiles
            .get_mut(&SIM_GUID)
            .unwrap()
            .suit_rows
            .remove(&29);
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(
            !fx.world.portraits.contains(&SIM_GUID),
            "0x58d72e must skip row 28 when row 29 is empty"
        );
    }

    // 4. P2 #6: Catalog Dialog without BMP_ 2002 handles refused pet (`0x4e969d`)
    // nonfatally instead of trapping.
    {
        let (mut fx, _, record) = visitors();
        fx.program.expansions = 0; // no Unleashed / Makin' Magic
        fx.program
            .people
            .skeleton_names
            .insert(WIDGET, "dog".into());
        fx.add(
            LAMP_FILE,
            4098,
            tree(vec![
                assign(scope::STACK_OBJECT, 0, scope::LITERAL, record, 1),
                ins(36, RETURN_TRUE, RETURN_FALSE, [0, 0, 0, 0, 0, 0, 0, 5]),
            ]),
        );
        assert_eq!(fx.run_with(LAMP, 4098, 0, &[], 100), Ok(true));
        assert!(!fx.world.portraits.contains(&WIDGET));
    }

    // 5. P2 #7: Pet creation (`0x40a5e2`) overwrites rows 30..=34 with "NONE",
    // and negative-age empty-list (`0x40ac57`) clears rows 15..=18 to "".
    {
        let (mut fx, _, _) = visitors();
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        fx.program.expansions = 0x20;
        let pet_file = fx.add_type(TEMPLATE_DOG, 2, 4096, 4097);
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
        let pet_rows = &fx.world.made_outfits[&pet_guid];
        for r in [2usize, 30, 31, 32, 33, 34] {
            assert_eq!(pet_rows.get(&r).map(String::as_str), Some("NONE"));
        }

        // Negative-age empty-list branch (`0x40ac57`): clears rows 1, 2, 15..=18.
        let tpl_file = fx.add_type(TEMPLATE_PERSON, 2, 4096, 4097);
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
            SIM_GUID,
            Profile {
                body: Some("b999fafit_miss,BODY=x".into()),
                head: Some("c999fa_miss,HEAD-HEAD=y".into()),
                gender: Some("female".into()),
                age: Some("27".into()),
                skin: Some("lgt".into()),
                ..Default::default()
            },
        );
        fx.add(
            SIM_FILE,
            4099,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, -1, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
                ins(19, 4, RETURN_FALSE, [0, 1, 2, 0, 0, 0, 0, 0]),
                assign(scope::GLOBAL, 36, scope::STACK_OBJECT, 0, RETURN_TRUE),
            ]),
        );
        assert_eq!(fx.run_with(SIM, 4099, 0, &[], 1000), Ok(true));
        let copy_guid = fx.world.neighbors.get(fx.world.globals[36]).unwrap().guid;
        let copy_rows = &fx.world.made_outfits[&copy_guid];
        for r in [1usize, 2, 17, 18] {
            assert_eq!(copy_rows.get(&r).map(String::as_str), Some(""));
        }
        // 0x40af51 -> 0x40af5b subsequently rebuilds rows 15, 16, 27.
        for r in [15usize, 16, 27] {
            assert_eq!(copy_rows.get(&r).map(String::as_str), Some(",BODY="));
        }
    }

    // 6. P3 #1: Writing stack-object person data from a non-person (`LAMP`)
    // must NOT insert `LAMP_GUID` into `dirty_portraits` (`0x4eb0eb` exits on
    // portrait-table miss).
    {
        let (mut fx, _, _) = visitors();
        fx.add(
            LAMP_FILE,
            4098,
            tree(vec![
                assign(scope::STACK_OBJECT, 0, scope::LITERAL, SIM as i16, 1),
                assign(STACK_OBJECT_PERSON_DATA, 68, scope::LITERAL, 1, RETURN_TRUE),
            ]),
        );
        assert_eq!(fx.run_with(LAMP, 4098, 0, &[], 100), Ok(true));
        assert!(
            !fx.world.dirty_portraits.contains(&LAMP_GUID),
            "0x4eb0eb must ignore non-person GUIDs not in the portrait table"
        );
        // Writing My Person Data[68] from a person (`SIM`) DOES dirty `SIM_GUID`.
        fx.add(
            SIM_FILE,
            4098,
            tree(vec![assign(
                MY_PERSON_DATA,
                68,
                scope::LITERAL,
                1,
                RETURN_TRUE,
            )]),
        );
        assert_eq!(fx.run_with(SIM, 4098, 0, &[], 100), Ok(true));
        assert!(fx.world.dirty_portraits.contains(&SIM_GUID));
    }
}

#[test]
fn round_17_appearance_bcf_rng_missing_outfit_retention_hand_extras_dirty_clear_and_household_pet()
{
    use sims_content::{Profile, Skeleton};
    let mk_skel = |name: &str, file: &str, place: usize, scales: Vec<Vec<i32>>| Skeleton {
        name: name.to_owned(),
        file: file.to_owned(),
        place,
        scales,
        bones: Vec::new(),
    };

    // 1. P2 #1: Appearance-triggered `.bcf` load draws CRT RNG for every
    // skeleton in that `.bcf` (`0x59f107` -> `0x598af7`) and records its file
    // in `world.skeleton_files` so later person construction draws only its own
    // copy (`0x598da3`).
    {
        let (mut fx, _, _) = visitors();
        fx.program
            .people
            .indexed_suits
            .insert("rng_acc".into(), Ok("rng_mixed.bcf".into()));
        fx.program.people.indexed_catalogs.insert(
            "rng_mixed.bcf".into(),
            (
                vec![mk_skel("rng_skel", "rng_mixed.bcf", 0, vec![vec![5]])],
                None,
            ),
        );
        fx.program.people.indexed_suit_catalogs.insert(
            "rng_mixed.bcf".into(),
            (vec![("rng_acc".into(), true)], None),
        );
        fx.program
            .libraries
            .get_mut(&SIM_FILE)
            .unwrap()
            .strings
            .insert(304, vec!["rng_acc".into()]);
        fx.add(
            SIM_FILE,
            4098,
            tree(vec![ins(
                6,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 2, 0, 0, 0, 0, 0, 0],
            )]),
        );
        let before_rng = fx.world.crt_rng.state();
        assert_eq!(fx.run_with(SIM, 4098, 0, &[], 100), Ok(true));
        assert!(
            fx.world.skeleton_files.contains("rng_mixed.bcf"),
            "0x59f107 must mark the mixed `.bcf` read when opened by an appearance"
        );
        assert_ne!(
            fx.world.crt_rng.state(),
            before_rng,
            "0x59f107 -> 0x598af7 must advance CRT RNG for the `.bcf`'s skeletons"
        );
    }

    // 2. P2 #3: Failed outfit lookup (`0x583576`) keeps the existing everyday
    // body attachment; NPC flag 0x08 with suit <= 0 (`0x58a1f8`) skips new
    // `.ndx` loads.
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
        fx.program
            .people
            .eager_suits
            .insert("everyday_head_body".into());
        fx.program
            .people
            .head_suits
            .insert("everyday_head_body".into());
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some("everyday_head_body,BODY=b".into()),
                head: None,
                suit_rows: BTreeMap::from([(16, "missing_swim_suit,BODY=s".into())]),
                ..Default::default()
            },
        );
        // First dress everyday (suit 0) so `everyday_head_body` is actually
        // bound in `person_outfits`, then switch to `missing_swim_suit` (suit 2):
        // 0x583576 miss must keep `everyday_head_body` attached.
        {
            let person = fx
                .world
                .objects
                .get_mut(&SIM)
                .unwrap()
                .person
                .as_mut()
                .unwrap();
            person.data[65] = 0;
            person.data[8] = 0;
        }
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        fx.world.portraits.remove(&SIM_GUID);
        fx.world.generated_portrait_2002.clear();
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[8] = 2; // swim suit -> missing_swim_suit misses at 0x583576
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(
            fx.world.portraits.contains(&SIM_GUID),
            "0x583576 miss must keep everyday_head_body attached"
        );

        // NPC flag 0x08 with suit <= 0 must NOT trigger lazy `.ndx` loads.
        fx.world.portraits.remove(&SIM_GUID);
        fx.world.generated_portrait_2002.clear();
        fx.words(SIM_FILE)[102] = 8;
        fx.program
            .people
            .indexed_suits
            .insert("lazy_npc_body".into(), Ok("lazy_npc.bcf".into()));
        fx.program.people.indexed_suit_catalogs.insert(
            "lazy_npc.bcf".into(),
            (vec![("lazy_npc_body".into(), true)], None),
        );
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some("lazy_npc_body,BODY=b".into()),
                head: None,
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
            .data[8] = 0;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(
            !fx.world.loaded_indexed_suits.contains_key("lazy_npc_body"),
            "0x58a1f8 must not trigger `.ndx` lookup when def_flags & 8 != 0 and suit <= 0"
        );
    }

    // 3. P2 #4: Extra pieces from person data words 22 & 23 (`0x58a453..0x58a675`)
    // bind even on everyday suit 0, and generated workwear/pajamas trap when
    // `.ndx` suits exist so sibling loads cannot be skipped.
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
        fx.program.people.head_suits.insert("hand_left_head".into());
        fx.program.people.profiles.insert(
            SIM_GUID,
            Profile {
                body: Some("plain_body,BODY=b".into()),
                head: None,
                suit_rows: BTreeMap::from([
                    (19, "hand_left_head,HAND=l".into()),
                    (20, "hand_right_plain,HAND=r".into()),
                ]),
                ..Default::default()
            },
        );
        let person = fx
            .world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        person.data[65] = 0;
        person.data[8] = 0;
        person.data[22] = 1; // row 19
        person.data[23] = 1; // row 20
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(
            fx.world.portraits.contains(&SIM_GUID),
            "0x58a453..0x58a675 must bind words 22/23 hand rows even on everyday suit 0"
        );

        // Workwear (suit 3, `0x45ee5f`) resolves cleanly even when unrelated
        // `.ndx` suits exist, without trapping.
        fx.world.portraits.remove(&SIM_GUID);
        fx.world.generated_portrait_2002.clear();
        fx.program
            .people
            .indexed_suits
            .insert("some_ndx".into(), Ok("x.bcf".into()));
        fx.program
            .people
            .eager_suits
            .insert("hand_left_head".into());
        fx.program.people.profiles.get_mut(&SIM_GUID).unwrap().head =
            Some("hand_left_head,HEAD-HEAD=h".into());
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[8] = 3;
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
            Ok(true)
        );
        assert!(fx.world.portraits.contains(&SIM_GUID));
    }

    // 4. P2 #5: Dressing an unbound head slot (`0x58d4e1` -> `0x4eb0cc` ->
    // `0x4e897e`) clears `dirty_portraits` even when rendering fails, so a
    // second off-lot query runs only one factory attempt (`0x4e938c`) instead
    // of two (`0x4e92f2` + `0x4e938c`).
    {
        let (mut fx, _, record) = visitors();
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        fx.program.people.portrait_head.insert(WIDGET, false);
        fx.world.dirty_portraits.insert(WIDGET);
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
            Ok(true)
        );
        assert!(!fx.world.portraits.contains(&WIDGET));
        assert!(
            !fx.world.dirty_portraits.contains(&WIDGET),
            "0x58d4e1 -> 0x4eb0cc must clear dirty_portraits even when render fails"
        );
    }

    // 5. P2 #6: Initial dressing in `person_factory` does NOT erase indexed
    // decode uncertainty: a suit whose catalog stopped decoding with an error
    // still traps on portrait query instead of silently returning Missing.
    {
        let (mut fx, _, record) = visitors();
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        fx.program.people.portrait_head.remove(&WIDGET);
        fx.program.people.profiles.insert(
            WIDGET,
            Profile {
                body: Some("corrupt_indexed_suit,BODY=b".into()),
                head: None,
                ..Default::default()
            },
        );
        fx.program
            .people
            .indexed_suits
            .insert("corrupt_indexed_suit".into(), Ok("corrupt.bcf".into()));
        fx.program
            .people
            .indexed_suit_catalogs
            .insert("corrupt.bcf".into(), (Vec::new(), Some("corrupt".into())));
        fx.program
            .people
            .suit_errors
            .insert("corrupt.bcf".into(), "corrupt".into());
        assert!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1).is_err(),
            "decode uncertainty must survive initial dressing in person_factory"
        );
    }

    // 6. P2 #7: Catalog Dialog checks disallowed pet (`0x440d63` -> `0x4e969d`)
    // BEFORE the household guard so an off-lot household pet with a disallowed
    // expansion mask continues nonfatally instead of trapping.
    {
        let (mut fx, _, record) = visitors();
        fx.program.expansions = 0;
        fx.program
            .people
            .skeleton_names
            .insert(WIDGET, "kat".into());
        fx.world.globals[9] = 109;
        fx.world.families[0].members.push(WIDGET);
        fx.add(
            LAMP_FILE,
            4098,
            tree(vec![
                assign(scope::STACK_OBJECT, 0, scope::LITERAL, record, 1),
                ins(36, RETURN_TRUE, RETURN_FALSE, [0, 0, 0, 0, 0, 0, 0, 5]),
            ]),
        );
        assert_eq!(fx.run_with(LAMP, 4098, 0, &[], 100), Ok(true));
        assert!(!fx.world.portraits.contains(&WIDGET));
    }

    // 7. P2 #2: Saved-house object loading (`0x58838b -> 0x5a073b -> 0x5a0384`)
    // resolves each saved person's skeleton through runtime `.ndx` order,
    // populating sibling skeletons from the first person's `.bcf` so a later
    // saved person binds that sibling instead of opening its own `.bcf`.
    {
        let (mut fx, _, _) = visitors();
        fx.words(SIM_FILE)[102] = 0;
        let alpha_skel = sims_content::Skeleton {
            name: "alpha".into(),
            file: "alpha.bcf".into(),
            place: 0,
            scales: vec![vec![1], vec![1, 1]],
            bones: Vec::new(),
        };
        let beta_from_alpha = sims_content::Skeleton {
            name: "beta".into(),
            file: "alpha.bcf".into(),
            place: 1,
            scales: vec![vec![1], vec![1, 1]],
            bones: Vec::new(),
        };
        let beta_from_beta = sims_content::Skeleton {
            name: "beta".into(),
            file: "beta.bcf".into(),
            place: 0,
            scales: vec![vec![1, 1, 1, 1, 1]],
            bones: Vec::new(),
        };
        fx.program
            .people
            .skeleton_names
            .insert(SIM_GUID, "alpha".into());
        fx.program
            .people
            .skeleton_names
            .insert(WIDGET, "beta".into());
        fx.program
            .people
            .indexed_skeletons
            .insert("alpha".into(), Ok("alpha.bcf".into()));
        fx.program
            .people
            .indexed_skeletons
            .insert("beta".into(), Ok("beta.bcf".into()));
        fx.program.people.indexed_catalogs.insert(
            "alpha.bcf".into(),
            (vec![alpha_skel, beta_from_alpha], None),
        );
        fx.program
            .people
            .indexed_catalogs
            .insert("beta.bcf".into(), (vec![beta_from_beta], None));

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
        world.neighbors.slots.push(Some(Neighbor {
            guid: WIDGET,
            id: 2,
            data: vec![20; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 1,
            stale: false,
        }));
        let mk_inst = |id: u16, guid: u32| sims_formats::saved_objects::Instance {
            id,
            type_id: 0,
            guid,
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
            person: Some(person()),
            registry_word: Some(0),
            consumed_bits: 0,
            record: Vec::new(),
        };
        let saved = sims_formats::saved_objects::Objects {
            version: 0x47,
            order: vec![1, 2],
            types_by_id: BTreeMap::new(),
            instances: BTreeMap::from([(1, mk_inst(1, SIM_GUID)), (2, mk_inst(2, WIDGET))]),
            tail: Vec::new(),
        };
        let read = fx
            .interpreter()
            .read_objects(&mut world, &saved, &fx.program.people)
            .expect("saved-house read must succeed");
        assert_eq!(read.objects, vec![1, 2]);
        assert_eq!(
            world.loaded_indexed_skeletons.get("beta"),
            Some(&Some("alpha.bcf".into())),
            "first saved person's alpha.bcf must claim sibling beta"
        );
        assert!(
            !world.skeleton_files.contains("beta.bcf"),
            "second saved person must reuse alpha.bcf's beta instead of opening beta.bcf"
        );
        // Draws (32 per wiggle scale): alpha.bcf file skeletons (1 + 2 = 3) +
        // person 1 own alpha (1) + person 2 own beta from alpha.bcf (2) = 6 * 32 = 192.
        assert_eq!(read.draws, 192);
    }
}
