//! Wave 6A-2: `lift --v2` writes an `if` with an error arm as `assert!(..)` (or `f(..)?;` on a
//! call) followed by its other arm, in strict and in behavioral mode, and never writes a
//! `cancel_on_abort` loop. Every object is synthetic (GUIDs in the clean-room 0x7E00_xxxx
//! range).

use crate::common::{wrap_object, wrap_tree};
use crate::v2_helpers::{compile_bytes, lacks, lift_source, lifts_to};

/// Tree 4300 of the probe object, taking the Sim.
fn sim_tree(body: &str) -> &'static str {
    wrap_tree(
        "#[bhav(id = 4300)] fn check(&mut self, sim: &mut Sim)",
        body,
    )
}

/// The lifted text of tree `check`, from its signature on (the probe's `init` holds an `if`).
fn check_tree(lifted: &str) -> &str {
    let at = lifted.find("fn check(").expect("tree check");
    &lifted[at..]
}

/// Lifts `src` in both modes (see [`lifts_to`]) and checks that neither text spells the
/// error exit as an `if` arm: tree `check` must not contain any of `lacking`.
#[track_caller]
fn asserts_to(src: &str, want: &[&str], lacking: &[&str]) {
    lifts_to(src, want);
    for behavioral in [false, true] {
        lacks(check_tree(&lift_source(src, behavioral)), lacking);
    }
}

#[test]
fn an_else_error_arm_is_an_assert_then_the_other_arm() {
    asserts_to(
        sim_tree(
            "
        if sim.motive.hunger > 10 {
            sim.motive.fun = 3;
        } else {
            panic!();
        }
        sim.motive.comfort = 4;
",
        ),
        &[
            "assert!(sim.motive.hunger > 10);\n        sim.motive.fun = 3;\n        sim.motive.comfort = 4;",
        ],
        &["panic!", "else"],
    );
}

#[test]
fn an_empty_then_arm_is_an_assert() {
    // `assert!(c);` is `if c {} else { panic!(); }`: the lift writes the one it reads.
    asserts_to(
        sim_tree(
            "
        assert!(sim.motive.hunger == 7);
        sim.motive.fun = 3;
",
        ),
        &["assert!(sim.motive.hunger == 7);\n        sim.motive.fun = 3;"],
        &["panic!", "if "],
    );
}

#[test]
fn a_negated_test_with_an_error_arm_asserts_the_test() {
    // `if !(c) { panic!(); } else { B }` is `assert!(c); B`: the `!` swaps the exits back.
    asserts_to(
        sim_tree(
            "
        if !(sim.motive.hunger <= 5) {
            panic!();
        }
        sim.motive.fun = 3;
",
        ),
        &["assert!(sim.motive.hunger <= 5);\n        sim.motive.fun = 3;"],
        &["panic!", "if "],
    );
}

#[test]
fn a_chain_ending_in_the_error_exit_asserts_its_last_test() {
    asserts_to(
        sim_tree(
            "
        if sim.motive.hunger == 1 {
            sim.motive.fun = 3;
        } else if sim.motive.hunger == 2 {
            sim.motive.fun = 4;
        } else {
            panic!();
        }
        sim.motive.comfort = 5;
",
        ),
        &[
            "} else {\n            assert!(sim.motive.hunger == 2);\n            sim.motive.fun = 4;\n        }",
        ],
        &["panic!", "else if"],
    );
}

#[test]
fn a_call_with_an_error_arm_is_a_question_mark() {
    // `assert!(f(..))` is `f(..)?;`, which the lift already writes for a call.
    let src = wrap_object(
        "
    #[bhav(id = 4301)]
    fn ready(&mut self) -> bool {
        self.attr[0] == 1
    }

    #[bhav(id = 4300)]
    fn check(&mut self) {
        if self.ready() {
            self.attr[1] = 2;
        } else {
            panic!();
        }
        self.attr[2] = 3;
    }
",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        let flat: String = lifted.lines().map(str::trim).collect::<Vec<_>>().join("\n");
        assert!(flat.contains("()?;\n"), "{lifted}");
        lacks(check_tree(&lifted), &["panic!", "assert!"]);
    }
}

#[test]
fn a_comparison_whose_error_is_the_then_arm_stays_an_if() {
    // `if a == b { panic!(); }` would assert `!(a == b)`: the `if` reads better, and
    // `a != b` is another node.
    let src = sim_tree(
        "
        if sim.motive.hunger == 9 {
            panic!();
        }
        sim.motive.fun = 3;
",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(src, behavioral);
        let flat: String = lifted.lines().map(str::trim).collect::<Vec<_>>().join("\n");
        assert!(
            flat.contains("if sim.motive.hunger == 9 {\npanic!();\n}"),
            "{lifted}"
        );
        lacks(check_tree(&lifted), &["assert!"]);
    }
}

#[test]
fn each_assert_builds_the_bytes_of_its_if() {
    // The lifted text and the source it came from build the same object.
    for body in [
        "
        if sim.motive.hunger > 10 {
            sim.motive.fun = 3;
        } else {
            panic!();
        }
",
        "
        if !(sim.motive.hunger <= 5) {
            panic!();
        } else {
            sim.motive.fun = 3;
        }
        sim.motive.comfort = 1;
",
    ] {
        let src = sim_tree(body);
        let lifted = lift_source(src, false);
        assert!(lifted.contains("assert!("), "{lifted}");
        assert_eq!(compile_bytes(&lifted), compile_bytes(src), "{lifted}");
    }
}

#[test]
fn a_cancel_on_abort_loop_lifts_without_the_keyword() {
    // A cancellable loop lowers to its own abort flag and checks. The lift reads those
    // nodes back as plain code (no tree of the install holds them), so it writes neither
    // spelling of the keyword, and what it writes builds and is proven.
    let src = sim_tree(
        "
        #[cancel_on_abort]
        for _ in 0..3 {
            sleep(5);
            sim.motive.fun += 1;
        }
",
    );
    for behavioral in [false, true] {
        lacks(&lift_source(src, behavioral), &["cancel_on_abort"]);
    }
}
