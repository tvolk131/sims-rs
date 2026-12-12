//! `.antics` v3.4 Wave 11B-1 under the linter: the engine words Wave 10E-1 held back from the
//! lift by their names, which the lift writes since this wave. `untyped_engine_field` proposes
//! `sim.effect_flags` for a person's word 74 and `world.tutorial` for global 26; the flags on
//! `effect_flags` are `PersonEffects`; and `lint --fix` settles each spelling in one round,
//! building the bytes the numbers did. All sources are synthetic.

use crate::v2_helpers::{compile_bytes, fixed, rewrites};
use crate::v3_2_wave6c_types1_lint::tree;

const RULE: &str = "untyped_engine_field";

#[test]
fn the_held_back_words_take_their_names() {
    for (stmt, cell, want) in [
        (
            "self.n = sim.person[74];",
            "sim.person[74]",
            "sim.effect_flags",
        ),
        ("self.n = global[26];", "global[26]", "world.tutorial"),
    ] {
        rewrites(&tree(stmt), RULE, cell, want);
    }
}

#[test]
fn a_fix_round_trip_settles_the_names_and_builds_the_same_bytes() {
    for (body, want) in [
        (
            "if sim.person[74].has_bit(1) {\n            self.n = 1;\n        }",
            "if sim.effect_flags.contains(PersonEffects::PaleTint) {",
        ),
        (
            "sim.person[74].clear_bit(2);",
            "sim.effect_flags.clear(PersonEffects::GreenTint);",
        ),
        (
            "if global[26] != 0 {\n            self.n = 1;\n        }",
            "if world.tutorial != 0 {",
        ),
    ] {
        let source = tree(body);
        let once = fixed(&source);
        assert!(once.contains(want), "{once}");
        assert_eq!(compile_bytes(&source), compile_bytes(&once), "{once}");
        // A second round changes nothing.
        assert_eq!(fixed(&once), once);
    }
}
