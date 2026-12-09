//! `.antics` v3.2 Wave 6G-1: `call_with_temps!(<call>)`, the explicit pass-through. Inside
//! `unsafe { }` it calls a tree or an `extern mod` fn with the caller's temps as its arguments
//! (`call ID(temps)`), the bytes of `f(temps)` in every position a call takes. The call names
//! its Sim, context and `#[stack_obj]` arguments and no argument word. Also: a call whose
//! arguments are temps, locals, parameters and constants stages in place, storing only the
//! words not already in their temps. All sources are synthetic.
//!
//! Since v3.2 Wave 6G-3, `f(temps)` and `f(temps(..))` are the lifter's intermediate forms
//! alone: the byte-identity tests compile them under its guard
//! ([`sims_antics::v2::lift_syntax_scope`]), since the lift's last pass writes each one as
//! `call_with_temps!` on the strength of these bytes.

use crate::v2_helpers::{air, compile_named, expect_err, tree_lines, try_compile};
use sims_antics::v2::{format_v2_source, is_v2_formatted};

/// An object whose Sim tree `t` (4200, `-> bool`) runs `body`, with the trees and extern
/// declarations it calls.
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
    const GUID: u32 = 0x7E00_6610;
}}

enum Mode {{
    Rest = 0,
    Work = 3,
}}

const LIMIT: i16 = 9;

extern mod g {{
    #[id(290)]
    fn two(a: i16, b: i16) -> bool;
    #[id(291)]
    fn near(world: &World, #[stack_obj] o: Object, #[temp(1)] x: i16, y: i16) -> bool;
    #[id(292)]
    #[ret(temp = 0)]
    fn pick(#[temp(2)] x: i16) -> Option<i16>;
    #[id(293)]
    #[frame(args = 9)]
    fn wide() -> bool;
    #[id(294)]
    fn flag(on: bool) -> bool;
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

    #[bhav(id = 4203)]
    #[ret(temp = 0)]
    fn get(&self, sim: &mut Sim, a: i16) -> i16 {{
        a
    }}

    #[bhav(id = 4204)]
    fn mode(&mut self, sim: &mut Sim, m: Mode) {{
        self.n = m as i16;
    }}

    #[bhav(id = 4205)]
    fn on_it(&mut self, sim: &mut Sim, #[stack_obj] o: Object, a: i16) {{
        o.attr[1] = a;
    }}

    #[bhav(id = 4206)]
    fn tried(&mut self, sim: &mut Sim, a: i16) -> Result {{
        if a == 2 {{
            panic!();
        }}
        true
    }}

    fn helper(&mut self, a: i16) {{
        self.n = a;
    }}
{items}
    #[bhav(id = 4200)]
    fn t(&mut self, sim: &mut Sim, world: &World, x: i16) -> bool {{
{body}
        true
    }}
}}
"#
    )
}

/// The IFF bytes `src` compiles to.
#[track_caller]
fn iff(src: &str) -> Vec<u8> {
    compile_named("probe.antics", src).iff_bytes
}

/// Asserts two bodies of `t` build the same bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (sa, sb) = (obj(a), obj(b));
    assert!(
        iff(&sa) == iff(&sb),
        "{case}: the two spellings differ\n--- a ---\n{a}\n{}\n--- b ---\n{b}\n{}",
        air(&sa),
        air(&sb)
    );
}

/// `f`'s value, run under the lifter's guard, where `f(temps)` and `f(temps(..))` parse.
fn lifted<T>(f: impl FnOnce() -> T) -> T {
    let _lift = sims_antics::v2::lift_syntax_scope();
    f()
}

/// Asserts a user's body `explicit` builds the bytes of the lifter's spelling `temps` (built
/// under its guard).
#[track_caller]
fn same_as_lift(case: &str, explicit: &str, temps: &str) {
    let (sa, sb) = (obj(explicit), obj(temps));
    assert!(
        iff(&sa) == lifted(|| iff(&sb)),
        "{case}: the two spellings differ\n--- explicit ---\n{explicit}\n{}\n--- lift ---\n{temps}\n{}",
        air(&sa),
        lifted(|| air(&sb))
    );
}

