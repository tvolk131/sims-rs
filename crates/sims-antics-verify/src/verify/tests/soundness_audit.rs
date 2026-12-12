//! Counterexamples the differential fuzzer (`tests/integration/vm_diff_fuzz.rs`), the audit
//! against `sims-vm` and its review found. Each test fails without its fix: a pair proved
//! equivalent that runs differently in the VM, or a lock proved safe that the VM can leave
//! held (`docs/decisions/20261212-verify-soundness-audit-and-vm-diff-fuzzer.md`).

use super::*;

/// One Expression node: `operands` as written, branching to `on_true` and `on_false`.
fn expr(on_true: u8, on_false: u8, operands: [u8; 8]) -> Instruction {
    Instruction {
        opcode: 2,
        on_true,
        on_false,
        operands,
    }
}

fn tree(args: u8, locals: u16, instructions: Vec<Instruction>) -> BhavChunk {
    BhavChunk {
        id: 4096,
        label: "Tree".to_owned(),
        format: 0x8002,
        kind: 0,
        args,
        locals,
        revision: 0,
        instructions,
        trailing: Vec::new(),
    }
}

/// `0 == 0`: a silent step on the side that has it.
fn always(next: u8) -> Instruction {
    expr(next, next, [0, 0, 0, 0, 0, 2, 7, 7])
}

fn lockstep(a: &BhavChunk, b: &BhavChunk) -> EquivResult {
    check_bhav_equivalent(a, b, &EquivOptions::default())
}

/// `local[1] := my.attr[0]` faults in a frame of one local (`interpreter.rs`, native error
/// 8) and writes in a frame of two, so the two trees end differently.
#[test]
fn a_destination_inside_one_frame_only_differs() {
    let write = expr(TARGET_TRUE, TARGET_FALSE, [1, 0, 0, 0, 0, 5, 25, 0]);
    let a = tree(0, 1, vec![write.clone()]);
    let b = tree(0, 2, vec![write]);
    let result = lockstep(&a, &b);
    assert!(
        matches!(result, EquivResult::Counterexample { ref divergence, .. }
            if divergence.contains("destination frame-bounds"))
            || matches!(result, EquivResult::Inconclusive { ref reason }
                if reason.contains("destination frame-bounds")),
        "{result:?}"
    );
    // With a right operand that surely reads, the difference is certain.
    let write = expr(TARGET_TRUE, TARGET_FALSE, [1, 0, 0, 0, 0, 5, 25, 8]);
    let a = tree(0, 1, vec![write.clone()]);
    let b = tree(0, 2, vec![write]);
    let result = lockstep(&a, &b);
    assert!(
        !matches!(result, EquivResult::Equivalent { .. }),
        "{result:?}"
    );
}

/// The right operand is read before the destination is resolved, so `local[1] :=
/// param[5]` fails on both sides at the read, whichever frame holds `local[1]`; that is no
/// certain difference.
#[test]
fn a_destination_after_a_failing_right_operand_is_no_counterexample() {
    let write = expr(TARGET_TRUE, TARGET_FALSE, [1, 0, 5, 0, 0, 5, 25, 9]);
    let a = tree(1, 1, vec![write.clone()]);
    let b = tree(1, 2, vec![write]);
    let result = lockstep(&a, &b);
    assert!(
        matches!(result, EquivResult::Inconclusive { .. }),
        "{result:?}"
    );
}

/// A local starts as the frame word after the arguments (`frames.rs:388`), which an earlier
/// frame may have left nonzero; with one argument more, `local[0]` is the next word.
#[test]
fn different_argument_counts_give_a_local_a_different_entry_word() {
    let test = expr(TARGET_TRUE, TARGET_FALSE, [0, 0, 0, 0, 0, 2, 25, 7]);
    let a = tree(0, 1, vec![test.clone()]);
    let b = tree(1, 1, vec![test.clone()]);
    let result = lockstep(&a, &b);
    assert!(
        !matches!(result, EquivResult::Equivalent { .. }),
        "{result:?}"
    );
    // The same frame shape still reads the same word.
    let b = tree(0, 1, vec![test]);
    assert!(
        matches!(lockstep(&a, &b), EquivResult::Equivalent { .. }),
        "{:?}",
        lockstep(&a, &b)
    );
}

