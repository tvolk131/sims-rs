//! `.antics` v2.7 Step 4A: the lint walks labelled blocks (`'b: { .. }`) and labelled jumps
//! (`break 'l;`, `continue 'l;`) as #532 builds them, and `unused_label` reports a loop or
//! block label that no jump names.
//!
//! Every fixture here is synthetic (GUIDs in the clean-room 0x7E00_xxxx range). See
//! `docs/decisions/20261129-antics-v2-7-label-lint.md`.

use crate::v2_helpers::compile_each;
use crate::v2_helpers::{of, position};
use sims_antics::v2::PackResolverConfig;
use sims_antics_lint::LintDiagnostic;

const UNUSED_LABEL: &str = "unused_label";

/// A synthetic object holding `members` (and a tree using its states, so that
/// `unused_decl` speaks only of locals).
fn obj(members: &str) -> String {
    format!(
        "struct SynthProbe {{\n    n: i16,\n    m: i16,\n    busy: Mutex<()>,\n}}\n\nimpl Default for SynthProbe {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthProbe {{\n    const NAME: &str = \"Synth Probe\";\n    const GUID: u32 = 0x7E00_0880;\n    const PRICE: u16 = 1;\n}}\n\nimpl SynthProbe {{\n    #[bhav] fn uses(&mut self) {{\n        if self.busy.is_locked() {{\n            self.n = self.m;\n        }}\n    }}\n\n{members}\n}}\n"
    )
}

/// `#[bhav] fn probe` with a Sim argument (`sim`), running `body`.
fn sim_probe(body: &str) -> String {
    obj(&format!(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {{\n{body}\n    }}"
    ))
}

/// `#[bhav] fn probe` running `body`.
fn tree(body: &str) -> String {
    obj(&format!(
        "    #[bhav] fn probe(&mut self) {{\n{body}\n    }}"
    ))
}

/// [`tree`] whose `probe` reads the lot (`lot: &Lot`).
fn lot_tree(body: &str) -> String {
    obj(&format!(
        "    #[bhav] fn probe(&mut self, lot: &Lot) {{\n{body}\n    }}"
    ))
}

/// Asserts `source` builds and has no finding of `rule`.
fn none(source: &str, rule: &str) {
    compile_each(source);
    let found = of(source, rule);
    assert!(
        found.is_empty(),
        "unexpected {rule} in\n{source}\n{found:#?}"
    );
}

/// Asserts `source` builds (or fails compilation for `uninitialized_local_read`) and has exactly
/// one finding of `rule`, at the first `needle`.
fn one(source: &str, rule: &str, needle: &str) -> LintDiagnostic {
    if rule == "uninitialized_local_read" {
        assert!(
            sims_antics::compile_v2_source("probe.antics", source, &PackResolverConfig::default())
                .is_err(),
            "expected uninitialized_local_read compile error:\n{source}"
        );
    } else {
        compile_each(source);
    }
    let found = of(source, rule);
    assert_eq!(found.len(), 1, "{rule} in\n{source}\n{found:#?}");
    assert_eq!(
        (found[0].line, found[0].column),
        position(source, needle),
        "{source}\n{found:#?}"
    );
    found.into_iter().next().unwrap()
}

// --- the walks see inside `'b: { .. }` -------------------------------------------------------

#[test]
fn reads_and_writes_inside_a_labelled_block_count() {
    // #532's case: a `let` read only in a block, and a `let x: T;` every path of the block
    // assigns before the read after it.
    let source = tree(
        "        let y = 3;
        'c: {
            self.n = y;
            if self.m > 0 {
                break 'c;
            }
        }
        let x: i16;
        'b: {
            if self.n > 0 {
                x = 1;
                break 'b;
            }
            x = 2;
        }
        self.n = x;",
    );
    none(&source, "unused_decl");
    none(&source, "uninitialized_local_read");
}

#[test]
fn findings_inside_a_labelled_block_are_still_made() {
    let source = tree(
        "        'b: {
            let z = 1;
            if self.m > 0 {
                break 'b;
            }
        }",
    );
    one(&source, "unused_decl", "let z");
    let source = tree(
        "        let x: i16;
        'b: {
            self.n = x + 1;
            if self.m > 0 {
                break 'b;
            }
            x = 1;
        }
        self.m = x;",
    );
    one(&source, "uninitialized_local_read", "x + 1");
}