/// Tree `t`'s `.air` lines for `body`.
#[track_caller]
fn t_lines(body: &str) -> Vec<String> {
    tree_lines(&air(&obj(body)), "t")
}

// ---- byte identity with the lifter's `f(temps)` ----------------------------------------------------------

#[test]
fn call_with_temps_builds_the_bytes_of_the_temps_pass_through() {
    for (case, explicit, temps) in [
        (
            "expression statement",
            "        unsafe { call_with_temps!(self.poke(sim)); }",
            "        self.poke(sim, temps);",
        ),
        (
            "? after the unsafe expression",
            "        unsafe { call_with_temps!(self.tried(sim)) }?;",
            "        self.tried(sim, temps)?;",
        ),
        (
            "? inside the block",
            "        unsafe { call_with_temps!(self.tried(sim))?; }",
            "        self.tried(sim, temps)?;",
        ),
        (
            "condition",
            "        if unsafe { call_with_temps!(self.snap(sim)) } { self.n = 1; }",
            "        if self.snap(sim, temps) { self.n = 1; }",
        ),
        (
            "negated condition",
            "        if !unsafe { call_with_temps!(self.snap(sim)) } { self.n = 1; }",
            "        if !self.snap(sim, temps) { self.n = 1; }",
        ),
        (
            "return",
            "        return unsafe { call_with_temps!(self.snap(sim)) };",
            "        return self.snap(sim, temps);",
        ),
        (
            "let",
            "        let v = unsafe { call_with_temps!(self.get(sim)) };\n        self.n = v;",
            "        let v = self.get(sim, temps);\n        self.n = v;",
        ),
        (
            "assignment",
            "        self.n = unsafe { call_with_temps!(self.get(sim)) };",
            "        self.n = self.get(sim, temps);",
        ),
        (
            "let Some",
            "        let Some(v) = unsafe { call_with_temps!(g::pick()) } else { return false; };\n        self.n = v;",
            "        let Some(v) = g::pick(temps) else { return false; };\n        self.n = v;",
        ),
        (
            "extern mod",
            "        if unsafe { call_with_temps!(g::two()) } { self.n = 1; }",
            "        if g::two(temps) { self.n = 1; }",
        ),
        (
            "#[stack_obj] extern argument",
            "        if unsafe { call_with_temps!(g::near(stack_obj)) } { self.n = 1; }",
            "        if g::near(stack_obj, temps(temp[0], temp[1])) { self.n = 1; }",
        ),
        (
            "#[stack_obj] tree argument",
            "        unsafe { call_with_temps!(self.on_it(sim, stack_obj)); }",
            "        self.on_it(sim, stack_obj, temps(temp[0]));",
        ),
        (
            "an enum parameter passes nothing by value",
            "        unsafe { temp[0] = 3; call_with_temps!(self.poke(sim)); }",
            "        unsafe { temp[0] = 3; }\n        self.poke(sim, temps);",
        ),
    ] {
        same_as_lift(case, explicit, temps);
        let air = t_lines(explicit);
        assert!(
            air.iter().any(|l| l.contains("(temps)")),
            "{case}: no pass-through call\n{air:#?}"
        );
    }
}

