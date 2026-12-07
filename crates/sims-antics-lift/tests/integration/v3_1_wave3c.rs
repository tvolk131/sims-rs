//! Integration tests for `.antics` v3.1 Wave 3C: cursor allocation (`v2::mir::cursor`) places
//! the saves and restores of a cursor handle inside branches, guards, blocks and loops, after a
//! `stack_obj = <value reading the handle>;` anywhere in its stretch, and for several handles
//! at once; a `#[stack_obj]` argument is found before a trailing `temps(..)`; and a helper
//! parameter default the call supplies no longer counts as moving the cursor (#565). Each case
//! builds exactly the bytes of its explicit cursor spelling. See
//! `docs/decisions/20261207-antics-v3-1-wave3c-mir-cursor-allocation.md`.
//!
//! Every object, identifier and GUID (`0x7E3C_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, compile_err, expect_err};

/// An object holding `items`.
fn object(items: &str) -> String {
    format!(
        "struct SynthBeacon {{\n    glow: i16,\n}}\n\nimpl Default for SynthBeacon {{\n    fn default() -> Self {{\n        Self {{\n            glow: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthBeacon {{\n    const NAME: &str = \"Synth Beacon\";\n    const GUID: u32 = 0x7E3C_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthBeacon {{\n{items}}}\n"
    )
}

/// `act` (tree 4300, `-> bool`, with `lot: &Lot`) holding `body`, then `extra` members.
fn act_with(body: &str, extra: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300)]\n    fn act(&mut self, lot: &Lot) -> bool {{\n{body}        true\n    }}\n{extra}"
    ))
}

fn act(body: &str) -> String {
    act_with(body, "")
}

#[track_caller]
fn assert_same_bytes(handles: &str, cursor: &str) {
    assert_eq!(
        compile_bytes(handles),
        compile_bytes(cursor),
        "--- handles ---\n{handles}\n--- cursor ---\n{cursor}"
    );
}

/// A branch that moves the cursor before a use inside it: the restore goes before that use,
/// and its save before the `if`.
#[test]
fn a_restore_goes_inside_a_branch() {
    assert_same_bytes(
        &act(
            "        let o: Object = self.id;\n        if self.glow == 1 {\n            stack_obj = 7;\n            o.attr[1] = 1;\n        }\n        o.attr[2] = 2;\n",
        ),
        &act(
            "        stack_obj = self.id;\n        let s = stack_obj;\n        if self.glow == 1 {\n            stack_obj = 7;\n            stack_obj = s;\n            stack_obj.attr[1] = 1;\n        }\n        stack_obj.attr[2] = 2;\n",
        ),
    );
}

/// One arm moves the cursor and the other uses the handle: the use after the `if` reads the
/// save taken before it.
#[test]
fn a_branch_that_may_move_the_cursor_is_saved_around() {
    assert_same_bytes(
        &act(
            "        let o: Object = self.id;\n        if self.glow == 1 {\n            stack_obj = 7;\n        } else {\n            o.attr[1] = 1;\n        }\n        o.attr[2] = 2;\n",
        ),
        &act(
            "        stack_obj = self.id;\n        let s = stack_obj;\n        if self.glow == 1 {\n            stack_obj = 7;\n        } else {\n            stack_obj.attr[1] = 1;\n        }\n        stack_obj = s;\n        stack_obj.attr[2] = 2;\n",
        ),
    );
}

/// `stack_obj = <value reading the handle>;` before a later use (Stage 2B allowed it only at
/// the last use): its stretch's save goes right before it.
#[test]
fn a_read_then_move_may_come_before_a_later_use() {
    assert_same_bytes(
        &act(
            "        let o: Object = self.id;\n        stack_obj = o.attr[1];\n        stack_obj.attr[3] = 4;\n        o.attr[2] = 1;\n",
        ),
        &act(
            "        stack_obj = self.id;\n        let s = stack_obj;\n        stack_obj = stack_obj.attr[1];\n        stack_obj.attr[3] = 4;\n        stack_obj = s;\n        stack_obj.attr[2] = 1;\n",
        ),
    );
}

/// A loop whose body uses the handle and then moves the cursor: the next iteration's use
/// needs the restore, at the top of the body.
#[test]
fn a_loop_restores_at_the_top_of_its_body() {
    assert_same_bytes(
        &act(
            "        let o: Object = self.id;\n        while self.glow < 3 {\n            o.attr[1] = self.glow;\n            stack_obj = 7;\n            self.glow += 1;\n        }\n",
        ),
        &act(
            "        stack_obj = self.id;\n        let s = stack_obj;\n        while self.glow < 3 {\n            stack_obj = s;\n            stack_obj.attr[1] = self.glow;\n            stack_obj = 7;\n            self.glow += 1;\n        }\n",
        ),
    );
}

