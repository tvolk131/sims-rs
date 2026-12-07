//! The second wave's primitive models, and soundness regressions from its review rounds.

use super::*;

#[test]
fn wave2_primitives_verifier_static_lock_and_equiv_models() {
    use sims_antics::compile::{compile_antics, compile_object_from_sources};

    let base_manifest = r#"
[object]
name = "Wave2VerifierProbe"
guid = 0x50110003
init = "Init"
main = "Init"
scripts = ["behavior.antics"]

[[interaction]]
name = "Probe"
action = "Action"
guard = "Guard"
"#;

    // 1. GetDirectionTo writing into `stack.attr[0]` must be tracked as acquiring the lock!
    let gdt_lock_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                get_direction_to(stack.attr[0]);
                return true;
            }
        "#;
    let gdt_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", gdt_lock_script)])
            .unwrap();
    let gdt_rep = verify_object_safety(&gdt_obj).unwrap();
    assert!(
        gdt_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "GetDirectionTo writing stack.attr[0] must be caught as LockLeak: {:?}",
        gdt_rep.violations
    );

    // 2. Static trap checks on Tutorial (mode > 1), FindWorstMotives (target 2 / mode > 2),
    //    LookTowards (mode > 3), and OldRelationship (dir > 3).
    let traps_script = r#"
            tree 4096 "Init" (args: 1) {
                tutorial(2);
                find_worst_motives(target: 2, mode: 3);
                look_towards(9);
                old_relationship(write: true, column: 0, param: 0, dir: 5, flags: 0);
                return true;
            }
            tree 4098 "Guard" { return true; }
            tree 4097 "Action" { return true; }
        "#;
    let traps_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", traps_script)]).unwrap();
    let traps_rep = verify_object_safety(&traps_obj).unwrap();
    let trap_msgs: Vec<&str> = traps_rep
        .violations
        .iter()
        .filter(|v| v.category == SafetyCategory::PotentialTrap)
        .map(|v| v.message.as_str())
        .collect();
    assert!(
        trap_msgs.iter().any(|m| m.contains("Tutorial"))
            && trap_msgs.iter().any(|m| m.contains("FindWorstMotives"))
            && trap_msgs.iter().any(|m| m.contains("LookTowards"))
            && trap_msgs.iter().any(|m| m.contains("OldRelationship")),
        "expected static PotentialTrap diagnostics for Wave 2 primitives, got: {trap_msgs:?}"
    );

    // 3. GetDirectionTo with Global 34 `from` redirects destination -> Equiv returns Inconclusive.
    let gdt_g34_a = &compile_antics(
        r#"tree 4096 "A" { get_direction_to(temp[0], from: global[34]); return true; }"#,
    )
    .unwrap()
    .behaviors[&4096];
    let gdt_g34_b = &compile_antics(
        r#"tree 4096 "B" { get_direction_to(temp[0], from: global[34]); return true; }"#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(gdt_g34_a, gdt_g34_b, &EquivOptions::default()),
            EquivResult::Inconclusive { .. }
        ),
        "GetDirectionTo with Global 34 from operand must return Inconclusive"
    );

    // 4. OldRelationship read (write: false) mutates param[0] on `true`; subsequent read must
    //    not reuse stale constant `param[0] == 7`.
    let or_a = &compile_antics(
        r#"
            tree 4096 "A" (args: 1) {
                param[0] := 7;
                old_relationship(write: false, column: 0, param: 0, dir: 0, flags: 0);
                if param[0] == 7 { return true; }
                return false;
            }
            "#,
    )
    .unwrap()
    .behaviors[&4096];
    let or_b = &compile_antics(
        r#"
            tree 4096 "B" (args: 1) {
                param[0] := 7;
                old_relationship(write: false, column: 0, param: 0, dir: 0, flags: 0);
                return true;
            }
            "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(or_a, or_b, &EquivOptions::default()),
            EquivResult::Counterexample { .. }
        ),
        "OldRelationship read mutates param[0], so folding param[0] == 7 to true must be rejected"
    );
}

