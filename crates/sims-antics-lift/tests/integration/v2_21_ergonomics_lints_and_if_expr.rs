//! Integration tests for v2.21's ergonomics: the `needless_return` and multi-declaration
//! `separate_let_init` fixes (shared by `lint --fix` and the lift), the advisory
//! `if_same_then_else` and `always_returns_const` lints with the behavioral lift's proven
//! rewrites (a twin-branch `if` collapsed, a closed always-`true` tree made a void `fn`), and
//! `if` expressions assigned in place, with no temporary.
//!
//! Every object, identifier, string and GUID (`0x7E21_xxxx`) here is synthetic.

use crate::v2_helpers::lacks;
use crate::v2_helpers::{compile_bytes, lint, of_rule};
use sims_antics::v2::fmt::{format_v2_source, is_v2_formatted};
use sims_antics::v2::{PackResolverConfig, compile_v2_source, expand_v2_source_to_objects};
use sims_antics_lift::decompile::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics_lint::{
    ALWAYS_RETURNS_CONST, Applicability, IF_SAME_THEN_ELSE, LINT_RULES, LintDiagnostic, LintInput,
    NEEDLESS_RETURN, SEPARATE_LET_INIT, fix_v2_input, is_advisory_rule,
};
use sims_antics_verify::verify::LibraryPrivateCallers;
use sims_formats::iff::Iff;

fn compile_err(src: &str) -> String {
    compile_v2_source("v2_21.antics", src, &PackResolverConfig::default())
        .expect_err(&format!("expected a compile error, succeeded:\n{src}"))
        .message
}

fn expand_air(src: &str) -> String {
    expand_v2_source_to_objects("v2_21.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected expand ok, got: {e}\n--- source ---\n{src}"))
        .remove(0)
        .air_source()
}

/// An object with `members` in it, after `prelude` (helpers, `use` lines).
fn object(prelude: &str, members: &str) -> String {
    format!(
        "{prelude}struct SynthErgonomics {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthErgonomics {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthErgonomics {{\n    const NAME: &str = \"Synth Ergonomics\";\n    const GUID: u32 = 0x7E21_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthErgonomics {{\n{members}\n}}\n"
    )
}

/// `source` (an [`object`]) whose `impl Object` block also holds `hooks`.
fn with_hooks(source: &str, hooks: &str) -> String {
    source.replacen(
        "    const PRICE: u16 = 10;\n}",
        &format!("    const PRICE: u16 = 10;\n\n{hooks}\n}}"),
        1,
    )
}

fn input(source: &str) -> LintInput {
    LintInput {
        name: "v2_21.antics".to_owned(),
        source: source.to_owned(),
        path: None,
        pack_dir: None,
    }
}

/// `lint --fix` on `src`: the fixed text, which builds the same bytes and a second run leaves.
fn fix(src: &str) -> String {
    let fixed = fix_v2_input(&input(src)).expect("fix").fixed_source;
    assert_eq!(
        compile_bytes(src),
        compile_bytes(&fixed),
        "the fixes keep the bytes:\n{fixed}"
    );
    let again = fix_v2_input(&input(&fixed)).expect("fix again");
    assert!(
        !again.changed,
        "a second fix run changed:\n{}",
        again.fixed_source
    );
    fixed
}

