//! v3.3 Wave 9B-2: the forms the lift writes once a file's control flow is settled
//! ([`late_forms`](super::super::late_forms)): a boolean tail after an `if` that returns, the
//! `while let` over `find_best_object`, an in-place `x = if`, two `unsafe` blocks joined, and
//! the `else if` that repeats its `then`'s last `if`. These pin what each finder proposes and
//! what it leaves; the lift keeps a site only where its tree builds the same bytes (or, in a
//! behavioral lift, is proven to behave the same). All sources are synthetic.

use super::super::arith_lets::proposed_arith_folds;
use super::super::idioms::lint_counts_kept;
use super::super::late_forms::{
    assign_ifs, bool_tails, bool_tails_verbatim, disjoint, else_if_tails, find_loops, negated,
    sprite_runs, unsafe_pairs,
};
use super::super::raw_animates::worse_trees;
use super::*;

/// An object whose tree 4300 runs `body` (at the tree body's indent, 8 spaces).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_9B20;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self, sim: &mut Sim, lot: &Lot) -> bool {{\n{body}    }}\n}}\n"
    )
}

/// The tree body of `text` (its lines between the `fn f` line and the tree's `}`).
fn body_of(text: &str) -> String {
    let head = "fn f(&mut self, sim: &mut Sim, lot: &Lot) -> bool {\n";
    let start = text.find(head).expect("tree") + head.len();
    let end = text[start..].find("\n    }\n").expect("end") + start + 1;
    text[start..end].to_owned()
}

fn bytes(text: &str) -> Vec<u8> {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .iff_bytes
}

type Finder = fn(&str) -> Vec<Vec<Rewrite>>;

/// `object(body)` with every site `find` proposes, formatted.
fn rewritten(find: Finder, body: &str) -> (String, String) {
    let text = sims_antics::v2::fmt::format_v2_source_expanded(&object(body)).expect("fmt");
    let edits: Vec<Rewrite> = find(&text).into_iter().flatten().collect();
    let applied = apply_rewrites(&text, &edits);
    let after = sims_antics::v2::fmt::format_v2_source_expanded(&applied)
        .unwrap_or_else(|e| panic!("{e:?}\n{applied}"));
    (text, after)
}

/// Asserts `find` writes `object(body)` as `object(want)`, both building the same bytes.
#[track_caller]
fn writes(find: Finder, body: &str, want: &str) {
    let (text, after) = rewritten(find, body);
    assert_eq!(body_of(&after), want, "\n{after}");
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
}

/// Asserts `find` writes `object(body)` as `object(want)`, without asking for the same bytes
/// (a form the behavioral lift keeps only where the tree is proven).
#[track_caller]
fn proposes(find: Finder, body: &str, want: &str) {
    let (text, after) = rewritten(find, body);
    assert_eq!(body_of(&after), want, "\n{after}");
    bytes(&text);
    bytes(&after);
}

/// Asserts `find` proposes nothing for `object(body)`.
#[track_caller]
fn stays(find: Finder, body: &str) {
    let text = sims_antics::v2::fmt::format_v2_source_expanded(&object(body)).expect("fmt");
    assert!(
        find(&text).is_empty(),
        "proposed:\n{}",
        rewritten(find, body).1
    );
}

// ---- boolean tails ---------------------------------------------------------------------------

#[test]
fn one_simple_negation_or_none() {
    for (c, want) in [
        ("self.a == 1", Some("self.a != 1")),
        ("self.a != 1", Some("self.a == 1")),
        ("self.a < 1", Some("self.a >= 1")),
        ("self.a >= 1", Some("self.a < 1")),
        ("self.a > 1", Some("self.a <= 1")),
        ("self.a <= 1", Some("self.a > 1")),
        ("self.ready()", Some("!self.ready()")),
        ("!self.ready()", Some("self.ready()")),
        ("!(self.a < 1)", Some("self.a < 1")),
        // De Morgan, a group, a sum compared and a negative are no simple negation.
        ("self.a == 1 && self.b == 2", None),
        ("self.a == 1 || self.b == 2", None),
        ("!(self.a == 1 && self.b == 2)", None),
        ("(self.a == 1)", None),
        ("self.a + 1 < self.b", None),
        ("-self.a", None),
    ] {
        assert_eq!(negated(c).as_deref(), want, "{c}");
    }
}

