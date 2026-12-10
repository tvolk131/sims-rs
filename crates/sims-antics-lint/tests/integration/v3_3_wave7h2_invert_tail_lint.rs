//! `.antics` v3.3 Wave 7H-2 lint tests: `hoist_common_tail` on a plain
//! `if c { T } else { B; T }`, written `if !c { B } T` where `!c` reads as plainly as `c`
//! (a flipped comparison, a `!` dropped or added to one operand, `is_some` / `is_none`
//! swapped; never De Morgan), and `narrow_contexts` reading a statement's `#[stack_obj]`
//! attribute as no use of `self`.
//!
//! Every object, identifier and GUID (`0x7E3D_xxxx`) here is synthetic.

use crate::v2_helpers::{SOURCE_NAME, compile_bytes, of};
use sims_antics::v2::format_v2_source;
use sims_antics_lint::{
    HOIST_COMMON_TAIL, LintDiagnostic, LintFix, NARROW_CONTEXTS, apply_fix_plan,
    lint_v2_common_tail_candidates, lint_v2_common_tail_hoists, lint_v2_common_tails,
    lint_v2_narrow_contexts, select_non_overlapping_fixes,
};

/// An object with a `mood` and a `level` word, holding `items`.
fn object(items: &str) -> String {
    format!(
        "struct SynthCake {{\n    mood: i16,\n    level: i16,\n}}\n\nimpl Default for SynthCake {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n            level: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthCake {{\n    const NAME: &str = \"Synth Cake\";\n    const GUID: u32 = 0x7E3D_0071;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthCake {{\n{items}}}\n"
    )
}

/// `act` (tree 4400, `-> bool`) holding `body`, with helper trees `ready` (4401), `tidy`
/// (4402) and `pick` (4403, `-> Option<i16>`).
fn act(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4401)]\n    fn ready(&mut self) -> bool {{\n        self.level > 2\n    }}\n\n    #[bhav(id = 4402)]\n    fn tidy(&mut self) {{\n        self.mood = 0;\n    }}\n\n    #[bhav(id = 4403)]\n    #[ret(temp = 2)]\n    fn pick(&mut self) -> Option<i16> {{\n        if self.level > 1 {{\n            return Some(self.level);\n        }}\n        None\n    }}\n"
    ))
}

/// The candidates of `rule` in `src`.
fn candidates(src: &str, rule: &str) -> Vec<LintDiagnostic> {
    lint_v2_common_tail_candidates(src, SOURCE_NAME)
        .expect("candidates")
        .into_iter()
        .filter(|d| d.rule == rule)
        .collect()
}

/// `src` with every common-tail candidate applied, round after round, formatted.
fn all_rounds(src: &str) -> String {
    let mut text = src.to_owned();
    for _ in 0..8 {
        let diags = lint_v2_common_tail_candidates(&text, SOURCE_NAME).expect("candidates");
        let fixes: Vec<&LintFix> = diags.iter().filter_map(|d| d.fix.as_ref()).collect();
        let picked = select_non_overlapping_fixes(&fixes);
        if picked.is_empty() {
            break;
        }
        text = apply_fix_plan(&text, &picked).expect("apply").source;
    }
    format_v2_source(&text).expect("format")
}

/// `if TEST { self.tidy(); } else { self.mood = 1; self.level = 2; self.tidy(); }`.
fn shape(test: &str) -> String {
    act(&format!(
        "        if {test} {{\n            self.tidy();\n        }} else {{\n            self.mood = 1;\n            self.level = 2;\n            self.tidy();\n        }}\n        true\n"
    ))
}

/// `if TEST { self.mood = 1; self.level = 2; } self.tidy();`.
fn inverted(test: &str) -> String {
    act(&format!(
        "        if {test} {{\n            self.mood = 1;\n            self.level = 2;\n        }}\n        self.tidy();\n        true\n"
    ))
}

