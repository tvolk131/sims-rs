//! v3.2 Wave 6B-Lift's text rewrites: engine names, `Option` tests and defaults, and tails
//! after an attribute. Each is byte-checked by the ladder; these pin what each proposes.

use super::super::engine_names::engine_name_groups;
use super::super::option_idioms::{option_default_rewrites, option_test_rewrites};
use super::super::tidy::tail_groups;
use super::*;

/// `text` with every group of `groups` applied.
fn applied(text: &str, groups: &[Vec<Rewrite>]) -> String {
    apply_groups(text, groups)
}

#[test]
fn person_words_and_expansion_bits_are_named() {
    let text = "    fn f(&self, sim: &mut Sim, world: &World) {
        sim.person[46] = 3;
        sim.motive.fun = sim.person[70] + me.person[72];
        if world.expansions.has_bit(2) && !world.expansions.has_bit(9) {
            sim.motive.fun = 1;
        }
        if expr(world.expansions.has_bit(5), 0xff) {
            sim.motive.fun = 2;
        }
    }
";
    let groups = engine_name_groups(text, true);
    // `me` and `sim` apart, and each named bit on its own.
    assert_eq!(groups.len(), 4);
    let out = applied(text, &groups);
    assert!(out.contains("sim.interest_travel = 3;"), "{out}");
    assert!(
        out.contains("sim.zodiac + me.next_footprint_extension"),
        "{out}"
    );
    assert!(
        out.contains(
            "world.expansions.contains(Expansions::Parties) && !world.expansions.has_bit(9)"
        ),
        "{out}"
    );
    // A padded `expr(..)` reads the bit by `has_bit`.
    assert!(
        out.contains("expr(world.expansions.has_bit(Expansions::BonusObjects), 0xff)"),
        "{out}"
    );
}

#[test]
fn unnamed_and_nested_person_words_and_raw_blocks_keep_their_numbers() {
    let text = "    fn f(&self, sim: &mut Sim) {
        sim.person[2] = 3;
        sim.motive.fun = obj.data.person[46];
        raw {
            stack.person[46] := 1;
        }
    }
";
    assert!(engine_name_groups(text, true).is_empty());
}

#[test]
fn a_file_with_its_own_expansions_keeps_bit_numbers() {
    let text = "enum Expansions {
    A = 1,
}

    fn f(&self, world: &World) -> bool {
        world.expansions.has_bit(2)
    }
";
    assert!(engine_name_groups(text, true).is_empty());
}

const PICK: &str = "    #[ret(temp = 0)] fn pick(&self, sim: &mut Sim) -> Option<i16> {
        Some(1)
    }
";

#[test]
fn an_option_call_a_condition_tests_takes_is_some_or_is_none() {
    let text = format!(
        "{PICK}    fn f(&self, sim: &mut Sim) {{
        if !self.pick(sim) || (sim.motive.fun > 2 && self.pick(sim)) {{
            sim.motive.fun = 1;
        }}
        while pick(sim) {{
            sim.motive.fun = 2;
        }}
    }}
"
    );
    let out = apply_rewrites(&text, &option_test_rewrites(&text));
    assert!(
        out.contains(
            "if self.pick(sim).is_none() || (sim.motive.fun > 2 && self.pick(sim).is_some()) {"
        ),
        "{out}"
    );
    assert!(out.contains("while pick(sim).is_some() {"), "{out}");
}

#[test]
fn an_option_call_read_as_a_value_is_left_alone() {
    let text = format!(
        "{PICK}    fn f(&self, sim: &mut Sim) {{
        if g(self.pick(sim)) {{
            sim.motive.fun = 1;
        }}
        if self.pick(sim)? > 2 || self.pick(sim) == 1 {{
            sim.motive.fun = 2;
        }}
        if let Some(v) = self.pick(sim) {{
            sim.motive.fun = v;
        }}
        if other(sim) {{
            sim.motive.fun = 3;
        }}
    }}
"
    );
    assert!(option_test_rewrites(&text).is_empty());
}

#[test]
fn a_default_given_first_is_unwrap_or() {
    let text = "        #[slot(0)] let mut slot_0: i16 = 4;
        if let Some(val) = self.pick(sim) {
            slot_0 = val;
        }
        sim.motive.fun = slot_0;
        let x = 2;
        if let Some(v) = self.pick(sim) {
            x = v;
        }
        x += 1;
        let y = 2;
        if let Some(v) = self.pick(y) {
            y = v;
        }";
    let found = option_default_rewrites(text);
    let lines: Vec<&str> = found.iter().map(|(_, l)| l.as_str()).collect();
    // The pin goes; `mut` stays where the block writes the name again; a call reading the
    // name keeps its `if let`.
    assert_eq!(
        lines,
        [
            "        let slot_0: i16 = self.pick(sim).unwrap_or(4);",
            "        let mut x = self.pick(sim).unwrap_or(2);",
        ]
    );
}

