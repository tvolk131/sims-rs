//! Integration tests for v2.22: `mut` parameters, `#[param(i)] let` bindings with no ambient
//! `param[N]` outside `raw { }`, `Snap::to(name)` / `Route::to(name)` of an argument word, the
//! advisory `constant_slot_param` and `needless_if` lints, and the lift's parameter naming,
//! scratch-word demotion and `if f() { A } else { A }` as `let _ = f(); A`.
//!
//! Every object, identifier and GUID (`0x7E21_xxxx`) here is synthetic.

use crate::common::assert_contains_all;
use crate::v2_helpers::{compile_bytes, lint, of_rule};
use sims_antics::v2::fmt::is_v2_formatted;
use sims_antics::v2::{PackResolverConfig, compile_v2_source};
use sims_antics_lift::decompile::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics_lint::{
    Applicability, CONSTANT_SLOT_PARAM, LINT_RULES, LintDiagnostic, LintInput, NEEDLESS_IF,
    fix_v2_input, is_advisory_rule, lint_v2_behavioral_idioms,
};
use sims_formats::iff::Iff;

fn compile_err(src: &str) -> String {
    compile_v2_source("v2_22.antics", src, &PackResolverConfig::default())
        .expect_err(&format!("expected a compile error, succeeded:\n{src}"))
        .message
}

/// An object with `members` in it.
fn object(members: &str) -> String {
    format!(
        "struct SynthParams {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthParams {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthParams {{\n    const NAME: &str = \"Synth Params\";\n    const GUID: u32 = 0x7E21_0002;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthParams {{\n{members}\n}}\n"
    )
}

/// `lint --fix` on `src`, which must leave it unchanged.
fn assert_fix_leaves(src: &str) {
    let input = LintInput {
        name: "v2_22.antics".to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    };
    let fixed = fix_v2_input(&input).expect("fix");
    assert!(!fixed.changed, "{}", fixed.fixed_source);
}

/// Lifts the object `src` compiles to: every tree proven, the text formatted and clean of all
/// but the advisory rules, and building again.
fn lift(src: &str, behavioral: bool) -> String {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
    assert!(report.compiled, "{}", report.source);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    assert!(
        is_v2_formatted(&report.source).expect("fmt"),
        "{}",
        report.source
    );
    let lints: Vec<_> = lint(&report.source)
        .into_iter()
        .filter(|d| !is_advisory_rule(d.rule))
        .collect();
    assert!(lints.is_empty(), "{lints:#?}\n{}", report.source);
    compile_bytes(&report.source);
    report.source
}

/// The lifted text of the tree pinned to `id`, from its attribute line to its closing brace.
fn tree(source: &str, id: u16) -> &str {
    let start = source
        .find(&format!("#[bhav(id = {id}"))
        .unwrap_or_else(|| panic!("no tree {id}\n{source}"));
    let end = source[start..].find("\n    }\n").expect("end of tree") + start;
    &source[start..end]
}

#[test]
fn the_new_rules_are_registered_and_advisory() {
    for rule in [CONSTANT_SLOT_PARAM, NEEDLESS_IF] {
        assert!(LINT_RULES.iter().any(|r| r.name == rule), "{rule}");
        assert!(is_advisory_rule(rule), "{rule}");
    }
}

// ---- parameters ----

#[test]
fn a_mut_parameter_builds_as_its_param_binding_and_an_immutable_one_refuses_writes() {
    let by_signature = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, mut a: i16) {\n        a += 1;\n        self.n = a;\n    }",
    );
    let by_binding = object(
        "    #[bhav(id = 4300, args = 1)]\n    fn work(&mut self) {\n        #[param(0)] let mut a: i16;\n        a += 1;\n        self.n = a;\n    }",
    );
    // The binding is the retired spelling the parameter replaces: its bytes are the oracle.
    let binding_bytes = {
        let _legacy = sims_antics::v2::lift_syntax_scope();
        compile_bytes(&by_binding)
    };
    assert_eq!(compile_bytes(&by_signature), binding_bytes);
    let immutable = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, a: i16) {\n        a += 1;\n        self.n = a;\n    }",
    );
    let e = compile_err(&immutable);
    assert!(e.contains("mut a"), "{e}");
}