#[test]
fn a_raw_block_inside_a_labelled_block_is_linted() {
    let raw = "raw { local[0] := 7; }";
    let source = tree(&format!(
        "        'b: {{
            if self.m > 0 {{
                break 'b;
            }}
            {raw}
            self.n = local[0];
        }}"
    ));
    let d = one(&source, "manual_raw_has_builtin", raw);
    let help = d.help.unwrap_or_default();
    assert!(help.contains("`local[0] = 7;`"), "{help}");
    let rewritten = source.replacen(raw, "local[0] = 7;", 1);
    assert_eq!(compile_each(&rewritten), compile_each(&source));
    none(&rewritten, "manual_raw_has_builtin");
}

// --- flow -----------------------------------------------------------------------------------

#[test]
fn code_after_a_labelled_block_runs_when_a_jump_leaves_it() {
    // `break 'b;` goes on past the block, though every branch inside leaves the body.
    let source = tree(
        "        'b: {
            if self.m > 0 {
                break 'b;
            } else {
                return;
            }
        }
        self.n = 1;",
    );
    none(&source, "unreachable_code");
}

#[test]
fn code_after_a_labelled_block_that_always_leaves_is_unreachable() {
    let source = tree(
        "        'b: {
            if self.m > 0 {
                self.n = 2;
            }
            return;
        }
        self.n = 1;
        self.m = 1;",
    );
    let d = one(&source, "unreachable_code", "self.n = 1;");
    assert!(
        d.note
            .as_deref()
            .unwrap_or_default()
            .contains("every path through the labelled block"),
        "{d:#?}"
    );
    // And after `break 'b;` itself, inside the block.
    let source = tree(
        "        'b: {
            if self.m > 0 {
                break 'b;
            }
            self.m = 2;
            break 'b;
            self.n = 3;
        }
        self.n = 1;",
    );
    one(&source, "unreachable_code", "self.n = 3;");
    // And after `break 'outer;` in an inner loop.
    let source = tree(
        "        'outer: loop {
            idle(1);
            loop {
                break 'outer;
                self.n = 3;
            }
        }",
    );
    one(&source, "unreachable_code", "self.n = 3;");
}

#[test]
fn a_loop_left_by_a_labelled_jump_exits() {
    // `break 'outer;` in an inner loop leaves the outer one too (#530 reported it as never
    // exiting); the inner loop is left as well.
    let source = tree(
        "        'outer: loop {
            loop {
                if self.n > 3 {
                    break 'outer;
                }
                self.n += 1;
            }
        }",
    );
    none(&source, "unbounded_loop_without_yield");
    // `continue 'outer;` leaves the inner loop, which then exits.
    let source = tree(
        "        'outer: loop {
            idle(1);
            loop {
                if self.n > 3 {
                    continue 'outer;
                }
                self.n += 1;
            }
        }",
    );
    none(&source, "unbounded_loop_without_yield");
}

#[test]
fn a_loop_left_only_to_its_own_body_never_exits() {
    // `continue 'outer;` names the loop itself, and `break 'b;` a block inside it.
    let source = tree(
        "        'outer: loop {
            'inner: loop {
                if self.n > 3 {
                    continue 'outer;
                }
                break 'inner;
            }
        }",
    );
    one(&source, "unbounded_loop_without_yield", "loop {");
    let source = tree(
        "        loop {
            'b: {
                if self.n > 3 {
                    break 'b;
                }
                self.n += 1;
            }
        }",
    );
    one(&source, "unbounded_loop_without_yield", "loop {");
}

// --- unused_label ---------------------------------------------------------------------------

#[test]
fn an_unused_loop_label_is_reported_and_dropping_it_changes_no_byte() {
    for (labelled, plain) in [
        (
            "'l: loop {\n            idle(1);\n            if self.n > 2 {\n                break;\n            }\n        }",
            "loop {\n            idle(1);\n            if self.n > 2 {\n                break;\n            }\n        }",
        ),
        (
            "'l: while self.n < 9 {\n            self.n += 1;\n        }",
            "while self.n < 9 {\n            self.n += 1;\n        }",
        ),
        (
            "'l: for i in 0..3 {\n            self.n += i;\n        }",
            "for i in 0..3 {\n            self.n += i;\n        }",
        ),
        (
            "'l: for _ in 0..3 {\n            self.n += 1;\n        }",
            "for _ in 0..3 {\n            self.n += 1;\n        }",
        ),
        (
            "#[temp(2)] 'l: for i in 0..3 {\n            self.n += i;\n        }",
            "#[temp(2)] for i in 0..3 {\n            self.n += i;\n        }",
        ),
    ] {
        let source = tree(&format!("        {labelled}"));
        let d = one(&source, UNUSED_LABEL, "'l:");
        assert_eq!(d.message, "label `'l` is never used");
        assert!(
            d.help
                .as_deref()
                .unwrap_or_default()
                .contains("remove `'l: `"),
            "{d:#?}"
        );
        let unlabelled = tree(&format!("        {plain}"));
        assert_eq!(compile_each(&unlabelled), compile_each(&source), "{source}");
        none(&unlabelled, UNUSED_LABEL);
    }
}