#[test]
fn a_returned_true_before_a_tail_is_an_or() {
    writes(
        bool_tails,
        "        self.a = 1;
        if self.a == 2 {
            return true;
        }
        self.b == 3
",
        "        self.a = 1;
        self.a == 2 || self.b == 3
",
    );
}

#[test]
fn a_returned_false_before_a_tail_is_a_negated_and() {
    // A flipped comparison is another test instruction: kept where the tree is proven.
    proposes(
        bool_tails,
        "        self.a = 1;
        if self.a == 2 {
            return false;
        }
        self.b == 3
",
        "        self.a = 1;
        self.a != 2 && self.b == 3
",
    );
}

#[test]
fn a_negated_comparison_before_an_or_is_written_flipped_or_as_it_is() {
    let body = "        if !(self.a == 2) {
            return true;
        }
        self.b == 3
";
    proposes(bool_tails, body, "        self.a != 2 || self.b == 3\n");
    proposes(
        bool_tails_verbatim,
        body,
        "        !(self.a == 2) || self.b == 3\n",
    );
    // The verbatim form tries only the sites the flip writes otherwise.
    stays(
        bool_tails_verbatim,
        "        if self.a == 2 {\n            return true;\n        }\n        self.b == 3\n",
    );
    stays(
        bool_tails_verbatim,
        "        if !(self.a == 2) {\n            return false;\n        }\n        self.b == 3\n",
    );
}

#[test]
fn an_or_after_an_and_takes_brackets() {
    proposes(
        bool_tails,
        "        if self.a == 2 {
            return false;
        }
        self.b == 3 || self.b == 4
",
        "        self.a != 2 && (self.b == 3 || self.b == 4)
",
    );
}

#[test]
fn a_returned_value_after_the_if_joins_it() {
    proposes(
        bool_tails,
        "        while self.a < 3 {
            if self.b == 2 {
                return true;
            }
            return self.a == 1;
        }
        false
",
        "        while self.a < 3 {
            return self.b == 2 || self.a == 1;
        }
        false
",
    );
}

#[test]
fn a_tail_with_an_effect_a_binding_or_a_constant_stays() {
    // `E` is a statement, a `?` call, `true` itself; `C` binds; `!C` needs De Morgan; the
    // `if` returns something else, or does more than return.
    for body in [
        "        if self.a == 2 {\n            return false;\n        }\n        self.a = 3;\n        true\n",
        "        if self.a == 2 {\n            return true;\n        }\n        true\n",
        "        if self.a == 2 && self.b == 1 {\n            return false;\n        }\n        self.b == 3\n",
        "        if self.a == 2 {\n            self.b = 1;\n            return true;\n        }\n        self.b == 3\n",
        "        if self.a == 2 {\n            return true;\n        } else {\n            self.b = 1;\n        }\n        self.b == 3\n",
        "        if self.a == 2 {\n            return true;\n        }\n        // why\n        self.b == 3\n",
    ] {
        stays(bool_tails, body);
    }
}

// ---- `while let` over `find_best_object` -----------------------------------------------------

#[test]
fn the_cursor_read_first_in_a_search_loop_is_its_pattern() {
    writes(
        find_loops,
        "        while find_best_object(clean) {
            self.a = 1;
            let o: Object = unsafe { stack_obj };
            o.attr[1] = 2;
        }
        false
",
        "        while let Some(o: Object) = find_best_object(clean) {
            self.a = 1;
            o.attr[1] = 2;
        }
        false
",
    );
}

