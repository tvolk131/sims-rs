//! Integration tests for structured [`LintFix`] diagnostics, shared [`apply_fix_plan`] /
//! [`apply_verified_fixes`], bounded fixed-point [`fix_v2_input`], and CLI
//! `sims-antics lint --fix [--dry-run]`.

use sims_antics::v2::fmt::is_v2_formatted;
use sims_antics::v2::lint::{
    Applicability, COLLAPSIBLE_ELSE_IF, COLLAPSIBLE_GUARD_CHAIN, COLLAPSIBLE_IF, LintFix,
    LintInput, MANUAL_RAW_HAS_BUILTIN, NEGATED_COMPARISON, PREFER_IF_LET, PREFER_METHOD_SYNTAX,
    PREFER_QUESTION_MARK, REDUNDANT_BOOL_RETURN, TextEdit, UNTYPED_ENGINE_CONSTANT,
    UNTYPED_ENGINE_FIELD, UNUSED_LABEL, WHILE_TRUE, apply_fix_plan, apply_fix_plan_raw,
    apply_verified_fixes, diagnostics_to_json, fix_v2_input, lint_v2_source,
    select_non_overlapping_fixes,
};
use sims_antics::v2::{PackResolverConfig, compile_v2_source};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The context `body` reads: a `global[N]` cell is the world's (`world: &World`).
fn contexts(body: &str) -> &'static str {
    if body.contains("global[") {
        ", world: &World"
    } else {
        ""
    }
}

fn wrap_obj(uses: &str, body: &str) -> String {
    let world = contexts(body);
    format!(
        "{uses}#[derive(Default)]\nstruct FableFixProbe {{}}\n\nimpl Object for FableFixProbe {{\n    const NAME: &str = \"Fable Fix Probe\";\n    const GUID: u32 = 0x7E00_0201;\n}}\n\nimpl FableFixProbe {{\n    #[bhav(id = 4300)]\n    fn probe(&mut self{world}) {{\n{body}\n    }}\n}}\n"
    )
}

fn wrap_bool_obj(uses: &str, body: &str) -> String {
    let world = contexts(body);
    format!(
        "{uses}#[derive(Default)]\nstruct FableFixProbe {{}}\n\nimpl Object for FableFixProbe {{\n    const NAME: &str = \"Fable Fix Probe\";\n    const GUID: u32 = 0x7E00_0201;\n}}\n\nimpl FableFixProbe {{\n    #[bhav(id = 4300)]\n    fn probe(&mut self{world}) -> bool {{\n{body}\n    }}\n}}\n"
    )
}

