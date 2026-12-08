//! Wave 6F-2: the lifter's branch polish. A default arm that opens by asserting the scrutinee
//! is that value's own arm; a `match` / `if` whose arms differ only in one call's constant
//! argument is that call with the branch inline; an early `return` before a short tail is an
//! `if` around the tail when its test negates without a new `!`; a behavioral `if` with a pure
//! test and the same two arms is one arm; and a `match` on an engine enum that sets one value
//! is a `let` of the `match`. Every object is synthetic (the probe, GUID 0x7E00_0001 in the
//! clean-room range).

use crate::common::wrap_probe;
use crate::v2_helpers::{lacks, lift_source, lifts_to, lifts_to_in_each_mode};

/// The probe with the fields `n` and `m`, the items `extra` and one tree: `head` (its attribute
/// and signature) over `body`, whose lines are indented for the tree.
fn probe_with(extra: &str, head: &str, body: &str) -> &'static str {
    let at = head.rfind("] fn ").expect("`#[attr] fn ..` head");
    let (attr, sig) = (&head[..=at], &head[at + 2..]);
    let items = format!("{extra}\n    {attr}\n    {sig} {{{body}    }}\n");
    wrap_probe(&["n: i16", "m: i16"], "", &items)
}

/// [`probe_with`] with no further items.
fn probe(head: &str, body: &str) -> &'static str {
    probe_with("", head, body)
}

/// [`probe`] of a void tree `t`.
fn void_tree(body: &str) -> &'static str {
    probe("#[bhav(id = 4300)] fn t(&mut self, sim: &mut Sim)", body)
}

/// [`probe`] of a tree `t` returning `bool`.
fn bool_tree(body: &str) -> &'static str {
    probe(
        "#[bhav(id = 4300)] fn t(&mut self, sim: &mut Sim) -> bool",
        body,
    )
}

/// The lifted text of tree `t`, from its signature on.
fn tree_t(lifted: &str) -> &str {
    let at = lifted.find("fn t(").expect("tree t");
    &lifted[at..]
}

/// A tree `t` matching `self.n` over the arms `0`, `2` and `4`, each running `arm(k)` for its
/// own `k` (5, 8, 6), and a default arm asserting `self.n == 6` before running `arm(7)`.
fn asserted_match(arm: impl Fn(u8) -> String) -> &'static str {
    void_tree(&format!(
        "
        match self.n {{
            0 => {{
                {}
            }}
            2 => {{
                {}
            }}
            4 => {{
                {}
            }}
            _ => {{
                assert!(self.n == 6);
                {}
            }}
        }}
",
        arm(5),
        arm(8),
        arm(6),
        arm(7)
    ))
}

#[test]
fn an_asserted_default_arm_is_its_value_arm_and_folds_into_the_call() {
    // `_ => { assert!(n == 6); B }` is `6 => { B } _ => panic!()`; with every arm one
    // animation the `match` is the animation's argument.
    let src = asserted_match(|k| format!("Anim::new({k}).flags(AnimFlags::FollowSpeed).play();"));
    lifts_to(
        src,
        &[
            "Anim::new(\n            match self.attr_0 {\n                0 => 5,\n                2 => 8,\n                4 => 6,\n                6 => 7,\n                _ => panic!()\n            }\n        ).flags(AnimFlags::FollowSpeed).play();",
        ],
    );
    for behavioral in [false, true] {
        lacks(tree_t(&lift_source(src, behavioral)), &["assert!"]);
    }
}

#[test]
fn an_asserted_default_arm_without_a_fold_still_names_its_value() {
    // Each arm writes two fields: no one call to fold into, so the arms stay, the default
    // arm named by its value.
    let src = asserted_match(|k| format!("self.m = {k};\n                sim.motive.fun = {k};"));
    lifts_to(
        src,
        &[
            "6 => {\n                self.attr_1 = 7;\n                sim.motive.fun = 7;\n                return;\n            }\n            _ => panic!(),",
        ],
    );
    for behavioral in [false, true] {
        lacks(tree_t(&lift_source(src, behavioral)), &["assert!"]);
    }
}

