//! v3.2 Wave 6D-Lift's text rewrites: tails before a `dead_nodes { .. }` footer, inside a
//! final `unsafe { }` block, and in a chain whose other branch diverges; and attribute words
//! used only as locks written as `Mutex` fields. Each is byte-checked by the ladder; these pin
//! what [`tail_groups`] and [`mutex_fields`] propose.

use super::super::tidy::{apply_mutex_fields, mutex_fields, tail_groups};

#[test]
fn a_final_unsafe_block_takes_its_tail_inside() {
    let text = "    fn g(&self) -> bool {
        unsafe {
            if stack_obj.is_type(GUID_A) {
                return true;
            }
            return stack_obj.is_type(GUID_B);
        }
    }";
    assert_eq!(
        tail_groups(text),
        [vec![(
            5,
            "            stack_obj.is_type(GUID_B)".to_owned()
        )]]
    );
}

#[test]
fn an_unsafe_block_before_a_footer_takes_its_tail() {
    let text = "    fn g(&self, sim: &mut Sim) -> bool {
        unsafe {
            stack_obj.attr[1] = 2;
            if sim.motive.fun > 3 {
                return false;
            } else {
                return true;
            }
        }
        dead_nodes {
            1: op 0x0002(0x01, 0x00) -> true: 2, false: error;
        }
    }";
    assert_eq!(
        tail_groups(text),
        [vec![
            (4, "                false".to_owned()),
            (6, "                true".to_owned()),
        ]]
    );
}

#[test]
fn an_unsafe_block_that_is_not_last_keeps_its_returns() {
    // The parser refuses a tail in an `unsafe` block that does not end the body.
    let text = "    fn g(&self, sim: &mut Sim) -> bool {
        unsafe {
            stack_obj.attr[1] = 2;
            return true;
        }
        sim.motive.fun = 1;
    }";
    assert!(tail_groups(text).is_empty());
}

#[test]
fn a_let_unsafe_block_is_no_tail_block() {
    let text = "    fn g(&self) -> bool {
        let obj: Object = unsafe {
            return true;
        }
    }";
    assert!(tail_groups(text).is_empty());
}

#[test]
fn a_diverging_branch_keeps_its_statement() {
    let text = "    fn g(&self, sim: &mut Sim) -> bool {
        sim.motive.fun = 1;
        if !globals::wash(sim) {
            panic!();
        } else if sim.motive.fun > 2 {
            return error;
        } else {
            return true;
        }
    }";
    assert_eq!(
        tail_groups(text),
        [vec![(7, "            true".to_owned())]]
    );
}

#[test]
fn a_chain_whose_every_branch_diverges_is_left_alone() {
    let text = "    fn g(&self, sim: &mut Sim) -> bool {
        if sim.motive.fun > 2 {
            panic!();
        } else {
            return error;
        }
    }";
    assert!(tail_groups(text).is_empty());
}

#[test]
fn a_branch_ending_in_a_plain_statement_refuses_the_chain() {
    let text = "    fn g(&self, sim: &mut Sim) -> bool {
        if sim.motive.fun > 2 {
            sim.motive.fun = 1;
        } else {
            return true;
        }
    }";
    assert!(tail_groups(text).is_empty());
}

#[test]
fn a_footer_inside_a_nested_block_is_not_passed_over() {
    // Only a tree body's last item is its footer.
    let text = "    fn g(&self, sim: &mut Sim) -> bool {
        if sim.motive.fun > 2 {
            return true;
            dead_nodes {
                1: op 0x0002(0x01, 0x00) -> true: 2, false: error;
            }
        } else {
            return false;
        }
    }";
    assert!(tail_groups(text).is_empty());
}

// Mutex fields.

