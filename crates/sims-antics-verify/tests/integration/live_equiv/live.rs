//! The live-output checker on single trees: dead reads, merges, loops, traps and calls.

use super::*;

/// Maxis' "CT - Is Fridge" shape: a single `my.attr[0] > my.attr[0]` node whose both
/// branches return true. Reading `my.attr[0]` cannot trap (every object has 8
/// attributes), so the compare is a dead pure read and the tree returns true like
/// `return true;`. It differs in one thing only: its final test is false, and the VM
/// records the last branch result when the frame of a tree an action started is popped
/// (`object_uses.rs:246`). The strict default cannot rule that out, and the replay
/// world (no person, no action) cannot show it, so the result is undecided; ignoring
/// the last result proves the trees equivalent.
#[test]
fn dead_pure_read_dummy_node_equals_return_true() {
    let fridge = tree(4143, 0, 0, vec![expr((ATTR, 0), GT, (ATTR, 0), T, T)]);
    let high_level = air(r#"tree 4143 "CT - Is Fridge" { return true; }"#, 4143);

    // The lockstep checker treats the attribute read as an observable event.
    assert!(!matches!(
        check_bhav_equivalent(&fridge, &high_level, &EquivOptions::default()),
        EquivResult::Equivalent { .. }
    ));
    match live(&fridge, &high_level) {
        EquivResult::Inconclusive { reason } => {
            assert!(reason.contains("last branch result"), "{reason}");
        }
        other => panic!("expected Inconclusive, got {other:?}"),
    }
    let ctx = LiveContext::default();
    assert_equivalent(&live_with(
        &fridge,
        &high_level,
        &ctx,
        &ignoring_last_result(),
    ));
    let (method, result) = check_bhav_equivalent_combined(
        &fridge,
        &ctx,
        &high_level,
        &ctx,
        &EquivOptions::default(),
        &ignoring_last_result(),
    );
    assert_eq!(method, EquivMethod::LiveOutput);
    assert_equivalent(&result);

    // A dummy test that is true leaves the same last result as `return true;`.
    let true_dummy = tree(4143, 0, 0, vec![expr((ATTR, 0), EQ, (ATTR, 0), T, T)]);
    assert_equivalent(&live(&true_dummy, &high_level));

    // Different exits are still told apart: the replay runs both and they return
    // different values.
    let returns_false = air(r#"tree 4143 "X" { return false; }"#, 4143);
    match live_with(&fridge, &returns_false, &ctx, &ignoring_last_result()) {
        EquivResult::Counterexample { divergence, .. } => {
            assert!(
                divergence.contains("sims-vm runs both") && divergence.contains("A returns true"),
                "{divergence}"
            );
        }
        other => panic!("expected Counterexample, got {other:?}"),
    }
}

/// `p < 5 -> true : false` and `p >= 5 -> false : true` return the same, but their own
/// results (the thread's last result) are opposite.
#[test]
fn last_branch_result_is_observed() {
    let lt = tree(4096, 1, 0, vec![expr((PARAM, 0), LT, (LIT, 5), T, F)]);
    let ge = tree(4096, 1, 0, vec![expr((PARAM, 0), 14, (LIT, 5), F, T)]);
    // Observed, but no replay shows it (the replay world has no action to record it).
    assert_inconclusive(&live(&lt, &ge));
    assert_equivalent(&live_with(
        &lt,
        &ge,
        &LiveContext::default(),
        &ignoring_last_result(),
    ));
    // Lockstep matches them unless asked to compare last results.
    assert_equivalent(&check_bhav_equivalent(&lt, &ge, &EquivOptions::default()));
    let strict_lockstep = EquivOptions {
        max_silent_steps: 0,
        observe_last_result: true,
        ..EquivOptions::default()
    };
    assert_counterexample(&check_bhav_equivalent(&lt, &ge, &strict_lockstep));
    let ctx = LiveContext::default();
    let (method, result) = check_bhav_equivalent_combined(
        &lt,
        &ctx,
        &ge,
        &ctx,
        &EquivOptions::default(),
        &LiveOptions::default(),
    );
    assert_eq!(method, EquivMethod::LiveOutput);
    assert_inconclusive(&result);

    // Before a primitive or a call it is observed too, but only as a possible
    // difference: the primitive (Idle, `idle.rs:187`) or the called tree may fail
    // before reading it, and Play Sound never reads it (`sound.rs:64`). Different
    // results after them are still compared at exit.
    let then = |test: Instruction, next: Instruction| tree(4096, 1, 0, vec![test, next]);
    let lt_test = expr((PARAM, 0), LT, (LIT, 5), 1, 1);
    let ge_test = expr((PARAM, 0), 14, (LIT, 5), 1, 1);
    for next in [
        prim(17, [1, 0, 0, 0, 0, 0, 0, 0], T, T),
        prim(0x1000, [0; 8], T, T),
        prim(23, [1, 0, 0, 0, 0, 0, 0, 0], T, T),
    ] {
        assert_inconclusive(&live(
            &then(lt_test.clone(), next.clone()),
            &then(ge_test.clone(), next),
        ));
    }
}

/// A self assignment `temp[0] := temp[0]` returning false leaves nothing behind.
#[test]
fn dummy_self_assignment_equals_return_false() {
    let dummy = tree(4096, 0, 0, vec![expr((TEMP, 0), SET, (TEMP, 0), F, F)]);
    let high_level = air(r#"tree 4096 "X" { return false; }"#, 4096);
    assert_equivalent(&live(&dummy, &high_level));

    let returns_true = air(r#"tree 4096 "X" { return true; }"#, 4096);
    assert_counterexample(&live(&dummy, &returns_true));
}

/// `my.attr[8]` may not exist, so reading it may trap: the dummy node is not provably
/// dead unless the caller says the object has more attributes.
#[test]
fn attribute_read_beyond_guaranteed_count_is_not_dead() {
    let dummy = tree(4096, 0, 0, vec![expr((ATTR, 8), EQ, (ATTR, 8), T, T)]);
    let high_level = air(r#"tree 4096 "X" { return true; }"#, 4096);
    let result = live(&dummy, &high_level);
    assert!(
        !matches!(result, EquivResult::Equivalent { .. }),
        "{result:?}"
    );

    let ctx = LiveContext {
        my_attribute_count: 9,
        ..LiveContext::default()
    };
    assert_equivalent(&live_with(
        &dummy,
        &high_level,
        &ctx,
        &LiveOptions::default(),
    ));
}

#[test]
fn overwritten_and_restored_temps_are_dead() {
    // temp[0] := 5; temp[0] := 7  ==  temp[0] := 7
    let twice = tree(
        4096,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 5), 1, ERR),
            expr((TEMP, 0), SET, (LIT, 7), T, ERR),
        ],
    );
    let once = tree(4096, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 7), T, ERR)]);
    assert_equivalent(&live(&twice, &once));

    // A different final value is a counterexample.
    let other = tree(4096, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 5), T, ERR)]);
    assert_counterexample(&live(&twice, &other));

    // Saving and restoring a temp around a scratch computation leaves it unchanged.
    let save_restore = tree(
        4096,
        0,
        0,
        vec![
            expr((TEMP, 1), SET, (TEMP, 0), 1, ERR),
            expr((TEMP, 0), ADD, (LIT, 3), 2, ERR),
            expr((TEMP, 0), SET, (TEMP, 1), 3, ERR),
            expr((TEMP, 1), SET, (LIT, 0), T, ERR),
        ],
    );
    let clear_temp1 = tree(4096, 0, 0, vec![expr((TEMP, 1), SET, (LIT, 0), T, ERR)]);
    assert_equivalent(&live(&save_restore, &clear_temp1));
}