/// Random Number leaves the scratch pointer pointing at its own frame; a later `0 == 0` on
/// one side points it at the Expression's, which a caller's read of Global 34 sees.
#[test]
fn a_silent_step_before_an_exit_leaves_the_scratch_pointer_different() {
    let random = |next| Instruction {
        opcode: 8,
        on_true: next,
        on_false: next,
        operands: [0, 0, 8, 0, 100, 0, 7, 0],
    };
    let a = tree(0, 0, vec![random(TARGET_TRUE)]);
    let b = tree(0, 0, vec![random(1), always(TARGET_TRUE)]);
    let result = lockstep(&a, &b);
    assert!(
        matches!(result, EquivResult::Inconclusive { ref reason } if reason.contains("scratch")),
        "{result:?}"
    );
}

/// The same difference reaches a primitive, which may read the pointer itself.
#[test]
fn a_silent_step_before_a_primitive_leaves_the_scratch_pointer_different() {
    let sound = |next| Instruction {
        opcode: 23,
        on_true: next,
        on_false: next,
        operands: [1, 0, 0, 0, 0, 0, 0, 0],
    };
    let a = tree(0, 0, vec![sound(TARGET_TRUE)]);
    let b = tree(0, 0, vec![always(1), sound(TARGET_TRUE)]);
    let result = lockstep(&a, &b);
    assert!(
        matches!(result, EquivResult::Inconclusive { ref reason } if reason.contains("scratch")),
        "{result:?}"
    );
}

/// An Expression reads its right operand before it sets the scratch pointer, so where the
/// read fails (a parameter past the frame) the silent step's pointer shows.
#[test]
fn a_failing_right_operand_after_a_silent_step_shows_the_scratch_pointer() {
    let read = |next| expr(next, TARGET_FALSE, [0, 0, 5, 0, 0, 5, 8, 9]);
    let a = tree(1, 0, vec![read(TARGET_TRUE)]);
    let b = tree(1, 0, vec![always(1), read(TARGET_TRUE)]);
    let result = lockstep(&a, &b);
    assert!(
        matches!(result, EquivResult::Inconclusive { ref reason } if reason.contains("scratch")),
        "{result:?}"
    );
}

/// Where the right operand cannot fail, the matched Expression sets both pointers alike, and
/// the silent step stays invisible.
#[test]
fn a_sure_right_operand_after_a_silent_step_stays_equivalent() {
    let write = |next| expr(next, TARGET_FALSE, [0, 0, 5, 0, 0, 5, 8, 7]);
    let a = tree(0, 0, vec![write(TARGET_TRUE)]);
    let b = tree(0, 0, vec![always(1), write(TARGET_TRUE)]);
    assert!(
        matches!(lockstep(&a, &b), EquivResult::Equivalent { .. }),
        "{:?}",
        lockstep(&a, &b)
    );
}

/// `local[0] < 5` reads `5` first and `local[0]` second; `5 > local[0]` the reverse. A local
/// the tree has not written may fail to read (an unknown pointer half), before the scratch
/// pointer is set on one side and after it on the other, so the two are not commuted.
#[test]
fn a_comparison_over_an_unwritten_local_is_not_commuted() {
    let a = tree(
        0,
        1,
        vec![expr(TARGET_TRUE, TARGET_FALSE, [0, 0, 5, 0, 0, 1, 25, 7])],
    );
    let b = tree(
        0,
        1,
        vec![expr(TARGET_TRUE, TARGET_FALSE, [5, 0, 0, 0, 0, 0, 7, 25])],
    );
    let result = lockstep(&a, &b);
    assert!(
        !matches!(result, EquivResult::Equivalent { .. }),
        "{result:?}"
    );
    // A written local reads surely, and commutes as before.
    let set = expr(1, TARGET_FALSE, [0, 0, 3, 0, 0, 5, 25, 7]);
    let a = tree(
        0,
        1,
        vec![
            set.clone(),
            expr(TARGET_TRUE, TARGET_FALSE, [0, 0, 5, 0, 0, 1, 25, 7]),
        ],
    );
    let b = tree(
        0,
        1,
        vec![
            set,
            expr(TARGET_TRUE, TARGET_FALSE, [5, 0, 0, 0, 0, 0, 7, 25]),
        ],
    );
    assert!(
        matches!(lockstep(&a, &b), EquivResult::Equivalent { .. }),
        "{:?}",
        lockstep(&a, &b)
    );
}

const LOCK_MANIFEST: &str = r#"
[object]
name = "SoundnessAuditProbe"
guid = 0x50110C01
init = "Init"
main = "Init"
scripts = ["behavior.antics"]

