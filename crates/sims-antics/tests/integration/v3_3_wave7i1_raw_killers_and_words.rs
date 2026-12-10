//! `.antics` v3.3 Wave 7I-1: compiler support that lets lifted code drop `raw {}` blocks, and
//! two engine words checked against the VM.
//!
//! - A test of `x.sprite_flags[N]` on the stack object, with `N` a literal, reads its cell in
//!   place after the index setup (`temp[0] := N;`), with no scratch local, so the lifter can
//!   spell the corpus's `scope(27, 0)` tests with it. A store already built the raw bytes (its
//!   copy folds away). A variable index keeps its copy, which is how the corpus spells that
//!   test.
//! - `FindLocation::pad(1, v)` spells operand byte 1, which only `NearLocal` (flag bit 0) reads.
//! - `runs_while_paused` is object data word 60 and `away_badge` is person word 87.
//!
//! All sources are synthetic.

use crate::v2_helpers::{air, compile_err, compile_named, expect_err, tree_lines};

/// An object with states `n` and `m`, and a tree `t` (4300) whose stack object is `obj`, running
/// `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    n: i16,
    m: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0719;
}}

impl Ledger {{
    #[bhav(id = 4300)]
    fn t(&mut self, p0: i16, #[stack_obj] obj: Object) {{
        {body}
    }}
}}
"#
    )
}

fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// The lines of tree `t` for `body`, its header dropped.
#[track_caller]
fn lines(body: &str) -> Vec<String> {
    tree_lines(&air(&obj(body)), "t")[1..].to_vec()
}

#[track_caller]
fn same_lines(body: &str, want: &[&str]) {
    let got = lines(body);
    assert_eq!(got, want, "tree t of:\n{body}\ngot:\n{}", got.join("\n"));
}

/// Asserts two tree bodies compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (a, b) = (obj(a), obj(b));
    assert!(
        iff("a.antics", &a) == iff("b.antics", &b),
        "{case}: the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        tree_lines(&air(&a), "t").join("\n"),
        tree_lines(&air(&b), "t").join("\n"),
    );
}

// ---- sprite_flags[N] in place ------------------------------------------------------------------

#[test]
fn a_literal_sprite_flag_test_reads_its_cell_in_place() {
    same_lines(
        "if obj.sprite_flags[2] == 1 { self.n = 1; }",
        &[
            "temp[0] := 2;",
            "if scope(27, 0) == 1 {",
            "my.attr[0] := 1;",
            "}",
            "return true;",
        ],
    );
}

#[test]
fn a_literal_sprite_flag_test_builds_the_raw_bytes() {
    same(
        "sprite_flags[2] == 1",
        "if obj.sprite_flags[2] == 1 { self.n = 1; }",
        "raw { temp[0] := 2; if scope(27, 0) == 1 { my.attr[0] := 1; } }",
    );
}

#[test]
fn a_literal_sprite_flag_store_builds_the_raw_bytes() {
    same(
        "self.n = sprite_flags[4]",
        "self.n = obj.sprite_flags[4];",
        "raw { temp[0] := 4; my.attr[0] := scope(27, 0); }",
    );
}

#[test]
fn a_literal_sprite_flag_store_folds_its_copy() {
    same_lines(
        "self.n = obj.sprite_flags[4];",
        &[
            "temp[0] := 4;",
            "my.attr[0] := scope(27, 0);",
            "return true;",
        ],
    );
}

#[test]
fn a_sprite_flag_in_arithmetic_keeps_its_copy() {
    // Only a compare operand that is the cell itself is read in place; the copy into the
    // arithmetic's local is the one an in-place read would make, so the bytes are the same.
    let got = lines("if obj.sprite_flags[2] + 1 == 2 { self.n = 1; }");
    assert!(
        got.iter().any(|l| l.contains("__fdata")),
        "{}",
        got.join("\n")
    );
}

#[test]
fn a_variable_sprite_flag_index_keeps_its_copy() {
    let got = lines("let k = self.m; if obj.sprite_flags[k] == 1 { self.n = 1; }");
    assert!(
        got.iter().any(|l| l.contains("__fdata")),
        "{}",
        got.join("\n")
    );
}

#[test]
fn a_left_sprite_flag_against_a_cell_is_read_before_the_right_cell() {
    // Expression reads its right operand first. A left cell read in place would be read after
    // `stack_obj.person[0]`, which faults on an object that is no person: the cell is copied
    // first, so the sprite read (and its fault) still comes first.
    let got = lines("if obj.sprite_flags[2] == obj.person[0] { self.n = 1; }");
    let copy = got
        .iter()
        .position(|l| l.ends_with("= scope(27, 0);"))
        .unwrap_or_else(|| panic!("{}", got.join("\n")));
    let test = got
        .iter()
        .position(|l| l.starts_with("if ") && l.contains("stack.person[0]"))
        .unwrap_or_else(|| panic!("{}", got.join("\n")));
    assert!(copy < test, "{}", got.join("\n"));
    assert!(!got[test].contains("scope(27"), "{}", got.join("\n"));
}

#[test]
fn a_temp_0_compare_snapshots_temp_0_before_the_index_setup() {
    same_lines(
        "if unsafe { temp[0] } == obj.sprite_flags[2] { self.n = 1; }",
        &[
            "let __cmp_l_0 = temp[0];",
            "temp[0] := 2;",
            "if __cmp_l_0 == scope(27, 0) {",
            "my.attr[0] := 1;",
            "}",
            "return true;",
        ],
    );
}

