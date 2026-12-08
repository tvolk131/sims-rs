//! `.antics` v3.2 Wave 6D-2B-Prep under the linter: `temp_binding` names a store read across
//! a bitflags test (`contains(Expansions::..)`) as it does across `has_bit(N)`, and a tail
//! inside `unsafe { .. }`, a tail before a `dead_nodes` footer and person words by name on
//! `me: &Actor` format canonically and lint clean. All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, compile_bytes};

/// An object whose tree `act` (4500, with `world: &World`) holds `body`.
fn act(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct SynthGate {{\n    level: i16,\n}}\n\nimpl Object for SynthGate {{\n    const NAME: &str = \"Synth Gate\";\n    const GUID: u32 = 0x7E00_6D42;\n}}\n\nimpl SynthGate {{\n    #[bhav(id = 4500)]\n    fn act(&mut self, world: &World) -> bool {{\n{body}    }}\n}}\n"
    )
}

/// The sources `temp_binding`'s proposals on `src` write, one per proposal.
fn proposals(src: &str) -> Vec<String> {
    let diags = sims_antics_lint::lint_v2_temp_bindings(src, "synth.antics").expect("lints");
    diags
        .iter()
        .filter(|d| d.rule == sims_antics_lint::TEMP_BINDING)
        .filter_map(|d| d.fix.as_ref())
        .map(|fix| {
            let mut edits = fix.edits.clone();
            edits.sort_by_key(|e| std::cmp::Reverse(e.start));
            let mut out = src.to_owned();
            for e in edits {
                out.replace_range(e.start..e.end, &e.replacement);
            }
            out
        })
        .collect()
}

#[test]
fn temp_binding_binds_across_a_flag_test() {
    for test in [
        "world.expansions.has_bit(2)",
        "world.expansions.contains(Expansions::Parties)",
        "!world.expansions.contains(Expansions::Pets)",
        "world.expansions.intersects(Expansions::Dating | Expansions::Magic)",
    ] {
        let raw = format!(
            "        temp[1] = self.level;\n        if {test} {{\n            self.level = temp[1] + 1;\n        }}\n        self.level = temp[1];\n        true\n"
        );
        let want = format!(
            "        #[temp(1)]\n        let value_1 = self.level;\n        if {test} {{\n            self.level = value_1 + 1;\n        }}\n        self.level = value_1;\n        true\n"
        );
        let src = act(&raw);
        let got = proposals(&src);
        assert_eq!(got, vec![act(&want)], "{test}");
        assert_eq!(compile_bytes(&got[0]), compile_bytes(&src), "{test}");
    }
}

/// A tree call in the range still keeps the store unnamed.
#[test]
fn temp_binding_stops_at_a_call_beside_the_flag_test() {
    let src = act(
        "        temp[1] = self.level;\n        if world.expansions.contains(Expansions::Parties) && self.tick() {\n            self.level = 1;\n        }\n        self.level = temp[1];\n        true\n",
    )
    .replace(
        "impl SynthGate {\n",
        "impl SynthGate {\n    #[bhav(id = 4502)]\n    fn tick(&mut self) -> bool {\n        self.level += 1;\n        self.level > 3\n    }\n\n",
    );
    assert_eq!(proposals(&src), Vec::<String>::new());
}

#[test]
fn the_new_forms_format_and_lint_clean() {
    check_fmt_and_lint(
        "unsafe tail",
        &act(
            "        unsafe {\n            self.level = temp[0];\n            temp[1] == 2\n        }\n",
        ),
    );
    check_fmt_and_lint(
        "tail before dead_nodes",
        &act(
            "        self.level = 1;\n        true\n        dead_nodes {\n            1: op 2(0, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: true;\n        }\n",
        ),
    );
    check_fmt_and_lint(
        "actor person words",
        "#[derive(Default)]\nstruct SynthGate {}\n\nimpl Object for SynthGate {\n    const NAME: &str = \"Synth Gate\";\n    const GUID: u32 = 0x7E00_6D42;\n}\n\nimpl SynthGate {\n    #[bhav(id = 4500)]\n    fn act(me: &mut Actor) -> bool {\n        me.interest_travel += 1;\n        me.zodiac == 3\n    }\n}\n",
    );
}
