//! `.antics` v3.3 Wave 9A-1: `place op= if c { a } else { b };` (and `= match`) stores each
//! value straight into the place, with no `__ifv` scratch copy, for the object's own data words
//! (`my.data[N]`) and for `bool`, enum and bitflags places, as it did for `i16` locals, temps,
//! parameters and attributes. Each in-place form compiles to the bytes of its `if` statement.
//! Another object's word, a guarded or lockout data word, and a folded test on a place new to
//! this wave keep the old lowering. All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err};

/// An object with the attribute `n`, the attribute `on: bool` and the trees `t` (4300, which
/// the object runs, so `self` is the object itself) and `s` (4301, which a Sim runs, so `self`
/// is the stack object). `t` runs `body` after a local, so its frame never ends up empty;
/// `s` runs `sim_body`.
fn obj(body: &str, sim_body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Lamp {{
    n: i16,
    on: bool,
}}

impl Object for Lamp {{
    const NAME: &str = "Lamp";
    const GUID: u32 = 0x7F40_09A1;
}}

impl Lamp {{
    #[bhav(id = 4300)]
    fn t(&mut self, lot: &Lot) {{
        let mut z: i16 = self.n;
        z += 2;
        self.n = z;
        {body}
    }}

    #[bhav(id = 4301)]
    fn s(&mut self, sim: &mut Sim, lot: &Lot) {{
        let mut z: i16 = self.n;
        z += 2;
        self.n = z;
        {sim_body}
    }}
}}
"#
    )
}

/// The IFF bytes of the object whose tree `t` runs `body`.
#[track_caller]
fn iff(body: &str) -> Vec<u8> {
    compile_named("a.antics", &obj(body, "")).iff_bytes
}

/// Asserts two bodies of tree `t` compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    assert!(
        iff(a) == iff(b),
        "{case}: the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        air(&obj(a, "")),
        air(&obj(b, ""))
    );
}

/// The `.air` of tree `name` in an object running `body` in `t` and `sim_body` in `s`.
#[track_caller]
fn tree_air(name: &str, body: &str, sim_body: &str) -> String {
    let text = air(&obj(body, sim_body));
    let start = text
        .find(&format!("\"{name}\" {{"))
        .unwrap_or_else(|| panic!("no tree {name} in\n{text}"));
    let rest = &text[start..];
    rest[..rest.find("\n}\n").map_or(rest.len(), |end| end + 2)].to_owned()
}

/// Asserts tree `t` stores `body`'s value through an `__ifv` scratch copy.
#[track_caller]
fn scratch(case: &str, body: &str) {
    let text = tree_air("t", body, "");
    assert!(
        text.contains("__ifv"),
        "{case}: expected the scratch copy\n{text}"
    );
}

// ---- in place, byte for byte ----------------------------------------------------------------

#[test]
fn an_own_data_word_takes_each_value_in_place() {
    same(
        "= if on an i16 data word",
        "self.graphic = if self.n > 3 { 3 } else { self.n };",
        "if self.n > 3 { self.graphic = 3; } else { self.graphic = self.n; }",
    );
    same(
        "+= if, else-if chain",
        "self.room_impact += if self.n > 3 { 3 } else if self.n < 0 { 2 } else { 1 };",
        "if self.n > 3 { self.room_impact += 3; } else if self.n < 0 { self.room_impact += 2; } else { self.room_impact += 1; }",
    );
    same(
        "= match",
        "self.cook_score = match self.n { 1 => 4, 2 => 5, _ => 0 };",
        "match self.n { 1 => self.cook_score = 4, 2 => self.cook_score = 5, _ => self.cook_score = 0 }",
    );
    let text = tree_air(
        "t",
        "self.graphic = if self.n > 3 { 3 } else { self.n };",
        "",
    );
    assert!(!text.contains("__ifv"), "no scratch copy\n{text}");
}

#[test]
fn enum_bool_and_bitflags_places_take_each_value_in_place() {
    same(
        "enum data word",
        "self.facing = if self.n > 3 { Direction::East } else { Direction::West };",
        "if self.n > 3 { self.facing = Direction::East; } else { self.facing = Direction::West; }",
    );
    same(
        "enum match",
        "self.facing = match self.n { 1 => Direction::North, _ => Direction::South };",
        "match self.n { 1 => self.facing = Direction::North, _ => self.facing = Direction::South }",
    );
    same(
        "bool attribute",
        "self.on = if self.n > 3 { true } else { self.n < -2 };",
        "if self.n > 3 { self.on = true; } else { self.on = self.n < -2; }",
    );
    same(
        "bitflags data word",
        "self.allowed_heights = if self.n > 3 { Height::Floor | Height::Table } else { Height::Counter };",
        "if self.n > 3 { self.allowed_heights = Height::Floor | Height::Table; } else { self.allowed_heights = Height::Counter; }",
    );
}

