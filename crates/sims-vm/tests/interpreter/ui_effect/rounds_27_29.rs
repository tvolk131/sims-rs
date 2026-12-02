//! Rounds 27 to 29: held-object callbacks, placed arrivals, mesh bones and
//! UI Effect events.

use super::*;

#[test]
fn round_27_held_object_callback_and_grouped_type2() {
    // 1. P2 #1 (`placement.rs:1417`): when a temporary Sim's Init places a held
    // object into one of its slots (`0x433517 -> 0x433612 -> 0x4337d8`) whose
    // `PLACED` callback depends on the tile/room, omitting `view_centre` must
    // NOT take the O(1) `FastPlaced` shortcut — it must detect the tile
    // dependence and fail loudly instead of silently skipping the held object's
    // callback.
    for use_dialog in [false, true] {
        let (mut fx, file, record) = visitors();
        fx.world.globals[19] = 0; // Live mode so Grab succeeds.
        // Place LAMP at (2, 2) facing east (+X -> tile (3, 2)) as a SEAT
        // (function 26) so placing WIDGET on (3, 2) sets bit 0x100 on any
        // held prop and dispatches `PLACED` at `0x4337d8`, whereas placing
        // WIDGET on (3, 3) does not.
        fx.lamp_mut().position = [(2 << 4) | 8, (2 << 4) | 8, 1];
        fx.lamp_mut().data[1] = 2; // facing +X (east)
        fx.world.arrays.get_mut(&3).unwrap().data[(2 * 64 + 2) * 2..(2 * 64 + 2) * 2 + 2]
            .copy_from_slice(&(LAMP as i16).to_le_bytes());
        let lamp_lib = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
        for table in lamp_lib.callbacks.values_mut() {
            table.resize(
                27,
                sims_formats::execution::ObjectFunction {
                    condition: 0,
                    action: 0,
                },
            );
            table[26].action = 4096; // SEAT
        }
        // Define a carryable prop (`data[4] = 0x21`) with `SEAT_CHANGED` (25)
        // and `PLACED` (5) incrementing `Global[36] += 1`.
        const PROP_GUID: u32 = 0x5500_0027;
        let prop_file = fx.add_type(PROP_GUID, 4, 4096, 4097);
        fx.add(
            prop_file,
            4096,
            tree(vec![assign(
                scope::MY_DATA,
                4,
                scope::LITERAL,
                0x21,
                RETURN_TRUE,
            )]),
        );
        fx.add(
            prop_file,
            4097,
            tree(vec![
                assign(scope::PARAMETERS, 0, scope::LITERAL, 10, 1),
                ins(0, 0, 0, [0; 8]),
            ]),
        );
        let mut inc_g36 = [0u8; 8];
        inc_g36[0..2].copy_from_slice(&36i16.to_le_bytes());
        inc_g36[2..4].copy_from_slice(&1i16.to_le_bytes());
        inc_g36[5] = 3; // +=
        inc_g36[6] = scope::GLOBAL;
        inc_g36[7] = scope::LITERAL;
        fx.add(
            prop_file,
            4200,
            tree(vec![ins(2, RETURN_TRUE, RETURN_FALSE, inc_g36)]),
        );
        let prop_lib = fx.program.libraries.get_mut(&prop_file).unwrap();
        for table in prop_lib.callbacks.values_mut() {
            table.resize(
                27,
                sims_formats::execution::ObjectFunction {
                    condition: 0,
                    action: 0,
                },
            );
            table[9].action = 4200; // PLACED
            table[25].action = 4200; // SEAT_CHANGED
        }
        // Provide a carry clip (STR# 150 index 0x26) so holding PROP_GUID in
        // hand slot 0 succeeds during `put_person` without hitting 0x59db2f.
        let mut names = vec![String::new(); 0x27];
        names[0x26] = "test-carry".into();
        fx.program
            .libraries
            .get_mut(&file)
            .unwrap()
            .strings
            .insert(150, names);
        fx.program.animations.insert(
            "test.far",
            sims_content::Clip {
                name: "test-carry".into(),
                skill: "test-carry-skill".into(),
                duration: 100.0f32.to_bits(),
                distance: 0,
                moving: false,
                frames: 4,
                motions: 1,
                tracks: Vec::new(),
                channels: Vec::new(),
                samples: [0, 0],
            },
        );
        fx.program.animations.insert_samples("test-carry-skill");
        // WIDGET's Init sets its normal placement flags (data[4] = 1, data[42] = 2),
        // places itself on tile (1, 1) via `Find Location For` (opcode 16, mode 0),
        // and creates PROP_GUID into hand slot 0 (`Create New Object Instance`,
        // opcode 42, mode 1) so `put_person` walks PROP_GUID at `0x433517 ->
        // 0x433612 -> 0x4337d8`.
        let mut create_in_slot = [0u8; 8];
        create_in_slot[0..4].copy_from_slice(&PROP_GUID.to_le_bytes());
        create_in_slot[4] = 1; // in my container slot 0
        // Skip re-creating PROP_GUID if construction runs Init a second time
        // while slot 0 already holds it.
        let mut slot0_empty = [0u8; 8];
        slot0_empty[0..2].copy_from_slice(&0i16.to_le_bytes());
        slot0_empty[2..4].copy_from_slice(&0i16.to_le_bytes());
        slot0_empty[5] = 2; // ==
        slot0_empty[6] = 20; // My Slot
        slot0_empty[7] = scope::LITERAL;
        fx.add(
            file,
            4096,
            tree(vec![
                ins(2, 1, RETURN_TRUE, slot0_empty),
                assign(scope::MY_DATA, 4, scope::LITERAL, 1, 2),
                assign(scope::MY_DATA, 42, scope::LITERAL, 2, 3),
                assign(scope::STACK_OBJECT, 0, scope::MY_DATA, 11, 4),
                ins(16, 5, RETURN_FALSE, [0; 8]),
                ins(42, RETURN_TRUE, RETURN_FALSE, create_in_slot),
            ]),
        );
        let ran = if use_dialog {
            fx.add(
                LAMP_FILE,
                4096,
                tree(vec![ins(
                    36,
                    RETURN_TRUE,
                    RETURN_FALSE,
                    [0, 0, 0, 0, 0, 0, 0, 1 | (2 << 1)],
                )]),
            );
            fx.run_with(LAMP, 4096, record, &[], 1000)
        } else {
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1)
        };
        let err = ran.unwrap_err().to_string();
        assert!(
            err.contains("0x4e96dd") || err.contains("view_centre"),
            "held object PLACED callback depending on room must fail loudly without view_centre (dialog={use_dialog}): {err}"
        );
    }

    // 2. P2 #2 (`ui_effect.rs:574`, `dialog.rs:492`): a grouped definition
    // (`OBJD[GROUP] != 0`) with `OBJD[TYPE] == 2` enters the group factory at
    // `0x440b6f`, creates the non-person group, fails the `cXPerson` cast at
    // `0x4e96b7`, and leaves the group registered at `0x4e96c3` without
    // trapping (in both UI Effect and Dialog).
    for use_dialog in [false, true] {
        let (mut fx, _, _) = visitors();
        const MASTER_GUID: u32 = 0x5500_0028;
        const LEAD_GUID: u32 = 0x5500_0029;
        let group_file = fx.add_type(MASTER_GUID, 2, 4096, 4097);
        // Mark MASTER_GUID as a group master (GROUP = 1, SUB_INDEX = -1).
        let master_words = fx.words(group_file);
        master_words[10] = 1; // GROUP
        master_words[11] = -1; // SUB_INDEX (master)
        let master_idx = fx.catalog.by_guid[&MASTER_GUID];
        fx.catalog.objects[master_idx].master = 1;
        // Add lead tile in the same resource file (GROUP = 1, SUB_INDEX = 0, LEAD = 1).
        let lead_chunk = 129u16;
        let mut lead_words = [0i16; 108];
        lead_words[0] = 138;
        lead_words[9] = 4; // normal object tile
        lead_words[10] = 1; // GROUP = 1
        lead_words[11] = 0; // SUB_INDEX = (0, 0)
        lead_words[14] = LEAD_GUID as i16;
        lead_words[15] = (LEAD_GUID >> 16) as i16;
        lead_words[0x7e / 2] = 1; // LEAD = 1
        let lead_idx = fx.catalog.objects.len();
        fx.catalog.objects.push(CatalogObject {
            guid: LEAD_GUID,
            resource: group_file,
            chunk: lead_chunk,
            kind: 4,
            master: 1,
        });
        fx.catalog.by_guid.insert(LEAD_GUID, lead_idx);
        let lib = fx.program.libraries.get_mut(&group_file).unwrap();
        lib.definition_order.push(lead_chunk);
        lib.definitions.insert(lead_chunk, lead_words);
        lib.callbacks.insert(
            lead_chunk,
            vec![
                sims_formats::execution::ObjectFunction {
                    condition: 0,
                    action: 4096,
                },
                sims_formats::execution::ObjectFunction {
                    condition: 0,
                    action: 4097,
                },
            ],
        );
        // Lead Init sets Global[36] = 88 to prove group factory ran.
        fx.add(
            group_file,
            4096,
            tree(vec![assign(
                scope::GLOBAL,
                36,
                scope::LITERAL,
                88,
                RETURN_TRUE,
            )]),
        );
        fx.add(
            group_file,
            4097,
            tree(vec![
                assign(scope::PARAMETERS, 0, scope::LITERAL, 10, 1),
                ins(0, 0, 0, [0; 8]),
            ]),
        );
        let rec_id = fx.world.neighbors.slots.len() as i16 + 1;
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: MASTER_GUID,
            id: rec_id,
            data: vec![0; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 0,
            stale: false,
        }));
        let ran = if use_dialog {
            fx.add(
                LAMP_FILE,
                4096,
                tree(vec![ins(
                    36,
                    RETURN_TRUE,
                    RETURN_FALSE,
                    [0, 0, 0, 0, 0, 0, 0, 1 | (2 << 1)],
                )]),
            );
            fx.run_with(LAMP, 4096, rec_id, &[], 1000)
        } else {
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, rec_id, 1)
        };
        assert_eq!(
            ran,
            Ok(true),
            "grouped type-2 definition must construct via group factory and return cleanly (dialog={use_dialog})"
        );
        assert_eq!(fx.world.globals[36], 88);
        assert!(
            fx.world.objects.values().any(|o| o.guid == LEAD_GUID),
            "created group lead must stay registered after failed cXPerson cast (dialog={use_dialog})"
        );
        assert!(!fx.world.portraits.contains(&MASTER_GUID));
    }
}

