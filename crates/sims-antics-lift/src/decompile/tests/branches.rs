//! `std` global table, saves, literal comparisons, inline selectors and the check cache.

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
        "#[derive(Default)]\nstruct V27HoistedSave {}\n\nimpl Object for V27HoistedSave {\n    const NAME: &str = \"V2.7 Hoisted Save\";\n    const GUID: u32 = 0x7E00_0274;\n}\n\nimpl V27HoistedSave {\n    #[bhav(id = 4200, locals = 1)] fn t(&mut self, sim: &mut Sim, lot: &Lot) {\n        raw {\n            local[0] := stack_obj;\n            stack_obj := 0;\n            while set_to_next(1, guid: 0x00000000, dest: stack_obj) {\n                stack.data[0] := 1;\n            }\n            stack_obj := local[0];\n        }\n    }\n}\n",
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
        "#[derive(Default)]\nstruct V27SharedSave {}\n\nimpl Object for V27SharedSave {\n    const NAME: &str = \"V2.7 Shared Save\";\n    const GUID: u32 = 0x7E00_0279;\n}\n\nimpl V27SharedSave {\n    #[bhav(id = 4201)] fn h(&mut self, sim: &mut Sim) {\n        temp[3] = 1;\n    }\n\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim, lot: &Lot) {\n        for p in lot.sims() {\n            self.h(sim);\n        }\n        temp[1] = stack_obj;\n        for p in lot.sims() {\n            p.data[1] = 1;\n        }\n        temp[0] = stack_obj;\n    }\n}\n",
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
        "struct V27LiteralCompare {\n    n: i16,\n}\n\nimpl Default for V27LiteralCompare {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V27LiteralCompare {\n    const NAME: &str = \"V2.7 Literal Compare\";\n    const GUID: u32 = 0x7E00_0275;\n}\n\nimpl V27LiteralCompare {\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {\n        raw {\n            if 1 < 2 {\n                temp[1] := 3;\n            }\n        }\n    }\n}\n",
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
        "struct V27LiteralMatch {\n    n: i16,\n}\n\nimpl Default for V27LiteralMatch {\n    fn default() -> Self {\n        Self {\n            n: 0,\n        }\n    }\n}\n\nimpl Object for V27LiteralMatch {\n    const NAME: &str = \"V2.7 Literal Match\";\n    const GUID: u32 = 0x7E00_027D;\n}\n\nimpl V27LiteralMatch {\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {\n        raw {\n            if 3 == 1 {\n                temp[0] := 1;\n            } else {\n                if 3 == 2 {\n                    temp[0] := 2;\n                } else {\n                    if 3 == 4 {\n                        temp[0] := 5;\n                    } else {\n                        temp[0] := 4;\n                    }\n                }\n            }\n        }\n    }\n}\n",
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
fn inline_selector_spellings_moves_a_chain_into_an_assignment_operand() {
    // A lift pass: the object's members hold no `const`, so the pass is seen to add none.
    let src = r#"#[derive(Default)] struct SynthUnit {} impl Object for SynthUnit { const NAME: &str = "Synth Unit"; const GUID: u32 = 0x7E36_0001; }
impl SynthUnit {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) -> bool {
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 7;
        } else if temp[0] == 2 {
            temp[1] = 20;
            temp[2] = 7;
        } else {
            temp[1] = 30;
            temp[2] = 7;
        }
        return true;
    }
}
"#;
    let rewrites = inline_selector_spellings(src, &BTreeSet::new());
    assert_eq!(rewrites.len(), 1, "{rewrites:?}");
    let rws: Vec<Rewrite> = rewrites.into_iter().map(|c| c.rewrite).collect();
    let out = apply_rewrites(src, &rws);
    assert!(
        out.contains(
            "temp[1] = if temp[0] == 1 { 10 } else if temp[0] == 2 { 20 } else { 30 };\n        temp[2] = 7;\n        return true;"
        ),
        "{out}"
    );
    let body = out.split_once("impl SynthUnit {").expect("the impl").1;
    assert!(!body.contains("const "), "{out}");
}

