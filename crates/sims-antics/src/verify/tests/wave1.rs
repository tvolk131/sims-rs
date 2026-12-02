//! Soundness regressions from the first wave's review rounds.

use super::*;

#[test]
fn sol_wave1_r1_soundness_regressions() {
    let base_manifest = r#"
[object]
name = "SolWave1Probe"
guid = 0x50110001
init = "Init"
main = "Init"
scripts = ["behavior.antics"]

[[interaction]]
name = "Use"
action = "Action"
guard = "Guard"
"#;

    // P1-2: Relationship read writing into `stack.attr[0]` after release must be caught as LockLeak!
    let rel_leak_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                stack.attr[0] := 0;
                relationship(column: 0, dir: 0, flags: 0, value: stack.attr[0]);
                return true;
            }
        "#;
    let rel_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", rel_leak_script)])
            .unwrap();
    let rel_report = verify_object_safety(&rel_obj).unwrap();
    assert!(
        rel_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "Relationship read into stack.attr[0] must be caught as LockLeak: {:?}",
        rel_report.violations
    );

    // P1-3: Run Tree By Name (opcode 28) calling a private helper that reacquires mutex
    // via local STR# 303 must be caught as LockLeak; unresolved global/external must be Inconclusive.
    let rtb_unresolved_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                stack.attr[0] := 0;
                run_tree_by_name(table: 303, index: 1, mode: 2, global: true);
                return true;
            }
        "#;
    let rtb_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", rtb_unresolved_script)])
            .unwrap();
    let rtb_report = verify_object_safety(&rtb_obj).unwrap();
    assert!(
        rtb_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::InconclusiveProof),
        "unresolved Run Tree By Name must return InconclusiveProof: {:?}",
        rtb_report.violations
    );

    // P1-4: FindBestObject false branch leaves `stack_obj` unchanged (InitialTarget),
    // so acquiring `stack.attr[0] := 1` on its false branch must be caught as LockLeak!
    let fbo_false_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                stack.attr[0] := 0;
                if find_best_object(0, 0) {
                    return true;
                } else {
                    stack.attr[0] := 1;
                    return false;
                }
            }
        "#;
    let fbo_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", fbo_false_script)])
            .unwrap();
    let fbo_report = verify_object_safety(&fbo_obj).unwrap();
    assert!(
        fbo_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "FindBestObject false branch keeps InitialTarget and must catch LockLeak: {:?}",
        fbo_report.violations
    );

    // P1-5: Refresh with invalid selector between acquire and release traps (`error` exit)
    // and must be caught as BOTH PotentialTrap AND LockLeak (not skipped as trap-free!).
    let trap_leak_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                refresh(target: 9, mode: 0);
                stack.attr[0] := 0;
                return true;
            }
        "#;
    let trap_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", trap_leak_script)])
            .unwrap();
    let trap_report = verify_object_safety(&trap_obj).unwrap();
    assert!(
        trap_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "trapping Refresh between acquire and release must be caught as LockLeak: {:?}",
        trap_report.violations
    );
    assert!(
        trap_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::PotentialTrap),
        "invalid Refresh selector must be caught as PotentialTrap: {:?}",
        trap_report.violations
    );

    // P1-6: Equivalence must reject identical Relationship read into `local[0]` when
    // one tree declares `locals: 0` (traps) and the other declares `locals: 1` (succeeds).
    let rel_oob_a = &compile_antics(
        r#"
            tree 4096 "RelOobA" (format: 0x8002, args: 0, locals: 0) {
                op 0x001a (0, 0, 0, 0, 25, 0, 0, 0) -> true: true, false: false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let rel_oob_b = &compile_antics(
        r#"
            tree 4096 "RelOobB" (format: 0x8002, args: 0, locals: 1) {
                op 0x001a (0, 0, 0, 0, 25, 0, 0, 0) -> true: true, false: false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(rel_oob_a, rel_oob_b, &EquivOptions::default()),
            EquivResult::Counterexample { .. }
        ),
        "out-of-frame Relationship destination (locals: 0 vs 1) must be Counterexample"
    );

    // P1-6 (Animate): Animate event destination `param[0]` with `events: 0` when args differ (0 vs 1).
    let anim_oob_a = &compile_antics(
        r#"
            tree 4096 "AnimA" (format: 0x8002, args: 0, locals: 0) {
                op 0x002c (1, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let anim_oob_b = &compile_antics(
        r#"
            tree 4096 "AnimB" (format: 0x8002, args: 1, locals: 0) {
                op 0x002c (1, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: false;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(anim_oob_a, anim_oob_b, &EquivOptions::default()),
            EquivResult::Counterexample { .. }
        ),
        "foreground Animate with events: 0 and args: 0 vs 1 must be Counterexample"
    );

    // P1-7: Dialog (opcode 36) with differing local initialization must NOT report Equivalent!
    let dlg_a = &compile_antics(
        r#"
            tree 4096 "DlgInit" (format: 0x8002, args: 0, locals: 1) {
                local[0] := 42;
                dialog(message: 1, title: 0, kind: 0, flags: 0);
                return true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    let dlg_b = &compile_antics(
        r#"
            tree 4096 "DlgUninit" (format: 0x8002, args: 0, locals: 1) {
                dialog(message: 1, title: 0, kind: 0, flags: 0);
                return true;
            }
        "#,
    )
    .unwrap()
    .behaviors[&4096];
    assert!(
        matches!(
            check_bhav_equivalent(dlg_a, dlg_b, &EquivOptions::default()),
            EquivResult::Inconclusive { .. }
        ),
        "Dialog with divergent local[0] state must return Inconclusive, not Equivalent"
    );

    // P2-1: Static checks catch RouteTo source 0 OOB param, FindLocation mode 3 without flag 0,
    // FindBestObject origin scope > 255, and CreateObject mode 8 signed local byte 128 (`-128`).
    let p2_static_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" { return true; }
            tree 4097 "Action" (args: 0, locals: 200) {
                op 0x002d (0, 0, 0, 0, 0, 0, 0, 0) -> true: 1, false: 1;
                op 0x0010 (3, 0, 0, 0, 0, 0, 0, 0) -> true: 2, false: 2;
                op 0x000e (0, 0, 0, 0, 0, 1, 8, 0) -> true: 3, false: 3;
                op 0x002a (0, 0, 0, 0, 8, 0, 128, 0) -> true: true, false: false;
            }
        "#;
    let p2_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", p2_static_script)])
            .unwrap();
    let p2_report = verify_object_safety(&p2_obj).unwrap();
    assert!(
        p2_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::InvalidParam && v.node == Some(0)),
        "RouteTo source 0 OOB param must be caught: {:?}",
        p2_report.violations
    );
    assert!(
        p2_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::PotentialTrap && v.node == Some(1)),
        "FindLocation mode 3 without flag bit 0 must be caught: {:?}",
        p2_report.violations
    );
    assert!(
        p2_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::PotentialTrap && v.node == Some(2)),
        "FindBestObject origin scope > 255 must be caught: {:?}",
        p2_report.violations
    );
    assert!(
        p2_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::InvalidLocal && v.node == Some(3)),
        "CreateObject mode 8 local byte 128 (signed -128) must be caught: {:?}",
        p2_report.violations
    );

    // P2-2: Relationship false branch preserves const fact in `compute_node_const_sets`
    // (so `temp[0] /= local[0]` on false branch still knows `local[0] == 2`, zero trap!).
    let rel_false_const_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" { return true; }
            tree 4097 "Action" (locals: 1) {
                local[0] := 2;
                if relationship(column: 0, dir: 0, flags: 1, value: local[0]) {
                    return true;
                } else {
                    temp[0] /= local[0];
                    return false;
                }
            }
        "#;
    let rel_const_obj = compile_object_from_sources(
        base_manifest,
        &[("behavior.antics", rel_false_const_script)],
    )
    .unwrap();
    let rel_const_report = verify_object_safety(&rel_const_obj).unwrap();
    assert!(
        rel_const_report.is_ok(),
        "Relationship false branch should preserve local[0] == 2: {:?}",
        rel_const_report.violations
    );

    // P1-2 (scope 22): Relationship read into `scope(22, 0)` with unknown param[0]
    // must conservatively alias tracked `stack.attr[0]` and catch LockLeak!
    let rel_s22_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" (args: 1) {
                stack.attr[0] := 1;
                stack.attr[0] := 0;
                relationship(column: 0, dir: 0, flags: 0, value: scope(22, 0));
                return true;
            }
        "#;
    let rel_s22_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", rel_s22_script)]).unwrap();
    let rel_s22_report = verify_object_safety(&rel_s22_obj).unwrap();
    assert!(
        rel_s22_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "Relationship read into scope(22, 0) must be caught as LockLeak: {:?}",
        rel_s22_report.violations
    );

    // P1-3 (local STR# 303 private callee): Run Tree By Name resolving to a private helper
    // that reacquires `stack.attr[0]` must be caught as LockLeak!
    let rtb_private_script = r#"
            str 303 "TreeNames" { "RelockHelper" }
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4099 "RelockHelper" {
                stack.attr[0] := 1;
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                stack.attr[0] := 0;
                run_tree_by_name(table: 303, index: 1, mode: 2);
                return true;
            }
        "#;
    let rtb_priv_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", rtb_private_script)])
            .unwrap();
    let rtb_priv_report = verify_object_safety(&rtb_priv_obj).unwrap();
    assert!(
        rtb_priv_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "local Run Tree By Name calling RelockHelper must be caught as LockLeak: {:?}",
        rtb_priv_report.violations
    );

    // P1-4 (true branch unknown stack_obj aliasing): FindBestObject category search (func 15)
    // true branch sets `stack_obj = Unknown` (may alias `InitialTarget`), so `stack.attr[0] := 1`
    // must be caught as LockLeak, whereas `CreateObject` true branch (`OtherObject`) is distinct!
    let fbo_true_alias_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                stack.attr[0] := 0;
                if find_best_object(15, 0) {
                    stack.attr[0] := 1;
                    return true;
                }
                return false;
            }
        "#;
    let fbo_true_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", fbo_true_alias_script)])
            .unwrap();
    let fbo_true_report = verify_object_safety(&fbo_true_obj).unwrap();
    assert!(
        fbo_true_report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "FindBestObject true branch unknown stack_obj aliasing must catch LockLeak: {:?}",
        fbo_true_report.violations
    );

    // P2-2: ManageInventory op 4 false branch writes count=0 THEN index=-1 (VM write order!),
    // so when both count and index select temp[0] (flags: 0), temp[0] becomes -1 (not 0),
    // making `if temp[0] == -1 { stack.attr[0] := 0; }` provably release on the false branch!
    let inv_order_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                if manage_inventory(op: 4, kind: 1, flags: 0, guid: 0) {
                    stack.attr[0] := 0;
                    return true;
                } else {
                    if temp[0] == -1 {
                        stack.attr[0] := 0;
                        return false;
                    }
                    return false;
                }
            }
        "#;
    let inv_order_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", inv_order_script)])
            .unwrap();
    let inv_order_report = verify_object_safety(&inv_order_obj).unwrap();
    assert!(
        inv_order_report.is_ok(),
        "ManageInventory op 4 false branch must write count=0 then index=-1 to temp[0]: {:?}",
        inv_order_report.violations
    );
}

