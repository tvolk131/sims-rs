//! Dead live-out temp masking, fault exits, and whole-file liveness and entry points.

use super::*;
use crate::common::assert_contains_all;

// ============================================================================
// 1. Dead live-out temp[N] masking & strict-mode / fault-exit invariants
// ============================================================================

#[test]
fn dead_live_out_masking_behavioral_only_and_strict_unchanged() {
    let a = tree(4097, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 7), T, ERR)]);
    let b = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 7), T, ERR)]);
    let ctx = LiveContext::default();

    // Behavioral with temp[0] dead -> Equivalent.
    let opts_dead = LiveOptions {
        behavioral: true,
        live_out_temps: 0xFE, // bit 0 dead
        ..LiveOptions::default()
    };
    assert_equiv(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_dead));

    // Behavioral with temp[0] live -> Different.
    let opts_live = LiveOptions {
        behavioral: true,
        live_out_temps: 0x01, // bit 0 live
        ..LiveOptions::default()
    };
    assert_diff(&check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts_live));

    // Strict mode MUST ignore live_out_temps and reject even when live_out_temps == 0!
    let opts_strict_zero = LiveOptions {
        behavioral: false,
        live_out_temps: 0x00,
        ..LiveOptions::default()
    };
    assert_diff(&check_bhav_live_equivalent(
        &a,
        &ctx,
        &b,
        &ctx,
        &opts_strict_zero,
    ));
}

#[test]
fn fault_exit_never_masks_dead_temps() {
    // Both trees initialize local[0], write temp[0] differently, then fault via division by zero.
    let a = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 1), 1, ERR),
            expr((TEMP, 0), SET, (LIT, 7), 2, ERR),
            expr((LOCAL, 0), DIV, (LIT, 0), T, ERR),
        ],
    );
    let b = tree(
        4097,
        0,
        2,
        vec![
            expr((LOCAL, 0), SET, (LIT, 1), 1, ERR),
            expr((LOCAL, 1), SET, (LIT, 7), 2, ERR),
            expr((LOCAL, 0), DIV, (LIT, 0), T, ERR),
        ],
    );
    let ctx = LiveContext::default();
    let opts = LiveOptions {
        behavioral: true,
        live_out_temps: 0x00, // all temps dead on NORMAL exit, MUST still observe on FAULT!
        ..LiveOptions::default()
    };
    let r = check_bhav_live_equivalent(&a, &ctx, &b, &ctx, &opts);
    match &r {
        EquivResult::Counterexample { divergence, .. } => {
            assert_contains_all(divergence, &["temp[0]"]);
        }
        EquivResult::Inconclusive { reason } => {
            assert!(reason.contains("temp[0]"), "unexpected reason: {reason}");
        }
        EquivResult::Equivalent { .. } => {
            panic!("fault exit must NEVER mask dead temp[0], got {r:?}");
        }
    }
}

// ============================================================================
// 2. Whole-file inter-procedural liveness & entry-point contract
// ============================================================================

