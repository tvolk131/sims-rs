//! Integration tests for v2.31: in a Sim tree that moves `stack_obj`, a sound node aimed at
//! the stack object is spelled with `stack_obj` as its target (one node, the original's)
//! rather than with the empty spelling, which means `self` and builds the cursor's round
//! trip back to the object around the node.
//!
//! Every object, identifier and GUID (`0x7E31_xxxx`) here is synthetic.

use crate::v2_helpers::compile_bytes;
use sims_antics::v2::lint::lint_v2_source;
use sims_antics::v2::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_formats::iff::Iff;

/// An object whose Sim tree 4300 runs `body` (declaring the lot where `body` searches it).
fn object(body: &str) -> String {
    let lot = if body.contains("SetToNext::") {
        ", lot: &Lot"
    } else {
        ""
    };
    format!(
        "struct SynthBench {{\n    mood: i16,\n}}\n\nimpl Default for SynthBench {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthBench {{\n    const NAME: &str = \"Synth Bench\";\n    const GUID: u32 = 0x7E31_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthBench {{\n    #[bhav(id = 4300, args = 0, locals = 2)]\n    fn play(&mut self, sim: &mut Sim{lot}) {{\n{body}\n    }}\n}}\n"
    )
}

/// Lifts `src` in both modes: every tree is proven identical, the text has no `raw { }`,
/// holds each of `want` and none of `not`, and it builds and lints clean.
fn lifts_to(src: &str, want: &[&str], not: &[&str]) {
    lifts_in(src, &[false, true], want, not);
}

/// [`lifts_to`] in the listed modes (`true` is behavioral).
fn lifts_in(src: &str, modes: &[bool], want: &[&str], not: &[&str]) {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    for &behavioral in modes {
        let options = DecompileV2Options {
            behavioral,
            ..DecompileV2Options::default()
        };
        let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
        assert!(report.compiled);
        let lifted = &report.source;
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical)
                    || (behavioral && matches!(t.check, TreeCheck::Equivalent))),
            "{:?}\n{lifted}",
            report.trees
        );
        for w in want {
            assert!(crate::common::spells(lifted, w), "missing {w:?}:\n{lifted}");
        }
        for n in not {
            assert!(!lifted.contains(n), "unexpected {n:?}:\n{lifted}");
        }
        assert!(!lifted.contains("raw {"), "{lifted}");
        compile_bytes(lifted);
        let lints = lint_v2_source(lifted, "lifted.antics").expect("lint");
        let lints = crate::common::without_advisory(lints);
        assert!(lints.is_empty(), "{lints:?}\n{lifted}");
    }
}

/// The cursor moves to another object, whose sounds the node stops: the lift names
/// `stack_obj`.
#[test]
fn a_sim_tree_that_moves_the_cursor_stops_the_cursors_sounds() {
    lifts_to(
        &object(
            "        SetToNext::part().step(&mut stack_obj);\n        stack_obj.stop_all_sounds();\n        self.mood = 1;",
        ),
        &["stack_obj.stop_all_sounds();"],
        &["    stop_all_sounds();"],
    );
}

/// Play Sound with its stack-object flag, as a statement and as a builder with more flags
/// and a pad: after a cursor move each names `stack_obj`.
#[test]
fn a_sim_tree_that_moves_the_cursor_plays_on_the_cursor() {
    lifts_to(
        &object(
            "        SetToNext::part().step(&mut stack_obj);\n        stack_obj.play_sound(7);\n        let _ = PlaySound::new(7).on(stack_obj).flags(1).pad(3, 0x05).play();\n        self.mood = 1;",
        ),
        &[
            "stack_obj.play_sound(7);",
            "PlaySound::new(7).on(stack_obj).flags(1).pad(3, 0x05).play()",
        ],
        &["    play_sound(7);", "PlaySound::new(7).flags(1)"],
    );
}

/// The padded node too, in behavioral mode, where the unpadded node it builds is proven
/// (strict mode compares the pad bytes, so there it stays raw).
#[test]
fn a_sim_tree_that_moves_the_cursor_stops_the_cursors_sounds_padded() {
    lifts_in(
        &object(
            "        SetToNext::part().step(&mut stack_obj);\n        raw {\n            stop_all_sounds(true) pad(0: 0xff, 1: 0xff, 2: 0xff, 3: 0xff, 4: 0xff, 5: 0xff, 6: 0xff, 7: 0xff);\n        }\n        self.mood = 1;",
        ),
        &[true],
        &["stack_obj.stop_all_sounds();"],
        &["    stop_all_sounds();"],
    );
}

/// The empty spelling stays where the cursor never moves: there it is the object, one node.
#[test]
fn a_sim_tree_that_keeps_the_cursor_stops_its_objects_sounds() {
    lifts_to(
        &object("        stop_all_sounds();\n        self.mood = 1;"),
        &["    stop_all_sounds();"],
        &["stack_obj.stop_all_sounds();"],
    );
}

/// The empty spelling in a tree that moves the cursor is `self`: it builds the round trip
/// back to the object, so it is not the one node the `stack_obj` spelling builds.
#[test]
fn the_empty_spelling_after_a_cursor_move_is_the_object_not_the_cursor() {
    let to_self = compile_bytes(&object(
        "        SetToNext::part().step(&mut stack_obj);\n        stop_all_sounds();",
    ));
    let to_cursor = compile_bytes(&object(
        "        SetToNext::part().step(&mut stack_obj);\n        stack_obj.stop_all_sounds();",
    ));
    assert!(to_self.len() > to_cursor.len());
}
