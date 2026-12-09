//! The ladder: inherit trials, report cost, trial budgets, engine fields, node order and frame allows.

use super::*;

#[test]
fn an_inherit_trees_callees_inherit_and_its_sounds_name_me() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableBell {}

impl Object for FableBell {
    const NAME: &str = "Fable Bell";
    const GUID: u32 = 0x7E00_0140;
}

impl FableBell {
    #[bhav(id = 4300, label = "Ring", locals = 0)]
    fn ring(&mut self, sim: &mut Sim) {
        raw {
            my.motive[1] := 2;
            if call 4301(temps) {
                temp[0] := 1;
            }
        }
    }

    #[bhav(id = 4301, label = "Chime", locals = 0)]
    fn chime(&mut self) {
        raw {
            if call 4302(temps) {
                temp[1] := 1;
            }
        }
    }

    #[bhav(id = 4302, label = "Tone", locals = 0)]
    fn tone(&mut self) {
        raw {
            play_sound(5);
        }
    }
}
"#,
    );
    assert!(!lifted.contains("raw {"), "{lifted}");
    has(&lifted, &["me.play_sound(5);"]);
    // Both callees run as their caller's runner: `me: &mut Actor` (v3), not `context = inherit`.
    assert_eq!(lifted.matches("context = inherit").count(), 0, "{lifted}");
    has(
        &lifted,
        &[
            "fn ring(&self, sim: &mut Sim)",
            "chime(sim)",
            "fn chime(me: &mut Actor)",
            "tone(me)",
            "fn tone(me: &mut Actor)",
        ],
    );
}

#[test]
fn reset_tree_restores_per_tree_state_and_respects_inherit_blocked() {
    let iff = compile_source(
        "#[derive(Default)]\nstruct V210CalleeContext {}\n\nimpl Object for V210CalleeContext {\n    const NAME: &str = \"V2.10 Callee Context\";\n    const GUID: u32 = 0x7E00_0290;\n}\n\nimpl V210CalleeContext {\n    #[bhav(id = 4300)] fn ring(&mut self, sim: &mut Sim) {\n        raw {\n            my.motive[1] := 2;\n            if call 4301(temps) {\n                temp[0] := 1;\n            }\n        }\n    }\n\n    #[bhav(id = 4301)] fn chime(&mut self) {\n        raw {\n            if call 4302(temps) {\n                temp[1] := 1;\n            }\n        }\n    }\n\n    #[bhav(id = 4302)] fn tone(&mut self) {\n        raw {\n            play_sound(5);\n        }\n    }\n\n    #[bhav(id = 4303)] fn knell(&mut self, sim: &mut Sim) {\n        raw {\n            my.motive[2] := 3;\n            if call 4301(temps) {\n                temp[2] := 1;\n            }\n        }\n    }\n}\n",
    );
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let inherits = |plan: &Plan, id: u16| plan.inherits(model.tree(id).expect("tree"));
    let initial = Plan::initial(&model);
    let mut plan = initial.clone();
    assert!(inherits(&plan, 4301) && inherits(&plan, 4302));

    // Perturb 4301 and 4300, then block 4301 from inherit and reset both.
    plan.plain.insert(4300);
    plan.pre_wave3.insert(4301);
    plan.layout_tried.insert((4301, Level::Idiomatic));
    plan.restored.entry(4301).or_default().insert(0, DROP_WAVE3);
    plan.drop_inherit(&model, 4301);
    plan.inherit_blocked.insert(4301);

    // `retry_extras` must not re-enable `inherit` on a blocked callee.
    plan.retry_extras(4301);
    assert!(!inherits(&plan, 4301));

    // `reset_tree` clears per-tree ladder state while honoring `inherit_blocked`.
    plan.reset_tree(&initial, 4300);
    plan.reset_tree(&initial, 4301);
    assert!(!plan.plain.contains(&4300));
    assert!(!plan.pre_wave3.contains(&4301));
    assert!(!plan.layout_tried.contains(&(4301, Level::Idiomatic)));
    assert!(!plan.restored.contains_key(&4301));
    assert!(!inherits(&plan, 4301));
    assert!(inherits(&plan, 4302));
}

