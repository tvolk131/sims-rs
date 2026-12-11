//! `.antics` v3.3 Wave 8C-1: `for mut o in SetToNext::X(..)` walks. The binding is a mutable
//! cursor handle the body may reassign, as a Rust `for mut` binding, as long as every path that
//! goes round (the end of the body, a `continue` of the walk) leaves the walk's object back in
//! `o` and in the cursor, so the walk goes on from it. Each walk compiles to the bytes of its
//! step loop; the compiler refuses one where a pass may go round from another object. All
//! sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err};

/// An object with the state `n` and `m`, a helper tree `poke` (4301) and a tree `t` (4300)
/// running `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Walks {{
    n: i16,
    m: i16,
}}

impl Object for Walks {{
    const NAME: &str = "Walks";
    const GUID: u32 = 0x7F40_08C1;
}}

impl Walks {{
    #[bhav(id = 4301)]
    fn poke(&mut self, sim: &mut Sim, n: i16) {{
        self.m = n;
    }}

    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim, lot: &Lot) {{ {body} }}
}}
"#
    )
}

/// The IFF bytes `src` compiles to.
#[track_caller]
fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// Asserts two tree bodies compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (a, b) = (obj(a), obj(b));
    let (ia, ib) = (iff("a.antics", &a), iff("b.antics", &b));
    assert!(
        ia == ib,
        "{case}: the two spellings differ\n--- a ---\n{a}\n{}\n--- b ---\n{b}\n{}",
        air(&a),
        air(&b)
    );
}

/// Asserts the tree body `body` fails with a message containing `needle`.
#[track_caller]
fn refused(body: &str, needle: &str) {
    expect_err(&obj(body), needle);
}

// ---- byte-exact spellings --------------------------------------------------------------------

#[test]
fn a_walk_that_puts_its_object_back_is_its_step_loop() {
    same(
        "#[stack_obj] for mut, restored from a copy",
        "#[stack_obj] for mut o in SetToNext::all() { let s = o; o = self.n; o.attr[1] = 1; o = s; }",
        "unsafe { stack_obj = 0; while SetToNext::all().step(&mut stack_obj) { let s = stack_obj; stack_obj = self.n; stack_obj.attr[1] = 1; stack_obj = s; } }",
    );
    same(
        "for mut, unflagged step",
        "for mut o in SetToNext::all() { let s = o; o = self.n; o.attr[1] = 1; o = s; }",
        "unsafe { stack_obj = 0; while SetToNext::all().step() { let s = stack_obj; stack_obj = self.n; stack_obj.attr[1] = 1; stack_obj = s; } }",
    );
    same(
        "the scoped mutable handle it reads as",
        "#[stack_obj] for mut o in SetToNext::guid(0x7F40_08C1) { let s = o; o = o.attr[4]; o.attr[2] = 2; o = s; }",
        "'w: { let mut o: Object = 0; while SetToNext::guid(0x7F40_08C1).step(&mut o) { let s = o; o = o.attr[4]; o.attr[2] = 2; o = s; } }",
    );
}

#[test]
fn a_walk_that_never_reassigns_is_its_immutable_walk() {
    same(
        "for mut without a write",
        "#[stack_obj] for mut o in SetToNext::person() { o.attr[1] = 1; }",
        "#[stack_obj] for o in SetToNext::person() { o.attr[1] = 1; }",
    );
}

#[test]
fn a_path_that_leaves_the_walk_may_leave_anything() {
    same(
        "return and break after a reassignment",
        "#[stack_obj] for mut o in SetToNext::all() { if o.attr[1] == 1 { o = self.n; o.attr[2] = 2; return; } if o.attr[1] == 2 { o = self.m; break; } }",
        "unsafe { stack_obj = 0; while SetToNext::all().step(&mut stack_obj) { if stack_obj.attr[1] == 1 { stack_obj = self.n; stack_obj.attr[2] = 2; return; } if stack_obj.attr[1] == 2 { stack_obj = self.m; break; } } }",
    );
}

