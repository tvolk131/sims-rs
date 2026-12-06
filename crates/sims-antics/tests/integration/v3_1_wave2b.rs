//! v3.1 Wave 2B: behavioral cleanups the lift is offered (`short_same_exit_guard`), and
//! behavioral `prefer_void_fn` through a call's dead `?` (the checker knows which private
//! trees never return `false`).

use crate::equiv_helpers::{behavioral, check, verdict_of};
use crate::v2_helpers::{compile_bytes, of};
use sims_antics::v2::lint::{
    Applicability, LintDiagnostic, SHORT_SAME_EXIT_GUARD, lint_v2_behavioral_idioms,
};
use sims_antics::v2::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::verify::ResourceVerdict;
use sims_formats::iff::Iff;

fn probe(members: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct Probe {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Object for Probe {{\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E36_00B2;\n}}\n\nimpl Probe {{\n    #[bhav] #[ret(temp = 2)] fn halve(&mut self, x: i16) -> Option<i16> {{\n        if x < 2 {{\n            return None;\n        }}\n        Some(x / 2)\n    }}\n\n    #[bhav] fn ready(&mut self) -> bool {{\n        self.n > 1\n    }}\n\n{members}}}\n"
    )
}

/// The `short_same_exit_guard` candidates the behavioral lift is offered for `src`.
fn guards(src: &str) -> Vec<LintDiagnostic> {
    lint_v2_behavioral_idioms(src, "wave2b.antics")
        .expect("idioms")
        .into_iter()
        .filter(|d| d.rule == SHORT_SAME_EXIT_GUARD)
        .collect()
}

/// `src` with the one candidate's fix applied; it must still build.
#[track_caller]
fn rewritten(src: &str) -> String {
    let found = guards(src);
    assert_eq!(found.len(), 1, "{found:#?}");
    let fix = found[0].fix.as_ref().expect("a candidate fix");
    assert_eq!(fix.applicability, Applicability::MaybeIncorrect);
    let mut out = src.to_owned();
    for e in fix.edits.iter().rev() {
        out.replace_range(e.start..e.end, &e.replacement);
    }
    compile_bytes(&out);
    out
}

#[test]
fn a_guard_exiting_with_the_tail_value_runs_the_rest_under_the_opposite_test() {
    let src = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if self.n > 0 {\n            return true;\n        }\n        self.m = 1;\n        true\n    }\n",
    );
    let out = rewritten(&src);
    assert!(
        out.contains(
            "        if self.n <= 0 {\n            self.m = 1;\n        }\n        true\n"
        ),
        "{out}"
    );
    // Never a lint of `check` / `lint --fix`: the guard's own exit node goes.
    assert!(of(&src, SHORT_SAME_EXIT_GUARD).is_empty());
}

#[test]
fn a_negated_comparison_guard_loses_both_negations() {
    let src = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if !(self.n == 2) {\n            return false;\n        }\n        self.m = 1;\n        false\n    }\n",
    );
    let out = rewritten(&src);
    assert!(
        out.contains("        if self.n == 2 {\n            self.m = 1;\n        }\n"),
        "{out}"
    );
}

#[test]
fn a_let_else_guard_becomes_if_let() {
    let src = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        let Some(h) = self.halve(self.n) else {\n            return true;\n        };\n        self.m = h;\n        true\n    }\n",
    );
    let out = rewritten(&src);
    assert!(
        out.contains("        if let Some(h) = self.halve(self.n) {\n            self.m = h;\n        }\n        true\n"),
        "{out}"
    );
}

#[test]
fn a_guard_right_before_the_tail_keeps_only_its_effects() {
    let pure = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        self.m = 1;\n        if self.n > 0 {\n            return true;\n        }\n        true\n    }\n",
    );
    let out = rewritten(&pure);
    assert!(out.contains("        self.m = 1;\n        true\n"), "{out}");
    let call = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if !self.ready() {\n            return true;\n        }\n        true\n    }\n",
    );
    let out = rewritten(&call);
    assert!(
        out.contains("        let _ = self.ready();\n        true\n"),
        "{out}"
    );
}

