//! Rounds 24 to 26: search callbacks, camera starts, neighbor clamps and
//! dirty resets.

use super::*;

#[test]
fn round_24_search_callback_invariance_expr_g34_redirect_and_formal_skip() {
    use sims_content::Profile;

    // 1. P2: Portrait search with a state-changing overlap callback (`0x433a1a` /
    // `0x433a35`) succeeds with `view_centre == None` in BOTH UI Effect and Dialog
    // when every interior camera start finds the same tile, runs the callback,
    // and leaves identical post-removal state.
    {
        for use_dialog in [false, true] {
            let (mut fx, file, record) = visitors();
            // Single room everywhere; block all interior tiles EXCEPT (2, 2) with
            // immovable obstacles, and put a neighbor obstacle beside (2, 2) at
            // (2, 3) so every interior start lands on (2, 2) and triggers function 5
            // on the person (`0x433a1a`), which writes `global[36] = 66` and returns false.
            fx.world.rooms.rooms.clear();
            fx.world.rooms.rooms.insert(
                1,
                sims_sim::rooms::Room {
                    outdoors: true,
                    ..Default::default()
                },
            );
            fx.world.rooms.map[0].fill(1);
            const BLOCKER: u32 = 0x7788;
            let bfile = fx.add_type(BLOCKER, 4, 4096, 4097);
            fx.add(
                bfile,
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
                bfile,
                4097,
                tree(vec![ins(0, RETURN_TRUE, RETURN_TRUE, [0; 8])]),
            );
            // Put blockers on all 15 interior tiles except (2, 2).
            for x in 1..5 {
                for y in 1..5 {
                    if (x, y) == (2, 2) {
                        continue;
                    }
                    let bid = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream)
                        .create(&mut fx.world, BLOCKER)
                        .unwrap();
                    let obj = fx.world.objects.get_mut(&bid).unwrap();
                    obj.position = [x * 16 + 8, y * 16 + 8, 1];
                    obj.data[29] = 1;
                    obj.data[4] = 1;
                    let idx = (x as usize) * 64 + (y as usize);
                    fx.world.arrays.get_mut(&3).unwrap().data[idx * 2..idx * 2 + 2]
                        .copy_from_slice(&(bid as i16).to_le_bytes());
                }
            }
            // Person's function 5 writes global 36 = 66 and returns false (cannot overlap).
            fx.add(
                file,
                4200,
                tree(vec![assign(
                    scope::GLOBAL,
                    36,
                    scope::LITERAL,
                    66,
                    RETURN_FALSE,
                )]),
            );
            let library = fx.program.libraries.get_mut(&file).unwrap();
            for table in library.callbacks.values_mut() {
                table.resize(
                    27,
                    sims_formats::execution::ObjectFunction {
                        condition: 0,
                        action: 0,
                    },
                );
                table[5].action = 4200;
            }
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
            assert_eq!(
                ran,
                Ok(true),
                "invariant search callback must succeed with view_centre=None (dialog={use_dialog})"
            );
            assert_eq!(fx.world.globals[36], 66);
            assert!(fx.world.portraits.contains(&WIDGET));
        }
    }

    // 2. P3 #1: After an Expression at the same dispatch depth (`0x452c85`),
    // `My Motive[1] = Global[34]` writes Global 34 back to itself (`0x4541db` ->
    // `0x452e8b`) instead of changing the motive!
    {
        let (mut fx, _, _) = visitors();
        fx.world.globals[34] = 37;
        fx.world
            .objects
            .get_mut(&SIM)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .motives[1] = -40.0;
        // Node 0: Expression `temp[0] = 0` (sets `[edi + 0x128] = &[ebp - 0x04]`).
        // Node 1: Expression `My Motive[1] = Global[34]` (redirects write to Global[34]!).
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![
                assign(scope::TEMPS, 0, scope::LITERAL, 0, 1),
                assign(14, 1, scope::GLOBAL, 34, RETURN_TRUE),
            ]),
        );
        assert_eq!(fx.run_with(SIM, 4096, 0, &[], 1000), Ok(true));
        let motive = fx.world.objects[&SIM].person.as_ref().unwrap().motives[1];
        assert_eq!(
            motive, -40.0,
            "after Expression, My Motive[1] = Global[34] must leave motive at -40"
        );
        assert_eq!(fx.world.globals[34], 37);
    }

    // 3. P3 #2: In `0x40af5b` (`0x40b2f5..0x40b310`), once a naked suit has matched
    // during the `scan` walk, formal-suit matching is skipped for the rest of the
    // scan, leaving row 27's suit field empty when the formal suit appears later.
    {
        let (mut fx, _, _) = visitors();
        const TEMPLATE_PERSON: u32 = 0x7FD9_6B54;
        let tpl_file = fx.add_type(TEMPLATE_PERSON, 2, 4096, 4097);
        let id = fx.world.neighbors.slots.len() as i16 + 1;
        fx.world.neighbors.slots.push(Some(Neighbor {
            guid: TEMPLATE_PERSON,
            id,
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
        // Pre-seed `suit_scan_cache` with `nmfit_01` BEFORE `fmfit_02` so we
        // deterministically test `0x40b2f5..0x40b310` skipping formal after naked!
        fx.world.suit_scan_cache = Some(
            vec![
                "b001mafit_01".into(),
                "c001ma_01".into(),
                "nmfit_01".into(),
                "fmfit_02".into(),
            ]
            .into(),
        );
        fx.program.people.textures = vec![
            "b001mafitlgt_01".into(),
            "c001malgt_01".into(),
            "nmfitlgt_01".into(),
            "fmfitlgt_02".into(),
        ];
        fx.program.wardrobe = Some(Wardrobe {
            suits: vec!["b001mafit_01".into(), "c001ma_01".into()]
                .into_iter()
                .collect(),
            textures: vec!["b001mafitlgt_01.bmp".into(), "c001malgt_01.bmp".into()]
                .into_iter()
                .collect(),
            errors: Default::default(),
        });
        let mut t = tree(vec![
            assign(scope::LOCALS, 0, scope::LITERAL, 0, 1),
            assign(scope::LOCALS, 1, scope::LITERAL, 27, 2),
            assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
            ins(19, RETURN_TRUE, RETURN_FALSE, [0, 1, 2, 0, 0, 0, 0, 0]),
        ]);
        t.locals = 3;
        fx.add(LAMP_FILE, 4096, t);
        assert_eq!(fx.run_with(LAMP, 4096, 0, &[], 1000), Ok(true));
        let made_guid = *fx.world.characters.made.keys().next().unwrap();
        let outfits = &fx.world.made_outfits[&made_guid];
        assert_eq!(
            outfits.get(&15).map(String::as_str),
            Some("nmfit_01,BODY=nmfitlgt_01")
        );
        assert_eq!(
            outfits.get(&27).map(String::as_str),
            Some(",BODY=fmfitlgt_02"),
            "0x40b2f5..0x40b310 must skip formal suit matching once naked suit matched earlier in scan"
        );
    }
}

#[test]
fn round_25_mixed_camera_starts_neighbor_clamp_and_arg_slot() {
    use sims_content::Profile;
    // 1. P2 #1 (`placement.rs:1379`): when some camera starts find no tile
    // (`0x4e9706`) and others place the temporary Sim (`0x4e96fe`), both UI
    // Effect and Dialog must compare the post-removal outcomes before trapping.
    // When the temporary Sim cannot render (missing HEAD binding), every start
    // produces identical state, so both succeed with `view_centre = None`.
    for use_dialog in [false, true] {
        let (mut fx, _, record) = visitors();
        // Put LAMP on (1,1) in isolated room 99 so start (1,1) finds no tile
        // while all other interior starts find a tile.
        fx.world.rooms.map[0][64 + 1] = 99;
        fx.world.objects.get_mut(&LAMP).unwrap().position = [1, 1, 1];
        fx.world.objects.get_mut(&LAMP).unwrap().data[29] = 99;
        fx.world.arrays.get_mut(&3).unwrap().data[(64 + 1) * 2..(64 + 1) * 2 + 2]
            .copy_from_slice(&(LAMP as i16).to_le_bytes());
        // Give WIDGET a profile whose head suit does not exist so rendering
        // returns false on placed starts, making placed (0x4e96fe) and unput
        // (0x4e9706) outcomes identical after removal.
        equip(&mut fx, WIDGET, "adult", 12);
        fx.program.people.profiles.insert(
            WIDGET,
            Profile {
                body: Some("missing_body,BODY=missing_body".into()),
                head: Some("missing_head,HEAD-HEAD=missing_head".into()),
                ..Default::default()
            },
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
        assert_eq!(
            ran,
            Ok(true),
            "mixed placed/no-tile starts with identical post-removal state must succeed (dialog={use_dialog})"
        );
        assert!(!fx.world.portraits.contains(&WIDGET));
    }

    // 2. P3 #1 (`expression.rs:74`): scope 24 (`Neighbor`) clears `[ebp - 0x04]`
    // via `0x453399 -> 0x425b8e`, so after a prior Expression, `Neighbor[0] +=
    // Global[34]` raises native error `0x13` instead of mutating Global 34.
    {
        let (mut fx, _, record) = visitors();
        fx.world.globals[34] = 37;
        let mut add_neighbor_g34 = [0u8; 8];
        add_neighbor_g34[0..2].copy_from_slice(&0i16.to_le_bytes()); // Neighbor[0]
        add_neighbor_g34[2..4].copy_from_slice(&34i16.to_le_bytes()); // Global[34]
        add_neighbor_g34[5] = 3; // +=
        add_neighbor_g34[6] = 24; // Neighbor scope
        add_neighbor_g34[7] = scope::GLOBAL;
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![
                assign(scope::TEMPS, 0, scope::LITERAL, 0, 1),
                ins(2, RETURN_TRUE, RETURN_FALSE, add_neighbor_g34),
            ]),
        );
        let err = fx.run_with(SIM, 4096, record, &[], 1000).unwrap_err();
        assert!(
            matches!(
                err.trap.kind(),
                sims_vm::TrapKind::Native { code: 0x13, .. }
            ),
            "Neighbor[0] += Global[34] after Expression must raise native 0x13, got {err}"
        );
        assert_eq!(fx.world.globals[34], 37);
    }

    // 3. P3 #2 (`expression.rs:84`): after a prior Expression, `My Motive[1] +=
    // Global[34]` redirects the write to Global 34 (`37 -> 74`) AND still runs
    // the native `[-100.0, 100.0]` motive clamp at `0x452d22..0x452d4d`.
    {
        let (mut fx, _, _) = visitors();
        fx.world.globals[34] = 37;
        let sim_obj = fx.world.objects.get_mut(&SIM).unwrap();
        sim_obj.data[11] = SIM as i16;
        sim_obj.person.as_mut().unwrap().motives[1] = 125.0;
        let mut add_motive_g34 = [0u8; 8];
        add_motive_g34[0..2].copy_from_slice(&1i16.to_le_bytes()); // Motive[1]
        add_motive_g34[2..4].copy_from_slice(&34i16.to_le_bytes()); // Global[34]
        add_motive_g34[5] = 3; // +=
        add_motive_g34[6] = 14; // My Motive
        add_motive_g34[7] = scope::GLOBAL;
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![
                assign(scope::TEMPS, 0, scope::LITERAL, 0, 1),
                ins(2, RETURN_TRUE, RETURN_FALSE, add_motive_g34),
            ]),
        );
        assert_eq!(fx.run_with(SIM, 4096, 0, &[], 1000), Ok(true));
        assert_eq!(fx.world.globals[34], 74);
        let motive = fx.world.objects[&SIM].person.as_ref().unwrap().motives[1];
        assert_eq!(
            motive, 100.0,
            "redirected motive write must still clamp motive to 100.0 (0x452d22..0x452d4d)"
        );
    }

    // 4. P3 #3 (`expression.rs:53`): after Random Number (`0x451e8d`) or Get
    // Direction To (`0x45202b`), a same-depth Expression comparison reading
    // Global 34 on the RHS overwrites `[ebp + 0x08]` (`write` flag) before
    // `0x452c7b`, so comparing against `My Person Data[68]` dirties the
    // running Sim's cached portrait (`0x4539c7`), and comparing against
    // `My Motive[1]` clamps the motive (`0x452d01..0x452d4d`).
    for use_direction in [false, true] {
        let (mut fx, _, _) = visitors();
        fx.world.globals[34] = 0;
        fx.world.portraits.insert(SIM_GUID);
        fx.world.dirty_portraits.remove(&SIM_GUID);
        let sim_obj = fx.world.objects.get_mut(&SIM).unwrap();
        sim_obj.data[11] = SIM as i16;
        sim_obj.person.as_mut().unwrap().motives[1] = 125.0;
        let setup_ins = if use_direction {
            // Get Direction To (opcode 12): dest temp[0], from my ID (flags 0).
            let mut op = [0u8; 8];
            op[0..2].copy_from_slice(&0i16.to_le_bytes());
            op[2..4].copy_from_slice(&(scope::TEMPS as i16).to_le_bytes());
            ins(12, 1, RETURN_FALSE, op)
        } else {
            // Random Number (opcode 8): dest temp[0], range literal 10.
            let mut op = [0u8; 8];
            op[0..2].copy_from_slice(&0i16.to_le_bytes());
            op[2..4].copy_from_slice(&(scope::TEMPS as i16).to_le_bytes());
            op[4..6].copy_from_slice(&10i16.to_le_bytes());
            op[6..8].copy_from_slice(&(scope::LITERAL as i16).to_le_bytes());
            ins(8, 1, RETURN_FALSE, op)
        };
        // Node 1: `My Person Data[68] == Global[34]` (comparison -> dirties portrait!)
        let mut cmp_pd68 = [0u8; 8];
        cmp_pd68[0..2].copy_from_slice(&68i16.to_le_bytes());
        cmp_pd68[2..4].copy_from_slice(&34i16.to_le_bytes());
        cmp_pd68[5] = 2; // ==
        cmp_pd68[6] = 18; // My Person Data
        cmp_pd68[7] = scope::GLOBAL;
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![
                setup_ins.clone(),
                ins(2, RETURN_TRUE, RETURN_TRUE, cmp_pd68),
            ]),
        );
        assert_eq!(fx.run_with(SIM, 4096, LAMP as i16, &[], 1000), Ok(true));
        assert!(
            !fx.world.portraits.contains(&SIM_GUID) && fx.world.dirty_portraits.contains(&SIM_GUID),
            "Global 34 comparison after {} must dirty SIM portrait at 0x4539c7",
            if use_direction {
                "Get Direction To"
            } else {
                "Random Number"
            }
        );

        // Also check motive clamp on comparison after Random Number / Get Direction To.
        let mut cmp_motive = [0u8; 8];
        cmp_motive[0..2].copy_from_slice(&1i16.to_le_bytes());
        cmp_motive[2..4].copy_from_slice(&34i16.to_le_bytes());
        cmp_motive[5] = 2; // ==
        cmp_motive[6] = 14; // My Motive
        cmp_motive[7] = scope::GLOBAL;
        fx.add(
            SIM_FILE,
            4097,
            tree(vec![
                setup_ins,
                ins(2, RETURN_TRUE, RETURN_TRUE, cmp_motive),
            ]),
        );
        assert_eq!(fx.run_with(SIM, 4097, LAMP as i16, &[], 1000), Ok(true));
        let motive = fx.world.objects[&SIM].person.as_ref().unwrap().motives[1];
        assert_eq!(
            motive,
            100.0,
            "Global 34 motive comparison after {} must clamp motive at 0x452d01..0x452d4d",
            if use_direction {
                "Get Direction To"
            } else {
                "Random Number"
            }
        );
    }
}

