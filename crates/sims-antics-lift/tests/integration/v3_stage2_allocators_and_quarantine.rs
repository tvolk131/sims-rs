//! Integration tests for `.antics` v3.0 Stage 2: the `packed` live-range local allocator,
//! verifier-checked `#[slot(N)]` pin drops in behavioral lifts, and `unsafe { }` quarantine
//! blocks with the `raw_register` / `unused_unsafe` / `quarantine_raw_registers` lints.
//!
//! Every object, identifier and GUID (`0x7E38_xxxx`) here is synthetic.

use crate::common::assert_contains_all;
use crate::equiv_helpers::behavioral;
use crate::v2_helpers::lacks;
use crate::v2_helpers::{compile_bytes, compile_err, compile_iff, compile_object, lift_source, of};
use sims_antics::v2::fmt::is_v2_formatted;
use sims_antics_lint::{
    DIRECT_TEMP_ACCESS, QUARANTINE_RAW_REGISTERS, RAW_REGISTER, UNUSED_UNSAFE, apply_fix_plan,
    lint_v2_quarantine,
};
use sims_antics_verify::verify::{EquivResult, LiveContext, check_bhav_live_equivalent};
use sims_formats::iff::Iff;

/// An object holding `items`.
fn object(items: &str) -> String {
    format!(
        "struct SynthKettle {{\n    heat: i16,\n}}\n\nimpl Default for SynthKettle {{\n    fn default() -> Self {{\n        Self {{\n            heat: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthKettle {{\n    const NAME: &str = \"Synth Kettle\";\n    const GUID: u32 = 0x7E38_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthKettle {{\n{items}}}\n"
    )
}

/// `act` (tree 4300, `-> bool`) with the `#[bhav]` fields `fields`, holding `body`.
fn act_with(fields: &str, body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300{fields})]\n    fn act(&mut self) -> bool {{\n{body}    }}\n"
    ))
}

/// `act` holding `body`.
fn act(body: &str) -> String {
    act_with("", body)
}

/// Three locals live one after another, then a fourth across them all.
const SEQUENTIAL: &str = "        let a: i16 = self.heat + 1;\n        self.heat = a * 2;\n        let b: i16 = self.heat + 3;\n        self.heat = b;\n        let c: i16 = self.heat - 4;\n        self.heat = c;\n        true\n";

/// Tree 4300 of `src`.
fn tree(src: &str) -> sims_antics::ir::BhavChunk {
    compile_object(src).behaviors[&4300].clone()
}

#[track_caller]
fn assert_behaviorally_equivalent(a: &sims_antics::ir::BhavChunk, b: &sims_antics::ir::BhavChunk) {
    let ctx = LiveContext::default();
    for (x, y) in [(a, b), (b, a)] {
        let r = check_bhav_live_equivalent(x, &ctx, y, &ctx, &behavioral());
        assert!(matches!(r, EquivResult::Equivalent { .. }), "{r:?}");
    }
}

// --- `packed`: live-range local allocation -------------------------------------------------------

#[test]
fn packed_shares_one_word_between_locals_that_never_meet() {
    let plain = tree(&act(SEQUENTIAL));
    let packed = tree(&act_with(", packed", SEQUENTIAL));
    assert_eq!(plain.locals, 3);
    assert_eq!(packed.locals, 1);
    assert_eq!(plain.instructions.len(), packed.instructions.len());
    assert_behaviorally_equivalent(&plain, &packed);
}

#[test]
fn packed_keeps_apart_locals_live_at_once() {
    let body = "        let a: i16 = self.heat + 1;\n        let b: i16 = self.heat + 2;\n        self.heat = a + b;\n        let c: i16 = self.heat - 4;\n        self.heat = c * a;\n        true\n";
    let plain = tree(&act(body));
    let packed = tree(&act_with(", packed", body));
    assert_eq!(plain.locals, 3);
    // `b` dies before `c` is written; `a` lives across both.
    assert_eq!(packed.locals, 2);
    assert_behaviorally_equivalent(&plain, &packed);
}