#[test]
fn iff_dead_temp_masking_and_live_caller_rejection() {
    // Helper 4097 writes temp[0] = 5 in A, local[0] = 5 in B.
    let helper_a = tree(4097, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 5), T, ERR)]);
    let helper_b = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 5), T, ERR)]);

    // Case 2a: Main (4096) calls 4097 and immediately overwrites temp[0] = 0 -> temp[0] dead!
    let main_overwrite = tree(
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
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("beh")
            .verdict(),
        IffVerdict::Equivalent
    );
    // Strict mode MUST reject!
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &IffEquivOptions::default())
            .expect("strict")
            .verdict(),
        IffVerdict::Different
    );

    // Case 2b: Main (4096) reads temp[0] after calling 4097 -> live -> MUST reject in behavioral!
    let main_reads = tree(
        4096,
        0,
        0,
        vec![call_tree(4097, 1, F), expr((TEMP, 0), EQ, (LIT, 5), T, F)],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_reads),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_reads),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("beh live read")
            .verdict(),
        IffVerdict::Different
    );

    // Case 2c: Main calls 4097 in a loop, reads temp[0] on branch -> live -> MUST reject!
    let main_loop = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 2),
            expr((MY_ATTR, 0), EQ, (LIT, 1), 0, 2),
            expr((MY_ATTR, 1), SET, (TEMP, 0), T, ERR),
        ],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_loop),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_loop),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("beh loop read")
            .verdict(),
        IffVerdict::Different
    );

    // Case 2d: Mutual recursion: 4097 calls 4098 and reads temp[1]; 4098 calls 4097 and sets temp[1].
    let rec_a_1 = tree(
        4097,
        0,
        1,
        vec![
            expr((MY_ATTR, 0), EQ, (LIT, 0), T, 1),
            call_tree(4098, 2, F),
            expr((MY_ATTR, 1), SET, (TEMP, 1), T, ERR),
        ],
    );
    let rec_a_2 = tree(
        4098,
        0,
        1,
        vec![
            expr((MY_ATTR, 0), SET, (LIT, 0), 1, ERR),
            call_tree(4097, 2, 2),
            expr((TEMP, 1), SET, (LIT, 9), T, ERR),
        ],
    );
    let rec_b_2 = tree(
        4098,
        0,
        1,
        vec![
            expr((MY_ATTR, 0), SET, (LIT, 0), 1, ERR),
            call_tree(4097, 2, 2),
            expr((LOCAL, 0), SET, (LIT, 9), T, ERR),
        ],
    );
    let main_rec = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 1),
            expr((TEMP, 1), SET, (LIT, 0), T, ERR),
        ],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_rec),
        bhav_chunk(&rec_a_1),
        bhav_chunk(&rec_a_2),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_rec),
        bhav_chunk(&rec_a_1),
        bhav_chunk(&rec_b_2),
    ]);
    assert_ne!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("beh mutual recursion")
            .verdict(),
        IffVerdict::Equivalent
    );
}

#[test]
fn iff_external_entry_points_pin_live_out_temps() {
    let helper_a = tree(4097, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 5), T, ERR)]);
    let helper_b = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 5), T, ERR)]);
    let main_overwrite = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 1),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );

    // 1. OBJf callback pins 4097 -> MUST reject!
    let objf = objf_chunk(128, &[(0, 0), (0, 4096), (0, 4097)]);
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        objf.clone(),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        objf,
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("objf pin")
            .verdict(),
        IffVerdict::Different
    );

    // 2. TTAB action pins 4097 -> MUST reject!
    let ttab_act = ttab_chunk(128, &[(4097, 0)]);
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_act.clone(),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_act,
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("ttab action pin")
            .verdict(),
        IffVerdict::Different
    );

    // 3a. TTAB guard 4097 whose paired action (4096) kills temp[0] without reading it: a
    //     guard still pins every temp, since its temps are read before the scan puts them
    //     back, by the Cancelled callback through scope 13 (`sims-vm/src/primitives/idle.rs:
    //     137-213`), by a pie menu's offer to join, which keeps another person's temps
    //     (`orders.rs:502-548`, `autonomy.rs:1490`), and by other files' guards in the same
    //     scan (`autonomy.rs:1085-1204`) -> MUST reject in both modes!
    let ttab_guard = ttab_chunk(128, &[(4096, 4097)]);
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_guard.clone(),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_guard,
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("ttab guard pins temp[0]")
            .verdict(),
        IffVerdict::Different
    );
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &IffEquivOptions::default())
            .expect("ttab guard strict")
            .verdict(),
        IffVerdict::Different
    );

    // 3b. Sibling TTAB guard 4098 reading temp[0] pins temp[0] across all guards -> MUST reject!
    let guard_reader = tree(4098, 0, 0, vec![expr((TEMP, 0), EQ, (LIT, 42), T, F)]);
    let ttab_two_guards = ttab_chunk(128, &[(4096, 4097), (4096, 4098)]);
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_two_guards.clone(),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
        bhav_chunk(&guard_reader),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        ttab_two_guards,
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
        bhav_chunk(&guard_reader),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("sibling ttab guard reads temp[0]")
            .verdict(),
        IffVerdict::Different
    );

    // 4. STR# 303 (RunTreeByName) matching helper label pins 4097 -> MUST reject!
    let str303 = str_chunk(303, &["SynthTree4097"]);
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        str303.clone(),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        str303,
        bhav_chunk(&main_overwrite),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("str303 pin")
            .verdict(),
        IffVerdict::Different
    );

    // 5. `CT` label prefix (cross-object RunTreeByName target) pins 4097 -> MUST reject!
    let mut ct_a = helper_a.clone();
    ct_a.label = "CT - Synthetic Callback".to_owned();
    let mut ct_b = helper_b.clone();
    ct_b.label = "CT - Synthetic Callback".to_owned();
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&ct_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_overwrite),
        bhav_chunk(&ct_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("CT label pin")
            .verdict(),
        IffVerdict::Different
    );
}