#[test]
fn every_path_that_goes_round_may_put_it_back() {
    same(
        "a continue after the restore",
        "#[stack_obj] for mut o in SetToNext::all() { let s = o; o = self.n; if o.attr[1] == 0 { o = s; continue; } o.attr[2] = 1; o = s; }",
        "unsafe { stack_obj = 0; while SetToNext::all().step(&mut stack_obj) { let s = stack_obj; stack_obj = self.n; if stack_obj.attr[1] == 0 { stack_obj = s; continue; } stack_obj.attr[2] = 1; stack_obj = s; } }",
    );
    same(
        "a labelled continue out of a nested loop",
        "#[stack_obj] 'w: for mut o in SetToNext::all() { let s = o; while self.m > 0 { o = self.n; if o.attr[1] == 0 { o = s; continue 'w; } self.m -= 1; } o = s; }",
        "unsafe { stack_obj = 0; 'w: while SetToNext::all().step(&mut stack_obj) { let s = stack_obj; while self.m > 0 { stack_obj = self.n; if stack_obj.attr[1] == 0 { stack_obj = s; continue 'w; } self.m -= 1; } stack_obj = s; } }",
    );
    same(
        "a copy of a copy",
        "#[stack_obj] for mut o in SetToNext::all() { let s = o; let t = s; o = self.n; o.attr[1] = 1; o = t; }",
        "unsafe { stack_obj = 0; while SetToNext::all().step(&mut stack_obj) { let s = stack_obj; let t = s; stack_obj = self.n; stack_obj.attr[1] = 1; stack_obj = t; } }",
    );
}

#[test]
fn the_cursor_and_registers_may_hold_the_copy() {
    same(
        "a copy of the cursor, put back in the cursor",
        "#[stack_obj] for mut o in SetToNext::all() { unsafe { let s = stack_obj; o = self.n; o.attr[1] = 1; stack_obj = s; } }",
        "unsafe { stack_obj = 0; while SetToNext::all().step(&mut stack_obj) { let s = stack_obj; stack_obj = self.n; stack_obj.attr[1] = 1; stack_obj = s; } }",
    );
    same(
        "a #[temp] copy across statements that call nothing",
        "#[stack_obj] for mut o in SetToNext::all() { #[temp(1)] let v = o; o = self.n; o.attr[7] += 1; o = v; }",
        "unsafe { stack_obj = 0; while SetToNext::all().step(&mut stack_obj) { temp[1] = stack_obj; stack_obj = self.n; stack_obj.attr[7] += 1; stack_obj = temp[1]; } }",
    );
    same(
        "a #[slot] copy",
        "#[slot(2)] let mut s: i16 = 0; #[stack_obj] for mut o in SetToNext::all() { s = o; o = self.n; o.attr[1] = 1; o = s; }",
        "#[slot(2)] let mut s: i16 = 0; unsafe { stack_obj = 0; while SetToNext::all().step(&mut stack_obj) { s = stack_obj; stack_obj = self.n; stack_obj.attr[1] = 1; stack_obj = s; } }",
    );
}

#[test]
fn a_read_of_the_binding_puts_it_back_in_the_cursor() {
    same(
        "another handle, then the binding read again",
        "#[stack_obj] for mut o in SetToNext::all() { let s = o; let p: Object = self.n; p.attr[1] = 1; o = s; o.attr[2] = 2; }",
        "unsafe { stack_obj = 0; while SetToNext::all().step(&mut stack_obj) { let s = stack_obj; stack_obj = self.n; stack_obj.attr[1] = 1; stack_obj = s; stack_obj.attr[2] = 2; } }",
    );
}

// ---- refusals ----------------------------------------------------------------------------------

const ROUND: &str = "a pass of this 'for mut' walk can go round";

#[test]
fn a_pass_cannot_go_round_from_another_object() {
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { o = self.n; }",
        ROUND,
    );
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { let s = o; o = self.n; if self.m == 1 { o = s; } }",
        ROUND,
    );
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { let s = o; o = self.n; if self.m == 1 { continue; } o = s; }",
        ROUND,
    );
    refused(
        "#[stack_obj] 'w: for mut o in SetToNext::all() { let s = o; while self.m > 0 { o = self.n; if o.attr[1] == 0 { continue 'w; } self.m -= 1; } o = s; }",
        ROUND,
    );
    // Resuming the walk from another object found by stepping the binding.
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { while !SetToNext::part().step(&mut o) {} }",
        ROUND,
    );
}

