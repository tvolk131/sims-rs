//! Symbolic `RandomNumber`, `GetDistanceTo` and `Relationship`.

use super::*;

// ============================================================================
// 5. Symbolic RandomNumber (opcode 8), GetDistanceTo (opcode 11), Relationship (opcode 26)
// ============================================================================

#[test]
fn symbolic_random_soundness() {
    let ctx = LiveContext::default();
    let opts_dead = LiveOptions {
        behavioral: true,
        live_out_temps: 0x00,
        ..LiveOptions::default()
    };

    // Positive: moving dead temp[0] destination to local[0] proves Equivalent in behavioral,
    // Different in strict.
    let a = tree(
        4097,
        0,
        1,
        vec![
            random_ins((TEMP, 0), (LIT, 10), 1, ERR),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let b = tree(
        4097,
        0,
        1,
        vec![
            random_ins((LOCAL, 0), (LIT, 10), 1, ERR),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_equiv(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_dead));
    assert_diff(&check_bhav_live_equivalent(
        &a,
        &ctx,
        &b,
        &ctx,
        &strict_opts(),
    ));

    // Negative 1: live temp[0] -> MUST reject!
    let opts_live = LiveOptions {
        behavioral: true,
        live_out_temps: 0x01,
        ..LiveOptions::default()
    };
    assert_diff(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_live));

    // Negative 2: different range (10 vs 11) -> MUST reject!
    let b_range = tree(
        4097,
        0,
        1,
        vec![
            random_ins((LOCAL, 0), (LIT, 11), 1, ERR),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a, &ctx, &b_range, &ctx, &opts_dead,
    ));

    // Negative 3: extra random draw -> MUST reject!
    let b_extra = tree(
        4097,
        0,
        1,
        vec![
            random_ins((LOCAL, 0), (LIT, 10), 1, ERR),
            random_ins((LOCAL, 0), (LIT, 10), 2, ERR),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a, &ctx, &b_extra, &ctx, &opts_dead,
    ));

    // Negative 4: writing directly to MY_ATTR[0] BEFORE an observable event when original wrote
    // MY_ATTR[0] AFTER the event -> MUST reject!
    let a_ord = tree(
        4097,
        0,
        1,
        vec![
            random_ins((TEMP, 0), (LIT, 10), 1, ERR),
            sound(1, 2),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let b_ord = tree(
        4097,
        0,
        1,
        vec![random_ins((MY_ATTR, 0), (LIT, 10), 1, ERR), sound(1, T)],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a_ord, &ctx, &b_ord, &ctx, &opts_dead,
    ));

    // Negative 5: opaque range mismatch (`global[0]` vs `global[1]`) -> MUST reject!
    let a_op = tree(
        4097,
        0,
        1,
        vec![
            random_ins((TEMP, 0), (GLOBAL, 0), 1, ERR),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let b_op = tree(
        4097,
        0,
        1,
        vec![
            random_ins((LOCAL, 0), (GLOBAL, 1), 1, ERR),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a_op, &ctx, &b_op, &ctx, &opts_dead,
    ));
}

#[test]
fn symbolic_distance_soundness() {
    let ctx = LiveContext::default();
    let opts_dead = LiveOptions {
        behavioral: true,
        live_out_temps: 0x00,
        ..LiveOptions::default()
    };

    // Positive: `distance(temp[0], from = local[0])` vs `distance(temp[1], from = local[0])`
    // (both temp[0] and temp[1] dead on exit) proves Equivalent in behavioral, Different in strict.
    let a = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            distance_ins(0, Some((LOCAL, 0)), 3),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let b = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            distance_ins(1, Some((LOCAL, 0)), 3),
            expr((MY_ATTR, 0), SET, (TEMP, 1), T, ERR),
        ],
    );
    assert_equiv(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_dead));
    assert_diff(&check_bhav_live_equivalent(
        &a,
        &ctx,
        &b,
        &ctx,
        &strict_opts(),
    ));

    // Negative 1: live temp[0] -> MUST reject!
    let opts_live = LiveOptions {
        behavioral: true,
        live_out_temps: 0x01,
        ..LiveOptions::default()
    };
    assert_diff(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_live));

    // Negative 2: different `from` operand (`local[0]` vs `local[1]`) -> MUST reject!
    let b_from = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            distance_ins(1, Some((LOCAL, 1)), 3),
            expr((MY_ATTR, 0), SET, (TEMP, 1), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a, &ctx, &b_from, &ctx, &opts_dead,
    ));

    // Negative 3: different `from` scope (`stack_obj` vs `local[0]`) -> MUST reject!
    let b_scope = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            distance_ins(1, Some((STACK_OBJ, 0)), 3),
            expr((MY_ATTR, 0), SET, (TEMP, 1), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &a, &ctx, &b_scope, &ctx, &opts_dead,
    ));
}

