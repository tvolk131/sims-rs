//! `std` global table, saves, literal comparisons, constant branches and the check cache.

use super::*;

#[test]
fn std_global_table_reads_the_std_source() {
    let entry = std_global(272).expect("claim_stack_object");
    assert_eq!(
        (entry.name, entry.params, entry.result),
        ("claim_stack_object", 0, true)
    );
    let exit = std_global(273).expect("release_stack_object");
    assert_eq!((exit.params, exit.result), (1, true));
    let child = std_global(363).expect("sim_is_child");
    assert_eq!((child.params, child.result), (0, false));
    assert!(std_global(4096).is_none());
}

#[test]
fn air_lines_map_to_trees() {
    let air = "bcon 4097 \"T\" = [1];\ntree 4096 \"A\" {\n    x;\n}\ntree 4200 \"B\" (args: 1) {\n    y;\n}\n";
    assert_eq!(air_tree_at_line(air, 1), None);
    assert_eq!(air_tree_at_line(air, 3), Some(4096));
    assert_eq!(air_tree_at_line(air, 6), Some(4200));
}

#[test]
fn a_save_left_to_v2_is_written_once_a_loop_restoring_from_it_is_not_a_for() {
    // The zero-local `for` is an extra idiom: written without the extras, the loop
    // stays a `while`, and its restore reads the save v2 was to write.
    let iff = compile_source(
        "object \"V2.7 Hoisted Save\" {\n    guid: 0x7E00_0274;\n    #[bhav(id = 4200, locals = 1)] fn t(&mut self, sim: Sim) {\n        raw {\n            local[0] := stack_obj;\n            stack_obj := 0;\n            while set_to_next(1, guid: 0x00000000, dest: stack_obj) {\n                stack.data[0] := 1;\n            }\n            stack_obj := local[0];\n        }\n    }\n}",
    );
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let mut plan = Plan::initial(&model);
    let generated = model.generate(&plan);
    assert!(!generated.saves_dropped.contains(&4200));
    let text = tree_text(&generated);
    assert!(text.contains("for p in lot.sims()"), "{text}");
    assert!(!plan.keep_save(4200, &generated));

    plan.plain.insert(4200);
    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    assert!(generated.saves_dropped.contains(&4200), "{text}");
    assert!(!text.contains("stack_obj;"), "{text}");
    assert!(plan.keep_save(4200, &generated));
    assert!(!plan.keep_save(4200, &generated), "tried once");

    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    assert!(!generated.saves_dropped.contains(&4200), "{text}");
    assert!(text.contains("slot_0 = stack_obj;"), "{text}");
}

#[test]
fn a_kept_save_is_its_own_statement_when_loops_share_it() {
    // Both loops restore from local 0. Once the save is kept, the first loop, whose
    // cursor is a numbered local, would take it as its own `for` save, and the second
    // loop's restore would read a word nothing wrote (Sol review round 1).
    let iff = compile_source(
        "object \"V2.7 Shared Save\" {\n    guid: 0x7E00_0279;\n    #[bhav(id = 4201)] fn h(&mut self, sim: Sim) {\n        temp[3] = 1;\n    }\n    #[bhav(id = 4200)] fn t(&mut self, sim: Sim) {\n        for p in lot.sims() {\n            self.h(sim);\n        }\n        temp[1] = stack_obj;\n        for p in lot.sims() {\n            p.data[1] = 1;\n        }\n        temp[0] = stack_obj;\n    }\n}",
    );
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let mut plan = Plan::initial(&model);
    plan.plain.insert(4200);
    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    assert!(generated.saves_dropped.contains(&4200), "{text}");
    assert!(plan.keep_save(4200, &generated));

    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    assert!(!generated.saves_dropped.contains(&4200), "{text}");
    let save = text
        .find("slot_0 = stack_obj;")
        .unwrap_or_else(|| panic!("{text}"));
    assert!(text[save..].contains("for p in lot.sims()"), "{text}");
    assert_eq!(text.matches("stack_obj = slot_0;").count(), 2, "{text}");
}