#[test]
fn cost_improvement_rejects_net_worse_raw_counts_and_standing_regressions() {
    let make_trees = |raw_a: usize, raw_b: usize, check_a: TreeCheck, check_b: TreeCheck| {
        vec![
            DecompiledTree {
                id: 4096,
                style: TreeStyle::Idiomatic,
                standalone_lifecycle: false,
                raw_statements: 0,
                check: TreeCheck::Identical,
            },
            DecompiledTree {
                id: 4097,
                style: TreeStyle::Idiomatic,
                standalone_lifecycle: false,
                raw_statements: 0,
                check: TreeCheck::Identical,
            },
            DecompiledTree {
                id: 4300,
                style: TreeStyle::Idiomatic,
                standalone_lifecycle: false,
                raw_statements: raw_a,
                check: check_a,
            },
            DecompiledTree {
                id: 4301,
                style: TreeStyle::Idiomatic,
                standalone_lifecycle: false,
                raw_statements: raw_b,
                check: check_b,
            },
        ]
    };

    // Baseline: caller 4300 has 8 raw, callee 4301 has 0 raw (total 8).
    let base = make_trees(8, 0, TreeCheck::Equivalent, TreeCheck::Identical);

    // Net worse (caller 0, callee 79 -> total 79): rejected.
    let worse = make_trees(0, 79, TreeCheck::Equivalent, TreeCheck::Identical);
    assert!(!is_report_improvement(&worse, &base));

    // Net equal (caller 4, callee 4 -> total 8): rejected (must strictly improve).
    let equal = make_trees(4, 4, TreeCheck::Equivalent, TreeCheck::Identical);
    assert!(!is_report_improvement(&equal, &base));

    // Equal raw counts, but caller improves Equivalent -> Identical: accepted.
    let identity_win = make_trees(8, 0, TreeCheck::Identical, TreeCheck::Identical);
    assert!(is_report_improvement(&identity_win, &base));

    // Fewer raw statements (caller 0, callee 2 -> total 2), standing preserved: accepted.
    let better = make_trees(0, 2, TreeCheck::Equivalent, TreeCheck::Identical);
    assert!(is_report_improvement(&better, &base));

    // Fewer raw statements, but callee dropped from Identical to Equivalent: rejected.
    let standing_drop = make_trees(0, 0, TreeCheck::Equivalent, TreeCheck::Equivalent);
    assert!(!is_report_improvement(&standing_drop, &base));

    // Fewer raw statements, but caller dropped from Equivalent to Inconclusive (e.g.
    // settled resource/lookup gap or propagated callee failure): rejected.
    let equiv_to_inc = make_trees(
        0,
        0,
        TreeCheck::Inconclusive("resource gap".into()),
        TreeCheck::Identical,
    );
    assert!(!is_report_improvement(&equiv_to_inc, &base));

    // Any Different verdict: rejected.
    let diff = make_trees(
        0,
        0,
        TreeCheck::Different("mismatch".into()),
        TreeCheck::Identical,
    );
    assert!(!is_report_improvement(&diff, &base));
}

#[test]
fn ladder_body_changes_invalidate_restored_idioms() {
    // Branch target `on_true = @n2 > on_false = @n1` guarantees `other_order`, and shared
    // tail `@n3` reached from both arms guarantees `other_tails`.
    let iff = compile_source(SHARED_YIELD);
    let mut model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let mut plan = Plan::initial(&model);

    plan.restored.entry(4300).or_default().insert(0, DROP_WAVE3);
    assert!(
        plan.other_order(&mut model, 4300),
        "fixture must have an alternate branch order"
    );
    assert!(!plan.restored.contains_key(&4300));

    plan.restored.entry(4300).or_default().insert(0, DROP_WAVE3);
    assert!(
        plan.copy_tails(&mut model, 4300),
        "fixture must have an alternate tail spelling"
    );
    assert!(!plan.restored.contains_key(&4300));

    plan.restored.entry(4300).or_default().insert(0, DROP_WAVE3);
    assert!(plan.lower_tree(&model, 4300));
    assert!(!plan.restored.contains_key(&4300));
}

#[test]
fn trial_budget_guard_charges_lint_compiles_and_marks_exhaustion() {
    let src = "#[derive(Default)]\nstruct V210LintBudget {}\n\nimpl Object for V210LintBudget {\n    const NAME: &str = \"V2.10 Lint Budget\";\n    const GUID: u32 = 0x7E00_0293;\n}\n\nimpl V210LintBudget {\n    #[bhav(id = 4300)] fn a(&mut self) {\n        temp[0] = 1;\n        return true;\n    }\n}\n";
    // With budget 0, `lint_v2_source` cannot compile and immediately marks exhaustion.
    let guard = sims_antics::v2::TrialBudgetGuard::start(0);
    let _ = sims_antics_lint::lint_v2_source(src, "budget.antics");
    let (remaining, exhausted) = guard.finish();
    assert_eq!(remaining, 0);
    assert!(
        exhausted,
        "lint_v2_source must charge the shared trial budget"
    );

    // With budget 10, `lint_v2_source` consumes at least one build and does not exhaust.
    let guard = sims_antics::v2::TrialBudgetGuard::start(10);
    let _ = sims_antics_lint::lint_v2_source(src, "budget.antics");
    let (remaining, exhausted) = guard.finish();
    assert!(
        remaining < 10,
        "lint_v2_source must decrement remaining budget"
    );
    assert!(!exhausted);

    // `lint_v2_engine_fields` shares the exact same budget gate.
    let guard = sims_antics::v2::TrialBudgetGuard::start(0);
    let _ = sims_antics_lint::lint_v2_engine_fields(src, "budget.antics");
    let (remaining, exhausted) = guard.finish();
    assert_eq!(remaining, 0);
    assert!(
        exhausted,
        "lint_v2_engine_fields must charge the shared trial budget"
    );
}