#[test]
fn the_cake_shape_inverts_its_test() {
    // `if obj == 0 { remove_hats(me); } else { ..; remove_hats(me); }`: the `then` holds only
    // the shared call, written once after `if obj != 0 { .. }`.
    let src = shape("self.level == 0");
    let found = candidates(&src, HOIST_COMMON_TAIL);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].suggestion.as_deref(), Some("self.tidy();"));
    let out = all_rounds(&src);
    assert_eq!(out, inverted("self.level != 0"));
    compile_bytes(&out);
    // The two calls were two nodes: one call builds other bytes, so `lint` (byte-checked)
    // does not report it; a behavioral lift proves it by tree.
    assert!(of(&src, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn each_simple_test_inverts_plainly() {
    for (test, want) in [
        ("self.level == 0", "self.level != 0"),
        ("self.level != 0", "self.level == 0"),
        ("self.level < 3", "self.level >= 3"),
        ("self.level <= 3", "self.level > 3"),
        ("self.level > 3", "self.level <= 3"),
        ("self.level >= 3", "self.level < 3"),
        ("self.level + 1 == temp[2]", "self.level + 1 != temp[2]"),
        ("self.level & 4 == 4", "self.level & 4 != 4"),
        ("!self.ready()", "self.ready()"),
        ("!(self.level == 1)", "self.level == 1"),
        (
            "!(self.ready() && self.level == 1)",
            "self.ready() && self.level == 1",
        ),
        ("self.ready()", "!self.ready()"),
        ("self.pick().is_some()", "self.pick().is_none()"),
        ("self.pick().is_none()", "self.pick().is_some()"),
    ] {
        let src = shape(test);
        compile_bytes(&src);
        let out = all_rounds(&src);
        assert_eq!(out, inverted(want), "`{test}`");
        compile_bytes(&out);
    }
}

#[test]
fn a_compound_or_unclear_test_is_not_inverted() {
    // No De Morgan, no `!(..)` around a `&&` / `||`, nothing that is not a comparison, a
    // `!`, a predicate or one operand.
    for test in [
        "self.level == 0 && self.ready()",
        "self.level == 0 || self.ready()",
        "self.ready() == true || self.level > 4",
        "self.level /* low */ == 0",
    ] {
        let src = shape(test);
        assert!(
            candidates(&src, HOIST_COMMON_TAIL).is_empty(),
            "`{test}`: {:#?}",
            candidates(&src, HOIST_COMMON_TAIL)
        );
    }
    // An `if let` has no plain negation.
    let if_let = act(
        "        if let Some(v) = self.pick() {\n            self.tidy();\n        } else {\n            self.mood = 1;\n            self.tidy();\n        }\n        true\n",
    );
    compile_bytes(&if_let);
    assert!(candidates(&if_let, HOIST_COMMON_TAIL).is_empty());
    // Both branches only the tail: `if !c {}` would say nothing.
    let alike = act(
        "        if self.ready() {\n            self.tidy();\n        } else {\n            self.tidy();\n        }\n        true\n",
    );
    assert!(candidates(&alike, HOIST_COMMON_TAIL).is_empty());
    // An `else if` chain keeps its order.
    let chain = act(
        "        if self.ready() {\n            self.tidy();\n        } else if self.level == 3 {\n            self.mood = 2;\n            self.tidy();\n        } else {\n            self.mood = 3;\n            self.tidy();\n        }\n        true\n",
    );
    assert!(candidates(&chain, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn an_edge_tail_inverted_through_a_bang_builds_the_same_bytes() {
    // `break;` is an edge, and `!c` swaps the test node's edges: `lint` reports these.
    for (test, want) in [
        ("!self.ready()", "self.ready()"),
        ("self.ready()", "!self.ready()"),
        ("!(self.level == 1)", "self.level == 1"),
    ] {
        let src = act(&format!(
            "        loop {{\n            if {test} {{\n                break;\n            }} else {{\n                self.mood = 1;\n                break;\n            }}\n        }}\n        true\n"
        ));
        let found = of(&src, HOIST_COMMON_TAIL);
        assert_eq!(found.len(), 1, "`{test}`: {found:#?}");
        let fix = found[0].fix.as_ref().expect("fix");
        let out = apply_fix_plan(&src, &[fix]).expect("apply").source;
        assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
        assert!(
            out.contains(&format!(
                "            if {want} {{\n                self.mood = 1;\n            }}\n            break;\n"
            )),
            "{out}"
        );
    }
}

#[test]
fn the_lifts_early_hoists_leave_inversions_to_its_final_rounds() {
    // The lift's early hoists run before its temp bindings and `first()` finds; an inverted
    // test there could cost those passes a site, so only its final rounds invert.
    let hoists = |src: &str| -> usize {
        lint_v2_common_tail_hoists(src, SOURCE_NAME)
            .expect("hoists")
            .iter()
            .filter(|d| d.rule == HOIST_COMMON_TAIL)
            .count()
    };
    let finals = |src: &str| -> usize {
        lint_v2_common_tails(src, SOURCE_NAME)
            .expect("tails")
            .iter()
            .filter(|d| d.rule == HOIST_COMMON_TAIL)
            .count()
    };
    let edge = |then: &str, other: &str| {
        act(&format!(
            "        loop {{\n            if self.ready() {{\n{then}            }} else {{\n{other}            }}\n        }}\n        true\n"
        ))
    };
    let (tail, longer) = (
        "                break;\n",
        "                self.mood = 1;\n                break;\n",
    );
    let inverting = edge(tail, longer);
    assert_eq!(finals(&inverting), 1);
    assert_eq!(hoists(&inverting), 0);
    // The mirror shape needs no inversion: the early hoists keep it.
    let mirror = edge(longer, tail);
    assert_eq!(finals(&mirror), 1);
    assert_eq!(hoists(&mirror), 1);
}

#[test]
fn a_tail_the_else_shares_behind_another_statement_inverts() {
    // The `else` ends `self.level = 2; self.tidy();`, the `then` `self.tidy();`: hoisting the
    // call leaves the `else` its other statements.
    let src = act(
        "        if self.ready() {\n            self.tidy();\n        } else {\n            self.mood = 1;\n            self.level = 2;\n            self.tidy();\n        }\n        true\n",
    );
    assert_eq!(all_rounds(&src), inverted("!self.ready()"));
    // The mirror shape (`else` holding only the tail) hoists as before, test unchanged.
    let mirror = act(
        "        if self.ready() {\n            self.mood = 1;\n            self.level = 2;\n            self.tidy();\n        } else {\n            self.tidy();\n        }\n        true\n",
    );
    assert_eq!(all_rounds(&mirror), inverted("self.ready()"));
}

#[test]
fn a_tail_naming_an_else_binding_stays() {
    let src = act(
        "        if self.ready() {\n            self.mood = 0;\n        } else {\n            let x = self.level + 1;\n            self.level = x;\n            self.mood = 0;\n        }\n        true\n",
    );
    assert_eq!(candidates(&src, HOIST_COMMON_TAIL).len(), 1);
    let named = act(
        "        if self.ready() {\n            self.mood = 0;\n        } else {\n            let mood = self.level + 1;\n            self.level = 2;\n            self.mood = mood;\n        }\n        true\n",
    );
    assert!(candidates(&named, HOIST_COMMON_TAIL).is_empty());
}

// --- narrow_contexts and `#[stack_obj]` -------------------------------------------------------

/// `src` with `narrow_contexts`' byte-checked proposals applied, round after round.
fn narrowed(src: &str) -> String {
    let mut text = src.to_owned();
    for _ in 0..4 {
        let diags: Vec<LintDiagnostic> = lint_v2_narrow_contexts(&text, SOURCE_NAME)
            .expect("lint")
            .into_iter()
            .filter(|d| d.rule == NARROW_CONTEXTS)
            .collect();
        let fixes: Vec<&LintFix> = diags.iter().filter_map(|d| d.fix.as_ref()).collect();
        if fixes.is_empty() {
            break;
        }
        text = apply_fix_plan(&text, &fixes).expect("apply").source;
    }
    text
}

/// `find` (tree 4410) holding `body` under `&mut self`.
fn finder(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4410)]\n    fn find(&mut self, lot: &Lot) -> bool {{\n{body}        true\n    }}\n"
    ))
}

#[test]
fn a_stack_obj_attribute_is_no_use_of_self() {
    // `#[stack_obj]` only pins where the search leaves its object: the body names nothing of
    // the object and only reads the one it finds, so its receiver narrows.
    let src = finder(
        "        #[stack_obj]\n        if let Some(obj) = SetToNext::guid(0x0000_0042).first() {\n            let _ = obj.attr[1];\n        }\n",
    );
    let bytes = compile_bytes(&src);
    let out = narrowed(&src);
    assert!(
        out.contains("    fn find(&self, lot: &Lot) -> bool {\n"),
        "{out}"
    );
    assert_eq!(compile_bytes(&out), bytes);
    // A body writing `stack_obj` itself keeps `&mut self`.
    let writes = finder(
        "        stack_obj = 0;\n        if let Some(obj) = SetToNext::guid(0x0000_0042).first() {\n            let _ = obj.attr[1];\n        }\n",
    );
    compile_bytes(&writes);
    assert!(narrowed(&writes).contains("    fn find(&mut self, lot: &Lot) -> bool {\n"));
}

#[test]
fn a_tree_taking_the_cursor_keeps_its_pinned_step_as_a_use_of_self() {
    // Its caller may pass `self` as the cursor `o`: `o.attr[0] = 2;` would write the object,
    // so the attribute still holds the receiver (review round 1).
    let src = object(
        "    #[bhav(id = 4420)]\n    fn act(&mut self, lot: &Lot, #[stack_obj] o: Object) -> bool {\n        o.attr[0] = 2;\n        #[stack_obj]\n        return SetToNext::guid(0x7E3D_0099).first().is_some();\n    }\n\n    #[bhav(id = 4421)]\n    fn caller(&mut self, lot: &Lot) -> bool {\n        self.act(lot, self.id)\n    }\n",
    );
    compile_bytes(&src);
    let out = narrowed(&src);
    assert!(
        out.contains("    fn act(&mut self, lot: &Lot, #[stack_obj] o: Object) -> bool {\n"),
        "{out}"
    );
}

/// `src` with its one `hoist_common_tail` candidate applied, formatted.
fn hoisted_once(src: &str) -> String {
    let found = candidates(src, HOIST_COMMON_TAIL);
    assert_eq!(found.len(), 1, "{found:#?}");
    let fix = found[0].fix.as_ref().expect("fix");
    format_v2_source(&apply_fix_plan(src, &[fix]).expect("apply").source).expect("format")
}

#[test]
fn a_method_of_the_file_named_is_some_is_negated_not_swapped() {
    // The object's own `is_some` / `is_none` are no `Option` predicates: `!x` it is.
    let methods = "    #[bhav(id = 4430)]\n    fn is_some(&self) -> bool {\n        self.level > 2\n    }\n\n    #[bhav(id = 4431)]\n    fn is_none(&self) -> bool {\n        self.level > 3\n    }\n";
    let src = object(&format!(
        "    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n        if self.is_some() {{\n            return true;\n        }} else {{\n            self.mood = 1;\n            return true;\n        }}\n    }}\n\n{methods}"
    ));
    compile_bytes(&src);
    let out = hoisted_once(&src);
    assert!(
        out.contains("        if !self.is_some() {\n            self.mood = 1;\n        }\n        return true;\n"),
        "{out}"
    );
    compile_bytes(&out);
}

#[test]
fn a_bang_on_a_parenthesized_callee_keeps_its_groups() {
    // `!(f)()`: the group after the `!` is not the whole operand (review round 1).
    let src = act(
        "        if !(SynthCake::ready)(self) {\n            return true;\n        } else {\n            self.mood = 1;\n            return true;\n        }\n",
    );
    for d in candidates(&src, HOIST_COMMON_TAIL) {
        let fix = d.fix.as_ref().expect("fix");
        let out = apply_fix_plan(&src, &[fix]).expect("apply").source;
        assert!(out.contains("if (SynthCake::ready)(self) {"), "{out}");
    }
}

#[test]
fn a_test_holding_a_block_is_left_alone() {
    // `if x == unsafe { .. } {`: the first `{` after `if` opens the test's block, not the
    // branch's (review round 1).
    let src = act(
        "        if self.level == unsafe {\n            0\n        }\n        {\n            return true;\n        } else {\n            self.mood = 1;\n            return true;\n        }\n",
    );
    assert!(candidates(&src, HOIST_COMMON_TAIL).is_empty());
}
