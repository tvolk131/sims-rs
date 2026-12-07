//! Strict round trips of the wave 1 and wave 2 primitives, and relaxed ones of wave 2.

use super::*;

#[test]
fn wave1_all_16_primitives_and_submodes_roundtrip_strict_and_equiv() {
    use sims_antics::encode::encode_bhav;
    use sims_antics::lift::format_bhav_labeled_air;

    let src = r#"
            tree 4096 "Wave1AllPrimitives" (args: 2, locals: 3) {
                action_string(table: 300, index: 1);
                if test_object_type(0x12345678, stack_obj) {
                    if push_interaction(menu: 2, object: 1, priority: 3, flags: 3, icon: 2) {
                        if run_tree_by_name(table: 303, index: 4, mode: 2, global: true) {
                            refresh(target: 1, mode: 2);
                        }
                    }
                }
                relationship(column: 0, dir: 0, flags: 4, value: temp[0]);
                if relationship(column: 1, dir: 2, flags: 3, value: local[0], local: 1) {
                    if go_to_relative(location: -2, facing: 254, options: 2) {
                        set_headline(kind: 7, index: 2, duration: 60, options: 0x0800, stack_obj: true, local: 1);
                        notify_idle();
                    }
                }
                if manage_inventory(op: 3, kind: 1, flags: 0x2040, guid: 0xdeadbeef) {
                    if test_sim_interacting_with(temp[1]) {
                        if test_sim_interacting_with() {
                            if grab() {
                                if drop_onto(0, param[1]) {
                                    drop();
                                }
                            }
                        }
                    }
                }
                change_suit(index: 5, scope: 1);
                change_suit(index: 2, scope: 0, remove: true);
                find_location(mode: 1, flags: 0);
                if find_location(mode: 3, flags: 5, local: 2) {
                    if find_best_object(2, flags: 8, origin: stack_obj) {
                        if route_to(slot: 0, source: 0, flags: 1) {
                            if route_to(slot: 2, source: 2, flags: 0) {
                                if snap(slot: 0, mode: 0, flags: 0) {
                                    if snap(slot: 0, mode: 1, flags: 0) {
                                        if snap(slot: 0, mode: 2, flags: 0) {
                                            if snap(slot: 1, mode: 4, flags: 2) {
                                                play_sound(42, flags: 6);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                return true;
            }
        "#;
    let orig = &compile_antics(src).expect("compile wave1 src").behaviors[&4096];

    // 1. Structured lift under strict padding must emit ZERO raw ops and prove Equivalent.
    let structured = match lift_bhav_structured_with_options(orig, LiftOptions::default()) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    assert!(
        !structured.contains("op 0x"),
        "all Wave 1 primitives & submodes must lift with zero raw ops:\n{structured}"
    );
    for expected in [
        "action_string(table: 300, index: 1);",
        "test_object_type(0x12345678, stack_obj)",
        "push_interaction(menu: 2, object: 1, priority: 3, flags: 3, icon: 2)",
        "run_tree_by_name(table: 303, index: 4, mode: 2, global: true)",
        "refresh(target: 1, mode: 2);",
        "relationship(column: 0, dir: 0, flags: 4, value: temp[0]);",
        "relationship(column: 1, dir: 2, flags: 3, value: local[0], local: 1)",
        "go_to_relative(location: -2, facing: 254, options: 2)",
        "set_headline(kind: 7, index: 2, duration: 60, options: 2048, stack_obj: true, local: 1);",
        "notify_idle();",
        "manage_inventory(op: 3, kind: 1, flags: 8256, guid: 0xdeadbeef)",
        "test_sim_interacting_with(temp[1])",
        "test_sim_interacting_with()",
        "grab()",
        "drop_onto(0, param[1])",
        "drop();",
        "change_suit(index: 5, scope: 1);",
        "change_suit(index: 2, scope: 0, remove: true);",
        "find_location(mode: 1, flags: 0);",
        "find_location(mode: 3, flags: 5, local: 2)",
        "find_best_object(2, flags: 8, origin: stack_obj)",
        "route_to(slot: 0, source: 0, flags: 1)",
        "route_to(slot: 2, source: 2, flags: 0)",
        "snap(slot: 0, mode: 0, flags: 0)",
        "snap(slot: 0, mode: 1, flags: 0)",
        "snap(slot: 0, mode: 2, flags: 0)",
        "snap(slot: 1, mode: 4, flags: 2)",
        "play_sound(42, flags: 6);",
    ] {
        assert!(
            structured.contains(expected),
            "missing `{expected}` in structured lift:\n{structured}"
        );
    }
    let recompiled = &compile_antics(&structured)
        .expect("recompile structured")
        .behaviors[&4096];
    let equiv = check_bhav_equivalent(orig, recompiled, &EquivOptions::default());
    assert!(
        matches!(equiv, EquivResult::Equivalent { .. }),
        "expected Equivalent, got {equiv:?}\nStructured:\n{structured}"
    );

    // 2. Decoded labeled-CFG format must emit ZERO raw ops and round-trip BYTE-EXACTLY.
    let labeled = format_bhav_labeled_air(orig, LiftOptions::default());
    assert!(
        !labeled.contains("op 0x"),
        "decoded labeled CFG should decode all modeled primitives:\n{labeled}"
    );
    let re_labeled = &compile_antics(&labeled)
        .expect("recompile labeled")
        .behaviors[&4096];
    assert_eq!(
        encode_bhav(re_labeled).unwrap(),
        encode_bhav(orig).unwrap(),
        "decoded labeled-CFG must round-trip byte-for-byte"
    );
}

#[test]
fn wave2_all_15_remaining_primitives_roundtrip_strict_relaxed_and_equiv() {
    use sims_antics::encode::encode_bhav;
    use sims_antics::lift::format_bhav_labeled_air;

    let src = r#"
            tree 4096 "Wave2All15Primitives" (args: 2, locals: 3) {
                if find_best_interaction() {
                    if gosub_found_action() {
                        if burn(mode: 1, flags: 1) {
                            if tutorial(0) {
                                tutorial(1);
                            }
                        }
                    }
                }
                get_distance_to(temp[2]);
                get_distance_to(temp[3], from: stack_obj);
                get_direction_to(temp[4]);
                get_direction_to(local[0], from: my.data[11]);
                breakpoint(0);
                breakpoint(my.attr[0]);
                if make_new_character(skin: 0, age: 1, sex: 2, species: 1) {
                    show_string(table: 300, index: 1);
                    look_towards(0);
                    if look_towards(2) {
                        old_relationship(write: true, column: 0, param: 0, dir: 0, flags: 0);
                        if old_relationship(write: false, column: 1, param: 1, dir: 2, flags: 3) {
                            find_worst_motives(target: 0, mode: 1);
                            ui_effect(mode: 0, target: 42, flags: 1);
                            ui_effect(mode: 3);
                            special_effect(duration: 30, kind: 1, size: 2, flags: 0, str_index: 1);
                            special_effect(duration: 1, kind: 0, size: 0, flags: 32, str_index: 0);
                            if reach(mode: 0, moves: true) {
                                reach(mode: 1, moves: true, param: 1);
                            }
                        }
                    }
                }
                return true;
            }
        "#;
    let orig = &compile_antics(src).expect("compile wave2 src").behaviors[&4096];

    // 1. Structured lift under strict padding must emit ZERO raw ops and prove Equivalent.
    let structured = match lift_bhav_structured_with_options(orig, LiftOptions::default()) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    assert!(
        !structured.contains("op 0x"),
        "all Wave 2 primitives must lift with zero raw ops:\n{structured}"
    );
    for expected in [
        "find_best_interaction()",
        "gosub_found_action()",
        "burn(mode: 1, flags: 1)",
        "tutorial(0)",
        "tutorial(1);",
        "get_distance_to(temp[2]);",
        "get_distance_to(temp[3], from: stack_obj);",
        "get_direction_to(temp[4]);",
        "get_direction_to(local[0], from: my.data[11]);",
        "breakpoint(0);",
        "breakpoint(my.attr[0]);",
        "make_new_character(skin: 0, age: 1, sex: 2, species: 1)",
        "show_string(table: 300, index: 1);",
        "look_towards(0);",
        "look_towards(2)",
        "old_relationship(write: true, column: 0, param: 0, dir: 0, flags: 0);",
        "old_relationship(write: false, column: 1, param: 1, dir: 2, flags: 3)",
        "find_worst_motives(target: 0, mode: 1);",
        "ui_effect(mode: 0, target: 42, flags: 1);",
        "ui_effect(mode: 3);",
        "special_effect(duration: 30, kind: 1, size: 2, flags: 0, str_index: 1);",
        "special_effect(duration: 1, kind: 0, size: 0, flags: 32, str_index: 0);",
        "reach(mode: 0, moves: true)",
        "reach(mode: 1, moves: true, param: 1);",
    ] {
        assert!(
            structured.contains(expected),
            "missing `{expected}` in Wave 2 structured lift:\n{structured}"
        );
    }
    let recompiled = &compile_antics(&structured)
        .expect("recompile Wave 2 structured")
        .behaviors[&4096];
    let equiv = check_bhav_equivalent(orig, recompiled, &EquivOptions::default());
    assert!(
        matches!(equiv, EquivResult::Equivalent { .. }),
        "expected Equivalent, got {equiv:?}\nStructured:\n{structured}"
    );

    // 2. Decoded labeled-CFG must emit ZERO raw ops and round-trip BYTE-EXACTLY.
    let labeled = format_bhav_labeled_air(orig, LiftOptions::default());
    assert!(
        !labeled.contains("op 0x"),
        "decoded labeled CFG should decode all 15 Wave 2 primitives:\n{labeled}"
    );
    let re_labeled = &compile_antics(&labeled)
        .expect("recompile Wave 2 labeled")
        .behaviors[&4096];
    assert_eq!(
        encode_bhav(re_labeled).unwrap(),
        encode_bhav(orig).unwrap(),
        "decoded labeled-CFG must round-trip byte-for-byte"
    );

    // 3. Dirty padding on Wave 2 primitives: strict preserves via inline raw op,
    //    relaxed strips verified-ignored bytes and still proves Equivalent!
    let dirty = BhavChunk {
        id: 4096,
        label: "DirtyWave2".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 1,
        locals: 0,
        revision: 0,
        instructions: vec![
            Instruction {
                // Burn with mode=2 (treated as 0) and dirty byte 7=0xAA
                opcode: 9,
                on_true: 1,
                on_false: 0xFF,
                operands: [2, 0xFE, 0, 0, 0, 0, 0, 0xAA],
            },
            Instruction {
                // GetDistanceTo temp[0] with flags=0 and dirty bytes 3..8
                opcode: 11,
                on_true: 2,
                on_false: 0xFD,
                operands: [0, 0, 0, 0x11, 0x22, 0x33, 0x44, 0x55],
            },
            Instruction {
                // FindWorstMotives with dirty bytes 0..4
                opcode: 33,
                on_true: 3,
                on_false: 0xFD,
                operands: [0xDE, 0xAD, 0xBE, 0xEF, 0, 0, 1, 0],
            },
            Instruction {
                // Reach mode 0, moves=5 (nonzero), dirty slot_param & tail
                opcode: 47,
                on_true: 0xFE,
                on_false: 0xFF,
                operands: [0, 0, 5, 0, 0x77, 0x88, 0x99, 0xAA],
            },
        ],
        trailing: Vec::new(),
    };
    let strict_dirty = match lift_bhav_structured_with_options(&dirty, LiftOptions::default()) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    // Strict lifting spells every dirty byte with a `pad` clause, byte for byte.
    assert!(!strict_dirty.contains("op 0x"), "{strict_dirty}");
    assert_eq!(strict_dirty.matches(" pad").count(), 4, "{strict_dirty}");
    let labeled_dirty = sims_antics::lift::format_bhav_labeled_air(&dirty, LiftOptions::default());
    assert!(!labeled_dirty.contains("op 0x"), "{labeled_dirty}");
    let re_labeled_dirty = &compile_antics(&labeled_dirty).unwrap().behaviors[&4096];
    assert_eq!(
        sims_antics::encode::encode_bhav(re_labeled_dirty).unwrap(),
        sims_antics::encode::encode_bhav(&dirty).unwrap(),
        "{labeled_dirty}"
    );

    let relaxed = LiftOptions {
        strict_padding: false,
        annotate_comments: false,
    };
    let relaxed_dirty = match lift_bhav_structured_with_options(&dirty, relaxed) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    assert!(
        !relaxed_dirty.contains("op 0x"),
        "relaxed Wave 2 dirty padding must decode cleanly:\n{relaxed_dirty}"
    );
    assert!(
        relaxed_dirty.contains("burn(mode: 0, flags: 0)"),
        "{relaxed_dirty}"
    );
    assert!(
        relaxed_dirty.contains("get_distance_to(temp[0]);"),
        "{relaxed_dirty}"
    );
    assert!(
        relaxed_dirty.contains("find_worst_motives(target: 0, mode: 1);"),
        "{relaxed_dirty}"
    );
    assert!(
        relaxed_dirty.contains("reach(mode: 0, moves: true)"),
        "{relaxed_dirty}"
    );
    let re_dirty = &compile_antics(&relaxed_dirty).unwrap().behaviors[&4096];
    let eq_dirty = check_bhav_equivalent(&dirty, re_dirty, &EquivOptions::default());
    assert!(
        matches!(eq_dirty, EquivResult::Equivalent { .. }),
        "expected Equivalent for relaxed dirty Wave 2, got {eq_dirty:?}\n{relaxed_dirty}"
    );
}
