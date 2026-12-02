//! Synthetic clean-room tests for VM Primitive Edge-Case Parity Pass 2
//! (`docs/decisions/20261201-vm-primitives-edge-case-parity-2.md`). No game
//! data.

use crate::create::container;
use crate::find_location::placeable;
use crate::support::*;
use crate::visits::stand;
use sims_content::Profile;
use sims_formats::execution::{ObjectFunction, Slot};
use sims_sim::neighbors::{Neighbor, Neighbors};
use sims_sim::route::{Context, Route, RouteSlot};
use sims_vm::Status;

#[test]
fn set_to_next_mode_6_reads_local_0_when_frame_has_no_parameters() {
    // 0x44f211 -> 0x47518b reads word 0 of frame storage (parameters followed
    // by locals): a 0-parameter frame with locals reads local 0.
    let mut fx = Fixture::new();
    fx.add_object(3).data[59] = 42;
    fx.add_object(4).data[59] = 99;
    fx.add(
        LAMP_FILE,
        4096,
        shaped(
            0x8002,
            0,
            0,
            1,
            vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 42, 1),
                ins(
                    31,
                    RETURN_TRUE,
                    RETURN_FALSE,
                    [0, 0, 0, 0, 0x86, scope::TEMPS, 0, 0],
                ),
            ],
        ),
    );
    assert_eq!(fx.run_with(LAMP, 4096, 0, &[], 100), Ok(true));
    assert_eq!(fx.lamp().temps[0], 3);
}

#[test]
fn inventory_linked_record_ignores_uncataloged_neighbor_records() {
    // 0x42571f -> 0x5ed65e reads only `[record + 4]` (GUID) and never
    // dereferences `[record + 8]` (definition pointer).
    let mut fx = Fixture::new();
    let rec = |id: i16, guid: u32| Neighbor {
        id,
        guid,
        revision: 5,
        data: vec![0; 256],
        relationships: Vec::new(),
        friends: 0,
        stale: true,
    };
    *fx.world.neighbors = Neighbors {
        slots: vec![Some(rec(1, 0xDEAD_BEEF)), Some(rec(2, SIM_GUID))],
        ..Neighbors::default()
    };
    // Manage Inventory (opcode 51): op 0 (count) on owner=me (flag 0),
    // token kind 1, GUID = 0x1111 (LAMP_GUID), count into temp 0.
    let [g0, g1, g2, g3] = LAMP_GUID.to_le_bytes();
    fx.add(
        SIM_FILE,
        4096,
        tree(vec![ins(
            51,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 1, 0, 0, g0, g1, g2, g3],
        )]),
    );
    // Op 0 (add 1 token) finds neighbor 2 without trapping on neighbor 1's
    // uncataloged GUID.
    assert_eq!(fx.run_with(SIM, 4096, 0, &[], 100), Ok(true));
    assert_eq!(fx.world.neighbors.inventories.len(), 1);
    assert_eq!(fx.world.neighbors.inventories[0].neighbor, 2);
    assert_eq!(fx.world.neighbors.inventories[0].items.len(), 1);
}

#[test]
fn find_best_object_invalid_scope_is_native_error_9_and_primitive_check_returns_false() {
    // Out-of-range scope word (> 255 or negative) raises native error 9
    // (0x44f3fa -> 0x453141), not Unsupported.
    for bad_scope in [-1i16, 300] {
        let mut fx = Fixture::new();
        let [s0, s1] = bad_scope.to_le_bytes();
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![ins(
                14,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 0, 0, s0, s1, 8, 0],
            )]),
        );
        assert_eq!(code(fx.run_with(LAMP, 4096, 0, &[], 100)), Some(9));
    }

    // Check tree ID < 0x100 (primitive) returns null from 0x402154, so
    // 0x4749b5 writes its mark and returns false cleanly.
    let mut fx = Fixture::new();
    let widget_guid = 0x7778;
    let file = fx.add_type(widget_guid, 4, 0, 0);
    fx.world.types.insert(31, widget_guid);
    let table = fx
        .program
        .libraries
        .get_mut(&file)
        .unwrap()
        .callbacks
        .get_mut(&128)
        .unwrap();
    table.resize(
        0x20,
        ObjectFunction {
            condition: 0,
            action: 0,
        },
    );
    table[0x12] = ObjectFunction {
        condition: 4, // primitive ID < 0x100
        action: 0x1000,
    };
    let lamp_room = fx.lamp().data[29];
    let w = fx.add_object(3);
    w.guid = widget_guid;
    w.data[8] = 0;
    w.data[25] = 0;
    w.data[29] = lamp_room;
    w.data[31] = 50;
    fx.lamp_mut().data[25] = 1;
    fx.sim_mut().data[25] = 1;
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(14, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    assert_eq!(fx.run_with(LAMP, 4096, 0, &[], 100), Ok(false));
}

