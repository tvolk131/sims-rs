//! Tests for `.antics` v2 readability bundle #1:
//! 1. Consecutive diverging guard-chain collapse (`if c1 { X } if c2 { X }` -> `if c1 || c2 { X }`)
//!    and nested single-statement `if` collapse (`if a { if b { X } }` -> `if a && b { X }`), in
//!    lowering, lifter polish, and lint (`collapsible_guard_chain`, `collapsible_if`).
//! 2. Formally-verified behavioral `!(a op b)` -> flipped comparison (`!=`, `>=`, `<=`, `>`, `<`,
//!    `==`) with `observe_last_result: true` unchanged, including compound conditions, settled-gap
//!    trees whose BHAV code is proven `Equivalent`, and per-tree bisection.
//! 3. Verified `sims-vm` `person[N]` engine words (`route_side` + `std::flags::RouteSide`,
//!    `route_result`, `no_room`, `footprint_extension`, `carried`, head-look words, outfit/hand
//!    words, `autonomy_level`, `skin_tone`, `home_house`) across lowering, lint, and lifter.
//!
//! Every tree, object name, GUID, and string here is synthetic.

use sims_antics::compile_v2_source;
use sims_antics::v2::PackResolverConfig;
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, decompile_iff_to_v2_report,
};
use sims_antics_lint::{
    COLLAPSIBLE_GUARD_CHAIN, COLLAPSIBLE_IF, LintDiagnostic, UNTYPED_ENGINE_CONSTANT,
    UNTYPED_ENGINE_FIELD, lint_v2_source,
};
use sims_formats::iff::Iff;

fn compile_iff(source: &str) -> Vec<u8> {
    compile_v2_source("synthetic.antics", source, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("compile failed: {e}\n{source}"))
        .iff_bytes
}

fn lift_iff(iff_bytes: &[u8], behavioral: bool) -> DecompileV2Report {
    let iff = Iff::parse(iff_bytes.to_vec()).expect("parse IFF");
    let opts = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    decompile_iff_to_v2_report(&iff, &opts).expect("decompile")
}

fn lint(source: &str) -> Vec<LintDiagnostic> {
    lint_v2_source(source, "synthetic.antics")
        .unwrap_or_else(|e| panic!("lint failed: {e}\n{source}"))
}

fn rule_count(diags: &[LintDiagnostic], rule: &str) -> usize {
    diags.iter().filter(|d| d.rule == rule).count()
}

mod guard_and_nested_if_collapse {
    use super::*;

    #[test]
    fn or_break_continue_and_labelled_break_compile_to_exact_same_bytes_as_separate_guards() {
        let separate = r#"#[derive(Default)]
struct V210SeparateLoopGuards {}

impl Object for V210SeparateLoopGuards {
    const NAME: &str = "V2.10 Separate Loop Guards";
    const GUID: u32 = 0x7E00_0301;
}

impl V210SeparateLoopGuards {
    #[bhav(id = 4300, label = "LoopBreak", locals = 0)]
    fn loop_break(&mut self) -> bool {
        loop {
            if temp[0] == 1 {
                break;
            }
            if temp[1] == 2 {
                break;
            }
            if temp[2] == 3 {
                continue;
            }
            if temp[3] == 4 {
                continue;
            }
            temp[4] = 1;
            sleep(1);
        }
        return true;
    }

    #[bhav(id = 4301, label = "LabelBreak", locals = 0)]
    fn label_break(&mut self) -> bool {
        'outer: loop {
            loop {
                if temp[0] == 1 {
                    break 'outer;
                }
                if temp[1] == 2 {
                    break 'outer;
                }
                sleep(1);
            }
        }
        return true;
    }
}
"#;
        let combined = r#"#[derive(Default)]
struct V210SeparateLoopGuards {}

impl Object for V210SeparateLoopGuards {
    const NAME: &str = "V2.10 Separate Loop Guards";
    const GUID: u32 = 0x7E00_0301;
}

impl V210SeparateLoopGuards {
    #[bhav(id = 4300, label = "LoopBreak", locals = 0)]
    fn loop_break(&mut self) -> bool {
        loop {
            if temp[0] == 1 || temp[1] == 2 {
                break;
            }
            if temp[2] == 3 || temp[3] == 4 {
                continue;
            }
            temp[4] = 1;
            sleep(1);
        }
        return true;
    }