/// Lifts the object `src` compiles to, every tree proven, the text formatted and clean of all
/// but the advisory rules.
fn lift(src: &str, behavioral: bool, audited: bool) -> String {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let options = DecompileV2Options {
        behavioral,
        library_private_callers: LibraryPrivateCallers {
            globals_audited: audited,
            semiglobal_audited: audited,
            ..LibraryPrivateCallers::default()
        },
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
fn the_new_rules_are_registered_and_advisory_where_they_have_no_fix() {
    for rule in [NEEDLESS_RETURN, IF_SAME_THEN_ELSE, ALWAYS_RETURNS_CONST] {
        assert!(LINT_RULES.iter().any(|r| r.name == rule), "{rule}");
    }
    assert!(is_advisory_rule(IF_SAME_THEN_ELSE) && is_advisory_rule(ALWAYS_RETURNS_CONST));
    assert!(!is_advisory_rule(NEEDLESS_RETURN) && !is_advisory_rule(SEPARATE_LET_INIT));
}

// ---- needless_return ----

#[test]
fn needless_return_drops_the_last_return_of_void_trees_hooks_and_helpers() {
    let src = with_hooks(
        &object(
            "fn bump(v: &mut i16) {\n    *v += 1;\n    return;\n}\n\n",
            "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        if self.n > 0 {\n            self.m = 1;\n            return;\n        }\n        bump(&mut self.n);\n        return;\n    }",
        ),
        "    fn init(&mut self) {\n        self.n = 0;\n        return;\n    }",
    );
    let diags = lint(&src);
    let found = of_rule(&diags, NEEDLESS_RETURN);
    assert_eq!(found.len(), 3, "{diags:#?}");
    // The helper builds wherever it is inlined, in any file that imports it, so its edit is
    // offered, not applied; the tree's and the hook's are.
    let applicability = |d: &&LintDiagnostic| d.fix.as_ref().map(|f| f.applicability);
    assert_eq!(
        found.iter().map(applicability).collect::<Vec<_>>(),
        [
            Some(Applicability::MaybeIncorrect),
            Some(Applicability::MachineApplicable),
            Some(Applicability::MachineApplicable)
        ],
        "{found:#?}"
    );
    let fixed = fix(&src);
    // The `return;` inside the `if` exits early and stays, as does the helper's.
    assert_eq!(fixed.matches("return;").count(), 2, "{fixed}");
    assert!(
        fixed.contains("            self.m = 1;\n            return;\n"),
        "{fixed}"
    );
    assert!(fixed.contains("    *v += 1;\n    return;\n}\n"), "{fixed}");
    assert!(fixed.contains("        self.n = 0;\n    }\n"), "{fixed}");
    assert_eq!(of_rule(&lint(&fixed), NEEDLESS_RETURN).len(), 1);
}

#[test]
fn a_pub_helper_s_return_and_run_are_offered_not_applied() {
    // A `pub fn` builds in every file that imports it, where `lint --fix` cannot check the
    // bytes: an importer's tree could change.
    let src = object(
        "pub fn mean(n: i16, d: i16) -> i16 {\n    let a: i16;\n    let b: i16;\n    a = n / d;\n    b = 3;\n    return a + b;\n}\n\npub fn mark(v: &mut i16, w: i16) {\n    if w > 0 || *v > 0 {\n        *v = 1;\n    }\n    return;\n}\n\n",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.m = mean(self.n, 2);\n        mark(&mut self.n, self.m);\n    }",
    );
    let diags = lint(&src);
    for rule in [SEPARATE_LET_INIT, NEEDLESS_RETURN] {
        let found = of_rule(&diags, rule);
        assert_eq!(found.len(), 1, "{rule}: {diags:#?}");
        assert_eq!(
            found[0].fix.as_ref().map(|f| f.applicability),
            Some(Applicability::MaybeIncorrect),
            "{found:#?}"
        );
    }
    assert_eq!(fix(&src), src);
}

#[test]
fn needless_return_keeps_returns_the_build_or_the_body_needs() {
    for members in [
        // A `no_trailing_return` frame adds no return of its own.
        "    #[bhav(id = 4300, kind = 4, no_trailing_return)]\n    fn indexed(&mut self) {\n        self.n = 1;\n        return;\n    }",
        // An `on_drop` closure runs where each exit is written.
        "    #[bhav(id = 4300)]\n    fn cleanup(&mut self) {\n        let _c = on_drop(|| { self.m = 2; });\n        self.n = 1;\n        return;\n    }",
        // A body ending in `raw { }` keeps its layout.
        "    #[bhav(id = 4300)]\n    fn rawish(&mut self) {\n        raw {\n            my.attr[0] := 1;\n        }\n        return;\n    }",
        // A `-> bool` tree's `return true;` is a value, not a needless return.
        "    #[bhav(id = 4300)]\n    fn valued(&mut self) -> bool {\n        self.n = 1;\n        return true;\n    }",
    ] {
        let src = object("", members);
        compile_bytes(&src);
        let diags = lint(&src);
        assert!(
            of_rule(&diags, NEEDLESS_RETURN).is_empty(),
            "{members}\n{diags:#?}"
        );
    }
}

#[test]
fn the_lift_writes_no_trailing_return() {
    // A failed call's `?` beside a plain return: the lift writes the return after the `?`,
    // where it ends the body.
    let src = object(
        "",
        "    #[bhav(id = 4300)]\n    fn ready(&mut self) -> bool {\n        if self.n > 3 {\n            return false;\n        }\n        return true;\n    }\n\n    #[bhav(id = 4301)]\n    fn finish(&mut self) -> bool {\n        self.m = 1;\n        if self.ready() {\n            return true;\n        } else {\n            panic!();\n        }\n    }",
    );
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral, false);
        let finish = tree(&lifted, 4301);
        assert!(finish.trim_end().ends_with("self.ready()?;"), "{lifted}");
        assert!(!lifted.contains("        return;\n    }\n"), "{lifted}");
    }
}