#[test]
fn sol_wave2_r1_soundness_regressions() {
    use sims_antics::compile::{compile_antics, compile_object_from_sources};

    let base_manifest = r#"
[object]
name = "SolWave2R1Probe"
guid = 0x50110004
init = "Init"
main = "Init"
scripts = ["behavior.antics"]

[[interaction]]
name = "Probe"
action = "Action"
guard = "Guard"
"#;

    // P1-2: Reach (47), GosubFoundAction (30), and FindBestInteraction (3) must return
    // InconclusiveProof even when a tracked lock was acquired and released before them!
    for (label, call_stmt) in [
        ("Reach", "reach(mode: 0, moves: true);"),
        ("GosubFoundAction", "gosub_found_action();"),
        ("FindBestInteraction", "find_best_interaction();"),
    ] {
        let script = format!(
            r#"
                tree 4096 "Init" {{ return true; }}
                tree 4098 "Guard" {{
                    if stack.attr[0] != 0 {{ return false; }}
                    return true;
                }}
                tree 4097 "Action" {{
                    stack.attr[0] := 1;
                    stack.attr[0] := 0;
                    {call_stmt}
                    return true;
                }}
                "#
        );
        let obj =
            compile_object_from_sources(base_manifest, &[("behavior.antics", &script)]).unwrap();
        let rep = verify_object_safety(&obj).unwrap();
        assert!(
            rep.violations
                .iter()
                .any(|v| v.category == SafetyCategory::InconclusiveProof),
            "{label} after balanced lock acquire/release must return InconclusiveProof: {:?}",
            rep.violations
        );
    }

    // P1-3a: GetDirectionTo writing scope(11, 0) (`temp[temp[0]]`) must invalidate temp[1]!
    let scope11_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                temp[0] := 1;
                temp[1] := 0;
                get_direction_to(scope(11, 0));
                if temp[1] == 0 {
                    stack.attr[0] := 0;
                }
                return true;
            }
        "#;
    let scope11_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", scope11_script)]).unwrap();
    let scope11_rep = verify_object_safety(&scope11_obj).unwrap();
    assert!(
        scope11_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "GetDirectionTo writing scope(11, 0) must invalidate temp[1] and catch LockLeak: {:?}",
        scope11_rep.violations
    );

    // P1-3b: GetDirectionTo writing scope(22, 0) with param[0] = -1 traps before lock release!
    let scope22_trap_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" (args: 1) {
                stack.attr[0] := 1;
                param[0] := -1;
                get_direction_to(scope(22, 0));
                stack.attr[0] := 0;
                return true;
            }
        "#;
    let scope22_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", scope22_trap_script)])
            .unwrap();
    let scope22_rep = verify_object_safety(&scope22_obj).unwrap();
    assert!(
        scope22_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "GetDirectionTo writing scope(22, 0) with param[0] = -1 must trap and catch LockLeak: {:?}",
        scope22_rep.violations
    );

    // P1-4: Equivalence must NOT erase `0 == 0` scratch-pointer init before `Reach`!
    let reach_with_init = &compile_antics(
        r#"
            tree 4096 "A" {
                if 0 == 0 {
                    reach(mode: 0, moves: true);
                }
                return true;
            }
            "#,
    )
    .unwrap()
    .behaviors[&4096];
    let reach_without_init = &compile_antics(
        r#"
            tree 4096 "B" {
                reach(mode: 0, moves: true);
                return true;
            }
            "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        !matches!(
            check_bhav_equivalent(
                reach_with_init,
                reach_without_init,
                &EquivOptions::default()
            ),
            EquivResult::Equivalent { .. }
        ),
        "Equivalence must not erase `0 == 0` scratch-pointer init before Reach"
    );

    // P2-1: Breakpoint static trap checks (`breakpoint()` and nonzero local trap; `0` passes).
    let bp_trap_script = r#"
            tree 4096 "Init" (locals: 1) {
                breakpoint();
                local[0] := 1;
                breakpoint(local[0]);
                return true;
            }
            tree 4098 "Guard" { return true; }
            tree 4097 "Action" { return true; }
        "#;
    let bp_trap_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", bp_trap_script)]).unwrap();
    let bp_trap_rep = verify_object_safety(&bp_trap_obj).unwrap();
    let bp_traps: Vec<&str> = bp_trap_rep
        .violations
        .iter()
        .filter(|v| v.category == SafetyCategory::PotentialTrap && v.message.contains("Breakpoint"))
        .map(|v| v.message.as_str())
        .collect();
    assert_eq!(
        bp_traps.len(),
        2,
        "expected 2 Breakpoint PotentialTrap diagnostics, got: {bp_traps:?}"
    );

    let bp_safe_script = r#"
            tree 4096 "Init" (locals: 1) {
                breakpoint(0);
                local[0] := 0;
                breakpoint(local[0]);
                return true;
            }
            tree 4098 "Guard" { return true; }
            tree 4097 "Action" { return true; }
        "#;
    let bp_safe_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", bp_safe_script)]).unwrap();
    let bp_safe_rep = verify_object_safety(&bp_safe_obj).unwrap();
    assert!(
        bp_safe_rep.violations.is_empty(),
        "zero-condition Breakpoint must pass static checks: {:?}",
        bp_safe_rep.violations
    );
}