#[test]
fn a_global_and_a_semi_global_call_take_it_too() {
    // `std::globals` and a library-tagged `extern "Lib" mod` (a semi-global tree).
    let with = |body: &str| {
        format!(
            "use std::globals::*;\n{}",
            obj(body)
                .replacen(
                    "const GUID: u32 = 0x7E00_6610;",
                    "const GUID: u32 = 0x7E00_6610;\n    const SEMI_GLOBAL: &str = \"ProbeGlobals\";",
                    1,
                )
                .replacen(
                "extern mod g {",
                "extern \"ProbeGlobals\" mod probe {\n    #[id(8201)]\n    fn w(a: i16, b: i16) -> bool;\n}\n\nextern mod g {",
                1,
            )
        )
    };
    for (case, explicit, temps, node) in [
        (
            "globals",
            "        if !unsafe { call_with_temps!(globals::get_up()) } { return false; }",
            "        if !globals::get_up(temps) { return false; }",
            "if !call 382(temps) {",
        ),
        (
            "semi-globals",
            "        if unsafe { call_with_temps!(probe::w()) } { self.n = 1; }",
            "        if probe::w(temps) { self.n = 1; }",
            "if call 8201(temps) {",
        ),
    ] {
        let (a, b) = (with(explicit), with(temps));
        assert!(
            iff(&a) == lifted(|| iff(&b)),
            "{case}\n{}\n{}",
            air(&a),
            lifted(|| air(&b))
        );
        let lines = tree_lines(&air(&a), "t");
        assert!(lines.contains(&node.to_owned()), "{case}: {lines:#?}");
    }
}

#[test]
fn a_handle_passed_as_the_cursor_moves_it_first() {
    same_as_lift(
        "handle",
        "        let o: Object = self.n;\n        if unsafe { call_with_temps!(g::near(o)) } { self.n = 1; }",
        "        let o: Object = self.n;\n        if g::near(o, temps(temp[0], temp[1])) { self.n = 1; }",
    );
}

#[test]
fn bindings_and_analyses_read_it_as_the_pass_through() {
    // Each pair compiles alike (the lifter's spelling under its guard): to the same bytes, or
    // to the same refusal (with the spelling of the call as the only difference in the
    // message).
    for (case, explicit, temps) in [
        (
            "a #[temp] binding read after the call",
            "        #[temp(0)] let v = random(4);\n        unsafe { call_with_temps!(self.poke(sim)); }\n        self.n = v;",
            "        #[temp(0)] let v = random(4);\n        self.poke(sim, temps);\n        self.n = v;",
        ),
        (
            "a #[temp] binding feeding the call",
            "        #[temp(0)] let v = random(4);\n        unsafe { call_with_temps!(self.poke(sim)); }",
            "        #[temp(0)] let v = random(4);\n        self.poke(sim, temps);",
        ),
        (
            "a let read only on one path",
            "        let v;\n        if x > 1 { v = unsafe { call_with_temps!(self.get(sim)) }; }\n        self.n = v;",
            "        let v;\n        if x > 1 { v = self.get(sim, temps); }\n        self.n = v;",
        ),
        (
            "a let assigned by the call in a loop",
            "        let mut v = 0;\n        while v < 4 { v = unsafe { call_with_temps!(self.get(sim)) }; }\n        self.n = v;",
            "        let mut v = 0;\n        while v < 4 { v = self.get(sim, temps); }\n        self.n = v;",
        ),
    ] {
        let (a, b) = (
            try_compile(&obj(explicit)),
            lifted(|| try_compile(&obj(temps))),
        );
        match (&a, &b) {
            (Ok(ia), Ok(ib)) => assert!(ia == ib, "{case}: the bytes differ"),
            (Err(ea), Err(eb)) => assert_eq!(
                ea.replace("call_with_temps!(self.poke(sim))", "self.poke(sim, temps)")
                    .replace("call_with_temps!(self.get(sim))", "self.get(sim, temps)")
                    .split(": ")
                    .skip(1)
                    .collect::<Vec<_>>(),
                eb.split(": ").skip(1).collect::<Vec<_>>(),
                "{case}"
            ),
            _ => panic!("{case}: one spelling compiles and the other does not\n{a:?}\n{b:?}"),
        }
    }
}

