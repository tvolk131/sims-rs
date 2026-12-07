//! Tree size, bool-returning `if`s, equality chains, native primitives, GUIDs and negations.

use super::*;

// --- frame_headroom ----------------------------------------------------------------------

#[test]
fn big_trees_and_many_locals_are_flagged() {
    let many_nodes: String = (0..205).map(|_| "        self.level += 1;\n").collect();
    let source = obj(&format!(
        "    #[bhav(label = \"Big Tree\")] fn big(&mut self) {{\n        self.mode = Mode::Off;\n{many_nodes}    }}"
    ));
    let d = one(&source, "frame_headroom");
    assert!(d.message.contains("nodes"), "{d:?}");
    assert_eq!(d.line, line_of(&source, "fn big(&mut self)"));

    let lets: String = (0..14)
        .map(|i| format!("        let v{i} = random(9);\n"))
        .collect();
    let sum: Vec<String> = (0..14).map(|i| format!("v{i}")).collect();
    let source = obj(&format!(
        "    #[bhav(label = \"Wide Tree\")] fn wide(&mut self) {{\n        self.mode = Mode::Off;\n{lets}        self.level = {};\n    }}",
        sum.join(" + ")
    ));
    let d = one(&source, "frame_headroom");
    assert!(d.message.contains("locals"), "{d:?}");

    // Raw slots push the named locals up: the message says so.
    let source = obj(
        "    #[bhav(label = \"Wide Tree\")] fn wide(&mut self) {\n        self.mode = Mode::Off;\n        raw { local[11] := temp[0]; temp[1] := local[11]; }\n        let a = random(9);\n        self.level = a;\n    }",
    );
    let d = one(&source, "frame_headroom");
    assert!(
        d.message.contains("12 raw slot(s) up to `local[11]`"),
        "{d:?}"
    );
}

#[test]
fn frame_headroom_points_at_the_tree_in_its_own_object() {
    // Two objects in one file, each with a tree labeled "Shared"; only the first is big.
    let many_nodes: String = (0..205).map(|_| "        self.level += 1;\n").collect();
    let big = obj(&format!(
        "    #[bhav(id = 4200, label = \"Shared\")] fn shared(&mut self) {{\n        self.mode = Mode::Off;\n{many_nodes}    }}"
    ));
    let small = obj("    #[bhav(id = 4201, label = \"Shared\")] fn shared(&mut self) {\n        self.mode = Mode::Off;\n        self.level += 1;\n    }")
        .replace("enum Mode {\n    Off,\n    Low,\n    High\n}\n\n", "")
        .replace("SynthProbe", "SynthProbeTwo")
        .replace("Synth Probe", "Synth Probe Two")
        .replace("0x7E00_0100", "0x7E00_0101");
    let source = format!("{big}{small}");
    let d = one(&source, "frame_headroom");
    assert!(d.message.contains("tree 4200"), "{d:?}");
    assert_eq!(d.line, line_of(&source, "#[bhav(id = 4200"), "{d:?}");
    // Two unpinned trees sharing a label in one object: the object, not the wrong tree.
    let source = obj(&format!(
        "    #[bhav(label = \"Shared\")] fn a(&mut self) {{\n        self.mode = Mode::Off;\n    }}\n    #[bhav(label = \"Shared\")] fn b(&mut self) {{\n        self.mode = Mode::Off;\n{many_nodes}    }}"
    ));
    let d = one(&source, "frame_headroom");
    assert_eq!(d.line, line_of(&source, "struct SynthProbe {"), "{d:?}");
}

#[test]
fn small_trees_have_headroom() {
    none(&tree("        self.level += 1;"), "frame_headroom");
}

// --- redundant_bool_return ----------------------------------------------------------------