#[test]
fn guards_with_another_exit_or_another_block_are_not_offered() {
    // The guard's exit is not the tail's value.
    let other = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if self.n > 0 {\n            return false;\n        }\n        self.m = 1;\n        true\n    }\n",
    );
    assert!(guards(&other).is_empty());
    // The guard sits in an `unsafe` block the tail is outside of.
    let nested = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        unsafe {\n            stack_obj = 0;\n            if self.n > 0 {\n                return true;\n            }\n        }\n        self.m = 1;\n        true\n    }\n",
    );
    compile_bytes(&nested);
    assert!(guards(&nested).is_empty(), "{:#?}", guards(&nested));
    // More than a short body after it.
    let long = probe(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        if self.n > 0 {\n            return true;\n        }\n        self.m = 1;\n        self.m = 2;\n        self.m = 3;\n        self.m = 4;\n        true\n    }\n",
    );
    assert!(guards(&long).is_empty());
}

// ---- never-false callees and behavioral `prefer_void_fn` ----

/// An object whose tree 4301 runs helper 4300 (`helper`) by `call`.
fn helper_and_caller(helper: &str, call: &str) -> String {
    probe(&format!(
        "    #[bhav(id = 4300)]\n{helper}\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) -> bool {{\n        {call}\n        self.m = 1;\n        true\n    }}\n"
    ))
}

#[test]
fn a_try_of_a_tree_that_never_returns_false_is_dead_to_the_behavioral_checker() {
    let always = "    fn bump(&mut self) -> bool {\n        self.n = 1;\n        true\n    }";
    let void = "    fn bump(&mut self) {\n        self.n = 1;\n    }";
    let tried = compile_bytes(&helper_and_caller(always, "self.bump()?;"));
    let plain = compile_bytes(&helper_and_caller(void, "self.bump();"));
    let report = check(&tried, &plain, behavioral());
    assert!(
        matches!(
            verdict_of(&report, 4301),
            ResourceVerdict::Equivalent { .. }
        ),
        "{report:#?}"
    );
    // A helper that may return `false`: the `?` leaves early, the plain call does not.
    let maybe = "    fn bump(&mut self) -> bool {\n        if self.n > 0 {\n            return false;\n        }\n        self.n = 1;\n        true\n    }";
    let tried = compile_bytes(&helper_and_caller(maybe, "self.bump()?;"));
    let dropped = compile_bytes(&helper_and_caller(maybe, "let _ = self.bump();"));
    let report = check(&tried, &dropped, behavioral());
    assert!(
        !matches!(
            verdict_of(&report, 4301),
            ResourceVerdict::Equivalent { .. }
        ),
        "{report:#?}"
    );
    // Through a chain: a helper that only tries one that never returns `false`.
    let chain = probe(
        "    #[bhav(id = 4300)]\n    fn bump(&mut self) -> bool {\n        self.n = 1;\n        true\n    }\n\n    #[bhav(id = 4302)]\n    fn relay(&mut self) -> bool {\n        self.bump()?;\n        true\n    }\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) -> bool {\n        self.relay()?;\n        self.m = 1;\n        true\n    }\n",
    );
    let plain_chain = chain.replacen("self.relay()?;", "let _ = self.relay();", 1);
    let report = check(
        &compile_bytes(&chain),
        &compile_bytes(&plain_chain),
        behavioral(),
    );
    assert!(
        matches!(
            verdict_of(&report, 4301),
            ResourceVerdict::Equivalent { .. }
        ),
        "{report:#?}"
    );
}

#[test]
fn the_behavioral_lift_drops_a_dead_try_and_writes_the_void_fn() {
    let src = helper_and_caller(
        "    fn bump(&mut self) -> bool {\n        self.n = 1;\n        true\n    }",
        "self.bump()?;",
    );
    let iff = Iff::parse(compile_bytes(&src)).expect("parse IFF");
    let lift = |behavioral: bool| {
        decompile_iff_to_v2_report(
            &iff,
            &DecompileV2Options {
                behavioral,
                ..DecompileV2Options::default()
            },
        )
        .expect("lift")
    };
    let report = lift(true);
    let lifted = &report.source;
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{lifted}",
        report.trees
    );
    assert!(!lifted.contains(")?;"), "{lifted}");
    assert!(
        !lifted.contains("-> bool {\n        self.n = 1;"),
        "{lifted}"
    );
    compile_bytes(lifted);
    // A strict lift keeps the caller's bytes: the `?` stays.
    let strict = lift(false);
    assert!(strict.source.contains(")?;"), "{}", strict.source);
}
