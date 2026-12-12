//! `.antics` v3.4 Wave 10D-1: `call_with_temps!(f(w0, ..))` naming the callee's argument words,
//! and `let Some(o) = SetToNext::..find(|o| test) else { .. };`.
//!
//! - `call_with_temps!(f(..))` names either none of `f`'s argument words or all of them. A word
//!   already in its own temp (`temp[i]`, or the `#[temp(i)]` binding there) stores nothing; a
//!   literal, constant, local or parameter is stored to its temp, in parameter order, before
//!   the call. Either way the call is `call ID(temps)`: the bytes of the `temp[N] = ..;`
//!   statements and the argless macro it replaces.
//! - `let Some(o) = F.find(|o| test) else { .. };` walks from the start of the lot to the first
//!   object passing `test`, running the diverging `else` when the walk ends first. It is
//!   `stack_obj = 0;` and a loop of the step and the test, `o` staying in scope.
//!
//! All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, tree_lines};
use sims_antics::v2::{format_v2_source, is_v2_formatted};

const G: &str = "0x7F40_1D01";

/// An object with fields `n` and `m`, the `members`, the trees its calls name, and a tree `t`
/// (4500, `fn t(&mut self, sim: &mut Sim, world: &World, lot: &Lot, x: i16) -> bool`) running `body`.
fn obj(members: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Abacus {{
    n: i16,
    m: i16,
}}

impl Object for Abacus {{
    const NAME: &str = "Abacus";
    const GUID: u32 = {G};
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
    fn slot2(#[temp(2)] x: i16) -> bool;
    #[id(293)]
    fn one(a: i16) -> bool;
}}

extern mod other_g {{
    #[id(293)]
    fn one(a: i16, mode: Mode) -> bool;
}}

impl Abacus {{
    #[bhav(id = 4501)]
    fn snap(&mut self, sim: &mut Sim, a: i16, b: i16) -> bool {{
        self.n = a + b;
        true
    }}

    #[bhav(id = 4502)]
    fn mode(&mut self, sim: &mut Sim, m: Mode) {{
        self.n = m as i16;
    }}
{members}
    #[bhav(id = 4500)]
    fn t(&mut self, sim: &mut Sim, world: &World, lot: &Lot, x: i16) -> bool {{
        {body}
    }}
}}
"#
    )
}

fn body(b: &str) -> String {
    obj("", b)
}

/// Asserts two bodies of `t` compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (sa, sb) = (body(a), body(b));
    assert!(
        compile_named("a.antics", &sa).iff_bytes == compile_named("b.antics", &sb).iff_bytes,
        "{case}: the two spellings differ\n--- a ---\n{a}\n{}\n--- b ---\n{b}\n{}",
        air(&sa),
        air(&sb)
    );
}

/// The lines of tree `t`, its header dropped.
fn t_lines(b: &str) -> Vec<String> {
    tree_lines(&air(&body(b)), "t")[1..].to_vec()
}

// ---- call_with_temps!(f(words)) ------------------------------------------------------------

/// Words already in their own temps store nothing: the call is the argless macro's.
#[test]
fn own_temp_words_store_nothing() {
    for (case, named, argless) in [
        (
            "positional",
            "unsafe { call_with_temps!(self.snap(sim, temp[0], temp[1])); } true",
            "unsafe { call_with_temps!(self.snap(sim)); } true",
        ),
        (
            "extern",
            "unsafe { if call_with_temps!(g::two(temp[0], temp[1])) { self.n = 1; } } true",
            "unsafe { if call_with_temps!(g::two()) { self.n = 1; } } true",
        ),
        (
            "#[temp(N)] slots and #[stack_obj]",
            "let o: Object = self.n; if unsafe { call_with_temps!(g::near(o, temp[1], temp[0])) } { self.n = 1; } true",
            "let o: Object = self.n; if unsafe { call_with_temps!(g::near(o)) } { self.n = 1; } true",
        ),
        (
            "#[temp(2)] slot",
            "unsafe { if call_with_temps!(g::slot2(temp[2])) { self.n = 1; } } true",
            "unsafe { if call_with_temps!(g::slot2()) { self.n = 1; } } true",
        ),
        (
            "#[temp(N)] binding",
            "#[temp(0)] let a = 4; unsafe { call_with_temps!(self.snap(sim, a, temp[1])); } true",
            "#[temp(0)] let a = 4; unsafe { call_with_temps!(self.snap(sim)); } true",
        ),
    ] {
        same(case, named, argless);
    }
    let lines = t_lines("unsafe { call_with_temps!(self.snap(sim, temp[0], temp[1])); } true");
    assert!(
        !lines.iter().any(|l| l.contains(":=")),
        "no store: {lines:#?}"
    );
}