fn compile_bytes(src: &str) -> Vec<u8> {
    compile_v2_source("probe.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("failed to compile:\n{e}\n--- source ---\n{src}"))
        .iff_bytes
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("v2_16_structured_autofix")
        .join(name);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn run_lint_cli(args: &[&std::ffi::OsStr]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .arg("lint")
        .args(args)
        .output()
        .expect("run sims-antics lint")
}

// ---------------------------------------------------------------------------
// apply_fix_plan_raw / apply_fix_plan safety & import deduplication
// ---------------------------------------------------------------------------

#[test]
fn apply_fix_plan_validates_bounds_char_boundaries_and_overlaps() {
    let src = "let s = \"café\";\n";
    let e_pos = src.find('é').unwrap();

    // Out of bounds
    let oob = LintFix {
        edits: vec![TextEdit {
            start: 0,
            end: src.len() + 1,
            replacement: String::new(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    assert!(apply_fix_plan_raw(src, &[&oob]).is_err());

    // Inverted range
    let inv = LintFix {
        edits: vec![TextEdit {
            start: 5,
            end: 3,
            replacement: String::new(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    assert!(apply_fix_plan_raw(src, &[&inv]).is_err());

    // Inside multibyte UTF-8 scalar ('é' is 2 bytes)
    let mid_utf8 = LintFix {
        edits: vec![TextEdit {
            start: e_pos + 1,
            end: e_pos + 2,
            replacement: "e".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    assert!(apply_fix_plan_raw(src, &[&mid_utf8]).is_err());

    // Strict overlap rejected
    let a = LintFix {
        edits: vec![TextEdit {
            start: 0,
            end: 5,
            replacement: "a".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    let b = LintFix {
        edits: vec![TextEdit {
            start: 3,
            end: 7,
            replacement: "b".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    assert!(apply_fix_plan_raw(src, &[&a, &b]).is_err());

    // Two distinct zero-length insertions at the same offset rejected
    let ins1 = LintFix {
        edits: vec![TextEdit {
            start: 4,
            end: 4,
            replacement: "x".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    let ins2 = LintFix {
        edits: vec![TextEdit {
            start: 4,
            end: 4,
            replacement: "y".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    assert!(apply_fix_plan_raw(src, &[&ins1, &ins2]).is_err());

    // Identical duplicate edits deduplicate cleanly (e.g. shared keep_layout pin)
    let dup = apply_fix_plan_raw("abcdef", &[&ins1, &ins1]).expect("dedup identical edits");
    assert_eq!(dup.source, "abcdxef");
    assert_eq!(dup.edits_applied, 1);

    // Adjacent non-overlapping edits accepted
    let left = LintFix {
        edits: vec![TextEdit {
            start: 0,
            end: 3,
            replacement: "AAA".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    let right = LintFix {
        edits: vec![TextEdit {
            start: 3,
            end: 6,
            replacement: "BBB".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    let adj = apply_fix_plan_raw("abcdef", &[&right, &left]).expect("adjacent edits");
    assert_eq!(adj.source, "AAABBB");
    assert_eq!(adj.edits_applied, 2);
}

#[test]
fn select_non_overlapping_prefers_outer_span_and_dedups_identical_pins() {
    let outer = LintFix {
        edits: vec![TextEdit {
            start: 10,
            end: 40,
            replacement: "outer".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    let inner = LintFix {
        edits: vec![TextEdit {
            start: 20,
            end: 25,
            replacement: "inner".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    let picked = select_non_overlapping_fixes(&[&inner, &outer]);
    assert_eq!(picked, vec![&outer]);

    // Two fixes sharing an identical pin edit at offset 0 both fit in one pass.
    let shared_pin = TextEdit {
        start: 0,
        end: 0,
        replacement: "#[frame(keep_layout)] ".to_owned(),
    };
    let f1 = LintFix {
        edits: vec![
            TextEdit {
                start: 10,
                end: 15,
                replacement: "a".to_owned(),
            },
            shared_pin.clone(),
        ],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    let f2 = LintFix {
        edits: vec![
            TextEdit {
                start: 20,
                end: 25,
                replacement: "b".to_owned(),
            },
            shared_pin,
        ],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    let both = select_non_overlapping_fixes(&[&f1, &f2]);
    assert_eq!(both.len(), 2);
}

#[test]
fn apply_fix_plan_deduplicates_imports_and_preserves_directives() {
    let need_obj_flags = LintFix {
        edits: Vec::new(),
        imports: vec!["use std::flags::ObjectFlags;".to_owned()],
        applicability: Applicability::MachineApplicable,
    };

    // Already imported via braced group: no duplicate added.
    let braced = "use std::flags::{Expansions, ObjectFlags};\n\n#[derive(Default)]\nstruct Fable {}\n\nimpl Object for Fable {\n    const NAME: &str = \"Fable\";\n    const GUID: u32 = 0x7E00_0202;\n}\n";
    let p = apply_fix_plan_raw(braced, &[&need_obj_flags]).unwrap();
    assert_eq!(p.imports_added, 0);
    assert_eq!(p.source, braced);

    // Already imported via wildcard: no duplicate added.
    let glob = "use std::flags::*;\n\n#[derive(Default)]\nstruct Fable {}\n\nimpl Object for Fable {\n    const NAME: &str = \"Fable\";\n    const GUID: u32 = 0x7E00_0202;\n}\n";
    let p = apply_fix_plan_raw(glob, &[&need_obj_flags]).unwrap();
    assert_eq!(p.imports_added, 0);
    assert_eq!(p.source, glob);

    // Aliased import does NOT bring `ObjectFlags` into scope under that name: added.
    let aliased = "use std::flags::ObjectFlags as OF;\n\n#[derive(Default)]\nstruct Fable {}\n\nimpl Object for Fable {\n    const NAME: &str = \"Fable\";\n    const GUID: u32 = 0x7E00_0202;\n}\n";
    let p = apply_fix_plan_raw(aliased, &[&need_obj_flags]).unwrap();
    assert_eq!(p.imports_added, 1);
    assert!(p.source.contains("use std::flags::ObjectFlags;"));

    // Line-level `// antics-lint: allow(...)` right above an item is NOT detached by inserted `use`.
    let with_allow = "// antics-lint: allow(unused_decl)\nconst UNUSED: i16 = 1;\n\nobject \"Fable\" {\n    guid: 0x7E00_0202;\n}\n";
    let p = apply_fix_plan_raw(with_allow, &[&need_obj_flags]).unwrap();
    assert_eq!(p.imports_added, 1);
    assert!(
        p.source
            .contains("use std::flags::ObjectFlags;\n\n// antics-lint: allow(unused_decl)\nconst UNUSED: i16 = 1;"),
        "{}",
        p.source
    );

    // File-level `//! antics-lint: allow(...)` stays above inserted `use`.
    let with_file_allow = "//! antics-lint: allow(unused_decl)\n#[derive(Default)]\nstruct Fable {}\n\nimpl Object for Fable {\n    const NAME: &str = \"Fable\";\n    const GUID: u32 = 0x7E00_0202;\n}\n";
    let p = apply_fix_plan_raw(with_file_allow, &[&need_obj_flags]).unwrap();
    assert!(
        p.source
            .starts_with("//! antics-lint: allow(unused_decl)\n\nuse std::flags::ObjectFlags;"),
        "{}",
        p.source
    );

    // Zero edits + zero imports never reformats the file.
    let unformatted = "#[derive(Default)]\nstruct Fable {}\n\nimpl Object for Fable {\n    const NAME: &str = \"Fable\";\n    const GUID: u32 = 0x7E00_0202;\n}\n";
    let unchanged = apply_fix_plan(unformatted, &[]).unwrap();
    assert_eq!(unchanged.source, unformatted);
}

// ---------------------------------------------------------------------------
// Every mechanical lint rule attaches a valid MachineApplicable LintFix
// ---------------------------------------------------------------------------

#[test]
fn mechanical_rules_attach_structured_fixes_and_json_reports_them() {
    // 1. while_true + JSON check
    let src = wrap_obj("", "        while true {\n            sleep(1);\n        }");
    let diags = lint_v2_source(&src, "probe.antics").unwrap();
    let wt = diags
        .iter()
        .find(|d| d.rule == WHILE_TRUE)
        .expect("while_true");
    assert_eq!(
        wt.fix.as_ref().map(|f| f.applicability),
        Some(Applicability::MachineApplicable)
    );
    let json = diagnostics_to_json(&diags);
    assert!(
        json.contains("\"fix\":{\"applicability\":\"machine_applicable\",\"edits\":[{\"start\":"),
        "{json}"
    );
    let fixed = fix_v2_input(&LintInput {
        name: "probe.antics".to_owned(),
        source: src.clone(),
        path: None,
        pack_dir: None,
    })
    .unwrap();
    assert!(fixed.changed);
    assert!(fixed.fixed_source.contains("loop {"));
    assert_eq!(compile_bytes(&src), compile_bytes(&fixed.fixed_source));

    // 2. redundant_bool_return (both else and fallthrough forms)
    for body in [
        "        if global[0] > 0 {\n            return true;\n        } else {\n            return false;\n        }",
        "        if global[0] > 0 {\n            return true;\n        }\n        return false;",
    ] {
        let src = wrap_bool_obj("", body);
        let diags = lint_v2_source(&src, "probe.antics").unwrap();
        let d = diags
            .iter()
            .find(|d| d.rule == REDUNDANT_BOOL_RETURN)
            .expect("redundant_bool_return");
        assert!(d.fix.is_some(), "{d:#?}");
        let out = fix_v2_input(&LintInput {
            name: "probe.antics".to_owned(),
            source: src.clone(),
            path: None,
            pack_dir: None,
        })
        .unwrap();
        assert!(
            out.fixed_source.contains("return world.hour > 0;"),
            "{}",
            out.fixed_source
        );
        assert!(
            lint_v2_source(&out.fixed_source, "probe.antics")
                .unwrap()
                .is_empty()
        );
    }

    // 2b. `else if c { return true; } else { return false; }` must NOT attach a broken fix.
    let else_if_ret = wrap_bool_obj(
        "",
        "        if temp[0] == 1 {\n            temp[1] = 1;\n        } else if temp[0] == 2 {\n            return true;\n        } else {\n            return false;\n        }\n        return true;",
    );
    let diags = lint_v2_source(&else_if_ret, "probe.antics").unwrap();
    for d in diags.iter().filter(|d| d.rule == REDUNDANT_BOOL_RETURN) {
        assert!(
            d.fix.is_none(),
            "else-if redundant_bool_return must not emit invalid fix: {d:#?}"
        );
    }

    // 3. negated_comparison
    let neg_src = wrap_obj(
        "",
        "        if !(temp[0] > 1) {\n            temp[1] = 1;\n        } else {\n            temp[1] = 2;\n        }",
    );
    let diags = lint_v2_source(&neg_src, "probe.antics").unwrap();
    let nc = diags
        .iter()
        .find(|d| d.rule == NEGATED_COMPARISON)
        .expect("negated_comparison");
    assert!(nc.fix.is_some());
    let out = fix_v2_input(&LintInput {
        name: "probe.antics".to_owned(),
        source: neg_src,
        path: None,
        pack_dir: None,
    })
    .unwrap();
    assert!(
        out.fixed_source.contains("if temp[0] <= 1 {"),
        "{}",
        out.fixed_source
    );

    // 4. collapsible_else_if (nested)
    let cei_src = wrap_obj(
        "",
        "        if temp[0] == 1 {\n            temp[1] = 1;\n        } else {\n            if temp[0] == 2 {\n                temp[1] = 2;\n            } else {\n                if temp[0] == 3 {\n                    temp[1] = 3;\n                }\n            }\n        }",
    );
    let diags = lint_v2_source(&cei_src, "probe.antics").unwrap();
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.rule == COLLAPSIBLE_ELSE_IF && d.fix.is_some())
            .count(),
        2
    );
    let out = fix_v2_input(&LintInput {
        name: "probe.antics".to_owned(),
        source: cei_src.clone(),
        path: None,
        pack_dir: None,
    })
    .unwrap();
    // v2.36: the joined chain is then a `match` (`collapsible_if_chain`, a later round).
    assert!(
        out.fixed_source.contains("match temp[0] {") && !out.fixed_source.contains("} else if "),
        "{}",
        out.fixed_source
    );
    assert_eq!(compile_bytes(&cei_src), compile_bytes(&out.fixed_source));

    // 5. collapsible_if & collapsible_guard_chain
    let ci_src = wrap_obj(
        "",
        "        if temp[0] == 1 {\n            if temp[1] == 2 {\n                temp[2] = 3;\n            }\n        }",
    );
    let diags = lint_v2_source(&ci_src, "probe.antics").unwrap();
    assert!(
        diags
            .iter()
            .any(|d| d.rule == COLLAPSIBLE_IF && d.fix.is_some())
    );
    let out = fix_v2_input(&LintInput {
        name: "probe.antics".to_owned(),
        source: ci_src.clone(),
        path: None,
        pack_dir: None,
    })
    .unwrap();
    assert!(
        out.fixed_source
            .contains("if temp[0] == 1 && temp[1] == 2 {"),
        "{}",
        out.fixed_source
    );
    assert_eq!(compile_bytes(&ci_src), compile_bytes(&out.fixed_source));

    let cg_src = wrap_bool_obj(
        "",
        "        if temp[0] == 1 {\n            return false;\n        }\n        if temp[1] == 2 {\n            return false;\n        }\n        temp[2] = 1;\n        return true;",
    );
    let diags = lint_v2_source(&cg_src, "probe.antics").unwrap();
    assert!(
        diags
            .iter()
            .any(|d| d.rule == COLLAPSIBLE_GUARD_CHAIN && d.fix.is_some())
    );
    let out = fix_v2_input(&LintInput {
        name: "probe.antics".to_owned(),
        source: cg_src.clone(),
        path: None,
        pack_dir: None,
    })
    .unwrap();
    assert!(
        out.fixed_source
            .contains("if temp[0] == 1 || temp[1] == 2 {"),
        "{}",
        out.fixed_source
    );
    assert_eq!(compile_bytes(&cg_src), compile_bytes(&out.fixed_source));

    // 6. unused_label (loop label + proven block unwrap)
    let ul_src = wrap_obj(
        "",
        "        'outer: while temp[0] < 3 {\n            temp[0] += 1;\n            sleep(1);\n        }\n        'blk: {\n            temp[1] = 2;\n        }",
    );
    let diags = lint_v2_source(&ul_src, "probe.antics").unwrap();
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.rule == UNUSED_LABEL && d.fix.is_some())
            .count(),
        2,
        "{diags:#?}"
    );
    let out = fix_v2_input(&LintInput {
        name: "probe.antics".to_owned(),
        source: ul_src.clone(),
        path: None,
        pack_dir: None,
    })
    .unwrap();
    assert!(!out.fixed_source.contains("'outer"), "{}", out.fixed_source);
    assert!(!out.fixed_source.contains("'blk"), "{}", out.fixed_source);
    assert_eq!(compile_bytes(&ul_src), compile_bytes(&out.fixed_source));
}

#[test]
fn multi_pass_cascading_fixes_converge_with_imports_and_byte_parity() {
    // Combines untyped_engine_field + untyped_engine_constant + prefer_method_syntax +
    // prefer_question_mark + prefer_if_let + manual_raw_has_builtin in one object.
    let src = r#"use std::globals::*;

#[derive(Default)]
struct FableCascade {}

impl Object for FableCascade {
    const NAME: &str = "Fable Cascade";
    const GUID: u32 = 0x7E00_0205;
}

impl FableCascade {
    #[bhav(id = 4300, args = 0, locals = 0, format = 0x8002)]
    fn cascade(&mut self) {
        if self.data[8].has_bit(3) {
            refresh(0, 2);
        }
        if !globals::set_up_object() {
            panic!();
        }
        if globals::find_companion() {
            stack_obj = temp[0];
        }
    }

    #[bhav(id = 4301)]
    fn raw_tree(&mut self) {
        raw {
            temp[2] := local[0];
        }
    }
}
"#;
    let orig_bytes = compile_bytes(src);
    let diags = lint_v2_source(src, "cascade.antics").unwrap();
    assert!(
        diags
            .iter()
            .any(|d| d.rule == UNTYPED_ENGINE_FIELD && d.fix.is_some())
    );
    assert!(
        diags
            .iter()
            .any(|d| d.rule == UNTYPED_ENGINE_CONSTANT && d.fix.is_some())
    );
    assert!(
        diags
            .iter()
            .any(|d| d.rule == PREFER_METHOD_SYNTAX && d.fix.is_some())
    );
    assert!(
        diags
            .iter()
            .any(|d| d.rule == PREFER_QUESTION_MARK && d.fix.is_some())
    );
    assert!(
        diags
            .iter()
            .any(|d| d.rule == PREFER_IF_LET && d.fix.is_some())
    );
    assert!(
        diags
            .iter()
            .any(|d| d.rule == MANUAL_RAW_HAS_BUILTIN && d.fix.is_some())
    );

    let outcome = fix_v2_input(&LintInput {
        name: "cascade.antics".to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    })
    .unwrap();
    assert!(outcome.changed);
    assert!(
        outcome.passes >= 2,
        "expected multi-pass cascade: {outcome:#?}"
    );
    // `ObjectFlags` and `RefreshMode` are prelude types: the fixes name them with no `use`.
    assert_eq!(outcome.imports_added, 0, "{outcome:#?}");
    assert!(
        is_v2_formatted(&outcome.fixed_source).unwrap(),
        "{}",
        outcome.fixed_source
    );
    assert!(
        outcome
            .fixed_source
            .contains("self.flags.contains(ObjectFlags::"),
        "{}",
        outcome.fixed_source
    );
    assert!(
        outcome.fixed_source.contains("self.refresh(RefreshMode::"),
        "{}",
        outcome.fixed_source
    );
    assert!(
        outcome.fixed_source.contains("globals::set_up_object()?;"),
        "{}",
        outcome.fixed_source
    );
    assert!(
        outcome.fixed_source.contains("if let Some("),
        "{}",
        outcome.fixed_source
    );
    assert!(
        !outcome.fixed_source.contains("raw {"),
        "{}",
        outcome.fixed_source
    );
    assert_eq!(orig_bytes, compile_bytes(&outcome.fixed_source));

    let remaining = lint_v2_source(&outcome.fixed_source, "cascade.antics").unwrap();
    let remaining = crate::common::without_advisory(remaining);
    assert!(
        remaining.is_empty(),
        "remaining diagnostics: {remaining:#?}"
    );
}

#[test]
fn apply_verified_fixes_rolls_back_broken_edit_and_keeps_valid_ones() {
    let src = wrap_obj(
        "",
        "        while true {\n            temp[0] = self.data[11];\n            sleep(1);\n        }",
    );
    let while_pos = src.find("while true").unwrap();
    let data_pos = src.find("self.data[11]").unwrap();

    let good_fix = LintFix {
        edits: vec![TextEdit {
            start: while_pos,
            end: while_pos + "while true".len(),
            replacement: "loop".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };
    let broken_fix = LintFix {
        edits: vec![TextEdit {
            start: data_pos,
            end: data_pos + "self.data[11]".len(),
            replacement: "nonexistent_undefined_ident_xyz".to_owned(),
        }],
        imports: Vec::new(),
        applicability: Applicability::MachineApplicable,
    };

    let input = LintInput {
        name: "rollback.antics".to_owned(),
        source: src.clone(),
        path: None,
        pack_dir: None,
    };
    let (plan, kept, rejected) = apply_verified_fixes(&input, &[&good_fix, &broken_fix]).unwrap();
    assert_eq!(kept, vec![0]);
    assert_eq!(rejected, 1);
    assert!(plan.source.contains("loop {"), "{}", plan.source);
    assert!(plan.source.contains("self.data[11]"), "{}", plan.source);
    assert!(!plan.source.contains("nonexistent_undefined_ident_xyz"));

    // When every fix breaks compilation, source is returned unchanged.
    let (plan_none, kept_none, rejected_none) =
        apply_verified_fixes(&input, &[&broken_fix]).unwrap();
    assert!(kept_none.is_empty());
    assert_eq!(rejected_none, 1);
    assert_eq!(plan_none.source, src);
}

// ---------------------------------------------------------------------------
// CLI: sims-antics lint --fix [--dry-run]
// ---------------------------------------------------------------------------

#[test]
fn cli_lint_dry_run_without_fix_is_rejected() {
    let out = run_lint_cli(&[
        std::ffi::OsStr::new("--dry-run"),
        std::ffi::OsStr::new("a.antics"),
    ]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--dry-run requires --fix"), "{stderr}");
}

#[test]
fn cli_lint_fix_and_dry_run_work_end_to_end() {
    let dir = scratch("cli_end_to_end");
    let file = dir.join("widget.antics");
    let original = wrap_obj(
        "",
        "        while true {\n            if global[0] == 1 {\n                sleep(1);\n            }\n        }",
    );
    std::fs::write(&file, &original).unwrap();

    // 1. --fix --dry-run reports planned changes, exits 1 (like fmt --check), and leaves disk untouched.
    let dry = run_lint_cli(&[
        std::ffi::OsStr::new("--fix"),
        std::ffi::OsStr::new("--dry-run"),
        file.as_os_str(),
    ]);
    assert!(
        !dry.status.success(),
        "dry-run on a file needing fixes must exit non-zero"
    );
    let dry_err = String::from_utf8_lossy(&dry.stderr);
    assert!(dry_err.contains("would fix"), "{dry_err}");
    assert!(
        dry_err.contains("dry-run: 1 file(s) would be modified"),
        "{dry_err}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);

    // 1b. --fix --dry-run --json reports on-disk diagnostics with their structured `fix` payloads.
    let dry_json = run_lint_cli(&[
        std::ffi::OsStr::new("--fix"),
        std::ffi::OsStr::new("--dry-run"),
        std::ffi::OsStr::new("--json"),
        std::ffi::OsStr::new("--deny-warnings"),
        file.as_os_str(),
    ]);
    assert!(!dry_json.status.success());
    let json_stdout = String::from_utf8_lossy(&dry_json.stdout);
    assert!(
        json_stdout.contains("\"rule\":\"while_true\""),
        "{json_stdout}"
    );
    assert!(
        json_stdout.contains("\"applicability\":\"machine_applicable\""),
        "{json_stdout}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);

    // 2. --fix --deny-warnings applies fixes, formats, writes atomically, and exits 0.
    let fixed = run_lint_cli(&[
        std::ffi::OsStr::new("--fix"),
        std::ffi::OsStr::new("--deny-warnings"),
        file.as_os_str(),
    ]);
    assert!(
        fixed.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&fixed.stderr)
    );
    let after = std::fs::read_to_string(&file).unwrap();
    assert!(after.contains("loop {"), "{after}");
    assert!(after.contains("world.hour == 1"), "{after}");
    assert!(is_v2_formatted(&after).unwrap(), "{after}");
    assert_eq!(compile_bytes(&original), compile_bytes(&after));

    // 3. Running --fix --dry-run again reports 0 edits needed.
    let second = run_lint_cli(&[
        std::ffi::OsStr::new("--fix"),
        std::ffi::OsStr::new("--dry-run"),
        file.as_os_str(),
    ]);
    assert!(second.status.success());
    let second_err = String::from_utf8_lossy(&second.stderr);
    assert!(
        second_err.contains("dry-run: 0 file(s) would be modified, 0 fix(es) would be applied"),
        "{second_err}"
    );
}

#[test]
fn cli_lint_fix_dry_run_open_pack_needs_zero_edits() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../open-pack");
    let out = run_lint_cli(&[
        std::ffi::OsStr::new("--fix"),
        std::ffi::OsStr::new("--dry-run"),
        std::ffi::OsStr::new("--deny-warnings"),
        root.as_os_str(),
    ]);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("dry-run: 0 file(s) would be modified, 0 fix(es) would be applied"),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn cli_lint_fix_refuses_to_overwrite_symlink_target() {
    let dir = scratch("cli_symlink_refusal");
    let real = dir.join("real.antics");
    let link = dir.join("link.antics");
    let original = wrap_obj("", "        while true {\n            sleep(1);\n        }");
    std::fs::write(&real, &original).unwrap();
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let out = run_lint_cli(&[std::ffi::OsStr::new("--fix"), link.as_os_str()]);
    assert!(!out.status.success(), "expected symlink write refusal");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("symlink"), "{stderr}");
    // Original target untouched.
    assert_eq!(std::fs::read_to_string(&real).unwrap(), original);
}

#[test]
fn fix_v2_inputs_rejects_duplicate_names_and_cli_deduplicates_duplicate_paths() {
    use sims_antics::v2::lint::fix_v2_inputs;

    let src = wrap_obj("", "        while true {\n            sleep(1);\n        }");
    let dup = vec![
        LintInput {
            name: "dup.antics".to_owned(),
            source: src.clone(),
            path: None,
            pack_dir: None,
        },
        LintInput {
            name: "dup.antics".to_owned(),
            source: src.clone(),
            path: None,
            pack_dir: None,
        },
    ];
    assert!(fix_v2_inputs(&dup).is_err());

    // CRLF blank lines after file header comments preserve the header and insert cleanly.
    let crlf = "// Header comment\r\n\r\n#[derive(Default)]\r\nstruct Fable {}\r\n\r\nimpl Object for Fable {\r\n    const NAME: &str = \"Fable\";\r\n    const GUID: u32 = 0x7E00_0209;\r\n}\r\n";
    let imp = LintFix {
        edits: Vec::new(),
        imports: vec!["use std::flags::ObjectFlags;".to_owned()],
        applicability: Applicability::MachineApplicable,
    };
    let applied = apply_fix_plan_raw(crlf, &[&imp]).unwrap();
    assert_eq!(applied.imports_added, 1);
    assert!(
        applied.source.starts_with(
            "// Header comment\r\n\nuse std::flags::ObjectFlags;\n\n#[derive(Default)]"
        ),
        "{:?}",
        applied.source
    );

    // Passing the same file twice via distinct path spellings deduplicates cleanly in CLI `--fix`.
    let dir = scratch("cli_dedup_paths");
    let file = dir.join("dup.antics");
    let alias = dir.join(".").join("dup.antics");
    std::fs::write(&file, &src).unwrap();
    let out = run_lint_cli(&[
        std::ffi::OsStr::new("--fix"),
        std::ffi::OsStr::new("--deny-warnings"),
        file.as_os_str(),
        alias.as_os_str(),
    ]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(std::fs::read_to_string(&file).unwrap().contains("loop {"));
}

#[test]
fn two_layout_pinning_raw_blocks_preserve_exact_iff_bytes_and_add_keep_layout() {
    // Round 1 P1 regression: each raw block alone builds identical bytes (because the other
    // still pins the tree's layout), while replacing both without `keep_layout` changes bytes.
    // The byte-preserving autofix phase must bisect in pass 1, let pass 2 discover the
    // `keep_layout` pin for the remaining block, and preserve 100% identical compiled IFF bytes.
    let src = r#"struct FableLayoutPin {
    n: i16,
    m: i16,
}

impl Default for FableLayoutPin {
    fn default() -> Self {
        Self {
            n: 0,
            m: 0,
        }
    }
}

impl Object for FableLayoutPin {
    const NAME: &str = "Fable Layout Pin";
    const GUID: u32 = 0x7E00_0210;
}

impl FableLayoutPin {
    #[bhav(id = 4300)]
    fn probe(&mut self, lot: &mut Lot) {
        let a = self.n;
        let b = a + 1;
        self.m = b;
        self.n = 0;
        raw {
            remove_object(0, flags: 3);
        }
        raw {
            remove_object(0, flags: 3);
        }
    }
}
"#;
    let orig_bytes = compile_bytes(src);
    let outcome = fix_v2_input(&LintInput {
        name: "layout_pin.antics".to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    })
    .unwrap();
    assert!(outcome.changed, "{outcome:#?}");
    assert_eq!(
        orig_bytes,
        compile_bytes(&outcome.fixed_source),
        "autofix changed compiled IFF bytes:\n{}",
        outcome.fixed_source
    );
    assert!(
        outcome.fixed_source.contains("keep_layout"),
        "expected keep_layout pin:\n{}",
        outcome.fixed_source
    );
    assert!(
        !outcome.fixed_source.contains("raw {"),
        "expected both raw blocks rewritten:\n{}",
        outcome.fixed_source
    );
    assert_eq!(outcome.fixes_skipped, 0, "{outcome:#?}");
    let remaining = lint_v2_source(&outcome.fixed_source, "layout_pin.antics").unwrap();
    assert!(remaining.is_empty(), "{remaining:#?}");
}

#[cfg(unix)]
#[test]
fn cli_lint_fix_preserves_permissions_and_refuses_hard_links() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    // 1. Preserve restrictive 0600 permissions across atomic rename.
    let dir = scratch("cli_perms_and_hardlinks");
    let secret_file = dir.join("private.antics");
    let original = wrap_obj("", "        while true {\n            sleep(1);\n        }");
    let _ = std::fs::remove_file(&secret_file);
    std::fs::write(&secret_file, &original).unwrap();
    std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o600)).unwrap();

    let out = run_lint_cli(&[
        std::ffi::OsStr::new("--fix"),
        std::ffi::OsStr::new("--deny-warnings"),
        secret_file.as_os_str(),
    ]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        std::fs::read_to_string(&secret_file)
            .unwrap()
            .contains("loop {")
    );
    let mode = std::fs::symlink_metadata(&secret_file)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "expected 0600 mode preserved, got {mode:o}");

    // 2. Refuse hard-linked files (nlink > 1) instead of silently breaking links or leaving one unfixed.
    let a = dir.join("hl_a.antics");
    let b = dir.join("hl_b.antics");
    let _ = std::fs::remove_file(&a);
    let _ = std::fs::remove_file(&b);
    std::fs::write(&a, &original).unwrap();
    std::fs::hard_link(&a, &b).unwrap();
    let ino_before = std::fs::symlink_metadata(&a).unwrap().ino();

    let hl_out = run_lint_cli(&[std::ffi::OsStr::new("--fix"), a.as_os_str(), b.as_os_str()]);
    assert!(
        !hl_out.status.success(),
        "expected hard-linked file refusal"
    );
    let stderr = String::from_utf8_lossy(&hl_out.stderr);
    assert!(stderr.contains("hard-linked"), "{stderr}");
    assert_eq!(std::fs::symlink_metadata(&a).unwrap().ino(), ino_before);
    assert_eq!(std::fs::symlink_metadata(&b).unwrap().ino(), ino_before);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), original);
    assert_eq!(std::fs::read_to_string(&b).unwrap(), original);
}