#[test]
fn the_lint_memo_answers_a_text_again_only_in_its_scope_and_never_while_paused() {
    let src = "#[derive(Default)]\nstruct V33LintMemo {}\n\nimpl Object for V33LintMemo {\n    const NAME: &str = \"V3.3 Lint Memo\";\n    const GUID: u32 = 0x7E00_05E1;\n}\n\nimpl V33LintMemo {\n    #[bhav(id = 4300)] fn a(&mut self) {\n        temp[0] = 1;\n        return true;\n    }\n}\n";
    // A lint that runs charges the budget: one with none left exhausts it.
    let runs = |src: &str| {
        let guard = sims_antics::v2::TrialBudgetGuard::start(0);
        let found = lint_memo::lint_full(src).expect("lint");
        (found, guard.finish().1)
    };
    let (fresh, ran) = runs(src);
    assert!(ran, "outside a scope every lint runs");
    let scope = lint_memo::LintMemoScope::open();
    let first = lint_memo::lint_full(src).expect("lint");
    assert_eq!(
        first,
        sims_antics_lint::lint_v2_source(src, "decompiled.antics").unwrap()
    );
    // The memo's answer is the lint's, and building nothing, it charges nothing.
    let (again, ran) = runs(src);
    assert!(!ran, "a text linted in the scope is answered from the memo");
    assert_eq!(again, first);
    // Paused (a trial budget, or other modes), the lint runs, and what it finds is not kept.
    let pause = lint_memo::LintMemoPause::open();
    let (_, ran) = runs(src);
    assert!(ran, "a paused memo answers nothing");
    let other = src.replace("temp[0] = 1;", "temp[0] = 2;");
    let _ = lint_memo::lint_full(&other);
    drop(pause);
    let (_, ran) = runs(&other);
    assert!(ran, "a lint run while paused is not kept");
    drop(scope);
    let (after, ran) = runs(src);
    assert!(ran, "the memo goes with its scope");
    // A lint with no build left finds what it can without one.
    assert_eq!(after, fresh);
}

#[test]
fn a_lint_memo_scope_opened_inside_a_pause_stays_paused() {
    let src = "#[derive(Default)]\nstruct V33NestedMemo {}\n\nimpl Object for V33NestedMemo {\n    const NAME: &str = \"V3.3 Nested Memo\";\n    const GUID: u32 = 0x7E00_05E3;\n}\n\nimpl V33NestedMemo {\n    #[bhav(id = 4300)] fn a(&mut self) {\n        temp[0] = 1;\n        return true;\n    }\n}\n";
    let runs = |src: &str| {
        let guard = sims_antics::v2::TrialBudgetGuard::start(0);
        let _ = lint_memo::lint_full(src);
        guard.finish().1
    };
    let outer = lint_memo::LintMemoScope::open();
    let pause = lint_memo::LintMemoPause::open();
    let inner = lint_memo::LintMemoScope::open();
    assert!(runs(src), "the inner scope's first lint runs");
    assert!(
        runs(src),
        "the outer pause holds in the inner scope: nothing is kept"
    );
    drop(inner);
    drop(pause);
    assert!(runs(src), "nothing the paused scope linted was kept");
    assert!(!runs(src), "unpaused, the outer scope keeps what it finds");
    drop(outer);
}