#[test]
fn an_unused_block_label_proposes_unwrapping_only_when_safe() {
    let body = "self.n = 1;\n            self.m = 2;";
    let source = tree(&format!("        'b: {{\n            {body}\n        }}"));
    let d = one(&source, UNUSED_LABEL, "'b:");
    assert!(
        d.help
            .as_deref()
            .unwrap_or_default()
            .starts_with("unwrap the block"),
        "{d:#?}"
    );
    let unwrapped = tree(&format!("        {body}"));
    assert_eq!(compile_each(&unwrapped), compile_each(&source));
    // A block that scopes a binding: unwrapping is proposed only when it builds the same
    // bytes, and the help says the names stay in scope.
    for inner in [
        "let v = self.m;\n            self.n = v;",
        "const K: i16 = 1;\n            self.n = K;",
    ] {
        let source = tree(&format!(
            "        'b: {{\n            {inner}\n        }}\n        self.n += 1;"
        ));
        let help = block_help(&source);
        let unwrapped = tree(&format!("        {inner}\n        self.n += 1;"));
        if help.starts_with("unwrap the block") {
            assert!(help.ends_with("stays in scope after it"), "{help}");
            assert_eq!(compile_each(&unwrapped), compile_each(&source), "{inner}");
        } else {
            assert!(
                help.starts_with("the block ends the scope of what it declares"),
                "{help}"
            );
        }
    }
}

#[test]
fn a_label_named_by_any_nested_jump_is_used() {
    for body in [
        // In an `if`, a `match` arm, a guard's scope, an inner loop and an inner block.
        "'l: loop {\n            idle(1);\n            if self.n > 2 {\n                break 'l;\n            }\n        }",
        "'l: loop {\n            idle(1);\n            match self.n {\n                1 => {\n                    break 'l;\n                }\n                _ => {}\n            }\n        }",
        "'b: {\n            let Some(_g) = self.busy.try_lock() else {\n                return;\n            };\n            if self.n == 0 {\n                break 'b;\n            }\n            self.m = 5;\n        }",
        "'l: for i in 0..3 {\n            loop {\n                if self.n > i {\n                    continue 'l;\n                }\n                break;\n            }\n        }",
        "'l: for _ in 0..3 {\n            'b: {\n                if self.n > 1 {\n                    break 'l;\n                }\n                if self.m > 1 {\n                    break 'b;\n                }\n                self.n += 1;\n            }\n        }",
        "'l: while self.n < 9 {\n            self.n += 1;\n            let v = if self.m > 0 { self.m } else { break 'l; };\n            self.m = v;\n        }",
    ] {
        none(&tree(&format!("        {body}")), UNUSED_LABEL);
    }
    // Two sibling loops with the same label: each is judged by its own body.
    let source = tree(
        "        'l: loop {\n            idle(1);\n            break 'l;\n        }\n        'l: while self.n < 3 {\n            self.n += 1;\n        }",
    );
    one(&source, UNUSED_LABEL, "'l: while");
}

#[test]
fn unused_label_takes_an_allow_and_a_needless_one_is_stale() {
    let source = tree(
        "        // antics-lint: allow(unused_label)\n        'l: while self.n < 9 {\n            self.n += 1;\n        }",
    );
    none(&source, UNUSED_LABEL);
    none(&source, "stale_lint_allow");
    let source = tree(
        "        // antics-lint: allow(unused_label)\n        'l: while self.n < 9 {\n            self.n += 1;\n            if self.m > 0 {\n                break 'l;\n            }\n        }",
    );
    none(&source, UNUSED_LABEL);
    one(&source, "stale_lint_allow", "// antics-lint");
}

#[test]
fn a_bool_return_inside_a_labelled_block_folds_to_the_same_bytes() {
    // `return` inside `'b: { .. }` lowers as it does outside: the block holds no guard.
    let flagged = "if stack_obj.run_functional_with_icon(4) {
                return true;
            }
            return false;";
    let source = obj(&format!(
        "    #[bhav] fn probe(&mut self) -> bool {{\n        self.n = 1;
        'b: {{
            if self.m > 0 {{
                break 'b;
            }}
            {flagged}
        }}
        self.n = 2;
        return true;
    }}"
    ));
    let d = one(&source, "redundant_bool_return", "if stack_obj");
    let fixed = d.suggestion.expect("a suggestion");
    let rewritten = source.replacen(flagged, &fixed, 1);
    assert_eq!(
        compile_each(&rewritten),
        compile_each(&source),
        "{rewritten}"
    );
}

