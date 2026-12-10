//! `.antics` v3.3 Wave 7H-3 lint tests: `collapsible_if` joining a level whose test is a
//! flat `||` group, parenthesized (`if a && (b || c)`, `if (a || b) && c`), within its limits
//! (one group, at most five tests, no group inside a group), and never in the lift's early
//! hoist or behavioral-candidate modes; `temp_binding` naming a register a statement stores
//! through `&mut temp[k]` and then reads itself.
//!
//! Every object, identifier and GUID (`0x7E3D_xxxx`) here is synthetic.

use crate::v2_helpers::{SOURCE_NAME, compile_bytes, fix_rule, of};
use sims_antics_lint::{
    COLLAPSIBLE_IF, TEMP_BINDING, apply_fix_plan, lint_v2_common_tail_candidates,
    lint_v2_common_tail_hoists, lint_v2_temp_bindings,
};

/// An object with `mood`, `level` and `pace` words, whose tree `act` (4400, `-> bool`)
/// holds `body`, with a helper tree `ready` (4401).
fn act(body: &str) -> String {
    format!(
        "use std::rel::try_daily;\n\nstruct SynthKite {{\n    mood: i16,\n    level: i16,\n    pace: i16,\n}}\n\nimpl Default for SynthKite {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n            level: 0,\n            pace: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthKite {{\n    const NAME: &str = \"Synth Kite\";\n    const GUID: u32 = 0x7E3D_0073;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthKite {{\n    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4401)]\n    fn ready(&mut self) -> bool {{\n        self.level > 2\n    }}\n}}\n"
    )
}

/// `if OUTER { if INNER { return false; } } true`.
fn nested(outer: &str, inner: &str) -> String {
    act(&format!(
        "        if {outer} {{\n            if {inner} {{\n                return false;\n            }}\n        }}\n        true\n"
    ))
}

#[test]
fn a_guarded_or_test_joins_parenthesized() {
    let (_, out) = fix_rule(
        &nested("self.ready()", "self.mood == 1 || self.level == 2"),
        COLLAPSIBLE_IF,
    );
    assert!(
        out.contains("if self.ready() && (self.mood == 1 || self.level == 2) {"),
        "{out}"
    );
    let (_, out) = fix_rule(
        &nested("self.mood == 1 || self.level == 2", "self.ready()"),
        COLLAPSIBLE_IF,
    );
    assert!(
        out.contains("if (self.mood == 1 || self.level == 2) && self.ready() {"),
        "{out}"
    );
}

#[test]
fn a_join_past_its_limits_stays_nested() {
    for (outer, inner) in [
        // Two groups.
        (
            "self.mood == 1 || self.level == 2",
            "self.pace == 3 || self.ready()",
        ),
        // Six tests.
        (
            "self.mood == 1 && self.level == 2 && self.pace == 3",
            "self.mood == 4 || self.level == 5 || self.ready()",
        ),
        // A group inside a group.
        (
            "self.ready()",
            "self.mood == 1 || (self.level == 2 && self.pace == 3)",
        ),
    ] {
        let src = nested(outer, inner);
        compile_bytes(&src);
        assert!(of(&src, COLLAPSIBLE_IF).is_empty(), "{outer} / {inner}");
    }
}

#[test]
fn early_lift_modes_join_no_or_group() {
    let src = nested("self.ready()", "self.mood == 1 || self.level == 2");
    for diags in [
        lint_v2_common_tail_hoists(&src, SOURCE_NAME).expect("hoists"),
        lint_v2_common_tail_candidates(&src, SOURCE_NAME).expect("candidates"),
    ] {
        assert!(diags.iter().all(|d| d.rule != COLLAPSIBLE_IF), "{diags:#?}");
    }
    // A plain `&&` join is still proposed there.
    let src = nested("self.ready()", "self.mood == 1");
    let diags = lint_v2_common_tail_hoists(&src, SOURCE_NAME).expect("hoists");
    assert!(diags.iter().any(|d| d.rule == COLLAPSIBLE_IF), "{diags:#?}");
}