/// A lifted object with `fields` (one `name: i16,` each) and the trees `items`.
fn object(fields: &[&str], items: &str) -> String {
    let fields: String = fields.iter().map(|f| format!("    {f}: i16,\n")).collect();
    format!(
        "#[derive(Default)]\nstruct Bench {{\n{fields}}}\n\nimpl Object for Bench {{\n    const NAME: &str = \"Bench\";\n\n    #[id(4096)]\n    fn init(&mut self) {{\n        self.attr_0 = 0;\n        self.value = 1;\n    }}\n}}\n\nimpl Bench {{\n{items}}}\n"
    )
}

/// A tree locking `attr_0` with `set`, unlocking it on both exits.
const SIT: &str = "    fn sit(&mut self, sim: &mut Sim) -> bool {
        if self.attr_0 != 0 {
            return false;
        }
        self.attr_0 = SET;
        if !(sim.priority != 0) {
            self.attr_0 = 0;
            false
        } else {
            sim.motive.comfort = 3;
            self.attr_0 = 0;
            true
        }
    }
    fn can_sit(&self, sim: &Sim) -> bool {
        if self.attr_0 != 0 {
            return false;
        }
        !(self.attr_0 == 0) || sim.motive.comfort < 9
    }
";

/// [`SIT`] storing `set`.
fn sit(set: &str) -> String {
    SIT.replace("SET", set)
}

/// `text` with every field [`mutex_fields`] proposes written.
fn all_mutexes(text: &str) -> String {
    apply_mutex_fields(text, &mutex_fields(text))
}

#[test]
fn a_balanced_lock_is_a_mutex_with_a_guard() {
    let text = object(&["attr_0"], &sit("1"));
    let found = mutex_fields(&text);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].ty, "Mutex<()>");
    let out = apply_mutex_fields(&text, &found);
    assert!(out.contains("    attr_0: Mutex<()>,\n"), "{out}");
    assert!(
        out.contains(
            "        let Some(_guard) = self.attr_0.try_lock() else {\n            return false;\n        };\n        if !(sim.priority != 0) {\n            false\n        } else {\n            sim.motive.comfort = 3;\n            true\n        }\n"
        ),
        "{out}"
    );
    // Init's clear is the mutex's own; the tests read `is_locked()`.
    assert!(
        out.contains("    fn init(&mut self) {\n        self.value = 1;\n"),
        "{out}"
    );
    assert!(
        out.contains("        if self.attr_0.is_locked() {\n            return false;\n        }\n        self.attr_0.is_locked() || sim.motive.comfort < 9\n"),
        "{out}"
    );
    assert!(!out.contains("self.attr_0 ="), "{out}");
}

#[test]
fn a_lock_holding_an_id_is_a_mutex_of_object_ids() {
    let text = object(&["attr_0"], &sit("sim.id"));
    let found = mutex_fields(&text);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].ty, "Mutex<ObjectId>");
    let out = apply_mutex_fields(&text, &found);
    assert!(
        out.contains("let Some(_guard) = self.attr_0.try_lock(sim.id) else {"),
        "{out}"
    );
    // A stored ID could be 0, and the raw cursor too: neither is a holder.
    for holder in ["slot_0", "stack_obj.id", "2"] {
        assert!(
            mutex_fields(&object(&["attr_0"], &sit(holder))).is_empty(),
            "{holder}"
        );
    }
}

#[test]
fn an_unlock_in_another_tree_is_no_mutex() {
    // The release of another tree is no guard's drop.
    let items = format!(
        "{}    fn stand(&mut self) {{\n        self.attr_0 = 0;\n    }}\n",
        sit("1")
    );
    assert!(mutex_fields(&object(&["attr_0"], &items)).is_empty());
}

#[test]
fn a_lock_word_read_as_a_value_is_no_mutex() {
    for line in [
        "        self.attr_1 = self.attr_0;\n",
        "        if self.attr_0 == 1 {\n            sim.motive.fun = 1;\n        }\n",
        "        self.attr_0 += 1;\n",
        "        obj.attr_0 = 1;\n",
        "        sim.motive.fun = self.attr_0 + 1;\n",
    ] {
        let items = format!(
            "{}    fn peek(&mut self, sim: &mut Sim) {{\n{line}    }}\n",
            sit("1")
        );
        assert!(
            mutex_fields(&object(&["attr_0", "attr_1"], &items)).is_empty(),
            "{line}"
        );
    }
}

