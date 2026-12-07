//! The whole-file checker: BHAV bodies, reports, the `verify-equiv` CLI, tables and chunks.

use super::*;

fn fridge_files() -> (Vec<u8>, Vec<u8>) {
    let fridge = tree(4143, 0, 0, vec![expr((ATTR, 0), GT, (ATTR, 0), T, T)]);
    let high_level = air(r#"tree 4143 "CT - Is Fridge" { return true; }"#, 4143);
    let a = write_iff(&[
        bhav_chunk(&fridge, "CT - Is Fridge"),
        str_chunk(128, &[("alpha", "first"), ("beta", "")]),
    ])
    .expect("write A");
    let b = write_iff(&[
        bhav_chunk(&high_level, "CT - Is Fridge"),
        str_chunk(128, &[("alpha", "first"), ("beta", "")]),
    ])
    .expect("write B");
    (a, b)
}

#[test]
fn whole_file_mode_compares_bhav_bodies() {
    let (a, b) = fridge_files();
    // Strictly, the Fridge tree's final test leaves a different last result, which no
    // replay shows: undecided.
    let report = check_iff_equivalent(&a, &b, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Inconclusive, "{report:#?}");
    let opts = IffEquivOptions {
        live: ignoring_last_result(),
        ..IffEquivOptions::default()
    };
    let report = check_iff_equivalent(&a, &b, &opts).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Equivalent, "{report:#?}");
    let bhav = report
        .resources
        .iter()
        .find(|r| &r.tag == b"BHAV")
        .expect("BHAV report");
    assert!(
        matches!(&bhav.verdict, ResourceVerdict::Equivalent { how } if how.starts_with("live-output")),
        "{bhav:?}"
    );
    let strings = report
        .resources
        .iter()
        .find(|r| &r.tag == b"STR#")
        .expect("STR# report");
    assert_eq!(strings.verdict, ResourceVerdict::Identical);
}

#[test]
fn whole_file_reports_never_show_contents() {
    let (a, _) = fridge_files();
    let fridge = tree(4143, 0, 0, vec![expr((ATTR, 0), GT, (ATTR, 0), T, T)]);
    let b = write_iff(&[
        bhav_chunk(&fridge, "CT - Is Fridge"),
        str_chunk(128, &[("alpha", "first"), ("secret text", "")]),
    ])
    .expect("write B");
    let report = check_iff_equivalent(&a, &b, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Inconclusive);
    let text = format!("{report:?}");
    assert!(
        !text.contains("secret"),
        "report leaks string contents: {text}"
    );
    assert!(text.contains("STR# #128 has different contents"), "{text}");
}

#[test]
fn verify_equiv_cli_exit_codes() {
    let dir = scratch_dir("cli");
    let (a, b) = fridge_files();
    let path_a = dir.join("a.iff");
    let path_b = dir.join("b.iff");
    std::fs::write(&path_a, &a).unwrap();
    std::fs::write(&path_b, &b).unwrap();

    let out = cli()
        .arg("verify-equiv")
        .arg(&path_a)
        .arg(&path_b)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains("last branch result"), "{stdout}");
    let out = cli()
        .args(["verify-equiv", "--ignore-last-result"])
        .arg(&path_a)
        .arg(&path_b)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("EQUIVALENT: 2 resources"), "{stdout}");
    assert!(
        stdout.contains("BHAV #4143: equivalent (live-output"),
        "{stdout}"
    );

    // A different exit is exit code 1.
    let returns_false = air(r#"tree 4143 "X" { return false; }"#, 4143);
    let path_c = dir.join("c.iff");
    std::fs::write(
        &path_c,
        write_iff(&[
            bhav_chunk(&returns_false, "CT - Is Fridge"),
            str_chunk(128, &[("alpha", "first"), ("beta", "")]),
        ])
        .unwrap(),
    )
    .unwrap();
    let out = cli()
        .args(["verify-equiv", "--ignore-last-result"])
        .arg(&path_a)
        .arg(&path_c)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("BHAV #4143: DIFFERENT"), "{stdout}");

    // `my.attr[8]` without `--my-attributes` is inconclusive (exit 2), with it equivalent.
    let attr8 = tree(4143, 0, 0, vec![expr((ATTR, 8), EQ, (ATTR, 8), T, T)]);
    let path_d = dir.join("d.iff");
    std::fs::write(&path_d, write_iff(&[bhav_chunk(&attr8, "x")]).unwrap()).unwrap();
    let path_e = dir.join("e.iff");
    let high_level = air(r#"tree 4143 "X" { return true; }"#, 4143);
    std::fs::write(&path_e, write_iff(&[bhav_chunk(&high_level, "x")]).unwrap()).unwrap();
    let out = cli()
        .arg("verify-equiv")
        .arg(&path_d)
        .arg(&path_e)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let out = cli()
        .args(["verify-equiv", "--my-attributes", "9"])
        .arg(&path_d)
        .arg(&path_e)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );

    // `--tree` limits the comparison; usage errors are exit code 2.
    let out = cli()
        .args(["verify-equiv", "--ignore-last-result", "--tree", "4143"])
        .arg(&path_a)
        .arg(&path_b)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    // The other resources stay in: the tree may read them.
    assert!(stdout.contains("EQUIVALENT: 2 resources"), "{stdout}");
    let out = cli().arg("verify-equiv").arg(&path_a).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

