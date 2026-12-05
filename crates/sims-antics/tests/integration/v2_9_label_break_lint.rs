//! The lint follows `break 'b;` out of a labelled block (`'b: { .. }`): what a jump skips,
//! what it leaves live after the block, and what it makes unreachable inside it. #533 made the
//! walks see labelled blocks; these pin the flow through a `break 'b` for each rule that
//! follows it. All sources are synthetic. See
//! `docs/decisions/20261130-antics-indexed-tail-and-label-lint.md`.

use crate::v2_helpers::line_of;
use sims_antics::v2::lint::{LintDiagnostic, lint_v2_source};

/// A synthetic object whose tree `probe` runs `body` (the states are used elsewhere, so
/// `unused_decl` speaks only of locals).
fn tree(body: &str) -> String {
    format!(
        "struct SynthBreak {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthBreak {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthBreak {{\n    const NAME: &str = \"Synth Break\";\n    const GUID: u32 = 0x7E00_0890;\n}}\n\nimpl SynthBreak {{\n    #[bhav] fn uses(&mut self) {{\n        self.n = self.m;\n    }}\n\n    #[bhav] fn probe(&mut self) {{\n{body}\n    }}\n}}\n"
    )
}

/// The findings of `rule` in `source` (building `source` unless `allow_compile_err` is true).
fn of_checked(source: &str, rule: &str, expect_compile_err: bool) -> Vec<LintDiagnostic> {
    let res = sims_antics::compile_v2_source(
        "probe.antics",
        source,
        &sims_antics::v2::PackResolverConfig::default(),
    );
    if expect_compile_err {
        assert!(res.is_err(), "expected compile error:\n{source}");
    } else {
        res.unwrap_or_else(|e| panic!("must compile: {e}\n{source}"));
    }
    lint_v2_source(source, "probe.antics")
        .unwrap_or_else(|e| panic!("lint failed: {e}\n{source}"))
        .into_iter()
        .filter(|d| d.rule == rule)
        .collect()
}

/// The findings of `rule` in `source`, which must build.
fn of(source: &str, rule: &str) -> Vec<LintDiagnostic> {
    of_checked(source, rule, false)
}

/// The 1-based lines of the findings of `rule` in `source`.
fn lines(source: &str, rule: &str) -> Vec<usize> {
    of(source, rule).iter().map(|d| d.line).collect()
}

/// The 1-based lines of `uninitialized_local_read` findings in `source`, which must also fail to compile.
fn uninit_lines(source: &str) -> Vec<usize> {
    of_checked(source, UNINIT, true)
        .iter()
        .map(|d| d.line)
        .collect()
}

const UNINIT: &str = "uninitialized_local_read";
const UNREACHABLE: &str = "unreachable_code";

/// A local assigned before every `break 'b` and at the block's end is assigned after it.
#[test]
fn an_assignment_before_the_break_reaches_past_the_block() {
    let s = tree(
        "        let x: i16;\n        'b: { if self.m > 0 { x = 1; break 'b; } x = 2; }\n        self.n = x;",
    );
    assert_eq!(lines(&s, UNINIT), Vec::<usize>::new());
}

/// A block that assigns nothing on any path, `break 'b` or not, leaves the local unassigned.
#[test]
fn a_block_that_never_assigns_leaves_the_read_unassigned() {
    let s = tree(
        "        let x: i16;\n        'b: { if self.m > 0 { break 'b; } self.m = 2; }\n        self.n = x;",
    );
    assert_eq!(uninit_lines(&s), vec![line_of(&s, "self.n = x;")]);
}

/// A `break 'a` out of an inner block skips the rest of the outer one, read and all.
#[test]
fn a_break_to_an_outer_label_skips_the_outer_blocks_rest() {
    let s = tree(
        "        let x: i16;\n        'a: { 'b: { if self.m > 0 { break 'a; } x = 1; } self.n = x; }\n        self.m = 0;",
    );
    assert_eq!(lines(&s, UNINIT), Vec::<usize>::new());
    assert_eq!(lines(&s, "unused_label"), vec![line_of(&s, "'b: {")]);
    // The jump is the only way out of the inner block: a walk that missed it would see
    // `x = 1;` run, and no unassigned read.
    let skipped =
        tree("        let x: i16;\n        'a: { 'b: { break 'a; } x = 1; }\n        self.n = x;");
    assert_eq!(
        uninit_lines(&skipped),
        vec![line_of(&skipped, "self.n = x;")]
    );
}

/// Code after `break 'b` inside the block is unreachable; code after the block is not.
#[test]
fn code_after_the_break_is_unreachable_but_not_after_the_block() {
    let s = tree("        'b: { self.m = 3; break 'b; self.n = 1; }\n        self.n = 2;");
    assert_eq!(lines(&s, UNREACHABLE), vec![line_of(&s, "self.n = 1;")]);
}

/// A block that otherwise returns still goes on after itself when a `break 'b` leaves it.
#[test]
fn a_break_keeps_the_code_after_a_returning_block_live() {
    let live = tree("        'b: { if self.m > 0 { break 'b; } return; }\n        self.n = 2;");
    assert_eq!(lines(&live, UNREACHABLE), Vec::<usize>::new());
    let dead = tree("        'b: { if self.m > 0 { return; } return; }\n        self.n = 2;");
    assert_eq!(
        lines(&dead, UNREACHABLE),
        vec![line_of(&dead, "self.n = 2;")]
    );
}

/// A store before `break 'b` that nothing reads after the block is a store never read.
#[test]
fn a_store_before_the_break_that_nothing_reads_is_reported() {
    let s = tree("        let mut y = 1;\n        'b: { y = 2; break 'b; }\n        self.n = 3;");
    let found = of(&s, "unused_decl");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].message.contains("`y`"), "{found:#?}");
    let read =
        tree("        let mut y = 1;\n        'b: { y = 2; break 'b; }\n        self.n = y;");
    assert!(of(&read, "unused_decl").is_empty());
}