#[test]
fn literal_comparisons_go_raw_once_a_round_writing_one_is_not_proven() {
    // v2 folds `1 < 2` away; the original's Expression node runs.
    let iff = compile_source(
        "object \"V2.7 Literal Compare\" {\n    guid: 0x7E00_0275;\n    state n: i16;\n    #[bhav(id = 4200)] fn t(&mut self, sim: Sim) {\n        raw {\n            if 1 < 2 {\n                temp[1] := 3;\n            }\n        }\n    }\n}",
    );
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let mut plan = Plan::initial(&model);
    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    assert!(generated.literal_compares.contains(&4200), "{text}");
    assert!(text.contains("(1 < 2)"), "{text}");
    assert!(!text.contains("raw {"), "{text}");
    assert!(plan.keep_literal_compares(4200, &generated));

    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    assert!(!generated.literal_compares.contains(&4200), "{text}");
    assert!(text.contains("raw {"), "{text}");
    assert!(!plan.keep_literal_compares(4200, &generated));
}

#[test]
fn a_match_on_a_literal_goes_raw_with_the_other_literal_comparisons() {
    // `match 3` compares literals in each arm's test, which v2 folds as it does `1 < 2`
    // (review round 2).
    let iff = compile_source(
        "object \"V2.7 Literal Match\" {\n    guid: 0x7E00_027D;\n    state n: i16;\n    #[bhav(id = 4200)] fn t(&mut self, sim: Sim) {\n        raw {\n            if 3 == 1 {\n                temp[0] := 1;\n            } else {\n                if 3 == 2 {\n                    temp[0] := 2;\n                } else {\n                    if 3 == 4 {\n                        temp[0] := 5;\n                    } else {\n                        temp[0] := 4;\n                    }\n                }\n            }\n        }\n    }\n}",
    );
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let mut plan = Plan::initial(&model);
    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    assert!(text.contains("match 3 {"), "{text}");
    assert!(generated.literal_compares.contains(&4200), "{text}");
    assert!(plan.keep_literal_compares(4200, &generated));

    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    assert!(!text.contains("match 3 {"), "{text}");
    assert!(!generated.literal_compares.contains(&4200), "{text}");
}

#[test]
fn const_branch_spellings_rejects_one_line_region_with_trailing_exit() {
    let src = r#"object "Fable Unit" {
    guid: 0x7E00_0920;

    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) -> bool {
        if temp[0] == 1 {
            temp[1] = 10;
            return true;
        } else {
            temp[1] = 20;
            return true;
        }
    }
}
"#;
    let rewrites = const_branch_spellings(src, &BTreeSet::new());
    assert!(
        rewrites.is_empty(),
        "1-line specialized region + trailing return must not fold: {rewrites:?}"
    );
}

#[test]
fn const_branch_spellings_semantic_builder_methods_avoid_shadowing_outer_const() {
    let src = r#"object "Fable Stage" {
    guid: 0x7E00_0921;
    const TABLE = 1;

    #[bhav(id = 4300, locals = 0)]
    fn act(&mut self, sim: Sim) {
        if temp[0] == 1 {
            Anim::new(1).table(10).events(20).play();
            temp[1] = 10;
            Anim::new(1).table(10).events(20).play();
        } else {
            Anim::new(1).table(30).events(40).play();
            temp[1] = 30;
            Anim::new(1).table(30).events(40).play();
        }
    }
}
"#;
    let rewrites = const_branch_spellings(src, &BTreeSet::new());
    assert_eq!(rewrites.len(), 1, "{rewrites:?}");
    let rws: Vec<Rewrite> = rewrites.into_iter().map(|c| c.rewrite).collect();
    let out = apply_rewrites(src, &rws);
    // Hole 0 `(10, 30)` is used both in `.table(10)` AND positionally `temp[1] = 10`, so it
    // falls back to `ARM_1_A`; hole 1 `(20, 40)` is unanimously `.events(...)` -> `EVENTS`.
    assert!(out.contains("const (ARM_1_A, EVENTS) = "), "{out}");
    assert!(!out.contains("const (TABLE"), "{out}");

    // Now test unanimous `.table(...)` when `const TABLE` already exists -> gets `TABLE_2`!
    let src2 = r#"object "Fable Stage 2" {
    guid: 0x7E00_0922;
    const TABLE = 1;

    #[bhav(id = 4300, locals = 0)]
    fn act(&mut self, sim: Sim) {
        if temp[0] == 1 {
            Anim::new(1).table(10).events(20).play();
            Anim::new(1).table(10).events(20).play();
        } else {
            Anim::new(1).table(30).events(40).play();
            Anim::new(1).table(30).events(40).play();
        }
    }
}
"#;
    let rewrites2 = const_branch_spellings(src2, &BTreeSet::new());
    assert_eq!(rewrites2.len(), 1, "{rewrites2:?}");
    let rws2: Vec<Rewrite> = rewrites2.into_iter().map(|c| c.rewrite).collect();
    let out2 = apply_rewrites(src2, &rws2);
    assert!(out2.contains("const (TABLE_2, EVENTS) = "), "{out2}");
}