#[test]
fn dead_locals_and_strict_frame_residue() {
    // A local left in the frame storage can be read by a later frame at the same
    // depth before it writes it (`interpreter.rs:1216`): observed by default, but only
    // ever a possible difference.
    let writes_local = tree(4096, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 3), T, ERR)]);
    let nothing = tree(4096, 0, 1, vec![expr((LIT, 0), EQ, (LIT, 0), T, T)]);
    assert_inconclusive(&live(&writes_local, &nothing));

    let ignoring = LiveOptions {
        observe_frame_residue: false,
        ..LiveOptions::default()
    };
    assert_equivalent(&live_with(
        &writes_local,
        &nothing,
        &LiveContext::default(),
        &ignoring,
    ));
}

#[test]
fn branches_that_merge_are_equivalent_to_straight_line_code() {
    let branchy = tree(
        4096,
        1,
        0,
        vec![
            expr((PARAM, 0), LT, (LIT, 5), 1, 2),
            expr((ATTR, 1), SET, (LIT, 1), T, ERR),
            expr((ATTR, 1), SET, (LIT, 1), T, ERR),
        ],
    );
    let straight = tree(4096, 1, 0, vec![expr((ATTR, 1), SET, (LIT, 1), T, ERR)]);
    assert_equivalent(&live(&branchy, &straight));

    // Different writes on one branch are found, with a concrete condition.
    let diverging = tree(
        4096,
        1,
        0,
        vec![
            expr((PARAM, 0), LT, (LIT, 5), 1, 2),
            expr((ATTR, 1), SET, (LIT, 1), T, ERR),
            expr((ATTR, 1), SET, (LIT, 2), T, ERR),
        ],
    );
    match live(&diverging, &straight) {
        EquivResult::Counterexample { divergence, .. } => {
            assert!(divergence.contains("my.attr[1]"), "{divergence}");
        }
        other => panic!("expected Counterexample, got {other:?}"),
    }
}

