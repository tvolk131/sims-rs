//! `.antics` v3.2 Wave 6G-3: `f(.., temps)` and `f(.., temps(..))` are gone from the language.
//! A user's file that passes `temps` or `temps(..)` as a call argument is refused, pointing to
//! `unsafe { call_with_temps!(..) }` or the typed call; `call_with_temps!` and the typed call
//! build as before. The lifter alone still writes both forms between its passes, under its
//! guard ([`sims_antics::v2::lift_syntax_scope`]). All sources are synthetic.

use crate::v2_helpers::{compile_bytes, expect_err, try_compile};
use sims_antics::v2::format_v2_source;

/// An object whose Sim tree `t` (4200) runs `body`, with the trees, helper and extern fns it
/// calls.
fn obj(body: &str) -> String {
    obj_with("", body)
}

/// [`obj`] with `items` as more object members.
fn obj_with(items: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Relay {{
    n: i16,
}}

impl Object for Relay {{
    const NAME: &str = "Relay";
    const GUID: u32 = 0x7E00_6630;
}}

extern mod g {{
    #[id(290)]
    fn two(a: i16, b: i16) -> bool;
}}

impl Relay {{
    #[bhav(id = 4201)]
    fn snap(&mut self, sim: &mut Sim, a: i16, b: i16) -> bool {{
        self.n = a + b;
        true
    }}

    #[bhav(id = 4202)]
    fn poke(&mut self, sim: &mut Sim, #[temp(0)] a: i16) {{
        self.n = a;
    }}

    fn helper(&mut self, a: i16) {{
        self.n = a;
    }}
{items}
    #[bhav(id = 4200)]
    fn t(&mut self, sim: &mut Sim, x: i16) {{
{body}
    }}
}}
"#
    )
}

/// What the compiler says of a bare `temps` argument.
const BARE: &str = "'temps' no longer passes the caller's temps as a call's arguments";
/// What it says of a `temps(..)` argument.
const STAGED: &str = "'temps(..)' no longer stages a call's arguments in the temps";

#[test]
fn a_bare_temps_argument_is_refused() {
    for body in [
        "        self.poke(sim, temps);",
        "        if self.snap(sim, temps) { self.n = 1; }",
        "        if g::two(temps) { self.n = 1; }",
        "        let v = self.snap(sim, temps);\n        self.n = v as i16;",
        // An inline helper never took the temps: the word is the same refusal.
        "        self.helper(temps);",
        // Nor does a call of one argument too many hide it behind an arity error.
        "        if self.snap(sim, x, temps) { self.n = 1; }",
    ] {
        expect_err(&obj(body), BARE);
        expect_err(&obj(body), "call_with_temps!");
    }
}

#[test]
fn a_staged_temps_argument_is_refused() {
    for body in [
        "        self.poke(sim, temps(7));",
        "        if self.snap(sim, temps(1, 2)) { self.n = 1; }",
        "        if !g::two(temps(x, 2)) { self.n = 1; }",
        "        self.n = if self.snap(sim, temps(1, 2)) { 1 } else { 2 };",
        "        temps(1);",
        "        unsafe { call_with_temps!(g::two(temps(1, 2))); }",
    ] {
        expect_err(&obj(body), STAGED);
        expect_err(&obj(body), "call_with_temps!");
    }
    // A parameter default and the formatter's parse refuse it too.
    expect_err(
        &obj_with(
            "    fn d(&mut self, a: i16 = temps(1)) {\n        self.n = a;\n    }\n",
            "        self.d();",
        ),
        STAGED,
    );
    let err = format_v2_source(&obj("        self.poke(sim, temps(7));"))
        .expect_err("fmt refuses temps(..)");
    assert!(err.to_string().contains(STAGED), "{err}");
}

#[test]
fn the_explicit_and_typed_forms_build_the_lifted_bytes() {
    // What the lift writes for `self.poke(sim, temps(7))` and `self.snap(sim, temps)`.
    let lift = |body: &str| {
        let _lift = sims_antics::v2::lift_syntax_scope();
        compile_bytes(&obj(body))
    };
    assert!(
        compile_bytes(&obj(
            "        unsafe { temp[0] = 7; call_with_temps!(self.poke(sim)); }"
        )) == lift("        self.poke(sim, temps(7));")
    );
    assert!(
        compile_bytes(&obj("        self.poke(sim, 7);"))
            == lift("        self.poke(sim, temps(7));")
    );
    assert!(
        compile_bytes(&obj(
            "        if unsafe { call_with_temps!(self.snap(sim)) } { self.n = 1; }"
        )) == lift("        if self.snap(sim, temps) { self.n = 1; }")
    );
}

#[test]
fn a_binding_named_temps_is_still_an_ordinary_argument() {
    // `temps` is no keyword: a local, a parameter or a `const` of that name is a word like any
    // other (the item names the lifter's form would reach stay reserved).
    for (items, body) in [
        (
            "",
            "        let temps = x + 1;\n        self.helper(temps);",
        ),
        (
            "",
            "        let temps = x + 1;\n        self.poke(sim, temps);",
        ),
        (
            "    const TEMPS_N: i16 = 2;\n",
            "        const temps: i16 = 3;\n        if self.snap(sim, temps, TEMPS_N) { self.n = 1; }",
        ),
    ] {
        let src = obj_with(items, body);
        if let Err(e) = try_compile(&src) {
            panic!("{e}\n{src}");
        }
    }
    expect_err(
        &obj_with(
            "    fn temps(&mut self, a: i16) {\n        self.n = a;\n    }\n",
            "        self.temps(1);",
        ),
        "cannot be named 'temps'",
    );
}