#[test]
fn const_branch_spellings_rejects_hygiene_and_density_hazards() {
    let cases = [
        // `if let` is not valid in a const selector.
        r#"object "Fable Bad IfLet" {
    guid: 0x7E00_0923;
    #[bhav(id = 4300, locals = 1)]
    fn f(&mut self) {
        if let Some(x) = globals::find_best_object() {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
    }
}
"#,
        // Comment inside arm.
        r#"object "Fable Comment" {
    guid: 0x7E00_0924;
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            // note
            temp[1] = 10;
            temp[2] = 20;
        } else {
            // note
            temp[1] = 30;
            temp[2] = 40;
        }
    }
}
"#,
        // Top-level `let` in arm.
        r#"object "Fable Let" {
    guid: 0x7E00_0925;
    #[bhav(id = 4300, locals = 1)]
    fn f(&mut self) {
        if temp[0] == 1 {
            let x: i16 = 10;
            temp[1] = x;
        } else {
            let x: i16 = 20;
            temp[1] = x;
        }
    }
}
"#,
        // Too many holes for a 2-line region (3 holes > 2 lines).
        r#"object "Fable Dense" {
    guid: 0x7E00_0926;
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            temp[1] = 10 + 11;
            temp[2] = 12;
        } else {
            temp[1] = 20 + 21;
            temp[2] = 22;
        }
    }
}
"#,
        // Qualifying `if` inside a multiline `/* ... */` block comment must never be rewritten.
        r#"object "Fable Block Comment" {
    guid: 0x7E00_092A;
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        /*
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
        */
        temp[0] = 0;
    }
}
"#,
    ];
    for (idx, src) in cases.iter().enumerate() {
        let r = const_branch_spellings(src, &BTreeSet::new());
        assert!(r.is_empty(), "case {idx} should not fold: {r:?}");
    }
}

#[test]
fn const_branch_spellings_handles_diverging_else_and_refused_outer_descent() {
    let src = r#"object "Fable Diverge" {
    guid: 0x7E00_0927;
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) -> bool {
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
            temp[3] = 30;
            temp[4] = 99;
        } else if temp[0] == 2 {
            temp[1] = 40;
            temp[2] = 50;
            temp[3] = 60;
            temp[4] = 99;
        } else {
            return false;
        }
        return true;
    }
}
"#;
    let r = const_branch_spellings(src, &BTreeSet::new());
    assert_eq!(r.len(), 1, "{r:?}");
    let rws: Vec<Rewrite> = r.into_iter().map(|c| c.rewrite).collect();
    let out = apply_rewrites(src, &rws);
    assert!(
        out.contains("const (ARM_1_A, ARM_1_B, ARM_1_C) = if temp[0] == 1 {")
            && out.contains("} else {\n            return false;\n        };"),
        "{out}"
    );

    // If an outer `if` is in `refused`, the inner qualifying `if` is still proposed.
    let nested = r#"object "Fable Nested" {
    guid: 0x7E00_0928;
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            if temp[1] == 2 {
                temp[2] = 10;
                temp[3] = 20;
            } else {
                temp[2] = 30;
                temp[3] = 40;
            }
        } else {
            if temp[1] == 2 {
                temp[2] = 11;
                temp[3] = 21;
            } else {
                temp[2] = 31;
                temp[3] = 41;
            }
        }
    }
}
"#;
    let first = const_branch_spellings(nested, &BTreeSet::new());
    assert_eq!(first.len(), 1);
    let mut refused = BTreeSet::new();
    refused.insert(first[0].key.clone());
    let second = const_branch_spellings(nested, &refused);
    assert_eq!(
        second.len(),
        2,
        "both inner ifs should be proposed when outer is refused"
    );
}