#[test]
fn packed_keeps_pinned_and_dirty_slots() {
    // `#[slot(N)]` words and a local read before it is written keep their numbers.
    let body = "        #[slot(0)] let mut p: i16 = 1;\n        self.heat = p;\n        let a: i16 = self.heat + 1;\n        self.heat = a;\n        let b: i16 = self.heat + 2;\n        self.heat = b;\n        p += 1;\n        self.heat = p;\n        true\n";
    let plain = tree(&act(body));
    let packed = tree(&act_with(", packed", body));
    assert_eq!(plain.locals, 3);
    assert_eq!(packed.locals, 2);
    assert_behaviorally_equivalent(&plain, &packed);
}

#[test]
fn packed_fills_the_words_below_a_pin() {
    // A pin at word 2 leaves words 0 and 1 free; the locals that never meet share word 0.
    let body = "        #[slot(2)] let mut p: i16 = 1;\n        self.heat = p;\n        let a: i16 = self.heat + 1;\n        self.heat = a;\n        let b: i16 = self.heat + 2;\n        self.heat = b;\n        p += 1;\n        self.heat = p;\n        true\n";
    let plain = tree(&act(body));
    let packed = tree(&act_with(", packed", body));
    assert_eq!(packed.locals, 3);
    let words = |t: &sims_antics::ir::BhavChunk| {
        t.instructions
            .iter()
            .flat_map(|i| {
                [
                    (i.operands[6], i.operands[0]),
                    (i.operands[7], i.operands[2]),
                ]
            })
            .filter(|&(scope, _)| scope == 25)
            .map(|(_, word)| word)
            .collect::<std::collections::BTreeSet<u8>>()
    };
    assert_eq!(words(&packed), [0, 2].into());
    assert_behaviorally_equivalent(&plain, &packed);
}

#[test]
fn packed_keeps_a_random_number_destination_live_across_the_draw() {
    // The engine may store a Random Number draw in the range's cell and leave its destination
    // as it was, so the draw's local holds its value from before the draw (the frame's 0)
    // until it is read: it must not share `a`'s word, which `a` holds meanwhile.
    let body = "        let a: i16 = self.heat + 1;\n        self.heat = a;\n        let b: i16 = random(10);\n        self.heat = b;\n        true\n";
    let plain = tree(&act(body));
    let packed = tree(&act_with(", packed", body));
    assert_eq!(plain.locals, 2);
    assert_eq!(format!("{packed:?}"), format!("{plain:?}"));
}

#[test]
fn packed_checks_a_declared_frame_against_the_packed_locals() {
    // Three locals unpacked, one packed: `locals = 1` holds them, `locals = 0` does not.
    let packed = tree(&act_with(", packed, locals = 1", SEQUENTIAL));
    assert_eq!(packed.locals, 1);
    assert_eq!(
        format!("{packed:?}"),
        format!("{:?}", tree(&act_with(", packed", SEQUENTIAL)))
    );
    let wide = tree(&act_with(", packed, locals = 4", SEQUENTIAL));
    assert_eq!(wide.locals, 4);
    let err = compile_err(&act_with(", packed, locals = 0", SEQUENTIAL));
    assert!(err.contains("requires at least 1 packed"), "{err}");
    // Unpacked, the declared frame is checked against the numbered locals, as before.
    let err = compile_err(&act_with(", locals = 1", SEQUENTIAL));
    assert!(err.contains("requires at least 3"), "{err}");
}

#[test]
fn packed_keeps_a_random_number_destination_on_its_word() {
    // `a` and `c` never meet and share word 0, which frees word 1. The draw's local `b` is
    // live across both (the draw may leave it as it was), so it may not take word 1 either:
    // it keeps word 2, since before the draw that word may hold another tree's residue.
    let body = "        let a: i16 = self.heat + 1;\n        self.heat = a;\n        let c: i16 = self.heat + 2;\n        self.heat = c;\n        let b: i16 = random(10);\n        self.heat = b;\n        true\n";
    let plain = tree(&act(body));
    let packed = tree(&act_with(", packed", body));
    assert_eq!(plain.locals, 3);
    assert_eq!(packed.locals, 3);
    let draw = |t: &sims_antics::ir::BhavChunk| {
        t.instructions
            .iter()
            .find(|i| i.opcode == 8)
            .map(|i| i.operands)
            .expect("a Random Number node")
    };
    assert_eq!(draw(&packed), draw(&plain));
    assert_behaviorally_equivalent(&plain, &packed);
}

