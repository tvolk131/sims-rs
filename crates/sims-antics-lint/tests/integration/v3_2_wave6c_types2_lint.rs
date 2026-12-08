//! `.antics` v3.2 Wave 6C-Types-2 under the linter: `untyped_engine_constant` proposes the
//! Wave 6C-Types-1 enums' variants for the numbers their words are compared with, assigned and
//! matched against (`sim.posture == 1` is `Posture::Sitting`), the `TimeOfDay` and
//! `InterfaceMode` variants on the world words, and the direction flags for a one-bit mask on
//! `sim.route_side` and `self.closed_directions` (`16` is `RouteSide::Back`). Each fix builds
//! the bytes the number does; a value no variant names stays a number. All sources are
//! synthetic.

use crate::v2_helpers::{fix_rule, fixed, none, of, one, rewrites_in};
use crate::v3_2_wave6c_types1_lint::tree;

const RULE: &str = "untyped_engine_constant";

#[test]
fn the_enum_words_take_their_variants_for_compares_and_stores() {
    for (body, original, want) in [
        (
            "if sim.posture == 1 {\n            self.n = 1;\n        }",
            "1 {",
            "Posture::Sitting {",
        ),
        ("sim.posture = 0;", "0;", "Posture::Standing;"),
        (
            "if sim.route_result == 13 {\n            self.n = 1;\n        }",
            "13 {",
            "RouteResult::PersonInWay {",
        ),
        ("sim.skin_tone = 2;", "2;", "SkinTone::Dark;"),
        ("self.pace = 1;", "1;", "Pace::Run;"),
        ("self.outdoor_rule = 2;", "2;", "OutdoorRule::IndoorsOnly;"),
        (
            "if self.snap_result != 1 {\n            self.n = 1;\n        }",
            "1 {",
            "SnapResult::AskedToMove {",
        ),
        (
            "if 1 == sim.snap_result {\n            self.n = 1;\n        }",
            "1 ==",
            "SnapResult::AskedToMove ==",
        ),
    ] {
        let source = tree(body);
        let d = one(&source, RULE);
        let want_text = want.split(' ').next().unwrap().trim_end_matches(';');
        assert_eq!(d.suggestion.as_deref(), Some(want_text), "{body}");
        let (_, out) = fix_rule(&source, RULE);
        assert!(out.contains(&body.replacen(original, want, 1)), "{out}");
    }
}

#[test]
fn the_world_words_take_their_variants() {
    for (cond, original, want) in [
        ("world.interface_mode == 2", "2", "InterfaceMode::Buy"),
        ("world.time_of_day != 2", "2", "TimeOfDay::Night"),
        ("global[19] != 4", "4", "InterfaceMode::Camera"),
        ("3 != world.time_of_day", "3", "TimeOfDay::Dawn"),
    ] {
        rewrites_in(
            &tree(&format!(
                "if {cond} {{\n            self.n = 1;\n        }}"
            )),
            RULE,
            cond,
            original,
            want,
        );
    }
}

#[test]
fn a_time_of_day_compare_ends_as_its_std_time_predicate() {
    // `world.time_of_day == 2` has two proposals, the variant and `is_night()`; whichever is
    // written first, the fixes end at `is_night()`.
    let source = tree("if world.time_of_day == 2 {\n            self.n = 1;\n        }");
    assert!(
        fixed(&source).contains("if is_night() {"),
        "{}",
        fixed(&source)
    );
    let named =
        tree("if world.time_of_day == TimeOfDay::Night {\n            self.n = 1;\n        }");
    none(&named, RULE);
    let d = one(&named, "prefer_std_time");
    assert_eq!(d.suggestion.as_deref(), Some("is_night()"));
    assert!(
        fixed(&named).contains("if is_night() {"),
        "{}",
        fixed(&named)
    );
    // A file whose own `TimeOfDay` takes the name keeps its compare.
    let own = format!(
        "enum TimeOfDay {{\n    Night = 2,\n}}\n\n{}",
        tree("if world.time_of_day == 2 {\n            self.n = 1;\n        }")
    );
    none(&own, RULE);
}

#[test]
fn a_value_no_variant_names_and_an_ordering_stay_numbers() {
    for body in [
        "sim.posture = 2;",
        "sim.posture = -1;",
        "self.pace = 3;",
        "if world.time_of_day > 1 {\n            self.n = 1;\n        }",
        "if sim.route_result <= 7 {\n            self.n = 1;\n        }",
        "self.closed_directions = 0;",
        "self.closed_directions = 96;",
        "if sim.route_side == 3 {\n            self.n = 1;\n        }",
        "self.n = self.pace + 1;",
    ] {
        none(&tree(body), RULE);
    }
}

#[test]
fn a_direction_mask_is_its_flag() {
    for (stmt, original, want) in [
        (
            "self.closed_directions = 16;",
            "16",
            "ClosedDirections::Back",
        ),
        (
            "stack_obj.closed_directions = 1;",
            "1",
            "ClosedDirections::Front",
        ),
        ("self.data[53] = 128;", "128", "ClosedDirections::FrontLeft"),
        ("if sim.route_side != 64 {", "64", "RouteSide::Left"),
    ] {
        let body = if stmt.ends_with('{') {
            format!("{stmt}\n            self.n = 1;\n        }}")
        } else {
            stmt.to_owned()
        };
        rewrites_in(&tree(&body), RULE, stmt, original, want);
    }
    // `has_bit(N)` on `closed_directions` names the bit, then reads as `contains`.
    let source = tree("if self.closed_directions.has_bit(5) {\n            self.n = 1;\n        }");
    rewrites_in(&source, RULE, "has_bit(5)", "5", "ClosedDirections::Back");
    assert!(
        fixed(&source).contains("self.closed_directions.contains(ClosedDirections::Back)"),
        "{}",
        fixed(&source)
    );
}