#[test]
fn if_returning_bool_literals_is_flagged() {
    let source = obj_fields(
        "    on: bool,\n",
        "    fn high() -> bool {\n        if self.on { return true; }\n        return false;\n    }",
    );
    let d = one(&source, "redundant_bool_return");
    assert_eq!(d.suggestion.as_deref(), Some("return self.on;"));
    let with_else = obj_fields(
        "    on: bool,\n",
        "    fn high() -> bool {\n        if self.on { return true; } else { return false; }\n    }",
    );
    assert_eq!(
        one(&with_else, "redundant_bool_return")
            .suggestion
            .as_deref(),
        Some("return self.on;")
    );
}

#[test]
fn if_returning_a_comparison_is_flagged_in_the_same_polarity() {
    // `return c;` ends on the node testing `c` with the same exits: the same last result.
    for (cond, returned) in [
        ("self.level > 3", "self.level > 3"),
        ("!(self.level > 3)", "!(self.level > 3)"),
        ("self.on && self.level == 2", "self.on && (self.level == 2)"),
    ] {
        let d = one(
            &obj_fields(
                "    on: bool,\n",
                &format!(
                    "    fn high() -> bool {{\n        if {cond} {{ return true; }}\n        return false;\n    }}"
                ),
            ),
            "redundant_bool_return",
        );
        assert_eq!(d.suggestion, Some(format!("return {returned};")));
    }
}

#[test]
fn if_returning_a_test_that_may_fold_or_a_deferred_block_is_fine() {
    for body in [
        // `1 < 2` folds away: the `if` leaves the earlier compare's result, where
        // `return 1 < 2;` would run a compare.
        "        if self.level > 0 { return false; }\n        if 1 < 2 { return true; }\n        return false;",
        "        if self.level > 0 && true { return true; }\n        return false;",
        // A `defer` runs before each `return`: the two forms lower differently.
        "        defer { self.level = 0; }\n        if self.level > 3 { return true; }\n        return false;",
    ] {
        none(
            &obj(&format!("    fn high() -> bool {{\n{body}\n    }}")),
            "redundant_bool_return",
        );
    }
}

#[test]
fn if_returning_a_call_with_a_literal_argument_is_flagged() {
    // A `bool` literal among a call's arguments does not make its test fold.
    let d = one(
        &obj(
            "    fn ran() -> bool {\n        if stack_obj.run_functional_with_icon(4) { return true; }\n        return false;\n    }",
        ),
        "redundant_bool_return",
    );
    assert_eq!(
        d.suggestion.as_deref(),
        Some("return stack_obj.run_functional_with_icon(4);")
    );
}

#[test]
fn if_returning_a_long_chain_or_inside_a_lock_is_fine() {
    for body in [
        // Three tests: `return` lowers the chain through a local.
        "        if temp[0] > 3 && temp[1] == 2 && temp[2] < 1 { return true; }\n        return false;",
        "        if temp[0] > 3 || temp[1] == 2 { return true; }\n        return false;",
        // `return` inside `with lock` leaves through the unlock, after the test.
        "        with lock(self.on) {\n            if temp[0] > 0 { return true; }\n            return false;\n        }\n        return false;",
    ] {
        none(
            &obj_fields(
                "    on: bool,\n",
                &format!("    fn high() -> bool {{\n{body}\n    }}"),
            ),
            "redundant_bool_return",
        );
    }
}

#[test]
fn suggestions_spell_valid_v2() {
    // An operand that is itself a comparison keeps its parentheses.
    let d = one(
        &obj_fields(
            "    on: bool,\n",
            "    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.level = 0;\n        if !((temp[0] > 0) == self.on) { temp[1] = 1; } else { temp[1] = 2; }\n        temp[2] = 3;\n    }",
        ),
        "negated_comparison",
    );
    assert_eq!(d.suggestion.as_deref(), Some("(temp[0] > 0) != self.on"));
    // A non-ASCII space stays itself; v2 has no `\u{..}` escape.
    let d = one(
        &obj(
            "    fn ask() -> bool {\n        if Dialog::new().message(\"Hi\u{a0}there\").show() { return true; }\n        return false;\n    }",
        ),
        "redundant_bool_return",
    );
    assert_eq!(
        d.suggestion.as_deref(),
        Some("return Dialog::new().message(\"Hi\u{a0}there\").show();")
    );
}

