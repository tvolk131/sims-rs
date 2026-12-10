//! `.antics` v3.3 Wave 7E-2 lint tests: `collapsible_duplicate_else` (`if a { if b { T } else
//! { E } } else { E }` joined with `&&`), `collapsible_same_arms` (adjacent arms with the same
//! branch joined with `||`), both proposed as common-tail candidates
//! ([`lint_v2_common_tail_candidates`]), and the lift's `narrow_contexts` (each `&mut` a
//! signature no longer needs, written `&`).
//!
//! Every object, identifier and GUID (`0x7E3E_xxxx`) here is synthetic.

use crate::v2_helpers::{SOURCE_NAME, compile_bytes, of};
use sims_antics::v2::{format_v2_source, is_v2_formatted};
use sims_antics_lint::{
    COLLAPSIBLE_DUPLICATE_ELSE, COLLAPSIBLE_IF, COLLAPSIBLE_SAME_ARMS, LintDiagnostic, LintFix,
    NARROW_CONTEXTS, apply_fix_plan, lint_v2_common_tail_candidates, lint_v2_common_tail_hoists,
    lint_v2_narrow_contexts, lint_v2_source_for_lift, select_non_overlapping_fixes,
};

/// An object with a `mood` and a `level` word, holding `items`.
fn object(items: &str) -> String {
    format!(
        "struct SynthGate {{\n    mood: i16,\n    level: i16,\n}}\n\nimpl Default for SynthGate {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n            level: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthGate {{\n    const NAME: &str = \"Synth Gate\";\n    const GUID: u32 = 0x7E3E_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthGate {{\n{items}}}\n"
    )
}

/// `act` (tree 4500, `-> bool`) holding `body`, with a helper tree `ready` (4501).
fn act(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4501)]\n    fn ready(&mut self) -> bool {{\n        self.level > 2\n    }}\n"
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

/// `src` with every candidate of `rule` applied, round after round, formatted.
fn all_rounds(src: &str, rule: &str) -> String {
    let mut text = src.to_owned();
    for _ in 0..8 {
        let diags = candidates(&text, rule);
        let fixes: Vec<&LintFix> = diags.iter().filter_map(|d| d.fix.as_ref()).collect();
        let picked = select_non_overlapping_fixes(&fixes);
        if picked.is_empty() {
            break;
        }
        text = apply_fix_plan(&text, &picked).expect("apply").source;
    }
    format_v2_source(&text).expect("format")
}

/// `if <outer> { if <inner> { self.mood = 1; } else { E } } else { E }`, `E` resetting both
/// words, as the body of `act`.
fn dup_else(outer: &str, inner: &str) -> String {
    act(&format!(
        "        if {outer} {{\n            if {inner} {{\n                self.mood = 1;\n            }} else {{\n                self.mood = 0;\n                self.level = 3;\n            }}\n        }} else {{\n            self.mood = 0;\n            self.level = 3;\n        }}\n        true\n"
    ))
}

#[test]
fn a_duplicated_else_joins_the_tests_with_and() {
    let src = dup_else("self.ready()", "self.level == 2");
    assert_eq!(candidates(&src, COLLAPSIBLE_DUPLICATE_ELSE).len(), 1);
    let out = all_rounds(&src, COLLAPSIBLE_DUPLICATE_ELSE);
    assert_eq!(
        out,
        act(
            "        if self.ready() && self.level == 2 {\n            self.mood = 1;\n        } else {\n            self.mood = 0;\n            self.level = 3;\n        }\n        true\n"
        )
    );
    compile_bytes(&out);
}

#[test]
fn a_deeper_nest_joins_every_level_at_once() {
    let src = act(
        "        if self.ready() {\n            if self.level == 2 {\n                if self.mood < 5 {\n                    self.mood = 1;\n                } else {\n                    self.mood = 0;\n                }\n            } else {\n                self.mood = 0;\n            }\n        } else {\n            self.mood = 0;\n        }\n        true\n",
    );
    let found = candidates(&src, COLLAPSIBLE_DUPLICATE_ELSE);
    assert_eq!(
        found[0].suggestion.as_deref(),
        Some("if self.ready() && self.level == 2 && self.mood < 5 { .. } else { .. }")
    );
    let out = all_rounds(&src, COLLAPSIBLE_DUPLICATE_ELSE);
    assert_eq!(
        out,
        act(
            "        if self.ready() && self.level == 2 && self.mood < 5 {\n            self.mood = 1;\n        } else {\n            self.mood = 0;\n        }\n        true\n"
        )
    );
}

