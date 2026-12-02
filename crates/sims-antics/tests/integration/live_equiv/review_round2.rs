//! Review round 2 regressions: combined checker, resource maps, malformed tables, arities.

use super::*;

// ---------------------------------------------------------------------------
// Review round 2 regressions
// ---------------------------------------------------------------------------

/// `local[0] == local[0]` reads a local the tree never wrote, which can fail in the VM
/// (`interpreter.rs:1277`); the combined checker must not take lockstep's folded proof.
#[test]
fn combined_checker_keeps_unwritten_local_reads() {
    let reads = tree(4096, 0, 1, vec![expr((LOCAL, 0), EQ, (LOCAL, 0), T, T)]);
    let literal = tree(4096, 0, 1, vec![expr((LIT, 0), EQ, (LIT, 0), T, T)]);
    let ctx = LiveContext::default();
    let (method, result) = check_bhav_equivalent_combined(
        &reads,
        &ctx,
        &literal,
        &ctx,
        &EquivOptions::default(),
        &LiveOptions::default(),
    );
    assert_eq!(method, EquivMethod::LiveOutput);
    assert_inconclusive(&result);

    // A local written before it is read keeps the lockstep proof.
    let written = tree(
        4096,
        0,
        1,
        vec![
            expr((LOCAL, 0), SET, (LIT, 3), 1, ERR),
            expr((TEMP, 0), SET, (LOCAL, 0), T, ERR),
        ],
    );
    let (method, result) = check_bhav_equivalent_combined(
        &written,
        &ctx,
        &written,
        &ctx,
        &EquivOptions::default(),
        &LiveOptions::default(),
    );
    assert_eq!(method, EquivMethod::Lockstep);
    assert_equivalent(&result);
}

/// The live checker alone also refuses trees whose constant tables differ.
#[test]
fn live_checker_checks_constant_tables() {
    // Random Number with its range in BCON 4096 entry 0 (scope 26).
    let random = tree(
        4096,
        0,
        0,
        vec![prim(8, [0, 0, TEMP, 0, 0, 0, 26, 0], T, T)],
    );
    let ctx = |value| LiveContext {
        local_bcons: Some([(4096, vec![value])].into_iter().collect()),
        ..LiveContext::default()
    };
    assert_inconclusive(&check_bhav_live_equivalent(
        &random,
        &ctx(0),
        &random,
        &ctx(1),
        &LiveOptions::default(),
    ));
}

/// A resource map that picks the first of two same-id chunks, while `sims-vm` keeps
/// the last (`program.rs:601`): undecided.
#[test]
fn resource_map_and_file_order_disagree() {
    let t = tree(4096, 0, 0, vec![prim(23, [0; 8], T, T)]);
    let bcon = |value: i16| ChunkData {
        tag: *b"BCON",
        id: 4096,
        flags: 0x10,
        label: String::new(),
        data: [vec![1, 0], value.to_le_bytes().to_vec()].concat(),
    };
    let a = write_with_map(&[bhav_chunk(&t, "T"), bcon(1), bcon(1)], &[0, 1]);
    let b = write_with_map(&[bhav_chunk(&t, "T"), bcon(1), bcon(2)], &[0, 1]);
    let parsed = sims_formats::iff::Iff::parse(b.clone()).expect("parse");
    assert!(parsed.map_error().is_none());
    assert_eq!(
        parsed.data(parsed.get(b"BCON", 4096).expect("mapped")),
        bcon(1).data.as_slice(),
        "the map selects the first copy"
    );
    let report = check_iff_equivalent(&a, &b, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Inconclusive, "{report:#?}");
}