#[test]
fn round_26_dirty_reset_invalidation_mixed_starts() {
    // P2 (`ui_effect.rs:719`, `dialog.rs:610`): on a dirty portrait (`save_bitmap
    // = false`), a placed temporary Sim can render/cache the portrait and then
    // immediately invalidate it again during removal `Reset` (writing My Person
    // Data[68] via `0x4539c7`), while an unplaced start (`0x4e9706`) skips
    // rendering and leaves the portrait dirty too. Both paths produce identical
    // post-removal `(LotSnapshot, Cells)` before `0x4e9338` loads embedded
    // `BMP_` 2002, so BOTH UI Effect and Dialog must succeed with `view_centre =
    // None` instead of trapping on the discarded render bool.
    for use_dialog in [false, true] {
        let (mut fx, file, record) = visitors();
        // Put LAMP on (1,1) in isolated room 99 so start (1,1) finds no tile
        // while other interior starts find a tile.
        fx.world.rooms.map[0][64 + 1] = 99;
        fx.world.objects.get_mut(&LAMP).unwrap().position = [1, 1, 1];
        fx.world.objects.get_mut(&LAMP).unwrap().data[29] = 99;
        fx.world.arrays.get_mut(&3).unwrap().data[(64 + 1) * 2..(64 + 1) * 2 + 2]
            .copy_from_slice(&(LAMP as i16).to_le_bytes());
        // Embedded BMP_ 2002 + dirty portrait slot.
        fx.program
            .libraries
            .get_mut(&file)
            .unwrap()
            .has_portrait_bitmap = true;
        fx.world.dirty_portraits.insert(WIDGET);
        // Removal callback (`BEFORE_REMOVAL`, function 5 -> Wait: use `Reset` /
        // function 5 `BEFORE_REMOVAL` which runs during `remove_now` on BOTH
        // placed and unplaced paths!) writing My Person Data[68] = 0 so placed
        // render's cached portrait is immediately dirtied again on removal.
        fx.add(
            file,
            4200,
            tree(vec![assign(18, 68, scope::LITERAL, 0, RETURN_TRUE)]),
        );
        let library = fx.program.libraries.get_mut(&file).unwrap();
        for table in library.callbacks.values_mut() {
            table.resize(
                27,
                sims_formats::execution::ObjectFunction {
                    condition: 0,
                    action: 0,
                },
            );
            // Function 3 (`RESET`) runs during `remove_now` on both placed and
            // unplaced paths, writing My Person Data[68] to re-dirty the slot.
            table[3].action = 4200;
        }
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
        assert_eq!(
            ran,
            Ok(true),
            "dirty mixed starts with identical post-removal state must succeed (dialog={use_dialog})"
        );
        assert!(fx.world.portraits.contains(&WIDGET));
        assert!(!fx.world.dirty_portraits.contains(&WIDGET));
    }
}