#[test]
fn keep_joint_tracked_defers_untested_candidates_and_combination_failures() {
    // 32 candidates: 0..16 fail individually, 16..32 succeed together and individually.
    let items: Vec<usize> = (0..32).collect();
    let ok = |slice: &[usize]| slice.iter().all(|&x| x >= 16);
    let mut refused = BTreeSet::new();
    let mut kept_all = Vec::new();
    for _ in 0..CONST_BRANCH_PASSES {
        let remaining: Vec<usize> = items
            .iter()
            .copied()
            .filter(|x| !refused.contains(x) && !kept_all.contains(x))
            .collect();
        if remaining.is_empty() {
            break;
        }
        let (kept, rejected) = keep_joint_tracked(&remaining, &ok, POLISH_CONST_BRANCH_BUILDS);
        kept_all.extend(kept);
        refused.extend(rejected);
    }
    kept_all.sort_unstable();
    assert_eq!(
        kept_all,
        (16..32).collect::<Vec<_>>(),
        "all 16 valid candidates must survive budget exhaustion on the failing prefix"
    );
    assert_eq!(refused, (0..16).collect::<BTreeSet<_>>());

    // Combination failure: candidate 1 fails when combined with already-kept candidate 0, so
    // pass 1 keeps [0] and must NOT permanently reject [1] while `kept` is non-empty.
    let (kept_comb, rejected_comb) =
        keep_joint_tracked(&[0usize, 1], &|s| s == [0], POLISH_CONST_BRANCH_BUILDS);
    assert_eq!(kept_comb, vec![0]);
    assert!(
        rejected_comb.is_empty(),
        "combination failure with non-empty `kept` must not enter permanent refusals"
    );
}

#[test]
fn const_branch_spellings_scopes_refusals_by_function_and_occurrence() {
    let src = r#"object "Fable Scoped Refusal" {
    guid: 0x7E00_092B;

    #[bhav(id = 4300, locals = 0)]
    fn first(&mut self) {
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
    }

    #[bhav(id = 4301, locals = 0)]
    fn second(&mut self) {
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
    }
}
"#;
    let all = const_branch_spellings(src, &BTreeSet::new());
    assert_eq!(all.len(), 3, "{all:?}");
    // All three keys must be distinct even though their snippet texts are byte-identical.
    let keys: BTreeSet<_> = all.iter().map(|c| c.key.clone()).collect();
    assert_eq!(keys.len(), 3);
    // Refusing only the first occurrence in `first()` leaves the second occurrence in `first()`
    // and the occurrence in `second()` untouched.
    let mut refused = BTreeSet::new();
    refused.insert(all[0].key.clone());
    let after = const_branch_spellings(src, &refused);
    assert_eq!(after.len(), 2, "{after:?}");
    assert_eq!(after[0].key, all[1].key);
    assert_eq!(after[1].key, all[2].key);
}

#[test]
fn const_branch_spellings_keeps_profitable_subset_when_third_arm_blows_hole_cap() {
    let src = r#"object "Fable Match Subset" {
    guid: 0x7E00_0929;

    #[bhav(id = 4300, locals = 0)]
    fn dispatch(&mut self) -> bool {
        match temp[0] {
            0 => {
                temp[1] += 1;
                temp[1] += 1;
                temp[1] += 1;
                temp[1] += 1;
                return true;
            }
            1 => {
                temp[2] += 3;
                temp[2] += 3;
                temp[2] += 3;
                temp[2] += 3;
                return true;
            }
            _ => {
                temp[4] += 4;
                temp[5] += 5;
                temp[6] += 6;
                temp[7] += 7;
                return true;
            }
        }
    }
}
"#;
    let r = const_branch_spellings(src, &BTreeSet::new());
    assert_eq!(r.len(), 1, "{r:?}");
    let rws: Vec<Rewrite> = r.into_iter().map(|c| c.rewrite).collect();
    let out = apply_rewrites(src, &rws);
    assert!(
        out.contains("const (ARM_1_A, ARM_1_B) = match temp[0] {")
            && out.contains("0 => (1, 1),")
            && out.contains("1 => (2, 3),")
            && out.contains("_ => {"),
        "{out}"
    );
    // Must compile to identical bytes as `src`.
    let orig = compile_source(src);
    let rewritten = compile_source(&out);
    assert_eq!(orig.bytes, rewritten.bytes);
}