#[test]
fn ambient_param_words_are_refused_outside_raw() {
    let ambient = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, a: i16) {\n        self.n = param[0] + a;\n    }",
    );
    let e = compile_err(&ambient);
    assert!(
        e.contains("ambient 'param[0]' is only allowed in 'unsafe { }' or 'raw { }'")
            && e.contains("'mut arg_0: i16'")
            && e.contains("'unsafe { param[0] }'"),
        "{e}"
    );
    // A write is refused too.
    let write = object(
        "    #[bhav(id = 4300, args = 2)]\n    fn work(&mut self) {\n        param[1] = 3;\n    }",
    );
    let e = compile_err(&write);
    assert!(e.contains("ambient 'param[1]'"), "{e}");
    // In `raw { }` the word is still the frame's.
    compile_bytes(&object(
        "    #[bhav(id = 4300, args = 1)]\n    fn work(&mut self) -> bool {\n        raw {\n            @n0: expr(my.attr[0] := param[0]) -> true: true, false: true;\n        }\n        return true;\n    }",
    ));
}

#[test]
fn a_param_binding_names_one_argument_word_once() {
    let outside = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.n = unsafe { param[0] };\n    }",
    );
    let e = compile_err(&outside);
    assert!(e.contains("outside this tree's 0 argument(s)"), "{e}");
    // Naming a word twice is an error of the retired binding alone (an `unsafe` read of
    // the word by number names nothing).
    let _legacy = sims_antics::v2::lift_syntax_scope();
    let twice = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, a: i16) {\n        #[param(0)] let w: i16;\n        self.n = w;\n    }",
    );
    let e = compile_err(&twice);
    assert!(e.contains("param[0] is already named 'a'"), "{e}");
}

// ---- slot parameters ----

#[test]
fn a_slot_named_by_an_argument_word_reads_that_word() {
    let by_name = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, front: i16) {\n        let _ = Route::to(front).run();\n        let _ = Snap::to(front).run();\n    }",
    );
    let by_index = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, front: i16) {\n        let _ = Route::to_param(0).run();\n        let _ = Snap::to_param(0).run();\n    }",
    );
    assert_eq!(compile_bytes(&by_name), compile_bytes(&by_index));
    // A literal still names the slot itself.
    let literal = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, front: i16) {\n        let _ = Route::to(0).run();\n        let _ = Snap::to(0).run();\n    }",
    );
    assert_ne!(compile_bytes(&by_name), compile_bytes(&literal));
}

#[test]
fn a_slot_parameter_only_a_constant_reaches_is_reported_with_a_candidate_fix() {
    let src = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, mut front: i16) {\n        front = 2;\n        let _ = Snap::to(front).run();\n    }",
    );
    let diags = lint(&src);
    let found = of_rule(&diags, CONSTANT_SLOT_PARAM);
    assert_eq!(found.len(), 1, "{diags:#?}");
    assert!(found[0].fix.is_none(), "warning only: {:?}", found[0]);
    assert!(
        found[0]
            .help
            .as_deref()
            .is_some_and(|h| h.contains("to(2)")),
        "{found:#?}"
    );
    // The behavioral lift's candidate: the use by its slot, and the write nothing else reads.
    let candidates = lint_v2_behavioral_idioms(&src, "v2_22.antics").expect("idioms");
    let candidate = of_rule(&candidates, CONSTANT_SLOT_PARAM);
    assert_eq!(candidate.len(), 1, "{candidates:#?}");
    let fix = candidate[0].fix.as_ref().expect("a candidate fix");
    assert_eq!(fix.applicability, Applicability::MaybeIncorrect);
    assert!(
        fix.edits.iter().any(|e| e.replacement.contains("to(2)")),
        "{fix:#?}"
    );
    assert!(
        fix.edits
            .iter()
            .any(|e| src[e.start..e.end].contains("front = 2;")),
        "{fix:#?}"
    );
    // Another value may reach it: nothing to report.
    let joined = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, mut front: i16) {\n        if self.n > 0 {\n            front = 2;\n        }\n        let _ = Snap::to(front).run();\n    }",
    );
    assert!(of_rule(&lint(&joined), CONSTANT_SLOT_PARAM).is_empty());
    // `--fix` never applies it: the operand mode changes.
    assert_fix_leaves(&src);
}