// ---- separate_let_init, multi-declaration ----

#[test]
fn a_run_of_declarations_assigned_in_order_folds_into_initialized_lets() {
    let src = object(
        "",
        "    #[bhav(id = 4300, locals = 2)]\n    fn work(&mut self) {\n        let a: i16;\n        let b: i16;\n        a = self.n + 1;\n        b = a * 2;\n        self.m = a + b;\n    }",
    );
    let diags = lint(&src);
    let found = of_rule(&diags, SEPARATE_LET_INIT);
    assert_eq!(found.len(), 1, "{diags:#?}");
    assert!(
        found[0].message.contains("`a`, `b`"),
        "{:?}",
        found[0].message
    );
    let fixed = fix(&src);
    assert!(
        fixed.contains("        let a: i16 = self.n + 1;\n        let b: i16 = a * 2;\n"),
        "{fixed}"
    );
}

#[test]
fn a_run_whose_value_reads_a_later_declaration_or_is_out_of_order_does_not_fold_as_a_run() {
    // `a`'s value reads `b`, which a fold would move out of scope.
    let reads_later = object(
        "",
        "    #[bhav(id = 4300, locals = 2)]\n    fn work(&mut self) {\n        let a: i16;\n        let b: i16;\n        b = 1;\n        a = b + 1;\n        self.m = a + b;\n    }",
    );
    // Assigned out of declaration order: folding would reorder the frame's slots.
    let out_of_order = object(
        "",
        "    #[bhav(id = 4300, locals = 2)]\n    fn work(&mut self) {\n        let a: i16;\n        let b: i16;\n        b = self.n;\n        a = self.m;\n        self.m = a + b;\n    }",
    );
    for src in [reads_later, out_of_order] {
        compile_bytes(&src);
        let diags = lint(&src);
        assert!(
            of_rule(&diags, SEPARATE_LET_INIT)
                .iter()
                .all(|d| !d.message.contains("declared together")),
            "{diags:#?}"
        );
        let fixed = fix(&src);
        // Slot order is the declaration order: `a` is still declared before `b`.
        assert!(
            fixed.find("let a: i16").expect("a") < fixed.find("let b: i16").expect("b"),
            "{fixed}"
        );
    }
}

#[test]
fn a_run_whose_earlier_value_needs_a_scratch_local_is_not_machine_applicable() {
    // Arithmetic that may trap or fault stages through a scratch local when assigned, and
    // writes in place into a fresh `let`: the bytes differ.
    for value in [
        // A division by a value.
        "self.n / self.m",
        // An `as i16` around the arithmetic.
        "(self.n + 1) as i16",
    ] {
        let src = object(
            "",
            &format!(
                "    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n        let a: i16;\n        let b: i16;\n        a = {value};\n        b = 3;\n        self.m = a + b;\n    }}"
            ),
        );
        assert_fold_offered_only(&src);
    }
    // A `self` field in a tree a Sim runs is the stack object's, whose read may fault.
    assert_fold_offered_only(&object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, other: ObjectId) {\n        stack_obj = other;\n        let a: i16;\n        let b: i16;\n        a = 1 + self.n;\n        b = a * 2;\n        self.m = b;\n    }",
    ));
}

