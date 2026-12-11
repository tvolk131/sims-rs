//! Deleted chunks, caller faults, lockout data, and review regressions.

use super::*;

#[test]
fn iff_deleted_chunks_ignored_in_library_temp_effects() {
    let mut c = bhav_chunk(&tree(
        300,
        0,
        0,
        vec![expr((TEMP, 0), SET, (LIT, 1), T, ERR)],
    ));
    c.flags = DELETED;
    let bytes = build_iff(vec![c]);
    let eff = library_temp_effects_from_iff(&bytes, &BTreeMap::new(), &BTreeMap::new(), true)
        .expect("deleted chunk effects");
    assert!(
        !eff.contains_key(&300),
        "deleted BHAV chunk must not populate library_temp_effects"
    );
}

#[test]
fn iff_caller_fault_pins_live_out_temps_and_flow_sensitive_library_effects() {
    // 1. If a caller runs an instruction that may fault (e.g., `stack_obj.attr[0] = 5`) after
    //    calling a private helper, `me.temps[0..8]` are observable at that fault exit.
    //    Therefore `compute_live_out_temps` MUST NOT mask `temp[0]` on the helper!
    let helper_a = tree(4097, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 42), T, ERR)]);
    let helper_b = tree(4097, 0, 1, vec![expr((LOCAL, 0), SET, (LIT, 42), T, ERR)]);
    let caller_faulting = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, F),
            expr((STACK_ATTR, 0), SET, (LIT, 5), T, ERR),
        ],
    );
    let objd = objd_chunk(16384, 4096, 0, 8); // Main = 4096
    let iff_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_faulting),
        bhav_chunk(&helper_a),
    ]);
    let iff_b = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_faulting),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
            .expect("faulting caller check")
            .verdict(),
        IffVerdict::Different,
        "a caller instruction that may fault after the call MUST keep live_out_temps = 0xFF"
    );

    // 2. If the caller unconditionally overwrites `temp[0]` with a non-faulting literal BEFORE
    //    the potentially-faulting instruction, `temp[0]` IS provably dead on both normal and
    //    fault paths -> Equivalent in behavioral mode, still rejected in strict mode!
    let caller_kills_first = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, F),
            expr((TEMP, 0), SET, (LIT, 0), 2, ERR),
            expr((STACK_ATTR, 0), SET, (LIT, 5), T, ERR),
        ],
    );
    let iff_kill_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_kills_first),
        bhav_chunk(&helper_a),
    ]);
    let iff_kill_b = build_iff(vec![
        objd,
        bhav_chunk(&caller_kills_first),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_kill_a, &iff_kill_b, &beh_iff_opts())
            .expect("kill-before-fault behavioral")
            .verdict(),
        IffVerdict::Equivalent,
        "non-faulting overwrite of temp[0] before a faulting instruction kills temp[0] soundly"
    );
    assert_eq!(
        check_iff_equivalent(&iff_kill_a, &iff_kill_b, &IffEquivOptions::default())
            .expect("kill-before-fault strict")
            .verdict(),
        IffVerdict::Different,
        "strict mode must still reject"
    );

    // 3. Flow-sensitive library effects:
    //    - Tree #301 writes `temp[0] = 99` (non-faulting) then reads `temp[0] == 99`:
    //      `may_read` must be `0x00`, `may_write` must be `0x01`.
    //    - Tree #302 writes `temp[0] = stack_obj.attr[0]` (may fault before write):
    //      `may_read` must be `0xFF` (fault observes all 8 temps!).
    let lib_bytes = build_iff(vec![
        bhav_chunk(&tree(
            301,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 99), 1, ERR),
                expr((TEMP, 0), EQ, (LIT, 99), T, F),
            ],
        )),
        bhav_chunk(&tree(
            302,
            0,
            0,
            vec![expr((TEMP, 0), SET, (STACK_ATTR, 0), T, ERR)],
        )),
    ]);
    let eff = library_temp_effects_from_iff(&lib_bytes, &BTreeMap::new(), &BTreeMap::new(), true)
        .expect("flow-sensitive lib effects");
    assert_eq!(
        eff.get(&301),
        Some(&(0x00, 0x01)),
        "non-faulting overwrite before read must report may_read=0x00"
    );
    assert_eq!(
        eff.get(&302),
        Some(&(0xFF, 0x01)),
        "potentially-faulting RHS must report may_read=0xFF"
    );
}