#[test]
fn a_tighter_operator_keeps_its_zero_test() {
    // `a + self.attr_0 != 0` compares the sum: no `is_locked()` there.
    let items = format!(
        "{}    fn peek(&mut self, sim: &mut Sim) -> bool {{\n        sim.motive.fun + self.attr_0 != 0\n    }}\n",
        sit("1")
    );
    assert!(mutex_fields(&object(&["attr_0"], &items)).is_empty());
}

#[test]
fn a_numbered_cell_of_the_lock_word_is_no_mutex() {
    // `attr[0]` reaches the word (raw blocks too); another number does not, an unknown one may.
    for (cell, ok) in [
        ("my.attr[0]", false),
        ("stack_obj.attr[0]", false),
        ("obj.attr[slot_0]", false),
        ("obj.attr[3]", true),
    ] {
        let items = format!(
            "{}    fn peek(&mut self, sim: &mut Sim) {{\n        raw {{\n            {cell} := 1;\n        }}\n    }}\n",
            sit("1")
        );
        assert_eq!(
            !mutex_fields(&object(&["attr_0"], &items)).is_empty(),
            ok,
            "{cell}"
        );
    }
}

#[test]
fn a_set_with_no_test_before_it_is_no_mutex() {
    let items = "    fn sit(&mut self, sim: &mut Sim) {
        self.attr_0 = 1;
        sim.motive.comfort = 3;
        self.attr_0 = 0;
    }
";
    assert!(mutex_fields(&object(&["attr_0"], items)).is_empty());
}

#[test]
fn a_tree_taking_the_lock_twice_is_no_mutex() {
    let items = "    fn sit(&mut self, sim: &mut Sim) -> bool {
        if self.attr_0 != 0 {
            return false;
        }
        self.attr_0 = 1;
        self.attr_0 = 0;
        if self.attr_0 != 0 {
            return false;
        }
        self.attr_0 = 1;
        self.attr_0 = 0;
        true
    }
";
    assert!(mutex_fields(&object(&["attr_0"], items)).is_empty());
}

#[test]
fn ids_and_units_in_one_field_are_no_mutex() {
    let items = format!(
        "{}{}",
        sit("1"),
        sit("sim.id")
            .replace("fn sit(", "fn perch(")
            .replace("fn can_sit(", "fn can_perch(")
    );
    assert!(mutex_fields(&object(&["attr_0"], &items)).is_empty());
}

#[test]
fn a_field_named_like_a_prefix_of_another_is_told_apart() {
    // `attr_1` and `attr_10`: the second's stores are not the first's.
    let fields: Vec<String> = (0..11).map(|k| format!("attr_{k}")).collect();
    let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
    let items = format!(
        "{}    fn tally(&mut self) {{\n        self.attr_10 = 7;\n    }}\n",
        sit("1").replace("attr_0", "attr_1")
    );
    let text = object(&fields, &items).replace("        self.attr_0 = 0;\n", "");
    let found = mutex_fields(&text);
    assert_eq!(
        found.iter().map(|m| m.field.as_str()).collect::<Vec<_>>(),
        ["attr_1"]
    );
}

#[test]
fn two_locks_name_their_guards_for_their_fields() {
    let items = format!(
        "{}{}",
        sit("1"),
        sit("1")
            .replace("attr_0", "attr_1")
            .replace("fn sit(", "fn perch(")
            .replace("fn can_sit(", "fn can_perch(")
    );
    let out = all_mutexes(&object(&["attr_0", "attr_1"], &items));
    assert!(
        out.contains("let Some(_attr_0_guard) = self.attr_0.try_lock() else {"),
        "{out}"
    );
    assert!(
        out.contains("let Some(_attr_1_guard) = self.attr_1.try_lock() else {"),
        "{out}"
    );
}

