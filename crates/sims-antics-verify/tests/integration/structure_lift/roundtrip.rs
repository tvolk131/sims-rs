//! Round trips of branches, loops and inline raw ops.

use super::*;

#[test]
fn structured_lifter_roundtrips_if_else_and_while_loops() {
    let src = r#"
            tree 4096 "SampleLoop" {
                stack.attr[0] := 1;
                play_sound(1, stack_obj);
                let i = 0;
                while i < 4 {
                    if my.person[33] == 0 {
                        break;
                    }
                    my.motive[5] += 15;
                    i += 1;
                }
                stack.attr[0] := 0;
                return true;
            }
        "#;
    let orig = &compile_antics(src).unwrap().behaviors[&4096];
    let lifted_src = match lift_bhav_structured(orig) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    assert!(
        !lifted_src.contains("op 0x"),
        "structured lifter must emit zero raw op instructions:\n{lifted_src}"
    );
    assert!(
        lifted_src.contains("while ") && lifted_src.contains("if "),
        "expected structured while + if in:\n{lifted_src}"
    );
    let recompiled = &compile_antics(&lifted_src).unwrap().behaviors[&4096];
    let equiv = check_bhav_equivalent(orig, recompiled, &EquivOptions::default());
    assert!(
        matches!(equiv, EquivResult::Equivalent { .. }),
        "expected Equivalent, got {equiv:?}\nLifted:\n{lifted_src}"
    );
}

#[test]
fn inline_raw_op_works_as_statement_and_if_while_condition() {
    let src = r#"
            tree 4096 "InlineRawOps" {
                op 0x0042 (0x01 0x02 0x03 0x04 0x05 0x06 0x07 0x08);
                while !op 0x0043 (0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80) {
                    if op 0x0044 (0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00, 0x11) {
                        my.attr[0] += 1;
                    } else {
                        break;
                    }
                }
                return true;
            }
        "#;
    let orig = &compile_antics(src)
        .expect("compile inline raw op")
        .behaviors[&4096];
    let lifted = match lift_bhav_structured(orig) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    assert!(lifted.contains("op 0x0042"), "{lifted}");
    assert!(lifted.contains("while !op 0x0043"), "{lifted}");
    assert!(
        lifted.contains("if op 0x0044") || lifted.contains("if !op 0x0044"),
        "{lifted}"
    );
    let recompiled = &compile_antics(&lifted)
        .expect("recompile inline raw op")
        .behaviors[&4096];
    let equiv = check_bhav_equivalent(orig, recompiled, &EquivOptions::default());
    assert!(
        matches!(equiv, EquivResult::Equivalent { .. }),
        "expected Equivalent, got {equiv:?}\nLifted:\n{lifted}"
    );
}

#[test]
fn loop_structuring_handles_while_true_break_continue_infinite_main_and_global34() {
    // 1. Statement-headed natural loop with both `continue` and `break` + post-loop tail.
    //    Must lower with ZERO extra nodes (exact node count parity) and lift cleanly to `while true`.
    let stmt_loop_src = r#"
            tree 4096 "StmtLoop" (args: 1, locals: 0) {
                while true {
                    sleep(param[0]);
                    if my.attr[0] == 1 {
                        continue;
                    }
                    if my.attr[0] == 2 {
                        break;
                    }
                    my.attr[1] += 1;
                }
                my.attr[2] := 9;
                return true;
            }
        "#;
    let orig = &compile_antics(stmt_loop_src).unwrap().behaviors[&4096];
    assert_eq!(
        orig.instructions.len(),
        5,
        "while true must emit zero dummy header nodes (expected 5 instructions)"
    );
    let lifted = match lift_bhav_structured(orig) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    assert!(lifted.contains("while true {"), "{lifted}");
    assert!(lifted.contains("continue;"), "{lifted}");
    assert!(lifted.contains("break;"), "{lifted}");
    let recompiled = &compile_antics(&lifted).unwrap().behaviors[&4096];
    assert_eq!(recompiled.instructions.len(), orig.instructions.len());
    assert!(matches!(
        check_bhav_equivalent(orig, recompiled, &EquivOptions::default()),
        EquivResult::Equivalent { .. }
    ));

    // 2. Infinite `Main` loop with multiple sequential `if`/`else` diamonds (no `return`).
    let main_loop_src = r#"
            tree 4097 "InfiniteMain" (args: 1, locals: 0) {
                while true {
                    if my.attr[0] == 0 {
                        my.attr[1] := 1;
                    } else {
                        my.attr[1] := 2;
                    }
                    if my.attr[2] == 0 {
                        my.attr[3] := 1;
                    } else {
                        my.attr[3] := 2;
                    }
                    sleep(param[0]);
                }
            }
        "#;
    let main_orig = &compile_antics(main_loop_src).unwrap().behaviors[&4097];
    let main_lifted = match lift_bhav_structured(main_orig) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted for infinite Main loop, got {other:?}"),
    };
    assert!(main_lifted.contains("while true {"), "{main_lifted}");
    // Loop-DAG post-dominators must prevent duplicating `sleep(param[0])`!
    assert_eq!(
        main_lifted.matches("sleep(param[0]);").count(),
        1,
        "infinite Main loop diamonds must merge cleanly without duplicating tail:\n{main_lifted}"
    );
    let main_re = &compile_antics(&main_lifted).unwrap().behaviors[&4097];
    assert!(matches!(
        check_bhav_equivalent(main_orig, main_re, &EquivOptions::default()),
        EquivResult::Equivalent { .. }
    ));

    // 3. Global 34 preservation across `while true`: zero dummy `0 == 0` node means
    //    even a loop touching `ui_effect` / `global[34]` stays 100% Equivalent!
    let g34_src = r#"
            tree 4098 "Global34Loop" (args: 0, locals: 0) {
                while true {
                    ui_effect(mode: 0, target: global[34], flags: 1);
                    if my.attr[0] == 1 {
                        break;
                    }
                }
                return true;
            }
        "#;
    let g34_orig = &compile_antics(g34_src).unwrap().behaviors[&4098];
    let g34_lifted = match lift_bhav_structured(g34_orig) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    let g34_re = &compile_antics(&g34_lifted).unwrap().behaviors[&4098];
    assert!(matches!(
        check_bhav_equivalent(g34_orig, g34_re, &EquivOptions::default()),
        EquivResult::Equivalent { .. }
    ));
}
