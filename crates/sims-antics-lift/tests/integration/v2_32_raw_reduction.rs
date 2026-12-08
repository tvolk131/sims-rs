//! Integration tests for v2.32: in behavioral mode, a private tree only other private trees
//! call is written in its callers' context when they agree; and in both modes, a tree that
//! steps `stack_obj` itself keeps its loops over the lot on `stack_obj` rather than the
//! `for` loop v2 would run on a local.
//!
//! Every object, identifier and GUID (`0x7E32_xxxx`) here is synthetic.

use crate::common::assert_contains_all;
use crate::v2_helpers::compile_bytes;
use sims_antics_lift::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics_lint::lint_v2_source;
use sims_formats::iff::Iff;

/// An object holding `trees`.
fn object(trees: &str) -> String {
    format!(
        "struct SynthDesk {{\n    mood: i16,\n}}\n\nimpl Default for SynthDesk {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthDesk {{\n    const NAME: &str = \"Synth Desk\";\n    const GUID: u32 = 0x7E32_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthDesk {{\n{trees}\n}}\n"
    )
}

/// Lifts `src` in `mode` (`true` is behavioral).
fn lift(src: &str, behavioral: bool) -> sims_antics_lift::DecompileV2Report {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    decompile_iff_to_v2_report(&iff, &options).expect("lift")
}

/// Lifts `src` in both modes: see [`lifts_in`].
fn lifts_to(src: &str, want: &[&str], not: &[&str]) {
    lifts_in(src, &[false, true], want, not);
}

/// Lifts `src` in each of `modes`: every tree is proven, the text has no `raw { }`, holds
/// each of `want` and none of `not`, and it builds and lints clean.
fn lifts_in(src: &str, modes: &[bool], want: &[&str], not: &[&str]) {
    for &behavioral in modes {
        let report = lift(src, behavioral);
        assert!(report.compiled);
        let lifted = &report.source;
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical)
                    || (behavioral && matches!(t.check, TreeCheck::Equivalent))),
            "{:?}\n{lifted}",
            report.trees
        );
        for w in want {
            assert!(crate::common::spells(lifted, w), "missing {w:?}:\n{lifted}");
        }
        for n in not {
            assert!(!lifted.contains(n), "unexpected {n:?}:\n{lifted}");
        }
        assert!(!lifted.contains("raw {"), "{lifted}");
        compile_bytes(lifted);
        let lints = lint_v2_source(lifted, "lifted.antics").expect("lint");
        let lints = crate::common::without_advisory(lints);
        assert!(lints.is_empty(), "{lints:?}\n{lifted}");
    }
}

/// Trees 4300 (an object tree) and 4301, whose operands read like a Sim tree's (the stack
/// object's attributes). 4301 removes the object, which a `context = inherit` tree cannot
/// spell, so it is written in one context or the other. Removing it changes the lot, which
/// both trees declare.
const OBJECT_CALLER: &str = "    #[bhav(id = 4300, locals = 0)]\n    fn work(&mut self, lot: &mut Lot) {\n        if self.tally(lot) {\n            self.mood = 1;\n        }\n    }\n    #[bhav(id = 4301, locals = 0)]\n    fn tally(&mut self, lot: &mut Lot) -> bool {\n        stack_obj.attr[0] = stack_obj.attr[1];\n        if stack_obj.attr[2] > 0 {\n            destroy_self();\n        }\n        return true;\n    }\n";

/// Trees 4300 (a Sim tree) and 4301, whose operands read like an object tree's (the
/// running Sim's own attributes, `me`). 4301 removes the Sim, so it is not
/// `context = inherit` either. Removing it changes the lot, which both trees declare.
const SIM_CALLER: &str = "    #[bhav(id = 4300, locals = 0)]\n    fn play(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        stack_obj.attr[0] = 1;\n        stack_obj.attr[1] = 2;\n        if self.mark(sim, lot) {\n            stack_obj.attr[2] = 3;\n        }\n    }\n\n    #[bhav(id = 4301, locals = 0)]\n    fn mark(&mut self, sim: &mut Sim, lot: &mut Lot) -> bool {\n        me.attr[0] = 4;\n        if me.attr[1] > 9 {\n            sim.remove();\n        }\n        return true;\n    }\n";

