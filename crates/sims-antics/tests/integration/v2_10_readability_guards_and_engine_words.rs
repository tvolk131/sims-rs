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
use sims_antics::v2::lint::{
    COLLAPSIBLE_GUARD_CHAIN, COLLAPSIBLE_IF, LintDiagnostic, UNTYPED_ENGINE_CONSTANT,
    UNTYPED_ENGINE_FIELD, lint_v2_source,
};
use sims_antics::v2::{
    DecompileV2Options, DecompileV2Report, PackResolverConfig, TreeCheck,
    decompile_iff_to_v2_report,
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
        let separate = r#"
object "V2.10 Separate Loop Guards" {
    guid: 0x7E00_0301;
    #[bhav(id = 4300, label = "LoopBreak", locals = 0)]
    fn loop_break() {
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
    fn label_break() {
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
        let combined = r#"
object "V2.10 Separate Loop Guards" {
    guid: 0x7E00_0301;
    #[bhav(id = 4300, label = "LoopBreak", locals = 0)]
    fn loop_break() {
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
    fn label_break() {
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
        let src = r#"
object "V2.10 Lift Collapse" {
    guid: 0x7E00_0302;
    #[bhav(id = 4300, label = "GuardChain", locals = 0)]
    fn guard_chain() {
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
    fn loop_guards() {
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
        let positive = r#"
object "V2.10 Lint Guards Positive" {
    guid: 0x7E00_0303;
    #[bhav(id = 4300)]
    fn f() {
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

        let negative = r#"
object "V2.10 Lint Guards Negative" {
    guid: 0x7E00_0304;
    #[bhav(id = 4300)]
    fn f() {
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
        let positive = r#"
object "V2.10 Lint Nested Positive" {
    guid: 0x7E00_0305;
    #[bhav(id = 4300)]
    fn f() {
        if temp[0] == 1 {
            if temp[1] == 2 {
                if temp[2] == 3 {
                    temp[3] = 4;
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
            "3-deep nested if should emit 1 collapsible_if diagnostic, not duplicates: {diags:#?}"
        );

        let negative = r#"
object "V2.10 Lint Nested Negative" {
    guid: 0x7E00_0306;
    #[bhav(id = 4300)]
    fn f() {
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
        let src = r#"
object "V2.10 Flip Negations" {
    guid: 0x7E00_0310;
    #[bhav(id = 4300, label = "MixedFlips", locals = 1)]
    fn mixed_flips() {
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
        // Tree 4097 (`main`) is parsed from an IFF whose `4097` chunk carries label `"main"`
        // while `#[id(4097)] main { ... }` compiles with label `"Main"`, triggering a settled
        // label gap (`TreeCheck::Inconclusive`) even though `verify/live.rs` formally proves its
        // BHAV code `Equivalent`. Its provably-equivalent negation must still flip in behavioral
        // mode without changing the reported verdict.
        let src = r#"
object "V2.10 Settled Gap Flip" {
    guid: 0x7E00_0311;
    #[id(4097)]
    main {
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
                chunk.label = "main".to_owned();
            }
        }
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
    fn behavioral_keeps_identical_tree_identical_without_downgrading_via_flip() {
        let src = r#"
object "V2.10 Keep Identical" {
    guid: 0x7E00_0312;
    #[bhav(id = 4300, label = "ExactTree", locals = 0)]
    fn exact_tree() {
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
        assert!(
            matches!(t4300.check, TreeCheck::Identical),
            "already-Identical tree must not be downgraded to Equivalent by flip_negations: {:?}",
            t4300.check
        );
    }
}

mod verified_engine_words {
    use super::*;

    #[test]
    fn route_side_bitflags_and_named_person_words_compile_byte_identically_to_raw_indices() {
        let raw_src = r#"
object "V2.10 Person Words" {
    guid: 0x7E00_0320;
    #[bhav(id = 4300, label = "CheckWords", locals = 0)]
    fn check_words(sim: Sim) {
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
        if sim.person[37] flag_test 5 {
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
        let named_src = r#"
use std::flags::RouteSide;

object "V2.10 Person Words" {
    guid: 0x7E00_0320;
    #[bhav(id = 4300, label = "CheckWords", locals = 0)]
    fn check_words(sim: Sim) {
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
        let raw_src = r#"
object "V2.10 Lift RouteSide" {
    guid: 0x7E00_0321;
    #[bhav(id = 4300, label = "RouteSideCheck", locals = 0)]
    fn route_side_check(sim: Sim) {
        if sim.person[37] == 16 {
            sim.person[73] = 0;
        }
        if sim.person[37] flag_test 1 {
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
            report.source.contains("use std::flags::RouteSide;"),
            "expected RouteSide import:\n{}",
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
        assert!(
            diags.is_empty(),
            "lifted output should be 100% lint-clean: {diags:#?}\n{}",
            report.source
        );
    }

    #[test]
    fn stack_obj_me_and_neighbor_person_words_compile_byte_identically() {
        let raw_src = r#"
object "V2.10 Handle And Neighbor Words" {
    guid: 0x7E00_0322;
    #[bhav(id = 4300, label = "HandleWords", locals = 0)]
    fn handle_words(sim: Sim) {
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
        let named_src = r#"
use std::flags::RouteSide;

object "V2.10 Handle And Neighbor Words" {
    guid: 0x7E00_0322;
    #[bhav(id = 4300, label = "HandleWords", locals = 0)]
    fn handle_words(sim: Sim) {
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