#[test]
fn match_arms_take_variants_and_flags() {
    // The corpus's seat-side table.
    let side = tree(
        "self.n = match sim.route_side {\n            4 => 2,\n            16 => 4,\n            64 => 6,\n            _ => 0,\n        };",
    );
    let found = of(&side, RULE);
    let suggestions: Vec<_> = found
        .iter()
        .map(|d| d.suggestion.clone().unwrap_or_default())
        .collect();
    assert_eq!(
        suggestions,
        ["RouteSide::Right", "RouteSide::Back", "RouteSide::Left"]
    );
    let (_, out) = fix_rule(&side, RULE);
    assert!(
        out.contains("RouteSide::Right => 2,\n            RouteSide::Back => 4,\n            RouteSide::Left => 6,\n            _ => 0,"),
        "{out}"
    );
    // Statement arms on an enum word, an OR-pattern among them, and a value with no
    // variant left as a number.
    let posture = tree(
        "match sim.posture {\n            0 | 2 => {\n                self.n = 1;\n            }\n            1 => {\n                self.n = 2;\n            }\n            _ => {}\n        }",
    );
    let (found, out) = fix_rule(&posture, RULE);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        out.contains("Posture::Standing | 2 => {") && out.contains("Posture::Sitting => {"),
        "{out}"
    );
    let time = tree(
        "match world.time_of_day {\n            3 => {\n                self.n = 1;\n            }\n            _ => {}\n        }",
    );
    let (_, out) = fix_rule(&time, RULE);
    assert!(out.contains("TimeOfDay::Dawn => {"), "{out}");
    // A plain `i16` and a strict enum word's match propose nothing.
    none(
        &tree("match self.n {\n            1 => {}\n            _ => {}\n        }"),
        RULE,
    );
}

#[test]
fn the_fixed_text_is_a_fixed_point() {
    let source = tree(
        "if sim.posture == 1 && self.snap_result != 1 {\n            self.pace = 1;\n        }\n        self.closed_directions = 4;\n        self.n = match sim.route_side {\n            1 => 0,\n            16 => 4,\n            _ => 2,\n        };",
    );
    let once = fixed(&source);
    assert!(
        once.contains(
            "sim.posture == Posture::Sitting && self.snap_result != SnapResult::AskedToMove"
        ) && once.contains("self.pace = Pace::Run;")
            && once.contains("self.closed_directions = ClosedDirections::Right;")
            && once.contains("RouteSide::Front => 0,")
            && once.contains("RouteSide::Back => 4,"),
        "{once}"
    );
    assert_eq!(fixed(&once), once);
    none(&once, RULE);
}

#[test]
fn a_state_or_a_bound_handle_of_the_words_name_is_no_engine_word() {
    // `self.pace` is the object's own `pace` state, and `x: Board` is a handle the tree binds
    // itself, whose `pace` is that state too: the engine's `Pace` would misname both, though
    // it builds the same bytes. `sim.posture` is still the engine word.
    let source = r#"#[derive(Default)]
struct Board {
    n: i16,
    pace: i16,
}

impl Object for Board {
    const NAME: &str = "Board";
    const GUID: u32 = 0x7E00_6C75;
}

impl Board {
    #[bhav(id = 4402)]
    fn act(&mut self, sim: &mut Sim, x: Board) {
        self.pace = 1;
        if x.pace == 1 {
            self.n = 2;
        }
        match x.pace {
            1 => {
                self.n = 3;
            }
            _ => {}
        }
        sim.posture = 1;
    }
}
"#;
    let d = one(source, RULE);
    assert_eq!(d.suggestion.as_deref(), Some("Posture::Sitting"));
}

#[test]
fn no_import_rebinds_a_name_a_foreign_glob_may_give() {
    // `use crate::shared::custom::*;` gives its own `Posture`, which the file already spells.
    // `use std::engine::Posture;` would outrank the glob for the whole file and turn
    // `Posture::Sitting` into std's, so `sim.posture = 1` stays a number. Without that
    // spelling the import binds nothing the file reads, and the fix adds it.
    let board = |extra: &str| {
        format!(
            r#"use std::engine::Direction;
use crate::shared::custom::*;

#[derive(Default)]
struct Board {{
    n: i16,
}}

impl Object for Board {{
    const NAME: &str = "Board";
    const GUID: u32 = 0x7E00_6C76;
}}

impl Board {{
    #[bhav(id = 4403)]
    fn act(&mut self, sim: &mut Sim) {{
        {extra}sim.posture = 1;
        self.facing = Direction::North;
    }}
}}
"#
        )
    };
    let custom = (
        "shared/custom.antics",
        "pub enum Posture {\n    Sitting = 1,\n    Swimming = 9,\n}\n",
    );
    let constants = |label: &str, source: &str| {
        crate::v2_8_lint::TempPack::new(label, &[custom, ("board.antics", source)])
            .lint()
            .into_iter()
            .filter(|d| d.rule == RULE)
            .map(|d| d.suggestion.unwrap_or_default())
            .collect::<Vec<_>>()
    };
    assert!(
        constants(
            "6c2-glob",
            &board("self.n = Posture::Sitting as i16;\n        ")
        )
        .is_empty()
    );
    assert_eq!(constants("6c2-glob-free", &board("")), ["Posture::Sitting"]);
}
