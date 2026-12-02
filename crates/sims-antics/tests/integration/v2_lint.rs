//! `.antics` v2 linter (`sims-antics lint`).
//!
//! Every fixture here is synthetic (GUIDs in the clean-room 0x7E00_xxxx range). Each rule
//! has at least one positive and one negative case.

use sims_antics::v2::lint::{
    ENUM_WILDCARD_ALL_COVERED, LINT_RULES, LintDiagnostic, LintInput, Severity,
    diagnostics_to_json, lint_v2_paths, lint_v2_source, lint_v2_sources, render_diagnostic,
};
use std::path::{Path, PathBuf};
use std::process::Command;

mod consts;
mod directives_cli;
mod locals;
mod raw;
mod rules;
mod style;
mod syntax;

use directives_cli::scratch;

/// Wraps object members in a synthetic object.
fn obj(members: &str) -> String {
    format!(
        "enum Mode {{ Off, Low, High }}\n\
         object \"Synth Probe\" {{\n    guid: 0x7E00_0100;\n    price: 1;\n    \
         sprite: Sprite::procedural(\"floor_lamp\", #101010, #202020, #303030);\n    \
         #[slot(2)] state level: i16;\n    state mode: Mode;\n{members}\n}}\n"
    )
}

/// Wraps statements in an object-context tree that uses `level` and `mode`.
fn tree(body: &str) -> String {
    obj(&format!(
        "    #[bhav(label = \"Probe\")] fn probe(&mut self) {{\n        self.level = 0;\n        self.mode = Mode::Off;\n{body}\n    }}"
    ))
}

/// Wraps statements in a Sim-context tree.
fn sim_tree(body: &str) -> String {
    obj(&format!(
        "    #[bhav(label = \"Probe\")] fn probe(&mut self, sim: Sim) {{\n        self.level = 0;\n        self.mode = Mode::Off;\n{body}\n    }}"
    ))
}

fn lint(source: &str) -> Vec<LintDiagnostic> {
    lint_v2_source(source, "probe.antics").unwrap_or_else(|e| panic!("lint failed: {e}\n{source}"))
}

fn of(source: &str, rule: &str) -> Vec<LintDiagnostic> {
    lint(source)
        .into_iter()
        .filter(|d| d.rule == rule)
        .collect()
}

fn one(source: &str, rule: &str) -> LintDiagnostic {
    let found = of(source, rule);
    assert_eq!(
        found.len(),
        1,
        "expected one {rule} in\n{source}\ngot {found:#?}"
    );
    found.into_iter().next().unwrap()
}

fn none(source: &str, rule: &str) {
    let found = of(source, rule);
    assert!(
        found.is_empty(),
        "unexpected {rule} in\n{source}\n{found:#?}"
    );
}

/// The 1-based line of the first line of `source` containing `needle`.
fn line_of(source: &str, needle: &str) -> usize {
    source
        .lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} not in source"))
        + 1
}
