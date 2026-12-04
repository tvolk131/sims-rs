//! Integration tests for v2.30: a local that only holds handles for type tests is declared
//! `ObjectId` so its tests are spelled `.is_type(..)`, the UI Effect node is spelled as the
//! `UiEffect` builder, and the padded idle notice is spelled whether or not the tree keeps
//! its extras.
//!
//! Every object, identifier and GUID (`0x7E30_xxxx`) here is synthetic.

use sims_antics::v2::lint::lint_v2_source;
use sims_antics::v2::{
    DecompileV2Options, PackResolverConfig, TreeCheck, compile_v2_source,
    decompile_iff_to_v2_report,
};
use sims_formats::iff::Iff;

fn compile(src: &str) -> Vec<u8> {
    compile_v2_source("v2_30.antics", src, &PackResolverConfig::default())
        .map(|c| c.iff_bytes)
        .unwrap_or_else(|e| panic!("expected compile ok, got: {e}\n--- source ---\n{src}"))
}

/// An object whose tree 4300 runs `body`.
fn object(body: &str) -> String {
    format!(
        "object \"Synth Lab\" {{\n    guid: 0x7E30_0001;\n    price: 10;\n    state mood: i16 = 0;\n    state level: i16 = 0;\n    #[bhav(id = 4300, args = 4, locals = 2)]\n    fn work(&mut self) {{\n{body}\n    }}\n}}\n"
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

/// A local that only ever holds a handle, read by type tests, is declared `ObjectId`.
#[test]
fn the_lift_declares_a_handle_local_as_an_object() {
    lifts_to(
        &object(
            "        raw {\n            local[0] := stack_obj;\n            test_object_type(0x7E30_0002, local[0]);\n        }\n        self.mood = 1;",
        ),
        &[
            "let slot_0: ObjectId = stack_obj;",
            "let _ = slot_0.is_type(GUID_7E300002);",
        ],
    );
}

/// A local that arithmetic also reads or writes is a number: it stays `i16`, and its type
/// test stays raw.
#[test]
fn the_lift_keeps_a_numeric_local_an_i16() {
    let line = "test_object_type(0x7e300002, local[0]);";
    keeps_raw(
        &object(&format!(
            "        raw {{\n            local[0] := stack_obj;\n            {line}\n        }}\n        self.mood = 1;\n        raw {{\n            local[0] *= 2;\n            my.attr[0] := local[0];\n        }}"
        )),
        line,
    );
}

/// Every mode the VM reads, with and without the highlight flag, is spelled as the builder.
#[test]
fn the_lift_spells_a_ui_effect() {
    lifts_to(
        &object(
            "        raw {\n            local[0] := stack_obj;\n            ui_effect(mode: 0, target: local[0], flags: 0);\n            ui_effect(mode: 0, target: local[0], flags: 1);\n            ui_effect(mode: 1, target: stack_obj, flags: 1);\n            ui_effect(mode: 2, target: my.attr[1], flags: 0);\n        }",
        ),
        &[
            "UiEffect::button(slot_0).run();",
            "UiEffect::button(slot_0).highlight().run();",
            "UiEffect::portrait(stack_obj).highlight().run();",
            "UiEffect::relationship(self.attr_1).run();",
        ],
    );
}

/// The builder writes the node the raw spelling writes.
#[test]
fn the_ui_effect_builder_is_the_raw_node() {
    for (spelled, raw) in [
        (
            "UiEffect::button(stack_obj).run()",
            "ui_effect(mode: 0, target: stack_obj, flags: 0)",
        ),
        (
            "UiEffect::portrait(stack_obj).highlight().run()",
            "ui_effect(mode: 1, target: stack_obj, flags: 1)",
        ),
        (
            "UiEffect::relationship(self.mood).highlight(false).run()",
            "ui_effect(mode: 2, target: my.attr[0], flags: 0)",
        ),
    ] {
        assert_eq!(
            compile(&object(&format!("        {spelled};"))),
            compile(&object(&format!(
                "        raw {{\n            {raw};\n        }}"
            ))),
            "{spelled}"
        );
    }
}

/// The builder refuses an unknown constructor, modifier or terminal, a wrong arity and a
/// target that is neither a handle nor a word.
#[test]
fn the_ui_effect_builder_refuses_bad_calls() {
    for (call, want) in [
        ("UiEffect::flash(stack_obj).run()", "constructor"),
        ("UiEffect::button(stack_obj, 1).run()", "argument"),
        ("UiEffect::button(stack_obj).blink().run()", "modifier"),
        ("UiEffect::button(stack_obj).go()", "terminal"),
        ("UiEffect::button(stack_obj).highlight(1).run()", "bool"),
        ("UiEffect::button(\"x\").run()", ""),
    ] {
        let src = object(&format!("        {call};"));
        let err = compile_v2_source("v2_30.antics", &src, &PackResolverConfig::default())
            .err()
            .unwrap_or_else(|| panic!("{call} built"))
            .to_string();
        assert!(err.contains(want), "{call}: {err}");
    }
}

/// A mode the VM does not read, or a flag byte past the highlight bit, stays raw.
#[test]
fn the_lift_keeps_an_unread_ui_effect_raw() {
    for (line, kept) in [
        (
            "ui_effect(mode: 3, target: stack_obj, flags: 0);",
            "ui_effect(mode: 3)",
        ),
        (
            "ui_effect(mode: 0, target: stack_obj, flags: 2);",
            "ui_effect(mode: 0, target: stack_obj, flags: 2);",
        ),
    ] {
        keeps_raw(
            &object(&format!(
                "        raw {{\n            {line}\n        }}\n        self.mood = 1;"
            )),
            kept,
        );
    }
}

/// The padded idle notice is the bytes `notify_out_of_idle()` builds.
#[test]
fn the_lift_spells_the_padded_idle_notice() {
    lifts_to(
        &object(
            "        raw {\n            notify_idle() pad 0xff;\n        }\n        self.mood = 1;",
        ),
        &["notify_out_of_idle();"],
    );
}

/// `UiEffect` has no `bool` value: the node always takes its true exit.
#[test]
fn the_ui_effect_builder_is_a_statement_only() {
    for line in [
        "let v = UiEffect::button(stack_obj).run(); self.mood = v as i16;",
        "if UiEffect::button(stack_obj).run() { self.mood = 1; }",
        "if !UiEffect::portrait(stack_obj).run() { self.mood = 1; }",
    ] {
        let src = object(&format!("        {line}"));
        let err = compile_v2_source("v2_30.antics", &src, &PackResolverConfig::default())
            .err()
            .unwrap_or_else(|| panic!("{line} built"))
            .to_string();
        assert!(err.contains("is a statement"), "{line}: {err}");
    }
}

/// A local a padded flag test or an animation's event local makes a number stays `i16`,
/// and only that one: another local the same tree type tests is still a handle.
#[test]
fn a_numeric_local_leaves_another_handle_local_an_object() {
    for use_ in [
        "expr(local[0] flag_test 1) pad 0xff;",
        "animate(clip: 1, flags: 32, local: 0);",
    ] {
        let src = object(&format!(
            "        raw {{\n            local[0] := stack_obj;\n            local[1] := stack_obj;\n            test_object_type(0x7E30_0002, local[0]);\n            test_object_type(0x7E30_0003, local[1]);\n            {use_}\n        }}\n        self.mood = 1;"
        ));
        let iff = Iff::parse(compile(&src)).expect("parse IFF");
        for (behavioral, validate) in [(false, false), (false, true), (true, true)] {
            let options = DecompileV2Options {
                behavioral,
                validate,
                ..DecompileV2Options::default()
            };
            let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
            let lifted = &report.source;
            assert!(lifted.contains("let slot_1: ObjectId"), "{use_}\n{lifted}");
            assert!(
                lifted.contains("slot_1.is_type(GUID_7E300003)"),
                "{use_}\n{lifted}"
            );
            assert!(!lifted.contains("slot_0: ObjectId"), "{use_}\n{lifted}");
            if validate {
                assert!(
                    report
                        .trees
                        .iter()
                        .all(|t| matches!(t.check, TreeCheck::Identical)),
                    "{:?}\n{lifted}",
                    report.trees
                );
                compile(lifted);
            }
        }
    }
}

/// A field that takes a handle as well as an `i16` (a relationship's `local:`, a pushed
/// interaction's icon and object) leaves a type-tested local a handle (Sol review round 2).
#[test]
fn a_handle_field_leaves_a_handle_local_an_object() {
    for use_ in [
        "relationship(column: 0, dir: 2, flags: 4, value: temp[0], local: 0);",
        "push_interaction(menu: 0, object: 0, priority: 0, flags: 3, icon: 0);",
    ] {
        let src = object(&format!(
            "        raw {{\n            local[0] := stack_obj;\n            test_object_type(0x7E30_0002, local[0]);\n            {use_}\n        }}\n        self.mood = 1;"
        ));
        let iff = Iff::parse(compile(&src)).expect("parse IFF");
        for (behavioral, validate) in [(false, false), (false, true), (true, true)] {
            let options = DecompileV2Options {
                behavioral,
                validate,
                ..DecompileV2Options::default()
            };
            let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
            let lifted = &report.source;
            assert!(lifted.contains("let slot_0: ObjectId"), "{use_}\n{lifted}");
            assert!(
                lifted.contains("slot_0.is_type(GUID_7E300002)"),
                "{use_}\n{lifted}"
            );
            if validate {
                assert!(
                    report
                        .trees
                        .iter()
                        .all(|t| matches!(t.check, TreeCheck::Identical)),
                    "{:?}\n{lifted}",
                    report.trees
                );
                compile(lifted);
            }
        }
    }
}
