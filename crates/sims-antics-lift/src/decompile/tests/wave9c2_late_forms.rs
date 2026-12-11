//! v3.3 Wave 9C-2: the lift writes the forms of v3.3 Wave 9C-1 ([`late_forms`]: `.min` /
//! `.max` clamps and staged `while` heads; [`proposed_arith_folds`]: a draw and its offset as
//! `random(n) + c`). These pin what each finder proposes and what it leaves; the lift keeps a
//! site only where its object builds the same bytes. All sources are synthetic.
//!
//! [`late_forms`]: super::super::late_forms

use super::super::arith_lets::proposed_arith_folds;
use super::super::late_forms::{disjoint, min_max, min_max_lets, while_heads};
use super::*;

/// An object whose tree 4300 runs `body` (at the tree body's indent, 8 spaces).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_9C20;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self, sim: &mut Sim, lot: &Lot) -> bool {{\n{body}    }}\n}}\n"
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
    let text = sims_antics::v2::fmt::format_v2_source(&object(body)).expect("fmt");
    let edits: Vec<Rewrite> = find(&text).into_iter().flatten().collect();
    let applied = apply_rewrites(&text, &edits);
    let after = sims_antics::v2::fmt::format_v2_source(&applied)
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

/// Asserts `find` proposes nothing for `object(body)`.
#[track_caller]
fn stays(find: Finder, body: &str) {
    let text = sims_antics::v2::fmt::format_v2_source(&object(body)).expect("fmt");
    assert!(
        find(&text).is_empty(),
        "proposed:\n{}",
        rewritten(find, body).1
    );
}

/// The arithmetic folds of `object(body)`, as [`writes`] reads a finder.
fn folds(text: &str) -> Vec<Vec<Rewrite>> {
    proposed_arith_folds(text)
        .into_iter()
        .map(|f| vec![f.rewrite])
        .collect()
}

// ---- `.min` / `.max` -------------------------------------------------------------------------

#[test]
fn a_clamp_is_min_or_max_in_place() {
    // On a local (an in-place cell of v3.3 Wave 9A-1); another object's word takes the value
    // form, which builds other bytes, and the lift's byte check refuses it.
    writes(
        min_max,
        "        let mut v = self.b;
        self.a = 1;
        if v > 5 {
            v = 5;
        }
        if v < self.a {
            v = self.a;
        }
        self.b = v;
        true
",
        "        let mut v = self.b;
        self.a = 1;
        v = v.min(5);
        v = v.max(self.a);
        self.b = v;
        true
",
    );
}

#[test]
fn a_dereferenced_value_is_bracketed_before_its_clamp() {
    // `*p.min(7)` would call `.min` on `p`: a prefix operator binds looser.
    let text = object("        clamp_seven(&mut self.a);\n        true\n")
        + "\nfn clamp_seven(p: &mut i16) {\n    let mut v = *p;\n    if v > 7 {\n        v = 7;\n    }\n    *p = v;\n}\n";
    let edits: Vec<Rewrite> = min_max_lets(&text).into_iter().flatten().collect();
    let after = apply_rewrites(&text, &edits);
    assert!(after.contains("    let v = (*p).min(7);\n"), "{after}");
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
}

#[test]
fn a_clamp_in_a_raw_block_comment_stays() {
    // The finders read lines; a `raw { }` block is one token, so its comments are found in it.
    let text = object(
        "        raw {
            /*
            if self.a > 5 {
                self.a = 5;
            }
            */
        }
        true
",
    );
    assert!(!min_max(&text).is_empty());
    assert!(disjoint(&text, min_max(&text)).is_empty());
}

#[test]
fn a_clamp_ending_a_chain_is_its_else() {
    writes(
        min_max,
        "        let mut v = self.b;
        if self.a == 1 {
            v = 2;
        } else if v > 7 {
            v = 7;
        }
        self.b = v;
        true
",
        "        let mut v = self.b;
        if self.a == 1 {
            v = 2;
        } else {
            v = v.min(7);
        }
        self.b = v;
        true
",
    );
}

