//! Report counts, the `open-pack` specs, and running without `vm-replay`.

use super::*;

#[test]
fn reports_count_cases() {
    let r = FileReport {
        path: "x".into(),
        cases: vec![
            CaseReport {
                name: "a".into(),
                assumptions: vec![],
                failures: vec![],
            },
            CaseReport {
                name: "b".into(),
                assumptions: vec![],
                failures: vec!["attrs.0: expected 1, got 2".into()],
            },
        ],
    };
    assert_eq!(r.passed(), 1);
    assert_eq!(r.failed(), 1);
    assert!(r.cases[0].passed());
    assert!(!r.cases[1].passed());
}

#[test]
fn collects_the_open_pack_specs_sorted() {
    let files = collect_test_files(&open_pack().join("tests")).unwrap();
    assert!(files.len() >= 4, "{files:?}");
    assert!(files.windows(2).all(|w| w[0] < w[1]));
    assert!(
        files
            .iter()
            .all(|f| f.to_string_lossy().ends_with(".test.toml"))
    );
    // A file is taken as it is.
    let one = collect_test_files(&files[0]).unwrap();
    assert_eq!(one, vec![files[0].clone()]);
    assert!(collect_test_files(&open_pack().join("no-such-dir")).is_err());
}

#[test]
fn every_open_pack_spec_parses() {
    for f in collect_test_files(&open_pack().join("tests")).unwrap() {
        let spec = TestFile::read(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        assert!(!spec.cases.is_empty());
    }
}

#[cfg(not(feature = "vm-replay"))]
#[test]
fn running_needs_vm_replay() {
    assert!(!can_run());
    let f = parse_ok(&one("tree = 1"));
    let e = run_test_file(&f, Path::new("x.test.toml")).unwrap_err();
    assert!(e.to_string().contains("vm-replay"), "{e}");
}
