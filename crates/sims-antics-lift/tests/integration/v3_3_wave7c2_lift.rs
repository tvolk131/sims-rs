//! Wave 7C-2: `lift --v2` writes Wave 7B-1's typed builtins (`is_using_stack_obj`, the
//! interface-event pair, `Headline::..().local(x)`), and a private tree whose exits return a
//! stored value as `#[ret(temp = k)] -> Option<i16>` though no caller reads the value, in
//! strict and in behavioral mode. Every object is synthetic (GUIDs in the clean-room
//! 0x7E00_xxxx range).

use crate::common::{assert_contains_all, wrap_object, wrap_probe_with};
use crate::v2_helpers::{lacks, lift_source};

/// Tree 4300, a tree a Sim runs (it reads the Sim's age), running `body`.
fn sim_tree(body: &str) -> &'static str {
    wrap_object(&format!(
        "
    #[bhav(id = 4300)]
    fn work(&mut self, sim: &mut Sim) -> bool {{
        if sim.age < 18 {{
            return false;
        }}
{body}
        true
    }}
"
    ))
}

#[test]
fn test_sim_interacting_with_and_the_interface_events_lift_typed() {
    let src = sim_tree(
        "        if !is_using_stack_obj() {
            return false;
        }
        take_interface_events();
        release_interface_events();",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        assert_contains_all(
            &lifted,
            &[
                "is_using_stack_obj()",
                "take_interface_events();",
                "release_interface_events();",
            ],
        );
        lacks(&lifted, &["test_sim_interacting_with", "tutorial", "raw {"]);
    }
}

#[test]
fn test_sim_interacting_with_a_person_lifts_with_its_argument() {
    let src = sim_tree(
        "        if !is_using_stack_obj(stack_obj) {
            return false;
        }",
    );
    // The strict lift reads the stack object in `unsafe { }`; the behavioral one names it
    // as the tree's `#[stack_obj]` parameter.
    for (behavioral, call) in [
        (false, "unsafe { is_using_stack_obj(stack_obj) }"),
        (true, "is_using_stack_obj(obj)"),
    ] {
        let lifted = lift_source(src, behavioral);
        assert_contains_all(&lifted, &[call]);
        lacks(&lifted, &["test_sim_interacting_with", "raw {"]);
    }
}

/// Set Headline's local operand is read only for kind 7, index 2: `.local(x)` names it.
#[test]
fn a_headline_local_lifts_as_local() {
    let src = wrap_object(
        "
    #[bhav(id = 4300, locals = 2)]
    fn work(&mut self) {
        raw {
            @n0: expr(local[1] := my.attr[0]) -> true: @n1, false: @n1;
            @n1: op 0x0029(2, 0, 2, 7, 0, 0, 0, 0) -> true: true, false: true;
        }
    }
",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        assert_contains_all(&lifted, &["Headline::new(7, 2).local(slot_1).run();"]);
        lacks(&lifted, &["set_headline", "raw {"]);
    }
}

/// A private tree storing a value in temp 0 right before each `true` exit is an `Option`
/// tree, though its one caller only tests it.
#[test]
fn a_stored_value_exit_is_an_option_return_with_no_reader() {
    let src = wrap_object(
        "
    #[bhav(id = 4301)]
    #[ret(temp = 0)]
    fn pick(&mut self, sim: &mut Sim) -> Option<i16> {
        if sim.motive.fun > 3 {
            return None;
        }
        Some(sim.motive.hunger)
    }

    #[bhav(id = 4300)]
    fn check(&mut self, sim: &mut Sim) {
        if self.pick(sim).is_some() {
            sim.motive.fun = 1;
        }
    }
",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        assert_contains_all(
            &lifted,
            &[
                "#[ret(temp = 0)]",
                "-> Option<i16>",
                "return None;",
                ".is_some()",
            ],
        );
        lacks(&lifted, &["temp[0] =", "call_with_temps!"]);
    }
}

/// In a person object's own tree (its init hook, which `self` runs), `me` is the person: its
/// own words lift through `self`.
#[test]
fn a_person_objects_own_words_lift_through_self() {
    let src = wrap_probe_with(
        "",
        &[],
        "    const OBJECT_TYPE: u16 = 2;

    #[id(4096)]
    fn init(&mut self) {
        if self.motive.hunger > 2 {
            self.skill.creativity = 3;
        }
        self.priority = self.age;
        self.flags2.set_bit(8);
    }
",
        "",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        assert_contains_all(
            &lifted,
            &[
                "self.motive.hunger > 2",
                "self.skill.creativity = 3;",
                "self.priority = self.age;",
            ],
        );
        lacks(&lifted, &["me.person[", "me.motive["]);
    }
}

/// A helper storing a value in a temp its caller reads (temp 2) and another in temp 0 that
/// no caller reads returns the read one: a stored-value exit alone does not claim temp 0.
#[test]
fn a_read_temp_wins_over_a_stored_value_with_no_reader() {
    let src = wrap_object(
        "
    #[bhav(id = 4301)]
    fn pick(&mut self, sim: &mut Sim) -> bool {
        if sim.motive.fun > 3 {
            return false;
        }
        unsafe {
            temp[2] = sim.motive.hunger;
            temp[0] = 11;
        }
        true
    }

    #[bhav(id = 4300)]
    fn check(&mut self, sim: &mut Sim) {
        if unsafe { call_with_temps!(self.pick(sim)) } {
            sim.motive.fun = unsafe { temp[2] };
        }
    }
",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        assert_contains_all(&lifted, &["#[ret(temp = 2)]"]);
        lacks(&lifted, &["#[ret(temp = 0)]"]);
    }
}