#[test]
fn iff_lockout_data_and_unwritten_local_reads_pin_live_out_temps() {
    // Helper writes temp[0] = 7 in A, temp[0] = 0 in B.
    let helper_a = tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 7), T, ERR)]);
    let helper_b = tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 0), T, ERR)]);
    let objd = objd_chunk(16385, 4096, 0, 8); // Main = 4096

    // 1. Caller reads `my.data[25]` (`LOCKOUT`, scope 3 idx 25) after calling helper:
    //    resolving `my.data[25]` wakes `me` (`memory.rs:137`) and can fault, observing `temp[0]`.
    let caller_lockout = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, F),
            expr((MY_ATTR, 0), SET, (3, 25), T, ERR),
        ],
    );
    let iff_lock_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_lockout),
        bhav_chunk(&helper_a),
    ]);
    let iff_lock_b = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_lockout),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_lock_a, &iff_lock_b, &beh_iff_opts())
            .expect("lockout data read")
            .verdict(),
        IffVerdict::Different,
        "my.data[25] (LOCKOUT) resolution wakes the object and can fault -> must pin temps"
    );

    // 2. Caller reads an UNWRITTEN local (`local[0] += 1` without initializing `local[0]`):
    //    `check_local(0)` (`memory.rs:774`) can fault on a stale host pointer -> must pin temps!
    let caller_uninit_local = tree(
        4096,
        0,
        1,
        vec![
            call_tree(4097, 1, F),
            expr((LOCAL, 0), 3, (LIT, 1), T, ERR), // += 1 reads unwritten local[0]
        ],
    );
    let iff_uninit_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_uninit_local),
        bhav_chunk(&helper_a),
    ]);
    let iff_uninit_b = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_uninit_local),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_uninit_a, &iff_uninit_b, &beh_iff_opts())
            .expect("unwritten local RMW")
            .verdict(),
        IffVerdict::Different,
        "reading an unwritten local can fault in check_local -> must pin temps"
    );

    // 3. Caller initializes `local[0] := 1` (op 5) BEFORE `local[0] += 1` (op 3):
    //    `local[0]` is definitely written before being read, so neither node can fault. But the
    //    caller is `Main`, and a return from `Main` is fault 0x3e9
    //    (`sims-vm/src/tick/ticks.rs:47`): recovery then runs the object's Cancelled and Reset
    //    callbacks with its temps as their arguments, so `temp[0]` is live -> Different. The
    //    `check_local` property itself is covered in `sims-antics-verify` with a `TTAB` action
    //    as the caller (`live_out_audit::a_written_local_cannot_fault_after_a_call`).
    let caller_init_local = tree(
        4096,
        0,
        1,
        vec![
            call_tree(4097, 1, F),
            expr((LOCAL, 0), SET, (LIT, 1), 2, ERR),
            expr((LOCAL, 0), 3, (LIT, 1), T, ERR),
        ],
    );
    let iff_init_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&caller_init_local),
        bhav_chunk(&helper_a),
    ]);
    let iff_init_b = build_iff(vec![
        objd,
        bhav_chunk(&caller_init_local),
        bhav_chunk(&helper_b),
    ]);
    assert_eq!(
        check_iff_equivalent(&iff_init_a, &iff_init_b, &beh_iff_opts())
            .expect("initialized local RMW")
            .verdict(),
        IffVerdict::Different,
        "a return from Main is fault 0x3e9, whose recovery observes every temp"
    );
}