/// A `break` taken after a move reaches the use after the loop: it is restored there too.
#[test]
fn a_break_after_a_move_is_restored_after_the_loop() {
    assert_same_bytes(
        &act(
            "        let o: Object = self.id;\n        while self.glow < 3 {\n            if self.glow == 2 {\n                stack_obj = 7;\n                break;\n            }\n            o.attr[1] = 1;\n            self.glow += 1;\n        }\n        o.attr[2] = 2;\n",
        ),
        &act(
            "        stack_obj = self.id;\n        let s = stack_obj;\n        while self.glow < 3 {\n            if self.glow == 2 {\n                stack_obj = 7;\n                break;\n            }\n            stack_obj = s;\n            stack_obj.attr[1] = 1;\n            self.glow += 1;\n        }\n        stack_obj = s;\n        stack_obj.attr[2] = 2;\n",
        ),
    );
}

/// Two handles whose stretches interleave, each saved once and restored where it is used.
#[test]
fn interleaved_handles_in_a_branch_each_get_their_object() {
    assert_same_bytes(
        &act(
            "        let a: Object = self.id;\n        let b: Object = 7;\n        if self.glow == 1 {\n            a.attr[1] = 1;\n            b.attr[2] = 2;\n        }\n        a.attr[3] = 3;\n",
        ),
        &act(
            "        stack_obj = self.id;\n        let sa = stack_obj;\n        stack_obj = 7;\n        let sb = stack_obj;\n        if self.glow == 1 {\n            stack_obj = sa;\n            stack_obj.attr[1] = 1;\n            stack_obj = sb;\n            stack_obj.attr[2] = 2;\n        }\n        stack_obj = sa;\n        stack_obj.attr[3] = 3;\n",
        ),
    );
}

/// What allocation still cannot follow: a loop whose head reads the handle while its body
/// moves the cursor.
#[test]
fn a_loop_head_reading_a_moved_handle_is_refused() {
    let err = compile_err(&act(
        "        let o: Object = self.id;\n        while o.attr[1] > 0 {\n            stack_obj = 3;\n        }\n",
    ));
    assert!(err.contains("moves the cursor while it uses 'o'"), "{err}");
}

/// A `#[stack_obj]` argument before a trailing `temps(..)` is found by its place among the
/// value arguments (#866): the call builds as its cursor spelling does.
#[test]
fn a_stack_obj_argument_before_staged_temps() {
    let poke = "\n    #[bhav(id = 4301)]\n    fn poke(&mut self, #[stack_obj] o: Object) {\n        o.attr[1] = temp[0];\n    }\n";
    let poke_raw = "\n    #[bhav(id = 4301)]\n    fn poke(&mut self) {\n        stack_obj.attr[1] = temp[0];\n    }\n";
    assert_same_bytes(
        &act_with(
            "        let o: Object = self.id;\n        self.poke(o, temps(1, 2));\n",
            poke,
        ),
        &act_with(
            "        stack_obj = self.id;\n        self.poke(temps(1, 2));\n",
            poke_raw,
        ),
    );
    // The slot still has to hold the cursor.
    let err = compile_err(&act_with("        self.poke(4, temps(1, 2));\n", poke));
    assert!(
        err.contains("a '#[stack_obj]' argument is the object"),
        "{err}"
    );
}

/// A helper whose parameter default steps the cursor moves it only for a call that omits that
/// argument (#565): a call that supplies it needs no save.
#[test]
fn a_supplied_default_does_not_move_the_cursor() {
    let hop = "\n    fn hop(&mut self, found: bool = SetToNext::all().step()) {\n        if found {\n            self.glow = 1;\n        }\n    }\n";
    assert_same_bytes(
        &act_with(
            "        let o: Object = self.id;\n        self.hop(true);\n        o.attr[0] = 2;\n",
            hop,
        ),
        &act_with(
            "        stack_obj = self.id;\n        self.hop(true);\n        stack_obj.attr[0] = 2;\n",
            hop,
        ),
    );
    // Omitted, it runs.
    assert_same_bytes(
        &act_with(
            "        let o: Object = self.id;\n        self.hop();\n        o.attr[0] = 2;\n",
            hop,
        ),
        &act_with(
            "        stack_obj = self.id;\n        let s = stack_obj;\n        self.hop();\n        stack_obj = s;\n        stack_obj.attr[0] = 2;\n",
            hop,
        ),
    );
}