#[test]
fn a_raw_scope_operand_is_no_way_past_the_lock() {
    // `scope(22, 0)` writes the stack object's slot 0, and `stack_obj` may be `self`: a raw
    // scope operand in any spelling may reach the word.
    for operand in ["scope(22, 0)", "scope(0x16, 0)"] {
        let items = format!(
            "{}    fn poke(&mut self) -> bool {{\n        raw {{\n            relationship(column: 0, dir: 0, flags: 0, value: {operand}) pad(5: 0xff);\n        }}\n        true\n    }}\n",
            sit("1")
        );
        assert!(
            mutex_fields(&object(&["attr_0"], &items)).is_empty(),
            "{operand}"
        );
    }
}

#[test]
fn a_type_attribute_cell_is_not_an_instance_slot() {
    // `type_attr[0]` is the type's table: it does not reach the instance's slot 0.
    let items = format!(
        "{}    fn peek(&self) -> bool {{\n        me.type_attr[0] == 0\n    }}\n",
        sit("1")
    );
    assert_eq!(mutex_fields(&object(&["attr_0"], &items)).len(), 1);
}

#[test]
fn a_lifecycle_hook_that_takes_the_lock_may_clear_it_first() {
    // `reset` clears every mutex word itself, before its own acquire as anywhere else.
    let items = format!(
        "{}    fn reset(&mut self) -> bool {{\n        self.attr_0 = 0;\n        if self.attr_0 != 0 {{\n            return false;\n        }}\n        self.attr_0 = 1;\n        self.attr_0 = 0;\n        true\n    }}\n",
        sit("1")
    );
    let out = all_mutexes(&object(&["attr_0"], &items));
    assert!(
        out.contains(
            "    fn reset(&mut self) -> bool {\n        let Some(_guard) = self.attr_0.try_lock() else {\n            return false;\n        };\n        true\n    }\n"
        ),
        "{out}"
    );
}

#[test]
fn a_line_testing_two_locks_takes_both_rewrites() {
    let items = format!(
        "{}{}    fn peek(&self) -> bool {{\n        if self.attr_0 != 0 && self.attr_1 != 0 {{\n            return false;\n        }}\n        true\n    }}\n",
        sit("1"),
        sit("1")
            .replace("attr_0", "attr_1")
            .replace("fn sit(", "fn perch(")
            .replace("fn can_sit(", "fn can_perch(")
    );
    let out = all_mutexes(&object(&["attr_0", "attr_1"], &items));
    assert!(
        out.contains("        if self.attr_0.is_locked() && self.attr_1.is_locked() {\n"),
        "{out}"
    );
}

#[test]
fn a_unit_tree_leaving_with_a_bare_return_takes_a_guard() {
    let items = "    fn sit(&mut self, sim: &mut Sim) {
        if self.attr_0 != 0 {
            return;
        }
        self.attr_0 = 1;
        sim.motive.comfort = 7;
        self.attr_0 = 0;
    }
";
    let out = all_mutexes(&object(&["attr_0"], items));
    assert!(
        out.contains(
            "        let Some(_guard) = self.attr_0.try_lock() else {\n            return;\n        };\n        sim.motive.comfort = 7;\n    }\n"
        ),
        "{out}"
    );
}

#[test]
fn a_clear_alone_in_a_one_line_arm_leaves_the_arm_empty() {
    // The canonical layout writes an arm of one statement on its line (v3.4 Wave 11B-1).
    let items = sit("1").replace(
        "            sim.motive.comfort = 3;\n            self.attr_0 = 0;\n            true\n",
        "            match sim.motive.fun {\n                0 => { self.attr_0 = 0; }\n                _ => { self.attr_0 = 0; }\n            }\n            true\n",
    );
    let text = object(&["attr_0"], &items);
    let found = mutex_fields(&text);
    assert_eq!(found.len(), 1, "{text}");
    let out = apply_mutex_fields(&text, &found);
    assert!(
        out.contains("                0 => {}\n                _ => {}\n"),
        "{out}"
    );
    assert!(!out.contains("self.attr_0 ="), "{out}");
}