#[test]
fn iff_external_call_and_library_temp_effects_soundness() {
    let helper_a = tree(4097, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 5), T, ERR)]);
    let helper_b = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 5), T, ERR)]);

    // Main calls 4097, then calls global #300, then overwrites temp[0] = 0.
    let main_ext = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, 1),
            call_tree(300, 2, 2),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let iff_a = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_ext),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd_chunk(128, 4096, 0, 4),
        bhav_chunk(&main_ext),
        bhav_chunk(&helper_b),
    ]);

    // Without extra_temp_effects: global #300 conservatively reads 0xFF -> MUST reject!
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("unknown global")
            .verdict(),
        IffVerdict::Different
    );

    // Library where global #300 overwrites temp[0] without reading it -> proven dead -> Equivalent
    // once #300's arity (0) is also supplied (without extra_arities, [0xFF; 8] conservatively
    // assumes all 8 temps might be passed as params and stays rejected!).
    let lib_kill = build_iff(vec![bhav_chunk(&tree(
        300,
        0,
        0,
        vec![expr((TEMP, 0), SET, (LIT, 99), T, ERR)],
    ))]);
    let eff_kill =
        library_temp_effects_from_iff(&lib_kill, &BTreeMap::new(), &BTreeMap::new(), true)
            .expect("lib_kill effects");
    assert_eq!(eff_kill.get(&300), Some(&(0x00, 0x01)));
    let mut opts_kill_no_arity = beh_iff_opts();
    opts_kill_no_arity.extra_temp_effects = eff_kill.clone();
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_kill_no_arity)
            .expect("kill without arity stays conservative")
            .verdict(),
        IffVerdict::Different
    );
    let mut opts_kill = beh_iff_opts();
    opts_kill.extra_arities = BTreeMap::from([(300, 0)]);
    opts_kill.extra_temp_effects = eff_kill;
    // Without auditing Global.iff for private callers, global #300 could call #4097 back -> reject!
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_kill)
            .expect("unaudited global library stays conservative")
            .verdict(),
        IffVerdict::Different
    );
    opts_kill.library_private_callers =
        library_private_callers_from_iff(&lib_kill, true).expect("audit lib_kill");
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_kill)
            .expect("known kill global with audited library")
            .verdict(),
        IffVerdict::Equivalent
    );

    // Library where global #300 reads temp[0] -> MUST reject!
    let lib_read = build_iff(vec![bhav_chunk(&tree(
        300,
        0,
        0,
        vec![expr((TEMP, 0), EQ, (LIT, 5), T, F)],
    ))]);
    let eff_read =
        library_temp_effects_from_iff(&lib_read, &BTreeMap::new(), &BTreeMap::new(), true)
            .expect("lib_read effects");
    assert_ne!(eff_read.get(&300).copied().unwrap_or((0xFF, 0xFF)).0 & 1, 0);
    let mut opts_read = beh_iff_opts();
    opts_read.extra_arities = BTreeMap::from([(300, 0)]);
    opts_read.extra_temp_effects = eff_read;
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_read)
            .expect("known read global")
            .verdict(),
        IffVerdict::Different
    );

    // Library where global #300 yields via `sleep` -> MUST conservatively read 0xFF -> MUST reject!
    let lib_sleep = build_iff(vec![bhav_chunk(&tree(300, 0, 0, vec![sleep_ins(1, T)]))]);
    let eff_sleep =
        library_temp_effects_from_iff(&lib_sleep, &BTreeMap::new(), &BTreeMap::new(), true)
            .expect("lib_sleep effects");
    assert_eq!(eff_sleep.get(&300).copied().unwrap_or((0, 0)).0, 0xFF);
    let mut opts_sleep = beh_iff_opts();
    opts_sleep.extra_arities = BTreeMap::from([(300, 0)]);
    opts_sleep.extra_temp_effects = eff_sleep;
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_sleep)
            .expect("yielding global")
            .verdict(),
        IffVerdict::Different
    );
}
