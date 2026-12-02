//! Special dialogs and special panels: lot pickers, wardrobe, call neighbor,
//! pet picker and reference books.

use super::*;

pub(super) fn update_with_panels(
    fx: &mut Fixture,
    panels: &RefCell<SpecialPanels>,
    player: &mut dyn Player,
) -> Result<Update, TickError> {
    let tuning = tuning();
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.special_panels = Some(panels);
    interpreter.lot_update(&mut fx.world, &tuning, player)
}

/// Runs a tree on `SIM` (a person) instead of `LAMP`, storing 1 on True and 2 on
/// False in `SIM`'s data word 0.
fn person_lot(tree: sims_formats::behavior::Behavior) -> Fixture {
    let mut fx = lot(sleeper());
    fx.add(SIM_FILE, 4096, tree);
    fx.thread(SIM, 4096, &[1]);
    fx
}

#[test]
fn special_dialog_travel_lot_pickers_kinds_5_7_8_11_13() {
    // Kind 5 (Downtown, 21..=30): valid lot -> temp 0 = 25, True; out-of-range -> resets to 0 and re-prompts.
    let mut fx = lot(asking(5, 0));
    let panels = RefCell::new(SpecialPanels::default());
    let mut player = ScriptedPlayer::new(
        answers(&[]),
        &[
            SpecialPanelResponse::Lot(Some(99)), // out of 21..=30 -> resets downtown_lot = 0
            SpecialPanelResponse::Lot(Some(25)),
        ],
    );
    let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        u1.special_panels_answered,
        vec![(
            SpecialPanelRequest::DowntownLotPicker,
            SpecialPanelResponse::Lot(Some(99))
        )]
    );
    assert_eq!(panels.borrow().downtown_lot, 0);
    // Tick 2 re-arms and receives lot 25.
    let u2 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        u2.special_panels_answered,
        vec![(
            SpecialPanelRequest::DowntownLotPicker,
            SpecialPanelResponse::Lot(Some(25))
        )]
    );
    assert_eq!(panels.borrow().downtown_lot, 25);
    // Tick 3 consumes 25 into temp 0 and takes True (data[0] = 1).
    update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!((fx.lamp().data[0], fx.lamp().temps[0]), (1, 25));
    assert_eq!(panels.borrow().downtown_lot, 0);

    // Kind 7 (Vacation Island, 40..=48) checks on_residential (`0x40745f`).
    let mut fx = lot(asking(7, 0));
    fx.world.globals[10] = 40;
    fx.program.zoning.insert(40, 2);
    let panels = RefCell::new(SpecialPanels::default());
    let mut player = ScriptedPlayer::new(answers(&[]), &[SpecialPanelResponse::Lot(Some(44))]);
    let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        u1.special_panels_answered,
        vec![(
            SpecialPanelRequest::VacationLotPicker {
                on_residential: false
            },
            SpecialPanelResponse::Lot(Some(44))
        )]
    );
    update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!((fx.lamp().data[0], fx.lamp().temps[0]), (1, 44));

    // Kind 8 (Old Town / Community): requires LotZoning == 2 (`0x42b9e3`).
    let mut fx = lot(asking(8, 0));
    fx.program.expansions = 0x20;
    fx.program.zoning.insert(5, 1);
    fx.program.zoning.insert(58, 2);
    let panels = RefCell::new(SpecialPanels::default());
    let mut player = ScriptedPlayer::new(
        answers(&[]),
        &[
            SpecialPanelResponse::Lot(Some(5)), // residential -> rejected, resets to 0
            SpecialPanelResponse::Lot(Some(58)),
        ],
    );
    let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        u1.special_panels_answered[0].0,
        SpecialPanelRequest::OldTownLotPicker { unleashed: true }
    );
    assert_eq!(panels.borrow().old_town_lot, 0);
    update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(panels.borrow().old_town_lot, 58);
    update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!((fx.lamp().data[0], fx.lamp().temps[0]), (1, 58));

    // Kind 11 (Studio Town, 81..=89) + Generic Sims Call 35 (`reg+0x10c` star limo).
    let mut fx = person_lot(tree(vec![
        ins(1, 1, 2, [35, 0, 0, 0, 0, 0, 0, 0]), // Generic Sims Call 35 -> sets studio_caller
        ins(36, 2, 3, dialog(11, 0)),
        assign(scope::MY_DATA, 0, scope::LITERAL, 1, 4),
        assign(scope::MY_DATA, 0, scope::LITERAL, 2, 4),
        ins(0, 4, 4, [0; 8]),
    ]));
    {
        let p = fx.sim_mut().person.as_mut().unwrap();
        p.data[80] = 5; // fame/star > 0
        p.data[56] = 0;
    }
    let panels = RefCell::new(SpecialPanels::default());
    let mut player = ScriptedPlayer::new(answers(&[]), &[SpecialPanelResponse::Lot(Some(81))]);
    let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        u1.special_panels_answered,
        vec![(
            SpecialPanelRequest::StudioTownLotPicker { star_limo: true },
            SpecialPanelResponse::Lot(Some(81))
        )]
    );
    assert_eq!(panels.borrow().studio_caller, None);
    update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!((fx.sim().data[0], fx.sim().temps[0]), (1, 81));

    // Kind 13 (Magic Town, 90..=98): `via_blimp` follows global[34] != 0.
    for (g34, via_blimp) in [(0, false), (1, true)] {
        let mut fx = lot(asking(13, 0));
        fx.world.globals[34] = g34;
        let panels = RefCell::new(SpecialPanels::default());
        let mut player = ScriptedPlayer::new(answers(&[]), &[SpecialPanelResponse::Lot(Some(93))]);
        let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!(
            u1.special_panels_answered,
            vec![(
                SpecialPanelRequest::MagicTownLotPicker { via_blimp },
                SpecialPanelResponse::Lot(Some(93))
            )]
        );
        update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!((fx.lamp().data[0], fx.lamp().temps[0]), (1, 93));
    }
}

