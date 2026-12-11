//! v3.3 Wave 7F: a binding's initialization and the compound assignments after it written as
//! one expression ([`proposed_arith_folds`]), an arithmetic binding moved into its one use
//! ([`inline_fixes`]) and the pure initializations between `stack_obj = 0;` and a step loop
//! moved above it ([`walk_commute_fixes`]). The ladder keeps a fold only where the object
//! builds the same bytes, and the other two where the tree's proof holds; these pin what the
//! passes propose.

use super::super::arith_lets::{
    inline_fixes, proposed_arith_folds, raw_cursor_uses, walk_commute_fixes,
};
use super::*;

/// An object whose tree 4300 has `body` (at the tree body's indent, 8 spaces).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n    c: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_7F00;\n}}\n\nimpl A {{\n    #[bcon(id = 4097, label = \"Tuning\")]\n    mod Tuning {{\n        const E0: i16 = 7;\n    }}\n\n    #[bhav(id = 4300)]\n    fn f(&mut self) -> bool {{\n{body}    }}\n}}\n"
    )
}

/// The tree body of `text` (its lines between the `fn f` line and the tree's `}`).
fn body_of(text: &str) -> String {
    let start = text.find("fn f(&mut self) -> bool {\n").expect("tree") + 26;
    let end = text[start..].find("\n    }\n}\n").expect("end") + start + 1;
    text[start..end].to_owned()
}

fn bytes(text: &str) -> Vec<u8> {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .iff_bytes
}

/// `object(body)` with each proposed fold applied.
fn folded(body: &str) -> String {
    let text = object(body);
    let rewrites: Vec<Rewrite> = proposed_arith_folds(&text)
        .into_iter()
        .map(|f| f.rewrite)
        .collect();
    apply_rewrites(&text, &rewrites)
}

/// Asserts `object(body)` folds to `object(want)` and both build the same bytes.
fn folds_to(body: &str, want: &str) {
    let after = folded(body);
    assert_eq!(body_of(&after), want, "\n{after}");
    assert!(
        bytes(&object(body)) == bytes(&after),
        "the fold builds other bytes:\n{after}"
    );
}

/// `text` with every fix of `fixes` applied.
fn with_fixes(text: &str, fixes: &[sims_antics_lint::LintFix]) -> String {
    let refs: Vec<&sims_antics_lint::LintFix> = fixes.iter().collect();
    sims_antics_lint::apply_fix_plan_raw(text, &refs)
        .expect("fixes apply")
        .source
}

#[test]
fn a_chain_folds_into_its_let_parenthesized_where_rust_reads_it_otherwise() {
    folds_to(
        "        let mut x = self.a;
        x += self.b;
        x *= 3;
        self.c = x;
        true
",
        "        let x = (self.a + self.b) * 3;
        self.c = x;
        true
",
    );
    folds_to(
        "        let mut x: i16 = 60;
        x -= self.a;
        x /= Tuning::E0;
        x -= 1;
        self.c = x;
        true
",
        "        let x = (60 - self.a) / Tuning::E0 - 1;
        self.c = x;
        true
",
    );
}

#[test]
fn a_bitwise_operator_after_arithmetic_is_parenthesized() {
    folds_to(
        "        let mut x = self.a;
        x += 2;
        x &= 7;
        self.c = x;
        true
",
        "        let x = (self.a + 2) & 7;
        self.c = x;
        true
",
    );
}

#[test]
fn an_assignment_and_its_compound_assignments_fold() {
    folds_to(
        "        self.c = self.a;
        self.c += 2;
        self.c *= 3;
        true
",
        "        self.c = (self.a + 2) * 3;
        true
",
    );
}

#[test]
fn a_binding_written_again_keeps_its_mut() {
    folds_to(
        "        let mut x = self.a;
        x += 1;
        self.c = x;
        x = 3;
        self.b = x;
        true
",
        "        let mut x = self.a + 1;
        self.c = x;
        x = 3;
        self.b = x;
        true
",
    );
}