#[test]
fn nested_asserted_default_arms_both_name_their_values() {
    // The inner `match` sits in the outer default arm: the outer arm is promoted first, the
    // inner one in the next round, with no two rewrites overlapping.
    let src = void_tree(
        "
        match self.n {
            0 => {
                self.m = 5;
                sim.motive.fun = 1;
                return;
            }
            2 => {
                self.m = 8;
                sim.motive.fun = 2;
                return;
            }
            4 => {
                self.m = 6;
                sim.motive.fun = 3;
                return;
            }
            _ => {
                assert!(self.n == 6);
                match self.m {
                    0 => {
                        self.m = 25;
                        sim.motive.fun = 11;
                        return;
                    }
                    2 => {
                        self.m = 28;
                        sim.motive.fun = 12;
                        return;
                    }
                    4 => {
                        self.m = 26;
                        sim.motive.fun = 13;
                        return;
                    }
                    _ => {
                        assert!(self.m == 10);
                        self.m = 57;
                        sim.motive.fun = 9;
                    }
                }
            }
        }
",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        let t = tree_t(&lifted);
        lacks(t, &["assert!"]);
        assert!(t.contains("6 => {") && t.contains("10 => {"), "{lifted}");
        assert_eq!(t.matches("_ => panic!(),").count(), 2, "{lifted}");
    }
}

#[test]
fn an_if_chain_on_one_constant_argument_folds_into_the_call() {
    lifts_to(
        void_tree(
            "
        if self.n == 1 {
            Anim::new(4).play();
        } else {
            Anim::new(9).play();
        }
        self.m = 2;
",
        ),
        &["animate(if self.attr_0 == 1 { 4 } else { 9 });"],
    );
}

#[test]
fn two_branching_arguments_stay_two_arms() {
    // The arms differ in the clip and in the flags: one call cannot hold both branches.
    let src = asserted_match(|k| {
        let flag = if k % 2 == 0 {
            "FollowSpeed"
        } else {
            "Backward"
        };
        format!("Anim::new({k}).flags(AnimFlags::{flag}).play();")
    });
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        lacks(tree_t(&lifted), &["(match", "(if"]);
    }
}

/// Lifts `src` in both modes: the strict text keeps the guard `strict_kept` (its test node
/// is the bytes' own), and the behavioral text spells `behavioral_want` (the tree proven).
#[track_caller]
fn folds_in_behavioral(src: &str, strict_kept: &str, behavioral_want: &str) {
    let strict = lift_source(src, false);
    assert!(tree_t(&strict).contains(strict_kept), "{strict}");
    let behavioral = lift_source(src, true);
    assert!(
        tree_t(&behavioral).contains(behavioral_want),
        "missing {behavioral_want:?}:\n{behavioral}"
    );
}

#[test]
fn an_early_return_before_a_short_tail_is_an_if_around_the_tail() {
    // `self.n != 3` negates to `self.n == 3`: no new `!`.
    folds_in_behavioral(
        bool_tree(
            "
        if self.n != 3 {
            return false;
        }
        self.m = 4;
        sim.motive.fun = 1;
        false
",
        ),
        "return false;",
        "if self.attr_0 == 3 {\n            self.attr_1 = 4;\n            sim.motive.fun = 1;\n        }\n        false",
    );
}

#[test]
fn an_early_void_return_before_a_short_tail_is_an_if_around_the_tail() {
    folds_in_behavioral(
        void_tree(
            "
        if self.n >= 3 {
            return;
        }
        self.m = 4;
        sim.motive.fun = 1;
",
        ),
        "return;",
        "if self.attr_0 < 3 {\n            self.attr_1 = 4;\n            sim.motive.fun = 1;\n        }\n    }",
    );
}