    #[bhav(id = 4301, label = "LabelBreak", locals = 0)]
    fn label_break(&mut self) -> bool {
        'outer: loop {
            loop {
                if temp[0] == 1 || temp[1] == 2 {
                    break 'outer;
                }
                sleep(1);
            }
        }
        return true;
    }
}
"#;
        assert_eq!(
            compile_iff(separate),
            compile_iff(combined),
            "combined `||` break/continue/break 'lbl guards must compile to exact same bytes"
        );
    }

    #[test]
    fn lifter_collapses_diverging_guard_chains_and_nested_ifs_byte_identically() {
        let src = r#"#[derive(Default)]
struct V210LiftCollapse {}

impl Object for V210LiftCollapse {
    const NAME: &str = "V2.10 Lift Collapse";
    const GUID: u32 = 0x7E00_0302;
}

impl V210LiftCollapse {
    #[bhav(id = 4300, label = "GuardChain", locals = 0)]
    fn guard_chain(&mut self) -> bool {
        if temp[0] == 1 {
            return false;
        }
        if temp[1] == 2 {
            return false;
        }
        if temp[2] == 3 {
            return false;
        }
        if temp[3] == 4 {
            if temp[4] == 5 {
                if temp[5] == 6 {
                    temp[6] = 9;
                }
            }
        }
        temp[7] = 1;
        return true;
    }

    #[bhav(id = 4301, label = "LoopGuards", locals = 0)]
    fn loop_guards(&mut self) -> bool {
        loop {
            temp[2] = 1;
            if temp[0] == 1 {
                break;
            }
            if temp[1] == 2 {
                break;
            }
            sleep(1);
        }
        return true;
    }
}
"#;
        let iff = compile_iff(src);
        for behavioral in [false, true] {
            let report = lift_iff(&iff, behavioral);
            assert!(
                report
                    .source
                    .contains("if temp[0] == 1 || temp[1] == 2 || temp[2] == 3 {"),
                "expected collapsed return guard chain (behavioral={behavioral}):\n{}",
                report.source
            );
            assert!(
                report
                    .source
                    .contains("if temp[3] == 4 && temp[4] == 5 && temp[5] == 6 {"),
                "expected collapsed nested if chain (behavioral={behavioral}):\n{}",
                report.source
            );
            assert!(
                report.source.contains("if temp[0] == 1 || temp[1] == 2 {"),
                "expected collapsed loop break guard chain (behavioral={behavioral}):\n{}",
                report.source
            );
            if !behavioral {
                assert!(
                    report
                        .trees
                        .iter()
                        .all(|t| matches!(t.check, TreeCheck::Identical)),
                    "strict mode must remain byte-identical: {:?}",
                    report.trees
                );
            }
            let diags = lint(&report.source);
            assert_eq!(
                rule_count(&diags, COLLAPSIBLE_GUARD_CHAIN),
                0,
                "lifted output must not trigger collapsible_guard_chain:\n{diags:#?}"
            );
            assert_eq!(
                rule_count(&diags, COLLAPSIBLE_IF),
                0,
                "lifted output must not trigger collapsible_if:\n{diags:#?}"
            );
        }
    }

    #[test]
    fn lint_flags_collapsible_guard_chain_and_respects_boundaries() {
        let positive = r#"#[derive(Default)]
struct V210LintGuardsPositive {}

impl Object for V210LintGuardsPositive {
    const NAME: &str = "V2.10 Lint Guards Positive";
    const GUID: u32 = 0x7E00_0303;
}

impl V210LintGuardsPositive {
    #[bhav(id = 4300)]
    fn f(&mut self) -> bool {
        if temp[0] == 1 {
            return false;
        }
        if temp[1] == 2 {
            return false;
        }
        if temp[2] == 3 {
            return false;
        }
        loop {
            if temp[3] == 1 {
                break;
            }
            if temp[4] == 2 {
                break;
            }
            sleep(1);
        }
        return true;
    }
}
"#;
        let diags = lint(positive);
        assert_eq!(
            rule_count(&diags, COLLAPSIBLE_GUARD_CHAIN),
            2,
            "expected 1 finding for the 3-guard return chain and 1 for the 2-guard break chain: {diags:#?}"
        );

        let negative = r#"#[derive(Default)]
struct V210LintGuardsNegative {}

impl Object for V210LintGuardsNegative {
    const NAME: &str = "V2.10 Lint Guards Negative";
    const GUID: u32 = 0x7E00_0304;
}

impl V210LintGuardsNegative {
    #[bhav(id = 4300)]
    fn f(&mut self) -> bool {
        // Separated by comment: must not fire.
        if temp[0] == 1 {
            return false;
        }
        // Keep these checks separate.
        if temp[1] == 2 {
            return false;
        }
        // Different diverging bodies: must not fire.
        if temp[2] == 1 {
            return true;
        }
        if temp[3] == 2 {
            return false;
        }
        // Has else: must not fire.
        if temp[4] == 1 {
            return false;
        } else {
            temp[5] = 1;
        }
        if temp[4] == 2 {
            return false;
        }
        // Mixed && inside ||: must not fire (would need a __cond local).
        if temp[5] == 1 && temp[6] == 2 {
            return false;
        }
        if temp[7] == 3 {
            return false;
        }
        return true;
    }
}
"#;
        let diags = lint(negative);
        assert_eq!(
            rule_count(&diags, COLLAPSIBLE_GUARD_CHAIN),
            0,
            "expected 0 collapsible_guard_chain findings on negative fixtures: {diags:#?}"
        );
    }

    #[test]
    fn lint_flags_collapsible_if_once_per_nest_and_respects_boundaries() {
        let positive = r#"#[derive(Default)]
struct V210LintNestedPositive {}

impl Object for V210LintNestedPositive {
    const NAME: &str = "V2.10 Lint Nested Positive";
    const GUID: u32 = 0x7E00_0305;
}

impl V210LintNestedPositive {
    #[bhav(id = 4300)]
    fn f(&mut self) -> bool {
        if temp[0] == 1 {
            if temp[1] == 2 {
                if temp[2] == 3 {
                    if temp[3] == 4 {
                        // Inner body comment must stay intact and not suppress collapsible_if.
                        temp[4] = 5;
                    }
                }
            }
        }
        return true;
    }
}
"#;
        let diags = lint(positive);
        assert_eq!(
            rule_count(&diags, COLLAPSIBLE_IF),
            1,
            "4-deep nested if should emit exactly 1 collapsible_if diagnostic: {diags:#?}"
        );

        let negative = r#"#[derive(Default)]
struct V210LintNestedNegative {}

impl Object for V210LintNestedNegative {
    const NAME: &str = "V2.10 Lint Nested Negative";
    const GUID: u32 = 0x7E00_0306;
}

impl V210LintNestedNegative {
    #[bhav(id = 4300)]
    fn f(&mut self) -> bool {
        // Intervening comment: must not fire.
        if temp[0] == 1 {
            // Explain inner check.
            if temp[1] == 2 {
                temp[2] = 1;
            }
        }
        // Inner has else: must not fire.
        if temp[0] == 2 {
            if temp[1] == 3 {
                temp[2] = 2;
            } else {
                temp[2] = 3;
            }
        }
        // Outer has else: must not fire.
        if temp[0] == 3 {
            if temp[1] == 4 {
                temp[2] = 4;
            }
        } else {
            temp[2] = 5;
        }
        // Mixed || inside &&: must not fire (would need a __cond local).
        if temp[0] == 4 {
            if temp[1] == 5 || temp[2] == 6 {
                temp[3] = 7;
            }
        }
        // Multiple statements in outer then_body: must not fire.
        if temp[0] == 5 {
            if temp[1] == 6 {
                temp[2] = 8;
            }
            temp[3] = 9;
        }
        return true;
    }
}
"#;
        let diags = lint(negative);
        assert_eq!(
            rule_count(&diags, COLLAPSIBLE_IF),
            0,
            "expected 0 collapsible_if findings on negative fixtures: {diags:#?}"
        );
    }

    #[test]
    fn failed_short_circuit_trial_rolls_back_declarations_cleanly() {
        // Reproduces a subtle rollback bug: leaf 0 (`some_test()`) is an inline helper with a
        // local declaration, while leaf 1 (`!(temp[1] == 2 && temp[2] == 3)`) is not a simple
        // `.air` condition and returns `Ok(None)`. Fallback lowering must re-lower `some_test()`
        // without triggering a spurious duplicate-declaration error in a tree that formats
        // `$Local:0`.
        let src = r#"#[derive(Default)]
struct V210TransactionalShortCircuit {}

impl Object for V210TransactionalShortCircuit {
    const NAME: &str = "V2.10 Transactional Short Circuit";
    const GUID: u32 = 0x7E00_0307;
}

impl V210TransactionalShortCircuit {
    fn some_test() -> bool {
        let local_val: i16 = temp[0];
        return local_val == 1;
    }

    #[bhav(id = 4300, label = "BreakFallback")]
    fn break_fallback(&mut self) -> bool {
        let mut shown: i16 = 0;
        while temp[3] == 0 {
            if some_test() || !(temp[1] == 2 && temp[2] == 3) {
                break;
            }
            temp[3] = 1;
        }
        Dialog::ok("Info", "Value: $Local:0").show();
        shown = 1;
        temp[4] = shown;
        return true;
    }

    #[bhav(id = 4301, label = "ReturnFallback")]
    fn return_fallback(&mut self) -> bool {
        let mut shown: i16 = 0;
        if some_test() || !(temp[1] == 2 && temp[2] == 3) {
            return false;
        }
        Dialog::ok("Info", "Value: $Local:0").show();
        shown = 1;
        temp[4] = shown;
        return true;
    }
}
"#;
        let compiled = compile_v2_source("synthetic.antics", src, &PackResolverConfig::default())
            .expect(
                "failed short-circuit trial must roll back cleanly without duplicate-decl error",
            );
        assert!(compiled.behaviors.contains_key(&4300));
        assert!(compiled.behaviors.contains_key(&4301));
    }

    #[test]
    fn lint_skips_collapses_that_would_add_locals_or_change_bytes() {
        // 1. Pinned `locals = 1` inside `repeat 4 cancel_on_abort`: merging the two `break`
        //    guards would require `__cond` (2 locals) and fail compilation.
        let cancel_src = r#"#[derive(Default)]
struct V210CancelLoopPinned {}

impl Object for V210CancelLoopPinned {
    const NAME: &str = "V2.10 Cancel Loop Pinned";
    const GUID: u32 = 0x7E00_0308;
}

impl V210CancelLoopPinned {
    #[bhav(id = 4300, label = "CancelGuards", locals = 1)]
    fn cancel_guards(&mut self, sim: &mut Sim) -> bool {
        for _ in 0..4 cancel_on_abort {
            if temp[0] == 1 {
                break;
            }
            if temp[1] == 2 {
                break;
            }
            temp[2] = 1;
        }
        return true;
    }
}
"#;
        let _ = compile_iff(cancel_src);
        let cancel_diags = lint(cancel_src);
        assert_eq!(
            rule_count(&cancel_diags, COLLAPSIBLE_GUARD_CHAIN),
            0,
            "cancel_on_abort break guards must not trigger collapsible_guard_chain: {cancel_diags:#?}"
        );

        // 2. Nested `if` with `run_functional`: merging would allocate `__cond`.
        let functional_nested = r#"#[derive(Default)]
struct V210FunctionalNested {}

impl Object for V210FunctionalNested {
    const NAME: &str = "V2.10 Functional Nested";
    const GUID: u32 = 0x7E00_0309;
}

impl V210FunctionalNested {
    #[functional(prep, id = 4300)]
    fn prep(&mut self) {
        return true;
    }

    #[bhav(id = 4301, label = "RunNested")]
    fn run_nested(&mut self, sim: &mut Sim) -> bool {
        if stack_obj.run_functional(prep) {
            if temp[1] == 2 {
                temp[2] = 1;
            }
        }
        return true;
    }
}
"#;
        let _ = compile_iff(functional_nested);
        let nested_diags = lint(functional_nested);
        assert_eq!(
            rule_count(&nested_diags, COLLAPSIBLE_IF),
            0,
            "run_functional nested if must not trigger collapsible_if: {nested_diags:#?}"
        );

        // 3. Separate `run_functional` return guards (and their strict lift) must not trigger
        //    `collapsible_guard_chain` because `run_functional` forces `__cond`.
        let functional_guards = r#"#[derive(Default)]
struct V210FunctionalGuards {}

impl Object for V210FunctionalGuards {
    const NAME: &str = "V2.10 Functional Guards";
    const GUID: u32 = 0x7E00_030A;
}

impl V210FunctionalGuards {
    #[functional(prep, id = 4300)]
    fn prep(&mut self) {
        return true;
    }

    #[bhav(id = 4301, label = "RunGuards")]
    fn run_guards(&mut self, sim: &mut Sim) -> bool {
        if stack_obj.run_functional(prep) {
            return true;
        }
        if temp[1] == 2 {
            return true;
        }
        return false;
    }
}
"#;
        let iff = compile_iff(functional_guards);
        let guard_diags = lint(functional_guards);
        assert_eq!(
            rule_count(&guard_diags, COLLAPSIBLE_GUARD_CHAIN),
            0,
            "run_functional return guards must not trigger collapsible_guard_chain: {guard_diags:#?}"
        );
        let lifted = lift_iff(&iff, false);
        let lifted_diags = lint(&lifted.source);
        assert_eq!(
            rule_count(&lifted_diags, COLLAPSIBLE_GUARD_CHAIN),
            0,
            "strict lift of run_functional return guards must not trigger collapsible_guard_chain: {lifted_diags:#?}\n{}",
            lifted.source
        );
    }

    #[test]
    fn or_break_preserves_last_result_for_gosub_found_action_in_vm() {
        use sims_content::Catalog;
        use sims_formats::behavior::{Behavior, InteractionTable};
        use sims_formats::saved_objects::{Frame, Interaction, Person, Slot as SavedSlot};
        use sims_sim::{Object, World};
        use sims_vm::{DEFINITION_WORDS, Interpreter, Library, Program, Status, Stream};
        use std::collections::BTreeMap;

        let src = r#"#[derive(Default)]
struct V210LastResultVM {}

impl Object for V210LastResultVM {
    const NAME: &str = "V2.10 Last Result VM";
    const GUID: u32 = 0x7E00_030B;
}

impl V210LastResultVM {
    #[interaction("RunFound")]
    fn runfound(&mut self, sim: &mut Sim) {
        temp[7] = 1;
        sleep(1);
        return true;
    }

    #[bhav(id = 4300, label = "BreakBeforeFoundAction")]
    fn break_before_found_action(&mut self, sim: &mut Sim) -> bool {
        while temp[5] == 0 {
            if !(temp[0] == 1) || temp[1] == 2 {
                break;
            }
            temp[5] = 1;
        }
        gosub_found_action();
        return true;
    }

    #[bhav(id = 4301, label = "BreakOverwritten", locals = 0)]
    fn break_overwritten(&mut self, sim: &mut Sim) -> bool {
        while temp[5] == 0 {
            if !(temp[0] == 1) || temp[1] == 2 {
                break;
            }
            temp[5] = 1;
        }
        temp[2] = 9;
        return true;
    }

    #[bhav(id = 4302, label = "BreakNonNegated", locals = 0)]
    fn break_non_negated(&mut self, sim: &mut Sim) -> bool {
        while temp[5] == 0 {
            if temp[0] == 1 || temp[1] == 2 {
                break;
            }
            temp[5] = 1;
        }
        gosub_found_action();
        return true;
    }
}
"#;
        let compiled = compile_v2_source("synthetic.antics", src, &PackResolverConfig::default())
            .expect("compile VM fixture");
        // Non-negated `||` break and overwritten-`last_result` `||` break both compile with 0 locals.
        assert_eq!(compiled.behaviors[&4301].locals, 0);
        assert_eq!(compiled.behaviors[&4302].locals, 0);

        // Execute tree 4300 in `sims-vm` on a Sim with an active action and `temp[0] == 0`:
        // `!(temp[0] == 1)` is true, breaking to `gosub_found_action()`. Because `gosub_found_action`
        // records `me.last_result` into bit 0x20 of the previous action's flags, bit 0x20 must be
        // set (`last_result == true`), matching the `__cond != 0` fallback.
        let iff = Iff::parse(compiled.iff_bytes).expect("parse IFF");
        let mut catalog = Catalog {
            global: 0,
            objects: Vec::new(),
            by_guid: BTreeMap::new(),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        let mut lib = Library::default();
        let mut obj_guid = 0u32;
        for chunk in &iff.chunks {
            let data = iff.data(chunk);
            match &chunk.tag {
                b"BHAV" => {
                    lib.behaviors
                        .insert(chunk.id, Behavior::parse(data).expect("parse BHAV"));
                    lib.names.insert(chunk.id, chunk.label.clone());
                }
                b"TTAB" => {
                    lib.interactions
                        .insert(chunk.id, InteractionTable::parse(data).ok());
                }
                b"OBJD" => {
                    let mut words = [0i16; DEFINITION_WORDS];
                    for (i, pair) in data
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .take(DEFINITION_WORDS)
                        .enumerate()
                    {
                        words[i] = i16::from_le_bytes(*pair);
                    }
                    let guid = u32::from(words[14] as u16) | (u32::from(words[15] as u16) << 16);
                    obj_guid = guid;
                    lib.definitions.insert(chunk.id, words);
                    lib.definition_order.push(chunk.id);
                    let idx = catalog.objects.len();
                    catalog.objects.push(sims_content::Object {
                        guid,
                        resource: 2,
                        chunk: chunk.id,
                        kind: words[9] as u16,
                        master: words[10] as u16,
                    });
                    catalog.by_guid.insert(guid, idx);
                }
                _ => {}
            }
        }
        let mut libraries = BTreeMap::from([(0, Library::default()), (2, lib)]);
        let mut sim_lib = Library::default();
        let sim_guid = 0x1111_2222u32;
        let mut sim_words = [0i16; DEFINITION_WORDS];
        sim_words[9] = 2;
        sim_words[14] = sim_guid as u16 as i16;
        sim_words[15] = (sim_guid >> 16) as i16;
        sim_lib.definitions.insert(128, sim_words);
        sim_lib.definition_order.push(128);
        libraries.insert(1, sim_lib);
        let sim_idx = catalog.objects.len();
        catalog.objects.push(sims_content::Object {
            guid: sim_guid,
            resource: 1,
            chunk: 128,
            kind: 2,
            master: 0,
        });
        catalog.by_guid.insert(sim_guid, sim_idx);

        let program = Program {
            global: 0,
            libraries,
            semi_globals: BTreeMap::from([(1, None), (2, None)]),
            careers: None,
            career_texts_end: true,
            labels_hold_no_token: true,
            zoning: BTreeMap::new(),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: Default::default(),
        };

        let sim_id = 1u16;
        let obj_id = 2u16;
        let active = Interaction {
            join: 0,
            uid: 77,
            caller: sim_id as i16,
            target: obj_id as i16,
            icon: obj_id as i16,
            table_index: 0,
            args: [0; 4],
            priority: 2,
            action: 4300,
            attenuation: 0.0,
            flags: 0,
        };
        let idle = Interaction {
            join: 0,
            uid: 0,
            caller: 0,
            target: 0,
            icon: 0,
            table_index: -1,
            args: [0; 4],
            priority: 0,
            action: 0,
            attenuation: 0.0,
            flags: 0,
        };
        let mut sim_data = vec![0i16; 72];
        sim_data[11] = sim_id as i16;
        sim_data[14] = -1;
        sim_data[20] = 0; // CHOSEN menu entry 0 ("RunFound")
        let sim_obj = Object {
            id: sim_id,
            guid: sim_guid,
            footprint: [0; 4],
            position: [16, 16, 1],
            unknown_short: 0,
            attributes: vec![0; 8],
            temps: [0; 8].into(),
            data: sim_data,
            obsolete_word: 0,
            stack_capacity_bytes: 512,
            stack: vec![Frame {
                stack_object: obj_id as i16,
                tree: 4300,
                node: 0,
                parameters: [0; 4].into(),
                locals: [0; 8].into(),
                primitive_state: 0,
                code_owner_type: 2,
            }],
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![
                SavedSlot {
                    unknown: 0,
                    object: 0,
                };
                6
            ],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: Some(Box::new(Person {
                animation_events: 0,
                engaged: 0,
                appearance: Default::default(),
                accessories: Vec::new(),
                animations: Default::default(),
                routing_state: 0,
                floats: [0.0; 9],
                previous_motives: [0.0; 16],
                motives: [0.0; 16],
                data: vec![0i16; 256],
                routing_frames: 0,
                active,
                last: idle,
                queue: Vec::new(),
                object_uses: Vec::new(),
                motive_deltas: Vec::new(),
            })),
            registry_word: Some(0xffff),
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        };
        let mut target_data = vec![0i16; 72];
        target_data[11] = obj_id as i16;
        target_data[14] = -1;
        let target_obj = Object {
            id: obj_id,
            guid: obj_guid,
            footprint: [0; 4],
            position: [16, 16, 1],
            unknown_short: 0,
            attributes: vec![0; 8],
            temps: [0; 8].into(),
            data: target_data,
            obsolete_word: 0,
            stack_capacity_bytes: 512,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: Some(0xffff),
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        };
        let mut world = World::empty();
        world.globals = vec![0; 64];
        world.types = BTreeMap::from([(1, sim_guid), (2, obj_guid)]).into();
        world.objects.insert(sim_id, sim_obj);
        world.objects.insert(obj_id, target_obj);

        let vm = Interpreter::new(&program, &catalog, Stream::Lot);
        let status = vm.turn(&mut world, sim_id, 1_000).expect("VM turn");
        assert_eq!(status, Status::Yielded, "RunFound should yield on sleep(1)");
        let sim = &world.objects[&sim_id];
        assert_eq!(
            sim.temps[7], 1,
            "found action interaction must have started"
        );
        let person = sim.person.as_ref().unwrap();
        assert_eq!(
            person.last.uid, 77,
            "previous active action must be recorded in person.last when gosub_found_action starts RunFound"
        );
        assert_ne!(
            person.last.flags & 0x20,
            0,
            "gosub_found_action must observe last_result == true (bit 0x20 set) after `if !(temp[0] == 1) || temp[1] == 2 {{ break; }}`"
        );
    }

    #[test]
    fn round2_first_leaf_tail_condition_fault_paths_and_stmt_marks() {
        use sims_content::Catalog;
        use sims_formats::behavior::{Behavior, InteractionTable};
        use sims_formats::saved_objects::{Frame, Interaction, Person, Slot as SavedSlot};
        use sims_sim::{Object, World};
        use sims_vm::{DEFINITION_WORDS, Interpreter, Library, Program, Status, Stream};
        use std::collections::BTreeMap;

        // 1 & 2 (High #1 & High #2): Live VM tests for:
        //    - Tree 4300: leading BHAV call leaf `if observe(sim) || temp[1] == 2 { break; }`
        //      inside `while !(temp[5] == 1)` (the loop test left `last_result = false`; `__cond`
        //      sets `last_result = true` before entering `observe`).
        //    - Tree 4301: `if helper(sim) && temp[6] == 9 { ... } temp[6] = 2;` where `helper` is
        //      an inline TailCondition helper whose prefix loop breaks via a negated `||` before
        //      `return observe(sim)` (must NOT inherit the caller's `temp[6] = 2` continuation!).
        let vm_src = r#"#[derive(Default)]
struct V210Round2VM {}

impl Object for V210Round2VM {
    const NAME: &str = "V2.10 Round 2 VM";
    const GUID: u32 = 0x7E00_030C;
}

impl V210Round2VM {
    #[interaction("RunFound")]
    fn runfound(&mut self, sim: &mut Sim) {
        temp[7] = 1;
        sleep(1);
        return true;
    }

    #[bhav(id = 4310, label = "Observe")]
    fn observe(&mut self, sim: &mut Sim) -> bool {
        gosub_found_action();
        return true;
    }

    fn helper(&mut self, sim: &mut Sim) -> bool {
        while temp[5] == 0 {
            if !(temp[0] == 1) || temp[1] == 2 {
                break;
            }
            temp[5] = 1;
        }
        return self.observe(sim);
    }

    #[bhav(id = 4300, label = "LeadingCallLeaf")]
    fn leading_call_leaf(&mut self, sim: &mut Sim) -> bool {
        while !(temp[5] == 1) {
            if self.observe(sim) || temp[1] == 2 {
                break;
            }
            temp[5] = 1;
        }
        return true;
    }

    #[bhav(id = 4301, label = "TailConditionHelper")]
    fn tail_condition_helper(&mut self, sim: &mut Sim) -> bool {
        if self.helper(sim) && temp[6] == 9 {
            temp[4] = 1;
        }
        temp[6] = 2;
        return true;
    }

    // 3 (Medium #1): Potentially faulting operands (`stack_obj.attr[200]`) and copy-forwarded
    //    `let` before `global[3]` must NOT use the direct `||` loop-jump path.
    #[bhav(id = 4302, label = "FaultingLeaf")]
    fn faulting_leaf(&mut self, sim: &mut Sim) -> bool {
        while temp[5] == 0 {
            if temp[0] == 1 || stack_obj.attr[200] == 2 {
                break;
            }
            temp[5] = 1;
        }
        temp[2] = 9;
        return true;
    }

    #[bhav(id = 4303, label = "FaultingContinuation")]
    fn faulting_continuation(&mut self, sim: &mut Sim) -> bool {
        while temp[5] == 0 {
            if !(temp[0] == 1) || temp[1] == 2 {
                break;
            }
            temp[5] = 1;
        }
        stack_obj.attr[200] = 1;
        return true;
    }
}
"#;
        let compiled =
            compile_v2_source("synthetic.antics", vm_src, &PackResolverConfig::default())
                .expect("compile Round 2 VM fixture");
        // Both faulting-operand trees must retain the `__cond` fallback (locals >= 1).
        assert!(
            compiled.behaviors[&4302].locals >= 1,
            "potentially faulting second leaf must retain __cond fallback"
        );
        assert!(
            compiled.behaviors[&4303].locals >= 1,
            "potentially faulting break continuation must retain __cond fallback"
        );

        let iff = Iff::parse(compiled.iff_bytes).expect("parse IFF");
        let run_tree = |tree_id: u16| -> u32 {
            let mut catalog = Catalog {
                global: 0,
                objects: Vec::new(),
                by_guid: BTreeMap::new(),
                semi_globals: BTreeMap::new(),
                diagnostics: Vec::new(),
            };
            let mut lib = Library::default();
            let mut obj_guid = 0u32;
            for chunk in &iff.chunks {
                let data = iff.data(chunk);
                match &chunk.tag {
                    b"BHAV" => {
                        lib.behaviors
                            .insert(chunk.id, Behavior::parse(data).expect("parse BHAV"));
                        lib.names.insert(chunk.id, chunk.label.clone());
                    }
                    b"TTAB" => {
                        lib.interactions
                            .insert(chunk.id, InteractionTable::parse(data).ok());
                    }
                    b"OBJD" => {
                        let mut words = [0i16; DEFINITION_WORDS];
                        for (i, pair) in data
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .take(DEFINITION_WORDS)
                            .enumerate()
                        {
                            words[i] = i16::from_le_bytes(*pair);
                        }
                        let guid =
                            u32::from(words[14] as u16) | (u32::from(words[15] as u16) << 16);
                        obj_guid = guid;
                        lib.definitions.insert(chunk.id, words);
                        lib.definition_order.push(chunk.id);
                        let idx = catalog.objects.len();
                        catalog.objects.push(sims_content::Object {
                            guid,
                            resource: 2,
                            chunk: chunk.id,
                            kind: words[9] as u16,
                            master: words[10] as u16,
                        });
                        catalog.by_guid.insert(guid, idx);
                    }
                    _ => {}
                }
            }
            let mut libraries = BTreeMap::from([(0, Library::default()), (2, lib)]);
            let mut sim_lib = Library::default();
            let sim_guid = 0x1111_2223u32;
            let mut sim_words = [0i16; DEFINITION_WORDS];
            sim_words[9] = 2;
            sim_words[14] = sim_guid as u16 as i16;
            sim_words[15] = (sim_guid >> 16) as i16;
            sim_lib.definitions.insert(128, sim_words);
            sim_lib.definition_order.push(128);
            libraries.insert(1, sim_lib);
            let sim_idx = catalog.objects.len();
            catalog.objects.push(sims_content::Object {
                guid: sim_guid,
                resource: 1,
                chunk: 128,
                kind: 2,
                master: 0,
            });
            catalog.by_guid.insert(sim_guid, sim_idx);

            let program = Program {
                global: 0,
                libraries,
                semi_globals: BTreeMap::from([(1, None), (2, None)]),
                careers: None,
                career_texts_end: true,
                labels_hold_no_token: true,
                zoning: BTreeMap::new(),
                animations: Default::default(),
                people: Default::default(),
                icon_frames: None,
                wardrobe: None,
                ordered_wardrobe: None,
                character_files: Default::default(),
                expansions: 0,
                characters: Default::default(),
            };

            let sim_id = 1u16;
            let obj_id = 2u16;
            let active = Interaction {
                join: 0,
                uid: 88,
                caller: sim_id as i16,
                target: obj_id as i16,
                icon: obj_id as i16,
                table_index: 0,
                args: [0; 4],
                priority: 2,
                action: tree_id,
                attenuation: 0.0,
                flags: 0,
            };
            let idle = Interaction {
                join: 0,
                uid: 0,
                caller: 0,
                target: 0,
                icon: 0,
                table_index: -1,
                args: [0; 4],
                priority: 0,
                action: 0,
                attenuation: 0.0,
                flags: 0,
            };
            let mut sim_data = vec![0i16; 72];
            sim_data[11] = sim_id as i16;
            sim_data[14] = -1;
            sim_data[20] = 0;
            let sim_obj = Object {
                id: sim_id,
                guid: sim_guid,
                footprint: [0; 4],
                position: [16, 16, 1],
                unknown_short: 0,
                attributes: vec![0; 8],
                temps: [0; 8].into(),
                data: sim_data,
                obsolete_word: 0,
                stack_capacity_bytes: 512,
                stack: vec![Frame {
                    stack_object: obj_id as i16,
                    tree: tree_id,
                    node: 0,
                    parameters: [0; 4].into(),
                    locals: [0; 8].into(),
                    primitive_state: 0,
                    code_owner_type: 2,
                }],
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![
                    SavedSlot {
                        unknown: 0,
                        object: 0,
                    };
                    6
                ],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: Some(Box::new(Person {
                    animation_events: 0,
                    engaged: 0,
                    appearance: Default::default(),
                    accessories: Vec::new(),
                    animations: Default::default(),
                    routing_state: 0,
                    floats: [0.0; 9],
                    previous_motives: [0.0; 16],
                    motives: [0.0; 16],
                    data: vec![0i16; 256],
                    routing_frames: 0,
                    active,
                    last: idle,
                    queue: Vec::new(),
                    object_uses: Vec::new(),
                    motive_deltas: Vec::new(),
                })),
                registry_word: Some(0xffff),
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            };
            let mut target_data = vec![0i16; 72];
            target_data[11] = obj_id as i16;
            target_data[14] = -1;
            let target_obj = Object {
                id: obj_id,
                guid: obj_guid,
                footprint: [0; 4],
                position: [16, 16, 1],
                unknown_short: 0,
                attributes: vec![0; 8],
                temps: [0; 8].into(),
                data: target_data,
                obsolete_word: 0,
                stack_capacity_bytes: 512,
                stack: Vec::new(),
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: Vec::new(),
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: Some(0xffff),
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            };
            let mut world = World::empty();
            world.globals = vec![0; 64];
            world.types = BTreeMap::from([(1, sim_guid), (2, obj_guid)]).into();
            world.objects.insert(sim_id, sim_obj);
            world.objects.insert(obj_id, target_obj);

            let vm = Interpreter::new(&program, &catalog, Stream::Lot);
            let status = vm.turn(&mut world, sim_id, 1_000).expect("VM turn");
            assert_eq!(
                status,
                Status::Yielded,
                "tree {tree_id}: RunFound should yield"
            );
            let sim = &world.objects[&sim_id];
            assert_eq!(
                sim.temps[7], 1,
                "tree {tree_id}: RunFound must have started"
            );
            let person = sim.person.as_ref().unwrap();
            assert_eq!(person.last.uid, 88);
            person.last.flags & 0x20
        };

        assert_ne!(
            run_tree(4300),
            0,
            "High #1: leading BHAV call leaf must still enter with last_result == true (bit 0x20)"
        );
        assert_ne!(
            run_tree(4301),
            0,
            "High #2: TailCondition helper prefix must not inherit caller's next_ignores_last_result"
        );

        // 4 (Low #1): Rejected outer `if true` must NOT hide valid inner `collapsible_if`.
        let outer_true_src = r#"#[derive(Default)]
struct V210RejectedOuterIf {}

impl Object for V210RejectedOuterIf {
    const NAME: &str = "V2.10 Rejected Outer If";
    const GUID: u32 = 0x7E00_030D;
}

impl V210RejectedOuterIf {
    #[bhav(id = 4300)]
    fn f(&mut self) -> bool {
        if true {
            if temp[0] == 1 {
                if temp[1] == 2 {
                    if temp[2] == 3 {
                        temp[3] = 4;
                    }
                }
            }
        }
        return true;
    }
}
"#;
        let diags = lint(outer_true_src);
        let ci: Vec<_> = diags.iter().filter(|d| d.rule == COLLAPSIBLE_IF).collect();
        assert_eq!(
            ci.len(),
            1,
            "rejected outer `if true` must still report exactly 1 inner collapsible_if: {diags:#?}"
        );
        assert_eq!(
            ci[0].line, 13,
            "collapsible_if must point at `if temp[0] == 1` (line 13), not `if true` (line 12): {ci:#?}"
        );

        // 5 (Low #2): Committed transactional trial must rebase `stmt_marks` so context-dependent
        //    diagnostics point at the `if` condition line, not the inner `break` line.
        let inherit_span_src = r#"#[derive(Default)]
struct V210RebasedStmtMarks {}

impl Object for V210RebasedStmtMarks {
    const NAME: &str = "V2.10 Rebased Stmt Marks";
    const GUID: u32 = 0x7E00_030E;
}

impl V210RebasedStmtMarks {
    #[bhav(id = 4300)]
    fn f(me: &mut Actor) -> bool {
        temp[2] = 1;
        while temp[3] == 0 {
            if temp[0] == 1 || self.attr[0] == 2 {
                break;
            }
            temp[3] = 1;
        }
        return true;
    }
}
"#;
        let err = compile_v2_source(
            "synthetic.antics",
            inherit_span_src,
            &PackResolverConfig::default(),
        )
        .expect_err(
            "context = inherit tree using self.attr[0] must fail with span on the `if` line",
        );
        let span = err.span.expect("diagnostic must carry a source span");
        assert_eq!(
            span.line, 14,
            "rebased stmt_marks must report line 14 (`if temp[0] == 1 || self.attr[0] == 2`), not line 15 (`break;`): {err:?}"
        );
    }
}

