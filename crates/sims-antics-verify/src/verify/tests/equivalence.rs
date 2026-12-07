//! Equivalent and differing tree pairs, and a lock leak on an early cancel return.

use super::*;

#[test]
fn equiv_passes_on_reordered_dead_stripped_and_padding_cleaned_bhavs() {
    let orig = BhavChunk {
        id: 4096,
        label: "Orig".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 1,
        revision: 0,
        instructions: vec![
            // Node 0: if stack.attr[0] != 0 -> node 2 (false), else node 1 (true)
            // With dirty padding byte 4 = 0xAA!
            Instruction {
                opcode: 2,
                on_true: 2,
                on_false: 1,
                operands: [0, 0, 0, 0, 0xAA, 16, 1, 7],
            },
            // Node 1: stack.attr[0] := 1 -> node 3 (dead on_false = 0xFD, dirty pad = 0x55)
            Instruction {
                opcode: 2,
                on_true: 3,
                on_false: TARGET_ERROR,
                operands: [0, 0, 1, 0, 0x55, 5, 1, 7],
            },
            // Node 2: return false via no-op `0 == 0`
            Instruction {
                opcode: 2,
                on_true: TARGET_FALSE,
                on_false: TARGET_FALSE,
                operands: [0, 0, 0, 0, 0, 2, 7, 7],
            },
            // Node 3: play_sound(1, stack_obj) with dirty trailing bytes -> return true
            Instruction {
                opcode: 23,
                on_true: TARGET_TRUE,
                on_false: TARGET_FALSE,
                operands: [1, 0, 0x99, 0x88, 2, 0x77, 0x66, 0x55],
            },
            // Node 4: dead unreachable node!
            Instruction {
                opcode: 23,
                on_true: TARGET_FALSE,
                on_false: TARGET_FALSE,
                operands: [99, 0, 0, 0, 0, 0, 0, 0],
            },
        ],
        trailing: Vec::new(),
    };

    // Recompile equivalent high-level `.antics` with flipped condition (`== 0`),
    // reordered blocks, zero padding bytes, and zero dead nodes.
    let src = r#"
            tree 4096 "Clean" {
                if stack.attr[0] == 0 {
                    stack.attr[0] := 1;
                    play_sound(1, stack_obj);
                    return true;
                } else {
                    return false;
                }
            }
        "#;
    let compiled = compile_antics(src).unwrap();
    let clean = &compiled.behaviors[&4096];

    let res = check_bhav_equivalent(&orig, clean, &EquivOptions::default());
    assert!(
        matches!(res, EquivResult::Equivalent { .. }),
        "expected Equivalent, got {res:?}"
    );
}

#[test]
fn equiv_detects_off_by_one_swapped_branch_missing_cleanup_and_dropped_sound() {
    let base_src = r#"
            tree 4096 "Base" {
                stack.attr[0] := 1;
                play_sound(1, stack_obj);
                if my.motive.energy < 80 {
                    my.motive.energy += 20;
                    stack.attr[0] := 0;
                    return true;
                } else {
                    stack.attr[0] := 0;
                    return false;
                }
            }
        "#;
    let base = &compile_antics(base_src).unwrap().behaviors[&4096];

    // 1. Off-by-one comparison (`<= 80` vs `< 80`)
    let off_by_one = &compile_antics(&base_src.replace("< 80", "<= 80"))
        .unwrap()
        .behaviors[&4096];
    assert!(matches!(
        check_bhav_equivalent(base, off_by_one, &EquivOptions::default()),
        EquivResult::Counterexample { .. }
    ));

    // 2. Swapped return branch
    let swapped = &compile_antics(
        r#"
            tree 4096 "Swapped" {
                stack.attr[0] := 1;
                play_sound(1, stack_obj);
                if my.motive.energy < 80 {
                    my.motive.energy += 20;
                    stack.attr[0] := 0;
                    return false;
                } else {
                    stack.attr[0] := 0;
                    return true;
                }
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(matches!(
        check_bhav_equivalent(base, swapped, &EquivOptions::default()),
        EquivResult::Counterexample { .. }
    ));

    // 3. Missing cleanup write (`stack.attr[0] := 0` omitted on else branch)
    let missing_cleanup = &compile_antics(
        r#"
            tree 4096 "MissingCleanup" {
                stack.attr[0] := 1;
                play_sound(1, stack_obj);
                if my.motive.energy < 80 {
                    my.motive.energy += 20;
                    stack.attr[0] := 0;
                    return true;
                } else {
                    return false;
                }
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(matches!(
        check_bhav_equivalent(base, missing_cleanup, &EquivOptions::default()),
        EquivResult::Counterexample { .. }
    ));

    // 4. Dropped sound event
    let dropped_sound = &compile_antics(&base_src.replace("play_sound(1, stack_obj);", ""))
        .unwrap()
        .behaviors[&4096];
    assert!(matches!(
        check_bhav_equivalent(base, dropped_sound, &EquivOptions::default()),
        EquivResult::Counterexample { .. }
    ));

    // 5. Divergent frame-private local passed into AlterBudget
    let budget_a = &compile_antics(
        r#"
            tree 4096 "BudgetA" {
                let cost = 10;
                if alter_budget(cost, category: 0) { return true; }
                return false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let budget_b = &compile_antics(
        r#"
            tree 4096 "BudgetB" {
                let cost = 99;
                if alter_budget(cost, category: 0) { return true; }
                return false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(matches!(
        check_bhav_equivalent(budget_a, budget_b, &EquivOptions::default()),
        EquivResult::Counterexample { .. }
    ));
}

#[test]
fn safety_prover_catches_lock_leak_on_early_cancel_return() {
    let manifest = r#"
            [object]
            name = "Buggy Chair"
            guid = 0x7F00_9991
            init = "Init"
            main = "Main"
            scripts = ["behavior.antics"]

            [[interaction]]
            name = "Sit"
            action = "Sit"
            guard = "CanSit"
        "#;
    let buggy_script = r#"
            tree 4096 "Init" { my.attr[0] := 0; return true; }
            tree 4097 "Main" { return true; }
            tree 4098 "CanSit" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            interaction 4099 "Sit" {
                stack.attr[0] := 1;
                if my.person.priority == 0 {
                    // BUG: forgot to clear stack.attr[0] before returning!
                    return false;
                }
                stack.attr[0] := 0;
                return true;
            }
        "#;
    let compiled =
        compile_object_from_sources(manifest, &[("behavior.antics", buggy_script)]).unwrap();
    let report = verify_object_safety(&compiled).unwrap();
    assert!(!report.is_ok(), "expected lock leak violation");
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "expected LockLeak in {:?}",
        report.violations
    );
}