#[test]
fn an_if_let_else_default_is_unwrap_or_or_else() {
    let text = "        if let Some(v) = self.pick(sim) {
            x = v;
        } else {
            x = 3;
        }
        if let Some(v) = self.pick(sim) {
            y = v;
        } else {
            y = self.other(sim);
        }";
    let lines: Vec<String> = option_default_rewrites(text)
        .into_iter()
        .map(|(_, l)| l)
        .collect();
    assert_eq!(
        lines,
        [
            "        x = self.pick(sim).unwrap_or(3);",
            "        y = self.pick(sim).unwrap_or_else(|| self.other(sim));",
        ]
    );
}

#[test]
fn a_signature_after_an_attribute_takes_a_tail() {
    let text = "    #[ret(temp = 0)] fn pick(&self, sim: &mut Sim) -> Option<i16> {
        if sim.motive.fun > 3 {
            return None;
        }
        return Some(sim.motive.hunger);
    }
    fn g(&self) -> bool {
        return true;
    }";
    let groups = tail_groups(text);
    assert_eq!(
        groups,
        [
            vec![(4, "        Some(sim.motive.hunger)".to_owned())],
            vec![(7, "        true".to_owned())],
        ]
    );
}

// Review regressions (Wave 6B-Lift).

#[test]
fn an_object_label_naming_expansions_declares_nothing() {
    let text = "    const NAME: &str = \"enum Expansions\";
    // struct Expansions is not declared here either.
    fn f(&self, world: &World) -> bool {
        world.expansions.has_bit(2)
    }
";
    let out = applied(text, &engine_name_groups(text, true));
    assert!(
        out.contains("world.expansions.contains(Expansions::Parties)"),
        "{out}"
    );
}

#[test]
fn a_parenthesized_padded_bit_is_has_bit_and_its_own_group() {
    let text = "    fn f(&self, world: &World) -> bool {
        if world.expansions.has_bit(2) {
            return true;
        }
        expr((world.expansions.has_bit(5)), 0xff)
    }
";
    let groups = engine_name_groups(text, true);
    // One group per bit, so a refused one does not take the other with it.
    assert_eq!(groups.len(), 2);
    let out = applied(text, &groups);
    assert!(
        out.contains("if world.expansions.contains(Expansions::Parties) {"),
        "{out}"
    );
    assert!(
        out.contains("expr((world.expansions.has_bit(Expansions::BonusObjects)), 0xff)"),
        "{out}"
    );
}

#[test]
fn an_option_call_inside_a_tested_calls_arguments_is_not_rewritten_twice() {
    let text = format!(
        "{PICK}    fn outer(&self, sim: &mut Sim, on: bool) -> Option<i16> {{
        Some(2)
    }}
    fn f(&self, sim: &mut Sim) {{
        if !self.outer(sim, true && self.pick(sim)) {{
            sim.motive.fun = 1;
        }}
    }}
"
    );
    let found = option_test_rewrites(&text);
    // Only the tested call: its argument is a value, and the edits never overlap.
    assert_eq!(found.len(), 1);
    let out = apply_rewrites(&text, &found);
    assert!(
        out.contains("if self.outer(sim, true && self.pick(sim)).is_none() {"),
        "{out}"
    );
}

#[test]
fn a_default_that_is_not_a_literal_keeps_its_if_let() {
    let text = "        let mut x = sim.motive.hunger;
        if let Some(v) = self.pick(sim) {
            x = v;
        }
        let mut y = -4;
        if let Some(v) = self.pick(sim) {
            y = v;
        }";
    let lines: Vec<String> = option_default_rewrites(text)
        .into_iter()
        .map(|(_, l)| l)
        .collect();
    // The adapter would store `sim.motive.hunger` after the call: never the same bytes, so
    // not proposed (it would only spend a build).
    assert_eq!(lines, ["        let y = self.pick(sim).unwrap_or(-4);"]);
}

#[test]
fn a_return_before_a_dead_nodes_footer_becomes_a_tail() {
    // Since v3.2 Wave 6D-2B-Prep the formatter starts the footer on its own line after a
    // tail, and the parser reads the tail before it as the body's value (Wave 6D-Lift).
    let text = "    fn g(&self, sim: &mut Sim) -> bool {
        sim.motive.energy = 3;
        return true;
        dead_nodes {
            1: op 0x0002(0x01, 0x00) -> true: 2, false: error;
        }
    }";
    assert_eq!(tail_groups(text), [vec![(2, "        true".to_owned())]]);
}

// Review regressions (Wave 7C-2).

/// A person object's own words go through `self` only where every OBJD of the input file is a
/// person's: an overlay keeping another definition of a different type (which may run the same
/// tree) keeps `me.<cell>[N]`.
#[test]
fn person_self_words_need_every_input_definition_to_be_a_person() {
    let text = "    const OBJECT_TYPE: u16 = 2;
    fn init(&mut self) {
        me.motive[7] = 1;
        me.motive[Motive::Fun] = me.person[58];
    }
";
    let out = applied(text, &engine_name_groups(text, true));
    assert!(
        out.contains("self.motive.hunger = 1;") && out.contains("self.motive.fun = self.age;"),
        "{out}"
    );
    assert!(engine_name_groups(text, false).is_empty());
}