#[test]
fn two_sprite_flags_in_one_test_read_the_first_before_the_second_setup() {
    let got = lines("if obj.sprite_flags[2] == obj.sprite_flags[3] { self.n = 1; }");
    let snap = got
        .iter()
        .position(|l| l.ends_with("= scope(27, 0);"))
        .unwrap_or_else(|| panic!("{}", got.join("\n")));
    let second = got
        .iter()
        .position(|l| l == "temp[0] := 3;")
        .unwrap_or_else(|| panic!("{}", got.join("\n")));
    assert!(snap < second, "{}", got.join("\n"));
}

#[test]
fn a_sprite_flag_copied_to_another_is_read_before_the_store_setup() {
    same_lines(
        "obj.sprite_flags[3] = obj.sprite_flags[2];",
        &[
            "temp[0] := 2;",
            "let __fdata_0 = scope(27, 0);",
            "temp[0] := 3;",
            "scope(27, 0) := __fdata_0;",
            "return true;",
        ],
    );
}

#[test]
fn another_object_s_sprite_flag_is_read_through_the_stack_object() {
    // `h` becomes the stack object for the read, so the cell is still read in place; `obj`'s
    // later write switches back to it.
    let got = lines("let h: Object = self.m; if h.sprite_flags[2] == 1 { obj.attr[0] = 1; }");
    let at = |want: &str| {
        got.iter()
            .position(|l| l == want)
            .unwrap_or_else(|| panic!("no '{want}' in:\n{}", got.join("\n")))
    };
    assert!(at("stack_obj := my.attr[1];") < at("if scope(27, 0) == 1 {"));
    assert!(
        got.iter()
            .any(|l| l.starts_with("stack_obj := ") && l != "stack_obj := my.attr[1];"),
        "{}",
        got.join("\n")
    );
}

// ---- FindLocation::pad -------------------------------------------------------------------------

#[test]
fn find_location_pads_its_unread_local_byte() {
    let got = lines("FindLocation::new(1).flags(2).pad(1, 3).run();");
    assert!(
        got.iter()
            .any(|l| l.starts_with("find_location(mode: 1, flags: 2)") && l.contains("pad(1: ")),
        "{}",
        got.join("\n")
    );
    assert_ne!(
        iff(
            "a.antics",
            &obj("FindLocation::new(1).flags(2).pad(1, 3).run();")
        ),
        iff("b.antics", &obj("FindLocation::new(1).flags(2).run();")),
        "the pad byte reaches the operand"
    );
}

#[test]
fn find_location_refuses_a_pad_on_a_read_byte() {
    expect_err(
        &obj("FindLocation::new(1).flags(3).pad(1, 3).run();"),
        "name it with '.local(var)'",
    );
    expect_err(
        &obj("let x = 2; FindLocation::new(1).flags(2).local(x).pad(1, 3).run();"),
        "name it with '.local(var)'",
    );
    // The error points at the `.pad(1, ..)` that conflicts, not at an earlier pad.
    let body = "FindLocation::new(1).pad(3, 4).flags(3).pad(1, 3).run();";
    let src = obj(body);
    let err = compile_err(&src);
    let line = src
        .lines()
        .position(|l| l.contains(body))
        .expect("body line")
        + 1;
    let col = src
        .lines()
        .nth(line - 1)
        .unwrap()
        .find(".pad(1")
        .expect("pad(1)")
        + 2;
    assert!(
        err.contains(&format!("{line}:{col}")) || err.contains(&format!("{line}:{}", col - 1)),
        "{err}"
    );
    for byte in [0, 2] {
        expect_err(
            &obj(&format!(
                "FindLocation::new(1).flags(2).pad({byte}, 3).run();"
            )),
            "spelled by the builder's arguments",
        );
    }
}

// ---- engine words ------------------------------------------------------------------------------

#[test]
fn runs_while_paused_is_data_word_60() {
    same(
        "self.runs_while_paused",
        "if self.runs_while_paused == 0 { self.runs_while_paused = 1; } self.n = obj.runs_while_paused;",
        "unsafe { if self.data[60] == 0 { self.data[60] = 1; } self.n = obj.data[60]; }",
    );
}

/// `obj(body)` with `t` run by a Sim: `sim` is the Sim, `self` the stack object.
fn sim_obj(body: &str) -> String {
    obj(body).replace(
        "fn t(&mut self, p0: i16, #[stack_obj] obj: Object)",
        "fn t(&mut self, sim: &mut Sim)",
    )
}

#[test]
fn away_badge_is_person_word_87() {
    let (a, b) = (
        sim_obj("if sim.away_badge > 0 { sim.away_badge = 0; } self.n = sim.away_badge;"),
        sim_obj(
            "unsafe { if sim.person[87] > 0 { sim.person[87] = 0; } self.n = sim.person[87]; }",
        ),
    );
    assert!(
        iff("a.antics", &a) == iff("b.antics", &b),
        "the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        air(&a),
        air(&b)
    );
}

// ---- scope 35 ----------------------------------------------------------------------------------

#[test]
fn has_function_as_i16_is_the_scope_35_test() {
    // Scope 35 is 0 or 1, so a lifted `scope(35, N) > 0` test needs no new name.
    same(
        "has_function[3] as i16 > 0",
        "if !(obj.has_function[3] as i16 > 0) { self.n = 1; }",
        "raw { if !scope(35, 3) > 0 { my.attr[0] := 1; } }",
    );
}

#[test]
fn find_location_pad_builds_the_raw_bytes() {
    same(
        "FindLocation pad(1)",
        "FindLocation::new(1).flags(2).pad(1, 3).run();",
        "raw { find_location(mode: 1, flags: 2) pad(1: 0x03); }",
    );
}