#[test]
fn if_returning_false_then_true_keeps_its_last_result() {
    // `return !c;` would end on the opposite last result: never reported.
    for cond in ["self.on", "!self.on", "self.level > 3", "!(self.level > 3)"] {
        for shape in [
            format!("if {cond} {{ return false; }}\n        return true;"),
            format!("if {cond} {{ return false; }} else {{ return true; }}"),
        ] {
            none(
                &obj_fields(
                    "    on: bool,\n",
                    &format!("    fn low() -> bool {{\n        {shape}\n    }}"),
                ),
                "redundant_bool_return",
            );
        }
    }
}

#[test]
fn if_returning_the_same_bool_twice_is_fine() {
    none(
        &obj(
            "    fn high() -> bool {\n        if self.level > 3 { return true; }\n        return true;\n    }",
        ),
        "redundant_bool_return",
    );
    none(
        &obj(
            "    fn high() -> bool {\n        if self.level > 3 { self.level = 0; return true; }\n        return false;\n    }",
        ),
        "redundant_bool_return",
    );
}

// --- collapsible_if_chain -----------------------------------------------------------------

#[test]
fn three_equality_tests_of_one_place_are_flagged_once() {
    let source = tree(
        "        if self.level == 1 {\n            sleep(1);\n        } else if self.level == 2 {\n            sleep(2);\n        } else if self.level == 3 {\n            sleep(3);\n        } else {\n            sleep(4);\n        }",
    );
    let d = one(&source, "collapsible_if_chain");
    assert_eq!(d.line, line_of(&source, "if self.level == 1"));
    assert!(
        d.help.as_deref().unwrap().contains("match self.level"),
        "{d:?}"
    );
}

#[test]
fn enum_chains_on_an_enum_state_are_flagged() {
    // v2.36: a `match` naming every variant leaves its last test out (and refuses a `_` arm),
    // so the chain that tests each one builds other bytes: not reported.
    let every = "        if self.mode == Mode::Off {\n            sleep(1);\n        } else if self.mode == Mode::Low {\n            sleep(2);\n        } else if self.mode == Mode::High {\n            sleep(3);\n        }";
    none(&tree(every), "collapsible_if_chain");
    none(
        &tree(&format!(
            "{every} else {{\n            sleep(4);\n        }}"
        )),
        "collapsible_if_chain",
    );
    // An open engine enum's `match` gains `_ => {}`.
    let d = one(
        &tree(
            "        if self.facing == Direction::North {\n            sleep(1);\n        } else if self.facing == Direction::East {\n            sleep(2);\n        } else if self.facing == Direction::South {\n            sleep(3);\n        }",
        ),
        "collapsible_if_chain",
    );
    let fix = d.fix.expect("a byte-checked fix");
    assert!(fix.edits[0].replacement.contains("_ => {}"), "{fix:?}");
}

#[test]
fn short_or_mixed_chains_are_fine() {
    for body in [
        "        if self.level == 1 {\n            sleep(1);\n        } else if self.level == 2 {\n            sleep(2);\n        }",
        "        if self.level == 1 {\n            sleep(1);\n        } else if temp[0] == 2 {\n            sleep(2);\n        } else if self.level == 3 {\n            sleep(3);\n        }",
        "        if self.level == 1 {\n            sleep(1);\n        } else if self.level > 2 {\n            sleep(2);\n        } else if self.level == 3 {\n            sleep(3);\n        }",
        "        if self.level == 1 {\n            sleep(1);\n        } else if self.level == 1 {\n            sleep(2);\n        } else if self.level == 3 {\n            sleep(3);\n        }",
        // A `match` on an `ObjectId` does not compile.
        "        if stack_obj == 1 {\n            sleep(1);\n        } else if stack_obj == 2 {\n            sleep(2);\n        } else if stack_obj == 3 {\n            sleep(3);\n        }",
        // `match` arms take only literals and enum variants.
        "        let a = random(10);\n        let b = random(10);\n        let c = random(10);\n        if self.level == a {\n            sleep(1);\n        } else if self.level == b {\n            sleep(2);\n        } else if self.level == c {\n            sleep(3);\n        }",
    ] {
        none(&tree(body), "collapsible_if_chain");
    }
}