#[test]
fn iff_round1_review_soundness_regressions() {
    const PARAM: u8 = 9;
    let helper_a = tree(4098, 0, 0, vec![expr((TEMP, 7), SET, (LIT, 1), T, ERR)]);
    let helper_b = tree(4098, 0, 0, vec![expr((TEMP, 7), SET, (LIT, 2), T, ERR)]);

    // H1: Format 0x8001 caps args at 4 (`frame_dims`). A 0x8001 caller declaring header
    // `args = 6` that reads `param[5]` after calling helper 4098 WILL fault (native 0x8)
    // and observe `temp[7]`! Must reject (`Different`), not `Equivalent`.
    {
        let main_t = tree(4096, 0, 0, vec![call_tree(4097, T, F)]);
        let mut caller_8001 = tree(
            4097,
            6,
            0,
            vec![
                call_tree(4098, 1, F),
                expr((TEMP, 0), SET, (PARAM, 5), T, ERR),
            ],
        );
        caller_8001.format = 0x8001;
        let objd = objd_chunk(16401, 4096, 0, 8);
        let iff_a = build_iff(vec![
            objd.clone(),
            bhav_chunk(&main_t),
            bhav_chunk(&caller_8001),
            bhav_chunk(&helper_a),
        ]);
        let iff_b = build_iff(vec![
            objd,
            bhav_chunk(&main_t),
            bhav_chunk(&caller_8001),
            bhav_chunk(&helper_b),
        ]);
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
                .expect("H1 0x8001 param[5] fault")
                .verdict(),
            IffVerdict::Different,
            "H1: 0x8001 tree reading param[5] faults and observes callee's temp[7]"
        );
    }

    // H2: A semi-global tree calling private tree P (4098) and reading temp[7] afterward
    // must keep P pinned to 0xFF BOTH without `--semiglobal` (unaudited library scope)
    // AND with `--semiglobal` (audited library records `called_private_ids` containing 4098).
    {
        let main_t = tree(
            4096,
            0,
            0,
            vec![
                call_tree(4098, 1, F),
                expr((TEMP, 7), SET, (LIT, 0), 2, ERR),
                call_tree(8192, T, F),
            ],
        );
        let objd = objd_chunk(16402, 4096, 0, 8);
        let mut h_a = helper_a.clone();
        let mut h_b = helper_b.clone();
        h_a.label.clear();
        h_b.label.clear();
        let iff_a = build_iff(vec![objd.clone(), bhav_chunk(&main_t), bhav_chunk(&h_a)]);
        let iff_b = build_iff(vec![objd, bhav_chunk(&main_t), bhav_chunk(&h_b)]);

        // Without semi-global audit: must reject!
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
                .expect("H2 without semiglobal")
                .verdict(),
            IffVerdict::Different,
            "H2: calling unaudited semi-global must conservatively pin private trees"
        );

        // With semi-global that calls 4098 and reads temp[7]: must STILL reject!
        let semi_calls_p = build_iff(vec![bhav_chunk(&tree(
            8192,
            0,
            0,
            vec![call_tree(4098, 1, F), expr((TEMP, 7), EQ, (LIT, 1), T, F)],
        ))]);
        let mut opts_semi = beh_iff_opts();
        opts_semi.extra_arities = BTreeMap::from([(8192, 0)]);
        opts_semi.extra_temp_effects = library_temp_effects_from_iff(
            &semi_calls_p,
            &opts_semi.extra_arities,
            &BTreeMap::new(),
            false,
        )
        .expect("semi effects");
        opts_semi.library_private_callers =
            library_private_callers_from_iff(&semi_calls_p, false).expect("semi audit");
        assert!(
            opts_semi
                .library_private_callers
                .called_private_ids
                .contains(&4098)
        );
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &opts_semi)
                .expect("H2 with semiglobal calling 4098")
                .verdict(),
            IffVerdict::Different,
            "H2: audited semi-global calling private 4098 must pin 4098 to 0xFF"
        );

        // Positive control: audited semi-global that does NOT call 4098 and kills temp[7]
        // safely allows masking 4098's dead temp[7]!
        let semi_safe = build_iff(vec![bhav_chunk(&tree(
            8192,
            0,
            0,
            vec![expr((TEMP, 7), SET, (LIT, 9), T, ERR)],
        ))]);
        let mut opts_safe = beh_iff_opts();
        opts_safe.extra_arities = BTreeMap::from([(8192, 0)]);
        opts_safe.extra_temp_effects = library_temp_effects_from_iff(
            &semi_safe,
            &opts_safe.extra_arities,
            &BTreeMap::new(),
            false,
        )
        .expect("semi safe effects");
        opts_safe.library_private_callers =
            library_private_callers_from_iff(&semi_safe, false).expect("semi safe audit");
        let rep = check_iff_equivalent(&iff_a, &iff_b, &opts_safe).expect("H2 safe semi");
        assert_eq!(rep.verdict(), IffVerdict::Equivalent);
        // M1: assumption disclosure MUST appear even when BHAV #4098 has an empty label!
        assert!(
            rep.assumptions
                .iter()
                .any(|line| line.contains("BHAV #4098 dead live-out temp mask")),
            "M1: empty-label masked tree must still emit assumption line, got: {:?}",
            rep.assumptions
        );
    }

    // H3: TTAB guard (4097) paired with action (4098) reading temp[7] at entry.
    // Run-at-once runs the action BEFORE restoring temps (`in_way.rs:697-715`), so the
    // guard's live-out MUST include the action's live-in!
    {
        let guard_a = tree(4097, 0, 0, vec![expr((TEMP, 7), SET, (LIT, 1), T, ERR)]);
        let guard_b = tree(4097, 0, 0, vec![expr((TEMP, 7), SET, (LIT, 2), T, ERR)]);
        let action_reads_t7 = tree(4098, 0, 0, vec![expr((TEMP, 7), EQ, (LIT, 1), T, F)]);
        let main_noop = tree(4096, 0, 0, vec![expr((LIT, 1), EQ, (LIT, 1), T, F)]);
        let objd = objd_chunk(16403, 4096, 0, 8);
        let ttab = ttab_chunk(128, &[(4098, 4097)]);
        let iff_a = build_iff(vec![
            objd.clone(),
            ttab.clone(),
            bhav_chunk(&main_noop),
            bhav_chunk(&guard_a),
            bhav_chunk(&action_reads_t7),
        ]);
        let iff_b = build_iff(vec![
            objd,
            ttab,
            bhav_chunk(&main_noop),
            bhav_chunk(&guard_b),
            bhav_chunk(&action_reads_t7),
        ]);
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
                .expect("H3 TTAB guard->action")
                .verdict(),
            IffVerdict::Different,
            "H3: TTAB guard must preserve temp[7] read by its paired action"
        );
    }

    // H4: Kind-4 (indexed) tree calling helper 4098 and reading temp[7] afterward must pin
    // 4098 to 0xFF, BOTH when 4098 has only the kind-4 caller AND when Main also calls 4098.
    {
        let main_ignores = tree(
            4096,
            0,
            0,
            vec![
                call_tree(4098, 1, F),
                expr((TEMP, 7), SET, (LIT, 0), T, ERR),
            ],
        );
        let mut kind4_caller = tree(
            4097,
            1,
            0,
            vec![call_tree(4098, 1, F), expr((TEMP, 7), EQ, (LIT, 1), T, F)],
        );
        kind4_caller.kind = 4;
        let objd = objd_chunk(16404, 4096, 0, 8);
        let iff_a = build_iff(vec![
            objd.clone(),
            bhav_chunk(&main_ignores),
            bhav_chunk(&kind4_caller),
            bhav_chunk(&helper_a),
        ]);
        let iff_b = build_iff(vec![
            objd,
            bhav_chunk(&main_ignores),
            bhav_chunk(&kind4_caller),
            bhav_chunk(&helper_b),
        ]);
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
                .expect("H4 kind-4 caller")
                .verdict(),
            IffVerdict::Different,
            "H4: helper called by a kind-4 tree must stay pinned to 0xFF even if Main also calls it"
        );
    }

    // L2: Hard-coded engine tree name (`init visitor`) must stay pinned to 0xFF even when
    // also called locally from Main.
    {
        let main_ignores = tree(
            4096,
            0,
            0,
            vec![
                call_tree(4098, 1, F),
                expr((TEMP, 7), SET, (LIT, 0), T, ERR),
            ],
        );
        let mut init_a = helper_a;
        let mut init_b = helper_b;
        init_a.label = "Init Visitor".to_owned();
        init_b.label = "Init Visitor".to_owned();
        let objd = objd_chunk(16405, 4096, 0, 8);
        let iff_a = build_iff(vec![
            objd.clone(),
            bhav_chunk(&main_ignores),
            bhav_chunk(&init_a),
        ]);
        let iff_b = build_iff(vec![objd, bhav_chunk(&main_ignores), bhav_chunk(&init_b)]);
        assert_eq!(
            check_iff_equivalent(&iff_a, &iff_b, &beh_iff_opts())
                .expect("L2 engine tree name")
                .verdict(),
            IffVerdict::Different,
            "L2: engine-called tree name 'Init Visitor' must be pinned to 0xFF"
        );
    }
}