/// `src` has one `separate_let_init` finding, `MaybeIncorrect`, which `lint --fix` leaves.
fn assert_fold_offered_only(src: &str) {
    compile_bytes(src);
    let diags = lint(src);
    let found = of_rule(&diags, SEPARATE_LET_INIT);
    assert_eq!(found.len(), 1, "{diags:#?}");
    assert_eq!(
        found[0].fix.as_ref().map(|f| f.applicability),
        Some(Applicability::MaybeIncorrect),
        "{src}"
    );
    assert_eq!(fix(src), src);
}

#[test]
fn interleaved_declarations_fold_in_one_pass() {
    // Each declaration's assignment comes after the next declaration. Folding only part of
    // the first run would expose a new run on every pass; no run folds, and a second
    // `lint --fix` finds nothing (`fix` checks).
    let mut body = String::from("        let a0: i16;\n");
    for i in 0..10 {
        body += &format!("        let a{}: i16;\n        a{i} = {i};\n", i + 1);
    }
    body += "        a10 = 10;\n        self.m = a0 + a10;\n";
    let src = object(
        "",
        &format!("    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n{body}    }}"),
    );
    let fixed = fix(&src);
    assert!(
        of_rule(&lint(&fixed), SEPARATE_LET_INIT)
            .iter()
            .all(|d| d.fix.is_none()),
        "{fixed}"
    );
}

#[test]
fn the_lift_folds_its_slot_declarations() {
    let src = object(
        "",
        "    #[bhav(id = 4300, locals = 2)]\n    fn work(&mut self) {\n        raw {\n            local[0] := my.attr[0];\n            local[1] := local[0];\n            my.attr[1] := local[1];\n        }\n    }",
    );
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral, false);
        lacks(&lifted, &["let slot_0: i16;\n", "let slot_1: i16;\n"]);
    }
}

// ---- if_same_then_else ----

#[test]
fn twin_branches_are_reported_with_help_by_the_condition_s_purity() {
    let pure = object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        if self.n > 0 {\n            self.m = 1;\n        } else {\n            self.m = 1;\n        }\n    }",
    );
    let impure = object(
        "",
        "    #[bhav(id = 4300)]\n    fn ready(&mut self) -> bool {\n        self.n += 1;\n        return self.n > 2;\n    }\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) {\n        if self.ready() {\n            self.m = 1;\n        } else {\n            self.m = 1;\n        }\n    }",
    );
    let differs = object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        if self.n > 0 {\n            self.m = 1;\n        } else {\n            self.m = 2;\n        }\n    }",
    );
    let found = lint(&pure);
    let found = of_rule(&found, IF_SAME_THEN_ELSE);
    assert_eq!(found.len(), 1);
    assert!(found[0].fix.is_none(), "warning only: {:?}", found[0]);
    let impure_diags = lint(&impure);
    let found = of_rule(&impure_diags, IF_SAME_THEN_ELSE);
    assert_eq!(found.len(), 1, "{impure_diags:#?}");
    assert!(found[0].fix.is_none());
    assert_ne!(
        of_rule(&lint(&pure), IF_SAME_THEN_ELSE)[0].help,
        found[0].help,
        "the impure condition's help says the test must still run"
    );
    assert!(of_rule(&lint(&differs), IF_SAME_THEN_ELSE).is_empty());
    // A read of another object's cell may fault, so the test must still run.
    let faulting = object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        stack_obj = 0;\n        if stack_obj.attr[0] == 0 {\n            self.m = 1;\n        } else {\n            self.m = 1;\n        }\n    }",
    );
    let faulting = lint(&faulting);
    let faulting_help = &of_rule(&faulting, IF_SAME_THEN_ELSE)[0].help;
    assert_ne!(
        faulting_help,
        &of_rule(&lint(&pure), IF_SAME_THEN_ELSE)[0].help,
        "{faulting:#?}"
    );
    // A call's test runs for its effects: the help keeps it as `let _ = call;` (v2.22).
    assert!(
        found[0]
            .help
            .as_deref()
            .is_some_and(|h| h.contains("let _ = self.ready();")),
        "{found:#?}"
    );
    assert_ne!(faulting_help, &found[0].help, "{faulting:#?}");
    // `--fix` never touches it.
    assert_eq!(fix(&pure), pure);
}