/// Frame storage is one word stack: a callee's frame starts after the caller's, so its
/// uninitialized locals come from wherever an earlier frame left words there. Trees
/// whose frames differ in size can hand their callees different locals, so a dead local
/// is only dead when nothing runs another tree.
#[test]
fn caller_frame_size_matters_when_calling_other_trees() {
    let call = prim(0x1000, [0; 8], T, F);
    let more_locals = tree(4096, 0, 4, vec![call.clone()]);
    let fewer_locals = tree(4096, 0, 0, vec![call]);
    let ctx = LiveContext {
        callee_arities: Some([(0x1000, 0)].into_iter().collect()),
        ..LiveContext::default()
    };
    assert_inconclusive(&live_with(
        &more_locals,
        &fewer_locals,
        &ctx,
        &LiveOptions::default(),
    ));
    let (_, combined) = check_bhav_equivalent_combined(
        &more_locals,
        &ctx,
        &fewer_locals,
        &ctx,
        &EquivOptions::default(),
        &LiveOptions::default(),
    );
    assert_inconclusive(&combined);

    // Without calls the frame size shows only in what the frame leaves behind.
    let no_call_more = tree(4096, 0, 4, vec![expr((TEMP, 0), SET, (LIT, 1), T, ERR)]);
    let no_call_fewer = tree(4096, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 1), T, ERR)]);
    assert_inconclusive(&live(&no_call_more, &no_call_fewer));
    let ignoring = LiveOptions {
        observe_frame_residue: false,
        ..LiveOptions::default()
    };
    // A frame with no word at all still shows: Create New Object Instance writes into
    // the first word of the new object's bottom frame and fails when there is none.
    assert_inconclusive(&live_with(
        &no_call_more,
        &no_call_fewer,
        &LiveContext::default(),
        &ignoring,
    ));
    let no_call_one = tree(4096, 0, 1, vec![expr((TEMP, 0), SET, (LIT, 1), T, ERR)]);
    assert_equivalent(&live_with(
        &no_call_more,
        &no_call_one,
        &LiveContext::default(),
        &ignoring,
    ));
}

/// Branch targets 251 and 252 are invalid whatever the tree's length (native 0x44c).
#[test]
fn invalid_branch_targets_trap() {
    let mut nodes = vec![expr((LIT, 0), EQ, (LIT, 0), 251, 251)];
    nodes.extend((1..=251).map(|_| expr((LIT, 0), EQ, (LIT, 0), T, T)));
    let jumps_far = tree(4096, 0, 0, nodes);
    let returns = tree(4096, 0, 0, vec![expr((LIT, 0), EQ, (LIT, 0), T, T)]);
    // A trap makes the pair undecided (the replay counts only runs that return).
    match live(&jumps_far, &returns) {
        EquivResult::Inconclusive { reason } => {
            assert!(reason.contains("0x44c"), "{reason}");
        }
        other => panic!("expected Inconclusive, got {other:?}"),
    }
    let ctx = LiveContext::default();
    let (_, combined) = check_bhav_equivalent_combined(
        &jumps_far,
        &ctx,
        &returns,
        &ctx,
        &EquivOptions::default(),
        &LiveOptions::default(),
    );
    assert_inconclusive(&combined);
}

