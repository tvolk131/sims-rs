//! Integration tests for v2.29: the lift spells a type test whose result is discarded as
//! `let _ = x.is_type(..);`, an animation step whose result is discarded as the `Anim`
//! builder's statement, and a relationship read into or written from an object's `i16` word.
//!
//! Every object, identifier and GUID (`0x7E29_xxxx`) here is synthetic.

use crate::v2_helpers::{keeps_raw, lifts_to, lifts_to_in_each_mode};
use sims_antics::v2::{PackResolverConfig, expand_v2_source_to_objects};

/// The `.air` of the object's tree 4300.
fn air(src: &str) -> String {
    let air = expand_v2_source_to_objects("v2_29.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected lower ok, got: {e}\n{src}"))
        .into_iter()
        .next()
        .expect("one object")
        .air_source();
    let start = air.find("tree 4300").expect("tree 4300");
    air[start..].to_owned()
}

/// An object whose tree 4300 runs `body`.
fn object(body: &str) -> String {
    object_in("", body)
}

/// [`object`] whose tree 4300 also declares the contexts `ctx` (`", world: &mut World"`).
fn object_in(ctx: &str, body: &str) -> String {
    format!(
        "struct SynthLab {{\n    mood: i16,\n    level: i16,\n}}\n\nimpl Default for SynthLab {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n            level: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthLab {{\n    const NAME: &str = \"Synth Lab\";\n    const GUID: u32 = 0x7E29_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthLab {{\n    #[bhav(id = 4300, args = 4, locals = 2)]\n    fn work(&mut self{ctx}) {{\n{body}\n    }}\n}}\n"
    )
}

/// `let _ = x.is_type(..);` is the one type test node, both of whose exits go on.
#[test]
fn a_discarded_type_test_is_the_one_node() {
    let text = air(&object(
        "        let _ = stack_obj.is_type(0x7E29_0002);\n        self.mood = 1;",
    ));
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let test = lines
        .iter()
        .position(|l| l.starts_with("if test_object_type("))
        .unwrap_or_else(|| panic!("{text}"));
    assert_eq!(lines[test + 1], "}", "{text}");
}

/// The lift spells a discarded type test as `let _ = ..`, in strict and in behavioral mode.
#[test]
fn the_lift_spells_a_discarded_type_test() {
    lifts_to_in_each_mode(
        &object(
            "        raw {\n            test_object_type(0x7E29_0002, stack_obj);\n        }\n        self.mood = 1;",
        ),
        &["let _ = unsafe { stack_obj.is_type("],
        &["#[stack_obj] obj: Object", "let _ = obj.is_type("],
    );
}

/// A relationship is written from, or read into, an object's word, not only a local, a temp
/// or a parameter.
#[test]
fn the_lift_spells_a_relationship_with_any_word() {
    lifts_to(
        &object_in(
            ", world: &mut World",
            "        raw {\n            relationship(column: 3, dir: 1, flags: 4, value: stack.attr[2]);\n            relationship(column: 2, dir: 0, flags: 0, value: my.attr[1]);\n            relationship(column: 1, dir: 0, flags: 4, value: global[1]);\n        }\n        self.mood = 1;",
        ),
        &[
            "Rel::to_me().column(3).set(stack_obj.attr[2]);",
            "Rel::from_me().column(RelColumn::Flags).get(&mut self.attr_1);",
            "Rel::from_me().column(RelColumn::Lifetime).set(world.day);",
        ],
    );
}

/// An object handle is not an `i16` word: a relationship written from one stays raw.
#[test]
fn the_lift_keeps_a_relationship_from_a_handle_raw() {
    for value in ["stack_obj", "my.slot[0]"] {
        let line = format!("relationship(column: 3, dir: 1, flags: 4, value: {value});");
        keeps_raw(
            &object(&format!(
                "        raw {{\n            {line}\n        }}\n        self.mood = 1;"
            )),
            &line,
        );
    }
}

/// `.is_type` takes a handle: a discarded type test of a temp, an `i16`, stays raw.
#[test]
fn the_lift_keeps_a_discarded_type_test_of_a_word_raw() {
    keeps_raw(
        &object(
            "        raw {\n            test_object_type(0x7E29_0002, temp[0]);\n        }\n        self.mood = 1;",
        ),
        "test_object_type(0x7e290002, temp[0]);",
    );
}

/// A slot past 255 has no `.slot[N]` spelling that builds: its discarded type test stays raw.
#[test]
fn the_lift_keeps_a_discarded_type_test_of_a_far_slot_raw() {
    keeps_raw(
        &object(
            "        raw {\n            test_object_type(0x7E29_0002, my.slot[256]);\n        }\n        self.mood = 1;",
        ),
        "test_object_type(0x7e290002, my.slot[256]);",
    );
}

/// Without flag 0x20 the step has no event local, and `.step()` builds its local byte as 0,
/// so a node with another byte there stays raw.
#[test]
fn the_lift_keeps_a_step_with_an_unused_local_byte_raw() {
    let line = "animate(clip: 5, table: 0, flags: 0, events: 0, local: 1);";
    keeps_raw(
        &object(&format!(
            "        raw {{\n            {line}\n        }}\n        self.mood = 1;"
        )),
        line,
    );
}

/// A single animation step whose result is discarded is spelled as the builder's statement,
/// dropping its event local when nothing reads it (`.ignore_events()` keeps flag 0x20).
#[test]
fn the_lift_spells_a_discarded_animation_step() {
    lifts_to(
        &object(
            "        raw {\n            animate(clip: 0, table: 0, flags: 16, events: 0, local: 0);\n        }\n        self.mood = 1;\n        raw {\n            animate(clip: 5, table: 0, flags: 0, events: 0, local: 0);\n        }\n        self.mood = 2;\n        raw {\n            animate(clip: 6, table: 0, flags: 48, events: 0, local: 1);\n        }\n        self.mood = 3;",
        ),
        &[
            "Anim::new(0).flags(AnimFlags::Carry).step();",
            "Anim::new(5).step();",
            "Anim::new(6).flags(AnimFlags::Carry).ignore_events().step();",
        ],
    );
}