#[test]
fn callee_own_drop_inherit_waits_for_caller_to_keep_wave3_spellings() {
    // Strict fixture where callee `4310` is initially eligible for `context = inherit`
    // (called from Sim-context `4300`) and drops `inherit` on its own ladder, while caller
    // `4300` has wave-3 spellings (`ObjectFlags::InUse`, `sim.motive.energy`) that must
    // survive intact once `4310` settles in its own context.
    let iff = compile_source(
        "use std::flags::ObjectFlags;\n\nstruct V210CalleeWait {\n    slot_a: i16,\n}\n\nimpl Default for V210CalleeWait {\n    fn default() -> Self {\n        Self {\n            slot_a: 0,\n        }\n    }\n}\n\nimpl Object for V210CalleeWait {\n    const NAME: &str = \"V2.10 Callee Wait\";\n    const GUID: u32 = 0x7E00_0294;\n}\n\nimpl V210CalleeWait {\n    #[bhav(id = 4300, label = \"Caller\", locals = 0)]\n    fn caller(&mut self, sim: &mut Sim, lot: &mut Lot) -> bool {\n        if stack_obj.flags.contains(ObjectFlags::InUse) {\n            return false;\n        }\n        if sim.motive.energy < 50 {\n            sim.motive.energy += 10;\n        }\n        raw {\n            if !call 4310(temps) {\n                return false;\n            }\n        }\n        return true;\n    }\n\n    #[bhav(id = 4310, label = \"Callee\", args = 0, locals = 0)]\n    fn callee(&mut self, lot: &mut Lot) {\n        raw {\n            my.attr[0] := 1;\n            remove_object(me);\n        }\n    }\n}\n",
    );
    let report = decompile_iff_to_v2_report(
        &iff,
        &DecompileV2Options {
            validate: true,
            behavioral: false,
            ..DecompileV2Options::default()
        },
    )
    .expect("decompile");
    let caller = report.trees.iter().find(|t| t.id == 4300).expect("4300");
    let callee = report.trees.iter().find(|t| t.id == 4310).expect("4310");
    assert!(
        matches!(caller.check, TreeCheck::Identical | TreeCheck::Equivalent)
            && matches!(callee.check, TreeCheck::Identical | TreeCheck::Equivalent),
        "both trees must prove: caller={:?}, callee={:?}\n{}",
        caller.check,
        callee.check,
        report.source
    );
    assert!(
        report.source.contains("ObjectFlags::InUse") && report.source.contains("sim.motive.energy"),
        "caller must keep its wave-3 spellings:\n{}",
        report.source
    );
    assert!(
        !report.source.contains("context = inherit"),
        "callee 4310 must drop inherit:\n{}",
        report.source
    );

    // Also directly exercise `run_ladder`'s Pass 2 / Pass 3 wait when `4310` compiles as
    // `context = inherit` and drops `inherit` during a verification round while `4300` is
    // simultaneously unproven with wave-3 spellings: pre-seeding the verification cache
    // with a mismatch for the inherit build of `(4300, 4310)` simulates a callee whose
    // `inherit` lowering fails verification, and verifies `4300` waits instead of setting
    // `plan.pre_wave3` and proves on the next build with its wave-3 spellings intact.
    let iff_ver = compile_source(
        "use std::flags::ObjectFlags;\n#[derive(Default)]\nstruct V210CalleeWaitVerify {}\n\nimpl Object for V210CalleeWaitVerify {\n    const NAME: &str = \"V2.10 Callee Wait Verify\";\n    const GUID: u32 = 0x7E00_0295;\n}\n\nimpl V210CalleeWaitVerify {\n    #[bhav(id = 4300, label = \"Caller\", locals = 0)]\n    fn caller(&mut self, sim: &mut Sim) -> bool {\n        #[pad4(0x77)] temp[0] = 1;\n        if stack_obj.flags.contains(ObjectFlags::InUse) {\n            return false;\n        }\n        if sim.motive.energy < 50 {\n            sim.motive.energy += 10;\n        }\n        raw {\n            if !call 4310(temps) {\n                return false;\n            }\n        }\n        return true;\n    }\n\n    #[bhav(id = 4310, label = \"Callee\", args = 0, locals = 0)]\n    fn callee(&mut self) {\n        raw {\n            @n0:\n            expr(temp[0] := 1) -> true: true, false: false;\n        }\n    }\n}\n",
    );
    // `run_ladder`'s rounds compile the generator's own text, in the lift's legacy spelling
    // (`context = inherit`), as the lift does under its `LiftSyntaxGuard`.
    let _legacy = sims_antics::v2::LiftSyntaxGuard::set(true);
    let mut model = Model::build(&iff_ver, &DecompileV2Options::default()).expect("model");
    let mut plan = Plan::initial(&model);
    assert!(
        plan.inherit.contains(&4310),
        "4310 must start with context = inherit"
    );
    // Prime cache with `Inconclusive` for the inherit build's (4300, 4310) keys so round 0
    // sees both trees unproven while `4310` is `inherit`.
    let gen0 = model.generate(&plan);
    assert!(
        gen0.wave3.contains(&4300),
        "4300 must have wave-3 spellings"
    );
    assert!(!gen0.wave3.contains(&4310) && !gen0.wave2.contains(&4310));
    let rec0 = model.compile(&gen0.text).ok().expect("compile round 0");
    let mut cache = TreeCheckCache::default();
    for id in [4300u16, 4310u16] {
        let t = model.tree(id).expect("tree");
        let rebuilt = rec0.trees.get(&id).expect("rebuilt");
        let key = cache.make_key(
            id,
            &t.original_callees,
            rebuilt,
            &rec0.ctx,
            None,
            None,
            0xFF,
            false,
            true,
        );
        cache.insert(
            key,
            TreeCheck::Inconclusive("simulated inherit failure".into()),
        );
    }
    // In round 0, `4310` drops `inherit` in Pass 2 and Pass 3 pauses `4300` instead of
    // setting `plan.pre_wave3`. In round 1, `4300` compiles with `call 4310(temps)` (fresh
    // cache key) and proves with `pre_wave3` still unset!
    let _ = run_ladder(&mut model, &mut plan, &mut cache, None).expect("converge");
    assert!(
        !plan.inherit.contains(&4310),
        "4310 must have dropped inherit in Pass 2"
    );
    assert!(
        !plan.pre_wave3.contains(&4300),
        "caller 4300 must have waited for 4310's drop_inherit instead of setting pre_wave3"
    );
}