[[interaction]]
name = "Use"
action = "Action"
guard = "Guard"
"#;

fn lock_report(action: &str, extra: &str) -> SafetyReport {
    let script = format!(
        r#"
            str 303 "TreeNames" {{ "Helper" }}
            tree 4096 "Init" {{ return true; }}
            tree 4098 "Guard" {{
                if stack.attr[0] != 0 {{ return false; }}
                return true;
            }}
            {extra}
            tree 4097 "Action" (locals: 1) {{ {action} }}
        "#
    );
    let obj = compile_object_from_sources(LOCK_MANIFEST, &[("behavior.antics", script.as_str())])
        .expect("compile");
    verify_object_safety(&obj).expect("verify")
}

/// Grab fails in `sims-vm` (`grab.rs`) like most primitives; the prover's default once said
/// no primitive it did not list could, so a fault between taking and releasing the lock
/// went unseen.
#[test]
fn an_unlisted_primitive_may_fail_while_a_lock_is_held() {
    let report = lock_report(
        "stack.attr[0] := 1; grab(); stack.attr[0] := 0; return true;",
        "",
    );
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak && v.message.contains("error")),
        "{:?}",
        report.violations
    );
    // Play Sound only reads the frame, and the lock stays proved.
    let report = lock_report(
        "stack.attr[0] := 1; play_sound(1, stack_obj); stack.attr[0] := 0; return true;",
        "",
    );
    assert!(
        !report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "{:?}",
        report.violations
    );
}

/// Run Tree By Name mode 1 runs the tree as the target (`named_tree.rs:134`): its own
/// attributes are the target's, so `my.attr[0] := 1` there takes the target's lock again.
#[test]
fn a_mode_1_named_tree_writing_its_own_attributes_is_not_proved() {
    let report = lock_report(
        "stack.attr[0] := 1; stack.attr[0] := 0; run_tree_by_name(table: 303, index: 1, mode: 1); return true;",
        r#"tree 4099 "Helper" { my.attr[0] := 1; return true; }"#,
    );
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::InconclusiveProof
                && v.message.contains("as the target")),
        "{:?}",
        report.violations
    );
    // A mode-1 tree that writes no attribute of its own is still followed.
    let report = lock_report(
        "stack.attr[0] := 1; stack.attr[0] := 0; run_tree_by_name(table: 303, index: 1, mode: 1); return true;",
        r#"tree 4099 "Helper" { temp[0] := 1; return true; }"#,
    );
    assert!(report.is_ok(), "{:?}", report.violations);
}

/// Run Functional Tree on the initial target runs the target's own callback tree as a call
/// (`run_functional_tree.rs`); the prover once took it as a primitive with no effect, so a
/// callback that takes the lock again went unseen.
#[test]
fn a_functional_tree_on_the_target_is_followed() {
    let manifest = format!("{LOCK_MANIFEST}\n[[callback]]\nindex = 0x15\naction = \"Helper\"\n");
    let report = |helper: &str| {
        let script = format!(
            r#"
                tree 4096 "Init" {{ return true; }}
                tree 4098 "Guard" {{
                    if stack.attr[0] != 0 {{ return false; }}
                    return true;
                }}
                tree 4099 "Helper" {{ {helper} return true; }}
                tree 4097 "Action" {{
                    stack.attr[0] := 1;
                    stack.attr[0] := 0;
                    run_functional_tree(3);
                    return true;
                }}
            "#
        );
        let obj = compile_object_from_sources(&manifest, &[("behavior.antics", script.as_str())])
            .expect("compile");
        verify_object_safety(&obj).expect("verify")
    };
    let retaken = report("stack.attr[0] := 1;");
    assert!(
        retaken
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::LockLeak),
        "{:?}",
        retaken.violations
    );
    let clean = report("temp[0] := 1;");
    assert!(clean.is_ok(), "{:?}", clean.violations);
}

fn has_leak(report: &SafetyReport, error: bool) -> bool {
    report
        .violations
        .iter()
        .any(|v| v.category == SafetyCategory::LockLeak && (!error || v.message.contains("error")))
}

