//! `.antics` v3.2 Wave 6C: mutable cursor handles. `let mut o: Object = E;` and a
//! `#[stack_obj] mut o: Object` parameter name the object the cursor holds, like their immutable
//! forms, and may also be assigned (`o = E;`, which moves the cursor to `E`) and stepped
//! (`SetToNext::..step(&mut o)`, which moves it to the next object). Each spelling compiles to
//! the bytes of its `stack_obj` form, with the saves and restores cursor allocation places when
//! the cursor moves between uses. All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, try_compile};
use sims_antics::v2::format_v2_source;

/// An object with the state `n` and `m`, a helper tree `poke` (4301) and a tree `t` (4300)
/// with the parameters `params` and the return type `ret`, running `body`.
fn obj_full(params: &str, ret: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Cursors {{
    n: i16,
    m: i16,
}}

impl Object for Cursors {{
    const NAME: &str = "Cursors";
    const GUID: u32 = 0x7F40_02C0;
}}

impl Cursors {{
    #[bhav(id = 4301)]
    fn poke(&mut self, sim: &mut Sim, n: i16) {{
        self.m = n;
    }}

    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim, lot: &Lot{params}){ret} {{ {body} }}
}}
"#
    )
}

/// A void tree `t` running `body`.
fn obj(body: &str) -> String {
    obj_full("", "", body)
}

/// A void tree `t` taking the cursor as `param` (`#[stack_obj] mut o: Object`).
fn obj_param(param: &str, body: &str) -> String {
    obj_full(&format!(", {param}"), "", body)
}

/// A `-> bool` tree `t` running `body`.
fn obj_bool(body: &str) -> String {
    obj_full("", " -> bool", body)
}

/// The IFF bytes `src` compiles to.
#[track_caller]
fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (ia, ib) = (iff("a.antics", a), iff("b.antics", b));
    assert!(
        ia == ib,
        "{case}: the two spellings differ\n--- a ---\n{a}\n{}\n--- b ---\n{b}\n{}",
        air(a),
        air(b)
    );
}

// ---- assignment ----------------------------------------------------------------------------

#[test]
fn assigning_a_mutable_handle_moves_the_cursor() {
    same(
        "let mut, assigned",
        &obj("let mut o: Object = self.n; o.attr[1] = 1; o = self.m; o.attr[2] = 2;"),
        &obj(
            "unsafe { stack_obj = self.n; stack_obj.attr[1] = 1; stack_obj = self.m; stack_obj.attr[2] = 2; }",
        ),
    );
    same(
        "let mut from the cursor",
        &obj("let mut o: Object = stack_obj; o.attr[1] = 1; o = 7; o.attr[2] = 2;"),
        &obj("unsafe { stack_obj.attr[1] = 1; stack_obj = 7; stack_obj.attr[2] = 2; }"),
    );
    same(
        "assigned from its own object",
        &obj("let mut o: Object = self.n; o = o.attr[3]; o.attr[2] = 2;"),
        &obj(
            "unsafe { stack_obj = self.n; stack_obj = stack_obj.attr[3]; stack_obj.attr[2] = 2; }",
        ),
    );
    same(
        "a mut parameter",
        &obj_param(
            "#[stack_obj] mut o: Object",
            "o.attr[1] = 1; o = self.n; o.attr[2] = 2;",
        ),
        &obj_param(
            "#[stack_obj] o: Object",
            "o.attr[1] = 1; unsafe { stack_obj = self.n; stack_obj.attr[2] = 2; }",
        ),
    );
}