#[test]
fn a_callee_that_fails_as_inherit_keeps_its_other_idioms() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableGong {}

impl Object for FableGong {
    const NAME: &str = "Fable Gong";
    const GUID: u32 = 0x7E00_0145;
}

impl FableGong {
    #[bhav(id = 4300, label = "Strike", locals = 0)]
    fn strike(&mut self, sim: &mut Sim, lot: &mut Lot) {
        raw {
            my.motive[1] := 2;
            if call 4301(temps) {
                temp[0] := 1;
            }
        }
    }

    #[bhav(id = 4301, label = "Swing", locals = 0)]
    fn swing(&mut self, lot: &mut Lot) {
        raw {
            if call 4302(temps) {
                temp[1] := 1;
            }
        }
    }

    #[bhav(id = 4302, label = "Fade", locals = 0)]
    fn fade(&mut self, lot: &mut Lot) {
        raw {
            my.attr[2] := 1;
            play_sound(5);
            remove_object(me);
        }
    }
}
"#,
    );
    // The leaf drops back to the object's context and keeps its idioms; its
    // `destroy_self()` writes the lot.
    let leaf = &lifted[lifted
        .find("fn fade(&mut self, lot: &mut Lot)")
        .expect(&lifted)..];
    assert!(!leaf.contains("raw {"), "{lifted}");
    has(leaf, &["self.attr_2 = 1;", "play_sound(5);"]);
}

#[test]
fn engine_cells_with_a_typed_name_take_it() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableLamp {}

impl Object for FableLamp {
    const NAME: &str = "Fable Lamp";
    const GUID: u32 = 0x7E00_0146;
}

impl FableLamp {
    #[bhav(id = 4300, label = "Glow", locals = 0)]
    fn glow(&mut self, sim: &mut Sim, world: &mut World) {
        raw {
            my.motive[1] := 2;
            my.person[0] := 1;
            stack.data[25] := 1;
            if global[0] > 20 {
                temp[0] := 1;
            }
        }
    }
}
"#,
    );
    has(
        &lifted,
        // Person word 0 is `posture`, and its value 1 `Posture::Sitting` (Wave 6C-Types-2).
        &[
            "sim.posture = Posture::Sitting;",
            "self.in_use = 1;",
            "world.hour > 20",
        ],
    );
}

#[test]
fn typed_engine_fields_keep_what_builds_the_same_and_allow_the_rest() {
    use sims_antics_lint::{Applicability, LintDiagnostic, LintFix, Severity, TextEdit};
    let text = "fn f() {\n    stack_obj = self.data[11];\n    x = sim.slot[0] + global[0];\n}";
    let mk_diag = |line, column, needle: &str, typed: &str| {
        let start = text.find(needle).unwrap();
        LintDiagnostic {
            rule: sims_antics_lint::UNTYPED_ENGINE_FIELD,
            severity: Severity::Warning,
            file: "test.antics".to_owned(),
            line,
            column,
            message: format!("`{needle}` is `{typed}`"),
            help: None,
            suggestion: Some(typed.to_owned()),
            note: None,
            fix: Some(LintFix {
                edits: vec![TextEdit {
                    start,
                    end: start + needle.len(),
                    replacement: typed.to_owned(),
                }],
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            }),
        }
    };
    let fixes = vec![
        mk_diag(2, 17, "self.data[11]", "self.id"),
        mk_diag(3, 9, "sim.slot[0]", "sim.hand"),
        mk_diag(3, 23, "global[0]", "world.hour"),
    ];
    assert_eq!(
        apply_lint_fixes(text, &fixes).as_deref(),
        Some("fn f() {\n    stack_obj = self.id;\n    x = sim.hand + world.hour;\n}")
    );
    // Halving keeps every fix the check accepts and drops only the one it refuses.
    let ok = |fs: &[LintDiagnostic]| {
        fs.iter()
            .all(|f| f.suggestion.as_deref() != Some("self.id"))
    };
    assert_eq!(keep_fixes(&fixes, &ok), fixes[1..].to_vec());
    assert_eq!(
        allow_engine_fields(text, &fixes[..1]),
        "fn f() {\n    // antics-lint: allow(untyped_engine_field): `self.id` builds other nodes, \
             not proven the same here\n    stack_obj = self.data[11];\n    x = sim.slot[0] + global[0];\n}"
    );
}

#[test]
fn raw_lines_name_the_objects_own_bcon_entries() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableGauge {}

impl Object for FableGauge {
    const NAME: &str = "Fable Gauge";
    const GUID: u32 = 0x7E00_0142;
}

impl FableGauge {
    #[bcon(id = 4096, label = "Tuning")]
    mod Tuning {
        const speed: i16 = 5;
        const size: i16 = 7;
    }