/// A literal, constant, local or parameter word is stored to its temp before the call, as
/// the `temp[N] = ..;` statement it replaces stores it.
#[test]
fn other_words_are_stored_like_staging_statements() {
    for (case, named, staged) in [
        (
            "literal",
            "unsafe { call_with_temps!(self.snap(sim, 5, temp[1])); } true",
            "temp[0] = 5; unsafe { call_with_temps!(self.snap(sim)); } true",
        ),
        (
            "const and parameter",
            "unsafe { call_with_temps!(self.snap(sim, LIMIT, x)); } true",
            "temp[0] = LIMIT; temp[1] = x; unsafe { call_with_temps!(self.snap(sim)); } true",
        ),
        (
            "negative literal at a #[temp(2)] slot",
            "unsafe { if call_with_temps!(g::slot2(-3)) { self.n = 1; } } true",
            "temp[2] = -3; unsafe { if call_with_temps!(g::slot2()) { self.n = 1; } } true",
        ),
        (
            "local",
            "let k = self.n; unsafe { call_with_temps!(self.snap(sim, temp[0], k)); } true",
            "let k = self.n; temp[1] = k; unsafe { call_with_temps!(self.snap(sim)); } true",
        ),
    ] {
        same(case, named, staged);
    }
    // A named word is checked against its parameter, so a callee taking an enum, which the
    // argless macro refuses, takes the variant.
    let lines = t_lines("unsafe { call_with_temps!(self.mode(sim, Mode::Work)); } true");
    assert!(
        lines.iter().any(|l| l.contains("temp[0] := 3"))
            && lines.iter().any(|l| l.contains("call 4502(temps)")),
        "{lines:#?}"
    );
}

#[test]
fn call_with_temps_words_refusals() {
    for (b, needle) in [
        (
            "unsafe { call_with_temps!(self.snap(sim, 1)); } true",
            "names either none of",
        ),
        (
            "unsafe { call_with_temps!(self.snap(sim, 1, 2, 3)); } true",
            "names either none of",
        ),
        // A temp read elsewhere than its own slot may have been overwritten.
        (
            "unsafe { call_with_temps!(self.snap(sim, temp[1], temp[0])); } true",
            "passes argument 'a'",
        ),
        // A word that runs code could overwrite an earlier store.
        (
            "unsafe { call_with_temps!(self.snap(sim, 1, random(4))); } true",
            "passes argument 'b'",
        ),
        (
            "unsafe { call_with_temps!(self.snap(sim, 1, self.n + 1)); } true",
            "passes argument 'b'",
        ),
        (
            "unsafe { call_with_temps!(self.snap(sim, temps)); } true",
            "already passes the caller's temps",
        ),
        (
            "unsafe { call_with_temps!(self.mode(sim, 3)); } true",
            "expects 'Mode'",
        ),
        (
            "unsafe { call_with_temps!(self.mode(sim)); } true",
            "not every word is",
        ),
        // Another declaration of the tree reads `temp[1]` as a `Mode`, and the call leaves it
        // as the caller's temp (review finding).
        (
            "unsafe { temp[1] = 99; if call_with_temps!(g::one(5)) { self.n = 1; } } true",
            "declares the same tree 293 with parameter 'mode'",
        ),
        (
            "unsafe { call_with_temps!(self.snap(sim, 1, 2)); } true",
            "only allowed inside 'unsafe { }'",
        ),
    ] {
        let b = b.replace(
            "unsafe { call_with_temps!(self.snap(sim, 1, 2)); }",
            "call_with_temps!(self.snap(sim, 1, 2));",
        );
        expect_err(&body(&b), needle);
    }
}