#[test]
fn special_dialog_wardrobe_kind6_and_charm_kind14() {
    // Non-person calling kind 6 or 14 throws native error 0x1c.
    for kind in [6, 14] {
        let mut fx = lot(asking(kind, 0));
        let panels = RefCell::new(SpecialPanels::default());
        let err = update_with_panels(&mut fx, &panels, &mut answers(&[])).unwrap_err();
        assert!(
            matches!(err, TickError::Fault(f) if matches!(f.trap.kind(), sims_vm::TrapKind::Native { code: 0x1c, .. })),
            "kind {kind} on non-person must throw 0x1c"
        );
    }

    // Kind 6: passes input temp 0 as mode, accepts (True) and cancels (False).
    for (accepted, expected_branch, idx) in [(true, 1, 7), (false, 2, 3)] {
        let mut fx = person_lot(asking(6, 0));
        fx.sim_mut().temps[0] = 2; // formal wear mode
        let panels = RefCell::new(SpecialPanels::default());
        let mut player = ScriptedPlayer::new(
            answers(&[]),
            &[SpecialPanelResponse::Selection {
                accepted,
                index: idx,
            }],
        );
        let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!(
            u1.special_panels_answered,
            vec![(
                SpecialPanelRequest::WardrobeShop {
                    person: SIM,
                    mode: 2
                },
                SpecialPanelResponse::Selection {
                    accepted,
                    index: idx
                }
            )]
        );
        update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!(
            (fx.sim().data[0], fx.sim().temps[0]),
            (expected_branch, idx)
        );
        assert_eq!(panels.borrow().wardrobe_caller, None);
    }

    // Kind 14: Charm Transform accept & cancel.
    for (accepted, expected_branch, idx) in [(true, 1, 4), (false, 2, 1)] {
        let mut fx = person_lot(asking(14, 0));
        let panels = RefCell::new(SpecialPanels::default());
        let mut player = ScriptedPlayer::new(
            answers(&[]),
            &[SpecialPanelResponse::Selection {
                accepted,
                index: idx,
            }],
        );
        let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!(
            u1.special_panels_answered,
            vec![(
                SpecialPanelRequest::CharmTransform { person: SIM },
                SpecialPanelResponse::Selection {
                    accepted,
                    index: idx
                }
            )]
        );
        update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!(
            (fx.sim().data[0], fx.sim().temps[0]),
            (expected_branch, idx)
        );
        assert_eq!(panels.borrow().charm_caller, None);
    }
}