/// `sims-vm` parses every copy of a chunk, so a malformed copy before the one kept can
/// stop the load: duplicates that differ between the files are undecided.
#[test]
fn malformed_duplicates_are_inconclusive() {
    let t = tree(4096, 0, 0, vec![prim(23, [0; 8], T, T)]);
    let bcon = |data: Vec<u8>| ChunkData {
        tag: *b"BCON",
        id: 4096,
        flags: 0x10,
        label: String::new(),
        data,
    };
    let valid = vec![1, 0, 1, 0];
    let a = write_iff(&[bhav_chunk(&t, "T"), bcon(vec![9]), bcon(valid.clone())]).expect("w");
    let b = write_iff(&[bhav_chunk(&t, "T"), bcon(valid.clone())]).expect("w");
    let report = check_iff_equivalent(&a, &b, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Inconclusive, "{report:#?}");
    // Even the same copies in both files: a file with two chunks of one type and ID is
    // outside the precondition.
    let report = check_iff_equivalent(&a, &a, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Inconclusive, "{report:#?}");
    assert!(
        report
            .file_problems
            .iter()
            .any(|p| p.contains("more than one chunk of the same type and ID")),
        "{report:#?}"
    );
}

/// `sims-vm` reads a version-0 `STR#` #303 for Run Tree By Name, which the original
/// loader reads as empty: the two readings disagree, so the result is undecided.
#[test]
fn tree_name_tables_follow_both_readers() {
    let names = |name: &[u8]| ChunkData {
        tag: *b"STR#",
        id: 303,
        flags: 0x10,
        label: String::new(),
        data: [vec![0, 0, 1, 0, name.len() as u8], name.to_vec()].concat(),
    };
    let a = write_iff(&[names(b"Alpha")]).expect("write");
    let b = write_iff(&[names(b"Beta")]).expect("write");
    let report = check_iff_equivalent(&a, &b, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Inconclusive, "{report:#?}");
    // So is any other table: primitives read them too (Change Suit, `change_suit.rs:137`).
    let other = |name: &[u8]| ChunkData {
        id: 304,
        ..names(name)
    };
    let a = write_iff(&[other(b"Alpha")]).expect("write");
    let b = write_iff(&[other(b"Beta")]).expect("write");
    let report = check_iff_equivalent(&a, &b, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Inconclusive, "{report:#?}");

    // The other direction: a localized table that changes only a non-English entry
    // differs for the original's loader but not for `sims-vm`, which keeps language 1.
    let localized = |other: &[u8]| ChunkData {
        tag: *b"STR#",
        id: 303,
        flags: 0x10,
        label: String::new(),
        data: [
            vec![0xFD, 0xFF, 2, 0, 1, b'a', 0, 0, 2],
            other.to_vec(),
            vec![0, 0],
        ]
        .concat(),
    };
    let a = write_iff(&[localized(b"x")]).expect("write");
    let b = write_iff(&[localized(b"y")]).expect("write");
    let report = check_iff_equivalent(&a, &b, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Inconclusive, "{report:#?}");
}

/// Identical bytes load the same way in both files, even when they do not parse as a
/// string table: only the trees are compared.
#[test]
fn identical_malformed_string_tables_are_identical() {
    let bad = ChunkData {
        tag: *b"STR#",
        id: 128,
        flags: 0x10,
        label: String::new(),
        data: vec![0xFF],
    };
    let a = write_iff(&[bad]).expect("write");
    let report = check_iff_equivalent(&a, &a, &IffEquivOptions::default()).expect("check");
    assert_eq!(report.verdict(), IffVerdict::Equivalent, "{report:#?}");
}

/// A primitive both trees run may never succeed (a `Random` with a zero range always
/// fails), so different exits after it are not a proven difference.
#[test]
fn differences_after_a_shared_primitive_are_undecided() {
    let random = |exit| {
        tree(
            4096,
            0,
            0,
            vec![prim(8, [0, 0, TEMP, 0, 0, 0, LIT, 0], exit, exit)],
        )
    };
    assert_inconclusive(&live(&random(T), &random(F)));
}

/// Calls to trees with different argument counts that read their arguments inline
/// (more than four) are undecided, not different.
#[test]
fn inline_calls_with_different_arities_are_inconclusive() {
    let filler = expr((LIT, 0), EQ, (LIT, 0), T, T);
    let caller = tree(
        4096,
        0,
        0,
        // Not all-0xFF, so the arguments past the fourth are read inline from the
        // instructions that follow (10 or 12 bytes).
        vec![prim(0x1000, [0; 8], T, T), filler.clone(), filler.clone()],
    );
    let ctx = |arity| LiveContext {
        callee_arities: Some([(0x1000, arity)].into_iter().collect()),
        ..LiveContext::default()
    };
    assert_inconclusive(&check_bhav_live_equivalent(
        &caller,
        &ctx(5),
        &caller,
        &ctx(6),
        &LiveOptions::default(),
    ));
}