#[test]
fn a_labelled_search_loop_keeps_its_label() {
    writes(
        find_loops,
        "        'l: while find_best_object(clean) {
            let o: Object = unsafe { stack_obj };
            if o.attr[1] == 2 {
                break 'l;
            }
        }
        false
",
        "        'l: while let Some(o: Object) = find_best_object(clean) {
            if o.attr[1] == 2 {
                break 'l;
            }
        }
        false
",
    );
}

#[test]
fn a_search_loop_reading_the_cursor_names_it_obj() {
    writes(
        find_loops,
        "        while find_best_object(clean) {
            if unsafe { stack_obj.attr[1] } == 2 {
                return true;
            }
        }
        false
",
        "        while let Some(obj: Object) = find_best_object(clean) {
            if unsafe { obj.attr[1] } == 2 {
                return true;
            }
        }
        false
",
    );
}

#[test]
fn a_search_loop_moving_its_cursor_first_stays() {
    for body in [
        // The cursor is searched again before the read.
        "        while find_best_object(clean) {\n            if find_best_object(sit) {\n                self.a = 1;\n            }\n            let o: Object = unsafe { stack_obj };\n            o.attr[1] = 2;\n        }\n        false\n",
        // An `obj` of its own, and a loop that never reads the cursor.
        "        while find_best_object(clean) {\n            let obj = self.a;\n            if unsafe { stack_obj.attr[1] } == obj {\n                return true;\n            }\n        }\n        false\n",
        "        while find_best_object(clean) {\n            self.a = 1;\n        }\n        false\n",
    ] {
        stays(find_loops, body);
    }
}

// ---- in-place `x = if` -----------------------------------------------------------------------

#[test]
fn a_chain_assigning_one_place_is_an_in_place_if() {
    // On a local it builds the chain's bytes; on a field the lift keeps only a proven one.
    writes(
        assign_ifs,
        "        let mut v = self.b;
        if self.a == 1 {
            v += 2;
        } else if self.a == 2 {
            v += 3;
        } else {
            v += 4;
        }
        self.b = v;
        true
",
        "        let mut v = self.b;
        v += if self.a == 1 { 2 } else if self.a == 2 { 3 } else { 4 };
        self.b = v;
        true
",
    );
    proposes(
        assign_ifs,
        "        if self.a == 1 {
            self.b = 2;
        } else {
            self.b = 4;
        }
        true
",
        "        self.b = if self.a == 1 { 2 } else { 4 };
        true
",
    );
}

#[test]
fn a_chain_with_another_place_operator_or_no_else_stays() {
    for body in [
        "        if self.a == 1 {\n            self.b = 2;\n        } else {\n            self.a = 4;\n        }\n        true\n",
        "        if self.a == 1 {\n            self.b = 2;\n        } else {\n            self.b += 4;\n        }\n        true\n",
        "        if self.a == 1 {\n            self.b = 2;\n        } else if self.a == 2 {\n            self.b = 3;\n        }\n        true\n",
        "        if self.a == 1 {\n            self.b = 2;\n            self.a = 1;\n        } else {\n            self.b = 4;\n        }\n        true\n",
        // The same value on both branches (the strict lift's twin arms).
        "        if self.a > 2 {\n            self.b = 6;\n        } else {\n            self.b = 6;\n        }\n        true\n",
    ] {
        stays(assign_ifs, body);
    }
}

// ---- `unsafe` blocks -------------------------------------------------------------------------

#[test]
fn two_unsafe_blocks_in_a_row_are_one() {
    writes(
        unsafe_pairs,
        "        unsafe {
            temp[0] = 1;
        }
        unsafe {
            temp[1] = 2;
        }
        unsafe {
            temp[2] = 3;
        }
        true
",
        "        unsafe {
            temp[0] = 1;
            temp[1] = 2;
            temp[2] = 3;
        }
        true
",
    );
}

#[test]
fn an_unsafe_block_after_another_block_stays() {
    for body in [
        "        if self.a == 1 {\n            self.b = 1;\n        }\n        unsafe {\n            temp[1] = 2;\n        }\n        true\n",
        "        unsafe {\n            temp[0] = 1;\n        }\n        self.a = 1;\n        unsafe {\n            temp[1] = 2;\n        }\n        true\n",
        "        if self.a == 1 {\n            unsafe {\n                temp[0] = 1;\n            }\n        }\n        unsafe {\n            temp[1] = 2;\n        }\n        true\n",
    ] {
        stays(unsafe_pairs, body);
    }
}