#[test]
fn an_operand_naming_the_binding_or_a_call_ends_the_fold() {
    for body in [
        "        let mut x = self.a;
        x += x;
        self.c = x;
        true
",
        // A draw takes one `+`/`-` offset since v3.3 Wave 9C-2 (`wave9c2_late_forms`), and
        // still nothing else.
        "        let mut x = random(4);
        x *= 2;
        self.c = x;
        true
",
        "        self.c = self.a;
        self.c += self.b;
        true
",
    ] {
        assert_eq!(body_of(&folded(body)), body);
    }
}

#[test]
fn an_i16_annotation_goes_with_a_fallback_keeping_it() {
    let text = object(
        "        let mut x: i16 = 4;
        x -= self.a;
        self.c = x;
        true
",
    );
    let folds = proposed_arith_folds(&text);
    let [fold] = folds.as_slice() else {
        panic!("{folds:?}");
    };
    assert_eq!(fold.rewrite.text, "let x = 4 - self.a;");
    assert_eq!(
        fold.annotated.as_ref().map(|r| r.text.as_str()),
        Some("let x: i16 = 4 - self.a;")
    );
}

#[test]
fn a_binding_used_once_right_after_it_moves_into_its_use() {
    let text = object(
        "        let x = 60 - self.a;
        self.c = x;
        true
",
    );
    let after = with_fixes(&text, &inline_fixes(&text));
    assert_eq!(
        body_of(&after),
        "        self.c = 60 - self.a;\n        true\n"
    );
    bytes(&after);
    // A binding read again stays.
    let text = object(
        "        let x = 60 - self.a;
        self.c = x;
        self.b = x;
        true
",
    );
    assert!(inline_fixes(&text).is_empty());
}

#[test]
fn an_option_tree_returns_the_value_itself() {
    let text = object("        true\n").replace(
        "    #[bhav(id = 4300)]",
        "    #[bhav(id = 4301)]\n    #[ret(temp = 0)] fn g(&self) -> Option<i16> {\n        if self.a >= 4 {\n            return None;\n        }\n        let x: i16 = 4 - self.a;\n        Some(x)\n    }\n\n    #[bhav(id = 4300)]",
    );
    let after = with_fixes(&text, &inline_fixes(&text));
    assert!(
        after.contains("        }\n        Some(4 - self.a)\n    }\n"),
        "{after}"
    );
    bytes(&after);
}

/// `object(body)` with tree 4300 taking the lot, as a `SetToNext` step asks.
fn lot_object(body: &str) -> String {
    object(body).replace(
        "fn f(&mut self) -> bool {",
        "fn f(&mut self, lot: &Lot) -> bool {",
    )
}

#[test]
fn pure_inits_move_above_the_cursor_reset_where_the_loop_becomes_a_walk() {
    let body = "        stack_obj = 0;
        let mut n = 0;
        let m: i16 = -1;
        while SetToNext::person().step() {
            n += 1;
        }
        self.c = n + m;
        true
";
    let text = lot_object(body);
    let after = with_fixes(&text, &walk_commute_fixes(&text));
    assert_eq!(
        after,
        lot_object(
            "        let mut n = 0;
        let m: i16 = -1;
        stack_obj = 0;
        while SetToNext::person().step() {
            n += 1;
        }
        self.c = n + m;
        true
"
        )
    );
    bytes(&after);
    // The walk the commute is for.
    assert!(
        sims_antics_lint::lint_v2_cursor_walks(&after, "decompiled.antics")
            .expect("lints")
            .iter()
            .any(|d| d.rule == sims_antics_lint::CURSOR_WALK)
    );
    // An init reading the object stays below the reset, and so does one before a loop the
    // walk rule leaves (its body moves the cursor).
    for body in [
        "        stack_obj = 0;
        let n = self.a;
        while SetToNext::person().step() {
            self.c += n;
        }
        true
",
        "        stack_obj = 0;
        let n = 1;
        while SetToNext::person().step() {
            stack_obj = 0;
            self.c += n;
        }
        true
",
    ] {
        assert!(walk_commute_fixes(&lot_object(body)).is_empty(), "{body}");
    }
}

