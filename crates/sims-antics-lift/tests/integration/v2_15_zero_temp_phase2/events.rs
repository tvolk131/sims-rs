//! `allow_locals_from_zero` and per-event temp observation.

use super::*;

// ============================================================================
// 3. `allow_locals_from_zero`: non-Main behavioral only, Main & strict rejected
// ============================================================================

#[test]
fn allow_locals_from_zero_non_main_only() {
    // Non-Main helper 4097: args = 0, locals = 0 in A -> locals = 1 in B.
    let helper_0 = tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 3), T, ERR)]);
    let helper_1 = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 3), T, ERR)]);
    let main_0 = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 1),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_0),
        bhav_chunk(&helper_0),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_0),
        bhav_chunk(&helper_1),
    ]);

    // Behavioral: non-Main helper may grow locals 0 -> 1.
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("non-main beh")
            .verdict(),
        IffVerdict::Equivalent
    );
    // Strict: STILL rejected!
    assert_ne!(
        check_iff_equivalent(&iff_a, &iff_b, &IffEquivOptions::default())
            .expect("non-main strict")
            .verdict(),
        IffVerdict::Equivalent
    );

    // Main (4096) with args = 0, locals = 0 -> locals = 1 MUST STILL be rejected even in behavioral!
    let main_1 = tree(
        4096,
        0,
        1,
        vec![
            call_tree(4097, 1, 1),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let iff_main_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_1),
        bhav_chunk(&helper_0),
    ]);
    assert_ne!(
        check_iff_equivalent(&iff_a, &iff_main_b, &beh_iff_opts())
            .expect("main 0->1 rejected")
            .verdict(),
        IffVerdict::Equivalent
    );

    // Also via OBJf slot 1 (`Main` callback): MUST still reject 0 -> 1!
    let objf_main = objf_chunk(128, &[(0, 0), (0, 4096)]);
    let iff_objf_a = build_iff(vec![
        objd_chunk(128, 0, 0, 4),
        objf_main.clone(),
        bhav_chunk(&main_0),
        bhav_chunk(&helper_0),
    ]);
    let iff_objf_b = build_iff(vec![
        objd_chunk(128, 0, 0, 4),
        objf_main,
        bhav_chunk(&main_1),
        bhav_chunk(&helper_0),
    ]);
    assert_ne!(
        check_iff_equivalent(&iff_objf_a, &iff_objf_b, &beh_iff_opts())
            .expect("objf main 0->1 rejected")
            .verdict(),
        IffVerdict::Equivalent
    );
}

// ============================================================================
// 4. Per-event temp observation & preservation soundness
// ============================================================================