// ---- needless_if ----

#[test]
fn an_empty_if_with_a_pure_test_is_reported_and_a_call_s_is_not() {
    let pure = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        if self.n > 0 {}\n        self.m = 1;\n    }",
    );
    let diags = lint(&pure);
    let found = of_rule(&diags, NEEDLESS_IF);
    assert_eq!(found.len(), 1, "{diags:#?}");
    assert_fix_leaves(&pure);
    let call = object(
        "    #[bhav(id = 4300)]\n    fn ready(&mut self) -> bool {\n        self.n += 1;\n        return self.n > 2;\n    }\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) {\n        if self.ready() {}\n        self.m = 1;\n    }",
    );
    assert!(of_rule(&lint(&call), NEEDLESS_IF).is_empty());
    let with_else = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        if self.n > 0 {} else {\n            self.m = 1;\n        }\n    }",
    );
    assert!(of_rule(&lint(&with_else), NEEDLESS_IF).is_empty());
}

// ---- the lift ----

/// A tree whose argument words are read by name.
const NAMED_WORDS: &str = "    #[bhav(id = 4300, args = 2)]\n    fn work(&mut self) -> bool {\n        raw {\n            @n0: expr(my.attr[0] := param[1]) -> true: @n1, false: @n1;\n            @n1: expr(param[0] += 1) -> true: @n2, false: @n2;\n            @n2: expr(my.attr[1] := param[0]) -> true: true, false: true;\n        }\n        return true;\n    }";

#[test]
fn the_lift_names_every_argument_word_in_both_modes() {
    let src = object(NAMED_WORDS);
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let work = tree(&lifted, 4300);
        let outside_raw = work.split("raw {").next().unwrap_or(work);
        assert!(!outside_raw.contains("param["), "{lifted}");
        assert!(
            work.contains("#[param(") || work.contains(": i16"),
            "{lifted}"
        );
    }
}

/// A call both of whose exits end the tree the same way, written `if f() { A } else { A }`:
/// the twins are one node (`return true;`), so `let _ = f(); A` builds the same.
const TWIN_CALL: &str = "    #[bhav(id = 4300)]\n    fn ready(&mut self) -> bool {\n        self.n += 1;\n        return self.n > 2;\n    }\n\n    #[bhav(id = 4301)]\n    fn check(&mut self) -> bool {\n        self.m = 1;\n        if self.ready() {\n            return true;\n        } else {\n            return true;\n        }\n    }";

#[test]
fn the_lift_writes_a_call_whose_exits_meet_as_let_discard() {
    let src = object(TWIN_CALL);
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let check = tree(&lifted, 4301);
        assert!(!check.contains("} else {"), "{lifted}");
        assert!(check.contains("let _ = self.ready();"), "{lifted}");
    }
}

/// An argument word the tree only writes before reading, which no caller passes: the
/// behavioral lift demotes it to a scratch local (which v3.3 Wave 7H-3's live ranges then
/// write in place, as it is read once right after its store), and the strict lift keeps it a
/// `#[param]` word.
const SCRATCH_WORD: &str = "    #[bhav(id = 4300, args = 2)]\n    fn helper(&mut self) -> bool {\n        raw {\n            @n0: expr(param[1] := my.attr[0]) -> true: @n1, false: @n1;\n            @n1: expr(my.attr[1] := param[1]) -> true: true, false: true;\n        }\n        return true;\n    }\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) {\n        let _ = self.helper();\n    }";

#[test]
fn the_behavioral_lift_demotes_a_scratch_argument_word() {
    let src = object(SCRATCH_WORD);
    let strict = lift(&src, false);
    assert!(!tree(&strict, 4300).contains("scratch_"), "{strict}");
    let behavioral = lift(&src, true);
    let helper = tree(&behavioral, 4300);
    // the frame keeps its shape, and the word is no parameter
    assert_contains_all(helper, &["args = 2", "self.attr_1 = self.attr_0;"]);
    assert!(!helper.contains("param"), "{behavioral}");
}