#[test]
fn inline_selector_spellings_leaves_an_if_its_parent_joins_with_and() {
    // `if a { if b { x = 0; } else { x = 1; } } else { x = 1; }` is `if a && b`
    // (`collapsible_duplicate_else`), a logic test the idiom floors keep: the inner `if` is
    // not folded into `x = if b { 0 } else { 1 }`, which would leave no shape to join (v3.3
    // Wave 8D). Where the parent's `else` differs, the inner `if` folds as before.
    let object = |other: u8| {
        format!(
            r#"#[derive(Default)]
struct SynthJoin {{
    g: i16,
}}

impl Object for SynthJoin {{
    const NAME: &str = "Synth Join";
    const GUID: u32 = 0x7E36_0D8D;
}}

impl SynthJoin {{
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {{
        if temp[0] >= 7 {{
            if temp[0] < 18 {{
                self.g = 0;
            }} else {{
                self.g = 1;
            }}
        }} else {{
            self.g = {other};
        }}
    }}
}}
"#
        )
    };
    let joined = object(1);
    assert!(
        inline_selector_spellings(&joined, &BTreeSet::new()).is_empty(),
        "{joined}"
    );
    let other = object(2);
    let rewrites = inline_selector_spellings(&other, &BTreeSet::new());
    assert_eq!(rewrites.len(), 1, "{rewrites:?}");
    assert_eq!(
        rewrites[0].rewrite.text,
        "            self.g = if temp[0] < 18 { 0 } else { 1 };"
    );
}

#[test]
fn inline_selector_spellings_writes_a_match_ending_in_a_wildcard() {
    let src = r#"#[derive(Default)]
struct FableMatch {}

impl Object for FableMatch {
    const NAME: &str = "Fable Match";
    const GUID: u32 = 0x7E36_0002;
}

impl FableMatch {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        match temp[0] {
            0 => {
                temp[1] = 10;
            }
            1 => {
                temp[1] = 20;
            }
            _ => {
                temp[1] = 30;
            }
        }
    }
}
"#;
    let rewrites = inline_selector_spellings(src, &BTreeSet::new());
    assert_eq!(rewrites.len(), 1, "{rewrites:?}");
    let rws: Vec<Rewrite> = rewrites.into_iter().map(|c| c.rewrite).collect();
    let out = apply_rewrites(src, &rws);
    assert!(
        out.contains("temp[1] = match temp[0] { 0 => 10, 1 => 20, _ => 30 };"),
        "{out}"
    );
    let orig = compile_source(src);
    let rewritten = compile_source(&out);
    assert_eq!(orig.bytes, rewritten.bytes);
}

#[test]
fn inline_selector_spellings_rejects_holes_that_are_not_one_whole_operand() {
    let cases = [
        // `if let` binds a name: not a selector.
        r#"#[derive(Default)]
struct FableBadIfLet {}

impl Object for FableBadIfLet {
    const NAME: &str = "Fable Bad IfLet";
    const GUID: u32 = 0x7E36_0003;
}

impl FableBadIfLet {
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
        // A comment inside an arm.
        r#"#[derive(Default)]
struct FableComment {}

impl Object for FableComment {
    const NAME: &str = "Fable Comment";
    const GUID: u32 = 0x7E36_0004;
}

impl FableComment {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            // note
            temp[1] = 10;
        } else {
            // note
            temp[1] = 30;
        }
    }
}
"#,
        // Two holes.
        r#"#[derive(Default)]
struct FableTwoHoles {}

impl Object for FableTwoHoles {
    const NAME: &str = "Fable Two Holes";
    const GUID: u32 = 0x7E36_0005;
}

impl FableTwoHoles {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
    }
}
"#,
        // A hole inside arithmetic is not a whole operand.
        r#"#[derive(Default)]
struct FableArith {}

impl Object for FableArith {
    const NAME: &str = "Fable Arith";
    const GUID: u32 = 0x7E36_0006;
}

impl FableArith {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            temp[1] = temp[2] + 11;
        } else {
            temp[1] = temp[2] + 21;
        }
    }
}
"#,
        // A hole past the first statement.
        r#"#[derive(Default)]
struct FableLater {}

impl Object for FableLater {
    const NAME: &str = "Fable Later";
    const GUID: u32 = 0x7E36_0007;
}

impl FableLater {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            temp[2] = 5;
            temp[1] = 10;
        } else {
            temp[2] = 5;
            temp[1] = 30;
        }
    }
}
"#,
        // A `match` with no `_` arm.
        r#"#[derive(Default)]
struct FableNoWildcard {}

impl Object for FableNoWildcard {
    const NAME: &str = "Fable No Wildcard";
    const GUID: u32 = 0x7E36_0008;
}

impl FableNoWildcard {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        match temp[0] {
            0 => {
                temp[1] = 10;
            }
            1 => {
                temp[1] = 20;
            }
        }
    }
}
"#,
        // Inside a `/* ... */` block comment.
        r#"#[derive(Default)]
struct FableBlockComment {}

impl Object for FableBlockComment {
    const NAME: &str = "Fable Block Comment";
    const GUID: u32 = 0x7E36_0009;
}