#[test]
fn sol_wave1_r2_soundness_regressions() {
    let base_manifest = r#"
[object]
name = "SolWave1R2Probe"
guid = 0x50110002
init = "Init"
main = "Init"
scripts = ["behavior.antics"]

[[interaction]]
name = "Use"
action = "Action"
guard = "Guard"
"#;

    // R2 P1-2: Mutated param[0] in private callee before scope(22, 0) Relationship read
    // must NOT use stale initial param[0] = 0 during lock discovery!
    let stale_param_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[1] != 0 { return false; }
                return true;
            }
            tree 4099 "Helper" (args: 1) {
                param[0] := 1;
                relationship(column: 0, dir: 0, flags: 0, value: scope(22, 0));
                return true;
            }
            tree 4097 "Action" {
                call 4099(0, 0, 0, 0);
                return true;
            }
        "#;
    let stale_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", stale_param_script)])
            .unwrap();
    let stale_rep = verify_object_safety(&stale_obj).unwrap();
    assert!(
        stale_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "mutated param[0] + scope(22, 0) Relationship read must catch LockLeak on attr[1]: {:?}",
        stale_rep.violations
    );

    // R2 P1-3 (case-insensitive shadowing & empty tracked lock set):
    // Case-insensitive-only local match `cleanup` for STR# 303 `"Cleanup"` must return
    // `InconclusiveProof` (could be shadowed by exact semi-global/global `"Cleanup"`!).
    let ci_shadow_script = r#"
            str 303 "TreeNames" { "Cleanup" }
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4099 "cleanup" {
                stack.attr[0] := 0;
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                run_tree_by_name(table: 303, index: 1, mode: 2);
                return true;
            }
        "#;
    let ci_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", ci_shadow_script)])
            .unwrap();
    let ci_rep = verify_object_safety(&ci_obj).unwrap();
    assert!(
        ci_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::InconclusiveProof),
        "case-insensitive-only local match must return InconclusiveProof: {:?}",
        ci_rep.violations
    );

    // Unresolved Run Tree By Name even when tracked_locks is empty must still report InconclusiveProof!
    let empty_locks_dyn_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" { return true; }
            tree 4097 "Action" {
                run_tree_by_name(table: 303, index: 1, mode: 2, global: true);
                return true;
            }
        "#;
    let empty_dyn_obj = compile_object_from_sources(
        base_manifest,
        &[("behavior.antics", empty_locks_dyn_script)],
    )
    .unwrap();
    let empty_dyn_rep = verify_object_safety(&empty_dyn_obj).unwrap();
    assert!(
        empty_dyn_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::InconclusiveProof),
        "unresolved Run Tree By Name with empty tracked_locks must still report InconclusiveProof: {:?}",
        empty_dyn_rep.violations
    );

    // R2 P1-4: Named-tree mode 1 runs on target's thread with target's own temps, so callee
    // writing `temp[0] := 1` must NOT make prover assume caller sees `temp[0] == 1`!
    let mode1_temps_script = r#"
            str 303 "TreeNames" { "SetTargetTemp" }
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4099 "SetTargetTemp" {
                temp[0] := 1;
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                temp[0] := 0;
                run_tree_by_name(table: 303, index: 1, mode: 1);
                if temp[0] == 1 {
                    stack.attr[0] := 0;
                }
                return true;
            }
        "#;
    let mode1_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", mode1_temps_script)])
            .unwrap();
    let mode1_rep = verify_object_safety(&mode1_obj).unwrap();
    assert!(
        mode1_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "Run Tree By Name mode 1 writing target temp[0] must not credit caller's temp[0] == 1 unlock: {:?}",
        mode1_rep.violations
    );

    // R2 P1-5: Literal positive `stack_obj := 1` may alias InitialTarget (runtime ID 1),
    // so writing `stack.attr[0] := 1` after `stack_obj := 1` must catch LockLeak!
    let lit_id_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                stack.attr[0] := 0;
                stack_obj := 1;
                stack.attr[0] := 1;
                return true;
            }
        "#;
    let lit_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", lit_id_script)]).unwrap();
    let lit_rep = verify_object_safety(&lit_obj).unwrap();
    assert!(
        lit_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "literal stack_obj := 1 may alias InitialTarget and must catch LockLeak: {:?}",
        lit_rep.violations
    );

    // R2 P1-6: SetToNext mode 4 false path can store `0` into `stack_obj`, so subsequent
    // `stack.attr[0] := 0` must NOT be credited as releasing InitialTarget's lock!
    let stn4_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                if set_to_next(4, guid: 0x12345678) {
                    return true;
                } else {
                    stack.attr[0] := 0;
                    return false;
                }
            }
        "#;
    let stn4_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", stn4_script)]).unwrap();
    let stn4_rep = verify_object_safety(&stn4_obj).unwrap();
    assert!(
        stn4_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "SetToNext mode 4 false path stores 0 into stack_obj and must catch LockLeak: {:?}",
        stn4_rep.violations
    );

    // R2 P1-7: ActionString with valid STR# index containing `$Family` traps during formatting
    // and must be caught as LockLeak when called while holding a lock!
    let act_str_script = r#"
            str 300 "ActionStrings" { "Visit $Family" }
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" {
                if stack.attr[0] != 0 { return false; }
                return true;
            }
            tree 4097 "Action" {
                stack.attr[0] := 1;
                action_string(table: 300, index: 1);
                stack.attr[0] := 0;
                return true;
            }
        "#;
    let act_str_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", act_str_script)]).unwrap();
    let act_str_rep = verify_object_safety(&act_str_obj).unwrap();
    assert!(
        act_str_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "ActionString with $Family token must be modeled as trapping and catch LockLeak: {:?}",
        act_str_rep.violations
    );

    // R2 P2-1: Valid 7-argument extended inline private call (with following record supplying
    // remaining bytes) must NOT emit ArityMismatch!
    let ext7_script = r#"
            tree 4096 "Init" { return true; }
            tree 4098 "Guard" { return true; }
            tree 4099 "SevenArgs" (format: 0x8002, args: 7) { return true; }
            tree 4097 "Action" {
                @n0:
                call 4099(1, 2, 3, 4) -> true: @n1, false: false;
                @n1:
                notify_idle() -> true: true, false: true;
            }
        "#;
    let ext7_obj =
        compile_object_from_sources(base_manifest, &[("behavior.antics", ext7_script)]).unwrap();
    let ext7_rep = verify_object_safety(&ext7_obj).unwrap();
    assert!(
        !ext7_rep
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::ArityMismatch),
        "valid 7-arg extended inline call with following record must not fail ArityMismatch: {:?}",
        ext7_rep.violations
    );
}