#[test]
fn a_sim_or_cursor_binding_named_temps_is_an_argument() {
    // A Sim handle named `temps` is the call's Sim argument, not the pass-through.
    let src = obj_with(
        "    #[bhav(id = 4208)]\n    fn sims(&mut self, temps: &mut Sim) -> bool {\n        unsafe { call_with_temps!(self.snap(temps)) }\n    }\n",
        "",
    );
    let lines = tree_lines(&air(&src), "sims");
    assert!(
        lines.iter().any(|l| l.contains("call 4201(temps)")),
        "{lines:#?}"
    );
    // A cursor handle named `temps` is the call's `#[stack_obj]` argument.
    same(
        "cursor handle named temps",
        "        let temps: Object = self.n;\n        if unsafe { call_with_temps!(g::near(temps)) } { self.n = 1; }",
        "        let o: Object = self.n;\n        if unsafe { call_with_temps!(g::near(o)) } { self.n = 1; }",
    );
}

// ---- refusals ------------------------------------------------------------------------------

#[test]
fn call_with_temps_outside_unsafe_is_refused() {
    for body in [
        "        call_with_temps!(self.poke(sim));",
        "        if call_with_temps!(self.snap(sim)) { self.n = 1; }",
        "        let v = call_with_temps!(self.get(sim));\n        self.n = v;",
    ] {
        expect_err(&obj(body), "only allowed inside 'unsafe { }'");
        expect_err(&obj(body), "bypassing its parameter list");
    }
}

#[test]
fn call_with_temps_takes_one_call_and_no_argument_word() {
    for (body, needle) in [
        (
            "        unsafe { call_with_temps!(self.snap(sim, 1)); }",
            "names no argument word of its own",
        ),
        (
            "        unsafe { call_with_temps!(self.snap(sim, temp[0], temp[1])); }",
            "names no argument word of its own",
        ),
        (
            "        unsafe { call_with_temps!(g::two(x)); }",
            "names no argument word of its own",
        ),
        (
            "        unsafe { call_with_temps!(self.poke(sim, temps)); }",
            "already passes the caller's temps",
        ),
        (
            "        unsafe { call_with_temps!(g::two(temps(1, 2))); }",
            "'temps(..)' no longer stages a call's arguments",
        ),
        (
            "        unsafe { call_with_temps!(call_with_temps!(g::two())); }",
            "written once around a call",
        ),
        (
            "        unsafe { call_with_temps!(self.n); }",
            "takes a call of a tree or an 'extern mod' fn",
        ),
        (
            "        unsafe { call_with_temps!(g::two() && g::two()); }",
            "takes a call of a tree or an 'extern mod' fn",
        ),
        (
            "        unsafe { call_with_temps!(self.tried(sim)?); }",
            "'?' goes after 'call_with_temps!(..)'",
        ),
        (
            "        unsafe { call_with_temps!(g::two(), 1); }",
            "takes one call",
        ),
        (
            "        unsafe { call_with_temps!(self.poke()); }",
            "expects the Sim handle as its first argument",
        ),
        (
            "        unsafe { call_with_temps!(unsafe { g::two() }); }",
            "takes the call itself",
        ),
    ] {
        expect_err(&obj(body), needle);
    }
}

#[test]
fn call_with_temps_calls_only_trees_and_extern_fns() {
    for body in [
        // An inline helper.
        "        unsafe { call_with_temps!(self.helper()); }",
        // A builtin.
        "        unsafe { call_with_temps!(random(4)); }",
        // A builtin method.
        "        unsafe { call_with_temps!(self.refresh()); }",
    ] {
        expect_err(&obj(body), "is neither");
    }
}

#[test]
fn an_inline_helper_tail_is_checked_too() {
    // The tail of a helper inlined as a test is lowered without a statement of its own; the
    // dead `false &&` arm folds away, and the builtin inside is refused all the same.
    for call in [
        "        if self.test() { self.n = 1; }",
        "        if x > 1 && self.test() { self.n = 1; }",
    ] {
        expect_err(
            &obj_with(
                "    fn test(&mut self) -> bool {\n        false && unsafe { call_with_temps!(can_afford(1)) }\n    }\n",
                call,
            ),
            "is neither",
        );
    }
}