#[test]
fn literal_bounded_loops_fold() {
    let src = r#"
tree 4096 "Loop" {
    temp[0] := 0;
    while temp[0] < 3 {
        temp[0] += 1;
    }
    return true;
}
tree 4097 "Direct" {
    temp[0] := 3;
    return true;
}
"#;
    let module = compile_air(src).expect("compile");
    let looped = module.behaviors[&4096].clone();
    let mut direct = module.behaviors[&4097].clone();
    direct.id = 4096;
    // The loop returns from its failed exit test, so its last result is false: a
    // possible difference no replay shows.
    assert_inconclusive(&live(&looped, &direct));
    assert_equivalent(&live_with(
        &looped,
        &direct,
        &LiveContext::default(),
        &ignoring_last_result(),
    ));
}

#[test]
fn division_by_zero_traps_are_observable() {
    let divide = tree(4096, 0, 0, vec![expr((TEMP, 0), DIV, (TEMP, 1), T, ERR)]);
    let divide_then_dummy = tree(
        4096,
        0,
        0,
        vec![
            expr((TEMP, 0), DIV, (TEMP, 1), 1, ERR),
            expr((TEMP, 2), SET, (TEMP, 2), T, T),
        ],
    );
    assert_equivalent(&live(&divide, &divide_then_dummy));

    // Guarding the zero case changes a VM trap into `return false`. A path that faults
    // is undecided: the replay counts only runs that return.
    let guarded = tree(
        4096,
        0,
        0,
        vec![
            expr((TEMP, 1), EQ, (LIT, 0), F, 1),
            expr((TEMP, 0), DIV, (TEMP, 1), T, ERR),
        ],
    );
    match live(&divide, &guarded) {
        EquivResult::Inconclusive { reason } => {
            assert!(reason.contains("trap"), "{reason}");
        }
        other => panic!("expected Inconclusive, got {other:?}"),
    }
}

#[test]
fn scratch_pointer_state_before_primitives_is_observed() {
    // PlaySound (opcode 23) always returns true.
    let sound = [1, 0, 0, 0, 0, 0, 0, 0];
    let bare = tree(4096, 0, 0, vec![prim(23, sound, T, T)]);
    let after_expression = tree(
        4096,
        0,
        0,
        vec![expr((LIT, 0), EQ, (LIT, 0), 1, 1), prim(23, sound, T, T)],
    );
    // Play Sound does not read it, and a tree a call runs may or may not (Global 34):
    // observed, but only a possible difference.
    assert_inconclusive(&live(&bare, &after_expression));
    let call = prim(0x1000, [0; 8], T, T);
    assert_inconclusive(&live(
        &tree(4096, 0, 0, vec![call.clone()]),
        &tree(4096, 0, 0, vec![expr((LIT, 0), EQ, (LIT, 0), 1, 1), call]),
    ));
    // The test before the sound also sets the last result, and moves the sound to node
    // 1, where a failing (or yielding) sound leaves the frame: still undecided with
    // neither the scratch pointer nor the last result observed.
    let lenient = LiveOptions {
        observe_scratch_pointer: false,
        observe_last_result: false,
        ..LiveOptions::default()
    };
    match live_with(&bare, &after_expression, &LiveContext::default(), &lenient) {
        EquivResult::Inconclusive { reason } => assert!(reason.contains("node"), "{reason}"),
        other => panic!("expected Inconclusive, got {other:?}"),
    }
    // After the sound, the same test is only a scratch-pointer and last-result change.
    let expression_after = tree(
        4096,
        0,
        0,
        vec![prim(23, sound, 1, 1), expr((LIT, 0), EQ, (LIT, 0), T, T)],
    );
    assert_inconclusive(&live(&bare, &expression_after));
    assert_equivalent(&live_with(
        &bare,
        &expression_after,
        &LiveContext::default(),
        &lenient,
    ));

    // Different primitive operands differ only possibly: both may fail alike.
    let other_sound = tree(4096, 0, 0, vec![prim(23, [2, 0, 0, 0, 0, 0, 0, 0], T, T)]);
    assert_inconclusive(&live(&bare, &other_sound));
}