mod behavioral_negation_flip {
    use super::*;

    #[test]
    fn behavioral_flips_provable_negations_in_compound_headers_and_bisects_observable_ones() {
        // Tree 4300 has:
        // - a compound condition `!(temp[0] == 1) && !(temp[1] < 5)` followed by a store on BOTH
        //   paths (`temp[2] = ...` then `temp[3] = 9`) so `me.last_result` is provably overwritten
        //   before exit -> BOTH negations MUST flip to `temp[0] != 1 && temp[1] >= 5` in behavioral
        //   mode!
        // - followed by `if !(temp[4] == 0) { return false; }` where the true branch exits
        //   immediately with `me.last_result = false` (vs `true` if flipped) -> MUST STAY
        //   `!(temp[4] == 0)` under `observe_last_result: true`!
        // - Tree 4300 also calls a sound or has a non-identical local reorder so it is `Equivalent`
        //   (not `Identical`), and we use a local variable so behavioral mode unpins its slot
        //   (making the tree `Equivalent`, not `Identical`).
        // Include an unreachable dead node in `raw` so the original IFF has an extra dead node
        // that behavioral mode drops cleanly, giving `TreeCheck::Equivalent` (not `Identical`).
        let src = r#"#[derive(Default)]
struct V210FlipNegations {}

impl Object for V210FlipNegations {
    const NAME: &str = "V2.10 Flip Negations";
    const GUID: u32 = 0x7E00_0310;
}

impl V210FlipNegations {
    #[bhav(id = 4300, label = "MixedFlips", locals = 1)]
    fn mixed_flips(&mut self) -> bool {
        raw {
            @n0: expr(temp[6] := 0) -> true: @n2, false: error;
            @n1: expr(temp[6] := 9) -> true: @n2, false: error;
            @n2: expr(temp[6] := 1);
        }
        let mut a: i16 = 0;
        if !(temp[0] == 1) {
            if !(temp[1] < 5) {
                a = 1;
            }
        }
        temp[2] = a;
        if !(temp[4] == 0) {
            return false;
        }
        temp[5] = 7;
        return true;
    }
}
"#;
        let iff = compile_iff(src);

        // Strict mode keeps every `!(a op b)` byte-identical.
        let strict = lift_iff(&iff, false);
        assert!(
            strict.source.contains("!(temp[0] == 1)")
                && strict.source.contains("!(temp[1] < 5)")
                && strict.source.contains("!(temp[4] == 0)"),
            "strict mode must keep all negated comparisons:\n{}",
            strict.source
        );
        assert!(
            !strict
                .trees
                .iter()
                .any(|t| matches!(t.check, TreeCheck::Different(_))),
            "strict mode must have 0 DIFFERENT: {:?}",
            strict.trees
        );

        // Behavioral mode collapses the nested if into `&&`, flips BOTH provably-equivalent
        // negations via per-tree bisection, keeps the observable `!(temp[4] == 0)` right before
        // `return false;`, and keeps tree 4300 formally proven `Equivalent`.
        let beh = lift_iff(&iff, true);
        let t4300 = beh
            .trees
            .iter()
            .find(|t| t.id == 4300)
            .expect("tree 4300 present");
        assert!(
            matches!(t4300.check, TreeCheck::Equivalent),
            "tree 4300 should be proven Equivalent in behavioral mode: {:?}",
            t4300.check
        );
        assert!(
            beh.source.contains("temp[0] != 1 && temp[1] >= 5"),
            "behavioral mode should flip both provable negations in the compound header:\n{}",
            beh.source
        );
        assert!(
            beh.source.contains("!(temp[4] == 0)"),
            "behavioral mode must keep observable negation before `return false;`:\n{}",
            beh.source
        );
        assert!(
            beh.trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Equivalent | TreeCheck::Identical)),
            "behavioral lift must remain formally proven: {:?}",
            beh.trees
        );
    }

    #[test]
    fn behavioral_flips_in_settled_gap_tree_whose_code_is_formally_proven_equivalent() {
        // Tree 4097 (`main`) is parsed from an IFF whose `4097` chunk carries a 64-byte label,
        // which the compiler cuts to fit, triggering a settled label gap
        // (`TreeCheck::Inconclusive`) even though `verify/live.rs` formally proves its BHAV
        // code `Equivalent`. Its provably-equivalent negation must still flip in behavioral
        // mode without changing the reported verdict.
        let src = r#"#[derive(Default)]
struct V210SettledGapFlip {}

impl Object for V210SettledGapFlip {
    const NAME: &str = "V2.10 Settled Gap Flip";
    const GUID: u32 = 0x7E00_0311;

    #[id(4097)]
    fn run(&mut self) -> bool {
        let mut x: i16 = 0;
        if !(temp[0] > 3) {
            x = 1;
        }
        temp[1] = x;
        return true;
    }
}
"#;
        let iff_bytes = compile_iff(src);
        let mut iff = Iff::parse(iff_bytes).expect("parse IFF");
        for chunk in &mut iff.chunks {
            if chunk.tag == *b"BHAV" && chunk.id == 4097 {
                chunk.label = format!("M{}X", " ".repeat(62));
            }
        }
        let strict_opts = DecompileV2Options {
            behavioral: false,
            ..DecompileV2Options::default()
        };
        let strict = decompile_iff_to_v2_report(&iff, &strict_opts).expect("strict decompile");
        let strict_main = strict
            .trees
            .iter()
            .find(|t| t.id == 4097)
            .expect("strict tree 4097 present");
        let opts = DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        };
        let beh = decompile_iff_to_v2_report(&iff, &opts).expect("decompile");
        let main_tree = beh
            .trees
            .iter()
            .find(|t| t.id == 4097)
            .expect("tree 4097 present");
        assert!(
            matches!(main_tree.check, TreeCheck::Inconclusive(_)),
            "fixture must exercise the settled-gap Inconclusive path: {:?}",
            main_tree.check
        );
        assert_eq!(
            main_tree.check, strict_main.check,
            "flipping a negation in a settled-gap tree must preserve the exact TreeCheck reason"
        );
        assert!(
            beh.source.contains("if temp[0] <= 3 {"),
            "behavioral mode should flip formally-verified negation even when a settled gap masks report:\n{}",
            beh.source
        );
        assert!(
            !beh.trees
                .iter()
                .any(|t| matches!(t.check, TreeCheck::Different(_))),
            "must never produce DIFFERENT: {:?}",
            beh.trees
        );
    }

    #[test]
    fn behavioral_flip_keeps_an_identical_tree_proven() {
        let src = r#"#[derive(Default)]
struct V210KeepIdentical {}

impl Object for V210KeepIdentical {
    const NAME: &str = "V2.10 Keep Identical";
    const GUID: u32 = 0x7E00_0312;
}

impl V210KeepIdentical {
    #[bhav(id = 4300, label = "ExactTree", locals = 0)]
    fn exact_tree(&mut self) -> bool {
        if !(temp[0] > 3) {
            temp[1] = 1;
        }
        temp[2] = 9;
        return true;
    }
}
"#;
        let iff = compile_iff(src);
        let beh = lift_iff(&iff, true);
        let t4300 = beh
            .trees
            .iter()
            .find(|t| t.id == 4300)
            .expect("tree 4300 present");
        // v3.1 Wave 2B: behavioral mode holds Identical and Equivalent as one proven
        // standing, so the flip may leave the tree Equivalent, never unproven.
        assert!(
            matches!(t4300.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "a proven tree must stay proven through flip_negations: {:?}",
            t4300.check
        );
        assert!(!beh.source.contains("if !(temp[0] > 3)"), "{}", beh.source);
    }
}