/// The lowerer's in-place checks read only the defaults a call omits (#565): a range whose
/// helper default moves the cursor is refused only when that default runs.
#[test]
fn an_in_place_store_reads_only_omitted_defaults() {
    let src = |call: &str| {
        object(&format!(
            "    fn bump(o: ObjectId) -> i16 {{\n        stack_obj = o;\n        return 9;\n    }}\n\n    fn lvl(v: i16 = bump(3)) -> i16 {{\n        return v;\n    }}\n\n    #[bhav(id = 4300)]\n    fn t(&mut self) {{\n        random(&mut stack_obj.attr[0], {call});\n    }}\n"
        ))
    };
    compile_bytes(&src("lvl(4)"));
    expect_err(
        &src("lvl()"),
        "random(&mut x, n): 'n' may move 'stack_obj', which 'x' is a cell of",
    );
}

/// A `defer` in a branch runs as the branch ends, not where it is registered: a branch whose
/// `defer` moves the cursor is not looked into (review finding).
#[test]
fn a_branch_with_a_moving_defer_is_refused() {
    let err = compile_err(&act(
        "        let o: Object = self.id;\n        if self.glow == 1 {\n            defer {\n                stack_obj = 7;\n            }\n            o.attr[1] = 1;\n        }\n        o.attr[2] = 2;\n",
    ));
    assert!(err.contains("moves the cursor while it uses 'o'"), "{err}");
}

/// Raw code may `break` out of a loop where the analysis cannot follow it: a loop holding raw
/// code is not looked into (review finding).
#[test]
fn a_loop_holding_raw_code_is_refused() {
    let err = compile_err(&act(
        "        let o: Object = self.id;\n        while self.glow < 3 {\n            o.attr[1] = 1;\n            if self.glow == 2 {\n                raw {\n                    stack_obj := 7;\n                    break;\n                }\n            }\n            return true;\n        }\n        o.attr[2] = 2;\n",
    ));
    assert!(err.contains("moves the cursor while it uses 'o'"), "{err}");
}

/// An inline helper's raw code is lowered into the caller's frame, where it may write the
/// local that saves the cursor (review finding).
#[test]
fn a_raw_helper_between_a_save_and_its_restore_is_refused() {
    let smash = "\n    fn smash() {\n        raw {\n            op 2 (0, 0, 8, 0, 0, 5, 25, 7);\n        }\n    }\n";
    let err = compile_err(&act_with(
        "        let o: Object = self.id;\n        stack_obj = 7;\n        smash();\n        o.attr[2] = 2;\n",
        smash,
    ));
    assert!(
        err.contains("the inline helper's raw code may write that local"),
        "{err}"
    );
    // Outside the stretch it is fine.
    compile_bytes(&act_with(
        "        smash();\n        let o: Object = self.id;\n        stack_obj = 7;\n        o.attr[2] = 2;\n",
        smash,
    ));
}

/// A raw branch to a node by number may land anywhere in the tree, past a save or between a
/// move and its restore (review finding): a handle that needs a save is refused there. One
/// that needs none builds the bytes of its cursor spelling, whatever the branch reaches.
#[test]
fn a_saved_handle_in_a_tree_branching_by_number_is_refused() {
    let jump =
        "        raw {\n            expr(my.attr[0] := 1) -> true: 1, false: 1;\n        }\n";
    let err = compile_err(&act(&format!(
        "        let o: Object = self.id;\n        stack_obj = 7;\n        o.attr[1] = 1;\n{jump}"
    )));
    assert!(err.contains("branches to a node by number"), "{err}");
    assert_same_bytes(
        &act(&format!(
            "        let o: Object = self.id;\n        o.attr[1] = 1;\n        stack_obj = 7;\n{jump}"
        )),
        &act(&format!(
            "        stack_obj = self.id;\n        stack_obj.attr[1] = 1;\n        stack_obj = 7;\n{jump}"
        )),
    );
}

/// With `temps(..)` the callee's other parameters read the temps, so the cursor's argument is
/// the one right before it (review finding).
#[test]
fn a_stack_obj_argument_before_staged_temps_with_value_parameters() {
    let poke = "\n    #[bhav(id = 4301)]\n    fn poke(&mut self, #[stack_obj] o: Object, value: i16) {\n        o.attr[1] = value;\n    }\n";
    let poke_raw = "\n    #[bhav(id = 4301)]\n    fn poke(&mut self, value: i16) {\n        stack_obj.attr[1] = value;\n    }\n";
    assert_same_bytes(
        &act_with(
            "        let o: Object = self.id;\n        self.poke(o, temps(5));\n",
            poke,
        ),
        &act_with(
            "        stack_obj = self.id;\n        self.poke(temps(5));\n",
            poke_raw,
        ),
    );
}