#[test]
fn const_branch_spellings_ranks_all_diverging_partitions_by_rendered_line_savings() {
    // Five diverging match arms: three 2-line arms (saves 7 lines) vs two 8-line arms
    // (saves 10 lines). Ranking by rendered line savings must pick the two 8-line arms.
    let src = r#"object "Fable Match Savings" {
    guid: 0x7E00_092C;

    #[bhav(id = 4300, locals = 0)]
    fn dispatch(&mut self) -> bool {
        match temp[0] {
            0 => {
                temp[1] = 10;
                return true;
            }
            1 => {
                temp[1] = 20;
                return true;
            }
            2 => {
                temp[1] = 30;
                return true;
            }
            3 => {
                temp[2] = 100;
                temp[3] = 100;
                temp[4] = 100;
                temp[5] = 100;
                temp[6] = 100;
                temp[2] += 1;
                temp[7] = 100;
                return true;
            }
            _ => {
                temp[2] = 200;
                temp[3] = 200;
                temp[4] = 200;
                temp[5] = 200;
                temp[6] = 200;
                temp[2] += 1;
                temp[7] = 200;
                return true;
            }
        }
    }
}
"#;
    let r = const_branch_spellings(src, &BTreeSet::new());
    assert_eq!(r.len(), 1, "{r:?}");
    let rws: Vec<Rewrite> = r.into_iter().map(|c| c.rewrite).collect();
    let out = apply_rewrites(src, &rws);
    assert!(
        out.contains("3 => 100,") && out.contains("_ => 200,"),
        "expected the two 8-line arms (saving 10 lines) to beat the three 2-line arms (saving 7):\n{out}"
    );
    let orig = compile_source(src);
    let rewritten = compile_source(&out);
    assert_eq!(orig.bytes, rewritten.bytes);
}

#[test]
fn split_bit_call_and_plain_compare_reject_compound_and_chained_forms() {
    assert_eq!(
        split_bit_call("self.n.has_bit(3)", "has_bit"),
        Some(("self.n", "3"))
    );
    assert_eq!(
        split_bit_call("(-1).has_bit(3)", "has_bit"),
        Some(("(-1)", "3"))
    );
    assert!(is_plain_compare("self.n.has_bit(3)"));
    assert!(is_plain_compare("(-1).has_bit(3)"));
    assert!(!is_plain_compare("!self.n.has_bit(3)"));
    assert_eq!(
        split_bit_call("a.has_bit(1) || (b.has_bit(2))", "has_bit"),
        None
    );
    assert_eq!(
        split_bit_call("a.has_bit(1) && (b.contains(F))", "has_bit"),
        None
    );
    assert_eq!(split_bit_call("a.has_bit(1) && (x)", "has_bit"), None);
    assert_eq!(split_bit_call("a.has_bit(1).has_bit(2)", "has_bit"), None);
    assert!(!is_plain_compare("a.has_bit(1) || (b.has_bit(2))"));
    assert!(!is_plain_compare("a.has_bit(1) && (x)"));
}