#[test]
fn primitives_that_never_read_the_scratch_pointer_pass_its_state_on() {
    // A test before the primitive sets the scratch pointer (`Expression`) where the other
    // tree leaves it as it came in; a test after it sets it on both sides. Behavioral
    // mode does not observe node numbers or the last result, and a fault's scratch
    // pointer is not observed here, so only the state before the primitive differs.
    let lenient = LiveOptions {
        behavioral: true,
        observe_fault_scratch_pointer: false,
        ..LiveOptions::default()
    };
    let ctx = LiveContext::default();
    let test = |next| expr((LIT, 0), EQ, (LIT, 0), next, next);
    let pair = |opcode: u16| {
        let ops = [0; 8];
        (
            tree(4096, 0, 0, vec![prim(opcode, ops, 1, 1), test(T)]),
            tree(4096, 0, 0, vec![test(1), prim(opcode, ops, 2, 2), test(T)]),
        )
    };
    // Change Suit 6, Set Balloon/Headline 41, Notify Stack Object out of Idle 49 and
    // Add/Change Action String 50 (like Play Sound 23) never yield, run a tree, remove an
    // object or look at the scratch pointer (`sims-vm`: only `Expression` and `UI Effect`
    // read it).
    for opcode in [6, 23, 41, 49, 50] {
        let (a, b) = pair(opcode);
        assert_equivalent(&live_with(&a, &b, &ctx, &lenient));
        // A fault there still leaves the two states behind.
        assert_inconclusive(&live_with(
            &a,
            &b,
            &ctx,
            &LiveOptions {
                behavioral: true,
                ..LiveOptions::default()
            },
        ));
    }
    // Remove Object Instance 18 may remove the running object (which clears its state),
    // Animate Sim 44 yields and may run event trees, UI Effect 34 reads it, and a call
    // runs a tree that may read it or faults on entry (a full stack) with it as it is.
    for opcode in [18, 34, 44, 0x1000] {
        let (a, b) = pair(opcode);
        assert_inconclusive(&live_with(&a, &b, &ctx, &lenient));
    }

    // With the fault exit observed (the default), the state still passes through when it
    // is the same going in: both trees test before the primitive, and only one tests
    // again after it.
    let behavioral = LiveOptions {
        behavioral: true,
        ..LiveOptions::default()
    };
    let same_going_in = |opcode: u16| {
        let ops = [0; 8];
        (
            tree(4096, 0, 0, vec![test(1), prim(opcode, ops, T, T)]),
            tree(4096, 0, 0, vec![test(1), prim(opcode, ops, 2, 2), test(T)]),
        )
    };
    for opcode in [6, 23, 41, 49, 50] {
        let (a, b) = same_going_in(opcode);
        assert_equivalent(&live_with(&a, &b, &ctx, &behavioral));
    }
    for opcode in [18, 34, 44, 0x1000] {
        let (a, b) = same_going_in(opcode);
        assert_inconclusive(&live_with(&a, &b, &ctx, &behavioral));
    }
}

#[test]
fn temps_passed_to_calls_are_compared_but_dead_ones_after_are_not() {
    // A call reads the temps (`[0xFF; 8]` passes them as arguments), so a temp written
    // before it is observable; one written after it and then overwritten is not.
    let call = |on_true| prim(0x1000, [0xFF; 8], on_true, F);
    let a = tree(
        4096,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 1), 1, ERR),
            call(2),
            expr((TEMP, 3), SET, (LIT, 9), 3, ERR),
            expr((TEMP, 3), SET, (LIT, 4), T, ERR),
        ],
    );
    let b = tree(
        4096,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 1), 1, ERR),
            call(2),
            expr((TEMP, 3), SET, (LIT, 4), T, ERR),
        ],
    );
    assert_equivalent(&live(&a, &b));

    let c = tree(
        4096,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 2), 1, ERR),
            call(2),
            expr((TEMP, 3), SET, (LIT, 4), T, ERR),
        ],
    );
    // Compared, but the called tree may not read them: only a possible difference.
    assert_inconclusive(&live(&a, &c));
}

#[test]
fn global_34_is_inconclusive() {
    let reads_g34 = tree(4096, 0, 0, vec![expr((TEMP, 0), SET, (GLOBAL, 34), T, ERR)]);
    let other = tree(4096, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 0), T, ERR)]);
    assert_inconclusive(&live(&reads_g34, &other));
}
