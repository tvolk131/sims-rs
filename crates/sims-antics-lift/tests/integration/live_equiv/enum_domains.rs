//! `verify-equiv --v2-enum-domains`: assumed enum domains and their labels.

use super::*;

/// A rewrite with a bug on a valid variant, `Meal::Pie`.
const BUGGY_BODY: &str = "
        self.served = count;
        if meal == Meal::Pie {
            self.served = 98;
        }";

#[test]
fn verify_equiv_cli_v2_enum_domains() {
    let dir = scratch_dir("enum-cli");
    let (source, original) = enum_object(&dir, "original", DEFENSIVE_BODY);
    let (_, plain) = enum_object(&dir, "plain", PLAIN_BODY);
    let (_, buggy) = enum_object(&dir, "buggy", BUGGY_BODY);
    let run = |b: &std::path::Path, flags: &[&std::ffi::OsStr]| {
        let out = cli()
            .arg("verify-equiv")
            .args(flags)
            .arg(&original)
            .arg(b)
            .output()
            .unwrap();
        (
            out.status.code(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        )
    };
    // The rewrite runs fewer `Expression` nodes, so the scratch pointer is not observed.
    let flag = [
        std::ffi::OsStr::new("--ignore-scratch-pointer"),
        std::ffi::OsStr::new("--v2-enum-domains"),
        source.as_os_str(),
    ];
    // Unconditionally the dropped fallback is a difference (`meal = 2`), which the
    // checker does not prove equivalent.
    let (code, text) = run(&plain, &flag[..1]);
    assert_ne!(code, Some(0), "{text}");
    assert!(!text.contains("ASSUM"), "{text}");
    // Assuming `meal` is a `Meal`, the rewrite is equivalent, and the run says so.
    let (code, text) = run(&plain, &flag);
    assert_eq!(code, Some(0), "{text}");
    for line in [
        "ASSUMING parameter domains",
        "ASSUME: BHAV #4098 param[0] in {0..=1,3} (",
        ": tree serve parameter meal: Meal)",
        "ASSUME: BHAV #4098 callers in the files: 2 discharged, 0 not discharged, 0 violating",
        "BHAV #4098: equivalent (live-output",
        "assuming param[0] in {0..=1,3}",
    ] {
        assert!(text.contains(line), "missing {line:?}:\n{text}");
    }
    // A bug on a valid variant is still a counterexample, in both modes.
    for behavioral in [false, true] {
        let mut flags = flag.to_vec();
        if behavioral {
            flags.push(std::ffi::OsStr::new("--behavioral"));
        }
        let (code, text) = run(&buggy, &flags);
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains("BHAV #4098: DIFFERENT"), "{text}");
    }
}

/// A v2 domain applies to a BHAV only when both files give it the source's label.
#[test]
fn verify_equiv_cli_v2_enum_domains_check_labels() {
    let dir = scratch_dir("enum-labels");
    let (source, original) = enum_object(&dir, "original", DEFENSIVE_BODY);
    let relabeled_source = dir.join("relabeled.antics");
    std::fs::write(
        &relabeled_source,
        ENUM_OBJECT
            .replace("BODY", PLAIN_BODY.trim_start())
            .replace("#[bhav(label = \"Serve\")]", "#[bhav(label = \"Reset\")]"),
    )
    .unwrap();
    let relabeled = dir.join("relabeled.iff");
    std::fs::write(
        &relabeled,
        sims_antics::compile_v2_object_file(&relabeled_source, None)
            .expect("compile v2")
            .iff_bytes,
    )
    .unwrap();
    let out = cli()
        .arg("verify-equiv")
        .arg("--v2-enum-domains")
        .arg(&source)
        .arg("--ignore-scratch-pointer")
        .arg(&original)
        .arg(&relabeled)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(2), "{text}");
    assert!(
        text.contains("lowers to BHAV #4098") && text.contains("labeled \"Reset\""),
        "{text}"
    );
    // Another object that gives the same BHAV the same label is not the source's object.
    let other_source = dir.join("other.antics");
    std::fs::write(
        &other_source,
        ENUM_OBJECT
            .replace("BODY", PLAIN_BODY.trim_start())
            .replace("0x7F53_0001", "0x7F53_0077"),
    )
    .unwrap();
    let other = dir.join("other.iff");
    std::fs::write(
        &other,
        sims_antics::compile_v2_object_file(&other_source, None)
            .expect("compile v2")
            .iff_bytes,
    )
    .unwrap();
    let out = cli()
        .arg("verify-equiv")
        .arg("--v2-enum-domains")
        .arg(&source)
        .arg(&other)
        .arg(&other)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(2), "{text}");
    assert!(text.contains("(GUID 0x7F530001) is not in"), "{text}");
}