#[test]
fn packed_sizes_the_frame_when_nothing_moves() {
    // `b` is declared and never named: the packed frame is `a`'s one word, so a declared
    // `locals = 1` holds it although nothing moves.
    let body = "        let a: i16 = self.heat + 1;\n        let b: i16;\n        self.heat = a;\n        true\n";
    let plain = tree(&act(body));
    let packed = tree(&act_with(", packed, locals = 1", body));
    assert_eq!(packed.locals, 1);
    assert_eq!(
        format!("{:?}", packed.instructions),
        format!("{:?}", plain.instructions)
    );
}

#[test]
fn packed_refuses_node_rewrites() {
    let err = compile_err(&act_with(", packed, share_tails", SEQUENTIAL));
    assert!(err.contains("pack its locals or keep its nodes"), "{err}");
}

#[test]
fn packed_is_a_flag() {
    let err = compile_err(&act_with(", packed = 1", SEQUENTIAL));
    assert!(err.contains("'packed' takes no value"), "{err}");
}

// --- behavioral lifts: verifier-checked pin drops ------------------------------------------------

/// Locals in words 0 and 2 of a three-word frame: a strict lift keeps the gap with a pinned
/// bare declaration of word 1.
const GAPPED: &str = "        #[slot(0)] let a: i16 = self.heat + 1;\n        self.heat = a;\n        #[slot(2)] let b: i16 = self.heat + 2;\n        self.heat = b;\n        true\n";

#[test]
fn behavioral_lifts_drop_layout_only_declarations() {
    let iff = compile_iff(&act_with(", locals = 3", GAPPED));
    let strict = lift_source_from(&iff, false);
    let report = crate::v2_helpers::lift_report(&iff, true);
    let behavioral = report.source;
    assert!(strict.contains("#[slot(1)] let slot_1: i16;"), "{strict}");
    // The bare word-1 declaration goes. Since v3.1 Wave 2B a tree proven `Identical` may
    // come out `Equivalent` in behavioral mode (it compares no frame storage), so the word-2
    // pin goes too, and the frame shrinks; every tree stays proven.
    lacks(&behavioral, &["slot_1", "#[slot("]);
    assert!(
        report.trees.iter().all(|t| matches!(
            t.check,
            sims_antics_lift::TreeCheck::Identical | sims_antics_lift::TreeCheck::Equivalent
        )),
        "{:?}\n{behavioral}",
        report.trees
    );
    assert!(is_v2_formatted(&behavioral).expect("fmt"), "{behavioral}");
    compile_bytes(&behavioral);
}

fn lift_source_from(iff: &Iff, behavioral: bool) -> String {
    crate::v2_helpers::lift_report(iff, behavioral).source
}

// --- `unsafe { }` quarantine ---------------------------------------------------------------------

#[test]
fn unsafe_blocks_build_what_their_statements_build() {
    let bare = act("        temp[0] = 3;\n        self.heat = temp[0];\n        true\n");
    let quarantined = act(
        "        unsafe {\n            temp[0] = 3;\n            self.heat = temp[0];\n        }\n        true\n",
    );
    assert_eq!(compile_bytes(&bare), compile_bytes(&quarantined));
    assert!(is_v2_formatted(&quarantined).expect("fmt"));
}

#[test]
fn break_and_continue_pass_through_unsafe_blocks() {
    let src = act(
        "        loop {\n            unsafe {\n                temp[0] += 1;\n                if temp[0] > 3 {\n                    break;\n                }\n            }\n        }\n        true\n",
    );
    compile_bytes(&src);
}

