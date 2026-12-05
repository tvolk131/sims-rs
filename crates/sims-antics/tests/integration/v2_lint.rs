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
    obj_with("", "", members)
}

/// Wraps object members in a synthetic object whose struct has the extra `fields` (after
/// `level`) and whose `impl Object` has the `hooks`.
fn obj_with(fields: &str, hooks: &str, members: &str) -> String {
    format!(
        "enum Mode {{\n    Off,\n    Low,\n    High\n}}\n\nstruct SynthProbe {{\n    mode: Mode,\n    _pad_1: i16,\n    level: i16,\n{fields}}}\n\nimpl Default for SynthProbe {{\n    fn default() -> Self {{\n        Self {{\n            mode: Mode::Off,\n        }}\n    }}\n}}\n\nimpl Object for SynthProbe {{\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E00_0100;\n    const PRICE: u16 = 1;\n    const SPRITE: Sprite = Sprite::procedural(\"floor_lamp\", #101010, #202020, #303030);\n{hooks}}}\n\nimpl SynthProbe {{\n{members}\n}}\n"
    )
}

/// [`obj_with`] with only the extra struct `fields`.
fn obj_fields(fields: &str, members: &str) -> String {
    obj_with(fields, "", members)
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
        "    #[bhav(label = \"Probe\")] fn probe(&mut self, sim: &mut Sim) {{\n        self.level = 0;\n        self.mode = Mode::Off;\n{body}\n    }}"
    ))
}