// ---- sprite flags ----------------------------------------------------------------------------

#[test]
fn a_run_of_sprite_flag_blocks_binds_temp_0_once() {
    let raw = "        let mut obj: Object = self.a;
        obj = 0;
        unsafe {
            temp[0] = 0;
        }
        raw {
            if local[1] == 1 {
                scope(27, 0) := 1;
                temp[0] := 1;
                scope(27, 0) := 0;
            } else {
                scope(27, 0) := 0;
                temp[0] := 1;
                scope(27, 0) := 1;
            }
        }
        unsafe {
            temp[0] = 2;
        }
        raw {
            if local[1] == 2 {
                scope(27, 0) := 1;
            }
        }
        true
";
    let locals = |t: String| t.replace("#[bhav(id = 4300)]", "#[bhav(id = 4300, locals = 2)]");
    let text = locals(object(raw));
    let edits: Vec<Rewrite> = sprite_runs(&text).into_iter().flatten().collect();
    let after =
        sims_antics::v2::fmt::format_v2_source(&apply_rewrites(&text, &edits)).expect("fmt");
    assert_eq!(
        body_of(&after.replace("#[bhav(id = 4300, locals = 2)]", "#[bhav(id = 4300)]")),
        "        let mut obj: Object = self.a;
        obj = 0;
        #[temp(0)]
        let mut index = 0;
        if unsafe { local[1] == 1 } {
            obj.sprite_flags[index] = 1;
            index = 1;
            obj.sprite_flags[index] = 0;
        } else {
            obj.sprite_flags[index] = 0;
            index = 1;
            obj.sprite_flags[index] = 1;
        }
        index = 2;
        if unsafe { local[1] == 2 } {
            obj.sprite_flags[index] = 1;
        }
        true
",
        "\n{after}"
    );
    bytes(&text);
    bytes(&after);
    // Another primitive in a block, another register, or a name the file has.
    for other in [
        raw.replace("temp[0] := 1;", "refresh(target: 1, mode: 0);"),
        raw.replace("temp[0] := 1;", "temp[1] := 1;"),
    ] {
        let text = locals(object(&other));
        let found = sprite_runs(&text);
        // The second pair still runs alone where the first is refused.
        assert_eq!(found.len(), 1, "{other}");
        assert!(found[0][0].text.contains("let mut index = 2;"), "{other}");
    }
    let named = locals(object(&raw.replace("self.a;", "self.a; // index")));
    let found = sprite_runs(&named);
    assert!(
        found[0][0].text.contains("let mut index_1 = 0;"),
        "{found:#?}"
    );
}

// ---- the `else if` repeating the `then`'s tail ------------------------------------------------

#[test]
fn an_else_if_repeating_the_thens_last_if_follows_the_chain() {
    proposes(
        else_if_tails,
        "        if self.a == 1 {
            self.b = 2;
            if self.b == 3 {
                self.a = 4;
            }
        } else if self.b == 3 {
            self.a = 4;
        }
        true
",
        "        if self.a == 1 {
            self.b = 2;
        }
        if self.b == 3 {
            self.a = 4;
        }
        true
",
    );
}

