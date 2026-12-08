//! `.antics` cursor soundness after #555: a `Mutex<()>` guard on a stack object's cell across a cursor
//! move, and in-place stores into such a cell whose operand may move the cursor. All sources
//! and names are synthetic. See `docs/decisions/20261130-antics-cursor-soundness.md`.

use crate::v2_helpers::{compile_object, expect_err};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Asserts that tree 4200 of `object(sugar)` builds as that of `object(by_hand)`, the same
/// tree with what the lowering adds written out.
#[track_caller]
fn same_tree(sugar: &str, by_hand: &str) {
    let tree = |items: &str| format!("{:?}", compile_object(&object(items)).behaviors[&4200]);
    assert_eq!(tree(sugar), tree(by_hand), "{sugar}\nvs\n{by_hand}");
}

/// A Sim tree 4200 taking `other`.
const SIM: &str = "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, other: ObjectId)";

/// A Sim tree 4200 on a lot taking `other`.
const SIM_LOT: &str =
    "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, lot: &Lot, other: ObjectId)";

/// The step of `objects_of::<Self>()` into `p`.
const STEP: &str = "SetToNext::guid(0x7F40_0911).step(&mut p)";

/// A synthetic object with `items` as members, beside `mv(o)` (moves the cursor) and
/// `change(o)` (moves it and returns 9).
fn object(items: &str) -> String {
    format!(
        "use std::flags::*;\n\nstruct V29Cursor {{\n    n: i16,\n    m: i16,\n    busy: Mutex<()>,\n}}\n\nimpl Default for V29Cursor {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for V29Cursor {{\n    const NAME: &str = \"V2.9 Cursor\";\n    const GUID: u32 = 0x7F40_0911;\n}}\n\nimpl V29Cursor {{\n    fn mv(o: ObjectId) {{\n        stack_obj = o;\n    }}\n\n    fn change(o: ObjectId) -> i16 {{\n        stack_obj = o;\n        return 9;\n    }}\n\n{items}\n}}\n"
    )
}

