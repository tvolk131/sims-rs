//! Integration tests for v2.29: the lift spells a type test whose result is discarded as
//! `let _ = x.is_type(..);`, an animation step whose result is discarded as the `Anim`
//! builder's statement, and a relationship read into or written from an object's `i16` word.
//!
//! Every object, identifier and GUID (`0x7E29_xxxx`) here is synthetic.

use sims_antics::v2::lint::lint_v2_source;
use sims_antics::v2::{
    DecompileV2Options, PackResolverConfig, TreeCheck, compile_v2_source,
    decompile_iff_to_v2_report, expand_v2_source_to_objects,
};
use sims_formats::iff::Iff;

fn compile(src: &str) -> Vec<u8> {
    compile_v2_source("v2_29.antics", src, &PackResolverConfig::default())
        .map(|c| c.iff_bytes)
        .unwrap_or_else(|e| panic!("expected compile ok, got: {e}\n--- source ---\n{src}"))
}

/// The `.air` of the object's tree 4300.
fn air(src: &str) -> String {
    let air = expand_v2_source_to_objects("v2_29.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected lower ok, got: {e}\n{src}"))
        .into_iter()
        .next()
        .expect("one object")
        .air_source;
    let start = air.find("tree 4300").expect("tree 4300");
    air[start..].to_owned()
}

/// An object whose tree 4300 runs `body`.
fn object(body: &str) -> String {
    format!(
        "object \"Synth Lab\" {{\n    guid: 0x7E29_0001;\n    price: 10;\n    state mood: i16 = 0;\n    state level: i16 = 0;\n    #[bhav(id = 4300, args = 4, locals = 2)]\n    fn work(&mut self) {{\n{body}\n    }}\n}}\n"
    )
}

/// Lifts `src` in both modes: every tree is proven identical, the text has no `raw { }` and
/// holds each of `want`, and it builds and lints clean.
fn lifts_to(src: &str, want: &[&str]) {
    let iff = Iff::parse(compile(src)).expect("parse IFF");
    for behavioral in [false, true] {
        let options = DecompileV2Options {
            behavioral,
            ..DecompileV2Options::default()
        };
        let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
        assert!(report.compiled);
        let lifted = &report.source;
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical)),
            "{:?}\n{lifted}",
            report.trees
        );
        for w in want {
            assert!(lifted.contains(w), "missing {w:?}:\n{lifted}");
        }
        assert!(!lifted.contains("raw {"), "{lifted}");
        compile(lifted);
        let lints = lint_v2_source(lifted, "lifted.antics").expect("lint");
        let lints = crate::common::without_advisory(lints);
        assert!(lints.is_empty(), "{lints:?}\n{lifted}");
    }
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
    lifts_to(
        &object(
            "        raw {\n            test_object_type(0x7E29_0002, stack_obj);\n        }\n        self.mood = 1;",
        ),
        &["let _ = stack_obj.is_type("],
    );
}

/// A relationship is written from, or read into, an object's word, not only a local, a temp
/// or a parameter.
#[test]
fn the_lift_spells_a_relationship_with_any_word() {
    lifts_to(
        &object(
            "        raw {\n            relationship(column: 3, dir: 1, flags: 4, value: stack.attr[2]);\n            relationship(column: 2, dir: 0, flags: 0, value: my.attr[1]);\n            relationship(column: 1, dir: 0, flags: 4, value: global[1]);\n        }\n        self.mood = 1;",
        ),
        &[
            "Rel::to_me().column(3).set(stack_obj.attr[2]);",
            "Rel::from_me().column(RelColumn::Flags).get(&mut self.attr_1);",
            "Rel::from_me().column(RelColumn::Lifetime).set(world.day);",
        ],
    );
}

/// Lifts `src` unchecked (every spelling on) and in both checked modes: `kept` stays a raw
/// line, and every checked tree is proven identical.
fn keeps_raw(src: &str, kept: &str) {
    let iff = Iff::parse(compile(src)).expect("parse IFF");
    let unchecked = DecompileV2Options {
        validate: false,
        ..DecompileV2Options::default()
    };
    let lifted = decompile_iff_to_v2_report(&iff, &unchecked)
        .expect("lift")
        .source;
    assert!(lifted.contains(kept), "missing {kept:?}:\n{lifted}");
    for behavioral in [false, true] {
        let options = DecompileV2Options {
            behavioral,
            ..DecompileV2Options::default()
        };
        let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
        let lifted = &report.source;
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical)),
            "{:?}\n{lifted}",
            report.trees
        );
        assert!(lifted.contains(kept), "missing {kept:?}:\n{lifted}");
    }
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