#[test]
fn an_else_if_tail_is_its_own_if() {
    let src = object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        if self.n > 5 {\n            self.m = 2;\n        } else if self.n > 0 {\n            self.m = 1;\n        } else {\n            self.m = 1;\n        }\n    }",
    );
    let diags = lint(&src);
    let found = of_rule(&diags, IF_SAME_THEN_ELSE);
    assert_eq!(found.len(), 1, "{diags:#?}");
    assert_eq!(
        found[0].line, 26,
        "the `else if` tail, not the head: {found:#?}"
    );
}

#[test]
fn a_condition_with_a_block_of_its_own_is_not_scanned() {
    // The inner `if`'s twin blocks are not the statement's branches, which differ.
    let src = object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        if if self.n > 0 { 1 } else { 1 } == 1 {\n            self.m = 1;\n        } else {\n            self.m = 2;\n        }\n    }",
    );
    compile_bytes(&src);
    let diags = lint(&src);
    assert!(of_rule(&diags, IF_SAME_THEN_ELSE).is_empty(), "{diags:#?}");
}

/// A tree whose test node `test` sends both exits to the same return, as the lift writes it
/// (`if <cond> { return; } else { return; }`), after a node nothing reaches. The dead node
/// leaves the behavioral lift's tree `Equivalent`, not `Identical`, so a collapse keeps its
/// verdict. A test ending the tree leaves its result as the tree's last result, which only
/// the strict relation observes (a caller's pop copies it into a person's last-action
/// flags, which no gameplay path reads): the strict lift keeps any such twin branch.
fn twin_returns(test: &str) -> String {
    object(
        "",
        &format!(
            "    #[bhav(id = 4300)]\n    fn ready(&mut self) -> bool {{\n        self.n += 1;\n        return self.n > 2;\n    }}\n\n    #[bhav(id = 4301)]\n    fn check(&mut self) -> bool {{\n        raw {{\n            @n0: expr(my.attr[1] := 1) -> true: @n1, false: @n1;\n            @n1: {test} -> true: true, false: true;\n            @n2: expr(my.attr[1] := 2) -> true: true, false: true;\n        }}\n        return true;\n    }}"
        ),
    )
}

#[test]
fn the_behavioral_lift_collapses_a_proven_twin_branch_and_the_strict_lift_keeps_it() {
    let src = twin_returns("expr(my.attr[0] == my.attr[0])");
    let strict = lift(&src, false, false);
    assert!(tree(&strict, 4301).contains("} else {"), "{strict}");
    let behavioral = lift(&src, true, false);
    let check = tree(&behavioral, 4301);
    assert!(!check.contains("if "), "{behavioral}");
    // The twin `return;`s ended the void body: the statement goes whole.
    assert!(
        check.trim_end().ends_with("self.attr_1 = 1;"),
        "{behavioral}"
    );
}

#[test]
fn the_behavioral_lift_collapses_a_twin_branch_whose_test_ends_the_tree_with_its_result() {
    let src = twin_returns("expr(my.attr[0] > 0)");
    let strict = lift(&src, false, false);
    assert!(tree(&strict, 4301).contains("} else {"), "{strict}");
    let behavioral = lift(&src, true, false);
    let check = tree(&behavioral, 4301);
    assert!(!check.contains("if "), "{behavioral}");
    assert!(
        check.trim_end().ends_with("self.attr_1 = 1;"),
        "{behavioral}"
    );
}

/// The call still runs. Since v2.33 the behavioral lift writes a call into the argless 4300
/// argless, and polish spells the twin branch `let _ = self.ready();` (both of the call's
/// exits reach the same end), which builds the same nodes as the `if`.
#[test]
fn the_behavioral_lift_keeps_a_twin_branch_whose_condition_calls() {
    let behavioral = lift(&twin_returns("call 4300()"), true, false);
    let check = tree(&behavioral, 4301);
    assert!(
        check.contains("} else {") || check.contains("let _ = self.ready();"),
        "{behavioral}"
    );
}

// ---- always_returns_const ----

