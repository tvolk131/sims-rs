//! `.antics` v2 linter (`sims-antics lint`).
//!
//! Every fixture here is synthetic (GUIDs in the clean-room 0x7E00_xxxx range). Each rule
//! has at least one positive and one negative case.

use crate::v2_helpers::{line_of, lint, none, of, one};
use sims_antics::v2::lint::{
    ENUM_WILDCARD_ALL_COVERED, LINT_RULES, LintInput, Severity, diagnostics_to_json, lint_v2_paths,
    lint_v2_source, lint_v2_sources, render_diagnostic,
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