#[test]
fn negative_operands_fold_left_to_right() {
    folds_to(
        "        let mut x = self.a;
        x /= -3;
        x /= 2;
        x -= -4;
        self.c = x;
        true
",
        "        let x = self.a / -3 / 2 - -4;
        self.c = x;
        true
",
    );
}

#[test]
fn a_binding_a_raw_block_may_read_stays() {
    for raw in ["temp[0] := __v_x_0;", "temp[0] := local[0];"] {
        let text = object(&format!(
            "        let x = 60 - self.a;
        self.c = x;
        raw {{
            {raw}
        }}
        true
"
        ));
        assert!(inline_fixes(&text).is_empty(), "{text}");
    }
}

#[test]
fn a_labelled_loop_commutes_too() {
    let body = "        stack_obj = 0;
        let mut n = 0;
        'scan: while SetToNext::person().step() {
            n += 1;
            if n > 3 {
                break 'scan;
            }
        }
        self.c = n;
        true
";
    let text = lot_object(body);
    let after = with_fixes(&text, &walk_commute_fixes(&text));
    assert!(
        after.contains("        let mut n = 0;\n        stack_obj = 0;\n        'scan: while"),
        "{after}"
    );
    assert!(
        sims_antics_lint::lint_v2_cursor_walks(&after, "decompiled.antics")
            .expect("lints")
            .iter()
            .any(|d| d.rule == sims_antics_lint::CURSOR_WALK)
    );
}

#[test]
fn a_commute_that_moves_later_text_is_matched_to_its_own_walk() {
    // The first commute drops a blank line, shifting the second loop's walk; the first loop
    // moves the cursor in its body, so only the second commute is kept.
    let body = "        stack_obj = 0;

        let mut n = 0;
        while SetToNext::person().step() {
            stack_obj = 0;
            n += 1;
        }
        stack_obj = 0;
        let mut m = 0;
        while SetToNext::person().step() {
            m += 1;
        }
        self.c = n + m;
        true
";
    let text = lot_object(body);
    let fixes = walk_commute_fixes(&text);
    assert_eq!(fixes.len(), 1, "{fixes:?}");
    let after = with_fixes(&text, &fixes);
    assert!(
        after.contains("        let mut m = 0;\n        stack_obj = 0;\n        while"),
        "{after}"
    );
    assert!(
        after.contains("        stack_obj = 0;\n\n        let mut n = 0;\n"),
        "{after}"
    );
}

#[test]
fn the_ladder_folds_in_both_modes_and_inlines_only_in_behavioral() {
    let source = object(
        "        let x = 60 - self.a;
        self.c = x;
        let mut y = self.a;
        y += self.b;
        y *= 3;
        self.b = y;
        self.c > y
",
    );
    let strict = lift_source_with(&source, &DecompileV2Options::default());
    let behavioral = lift_source_with(
        &source,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    );
    for lifted in [&strict, &behavioral] {
        assert!(
            lifted.contains("= (self.attr_0 + self.attr_1) * 3;"),
            "{lifted}"
        );
        assert!(!lifted.contains(" += "), "{lifted}");
    }
    // The lift names the fields by their index.
    assert!(
        behavioral.contains("self.attr_2 = 60 - self.attr_0;"),
        "{behavioral}"
    );
    assert!(
        !strict.contains("self.attr_2 = 60 - self.attr_0;"),
        "{strict}"
    );
}

#[test]
fn raw_cursor_uses_count_unsafe_blocks_and_bare_cursor_words() {
    let text = "    #[stack_obj] obj: Object\n        unsafe {\n            stack_obj = sim.id;\n        }\n        let a = obj.stack_obj;\n        let b = Self::stack_obj_x;\n        let c = unsafe { stack_obj };\n";
    assert_eq!(raw_cursor_uses(text), (2, 2));
}
