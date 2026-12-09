//! v3.3 Wave 6I: `let x: T;` and the `if` / `match` right after it that assigns `x` on every
//! arm, written `let x = if .. ;` / `let x = match .. ;` ([`proposed_folds`]). The ladder
//! keeps a fold only where the object builds the same bytes (or, behavioral, its tree's proof
//! holds); these pin what the pass proposes, and that the proposals build the same bytes.

use super::super::let_branch_init::proposed_folds;
use super::*;

/// An object whose tree 4300 has `body` (at the tree body's indent, 8 spaces).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n    c: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_6900;\n}}\n\nimpl A {{\n    #[bcon(id = 4097, label = \"Tuning\")]\n    mod Tuning {{\n        const E0: i16 = 7;\n        const E1: i16 = 9;\n    }}\n\n    #[bhav(id = 4300)]\n    fn f(&mut self) -> bool {{\n{body}    }}\n}}\n"
    )
}

/// `object(body)` with each proposed fold applied.
fn folded(body: &str) -> String {
    let text = object(body);
    let folds = proposed_folds(&text);
    let rewrites: Vec<Rewrite> = folds.into_iter().map(|f| f.rewrite).collect();
    apply_rewrites(&text, &rewrites)
}

/// The tree body of `text` (its lines between the `fn f` line and the tree's `}`).
fn body_of(text: &str) -> String {
    let start = text.find("fn f(&mut self) -> bool {\n").expect("tree") + 26;
    let end = text[start..].find("\n    }\n}\n").expect("end") + start + 1;
    text[start..end].to_owned()
}

/// Asserts `object(body)` and its folded text (equal to `object(want)`) build the same bytes.
fn folds_to(body: &str, want: &str) {
    let after = folded(body);
    assert_eq!(body_of(&after), want, "\n{after}");
    let bytes = |text: &str| {
        sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("{e}\n{text}"))
            .iff_bytes
    };
    assert!(
        bytes(&object(body)) == bytes(&after),
        "the fold builds other bytes:\n{after}"
    );
}

#[test]
fn an_else_if_chain_of_runtime_values_folds_into_the_let() {
    folds_to(
        "        let x: i16;
        if self.a < 3 {
            x = self.a;
        } else if self.b == 0 {
            x = 5;
        } else if self.b < 3 {
            x = self.b + 1;
        } else {
            x = Tuning::E1;
        }
        self.c = x;
        true
",
        "        let x = if self.a < 3 {
            self.a
        } else if self.b == 0 {
            5
        } else if self.b < 3 {
            self.b + 1
        } else {
            Tuning::E1
        };
        self.c = x;
        true
",
    );
}

#[test]
fn a_temp_binding_keeps_its_attribute_and_drops_its_mut() {
    // `y` gives the bottom frame a word: a frame with none builds the copying form, where the
    // `temp[0]` value is staged in a scratch local (the ladder refuses that fold).
    folds_to(
        "        #[temp(0)]
        let mut word_0: i16;
        if self.a < 3 {
            word_0 = self.a;
        } else if self.b == 0 {
            word_0 = 5;
        } else {
            word_0 = 3;
        }
        let y = self.b + 1;
        self.c = word_0 + y;
        true
",
        "        #[temp(0)]
        let word_0 = if self.a < 3 {
            self.a
        } else if self.b == 0 {
            5
        } else {
            3
        };
        let y = self.b + 1;
        self.c = word_0 + y;
        true
",
    );
}

#[test]
fn a_short_two_arm_if_takes_one_line() {
    folds_to(
        "        let x: i16;
        if self.a == 0 {
            x = self.b;
        } else {
            x = 4;
        }
        self.c = x;
        true
",
        "        let x = if self.a == 0 { self.b } else { 4 };
        self.c = x;
        true
",
    );
}

#[test]
fn a_diverging_arm_stays_a_block_of_its_own() {
    folds_to(
        "        let x: i16;
        if self.a == 0 {
            x = self.b;
        } else if self.a == 1 {
            x = 4;
        } else {
            return false;
        }
        self.c = x;
        true
",
        "        let x = if self.a == 0 {
            self.b
        } else if self.a == 1 {
            4
        } else {
            return false;
        };
        self.c = x;
        true
",
    );
}

#[test]
fn a_match_assigning_every_arm_folds_into_the_let() {
    folds_to(
        "        let x: i16;
        match self.a {
            0 => {
                x = self.b;
            }
            1 => {
                x = 20;
            }
            _ => {
                x = Tuning::E0;
            }
        }
        self.c = x;
        true
",
        "        let x = match self.a {
            0 => self.b,
            1 => 20,
            _ => Tuning::E0
        };
        self.c = x;
        true
",
    );
}

#[test]
fn a_match_arm_that_faults_is_its_diverging_arm() {
    folds_to(
        "        let x: i16;
        match self.a {
            0 => {
                x = self.b;
            }
            1 => {
                x = 20;
            }
            _ => panic!(),
        }
        self.c = x;
        true
",
        "        let x = match self.a {
            0 => self.b,
            1 => 20,
            _ => panic!()
        };
        self.c = x;
        true
",
    );
}