#[test]
fn iff_round2_review_deleted_library_chunks_still_pin_private_callees() {
    // Round 2 M1: `sims-vm/src/program.rs:661-672` loads every BHAV chunk regardless of
    // `DELETED`, and parses every `STR# 303` chunk regardless of `DELETED` (skipping a
    // deleted `STR#` only if parsing fails). Therefore `library_private_callers_from_iff`
    // MUST inspect `DELETED` library BHAVs and `DELETED` global `STR# 303` chunks!
    let main_t = tree(
        4096,
        0,
        0,
        vec![
            call_tree(4097, 1, F),
            expr((TEMP, 0), SET, (LIT, 0), T, ERR),
        ],
    );
    let helper_a = tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 1), T, ERR)]);
    let helper_b = tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 2), T, ERR)]);
    let caller_of_global = tree(4098, 0, 0, vec![call_tree(300, T, F)]);
    let objd = objd_chunk(16406, 4096, 0, 8);
    let iff_a = build_iff(vec![
        objd.clone(),
        bhav_chunk(&main_t),
        bhav_chunk(&helper_a),
        bhav_chunk(&caller_of_global),
    ]);
    let iff_b = build_iff(vec![
        objd,
        bhav_chunk(&main_t),
        bhav_chunk(&helper_b),
        bhav_chunk(&caller_of_global),
    ]);

    // 1. Deleted global BHAV #300 calling private #4097 and reading temp[0].
    let mut del_global_bhav = bhav_chunk(&tree(
        300,
        0,
        0,
        vec![call_tree(4097, 1, F), expr((TEMP, 0), EQ, (LIT, 1), T, F)],
    ));
    del_global_bhav.flags |= DELETED;
    let global_del_iff = build_iff(vec![del_global_bhav]);
    let mut opts = beh_iff_opts();
    opts.extra_arities = BTreeMap::from([(300, 0)]);
    opts.library_private_callers =
        library_private_callers_from_iff(&global_del_iff, true).expect("audit deleted global");
    assert!(
        opts.library_private_callers
            .called_private_ids
            .contains(&4097),
        "deleted global BHAV must still report its private callees"
    );
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts)
            .expect("R2 M1 deleted global BHAV")
            .verdict(),
        IffVerdict::Different,
        "R2 M1: deleted global BHAV calling #4097 must pin #4097 to 0xFF"
    );

    // 2. Deleted global STR# 303 naming #4097's label (`SynthTree4097`).
    let mut del_str303 = str_chunk(303, &["SynthTree4097"]);
    del_str303.flags |= DELETED;
    let global_str_iff = build_iff(vec![
        bhav_chunk(&tree(300, 0, 0, vec![expr((LIT, 1), EQ, (LIT, 1), T, F)])),
        del_str303,
    ]);
    let mut opts_str = beh_iff_opts();
    opts_str.extra_arities = BTreeMap::from([(300, 0)]);
    opts_str.library_private_callers =
        library_private_callers_from_iff(&global_str_iff, true).expect("audit deleted STR# 303");
    assert!(
        opts_str
            .library_private_callers
            .global_named_trees
            .contains("synthtree4097"),
        "deleted global STR# 303 must still record its tree names"
    );
    assert_eq!(
        check_iff_equivalent(&iff_a, &iff_b, &opts_str)
            .expect("R2 M1 deleted global STR# 303")
            .verdict(),
        IffVerdict::Different,
        "R2 M1: deleted global STR# 303 naming #4097 must pin #4097 to 0xFF"
    );
}