#[test]
fn a_register_a_test_stores_and_its_own_body_reads_is_named() {
    let src = act(
        "        unsafe {\n            if try_daily(&mut temp[0]) {\n                self.level = temp[0];\n                temp[0] -= 1;\n            }\n        }\n        true\n",
    );
    let diags: Vec<_> = lint_v2_temp_bindings(&src, SOURCE_NAME)
        .expect("lints")
        .into_iter()
        .filter(|d| d.rule == TEMP_BINDING)
        .collect();
    assert!(!diags.is_empty(), "{src}");
    let fixes: Vec<_> = diags.iter().filter_map(|d| d.fix.as_ref()).collect();
    let picked = sims_antics_lint::select_non_overlapping_fixes(&fixes);
    let out = apply_fix_plan(&src, &picked).expect("apply").source;
    assert!(
        out.contains("        #[temp(0)]\n        let mut value: i16;\n        unsafe {\n            if try_daily(&mut value) {\n                self.level = value;\n                value -= 1;"),
        "{out}"
    );
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
    // The block holds no register any more: `unused_unsafe` takes it away.
    let (_, out) = fix_rule(&out, sims_antics_lint::UNUSED_UNSAFE);
    assert!(
        out.contains("        let mut value: i16;\n        if try_daily(&mut value) {\n"),
        "{out}"
    );
    // The name read on the right of `&&` after the store on its left reads that store (Wave
    // 7J-1), so that test names its register too.
    let src = act(
        "        unsafe {\n            if try_daily(&mut temp[0]) && temp[0] > 2 {\n                self.level = temp[0];\n            }\n        }\n        true\n",
    );
    let diags: Vec<_> = lint_v2_temp_bindings(&src, SOURCE_NAME)
        .expect("lints")
        .into_iter()
        .filter(|d| d.rule == TEMP_BINDING)
        .collect();
    let fixes: Vec<_> = diags.iter().filter_map(|d| d.fix.as_ref()).collect();
    assert!(!fixes.is_empty(), "{src}");
    let picked = sims_antics_lint::select_non_overlapping_fixes(&fixes);
    let out = apply_fix_plan(&src, &picked).expect("apply").source;
    assert!(
        out.contains(
            "if try_daily(&mut value) && value > 2 {\n                self.level = value;"
        ),
        "{out}"
    );
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
    // Nor is one with a branch opening on a test of it: the lift joins the two tests.
    for src in [
        "        unsafe {\n            if try_daily(&mut temp[0]) {\n                if temp[0] > 80 {\n                    self.level = 1;\n                }\n            }\n        }\n        true\n",
        "        unsafe {\n            if !try_daily(&mut temp[0]) {\n                self.mood = 2;\n            } else {\n                if temp[0] > 80 {\n                    self.level = 1;\n                }\n                self.mood = 2;\n            }\n        }\n        true\n",
    ] {
        let src = act(src);
        assert!(
            lint_v2_temp_bindings(&src, SOURCE_NAME)
                .expect("lints")
                .iter()
                .all(|d| d.rule != TEMP_BINDING),
            "{src}"
        );
    }
}

#[test]
fn a_name_another_member_uses_is_still_free() {
    let body = "        unsafe {\n            if try_daily(&mut temp[0]) {\n                self.level = temp[0];\n                temp[0] -= 1;\n            }\n        }\n        true\n";
    // `ready` keeps a local `value` of its own: `act`'s locals are its own, so `act` may
    // name its register `value` too.
    let src = act(body).replace(
        "        self.level > 2\n",
        "        let value = self.level;\n        value > 2\n",
    );
    let fixes: Vec<_> = lint_v2_temp_bindings(&src, SOURCE_NAME)
        .expect("lints")
        .into_iter()
        .filter(|d| d.rule == TEMP_BINDING)
        .filter_map(|d| d.fix)
        .collect();
    let picked = sims_antics_lint::select_non_overlapping_fixes(&fixes.iter().collect::<Vec<_>>());
    let out = apply_fix_plan(&src, &picked).expect("apply").source;
    assert!(
        out.contains("            if try_daily(&mut value) {\n"),
        "{out}"
    );
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
    // A `value` in `act` itself (here a parameter) keeps the register unnamed.
    let src = act(body).replace("fn act(&mut self)", "fn act(&mut self, value: i16)");
    assert!(
        lint_v2_temp_bindings(&src, SOURCE_NAME)
            .expect("lints")
            .iter()
            .all(|d| d.rule != TEMP_BINDING),
        "{src}"
    );
}