#[test]
fn round_28_init_placed_arrival_and_mesh_required_bones() {
    // 1. P2 #1 (`placement.rs:1472`): when a temporary Sim's Init already
    // places the Sim on-lot (`was_outside = false` at `0x433366`), portrait
    // placement must NOT take `FastPlaced` and re-invoke `placed_from_outside`
    // (`0x4335b9..0x4335cc`). Setting person word 77 > 0 after Init places the
    // Sim must succeed identically with `view_centre = None` and `Some([2, 2])`
    // in both UI Effect and Dialog.
    for use_dialog in [false, true] {
        for view_centre in [None, Some([2i8, 2i8])] {
            let (mut fx, file, record) = visitors();
            fx.add(
                file,
                4096,
                tree(vec![
                    assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
                    assign(scope::MY_DATA, 42, scope::LITERAL, 2, 2),
                    assign(scope::STACK_OBJECT, 0, scope::MY_DATA, 11, 3),
                    ins(16, 4, RETURN_FALSE, [0; 8]),
                    assign(
                        18, // My Person Data
                        77,
                        scope::LITERAL,
                        LAMP as i16,
                        RETURN_TRUE,
                    ),
                ]),
            );
            let [lo, hi] = record.to_le_bytes();
            let ran = if use_dialog {
                fx.add(
                    LAMP_FILE,
                    4096,
                    tree(vec![ins(
                        36,
                        RETURN_TRUE,
                        RETURN_FALSE,
                        [0, 0, 0, 0, 0, 0, 0, 1 | (2 << 1)],
                    )]),
                );
                let mut interpreter =
                    sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
                interpreter.view_centre = view_centre;
                interpreter.run_tree(&mut fx.world, LAMP, 4096, record, &[], 1000)
            } else {
                fx.add(
                    LAMP_FILE,
                    4096,
                    tree(vec![ins(
                        UI_EFFECT,
                        RETURN_TRUE,
                        RETURN_FALSE,
                        [1, scope::LITERAL, lo, hi, 1, 0, 0, 0],
                    )]),
                );
                let mut interpreter =
                    sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
                interpreter.view_centre = view_centre;
                interpreter.run_tree(&mut fx.world, LAMP, 4096, 0, &[], 1000)
            };
            assert_eq!(
                ran,
                Ok(true),
                "Init-placed temporary Sim with person word 77 must not re-fire arrival \
                 (dialog={use_dialog}, view_centre={view_centre:?})"
            );
        }
    }

    // 2. P2 #2 (`people.rs:1136`, `ui_effect.rs:179`): a `"HEAD"` binding whose
    // mesh requires a bone absent from the Sim's skeleton fails to bind at
    // `0x599f8a..0x59a01c` and does not render/cache/write `BMP_ 2002`. Once
    // the skeleton defines that bone, rendering succeeds.
    let bone = |name: &str, parent: Option<usize>| sims_content::Bone {
        name: name.into(),
        parent,
        translation: [0; 3],
        rotation: [0, 0, 0, 1.0f32.to_bits()],
        blends: false,
    };
    for has_extra_bone in [false, true] {
        let (mut fx, file, record) = visitors();
        let mut bones = vec![bone("PELVIS", None), bone("HEAD", Some(0))];
        if has_extra_bone {
            bones.push(bone("NECK_EXTRA", Some(1)));
        }
        let scales = vec![0i32; bones.len()];
        fx.program.people.skeletons.insert(
            WIDGET,
            sims_content::Skeleton {
                name: "adult".into(),
                file: "adult.bcf".into(),
                place: 0,
                scales: vec![scales],
                bones,
            },
        );
        fx.program.people.profiles.insert(
            WIDGET,
            sims_content::Profile {
                head: Some("extra_bone_head,tex".into()),
                ..Default::default()
            },
        );
        fx.program.people.suits.insert("extra_bone_head".into());
        fx.program
            .people
            .head_suits
            .insert("extra_bone_head".into());
        fx.program.people.head_mesh_bones.insert(
            "extra_bone_head".into(),
            vec![vec!["HEAD".into(), "NECK_EXTRA".into()]],
        );

        let [lo, hi] = record.to_le_bytes();
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![ins(
                UI_EFFECT,
                RETURN_TRUE,
                RETURN_FALSE,
                [1, scope::LITERAL, lo, hi, 1, 0, 0, 0],
            )]),
        );
        let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.view_centre = Some([2i8, 2i8]);
        let ran = interpreter.run_tree(&mut fx.world, LAMP, 4096, 0, &[], 1000);
        assert_eq!(ran, Ok(true));
        assert_eq!(
            fx.world.portraits.contains(&WIDGET),
            has_extra_bone,
            "portrait cache must match whether skeleton defines all required mesh bones \
             (has_extra_bone={has_extra_bone})"
        );
        assert_eq!(
            fx.world
                .generated_portrait_2002
                .contains(&PortraitFile::Resource(file)),
            has_extra_bone,
            "BMP_ 2002 writeback must match whether skeleton defines all required mesh bones \
             (has_extra_bone={has_extra_bone})"
        );
    }
}