#[test]
fn a_mutable_handle_is_assigned_in_branches_and_loops() {
    same(
        "both arms",
        &obj("let mut o: Object = 0; if self.n > 0 { o = 3; } else { o = 4; } o.attr[1] = 1;"),
        &obj(
            "unsafe { stack_obj = 0; if self.n > 0 { stack_obj = 3; } else { stack_obj = 4; } stack_obj.attr[1] = 1; }",
        ),
    );
    same(
        "one arm",
        &obj("let mut o: Object = 0; if self.n > 0 { o = 3; } o.attr[1] = 1;"),
        &obj("unsafe { stack_obj = 0; if self.n > 0 { stack_obj = 3; } stack_obj.attr[1] = 1; }"),
    );
    same(
        "in a loop",
        &obj("let mut o: Object = 0; while o.attr[1] > 0 { o = o.attr[2]; } self.m = o.attr[3];"),
        &obj(
            "unsafe { stack_obj = 0; while stack_obj.attr[1] > 0 { stack_obj = stack_obj.attr[2]; } self.m = stack_obj.attr[3]; }",
        ),
    );
    same(
        "a match",
        &obj(
            "let mut o: Object = 0; match self.n { 0 => { o = 3; } 1 => { o = 4; } _ => {} } o.attr[1] = 1;",
        ),
        &obj(
            "unsafe { stack_obj = 0; match self.n { 0 => { stack_obj = 3; } 1 => { stack_obj = 4; } _ => {} } stack_obj.attr[1] = 1; }",
        ),
    );
}

// ---- stepping ------------------------------------------------------------------------------

#[test]
fn stepping_a_mutable_handle_is_the_one_node_step_of_the_cursor() {
    for (case, handle, cursor) in [
        (
            "while",
            "while SetToNext::part().step(&mut o) { o.attr[1] = 1; }",
            "while SetToNext::part().step(&mut stack_obj) { stack_obj.attr[1] = 1; }",
        ),
        (
            "if !",
            "if !SetToNext::part().step(&mut o) { return; } o.attr[1] = 1;",
            "if !SetToNext::part().step(&mut stack_obj) { return; } stack_obj.attr[1] = 1;",
        ),
        (
            "assert!",
            "assert!(SetToNext::part().step(&mut o)); o.attr[1] = 1;",
            "assert!(SetToNext::part().step(&mut stack_obj)); stack_obj.attr[1] = 1;",
        ),
        (
            "statement",
            "SetToNext::guid(0x7F40_02C0).step(&mut o); o.attr[1] = 1;",
            "SetToNext::guid(0x7F40_02C0).step(&mut stack_obj); stack_obj.attr[1] = 1;",
        ),
        (
            "loop with a break",
            "loop { if !SetToNext::part().step(&mut o) { break; } if o.attr[1] == 1 { break; } } o.attr[2] = 2;",
            "loop { if !SetToNext::part().step(&mut stack_obj) { break; } if stack_obj.attr[1] == 1 { break; } } stack_obj.attr[2] = 2;",
        ),
    ] {
        same(
            case,
            &obj(&format!("let mut o: Object = self.n; {handle}")),
            &obj(&format!("unsafe {{ stack_obj = self.n; {cursor} }}")),
        );
        same(
            &format!("{case}, parameter"),
            &obj_param("#[stack_obj] mut o: Object", handle),
            &obj_param("#[stack_obj] o: Object", &format!("unsafe {{ {cursor} }}")),
        );
    }
    // `?` in a `-> bool` tree.
    same(
        "?",
        &obj_bool(
            "let mut o: Object = self.n; SetToNext::part().step(&mut o)?; o.attr[1] = 1; true",
        ),
        &obj_bool(
            "unsafe { stack_obj = self.n; SetToNext::part().step(&mut stack_obj)?; stack_obj.attr[1] = 1; } true",
        ),
    );
}

#[test]
fn a_walk_initialized_away_from_its_loop_compiles_as_written() {
    // The Wave 3C gap: a walk whose cursor is set statements before the loop.
    same(
        "non-adjacent init",
        &obj(
            "let mut o: Object = 0; self.m = 1; self.poke(sim, 2); while SetToNext::part().step(&mut o) { o.attr[1] = 1; }",
        ),
        &obj(
            "unsafe { stack_obj = 0; } self.m = 1; self.poke(sim, 2); unsafe { while SetToNext::part().step(&mut stack_obj) { stack_obj.attr[1] = 1; } }",
        ),
    );
}