/// A three-tree object: `one` (4302) runs `one` with no local, `t` (4300) runs `body` after a
/// local.
fn two_trees(one: &str, body: &str) -> String {
    obj(body, "").replace(
        "    #[bhav(id = 4301)]",
        &format!(
            "    #[bhav(id = 4302)]\n    fn one(&mut self) {{ {one} }}\n\n    #[bhav(id = 4301)]"
        ),
    )
}

#[test]
fn a_folded_test_on_an_attribute_keeps_its_in_place_fold() {
    // v2.21's places fold in place: each statement is one store, so a hundred fit a tree.
    let body = "self.n = if 15 > 0 { z + 1 } else { 9 };".repeat(100);
    let stmt = "if 15 > 0 { self.n = z + 1; } else { self.n = 9; }".repeat(100);
    same("a hundred folded stores of an expression", &body, &stmt);
}

#[test]
fn a_folded_match_on_a_new_place_does_not_unstage_other_trees() {
    // The folded match keeps the scratch form, so `one` is no staging whose empty frame
    // would make the whole object lower again with copies, pushing `t` past the limit.
    let many = "self.n = if self.n > 3 { 0 } else { 1 };".repeat(70);
    for one in [
        "self.cook_score = match 0 { 0 => 2, _ => 1 };",
        "self.graphic = if 15 > 0 { 2 } else { 1 };",
    ] {
        let src = two_trees(one, &many);
        compile_named("a.antics", &src);
        let text = air(&src);
        let t = &text[text.find("\"t\" {").expect("tree t")..];
        assert!(
            !t[..t.find("\n}\n").unwrap()].contains("__ifv"),
            "{one}: t stays in place"
        );
    }
}

#[test]
fn a_folded_test_stores_its_one_value_with_no_copy() {
    same(
        "constant test on a data word",
        "self.room_impact = if 15 > 0 { self.n } else { 1 };",
        "self.room_impact = self.n;",
    );
    same(
        "constant test on an attribute",
        "self.n = if 2 < 1 { 7 } else { 9 };",
        "self.n = 9;",
    );
}

// ---- the old lowering -----------------------------------------------------------------------

#[test]
fn another_objects_words_keep_the_scratch_copy() {
    // In a tree a Sim runs, `self` is the stack object, which may not be there.
    let text = tree_air("s", "", "self.graphic = if self.n > 3 { 3 } else { 1 };");
    assert!(text.contains("__ifv"), "stack object word\n{text}");
    let text = tree_air("s", "", "sim.censor = if self.n > 3 { 3 } else { 1 };");
    assert!(text.contains("__ifv"), "the Sim's person word\n{text}");
}

#[test]
fn guarded_lockout_and_high_data_words_keep_the_scratch_copy() {
    // Word 25's resolve wakes the object, which may fault.
    scratch("lockout", "self.in_use = if self.n > 3 { 0 } else { 1 };");
    scratch(
        "lockout, raw",
        "self.data[25] = if self.n > 3 { 0 } else { 1 };",
    );
    // A 64-word data block is not ruled out.
    scratch("word 64", "self.data[64] = if self.n > 3 { 0 } else { 1 };");
    let text = tree_air("t", "self.data[63] = if self.n > 3 { 0 } else { 1 };", "");
    assert!(!text.contains("__ifv"), "word 63 is in place\n{text}");
}

#[test]
fn calls_and_divisions_keep_the_scratch_copy() {
    scratch(
        "a call in a value",
        "self.graphic = if self.n > 3 { random(4) } else { 1 };",
    );
    scratch(
        "/= may trap",
        "self.graphic /= if self.n > 3 { 2 } else { 4 };",
    );
}

#[test]
fn branch_types_are_checked_as_before() {
    expect_err(
        &obj(
            "self.facing = if self.n > 3 { Direction::East } else { 3 };",
            "",
        ),
        "'if' expression branches have different types",
    );
    expect_err(
        &obj("self.on = if self.n > 3 { true } else { 3 };", ""),
        "'if' expression branches have different types",
    );
}