#[test]
fn an_early_return_whose_negation_adds_a_bang_stays() {
    // `self.n == 3` would negate to `self.n != 3`, and a call `f(..)` to `!f(..)`: both add a
    // `!`, so the guard keeps its `return` in both modes.
    let call = "\n    #[bhav(id = 4301)]\n    fn is_big(&mut self, sim: &mut Sim) -> bool {\n        sim.motive.fun > 2\n    }\n";
    for test in ["self.n == 3", "self.is_big(sim)"] {
        let src = probe_with(
            call,
            "#[bhav(id = 4300)] fn t(&mut self, sim: &mut Sim)",
            &format!(
                "
        if {test} {{
            return;
        }}
        self.m = 4;
        sim.motive.fun = 1;
"
            ),
        );
        for behavioral in [false, true] {
            let lifted = lift_source(src, behavioral);
            lacks(tree_t(&lifted), &["!="]);
            assert!(tree_t(&lifted).contains("return;"), "{test}:\n{lifted}");
        }
    }
}

#[test]
fn a_de_morgan_negation_that_flips_comparisons_folds() {
    // `a > 3 || b > 1` negates to `a <= 3 && b <= 1`: each comparison flips, no `!` is added.
    folds_in_behavioral(
        void_tree(
            "
        if self.n > 3 || self.m > 1 {
            return;
        }
        self.m = 4;
        sim.motive.fun = 1;
",
        ),
        "return;",
        "if self.attr_0 <= 3 && self.attr_1 <= 1 {",
    );
}

/// [`probe`] of a void tree `t` the object runs (no Sim: `self` is the object itself).
fn object_tree(body: &str) -> &'static str {
    probe("#[bhav(id = 4300)] fn t(&mut self)", body)
}

#[test]
fn a_pure_twin_if_is_one_arm_in_behavioral_mode_only() {
    // Each exit writes `self.m = 6`: the strict lift keeps the test node and writes the same
    // arm twice; the behavioral lift drops the pure test.
    let src = object_tree(
        "
        if self.n > 2 {
            self.m = 6;
            return;
        }
        self.m = 6;
",
    );
    folds_in_behavioral(
        src,
        "if self.attr_0 > 2 {\n            self.attr_1 = 6;\n        } else {\n            self.attr_1 = 6;\n        }",
        "fn t(&mut self) {\n        self.attr_1 = 6;\n    }",
    );
}

/// An object tree `t` (no Sim) over `body`, on the probe with the fields `m` then `n`: `n` is
/// the struct's last field.
fn object_tree_last_n(body: &str) -> &'static str {
    let items = format!("\n    #[bhav(id = 4300)]\n    fn t(&mut self) {{{body}    }}\n");
    crate::common::wrap_probe(&["m: i16", "n: i16"], "", &items)
}

#[test]
fn a_pure_twin_if_on_the_last_field_or_a_field_its_arm_writes_folds() {
    // The test's field is the struct's last (left out once unread, as the lift writes an
    // unread trailing word) or the surviving arm writes it (still in use, so kept): the arm
    // stands alone either way.
    let last = object_tree_last_n(
        "
        if self.n > 2 {
            self.m = 6;
            return;
        }
        self.m = 6;
",
    );
    let behavioral = lift_source(last, true);
    assert!(
        tree_t(&behavioral).contains("fn t(&mut self) {\n        self.attr_0 = 6;\n    }"),
        "{behavioral}"
    );
    assert!(
        behavioral.contains("struct Probe {\n    attr_0: i16,\n}"),
        "{behavioral}"
    );
    let kept = object_tree_last_n(
        "
        self.n = 1;
        if self.m > 2 {
            self.m = 6;
            return;
        }
        self.m = 6;
",
    );
    let behavioral = lift_source(kept, true);
    assert!(
        tree_t(&behavioral).contains(
            "fn t(&mut self) {\n        self.attr_1 = 1;\n        self.attr_0 = 6;\n    }"
        ),
        "{behavioral}"
    );
}