#[test]
fn a_label_on_a_loop_inside_a_labelled_block_is_judged_by_its_own_body() {
    // The block's label is used from inside the loop; the loop's own is not.
    let source = tree(
        "        'b: {
            'l: while self.n < 4 {
                if self.m > 0 {
                    break 'b;
                }
                self.n += 1;
            }
            self.m = 1;
        }",
    );
    one(&source, UNUSED_LABEL, "'l: while");
    // A `for ... else` loop named from its body is used (#532 refuses a jump in the `else`).
    let source = lot_tree(
        "        'l: for x in lot.objects() {
            if self.m > 0 {
                break 'l;
            }
            self.n += 1;
        } else {
            self.n = 0;
        }",
    );
    none(&source, UNUSED_LABEL);
}

// --- review round 1 ------------------------------------------------------------------------

/// `help` of the one `unused_label` finding at the first `'b:`.
fn block_help(source: &str) -> String {
    one(source, UNUSED_LABEL, "'b:").help.unwrap_or_default()
}

#[test]
fn a_block_that_drops_a_guard_is_never_proposed_for_unwrapping() {
    // Unwrapped, the `on_drop` closure would run after `self.m = 2;`, at the tree's end.
    let source = tree(
        "        'b: {
            let _c1 = on_drop(|| {
                self.m = 0;
            });
            self.n = 1;
        }
        self.m = 2;",
    );
    let help = block_help(&source);
    assert!(help.starts_with("the block drops its guard"), "{help}");
    let unwrapped = tree(
        "        let _c2 = on_drop(|| {
            self.m = 0;
        });
        self.n = 1;
        self.m = 2;",
    );
    assert_ne!(compile_each(&unwrapped), compile_each(&source));
}

#[test]
fn unwrapping_is_proposed_only_when_it_builds_the_same_bytes() {
    // Where it builds the same bytes, the help says to unwrap.
    let source = tree("        'b: {\n            self.n = 1;\n        }\n        self.m = 3;");
    let help = block_help(&source);
    assert!(help.starts_with("unwrap the block"), "{help}");
}

#[test]
fn a_same_spelled_label_in_a_nested_scope_hides_the_outer_one() {
    // The `break 'b;` in the `on_drop` closure names the block inside it: the outer `'b` is unused,
    // and every path through it returns.
    let source = tree(
        "        'b: {
            let _c3 = on_drop(|| {
                'b: {
                    break 'b;
                }
            });
            return;
        }
        self.m = 2;",
    );
    one(&source, UNUSED_LABEL, "'b: {");
    one(&source, "unreachable_code", "self.m = 2");
    // A `for` loop's `else` block may declare its own `'l`.
    let source = lot_tree(
        "        'l: for x in lot.objects() {
            self.n += 1;
        } else {
            'l: {
                break 'l;
            }
            self.m = 2;
        }",
    );
    one(&source, UNUSED_LABEL, "'l: for");
}

#[test]
fn an_on_drop_left_by_a_jump_writes_before_the_read_after_it() {
    let source = tree(
        "        let x: i16;
        'c: {
            let _c4 = on_drop(|| {
                x = 1;
            });
            break 'c;
        }
        self.n = x;",
    );
    none(&source, "uninitialized_local_read");
}

#[test]
fn code_after_a_jump_inside_a_block_is_only_unreachable() {
    let source = tree(
        "        let x: i16;
        'b: {
            break 'b;
            self.m = x;
        }
        x = 1;
        self.n = x;",
    );
    one(&source, "unreachable_code", "self.m = x");
    none(&source, "uninitialized_local_read");
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        'b: {\n            stack_obj = sim;\n            break 'b;\n            self.n = 1;\n        }\n        stack_obj = self;\n        self.m = 2;\n    }",
    );
    one(&source, "unreachable_code", "self.n = 1");
    none(&source, "stack_obj_clobber_after_self");
}

#[test]
fn an_unreachable_jump_does_not_exit_a_loop() {
    let source = tree(
        "        'outer: loop {
            'b: {
                break 'b;
                break 'outer;
            }
            self.n += 1;
        }",
    );
    one(&source, "unbounded_loop_without_yield", "loop {");
}

#[test]
fn a_cancellable_while_true_exits() {
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        while true cancel_on_abort {\n            self.n += 1;\n        }\n    }",
    );
    none(&source, "unbounded_loop_without_yield");
    none(&source, "while_true");
}

