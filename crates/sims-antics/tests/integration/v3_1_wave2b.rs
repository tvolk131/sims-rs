//! v3.1 Wave 2B: behavioral cleanups the lift is offered (`short_same_exit_guard`).

use crate::v2_helpers::{compile_bytes, of};
use sims_antics::v2::lint::{
    Applicability, LintDiagnostic, SHORT_SAME_EXIT_GUARD, lint_v2_behavioral_idioms,
};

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