    #[bhav(id = 4300, label = "Read", locals = 0)]
    fn read(&mut self) {
        raw {
            scope(21, 3) := bcon[1];
        }
        temp[0] = Tuning.speed;
        temp[1] = Tuning.size;
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "scope(21, 3) := Tuning.E1;",
            "temp[1] = Tuning::E1;",
            // Lint `unused_decl` counts a `Table::entry` read (Track 7, Step 2), so the
            // entry only v2 code reads takes the path too, though raw code reads the table.
            "temp[0] = Tuning::E0;",
        ],
    );
    assert!(!lifted.contains("bcon["), "{lifted}");
    let path = |addr: u16| (addr == 1).then(|| "Tuning.size".to_owned());
    assert_eq!(
        rewrite_bcons(
            "x := bcon[1]; y := my_bcon[1]; z := bcon[300] + bcon[1];",
            path
        ),
        "x := Tuning.size; y := my_bcon[1]; z := bcon[300] + Tuning.size;"
    );
}

#[test]
fn node_order_puts_the_lower_branch_first() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableClock {}

impl Object for FableClock {
    const NAME: &str = "Fable Clock";
    const GUID: u32 = 0x7E00_0135;
}

impl FableClock {
    #[bhav(id = 4300, label = "Ready", locals = 0)]
    fn ready(&mut self) -> bool {
        return self.data[3] == 1;
    }

    #[bhav(id = 4301, label = "Pick", locals = 0)]
    fn pick(&mut self) -> bool {
        if !self.ready() {
            temp[0] = 2;
        } else {
            temp[0] = 3;
        }
        return true;
    }
}
"#,
    );
    // Since v3.3 Wave 7C-2 the stored value is the tree's return value (`#[ret(temp = 0)]`).
    has(&lifted, &["return if !self.ready() { 2 } else { 3 };"]);
}

#[test]
fn a_tree_that_proves_only_in_the_other_branch_order_keeps_it() {
    // The true branch visits n4, n2, n3: written first, it keeps the primitive at n3;
    // node order would put it at n4. Since v2.6 the compiler's unreachable fall-through
    // node after the raw block no longer stops a pin, so the tree is pinned (its
    // `node_order`, the node as `dead_nodes`) before the other order is tried. Either way
    // it is structured, with the true branch's nodes in their order.
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableClock {}

impl Object for FableClock {
    const NAME: &str = "Fable Clock";
    const GUID: u32 = 0x7E00_0137;
}

impl FableClock {
    #[bhav(id = 4300, label = "Pick", locals = 0)]
    fn pick(&mut self) {
        raw {
            @n0:
            expr(my.data[3] == 1) -> true: @n4, false: @n1;
            @n1:
            expr(temp[0] := 5) -> true: true, false: error;
            @n2:
            expr(temp[1] := 2) -> true: @n3, false: error;
            @n3:
            play_sound(2) -> true: true, false: error;
            @n4:
            expr(temp[0] := 1) -> true: @n2, false: error;
        }
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "unsafe {\n                temp[0] = 1;\n                temp[1] = 2;\n            }\n            play_sound(2);",
        ],
    );
    assert!(!lifted.contains("@n"), "{lifted}");
    assert!(!lifted.contains("raw {"), "{lifted}");
}

/// n3 (a yield) is reached from n1 and n2. The structured lift writes it once after the
/// `if`, as the shared tail of both arms.
const SHARED_YIELD: &str = r#"#[derive(Default)]
struct FableClock {}

impl Object for FableClock {
    const NAME: &str = "Fable Clock";
    const GUID: u32 = 0x7E00_0137;
}

impl FableClock {
    #[bhav(id = 4300, label = "Pick", locals = 0)]
    fn pick(&mut self) {
        raw {
            @n0:
            expr(my.data[3] == 1) -> true: @n2, false: @n1;
            @n1:
            expr(my.data[4] == 1) -> true: @n3, false: true;
            @n2:
            expr(temp[1] := 2) -> true: @n3, false: error;
            @n3:
            sleep(1) -> true: true, false: error;
        }
    }
}
"#;

#[test]
fn behavioral_mode_proves_a_renumbered_tree_and_says_so() {
    let strict = lift_source(SHARED_YIELD);
    assert!(!strict.contains("@n"), "{strict}");
    assert_eq!(strict.matches("sleep(param[1])").count(), 1, "{strict}");
    assert!(!strict.contains("behavioral"), "{strict}");

    let behavioral = lift_source_with(
        SHARED_YIELD,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    );
    assert!(!behavioral.contains("@n"), "{behavioral}");
    has(
        &behavioral,
        &[&BEHAVIORAL_HEADER.join("\n"), "temp[1] = 2;"],
    );
    assert_eq!(
        behavioral.matches("sleep(param[1])").count(),
        1,
        "{behavioral}"
    );
}