#[test]
fn deeply_nested_diverging_branches_lint_in_linear_time() {
    // Each `let` branch used to be searched twice per level (2^30 visits here).
    let depth = 30;
    let mut body = String::from("break 'b;");
    for k in 0..depth {
        body = format!("let x{k} = if self.m > {k} {{ {k} }} else {{\n{body}\n}};\nself.n = x{k};");
    }
    let source = tree(&format!(
        "        'b: {{\n{body}\n        }}\n        'l: loop {{\n{}\n        }}",
        body.replace("break 'b;", "return;")
    ));
    // (A search that visits each branch twice does not finish.)
    let found = of(&source, UNUSED_LABEL);
    assert_eq!(found.len(), 1, "{found:#?}");
}

// --- review round 2 ------------------------------------------------------------------------

#[test]
fn a_loop_label_a_nested_scope_spells_again_is_not_proposed_for_removal() {
    // The `on_drop` closure's `break 'l;` names its own block, yet lowering keeps the loop's label.
    let source = tree(
        "        'l: loop {
            let _c5 = on_drop(|| {
                'l: {
                    break 'l;
                }
                self.m = 3;
            });
            self.n = 1;
            break;
        }",
    );
    let help = one(&source, UNUSED_LABEL, "'l: loop")
        .help
        .unwrap_or_default();
    assert!(
        help.starts_with("a jump inside names a nested label"),
        "{help}"
    );
}

#[test]
fn a_block_that_declares_is_proposed_for_unwrapping_only_when_it_builds_the_same_bytes() {
    // The block ends the scope of the `y` that shadows an outer one: unwrapped, the read
    // after it names the inner `y`.
    let source = tree(
        "        let y = self.n + 1;\n        'b: {\n            let y = self.m;\n            self.n = y;\n        }\n        self.m = y;",
    );
    let help = block_help(&source);
    assert!(help.contains("did not build the same bytes"), "{help}");
    let unwrapped = tree(
        "        let y = self.n + 1;\n        let y = self.m;\n        self.n = y;\n        self.m = y;",
    );
    assert_ne!(compile_each(&unwrapped), compile_each(&source));
    // With nothing after it to take the word, it builds the same bytes, and the help says so.
    let source = tree(
        "        'b: {\n            let y = self.m;\n            self.n = y;\n        }\n        self.m = 3;",
    );
    let help = block_help(&source);
    assert!(help.starts_with("unwrap the block"), "{help}");
}

#[test]
fn a_raw_edge_keeps_the_code_after_a_leaving_statement_live() {
    // `-> true: 2` lands on the read past the `return`.
    let source = obj(
        "    #[bhav(keep_layout)] fn probe(&mut self) {\n        let x: i16;\n        raw { expr(temp[0] == 1) -> true: 2, false: true; }\n        return;\n        self.n = x;\n    }",
    );
    one(&source, "uninitialized_local_read", "x;");
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        stack_obj = sim;\n        raw { expr(temp[0] == 1) -> true: @there, false: true; }\n        'b: {\n            return;\n            raw { @there: temp[1] := 2; }\n        }\n        self.n = 1;\n    }",
    );
    one(&source, "stack_obj_clobber_after_self", "self.n = 1");
}

#[test]
fn an_on_drop_runs_when_its_scope_ends_not_where_it_stands() {
    let source = tree(
        "        let x: i16;
        'b: {
            let _c6 = on_drop(|| {
                x = 1;
            });
            self.n = x;
            break 'b;
        }",
    );
    one(&source, "uninitialized_local_read", "x;");
    // The closure runs after the restore.
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        stack_obj = sim;\n        'b: {\n            let _c7 = on_drop(|| {\n                self.n = 1;\n            });\n            stack_obj = self;\n            break 'b;\n        }\n    }",
    );
    none(&source, "stack_obj_clobber_after_self");
}

#[test]
fn a_clobber_in_a_block_goes_on_past_it() {
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        'b: {\n            stack_obj = sim;\n            break 'b;\n        }\n        self.n = 1;\n    }",
    );
    one(&source, "stack_obj_clobber_after_self", "self.n = 1");
}

#[test]
fn a_dead_jump_or_yield_counts_for_nothing() {
    // The dead `break 'b;` is reported. It still keeps the code after the block live for
    // `unreachable_code`: a block counts every `break` naming it, so that the check stays
    // linear in the nesting.
    let source = tree(
        "        'b: {
            return;
            break 'b;
        }
        self.n = 1;",
    );
    one(&source, "unreachable_code", "break 'b;");
    let source = tree(
        "        'l: loop {
            'b: {
                continue 'l;
                idle(1);
            }
        }",
    );
    one(&source, "unbounded_loop_without_yield", "loop {");
}