#[test]
fn an_or_test_is_parenthesized_under_and() {
    let out = all_rounds(
        &dup_else("self.ready() || self.level == 9", "self.level == 2"),
        COLLAPSIBLE_DUPLICATE_ELSE,
    );
    assert!(
        out.contains("if (self.ready() || self.level == 9) && self.level == 2 {"),
        "{out}"
    );
    compile_bytes(&out);
}

#[test]
fn a_duplicated_else_after_an_else_if_joins_in_place() {
    let src = act(
        "        if self.level == 7 {\n            self.mood = 4;\n        } else if self.ready() {\n            if self.level == 2 {\n                self.mood = 1;\n            } else {\n                return false;\n            }\n        } else {\n            return false;\n        }\n        true\n",
    );
    let out = all_rounds(&src, COLLAPSIBLE_DUPLICATE_ELSE);
    assert_eq!(
        out,
        act(
            "        if self.level == 7 {\n            self.mood = 4;\n        } else if self.ready() && self.level == 2 {\n            self.mood = 1;\n        } else {\n            return false;\n        }\n        true\n"
        )
    );
    compile_bytes(&out);
}

#[test]
fn a_duplicated_else_that_builds_the_same_bytes_is_reported() {
    // `return false;` is an edge, not a node: written once, the tree builds the same bytes.
    let src = act(
        "        if self.ready() {\n            if self.level == 2 {\n                self.mood = 1;\n            } else {\n                return false;\n            }\n        } else {\n            return false;\n        }\n        true\n",
    );
    let found = of(&src, COLLAPSIBLE_DUPLICATE_ELSE);
    assert_eq!(found.len(), 1, "{found:#?}");
    let fix = found[0].fix.as_ref().expect("fix");
    let out = apply_fix_plan(&src, &[fix]).expect("apply").source;
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
    assert!(is_v2_formatted(&out).expect("fmt"), "{out}");
}

#[test]
fn a_duplicated_else_left_alone() {
    // The `else`s differ.
    let differ = dup_else("self.ready()", "self.level == 2").replacen(
        "                self.level = 3;",
        "                self.level = 4;",
        1,
    );
    assert!(candidates(&differ, COLLAPSIBLE_DUPLICATE_ELSE).is_empty());
    // A comment in the copy the join drops.
    let comment = dup_else("self.ready()", "self.level == 2").replacen(
        "                self.mood = 0;",
        "                // inner reset\n                self.mood = 0;",
        1,
    );
    assert!(candidates(&comment, COLLAPSIBLE_DUPLICATE_ELSE).is_empty());
    // A join longer than the limit reads worse than the two branches.
    let long = dup_else(
        "self.level == 1000 + 2000 + 3000 + 4000 + 5000 + 6000",
        "self.mood == 1000 + 2000 + 3000 + 4000 + 5000 + 6000",
    );
    compile_bytes(&long);
    assert!(candidates(&long, COLLAPSIBLE_DUPLICATE_ELSE).is_empty());
    // Inside a guard scope.
    let guarded = act(&format!(
        "        let _g = on_drop(|| {{\n            self.mood = 9;\n        }});\n{}",
        dup_else("self.ready()", "self.level == 2")
            .split("fn act(&mut self) -> bool {\n")
            .nth(1)
            .and_then(|rest| rest.split("    }\n\n    #[bhav(id = 4501)]").next())
            .expect("body")
    ));
    compile_bytes(&guarded);
    assert!(candidates(&guarded, COLLAPSIBLE_DUPLICATE_ELSE).is_empty());
}

/// `if <a> { self.mood = 1; self.level = 2; } else if <b> { .. same .. } <tail>` in `act`.
fn same_arms(a: &str, b: &str, tail: &str) -> String {
    act(&format!(
        "        if {a} {{\n            self.mood = 1;\n            self.level = 2;\n        }} else if {b} {{\n            self.mood = 1;\n            self.level = 2;\n        }}{tail}\n        true\n"
    ))
}

