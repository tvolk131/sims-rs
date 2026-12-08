//! `.antics` v3.2 Wave 6C-Types-2: the Wave 6C-Types-1 engine enums are plain `Enum` words
//! (no longer staged for the lint), still lenient where `facing` and `gender_kind` stay
//! strict, and a `match` on an engine `bitflags` word (`sim.route_side`,
//! `self.closed_directions`) takes its type's flags as patterns, each its one-bit mask. Each
//! typed spelling compiles to the bytes of the numbered one it stands for. All sources are
//! synthetic.

use crate::v2_helpers::{expect_err, try_compile};
use sims_antics::v2::lower::{
    EngineWordTy, OBJECT_DATA_WORDS, SIM_PERSON_WORDS, STRICT_WORD_ENUM_KEYS, keeps_i16_uses,
};

/// An object whose Sim tree (4400) runs `body`.
fn sim_tree(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Board {{
    n: i16,
}}

impl Object for Board {{
    const NAME: &str = "Board";
    const GUID: u32 = 0x7E00_6C72;
}}

impl Board {{
    #[bhav(id = 4400)]
    fn t(&mut self, sim: &mut Sim, world: &World) {{
        {body}
    }}
}}
"#
    )
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(a: &str, b: &str) {
    let (ia, ib) = (try_compile(a), try_compile(b));
    assert!(ia.is_ok(), "{ia:?}\n{a}");
    assert_eq!(ia, ib, "\n--- a ---\n{a}\n--- b ---\n{b}");
}

#[test]
fn the_wave_6c_types1_words_are_plain_enums_and_only_facing_and_gender_kind_are_strict() {
    let enums: Vec<(&str, &str)> = OBJECT_DATA_WORDS
        .iter()
        .chain(SIM_PERSON_WORDS)
        .filter_map(|&(name, w)| match w.ty {
            EngineWordTy::Enum(key) => Some((name, key)),
            _ => None,
        })
        .collect();
    for word in [
        "posture",
        "skin_tone",
        "route_result",
        "pace",
        "outdoor_rule",
        "snap_result",
    ] {
        let (_, key) = enums.iter().find(|(n, _)| *n == word).unwrap();
        assert!(!STRICT_WORD_ENUM_KEYS.contains(key), "{word}");
        assert!(keeps_i16_uses(EngineWordTy::Enum(key)), "{word}");
    }
    for word in ["facing", "gender_kind"] {
        let (_, key) = enums.iter().find(|(n, _)| *n == word).unwrap();
        assert!(STRICT_WORD_ENUM_KEYS.contains(key), "{word}");
        assert!(!keeps_i16_uses(EngineWordTy::Enum(key)), "{word}");
    }
    assert!(keeps_i16_uses(EngineWordTy::I16));
    assert!(keeps_i16_uses(EngineWordTy::Flags(
        "bitflags::std::flags::RouteSide"
    )));
    assert!(!keeps_i16_uses(EngineWordTy::ObjectId));
}

mod flag_patterns {
    use super::*;

    /// Each direction flag, its one-based bit and its mask.
    const FLAGS: &[(&str, u8)] = &[
        ("Front", 1),
        ("FrontRight", 2),
        ("Right", 3),
        ("BackRight", 4),
        ("Back", 5),
        ("BackLeft", 6),
        ("Left", 7),
        ("FrontLeft", 8),
    ];

    #[test]
    fn a_flag_pattern_matches_its_mask_on_both_direction_words() {
        for (word, ty) in [
            ("sim.route_side", "RouteSide"),
            ("self.closed_directions", "ClosedDirections"),
        ] {
            for &(flag, bit) in FLAGS {
                let mask = 1i32 << (bit - 1);
                same(
                    &sim_tree(&format!(
                        "match {word} {{ {ty}::{flag} => {{ self.n = 1; }} _ => {{ self.n = 2; }} }}"
                    )),
                    &sim_tree(&format!(
                        "match {word} {{ {mask} => {{ self.n = 1; }} _ => {{ self.n = 2; }} }}"
                    )),
                );
            }
        }
    }

    #[test]
    fn the_dining_chair_side_match_reads_by_flag() {
        // The corpus's seat-side table, as an expression and as statements, with an
        // OR-pattern and a number arm left as it is.
        same(
            &sim_tree(
                "self.n = match sim.route_side { RouteSide::Right => 2, RouteSide::Back => 4, \
                 RouteSide::Left => 6, _ => 0 };",
            ),
            &sim_tree("self.n = match sim.route_side { 4 => 2, 16 => 4, 64 => 6, _ => 0 };"),
        );
        same(
            &sim_tree(
                "match sim.route_side { RouteSide::Front | RouteSide::Back => { self.n = 1; } \
                 8 => { self.n = 3; } _ => {} }",
            ),
            &sim_tree(
                "match sim.route_side { 1 | 16 => { self.n = 1; } 8 => { self.n = 3; } _ => {} }",
            ),
        );
    }