#[test]
fn a_match_on_a_dialog_needs_no_wildcard_to_leave() {
    let source = tree(
        "        let x: i16;
        'b: {
            match Dialog::yes_no(\"T\", \"M\").show() {
                Button1 => {
                    break 'b;
                }
                Button2 => {
                    break 'b;
                }
            }
            self.m = x;
        }
        x = 7;
        self.n = x;",
    );
    one(&source, "unreachable_code", "self.m = x");
    none(&source, "uninitialized_local_read");
}

// --- review round 3 ------------------------------------------------------------------------

#[test]
fn deeply_nested_blocks_lint_in_polynomial_time() {
    // Each block's "does it leave" used to search its body's live jumps, which asked the same
    // of each nested block again (2^40 here).
    let depth = 40;
    let mut body = String::from("return;");
    for k in (0..depth).rev() {
        body = format!("'b{k}: {{\n{body}\n}}");
    }
    let source = tree(&format!("        {body}\n        self.n = 1;"));
    let found = of(&source, UNUSED_LABEL);
    assert_eq!(found.len(), depth, "{found:#?}");
    one(&source, "unreachable_code", "self.n = 1");
}

#[test]
fn a_clobber_goes_on_past_a_block_only_on_its_straight_exit() {
    let sim = |body: &str| {
        obj(&format!(
            "    #[bhav] fn probe(&mut self, sim: &mut Sim) {{\n{body}\n    }}"
        ))
    };
    // The reassignment runs only on the path that returns (or leaves the outer loop).
    for body in [
        "        'b: {
            if temp[0] == 1 {
                break 'b;
            }
            stack_obj = sim;
            return;
        }
        self.n = 1;",
        "        'outer: loop {
            'b: {
                if temp[0] == 1 {
                    break 'b;
                }
                stack_obj = sim;
                break 'outer;
            }
            self.n = 1;
            break 'outer;
        }",
    ] {
        none(&sim(body), "stack_obj_clobber_after_self");
    }
    // An `on_drop` restoring the handle runs before the block's only exit.
    let source = sim("        let saved = stack_obj;
        'b: {
            let _c8 = on_drop(|| {
                stack_obj = saved;
            });
            stack_obj = sim;
            break 'b;
        }
        self.n = 1;");
    none(&source, "stack_obj_clobber_after_self");
    // An `on_drop` of the body runs after the reassignment: its `self` is the other object.
    let source = sim("        stack_obj = sim;
        let _c9 = on_drop(|| {
            self.n = 1;
        });");
    one(&source, "stack_obj_clobber_after_self", "self.n = 1");
}

#[test]
fn a_raw_edge_keeps_a_clobber_inside_a_block() {
    // The edge reaches `self` past the block without running its reassignment.
    let source = obj(
        "    #[bhav(keep_layout)] fn probe(&mut self, sim: &mut Sim) {\n        raw { expr(temp[0] == 1) -> true: @there, false: 2; }\n        'b: {\n            stack_obj = sim;\n            return;\n        }\n        raw { @there: temp[1] := 2; }\n        self.n = 1;\n    }",
    );
    none(&source, "stack_obj_clobber_after_self");
}

#[test]
fn a_guard_whose_every_path_leaves_leaves() {
    // Both arms of the `if let` leave: the read after it is dead, and the `on_drop` closure
    // runs on the `break 'b;` before the read after the block.
    let source = tree(
        "        let x: i16;
        'b: {
            let _c10 = on_drop(|| {
                x = 1;
            });
            if let Some(_g) = self.busy.try_lock() {
                break 'b;
            } else {
                break 'b;
            }
            self.m = x;
        }
        self.n = x;",
    );
    one(&source, "unreachable_code", "self.m = x");
    none(&source, "uninitialized_local_read");
}

#[test]
fn an_on_drop_that_runs_on_a_return_writes_nothing_read_after_it() {
    let source = tree(
        "        let x: i16;
        'b: {
            if temp[0] == 1 {
                let _c11 = on_drop(|| {
                    x = 1;
                });
                return;
            }
        }
        self.n = x;",
    );
    one(&source, "uninitialized_local_read", "x;");
}

#[test]
fn allowed_blocks_do_not_take_the_unwrap_budget() {
    let mut body = String::new();
    for k in 0..10 {
        body.push_str(&format!(
            "        'a{k}: {{ // antics-lint: allow(unused_label)\n            self.n = {k};\n        }}\n"
        ));
    }
    body.push_str("        'b: {\n            self.m = 1;\n        }");
    let source = tree(&body);
    let help = block_help(&source);
    assert!(help.starts_with("unwrap the block"), "{help}");
}