/// A local the tree has not written may hold half of a pointer an earlier frame left,
/// and reading it can fail (`interpreter.rs:1277`), so it is not a dead read.
#[test]
fn reading_an_unwritten_local_is_not_dead() {
    let reads = tree(4096, 0, 1, vec![expr((LOCAL, 0), EQ, (LOCAL, 0), T, T)]);
    let returns = tree(4096, 0, 1, vec![expr((LIT, 0), EQ, (LIT, 0), T, T)]);
    assert_inconclusive(&live(&reads, &returns));

    let write_first = |test: Instruction| {
        tree(
            4096,
            0,
            1,
            vec![expr((LOCAL, 0), SET, (LIT, 1), 1, ERR), test],
        )
    };
    assert_equivalent(&live(
        &write_first(expr((LOCAL, 0), EQ, (LOCAL, 0), T, T)),
        &write_first(expr((LIT, 0), EQ, (LIT, 0), T, T)),
    ));
}

/// Random succeeds or traps; it never takes its false branch.
#[test]
fn random_never_takes_its_false_branch() {
    let ops = [0, 0, 8, 0, 10, 0, 7, 0];
    let a = tree(4096, 0, 0, vec![prim(8, ops, T, F)]);
    let b = tree(4096, 0, 0, vec![prim(8, ops, T, T)]);
    assert_equivalent(&live(&a, &b));
}

/// A call whose target has different argument counts in the two files runs different
/// trees, so it cannot be matched.
#[test]
fn calls_to_trees_with_different_arities_are_inconclusive() {
    let call = tree(4096, 0, 0, vec![prim(0x1000, [0xFF; 8], T, F)]);
    let ctx = |arity| LiveContext {
        callee_arities: Some([(0x1000, arity)].into_iter().collect()),
        ..LiveContext::default()
    };
    let opts = LiveOptions::default();
    assert_inconclusive(&check_bhav_live_equivalent(
        &call,
        &ctx(1),
        &call,
        &ctx(2),
        &opts,
    ));
    let (_, combined) = check_bhav_equivalent_combined(
        &call,
        &ctx(1),
        &call,
        &ctx(2),
        &EquivOptions::default(),
        &opts,
    );
    assert_inconclusive(&combined);
}

/// Two trees reading tuning constants cannot be matched when their files' constants
/// differ: an unfolded read or a primitive would see different values.
#[test]
fn differing_constant_tables_are_inconclusive() {
    let reads_constant = tree(4096, 0, 0, vec![prim(23, [0, 0, 0, 0, 0, 0, 0, 0], T, T)]);
    let ctx = |value| LiveContext {
        local_bcons: Some([(4096, vec![value])].into_iter().collect()),
        ..LiveContext::default()
    };
    let (_, combined) = check_bhav_equivalent_combined(
        &reads_constant,
        &ctx(1),
        &reads_constant,
        &ctx(2),
        &EquivOptions::default(),
        &LiveOptions::default(),
    );
    assert_inconclusive(&combined);

    // Whole files: identical tree bytes against different constants, with `--tree`.
    let bcon = |value: i16| ChunkData {
        tag: *b"BCON",
        id: 4096,
        flags: 0x10,
        label: String::new(),
        data: [vec![1, 0], value.to_le_bytes().to_vec()].concat(),
    };
    let file = |value| write_iff(&[bhav_chunk(&reads_constant, "T"), bcon(value)]).expect("write");
    let opts = IffEquivOptions {
        tree: Some(4096),
        ..IffEquivOptions::default()
    };
    // Only BHAV bodies may differ, with `--tree` too: a changed constant table is
    // outside the precondition.
    for opts in [opts, IffEquivOptions::default()] {
        let report = check_iff_equivalent(&file(1), &file(2), &opts).expect("check");
        assert_eq!(report.verdict(), IffVerdict::Inconclusive, "{report:#?}");
        assert!(
            report
                .file_problems
                .iter()
                .any(|p| p.contains("BCON #4096 has different contents")),
            "{report:#?}"
        );
    }
}