/// A pure test both of whose exits reach the same node, after a node nothing reaches (which
/// leaves the behavioral lift's tree `Equivalent`, so a dropped test keeps its verdict).
const EMPTY_TEST: &str = "    #[bhav(id = 4300)]\n    fn work(&mut self) -> bool {\n        raw {\n            @n0: expr(my.attr[0] > 0) -> true: @n1, false: @n1;\n            @n1: expr(my.attr[1] := 1) -> true: true, false: true;\n            @n2: expr(my.attr[1] := 2) -> true: true, false: true;\n        }\n        return true;\n    }";

#[test]
fn the_behavioral_lift_drops_a_proven_empty_if_and_the_strict_lift_keeps_it() {
    let src = object(EMPTY_TEST);
    let strict = lift(&src, false);
    assert!(
        tree(&strict, 4300).contains("if self.attr_0 > 0 {}"),
        "{strict}"
    );
    let behavioral = lift(&src, true);
    let work = tree(&behavioral, 4300);
    assert!(!work.contains("if "), "{behavioral}");
    assert!(work.contains("self.attr_1 = 1;"), "{behavioral}");
}

// ---- review round 1 ----

#[test]
fn a_routing_slot_keeps_its_name_over_a_parameter_of_the_same_name() {
    let slot = "    const front: Slot = Slot::routing([0.0, -0.75, 0.0]);\n";
    let shadowed = object(&format!(
        "{slot}    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, front: i16) {{\n        let _ = Route::to(front).run();\n        let _ = Snap::to(front).run();\n        self.n = front;\n    }}"
    ));
    let plain = object(&format!(
        "{slot}    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, other: i16) {{\n        let _ = Route::to(front).run();\n        let _ = Snap::to(front).run();\n        self.n = other;\n    }}"
    ));
    assert_eq!(compile_bytes(&shadowed), compile_bytes(&plain));
}

#[test]
fn set_to_next_steps_only_a_parameter_that_can_hold_any_object() {
    let flag = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, lot: &Lot, mut flag: bool) {\n        let _ = SetToNext::person().step(&mut flag);\n    }",
    );
    let e = compile_err(&flag);
    assert!(e.contains("needs an i16 or ObjectId parameter"), "{e}");
    compile_bytes(&object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, lot: &Lot, mut cursor: ObjectId) {\n        let _ = SetToNext::person().step(&mut cursor);\n    }",
    ));
}

#[test]
fn a_parameter_holding_self_is_read_only_in_a_ref_self_tree() {
    let assigned = object(
        "    #[bhav(id = 4300)]\n    fn work(&self, mut id: ObjectId) {\n        id = self;\n        id.graphic = 1;\n    }",
    );
    let e = compile_err(&assigned);
    assert!(e.contains("'&mut self'"), "{e}");
    // A stepped cursor is not taken for `self`, as for a local or `&mut param[0]` (a lifted
    // `&self` tree steps its argument word and writes through it).
    let stepped = |cell: &str, params: &str, decl: &str| {
        object(&format!(
            "    #[bhav(id = 4300, args = 1)]\n    fn work(&self, lot: &Lot{params}) {{\n{decl}        let _ = SetToNext::all().step(&mut {cell});\n        stack_obj = {cell};\n        stack_obj.graphic = 1;\n    }}"
        ))
    };
    compile_bytes(&stepped("id", ", mut id: ObjectId", ""));
    compile_bytes(&stepped("c", "", "        let mut c: ObjectId = 0;\n"));
}

#[test]
fn a_guard_expression_and_an_inline_default_may_not_read_an_ambient_word() {
    let guard = object(
        "    #[interaction(\"Use\", guard = Self::can_interaction_use)]\n    fn interaction_use(&mut self, sim: &mut Sim) {}\n\n    fn can_interaction_use(&self, sim: &Sim, is_auto: bool) -> bool {\n        param[0] == 1\n    }",
    );
    let e = compile_err(&guard);
    assert!(e.contains("ambient 'param[0]'"), "{e}");
    let default = object(
        "    fn bump(&mut self, x: i16 = param[0]) {\n        self.n = x;\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&mut self, a: i16) {\n        self.bump();\n        self.m = a;\n    }",
    );
    let e = compile_err(&default);
    assert!(e.contains("ambient 'param[0]'"), "{e}");
}