/// Kind-4 trees are entered at the clamped node, and a shorter tree's last node answers
/// the longer one's extra entries. An entry past node 250 faults at the clamped node, so
/// trees of different lengths past it fault at different nodes (undecided).
#[test]
fn kind4_entries_follow_the_clamp() {
    let node = |exit| expr((LIT, 0), EQ, (LIT, 0), exit, exit);
    let indexed = |nodes: Vec<Instruction>| BhavChunk {
        kind: 4,
        ..tree(4096, 0, 0, nodes)
    };
    let long_a = indexed(vec![node(T); 252]);
    let long_b = indexed(vec![node(T); 253]);
    assert_inconclusive(&live(&long_a, &long_b));
    let long_c = indexed([vec![node(T); 251], vec![node(F)]].concat());
    assert_equivalent(&live(&long_a, &long_c));

    let short = indexed(vec![node(T), node(T), node(F)]);
    let same = indexed(vec![node(T), node(T), node(F), node(F), node(F)]);
    assert_equivalent(&live(&short, &same));
    let differs = indexed(vec![node(T), node(T), node(F), node(T), node(F)]);
    match live(&short, &differs) {
        EquivResult::Counterexample { divergence, .. } => {
            assert!(divergence.contains("params [3]"), "{divergence}");
        }
        other => panic!("expected Counterexample, got {other:?}"),
    }
}

/// Scope 35 reads only ever give 0 or 1 (`memory.rs:542`), so a test against 2 that
/// would separate the trees has no witness.
#[test]
fn opaque_reads_are_not_free_inputs() {
    let a = tree(4096, 0, 0, vec![expr((35, 0), EQ, (LIT, 2), T, F)]);
    let b = tree(4096, 0, 0, vec![expr((35, 0), EQ, (LIT, 3), F, F)]);
    assert_inconclusive(&live(&a, &b));
}

/// A kind-4 entry is also `param[0]` (`interpreter.rs:964`): the second node of a
/// two-node tree runs only for entries of 1 and up.
#[test]
fn kind4_entry_is_the_first_parameter() {
    let indexed = |nodes: Vec<Instruction>| BhavChunk {
        kind: 4,
        ..tree(4096, 1, 0, nodes)
    };
    let one = indexed(vec![expr((LIT, 0), EQ, (LIT, 0), T, T)]);
    let two = indexed(vec![
        expr((LIT, 0), EQ, (LIT, 0), T, T),
        expr((PARAM, 0), 14, (LIT, 1), T, F),
    ]);
    assert_equivalent(&live(&one, &two));
    let three = indexed(vec![
        expr((LIT, 0), EQ, (LIT, 0), T, T),
        expr((PARAM, 0), 14, (LIT, 2), T, F),
    ]);
    assert_counterexample(&live(&one, &three));
}

/// Calls to the same tree with different operands and argument counts: the argument
/// count decides first, and only possibly.
#[test]
fn call_arity_is_checked_before_operands() {
    let filler = expr((LIT, 0), EQ, (LIT, 0), T, T);
    let caller = |ops: [u8; 8]| {
        tree(
            4096,
            0,
            0,
            vec![prim(0x1000, ops, T, T), filler.clone(), filler.clone()],
        )
    };
    let ctx = |arity| LiveContext {
        callee_arities: Some([(0x1000, arity)].into_iter().collect()),
        ..LiveContext::default()
    };
    match check_bhav_live_equivalent(
        &caller([0; 8]),
        &ctx(5),
        &caller([1, 0, 0, 0, 0, 0, 0, 0]),
        &ctx(6),
        &LiveOptions::default(),
    ) {
        EquivResult::Inconclusive { reason } => {
            assert!(reason.contains("argument counts"), "{reason}");
        }
        other => panic!("expected Inconclusive, got {other:?}"),
    }
}