#[test]
fn call_with_temps_keeps_the_pass_through_checks() {
    // A frame wider than the 8 temps.
    expect_err(
        &obj("        if unsafe { call_with_temps!(g::wide()) } { self.n = 1; }"),
        "'call_with_temps!(..)' passes the 8 temps, and g::wide reads 9 argument words",
    );
    // A parameter not every word is.
    expect_err(
        &obj("        if unsafe { call_with_temps!(g::flag()) } { self.n = 1; }"),
        "its parameter 'on' is a 'bool'",
    );
    expect_err(
        &obj("        unsafe { call_with_temps!(self.mode(sim)); }"),
        "its parameter 'm' is a 'Mode'",
    );
    expect_err(
        &obj_with(
            "    #[bhav(id = 4207)]\n    fn aim(&mut self, sim: &mut Sim, o: Relay) {\n        o.attr[1] = 1;\n    }\n",
            "        unsafe { call_with_temps!(self.aim(sim)); }",
        ),
        "its parameter 'o' is a 'Relay'",
    );
}

// ---- formatting ----------------------------------------------------------------------------

#[test]
fn call_with_temps_formats_as_a_macro_around_its_call() {
    let body = "        unsafe{call_with_temps!( self.poke( sim ) );}\n        if !unsafe{ call_with_temps!(self.snap(sim)) }{ self.n = 1; }\n        let Some(v) = unsafe { call_with_temps!(g::pick())} else { return false; };\n        self.n = v;";
    let src = obj(body);
    let once = format_v2_source(&src).expect("format");
    for want in [
        "unsafe {\n            call_with_temps!(self.poke(sim));\n        }",
        "if !unsafe { call_with_temps!(self.snap(sim)) } {",
        "let Some(v) = unsafe { call_with_temps!(g::pick()) } else {",
    ] {
        assert!(once.contains(want), "missing `{want}` in:\n{once}");
    }
    assert_eq!(format_v2_source(&once).expect("format twice"), once);
    assert!(is_v2_formatted(&once).expect("check"));
    assert_eq!(iff(&src), iff(&once));
}

#[test]
fn an_unsafe_inside_it_is_refused_by_every_parse() {
    // The compile parse erases an `unsafe { }` wrapper; the token check refuses it there as
    // the formatter's parse does.
    let src = obj("        unsafe { call_with_temps!(unsafe { g::two() }); }");
    expect_err(&src, "takes the call itself");
    let err = format_v2_source(&src).expect_err("fmt refuses it too");
    assert!(err.to_string().contains("takes the call itself"), "{err}");
}

// ---- in-place staging of locals, parameters and constants ----------------------------------

#[test]
fn a_word_in_its_temp_and_a_local_stage_with_no_copy() {
    // `value` is `temp[0]` itself: of the stores, only `temp[1]`'s is needed.
    let typed = "        #[temp(0)] let value = random(4);\n        let slot_2 = self.n;\n        if self.snap(sim, value, slot_2) { self.n = 1; }";
    let lines = t_lines(typed);
    let call = lines
        .iter()
        .position(|l| l.starts_with("if call 4201(temps)"))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(
        lines[call - 1].starts_with("temp[1] := ") && !lines[call - 1].contains("temp[0]"),
        "{lines:#?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("__arg") || l == "temp[0] := temp[0];"),
        "{lines:#?}"
    );
    same(
        "the explicit spelling",
        typed,
        "        #[temp(0)] let value = random(4);\n        let slot_2 = self.n;\n        unsafe { temp[1] = slot_2; }\n        if unsafe { call_with_temps!(self.snap(sim)) } { self.n = 1; }",
    );
}