#[test]
fn special_dialog_call_neighbor_kind10_and_pet_picker_kind9() {
    // Kind 10: Call Neighbor (accept sets temp 0 & True; cancel writes -9999, leaves temp 0 untouched & False).
    let mut fx = person_lot(asking(10, 0));
    fx.sim_mut().person.as_mut().unwrap().data[31] = 12;
    fx.sim_mut().temps[0] = 77;
    let panels = RefCell::new(SpecialPanels::default());
    let mut player = ScriptedPlayer::new(answers(&[]), &[SpecialPanelResponse::Neighbor(Some(5))]);
    let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        u1.special_panels_answered,
        vec![(
            SpecialPanelRequest::CallNeighbor {
                caller_neighbor: 12
            },
            SpecialPanelResponse::Neighbor(Some(5))
        )]
    );
    update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!((fx.sim().data[0], fx.sim().temps[0]), (1, 5));
    assert_eq!(panels.borrow().call_neighbor, 0);

    // Kind 10 cancel:
    let mut fx = person_lot(asking(10, 0));
    fx.sim_mut().person.as_mut().unwrap().data[31] = 12;
    fx.sim_mut().temps[0] = 77;
    let panels = RefCell::new(SpecialPanels::default());
    let mut player = ScriptedPlayer::new(answers(&[]), &[SpecialPanelResponse::Neighbor(None)]);
    update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(panels.borrow().call_neighbor, CALL_NEIGHBOR_CANCELLED);
    update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!((fx.sim().data[0], fx.sim().temps[0]), (2, 77));
    assert_eq!(panels.borrow().call_neighbor, 0);

    // Kind 9: Pet Picker reads stack_object as a person; accept preserves world.dialogs.declined
    // for Make New Character (`0x44b064`), cancel resets declined to -1.
    for (accepted, expected_branch, idx, expected_declined) in [(true, 1, 9, 9), (false, 2, 4, -1)]
    {
        let mut fx = lot(asking(9, 0));
        fx.lamp_mut().stack[0].stack_object = SIM as i16;
        let panels = RefCell::new(SpecialPanels::default());
        let mut player = ScriptedPlayer::new(
            answers(&[]),
            &[SpecialPanelResponse::Selection {
                accepted,
                index: idx,
            }],
        );
        let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!(
            u1.special_panels_answered,
            vec![(
                SpecialPanelRequest::PetPicker { pet: SIM },
                SpecialPanelResponse::Selection {
                    accepted,
                    index: idx
                }
            )]
        );
        update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!(
            (
                fx.lamp().data[0],
                fx.lamp().temps[0],
                fx.world.dialogs.declined
            ),
            (expected_branch, idx, expected_declined)
        );
    }

    // Kind 9 with non-person stack_object throws native error 0x1c.
    let mut fx = lot(asking(9, 0));
    fx.lamp_mut().stack[0].stack_object = LAMP as i16;
    let panels = RefCell::new(SpecialPanels::default());
    let err = update_with_panels(&mut fx, &panels, &mut answers(&[])).unwrap_err();
    assert!(
        matches!(err, TickError::Fault(f) if matches!(f.trap.kind(), sims_vm::TrapKind::Native { code: 0x1c, .. }))
    );
}