#[test]
fn a_clamp_after_its_let_is_the_let_value() {
    // `mut` goes where nothing writes the binding again, and stays where something does.
    writes(
        min_max_lets,
        "        let mut v = self.b + 1;
        if v > 9 {
            v = 9;
        }
        self.a = v;
        true
",
        "        let v = (self.b + 1).min(9);
        self.a = v;
        true
",
    );
    writes(
        min_max_lets,
        "        let mut v: i16 = self.b;
        if v < 2 {
            v = 2;
        }
        v += self.a;
        self.a = v;
        true
",
        "        let mut v: i16 = self.b.max(2);
        v += self.a;
        self.a = v;
        true
",
    );
}

#[test]
fn a_test_that_is_no_clamp_stays() {
    for body in [
        // `>=` is `min` only for an integer bound shifted by one.
        "        if self.a >= 5 {\n            self.a = 5;\n        }\n        true\n",
        // Another value, another place, a second statement, an `else`.
        "        if self.a > 5 {\n            self.a = 4;\n        }\n        true\n",
        "        if self.a > 5 {\n            self.b = 5;\n        }\n        true\n",
        "        if self.a > 5 {\n            self.a = 5;\n            self.b = 1;\n        }\n        true\n",
        "        if self.a > 5 {\n            self.a = 5;\n        } else {\n            self.b = 1;\n        }\n        true\n",
        // A bound with an operator, which `.min` takes only bound first.
        "        if self.a > self.b + 1 {\n            self.a = self.b + 1;\n        }\n        true\n",
    ] {
        stays(min_max, body);
    }
    // The `let` form needs the clamp right after the `let` of the same name.
    stays(
        min_max_lets,
        "        let mut v = self.b;\n        self.a = 1;\n        if v > 9 {\n            v = 9;\n        }\n        self.a = v;\n        true\n",
    );
}

// ---- `random(n) + c` -------------------------------------------------------------------------

#[test]
fn a_draw_and_its_offset_are_one_value() {
    writes(
        folds,
        "        let mut v = random(6);
        v += 2;
        self.a = v;
        let mut w = random(self.b);
        w -= 1;
        self.b = w;
        true
",
        "        let v = random(6) + 2;
        self.a = v;
        let w = random(self.b) - 1;
        self.b = w;
        true
",
    );
}

#[test]
fn a_draw_takes_one_offset_and_never_its_own_binding() {
    // The draw lowers one `+` or `-` after it; a second operator stays a statement.
    writes(
        folds,
        "        let mut v = random(6);
        v += 2;
        v *= 3;
        self.a = v;
        true
",
        "        let mut v = random(6) + 2;
        v *= 3;
        self.a = v;
        true
",
    );
    for body in [
        // An offset reading the binding reads its drawn value.
        "        let mut v = random(6);\n        v += v;\n        self.a = v;\n        true\n",
        // `*` is no offset.
        "        let mut v = random(6);\n        v *= 2;\n        self.a = v;\n        true\n",
    ] {
        stays(folds, body);
    }
}

// ---- staged `while` heads --------------------------------------------------------------------

#[test]
fn a_loop_breaking_on_a_staged_test_is_its_while() {
    writes(
        while_heads,
        "        loop {
            if !Route::to_global(11).on(sim.id).run() {
                break;
            }
            idle(1);
        }
        true
",
        "        while Route::to_global(11).on(sim.id).run() {
            idle(1);
        }
        true
",
    );
    // A negated `first()` test is written as its opposite.
    writes(
        while_heads,
        "        loop {
            if SetToNext::guid(0x7F40_09C2).first().is_some() {
                break;
            }
            idle(1);
        }
        true
",
        "        while SetToNext::guid(0x7F40_09C2).first().is_none() {
            idle(1);
        }
        true
",
    );
}