#[test]
fn symbolic_relationship_soundness() {
    let ctx = LiveContext::default();
    let opts_dead = LiveOptions {
        behavioral: true,
        live_out_temps: 0x00,
        ..LiveOptions::default()
    };

    // Positive 1 (read mode, flags = 1): `temp[0]` -> `local[0]`.
    let read_a = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(0, 0, 1, 0, TEMP, 0, 1, F),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let read_b = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(0, 0, 1, 0, LOCAL, 0, 1, F),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_equiv(&check_bhav_live_equivalent(
        &read_a, &ctx, &read_b, &ctx, &opts_dead,
    ));
    assert_diff(&check_bhav_live_equivalent(
        &read_a,
        &ctx,
        &read_b,
        &ctx,
        &strict_opts(),
    ));

    // Negative 1: live temp[0] -> MUST reject!
    let opts_live = LiveOptions {
        behavioral: true,
        live_out_temps: 0x01,
        ..LiveOptions::default()
    };
    assert_diff(&check_bhav_live_equivalent(
        &read_a, &ctx, &read_b, &ctx, &opts_live,
    ));

    // Negative 2: different column (0 vs 1) -> MUST reject!
    let read_col = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(1, 0, 1, 0, LOCAL, 0, 1, F),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &read_a, &ctx, &read_col, &ctx, &opts_dead,
    ));

    // Negative 3: different direction (0 vs 1) -> MUST reject!
    let read_dir = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(0, 1, 1, 0, LOCAL, 0, 1, F),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &read_a, &ctx, &read_dir, &ctx, &opts_dead,
    ));

    // Negative 4: different flags (1 vs 3) -> MUST reject!
    let read_flags = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(0, 0, 3, 0, LOCAL, 0, 1, F),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &read_a,
        &ctx,
        &read_flags,
        &ctx,
        &opts_dead,
    ));

    // Negative 5: flag 1 false branch differs (`F` vs `T`) -> MUST reject!
    let read_branch = tree(
        4097,
        0,
        1,
        vec![
            relationship_ins(0, 0, 1, 0, LOCAL, 0, 1, T),
            expr((MY_ATTR, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &read_a,
        &ctx,
        &read_branch,
        &ctx,
        &opts_dead,
    ));

    // Positive 2 (write mode, flags = 4): writing the same value from `local[0]` vs `local[1]`
    // proves Equivalent in behavioral mode and is rejected in strict mode.
    let write_a = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 6), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            relationship_ins(0, 0, 4, 0, LOCAL, 0, T, F),
        ],
    );
    let write_b = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 6), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 6), 2, ERR),
            relationship_ins(0, 0, 4, 0, LOCAL, 1, T, F),
        ],
    );
    assert_equiv(&check_bhav_live_equivalent(
        &write_a, &ctx, &write_b, &ctx, &opts_dead,
    ));
    assert_diff(&check_bhav_live_equivalent(
        &write_a,
        &ctx,
        &write_b,
        &ctx,
        &strict_opts(),
    ));

    // Negative 6 (write mode): wrong written value (`7` instead of `6`) -> MUST reject!
    let write_bad = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 6), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 7), 2, ERR),
            relationship_ins(0, 0, 4, 0, LOCAL, 1, T, F),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &write_a, &ctx, &write_bad, &ctx, &opts_dead,
    ));

    // Negative 7 (write mode fault-path soundness): computing into `temp[0]` vs `local[1]`
    // before potentially-faulting `relationship` MUST be rejected even with `live_out_temps = 0`
    // because `Exit::PrimitiveFault` observes all 8 temps!
    let write_fault_a = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((TEMP, 0), SET, (LOCAL, 0), 2, ERR),
            expr((TEMP, 0), ADD, (LIT, 1), 3, ERR),
            relationship_ins(0, 0, 4, 0, TEMP, 0, T, F),
        ],
    );
    let write_fault_b = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 5), 1, ERR),
            expr((LOCAL, 1), SET, (LOCAL, 0), 2, ERR),
            expr((LOCAL, 1), ADD, (LIT, 1), 3, ERR),
            relationship_ins(0, 0, 4, 0, LOCAL, 1, T, F),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &write_fault_a,
        &ctx,
        &write_fault_b,
        &ctx,
        &opts_dead,
    ));
}