#[test]
fn adjacent_same_arms_join_with_or() {
    let src = same_arms(
        "self.ready()",
        "self.level == 4",
        " else {\n            self.mood = 3;\n        }",
    );
    assert_eq!(candidates(&src, COLLAPSIBLE_SAME_ARMS).len(), 1);
    let out = all_rounds(&src, COLLAPSIBLE_SAME_ARMS);
    assert_eq!(
        out,
        act(
            "        if self.ready() || self.level == 4 {\n            self.mood = 1;\n            self.level = 2;\n        } else {\n            self.mood = 3;\n        }\n        true\n"
        )
    );
    compile_bytes(&out);
}

#[test]
fn a_run_of_same_arms_joins_at_once_mid_chain() {
    let src = act(
        "        if self.mood == 9 {\n            self.level = 0;\n        } else if self.level == 1 {\n            self.mood = 5;\n        } else if self.level == 3 && self.ready() {\n            self.mood = 5;\n        } else if self.level == 6 {\n            self.mood = 5;\n        } else if self.level == 8 {\n            self.mood = 7;\n        }\n        true\n",
    );
    let found = candidates(&src, COLLAPSIBLE_SAME_ARMS);
    assert_eq!(found.len(), 1, "{found:#?}");
    let out = all_rounds(&src, COLLAPSIBLE_SAME_ARMS);
    assert_eq!(
        out,
        act(
            "        if self.mood == 9 {\n            self.level = 0;\n        } else if self.level == 1 || self.level == 3 && self.ready() || self.level == 6 {\n            self.mood = 5;\n        } else if self.level == 8 {\n            self.mood = 7;\n        }\n        true\n"
        )
    );
    compile_bytes(&out);
}

#[test]
fn same_arms_that_build_the_same_bytes_are_reported() {
    let src = act(
        "        if self.ready() {\n            return false;\n        } else if self.level == 4 {\n            return false;\n        }\n        self.level += 1;\n        true\n",
    );
    assert_eq!(candidates(&src, COLLAPSIBLE_SAME_ARMS).len(), 1);
    let out = all_rounds(&src, COLLAPSIBLE_SAME_ARMS);
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
    let found = of(&src, COLLAPSIBLE_SAME_ARMS);
    assert_eq!(found.len(), 1, "{found:#?}");
}

#[test]
fn same_arms_left_alone() {
    // Different branches.
    let differ = same_arms("self.ready()", "self.level == 4", "").replacen(
        "            self.level = 2;\n        }\n",
        "            self.level = 5;\n        }\n",
        1,
    );
    assert!(candidates(&differ, COLLAPSIBLE_SAME_ARMS).is_empty());
    // A comment in the arm the join drops.
    let comment = same_arms("self.ready()", "self.level == 4", "").replacen(
        "} else if self.level == 4 {\n            self.mood = 1;",
        "} else if self.level == 4 {\n            // second arm\n            self.mood = 1;",
        1,
    );
    assert!(candidates(&comment, COLLAPSIBLE_SAME_ARMS).is_empty());
    // A join over the length limit.
    let long = same_arms(
        "self.level == 1000 + 2000 + 3000 + 4000 + 5000 + 6000",
        "self.mood == 1000 + 2000 + 3000 + 4000 + 5000 + 6000",
        "",
    );
    assert!(candidates(&long, COLLAPSIBLE_SAME_ARMS).is_empty());
    // An `else` that only repeats the last arm is `if_same_then_else`'s, not a join.
    let last_else = same_arms("self.ready()", "self.level == 4", "").replacen(
        "} else if self.level == 4 {",
        "} else {",
        1,
    );
    assert!(candidates(&last_else, COLLAPSIBLE_SAME_ARMS).is_empty());
}

// --- narrow_contexts ---------------------------------------------------------------------------

/// `g` declares `me: &mut Actor` and `lot: &mut Lot` but only reads its runner; `act` declares
/// `&mut self` and `lot: &mut Lot` only to call it.
fn wide_object() -> String {
    object(
        "    #[bhav(id = 4510)]\n    fn g(me: &mut Actor, lot: &mut Lot, x: i16) -> bool {\n        me.attr[0] == x\n    }\n\n    #[bhav(id = 4511)]\n    fn act(&mut self, lot: &mut Lot) -> bool {\n        let _ = g(me, lot, 1);\n        true\n    }\n\n    #[bhav(id = 4512)]\n    fn keep(&mut self, lot: &mut Lot) -> bool {\n        self.mood = 1;\n        remove_object(stack_obj);\n        true\n    }\n",
    )
}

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