impl FableBlockComment {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        /*
        if temp[0] == 1 {
            temp[1] = 10;
        } else {
            temp[1] = 30;
        }
        */
        temp[0] = 0;
    }
}
"#,
    ];
    for (idx, src) in cases.iter().enumerate() {
        let r = inline_selector_spellings(src, &BTreeSet::new());
        assert!(r.is_empty(), "case {idx} should not fold: {r:?}");
    }
}

#[test]
fn inline_selector_spellings_proposes_inner_chains_of_a_chain_that_is_no_selector() {
    let nested = r#"#[derive(Default)]
struct FableNested {}

impl Object for FableNested {
    const NAME: &str = "Fable Nested";
    const GUID: u32 = 0x7E36_000A;
}

impl FableNested {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            if temp[1] == 2 {
                temp[2] = 10;
            } else {
                temp[2] = 30;
            }
        } else {
            if temp[1] == 2 {
                temp[2] = 11;
            } else {
                temp[2] = 31;
            }
        }
    }
}
"#;
    // The outer chain is no selector (its arms start with an `if`); each inner one is.
    let first = inline_selector_spellings(nested, &BTreeSet::new());
    assert_eq!(first.len(), 2, "{first:?}");
    let refused: BTreeSet<_> = [first[0].key.clone()].into();
    let second = inline_selector_spellings(nested, &refused);
    assert_eq!(second.len(), 1, "{second:?}");
    assert_eq!(second[0].key, first[1].key);
}

#[test]
fn keep_joint_tracked_defers_untested_candidates_and_combination_failures() {
    // 32 candidates: 0..16 fail individually, 16..32 succeed together and individually.
    let items: Vec<usize> = (0..32).collect();
    let ok = |slice: &[usize]| slice.iter().all(|&x| x >= 16);
    let mut refused = BTreeSet::new();
    let mut kept_all = Vec::new();
    for _ in 0..INLINE_SELECTOR_PASSES {
        let remaining: Vec<usize> = items
            .iter()
            .copied()
            .filter(|x| !refused.contains(x) && !kept_all.contains(x))
            .collect();
        if remaining.is_empty() {
            break;
        }
        let (kept, rejected) = keep_joint_tracked(&remaining, &ok, POLISH_INLINE_SELECTOR_BUILDS);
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
        keep_joint_tracked(&[0usize, 1], &|s| s == [0], POLISH_INLINE_SELECTOR_BUILDS);
    assert_eq!(kept_comb, vec![0]);
    assert!(
        rejected_comb.is_empty(),
        "combination failure with non-empty `kept` must not enter permanent refusals"
    );
}

#[test]
fn inline_selector_spellings_scopes_refusals_by_function_and_occurrence() {
    let src = r#"#[derive(Default)]
struct FableScopedRefusal {}

impl Object for FableScopedRefusal {
    const NAME: &str = "Fable Scoped Refusal";
    const GUID: u32 = 0x7E36_000B;
}

impl FableScopedRefusal {
    #[bhav(id = 4300, locals = 0)]
    fn first(&mut self) {
        if temp[0] == 1 {
            temp[1] = 10;
        } else {
            temp[1] = 30;
        }
        if temp[0] == 1 {
            temp[1] = 10;
        } else {
            temp[1] = 30;
        }
    }

    #[bhav(id = 4301, locals = 0)]
    fn second(&mut self) {
        if temp[0] == 1 {
            temp[1] = 10;
        } else {
            temp[1] = 30;
        }
    }
}
"#;
    let all = inline_selector_spellings(src, &BTreeSet::new());
    assert_eq!(all.len(), 3, "{all:?}");
    // All three keys are distinct even though their snippet texts are byte-identical.
    let keys: BTreeSet<_> = all.iter().map(|c| c.key.clone()).collect();
    assert_eq!(keys.len(), 3);
    let mut refused = BTreeSet::new();
    refused.insert(all[0].key.clone());
    let after = inline_selector_spellings(src, &refused);
    assert_eq!(after.len(), 2, "{after:?}");
    assert_eq!(after[0].key, all[1].key);
    assert_eq!(after[1].key, all[2].key);
}

#[test]
fn an_assignment_of_an_inline_selector_to_a_simple_cell_stores_once_per_arm() {
    // `self.n = if c { 1 } else { 3 };` (an `i16` object attribute, plain literal arms)
    // builds what the branches build: a store per arm and no scratch word, as a block
    // `const` copied per arm did before v2.36. Other places keep the `__ifv` scratch local.
    let inline = r#"#[derive(Default)]
struct FableStore {
    n: i16,
}

impl Object for FableStore {
    const NAME: &str = "Fable Store";
    const GUID: u32 = 0x7E36_000C;
}

impl FableStore {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        self.n = if temp[0] == 0 { 1 } else { 3 };
        self.n += match temp[1] {
            2 => 5,
            _ => 6
        };
    }
}
"#;
    let branches = r#"#[derive(Default)]
struct FableStore {
    n: i16,
}

impl Object for FableStore {
    const NAME: &str = "Fable Store";
    const GUID: u32 = 0x7E36_000C;
}

impl FableStore {
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 0 {
            self.n = 1;
        } else {
            self.n = 3;
        }
        match temp[1] {
            2 => {
                self.n += 5;
            }
            _ => {
                self.n += 6;
            }
        }
    }
}
"#;
    assert_eq!(compile_source(inline).bytes, compile_source(branches).bytes);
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
    let base_src = r#"#[derive(Default)]
