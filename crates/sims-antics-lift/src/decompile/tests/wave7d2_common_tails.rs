//! v3.3 Wave 7D-2: a chain whose branches end in the same statement, written with it once
//! after the chain ([`Model::final_common_tails`]). Strict keeps a hoist only where the
//! object builds the same bytes; behavioral also keeps one that merges the original's two
//! copies of the statement (other bytes), where its tree's proof holds, and joins the
//! `if a { if b { .. } }` the hoist leaves.

use super::super::polish::common_tail_candidates;
use super::*;

/// An object whose tree 4300 has `body` (at the tree body's indent, 8 spaces), with a helper
/// tree 4301 for a call in a test.
fn object(body: &str) -> String {
    object_with("", body)
}

/// [`object`] with `attrs` after tree 4300's id (`, keep_layout` builds each copy of a
/// statement as a node of its own, as the original objects do; the compiler otherwise
/// shares a tail two branches end in).
fn object_with(attrs: &str, body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct Stage {{\n    a: i16,\n    b: i16,\n    c: i16,\n}}\n\nimpl Object for Stage {{\n    const NAME: &str = \"Stage\";\n    const GUID: u32 = 0x7E00_7D20;\n}}\n\nimpl Stage {{\n    #[bhav(id = 4300{attrs})]\n    fn f(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4301)]\n    fn ready(&mut self) -> bool {{\n        self.c > 2\n    }}\n}}\n"
    )
}

/// The user's shape: both branches end in `self.b = 0;` (two Expression nodes in the
/// original), the first after a nested guard leaving the loop.
const DUPLICATE_TAIL: &str = "        while self.a <= 9 {
            if self.ready() {
                if self.c >= 5 {
                    break;
                }
                self.b = 0;
            } else {
                self.b = 0;
            }
            self.a += 1;
        }
        true
";

fn behavioral() -> DecompileV2Options {
    DecompileV2Options {
        behavioral: true,
        ..DecompileV2Options::default()
    }
}

#[test]
fn behavioral_hoists_a_duplicate_tail_and_joins_the_if_it_leaves() {
    let lifted = lift_source_with(&object_with(", keep_layout", DUPLICATE_TAIL), &behavioral());
    assert!(
        lifted.contains(
            "            if self.ready() && self.attr_2 >= 5 {\n                break;\n            }\n            self.attr_1 = 0;\n            self.attr_0 += 1;\n"
        ),
        "{lifted}"
    );
}

#[test]
fn the_byte_checked_rounds_refuse_a_hoist_that_merges_two_nodes() {
    // `keep_layout` builds each copy of `self.b = 0;` as a node of its own: the hoist builds
    // one, so the rounds both modes run (`lint_v2_common_tails`) refuse it, and only the
    // behavioral candidates propose it.
    let text = object_with(", keep_layout", DUPLICATE_TAIL);
    let rules = [
        sims_antics_lint::HOIST_COMMON_TAIL,
        sims_antics_lint::COLLAPSIBLE_IF,
    ];
    let checked: Vec<_> = sims_antics_lint::lint_v2_common_tails(&text, "decompiled.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| rules.contains(&d.rule))
        .collect();
    assert!(checked.is_empty(), "{checked:#?}");
    assert_eq!(common_tail_candidates(&text).len(), 1);
    // Without the pin the lowering shares the tail itself: the hoist builds the same bytes.
    let plain = object(DUPLICATE_TAIL);
    let checked = sims_antics_lint::lint_v2_common_tails(&plain, "decompiled.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == sims_antics_lint::HOIST_COMMON_TAIL)
        .count();
    assert_eq!(checked, 1);
}

#[test]
fn strict_hoists_a_shared_break_mid_loop() {
    // `break;` is an edge, not a node: written once, the object builds the same bytes.
    let lifted = lift_source(&object(
        "        loop {
            if self.ready() {
                self.b = 1;
                break;
            } else if self.a == 3 {
                self.b = 2;
                break;
            } else {
                self.b = 3;
                break;
            }
        }
        true
",
    ));
    assert!(
        !lifted.contains(
            "            } else {\n                self.attr_1 = 3;\n                break;\n"
        ),
        "{lifted}"
    );
}

#[test]
fn a_shared_tail_node_hoists_in_both_modes() {
    // Built from the source above without `keep_layout`, the two copies are one node: the
    // hoist builds the same bytes, so strict keeps it too.
    for options in [DecompileV2Options::default(), behavioral()] {
        let lifted = lift_source_with(&object(DUPLICATE_TAIL), &options);
        assert!(
            lifted.contains(
                "            }\n            self.attr_1 = 0;\n            self.attr_0 += 1;\n"
            ),
            "{lifted}"
        );
    }
}

#[test]
fn behavioral_hoists_a_tail_the_else_shares_with_its_nested_if() {
    // Two copies of `self.c = 0;` (`keep_layout`): the hoist merges them, so it needs the
    // proof. Where a hoist leaves `else { if .. { .. } }`, the common-tail rounds do not let
    // `collapsible_else_if` refuse it: their next round joins it.
    let body = "        if self.c == 1 {
            self.a = 1;
            self.c = 0;
        } else {
            if self.c == 2 {
                self.a = 2;
            }
            self.c = 0;
        }
        true
";
    let lifted = lift_source_with(&object_with(", keep_layout", body), &behavioral());
    assert!(
        lifted.contains(
            "        if self.attr_2 == 1 {\n            self.attr_0 = 1;\n        } else if self.attr_2 == 2 {\n            self.attr_0 = 2;\n        }\n        self.attr_2 = 0;\n    }\n"
        ),
        "{lifted}"
    );
}
