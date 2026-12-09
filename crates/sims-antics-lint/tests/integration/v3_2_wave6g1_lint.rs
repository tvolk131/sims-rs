//! `.antics` v3.2 Wave 6G-1 under the linter: `call_with_temps!(<call>)` (the explicit
//! pass-through, inside `unsafe { }`) names the tree or `extern mod` fn it calls, so no
//! `dead_code` reports the callee; the `unsafe` around it is needed; `temp_binding` names no
//! store it reads and `prefer_positional_param` adds no `temps` argument to its call; and its
//! sources format and lint clean. All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, compile_bytes, fix_rule, none, of};
use sims_antics_lint::{DEAD_CODE, PREFER_POSITIONAL_PARAM, TEMP_BINDING, UNUSED_UNSAFE};

/// An object whose public tree `t` (4200) runs `body`, beside the private trees and the
/// `extern mod` fns it calls (each called by some body below).
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Relay {{
    n: i16,
}}

impl Object for Relay {{
    const NAME: &str = "Relay";
    const GUID: u32 = 0x7E00_6611;
}}

extern mod g {{
    #[id(290)]
    fn two(a: i16, b: i16) -> bool;
    #[id(291)]
    fn near(#[stack_obj] o: Object, #[temp(1)] x: i16, y: i16) -> bool;
}}

impl Relay {{
    #[bhav(id = 4201)]
    fn snap(&mut self, sim: &mut Sim, a: i16, b: i16) -> bool {{
        self.n = a + b;
        self.n > 2
    }}

    #[bhav(id = 4202)]
    fn poke(&mut self, sim: &mut Sim) {{
        self.n = 1;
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

/// Bodies of `t` calling each tree and `extern mod` fn through `call_with_temps!(..)`, in a
/// statement, a condition and a `let`.
const BODIES: [&str; 3] = [
    "        unsafe {\n            temp[0] = 1;\n            temp[1] = 2;\n            call_with_temps!(self.poke(sim));\n        }\n        let v = unsafe { call_with_temps!(self.snap(sim)) };\n        if v {\n            self.n = 2;\n        }",
    "        unsafe {\n            call_with_temps!(self.poke(sim));\n        }\n        if !unsafe { call_with_temps!(self.snap(sim)) } {\n            self.n = 1;\n        }\n        unsafe {\n            temp[0] = 4;\n        }\n        if unsafe { call_with_temps!(g::two()) } {\n            self.n = 1;\n        }",
    "        let k = self.n;\n        unsafe {\n            temp[0] = k;\n            temp[1] = 2;\n        }\n        if unsafe { call_with_temps!(g::near(stack_obj)) } {\n            self.n = 1;\n        }\n        unsafe {\n            call_with_temps!(self.poke(sim));\n            call_with_temps!(self.snap(sim));\n        }",
];

#[test]
fn its_unsafe_is_needed_and_its_callee_is_called() {
    for body in BODIES {
        let src = obj(body);
        none(&src, UNUSED_UNSAFE);
        // `g::two` and `g::near` are called by one body each; the trees by all.
        let dead = of(&src, DEAD_CODE);
        assert!(
            dead.iter()
                .all(|d| !d.message.contains("snap") && !d.message.contains("poke")),
            "{dead:#?}"
        );
    }
}

#[test]
fn its_sources_format_and_lint_clean() {
    for body in BODIES {
        check_fmt_and_lint("call_with_temps", &obj(body));
    }
}

/// An object whose tree `act` (4500) runs `body`, beside the tree `pair` (4501) of two words.
fn act(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct SynthGate {{\n    level: i16,\n}}\n\nimpl Object for SynthGate {{\n    const NAME: &str = \"Synth Gate\";\n    const GUID: u32 = 0x7E00_6612;\n}}\n\nimpl SynthGate {{\n    #[bhav(id = 4501)]\n    fn pair(&mut self, a: i16, b: i16) -> bool {{\n        self.level = a - b;\n        self.level > 0\n    }}\n\n    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n}}\n"
    )
}

/// The rule names of `temp_binding`'s proposals on `src`.
fn temp_bindings(src: &str) -> Vec<String> {
    sims_antics_lint::lint_v2_temp_bindings(src, "synth.antics")
        .expect("lints")
        .into_iter()
        .filter(|d| d.rule == TEMP_BINDING)
        .map(|d| d.message)
        .collect()
}

#[test]
fn temp_binding_names_no_word_it_passes() {
    // `f(temps)` after the stores of its words is the third shape: `f(temps(word_0, word_1))`,
    // the lifter's intermediate forms, which parse under its guard alone (v3.2 Wave 6G-3).
    let lift = sims_antics::v2::lift_syntax_scope();
    let words = "        temp[0] = self.level;\n        temp[1] = 2;\n";
    let temps = act(&format!(
        "{words}        if self.pair(temps) {{\n            self.level = 1;\n        }}\n        true\n"
    ));
    assert_eq!(temp_bindings(&temps).len(), 1, "{temps}");
    let temps_bytes = compile_bytes(&temps);
    drop(lift);
    // A user's file is offered no `temps(..)`: the shape is the lifter's alone.
    assert_eq!(temp_bindings(&temps), Vec::<String>::new());
    // `call_with_temps!(..)` reads them by register, unnamed: no proposal.
    let explicit = act(&format!(
        "{words}        if unsafe {{ call_with_temps!(self.pair()) }} {{\n            self.level = 1;\n        }}\n        true\n"
    ));
    assert_eq!(compile_bytes(&explicit), temps_bytes);
    assert_eq!(temp_bindings(&explicit), Vec::<String>::new());
    // A store read by register after it: the call may write the temp, so the range stops at
    // it, as at any call.
    let after = act(
        "        temp[0] = self.level;\n        if unsafe { call_with_temps!(self.pair()) } {\n            self.level = temp[0];\n        }\n        true\n",
    );
    assert_eq!(temp_bindings(&after), Vec::<String>::new());
}

#[test]
fn positional_params_add_no_temps_inside_it() {
    // The subject is `prefer_positional_param`, whose input is the lift's internal
    // `#[param(N)]` binding: it runs in the lift's scope.
    let _legacy = sims_antics::v2::lift_syntax_scope();
    let src = act(
        "        unsafe {\n            temp[0] = 3;\n        }\n        unsafe { call_with_temps!(self.tone()) }\n    }\n\n    #[bhav(id = 4502, args = 1)]\n    fn tone(&mut self) -> bool {\n        #[param(0)] let tone: i16;\n        self.level = tone;\n        true\n",
    );
    // Extra parentheses around the call change nothing.
    for wrapped in [
        "call_with_temps!(self.tone())",
        "call_with_temps!((self.tone()))",
    ] {
        let src = src.replace("call_with_temps!(self.tone())", wrapped);
        let (found, out) = fix_rule(&src, PREFER_POSITIONAL_PARAM);
        assert_eq!(found.len(), 1, "{wrapped}: {found:#?}");
        assert!(
            out.contains("fn tone(&mut self, tone: i16) -> bool {"),
            "{out}"
        );
        assert!(out.contains(&format!("unsafe {{ {wrapped} }}")), "{out}");
    }
}