// --- manual_raw_has_builtin ---------------------------------------------------------------

#[test]
fn raw_blocks_of_native_primitives_are_flagged() {
    let source =
        tree("        raw {\n            notify_idle();\n            breakpoint();\n        }");
    let d = one(&source, "manual_raw_has_builtin");
    let help = d.help.unwrap();
    assert!(help.contains("notify_out_of_idle()"), "{help}");
    assert!(help.contains("breakpoint(...)"), "{help}");
    one(
        &tree(
            "        raw { special_effect(duration: 10, kind: 1, size: 2, flags: 0x01, str_index: 0); # sparkle\n }",
        ),
        "manual_raw_has_builtin",
    );
}

#[test]
fn raw_blocks_v2_cannot_spell_are_fine() {
    for raw in [
        "        raw { op 0x002c (0x03, 0x00, 0x15, 0x00); }",
        "        raw { notify_idle() pad 0xff; }",
        "        raw { random(temp[0], 1) -> true: true, false: true; }",
        "        raw { notify_idle(); my.attr[0] := 1; }",
        "        raw { play_sound(1) pad(3: 0x01, 4: 0x01); }",
        // v2 spells these with different operands (a declared sound, a context target).
        "        raw { play_sound(1, stack_obj); }",
        "        raw { stop_all_sounds(true); }",
        "        raw { push_interaction(menu: 0, object: 0, priority: 0, flags: 7); }",
        "        raw { test_object_type(0x7e000100, stack_obj); }",
        "        raw { stack_obj := stack.slot[0]; }",
        // Operand forms v2's builtin rejects: a local-slot flag, a non-literal operand.
        "        raw { special_effect(duration: 0, flags: 32); }",
        "        raw { show_string(table: 300, index: local[0]); }",
        "        raw { breakpoint(temp[0]); }",
        "        raw { refresh(target: 2, mode: 0); }",
        "        raw { go_to_relative(location: 200); }",
        "        raw { special_effect(duration: --9223372036854775808); }",
    ] {
        none(&tree(raw), "manual_raw_has_builtin");
    }
}

// --- magic_guid_literal -------------------------------------------------------------------

#[test]
fn inline_guid_literals_in_bodies_are_flagged() {
    let source = tree("        if stack_obj.is_type(0x7E00_0200) { sleep(1); }");
    let d = one(&source, "magic_guid_literal");
    assert!(d.message.contains("0x7E00_0200"), "{d:?}");
    // The object's own `guid:` and small or decimal literals are not.
    none(
        &tree("        self.level = 0x7FFF;\n        self.level = 100000;"),
        "magic_guid_literal",
    );
    none(
        &obj(
            "    const OTHER = 0x7E00_0200;\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        if stack_obj.is_type(OTHER) { self.level = 1; }\n    }",
        ),
        "magic_guid_literal",
    );
}

// --- negated_comparison -------------------------------------------------------------------

#[test]
fn negated_comparisons_are_flagged_with_a_polarity_note() {
    let source = tree(
        "        if !(self.level == 3) { temp[0] = 1; }\n        temp[2] = 0;\n        if !(self.level < temp[0]) { self.level = temp[1] + 1; }\n        self.mode = Mode::Low;\n        sleep(2);",
    );
    let found = of(&source, "negated_comparison");
    let suggestions: Vec<&str> = found
        .iter()
        .filter_map(|d| d.suggestion.as_deref())
        .collect();
    assert_eq!(suggestions, ["self.level != 3", "self.level >= temp[0]"]);
    assert!(found[0].note.as_deref().unwrap().contains("polarity"));
    // Both branches go on to a store that cannot fault.
    one(
        &tree("        while !(self.level > 3) { self.level += 1; }\n        temp[0] = 2;"),
        "negated_comparison",
    );
}