struct CacheFixture {
    val: i16,
}

impl Object for CacheFixture {
    const NAME: &str = "CacheFixture";
    const GUID: u32 = 0x0010_0002;
}

impl CacheFixture {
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
    let src = r#"#[derive(Default)]
struct FinalCheckObj {
    val: i16,
}

impl Object for FinalCheckObj {
    const NAME: &str = "FinalCheckObj";
    const GUID: u32 = 0x0013_0001;
}

impl FinalCheckObj {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn act(&mut self) {
        self.val = 1;
        return;
    }
}
"#;
    let compiled = compile_source(src);
    let iff = Iff::parse(compiled.bytes).expect("iff");
    // The model compiles the generator's own text, in the lift's legacy spelling, as the
    // lift does under its `LiftSyntaxGuard`.
    let _legacy = sims_antics::v2::LiftSyntaxGuard::set(true);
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
        "#[derive(Default)]\nstruct V230PaddedIdle {}\n\nimpl Object for V230PaddedIdle {\n    const NAME: &str = \"V2.30 Padded Idle\";\n    const GUID: u32 = 0x7E30_0010;\n}\n\nimpl V230PaddedIdle {\n    #[bhav(id = 4200)] fn t(&mut self) {\n        raw {\n            notify_idle() pad 0xff;\n        }\n        temp[0] = 3;\n    }\n}\n",
    );
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let mut plan = Plan::initial(&model);
    plan.plain.insert(4200);
    assert_ne!(plan.tree_drops(4200) & DROP_EXTRAS, 0);
    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    assert!(text.contains("notify_out_of_idle();"), "{text}");
    assert!(!text.contains("pad 0xff"), "{text}");
    // The generator's own text is in the lift's legacy spelling.
    let rebuilt = {
        let _legacy = sims_antics::v2::LiftSyntaxGuard::set(true);
        compile_source(&generated.text)
    };
    let bytes = |iff: &Iff| {
        iff.data(iff.get(b"BHAV", 4200).expect("BHAV 4200"))
            .to_vec()
    };
    assert_eq!(bytes(&rebuilt), bytes(&iff), "{text}");
}

#[test]
fn a_tree_without_its_wave3_spellings_keeps_its_error_guard_an_if() {
    // Without the wave 3 spellings a guard with an error arm is the `if` it was before
    // v3.2, and builds the same bytes. `assert_test` asks `wave3()` itself, so the chain
    // fold in `if_rest` and `assert_guard` agree on it (v3.2 Wave 6A-2, Sol review round 1).
    let iff = compile_source(
        "#[derive(Default)]\nstruct V32ChainGate {}\n\nimpl Object for V32ChainGate {\n    const NAME: &str = \"V3.2 Chain Gate\";\n    const GUID: u32 = 0x7E32_0010;\n}\n\nimpl V32ChainGate {\n    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) {\n        if sim.motive.hunger == 1 {\n            sim.motive.fun = 3;\n        } else if sim.motive.hunger == 2 {\n            sim.motive.fun = 4;\n        } else {\n            panic!();\n        }\n        sim.motive.comfort = 5;\n    }\n}\n",
    );
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let mut plan = Plan::initial(&model);
    let text = tree_text(&model.generate(&plan));
    assert!(text.contains("assert!("), "{text}");
    plan.pre_wave3.insert(4200);
    assert_ne!(plan.tree_drops(4200) & DROP_WAVE3, 0);
    let generated = model.generate(&plan);
    let text = tree_text(&generated);
    let flat: String = text.split_whitespace().collect();
    assert!(!flat.contains("assert!"), "{text}");
    assert!(
        flat.contains("}else{if!(sim.motive[Motive::Hunger]==2){panic!();}"),
        "{text}"
    );
    let rebuilt = {
        let _legacy = sims_antics::v2::LiftSyntaxGuard::set(true);
        compile_source(&generated.text)
    };
    let bytes = |iff: &Iff| {
        iff.data(iff.get(b"BHAV", 4200).expect("BHAV 4200"))
            .to_vec()
    };
    assert_eq!(bytes(&rebuilt), bytes(&iff), "{text}");
}