mod verified_engine_words {
    use super::*;

    #[test]
    fn route_side_bitflags_and_named_person_words_compile_byte_identically_to_raw_indices() {
        let raw_src = r#"#[derive(Default)]
struct V210PersonWords {}

impl Object for V210PersonWords {
    const NAME: &str = "V2.10 Person Words";
    const GUID: u32 = 0x7E00_0320;
}

impl V210PersonWords {
    #[bhav(id = 4300, label = "CheckWords", locals = 0)]
    fn check_words(&mut self, sim: &mut Sim) -> bool {
        if sim.person[37] == 1 {
            temp[0] = 1;
        }
        if sim.person[37] == 2 {
            temp[0] = 2;
        }
        if sim.person[37] == 4 {
            temp[0] = 3;
        }
        if sim.person[37] == 8 {
            temp[0] = 4;
        }
        if sim.person[37] == 16 {
            temp[0] = 5;
        }
        if sim.person[37] == 32 {
            temp[0] = 6;
        }
        if sim.person[37] == 64 {
            temp[0] = 7;
        }
        if sim.person[37] == 128 {
            temp[0] = 8;
        }
        if sim.person[37].has_bit(5) {
            temp[1] = 1;
        }
        sim.person[21] = 0;
        sim.person[22] = 1;
        sim.person[23] = 2;
        temp[2] = sim.person[36];
        sim.person[41] = temp[0];
        sim.person[42] = 1;
        sim.person[44] = 0;
        sim.person[45] = 30;
        temp[3] = sim.person[60];
        temp[4] = sim.person[62];
        sim.person[67] = 0;
        sim.person[68] = 1;
        sim.person[73] = 0;
        sim.person[84] = 0;
        return true;
    }
}
"#;
        let named_src = r#"use std::flags::RouteSide;

#[derive(Default)]
struct V210PersonWords {}

impl Object for V210PersonWords {
    const NAME: &str = "V2.10 Person Words";
    const GUID: u32 = 0x7E00_0320;
}

impl V210PersonWords {
    #[bhav(id = 4300, label = "CheckWords", locals = 0)]
    fn check_words(&mut self, sim: &mut Sim) -> bool {
        if sim.route_side == RouteSide::Front {
            temp[0] = 1;
        }
        if sim.route_side == RouteSide::FrontRight {
            temp[0] = 2;
        }
        if sim.route_side == RouteSide::Right {
            temp[0] = 3;
        }
        if sim.route_side == RouteSide::BackRight {
            temp[0] = 4;
        }
        if sim.route_side == RouteSide::Back {
            temp[0] = 5;
        }
        if sim.route_side == RouteSide::BackLeft {
            temp[0] = 6;
        }
        if sim.route_side == RouteSide::Left {
            temp[0] = 7;
        }
        if sim.route_side == RouteSide::FrontLeft {
            temp[0] = 8;
        }
        if sim.route_side.contains(RouteSide::Back) {
            temp[1] = 1;
        }
        sim.outfit_variant = 0;
        sim.hand_left = 1;
        sim.hand_right = 2;
        temp[2] = sim.autonomy_level;
        sim.head_target = temp[0];
        sim.head_mode = 1;
        sim.head_at_limit = 0;
        sim.head_countdown = 30;
        temp[3] = sim.skin_tone;
        temp[4] = sim.route_result;
        sim.home_house = 0;
        sim.no_room = 1;
        sim.footprint_extension = 0;
        sim.carried = 0;
        return true;
    }
}
"#;
        assert_eq!(
            compile_iff(raw_src),
            compile_iff(named_src),
            "named person words and RouteSide constants must compile byte-identically to raw indices"
        );
        let named_diags = lint(named_src);
        assert_eq!(
            rule_count(&named_diags, UNTYPED_ENGINE_FIELD),
            0,
            "named source should have 0 untyped_engine_field diagnostics: {named_diags:#?}"
        );
        assert_eq!(
            rule_count(&named_diags, UNTYPED_ENGINE_CONSTANT),
            0,
            "named source should have 0 untyped_engine_constant diagnostics: {named_diags:#?}"
        );

        let raw_diags = lint(raw_src);
        assert!(
            rule_count(&raw_diags, UNTYPED_ENGINE_FIELD) >= 15,
            "raw person[N] source should flag untyped_engine_field for newly named words: {raw_diags:#?}"
        );
        assert!(
            rule_count(&raw_diags, UNTYPED_ENGINE_CONSTANT) >= 9,
            "raw person[37] comparisons and flag_test should flag untyped_engine_constant: {raw_diags:#?}"
        );
    }