#[test]
fn run_tree_by_name_reads_any_string_table_and_selects_semi_global_file() {
    // 1. Table 300 (!= 303) in the private file works cleanly (0x44babb).
    let mut fx = Fixture::new();
    const TARGET_TREE: u16 = 4300;
    fx.add(
        LAMP_FILE,
        TARGET_TREE,
        tree(vec![assign(
            scope::MY_DATA,
            20,
            scope::LITERAL,
            77,
            RETURN_TRUE,
        )]),
    );
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .names
        .insert(TARGET_TREE, "CustomTarget".to_owned());
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .strings
        .insert(300, vec!["CustomTarget".to_owned()]);
    let [t0, t1] = 300u16.to_le_bytes();
    fx.add(
        SIM_FILE,
        4096,
        tree(vec![ins(
            28,
            RETURN_TRUE,
            RETURN_FALSE,
            [t0, t1, 0, 0, 1, 0, 0, 0],
        )]),
    );
    assert_eq!(fx.run_with(SIM, 4096, LAMP as i16, &[], 100), Ok(true));
    assert_eq!(fx.sim().data[20], 77);

    // 2. A semi-global tree (0x2000) with byte 2 bit 0 clear reads from the
    // code owner's semi-global file (`SEMI_FILE`, 0x44ba88..0x44baa3), not
    // `LAMP_FILE`.
    let mut fx = Fixture::new();
    fx.add(
        LAMP_FILE,
        TARGET_TREE,
        tree(vec![assign(
            scope::MY_DATA,
            21,
            scope::LITERAL,
            88,
            RETURN_TRUE,
        )]),
    );
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .names
        .insert(TARGET_TREE, "SemiNamed".to_owned());
    fx.program
        .libraries
        .get_mut(&SEMI_FILE)
        .unwrap()
        .strings
        .insert(305, vec!["SemiNamed".to_owned()]);
    let [t0, t1] = 305u16.to_le_bytes();
    fx.add(
        SEMI_FILE,
        0x2000,
        tree(vec![ins(
            28,
            RETURN_TRUE,
            RETURN_FALSE,
            [t0, t1, 0, 0, 1, 0, 0, 0],
        )]),
    );
    assert_eq!(fx.run_with(LAMP, 0x2000, LAMP as i16, &[], 100), Ok(true));
    assert_eq!(fx.lamp().data[21], 88);
}