/// Behavioral mode: a tree only an object tree calls runs as the object, so the lift
/// writes it as an object tree, where the call into it builds, rather than in the context
/// its operands prefer, where v2 refuses that call.
#[test]
fn a_tree_only_object_trees_call_is_an_object_tree() {
    lifts_in(
        &object(OBJECT_CALLER),
        &[true],
        &[
            "fn tally(&mut self, lot: &mut Lot) -> bool",
            "self.tally(lot)",
            "destroy_self();",
        ],
        &["(me: &", "sim: &"],
    );
}

/// Behavioral mode: a call in a node no node reaches never runs, so it does not count. Sim
/// tree 4302 holds a dead call into `tally`, and `tally` is still written as the object tree
/// its one live caller runs it as.
#[test]
fn a_dead_call_does_not_count_as_a_caller() {
    let dead = "    #[bhav(id = 4302, locals = 0)]\n    fn rest(&mut self, sim: &mut Sim) -> bool {\n        stack_obj.attr[0] = 1;\n        return false;\n        dead_nodes {\n            1: op 0x10CD(0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff) -> true: true, false: false;\n        }\n    }\n";
    lifts_in(
        &object(&format!("{OBJECT_CALLER}{dead}")),
        &[true],
        &[
            "fn tally(&mut self, lot: &mut Lot) -> bool",
            "self.tally(lot)",
        ],
        &["(me: &", "fn tally(&mut self, sim: &"],
    );
}

/// Behavioral mode: an indexed tree (kind 4) may be entered at any node, so a call no edge
/// from node 0 reaches still counts. Sim tree 4302 calls `tally` only from node 1, which
/// its callers enter it at, so `tally` has callers of both contexts and keeps the context
/// its operands prefer.
#[test]
fn an_indexed_trees_unreached_call_counts_as_a_caller() {
    let indexed = "    #[bhav(id = 4302, kind = 4, locals = 0)]\n    fn pick(&mut self, sim: &mut Sim, lot: &mut Lot) {\n        raw {\n            @n0: expr(stack.attr[0] := 1) -> true: true, false: error;\n            @n1: op 0x10CD(0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff) -> true: true, false: false;\n        }\n    }\n";
    let report = lift(&object(&format!("{OBJECT_CALLER}{indexed}")), true);
    let lifted = &report.source;
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{lifted}",
        report.trees
    );
    assert_contains_all(
        lifted,
        &["fn tally(&mut self, sim: &mut Sim, lot: &mut Lot) -> bool"],
    );
}

/// Behavioral mode, the other way round: a tree only a Sim tree calls runs as the Sim and
/// is written as a Sim tree.
#[test]
fn a_tree_only_sim_trees_call_is_a_sim_tree() {
    lifts_in(
        &object(SIM_CALLER),
        &[true],
        &[
            "fn mark(&self, sim: &mut Sim, lot: &mut Lot) -> bool",
            "self.mark(sim, lot)",
            "sim.remove();",
        ],
        &["(me: &"],
    );
}

/// Strict mode keeps writing such a tree in the context its operands prefer, and the call
/// into it raw: there the inherit trial proves some callers only through those raw calls.
/// Every tree is still proven.
#[test]
fn strict_mode_writes_the_callee_in_its_operands_context() {
    for (src, callee, not) in [
        (
            OBJECT_CALLER,
            "fn tally(&mut self, sim: &mut Sim, lot: &mut Lot) -> bool",
            "fn tally(&mut self, lot: &mut Lot) -> bool",
        ),
        (
            SIM_CALLER,
            "fn mark(&mut self, lot: &mut Lot) -> bool",
            "fn mark(&self, sim: &mut Sim, lot: &mut Lot) -> bool",
        ),
    ] {
        let report = lift(&object(src), false);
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
        assert!(lifted.contains(callee), "{lifted}");
        assert!(!lifted.contains(not), "{lifted}");
        assert!(lifted.contains("call 4301(temps)"), "{lifted}");
    }
}

