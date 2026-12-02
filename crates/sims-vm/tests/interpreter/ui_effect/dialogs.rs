//! Dialog reloads of the shared writeback and embedded `BMP_` 2002, and live
//! appearance and skeleton load order.

use super::*;

#[test]
fn dialog_does_not_reload_shared_writeback_when_winning_definition_is_not_a_person() {
    // 0x43639e -> 0x4575d2: Dialog checks that the winning definition is a
    // person BEFORE calling 0x4e9753 / 0x4e92a8. Even if an earlier person
    // definition put `shared_guid` in 0x6f2698 and another person in the same
    // IFF persisted BMP_ 2002, Dialog skips the reload when the winning
    // definition for `shared_guid` is a non-person.
    let (mut fx, file, record1) = visitors();
    let shared_guid = 0x0000_5556u32;

    // Earlier person definition (puts shared_guid in 0x6f2698 via 0x4e8b3d).
    let mut person_words = *fx.words(file);
    person_words[14] = shared_guid as u16 as i16;
    person_words[15] = (shared_guid >> 16) as u16 as i16;
    // Later non-person definition in the same IFF (overwrites by_guid).
    let mut obj_words = person_words;
    obj_words[9] = 4; // normal object, not person (2)
    {
        let lib = fx.program.libraries.get_mut(&file).unwrap();
        lib.definitions.insert(129, person_words);
        lib.definitions.insert(130, obj_words);
        lib.definition_order.extend([129, 130]);
    }
    fx.catalog.objects.push(CatalogObject {
        guid: shared_guid,
        resource: file,
        chunk: 129,
        kind: 2,
        master: 0,
    });
    let winner_idx = fx.catalog.objects.len();
    fx.catalog.objects.push(CatalogObject {
        guid: shared_guid,
        resource: file,
        chunk: 130,
        kind: 4,
        master: 0,
    });
    fx.catalog.by_guid.insert(shared_guid, winner_idx);
    fx.world.neighbors.slots.push(Some(Neighbor {
        guid: shared_guid,
        id: 60,
        data: vec![0; 88],
        relationships: Vec::new(),
        friends: 0,
        revision: 0,
        stale: false,
    }));
    let shared_record = fx.world.neighbors.slots.len() as i16;

    // UI Effect on WIDGET persists BMP_ 2002 into `file`.
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record1, 1),
        Ok(true)
    );
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Resource(file))
    );

    // Dialog (opcode 36, non-blocking inform, icon mode 2 = neighbor in stack
    // object) on `shared_record` must NOT reload `file`'s BMP_ 2002 because
    // the winning definition for `shared_guid` has type 4 != 2.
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
    assert_eq!(fx.run_with(LAMP, 4099, shared_record, &[], 1000), Ok(true));
    assert!(
        !fx.world.portraits.contains(&shared_guid),
        "Dialog must skip 0x4e92a8 when the winning definition is a non-person (0x43639e)"
    );
}

#[test]
fn dialog_reloads_embedded_bmp_2002_and_clones_inherit_session_writeback() {
    // 1. Clean catalog slot with embedded BMP_ 2002 (library.has_portrait_2002):
    // Dialog (0x4363d1 -> 0x4e92a8 -> 0x4e9338) caches the portrait directly
    // without calling the factory, reading a skeleton, or advancing CRT RNG.
    let (mut fx, file, record) = visitors();
    fx.program
        .libraries
        .get_mut(&file)
        .unwrap()
        .has_portrait_bitmap = true;
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            36,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 0, 0, 0, 0, 0, 5],
        )]),
    );
    let before = fx.world.crt_rng;
    assert_eq!(fx.run_with(LAMP, 4096, record, &[], 1000), Ok(true));
    assert!(fx.world.portraits.contains(&WIDGET));
    assert_eq!(fx.world.crt_rng, before);
    assert!(fx.world.skeleton_files.is_empty());

    // 2. Writable template acquires BMP_ 2002 via UI Effect earlier in the
    // session; cloning it with Make New Character (0x42629e) copies that
    // resource into User%05d.iff, so UI Effect on the clone hits 0x4e9338
    // without creating a Sim or advancing CRT RNG.
    const TEMPLATE_PERSON: u32 = 0x7fd9_6b54;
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
    let tpl_rec = fx.world.neighbors.slots.len() as i16;
    fx.program
        .people
        .profiles
        .get_mut(&TEMPLATE_PERSON)
        .unwrap()
        .tones = vec!["lgt".into()];
    fx.program.wardrobe = Some(Wardrobe {
        suits: ["b001mafit_01".to_string(), "c001ma_bob".to_string()].into(),
        textures: [
            "b001mafitlgt_01.bmp".to_string(),
            "c001malgt_bob.bmp".to_string(),
        ]
        .into(),
        errors: BTreeMap::new(),
    });
    // First persist BMP_ 2002 on the writable template via UI Effect.
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, tpl_rec, 1),
        Ok(true)
    );
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Resource(tpl_file))
    );
    // Now clone the template via Make New Character.
    fx.add(
        LAMP_FILE,
        4098,
        tree(vec![
            assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
            assign(scope::LOCALS, 1, scope::LITERAL, 27, 2),
            assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
            ins(19, 4, RETURN_FALSE, [0, 1, 2, 0, 0, 0, 0, 0]),
            assign(scope::GLOBAL, 34, scope::STACK_OBJECT, 0, RETURN_TRUE),
        ]),
    );
    assert_eq!(fx.run_with(LAMP, 4098, 0, &[], 1000), Ok(true));
    let clone_rec = fx.world.globals[34];
    let clone_guid = fx.world.neighbors.get(clone_rec).unwrap().guid;
    let clone_file = fx.world.characters.made[&clone_guid].file;
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Made(clone_file))
    );
    let crt_before_clone_ui = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, clone_rec, 1),
        Ok(true)
    );
    assert!(fx.world.portraits.contains(&clone_guid));
    assert_eq!(
        fx.world.crt_rng, crt_before_clone_ui,
        "clone should load inherited BMP_ 2002 at 0x4e9338 without rendering"
    );
}

