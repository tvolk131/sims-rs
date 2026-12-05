//! Allow directives, diagnostics output, the open pack, and the `lint` CLI.

use super::*;

// --- suppression --------------------------------------------------------------------------

#[test]
fn allow_directives_suppress_by_line_and_file() {
    let flagged = "        while true {\n            sleep(1);\n        }";
    // Own line: covers the next line of code (blank lines and comments in between are skipped).
    none(
        &tree(&format!(
            "        // antics-lint: allow(while_true)\n\n        // why\n{flagged}"
        )),
        "while_true",
    );
    // Trailing: covers its own line.
    none(
        &tree(
            "        while true { // antics-lint: allow(while_true, negated_comparison)\n            sleep(1);\n        }",
        ),
        "while_true",
    );
    // File level.
    none(
        &format!("//! antics-lint: allow(while_true)\n{}", tree(flagged)),
        "while_true",
    );
    // Trailing a block's opening line: covers the whole block (what `fmt` leaves of an
    // end-of-line directive on a one-line `if`).
    none(
        &obj_fields(
            "    on: bool,\n",
            "    fn on() -> bool {\n        if !self.on { // antics-lint: allow(redundant_bool_return)\n            return false;\n        }\n        return true;\n    }",
        ),
        "redundant_bool_return",
    );
    // A directive for another rule, or another line, does not.
    one(
        &tree(&format!(
            "        // antics-lint: allow(negated_comparison)\n{flagged}"
        )),
        "while_true",
    );
    one(
        &tree(&format!(
            "        sleep(1); // antics-lint: allow(while_true)\n{flagged}"
        )),
        "while_true",
    );
    // Not a directive inside a string.
    one(
        &tree(&format!(
            "        dialog(\"// antics-lint: allow(while_true)\");\n{flagged}"
        )),
        "while_true",
    );
    // Nor inside a `raw { }` body, which follows `.air` comment rules.
    one(
        &tree(&format!(
            "        raw {{\n            //! antics-lint: allow(while_true)\n            notify_idle() pad 0xff;\n        }}\n{flagged}"
        )),
        "while_true",
    );
    // However the block is introduced.
    one(
        &tree(&format!(
            "        raw /* {{ */ {{\n            //! antics-lint: allow(while_true)\n            notify_idle() pad 0xff;\n        }}\n{flagged}"
        )),
        "while_true",
    );
    one(
        &tree(&format!(
            "        dialog(\"\u{e9}\u{e9}\u{e9}\u{e9}\"); raw {{\n            //! antics-lint: allow(while_true)\n            notify_idle() pad 0xff;\n        }}\n{flagged}"
        )),
        "while_true",
    );
    // An `.air` `#` comment holding a quote does not hide a directive after the block.
    none(
        &tree(&format!(
            "        raw {{\n            notify_idle() pad 0xff; # \"\n        }}\n        // antics-lint: allow(while_true)\n{flagged}"
        )),
        "while_true",
    );
}

#[test]
fn unknown_rule_names_in_directives_are_reported() {
    let source = tree("        // antics-lint: allow(no_such_rule)\n        sleep(1);");
    let d = one(&source, "unknown_lint_rule");
    assert_eq!(d.line, line_of(&source, "no_such_rule"));
    assert!(d.message.contains("no_such_rule"));
}

// --- output ---------------------------------------------------------------------------------

#[test]
fn diagnostics_render_like_rustc_and_as_json() {
    let source = tree("        while true {\n            sleep(1);\n        }");
    let d = one(&source, "while_true");
    let text = render_diagnostic(&d, Some(&source));
    let line = line_of(&source, "while true");
    assert!(text.starts_with("warning[while_true]: "), "{text}");
    assert!(
        text.contains(&format!("--> probe.antics:{line}:9\n")),
        "{text}"
    );
    assert!(
        text.contains(&format!("{line} |         while true {{\n")),
        "{text}"
    );
    assert!(text.contains("|         ^\n"), "{text}");
    assert!(text.contains("= help: "), "{text}");
    let json = diagnostics_to_json(&[d]);
    assert!(
        json.starts_with(
            "[{\"rule\":\"while_true\",\"severity\":\"warning\",\"file\":\"probe.antics\""
        ),
        "{json}"
    );
    assert!(
        json.contains(&format!("\"line\":{line},\"column\":9")),
        "{json}"
    );
    assert!(json.contains("\"suggestion\":\"loop\""), "{json}");
    assert!(json.contains("\"note\":null"), "{json}");
    assert_eq!(diagnostics_to_json(&[]), "[]");
}

#[test]
fn a_file_that_does_not_parse_is_an_error() {
    assert!(lint_v2_source("struct Broken {", "broken.antics").is_err());
}

#[test]
fn open_pack_lints_without_errors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../open-pack");
    let (found, sources) = sims_antics::v2::lint::lint_v2_paths(&[root]).expect("open-pack lints");
    assert!(sources.len() >= 20, "{} files", sources.len());
    assert!(
        found.iter().all(|d| d.severity == Severity::Warning),
        "{found:#?}"
    );
}