#[test]
fn parameters_and_constants_stage_in_place_too() {
    for (arg, word) in [
        ("x", "param[0]"),
        ("LIMIT", "9"),
        ("Mode::Work as i16", "3"),
        ("5", "5"),
    ] {
        let lines = t_lines(&format!(
            "        unsafe {{ temp[0] = 7; }}\n        if self.snap(sim, temp[0], {arg}) {{ self.n = 1; }}"
        ));
        assert!(
            !lines.iter().any(|l| l.contains("__arg")),
            "{arg}: {lines:#?}"
        );
        assert!(
            lines.contains(&format!("temp[1] := {word};")),
            "{arg}: {lines:#?}"
        );
    }
}

/// Tree `t`'s `.air` lines for `g::two(temp[1], arg)` with `temp[1]` staged first, beside a
/// `#[bcon]` table `library_consts`.
#[track_caller]
fn with_bcon(arg: &str) -> Vec<String> {
    let src = obj(&format!(
        "        let k = random(4);\n        unsafe {{ temp[1] = k; }}\n        if g::two(temp[1], {arg}) {{ self.n = 1; }}"
    ))
    .replacen(
        "extern mod g {",
        "#[bcon]\nextern mod library_consts {\n    #[addr(16896)]\n    const g260_0: i16;\n}\n\nextern mod g {",
        1,
    );
    tree_lines(&air(&src), "t")
}

#[test]
fn a_constant_or_parameter_before_a_temp_needs_no_snapshot() {
    // The temp is read where it is stored, so nothing before it is copied; the last store is
    // the temp into itself (as Wave 4B keeps it).
    for (arg, word) in [("Mode::Work as i16", "3"), ("x", "param[0]")] {
        let lines = t_lines(&format!(
            "        unsafe {{ temp[1] = 7; }}\n        if self.snap(sim, {arg}, temp[1]) {{ self.n = 1; }}"
        ));
        assert!(
            !lines.iter().any(|l| l.contains("__arg")),
            "{arg}: {lines:#?}"
        );
        let at = lines
            .iter()
            .position(|l| l == &format!("temp[0] := {word};"))
            .unwrap_or_else(|| panic!("{arg}: {lines:#?}"));
        assert_eq!(lines[at + 1], "temp[1] := temp[1];", "{arg}: {lines:#?}");
    }
}

#[test]
fn a_word_that_may_fault_or_run_code_keeps_the_copying_form() {
    // A call (it clobbers the temps) and a BCON entry read at run time stay in the copying
    // form: each operand is saved before any temp is stored.
    for arg in ["self.get(sim, 2)", "library_consts::g260_0"] {
        let lines = with_bcon(arg);
        assert!(
            lines.iter().any(|l| l.starts_with("let __arg")),
            "{arg}: {lines:#?}"
        );
    }
    // An attribute is no in-place operand either; the existing copy folding still saves
    // `temp[1]` into `temp[0]` before `temp[1]` takes the attribute.
    for arg in ["self.n", "stack_obj.attr[0]"] {
        let lines = with_bcon(arg);
        let saved = lines.iter().position(|l| l == "temp[0] := temp[1];");
        let stored = lines.iter().position(|l| l == "temp[1] := stack.attr[0];");
        assert!(saved.is_some() && saved < stored, "{arg}: {lines:#?}");
    }
    // A local stages in place: `temp[0]` takes `temp[1]` before `temp[1]` takes the local.
    let lines = t_lines(
        "        let k = random(4);\n        let j = self.n;\n        unsafe { temp[1] = k; }\n        if g::two(temp[1], j) { self.n = 1; }",
    );
    assert!(!lines.iter().any(|l| l.contains("__arg")), "{lines:#?}");
    let first = lines
        .iter()
        .position(|l| l == "temp[0] := temp[1];")
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(lines[first + 1].starts_with("temp[1] := "), "{lines:#?}");
}
