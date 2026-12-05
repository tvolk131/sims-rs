//! Integration tests for v2.33: in behavioral mode, a call into a tree that takes no
//! arguments (and is not indexed) is written argless whatever operand words it carries,
//! since the call copies none of them; a library tree counts when the lift is told so
//! (`DecompileV2Options::library_argless`).
//!
//! Every object, identifier and GUID (`0x7E33_xxxx`) here is synthetic.

use std::collections::{BTreeMap, BTreeSet};

use crate::v2_helpers::compile_bytes;
use sims_antics::v2::lint::lint_v2_source;
use sims_antics::v2::{
    DecompileV2Options, DecompileV2Report, TreeCheck, decompile_iff_to_v2_report,
};
use sims_formats::iff::Iff;

/// An object holding `trees`, after `head` (its `use` lines).
fn object(head: &str, trees: &str) -> String {
    format!(
        "{head}struct SynthShelf {{\n    mood: i16,\n}}\n\nimpl Default for SynthShelf {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthShelf {{\n    const NAME: &str = \"Synth Shelf\";\n    const GUID: u32 = 0x7E33_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthShelf {{\n{trees}\n}}\n"
    )
}

/// Lifts `src` in `mode` (`true` is behavioral) with `options` otherwise.
fn lift_with(src: &str, behavioral: bool, options: DecompileV2Options) -> DecompileV2Report {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let options = DecompileV2Options {
        behavioral,
        ..options
    };
    decompile_iff_to_v2_report(&iff, &options).expect("lift")
}

fn lift(src: &str, behavioral: bool) -> DecompileV2Report {
    lift_with(src, behavioral, DecompileV2Options::default())
}

/// Every tree is proven, the text holds each of `want` and none of `not`, and it builds and
/// lints clean.
fn proven(report: &DecompileV2Report, want: &[&str], not: &[&str]) {
    let lifted = &report.source;
    assert!(report.compiled);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{lifted}",
        report.trees
    );
    for w in want {
        assert!(crate::common::spells(lifted, w), "missing {w:?}:\n{lifted}");
    }
    for n in not {
        assert!(!lifted.contains(n), "unexpected {n:?}:\n{lifted}");
    }
    compile_bytes(lifted);
    let lints = lint_v2_source(lifted, "lifted.antics").expect("lint");
    let lints = crate::common::without_advisory(lints);
    assert!(lints.is_empty(), "{lints:?}\n{lifted}");
}

/// Tree 4300 calls 4301, which takes no arguments, with the operand words `0, 0, 0, 0`
/// (what the authoring tools leave), where v2 writes an argless call as `call 4301(temps)`.
/// `callee_attrs` goes in 4301's `#[bhav(..)]`.
fn zero_word_call(callee_attrs: &str) -> String {
    object(
        "",
        &format!(
            "    #[bhav(id = 4300, locals = 0)]\n    fn work(&mut self) {{\n        raw {{\n            if !call 4301(0, 0, 0, 0) {{\n                return error;\n            }}\n        }}\n        self.mood = 2;\n    }}\n    #[bhav(id = 4301, args = 0, locals = 0{callee_attrs})]\n    fn bump(&mut self) -> bool {{\n        self.mood += 1;\n        return true;\n    }}\n"
        ),
    )
}

/// Behavioral mode: the call copies none of its operand words into the argless callee, so
/// it is written `self.bump()` and proves.
#[test]
fn a_zero_word_call_into_an_argless_tree_is_written_argless() {
    let report = lift(&zero_word_call(""), true);
    proven(&report, &["self.bump()"], &["raw {", "call 4301"]);
}

/// Strict mode compares the call's operand bytes, so the call stays raw.
#[test]
fn strict_mode_keeps_the_zero_word_call_raw() {
    let report = lift(&zero_word_call(""), false);
    proven(&report, &["call 4301(0, 0, 0, 0)"], &[]);
}

/// An indexed tree (kind 4) is entered at the node its first argument names, so the
/// operand words matter: the call stays raw in behavioral mode too.
#[test]
fn a_zero_word_call_into_an_indexed_tree_stays_raw() {
    let report = lift(&zero_word_call(", kind = 4"), true);
    proven(&report, &["call 4301(0, 0, 0, 0)"], &[]);
}

/// A format 0x8000 tree takes four arguments whatever its header says, so a call's words
/// reach it: the lift does not write the call argless (and the check, which reads the
/// frame the same way, would refuse it), so it stays raw in behavioral mode too.
#[test]
fn a_zero_word_call_into_a_legacy_frame_tree_stays_raw() {
    let report = lift(&zero_word_call(", format = 0x8000"), true);
    proven(&report, &["call 4301(0, 0, 0, 0)"], &["self.bump()"]);
}

/// A library tree: global 402 (`std::globals::join_stack_conversation`). Without the
/// library's word that it reads no operands, the call stays raw; with it, the call is
/// written argless and the check compares the two calls without their operands.
#[test]
fn a_zero_word_library_call_is_argless_when_the_library_says_so() {
    let src = object(
        "use std::globals::*;\n\n",
        "    #[bhav(id = 4300, locals = 0)]\n    fn work(&mut self, sim: &mut Sim) {\n        raw {\n            if !call 402(0, 0, 0, 0) {\n                return error;\n            }\n        }\n        self.mood = 2;\n    }\n",
    );
    let arities = BTreeMap::from([(402u16, 0usize)]);
    let unknown = lift_with(
        &src,
        true,
        DecompileV2Options {
            library_arities: arities.clone(),
            ..DecompileV2Options::default()
        },
    );
    proven(&unknown, &["call 402(0, 0, 0, 0)"], &[]);
    let argless = lift_with(
        &src,
        true,
        DecompileV2Options {
            library_arities: arities,
            library_argless: BTreeSet::from([402]),
            ..DecompileV2Options::default()
        },
    );
    proven(
        &argless,
        &["globals::join_stack_conversation()"],
        &["raw {", "call 402"],
    );
}