// --- CLI ------------------------------------------------------------------------------------

pub(super) fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("v2_lint")
        .join(name);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn cli(args: &[&std::ffi::OsStr]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .arg("lint")
        .args(args)
        .output()
        .expect("run sims-antics")
}

#[test]
fn cli_exit_codes_and_json() {
    let dir = scratch("cli");
    let clean = dir.join("clean.antics");
    let warn = dir.join("nested").join("warn.antics");
    let error = dir.join("error.antics");
    std::fs::create_dir_all(warn.parent().unwrap()).unwrap();
    std::fs::write(&clean, tree("        sleep(1);")).unwrap();
    std::fs::write(
        &warn,
        tree("        while true {\n            sleep(1);\n        }"),
    )
    .unwrap();
    std::fs::write(
        &error,
        tree("        self.level = match self.mode { Mode::Off => 1, Mode::Low => 2, Mode::High => 3, _ => 4 };"),
    )
    .unwrap();

    let out = cli(&[clean.as_os_str()]);
    assert_eq!(out.status.code(), Some(0));
    assert!(
        out.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );

    let out = cli(&[warn.as_os_str()]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("warning[while_true]"), "{text}");
    assert!(text.contains("warn.antics:"), "{text}");

    let out = cli(&["--deny-warnings".as_ref(), warn.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));

    let out = cli(&[error.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("error[enum_wildcard_all_covered]"));

    // A directory is walked; `--json` prints one array.
    let out = cli(&["--json".as_ref(), dir.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    let json = String::from_utf8(out.stdout).unwrap();
    assert!(
        json.trim_end().starts_with('[') && json.trim_end().ends_with(']'),
        "{json}"
    );
    assert!(json.contains("\"rule\":\"while_true\""), "{json}");
    assert!(
        json.contains("\"rule\":\"enum_wildcard_all_covered\",\"severity\":\"error\""),
        "{json}"
    );

    let out = cli(&["--bogus".as_ref()]);
    assert_ne!(out.status.code(), Some(0));
    let out = cli(&[]);
    assert_ne!(out.status.code(), Some(0));
}

#[test]
fn cli_lints_files_that_start_with_const() {
    let dir = scratch("cli-const");
    let good = dir.join("good.antics");
    let bad = dir.join("bad.antics");
    std::fs::write(
        &good,
        format!(
            "const SPARE = 3;\n{}",
            tree("        while true {\n            sleep(1);\n        }")
        ),
    )
    .unwrap();
    std::fs::write(&bad, "const BAD = ;\n").unwrap();

    let out = cli(&["--json".as_ref(), good.as_os_str()]);
    let json = String::from_utf8(out.stdout).unwrap();
    assert!(json.contains("\"while_true\""), "{json}");
    assert!(json.contains("SPARE"), "{json}");

    let out = cli(&["--json".as_ref(), bad.as_os_str()]);
    assert_ne!(out.status.code(), Some(0));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("bad.antics"), "{err}");
}

// --- source detection -------------------------------------------------------------------------

#[test]
fn lint_reads_v2_files_that_start_with_consts_comments_and_attributes() {
    let dir = scratch("detect");
    let v2 = dir.join("consts_first.antics");
    let air = dir.join("legacy.antics");
    let mut head = String::from("// header comment\n/* block */\n");
    for i in 0..40 {
        head.push_str(&format!("const C{i} = {i};\n"));
    }
    std::fs::write(
        &v2,
        format!(
            "{head}{}",
            tree("        while true {\n            sleep(1);\n        }")
        ),
    )
    .unwrap();
    std::fs::write(
        &air,
        "# an .air file\n// another comment\ntree 4096 \"Main\" {\n    temp[0] := 1;\n}\n",
    )
    .unwrap();
    let (diags, sources) = lint_v2_paths(std::slice::from_ref(&dir)).expect("lint dir");
    assert!(
        sources.keys().any(|k| k.ends_with("consts_first.antics")),
        "{sources:?}"
    );
    assert!(
        !sources.keys().any(|k| k.ends_with("legacy.antics")),
        "{sources:?}"
    );
    assert!(diags.iter().any(|d| d.rule == "while_true"), "{diags:#?}");
    // The 40 leading constants are never used.
    assert_eq!(diags.iter().filter(|d| d.rule == "unused_decl").count(), 40);
    let out = cli(&[v2.as_os_str()]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("warning[while_true]"), "{text}");
}

#[test]
fn every_command_detects_a_v2_file_that_starts_with_uses_and_externs() {
    for head in [
        "use std::globals::*;\n",
        "extern mod synth_globals {\n    #[id(256)] fn tune() -> bool;\n}\n",
        "#[inline]\nfn helper() {\n    sleep(1);\n}\n",
        "/* tree 4096 \"NotAir\" { } */\n// bcon\n",
    ] {
        let dir = scratch("detect_cmds");
        let path = dir.join("probe.antics");
        std::fs::write(&path, format!("{head}{}", tree("        sleep(1);"))).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
            .arg("check")
            .arg(&path)
            .output()
            .expect("run check");
        assert!(
            out.status.success(),
            "{head}\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