#[test]
fn needless_mut_contexts_narrow_callee_first() {
    let src = wide_object();
    let first: Vec<LintDiagnostic> = lint_v2_narrow_contexts(&src, SOURCE_NAME)
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == NARROW_CONTEXTS)
        .collect();
    // Round one: only the callee; `act` still passes `lot` to a `&mut Lot`.
    assert_eq!(first.len(), 1, "{first:#?}");
    let out = narrowed(&src);
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
    for want in [
        "fn g(me: &Actor, lot: &Lot, x: i16) -> bool {",
        "fn act(&self, lot: &Lot) -> bool {",
        // Writes the object and the lot: stays.
        "fn keep(&mut self, lot: &mut Lot) -> bool {",
    ] {
        assert!(out.contains(want), "missing `{want}` in:\n{out}");
    }
}

#[test]
fn lint_never_reports_narrow_contexts() {
    assert!(of(&wide_object(), NARROW_CONTEXTS).is_empty());
}

#[test]
fn a_lone_break_ending_the_chain_joins() {
    // A branch that leaves the loop is a candidate too: trials decide (lowering tests a `||`
    // ending in a lone `break;` without its single-pass loop).
    let src = act(
        "        loop {\n            if self.level == 1 {\n                break;\n            } else if self.level == 4 {\n                break;\n            }\n            self.level += 1;\n        }\n        true\n",
    );
    assert_eq!(candidates(&src, COLLAPSIBLE_SAME_ARMS).len(), 1);
    let out = all_rounds(&src, COLLAPSIBLE_SAME_ARMS);
    assert!(
        out.contains("if self.level == 1 || self.level == 4 {\n                break;"),
        "{out}"
    );
    compile_bytes(&out);
}

#[test]
fn an_if_let_head_does_not_hide_the_plain_arms_after_it() {
    let src = object(
        "    #[bhav(id = 4502)]\n    #[ret(temp = 2)]\n    fn pick(&mut self) -> Option<i16> {\n        if self.level > 1 {\n            return Some(self.level);\n        }\n        None\n    }\n\n    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {\n        if let Some(v) = self.pick() {\n            self.mood = v;\n        } else if self.level == 0 {\n            return false;\n        } else if self.level == 1 {\n            return false;\n        }\n        true\n    }\n",
    );
    compile_bytes(&src);
    let found = candidates(&src, COLLAPSIBLE_SAME_ARMS);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(
        found[0].suggestion.as_deref(),
        Some("if self.level == 0 || self.level == 1 { .. }")
    );
    compile_bytes(&all_rounds(&src, COLLAPSIBLE_SAME_ARMS));
}

#[test]
fn a_comment_after_a_raw_block_is_never_dropped() {
    // A `"` in a `.air` `#` comment reads as a string to the comment check: an arm holding
    // a raw block and a comment is left alone.
    let src = act(
        "        if self.level == 1 {\n            raw {\n                # unmatched \"\n                temp[0] := 1;\n            }\n            return false;\n        } else if self.level == 4 {\n            raw {\n                # unmatched \"\n                temp[0] := 1;\n            }\n            // Explain the second check.\n            return false;\n        }\n        true\n",
    );
    compile_bytes(&src);
    assert!(candidates(&src, COLLAPSIBLE_SAME_ARMS).is_empty());
    // Without the comment the arms join.
    let plain = src.replacen("            // Explain the second check.\n", "", 1);
    assert_eq!(candidates(&plain, COLLAPSIBLE_SAME_ARMS).len(), 1);
}

#[test]
fn a_guard_in_a_returned_block_refuses_the_join() {
    let arm = "            return if self.level > 0 {\n                let _g = on_drop(|| {\n                    self.level = 1;\n                });\n                return Some(1);\n            } else {\n                None\n            };\n";
    let src = object(&format!(
        "    #[bhav(id = 4500)]\n    #[ret(temp = 2)]\n    fn act(&mut self) -> Option<i16> {{\n        if self.mood == 1 {{\n{arm}        }} else if self.mood == 4 {{\n{arm}        }}\n        None\n    }}\n"
    ));
    compile_bytes(&src);
    assert!(candidates(&src, COLLAPSIBLE_SAME_ARMS).is_empty());
}