const ALWAYS_TRUE: &str = "    #[bhav(id = 4300)]\n    fn tick(&mut self) -> bool {\n        if self.n > 3 {\n            self.m = 1;\n            return true;\n        }\n        self.n += 1;\n        return true;\n    }\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) {\n        self.tick()?;\n        let _ = self.tick();\n        self.m += 2;\n    }";

#[test]
fn an_always_true_tree_the_file_calls_is_reported() {
    let src = object("", ALWAYS_TRUE);
    let diags = lint(&src);
    let found = of_rule(&diags, ALWAYS_RETURNS_CONST);
    assert_eq!(found.len(), 1, "{diags:#?}");
    assert!(
        found[0].message.contains("`tick` returns `true`"),
        "{found:#?}"
    );
    assert!(found[0].fix.is_none());
    assert_eq!(fix(&src), src, "no fix");
}

#[test]
fn always_returns_const_leaves_trees_nothing_calls_named_by_raw_or_with_another_exit() {
    for members in [
        // Nothing in the file calls it: the engine or an interaction may.
        "    #[bhav(id = 4300)]\n    fn entry(&mut self) -> bool {\n        self.n += 1;\n        return true;\n    }",
        // A `raw { }` block names it.
        "    #[bhav(id = 4300)]\n    fn tick(&mut self) -> bool {\n        self.n += 1;\n        return true;\n    }\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) {\n        self.tick()?;\n        raw {\n            call tick() -> true: true, false: false;\n        }\n    }",
        // It can return false.
        "    #[bhav(id = 4300)]\n    fn tick(&mut self) -> bool {\n        if self.n > 3 {\n            return false;\n        }\n        return true;\n    }\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) {\n        self.tick()?;\n    }",
        // A `?` inside it may exit with false.
        "    #[bhav(id = 4299)]\n    fn inner(&mut self) -> bool {\n        return self.n > 0;\n    }\n\n    #[bhav(id = 4300)]\n    fn tick(&mut self) -> bool {\n        self.inner()?;\n        return true;\n    }\n\n    #[bhav(id = 4301)]\n    fn work(&mut self) {\n        self.tick()?;\n    }",
    ] {
        let src = object("", members);
        let diags = lint(&src);
        assert!(
            of_rule(&diags, ALWAYS_RETURNS_CONST).is_empty(),
            "{members}\n{diags:#?}"
        );
    }
}

/// [`ALWAYS_TRUE`] with every call's result discarded (`let _ = self.tick();`).
fn always_true_discarded() -> String {
    object(
        "",
        &ALWAYS_TRUE.replace("self.tick()?;", "let _ = self.tick();"),
    )
}

#[test]
fn the_behavioral_lift_makes_a_closed_always_true_tree_void() {
    let lifted = lift(&always_true_discarded(), true, true);
    let tick = tree(&lifted, 4300);
    lacks(tick, &["-> bool", "return true;"]);
    let work = tree(&lifted, 4301);
    assert!(!work.contains("let _ ="), "{lifted}");
    assert_eq!(work.matches("self.tick();").count(), 2, "{lifted}");
}

#[test]
fn a_try_caller_drops_the_dead_try_only_in_a_behavioral_lift() {
    // The tree never returns false, and v3.1 Wave 2B's behavioral checker knows it (a call
    // of a private tree with no edge to `false` has one outcome), so the `?` goes and the
    // tree is void. A strict lift keeps the caller's bytes: the `?` stays.
    let lifted = lift(&object("", ALWAYS_TRUE), true, true);
    assert!(!tree(&lifted, 4300).contains("-> bool"), "{lifted}");
    assert!(!tree(&lifted, 4301).contains("self.tick()?;"), "{lifted}");
    assert!(tree(&lifted, 4301).contains("self.tick();"), "{lifted}");
    let strict = lift(&object("", ALWAYS_TRUE), false, true);
    assert!(tree(&strict, 4300).contains("-> bool"), "{strict}");
    assert!(tree(&strict, 4301).contains("self.tick()?;"), "{strict}");
}

