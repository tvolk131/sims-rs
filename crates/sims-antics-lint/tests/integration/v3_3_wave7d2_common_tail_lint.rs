//! `.antics` v3.3 Wave 7D-2 lint tests: `hoist_common_tail` for any shared one-line last
//! statement anywhere in a block (not only a body's tail `return X;`), with branches that
//! leave the chain left as they are, and the untried candidates a behavioral lift proves by
//! tree ([`lint_v2_common_tail_candidates`]).
//!
//! Every object, identifier and GUID (`0x7E3D_xxxx`) here is synthetic.

use crate::v2_helpers::{SOURCE_NAME, compile_bytes, of};
use sims_antics::v2::format_v2_source;
use sims_antics_lint::{
    COLLAPSIBLE_ELSE_IF, COLLAPSIBLE_IF, HOIST_COMMON_TAIL, LintDiagnostic, LintFix,
    apply_fix_plan, lint_v2_common_tail_candidates, select_non_overlapping_fixes,
};

/// An object with a `mood` and a `level` word, holding `items`.
fn object(items: &str) -> String {
    format!(
        "struct SynthStage {{\n    mood: i16,\n    level: i16,\n}}\n\nimpl Default for SynthStage {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n            level: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthStage {{\n    const NAME: &str = \"Synth Stage\";\n    const GUID: u32 = 0x7E3D_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthStage {{\n{items}}}\n"
    )
}

/// `act` (tree 4400, `-> bool`) holding `body`, with a helper tree `ready` (4401).
fn act(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4401)]\n    fn ready(&mut self) -> bool {{\n        self.level > 2\n    }}\n"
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

/// `src` with every common-tail candidate applied, round after round (non-overlapping fixes
/// each round), formatted.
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

/// The user's shape: a loop whose `if` ends both branches with `self.mood = 0;`, the first
/// after a nested guard that leaves the loop.
const SELECTED_SIM: &str = "        while self.level <= 9 {\n            if self.ready() {\n                if self.level >= 5 {\n                    break;\n                }\n                self.mood = 0;\n            } else {\n                self.mood = 0;\n            }\n            self.level += 1;\n        }\n        true\n";

#[test]
fn the_user_shape_hoists_then_joins_its_nested_if() {
    let src = act(SELECTED_SIM);
    // One hoist candidate, which merges the two `self.mood = 0;` nodes: `lint` reports it
    // only where it builds the same bytes.
    let hoists = candidates(&src, HOIST_COMMON_TAIL);
    assert_eq!(hoists.len(), 1, "{hoists:#?}");
    assert_eq!(hoists[0].suggestion.as_deref(), Some("self.mood = 0;"));
    // The hoist, then the `if` holding only an `if` it leaves joined with `&&`.
    let out = all_rounds(&src);
    assert_eq!(
        out,
        act(
            "        while self.level <= 9 {\n            if self.ready() && self.level >= 5 {\n                break;\n            }\n            self.mood = 0;\n            self.level += 1;\n        }\n        true\n"
        )
    );
    compile_bytes(&out);
}

#[test]
fn a_mid_block_tail_that_builds_the_same_bytes_is_reported() {
    // `break;` is an edge, not a node: written once, the loop builds the same bytes.
    let src = act(
        "        loop {\n            if self.ready() {\n                self.mood = 1;\n                break;\n            } else if self.level == 3 {\n                self.mood = 2;\n                break;\n            } else {\n                self.mood = 3;\n                break;\n            }\n        }\n        true\n",
    );
    let found = of(&src, HOIST_COMMON_TAIL);
    assert_eq!(found.len(), 1, "{found:#?}");
    let fix = found[0].fix.as_ref().expect("fix");
    let out = apply_fix_plan(&src, &[fix]).expect("apply").source;
    assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
    assert!(
        out.contains("                self.mood = 3;\n            }\n            break;\n"),
        "{out}"
    );
}

#[test]
fn several_shared_statements_hoist_over_rounds() {
    let src = act(
        "        loop {\n            if self.ready() {\n                self.mood = 1;\n                self.level = 0;\n                self.mood += 2;\n                break;\n            } else {\n                self.level = 0;\n                self.mood += 2;\n                break;\n            }\n        }\n        true\n",
    );
    let out = all_rounds(&src);
    assert_eq!(
        out,
        act(
            "        loop {\n            if self.ready() {\n                self.mood = 1;\n            }\n            self.level = 0;\n            self.mood += 2;\n            break;\n        }\n        true\n"
        )
    );
}