    #[test]
    fn a_direction_word_takes_a_flag_where_its_mask_goes() {
        for &(flag, bit) in FLAGS {
            let mask = 1i32 << (bit - 1);
            same(
                &sim_tree(&format!(
                    "self.closed_directions = ClosedDirections::{flag};"
                )),
                &sim_tree(&format!("self.closed_directions = {mask};")),
            );
            same(
                &sim_tree(&format!(
                    "if sim.route_side == RouteSide::{flag} {{ self.n = 1; }}"
                )),
                &sim_tree(&format!("if sim.route_side == {mask} {{ self.n = 1; }}")),
            );
        }
    }

    #[test]
    fn a_flag_pattern_is_refused_where_it_does_not_belong() {
        // A flag and its mask in two arms.
        expect_err(
            &sim_tree("match sim.route_side { RouteSide::Back => {} 16 => {} _ => {} }"),
            "duplicate match arm for value 16",
        );
        expect_err(
            &sim_tree("match sim.route_side { 16 => {} RouteSide::Back => {} _ => {} }"),
            "duplicate match arm for value 16 ('RouteSide::Back')",
        );
        // No such flag.
        expect_err(
            &sim_tree("match sim.route_side { RouteSide::Up => {} _ => {} }"),
            "bitflags 'RouteSide' has no flag 'Up'",
        );
        // Another bitflags type's flag.
        expect_err(
            &sim_tree("match sim.route_side { ClosedDirections::Back => {} _ => {} }"),
            "enum pattern 'ClosedDirections::Back' cannot match 'i16'",
        );
        // A plain `i16` takes no flag, nor does the numbered cell of a typed word.
        expect_err(
            &sim_tree("match self.n { RouteSide::Back => {} _ => {} }"),
            "enum pattern 'RouteSide::Back' cannot match 'i16'",
        );
        expect_err(
            &sim_tree("match sim.person[37] { RouteSide::Back => {} _ => {} }"),
            "enum pattern 'RouteSide::Back' cannot match 'i16'",
        );
    }

    #[test]
    fn an_expansions_match_keeps_its_numbers_and_takes_its_flags() {
        // `Expansions::Parties` is bit 2: mask 2. `Expansions::Pets` is bit 6: mask 32.
        same(
            &sim_tree("match world.expansions { Expansions::Parties => { self.n = 1; } _ => {} }"),
            &sim_tree("match world.expansions { 2 => { self.n = 1; } _ => {} }"),
        );
        same(
            &sim_tree(
                "match world.expansions { Expansions::Pets => { self.n = 1; } 3 => {} _ => {} }",
            ),
            &sim_tree("match world.expansions { 32 => { self.n = 1; } 3 => {} _ => {} }"),
        );
    }
}

mod lenient_words {
    use super::*;

    #[test]
    fn the_typed_words_keep_their_numbers_beside_their_variants() {
        // Values no variant names stay raw, beside named ones, in one `match`.
        same(
            &sim_tree(
                "match sim.posture { Posture::Standing => { self.n = 1; } 2 => { self.n = 2; } \
                 _ => {} }",
            ),
            &sim_tree("match sim.posture { 0 => { self.n = 1; } 2 => { self.n = 2; } _ => {} }"),
        );
        same(
            &sim_tree("sim.posture = -1;\nself.pace = Pace::Run;"),
            &sim_tree("sim.person[0] = -1;\nself.data[17] = 1;"),
        );
        same(
            &sim_tree(
                "if world.time_of_day != TimeOfDay::Night && world.time_of_day > 1 { self.n = 1; }",
            ),
            &sim_tree("if global[4] != 2 && global[4] > 1 { self.n = 1; }"),
        );
        expect_err(
            &sim_tree("match sim.posture { Posture::Sitting => {} 1 => {} _ => {} }"),
            "duplicate match arm for value 1",
        );
    }

    #[test]
    fn facing_still_refuses_number_patterns() {
        expect_err(
            &sim_tree("match self.facing { 0 => { self.n = 1; } _ => {} }"),
            "integer pattern 0 cannot match 'Direction'",
        );
    }
}