/// Run Tree By Name finds trees by chunk label, so a renamed tree is outside the
/// precondition (only BHAV bodies may differ).
#[test]
fn bhav_labels_are_lookup_keys() {
    let t = tree(4096, 0, 0, vec![expr((LIT, 0), EQ, (LIT, 0), T, T)]);
    let a = write_iff(&[bhav_chunk(&t, "Old")]).expect("write");
    let b = write_iff(&[bhav_chunk(&t, "New")]).expect("write");
    let report = check_iff_equivalent(&a, &b, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Inconclusive, "{report:#?}");
    assert!(format!("{report:?}").contains("label"));
}

/// Every chunk that is not a `BHAV` must be byte-identical, in the same place, with the
/// same label and flags: string tables that load the same (a comment-only change, a
/// different layout) are still outside the precondition.
#[test]
fn non_bhav_chunks_must_be_identical() {
    let t = tree(4096, 0, 0, vec![expr((LIT, 0), EQ, (LIT, 0), T, T)]);
    let check = |a: &[ChunkData], b: &[ChunkData]| {
        let report = check_iff_equivalent(
            &write_iff(a).expect("write"),
            &write_iff(b).expect("write"),
            &IffEquivOptions::default(),
        )
        .expect("check");
        (report.verdict(), report.file_problems.join("; "))
    };
    let strings = str_chunk(128, &[("fo", "")]);
    let commented = str_chunk(128, &[("fo", "note")]);
    let mac = ChunkData {
        data: vec![1, 0, 2, b'f', b'o'],
        ..strings.clone()
    };
    let base = [bhav_chunk(&t, "T"), strings.clone()];
    assert_eq!(check(&base, &base).0, IffVerdict::Equivalent);
    for (other, expect) in [
        (
            vec![bhav_chunk(&t, "T"), commented],
            "STR# #128 has different contents",
        ),
        (
            vec![bhav_chunk(&t, "T"), mac],
            "STR# #128 has different contents",
        ),
        (
            vec![strings.clone(), bhav_chunk(&t, "T")],
            "chunk 0 is BHAV #4096 in A but STR# #128 in B",
        ),
        (
            vec![
                bhav_chunk(&t, "T"),
                ChunkData {
                    label: "renamed".to_owned(),
                    ..strings.clone()
                },
            ],
            "STR# #128 has different labels",
        ),
        (
            vec![
                bhav_chunk(&t, "T"),
                ChunkData {
                    flags: 0,
                    ..strings.clone()
                },
            ],
            "STR# #128 has different header flags",
        ),
        (
            vec![bhav_chunk(&t, "T"), strings.clone(), str_chunk(129, &[])],
            "different chunk layouts",
        ),
    ] {
        let (verdict, problems) = check(&base, &other);
        assert_eq!(verdict, IffVerdict::Inconclusive, "{problems}");
        assert!(problems.contains(expect), "{problems}");
    }
}

/// An unusable resource map means the compared chunks may not be the ones the game
/// loads, so even a difference is only inconclusive.
#[test]
fn file_problems_take_precedence() {
    let report = IffEquivReport {
        resources: vec![ResourceReport {
            tag: *b"BHAV",
            id: 4096,
            verdict: ResourceVerdict::Different {
                why: "x".to_owned(),
            },
            notes: Vec::new(),
        }],
        file_problems: vec!["map".to_owned()],
        assumptions: Vec::new(),
        equivalent_modulo: None,
    };
    assert_eq!(report.verdict(), IffVerdict::Inconclusive);
}

/// Counterexample text stays short when terms share subterms (doubling 40 times).
#[test]
fn deep_terms_are_described_briefly() {
    let doubling = |times: usize| {
        let mut nodes = vec![expr((TEMP, 0), SET, (PARAM, 0), 1, ERR)];
        for i in 0..times {
            nodes.push(expr((TEMP, 0), ADD, (TEMP, 0), (i + 2) as u8, ERR));
        }
        let last = nodes.len() - 1;
        nodes[last].on_true = T;
        tree(4096, 1, 0, nodes)
    };
    let result = live(&doubling(40), &doubling(41));
    let text = format!("{result:?}");
    assert!(text.len() < 4000, "{} bytes", text.len());
}