#[test]
fn a_functional_s_header_counts_a_word_read_as_a_slot() {
    compile_bytes(&object(
        "    #[functional(prep)]\n    fn prep(&mut self, a: i16) {\n        let _ = Route::to(unsafe { param[3] }).run();\n        self.n = a;\n    }",
    ));
}

/// `constant_slot_param` on `body` (a tree with `mut slot: i16`), after `prelude` members.
fn slot_diags(prelude: &str, body: &str) -> Vec<LintDiagnostic> {
    let src = object(&format!(
        "{prelude}    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, mut slot: i16) {{\n{body}\n    }}"
    ));
    lint(&src)
        .into_iter()
        .filter(|d| d.rule == CONSTANT_SLOT_PARAM)
        .collect()
}

#[test]
fn the_slot_analysis_follows_writes_in_tests_helpers_and_literal_range() {
    // A write in the `if` test reaches its arm.
    let d = slot_diags(
        "",
        "        slot = 2;\n        if SetToNext::person().step(&mut slot) {\n            let _ = Snap::to(slot).run();\n        }",
    );
    assert!(d.is_empty(), "{d:#?}");
    // So does one in the same expression.
    let d = slot_diags(
        "",
        "        slot = 2;\n        if SetToNext::person().step(&mut slot) && Snap::to(slot).run() {\n            self.n = 1;\n        }",
    );
    assert!(d.is_empty(), "{d:#?}");
    // An inline helper may write the caller's word.
    let d = slot_diags(
        "    fn reset(&mut self) {\n        unsafe {\n            param[0] = 3;\n        }\n    }\n\n",
        "        slot = 2;\n        self.reset();\n        let _ = Snap::to(slot).run();",
    );
    assert!(d.is_empty(), "{d:#?}");
    // A literal slot is never negative.
    let d = slot_diags(
        "",
        "        slot = -1;\n        let _ = Snap::to(slot).run();",
    );
    assert!(d.is_empty(), "{d:#?}");
    // A tree call runs in a frame of its own.
    let d = slot_diags(
        "    #[bhav(id = 4301)]\n    fn other(&mut self) {\n        self.m = 1;\n    }\n\n",
        "        slot = 2;\n        self.other();\n        let _ = Snap::to(slot).run();",
    );
    assert_eq!(d.len(), 1, "{d:#?}");
}

#[test]
fn a_slot_write_set_to_next_may_read_is_kept() {
    let src = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, mut slot: i16) {\n        slot = 2;\n        let _ = SetToNext::all().step();\n        let _ = Snap::to(slot).run();\n    }",
    );
    let candidates = lint_v2_behavioral_idioms(&src, "v2_22.antics").expect("idioms");
    let candidate = of_rule(&candidates, CONSTANT_SLOT_PARAM);
    assert_eq!(candidate.len(), 1, "{candidates:#?}");
    let fix = candidate[0].fix.as_ref().expect("a candidate fix");
    assert!(
        fix.edits
            .iter()
            .all(|e| !src[e.start..e.end].contains("slot = 2;")),
        "{fix:#?}"
    );
}

#[test]
fn an_empty_if_reading_the_lockout_word_is_not_needless() {
    let src = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        if self.in_use > 0 {}\n        self.m = 1;\n    }",
    );
    assert!(of_rule(&lint(&src), NEEDLESS_IF).is_empty());
}

// ---- review round 2 ----

#[test]
fn a_positional_word_stays_named_when_its_name_is_shadowed() {
    // Naming a word twice is an error of the retired binding alone (an `unsafe` write of
    // the word by number names nothing).
    let _legacy = sims_antics::v2::lift_syntax_scope();
    let shadowed = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, a: i16, ready: bool) {\n        if ready {\n            let a = 0;\n            #[param(0)] let alias: i16;\n            alias = 3;\n            self.m = a;\n        }\n        self.n = a;\n    }",
    );
    let e = compile_err(&shadowed);
    assert!(e.contains("param[0] is already named 'a'"), "{e}");
}