/// Three private object trees that call each other in a cycle (and nothing else calls)
/// are never decided by their callers: each keeps the context its operands prefer, so the
/// calls build and every tree proves.
#[test]
fn a_call_cycle_keeps_its_operands_contexts() {
    lifts_in(
        &object(
            "    #[bhav(id = 4300, locals = 0)]\n    fn first(&mut self) -> bool {\n        if self.mood > 5 {\n            return true;\n        }\n        self.mood += 1;\n        return self.third();\n    }\n    #[bhav(id = 4301, locals = 0)]\n    fn relay(&mut self) -> bool {\n        self.mood += 2;\n        return self.first();\n    }\n    #[bhav(id = 4302, locals = 0)]\n    fn third(&mut self) -> bool {\n        self.mood += 3;\n        return self.relay();\n    }\n",
        ),
        &[true],
        &["self.third()", "self.first()", "self.relay()"],
        &["sim: &"],
    );
}

/// Behavioral mode, a cycle of mixed contexts: object tree 4300 and Sim tree 4301 call
/// each other, and 4301 calls object tree 4302. A sweep that updated each tree from its
/// callers in place would settle all three on the Sim. Neither tree of the cycle is
/// decided (each builds as `context = inherit`), nor is 4302, which only the cycle calls:
/// it stays the object tree its operands prefer.
#[test]
fn a_mixed_call_cycle_and_its_callee_keep_their_operands_contexts() {
    let src = object(
        "    #[bhav(id = 4300, locals = 0)]\n    fn first(&mut self, lot: &mut Lot) -> bool {\n        if self.mood > 5 {\n            return true;\n        }\n        self.mood += 1;\n        raw {\n            if call 4301(temps) {\n                return true;\n            }\n        }\n        return false;\n    }\n\n    #[bhav(id = 4301, locals = 0)]\n    fn relay(&mut self, sim: &mut Sim, lot: &mut Lot) -> bool {\n        stack_obj.attr[0] = 1;\n        raw {\n            if call 4302(temps) {\n                return true;\n            }\n        }\n        raw {\n            if call 4300(temps) {\n                return true;\n            }\n        }\n        return false;\n    }\n\n    #[bhav(id = 4302, locals = 0)]\n    fn leaf(&mut self, lot: &mut Lot) -> bool {\n        self.mood = 3;\n        destroy_self();\n        return true;\n    }\n",
    );
    let report = lift(&src, true);
    let lifted = &report.source;
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{lifted}",
        report.trees
    );
    assert_contains_all(lifted, &["fn leaf(&mut self, lot: &mut Lot) -> bool"]);
    assert!(!lifted.contains("fn leaf(&mut self, sim: &"), "{lifted}");
}

/// A tree that steps `stack_obj` itself keeps its count of the lot's objects on
/// `stack_obj`: v2 would run a `for` loop over the lot on a local of its own there.
#[test]
fn a_tree_that_steps_the_cursor_keeps_its_lot_loop_on_the_cursor() {
    lifts_to(
        &object(
            "    #[bhav(id = 4300, locals = 1)]\n    fn count(&mut self, lot: &Lot) {\n        let mut n: i16;\n        n = 0;\n        stack_obj = 0;\n        while SetToNext::all().step(&mut stack_obj) {\n            if stack_obj.room == 0 {\n                n += 1;\n            }\n        }\n        SetToNext::part().step(&mut stack_obj);\n        self.mood = n;\n    }\n",
        ),
        // The step loop is the cursor walk (Wave 3B), not `lot.objects()`.
        &[
            "#[stack_obj] for obj in SetToNext::all() {",
            "SetToNext::part().step(&mut stack_obj);",
        ],
        &["lot.objects()"],
    );
}

/// Without the tree's own step, the same count is the `for` loop, even when the tree's
/// label reads like a step (the scan skips attributes and strings).
#[test]
fn a_tree_that_keeps_the_cursor_counts_with_a_for_loop() {
    lifts_to(
        &object(
            "    #[bhav(id = 4300, locals = 1, label = \"make_new_character( find_best_object(\")]\n    fn count(&mut self, lot: &Lot) {\n        let mut n: i16;\n        n = 0;\n        stack_obj = 0;\n        while SetToNext::all().step(&mut stack_obj) {\n            if stack_obj.room == 0 {\n                n += 1;\n            }\n        }\n        self.mood = n;\n    }\n",
        ),
        &["lot.objects()"],
        &["while SetToNext::all()"],
    );
}
