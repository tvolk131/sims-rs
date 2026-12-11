//! `.antics` v3.3 Wave 9C-1: `a.min(b)` / `a.max(b)` on `i16` values (in place, into a `let`,
//! or as a value), `let x = random(n) + c;` drawn straight into `x`, BCON entry patterns on an
//! engine word's enum (`self.facing`) and an extern table's entries as `match` arms, and `while`
//! heads that need a statement before their test (a `.on(o)` primitive, a
//! `SetToNext::..first()` test). Each form compiles to the bytes of the spelling it stands
//! for. All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err};

/// An object with the attribute `n`, the BCON table `OrientationFacing`, the extern table
/// `library_consts`, `members` and the trees `t` (4300, which the object runs) and `s` (4301,
/// which a Sim runs). Both run their body after a local, so the frame never ends up empty.
fn obj_with(members: &str, body: &str, sim_body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Lamp {{
    n: i16,
}}

impl Object for Lamp {{
    const NAME: &str = "Lamp";
    const GUID: u32 = 0x7F40_09C1;
}}

#[bcon]
extern mod library_consts {{
    #[addr(16896)] const G260_0: i16;
    #[addr(16901)] const G260_5: i16;
}}

impl Lamp {{
    #[bcon(id = 4101, label = "OrientationFacing")]
    mod OrientationFacing {{
        const E0: i16 = 0;
        const E2: i16 = 2;
        const E4: i16 = 4;
    }}

    {members}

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

fn obj(body: &str, sim_body: &str) -> String {
    obj_with("", body, sim_body)
}

/// Asserts two bodies of tree `t` compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    same_src(case, &obj(a, ""), &obj(b, ""));
}

/// Asserts two bodies of tree `s` (a Sim's) compile to the same IFF bytes.
#[track_caller]
fn same_sim(case: &str, a: &str, b: &str) {
    same_src(case, &obj("", a), &obj("", b));
}

#[track_caller]
fn same_src(case: &str, a: &str, b: &str) {
    assert!(
        compile_named("a.antics", a).iff_bytes == compile_named("a.antics", b).iff_bytes,
        "{case}: the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        air(a),
        air(b)
    );
}

/// Asserts two bodies of tree `t` compile to different IFF bytes.
#[track_caller]
fn differ(case: &str, a: &str, b: &str) {
    assert!(
        compile_named("a.antics", &obj(a, "")).iff_bytes
            != compile_named("a.antics", &obj(b, "")).iff_bytes,
        "{case}: the two spellings must differ\n{}",
        air(&obj(a, ""))
    );
}

/// The `.air` of tree `name` in `src`.
#[track_caller]
fn tree_air(src: &str, name: &str) -> String {
    let text = air(src);
    let start = text
        .find(&format!("\"{name}\" {{"))
        .unwrap_or_else(|| panic!("no tree {name} in\n{text}"));
    let rest = &text[start..];
    rest[..rest.find("\n}\n").map_or(rest.len(), |end| end + 2)].to_owned()
}

// ---- `.min(b)` / `.max(b)` ------------------------------------------------------------------

#[test]
fn min_max_in_place_is_the_two_node_if() {
    same("local .min", "z = z.min(5);", "if z > 5 { z = 5; }");
    same("local .max", "z = z.max(-1);", "if z < -1 { z = -1; }");
    same(
        "attribute .max",
        "self.n = self.n.max(1);",
        "if self.n < 1 { self.n = 1; }",
    );
    same(
        "own data word .min",
        "self.graphic = self.graphic.min(3);",
        "if self.graphic > 3 { self.graphic = 3; }",
    );
    same(
        "bound is another word",
        "self.n = self.n.min(z);",
        "if self.n > z { self.n = z; }",
    );
    // Another receiver is stored first, then limited.
    same(
        "another receiver",
        "self.n = (z + 1).min(4);",
        "self.n = z + 1; if self.n > 4 { self.n = 4; }",
    );
    let text = tree_air(&obj("z = z.min(5);", ""), "t");
    assert!(
        !text.contains("__minmax") && !text.contains("__ifv"),
        "no scratch local\n{text}"
    );
}

#[test]
fn min_max_let_is_the_let_then_the_if() {
    same(
        "let .min",
        "let y = (z + 1).min(3); self.n = y;",
        "let mut y = z + 1; if y > 3 { y = 3; } self.n = y;",
    );
    same(
        "let .max of a word",
        "let y = self.n.max(z); self.n = y;",
        "let mut y = self.n; if y < z { y = z; } self.n = y;",
    );
}

#[test]
fn min_max_value_is_the_if_value() {
    same(
        "value in an expression",
        "self.n = 2 + z.min(3);",
        "self.n = 2 + if z < 3 { z } else { 3 };",
    );
    same(
        "a compare",
        "if z.max(1) == 4 { self.n = 1; }",
        "if (if z > 1 { z } else { 1 }) == 4 { self.n = 1; }",
    );
}

#[test]
fn min_max_on_a_cell_outside_the_in_place_rules_keeps_the_value_form() {
    // A Sim's skill is not an in-place cell (another object's word), nor a plain operand: the
    // value is computed in a scratch local first, then stored once.
    same_sim(
        "skill .min",
        "sim.skill.logic = sim.skill.logic.min(1000);",
        "let mut m = sim.skill.logic; if m > 1000 { m = 1000; } sim.skill.logic = m;",
    );
}

/// `place = e;` runs before the bound is read, so a bound that can fault there (an extern
/// BCON entry may be absent; an attribute may be past the object's count) keeps the value
/// form, which stores the place once, after the compare. A declared entry cannot fault.
#[test]
fn a_bound_that_can_fault_is_never_read_after_the_store() {
    differ(
        "extern entry",
        "self.n = z.min(library_consts::G260_0);",
        "self.n = z; if self.n > library_consts::G260_0 { self.n = library_consts::G260_0; }",
    );
    differ(
        "own attribute",
        "self.n = z.max(me.attr[3]);",
        "self.n = z; if self.n < me.attr[3] { self.n = me.attr[3]; }",
    );
    same(
        "declared entry",
        "self.n = z.min(OrientationFacing::E2);",
        "self.n = z; if self.n > OrientationFacing::E2 { self.n = OrientationFacing::E2; }",
    );
    same(
        "local",
        "let w = self.n; self.n = z.min(w);",
        "let w = self.n; self.n = z; if self.n > w { self.n = w; }",
    );
}

/// The operands' types are checked with nothing emitted: a definition word's read (a cursor
/// switch) runs where the spelling reads it, after the receiver.
#[test]
fn operand_checks_emit_nothing() {
    same(
        "let",
        "unsafe { stack_obj = 0; let y = 0.min(self.catalog_price); z = stack_obj; self.n = y; }",
        "unsafe { stack_obj = 0; let mut y = 0; if y > self.catalog_price { y = self.catalog_price; } z = stack_obj; self.n = y; }",
    );
    same(
        "value",
        "unsafe { stack_obj = 0; self.n = 2 + z.min(self.catalog_price); }",
        "unsafe { stack_obj = 0; self.n = 2 + if z < self.catalog_price { z } else { self.catalog_price }; }",
    );
    let text = tree_air(&obj("z = random(4) + self.catalog_price;", ""), "t");
    let (draw, switch) = (text.find("random("), text.find("stack_obj := my.id"));
    assert!(
        draw.is_some() && switch.is_some() && draw < switch,
        "the definition word is read after the draw\n{text}"
    );
}

/// `place = e;` would run before the bound is read, and `stack_obj` may be the object itself,
/// so a bound on the stack object keeps the value form for another receiver: the place is
/// stored once, after the compare. The place's own receiver needs no store first.
#[test]
fn a_bound_on_the_stack_object_never_reads_the_stored_place() {
    let text = tree_air(&obj("self.n = (z + 1).min(stack_obj.attr[0]);", ""), "t");
    assert!(
        text.contains("__minmax") && !text.contains("my.attr[0] += 1"),
        "the place is stored once, after the compare\n{text}"
    );
    let text = tree_air(&obj("self.graphic = z.max(stack_obj.graphic);", ""), "t");
    assert!(
        text.contains("if __v_z_0 > stack.data[0] {") && !text.contains("if my.data[0]"),
        "the compare reads the receiver, not the stored place\n{text}"
    );
    same(
        "own receiver",
        "self.n = self.n.min(stack_obj.attr[0]);",
        "if self.n > stack_obj.attr[0] { self.n = stack_obj.attr[0]; }",
    );
}

#[test]
fn min_max_refuses_bounds_it_cannot_read_twice() {
    expect_err(
        &obj("z = z.min(z + 1);", ""),
        "'.min(..)' needs a plain bound",
    );
    expect_err(
        &obj("let y = self.n.max(z * 2); self.n = y;", ""),
        "'.max(..)' needs a plain bound",
    );
}

/// A bound that names the `let`'s own name reads what the name meant before the `let`: the
/// value form reads it before the binding.
#[test]
fn a_let_whose_bound_names_the_binding_reads_the_outer_name() {
    same(
        "outer local",
        "let z = self.n.min(z); self.n = z;",
        "let z = if self.n < z { self.n } else { z }; self.n = z;",
    );
    let with_const = |body: &str| obj_with("const CAP: i16 = 7;", body, "");
    same_src(
        "outer constant",
        &with_const("let CAP = 50.min(CAP); self.n = CAP;"),
        &with_const("let CAP = if 50 < CAP { 50 } else { CAP }; self.n = CAP;"),
    );
}

/// A file's own `min` is called in place of the builtin, as before the wave.
#[test]
fn a_user_min_wins_over_the_builtin() {
    let src = obj_with(
        "fn min(&self, x: i16) -> i16 {\n        x + 1\n    }",
        "self.n = self.min(3);",
        "",
    );
    let text = tree_air(&src, "t");
    assert!(text.contains("__ret_min"), "the helper is inlined\n{text}");
}

/// The builtin runs no call, so a temp-bound name stays readable after it; a file's own `min`
/// may write the temps, so the read after it is refused.
#[test]
fn temp_bindings_see_the_builtin_as_no_call() {
    let body = "#[temp(1)]\n        let mut v = self.n;\n        self.n = self.n.min(5);\n        v += 1;\n        self.n = v;";
    compile_named("a.antics", &obj(body, ""));
    let user = obj_with(
        "fn min(&self, x: i16) -> i16 {\n        x + 1\n    }",
        "#[temp(1)]\n        let mut v = self.n;\n        self.n = self.min(5);\n        v += 1;\n        self.n = v;",
        "",
    );
    expect_err(&user, "'v' is read where temp[1] may no longer hold it");
    // A file's own `min` shadows that name only: `is_empty` stays the builtin test.
    compile_named(
        "a.antics",
        &obj_with(
            "fn min(&self, x: i16) -> i16 {\n        x + 1\n    }",
            "#[temp(1)]\n        let v = self.n;\n        if self.flags.is_empty() { z += 1; }\n        z += v;\n        self.n = z;",
            "",
        ),
    );
}

// ---- `let x = random(n) + c;` ----------------------------------------------------------------

#[test]
fn random_offset_draws_into_the_destination() {
    same(
        "let +",
        "let y = random(5) + 2; self.n = y;",
        "let mut y = random(5); y += 2; self.n = y;",
    );
    same("assign -", "z = random(5) - 1;", "z = random(5); z -= 1;");
    same(
        "offset is a local",
        "let w = self.n; z = random(4) + w;",
        "let w = self.n; z = random(4); z += w;",
    );
    same(
        "offset is a declared entry",
        "z = random(4) + OrientationFacing::E2;",
        "z = random(4); z += OrientationFacing::E2;",
    );
    let text = tree_air(&obj("let y = random(5) + 2; self.n = y;", ""), "t");
    assert!(
        !text.contains("__rnd") && !text.contains("__tmp"),
        "no scratch\n{text}"
    );
}

/// An offset that reads the destination reads its old value, and one that can fault (an
/// object's word, an extern entry) would fault with the draw already stored: the draw cannot
/// go first.
#[test]
fn random_offset_reading_the_destination_keeps_the_old_form() {
    differ(
        "z = random(5) + z",
        "z = random(5) + z;",
        "z = random(5); z += z;",
    );
    differ(
        "an attribute",
        "z = random(4) + self.n;",
        "z = random(4); z += self.n;",
    );
    differ(
        "an extern entry",
        "z = random(4) + library_consts::G260_0;",
        "z = random(4); z += library_consts::G260_0;",
    );
}

// ---- `match` on BCON entries ----------------------------------------------------------------

#[test]
fn a_match_on_an_engine_word_enum_takes_bcon_entries() {
    same(
        "self.facing",
        "match self.facing { OrientationFacing::E0 => self.n = 1, OrientationFacing::E2 => self.n = 2, OrientationFacing::E4 => self.n = 3, _ => {} }",
        "if self.facing == OrientationFacing::E0 { self.n = 1; } else if self.facing == OrientationFacing::E2 { self.n = 2; } else if self.facing == OrientationFacing::E4 { self.n = 3; }",
    );
    same(
        "mixed with variants",
        "match self.facing { Direction::North => self.n = 1, OrientationFacing::E2 => self.n = 2, _ => self.n = 3 }",
        "if self.facing == Direction::North { self.n = 1; } else if self.facing == OrientationFacing::E2 { self.n = 2; } else { self.n = 3; }",
    );
}

#[test]
fn extern_entries_are_tested_in_arm_order() {
    same(
        "extern entries among literals",
        "match z { 1 => self.n = 5, library_consts::G260_0 => self.n = 6, 2 => self.n = 7, library_consts::G260_5 => self.n = 8, _ => self.n = 9 }",
        "if z == 1 { self.n = 5; } else if z == library_consts::G260_0 { self.n = 6; } else if z == 2 { self.n = 7; } else if z == library_consts::G260_5 { self.n = 8; } else { self.n = 9; }",
    );
    same(
        "on an engine word",
        "match self.facing { library_consts::G260_0 => self.n = 1, _ => {} }",
        "if self.facing == library_consts::G260_0 { self.n = 1; }",
    );
}

#[test]
fn bcon_entry_matches_refuse_what_they_cannot_hold() {
    expect_err(
        &obj(
            "match z { library_consts::G260_0 => self.n = 1, library_consts::G260_0 => self.n = 2, _ => {} }",
            "",
        ),
        "duplicate match arm for 'library_consts::G260_0'",
    );
    expect_err(
        &obj(
            "match self.facing { Direction::North => self.n = 1, Direction::NorthEast => self.n = 1, Direction::East => self.n = 1, Direction::SouthEast => self.n = 1, Direction::South => self.n = 1, Direction::SouthWest => self.n = 1, Direction::West => self.n = 1, Direction::NorthWest => self.n = 1, library_consts::G260_0 => self.n = 2 }",
            "",
        ),
        "with a BCON entry pattern needs a '_' arm",
    );
    // The lowerings of an `|` pattern fold its alternatives by the values they cover, which an
    // extern entry does not have.
    expect_err(
        &obj(
            "match z { library_consts::G260_0 | 3 => self.n = 1, _ => {} }",
            "",
        ),
        "the extern BCON entry 'library_consts::G260_0' must be its arm's only pattern",
    );
}

/// An extern entry covers no value, so it overlaps no later arm's range.
#[test]
fn an_extern_entry_overlaps_no_range() {
    let text = tree_air(
        &obj(
            "match z { library_consts::G260_0 => self.n = 1, 0..=1 => self.n = 2, _ => {} }",
            "",
        ),
        "t",
    );
    assert!(
        text.contains("if __v_z_0 == bcon[16896] {") && text.contains("if __v_z_0 <= 1 {"),
        "both arms are tested\n{text}"
    );
}

// ---- `while` heads with a statement before the test -----------------------------------------

#[test]
fn a_while_test_on_a_moved_cursor_is_the_head_break_loop() {
    same_sim(
        "while Route..on(o)..run()",
        "while Route::to_global(11).on(sim.id).run() { idle(1); }",
        "loop { if !Route::to_global(11).on(sim.id).run() { break; } idle(1); }",
    );
    same_sim(
        "while !Route..on(o)..run(), with continue",
        "while !Route::to_global(11).on(sim.id).run() { if self.n > 2 { continue; } idle(1); }",
        "loop { if Route::to_global(11).on(sim.id).run() { break; } if self.n > 2 { continue; } idle(1); }",
    );
}

#[test]
fn a_while_first_test_is_the_head_break_loop() {
    same(
        "while ..first().is_none()",
        "while SetToNext::guid(0x7F40_09C1).first().is_none() { idle(1); }",
        "loop { if SetToNext::guid(0x7F40_09C1).first().is_some() { break; } idle(1); }",
    );
    same(
        "'l: while ..first().is_some()",
        "'l: while SetToNext::guid(0x7F40_09C1).first().is_some() { if self.n > 1 { break 'l; } idle(1); }",
        "'l: loop { if SetToNext::guid(0x7F40_09C1).first().is_none() { break; } if self.n > 1 { break 'l; } idle(1); }",
    );
    // The search restarts before each test.
    let text = tree_air(
        &obj(
            "while SetToNext::guid(0x7F40_09C1).first().is_none() { idle(1); }",
            "",
        ),
        "t",
    );
    let head = text.find("while true {").expect("a loop");
    let start = text.find("stack_obj := 0;").expect("the search start");
    assert!(start > head, "the start is inside the loop\n{text}");
}

#[test]
fn a_moved_cursor_in_a_later_operand_is_still_refused() {
    expect_err(
        &obj(
            "",
            "while Route::to_global(11).on(sim.id).run() && self.n > 1 { idle(1); }",
        ),
        "'.on(o)' moves the cursor before its whole statement",
    );
}