#[test]
fn a_branch_that_leaves_keeps_its_statements() {
    // The first branch returns: it never reaches the statement after the chain.
    let src = act(
        "        if self.level == 1 {\n            return false;\n        } else if self.ready() {\n            self.mood = 1;\n            self.level = 0;\n        } else {\n            self.level = 0;\n        }\n        true\n",
    );
    let out = all_rounds(&src);
    assert_eq!(
        out,
        act(
            "        if self.level == 1 {\n            return false;\n        } else if self.ready() {\n            self.mood = 1;\n        }\n        self.level = 0;\n        true\n"
        )
    );
    // One branch alone ending in it is no common tail.
    let single = act(
        "        if self.level == 1 {\n            return false;\n        } else {\n            self.mood = 1;\n            self.level = 0;\n        }\n        true\n",
    );
    assert!(candidates(&single, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn a_tail_naming_a_branch_binding_stays() {
    // `let tmp` in the first branch: after the chain `tmp` is the outer one.
    let src = act(
        "        let tmp = self.level;\n        if self.ready() {\n            let tmp = self.mood;\n            self.level = tmp;\n        } else {\n            self.level = tmp;\n        }\n        true\n",
    );
    assert!(candidates(&src, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn a_tail_inside_a_guard_scope_stays() {
    // The guard's glue runs when its branch ends: the tail runs before it, so it cannot move
    // after the chain (the guard nests it, so it is not the branch's last statement).
    let src = act(
        "        if self.ready() {\n            let _g = on_drop(|| {\n                self.mood = 9;\n            });\n            self.level = 0;\n        } else {\n            self.level = 0;\n        }\n        true\n",
    );
    assert!(candidates(&src, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn a_tail_with_a_comment_stays() {
    let trailing = act(
        "        if self.ready() {\n            self.mood = 1;\n            self.level = 0; // reset\n        } else {\n            self.level = 0; // reset\n        }\n        true\n",
    );
    assert!(candidates(&trailing, HOIST_COMMON_TAIL).is_empty());
    let above = act(
        "        if self.ready() {\n            self.mood = 1;\n            // reset the level\n            self.level = 0;\n        } else {\n            self.level = 0;\n        }\n        true\n",
    );
    assert!(candidates(&above, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn a_let_tail_or_an_if_left_empty_stays() {
    // A `let` would outlive its branch.
    let let_tail = act(
        "        if self.ready() {\n            self.mood = 1;\n            let x = 1;\n        } else {\n            let x = 1;\n        }\n        true\n",
    );
    assert!(candidates(&let_tail, HOIST_COMMON_TAIL).is_empty());
    // The first branch holds only `break;`: `if c {}` would say nothing.
    let empty_if = act(
        "        loop {\n            if self.ready() {\n                break;\n            } else if self.level == 3 {\n                self.mood = 2;\n                break;\n            } else {\n                break;\n            }\n        }\n        true\n",
    );
    assert!(candidates(&empty_if, HOIST_COMMON_TAIL).is_empty());
    // No `else`: the path that skips the `if` does not run it.
    let open = act(
        "        if self.ready() {\n            self.mood = 1;\n            self.level = 0;\n        }\n        self.level = 0;\n        true\n",
    );
    assert!(candidates(&open, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn a_bare_return_at_a_body_tail_stays() {
    let src = object(
        "    #[bhav(id = 4402)]\n    fn reset(&mut self) {\n        if self.level == 1 {\n            self.mood = 1;\n            return;\n        } else {\n            self.mood = 2;\n            return;\n        }\n    }\n",
    );
    assert!(candidates(&src, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn candidates_name_the_join_rules_too() {
    // The `if` holding only an `if`, and the `else` holding only an `if`.
    let src = act(
        "        if self.ready() {\n            if self.level == 2 {\n                self.mood = 1;\n            }\n        }\n        if self.level == 4 {\n            self.mood = 2;\n        } else {\n            if self.level == 5 {\n                self.mood = 3;\n            }\n        }\n        true\n",
    );
    assert_eq!(candidates(&src, COLLAPSIBLE_IF).len(), 1);
    assert_eq!(candidates(&src, COLLAPSIBLE_ELSE_IF).len(), 1);
}

/// The shape the review cases share: two branches ending in `self.level = 0;`, `head` the
/// chain's first line, `above` the line over the first branch's tail.
fn reset_chain(head: &str, above: &str) -> String {
    format!(
        "        {head}\n            self.mood = 1;\n{above}            self.level = 0;\n        }} else {{\n            if self.level == 2 {{\n                self.mood = 2;\n            }}\n            self.level = 0;\n        }}\n        true\n"
    )
}

#[test]
fn the_review_shape_hoists_and_joins() {
    let src = act(&reset_chain("if self.level == 1 {", ""));
    assert_eq!(candidates(&src, HOIST_COMMON_TAIL).len(), 1);
    assert_eq!(
        all_rounds(&src),
        act(
            "        if self.level == 1 {\n            self.mood = 1;\n        } else if self.level == 2 {\n            self.mood = 2;\n        }\n        self.level = 0;\n        true\n"
        )
    );
}

#[test]
fn an_else_if_over_two_lines_is_not_a_chain_of_its_own() {
    // The inner `if` starts its line but is the outer chain's tail: `self.level = 7;` after
    // it would also run where `self.level == 0`.
    let src = act(
        "        if self.level == 0 {\n            self.mood = 9;\n        } else\n        if self.level == 1 {\n            self.mood = 1;\n            self.level = 7;\n        } else {\n            self.mood = 2;\n            self.level = 7;\n        }\n        true\n",
    );
    assert!(candidates(&src, HOIST_COMMON_TAIL).is_empty());
    // In braces it is the `else`'s only statement: the `else` joins first
    // (`collapsible_else_if`), and no hoist is offered that the join would carry past the
    // chain.
    let braced = act(
        "        if self.level == 0 {\n            self.mood = 9;\n        } else {\n            if self.level == 1 {\n                self.mood = 1;\n                self.level = 7;\n            } else {\n                self.mood = 2;\n                self.level = 7;\n            }\n        }\n        true\n",
    );
    assert!(candidates(&braced, HOIST_COMMON_TAIL).is_empty());
    assert_eq!(candidates(&braced, COLLAPSIBLE_ELSE_IF).len(), 1);
    let out = all_rounds(&braced);
    assert_eq!(out.matches("self.level = 7;").count(), 2, "{out}");
    // With a statement after it, the inner chain hoists within the `else`.
    let more = act(
        "        if self.level == 0 {\n            self.mood = 9;\n        } else {\n            if self.level == 1 {\n                self.mood = 1;\n                self.level = 7;\n            } else {\n                self.mood = 2;\n                self.level = 7;\n            }\n            self.mood += 1;\n        }\n        true\n",
    );
    assert_eq!(
        all_rounds(&more),
        act(
            "        if self.level == 0 {\n            self.mood = 9;\n        } else {\n            if self.level == 1 {\n                self.mood = 1;\n            } else {\n                self.mood = 2;\n            }\n            self.level = 7;\n            self.mood += 1;\n        }\n        true\n"
        )
    );
}

#[test]
fn a_tail_naming_a_block_const_stays() {
    // The parser puts the values in: after the chain `RESET` would be the outer one.
    let src = act(
        "        const RESET: i16 = 4;\n        if self.ready() {\n            const RESET: i16 = 7;\n            self.mood = 1;\n            self.level = RESET;\n        } else {\n            self.mood = 2;\n            self.level = RESET;\n        }\n        true\n",
    );
    assert!(candidates(&src, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn a_test_holding_a_block_stays() {
    let src = act(&reset_chain("if unsafe { self.level } == 1 {", ""));
    let c = candidates(&src, HOIST_COMMON_TAIL);
    assert!(c.is_empty(), "{c:#?}");
}

#[test]
fn a_block_comment_above_a_tail_stays() {
    let one_line = act(&reset_chain(
        "if self.level == 1 {",
        "            /* reset level */\n",
    ));
    assert!(candidates(&one_line, HOIST_COMMON_TAIL).is_empty());
    let lines = act(&reset_chain(
        "if self.level == 1 {",
        "            /* reset\n               level */\n",
    ));
    assert!(candidates(&lines, HOIST_COMMON_TAIL).is_empty());
}

#[test]
fn a_chain_in_a_guard_scope_stays() {
    let src = act(&format!(
        "        let _g = on_drop(|| {{\n            self.mood = 9;\n        }});\n{}",
        reset_chain("if self.level == 1 {", "")
    ));
    assert!(candidates(&src, HOIST_COMMON_TAIL).is_empty());
}