#[test]
fn pet_picker_preview_draws_skeleton_and_two_default_trait_passes_when_interests_low() {
    let run = |high_interest: bool| {
        let mut fx = lot(asking(9, 0));
        fx.lamp_mut().stack[0].stack_object = SIM as i16;
        fx.program.people.skeletons.insert(
            SIM_GUID,
            sims_content::Skeleton {
                name: "pet".into(),
                file: "pet.bcf".into(),
                place: 0,
                scales: vec![vec![1]],
                bones: Vec::new(),
            },
        );
        let mut data = vec![0i16; 88];
        if high_interest {
            data[46] = 100;
        }
        fx.world
            .neighbors
            .slots
            .push(Some(sims_sim::neighbors::Neighbor {
                id: 1,
                guid: SIM_GUID,
                revision: 5,
                data,
                relationships: Vec::new(),
                friends: 0,
                stale: false,
            }));
        fx.world.crt_rng = sims_core::CrtRng::from_state(0x1234_5678);
        let start = fx.world.crt_rng;
        let panels = RefCell::new(SpecialPanels::default());
        let mut player = ScriptedPlayer::new(
            answers(&[]),
            &[SpecialPanelResponse::Selection {
                accepted: false,
                index: 0,
            }],
        );
        update_with_panels(&mut fx, &panels, &mut player).unwrap();
        let mut probe = start;
        let mut draws = 0usize;
        while probe != fx.world.crt_rng {
            probe.next_u15();
            draws += 1;
            assert!(draws < 200, "unexpectedly many CRT draws");
        }
        (draws, fx.world.crt_rng.state(), fx.world.highest_freed)
    };
    let (high_draws, high_state, high_freed) = run(true);
    let (low_draws, low_state, low_freed) = run(false);
    // Preview copy takes slot 3 (lowest unused above LAMP=1, SIM=2) and frees it.
    assert_eq!(high_freed, 3);
    assert_eq!(low_freed, 3);
    // High-interest neighbor draws only the skeleton copy (64 draws); low-interest
    // neighbor triggers both constructor (0x45962b) and construction reset
    // (0x4598e8) default-trait passes (exactly 78 extra draws -> 142 total).
    assert_eq!((high_draws, high_state), (64, 3_603_001_528));
    assert_eq!((low_draws, low_state), (142, 2_209_264_670));
}

#[test]
fn special_dialog_reference_books_kind12_and_kind15_run_inline_on_same_tick() {
    for (kind, expected_req) in [
        (12, SpecialPanelRequest::SpellBook { caller: Some(SIM) }),
        (15, SpecialPanelRequest::CookBook { caller: Some(SIM) }),
    ] {
        // Headless auto-dismiss completes on tick 1 without yielding!
        let mut fx = person_lot(asking(kind, 0));
        let panels = RefCell::new(SpecialPanels::default());
        let mut player = ScriptedPlayer::new(answers(&[]), &[]);
        let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!(fx.sim().data[0], 1, "kind {kind} must take True on tick 1");
        assert_eq!(
            u1.special_panels_answered,
            vec![(expected_req.clone(), SpecialPanelResponse::Dismissed)]
        );

        // Interactive (`wait_for_books = true`) pauses cleanly BEFORE play-mode recovery.
        let mut fx = person_lot(asking(kind, 0));
        let panels = RefCell::new(SpecialPanels::default());
        let mut player = ScriptedPlayer {
            answers: answers(&[]),
            special_panels: std::collections::VecDeque::new(),
            wait_for_books: true,
        };
        let mut play = Play::default();
        let tuning = tuning();
        let mut interp = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interp.special_panels = Some(&panels);
        let (u, res) = interp.lot_update_kept(&mut fx.world, &tuning, &mut player, Some(&mut play));
        assert!(
            u.errors.is_empty(),
            "kind {kind} pause must not trip play-mode recovery"
        );
        assert_eq!(
            res,
            Err(TickError::UnansweredSpecialPanel {
                shown: ShownSpecialPanel {
                    tick: 2,
                    request: expected_req.clone(),
                },
                given: None,
            })
        );
    }

    // Non-person callers pass `NULL` to `0x5107dc` (`caller: None`) with NO `0x1c` fault
    // (`0x4518e6..0x45197c`).
    for (kind, expected_req) in [
        (12, SpecialPanelRequest::SpellBook { caller: None }),
        (15, SpecialPanelRequest::CookBook { caller: None }),
    ] {
        let mut fx = lot(asking(kind, 0));
        let panels = RefCell::new(SpecialPanels::default());
        let mut player = ScriptedPlayer::new(answers(&[]), &[]);
        let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!(
            fx.lamp().data[0],
            1,
            "non-person kind {kind} must succeed and take True"
        );
        assert_eq!(
            u1.special_panels_answered,
            vec![(expected_req, SpecialPanelResponse::Dismissed)]
        );
    }
}

