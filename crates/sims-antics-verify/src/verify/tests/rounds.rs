//! Soundness regressions from the first two review rounds.

use super::*;

#[test]
fn sol_round1_verifier_soundness_regressions() {
    // 1. Opcode 38 (unimplemented in sims-vm), reachable TARGET_ERROR, invalid scope 255,
    //    and dynamic divisor `/` must all be rejected by the safety prover.
    let manifest = r#"
            [object]
            name = "TrapTester"
            guid = 0x7F00_9992
            init = "Init"
            main = "Main"
            scripts = ["behavior.antics"]
        "#;
    let trap_script = r#"
            tree 4096 "Init" { return true; }
            tree 4097 "Main" (args: 1) {
                op 0x0026 (0, 0, 0, 0, 0, 0, 0, 0) -> true: 1, false: error;
                op 0x0002 (0, 0, 0, 0, 0, 7, 0, 9) -> true: 2, false: true;
                op 0x0002 (0, 0, 0, 0, 0, 2, 255, 7) -> true: true, false: false;
            }
        "#;
    let compiled =
        compile_object_from_sources(manifest, &[("behavior.antics", trap_script)]).unwrap();
    let report = verify_object_safety(&compiled).unwrap();
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::InvalidOpcode),
        "opcode 38 must be rejected: {:?}",
        report.violations
    );
    let trap_count = report
        .violations
        .iter()
        .filter(|v| v.category == SafetyCategory::PotentialTrap)
        .count();
    assert!(
        trap_count >= 3,
        "expected >=3 PotentialTrap violations (TARGET_ERROR, dynamic div, scope 255), got {trap_count}: {:?}",
        report.violations
    );

    // 2. Unknown-value write to a guarded lock attribute followed by priority==0 cancel exit
    //    must be caught as LockLeak!
    let unknown_lock_manifest = r#"
            [object]
            name = "UnknownLockObj"
            guid = 0x7F00_9993
            init = "Init"
            main = "Main"
            scripts = ["behavior.antics"]

            [[interaction]]
            name = "Use"
            action = "Use"
            guard = "CanUse"
        "#;
    let unknown_lock_script = r#"
            tree 4096 "Init" { my.attr[0] := 0; return true; }
            tree 4097 "Main" { return true; }
            tree 4098 "CanUse" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            interaction 4099 "Use" (args: 1) {
                stack.attr[0] := param[0];
                if my.person.priority == 0 {
                    return false;
                }
                stack.attr[0] := 0;
                return true;
            }
        "#;
    let ul_obj = compile_object_from_sources(
        unknown_lock_manifest,
        &[("behavior.antics", unknown_lock_script)],
    )
    .unwrap();
    let ul_report = verify_object_safety(&ul_obj).unwrap();
    assert!(
        ul_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "unknown write to lock attr + cancel exit must trigger LockLeak: {:?}",
        ul_report.violations
    );

    // 3. `0 == 0` before a Global 34 RHS read must NOT be silently erased (scratch ptr init!).
    let g34_a = &compile_antics(
        r#"
            tree 4096 "WithInit" {
                op 0x0002 (0, 0, 0, 0, 0, 2, 7, 7) -> true: 1, false: 1;
                op 0x0002 (0, 0, 34, 0, 0, 5, 8, 6) -> true: true, false: true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let g34_b = &compile_antics(
        r#"
            tree 4096 "WithoutInit" {
                op 0x0002 (0, 0, 34, 0, 0, 5, 8, 6) -> true: true, false: true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(g34_a, g34_b, &EquivOptions::default()),
            EquivResult::Counterexample { .. }
        ),
        "0==0 before Global 34 read must not be folded away"
    );

    // 4. Scope 22 (`stack.attr[param[0]]`) write must NOT be silently erased as frame-private!
    let s22_a = &compile_antics(
        r#"
            tree 4096 "Scope22Write" (args: 1) {
                op 0x0002 (0, 0, 1, 0, 0, 5, 22, 7) -> true: true, false: true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let s22_b = &compile_antics(
        r#"
            tree 4096 "EmptyReturn" (args: 1) {
                return true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(s22_a, s22_b, &EquivOptions::default()),
            EquivResult::Counterexample { .. }
        ),
        "scope 22 write must not be erased as frame-private"
    );

    // 5. Animate `on_true` branch must NOT fabricate equality for pre-existing local values!
    let anim_a = &compile_antics(
        r#"
            tree 4096 "AnimA" (locals: 1) {
                op 0x0002 (0, 0, 1, 0, 0, 5, 25, 7) -> true: 1, false: 1;
                op 0x002c (0, 0, 0, 0, 0, 32, 0, 0) -> true: 2, false: false;
                op 0x0002 (0, 0, 0, 0, 0, 5, 8, 25) -> true: true, false: true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let anim_b = &compile_antics(
        r#"
            tree 4096 "AnimB" (locals: 1) {
                op 0x0002 (0, 0, 2, 0, 0, 5, 25, 7) -> true: 1, false: 1;
                op 0x002c (0, 0, 0, 0, 0, 32, 0, 0) -> true: 2, false: false;
                op 0x0002 (0, 0, 0, 0, 0, 5, 8, 25) -> true: true, false: true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(anim_a, anim_b, &EquivOptions::default()),
            EquivResult::Counterexample { .. }
        ),
        "Animate on_true does not overwrite local[0]; divergent values must be caught"
    );

    // 6. Kind-4 indexed tree entry mismatch must be caught!
    let k4_a = &compile_antics(
        r#"
            tree 4096 "Kind4A" (kind: 4) {
                op 0x0002 (0, 0, 1, 0, 0, 5, 8, 7) -> true: true, false: true;
                op 0x0002 (0, 0, 2, 0, 0, 5, 8, 7) -> true: true, false: true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let k4_b = &compile_antics(
        r#"
            tree 4096 "Kind4B" (kind: 4) {
                op 0x0002 (0, 0, 1, 0, 0, 5, 8, 7) -> true: true, false: true;
                op 0x0002 (0, 0, 9, 0, 0, 5, 8, 7) -> true: true, false: true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(k4_a, k4_b, &EquivOptions::default()),
            EquivResult::Counterexample { .. }
        ),
        "kind-4 indexed entry divergence at node 1 must be caught"
    );
}

#[test]
fn sol_round2_verifier_soundness_regressions() {
    // 1. Scope 2, write to read-only global[0], and unsupported Generic Sims Call routine 99
    //    must all be flagged by the no-trap checker.
    let trap_manifest = r#"
            [object]
            name = "Round2TrapObj"
            guid = 0x7F00_9994
            init = "Init"
            main = "Main"
            scripts = ["behavior.antics"]
        "#;
    let trap_script = r#"
            tree 4096 "Init" { return true; }
            tree 4097 "Main" {
                op 0x0002 (0, 0, 0, 0, 0, 2, 2, 7) -> true: 1, false: 1;
                op 0x0002 (0, 0, 1, 0, 0, 5, 6, 7) -> true: 2, false: 2;
                op 0x0001 (99, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: false;
            }
        "#;
    let trap_obj =
        compile_object_from_sources(trap_manifest, &[("behavior.antics", trap_script)]).unwrap();
    let trap_report = verify_object_safety(&trap_obj).unwrap();
    let trap_violations: Vec<_> = trap_report
        .violations
        .iter()
        .filter(|v| v.category == SafetyCategory::PotentialTrap)
        .collect();
    assert!(
        trap_violations.len() >= 3,
        "expected >=3 PotentialTrap violations (scope 2, write global[0], generic call 99), got {:?}",
        trap_report.violations
    );

    // 2. Animate on_false event overwriting a cleanup-controlling local must be caught as LockLeak.
    let anim_lock_manifest = r#"
            [object]
            name = "AnimLeakObj"
            guid = 0x7F00_9995
            init = "Init"
            main = "Main"
            scripts = ["behavior.antics"]

            [[interaction]]
            name = "Use"
            action = "Use"
            guard = "CanUse"
        "#;
    let anim_lock_script = r#"
            tree 4096 "Init" { my.attr[0] := 0; return true; }
            tree 4097 "Main" { return true; }
            tree 4098 "CanUse" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            interaction 4099 "Use" (locals: 1) {
                op 0x0002 (0, 0, 1, 0, 0, 5, 1, 7) -> true: 1, false: 1;
                op 0x0002 (0, 0, 0, 0, 0, 5, 25, 7) -> true: 2, false: 2;
                op 0x002c (0, 0, 0, 0, 0, 32, 0, 0) -> true: 3, false: 3;
                op 0x0002 (0, 0, 0, 0, 0, 2, 25, 7) -> true: 4, false: false;
                op 0x0002 (0, 0, 0, 0, 0, 5, 1, 7) -> true: true, false: true;
            }
        "#;
    let anim_obj =
        compile_object_from_sources(anim_lock_manifest, &[("behavior.antics", anim_lock_script)])
            .unwrap();
    let anim_report = verify_object_safety(&anim_obj).unwrap();
    assert!(
        anim_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "Animate on_false mutating cleanup-controlling local[0] must trigger LockLeak: {:?}",
        anim_report.violations
    );

    // 3. Run Tree By Name (opcode 28) disables closed-caller param inference so helper div is rejected.
    let named_manifest = r#"
            [object]
            name = "NamedDivObj"
            guid = 0x7F00_9996
            init = "Init"
            main = "Main"
            scripts = ["behavior.antics"]
        "#;
    let named_script = r#"
            tree 4096 "Init" { return true; }
            tree 4097 "Main" {
                op 0x1002 (1, 0, 0, 0, 0, 0, 0, 0) -> true: 1, false: 1;
                op 0x001c (0, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: false;
            }
            tree 4098 "Helper" (args: 1) {
                op 0x0002 (0, 0, 0, 0, 0, 7, 8, 9) -> true: true, false: false;
            }
        "#;
    let named_obj =
        compile_object_from_sources(named_manifest, &[("behavior.antics", named_script)]).unwrap();
    let named_report = verify_object_safety(&named_obj).unwrap();
    assert!(
        named_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::PotentialTrap && v.tree_id == Some(4098)),
        "RunTreeByName must disable closed-caller divisor inference on Helper #4098: {:?}",
        named_report.violations
    );

    // 4. `0 == 0` before UI Effect (opcode 34) must NOT be silently folded away!
    let ui_a = &compile_antics(
        r#"
            tree 4096 "WithUiInit" {
                op 0x0002 (0, 0, 0, 0, 0, 2, 7, 7) -> true: 1, false: 1;
                op 0x0022 (0, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let ui_b = &compile_antics(
        r#"
            tree 4096 "WithoutUiInit" {
                op 0x0022 (0, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(ui_a, ui_b, &EquivOptions::default()),
            EquivResult::Counterexample { .. }
        ),
        "0 == 0 before UI Effect (opcode 34) must not be silently folded"
    );

    // 5. Scope-22 indirect predicate must NOT be falsely pruned after param[0] mutates.
    let s22_pred_a = &compile_antics(
        r#"
            tree 4096 "S22PredA" (args: 1) {
                op 0x0002 (0, 0, 0, 0, 0, 2, 22, 7) -> true: 1, false: false;
                op 0x0002 (0, 0, 1, 0, 0, 5, 9, 7) -> true: 2, false: 2;
                op 0x0002 (0, 0, 0, 0, 0, 2, 22, 7) -> true: true, false: false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let s22_pred_b = &compile_antics(
        r#"
            tree 4096 "S22PredB" (args: 1) {
                op 0x0002 (0, 0, 0, 0, 0, 2, 22, 7) -> true: 1, false: false;
                op 0x0002 (0, 0, 1, 0, 0, 5, 9, 7) -> true: true, false: true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(s22_pred_a, s22_pred_b, &EquivOptions::default()),
            EquivResult::Counterexample { .. }
        ),
        "scope-22 predicate after param[0] write must not be cached as redundant"
    );

    // 6. Unknown-arity inline call with divergent pc+2 suffix must return Inconclusive.
    let wide_a = &compile_antics(
        r#"
            tree 4096 "WideA" {
                op 0x0100 (1, 0, 2, 0, 3, 0, 4, 0) -> true: true, false: false;
                op 0x0002 (0, 0, 0, 0, 0, 2, 7, 7) -> true: true, false: false;
                op 0x0002 (1, 0, 0, 0, 0, 2, 7, 7) -> true: true, false: false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let wide_b = &compile_antics(
        r#"
            tree 4096 "WideB" {
                op 0x0100 (1, 0, 2, 0, 3, 0, 4, 0) -> true: true, false: false;
                op 0x0002 (0, 0, 0, 0, 0, 2, 7, 7) -> true: true, false: false;
                op 0x0002 (9, 0, 0, 0, 0, 2, 7, 7) -> true: true, false: false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(wide_a, wide_b, &EquivOptions::default()),
            EquivResult::Inconclusive { .. }
        ),
        "unknown-arity inline call with divergent pc+2 suffix must return Inconclusive"
    );
}
