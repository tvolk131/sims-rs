//! `equiv`: a single copy of the tree, and the trees it calls.

use super::*;

/// `equiv` refuses an IFF whose target tree is not the only chunk of its type and ID.
#[test]
fn equiv_requires_a_single_copy() {
    let dir = scratch_dir("equiv-dup");
    let source = dir.join("a.antics");
    std::fs::write(&source, "tree 4096 \"X\" { return true; }\n").unwrap();
    let t = tree(4096, 0, 0, vec![expr((LIT, 0), EQ, (LIT, 0), T, T)]);
    let f = tree(4096, 0, 0, vec![expr((LIT, 0), EQ, (LIT, 0), F, F)]);
    let iff = dir.join("b.iff");
    std::fs::write(
        &iff,
        write_iff(&[bhav_chunk(&t, "X"), bhav_chunk(&f, "X")]).unwrap(),
    )
    .unwrap();
    let out = cli()
        .arg("equiv")
        .arg(&source)
        .arg(&iff)
        .args(["--tree", "4096"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(
        stderr.contains("INCONCLUSIVE") && stderr.contains("more than one chunk"),
        "{stderr}"
    );
}

/// `equiv` trusts a call only as far as the callee: the same tree calling a 4097 that
/// returns true in the source but false in the IFF is undecided, while a callee that
/// is the same bytes, or proven equivalent, keeps the proof.
#[test]
fn equiv_checks_the_trees_a_tree_calls() {
    let dir = scratch_dir("equiv-callee");
    let source = dir.join("a.antics");
    let main = r#"tree 4096 "Main" { if call 4097(temps) { return true; } return false; }"#;
    std::fs::write(
        &source,
        format!("{main}\ntree 4097 \"Callee\" {{ return true; }}\n"),
    )
    .unwrap();
    let root = air(main, 4096);
    let callee = |instructions| tree(4097, 0, 0, instructions);
    let run = |callee: &BhavChunk| {
        let iff = dir.join("b.iff");
        std::fs::write(
            &iff,
            write_iff(&[bhav_chunk(&root, "Main"), bhav_chunk(callee, "Callee")]).unwrap(),
        )
        .unwrap();
        let out = cli()
            .arg("equiv")
            .arg(&source)
            .arg(&iff)
            .args(["--tree", "4096"])
            .output()
            .unwrap();
        (
            out.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        )
    };
    let returns = |target| expr((LIT, 0), EQ, (LIT, 0), target, target);
    let (ok, text) = run(&callee(vec![returns(F)]));
    assert!(
        !ok && text.contains("INCONCLUSIVE") && text.contains("tree #4097"),
        "{text}"
    );
    // The same callee, and one that returns true after a dummy node.
    let same = air(r#"tree 4097 "Callee" { return true; }"#, 4097);
    let (ok, text) = run(&same);
    assert!(ok && text.contains("EQUIVALENT"), "{text}");
    let dummy = callee(vec![expr((ATTR, 0), GT, (ATTR, 0), 1, 1), returns(T)]);
    let (ok, text) = run(&dummy);
    assert!(ok && text.contains("EQUIVALENT"), "{text}");
}