#[test]
fn tree_check_cache_hits_untouched_trees_and_invalidates_direct_callers() {
    let base_src = r#"object "CacheFixture" {
    guid: 0x0010_0002;
    #[slot(0)] state val: i16;

    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn caller(&mut self) {
        self.callee(1);
        return;
    }

    #[bhav(id = 4097, args = 1, locals = 0, format = 0x8002, revision = 0)]
    fn callee(&mut self, a: i16) {
        self.val = a;
        return;
    }

    #[bhav(id = 4098, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn independent(&mut self) {
        self.val = 9;
        return;
    }
}
"#;
    let orig = compile_source(base_src);
    let iff = Iff::parse(orig.bytes).expect("parse original iff");

    for behavioral in [false, true] {
        let opts = DecompileV2Options {
            behavioral,
            ..DecompileV2Options::default()
        };
        let model = Model::build(&iff, &opts).expect("model build");
        let mut cache = TreeCheckCache::default();

        let r1 = model
            .compile(&base_src.replace("self.val = 9;", "self.val = 10;"))
            .ok()
            .expect("r1");
        // Check all 3 trees: 4096 and 4097 are identical, 4098 differs (runs verify::live -> miss).
        let _ = model.check_all(&r1, &mut cache);
        let misses_after_r1 = cache.misses;
        assert!(
            misses_after_r1 >= 1,
            "changed tree 4098 must record a cache miss"
        );

        // Now change ONLY tree 4098 again: trees 4096 and 4097 are untouched;
        // re-checking an equivalent non-identical tree 4096 must hit cache when 4098 changes!
        let r2_src = base_src.replace("self.val = 9;", "self.val = 11;").replace(
            "self.callee(1);",
            "if self.val == 0 { self.callee(1); } else { self.callee(1); }",
        );
        let r2 = model.compile(&r2_src).ok().expect("r2");
        let _ = model.check_all(&r2, &mut cache);
        let hits_before = cache.hits;
        let misses_before = cache.misses;

        // Change ONLY unrelated tree 4098 (`11 -> 12`): tree 4096 (non-identical, calls 4097)
        // MUST hit `TreeCheckCache` because neither 4096 nor its direct callee 4097 changed!
        let r3_src = r2_src.replace("self.val = 11;", "self.val = 12;");
        let r3 = model.compile(&r3_src).ok().expect("r3");
        let _ = model.check_tree(model.tree(4096).expect("4096"), &r3, &mut cache);
        assert_eq!(
            cache.hits,
            hits_before + 1,
            "tree 4096 must hit TreeCheckCache when unrelated tree 4098 changes (behavioral={behavioral})"
        );
        assert_eq!(cache.misses, misses_before);

        // Now change direct callee 4097's arity (1 -> 2): tree 4096 MUST miss because its
        // projected direct-callee context changed!
        let r4_src = r3_src
            .replace(
                "fn callee(&mut self, a: i16)",
                "fn callee(&mut self, a: i16, b: i16)",
            )
            .replace("args = 1", "args = 2")
            .replace("self.callee(1);", "self.callee(1, 0);");
        let r4 = model.compile(&r4_src).ok().expect("r4");
        let misses_before_r4 = cache.misses;
        let _ = model.check_tree(model.tree(4096).expect("4096"), &r4, &mut cache);
        assert_eq!(
            cache.misses,
            misses_before_r4 + 1,
            "tree 4096 must miss TreeCheckCache when its direct callee 4097 changes (behavioral={behavioral})"
        );
    }
}

#[test]
fn finish_finalize_lift_rejects_uncompilable_final_source() {
    let src = r#"object "FinalCheckObj" {
    guid: 0x0013_0001;
    #[slot(0)] state val: i16;

    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn act(&mut self) {
        self.val = 1;
        return;
    }
}
"#;
    let compiled = compile_source(src);
    let iff = Iff::parse(compiled.bytes).expect("iff");
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let plan = Plan::initial(&model);
    let generated = model.generate(&plan);
    let recompiled = model
        .compile_full_unchecked(&generated.text)
        .ok()
        .expect("full compile");
    let mut cache = TreeCheckCache::default();
    let (checks, _) = model.check_all(&recompiled, &mut cache);
    // Simulate a stale `RecompiledFile` paired with broken `text`: finalization must run a
    // full compile unconditionally and return `Err` instead of emitting `compiled: true`.
    let core = FinalizedCore {
        final_plan: plan,
        generated,
        text: src.replace("self.val = 1;", "self.missing_state = 1;"),
        recompiled,
        checks,
    };
    let err = finish_finalize_lift(&model, core, &mut cache)
        .expect_err("finish_finalize_lift must fail when final full compile fails");
    assert!(
        err.message.contains("final full-file compile check failed"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn a_tree_without_its_extras_spells_the_padded_idle_notice() {
    // `notify_out_of_idle()` builds `notify_idle() pad 0xff` on its own, so a tree whose
    // extras are off spells the padded node too, and builds the original's bytes (v2.30,
    // Sol review round 1).
    let iff = compile_source(
        "object \"V2.30 Padded Idle\" {\n    guid: 0x7E30_0010;\n    #[bhav(id = 4200)] fn t(&mut self) {\n        raw {\n            notify_idle() pad 0xff;\n        }\n        temp[0] = 3;\n    }\n}",
    );
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let mut plan = Plan::initial(&model);
    plan.plain.insert(4200);
    assert_ne!(plan.tree_drops(4200) & DROP_EXTRAS, 0);
    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    assert!(text.contains("notify_out_of_idle();"), "{text}");
    assert!(!text.contains("pad 0xff"), "{text}");
    let rebuilt = compile_source(&generated.text);
    let bytes = |iff: &Iff| {
        iff.data(iff.get(b"BHAV", 4200).expect("BHAV 4200"))
            .to_vec()
    };
    assert_eq!(bytes(&rebuilt), bytes(&iff), "{text}");
}