#[test]
fn a_breakpoint_trap_loop_allows_the_yield_lint() {
    let lifted = lift_source(
        r#"#[derive(Default)]
struct FableTower {}

impl Object for FableTower {
    const NAME: &str = "Fable Tower";
    const GUID: u32 = 0x7E00_0138;
}

impl FableTower {
    #[bhav(id = 4300, label = "Trap", locals = 0)]
    fn trap(&mut self) {
        if self.data[3] == 1 {
            loop {
                breakpoint(1);
            }
        }
        temp[0] = 2;
        return;
    }
}
"#,
    );
    has(
        &lifted,
        &[
            "// antics-lint: allow(unbounded_loop_without_yield): the original's breakpoint loops on itself\n            loop {\n                breakpoint(1);",
        ],
    );
}

#[test]
fn an_unchecked_lift_never_claims_behavioral_mode() {
    let report = decompile_iff_to_v2_report(
        &compile_source(SHARED_YIELD),
        &DecompileV2Options {
            validate: false,
            behavioral: true,
            ..DecompileV2Options::default()
        },
    )
    .expect("lift");
    assert!(!report.source.contains("behavioral"), "{}", report.source);
}

#[test]
fn identical_interaction_tables_are_written_once() {
    let line = |s: &str| vec![s.to_owned()];
    assert_eq!(
        interaction_comments(vec![(vec![128], line("a"))]),
        line("a")
    );
    assert_eq!(
        interaction_comments(vec![(vec![128, 129], line("a")), (vec![130], line("b"))]),
        vec![
            "TTAB 128, 129:".to_owned(),
            "a".to_owned(),
            "TTAB 130:".to_owned(),
            "b".to_owned()
        ]
    );
}

#[test]
fn an_oversized_lifecycle_tree_allows_the_frame_lint() {
    let stores: String = (0..205)
        .map(|i| format!("        temp[0] = {i};\n"))
        .collect();
    for header in [
        "#[id(4096)]",
        "#[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 7)]",
    ] {
        let lifted = lift_source(&format!(
            "#[derive(Default)]\nstruct FableTower {{}}\n\nimpl Object for FableTower {{\n    const NAME: &str = \"Fable Tower\";\n    const GUID: u32 = 0x7E00_0136;\n\n    {header}\n    fn init(&mut self) {{\n{stores}    }}\n}}\n"
        ));
        has(&lifted, &["// antics-lint: allow(frame_headroom)"]);
    }
}

#[test]
fn a_superseded_lifecycle_pin_does_not_take_a_trees_frame_finding() {
    // The child object's `run` pin (4301) supersedes the template's `run` pin (4300),
    // so the oversized `#[bhav(id = 4300)] fn big` keeps its finding on `fn big`.
    let stores: String = (0..205)
        .map(|i| format!("        temp[0] = {i};\n"))
        .collect();
    let source = format!(
        "trait TowerBase: Object {{\n    #[id(4300)]\n    fn run(&mut self) {{\n        temp[0] = 1;\n    }}\n}}\n\n#[derive(Default)]\nstruct FableTower {{}}\n\nimpl Object for FableTower {{\n    const NAME: &str = \"Fable Tower\";\n    const GUID: u32 = 0x7E00_0137;\n\n    #[id(4301)]\n    fn run(&mut self) {{\n        temp[1] = 1;\n    }}\n}}\n\nimpl TowerBase for FableTower {{\n    #[bhav(id = 4300)]\n    fn big(&mut self) {{\n{stores}    }}\n}}\n"
    );
    let diags = sims_antics_lint::lint_v2_source(&source, "t.antics").expect("lint");
    let frame: Vec<_> = diags
        .iter()
        .filter(|d| d.rule == sims_antics_lint::FRAME_HEADROOM)
        .collect();
    let fn_line = source
        .lines()
        .position(|l| l.contains("fn big(&mut self)"))
        .unwrap()
        + 1;
    assert_eq!(frame.len(), 1, "{diags:?}");
    assert_eq!(frame[0].line, fn_line, "{diags:?}");
}

#[test]
fn a_tree_already_past_the_frame_lint_allows_it() {
    let allow = |nodes: usize, locals: u16| {
        let mut t = tree(&vec![(2, 0xfe, 0xfd, [0; 8]); nodes]);
        t.locals = locals;
        let mut out = Out {
            lines: Vec::new(),
            indent: 0,
        };
        write_frame_allow(&mut out, &t, t.locals);
        out.lines.len()
    };
    assert_eq!(allow(sims_antics_lint::FRAME_NODE_WARN, 0), 0);
    assert_eq!(allow(sims_antics_lint::FRAME_NODE_WARN + 1, 0), 1);
    assert_eq!(allow(1, sims_antics_lint::FRAME_LOCAL_WARN), 0);
    assert_eq!(allow(1, sims_antics_lint::FRAME_LOCAL_WARN + 1), 1);
}