    #[test]
    fn lifter_spells_person37_with_route_side_and_new_person_words_cleanly() {
        let raw_src = r#"#[derive(Default)]
struct V210LiftRouteSide {}

impl Object for V210LiftRouteSide {
    const NAME: &str = "V2.10 Lift RouteSide";
    const GUID: u32 = 0x7E00_0321;
}

impl V210LiftRouteSide {
    #[bhav(id = 4300, label = "RouteSideCheck", locals = 0)]
    fn route_side_check(&mut self, sim: &mut Sim) -> bool {
        if sim.person[37] == 16 {
            sim.person[73] = 0;
        }
        if sim.person[37].has_bit(1) {
            sim.person[68] = 1;
        }
        temp[0] = sim.person[62];
        temp[1] = sim.person[84];
        return true;
    }
}
"#;
        let iff = compile_iff(raw_src);
        let report = lift_iff(&iff, false);
        assert!(
            !report.source.contains("use std::flags"),
            "RouteSide is a prelude type, so no import:\n{}",
            report.source
        );
        assert!(
            report
                .source
                .contains("if sim.route_side == RouteSide::Back {"),
            "expected `sim.route_side == RouteSide::Back`:\n{}",
            report.source
        );
        assert!(
            report
                .source
                .contains("if sim.route_side.contains(RouteSide::Front) {"),
            "expected `sim.route_side.contains(RouteSide::Front)`:\n{}",
            report.source
        );
        assert!(
            report.source.contains("sim.footprint_extension = 0;")
                && report.source.contains("sim.no_room = 1;")
                && report.source.contains("temp[0] = sim.route_result;")
                && report.source.contains("temp[1] = sim.carried;"),
            "expected newly named person words in lifted output:\n{}",
            report.source
        );
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical)),
            "strict lift must remain Identical: {:?}",
            report.trees
        );
        let diags = lint(&report.source);
        let diags = crate::common::without_advisory(diags);
        assert!(
            diags.is_empty(),
            "lifted output should be 100% lint-clean: {diags:#?}\n{}",
            report.source
        );
    }

    #[test]
    fn stack_obj_me_and_neighbor_person_words_compile_byte_identically() {
        let raw_src = r#"#[derive(Default)]
struct V210HandleAndNeighborWords {}

impl Object for V210HandleAndNeighborWords {
    const NAME: &str = "V2.10 Handle And Neighbor Words";
    const GUID: u32 = 0x7E00_0322;
}

impl V210HandleAndNeighborWords {
    #[bhav(id = 4300, label = "HandleWords", locals = 0)]
    fn handle_words(&mut self, sim: &mut Sim) -> bool {
        if me.person[37] == 4 {
            me.person[68] = 0;
        }
        if stack_obj.person[37] == 64 {
            stack_obj.person[73] = 0;
        }
        temp[0] = stack_obj.neighbor.person[21];
        temp[1] = stack_obj.neighbor.person[22];
        temp[2] = stack_obj.neighbor.person[23];
        temp[3] = stack_obj.neighbor.person[60];
        temp[4] = stack_obj.neighbor.person[67];
        return true;
    }
}
"#;
        let named_src = r#"use std::flags::RouteSide;

#[derive(Default)]
struct V210HandleAndNeighborWords {}

impl Object for V210HandleAndNeighborWords {
    const NAME: &str = "V2.10 Handle And Neighbor Words";
    const GUID: u32 = 0x7E00_0322;
}

impl V210HandleAndNeighborWords {
    #[bhav(id = 4300, label = "HandleWords", locals = 0)]
    fn handle_words(&mut self, sim: &mut Sim) -> bool {
        if me.route_side == RouteSide::Right {
            me.no_room = 0;
        }
        if stack_obj.route_side == RouteSide::Left {
            stack_obj.footprint_extension = 0;
        }
        temp[0] = stack_obj.neighbor.outfit_variant;
        temp[1] = stack_obj.neighbor.hand_left;
        temp[2] = stack_obj.neighbor.hand_right;
        temp[3] = stack_obj.neighbor.skin_tone;
        temp[4] = stack_obj.neighbor.home_house;
        return true;
    }
}
"#;
        assert_eq!(
            compile_iff(raw_src),
            compile_iff(named_src),
            "me/stack_obj/neighbor named person words must compile byte-identically to raw indices"
        );
    }
}