/// An object of type `object_type` holding `items`.
fn typed_object(object_type: u16, items: &str) -> String {
    object(items).replacen(
        "    const PRICE: u16 = 10;\n",
        &format!("    const PRICE: u16 = 10;\n    const OBJECT_TYPE: u16 = {object_type};\n"),
        1,
    )
}

#[test]
fn a_tree_that_runs_as_the_object_and_writes_its_runner_keeps_mut_self() {
    // `clear_motive_changes()` writes the runner, which is the object itself here.
    let src = typed_object(
        2,
        "    #[bhav(id = 4510)]\n    fn f(&mut self) {\n        clear_motive_changes();\n    }\n",
    );
    compile_bytes(&src);
    assert!(narrowed(&src).contains("fn f(&mut self) {"));
}

#[test]
fn a_raw_block_keeps_the_receiver_but_not_the_contexts() {
    let src = object(
        "    #[bhav(id = 4510)]\n    fn f(&mut self, lot: &mut Lot) {\n        raw {\n            temp[0] := 1;\n        }\n    }\n",
    );
    compile_bytes(&src);
    let out = narrowed(&src);
    assert!(out.contains("fn f(&mut self, lot: &Lot) {"), "{out}");
    assert_eq!(compile_bytes(&out), compile_bytes(&src));
}

// Rust 2024 `let` chains (Wave 7E-1's parser): an `if let` level joins as a chain link.

/// `pick` (tree 4502, `-> Option<i16>`) and `act` (4500, `-> bool`) holding `body`, in an
/// object with a `busy` lock.
fn chain_object(body: &str) -> String {
    format!(
        "struct SynthLink {{\n    mood: i16,\n    level: i16,\n    busy: Mutex<()>,\n}}\n\nimpl Default for SynthLink {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n            level: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthLink {{\n    const NAME: &str = \"Synth Link\";\n    const GUID: u32 = 0x7E3E_0002;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthLink {{\n    #[bhav(id = 4502)]\n    #[ret(temp = 2)]\n    fn pick(&mut self) -> Option<i16> {{\n        if self.level > 1 {{\n            return Some(self.level);\n        }}\n        None\n    }}\n\n    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {{\n{body}        true\n    }}\n}}\n"
    )
}

/// `src`'s `rule` candidates with every fix applied once, formatted; the result must build.
fn joined_once(src: &str, rule: &str) -> String {
    compile_bytes(src);
    let found = candidates(src, rule);
    assert_eq!(found.len(), 1, "{found:#?}");
    let fix = found[0].fix.as_ref().expect("fix");
    let out = format_v2_source(&apply_fix_plan(src, &[fix]).expect("apply").source).expect("fmt");
    compile_bytes(&out);
    out
}

#[test]
fn a_duplicated_else_around_an_if_let_joins_as_a_let_chain() {
    let src = chain_object(
        "        if self.mood > 0 {\n            if let Some(v) = self.pick() {\n                self.mood = v;\n            } else {\n                self.level = 3;\n            }\n        } else {\n            self.level = 3;\n        }\n",
    );
    assert_eq!(
        joined_once(&src, COLLAPSIBLE_DUPLICATE_ELSE),
        chain_object(
            "        if self.mood > 0 && let Some(v) = self.pick() {\n            self.mood = v;\n        } else {\n            self.level = 3;\n        }\n"
        )
    );
}

#[test]
fn an_if_let_holding_a_duplicated_else_joins_its_binding_first() {
    // The later link reads the binding, as the nested test did.
    let src = chain_object(
        "        if let Some(v) = self.pick() {\n            if v > 2 {\n                self.mood = v;\n            } else {\n                self.level = 3;\n            }\n        } else {\n            self.level = 3;\n        }\n",
    );
    assert_eq!(
        joined_once(&src, COLLAPSIBLE_DUPLICATE_ELSE),
        chain_object(
            "        if let Some(v) = self.pick() && v > 2 {\n            self.mood = v;\n        } else {\n            self.level = 3;\n        }\n"
        )
    );
}

