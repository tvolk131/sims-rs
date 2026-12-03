//! Integration tests for v2.23: the `manual_while` lint and the lift's
//! `loop { if c { break; } .. }` as `while !c { .. }`, and the engine words and generic
//! routines `sims-vm` now gives one meaning (`route_cost`, `outdoor_rule`, `snap_blocker`,
//! `censor`; `GenericRoutine::JoinFamily`, `SetPendingFootprintExtension`, `NoOp`).
//!
//! Every object, identifier and GUID (`0x7E23_xxxx`) here is synthetic.

use sims_antics::v2::decompile::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::v2::fmt::is_v2_formatted;
use sims_antics::v2::lint::{
    LINT_RULES, LintDiagnostic, LintInput, MANUAL_WHILE, fix_v2_input, is_advisory_rule,
    lint_v2_source,
};
use sims_antics::v2::{PackResolverConfig, compile_v2_source};
use sims_formats::iff::Iff;

fn compile(src: &str) -> Vec<u8> {
    compile_v2_source("v2_23.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected compile ok, got: {e}\n--- source ---\n{src}"))
        .iff_bytes
}

/// An object with `members` in it.
fn object(members: &str) -> String {
    format!(
        "object \"Synth Loops\" {{\n    guid: 0x7E23_0001;\n    price: 10;\n    state n: i16 = 0;\n    state m: i16 = 0;\n{members}\n}}\n"
    )
}

/// `#[bhav(id = 4300)] fn work` running `body`.
fn tree(body: &str) -> String {
    object(&format!(
        "    fn ready(&self) -> bool {{\n        self.m > 2\n    }}\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n{body}\n    }}"
    ))
}

/// An interaction whose run body (`sim` is the Sim) is `body`.
fn interaction(body: &str) -> String {
    object(&format!(
        "    interaction \"Poke\" {{\n        run(&mut self, sim) {{\n{body}\n        }}\n    }}"
    ))
}

fn lint(src: &str) -> Vec<LintDiagnostic> {
    lint_v2_source(src, "v2_23.antics").unwrap_or_else(|e| panic!("lint: {e}\n{src}"))
}

fn of_rule(src: &str, rule: &str) -> Vec<LintDiagnostic> {
    lint(src).into_iter().filter(|d| d.rule == rule).collect()
}

/// `lint --fix` on `src`.
fn fixed(src: &str) -> String {
    let input = LintInput {
        name: "v2_23.antics".to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    };
    fix_v2_input(&input).expect("fix").fixed_source
}

// ---- manual_while ----

#[test]
fn manual_while_is_registered_and_gated() {
    assert!(LINT_RULES.iter().any(|r| r.name == MANUAL_WHILE));
    assert!(!is_advisory_rule(MANUAL_WHILE));
}

/// Each loop head and the `while` test `lint --fix` writes for it: a compare is wrapped, a
/// call gains `!`, a negated group or call loses it.
#[test]
fn a_loop_that_starts_by_breaking_is_a_while_with_the_same_bytes() {
    for (test, negated) in [
        ("self.n == 3", "!(self.n == 3)"),
        ("self.ready()", "!self.ready()"),
        ("!self.ready()", "self.ready()"),
        ("!(self.n < 3)", "self.n < 3"),
        // A block inside a group is part of the test.
        (
            "(if self.n == 3 { 1 } else { 2 }) == 1",
            "!((if self.n == 3 { 1 } else { 2 }) == 1)",
        ),
    ] {
        let src = tree(&format!(
            "        loop {{\n            if {test} {{\n                break;\n            }}\n            self.m += 1;\n            sleep(1);\n        }}"
        ));
        let found = of_rule(&src, MANUAL_WHILE);
        assert_eq!(found.len(), 1, "{test}\n{found:#?}");
        let d = &found[0];
        assert_eq!(
            d.suggestion.as_deref(),
            Some(format!("while {negated} {{").as_str()),
            "{d:#?}"
        );
        let after = fixed(&src);
        // `fmt` writes a block in the test over several lines.
        assert!(
            negated.contains('{')
                || after.contains(&format!(
                    "        while {negated} {{\n            self.m += 1;"
                )),
            "{after}"
        );
        assert!(after.contains("        while !") || after.contains("        while self"));
        assert!(!after.contains("loop {"), "{after}");
        assert_eq!(compile(&src), compile(&after), "{test}");
        assert!(of_rule(&after, MANUAL_WHILE).is_empty(), "{after}");
    }
}

#[test]
fn a_labelled_loop_keeps_its_label() {
    let src = tree(
        "        'outer: loop {\n            if self.n == 3 {\n                break;\n            }\n            if self.ready() {\n                break 'outer;\n            }\n            sleep(1);\n        }",
    );
    let after = fixed(&src);
    assert!(
        after.contains("        'outer: while !(self.n == 3) {\n"),
        "{after}"
    );
    assert_eq!(compile(&src), compile(&after));
}