// ---- several handles -----------------------------------------------------------------------

#[test]
fn several_live_handles_spill_and_reload() {
    // `p` is assigned while `q` is live: `q` is saved before `p`'s first move and restored
    // for its uses, and `p`'s new object is saved again before the cursor moves back to `q`,
    // as for a second handle bound where `p` is assigned.
    same(
        "two handles",
        &obj(
            "let q: Object = self.m; let mut p: Object = self.n; let x = q.attr[1]; p.attr[1] = x; p = 5; let y = q.attr[2]; p.attr[2] = y; p.attr[3] = 3;",
        ),
        &obj(
            "let q: Object = self.m; let p: Object = self.n; let x = q.attr[1]; p.attr[1] = x; let p2: Object = 5; let y = q.attr[2]; p2.attr[2] = y; p2.attr[3] = 3;",
        ),
    );
    // A walk whose body moves the cursor saves the stepped object itself (the compiler's save
    // is taken once, before the loop, and holds the object of the first step only).
    expect_err(
        &obj(
            "let q: Object = self.m; let mut p: Object = 0; while SetToNext::part().step(&mut p) { let x = q.attr[1]; p.attr[1] = x; }",
        ),
        "save it yourself ('let s = p;' .. 'p = s;')",
    );
    same(
        "a stepped handle beside another, saved by hand",
        &obj(
            "let q: Object = self.m; let mut p: Object = 0; while SetToNext::part().step(&mut p) { let s = p; let x = q.attr[1]; p = s; p.attr[1] = x; }",
        ),
        &obj(
            "unsafe { stack_obj = self.m; } let c = stack_obj; unsafe { stack_obj = 0; } while SetToNext::part().step(&mut stack_obj) { let s = stack_obj; unsafe { stack_obj = c; } let x = stack_obj.attr[1]; unsafe { stack_obj = s; } stack_obj.attr[1] = x; }",
        ),
    );
    // Assigning one mutable handle from another.
    try_compile(&obj(
        "let mut p: Object = self.n; let mut q: Object = self.m; q.attr[1] = 1; p.attr[1] = 2; p = q; p.attr[2] = 2;",
    ))
    .unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_reassigned_handle_is_not_restored_from_an_old_save() {
    // The cursor moves after `o` is assigned on one path only: no save holds its object.
    expect_err(
        &obj(
            "let mut o: Object = 0; if self.n > 0 { o = 3; } else { unsafe { stack_obj = 4; } } o.attr[1] = 1;",
        ),
        "'o' is assigned or stepped and then the cursor moves",
    );
    // Assigned, moved and used inside one region, whose only save is taken before it.
    expect_err(
        &obj(
            "let mut o: Object = 0; unsafe { stack_obj = 9; } if self.n > 0 { o = 3; unsafe { stack_obj = 4; } o.attr[2] = 2; } o.attr[1] = 1;",
        ),
        "'o' is assigned or stepped and then the cursor moves",
    );
    // At the top of its list a fresh save follows the assignment.
    try_compile(&obj(
        "let mut o: Object = 0; o = 3; unsafe { stack_obj = 4; } o.attr[1] = 1;",
    ))
    .unwrap_or_else(|e| panic!("{e}"));
}

// ---- refusals ------------------------------------------------------------------------------

#[test]
fn an_immutable_handle_points_to_mut() {
    for body in [
        "let o: Object = self.n; o = 3;",
        "let o: Object = self.n; SetToNext::part().step(&mut o);",
    ] {
        expect_err(&obj(body), "declare it 'mut'");
    }
    for body in ["o = 3;", "SetToNext::part().step(&mut o);"] {
        expect_err(
            &obj_param("#[stack_obj] o: Object", body),
            "'#[stack_obj] mut o: Object'",
        );
    }
}

#[test]
fn a_mutable_handle_is_written_only_whole_or_by_a_step() {
    expect_err(
        &obj("let mut o: Object = self.n; o += 1;"),
        "with no compound assignment",
    );
    expect_err(
        &obj("let mut o: Object = self.n; SetToNext::part().step(&mut o, 1);"),
        "only steps cursor handle 'o'",
    );
    expect_err(
        &obj(
            "let mut o: Object = self.n; if lot.objects().any(|p| { o = 3; return p.attr[1] == 1; }) { self.m = 1; } o.attr[1] = 1;",
        ),
        "a closure cannot assign or step cursor handle 'o'",
    );
    // A walk body may not assign the handle the walk steps from.
    expect_err(
        &obj("let mut o: Object = self.n; while o.attr[1] > 0 { unsafe { stack_obj = 3; } }"),
        "moves the cursor while it uses 'o'",
    );
}

// ---- formatting ----------------------------------------------------------------------------

#[test]
fn the_formatter_keeps_mutable_handles() {
    let src = obj_param(
        "#[stack_obj] mut o: Object",
        "let mut p: Object = self.n; o = p.attr[1]; while SetToNext::part().step(&mut o) { o.attr[1] = 1; }",
    );
    let once = format_v2_source(&src).expect("formats");
    let twice = format_v2_source(&once).expect("formats again");
    assert_eq!(once, twice, "the formatter is idempotent");
    for want in [
        "#[stack_obj] mut o: Object",
        "let mut p: Object = self.n;",
        "o = p.attr[1];",
        "while SetToNext::part().step(&mut o) {",
    ] {
        assert!(once.contains(want), "{want}\n{once}");
    }
    assert_eq!(iff("a.antics", &src), iff("b.antics", &once));
}

// ---- review regressions --------------------------------------------------------------------

#[test]
fn a_branch_that_moves_then_assigns_the_handle_is_looked_into() {
    // Each path of the `if` leaves the handle's object in the cursor: no save, no refusal.
    same(
        "move then assign in one arm",
        &obj(
            "let mut o: Object = 2; if self.n > 0 { unsafe { stack_obj = 4; } o = 3; } o.attr[1] = 1;",
        ),
        &obj(
            "unsafe { stack_obj = 2; if self.n > 0 { stack_obj = 4; stack_obj = 3; } stack_obj.attr[1] = 1; }",
        ),
    );
    // Both arms end with an assignment, one after a move.
    same(
        "assign in one arm, move then assign in the other",
        &obj(
            "let mut o: Object = 2; if self.n > 0 { o = 3; } else { unsafe { stack_obj = 4; } o = 5; } o.attr[1] = 1;",
        ),
        &obj(
            "unsafe { stack_obj = 2; if self.n > 0 { stack_obj = 3; } else { stack_obj = 4; stack_obj = 5; } stack_obj.attr[1] = 1; }",
        ),
    );
}

#[test]
fn a_step_inside_a_cursor_assignment_is_refused_plainly() {
    expect_err(
        &obj(
            "let mut o: Object = 2; unsafe { stack_obj = if SetToNext::part().step(&mut o) { 3 } else { 4 }; } o.attr[1] = 1;",
        ),
        "'o' is assigned or stepped and then the cursor moves",
    );
}

#[test]
fn a_numbered_raw_branch_may_not_skip_a_handle_write() {
    expect_err(
        &obj(
            "let mut o: Object = 2; raw { expr(stack_obj := 3) -> true: 4, false: 4; } o = 4; o.attr[1] = 1;",
        ),
        "may skip an assignment or step of mutable cursor handle 'o'",
    );
}

#[test]
fn a_walk_body_cannot_name_a_handle_bound_outside_it() {
    // Restoring `p` inside the body would leave the next step going on from `p`.
    expect_err(
        &obj("let p: Object = 2; for q in SetToNext::part() { q.attr[2] = 2; p.attr[1] = 1; }"),
        "names cursor handle 'p' inside a 'SetToNext' walk",
    );
    // Read before the walk, it is a value.
    try_compile(&obj(
        "let p: Object = 2; let x = p.attr[1]; for q in SetToNext::part() { q.attr[2] = x; }",
    ))
    .unwrap_or_else(|e| panic!("{e}"));
}