#[test]
fn call_with_temps_words_format_idempotently() {
    let src = body("unsafe { call_with_temps!(self.snap(sim, LIMIT, temp[1])); } true");
    let once = format_v2_source(&src).unwrap();
    assert!(is_v2_formatted(&once).expect("formats"), "{once}");
    assert_eq!(format_v2_source(&once).unwrap(), once);
}

// ---- let Some(o) = F.find(|o| test) else { .. }; ------------------------------------------

fn find(test: &str) -> String {
    format!("SetToNext::guid({G}).find({test})")
}

fn dest() -> String {
    format!("SetToNext::guid({G}).step(&mut obj)")
}

fn step() -> String {
    format!("SetToNext::guid({G}).step()")
}

/// The let-else is the reset and a loop of the step and the test, `obj` in scope after it.
#[test]
fn let_else_find_is_the_reset_and_the_step_loop() {
    let (d, s) = (dest(), step());
    for (case, a, b) in [
        (
            "#[stack_obj]",
            format!(
                "#[stack_obj] let Some(obj) = {} else {{ return false; }}; obj.attr[2] = 1; true",
                find("|o| o.attr[1] > 0")
            ),
            format!(
                "let mut obj: Object = 0; loop {{ if !{d} {{ return false; }} if obj.attr[1] > 0 {{ break; }} }} obj.attr[2] = 1; true"
            ),
        ),
        (
            "#[stack_obj] mut",
            format!(
                "#[stack_obj] let Some(mut obj) = {} else {{ return false; }}; obj.attr[2] = 1; true",
                find("|o| o.attr[1] > 0")
            ),
            format!(
                "let mut obj: Object = 0; loop {{ if !{d} {{ return false; }} if obj.attr[1] > 0 {{ break; }} }} obj.attr[2] = 1; true"
            ),
        ),
        (
            "stack_obj",
            format!(
                "let Some(obj) = {} else {{ return false; }}; obj.attr[2] = 1; true",
                find("|o| o.attr[1] == self.n")
            ),
            format!(
                "unsafe {{ stack_obj = 0; }} loop {{ if !{s} {{ return false; }} if unsafe {{ stack_obj.attr[1] }} == self.n {{ break; }} }} unsafe {{ stack_obj.attr[2] = 1; }} true"
            ),
        ),
        (
            "block closure with statements before its test",
            format!(
                "#[stack_obj] let Some(obj) = {} else {{ return false; }}; obj.attr[2] = 1; true",
                find("|o| { self.m = o.attr[3]; o.attr[1] > self.m }")
            ),
            format!(
                "let mut obj: Object = 0; loop {{ if !{d} {{ return false; }} self.m = obj.attr[3]; if obj.attr[1] > self.m {{ break; }} }} obj.attr[2] = 1; true"
            ),
        ),
        (
            "else that panics",
            format!(
                "#[stack_obj] let Some(obj) = {} else {{ self.n = 0; panic!(); }}; obj.attr[2] = 1; true",
                find("|o| o.attr[1] > 0")
            ),
            format!(
                "let mut obj: Object = 0; loop {{ if !{d} {{ self.n = 0; panic!(); }} if obj.attr[1] > 0 {{ break; }} }} obj.attr[2] = 1; true"
            ),
        ),
    ] {
        same(case, &a, &b);
    }
}