#[test]
fn special_dialog_reference_book_in_run_tree_by_name_callbacks_and_budget_boundary() {
    // 1. Spellbook opened inside Run Tree By Name mode 0 (me's thread) and mode 1
    //    (stack object's thread) must NOT trigger native 0x44f: headless auto-dismiss
    //    completes on tick 1, and interactive wait unwinds cleanly before play-mode recovery.
    for mode in [0u8, 1u8] {
        let mut fx = person_lot(tree(vec![
            // Stack object = LAMP so mode 1 targets LAMP's thread while mode 0 uses SIM's.
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, LAMP as i16, 1),
            // Run Tree By Name (opcode 28): STR# 303 ([47, 1]), entry 1 ("book_cb"), mode 0 or 1.
            ins(28, 2, 3, [47, 1, 0, 0, 1, mode, 0, 0]),
            assign(scope::MY_DATA, 0, scope::LITERAL, 1, 4),
            assign(scope::MY_DATA, 0, scope::LITERAL, 2, 4),
            ins(0, 4, 4, [0; 8]),
        ]));
        fx.program
            .libraries
            .get_mut(&SIM_FILE)
            .unwrap()
            .tree_names
            .push("book_cb".to_owned());
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .tree_names
            .push("book_cb".to_owned());
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .names
            .insert(4097, "book_cb".to_owned());
        fx.add(
            LAMP_FILE,
            4097,
            tree(vec![ins(36, 0xfe, 0xff, dialog(12, 0))]),
        );
        let expected_caller = if mode == 0 { Some(SIM) } else { None };

        // Interactive wait pauses cleanly without 0x44f or play-mode recovery.
        let mut interactive_world = fx.world.clone();
        let panels = RefCell::new(SpecialPanels::default());
        let mut waiting_player = ScriptedPlayer {
            answers: answers(&[]),
            special_panels: std::collections::VecDeque::new(),
            wait_for_books: true,
        };
        let mut play = Play::default();
        let tuning = tuning();
        let mut interp = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interp.special_panels = Some(&panels);
        let (u, res) = interp.lot_update_kept(
            &mut interactive_world,
            &tuning,
            &mut waiting_player,
            Some(&mut play),
        );
        assert!(
            u.errors.is_empty(),
            "mode {mode} nested book pause must not trip play-mode recovery: {:?}",
            u.errors
        );
        assert_eq!(
            res,
            Err(TickError::UnansweredSpecialPanel {
                shown: ShownSpecialPanel {
                    tick: 2,
                    request: SpecialPanelRequest::SpellBook {
                        caller: expected_caller,
                    },
                },
                given: None,
            })
        );

        // Replaying with Dismissed completes cleanly on the exact same tick!
        let mut dismiss_player =
            ScriptedPlayer::new(answers(&[]), &[SpecialPanelResponse::Dismissed]);
        let u_done = update_with_panels(&mut fx, &panels, &mut dismiss_player).unwrap();
        assert_eq!(
            fx.sim().data[0],
            1,
            "mode {mode} nested book must return True"
        );
        assert_eq!(
            u_done.special_panels_answered,
            vec![(
                SpecialPanelRequest::SpellBook {
                    caller: expected_caller,
                },
                SpecialPanelResponse::Dismissed
            )]
        );
    }

    // 2. Instruction-budget boundary: a Spellbook consumes 1 instruction of TICK_BUDGET
    //    (458_605). Run 458_602 instructions before Dialog(12), then 1 instruction + Sleep(1)
    //    (total = 458_605 -> succeeds) vs 2 instructions + Sleep(1) (total = 458_606 ->
    //    sims_vm::TrapKind::BudgetExhausted { budget: TICK_BUDGET }).
    let outer_iters: i16 = 228; // 228 * (1000 * 2 + 3) = 456_684 instructions
    let rem_iters: i16 = 959; // 959 * 2 = 1_918 instructions -> 458_602 before Dialog(12)
    assert_eq!(
        usize::try_from(outer_iters).unwrap() * 2003 + usize::try_from(rem_iters).unwrap() * 2 + 3,
        sims_vm::TICK_BUDGET
    );
    let build_budget_tree = |one_over: bool| {
        let thousand = 1000i16.to_le_bytes();
        let outer = outer_iters.to_le_bytes();
        let rem = rem_iters.to_le_bytes();
        tree(vec![
            // 0: temp[0] += 1 -> 1
            ins(
                2,
                1,
                1,
                [0, 0, 1, 0, 0, op::ADD, scope::TEMPS, scope::LITERAL],
            ),
            // 1: temp[0] < 1000 ? 0 : 2
            ins(
                2,
                0,
                2,
                [
                    0,
                    0,
                    thousand[0],
                    thousand[1],
                    0,
                    1,
                    scope::TEMPS,
                    scope::LITERAL,
                ],
            ),
            // 2: temp[0] := 0 -> 3
            assign(scope::TEMPS, 0, scope::LITERAL, 0, 3),
            // 3: temp[1] += 1 -> 4
            ins(
                2,
                4,
                4,
                [1, 0, 1, 0, 0, op::ADD, scope::TEMPS, scope::LITERAL],
            ),
            // 4: temp[1] < outer_iters ? 0 : 5
            ins(
                2,
                0,
                5,
                [1, 0, outer[0], outer[1], 0, 1, scope::TEMPS, scope::LITERAL],
            ),
            // 5: temp[2] += 1 -> 6
            ins(
                2,
                6,
                6,
                [2, 0, 1, 0, 0, op::ADD, scope::TEMPS, scope::LITERAL],
            ),
            // 6: temp[2] < rem_iters ? 5 : 7
            ins(
                2,
                5,
                7,
                [2, 0, rem[0], rem[1], 0, 1, scope::TEMPS, scope::LITERAL],
            ),
            // 7: Dialog kind 12 (instruction 458_603) -> 8
            ins(36, 8, 8, dialog(12, 0)),
            // 8: temp[3] := 1 (instruction 458_604) -> 10 if one_over else 9
            assign(
                scope::TEMPS,
                3,
                scope::LITERAL,
                1,
                if one_over { 10 } else { 9 },
            ),
            // 9: Sleep (instruction 458_605 if !one_over, 458_606 if one_over)
            ins(0, 9, 9, [0; 8]),
            // 10: extra instruction (458_605) before Sleep (458_606 -> BudgetExhausted)
            assign(scope::TEMPS, 3, scope::LITERAL, 2, 9),
        ])
    };
    let mut fx_ok = person_lot(build_budget_tree(false));
    let panels_ok = RefCell::new(SpecialPanels::default());
    let mut player_ok = ScriptedPlayer::new(answers(&[]), &[]);
    let u_ok = update_with_panels(&mut fx_ok, &panels_ok, &mut player_ok)
        .expect("book at exact TICK_BUDGET boundary must succeed");
    assert_eq!(u_ok.special_panels_answered.len(), 1);
    assert_eq!(fx_ok.sim().temps[3], 1);

    let mut fx_over = person_lot(build_budget_tree(true));
    let panels_over = RefCell::new(SpecialPanels::default());
    let mut player_over = ScriptedPlayer::new(answers(&[]), &[]);
    let err_over = update_with_panels(&mut fx_over, &panels_over, &mut player_over).unwrap_err();
    assert!(
        matches!(err_over, TickError::Fault(ref f) if matches!(f.trap.kind(), sims_vm::TrapKind::BudgetExhausted { .. })),
        "exceeding TICK_BUDGET by 1 instruction past book must trap BudgetExhausted, got {err_over:?}"
    );
}

