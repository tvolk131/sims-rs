//! `verify-equiv --param-domain`.

use super::*;

#[test]
fn verify_equiv_cli_param_domains() {
    let dir = scratch_dir("domains");
    let (a, b) = domain_files(literal_call(2));
    let (path_a, path_b) = (dir.join("a.iff"), dir.join("b.iff"));
    std::fs::write(&path_a, a).unwrap();
    std::fs::write(&path_b, b).unwrap();
    let run = |flags: &[&str]| {
        let out = cli()
            .arg("verify-equiv")
            .args(flags)
            .arg(&path_a)
            .arg(&path_b)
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
    let (code, text) = run(&[]);
    assert_eq!(code, Some(1), "{text}");
    assert!(!text.contains("ASSUM"), "{text}");
    let (code, text) = run(&["--param-domain", "4097:0=0..=3"]);
    assert_eq!(code, Some(0), "{text}");
    for line in [
        "ASSUMING parameter domains",
        "ASSUME: BHAV #4097 param[0] in {0..=3} (--param-domain 4097:0=0..=3)",
        "ASSUME: BHAV #4097 param[0] in {0..=3}: applied",
        "ASSUME: BHAV #4097 callers in the files: 2 discharged",
    ] {
        assert!(text.contains(line), "missing {line:?}:\n{text}");
    }
    // Behavioral mode takes domains too; a value that differs inside one does not hide.
    let (code, text) = run(&["--behavioral", "--param-domain", "0x1001:0=0..=3"]);
    assert_eq!(code, Some(0), "{text}");
    let (code, text) = run(&["--behavioral", "--param-domain", "4097:0=0..=3,6"]);
    assert_eq!(code, Some(1), "{text}");
    // Conflicting or malformed domains are errors.
    let (code, text) = run(&["--param-domain", "4097:0=1", "--param-domain", "4097:0=2"]);
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains("is assumed both in"), "{text}");
    for bad in [
        "4097=1",
        "4097:0=",
        "4097:0=3..=1",
        "4097:x=1",
        "4097:0=0..3",
    ] {
        let (code, text) = run(&["--param-domain", bad]);
        assert_eq!(code, Some(2), "{bad}: {text}");
    }
}
