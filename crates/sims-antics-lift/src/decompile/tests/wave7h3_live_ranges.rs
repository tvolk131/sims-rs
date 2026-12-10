//! v3.3 Wave 7H-3: a binding read once where the next statement first evaluates anything,
//! moved into that read, or its live range split and folded as `let x = if ..`
//! ([`live_range_fixes`]). The ladder keeps each one where its tree's proof holds; these pin
//! what the pass proposes, and the behavioral lifts.

use super::super::live_ranges::live_range_fixes;
use super::*;

/// An object whose tree 4300 has `body` (at the tree body's indent, 8 spaces).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n    c: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_7F03;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self) -> bool {{\n{body}    }}\n}}\n"
    )
}

/// The tree body of `text` (its lines between the `fn f` line and the tree's `}`).
fn body_of(text: &str) -> String {
    let start = text.find("fn f(&mut self) -> bool {\n").expect("tree") + 26;
    let end = text[start..].find("\n    }\n}\n").expect("end") + start + 1;
    text[start..end].to_owned()
}

fn with_fixes(text: &str, fixes: &[sims_antics_lint::LintFix]) -> String {
    let refs: Vec<&sims_antics_lint::LintFix> = fixes.iter().collect();
    sims_antics_lint::apply_fix_plan_raw(text, &refs)
        .expect("fixes apply")
        .source
}

fn compiles(text: &str) {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"));
}

/// The body `body` becomes with every proposed fix, which still compiles.
fn rewritten(body: &str) -> String {
    let text = object(body);
    let after = with_fixes(&text, &live_range_fixes(&text));
    compiles(&after);
    body_of(&after)
}

fn behavioral() -> DecompileV2Options {
    DecompileV2Options {
        behavioral: true,
        ..DecompileV2Options::default()
    }
}

#[test]
fn a_draw_read_once_moves_into_its_test() {
    assert_eq!(
        rewritten(
            "        #[temp(0)] let roll = random(4);
        if roll == 0 {
            self.a = 1;
        }
        true
"
        ),
        "        if random(4) == 0 {\n            self.a = 1;\n        }\n        true\n"
    );
    // A scrutinee, an assignment's value and a `let`'s initializer are first reads too.
    assert_eq!(
        rewritten(
            "        let roll = random(3);
        match roll {
            0 => self.a = 1,
            _ => self.b = 1,
        }
        true
"
        ),
        "        match random(3) {\n            0 => self.a = 1,\n            _ => self.b = 1,\n        }\n        true\n"
    );
    assert_eq!(
        rewritten("        let v = self.b;\n        self.a = v + 1;\n        true\n"),
        "        self.a = self.b + 1;\n        true\n"
    );
}

#[test]
fn an_overwritten_binding_splits_and_folds() {
    assert_eq!(
        rewritten(
            "        #[temp(1)] let mut roll = random(100);
        if roll > 75 && self.b > 18 {
            roll = -1;
        } else {
            roll = 0;
        }
        self.c = roll;
        true
"
        ),
        "        #[temp(1)] let roll = if random(100) > 75 && self.b > 18 { -1 } else { 0 };\n        self.c = roll;\n        true\n"
    );
}

#[test]
fn a_binding_read_elsewhere_or_later_stays() {
    for body in [
        // Read again after its first read.
        "        let roll = random(4);\n        if roll == 0 {\n            self.a = 1;\n        }\n        self.b = roll;\n        true\n",
        // Not the first operand evaluated.
        "        let roll = random(4);\n        if self.a == 0 && roll == 0 {\n            self.a = 1;\n        }\n        true\n",
        // Read twice in the statement.
        "        let v = self.b;\n        self.a = v + v;\n        true\n",
        // A loop test runs again.
        "        let mut v = self.b;\n        while v > 0 {\n            v -= 1;\n        }\n        true\n",
        // Arithmetic stays a `let x = a op b;`.
        "        let v = self.b + 1;\n        self.a = v;\n        true\n",
        // Overwritten on one arm only: no fold, so no split.
        "        let mut v = random(9);\n        if v > 3 {\n            v = 0;\n        }\n        self.c = v;\n        true\n",
        // A comment between them stays with the binding.
        "        let v = self.b;\n        // why\n        self.a = v;\n        true\n",
    ] {
        let text = object(body);
        compiles(&text);
        assert!(live_range_fixes(&text).is_empty(), "{body}");
    }
}

#[test]
fn a_chain_of_reads_moves_one_at_a_time() {
    // `a` moves into `b`'s initializer, and `b` (overlapping that rewrite) waits a round.
    let text = object(
        "        let a = self.b;\n        let b = a;\n        if b == 2 {\n            self.c = 1;\n        }\n        true\n",
    );
    assert_eq!(live_range_fixes(&text).len(), 1);
}

#[test]
fn behavioral_lifts_a_draw_into_its_test() {
    let lifted = lift_source_with(
        &object(
            "        let roll = random(4);
        if roll > 2 {
            self.a = 1;
        }
        true
",
        ),
        &behavioral(),
    );
    assert!(lifted.contains("if random(4) > 2 {"), "{lifted}");
}

#[test]
fn behavioral_splits_a_pinned_draw() {
    let lifted = lift_source_with(
        &object(
            "        #[temp(1)] let mut roll = random(100);
        if roll > 75 && self.b > 18 {
            roll = -1;
        } else {
            roll = 0;
        }
        self.c = roll;
        true
",
        ),
        &behavioral(),
    );
    assert!(
        lifted.contains("let roll_1 = if random(100) > 75 {"),
        "{lifted}"
    );
}

#[test]
fn a_reassigned_binding_takes_the_assignment_as_its_let() {
    assert_eq!(
        rewritten(
            "        let mut roll = random(100);
        roll = if roll > 75 { -1 } else { 0 };
        self.c = roll;
        true
"
        ),
        "        let mut roll = if random(100) > 75 { -1 } else { 0 };\n        self.c = roll;\n        true\n"
    );
}

#[test]
fn a_draw_a_test_may_skip_stays() {
    // The right operand of `&&` / `||` need not run: a draw read there stays where it is
    // drawn on every path.
    for test in [
        "false && roll > 2",
        "true || roll > 2",
        "self.a == 1 && roll > 2",
        "self.a == 1 || roll > 2",
    ] {
        let text = object(&format!(
            "        let roll = random(4);\n        if {test} {{\n            self.c = 1;\n        }}\n        true\n"
        ));
        assert!(live_range_fixes(&text).is_empty(), "{test}");
    }
}

#[test]
fn behavioral_moves_a_chain_of_reads_over_rounds() {
    let lifted = lift_source_with(
        &object(
            "        let a = self.b;\n        let b = a;\n        if b == 2 {\n            self.c = 1;\n        }\n        true\n",
        ),
        &behavioral(),
    );
    // (the lift names the fields by attribute: `b` is `attr_1`)
    assert!(lifted.contains("if self.attr_1 == 2 {"), "{lifted}");
    assert!(!lifted.contains("let "), "{lifted}");
}