#[test]
fn a_twin_if_reading_a_module_global_keeps_its_test() {
    // An `extern mod`'s global is read through memory, which may fault: no pure test.
    let src = crate::common::wrap_probe_with(
        "#[bcon]\nextern mod probe_consts {\n    #[addr(16514)] const G2: i16;\n}\n",
        &["n: i16", "m: i16"],
        "",
        "\n    #[bhav(id = 4300)]\n    fn t(&mut self) {\n        if probe_consts::G2 > 2 {\n            self.m = 6;\n            return;\n        }\n        self.m = 6;\n    }\n",
    );
    let behavioral = lift_source(src, true);
    assert!(tree_t(&behavioral).contains(" > 2 {"), "{behavioral}");
}

#[test]
fn twin_returns_ending_a_body_go_in_behavioral_mode() {
    let src = object_tree(
        "
        if self.n > 2 {
            self.m = 1;
        }
        if self.n == 5 {
            return;
        }
",
    );
    lifts_to_in_each_mode(
        src,
        &[
            "if self.attr_0 == 5 {\n            return;\n        } else {\n            return;\n        }",
        ],
        &["if self.attr_0 > 2 {\n            self.attr_1 = 1;\n        }\n    }"],
    );
    lacks(tree_t(&lift_source(src, true)), &["return"]);
}

#[test]
fn a_twin_if_on_the_stack_object_keeps_its_test() {
    // In a tree a Sim runs, `self` is the stack object, which may be missing: its read may
    // fault, so the test is not pure and stays.
    let src = void_tree(
        "
        if self.n > 2 {
            self.m = 6;
            return;
        }
        self.m = 6;
",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        assert!(tree_t(&lifted).contains("self.attr_0 > 2"), "{lifted}");
    }
}

#[test]
fn an_impure_twin_if_keeps_its_test() {
    // The test runs another tree, which writes a field: it is not pure, so the test stays.
    let src = probe_with(
        "\n    #[bhav(id = 4301)]\n    fn is_big(&mut self) -> bool {\n        self.m = 1;\n        self.n > 2\n    }\n",
        "#[bhav(id = 4300)] fn t(&mut self)",
        "
        if self.is_big() {
            self.m = 6;
            return;
        }
        self.m = 6;
",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        assert!(tree_t(&lifted).contains("self.is_big()"), "{lifted}");
    }
}

/// A tree `t` setting `k` by `sim.route_side`, one arm per side, with `prefix` before the
/// `match` and `suffix` after it (`indent` the `match`'s own indentation).
fn route_side_tree(prefix: &str, indent: &str, suffix: &str) -> &'static str {
    let arms = [("Right", 2), ("Back", 4), ("Left", 6)]
        .iter()
        .map(|(side, k)| {
            format!(
                "{indent}    RouteSide::{side} => {{\n{indent}        k = {k};\n{indent}    }}\n"
            )
        })
        .collect::<String>();
    void_tree(&format!(
        "{prefix}{indent}match sim.route_side {{\n{arms}{indent}    _ => {{\n{indent}        k = 0;\n{indent}    }}\n{indent}}}\n{suffix}"
    ))
}

#[test]
fn an_enum_match_setting_one_value_is_a_let_of_the_match() {
    lifts_to_in_each_mode(
        route_side_tree(
            "\n        let mut k: i16;\n",
            "        ",
            "        self.m = k;\n",
        ),
        &[
            "let slot_0: i16 = match sim.route_side {\n            RouteSide::Right => 2,\n            RouteSide::Back => 4,\n            RouteSide::Left => 6,\n            _ => 0\n        };",
        ],
        &["let slot_0: i16 = match sim.route_side {"],
    );
}

#[test]
fn an_enum_match_in_a_loop_is_an_assignment_of_the_match() {
    // The value is declared before the loop: the strict lift assigns the `match` there, the
    // behavioral lift declares it in the loop.
    let src = route_side_tree(
        "\n        let mut k: i16;\n        loop {\n",
        "            ",
        "            self.m = k;\n            if self.n > 2 {\n                return;\n            }\n        }\n",
    );
    lifts_to_in_each_mode(
        src,
        &["slot_0 = match sim.route_side {\n                RouteSide::Right => 2,"],
        &["let slot_0 = match sim.route_side {\n                RouteSide::Right => 2,"],
    );
}