/// 4301 reads like a Sim tree (it works on the stack object's attributes) but only the
/// object tree 4300 calls it, so it is written `context = inherit` and builds as one. It
/// calls 4302, which removes the object and so is an object tree: from an inherit tree the
/// compiler takes that call only raw. Behavioral mode lifts the file again with 4301 in its
/// callers' context, where the call is a method call, and keeps that lift: fewer raw
/// statements, every tree still proven.
const INHERIT_CALLER: &str = "    #[bhav(id = 4300, locals = 0)]\n    fn work(&mut self, lot: &mut Lot) {\n        if self.tally(lot) {\n            self.mood = 1;\n        }\n    }\n    #[bhav(id = 4301, locals = 0)]\n    fn tally(&mut self, lot: &mut Lot) -> bool {\n        stack_obj.attr[0] = stack_obj.attr[1];\n        if stack_obj.attr[2] > 0 {\n            self.wipe(lot)?;\n        }\n        return true;\n    }\n    #[bhav(id = 4302, locals = 0)]\n    fn wipe(&mut self, lot: &mut Lot) -> bool {\n        self.mood = 0;\n        destroy_self();\n        return true;\n    }\n";

#[test]
fn an_inherit_tree_calling_an_object_tree_is_lifted_again_in_its_callers_context() {
    let report = lift(&object("", INHERIT_CALLER), true);
    proven(
        &report,
        &[
            "fn tally(&mut self, lot: &mut Lot) -> bool",
            "self.wipe(lot)",
        ],
        &["raw {", "call 4302", "(me: &"],
    );
}

/// Strict mode writes a tree in the context its operands prefer, a Sim tree for 4301, from
/// which the call into 4302 is just as raw: the second lift is no better, and the first
/// (4301 `context = inherit`) stays.
#[test]
fn strict_mode_keeps_the_inherit_caller() {
    let report = lift(&object("", INHERIT_CALLER), false);
    proven(&report, &["call 4302(temps)"], &[]);
}

/// Strict mode: 4301 reads like an object tree, but the Sim tree 4300 calls it, so it is
/// written `context = inherit`, and its two calls into the object tree 4302 build only raw.
/// Lifted again as an object tree, 4301 calls 4302 as methods; only 4300's one call into
/// it is raw, so the second lift has fewer raw statements and is kept.
#[test]
fn strict_mode_keeps_a_second_lift_with_fewer_raw_calls() {
    let src = object(
        "",
        "    #[bhav(id = 4300, locals = 0)]\n    fn play(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        stack_obj.attr[0] = 1;\n        stack_obj.attr[1] = 2;\n        raw {\n            if call 4301(temps) {\n                stack.attr[2] := 3;\n            }\n        }\n    }\n\n    #[bhav(id = 4301, locals = 0)]\n    fn tidy(&mut self, lot: &mut Lot) -> bool {\n        self.mood = 1;\n        if self.mood > 0 {\n            self.wipe(lot)?;\n        }\n        self.mood = 2;\n        self.wipe(lot)?;\n        return true;\n    }\n\n    #[bhav(id = 4302, locals = 0)]\n    fn wipe(&mut self, lot: &mut Lot) -> bool {\n        self.mood = 0;\n        destroy_self();\n        return true;\n    }\n",
    );
    let report = lift(&src, false);
    proven(
        &report,
        &[
            "fn tidy(&mut self, lot: &mut Lot) -> bool",
            "self.wipe(lot)",
            "call 4301(temps)",
        ],
        &["call 4302", "(me: &"],
    );
}

/// Strict mode, a second lift that loses: 4301 is `context = inherit` (the Sim tree 4300
/// calls it, its operands prefer the object) and calls the object tree 4302 once, raw.
/// Lifted again as an object tree, 4301 would call 4302 as a method, but 4300's two calls
/// into it would go raw: more raw statements, so the first lift stays.
#[test]
fn strict_mode_keeps_the_first_lift_when_the_second_has_more_raw_calls() {
    let src = object(
        "",
        "    #[bhav(id = 4300, locals = 0)]\n    fn play(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        stack_obj.attr[0] = 1;\n        raw {\n            if call 4301(temps) {\n                stack.attr[1] := 2;\n            }\n        }\n        stack_obj.attr[2] = 3;\n        raw {\n            if call 4301(temps) {\n                stack.attr[3] := 4;\n            }\n        }\n    }\n\n    #[bhav(id = 4301, locals = 0)]\n    fn tidy(&mut self, lot: &mut Lot) -> bool {\n        self.mood = 1;\n        if self.mood > 0 {\n            self.wipe(lot)?;\n        }\n        return true;\n    }\n\n    #[bhav(id = 4302, locals = 0)]\n    fn wipe(&mut self, lot: &mut Lot) -> bool {\n        self.mood = 0;\n        destroy_self();\n        return true;\n    }\n",
    );
    let report = lift(&src, false);
    proven(&report, &["(me: &", "call 4302(temps)"], &["call 4301"]);
}