#[test]
fn the_void_rewrite_holds_in_every_mode() {
    // `prefer_void_fn` builds the same bytes, so it needs neither the behavioral mode nor an
    // audit of the libraries: whatever runs the tree still sees `true` where its body ends.
    let src = always_true_discarded();
    for (behavioral, audited) in [(true, false), (false, true), (false, false)] {
        let lifted = lift(&src, behavioral, audited);
        assert!(
            !tree(&lifted, 4300).contains("-> bool"),
            "behavioral={behavioral} audited={audited}\n{lifted}"
        );
    }
}

#[test]
fn the_void_rewrite_holds_for_a_tree_a_string_table_names() {
    // Run Tree By Name reads whichever table its caller names, not only 303: the void tree
    // builds the same bytes, so a caller running it by name still sees `true`.
    let src = object(
        "",
        &format!(
            "    #[strings(id = 304, label = \"Synth Names\")]\n    const NAMES: &[&str] = &[\"tick\"];\n\n{}",
            ALWAYS_TRUE
                .replace("self.tick()?;", "let _ = self.tick();")
                .replace("#[bhav(id = 4300)]", "#[bhav(id = 4300, label = \"tick\")]")
        ),
    );
    let lifted = lift(&src, true, true);
    assert!(!tree(&lifted, 4300).contains("-> bool"), "{lifted}");
}

#[test]
fn the_void_rewrite_never_touches_an_entry_tree() {
    // The interaction's test tree is the engine's to run: it keeps `-> bool` though it
    // always returns true and nothing in the file calls it.
    let src = with_hooks(
        &object(
            "",
            "    #[interaction(\"Use\", autonomy = 10, guard = Self::can_interaction_use)]\n    fn interaction_use(&mut self, sim: &mut Sim) {\n        self.n += 1;\n    }\n\n    fn can_interaction_use(&self, sim: &Sim) -> bool {\n        true\n    }",
        ),
        "    fn run(&mut self) {\n        loop {\n            sleep(1);\n        }\n    }",
    );
    let lifted = lift(&src, true, true);
    assert!(lifted.contains("fn can_use(&self) -> bool {"), "{lifted}");
}

// ---- if expressions ----

#[test]
fn an_if_assigned_to_a_place_writes_each_branch_in_place() {
    let expr = object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        let k: i16 = self.n;\n        self.m = if k > 5 { 2 } else if k > 0 { 1 } else { 0 };\n        self.n += if self.m == 2 { 10 } else { 20 };\n    }",
    );
    let stmt = object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        let k: i16 = self.n;\n        if k > 5 {\n            self.m = 2;\n        } else if k > 0 {\n            self.m = 1;\n        } else {\n            self.m = 0;\n        }\n        if self.m == 2 {\n            self.n += 10;\n        } else {\n            self.n += 20;\n        }\n    }",
    );
    assert_eq!(
        compile_bytes(&expr),
        compile_bytes(&stmt),
        "no temporary, the same bytes"
    );
}

#[test]
fn an_if_assigned_where_the_copy_is_observable_keeps_its_temporary() {
    for members in [
        // A Global 34 read: an earlier Expression's pointer would retarget the store.
        "    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim, world: &World) {\n        sim.motive.hunger += if temp[0] == 0 { global[34] } else { 1 };\n    }",
        // A fixed frame.
        "    #[bhav(id = 4300, kind = 4, args = 1, node_order = [0, 1, 2, 3])]\n    fn work(&mut self) {\n        self.m += if temp[0] == 0 { 2 } else { 3 };\n    }",
        // The condition may move the stack object.
        "    fn move_cursor(&self) -> bool {\n        stack_obj = self;\n        return true;\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&self, sim: &mut Sim, other: ObjectId) {\n        stack_obj = other;\n        stack_obj.attr[0] = if self.move_cursor() == true { 2 } else { 3 };\n    }",
        // The index is a temp the condition may set.
        "    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim) {\n        sim.person[temp[1]] = if temp[0] == 0 { 2 } else { 3 };\n    }",
        // A numbered raw branch keeps the layout: the jump to node 5 must land where it did.
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        raw {\n            random(temp[2], 1) -> true: 5, false: 5;\n        }\n        let k: i16 = self.n;\n        self.m = if k == 0 { 20 } else { 30 };\n        self.n = 1;\n        self.n += 2;\n    }",
        // An object handle: the cursor tracking would see each branch's store.
        "    #[bhav(id = 4301)]\n    fn record(&self, runner: &mut Sim) {\n        temp[3] = stack_obj;\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&self, runner: &mut Sim, lot: &Lot) -> bool {\n        let entry = self;\n        let _ = SetToNext::all().step();\n        stack_obj = entry;\n        let picked: ObjectId;\n        picked = if runner.id != 0 { runner.id } else { self };\n        stack_obj = picked;\n        self.record(runner);\n        return temp[3] == entry;\n    }",
        // A store that may trap would leave the condition's result as the last result.
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        let k: i16 = self.n;\n        self.m /= if k == 0 { 1 } else { 0 };\n    }",
        // `self` is the stack object in a tree a Sim runs, and its store may fault.
        "    #[bhav(id = 4300)]\n    fn work(&mut self, sim: &mut Sim) {\n        let k: i16 = self.n;\n        self.m = if k == 0 { 1 } else { 2 };\n    }",
        // With no local, the bottom frame would be left with no word at all.
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.m = if self.n == 0 { 1 } else { 2 };\n    }",
    ] {
        let src = object("", members);
        compile_bytes(&src);
        let air = expand_air(&src);
        assert!(air.contains("__ifv"), "{members}\n{air}");
    }
}

