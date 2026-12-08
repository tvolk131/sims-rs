//! `.antics` v3.2 Wave 6C-Types-1 under the linter: the new `std::engine` enums and the
//! `ClosedDirections` bitflags on their words format canonically and lint clean. The lint does
//! not propose their variants for the numbers yet (a follow-up turns that on), and still
//! proposes the words' names for `person[N]` and `InterfaceMode` for `world.interface_mode`.
//! All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, compile_bytes, none, one};

const SRC: &str = r#"use std::time::is_night;

#[derive(Default)]
struct Board {
    n: i16,
}

impl Object for Board {
    const NAME: &str = "Board";
    const GUID: u32 = 0x7E00_6C73;
}

impl Board {
    #[bhav(id = 4400)]
    fn act(&mut self, sim: &mut Sim, world: &World) {
        if sim.posture == Posture::Sitting && sim.skin_tone != SkinTone::Dark {
            sim.posture = Posture::Standing;
        }
        match sim.route_result {
            RouteResult::Arrived => {
                self.n = 1;
            }
            RouteResult::SeatTaken | RouteResult::NoFreeSeat => {
                self.n = 2;
            }
            _ => {
                self.n = RouteResult::PersonInWay as i16;
            }
        }
        self.pace = Pace::Run;
        self.outdoor_rule = OutdoorRule::OutdoorsOnly;
        if self.snap_result == SnapResult::OffLot || world.time_of_day == TimeOfDay::Dusk {
            self.closed_directions.set(ClosedDirections::Back);
        }
        if self.closed_directions.contains(ClosedDirections::FrontLeft) || is_night() {
            self.n = 3;
        }
        if world.interface_mode == InterfaceMode::Buy {
            self.n = 4;
        }
    }
}
"#;

#[test]
fn wave6c_types1_syntax_formats_and_lints_clean() {
    compile_bytes(SRC);
    check_fmt_and_lint("wave6c_types1.antics", SRC);
}

/// An object whose tree runs `body`.
fn tree(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Board {{
    n: i16,
}}

impl Object for Board {{
    const NAME: &str = "Board";
    const GUID: u32 = 0x7E00_6C74;
}}

impl Board {{
    #[bhav(id = 4401)]
    fn act(&mut self, sim: &mut Sim, world: &World) {{
        {body}
    }}
}}
"#
    )
}

#[test]
fn the_new_variants_are_not_proposed_yet() {
    for body in [
        "if sim.posture == 1 {\n            self.n = 1;\n        }",
        "sim.posture = 0;",
        "if sim.route_result == 13 {\n            self.n = 1;\n        }",
        "sim.skin_tone = 2;",
        "self.pace = 1;",
        "self.outdoor_rule = 2;",
        "if self.snap_result != 1 {\n            self.n = 1;\n        }",
        "if world.time_of_day == 2 {\n            self.n = 1;\n        }",
        "self.closed_directions = 96;",
        "if self.closed_directions.has_bit(5) {\n            self.n = 1;\n        }",
    ] {
        let source = tree(body);
        compile_bytes(&source);
        none(&source, "untyped_engine_constant");
    }
}

#[test]
fn the_names_and_interface_mode_are_still_proposed() {
    for n in [0, 60, 62] {
        one(
            &tree(&format!("temp[0] = sim.person[{n}];")),
            "untyped_engine_field",
        );
    }
    one(
        &tree("if world.interface_mode == 2 {\n            self.n = 1;\n        }"),
        "untyped_engine_constant",
    );
}