#[test]
fn raw_registers_outside_unsafe_are_reported_inside_are_not() {
    let outside = act("        local[0] = 1;\n        self.heat = local[0];\n        true\n");
    assert!(!of(&outside, RAW_REGISTER).is_empty());
    let inside = act(
        "        unsafe {\n            local[0] = 1;\n            self.heat = local[0];\n        }\n        true\n",
    );
    assert!(of(&inside, RAW_REGISTER).is_empty());
    assert!(of(&inside, DIRECT_TEMP_ACCESS).is_empty());
    assert!(of(&inside, UNUSED_UNSAFE).is_empty());
}

#[test]
fn an_unsafe_block_naming_no_register_is_unused_and_unwraps() {
    let src = act("        unsafe {\n            self.heat = 1;\n        }\n        true\n");
    let found = of(&src, UNUSED_UNSAFE);
    assert_eq!(found.len(), 1, "{found:#?}");
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    let out = apply_fix_plan(&src, &fixes).expect("apply").source;
    assert_eq!(out, act("        self.heat = 1;\n        true\n"));
    assert_eq!(compile_bytes(&out), compile_bytes(&src));
}

#[test]
fn a_nested_unsafe_block_is_unused() {
    let src = act(
        "        unsafe {\n            temp[0] = 1;\n            unsafe {\n                self.heat = temp[0];\n            }\n        }\n        true\n",
    );
    assert_eq!(of(&src, UNUSED_UNSAFE).len(), 1);
}