/// A scratch directory for this process under the build's temp folder.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v2-9-cursor-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// Runs `sims-antics test` on `object` with the spec `cases`, on a fresh `sims-vm` lot per case.
fn run_specs(name: &str, object: &str, cases: &str) -> String {
    let dir = scratch(name);
    std::fs::write(dir.join("subject.antics"), object).unwrap();
    let spec = dir.join("subject.test.toml");
    std::fs::write(
        &spec,
        format!("[subject]\nantics = \"subject.antics\"\n\n{cases}"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .arg("test")
        .arg(&spec)
        .output()
        .expect("run sims-antics");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{text}\n{out:?}");
    assert!(!text.contains("FAIL"), "{text}");
    text
}

/// The unlock of the lock's snapshot `lock` of the cursor, through `pre`.
const UNLOCK: &str = "pre = stack_obj; stack_obj = lock; stack_obj.attr[2] = 0; stack_obj = pre;";

mod locks {
    use super::*;

    /// The guard's take of `busy` (attribute 2), written out: `exit` leaves when it is held.
    fn take(exit: &str) -> String {
        format!("if stack_obj.attr[2] != 0 {{ {exit} }} stack_obj.attr[2] = 1;")
    }

    /// A body that moves the cursor (in a helper or directly) unlocks the object it locked.
    #[test]
    fn a_move_in_the_body_unlocks_the_locked_object() {
        for body in ["mv(other);", "stack_obj = other;"] {
            same_tree(
                &format!(
                    "{SIM} {{ let Some(_g) = self.busy.try_lock() else {{ return; }}; {body} temp[0] = 1; }}"
                ),
                &format!(
                    "{SIM} {{ {} let lock = stack_obj; {body} temp[0] = 1; let mut pre: ObjectId; {UNLOCK} }}",
                    take("return;")
                ),
            );
        }
    }

    /// Every exit unlocks through the snapshot: `return`, `break`, `continue` and the end.
    #[test]
    fn every_exit_unlocks_the_locked_object() {
        same_tree(
            &format!(
                "{SIM} -> bool {{ 'b: {{ let Some(_g) = self.busy.try_lock() else {{ return false; }}; stack_obj = other; if temp[1] > 0 {{ return false; }} temp[0] = 1; }} return true; }}"
            ),
            &format!(
                "{SIM} -> bool {{ {} let lock = stack_obj; stack_obj = other; let mut pre: ObjectId; if temp[1] > 0 {{ {UNLOCK} return false; }} temp[0] = 1; {UNLOCK} return true; }}",
                take("return false;")
            ),
        );
        same_tree(
            &format!(
                "{SIM} {{ 'l: while temp[2] < 3 {{ 'b: {{ let Some(_g) = self.busy.try_lock() else {{ break 'l; }}; stack_obj = other; if temp[1] > 0 {{ break 'l; }} if temp[3] > 0 {{ continue 'l; }} temp[0] = 1; }} temp[2] += 1; }} }}"
            ),
            &format!(
                "{SIM} {{ 'l: while temp[2] < 3 {{ {} let lock = stack_obj; stack_obj = other; let mut pre: ObjectId; if temp[1] > 0 {{ {UNLOCK} break 'l; }} if temp[3] > 0 {{ {UNLOCK} continue 'l; }} temp[0] = 1; {UNLOCK} temp[2] += 1; }} }}",
                take("break 'l;")
            ),
        );
    }

    /// A `&mut` alias of the cursor written in the body is a move too.
    #[test]
    fn a_cursor_alias_in_the_body_is_a_move() {
        same_tree(
            &format!(
                "    fn inner(&mut self, q: &mut ObjectId, o: ObjectId) {{ if let Some(_g) = self.busy.try_lock() {{ *q = o; }} }}\n{SIM} {{ self.inner(&mut stack_obj, other); }}"
            ),
            &format!(
                "{SIM} {{ let mut o = other; if stack_obj.attr[2] == 0 {{ stack_obj.attr[2] = 1; let lock = stack_obj; stack_obj = o; o = stack_obj; stack_obj = lock; stack_obj.attr[2] = 0; stack_obj = o; }} }}"
            ),
        );
    }

    /// Moves the lowering puts back (a foreign read) and bodies that do not move the cursor
    /// keep the plain unlock.
    #[test]
    fn a_body_that_leaves_the_cursor_keeps_the_plain_unlock() {
        for body in ["let k = other.attr[0]; temp[0] = k;", "temp[0] = 1;"] {
            same_tree(
                &format!(
                    "{SIM} {{ let Some(_g) = self.busy.try_lock() else {{ return; }}; {body} }}"
                ),
                &format!(
                    "{SIM} {{ {} {body} stack_obj.attr[2] = 0; }}",
                    take("return;")
                ),
            );
        }
    }

    /// Taking the mutex again after a move is still refused, as before.
    #[test]
    fn a_nested_take_of_the_mutex_is_refused() {
        expect_err(
            &object(
                "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, other: ObjectId) {\n        let Some(_g) = self.busy.try_lock() else {\n            return;\n        };\n        stack_obj = other;\n        let Some(_h) = self.busy.try_lock() else {\n            return;\n        };\n        temp[0] = 1;\n    }",
            ),
            "this mutex is already locked by a guard in scope",
        );
    }

    /// On `sims-vm`: a Sim's tree locks the object, moves the cursor to the Sim, and the
    /// unlock clears the object's word, not the Sim's attribute 2.
    #[test]
    fn runs_unlocking_the_locked_object() {
        run_specs(
            "lock",
            &object(
                "    #[bhav(id = 4200)] fn go(&mut self, actor: &mut Sim) {\n        'b: {\n            let Some(_g) = self.busy.try_lock() else {\n                return;\n            };\n            self.n = 5;\n            mv(actor);\n        }\n        self.m = 7;\n    }",
            ),
            r#"[[test]]
name = "unlocks the object it locked"
tree = "go"
me = "sim"
stack_obj = "object"
given = { attrs = { busy = 0 }, sim = { attrs = { 1 = 0, 2 = 3 } } }
expect = { attrs = { n = 5, busy = 0 }, sim = { attrs = { 1 = 7, 2 = 3 } } }
"#,
        );
    }
}

/// After `stack_obj = o;`, an object `for` loop's exits put back `o`, not the entry object.
mod object_loops {
    use super::*;

    /// The loop records the cursor before it starts and every exit restores it: the end, a
    /// `break` and the `else` block's exhaustion edge.
    #[test]
    fn exits_put_back_the_cursor_the_loop_started_on() {
        let tree = "    #[bhav(id = 4200)] fn t(&mut self, lot: &Lot, other: ObjectId)";
        same_tree(
            &format!(
                "{tree} {{ stack_obj = other; for p in objects_of::<Self>() {{ p.m = 2; }} stack_obj.attr[0] = 4; }}"
            ),
            &format!(
                "{tree} {{ stack_obj = other; let pre = stack_obj; let mut p: ObjectId = 0; while {STEP} {{ let inner = stack_obj; stack_obj = p; stack_obj.attr[1] = 2; stack_obj = inner; }} stack_obj = pre; stack_obj.attr[0] = 4; }}"
            ),
        );
        same_tree(
            &format!(
                "{SIM_LOT} {{ stack_obj = other; for p in objects_of::<Self>() {{ if p.m > 0 {{ break; }} p.m = 2; }} else {{ temp[0] = 1; }} }}"
            ),
            &format!(
                "{SIM_LOT} {{ stack_obj = other; let pre = stack_obj; let mut p: ObjectId = 0; loop {{ if {STEP} {{ let mut inner = stack_obj; stack_obj = p; let m = stack_obj.attr[1]; stack_obj = inner; if m > 0 {{ stack_obj = pre; break; }} inner = stack_obj; stack_obj = p; stack_obj.attr[1] = 2; stack_obj = inner; continue; }} stack_obj = pre; temp[0] = 1; break; }} }}"
            ),
        );
    }

    /// A labelled `break` out of the loop and an inline `return` from it restore the same.
    #[test]
    fn jumps_out_of_the_loop_put_back_the_cursor_too() {
        same_tree(
            &format!(
                "{SIM_LOT} {{ stack_obj = other; 'o: while temp[1] < 2 {{ for p in objects_of::<Self>() {{ if p.m > 0 {{ break 'o; }} p.m = 2; }} temp[1] += 1; }} }}"
            ),
            &format!(
                "{SIM_LOT} {{ stack_obj = other; 'o: while temp[1] < 2 {{ let pre = stack_obj; let mut p: ObjectId = 0; while {STEP} {{ let mut inner = stack_obj; stack_obj = p; let m = stack_obj.attr[1]; stack_obj = inner; if m > 0 {{ stack_obj = pre; break 'o; }} inner = stack_obj; stack_obj = p; stack_obj.attr[1] = 2; stack_obj = inner; }} stack_obj = pre; temp[1] += 1; }} }}"
            ),
        );
        // The save before the loop, and its restore on the way to the return check.
        same_tree(
            &format!(
                "    fn find(o: ObjectId) -> i16 {{ stack_obj = o; for p in objects_of::<Self>() {{ if p.m > 0 {{ return 3; }} }} return 1; }}\n{SIM_LOT} {{ temp[0] = find(other); }}"
            ),
            &format!(
                "{SIM_LOT} {{ let mut o = other; let mut r = 0; let mut done = 0; loop {{ stack_obj = o; o = stack_obj; let mut p: ObjectId = 0; while {STEP} {{ let inner = stack_obj; stack_obj = p; let m = stack_obj.attr[1]; stack_obj = inner; if m > 0 {{ r = 3; done = 1; break; }} }} stack_obj = o; if done != 0 {{ break; }} r = 1; done = 1; break; }} temp[0] = r; }}"
            ),
        );
    }

    /// A `for ... else` whose `else` diverges: a `break` reaches the code after the loop, which
    /// puts the cursor back.
    #[test]
    fn a_break_past_a_diverging_else_puts_back_the_cursor() {
        same_tree(
            &format!(
                "{SIM_LOT} {{ stack_obj = other; for p in objects_of::<Self>() {{ if temp[0] > 0 {{ mv(p); break; }} }} else {{ return; }} self.n = 4; }}"
            ),
            &format!(
                "{SIM_LOT} {{ stack_obj = other; let pre = stack_obj; let mut p: ObjectId = 0; loop {{ if {STEP} {{ if temp[0] > 0 {{ stack_obj = p; break; }} continue; }} return; }} stack_obj = pre; stack_obj.attr[0] = 4; }}"
            ),
        );
    }

    /// Nested loops: the inner loop records the cursor in the outer body, and its restore
    /// makes the outer loop restore on exhaustion.
    #[test]
    fn nested_loops_each_put_back_their_own_cursor() {
        same_tree(
            &format!(
                "{SIM_LOT} {{ stack_obj = other; for p in objects_of::<Self>() {{ for q in objects_of::<Self>() {{ q.m = 2; }} p.m = 1; }} else {{ temp[3] = 1; }} }}"
            ),
            &format!(
                "{SIM_LOT} {{ stack_obj = other; let pre = stack_obj; let mut p: ObjectId = 0; loop {{ if {STEP} {{ let mut pre_q = stack_obj; let mut q: ObjectId = 0; while SetToNext::guid(0x7F40_0911).step(&mut q) {{ let inner = stack_obj; stack_obj = q; stack_obj.attr[1] = 2; stack_obj = inner; }} stack_obj = pre_q; pre_q = stack_obj; stack_obj = p; stack_obj.attr[1] = 1; stack_obj = pre_q; continue; }} stack_obj = pre; temp[3] = 1; break; }} }}"
            ),
        );
    }

    /// A raw block before the loop that may move the cursor counts; one in the loop's own body
    /// does not (the cursor the loop starts on is still the entry object).
    #[test]
    fn raw_moves_count_only_before_the_loop() {
        let tree = "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, lot: &Lot)";
        same_tree(
            &format!(
                "{tree} {{ raw {{ stack_obj := 9; }} for p in objects_of::<Self>() {{ p.m = 2; }} }}"
            ),
            &format!(
                "{tree} {{ raw {{ stack_obj := 9; }} let pre = stack_obj; let mut p: ObjectId = 0; while {STEP} {{ let inner = stack_obj; stack_obj = p; stack_obj.attr[1] = 2; stack_obj = inner; }} stack_obj = pre; }}"
            ),
        );
        same_tree(
            &format!(
                "{tree} {{ for p in objects_of::<Self>() {{ raw {{ stack_obj := 9; }} }} else {{ temp[1] = 1; }} }}"
            ),
            &format!(
                "{tree} {{ let entry = stack_obj; let mut p: ObjectId = 0; loop {{ if {STEP} {{ raw {{ stack_obj := 9; }} continue; }} stack_obj = entry; temp[1] = 1; break; }} }}"
            ),
        );
    }

    /// A loop in a tree that never moves the cursor still restores the entry object.
    #[test]
    fn a_tree_that_keeps_the_cursor_restores_the_entry_object() {
        let tree = "    #[bhav(id = 4200)] fn t(&mut self, lot: &Lot)";
        same_tree(
            &format!(
                "{tree} {{ for p in objects_of::<Self>() {{ p.m = 2; }} stack_obj.attr[0] = 4; }}"
            ),
            &format!(
                "{tree} {{ let saved = stack_obj; let mut p: ObjectId = 0; while {STEP} {{ stack_obj = p; stack_obj.attr[1] = 2; stack_obj = saved; }} stack_obj = saved; stack_obj.attr[0] = 4; }}"
            ),
        );
    }

    /// On `sims-vm`: a Sim's tree moves the cursor to the Sim and takes the Sim's word around
    /// an object loop. The loop runs, and the unlock clears the Sim's word and leaves the
    /// object's alone.
    #[test]
    fn runs_unlocking_the_cell_locked_before_the_loop() {
        run_specs(
            "loop",
            &object(
                "    #[bhav(id = 4200)] fn go(&mut self, actor: &mut Sim, lot: &Lot) {\n        mv(actor);\n        let Some(_g) = self.busy.try_lock() else {\n            return;\n        };\n        for p in objects_of::<Self>() {\n            p.m = 2;\n        }\n    }",
            ),
            r#"[[test]]
name = "unlocks the Sim it locked"
tree = "go"
me = "sim"
stack_obj = "object"
given = { attrs = { busy = 1, m = 0 }, sim = { attrs = { 2 = 0 } } }
expect = { attrs = { busy = 1, m = 2 }, sim = { attrs = { 2 = 0 } } }
"#,
        );
    }

    /// On `sims-vm`: after moving the cursor to the Sim, a `break` past a diverging `else` and
    /// an inline `return` out of a loop both leave it on the Sim, so `self.n` stores there.
    #[test]
    fn runs_storing_on_the_cursor_after_the_loop() {
        run_specs(
            "loop-exits",
            &object(
                "    fn first() -> i16 {\n        for p in objects_of::<Self>() {\n            if p.m == 0 {\n                mv(p);\n                return 3;\n            }\n        }\n        return 1;\n    }\n\n    #[bhav(id = 4200)] fn brk(&mut self, actor: &mut Sim, lot: &Lot) {\n        mv(actor);\n        for p in objects_of::<Self>() {\n            if p.m == 0 {\n                mv(p);\n                break;\n            }\n        } else {\n            return;\n        }\n        self.n = 4;\n    }\n\n    #[bhav(id = 4201)] fn ret(&mut self, actor: &mut Sim, lot: &Lot) {\n        mv(actor);\n        temp[0] = first();\n        self.n = 4;\n    }",
            ),
            r#"[[test]]
name = "a break past a diverging else"
tree = "brk"
me = "sim"
stack_obj = "object"
given = { attrs = { n = 0, m = 0 }, sim = { attrs = { 0 = 0 } } }
expect = { attrs = { n = 0 }, sim = { attrs = { 0 = 4 } } }

[[test]]
name = "an inline return out of a loop"
tree = "ret"
me = "sim"
stack_obj = "object"
given = { attrs = { n = 0, m = 0 }, sim = { attrs = { 0 = 0 } } }
expect = { attrs = { n = 0 }, sim = { attrs = { 0 = 4 } } }
"#,
        );
    }
}

mod in_place_stores {
    use super::*;

    /// A flag method's receiver comes before its argument: a stack cell with an argument that
    /// may move the cursor is refused.
    #[test]
    fn a_flag_method_argument_that_moves_the_cursor() {
        expect_err(
            &object(
                "    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { stack_obj.wall_placement.set(if change(other) > 0 { WallPlacement::NoCorner } else { WallPlacement::NoWallLeft }); }",
            ),
            "'.set(..)': the argument may move 'stack_obj', which the receiver is a cell of",
        );
        // Through a `&mut` alias of the cursor.
        expect_err(
            &object(
                "    fn al(q: &mut ObjectId, o: ObjectId) -> bool { *q = o; return true; }\n    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { stack_obj.wall_placement.set(if al(&mut stack_obj, other) { WallPlacement::NoCorner } else { WallPlacement::NoWallLeft }); }",
            ),
            "'.set(..)': the argument may move 'stack_obj'",
        );
        // A foreign read is put back before the store: the value is worked out first.
        let tree = "    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId)";
        same_tree(
            &format!(
                "{tree} {{ stack_obj.wall_placement.set(if other.attr[0] > 0 {{ WallPlacement::NoCorner }} else {{ WallPlacement::NoWallLeft }}); }}"
            ),
            &format!(
                "{tree} {{ let saved = stack_obj; let mut v: i16; stack_obj = other; v = stack_obj.attr[0]; stack_obj = saved; if v > 0 {{ v = 16; }} else {{ v = 2048; }} stack_obj.data[13] |= v; }}"
            ),
        );
    }

    /// `random(&mut x, n)` names `x` before `n` runs.
    #[test]
    fn random_into_range_that_moves_the_cursor() {
        expect_err(
            &object(
                "    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { random(&mut stack_obj.attr[0], change(other)); }",
            ),
            "random(&mut x, n): 'n' may move 'stack_obj', which 'x' is a cell of",
        );
        // The range's move still runs.
        let tree = "    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId)";
        same_tree(
            &format!("{tree} {{ random(&mut self.n, change(other)); }}"),
            &format!(
                "{tree} {{ let mut o: i16; stack_obj = other; o = 9; random(&mut self.n, o); }}"
            ),
        );
    }

    /// `=` and `op=` evaluate the value first and then the place, as Rust does: the store goes
    /// to the object the cursor holds after the value, and the value's own reads go left to
    /// right.
    #[test]
    fn assignments_evaluate_the_value_first() {
        let tree = "    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId)";
        same_tree(
            &format!("{tree} {{ stack_obj.attr[0] = change(other); }}"),
            &format!("{tree} {{ stack_obj = other; stack_obj.attr[0] = 9; }}"),
        );
        same_tree(
            &format!("{tree} {{ stack_obj.attr[0] = stack_obj.attr[1] + change(other); }}"),
            &format!(
                "{tree} {{ let mut a = stack_obj.attr[1]; let mut o: i16; stack_obj = other; o = 9; a += o; stack_obj.attr[0] = a; }}"
            ),
        );
    }
}