#[test]
fn special_dialog_informs_precheck_kind13_gate_and_pet_picker_speed_hold() {
    // 1. `0x451562..0x4515a9` + `0x4443ab`: `informs` (operand 7 bit 0) runs AFTER
    //    the record pre-check (closing SHOWN -> DONE) and handles kinds 5, 7, 8, 11, 13
    //    through `end_of_update` without portrait formatting.
    for (kind, expected_req, response) in [
        (
            5,
            SpecialPanelRequest::DowntownLotPicker,
            SpecialPanelResponse::Lot(Some(22)),
        ),
        (
            7,
            SpecialPanelRequest::VacationLotPicker {
                on_residential: true,
            },
            SpecialPanelResponse::Lot(Some(41)),
        ),
        (
            8,
            SpecialPanelRequest::OldTownLotPicker { unleashed: false },
            SpecialPanelResponse::Lot(Some(58)),
        ),
        (
            11,
            SpecialPanelRequest::StudioTownLotPicker { star_limo: false },
            SpecialPanelResponse::Lot(Some(81)),
        ),
        (
            13,
            SpecialPanelRequest::MagicTownLotPicker { via_blimp: true },
            SpecialPanelResponse::Lot(Some(93)),
        ),
    ] {
        // Set operand 7 = 0x81 (bit 0 = informs, bit 7 = non-modal) AND global[34] = 0:
        // `0x4443ab` passes literal `0` to the dedicated constructors, ignoring bit 7,
        // and `0x551285` initializes `[dialog+0xec] = 1` (`via_blimp: true`)!
        let mut fx = lot(tree(vec![
            ins(36, 1, 2, [0, 0, 0, 0, 0, kind, 0, 0x81]),
            assign(scope::MY_DATA, 0, scope::LITERAL, 1, 3),
            assign(scope::MY_DATA, 0, scope::LITERAL, 2, 3),
            ins(0, 3, 3, [0; 8]),
        ]));
        fx.world.globals[34] = 0;
        fx.world.dialogs.records.push(sims_sim::Dialog {
            caller: LAMP,
            operands: dialog(0, 0),
            status: 1, // SHOWN
        });
        let panels = RefCell::new(SpecialPanels::default());
        let mut player = ScriptedPlayer::new(answers(&[]), std::slice::from_ref(&response));
        let u = update_with_panels(&mut fx, &panels, &mut player).unwrap();
        assert_eq!(fx.lamp().data[0], 1, "informs kind {kind} must take True");
        assert_eq!(u.special_panels_answered, vec![(expected_req, response)]);
        assert!(
            fx.world.dialogs.records.is_empty(),
            "old SHOWN record and informs record must both be closed & drained"
        );
    }

    // Unsupported informs kind (e.g. kind 6) must STILL run the SHOWN -> DONE pre-check first.
    let mut fx = lot(tree(vec![
        ins(36, 1, 2, [0, 0, 0, 0, 0, 6, 0, 1]),
        assign(scope::MY_DATA, 0, scope::LITERAL, 1, 3),
        assign(scope::MY_DATA, 0, scope::LITERAL, 2, 3),
        ins(0, 3, 3, [0; 8]),
    ]));
    fx.world.dialogs.records.push(sims_sim::Dialog {
        caller: LAMP,
        operands: dialog(0, 0),
        status: 1, // SHOWN
    });
    let panels = RefCell::new(SpecialPanels::default());
    let err = update_with_panels(&mut fx, &panels, &mut answers(&[])).unwrap_err();
    assert!(matches!(
        err,
        TickError::Fault(f) if matches!(f.trap.kind(), sims_vm::TrapKind::Unsupported(_))
    ));
    assert_eq!(
        fx.world.dialogs.records[0].status,
        5, // DONE
        "0x451562..0x45158d pre-check must close SHOWN record before informs trap"
    );

    // 2. Kind 13 `[0x6f2a58]+0xf8` gate (`magic_picker_blocked`): yields without arming -1
    //    while blocked, then arms -1 and opens MagicTownLotPicker once cleared.
    let mut fx = lot(asking(13, 0));
    let panels = RefCell::new(SpecialPanels {
        magic_picker_blocked: true,
        ..SpecialPanels::default()
    });
    let mut player = ScriptedPlayer::new(answers(&[]), &[SpecialPanelResponse::Lot(Some(93))]);
    let u_blocked = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert!(u_blocked.special_panels_answered.is_empty());
    assert_eq!(
        panels.borrow().magic_lot,
        0,
        "kind 13 must NOT arm magic_lot = -1 while magic_picker_blocked is true"
    );
    panels.borrow_mut().magic_picker_blocked = false;
    let u_open = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        u_open.special_panels_answered,
        vec![(
            SpecialPanelRequest::MagicTownLotPicker { via_blimp: false },
            SpecialPanelResponse::Lot(Some(93))
        )]
    );
    assert_eq!(panels.borrow().magic_lot, 93);

    // 3. Kind 9 Pet Picker saves speed, sets 760, and restores via `World::set_speed`
    //    (`0x441bb2..0x441de8`), which updates `return_speed` when idle speed hold is active!
    let mut fx = lot(asking(9, 0));
    fx.lamp_mut().stack[0].stack_object = SIM as i16;
    fx.sim_mut().person.as_mut().unwrap().motives[11] = -10.0;
    fx.world.globals[18] = -1;
    fx.world.set_speed(25);
    assert!(fx.world.idle_speed(true));
    assert_eq!(fx.world.speed(), 1000);
    assert_eq!(fx.world.return_speed(), 25);
    let panels = RefCell::new(SpecialPanels::default());
    let mut player = ScriptedPlayer::new(
        answers(&[]),
        &[SpecialPanelResponse::Selection {
            accepted: true,
            index: 2,
        }],
    );
    update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        fx.world.speed(),
        1000,
        "active idle-speed hold must stay at 1000"
    );
    assert_eq!(
        fx.world.return_speed(),
        1000,
        "restoring saved speed (1000) through World::set_speed during idle hold updates return_speed"
    );

    // 4. Headless `ScriptedPlayer` with a queued `Lot(Some(93))` preceded by a Spellbook
    //    must auto-dismiss the book WITHOUT consuming the queued picker response!
    let mut fx = person_lot(tree(vec![
        ins(36, 1, 1, dialog(12, 0)), // inline Spellbook
        ins(36, 2, 2, dialog(13, 0)), // Magic Town lot picker
        assign(scope::MY_DATA, 0, scope::LITERAL, 1, 3),
        ins(0, 3, 3, [0; 8]),
    ]));
    let panels = RefCell::new(SpecialPanels::default());
    let mut player = ScriptedPlayer::new(answers(&[]), &[SpecialPanelResponse::Lot(Some(93))]);
    let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        u1.special_panels_answered,
        vec![
            (
                SpecialPanelRequest::SpellBook { caller: Some(SIM) },
                SpecialPanelResponse::Dismissed
            ),
            (
                SpecialPanelRequest::MagicTownLotPicker { via_blimp: false },
                SpecialPanelResponse::Lot(Some(93))
            ),
        ]
    );
    assert_eq!(panels.borrow().magic_lot, 93);
}

