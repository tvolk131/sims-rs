//! `.antics` v3.2 Wave 6G-3 under the linter: `unused_decl` counts a later
//! `call_with_temps!(<call>)` as a read of each `#[temp(k)]` binding in scope (the call passes
//! the binding's register to its callee unnamed), and a user's file is offered no `temps` or
//! `temps(..)`. All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, none, of};
use sims_antics_lint::UNUSED_DECL;

/// An object whose public tree `t` (4200) runs `body`, beside the trees it calls.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Relay {{
    n: i16,
}}

impl Object for Relay {{
    const NAME: &str = "Relay";
    const GUID: u32 = 0x7E00_6631;
}}

impl Relay {{
    #[bhav(id = 4201)]
    fn pair(&mut self, sim: &mut Sim, #[temp(0)] a: i16, #[temp(1)] b: i16) {{
        self.n = a - b;
    }}

    #[bhav(id = 4200)]
    pub fn t(&mut self, sim: &mut Sim) -> bool {{
{body}
        self.n > 1
    }}
}}
"#
    )
}

#[test]
fn call_with_temps_reads_each_temp_binding_in_scope() {
    for body in [
        // A statement, a condition and a nested block, each after the binding.
        "        #[temp(0)]\n        let roll = random(4);\n        unsafe {\n            call_with_temps!(self.pair(sim));\n        }",
        "        #[temp(0)]\n        let roll = random(4);\n        #[temp(1)]\n        let level = self.n;\n        if self.n > 0 {\n            unsafe {\n                call_with_temps!(self.pair(sim));\n            }\n        }",
        // A binding declared, then set on a branch.
        "        #[temp(1)]\n        let level: i16;\n        if self.n > 0 {\n            level = 2;\n        } else {\n            level = 3;\n        }\n        unsafe {\n            temp[0] = 1;\n            call_with_temps!(self.pair(sim));\n        }",
    ] {
        let src = obj(body);
        none(&src, UNUSED_DECL);
        check_fmt_and_lint("call_with_temps reads its bindings", &src);
    }
}

#[test]
fn a_binding_no_call_reads_is_still_unused() {
    // Before the call, or a plain local beside it: no read.
    for (body, name) in [
        (
            "        unsafe {\n            call_with_temps!(self.pair(sim));\n        }\n        #[temp(0)]\n        let roll = random(4);",
            "roll",
        ),
        (
            "        let k = random(4);\n        unsafe {\n            call_with_temps!(self.pair(sim));\n        }",
            "k",
        ),
    ] {
        let found = of(&obj(body), UNUSED_DECL);
        assert!(
            found.len() == 1 && found[0].message.contains(&format!("`{name}`")),
            "{body}\n{found:#?}"
        );
    }
}

#[test]
fn a_users_temps_argument_gets_no_fix() {
    // The file does not build: the build names `call_with_temps!`, and the linter proposes
    // nothing that writes the retired forms back.
    for body in [
        "        unsafe {\n            temp[0] = 1;\n            temp[1] = 2;\n        }\n        self.pair(sim, temps);",
        "        self.pair(sim, temps(1, 2));",
    ] {
        let src = obj(body);
        let err = sims_antics::compile_v2_source(
            "synth.antics",
            &src,
            &sims_antics::PackResolverConfig::default(),
        )
        .expect_err("refused");
        assert!(
            err.to_string().contains("call_with_temps!"),
            "{body}\n{err}"
        );
        let diags = sims_antics_lint::lint_v2_source(&src, "synth.antics").unwrap_or_default();
        assert!(
            diags
                .iter()
                .filter_map(|d| d.fix.as_ref())
                .all(|f| f.edits.iter().all(|e| !e.replacement.contains("temps"))),
            "{body}\n{diags:#?}"
        );
    }
}