#[test]
fn a_nested_binding_of_another_register_stays_with_the_outer_one() {
    let src = act(
        "        unsafe {\n            if try_daily(&mut temp[0]) {\n                if self.mood == 1 {\n                    temp[1] = 2;\n                } else {\n                    temp[1] = 3;\n                }\n                self.pace = temp[1];\n                self.level = temp[0];\n            }\n        }\n        true\n",
    );
    let fixes: Vec<_> = lint_v2_temp_bindings(&src, SOURCE_NAME)
        .expect("lints")
        .into_iter()
        .filter(|d| d.rule == TEMP_BINDING)
        .filter_map(|d| d.fix)
        .collect();
    assert_eq!(fixes.len(), 2, "{src}");
    let picked = sims_antics_lint::select_non_overlapping_fixes(&fixes.iter().collect::<Vec<_>>());
    let out = apply_fix_plan(&src, &picked).expect("apply").source;
    assert!(out.contains("if try_daily(&mut value) {"), "{out}");
    assert!(out.contains("self.pace = value_1;"), "{out}");
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
}

#[test]
fn a_member_extent_reads_past_quoted_braces_and_statement_attributes() {
    // The tree's label spells braces, or its first statement carries an attribute: `act`'s
    // extent is still its own header and block, so `ready`'s `value` leaves it free.
    for (label, first) in [
        ("a {b} }", ""),
        (
            "f",
            "        #[temp(2)]\n        let step = 1;\n        self.pace = step;\n",
        ),
    ] {
        let src = act(&format!(
            "{first}        unsafe {{\n            if try_daily(&mut temp[0]) {{\n                self.level = temp[0];\n                temp[0] -= 1;\n            }}\n        }}\n        true\n"
        ))
        .replace("#[bhav(id = 4400)]", &format!("#[bhav(id = 4400, label = \"{label}\")]"))
        .replace(
            "        self.level > 2\n",
            "        let value = self.level;\n        value > 2\n",
        );
        let fixes: Vec<_> = lint_v2_temp_bindings(&src, SOURCE_NAME)
            .expect("lints")
            .into_iter()
            .filter(|d| d.rule == TEMP_BINDING)
            .filter_map(|d| d.fix)
            .collect();
        let picked =
            sims_antics_lint::select_non_overlapping_fixes(&fixes.iter().collect::<Vec<_>>());
        let out = apply_fix_plan(&src, &picked).expect("apply").source;
        assert!(out.contains("if try_daily(&mut value) {"), "{out}");
        assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
    }
}

#[test]
fn an_if_storing_on_its_branches_keeps_the_binding_inside() {
    // The outer `if` stores `temp[0]` on its branches and reads it itself, but its test
    // stores nothing: the binding goes inside, before the inner `if` whose arms store it.
    let src = act(
        "        if self.mood == 1 {\n            if self.pace == 2 {\n                temp[0] = 3;\n            } else {\n                temp[0] = 4;\n            }\n            temp[0] *= 2;\n            self.level = temp[0];\n        } else {\n            temp[0] = 5;\n        }\n        true\n",
    );
    let fixes: Vec<_> = lint_v2_temp_bindings(&src, SOURCE_NAME)
        .expect("lints")
        .into_iter()
        .filter(|d| d.rule == TEMP_BINDING)
        .filter_map(|d| d.fix)
        .collect();
    let picked = sims_antics_lint::select_non_overlapping_fixes(&fixes.iter().collect::<Vec<_>>());
    let out = apply_fix_plan(&src, &picked).expect("apply").source;
    assert!(
        out.contains("            #[temp(0)]\n            let mut value: i16;\n            if self.pace == 2 {"),
        "{out}"
    );
    assert!(out.contains("            temp[0] = 5;"), "{out}");
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
}