#[test]
fn live_appearance_and_runtime_indexed_skeleton_load_order() {
    // 1. Runtime-made override whose template had portrait_head removed still
    // resolves HEAD from the template's retained Profile::head + head_suits.
    let (mut fx, _, record) = visitors();
    let mut rig = fx.program.people.skeletons.remove(&WIDGET).unwrap();
    rig.name = "adult".to_owned();
    rig.file = "override.bcf".to_owned();
    fx.program
        .people
        .skeletons_by_name
        .insert("adult".to_owned(), rig);
    fx.program.people.portrait_head.remove(&WIDGET);
    fx.program.people.profiles.get_mut(&WIDGET).unwrap().head =
        Some("c001_head,HEAD-HEAD=texture".into());
    fx.program.people.head_suits.insert("c001_head".to_owned());
    let guid = 0x5555_999au32;
    fx.world.characters.made.insert(
        guid,
        sims_sim::characters::Character {
            template: WIDGET,
            file: 100,
            strings: [(sims_sim::characters::SKELETON, "adult".to_owned())].into(),
        },
    );
    fx.world.neighbors.get_mut(record).unwrap().guid = guid;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert!(fx.world.portraits.contains(&guid));
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Made(100))
    );

    // 2. Live on-lot appearance (`0x4e7801` -> `0x58a178` -> `0x4e810d`):
    // - A HEAD accessory makes a non-HEAD Sim renderable.
    // - Changing outfit to swim (suit 2, row 31 non-HEAD) removes an everyday
    //   body-only HEAD binding; changing to formal (suit 4, row 30 HEAD) adds one.
    // - A skeleton with non-empty bones lacking "HEAD" cannot render (`0x595699`).
    let (mut fx, _, _) = visitors();
    fx.words(SIM_FILE)[102] = 0; // clear synthetic Fixture dummy flags
    fx.world.neighbors.slots.push(Some(Neighbor {
        guid: SIM_GUID,
        id: 2,
        data: vec![0; 88],
        relationships: Vec::new(),
        friends: 0,
        revision: 0,
        stale: false,
    }));
    let sim_rec = fx.world.neighbors.slots.len() as i16;
    fx.program.people.portrait_head.insert(SIM_GUID, false);
    fx.program.people.head_suits.insert("acc_hat".into());
    fx.program
        .people
        .head_suits
        .insert("b_everyday_head".into());
    fx.program.people.suits.insert("s_swim_nohead".into());
    fx.program.people.head_suits.insert("f_formal_head".into());
    // Put on HEAD accessory -> renders!
    fx.world
        .objects
        .get_mut(&SIM)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .accessories
        .push(sims_formats::saved_objects::Accessory {
            name: "acc_hat".into(),
            binding: String::new(),
        });
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_rec, 1),
        Ok(true)
    );
    assert!(fx.world.portraits.contains(&SIM_GUID));

    // Take off accessory, configure everyday body=HEAD, head=NONE, swim=nohead, formal=HEAD.
    fx.world.portraits.remove(&SIM_GUID);
    fx.world.generated_portrait_2002.clear();
    fx.world
        .objects
        .get_mut(&SIM)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .accessories
        .clear();
    fx.program.people.profiles.insert(
        SIM_GUID,
        sims_content::Profile {
            body: Some("b_everyday_head,BODY=x".into()),
            head: Some("NONE".into()),
            suit_rows: BTreeMap::from([
                (31, "s_swim_nohead,BODY=x".into()),
                (30, "f_formal_head,BODY=x".into()),
            ]),
            ..Default::default()
        },
    );
    // Swim suit (data[8] = 2) replaces body with s_swim_nohead -> does NOT render!
    {
        let p = fx
            .world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        p.data[65] = 0; // adult human (clear synthetic Fixture dummy gender bits)
        p.data[58] = 27;
        p.data[8] = 2;
    }
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_rec, 1),
        Ok(true)
    );
    assert!(!fx.world.portraits.contains(&SIM_GUID));

    // Formal suit (data[8] = 4) wears f_formal_head -> DOES render!
    fx.world
        .objects
        .get_mut(&SIM)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[8] = 4;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_rec, 1),
        Ok(true)
    );
    assert!(fx.world.portraits.contains(&SIM_GUID));

    // Party costume (data[8] = 10, luau via `0x45f452`) dresses via the
    // generated costume table without trapping.
    fx.world.portraits.remove(&SIM_GUID);
    fx.world.generated_portrait_2002.clear();
    fx.world
        .objects
        .get_mut(&SIM)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[8] = 10;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_rec, 1),
        Ok(true)
    );
    assert!(
        fx.world.portraits.contains(&SIM_GUID),
        "luau costume falls back to everyday_head_body when no ct-luau suit is registered"
    );

    // Skeleton lacking a "HEAD" bone cannot render (`0x595699`).
    fx.world.portraits.remove(&SIM_GUID);
    fx.world.generated_portrait_2002.clear();
    fx.world
        .objects
        .get_mut(&SIM)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[8] = 0;
    fx.program.people.skeletons.insert(
        SIM_GUID,
        sims_content::Skeleton {
            name: "nohead".into(),
            file: "nohead.bcf".into(),
            place: 0,
            scales: vec![vec![1]],
            bones: vec![sims_content::Bone {
                name: "ROOT".into(),
                parent: None,
                translation: [0; 3],
                rotation: [0, 0, 0, 1.0f32.to_bits()],
                blends: false,
            }],
        },
    );
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_rec, 1),
        Ok(true)
    );
    assert!(!fx.world.portraits.contains(&SIM_GUID));

    // 3. Runtime-ordered lazy `.ndx` skeleton loading (`0x5a0384`, `0x59f19f`):
    // alpha.bcf defines [alpha(scale 2), beta(scale 3)], beta.bcf defines [beta(scale 4)].
    // Creating alpha before beta fills beta from alpha.bcf (different file + CRT draws);
    // creating beta first loads beta.bcf.
    let setup_indexed = || {
        let (mut fx, _, _) = visitors();
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        fx.program.people.skeletons.remove(&WIDGET);
        let mk_skel =
            |name: &str, file: &str, place: usize, scales: Vec<Vec<i32>>| sims_content::Skeleton {
                name: name.into(),
                file: file.into(),
                place,
                scales,
                bones: Vec::new(),
            };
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
            (
                vec![
                    mk_skel("alpha", "alpha.bcf", 0, vec![vec![2], vec![3]]),
                    mk_skel("beta", "alpha.bcf", 1, vec![vec![2], vec![3]]),
                ],
                None,
            ),
        );
        fx.program.people.indexed_catalogs.insert(
            "beta.bcf".into(),
            (vec![mk_skel("beta", "beta.bcf", 0, vec![vec![4]])], None),
        );
        for (guid, file, skel_name) in [
            (0x5555_a001u32, 101, "alpha"),
            (0x5555_a002u32, 102, "beta"),
        ] {
            fx.world.characters.made.insert(
                guid,
                sims_sim::characters::Character {
                    template: WIDGET,
                    file,
                    strings: [(sims_sim::characters::SKELETON, skel_name.to_owned())].into(),
                },
            );
            fx.world.neighbors.slots.push(Some(Neighbor {
                guid,
                id: file as i16,
                data: vec![12; 88],
                relationships: Vec::new(),
                friends: 0,
                revision: 1,
                stale: false,
            }));
        }
        fx
    };
    // Order A: alpha then beta -> beta uses alpha.bcf (never reads beta.bcf!).
    let mut fx_a = setup_indexed();
    let interp_a = sims_vm::Interpreter::new(&fx_a.program, &fx_a.catalog, fx_a.stream);
    interp_a
        .create_person(&mut fx_a.world, 0x5555_a001)
        .unwrap();
    interp_a
        .create_person(&mut fx_a.world, 0x5555_a002)
        .unwrap();
    assert!(fx_a.world.skeleton_files.contains("alpha.bcf"));
    assert!(!fx_a.world.skeleton_files.contains("beta.bcf"));
    assert_eq!(
        fx_a.world.loaded_indexed_skeletons.get("beta"),
        Some(&Some("alpha.bcf".to_owned()))
    );
    // Order B: beta then alpha -> beta uses beta.bcf!
    let mut fx_b = setup_indexed();
    let interp_b = sims_vm::Interpreter::new(&fx_b.program, &fx_b.catalog, fx_b.stream);
    interp_b
        .create_person(&mut fx_b.world, 0x5555_a002)
        .unwrap();
    interp_b
        .create_person(&mut fx_b.world, 0x5555_a001)
        .unwrap();
    assert!(fx_b.world.skeleton_files.contains("beta.bcf"));
    assert!(fx_b.world.skeleton_files.contains("alpha.bcf"));
    assert_eq!(
        fx_b.world.loaded_indexed_skeletons.get("beta"),
        Some(&Some("beta.bcf".to_owned()))
    );
}