#[test]
fn an_or_link_is_parenthesized_in_a_let_chain() {
    // Rust 2024 takes no `||` at a chain's top level.
    let src = chain_object(
        "        if self.mood > 0 || self.level == 1 {\n            if let Some(v) = self.pick() {\n                self.mood = v;\n            } else {\n                self.level = 3;\n            }\n        } else {\n            self.level = 3;\n        }\n",
    );
    assert!(
        joined_once(&src, COLLAPSIBLE_DUPLICATE_ELSE)
            .contains("if (self.mood > 0 || self.level == 1) && let Some(v) = self.pick() {")
    );
}

#[test]
fn an_else_naming_a_chain_binding_is_left_alone() {
    // The inner `else` reads the `if let`'s `v`, the outer one the local `v`: not the same.
    let src = chain_object(
        "        let v = 4;\n        if let Some(v) = self.pick() {\n            if v > 2 {\n                self.mood = v;\n            } else {\n                self.level = v;\n            }\n        } else {\n            self.level = v;\n        }\n",
    );
    compile_bytes(&src);
    assert!(candidates(&src, COLLAPSIBLE_DUPLICATE_ELSE).is_empty());
}

#[test]
fn a_try_lock_is_never_a_chain_link() {
    let src = chain_object(
        "        if self.mood > 0 {\n            if let Some(_g) = self.busy.try_lock() {\n                self.mood = 1;\n            } else {\n                self.level = 3;\n            }\n        } else {\n            self.level = 3;\n        }\n",
    );
    compile_bytes(&src);
    assert!(candidates(&src, COLLAPSIBLE_DUPLICATE_ELSE).is_empty());
    let bare = chain_object(
        "        if self.mood > 0 {\n            if let Some(_g) = self.busy.try_lock() {\n                self.mood = 1;\n            }\n        }\n",
    );
    compile_bytes(&bare);
    assert!(of(&bare, COLLAPSIBLE_IF).is_empty());
}

#[test]
fn collapsible_if_joins_an_if_let_as_a_chain_link() {
    // Without `else`, the parser spells a chain as the nest itself: the same bytes.
    for (nest, chain) in [
        (
            "        if self.mood > 0 {\n            if let Some(v) = self.pick() {\n                self.level = v;\n            }\n        }\n",
            "        if self.mood > 0 && let Some(v) = self.pick() {\n            self.level = v;\n        }\n",
        ),
        (
            "        if let Some(v) = self.pick() {\n            if v > 2 {\n                self.level = v;\n            }\n        }\n",
            "        if let Some(v) = self.pick() && v > 2 {\n            self.level = v;\n        }\n",
        ),
    ] {
        let src = chain_object(nest);
        let found = of(&src, COLLAPSIBLE_IF);
        assert_eq!(found.len(), 1, "{found:#?}");
        let fix = found[0].fix.as_ref().expect("fix");
        let out = apply_fix_plan(&src, &[fix]).expect("apply").source;
        assert_eq!(out, chain_object(chain));
        assert_eq!(compile_bytes(&out), compile_bytes(&src));
        // The chain is not proposed again.
        assert!(of(&out, COLLAPSIBLE_IF).is_empty());
    }
}

#[test]
fn a_let_chain_arm_never_joins_same_arms() {
    // `if a || b && let ..` is no Rust 2024 chain.
    let src = chain_object(
        "        if self.level == 1 {\n            self.mood = 1;\n        } else if self.mood > 0 && let Some(v) = self.pick() {\n            self.mood = 1;\n        }\n",
    );
    compile_bytes(&src);
    assert!(candidates(&src, COLLAPSIBLE_SAME_ARMS).is_empty());
    assert!(candidates(&src, COLLAPSIBLE_DUPLICATE_ELSE).is_empty());
}

#[test]
fn joins_never_crowd_another_finding_out_of_the_trial_budget() {
    // 30 duplicated `else`s whose joins build other bytes, then a `collapsible_if` that builds
    // the same: the joins are tried after every other finding, so the budget reaches it.
    let mut items = String::new();
    for k in 0..30 {
        items.push_str(&format!(
            "    #[bhav(id = {})]\n    fn dup_{k}(&mut self) {{\n        if self.mood > {k} {{\n            if self.level == 2 {{\n                self.mood = 1;\n            }} else {{\n                self.mood = 0;\n                self.level = 3;\n            }}\n        }} else {{\n            self.mood = 0;\n            self.level = 3;\n        }}\n    }}\n\n",
            4600 + k
        ));
    }
    items.push_str(
        "    #[bhav(id = 4700)]\n    fn nest(&mut self) {\n        if self.mood > 0 {\n            if self.level == 2 {\n                self.mood = 1;\n            }\n        }\n    }\n",
    );
    let src = object(&items);
    compile_bytes(&src);
    assert_eq!(candidates(&src, COLLAPSIBLE_DUPLICATE_ELSE).len(), 30);
    assert!(of(&src, COLLAPSIBLE_DUPLICATE_ELSE).is_empty());
    assert_eq!(of(&src, COLLAPSIBLE_IF).len(), 1);
}