#[test]
fn let_else_find_refusals() {
    let t = find("|o| o.attr[1] > 0");
    for (b, needle) in [
        (
            format!("#[stack_obj] let Some(obj) = {t} else {{ self.n = 0; }}; true"),
            "else-block must diverge",
        ),
        (
            format!("#[stack_obj] if let Some(obj) = {t} {{ obj.attr[2] = 1; }} true"),
            "that only a 'let .. else' binds",
        ),
        (
            format!("let k = {t}.is_some(); true"),
            "that only a 'let .. else' binds",
        ),
        (
            format!(
                "#[stack_obj] let Some(obj) = {} else {{ return false; }}; true",
                find("|o| { if o.attr[3] > 0 { return true; } o.attr[1] > 0 }")
            ),
            "it cannot leave the search",
        ),
        (
            format!(
                "loop {{ #[stack_obj] let Some(obj) = {} else {{ return false; }}; if self.n > 0 {{ break; }} }} true",
                find("|o| { if o.attr[3] > 0 { break; } o.attr[1] > 0 }")
            ),
            "it cannot leave the search",
        ),
        (
            format!(
                "#[stack_obj] let Some(obj) = {} else {{ return false; }}; true",
                find("|o| { self.n = 1; o.attr[1] > 0; }")
            ),
            "ends in the test each object must pass",
        ),
        (
            format!(
                "loop {{ #[stack_obj] let Some(obj) = {t} else {{ break; }}; obj.attr[2] = 1; }} true"
            ),
            "label that loop and name it",
        ),
        // Review findings: the closure moving the cursor off the object under test, exits the
        // escape check missed, raw code in the else-block, an `if` test, type arguments.
        (
            format!(
                "let Some(obj) = {} else {{ return false; }}; obj.attr[2] = 1; true",
                find(
                    "|o| { let n = o.attr[1]; let other: Object = 7; self.m = other.attr[1]; n > 0 }"
                )
            ),
            "it cannot move the cursor",
        ),
        (
            format!(
                "#[stack_obj] let Some(obj) = {} else {{ return false; }}; true",
                find(
                    "|o| { self.m = SetToNext::person().first().is_some() as i16; o.attr[1] > 0 }"
                )
            ),
            "it cannot move the cursor",
        ),
        (
            format!(
                "#[stack_obj] let Some(obj) = {} else {{ return false; }}; true",
                find("|o| { if o.attr[3] > 0 { raw { return true; } } o.attr[1] > 0 }")
            ),
            "it cannot leave the search",
        ),
        (
            format!(
                "#[stack_obj] let Some(obj) = {} else {{ return false; }}; true",
                find("|o| { if o.attr[3] > 0 { panic!(); } o.attr[1] > 0 }")
            ),
            "it cannot leave the search",
        ),
        (
            format!(
                "#[stack_obj] let Some(obj) = {} else {{ loop {{ raw {{ break; }} }} }}; obj.attr[2] = 1; true",
                find("|_| true")
            ),
            "else-block holds raw code",
        ),
        (
            format!(
                "#[stack_obj] let Some(obj) = {} else {{ return false; }}; true",
                find("|o| { if o.attr[1] == 3 { true } else { false } }")
            ),
            "goes in parentheses",
        ),
        (
            format!(
                "#[stack_obj] let Some(obj) = SetToNext::guid({G}).find::<i16>(|o| o.attr[1] > 0) else {{ return false; }}; true"
            ),
            "takes no type arguments",
        ),
    ] {
        expect_err(&body(&b), needle);
    }
}

#[test]
fn let_else_find_formats_idempotently() {
    let src = body(&format!(
        "#[stack_obj] let Some(obj) = {} else {{ return false; }}; obj.attr[2] = 1; true",
        find("|o| { self.m = o.attr[3]; o.attr[1] > self.m }")
    ));
    let once = format_v2_source(&src).unwrap();
    assert!(is_v2_formatted(&once).expect("formats"), "{once}");
    assert_eq!(format_v2_source(&once).unwrap(), once);
}

/// A helper whose `find` moves the cursor is a moving helper: a handle the caller reads after
/// calling it is saved and put back, as for `first()` (review finding).
#[test]
fn a_helper_with_find_moves_the_cursor_as_first_does() {
    let helper = |f: &str| {
        obj(
            &format!(
                "    fn found(&mut self) -> bool {{\n        let Some(_) = SetToNext::guid({G}).{f} else {{ return false; }};\n        true\n    }}\n"
            ),
            "let saved: Object = self.n; if self.found() { saved.attr[2] = 1; } true",
        )
    };
    let lines = |f: &str| tree_lines(&air(&helper(f)), "t");
    let (with_find, with_first) = (lines("find(|o| o.attr[1] > 0)"), lines("first()"));
    // The caller saves `saved` before the call and puts it back before writing through it.
    let restores = |l: &[String]| l.iter().any(|l| l.contains(":= __v___cursor_saved"));
    assert!(
        restores(&with_first) && restores(&with_find),
        "find: {with_find:#?}\nfirst: {with_first:#?}"
    );
}
