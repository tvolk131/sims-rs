//! `.antics` v3.2 Wave 6C-Types-1 under the linter: the new `std::engine` enums and the
//! `ClosedDirections` bitflags on their words format canonically and lint clean, and the lint
//! proposes the words' names for `person[N]` and `InterfaceMode` for `world.interface_mode`.
//! Since Wave 6C-Types-2 it proposes their variants for the numbers too
//! (`v3_2_wave6c_types2_lint.rs`). All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, compile_bytes, one};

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
        if self.snap_result == SnapResult::OffLot || world.time_of_day != TimeOfDay::Dusk {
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
pub(crate) fn tree(body: &str) -> String {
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