#[test]
fn per_event_temp_observation_soundness() {
    let ctx = LiveContext::default();
    let opts_dead = LiveOptions {
        behavioral: true,
        live_out_temps: 0x00,
        ..LiveOptions::default()
    };

    // 4a. Non-observing `play_sound` still preserves fault-path temp observation:
    // differing temp[0] BEFORE a potentially-faulting primitive MUST NOT prove Equivalent
    // (because `Exit::PrimitiveFault` observes all 8 temps). Conversely, a dead temp[0]
    // write AFTER `play_sound` proves Equivalent in behavioral mode and is rejected in strict.
    let before_fault_a = tree(
        4097,
        0,
        0,
        vec![
            expr((MY_ATTR, 1), SET, (LIT, 1), 1, ERR),
            expr((TEMP, 0), SET, (LIT, 1), 2, ERR),
            sound(1, 3),
            expr((TEMP, 0), SET, (LIT, 2), T, ERR),
        ],
    );
    let before_fault_b = tree(
        4097,
        0,
        0,
        vec![
            expr((MY_ATTR, 1), SET, (LIT, 1), 1, ERR),
            sound(1, 2),
            expr((TEMP, 0), SET, (LIT, 2), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &before_fault_a,
        &ctx,
        &before_fault_b,
        &ctx,
        &opts_dead,
    ));

    let after_a = tree(
        4097,
        0,
        1,
        vec![sound(1, 1), expr((TEMP, 0), SET, (LIT, 2), T, ERR)],
    );
    let after_b = tree(
        4097,
        0,
        1,
        vec![sound(1, 1), expr((LOCAL, 0), SET, (LIT, 2), T, ERR)],
    );
    assert_equiv(&check_bhav_live_equivalent(
        &after_a, &ctx, &after_b, &ctx, &opts_dead,
    ));
    assert_diff(&check_bhav_live_equivalent(
        &after_a,
        &ctx,
        &after_b,
        &ctx,
        &strict_opts(),
    ));

    // 4b. Pre-event `temp[0]` value MUST be preserved (NOT havoced!) across `play_sound`:
    // changing `temp[0] = 1` to `temp[0] = 2` before `play_sound` when `temp[0]` is read after
    // MUST return Different!
    let preserve_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 1), 1, ERR),
            sound(1, 2),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let preserve_b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 2), 1, ERR),
            sound(1, 2),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &preserve_a,
        &ctx,
        &preserve_b,
        &ctx,
        &opts_dead,
    ));

    // 4c. Yielding `sleep` observes ALL 8 temps (`0xFF`): changing temp[0] before `sleep` MUST
    // return Different even when temp[0] is overwritten after `sleep` and live_out_temps == 0!
    let sleep_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 1), 1, ERR),
            sleep_ins(1, 2),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let sleep_b = tree(
        4097,
        0,
        0,
        vec![sleep_ins(1, 1), expr((TEMP, 0), SET, (LIT, 0), T, ERR)],
    );
    assert_diff(&check_bhav_live_equivalent(
        &sleep_a, &ctx, &sleep_b, &ctx, &opts_dead,
    ));

    // 4d. Opcode 37 (`sim_interacting_with`) with `ops[0] == 1` reading `temp[2]`:
    // MUST observe `temp[2]` (reject mutation of `temp[2]`), while `temp[3]` is unobserved!
    let inter_op = prim(INTERACTING, [1, TEMP, 2, 0, 0, 0, 0, 0], T, F);
    let inter_t2_a = tree(
        4097,
        0,
        0,
        vec![expr((TEMP, 2), SET, (LIT, 1), 1, ERR), inter_op.clone()],
    );
    let inter_t2_b = tree(
        4097,
        0,
        0,
        vec![expr((TEMP, 2), SET, (LIT, 2), 1, ERR), inter_op.clone()],
    );
    assert_diff(&check_bhav_live_equivalent(
        &inter_t2_a,
        &ctx,
        &inter_t2_b,
        &ctx,
        &opts_dead,
    ));

    // Pre-event temp[3] is NOT clobbered by opcode 37, so its value MUST be preserved across it!
    let inter_t3_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 3), SET, (LIT, 1), 1, ERR),
            prim(INTERACTING, [1, TEMP, 2, 0, 0, 0, 0, 0], 2, F),
            expr((MY_ATTR, 0), SET, (TEMP, 3), T, ERR),
        ],
    );
    let inter_t3_b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 3), SET, (LIT, 2), 1, ERR),
            prim(INTERACTING, [1, TEMP, 2, 0, 0, 0, 0, 0], 2, F),
            expr((MY_ATTR, 0), SET, (TEMP, 3), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &inter_t3_a,
        &ctx,
        &inter_t3_b,
        &ctx,
        &opts_dead,
    ));

    // 4e. Opcode 41 (`set_headline`): `flags & 0x1000 != 0` observes `temp[0]`, and without
    // `0x1000` it does not clobber `temp[0]` (pre-event value preserved across it).
    let hl_obs = prim(HEADLINE, [2, 0, 0, 0, 0, 0, 0x00, 0x10], T, T); // 0x1000 LE = [0x00, 0x10]
    let hl_obs_a = tree(
        4097,
        0,
        0,
        vec![expr((TEMP, 0), SET, (LIT, 1), 1, ERR), hl_obs.clone()],
    );
    let hl_obs_b = tree(
        4097,
        0,
        0,
        vec![expr((TEMP, 0), SET, (LIT, 2), 1, ERR), hl_obs],
    );
    assert_diff(&check_bhav_live_equivalent(
        &hl_obs_a, &ctx, &hl_obs_b, &ctx, &opts_dead,
    ));

    let hl_no_obs_next = prim(HEADLINE, [2, 0, 0, 0, 0, 0, 0x00, 0x01], 2, 2);
    let hl_pres_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 1), 1, ERR),
            hl_no_obs_next.clone(),
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    let hl_pres_b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (LIT, 2), 1, ERR),
            hl_no_obs_next,
            expr((MY_ATTR, 0), SET, (TEMP, 0), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &hl_pres_a, &ctx, &hl_pres_b, &ctx, &opts_dead,
    ));

    // 4f. `LiveContext::callee_temp_effects`: callee #4098 reads only temp[1] (bit 1) and writes temp[1].
    let ctx_eff = LiveContext {
        callee_temp_effects: Some(BTreeMap::from([(4098, (1u8 << 1, 1u8 << 1))])),
        ..Default::default()
    };
    // Mutating temp[1] before calling #4098 -> MUST reject!
    let ce_t1_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 1), SET, (LIT, 1), 1, ERR),
            call_tree(4098, T, F),
        ],
    );
    let ce_t1_b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 1), SET, (LIT, 2), 1, ERR),
            call_tree(4098, T, F),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &ce_t1_a, &ctx_eff, &ce_t1_b, &ctx_eff, &opts_dead,
    ));
    // Dead write to temp[3] AFTER calling #4098 -> Equivalent in behavioral, rejected in strict!
    let ce_t3_a = tree(
        4097,
        0,
        1,
        vec![
            call_tree(4098, 1, F),
            expr((TEMP, 3), SET, (LIT, 1), T, ERR),
        ],
    );
    let ce_t3_b = tree(
        4097,
        0,
        1,
        vec![
            call_tree(4098, 1, F),
            expr((LOCAL, 0), SET, (LIT, 1), T, ERR),
        ],
    );
    assert_equiv(&check_bhav_live_equivalent(
        &ce_t3_a, &ctx_eff, &ce_t3_b, &ctx_eff, &opts_dead,
    ));
    assert_diff(&check_bhav_live_equivalent(
        &ce_t3_a,
        &ctx_eff,
        &ce_t3_b,
        &ctx_eff,
        &strict_opts(),
    ));
    assert_equiv(&check_bhav_live_equivalent(
        &ce_t3_a, &ctx_eff, &ce_t3_b, &ctx_eff, &opts_dead,
    ));
    // Pre-call temp[2] is unwritten by #4098, so its value MUST be preserved across the call!
    let ce_t2_a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 2), SET, (LIT, 1), 1, ERR),
            call_tree(4098, 2, F),
            expr((MY_ATTR, 0), SET, (TEMP, 2), T, ERR),
        ],
    );
    let ce_t2_b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 2), SET, (LIT, 2), 1, ERR),
            call_tree(4098, 2, F),
            expr((MY_ATTR, 0), SET, (TEMP, 2), T, ERR),
        ],
    );
    assert_diff(&check_bhav_live_equivalent(
        &ce_t2_a, &ctx_eff, &ce_t2_b, &ctx_eff, &opts_dead,
    ));
}