/// A functional tree reached with a literal stack object that names no object fails
/// natively (0x15, `run_functional_tree.rs:64`) before it looks at the function.
#[test]
fn a_functional_tree_on_a_missing_object_fails() {
    let report = lock_report(
        "stack.attr[0] := 1; local[0] := stack_obj; stack_obj := 0; run_functional_tree(3); \
         stack_obj := local[0]; stack.attr[0] := 0; return true;",
        "",
    );
    assert!(has_leak(&report, true), "{:?}", report.violations);
}

/// Another object's callback runs on this thread (`run_functional_tree.rs:90`), so it may
/// change the temps a later release depends on.
#[test]
fn a_foreign_functional_tree_may_change_the_temps() {
    let report = lock_report(
        "stack.attr[0] := 1; local[0] := stack_obj; temp[0] := 0; stack_obj := temp[1]; \
         run_functional_tree(3); stack_obj := local[0]; \
         if temp[0] == 0 { stack.attr[0] := 0; } return true;",
        "",
    );
    assert!(has_leak(&report, false), "{:?}", report.violations);
}

/// So may a global call, which runs on this thread too.
#[test]
fn a_global_call_may_change_the_temps() {
    let report = lock_report(
        "stack.attr[0] := 1; temp[0] := 0; op 0x0100 (0, 0, 0, 0, 0, 0, 0, 0); \
         if temp[0] == 0 { stack.attr[0] := 0; } return true;",
        "",
    );
    assert!(has_leak(&report, false), "{:?}", report.violations);
}

/// A callback's frame holds only the arguments it declares (`frames.rs:145`), so Sleep on
/// `param[0]` in a tree of none fails (native error 8) while the lock is held. The static
/// pass reports the read too; the prover's own trap edge must not depend on that.
#[test]
fn a_functional_tree_reads_only_its_declared_arguments() {
    let manifest = format!("{LOCK_MANIFEST}\n[[callback]]\nindex = 0x15\naction = \"Helper\"\n");
    let script = r#"
        tree 4096 "Init" { return true; }
        tree 4098 "Guard" {
            if stack.attr[0] != 0 { return false; }
            return true;
        }
        tree 4099 "Helper" (format: 0x8002, args: 0, locals: 0) {
            op 0x0000 (0, 0, 0, 0, 0, 0, 0, 0);
            return true;
        }
        tree 4097 "Action" {
            stack.attr[0] := 1;
            run_functional_tree(3);
            stack.attr[0] := 0;
            return true;
        }
    "#;
    let obj =
        compile_object_from_sources(&manifest, &[("behavior.antics", script)]).expect("compile");
    let report = verify_object_safety(&obj).expect("verify");
    assert!(has_leak(&report, true), "{:?}", report.violations);
}

/// Lock discovery once scanned a mode-1 tree as if it ran as the actor, so an interaction
/// whose only write is the helper's `my.attr[0]` (the target's) found no lock to prove.
#[test]
fn a_mode_1_named_tree_is_not_scanned_as_the_actor() {
    let report = lock_report(
        "run_tree_by_name(table: 303, index: 1, mode: 1); return true;",
        r#"tree 4099 "Helper" { my.attr[0] := 1; return true; }"#,
    );
    assert!(
        report
            .violations
            .iter()
            .any(|v| v.category == SafetyCategory::InconclusiveProof),
        "{:?}",
        report.violations
    );
}

/// Without an `OBJf`, `sims-vm` reads the callbacks from the definition's own words
/// (`program/loading.rs`); the resolver once took a missing table for no callback.
#[test]
fn a_functional_tree_without_a_function_table_reads_the_definition() {
    let script = r#"
        str 303 "TreeNames" { "Helper" }
        tree 4096 "Init" { return true; }
        tree 4098 "Guard" { return true; }
        tree 4099 "Helper" { temp[0] := 1; return true; }
        tree 4097 "Action" { return true; }
    "#;
    let obj = compile_object_from_sources(LOCK_MANIFEST, &[("behavior.antics", script)])
        .expect("compile");
    let (mut model, _) = build_object_model(&obj.name, &obj.iff_bytes).expect("model");
    model.objfs.clear();
    // Function 3 is callback 0x15, at definition byte 0x36.
    for objd in model.objds.values_mut() {
        if objd.words.len() <= 0x1b {
            objd.words.resize(0x1c, 0);
        }
        objd.words[0x1b] = 4099;
    }
    let ops = [3, 0, 0, 0, 0, 0, 0, 0];
    assert!(matches!(
        resolve_functional_tree(&model, &ops),
        NamedTreeResolution::Private(4099)
    ));
}