#[test]
fn the_cursor_must_hold_the_object_as_a_pass_goes_round() {
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { let p: Object = self.n; p.attr[1] = 1; }",
        ROUND,
    );
    // `stack_obj` names the walk's object only while the cursor holds it.
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { let p: Object = self.n; p.attr[1] = 1; let s = unsafe { stack_obj }; o = s; }",
        ROUND,
    );
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { let s = o; unsafe { stack_obj = self.n; stack_obj = s; stack_obj = 3; } }",
        ROUND,
    );
}

#[test]
fn a_copy_lasts_until_it_may_be_written() {
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { let mut s = o; o = self.n; s = 3; o = s; }",
        ROUND,
    );
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { let mut s = o; o = self.n; s.set_bit(1); o = s; }",
        ROUND,
    );
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { let mut s = o; o = self.n; s += 1; o = s; }",
        ROUND,
    );
    // A frame word written by number may be any local.
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { let s = o; o = self.n; unsafe { local[0] = 1; } o = s; }",
        ROUND,
    );
    // A call may write any register.
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { #[temp(1)] let v = o; o = self.n; self.poke(sim, 1); o = v; }",
        ROUND,
    );
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { #[temp(1)] let v = o; o = self.n; unsafe { temp[1] = 4; } o = v; }",
        ROUND,
    );
    // Names sharing a register or a frame word.
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { #[temp(1)] let v = o; o = self.n; #[temp(1)] let w = 4; o = v; }",
        ROUND,
    );
    // A copy made in a scope is gone where the scope ends.
    refused(
        "let s = 5; #[stack_obj] for mut o in SetToNext::all() { if self.m == 1 { let s = o; o.attr[1] = s; } o = self.n; o = s; }",
        ROUND,
    );
}

/// An inline helper lowers into the walk's frame, so its `local[N] = ..` may write a copy;
/// so may a helper calling it.
#[test]
fn a_helper_writing_a_frame_word_forgets_every_copy() {
    let with_helpers = |body: &str| {
        obj(body).replace(
            "    #[bhav(id = 4300)]",
            "    fn clobber(&mut self) {
        unsafe {
            local[0] = 77;
        }
    }

    fn indirect(&mut self) {
        self.clobber();
    }

    #[bhav(id = 4300)]",
        )
    };
    for body in [
        "#[stack_obj] for mut o in SetToNext::all() { let s = o; o = self.n; self.clobber(); o = s; }",
        "#[stack_obj] for mut o in SetToNext::all() { #[slot(0)] let s = o; self.clobber(); o = s; }",
        "#[stack_obj] for mut o in SetToNext::all() { let s = o; o = self.n; self.indirect(); o = s; }",
    ] {
        expect_err(&with_helpers(body), ROUND);
    }
    // The helpers alone, with no copy to lose, still walk.
    let ok = with_helpers("#[stack_obj] for mut o in SetToNext::all() { self.indirect(); }");
    assert!(!iff("helpers.antics", &ok).is_empty());
}

#[test]
fn what_the_rule_cannot_follow_is_refused() {
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { let o = 5; self.m = o; }",
        "'o' is bound again inside its 'for mut' walk",
    );
    refused(
        "#[stack_obj] for mut o in SetToNext::all() { raw { expr(temp[0] := 1); } }",
        "cannot hold raw code",
    );
}

#[test]
fn for_mut_binds_a_set_to_next_walk_only() {
    refused(
        "for mut i in 0..3 { self.m = i; }",
        "'for mut' binds a mutable cursor handle",
    );
    refused(
        "for mut _ in SetToNext::all() { }",
        "'for mut _' binds nothing",
    );
    refused(
        "for mut self in SetToNext::all() { }",
        "cannot be used as a loop variable name",
    );
}