#[test]
fn negated_comparisons_a_branch_may_end_on_are_fine() {
    // A branch that can end the tree right after the compare leaves its result as the
    // tree's last result: flipping it would change that.
    for body in [
        "        if !(self.level == 3) { temp[0] = 1; }",
        "        if !(self.level == 3) { return true; }\n        temp[0] = 1;",
        "        if !(self.level == 3) { temp[0] = 1; }\n        return false;",
        "        while !(self.level > 3) { self.level += 1; }",
        // A test of constants folds away: the `return` right after is the next node.
        "        if !(self.level == 3) {\n            if true { return true; }\n        }\n        temp[0] = 1;",
        "        if !(self.level == 3) {\n            if true || self.level == 0 { return true; }\n        }\n        temp[0] = 1;",
    ] {
        none(&tree(body), "negated_comparison");
    }
}

#[test]
fn negated_comparisons_before_a_call_or_a_fault_are_fine() {
    // The last result is observable at a call (the callee and the verifier see it) and
    // at a fault, so the compare's own result may be the one that shows.
    for body in [
        "        if !(self.level == 3) { sleep(1); }\n        temp[0] = 1;",
        "        if !(self.level == 3) { temp[0] = 1; }\n        sleep(1);",
        "        while !(self.level > 3) { self.level += 1; }\n        sleep(1);",
        "        if !(self.level == 3) { temp[0] = 1; }\n        temp[1] = temp[0] / 2;",
        "        if !(self.level == 3) { temp[0] = 1; }\n        temp[1] = temp[temp[0]];",
        // A store to a `let` may be folded away.
        "        let n = 0;\n        if !(self.level == 3) { n = 1; }\n        temp[0] = n;",
        // `temp[8]` is past the temps: the store faults.
        "        if !(temp[0] > 0) { temp[8] = 1; } else { temp[1] = 2; }\n        temp[3] = 1;",
        // A flag operation faults on a bit out of range.
        "        if !(temp[0] > 0) { temp[1] = 1; } else { temp[1].set_bit(temp[2]); }\n        temp[3] = 1;",
        // A test may fold away (`-1 < 0`), and then the tree ends on the compare.
        "        if !(temp[0] > 0) {\n            if -1 < 0 {}\n        } else {\n            temp[1] = 2;\n        }\n        return true;",
        // A field of `self` that is not a `state` may lower to a primitive.
        "        if !(temp[0] > 0) { self.price = 1; }\n        temp[3] = 1;",
    ] {
        none(&tree(body), "negated_comparison");
    }
    // In a Sim's body `self` follows `stack_obj`, which may be missing: a store to it
    // can fault.
    none(
        &sim_tree("        if !(self.level == 3) { self.level = 1; }\n        temp[0] = 1;"),
        "negated_comparison",
    );
    one(
        &sim_tree("        if !(temp[0] == 3) { temp[1] = 1; }\n        temp[2] = 1;"),
        "negated_comparison",
    );
    // v2.36: lowering proves a test of places that cannot fault quiet too (it overwrites the
    // last result before anything reads it), so the flip is reported there.
    one(
        &tree("        if !(temp[0] > 0) { temp[1] = 1; }\n        if temp[2] == 2 { sleep(1); }"),
        "negated_comparison",
    );
}

#[test]
fn plain_negation_is_fine() {
    none(
        &obj_fields(
            "    on: bool,\n",
            "    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        self.mode = Mode::Off;\n        self.level = 0;\n        if !self.on { sleep(1); }\n        if !(self.on && self.level > 0) { sleep(1); }\n    }",
        ),
        "negated_comparison",
    );
}