#[test]
fn the_lifts_early_and_gate_lints_build_no_join() {
    // A join that builds the same bytes: the full lint reports it, the lift's gate lint and
    // its early hoist rounds leave it to the final common-tail rounds.
    let src = act(
        "        if self.ready() {\n            if self.level == 2 {\n                self.mood = 1;\n            } else {\n                return false;\n            }\n        } else {\n            return false;\n        }\n        true\n",
    );
    assert_eq!(of(&src, COLLAPSIBLE_DUPLICATE_ELSE).len(), 1);
    let joins = |diags: Vec<LintDiagnostic>| {
        diags
            .into_iter()
            .filter(|d| [COLLAPSIBLE_DUPLICATE_ELSE, COLLAPSIBLE_SAME_ARMS].contains(&d.rule))
            .count()
    };
    assert_eq!(
        joins(lint_v2_source_for_lift(&src, SOURCE_NAME).expect("lint")),
        0
    );
    assert_eq!(
        joins(lint_v2_common_tail_hoists(&src, SOURCE_NAME).expect("lint")),
        0
    );
}

#[test]
fn an_unreadable_arm_ends_a_run_and_the_arms_after_it_still_join() {
    let src = act(
        "        if (if self.mood > 0 { true } else { false }) {\n            return true;\n        } else if self.mood == 1 {\n            return false;\n        } else if self.mood == 2 {\n            return false;\n        }\n        true\n",
    );
    compile_bytes(&src);
    let found = candidates(&src, COLLAPSIBLE_SAME_ARMS);
    assert_eq!(found.len(), 1, "{found:#?}");
    let out = all_rounds(&src, COLLAPSIBLE_SAME_ARMS);
    assert!(
        out.contains(
            "} else if self.mood == 1 || self.mood == 2 {\n            return false;\n        }"
        ),
        "{out}"
    );
    compile_bytes(&out);
}

#[test]
fn a_chain_written_alone_in_an_else_block_is_read() {
    let src = act(
        "        if self.level > 5 {\n            self.mood = 0;\n        } else {\n            if self.mood == 1 {\n                self.level = 3;\n            } else if self.mood == 2 {\n                self.level = 3;\n            }\n        }\n        true\n",
    );
    compile_bytes(&src);
    assert_eq!(candidates(&src, COLLAPSIBLE_SAME_ARMS).len(), 1);
    // Each `else if` arm is read once, from its chain's first `if`.
    let chain = same_arms("self.mood == 1", "self.mood == 2", "");
    assert_eq!(candidates(&chain, COLLAPSIBLE_SAME_ARMS).len(), 1);
}

#[test]
fn a_lifecycle_hook_that_writes_no_self_narrows_its_receiver() {
    let hook = |body: &str| {
        object("").replacen(
            "    const PRICE: u16 = 10;\n",
            &format!("    const PRICE: u16 = 10;\n\n    fn run(&mut self) {{\n{body}    }}\n"),
            1,
        )
    };
    let src = hook(
        "        let mut obj: Object = 1;\n        obj = obj.attr[0];\n        if obj.attr[3] != 1 {\n            obj = obj.attr[1];\n        }\n        obj.attr[4] = 1;\n",
    );
    compile_bytes(&src);
    let out = narrowed(&src);
    assert!(out.contains("    fn run(&self) {\n"), "{out}");
    assert_eq!(compile_bytes(&out), compile_bytes(&src));
    // A hook that writes the object keeps `&mut self`.
    let writes = hook("        self.mood = 1;\n");
    compile_bytes(&writes);
    assert!(narrowed(&writes).contains("    fn run(&mut self) {\n"));
}