#[test]
fn an_on_drop_restores_with_the_handle_it_was_registered_with() {
    // The cleanup names the first `saved`, which holds this object's handle; the later
    // `let saved` shadows it only for what follows.
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        let saved = stack_obj;\n        let _c12 = on_drop(|| {\n            stack_obj = saved;\n            self.n = 1;\n        });\n        let saved = sim;\n        stack_obj = saved;\n    }",
    );
    none(&source, "stack_obj_clobber_after_self");
}

#[test]
fn an_on_drop_sees_a_handle_reassigned_after_it_was_registered() {
    // Unlike a shadowing `let`, an assignment changes the binding the closure names.
    let source = sim_probe(
        "        let mut saved = stack_obj;\n        let _g = on_drop(|| {\n            stack_obj = saved;\n            self.n = 2;\n        });\n        saved = sim;",
    );
    one(&source, "stack_obj_clobber_after_self", "self.n = 2");
}

#[test]
fn a_release_in_a_branch_runs_or_forgets_the_closure_on_that_path() {
    // `drop(g)` on a returning branch runs the closure there: its clobber reaches the `self`
    // after it.
    let source = sim_probe(
        "        let g = on_drop(|| {\n            stack_obj = sim;\n        });\n        if temp[0] == 1 {\n            drop(g);\n            self.n = 2;\n            return;\n        }",
    );
    one(&source, "stack_obj_clobber_after_self", "self.n = 2");
    // Every path forgets the closure: it never runs.
    let source = sim_probe(
        "        let g = on_drop(|| {\n            stack_obj = sim;\n            self.n = 1;\n        });\n        if temp[0] == 1 {\n            g.defuse();\n            return;\n        } else {\n            g.defuse();\n            return;\n        }",
    );
    none(&source, "stack_obj_clobber_after_self");
    // One path returns before the release: the closure runs there.
    let source = sim_probe(
        "        let g = on_drop(|| {\n            stack_obj = sim;\n            self.n = 1;\n        });\n        if temp[1] == 1 {\n            return;\n        }\n        if temp[0] == 1 {\n            g.defuse();\n            return;\n        } else {\n            g.defuse();\n            return;\n        }",
    );
    one(&source, "stack_obj_clobber_after_self", "self.n = 1");
}

#[test]
fn a_lock_scope_goes_on_with_the_pending_cleanups() {
    // A `drop(g)` in a lock's scope runs the closure before the `self` after it.
    let source = sim_probe(
        "        let g = on_drop(|| {\n            stack_obj = sim;\n        });\n        let Some(_l) = self.busy.try_lock() else {\n            return;\n        };\n        drop(g);\n        self.n = 2;",
    );
    one(&source, "stack_obj_clobber_after_self", "self.n = 2");
    // The cursor the lock's scope leaves is the one the closure runs with.
    let source = sim_probe(
        "        let _c = on_drop(|| {\n            self.n = 1;\n        });\n        let Some(_l) = self.busy.try_lock() else {\n            return;\n        };\n        stack_obj = sim;",
    );
    one(&source, "stack_obj_clobber_after_self", "self.n = 1");
    // A restore at the scope's end puts this object back first.
    let source = sim_probe(
        "        let _c = on_drop(|| {\n            self.n = 1;\n        });\n        let Some(_l) = self.busy.try_lock() else {\n            return;\n        };\n        stack_obj = sim;\n        stack_obj = self;",
    );
    none(&source, "stack_obj_clobber_after_self");
}

#[test]
fn an_on_drop_after_an_endless_loop_is_not_checked_in_the_loop_state() {
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        let _c13 = on_drop(|| {\n            self.n = 1;\n        });\n        stack_obj = sim;\n        loop {\n            idle(1);\n        }\n    }",
    );
    none(&source, "stack_obj_clobber_after_self");
}

#[test]
fn a_handle_store_on_a_returning_branch_does_not_reach_past_it() {
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        let mut saved = stack_obj;\n        'b: {\n            if temp[0] == 1 {\n                saved = sim;\n                return;\n            }\n        }\n        stack_obj = sim;\n        stack_obj = saved;\n        self.n = 1;\n    }",
    );
    none(&source, "stack_obj_clobber_after_self");
}

#[test]
fn a_cleanup_leaves_its_state_to_the_next_cleanup_and_past_a_block() {
    // Cleanups run last first: the later one clobbers before the earlier one's `self`.
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        let _c14 = on_drop(|| {\n            self.n = 1;\n        });\n        let _c15 = on_drop(|| {\n            stack_obj = sim;\n        });\n    }",
    );
    one(&source, "stack_obj_clobber_after_self", "self.n = 1");
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        'b: {\n            let _c16 = on_drop(|| {\n                stack_obj = sim;\n            });\n            break 'b;\n        }\n        self.n = 1;\n    }",
    );
    one(&source, "stack_obj_clobber_after_self", "self.n = 1");
}

