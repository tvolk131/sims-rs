//! `verify-equiv` exit codes, `--ignore-last-result`, `--my-attributes` and `--tree`.

use super::*;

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