#[test]
fn quarantine_wraps_runs_of_raw_register_statements() {
    let src = act(
        "        temp[0] = 3;\n        self.heat = temp[0];\n        self.heat += 1;\n        local[1] = 2;\n        true\n",
    );
    let found: Vec<_> = lint_v2_quarantine(&src, "synth.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == QUARANTINE_RAW_REGISTERS)
        .collect();
    assert_eq!(found.len(), 1, "{found:#?}");
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    let out = apply_fix_plan(&src, &fixes).expect("apply").source;
    assert_eq!(
        out,
        act(
            "        unsafe {\n            temp[0] = 3;\n            self.heat = temp[0];\n        }\n        self.heat += 1;\n        unsafe {\n            local[1] = 2;\n        }\n        true\n"
        )
    );
    assert_eq!(compile_bytes(&out), compile_bytes(&src));
    assert!(of(&out, RAW_REGISTER).is_empty() && of(&out, DIRECT_TEMP_ACCESS).is_empty());
}

#[test]
fn quarantine_wraps_a_value_block_statement_through_its_semicolon() {
    // A `}` inside an assignment's value does not end the statement.
    let src = act("        self.heat = if temp[0] == 0 { 1 } else { 2 } + 3;\n        true\n");
    let found: Vec<_> = lint_v2_quarantine(&src, "synth.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == QUARANTINE_RAW_REGISTERS)
        .collect();
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    let out = apply_fix_plan(&src, &fixes).expect("apply").source;
    assert_eq!(
        out,
        act(
            "        unsafe {\n            self.heat = if temp[0] == 0 { 1 } else { 2 } + 3;\n        }\n        true\n"
        )
    );
    assert_eq!(compile_bytes(&out), compile_bytes(&src));
}

#[test]
fn quarantine_wraps_a_labelled_loop_with_its_label() {
    let src = act(
        "        'scan: while temp[0] > 0 {\n            temp[0] -= 1;\n            break 'scan;\n        }\n        true\n",
    );
    let found: Vec<_> = lint_v2_quarantine(&src, "synth.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == QUARANTINE_RAW_REGISTERS)
        .collect();
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    let out = apply_fix_plan(&src, &fixes).expect("apply").source;
    assert_contains_all(&out, &["unsafe {\n            'scan: while temp[0] > 0 {"]);
    assert_eq!(compile_bytes(&out), compile_bytes(&src));
}

#[test]
fn quarantine_takes_a_lint_directive_into_the_block_with_its_statement() {
    // The directive covers the next statement: it moves inside with the `if` it allows.
    let src = act(
        "        self.heat = 2;\n        // antics-lint: allow(negated_comparison): kept as it is\n        if !(temp[0] > temp[1]) {\n            self.heat = 1;\n        }\n        true\n",
    );
    let found: Vec<_> = lint_v2_quarantine(&src, "synth.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == QUARANTINE_RAW_REGISTERS)
        .collect();
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    let out = apply_fix_plan(&src, &fixes).expect("apply").source;
    assert!(
        out.contains("        unsafe {\n            // antics-lint: allow(negated_comparison): kept as it is\n            if !(temp[0] > temp[1]) {"),
        "{out}"
    );
    assert!(
        out.contains("        self.heat = 2;\n        unsafe {"),
        "{out}"
    );
    assert_eq!(compile_bytes(&out), compile_bytes(&src));
    assert!(of(&out, "negated_comparison").is_empty(), "{out}");
}

#[test]
fn lifted_behavioral_sources_quarantine_their_registers() {
    // A register the tree reads as it came in has no store to name: it is quarantined.
    let src = act(
        "        if temp[0] > self.heat {\n            self.heat = 1;\n        }\n        true\n",
    );
    let lifted = lift_source(&src, true);
    assert!(lifted.contains("unsafe {"), "{lifted}");
    assert!(of(&lifted, DIRECT_TEMP_ACCESS).is_empty(), "{lifted}");
    assert!(of(&lifted, RAW_REGISTER).is_empty(), "{lifted}");
    // The test reads as the source writes it: the early `return` the behavioral lift
    // writes before the short tail folds back into the `if` (Wave 6F-2). The build is
    // proven equivalent (`lift_source`); the strict lift builds the same bytes.
    assert!(
        lifted.contains("if temp[0] > self.attr_0 {\n                self.attr_0 = 1;"),
        "{lifted}"
    );
    let strict = lift_source(&src, false);
    assert!(strict.contains("unsafe {"), "{strict}");
    assert_eq!(compile_bytes(&strict), compile_bytes(&src));
    // One it stores before the read is named instead (v3.1 Wave 4B): nothing is left to quarantine.
    let src = act(
        "        temp[0] = 3;\n        if temp[0] > self.heat {\n            self.heat = 1;\n        }\n        true\n",
    );
    let lifted = lift_source(&src, true);
    assert!(
        lifted.contains(
            "#[temp(0)]\n        let value = 3;\n        if value > self.attr_0 {\n            self.attr_0 = 1;"
        ),
        "{lifted}"
    );
    assert!(!lifted.contains("unsafe"), "{lifted}");
    assert!(of(&lifted, DIRECT_TEMP_ACCESS).is_empty(), "{lifted}");
    assert!(of(&lifted, RAW_REGISTER).is_empty(), "{lifted}");
    let strict = lift_source(&src, false);
    assert_eq!(compile_bytes(&strict), compile_bytes(&src));
}

#[test]
fn a_let_reading_a_register_stays_outside_unsafe() {
    // An `unsafe { }` block would end the `let`'s scope, so the lift leaves the binding out.
    // The store reads the register as it came in, so it is not named (v3.1 Wave 4B).
    let src =
        act("        temp[0] += 3;\n        self.heat = temp[0] + self.heat;\n        true\n");
    let lifted = lift_source(&src, true);
    assert_contains_all(&lifted, &["unsafe {\n            temp[0] += 3;\n        }"]);
    assert!(!lifted.contains("#[temp("), "{lifted}");
    assert_eq!(compile_bytes(&lifted), compile_bytes(&src));
    // Named, the stored register is read by the `let` with no block at all.
    let src = act("        temp[0] = 3;\n        self.heat = temp[0] + self.heat;\n        true\n");
    let lifted = lift_source(&src, true);
    assert!(
        lifted.contains(
            "#[temp(0)]\n        let value = 3;\n        self.attr_0 = value + self.attr_0;"
        ),
        "{lifted}"
    );
    assert!(!lifted.contains("unsafe"), "{lifted}");
    assert_eq!(compile_bytes(&lifted), compile_bytes(&src));
}

// --- exact raw-opcode capability check -----------------------------------------------------------

/// `act` declaring `lot: &Lot` (so the world, neighborhood and advertisement are checked too),
/// holding a raw block of `air`.
fn act_with_lot(air: &str) -> String {
    act(&format!(
        "        raw {{\n            {air}\n        }}\n        true\n"
    ))
    .replace("(&mut self)", "(&mut self, lot: &Lot)")
}

#[test]
fn a_raw_primitive_writing_a_global_needs_the_world() {
    // Random Number (op 8) into `global[3]` (scope 6), range literal 10.
    let err = compile_err(&act_with_lot("op 8(3, 0, 6, 0, 10, 0, 7, 0);"));
    assert!(err.contains("world: &mut World"), "{err}");
    // The same node into `temp[3]` (scope 8) reaches no context.
    compile_bytes(&act_with_lot("op 8(3, 0, 8, 0, 10, 0, 7, 0);"));
    // Spelled by name, the same global write needs the same context.
    let named = compile_err(&act_with_lot("random(global[3], 10);"));
    assert!(named.contains("world: &mut World"), "{named}");
}

#[test]
fn a_raw_primitive_the_operand_table_does_not_model_reaches_every_context() {
    let err = compile_err(&act_with_lot("op 255(0, 0, 0, 0, 0, 0, 0, 0);"));
    assert!(
        err.contains("World") || err.contains("Neighborhood"),
        "{err}"
    );
}

#[test]
fn a_raw_budget_primitive_needs_what_the_typed_call_needs() {
    // Alter Budget writes the household's funds, engine globals the source never names: in
    // both spellings that is the Sim's effect (`&mut Sim`), not the world's.
    let budget = |sim: &str, body: &str| {
        object(&format!(
            "    #[bhav(id = 4300)]\n    fn act(&mut self, sim: {sim}, lot: &Lot) -> bool {{\n{body}        true\n    }}\n"
        ))
    };
    let typed = "        sim.debit_funds(5);\n";
    let raw = "        raw {\n            alter_budget(5, category: 0);\n        }\n";
    let opcode = "        raw {\n            op 25(5, 0, 0, 0, 0, 0, 0, 0);\n        }\n";
    for body in [typed, raw, opcode] {
        compile_bytes(&budget("&mut Sim", body));
        let err = compile_err(&budget("&Sim", body));
        assert!(err.contains("&mut Sim"), "{err}");
    }
}

#[test]
fn a_raw_call_by_label_needs_what_its_callee_declares() {
    let src = |call: &str| {
        object(&format!(
            "    #[bhav(id = 4301, label = \"Synth Writer\")]\n    fn writer(&mut self, world: &mut World) {{\n        world.hour = 1;\n        return;\n    }}\n\n    #[bhav(id = 4300)]\n    fn act(&mut self, lot: &Lot) -> bool {{\n        raw {{\n            {call}\n        }}\n        true\n    }}\n"
        ))
    };
    for call in [
        "call 4301();",
        "call \"Synth Writer\"();",
        "subroutine(\"Synth Writer\");",
    ] {
        let err = compile_err(&src(call));
        assert!(err.contains("world: &mut World"), "{call}: {err}");
    }
}

#[test]
fn a_raw_call_of_a_hook_or_generated_tree_needs_what_it_reaches() {
    // `init` declares `world: &mut World`; `Main` is generated (no `run` hook), so this check
    // cannot follow it and it may reach every context.
    let src = |call: &str| {
        object(&format!(
            "    #[bhav(id = 4300)]\n    fn act(&mut self, lot: &mut Lot) -> bool {{\n        raw {{\n            {call}\n        }}\n        true\n    }}\n"
        ))
        .replacen(
            "    const PRICE: u16 = 10;\n}",
            "    const PRICE: u16 = 10;\n\n    fn init(&mut self, world: &mut World) {\n        world.hour = 1;\n    }\n}",
            1,
        )
    };
    for call in [
        "call \"Init\"();",
        "call 4096();",
        "call \"Main\"();",
        "call 4097();",
    ] {
        let err = compile_err(&src(call));
        assert!(err.contains("world: &mut World"), "{call}: {err}");
    }
    // A library tree runs on the runner, as before.
    compile_bytes(&src("call 256();"));
}

#[test]
fn a_raw_primitive_spelled_by_a_name_reaches_every_context() {
    // A raw block's `const` resolves in the `.air` compiler; the check does not follow it.
    for code in [
        "const R = 8;\n            op R(3, 0, 6, 0, 10, 0, 7, 0);",
        "const G = 6;\n            op 8(3, 0, G, 0, 10, 0, 7, 0);",
    ] {
        let err = compile_err(&act_with_lot(code).replace("lot: &Lot", "lot: &mut Lot"));
        assert!(err.contains("world: &mut World"), "{code}: {err}");
    }
}

#[test]
fn an_unsafe_block_keeps_a_cursor_loop_on_the_stack_object() {
    // `for o in lot.objects()` runs on `stack_obj` itself only when its body is on the
    // cursor whitelist; an `unsafe { }` block there must not knock it off.
    let count = |init: &str, step: &str| {
        object(&format!(
            "    #[bhav(id = 4300)]\n    fn count(&self, lot: &Lot) -> bool {{\n{init}        for o in lot.objects() {{\n            if o.clean_score > 3 {{\n{step}            }}\n        }}\n        true\n    }}\n"
        ))
    };
    let bare = count("        temp[0] = 0;\n", "                temp[0] += 1;\n");
    let quarantined = count(
        "        unsafe {\n            temp[0] = 0;\n        }\n",
        "                unsafe {\n                    temp[0] += 1;\n                }\n",
    );
    assert_eq!(compile_bytes(&quarantined), compile_bytes(&bare));
    let lifted = lift_source(&bare, true);
    assert!(of(&lifted, DIRECT_TEMP_ACCESS).is_empty(), "{lifted}");
    assert_eq!(lifted.matches("unsafe {").count(), 2, "{lifted}");
}

#[test]
fn quarantine_wraps_an_else_if_chain_whole() {
    // `else unsafe { if .. }` does not parse: a test in the chain quarantines the whole `if`.
    let src = act(
        "        if self.heat > 1 {\n            self.heat = 2;\n        } else if temp[0] == 3 {\n            self.heat = 4;\n        }\n        true\n",
    );
    let found: Vec<_> = lint_v2_quarantine(&src, "synth.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| d.rule == QUARANTINE_RAW_REGISTERS)
        .collect();
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    let out = apply_fix_plan(&src, &fixes).expect("apply").source;
    assert_contains_all(&out, &["unsafe {\n            if self.heat > 1 {"]);
    assert!(of(&out, DIRECT_TEMP_ACCESS).is_empty(), "{out}");
    assert_eq!(compile_bytes(&out), compile_bytes(&src));
    // A strict lift turns the chain's last test into a guard inside a plain `else`, which
    // quarantines only that guard.
    let lifted = lift_source(&src, false);
    assert!(of(&lifted, DIRECT_TEMP_ACCESS).is_empty(), "{lifted}");
    assert!(
        lifted.contains("} else {\n            unsafe {"),
        "{lifted}"
    );
    // A behavioral lift merges the guard into `else if` before the flips (Wave 6C-2), so the
    // chain is quarantined whole.
    let lifted = lift_source(&src, true);
    assert!(of(&lifted, DIRECT_TEMP_ACCESS).is_empty(), "{lifted}");
    assert!(
        lifted.contains(
            "        unsafe {\n            if self.attr_0 > 1 {\n                self.attr_0 = 2;\n            } else if temp[0] == 3 {\n"
        ),
        "{lifted}"
    );
}

#[test]
fn quarantine_leaves_a_tail_if_and_wraps_inside_it() {
    // The `if` ending the body holds its value; its branches' statements are wrapped instead.
    let src = act(
        "        if temp[0] == 0 {\n            temp[1] = 2;\n            false\n        } else {\n            self.heat = temp[0];\n            true\n        }\n",
    );
    let lifted = lift_source(&src, true);
    assert!(
        lifted.contains("unsafe {\n                temp[1] = 2;\n            }"),
        "{lifted}"
    );
    assert!(
        lifted.contains("unsafe {\n                self.attr_0 = temp[0];\n            }"),
        "{lifted}"
    );
    assert_eq!(compile_bytes(&lifted), compile_bytes(&src));
}