#[test]
fn a_cleanup_on_a_locked_return_writes_nothing_read_after_it() {
    let source = tree(
        "        let x: i16;
        if temp[0] == 1 {
            let _c17 = on_drop(|| {
                x = 1;
            });
            let Some(_g) = self.busy.try_lock() else {
                return;
            };
            return;
        }
        self.n = x;",
    );
    one(&source, "uninitialized_local_read", "x;");
}

#[test]
fn many_sibling_blocks_are_each_reported() {
    let mut body = String::new();
    for k in 0..2000 {
        body.push_str(&format!("        'b{k}: {{}}\n"));
    }
    let source = tree(&body);
    assert_eq!(of(&source, UNUSED_LABEL).len(), 2000);
}

#[test]
fn a_handle_saved_before_a_break_reaches_past_the_loop() {
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        let saved: ObjectId;\n        loop {\n            saved = stack_obj;\n            break;\n        }\n        stack_obj = sim;\n        stack_obj = saved;\n        self.n = 1;\n    }",
    );
    none(&source, "stack_obj_clobber_after_self");
}

#[test]
fn cleanups_that_may_never_run_hand_no_state_to_each_other() {
    let source = obj(
        "    #[bhav] fn probe(&mut self, sim: &mut Sim) {\n        let _c18 = on_drop(|| {\n            self.n = 1;\n        });\n        let _c19 = on_drop(|| {\n            stack_obj = sim;\n        });\n        loop {\n            idle(1);\n        }\n    }",
    );
    none(&source, "stack_obj_clobber_after_self");
}

#[test]
fn a_tree_that_keeps_its_entry_object_has_no_clobber() {
    // A search makes lowering keep `self` in a saved entry object: `self` does not follow
    // `stack_obj`, with or without cleanups.
    for body in [
        "            stack_obj = sim;
            self.n = 1;",
        "            let _c20 = on_drop(|| {
                self.n = 1;
            });
            let _c21 = on_drop(|| {
                stack_obj = sim;
            });",
    ] {
        let source = obj(&format!(
            "    #[bhav] fn probe(&mut self, sim: &mut Sim, lot: &Lot) {{\n        if find_best_object(cook) {{\n{body}\n        }}\n    }}"
        ));
        none(&source, "stack_obj_clobber_after_self");
    }
}

#[test]
fn a_loop_own_break_does_not_keep_a_cleanup_write_on_a_return() {
    let source = tree(
        "        let x: i16;
        if temp[0] == 1 {
            let _c22 = on_drop(|| {
                x = 1;
            });
            let Some(_g) = self.busy.try_lock() else {
                return;
            };
            for _ in 0..1 {
                break;
            }
            return;
        }
        self.n = x;",
    );
    one(&source, "uninitialized_local_read", "x;");
}

#[test]
fn a_cleanup_shadowing_the_local_does_not_write_it() {
    let source = tree(
        "        let x: i16;
        's: {
            let Some(_g) = self.busy.try_lock() else {
                return;
            };
            let _c23 = on_drop(|| {
                let x = 1;
                self.n = x - 1;
            });
        }
        self.m = x;",
    );
    one(&source, "uninitialized_local_read", "x;");
}

#[test]
fn an_earlier_jump_out_keeps_a_cleanup_write() {
    // `break 'out;` leaves the block and runs its `on_drop` closure, though the statement that ends the
    // block's list only returns.
    let source = tree(
        "        let x: i16;
        'out: {
            let _c24 = on_drop(|| {
                x = 1;
            });
            if temp[0] == 1 {
                break 'out;
            }
            if temp[1] == 1 {
                while temp[1] == 1 {
                    break;
                }
                return;
            } else {
                return;
            }
        }
        self.n = x;",
    );
    none(&source, "uninitialized_local_read");
}

#[test]
fn a_shadowing_let_initializer_writes_the_outer_local() {
    // The initializer's diverging branch assigns the outer `x` before the new one binds.
    let source = tree(
        "        let x: i16;
        's: {
            let Some(_g) = self.busy.try_lock() else {
                return;
            };
            let _c25 = on_drop(|| {
                'c: {
                    let x = if temp[0] == 1 {
                        x = 1;
                        break 'c;
                    } else {
                        0
                    };
                    self.n = x - 1;
                }
            });
        }
        self.m = x;",
    );
    none(&source, "uninitialized_local_read");
}