#[test]
fn an_else_if_with_other_statements_an_else_or_a_binding_stays() {
    for body in [
        // The `else if` runs another statement.
        "        if self.a == 1 {\n            self.b = 2;\n            if self.b == 3 {\n                self.a = 4;\n            }\n        } else if self.b == 3 {\n            self.a = 5;\n        }\n        true\n",
        // A further `else`.
        "        if self.a == 1 {\n            self.b = 2;\n            if self.b == 3 {\n                self.a = 4;\n            }\n        } else if self.b == 3 {\n            self.a = 4;\n        } else {\n            self.b = 1;\n        }\n        true\n",
        // The `then` declares what its `if` reads.
        "        if self.a == 1 {\n            let c = 2;\n            if self.b == 3 {\n                self.a = c;\n            }\n        } else if self.b == 3 {\n            self.a = c;\n        }\n        true\n",
        // The `then`'s `if` is all it runs.
        "        if self.a == 1 {\n            if self.b == 3 {\n                self.a = 4;\n            }\n        } else if self.b == 3 {\n            self.a = 4;\n        }\n        true\n",
    ] {
        let text = sims_antics::v2::fmt::format_v2_source(&object(body)).unwrap_or(object(body));
        assert!(else_if_tails(&text).is_empty(), "proposed for\n{body}");
    }
}

// ---- `let` + `op=` over an enum word ----------------------------------------------------------

#[test]
fn an_enum_word_folded_with_its_compound_assignments_is_read_as_i16() {
    let text = sims_antics::v2::fmt::format_v2_source(&object(
        "        let mut s: i16 = sim.facing;
        s += 4;
        s %= 8;
        self.a = s;
        true
",
    ))
    .expect("fmt");
    let folds = proposed_arith_folds(&text);
    let [fold] = folds.as_slice() else {
        panic!("{folds:#?}");
    };
    let cast = fold.cast.clone().expect("a cast try");
    assert_eq!(cast.text, "let s = (sim.facing as i16 + 4) % 8;");
    let after = apply_rewrites(&text, &[cast]);
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
    // A typed initialization the plain fold builds as it is takes no cast try.
    let plain = sims_antics::v2::fmt::format_v2_source(&object(
        "        let mut s: i16 = self.b + 1;\n        s *= 2;\n        self.a = s;\n        true\n",
    ))
    .expect("fmt");
    assert!(
        proposed_arith_folds(&plain)
            .iter()
            .all(|f| f.cast.is_none())
    );
}

#[test]
fn a_lone_if_left_in_the_then_is_joined_with_the_hoist() {
    // Hoisted alone, `if a { if b { .. } }` is a `collapsible_if` finding the lift's gate
    // refuses (Sol review): the hoist writes it `if a && b` itself.
    let body = "        if self.a == 1 || self.b == 0 {
            if self.b == 2 {
                return false;
            }
            if self.b == 3 {
                self.a = 4;
            }
        } else if self.b == 3 {
            self.a = 4;
        }
        true
";
    let want = "        if (self.a == 1 || self.b == 0) && self.b == 2 {
            return false;
        }
        if self.b == 3 {
            self.a = 4;
        }
        true
";
    proposes(else_if_tails, body, want);
    let (text, after) = rewritten(else_if_tails, body);
    assert!(lint_counts_kept(&text, &after), "{after}");
}

#[test]
fn a_form_in_a_block_comment_is_no_site() {
    // Formatted lines in a `/* */` comment read like code to the line finders (Sol review).
    let text = sims_antics::v2::fmt::format_v2_source(&object(
        "        /*
        if self.a == 1 {
            return true;
        }
        return self.b == 2;
        */
        if self.a == 1 {
            return true;
        }
        self.b == 2
",
    ))
    .expect("fmt");
    let found = bool_tails(&text);
    assert_eq!(found.len(), 2, "{found:#?}");
    let kept = disjoint(&text, found);
    let [site] = kept.as_slice() else {
        panic!("{kept:#?}");
    };
    assert_eq!(site[0].text, "        self.a == 1 || self.b == 2");
}

#[test]
fn an_or_pattern_counts_its_signed_values_as_tests() {
    // `1 | +2 =>` tests as many values as `1 | 2 =>` (Sol review).
    let tree = |arm: &str| {
        object(&format!(
            "        match self.a {{\n            {arm} => self.b = 1,\n            _ => self.b = 2,\n        }}\n        true\n"
        ))
    };
    let (plain, signed) = (tree("1 | 2"), tree("1 | +2"));
    assert_eq!(worse_trees(&signed, &plain), Some(Default::default()));
}