#[test]
fn reach_missing_animation_clip_returns_branch_without_trapping() {
    // 0x589f3a..0x589f45: when the reach table names a clip not defined in any
    // animation file, start_reach returns false cleanly (saving profile_stale
    // = false) and Reach branches `!moves`.
    for (moves, expected) in [(1i16, false), (0, true)] {
        let (mut fx, _) = container();
        fx.world.globals[19] = 0;
        fx.world.ticks = 10;
        let sim = fx.sim_mut();
        sim.position = [40, 40, 1];
        sim.data[29] = 1;
        sim.slots = vec![
            sims_formats::saved_objects::Slot {
                unknown: 0,
                object: 0,
            };
            6
        ];
        let widget = crate::find_location::widget(&mut fx);
        fx.world.objects.get_mut(&widget).unwrap().data[4] = 0x21;
        fx.add(
            LAMP_FILE,
            4097,
            tree(vec![ins(4, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
        );
        assert_eq!(fx.run_with(LAMP, 4097, widget as i16, &[], 1000), Ok(true));
        // Point adult reach table (154) slot 1 at a clip absent from animations.
        fx.program
            .libraries
            .get_mut(&GLOBAL)
            .unwrap()
            .strings
            .insert(154, vec![String::new(), "absent-reach-clip".to_owned()]);
        fx.world.types.insert(8, SIM_GUID);
        fx.program
            .people
            .profiles
            .insert(SIM_GUID, Profile::default());
        let [m0, m1] = moves.to_le_bytes();
        fx.add(
            SIM_FILE,
            4096,
            shaped(
                0x8002,
                0,
                1,
                0,
                vec![ins(
                    47,
                    RETURN_TRUE,
                    RETURN_FALSE,
                    [0, 0, m0, m1, 0, 0, 0, 0],
                )],
            ),
        );
        fx.thread(SIM, 4096, &[0]);
        fx.sim_mut().stack[0].stack_object = widget as i16;
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        assert_eq!(
            interpreter.turn(&mut fx.world, SIM, 100),
            Ok(Status::Returned(expected))
        );
        assert!(!fx.world.animators[&SIM].profile_stale);
    }
}

#[test]
fn burn_without_fire_type_returns_false_on_early_exits_and_traps_on_creation() {
    // 0x44d9d6: resolving a missing fire type returns null harmlessly until
    // make_fire (0x440b44) actually tries to instantiate a fire.
    let (mut fx, _) = placeable();
    let w = stand(&mut fx, [3, 3]);
    // STOPS flag (0x800) exits early before make_fire.
    fx.world.objects.get_mut(&w).unwrap().data[8] = 0x800;
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(9, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    assert_eq!(fx.run_with(LAMP, 4096, w as i16, &[], 100), Ok(false));

    // Out-of-bounds tile (0, 0) also exits early before make_fire.
    let (mut fx, _) = placeable();
    let w = stand(&mut fx, [0, 0]);
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(9, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    assert_eq!(fx.run_with(LAMP, 4096, w as i16, &[], 100), Ok(false));

    // When make_fire IS reached with no fire type in catalog, it still traps.
    let (mut fx, _) = placeable();
    let w = stand(&mut fx, [3, 3]);
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(9, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    assert!(matches!(
        trap(fx.run_with(LAMP, 4096, w as i16, &[], 100)),
        sims_vm::TrapKind::Unsupported(m) if m.contains("0x440b44")
    ));
}

#[test]
fn go_to_relative_invalid_facing_returns_false() {
    // 0x45c768..0x45c772: invalid facing byte logs and returns false cleanly.
    let mut fx = Fixture::new();
    fx.add(
        SIM_FILE,
        4096,
        tree(vec![ins(
            27,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 0, 8, 0, 0, 0, 0],
        )]),
    );
    assert_eq!(fx.run_with(SIM, 4096, LAMP as i16, &[], 100), Ok(false));
}

#[test]
fn go_to_slot_empty_path_under_way_and_unknown_state_end_route_cleanly() {
    // 1. UNDER_WAY (state 3) with byte_78 = true and an empty path hits
    // 0x45b303 -> 0x45b2f7 (INTERRUPTED -> plays "end_route" -> FAILED).
    // 2. Unknown primitive_state outside 0..=20 (e.g. 21, -1) hits 0x45aef0 ->
    // 0x45b6a4 (FAILED -> end_route, no "end_route" sound).
    for (saved_state, expect_end_route_sound) in [(3i32, true), (21, false), (-1, false)] {
        let mut fx = Fixture::new();
        fx.sim_mut().position = [40, 40, 1];
        fx.lamp_mut().position = [40, 40, 1];
        fx.world.animators.insert(SIM, sims_sim::animator::LOADED);
        let ctx = Context {
            person: SIM,
            target: LAMP,
            slot: RouteSlot {
                offset: [0; 3],
                number: 0,
                standing: 1,
                sitting: 0,
                ground: 0,
                flags: 0,
                snap_target: -1,
                proximity: [16; 3],
                gradient: 0x3e40_0000,
                facing: -2,
                resolution: 16,
            },
            candidates: Vec::new(),
            chosen: -1,
            best: -1,
            word_58: 0,
            time: 0,
            saved: [40, 40],
            word_68: 0,
            start: [40, 40, 0],
            byte_78: true,
            objects: [0; 2],
            byte_84: false,
            result: 0,
            word_8c: 0,
            byte_8e: false,
            word_94: 0,
            limit: 16,
            action: 0,
        };
        fx.world.routing.routes.insert(
            SIM,
            Route {
                contexts: vec![ctx],
                path: Vec::new(),
            },
        );
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![ins(45, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
        );
        fx.thread(SIM, 4096, &[]);
        fx.sim_mut().stack[0].stack_object = LAMP as i16;
        fx.sim_mut().stack[0].primitive_state = saved_state;
        let sounds = std::cell::RefCell::new(Vec::new());
        let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.sounds = Some(&sounds);
        assert_eq!(
            interpreter.turn(&mut fx.world, SIM, 100),
            Ok(Status::Returned(false)),
            "saved_state {saved_state}"
        );
        assert!(fx.world.routing.routes[&SIM].contexts.is_empty());
        let played_end_route = sounds.borrow().iter().any(|e| {
            matches!(
                e,
                sims_vm::SoundEvent::Play { name, .. } if name == "end_route"
            )
        });
        assert_eq!(
            played_end_route, expect_end_route_sound,
            "saved_state {saved_state}"
        );
    }
}

#[test]
fn go_to_slot_state_13_waits_up_to_15_ticks_and_respects_interruption() {
    // 0x45b5e2..0x45b6a3: state 13 pushes "route waiting animation" while
    // elapsed < 15, clears ctx.time and returns to CANDIDATES once elapsed >= 15,
    // and fails with result 4 if interrupted.
    let make_fx = |ticks: u32, start_time: i32, with_wait_tree: bool, interrupted: bool| {
        let mut fx = Fixture::new();
        fx.world.ticks = ticks;
        fx.sim_mut().position = [40, 40, 1];
        fx.sim_mut().data[8] = 0; // if CANDIDATES is reached, transitions LOST -> FAILED
        fx.lamp_mut().position = [40, 40, 1];
        fx.world.animators.insert(SIM, sims_sim::animator::LOADED);
        if with_wait_tree {
            const WAIT_BHAV: u16 = 4310;
            fx.add(
                SIM_FILE,
                WAIT_BHAV,
                shaped(
                    0x8002,
                    0,
                    1,
                    0,
                    vec![
                        assign(scope::PARAMETERS, 0, scope::LITERAL, 10, 1),
                        ins(0, RETURN_TRUE, RETURN_FALSE, [0; 8]),
                    ],
                ),
            );
            fx.program
                .libraries
                .get_mut(&SIM_FILE)
                .unwrap()
                .names
                .insert(WAIT_BHAV, "route waiting animation".to_owned());
        }
        if interrupted {
            let person = fx.sim_mut().person.as_mut().unwrap();
            person.data[71] = 0;
            person.queue.insert(
                0,
                sims_formats::saved_objects::Interaction {
                    flags: 2,
                    ..person.active.clone()
                },
            );
        }
        let ctx = Context {
            person: SIM,
            target: LAMP,
            slot: RouteSlot {
                offset: [0; 3],
                number: 0,
                standing: 1,
                sitting: 0,
                ground: 0,
                flags: 0,
                snap_target: -1,
                proximity: [16; 3],
                gradient: 0x3e40_0000,
                facing: -2,
                resolution: 16,
            },
            candidates: Vec::new(),
            chosen: -1,
            best: -1,
            word_58: 0,
            time: start_time,
            saved: [40, 40],
            word_68: 0,
            start: [40, 40, 0],
            byte_78: true,
            objects: [0; 2],
            byte_84: false,
            result: 0,
            word_8c: 0,
            byte_8e: false,
            word_94: 0,
            limit: 16,
            action: 0,
        };
        fx.world.routing.routes.insert(
            SIM,
            Route {
                contexts: vec![ctx],
                path: Vec::new(),
            },
        );
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![ins(45, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
        );
        fx.thread(SIM, 4096, &[]);
        fx.sim_mut().stack[0].stack_object = LAMP as i16;
        fx.sim_mut().stack[0].primitive_state = 13;
        fx
    };

    // 1. Elapsed < 15 with WAIT_TREE pushes it and yields (preserving state 13
    // and setting ctx.time = ticks).
    let mut fx = make_fx(100, 0, true, false);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(
        interpreter.turn(&mut fx.world, SIM, 100),
        Ok(Status::Yielded)
    );
    assert_eq!(fx.sim().stack.len(), 2);
    assert_eq!(fx.sim().stack[0].primitive_state, 13);
    assert_eq!(fx.world.routing.routes[&SIM].contexts[0].time, 100);

    // 2. Elapsed >= 15 does not push WAIT_TREE; clears ctx.time and returns to
    // CANDIDATES (which here sees data[8] & 8 == 0 and ends cleanly).
    let mut fx = make_fx(115, 100, true, false);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(
        interpreter.turn(&mut fx.world, SIM, 100),
        Ok(Status::Returned(false))
    );
    assert_eq!(fx.sim().person.as_ref().unwrap().data[62], 1);

    // 3. Interrupted fails with result 4 without pushing WAIT_TREE.
    let mut fx = make_fx(100, 0, true, true);
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(
        interpreter.turn(&mut fx.world, SIM, 100),
        Ok(Status::Returned(false))
    );
    assert_eq!(fx.sim().person.as_ref().unwrap().data[62], 4);
}

#[test]
fn run_tree_by_name_declines_kind_4_negative_entry_and_empty_tree_in_all_modes() {
    // 0x474917 / 0x474921 / 0x44bc3b / 0x474ada: in modes 0, 1, and 2, a
    // kind-4 BHAV with negative temp 0 or an empty BHAV branches false cleanly;
    // mode 2 must not write RAN_TREE to the parent frame on rejection.
    const KIND4_TREE: u16 = 4320;
    const EMPTY_TREE: u16 = 4321;
    for (target_tree, tree_name, behavior) in [
        (
            KIND4_TREE,
            "Kind4Target",
            shaped(
                0x8002,
                4,
                1,
                0,
                vec![assign(scope::TEMPS, 7, scope::LITERAL, 1, RETURN_TRUE)],
            ),
        ),
        (EMPTY_TREE, "EmptyTarget", shaped(0x8002, 0, 0, 0, vec![])),
    ] {
        for mode in [0u8, 1, 2] {
            let mut fx = Fixture::new();
            fx.add(LAMP_FILE, target_tree, behavior.clone());
            fx.program
                .libraries
                .get_mut(&LAMP_FILE)
                .unwrap()
                .names
                .insert(target_tree, tree_name.to_owned());
            fx.program
                .libraries
                .get_mut(&SIM_FILE)
                .unwrap()
                .strings
                .insert(300, vec![tree_name.to_owned()]);
            let [t0, t1] = 300u16.to_le_bytes();
            fx.add(
                SIM_FILE,
                4096,
                tree(vec![
                    ins(28, 1, 2, [t0, t1, 0, 0, 1, mode, 0, 0]),
                    assign(scope::TEMPS, 5, scope::LITERAL, 1, RETURN_TRUE),
                    assign(scope::TEMPS, 5, scope::LITERAL, 2, RETURN_FALSE),
                ]),
            );
            fx.sim_mut().temps[0] = -1;
            fx.lamp_mut().temps[0] = -1;
            fx.thread(SIM, 4096, &[]);
            fx.sim_mut().stack[0].stack_object = LAMP as i16;
            let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
            // Step once on opcode 28 to verify primitive_state stays 0 in mode 2.
            assert_eq!(
                interpreter.step(&mut fx.world, SIM),
                Ok(Status::Running),
                "{tree_name} mode {mode}"
            );
            assert_eq!(
                fx.sim().stack.len(),
                1,
                "{tree_name} mode {mode} must not push"
            );
            assert_eq!(
                fx.sim().stack[0].primitive_state,
                0,
                "{tree_name} mode {mode} must not set RAN_TREE"
            );
            assert_eq!(
                fx.sim().stack[0].node,
                2,
                "{tree_name} mode {mode} must branch false"
            );
            assert_eq!(
                interpreter.turn(&mut fx.world, SIM, 100),
                Ok(Status::Returned(false)),
                "{tree_name} mode {mode}"
            );
            assert_eq!(fx.sim().temps[5], 2, "{tree_name} mode {mode}");
            // Modes 0 and 1 write the synchronous stop-frame mark (-1) onto the
            // target thread's frame storage before returning false (0x474ada).
            if mode != 2 {
                let marked = if mode == 0 { SIM } else { LAMP };
                let words = &fx.world.frame_storage[&marked].words;
                assert!(
                    words.contains(&Some(-1)),
                    "{tree_name} mode {mode} should write synchronous stop mark on object {marked}"
                );
            }
        }
    }
}

#[test]
fn program_tree_and_direct_dispatch_reject_semi_global_ids_above_0x2328() {
    // 0x40215f..0x402180: GetFile returns null for tree IDs above 0x2328 (9000),
    // so both Program::tree and direct BHAV opcode dispatch reject 0x2329 with
    // Tree::Missing / native error 0x44e.
    let mut fx = Fixture::new();
    fx.add(
        SEMI_FILE,
        0x2328,
        tree(vec![assign(
            scope::TEMPS,
            0,
            scope::LITERAL,
            11,
            RETURN_TRUE,
        )]),
    );
    fx.add(
        SEMI_FILE,
        0x2329,
        tree(vec![assign(
            scope::TEMPS,
            0,
            scope::LITERAL,
            22,
            RETURN_TRUE,
        )]),
    );
    assert!(matches!(
        fx.program.tree(LAMP_FILE, 0x2328),
        sims_vm::Tree::Behavior(_, _)
    ));
    assert!(matches!(
        fx.program.tree(LAMP_FILE, 0x2329),
        sims_vm::Tree::Missing
    ));
    // Direct opcode call to 0x2328 succeeds; direct call to 0x2329 raises 0x44e.
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(0x2328, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    assert_eq!(fx.run_with(LAMP, 4096, 0, &[], 100), Ok(true));
    assert_eq!(fx.lamp().temps[0], 11);
    fx.add(
        LAMP_FILE,
        4097,
        tree(vec![ins(0x2329, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    assert!(matches!(
        trap(fx.run_with(LAMP, 4097, 0, &[], 100)),
        sims_vm::TrapKind::MissingTree { id: 0x2329 }
    ));
}

#[test]
fn named_tree_id_zero_returns_none_and_skips_side_effects() {
    // 0x4021f2 uses 0 as the not-found sentinel; 0x44bbed branches false before
    // writing a synchronous mark or waking the thread.
    let mut fx = Fixture::new();
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .names
        .insert(0, "ZeroNamed".to_owned());
    assert_eq!(fx.program.named_tree(LAMP_FILE, "ZeroNamed"), Ok(None));
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .strings
        .insert(300, vec!["ZeroNamed".to_owned()]);
    let [t0, t1] = 300u16.to_le_bytes();
    fx.add(
        SIM_FILE,
        4096,
        tree(vec![ins(
            28,
            RETURN_TRUE,
            RETURN_FALSE,
            [t0, t1, 0, 0, 1, 1, 0, 0],
        )]),
    );
    assert_eq!(fx.run_with(SIM, 4096, LAMP as i16, &[], 100), Ok(false));
    assert!(!fx.world.frame_storage.contains_key(&LAMP));
}

#[test]
fn find_best_object_declines_empty_kind_4_negative_and_oversized_check_trees() {
    // 0x4749b5 -> 0x4748f8..0x474921: empty BHAV, kind-4 with negative temp 0,
    // and instruction count >= 0x8000 (negative signed 16-bit count) all
    // decline cleanly and skip the candidate instead of faulting.
    let cases = [
        ("empty", shaped(0x8002, 0, 0, 0, vec![])),
        (
            "kind4_neg",
            shaped(
                0x8002,
                4,
                1,
                0,
                vec![ins(2, RETURN_TRUE, RETURN_TRUE, [0; 8])],
            ),
        ),
        (
            "signed_overflow",
            shaped(
                0x8002,
                0,
                0,
                0,
                vec![ins(2, RETURN_TRUE, RETURN_TRUE, [0; 8]); 0x8000],
            ),
        ),
    ];
    for (label, behavior) in cases {
        let mut fx = Fixture::new();
        let widget_guid = 0x7779;
        let file = fx.add_type(widget_guid, 4, 0, 0);
        fx.world.types.insert(32, widget_guid);
        fx.add(file, 0x1010, behavior);
        let table = fx
            .program
            .libraries
            .get_mut(&file)
            .unwrap()
            .callbacks
            .get_mut(&128)
            .unwrap();
        table.resize(
            0x20,
            ObjectFunction {
                condition: 0,
                action: 0,
            },
        );
        table[0x12] = ObjectFunction {
            condition: 0x1010,
            action: 0x1000,
        };
        let lamp_room = fx.lamp().data[29];
        let w = fx.add_object(3);
        w.guid = widget_guid;
        w.data[8] = 0;
        w.data[25] = 0;
        w.data[29] = lamp_room;
        w.data[31] = 50;
        fx.lamp_mut().data[25] = 1;
        fx.lamp_mut().temps[0] = -1;
        fx.sim_mut().data[25] = 1;
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![ins(14, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
        );
        assert_eq!(fx.run_with(LAMP, 4096, 0, &[], 100), Ok(false), "{label}");
        assert!(
            fx.world.frame_storage[&LAMP].words.contains(&Some(-1)),
            "{label} should leave synchronous stop mark"
        );
    }
}

#[test]
fn go_to_slot_stand_up_missing_tree_fails_cleanly() {
    // 0x45b26f -> 0x45aee2: when a seated person needs to stand up and the
    // seat's Stand tree cannot be pushed (missing BHAV), the route keeps
    // state = FAILED and returns Ok(false) without altering word 37 or 72.
    let (mut fx, _) = container();
    fx.sim_mut().position = [40, 40, 1];
    fx.sim_mut().data[8] = 8;
    fx.sim_mut().data[29] = 1;
    fx.sim_mut().person.as_mut().unwrap().data[0] = 1; // posture = sitting
    fx.sim_mut().person.as_mut().unwrap().data[37] = 12;
    fx.sim_mut().person.as_mut().unwrap().data[72] = 7;
    fx.lamp_mut().position = [40, 40, 1];
    fx.lamp_mut().data[29] = 1;
    fx.lamp_mut().slots[1].object = SIM as i16;
    fx.sim_mut().data[2] = LAMP as i16;
    fx.sim_mut().data[3] = 0;
    // Give LAMP both SIT (26) and STAND (27) callbacks, with STAND pointing
    // to a missing BHAV (0x1234).
    let callbacks = fx
        .program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .callbacks
        .entry(128)
        .or_default();
    callbacks.resize(
        28,
        ObjectFunction {
            condition: 0,
            action: 0,
        },
    );
    callbacks[26].action = 0x1200;
    callbacks[27].action = 0x1234;
    // Routing slot 0 on LAMP far enough away so seated_beside_candidate is false.
    fx.words(LAMP_FILE)[20] = 300;
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .slots
        .insert(
            300,
            vec![Slot {
                kind: 3,
                offset: [0.0, 0.0, 0.0],
                standing: 5,
                sitting: 0,
                ground: 0,
                flags: 0x01,
                snap_target: -1,
                proximity: [16, 16, 16],
                max_size: 100,
                unknown: 0,
                gradient: 0.25,
                height: 0,
                facing: -2,
                resolution: 16,
            }],
        );
    fx.world.animators.insert(SIM, sims_sim::animator::LOADED);
    fx.add(
        SIM_FILE,
        4096,
        tree(vec![ins(
            45,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 1, 0, 0, 0, 0, 0],
        )]),
    );
    assert_eq!(fx.run_with(SIM, 4096, LAMP as i16, &[], 100), Ok(false));
    assert_eq!(fx.sim().person.as_ref().unwrap().data[37], 12);
    assert_eq!(fx.sim().person.as_ref().unwrap().data[72], 7);
}