#[test]
fn other_loop_heads_are_not_reported() {
    for body in [
        // An `else`.
        "        loop {\n            if self.n == 3 {\n                break;\n            } else {\n                self.m = 1;\n            }\n            sleep(1);\n        }",
        // A labelled break leaves another loop.
        "        'outer: loop {\n            loop {\n                if self.n == 3 {\n                    break 'outer;\n                }\n                sleep(1);\n            }\n        }",
        // Nothing after the test.
        "        loop {\n            if self.ready() {\n                break;\n            }\n        }",
        // More than a `break` in the body.
        "        loop {\n            if self.n == 3 {\n                self.m = 0;\n                break;\n            }\n            sleep(1);\n        }",
        // The test is not first.
        "        loop {\n            sleep(1);\n            if self.n == 3 {\n                break;\n            }\n        }",
        // A comment would be lost.
        "        loop {\n            // wait for three\n            if self.n == 3 {\n                break;\n            }\n            sleep(1);\n        }",
        // A compound test: `!(a && b)` lowers as `!a || !b`, other nodes.
        "        loop {\n            if self.n == 3 && self.ready() {\n                break;\n            }\n            sleep(1);\n        }",
    ] {
        let src = tree(body);
        compile(&src);
        assert!(of_rule(&src, MANUAL_WHILE).is_empty(), "{src}");
    }
}

/// `if let` binds: it is no test to negate. The source builds, so the byte trial runs.
#[test]
fn an_if_let_loop_head_is_not_reported() {
    let src = object(
        "    #[bhav] #[ret(temp = 2)] fn halve(&mut self, x: i16) -> Option<i16> {\n        if x < 2 {\n            return None;\n        }\n        Some(x / 2)\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        loop {\n            if let Some(k) = self.halve(self.n) {\n                break;\n            }\n            sleep(1);\n        }\n    }",
    );
    compile(&src);
    assert!(of_rule(&src, MANUAL_WHILE).is_empty(), "{src}");
}

/// Lifts the object `src` compiles to: every tree proven (strict: the same bytes), the text
/// formatted, clean of all but the advisory rules, and building again (strict: to `src`'s
/// bytes).
fn lift(src: &str, behavioral: bool) -> String {
    let iff = Iff::parse(compile(src)).expect("parse IFF");
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
    assert!(report.compiled, "{}", report.source);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    assert!(
        is_v2_formatted(&report.source).expect("fmt"),
        "{}",
        report.source
    );
    let lints: Vec<_> = lint(&report.source)
        .into_iter()
        .filter(|d| !is_advisory_rule(d.rule))
        .collect();
    assert!(lints.is_empty(), "{lints:#?}\n{}", report.source);
    let rebuilt = compile(&report.source);
    if !behavioral {
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical)),
            "{:?}",
            report.trees
        );
        assert_eq!(rebuilt, compile(src), "{}", report.source);
    }
    report.source
}

#[test]
fn the_lift_writes_head_tested_loops_as_while() {
    let src = tree(
        "        while !self.ready() {\n            self.m += 1;\n            sleep(1);\n        }\n        while !(self.n == 3) {\n            self.n += 1;\n            sleep(1);\n        }",
    );
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let start = lifted.find("#[bhav(id = 4300").expect("tree 4300");
        let work = &lifted[start..];
        assert!(!work.contains("loop {"), "{lifted}");
        assert_eq!(work.matches("while ").count(), 2, "{lifted}");
    }
}

// ---- engine words and routines ----

#[test]
fn the_new_object_words_build_as_their_numbers() {
    for (name, n) in [
        ("route_cost", 10),
        ("outdoor_rule", 30),
        ("snap_blocker", 54),
    ] {
        let named = tree(&format!(
            "        self.{name} = 1;\n        if stack_obj.{name} == 0 {{\n            self.n = self.{name};\n        }}"
        ));
        let numbered = tree(&format!(
            "        self.data[{n}] = 1;\n        if stack_obj.data[{n}] == 0 {{\n            self.n = self.data[{n}];\n        }}"
        ));
        assert_eq!(compile(&named), compile(&numbered), "{name}");
        // The number is reported, and the name is the rewrite.
        let found = of_rule(&numbered, "untyped_engine_field");
        assert!(
            found.iter().any(|d| d
                .suggestion
                .as_deref()
                .is_some_and(|s| s.contains(&format!(".{name}")))),
            "{name}: {found:#?}"
        );
    }
}

#[test]
fn censor_is_a_sim_word() {
    let named = interaction("            sim.censor = 128;\n            self.n = sim.censor;");
    let numbered =
        interaction("            sim.person[30] = 128;\n            self.n = sim.person[30];");
    assert_eq!(compile(&named), compile(&numbered));
    let found = of_rule(&numbered, "untyped_engine_field");
    assert!(
        found.iter().any(|d| d
            .suggestion
            .as_deref()
            .is_some_and(|s| s.contains("sim.censor"))),
        "{found:#?}"
    );
}

#[test]
fn the_new_generic_routines_are_their_numbers() {
    for (variant, n) in [
        ("JoinFamily", 4),
        ("SetPendingFootprintExtension", 15),
        ("NoOp", 41),
    ] {
        let named = format!(
            "use std::engine::GenericRoutine;\n\n{}",
            tree(&format!(
                "        if generic_call(GenericRoutine::{variant}) {{\n            self.n = 1;\n        }}"
            ))
        );
        let numbered = tree(&format!(
            "        if generic_call({n}) {{\n            self.n = 1;\n        }}"
        ));
        assert_eq!(compile(&named), compile(&numbered), "{variant}");
        let found = of_rule(&numbered, "untyped_engine_constant");
        assert!(
            found.iter().any(|d| d
                .suggestion
                .as_deref()
                .is_some_and(|s| s.contains(&format!("GenericRoutine::{variant}")))),
            "{variant}: {found:#?}"
        );
    }
}