#[test]
fn an_inline_helper_may_not_bind_its_caller_s_immutable_word() {
    // Binding the caller's word is the retired spelling's alone (an `unsafe` write of the
    // word by number makes no such promise).
    let _legacy = sims_antics::v2::lift_syntax_scope();
    let caller = |a: &str| {
        object(&format!(
            "    fn reset(&mut self) {{\n        #[param(0)] let mut word: i16;\n        word = 3;\n    }}\n\n    #[bhav(id = 4300)]\n    fn work(&mut self, {a}: i16) {{\n        self.reset();\n        self.n = a;\n    }}"
        ))
    };
    let e = compile_err(&caller("a"));
    assert!(e.contains("the caller's immutable parameter 'a'"), "{e}");
    compile_bytes(&caller("mut a"));
}

#[test]
fn a_deref_of_a_word_holding_self_is_read_only_in_a_ref_self_tree() {
    let src = object(
        "    fn change(&self, dest: &mut ObjectId) {\n        *dest = self;\n        let alias = *dest;\n        alias.graphic = 1;\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&self, mut id: ObjectId) {\n        self.change(&mut id);\n    }",
    );
    let e = compile_err(&src);
    assert!(e.contains("'&mut self'"), "{e}");
}

#[test]
fn a_functional_s_header_counts_a_word_read_as_an_object_handle() {
    compile_bytes(&object(
        "    #[functional(prep)]\n    fn prep(&mut self, a: i16) {\n        let id: ObjectId = unsafe { param[3] };\n        id.graphic = 1;\n        self.n = a;\n    }",
    ));
}

/// `constant_slot_param` on the file `src`.
fn slot_diags_in(src: &str) -> Vec<LintDiagnostic> {
    lint(src)
        .into_iter()
        .filter(|d| d.rule == CONSTANT_SLOT_PARAM)
        .collect()
}

#[test]
fn the_slot_analysis_follows_on_drop_and_closure_helpers_aliases_and_slot_names() {
    let reset = "    fn reset(&mut self) {\n        unsafe {\n            param[2] = 3;\n        }\n    }\n\n";
    let tree = |prelude: &str, body: &str| {
        object(&format!(
            "{prelude}    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, a: i16, mut slot: i16) {{\n        self.m = a;\n{body}\n    }}"
        ))
    };
    // An `on_drop` helper runs at the scope's exit, before the use.
    let d = slot_diags_in(&tree(
        reset,
        "        slot = 2;\n        if sim.age > 0 {\n            let _c = on_drop(|| {\n                self.reset();\n            });\n        }\n        let _ = Snap::to(slot).run();",
    ));
    assert!(d.is_empty(), "{d:#?}");
    // So does one in an animation's event handler.
    let d = slot_diags_in(&tree(
        reset,
        "        slot = 2;\n        for event in Anim::new(1).event_param() {\n            self.reset();\n        }\n        let _ = Snap::to(slot).run();",
    ));
    assert!(d.is_empty(), "{d:#?}");
    // A `std` item under another name is not followed by its name.
    let d = slot_diags_in(&format!(
        "use std::prelude::{{animate as spin}};\n\n{}",
        tree(
            "",
            "        slot = 2;\n        spin(1);\n        let _ = Snap::to(slot).run();"
        )
    ));
    assert!(d.is_empty(), "{d:#?}");
    // A routing slot's name is the slot, not the parameter.
    let d = slot_diags_in(&tree(
        "    const slot: Slot = Slot::routing([0.0, -0.75, 0.0]);\n",
        "        slot = 2;\n        let _ = Snap::to(slot).run();",
    ));
    assert!(d.is_empty(), "{d:#?}");
    // Without any of them the use is reported.
    let d = slot_diags_in(&tree(
        "",
        "        slot = 2;\n        let _ = Snap::to(slot).run();",
    ));
    assert_eq!(d.len(), 1, "{d:#?}");
}

#[test]
fn an_empty_if_reading_an_attribute_is_not_needless() {
    let src = object(
        "    #[bhav(id = 4300)]\n    fn work(&mut self, my: &mut Sim) {\n        if my.attr[255] > 0 {}\n        self.m = 1;\n    }",
    );
    assert!(of_rule(&lint(&src), NEEDLESS_IF).is_empty());
}