#[test]
fn an_if_assigned_to_a_local_and_a_let_need_no_temporary() {
    let src = object(
        "",
        "    #[bhav(id = 4300, locals = 2)]\n    fn work(&mut self) {\n        let a: i16 = if self.n > 0 { 3 } else { 4 };\n        let b: i16;\n        b = if a > 3 { a } else if self.m > 0 { 1 } else { 2 };\n        self.m = a + b;\n    }",
    );
    // The bytes of the statements that store each branch.
    let stmt = object(
        "",
        "    #[bhav(id = 4300, locals = 2)]\n    fn work(&mut self) {\n        let a: i16;\n        if self.n > 0 {\n            a = 3;\n        } else {\n            a = 4;\n        }\n        let b: i16;\n        if a > 3 {\n            b = a;\n        } else if self.m > 0 {\n            b = 1;\n        } else {\n            b = 2;\n        }\n        self.m = a + b;\n    }",
    );
    assert_eq!(compile_bytes(&src), compile_bytes(&stmt));
    let diags = lint(&src);
    assert!(
        diags
            .iter()
            .all(|d| is_advisory_rule(d.rule) || d.rule == SEPARATE_LET_INIT),
        "{diags:#?}"
    );
}

#[test]
fn if_expression_checks_are_kept() {
    // A missing `else`.
    let err = compile_err(&object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.m = if self.n > 0 { 1 };\n    }",
    ));
    assert!(err.contains("else"), "{err}");
    // A branch of another type.
    let err = compile_err(&object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.m = if self.n > 0 { 1 } else { true };\n    }",
    ));
    assert!(!err.is_empty());
    // A branch reading a local before it is set.
    let err = compile_err(&object(
        "",
        "    #[bhav(id = 4300, locals = 2)]\n    fn work(&mut self) {\n        let a: i16;\n        let b: i16;\n        b = if self.n > 0 { a } else { 1 };\n        self.m = b;\n    }",
    ));
    assert!(err.contains('a'), "{err}");
    // A local assigned from an `if` is set on every path.
    compile_bytes(&object(
        "",
        "    #[bhav(id = 4300, locals = 1)]\n    fn work(&mut self) {\n        let a: i16;\n        a = if self.n > 0 { 1 } else { 2 };\n        self.m = a;\n    }",
    ));
}

#[test]
fn if_expressions_format_and_round_trip() {
    let src = object(
        "",
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.m = if self.n > 5 { 2 } else if self.n > 0 { 1 } else { 0 };\n        self.n -= if self.m == 2 { 1 } else { 0 };\n    }",
    );
    let formatted = format_v2_source(&src).expect("fmt");
    assert!(is_v2_formatted(&formatted).expect("is formatted"));
    assert_eq!(format_v2_source(&formatted).expect("fmt again"), formatted);
    assert_eq!(compile_bytes(&src), compile_bytes(&formatted));
}
