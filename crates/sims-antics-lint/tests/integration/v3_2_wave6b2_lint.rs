//! `.antics` v3.2 Wave 6B-2 under the linter: an enum state machine, a `#[rel_row]` enum, the
//! named person words and `Expansions` bits, and an extern call with contexts and `#[temp(N)]`
//! parameters format canonically and lint clean. The lint does not yet propose the new names
//! for their numbers (the lift writes them in a follow-up), and still proposes the older ones.
//! All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, compile_bytes, none, one};

const SRC: &str = r#"enum PlantState {
    Healthy,
    Thirsty,
    Wilted = 5,
}

#[rel_row]
enum Bond {
    Met = 3,
    Gifts = 4,
}

#[derive(Default)]
struct Plant {
    state: PlantState,
    n: i16,
}

impl Object for Plant {
    const NAME: &str = "Plant";
    const GUID: u32 = 0x7E00_6B20;
}

extern mod g {
    #[id(283)]
    fn pair(neighborhood: &Neighborhood, #[temp(0)] x: i16, #[temp(1)] y: i16) -> Result;
}

impl Plant {
    #[bhav(id = 4201)]
    fn grow(&mut self, sim: &mut Sim, world: &World, neighborhood: &Neighborhood) {
        if self.state == PlantState::Thirsty {
            self.state = PlantState::Wilted;
        }
        match self.state {
            PlantState::Healthy => {
                self.n = sim.interest_outdoors;
            }
            PlantState::Thirsty => {
                sim.zodiac = 3;
            }
            PlantState::Wilted => {
                Rel::from_me().column(Bond::Met).set(1);
            }
        }
        if world.expansions.contains(Expansions::Parties) {
            Rel::from_me().column(RelColumn::Lifetime).set(2);
        }
        g::pair(self.n, 2)?;
    }
}
"#;

#[test]
fn wave6b2_syntax_formats_and_lints_clean() {
    compile_bytes(SRC);
    check_fmt_and_lint("wave6b2.antics", SRC);
}

/// An object whose tree runs `body`.
fn tree(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Plant {{
    n: i16,
}}

impl Object for Plant {{
    const NAME: &str = "Plant";
    const GUID: u32 = 0x7E00_6B21;
}}

impl Plant {{
    #[bhav(id = 4300)]
    fn act(&mut self, sim: &mut Sim, world: &World) {{
        {body}
    }}
}}
"#
    )
}

#[test]
fn the_new_names_are_not_proposed_yet() {
    for body in [
        "temp[0] = sim.person[70];",
        "temp[0] = sim.person[46];",
        "temp[0] = stack_obj.person[72];",
    ] {
        let source = tree(body);
        compile_bytes(&source);
        none(&source, "untyped_engine_field");
    }
    for bit in [1, 2, 5] {
        let source = tree(&format!(
            "if world.expansions.has_bit({bit}) {{\n            temp[0] = 1;\n        }}"
        ));
        compile_bytes(&source);
        none(&source, "untyped_engine_constant");
    }
}

#[test]
fn the_older_names_are_still_proposed() {
    one(&tree("temp[0] = sim.person[80];"), "untyped_engine_field");
    one(
        &tree("if world.expansions.has_bit(3) {\n            temp[0] = 1;\n        }"),
        "untyped_engine_constant",
    );
}