#[test]
fn a_tree_check_key_names_its_mode() {
    // `if !(temp[2] == 0) { return false; } temp[0] /= temp[1];` and its flip may fault with
    // the last branch result left as each sets it: a strict check observes that, a
    // behavioral one does not. With no callee to tell them apart, the keys still differ, so
    // one cache never answers one mode with the other's verdict (Wave 6C-2 review).
    let iff = compile_source(
        "#[derive(Default)]\nstruct V62CacheMode {}\n\nimpl Object for V62CacheMode {\n    const NAME: &str = \"V6.2 Cache Mode\";\n    const GUID: u32 = 0x7E62_0101;\n}\n\nimpl V62CacheMode {\n    #[bhav(id = 4300, locals = 0)]\n    fn divide(&mut self) -> bool {\n        if !(temp[2] == 0) {\n            return false;\n        }\n        temp[0] /= temp[1];\n        true\n    }\n}\n",
    );
    let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
    let plan = Plan::initial(&model);
    let generated = model.generate(&plan);
    let rec = model.compile(&generated.text).ok().expect("compile");
    let t = model.tree(4300).expect("tree");
    let rebuilt = rec.trees.get(&4300).expect("rebuilt");
    let mut cache = TreeCheckCache::default();
    let [strict, behavioral] = [true, false].map(|observes| {
        cache.make_key(
            4300,
            &t.original_callees,
            rebuilt,
            &rec.ctx,
            None,
            None,
            0xFF,
            false,
            observes,
        )
    });
    assert!(strict != behavioral);
    cache.insert(strict, TreeCheck::Identical);
    let again = cache.make_key(
        4300,
        &t.original_callees,
        rebuilt,
        &rec.ctx,
        None,
        None,
        0xFF,
        false,
        false,
    );
    assert!(cache.get(&again).is_none());
}

/// Wave 6H: a tree an earlier lift wrote in the object's context after its Sim context
/// failed starts there in the next lift (behavioral mode), and the private trees only it
/// calls follow it, so the calls between them need no raw. Strict mode keeps the contexts
/// the operands prefer.
#[test]
fn trees_forced_into_the_objects_context_take_their_callees_with_them() {
    let iff = compile_source(
        "#[derive(Default)]\nstruct ForcedChime {}\n\nimpl Object for ForcedChime {\n    const NAME: &str = \"Forced Chime\";\n    const GUID: u32 = 0x7E00_0291;\n}\n\nimpl ForcedChime {\n    #[bhav(id = 4300)] fn ring(&mut self, sim: &mut Sim) {\n        raw {\n            my.motive[1] := 2;\n            if call 4301(temps) {\n                temp[0] := 1;\n            }\n        }\n    }\n\n    #[bhav(id = 4301)] fn chime(&mut self, sim: &mut Sim) {\n        raw {\n            my.motive[2] := 3;\n        }\n    }\n}\n",
    );
    let behavioral = DecompileV2Options {
        behavioral: true,
        ..DecompileV2Options::default()
    };
    let own_sim = |model: &Model, id: u16| model.tree(id).expect("tree").own_sim();
    let model = Model::build_with(&iff, &behavioral, &BTreeSet::new()).expect("model");
    assert!(own_sim(&model, 4300) && own_sim(&model, 4301));
    let forced = BTreeSet::from([4300]);
    let model = Model::build_with(&iff, &behavioral, &forced).expect("model");
    assert!(!own_sim(&model, 4300) && !own_sim(&model, 4301));
    let strict = Model::build_with(&iff, &DecompileV2Options::default(), &forced).expect("model");
    assert!(own_sim(&strict, 4300) && own_sim(&strict, 4301));
}

/// Wave 6H: a tree that runs the object's init tree is written in the object's context in
/// behavioral mode, whatever its operands prefer (a Sim tree's call into an object hook
/// builds only raw); one that does not stays as its operands prefer.
#[test]
fn a_tree_that_runs_the_init_tree_is_written_as_the_object() {
    let iff = compile_source(
        "#[derive(Default)]\nstruct HookCaller {\n    count: i16,\n}\n\nimpl Object for HookCaller {\n    const NAME: &str = \"Hook Caller\";\n    const GUID: u32 = 0x7E00_0292;\n\n    #[id(4096)]\n    fn init(&mut self) {\n        self.count = 0;\n    }\n}\n\nimpl HookCaller {\n    #[bhav(id = 4300)] fn reset(&mut self) {\n        raw {\n            my.motive[1] := 2;\n            if call 4096(temps) {\n                temp[0] := 1;\n            }\n        }\n    }\n\n    #[bhav(id = 4301)] fn cheer(&mut self) {\n        raw {\n            my.motive[2] := 3;\n        }\n    }\n}\n",
    );
    let behavioral = DecompileV2Options {
        behavioral: true,
        ..DecompileV2Options::default()
    };
    let sim_ctx = |options: &DecompileV2Options, id: u16| {
        Model::build(&iff, options)
            .expect("model")
            .tree(id)
            .expect("tree")
            .sim_ctx
    };
    assert!(sim_ctx(&DecompileV2Options::default(), 4300));
    assert!(!sim_ctx(&behavioral, 4300));
    assert!(sim_ctx(&behavioral, 4301));
}