#[test]
fn special_panel_end_of_update_order_and_mutual_exclusion() {
    // 0x4413e1..0x442320: Kind 10 (call_neighbor) falls through to Kind 5 (downtown_lot),
    // which falls through to the mutually exclusive chain (8 -> 6 -> 14 -> 9 -> 7 -> 11 -> 13).
    let mut fx = lot(sleeper());
    fx.program.zoning.insert(58, 2);
    let panels = RefCell::new(SpecialPanels {
        call_neighbor: -7,
        downtown_lot: -1,
        old_town_lot: -1,
        magic_lot: -1,
        ..SpecialPanels::default()
    });
    let mut player = ScriptedPlayer::new(
        answers(&[]),
        &[
            SpecialPanelResponse::Neighbor(Some(3)),
            SpecialPanelResponse::Lot(Some(22)),
            SpecialPanelResponse::Lot(Some(58)),
            SpecialPanelResponse::Lot(Some(93)),
        ],
    );
    // Tick 1 fires Kind 10, Kind 5, and Kind 8 (jumping past Kind 13!).
    let u1 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        u1.special_panels_answered
            .iter()
            .map(|(r, _)| r.kind())
            .collect::<Vec<_>>(),
        vec![10, 5, 8]
    );
    assert_eq!(panels.borrow().magic_lot, -1);
    // Tick 2 fires the remaining Kind 13!
    let u2 = update_with_panels(&mut fx, &panels, &mut player).unwrap();
    assert_eq!(
        u2.special_panels_answered
            .iter()
            .map(|(r, _)| r.kind())
            .collect::<Vec<_>>(),
        vec![13]
    );
    assert_eq!(panels.borrow().magic_lot, 93);
}