#[test]
fn a_nested_if_filling_an_arm_folds_one_level_deep() {
    folds_to(
        "        let x: i16;
        if self.a == 0 {
            if self.b == 0 {
                x = 1;
            } else {
                x = self.c;
            }
        } else {
            x = 3;
        }
        self.c = x;
        true
",
        "        let x = if self.a == 0 {
            if self.b == 0 {
                1
            } else {
                self.c
            }
        } else {
            3
        };
        self.c = x;
        true
",
    );
}

#[test]
fn a_binding_written_again_keeps_its_mut() {
    folds_to(
        "        let mut x: i16;
        if self.a == 0 {
            x = self.b;
        } else {
            x = 4;
        }
        x += 1;
        self.c = x;
        true
",
        "        let mut x = if self.a == 0 { self.b } else { 4 };
        x += 1;
        self.c = x;
        true
",
    );
}

#[test]
fn arms_with_more_than_the_assignment_stay_written_out() {
    // A side effect before the value, a self-read, a missing `else`, and a test reading the
    // binding: none folds.
    for body in [
        "        let x: i16;
        if self.a == 0 {
            self.b = 1;
            x = 2;
        } else {
            x = 3;
        }
        self.c = x;
        true
",
        "        let mut x: i16;
        if self.a == 0 {
            x = 2;
        } else {
            x = x + 1;
        }
        self.c = x;
        true
",
        "        let x: i16;
        if self.a == 0 {
            x = 2;
        }
        true
",
        "        let x: i16;
        if self.a == 0 {
            return false;
        } else {
            return true;
        }
",
    ] {
        assert!(proposed_folds(&object(body)).is_empty(), "{body}");
    }
}

#[test]
fn a_value_of_another_type_keeps_the_declared_type() {
    // `RouteSide::Right` is no `i16` table entry: `let x = ..` would type `x` otherwise.
    let text = object(
        "        let x: i16;
        if self.a == 0 {
            x = RouteSide::Right;
        } else {
            x = 0;
        }
        self.c = x;
        true
",
    );
    let folds = proposed_folds(&text);
    let [fold] = folds.as_slice() else {
        panic!("{folds:?}");
    };
    assert_eq!(
        fold.rewrite.text,
        "let x: i16 = if self.a == 0 { RouteSide::Right } else { 0 };"
    );
    assert!(fold.annotated.is_none());
}

#[test]
fn the_ladder_folds_a_lifted_chain_byte_for_byte() {
    // Strict: the lift keeps a fold only where the object builds the same bytes.
    let lifted = lift_source(&object(
        "        let x: i16;
        if self.a < 3 {
            x = self.a;
        } else if self.b == 0 {
            x = 5;
        } else {
            x = self.b;
        }
        self.c = x;
        true
",
    ));
    // The lift names the fields and pins the frame word: `#[slot(0)] let slot_0: i16;`, its
    // attribute on the `let`'s line.
    assert!(
        lifted.contains("#[slot(0)] let slot_0 = if self.attr_0 < 3 {\n"),
        "{lifted}"
    );
    assert!(!lifted.contains(": i16;\n"), "{lifted}");
}

#[test]
fn a_comment_anywhere_in_the_fold_keeps_it_written_out() {
    // The fold rewrites the declaration and the whole `if` / `match`: each comment would be
    // lost.
    for body in [
        "        let x: i16;
        if self.a == 0 /* zero */ {
            x = 1;
        } else {
            x = 2;
        }
        self.c = x;
        true
",
        "        let x /* units */: i16;
        if self.a == 0 {
            x = 1;
        } else {
            x = 2;
        }
        self.c = x;
        true
",
        "        let x: i16;
        match self.a {
            0 => x = 1 /* one */,
            _ => x = 2,
        }
        self.c = x;
        true
",
    ] {
        assert!(proposed_folds(&object(body)).is_empty(), "{body}");
    }
}

#[test]
fn each_fold_settles_its_own_mut() {
    // `x` is written again after its `if`, `y` is not: only `x` takes `mut`, whatever the
    // other fold does.
    let folds = proposed_folds(&object(
        "        let x: i16;
        if self.a == 0 {
            x = self.b;
        } else {
            x = 4;
        }
        x += 1;
        let y: i16;
        if self.b == 0 {
            y = 1;
        } else {
            y = 2;
        }
        self.c = x + y;
        true
",
    ));
    let texts: Vec<&str> = folds.iter().map(|f| f.rewrite.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "let mut x = if self.a == 0 { self.b } else { 4 };",
            "let y = if self.b == 0 { 1 } else { 2 };",
        ]
    );
}

#[test]
fn a_binding_named_unsafe_cannot_move_an_arm() {
    // `if unsafe { .. }` reads a binding: the token scan would take the `else` block for the
    // `then` block, so the parsed arm's place refuses the fold.
    let text = object(
        "        let unsafe = self.a;
        let x: i16;
        if unsafe == 0 {
            x = 1;
        } else {
            x = 2;
        }
        let y: i16;
        if unsafe {
            y = 1;
        } else {
            y = 2;
        }
        self.c = x + y;
        true
",
    );
    sims_antics::v2::parser::parse_v2_file(&text).expect("parses");
    let texts: Vec<String> = proposed_folds(&text)
        .into_iter()
        .map(|f| f.rewrite.text)
        .collect();
    assert_eq!(texts, ["let x = if unsafe == 0 { 1 } else { 2 };"]);
}