#[test]
fn sol_wave2_r2_soundness_regressions() {
    use sims_antics::compile::{compile_antics, compile_object_from_sources};

    let base_manifest = r#"
[object]
name = "SolWave2R2Probe"
guid = 0x50110005
init = "Init"
main = "Init"
scripts = ["behavior.antics"]

[[interaction]]
name = "Probe"
action = "Action"
guard = "Guard"
"#;

    // R2 P1-2a: OBJD `attributes = 65535` is read as signed `-1`, so VM allocates 8 attributes
    // (0..8); writing `scope(22, 0)` with `param[0] = 8` traps before lock release!
    let neg_attrs_manifest = r#"
[object]
name = "NegAttrsProbe"
guid = 0x50110006
attributes = 65535
init = "Init"
main = "Init"
scripts = ["behavior.antics"]

[[interaction]]
name = "Probe"
action = "Action"
guard = "Guard"
"#;
    let attr8_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" (args: 1) {
                stack.attr[0] := 1;
                param[0] := 8;
                get_direction_to(scope(22, 0));
                stack.attr[0] := 0;
                return true;
            }
        "#;
    let neg_obj =
        compile_object_from_sources(neg_attrs_manifest, &[("behavior.antics", attr8_script)])
            .unwrap();
    let neg_rep = verify_object_safety(&neg_obj).unwrap();
    assert!(
        neg_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "attributes=65535 (signed -1 -> 8 slots) must trap on attr[8] and report LockLeak: {:?}",
        neg_rep.violations
    );

    // R2 P1-2b: OBJD `attributes = 0` still allocates 8 attributes (0..8) in VM, so writing
    // `scope(22, 0)` with `param[0] = 2` (distinct from lock `stack.attr[0]`) must not false-leak!
    let zero_attrs_manifest = r#"
[object]
name = "ZeroAttrsProbe"
guid = 0x50110007
attributes = 0
init = "Init"
main = "Init"
scripts = ["behavior.antics"]

[[interaction]]
name = "Probe"
action = "Action"
guard = "Guard"
"#;
    let attr2_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" (args: 1) {
                stack.attr[0] := 1;
                param[0] := 2;
                get_direction_to(scope(22, 0));
                stack.attr[0] := 0;
                return true;
            }
        "#;
    let zero_obj =
        compile_object_from_sources(zero_attrs_manifest, &[("behavior.antics", attr2_script)])
            .unwrap();
    let zero_rep = verify_object_safety(&zero_obj).unwrap();
    assert!(
        zero_rep.violations.is_empty(),
        "attributes=0 (VM floor 8 slots) must allow attr[2] without false LockLeak: {:?}",
        zero_rep.violations
    );

    // R2 P1-3: Scope 13 (`stack.temp[0]`) aliases actor `temp[0]` when actor == stack_obj,
    // so `get_direction_to(scope(13, 0))` must invalidate `temp[0]` and catch LockLeak!
    let scope13_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                temp[0] := 0;
                get_direction_to(scope(13, 0));
                if temp[0] == 0 {
                    stack.attr[0] := 0;
                }
                return true;
            }
        "#;
    let scope13_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", scope13_script)]).unwrap();
    let scope13_rep = verify_object_safety(&scope13_obj).unwrap();
    assert!(
        scope13_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "GetDirectionTo writing scope(13, 0) must invalidate temp[0] and catch LockLeak: {:?}",
        scope13_rep.violations
    );

    // R2 P1-4: Equivalence must NOT erase `0 == 0` scratch-pointer init before FindBestObject!
    let fbo_with_init = &compile_antics(
        r#"
            tree 4096 "A" {
                if 0 == 0 {
                    find_best_object(0, 0);
                }
                return true;
            }
            "#,
    )
    .unwrap()
    .behaviors[&4096];
    let fbo_without_init = &compile_antics(
        r#"
            tree 4096 "B" {
                find_best_object(0, 0);
                return true;
            }
            "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        !matches!(
            check_bhav_equivalent(fbo_with_init, fbo_without_init, &EquivOptions::default()),
            EquivResult::Equivalent { .. }
        ),
        "Equivalence must not erase `0 == 0` scratch-pointer init before FindBestObject"
    );

    // R2 P2-2: Proved-zero local Breakpoint while holding a lock must NOT false-leak!
    let bp_lock_safe_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" (locals: 1) {
                stack.attr[0] := 1;
                local[0] := 0;
                breakpoint(local[0]);
                stack.attr[0] := 0;
                return true;
            }
        "#;
    let bp_lock_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", bp_lock_safe_script)])
            .unwrap();
    let bp_lock_rep = verify_object_safety(&bp_lock_obj).unwrap();
    assert!(
        bp_lock_rep.violations.is_empty(),
        "proved-zero local Breakpoint must not add false trap edge in lock prover: {:?}",
        bp_lock_rep.violations
    );
}