#[test]
fn round_29_ui_effect_events_catalog_bones_and_three_passes() {
    use sims_vm::UiEffectEvent;
    use std::cell::RefCell;

    // 1. P1: UI Effect modes 0, 1, 2 emit `UiEffectEvent` with operand 4 bit 0
    // (`0x476485`, `0x47690d` gated by `0x4768e8`, `0x4769c3`).
    {
        let (mut fx, _, record) = visitors();
        let [lo, hi] = record.to_le_bytes();
        let events = RefCell::new(Vec::new());
        // Mode 0 (highlight = 1): emits Button + falls through to Mode 1 Portrait.
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![ins(
                UI_EFFECT,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, scope::LITERAL, lo, hi, 1, 0, 0, 0],
            )]),
        );
        let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.ui_effects = Some(&events);
        assert_eq!(
            interpreter.run_tree(&mut fx.world, LAMP, 4096, 0, &[], 1000),
            Ok(true)
        );
        // The portrait is drawn from a temporary person, deleted as any
        // object is (0x4e8fdb), so the interface hears of it (0x87).
        assert_eq!(
            *events.borrow(),
            vec![
                UiEffectEvent::Button {
                    id: record,
                    highlight: true
                },
                UiEffectEvent::Removed { object: 3 },
                UiEffectEvent::Portrait {
                    guid: WIDGET,
                    highlight: true
                },
            ]
        );

        // Mode 1 (highlight = 0) and Mode 2 (highlight = 1, then 0):
        events.borrow_mut().clear();
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![
                ins(
                    UI_EFFECT,
                    1,
                    RETURN_FALSE,
                    [1, scope::LITERAL, lo, hi, 0, 0, 0, 0],
                ),
                ins(
                    UI_EFFECT,
                    2,
                    RETURN_FALSE,
                    [2, scope::LITERAL, lo, hi, 1, 0, 0, 0],
                ),
                ins(
                    UI_EFFECT,
                    RETURN_TRUE,
                    RETURN_FALSE,
                    [2, scope::LITERAL, lo, hi, 0, 0, 0, 0],
                ),
            ]),
        );
        let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.ui_effects = Some(&events);
        assert_eq!(
            interpreter.run_tree(&mut fx.world, LAMP, 4096, 0, &[], 1000),
            Ok(true)
        );
        assert_eq!(
            *events.borrow(),
            vec![
                UiEffectEvent::Portrait {
                    guid: WIDGET,
                    highlight: false
                },
                UiEffectEvent::Relationship {
                    guid: WIDGET,
                    highlight: true
                },
                UiEffectEvent::Relationship {
                    guid: WIDGET,
                    highlight: false
                },
            ]
        );

        // Mode 1 when 0x4e92a8 fails (no HEAD binding): must NOT emit Portrait.
        let (mut fx2, _, rec2) = visitors();
        fx2.program.people.portrait_head.insert(WIDGET, false);
        let [lo2, hi2] = rec2.to_le_bytes();
        let events2 = RefCell::new(Vec::new());
        fx2.add(
            LAMP_FILE,
            4096,
            tree(vec![ins(
                UI_EFFECT,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, scope::LITERAL, lo2, hi2, 1, 0, 0, 0],
            )]),
        );
        let mut interp2 = sims_vm::Interpreter::new(&fx2.program, &fx2.catalog, fx2.stream);
        interp2.ui_effects = Some(&events2);
        assert_eq!(
            interp2.run_tree(&mut fx2.world, LAMP, 4096, 0, &[], 1000),
            Ok(true)
        );
        // The temporary person is still made and deleted (0x4e8fdb).
        assert_eq!(
            *events2.borrow(),
            vec![
                UiEffectEvent::Button {
                    id: rec2,
                    highlight: true
                },
                UiEffectEvent::Removed { object: 3 },
            ]
        );
    }

    // 2. P2 #2: Lazy suits preserve the required mesh bones from whichever
    // `.bcf` catalog loaded first at runtime (`0x59f34c..0x59f35f`), rather
    // than overwriting or conflating them globally across catalogs.
    let bone = |name: &str, parent: Option<usize>| sims_content::Bone {
        name: name.into(),
        parent,
        translation: [0; 3],
        rotation: [0, 0, 0, 1.0f32.to_bits()],
        blends: false,
    };
    for load_a_first in [false, true] {
        let (mut fx, _, widget_rec) = visitors();
        fx.words(SIM_FILE)[102] = 0;
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[8] = 0;
        let sim_rec = fx.world.neighbors.slots.len() as i16 + 1;
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: SIM_GUID,
            id: sim_rec,
            data: vec![0; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 0,
            stale: false,
        }));
        let bones = vec![bone("PELVIS", None), bone("HEAD", Some(0))];
        let scales = vec![0i32; bones.len()];
        fx.program.people.skeletons.insert(
            SIM_GUID,
            sims_content::Skeleton {
                name: "adult".into(),
                file: "adult.bcf".into(),
                place: 0,
                scales: vec![scales],
                bones,
            },
        );
        fx.program
            .people
            .indexed_suits
            .insert("trigger_a".into(), Ok("GameData/Skins/a.bcf".into()));
        fx.program
            .people
            .indexed_suits
            .insert("dup_head".into(), Ok("GameData/Skins/b.bcf".into()));
        fx.program.people.indexed_suit_catalogs.insert(
            "GameData/Skins/a.bcf".into(),
            (
                vec![("trigger_a".into(), false), ("dup_head".into(), true)],
                None,
            ),
        );
        fx.program.people.indexed_suit_head_bones.insert(
            "GameData/Skins/a.bcf".into(),
            BTreeMap::from([("dup_head".into(), vec![vec!["HEAD".into()]])]),
        );
        fx.program.people.indexed_suit_catalogs.insert(
            "GameData/Skins/b.bcf".into(),
            (vec![("dup_head".into(), true)], None),
        );
        fx.program.people.indexed_suit_head_bones.insert(
            "GameData/Skins/b.bcf".into(),
            BTreeMap::from([(
                "dup_head".into(),
                vec![vec!["HEAD".into(), "MISSING_BONE".into()]],
            )]),
        );
        fx.program.people.profiles.insert(
            WIDGET,
            sims_content::Profile {
                body: Some("trigger_a,tex".into()),
                ..Default::default()
            },
        );
        fx.program.people.profiles.insert(
            SIM_GUID,
            sims_content::Profile {
                head: Some("dup_head,tex".into()),
                ..Default::default()
            },
        );
        if load_a_first {
            // Trigger a.bcf to load at runtime via WIDGET's body before SIM
            // resolves dup_head (matching 0x59f34c..0x59f35f first-load wins).
            assert_eq!(
                run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, widget_rec, 1),
                Ok(true)
            );
            assert_eq!(
                fx.world.loaded_indexed_suit_bones.get("dup_head"),
                Some(&vec![vec!["HEAD".to_owned()]])
            );
        }
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_rec, 1),
            Ok(true)
        );
        assert_eq!(
            fx.world.portraits.contains(&SIM_GUID),
            load_a_first,
            "duplicate lazy suit must use first-loaded catalog's mesh bones \
             (load_a_first={load_a_first})"
        );
    }

    // 3. P2 #3 (`0x4e733b..0x4e7411`): portrait generation runs 3 forced
    // dressing passes. If pass 0 misses `sib_head` (not in `indexed_suits`)
    // and then binds `lazy_body` which loads `body.bcf` registering `sib_head`
    // as a sibling, pass 0 fails (`[ebp - 0xd] = 0`, so the first call does
    // not cache the portrait), while pass 1 attaches `sib_head` into
    // `person_outfits[SIM].head` so a second call succeeds on all 3 passes.
    {
        let (mut fx, _, _) = visitors();
        fx.words(SIM_FILE)[102] = 0;
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[8] = 0;
        let sim_rec = fx.world.neighbors.slots.len() as i16 + 1;
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: SIM_GUID,
            id: sim_rec,
            data: vec![0; 88],
            relationships: Vec::new(),
            friends: 0,
            revision: 0,
            stale: false,
        }));
        fx.program
            .people
            .indexed_suits
            .insert("lazy_body".into(), Ok("GameData/Skins/body.bcf".into()));
        fx.program.people.indexed_suit_catalogs.insert(
            "GameData/Skins/body.bcf".into(),
            (
                vec![("lazy_body".into(), false), ("sib_head".into(), true)],
                None,
            ),
        );
        fx.program.people.profiles.insert(
            SIM_GUID,
            sims_content::Profile {
                body: Some("lazy_body,tex".into()),
                head: Some("sib_head,tex".into()),
                ..Default::default()
            },
        );
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_rec, 1),
            Ok(true)
        );
        assert!(
            !fx.world.portraits.contains(&SIM_GUID),
            "pass 0 missed sib_head so 0x4e73a5 cleared [ebp - 0xd] on first call"
        );
        assert_eq!(
            fx.world
                .person_outfits
                .get(&SIM)
                .and_then(|o| o.head.as_ref())
                .map(|b| b.suit.as_str()),
            Some("sib_head"),
            "pass 1 (0x4e733b..0x4e7411) must attach sibling head loaded by pass 0's body"
        );
        assert_eq!(
            run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_rec, 1),
            Ok(true)
        );
        assert!(
            fx.world.portraits.contains(&SIM_GUID),
            "second call must succeed across all 3 passes now that sib_head is bound"
        );
    }
}
