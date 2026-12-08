//! `sims-antics check-corpus` against the four per-file commands it stands for: `check`,
//! `fmt --check`, `lint` and `lint --fix --dry-run`, each run on each file alone.

use crate::common::assert_contains_all;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn sims_antics(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .args(args)
        .output()
        .expect("run sims-antics")
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("check_corpus_cli")
        .join(name);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

/// An object whose one tree has `body`.
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct Probe {{\n    level: i16,\n}}\n\nimpl Object for Probe {{\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E00_0301;\n}}\n\nimpl Probe {{\n    #[bhav(id = 4300)]\n    fn probe(&mut self) {{\n{body}\n    }}\n}}\n"
    )
}

/// The corpus: one file passing every check and one failing each.
fn write_corpus(dir: &Path) -> Vec<(&'static str, PathBuf)> {
    let files = [
        ("good", object("        self.level = 1;")),
        ("unformatted", object("        self.level  =  1;")),
        ("check", object("        self.level = nowhere;")),
        ("lint", object("        temp[0] = 1;")),
        (
            "fix",
            object(
                "        while true {\n            self.level = 1;\n            idle(1);\n        }",
            ),
        ),
        // Not v2 (`check` reads it as `.air`, `lint` skips it), but `fmt` formats it.
        ("not_v2", "    // comment\n".to_owned()),
    ];
    files
        .into_iter()
        .map(|(name, text)| {
            let path = dir.join(format!("{name}.antics"));
            std::fs::write(&path, text).expect("write corpus file");
            (name, path)
        })
        .collect()
}

/// What the four commands give on `file` alone: whether `check`, `fmt --check` and `lint`
/// fail, the lint's warning count, and whether `lint --fix --dry-run` fails.
fn per_file(file: &Path) -> (bool, bool, bool, usize, bool) {
    let f = file.as_os_str();
    let check = !sims_antics(&["check".as_ref(), f]).status.success();
    let fmt = !sims_antics(&["fmt".as_ref(), "--check".as_ref(), f])
        .status
        .success();
    let lint = sims_antics(&["lint".as_ref(), f]);
    let warnings = String::from_utf8_lossy(&lint.stdout)
        .lines()
        .filter(|l| l.starts_with("warning"))
        .count();
    let dry = sims_antics(&["lint".as_ref(), "--fix".as_ref(), "--dry-run".as_ref(), f]);
    (
        check,
        fmt,
        !lint.status.success(),
        warnings,
        !dry.status.success(),
    )
}

#[test]
fn check_corpus_reports_each_file_as_the_four_commands_do() {
    let dir = scratch("each_check");
    let corpus = write_corpus(&dir);
    let out = sims_antics(&[
        "check-corpus".as_ref(),
        "--jobs".as_ref(),
        "3".as_ref(),
        dir.as_os_str(),
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    let tagged = |tag: &str, file: &Path| {
        let prefix = format!("{tag} {}: ", file.display());
        stdout
            .lines()
            .find_map(|l| l.strip_prefix(&prefix).map(str::to_owned))
    };
    for (name, file) in &corpus {
        let (check, fmt, lint, warnings, dry_run_fails) = per_file(file);
        assert_eq!(
            tagged("CHECK", file).is_some(),
            check,
            "{name} check: {stdout}"
        );
        assert_eq!(tagged("FMT", file).is_some(), fmt, "{name} fmt: {stdout}");
        assert_eq!(
            tagged("LINT", file).is_some(),
            lint,
            "{name} lint: {stdout}"
        );
        assert_eq!(
            tagged("WARN", file),
            (warnings > 0).then(|| format!("{warnings} warning(s)")),
            "{name} warnings: {stdout}"
        );
        assert_eq!(
            tagged("FIX", file).is_some(),
            dry_run_fails,
            "{name} fix: {stdout}"
        );
    }
    // Each fixture fails the check it is named for (a lint error fails the dry run too),
    // and the good file none.
    let expect = [
        ("good", (false, false, false, false)),
        ("unformatted", (false, true, false, false)),
        ("check", (true, false, false, false)),
        ("lint", (false, false, true, true)),
        ("fix", (false, false, false, true)),
        ("not_v2", (false, true, false, false)),
    ];
    for ((name, file), (expect_name, (check, fmt, lint, fix))) in corpus.iter().zip(expect) {
        assert_eq!(*name, expect_name);
        assert_eq!(
            (
                tagged("CHECK", file).is_some(),
                tagged("FMT", file).is_some(),
                tagged("LINT", file).is_some(),
                tagged("FIX", file).is_some(),
            ),
            (check, fmt, lint, fix),
            "{name}: {stdout}"
        );
    }
    let summary = stdout.lines().last().expect("summary");
    assert!(
        summary.starts_with("check-corpus: 6 file(s) (3 job(s)): 1 check failure(s), 2 unformatted, 0 fmt error(s), 1 file(s) with lint errors (1 error(s))")
            && summary.contains("1 file(s) lint --fix would change, 1 fix error(s), 1 non-v2 file(s) not linted; 5 file(s) failed"),
        "{summary}"
    );
}

#[test]
fn check_corpus_passes_a_clean_corpus_and_denies_warnings_on_request() {
    let dir = scratch("clean");
    std::fs::write(dir.join("good.antics"), object("        self.level = 1;")).expect("write");
    std::fs::write(
        dir.join("warns.antics"),
        object("        let unused: i16 = 1;\n        self.level = 2;"),
    )
    .expect("write");
    let warns = per_file(&dir.join("warns.antics"));
    assert!(warns.3 > 0 && !warns.2 && !warns.4, "{warns:?}");
    let out = sims_antics(&["check-corpus".as_ref(), dir.as_os_str()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("; 0 file(s) failed"), "{stdout}");
    let allow = sims_antics(&[
        "check-corpus".as_ref(),
        "--allow-warnings".as_ref(),
        dir.as_os_str(),
    ]);
    assert!(allow.status.success());
    let deny = sims_antics(&[
        "check-corpus".as_ref(),
        "--deny-warnings".as_ref(),
        "-j".as_ref(),
        "1".as_ref(),
        dir.as_os_str(),
    ]);
    let deny_out = String::from_utf8_lossy(&deny.stdout);
    assert_eq!(deny.status.code(), Some(1), "{deny_out}");
    assert_contains_all(&deny_out, &["; 1 file(s) failed (warnings denied)"]);
    // Flag errors.
    let conflict = sims_antics(&[
        "check-corpus".as_ref(),
        "--deny-warnings".as_ref(),
        "--allow-warnings".as_ref(),
        dir.as_os_str(),
    ]);
    assert!(!conflict.status.success());
    let zero = sims_antics(&[
        "check-corpus".as_ref(),
        "--jobs".as_ref(),
        "0".as_ref(),
        dir.as_os_str(),
    ]);
    assert!(!zero.status.success());
    assert!(!sims_antics(&["check-corpus".as_ref()]).status.success());
}
