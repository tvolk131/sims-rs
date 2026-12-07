//! `.antics` cursor soundness after #555: `with lock` on a stack object's cell across a cursor
//! move, and in-place stores into such a cell whose operand may move the cursor. All sources
//! and names are synthetic. See `docs/decisions/20261130-antics-cursor-soundness.md`.

use crate::v2_helpers::expect_err;
use sims_antics::compile_v2_source;
use sims_antics::v2::PackResolverConfig;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The `.air` body of tree 4200 (its lines up to the closing brace); also checks the object
/// builds.
fn tree_air(src: &str) -> String {
    compile_v2_source("v29c.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("must compile: {e}\n{src}"));
    let all = sims_antics::v2::expand_v2_source_to_objects(
        "v29c.antics",
        src,
        &PackResolverConfig::default(),
    )
    .unwrap_or_else(|e| panic!("must expand: {e}\n{src}"))
    .remove(0)
    .air_source();
    let start = all
        .find("tree 4200 ")
        .unwrap_or_else(|| panic!("no tree 4200 in\n{all}"));
    let body = &all[start..];
    body[..body.find("\n}").map_or(body.len(), |e| e + 2)].to_owned()
}

/// A synthetic object with `items` as members, beside `mv(o)` (moves the cursor) and
/// `change(o)` (moves it and returns 9).
fn object(items: &str) -> String {
    format!(
        "use std::flags::*;\n\nstruct V29Cursor {{\n    n: i16,\n    m: i16,\n    busy: bool,\n}}\n\nimpl Default for V29Cursor {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n            busy: false,\n        }}\n    }}\n}}\n\nimpl Object for V29Cursor {{\n    const NAME: &str = \"V2.9 Cursor\";\n    const GUID: u32 = 0x7F40_0911;\n}}\n\nimpl V29Cursor {{\n    fn mv(o: ObjectId) {{\n        stack_obj = o;\n    }}\n\n    fn change(o: ObjectId) -> i16 {{\n        stack_obj = o;\n        return 9;\n    }}\n\n{items}\n}}\n"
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

/// The unlock through the lock's snapshot of the cursor.
const UNLOCK: &str = "stack_obj := __lock_obj_0;\n";

mod locks {
    use super::*;

    /// A body that moves the cursor (in a helper or directly) unlocks the object it locked.
    #[test]
    fn a_move_in_the_body_unlocks_the_locked_object() {
        for body in ["mv(other);", "stack_obj = other;"] {
            let t = tree_air(&object(&format!(
                "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, other: ObjectId) {{ with lock(self.busy) {{ {body} temp[0] = 1; }} }}"
            )));
            let lock = t.find("stack.attr[2] := 1;\n    let __lock_obj_0 = stack_obj;");
            let moved = t.find("stack_obj := param[0];");
            assert!(lock.is_some() && lock < moved, "{t}");
            assert!(
                t.contains(&format!("{UNLOCK}    stack.attr[2] := 0;")),
                "{t}"
            );
        }
    }

    /// Every exit unlocks through the snapshot: `return`, `break`, `continue` and the end.
    #[test]
    fn every_exit_unlocks_the_locked_object() {
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, other: ObjectId) -> bool {\n        with lock(self.busy) {\n            stack_obj = other;\n            if temp[1] > 0 {\n                return false;\n            }\n            temp[0] = 1;\n        }\n        return true;\n    }",
        ));
        assert_eq!(t.matches(UNLOCK).count(), 2, "{t}");
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, other: ObjectId) {\n        while temp[2] < 3 {\n            with lock(self.busy) {\n                stack_obj = other;\n                if temp[1] > 0 {\n                    break;\n                }\n                if temp[3] > 0 {\n                    continue;\n                }\n                temp[0] = 1;\n            }\n            temp[2] += 1;\n        }\n    }",
        ));
        assert_eq!(t.matches(UNLOCK).count(), 3, "{t}");
        assert_eq!(t.matches("stack.attr[2] := 0;").count(), 3, "{t}");
    }

    /// A `&mut` alias of the cursor written in the body is a move too.
    #[test]
    fn a_cursor_alias_in_the_body_is_a_move() {
        let t = tree_air(&object(
            "    fn inner(&mut self, q: &mut ObjectId, o: ObjectId) {\n        with lock(self.busy) {\n            *q = o;\n        }\n    }\n\n    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, other: ObjectId) {\n        self.inner(&mut stack_obj, other);\n    }",
        ));
        assert!(t.contains("let __lock_obj_1 = stack_obj;"), "{t}");
        assert!(
            t.contains("stack_obj := __lock_obj_1;\n    stack.attr[2] := 0;"),
            "{t}"
        );
    }

    /// Moves the lowering puts back (a foreign read) and bodies that do not move the cursor
    /// keep the plain lock.
    #[test]
    fn a_body_that_leaves_the_cursor_keeps_the_plain_lock() {
        for body in ["let k = other.attr[0]; temp[0] = k;", "temp[0] = 1;"] {
            let t = tree_air(&object(&format!(
                "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, other: ObjectId) {{ with lock(self.busy) {{ {body} }} }}"
            )));
            assert!(!t.contains("__lock_obj"), "{t}");
            assert!(
                t.ends_with("stack.attr[2] := 0;\n    return true;\n}"),
                "{t}"
            );
        }
    }

    /// Locking the cell again after a move is still re-entrant, as before.
    #[test]
    fn a_nested_lock_of_the_cell_is_re_entrant() {
        expect_err(
            &object(
                "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, other: ObjectId) {\n        with lock(self.busy) {\n            stack_obj = other;\n            with lock(self.busy) {\n                temp[0] = 1;\n            }\n        }\n    }",
            ),
            "re-entrant 'with lock(...)'",
        );
    }

    /// On `sims-vm`: a Sim's tree locks the object, moves the cursor to the Sim, and the
    /// unlock clears the object's word, not the Sim's attribute 2.
    #[test]
    fn runs_unlocking_the_locked_object() {
        run_specs(
            "lock",
            &object(
                "    #[bhav(id = 4200)] fn go(&mut self, actor: &mut Sim) {\n        with lock(self.busy) {\n            self.n = 5;\n            mv(actor);\n        }\n        self.m = 7;\n    }",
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
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, lot: &Lot, other: ObjectId) { stack_obj = other; for p in objects_of::<Self>() { p.m = 2; } stack_obj.attr[0] = 4; }",
        ));
        assert!(
            t.contains("stack_obj := param[0];\n    let __pre_stack_obj_0 = stack_obj;"),
            "{t}"
        );
        assert!(
            t.contains("    }\n    stack_obj := __pre_stack_obj_0;\n    stack.attr[0] := 4;"),
            "{t}"
        );
        assert!(!t.contains("__saved_stack_obj"), "{t}");
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, lot: &Lot, other: ObjectId) {\n        stack_obj = other;\n        for p in objects_of::<Self>() {\n            if p.m > 0 {\n                break;\n            }\n            p.m = 2;\n        } else {\n            temp[0] = 1;\n        }\n    }",
        ));
        assert_eq!(
            t.matches("stack_obj := __pre_stack_obj_0;").count(),
            2,
            "{t}"
        );
        assert!(!t.contains("__self_obj"), "{t}");
    }

    /// A labelled `break` out of the loop and an inline `return` from it restore the same.
    #[test]
    fn jumps_out_of_the_loop_put_back_the_cursor_too() {
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, lot: &Lot, other: ObjectId) {\n        stack_obj = other;\n        'o: while temp[1] < 2 {\n            for p in objects_of::<Self>() {\n                if p.m > 0 {\n                    break 'o;\n                }\n                p.m = 2;\n            }\n            temp[1] += 1;\n        }\n    }",
        ));
        assert_eq!(
            t.matches("stack_obj := __pre_stack_obj_1;").count(),
            2,
            "{t}"
        );
        assert!(!t.contains("__self_obj"), "{t}");
        let t = tree_air(&object(
            "    fn find(o: ObjectId) -> i16 {\n        stack_obj = o;\n        for p in objects_of::<Self>() {\n            if p.m > 0 {\n                return 3;\n            }\n        }\n        return 1;\n    }\n\n    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, lot: &Lot, other: ObjectId) {\n        temp[0] = find(other);\n    }",
        ));
        assert!(!t.contains("__self_obj"), "{t}");
        // The save before the loop, and its restore on the way to the return check.
        let loop_at = t.find("let __inline_v_p").expect(&t);
        let saved_line = t[..loop_at].trim_end().lines().last().expect(&t).trim();
        let saved = saved_line.strip_suffix(" := stack_obj;").expect(&t);
        assert!(
            t.contains(&format!(
                "    }}\n        stack_obj := {saved};\n        if __fn_ret_2 != 0 {{"
            )),
            "{t}"
        );
    }

    /// A `for ... else` whose `else` diverges: a `break` reaches the code after the loop, which
    /// puts the cursor back.
    #[test]
    fn a_break_past_a_diverging_else_puts_back_the_cursor() {
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, lot: &Lot, other: ObjectId) {\n        stack_obj = other;\n        for p in objects_of::<Self>() {\n            if temp[0] > 0 {\n                mv(p);\n                break;\n            }\n        } else {\n            return;\n        }\n        self.n = 4;\n    }",
        ));
        assert!(
            t.contains("    }\n    stack_obj := __pre_stack_obj_0;\n    stack.attr[0] := 4;"),
            "{t}"
        );
    }

    /// Nested loops: the inner loop records the cursor in the outer body, and its restore
    /// makes the outer loop restore on exhaustion.
    #[test]
    fn nested_loops_each_put_back_their_own_cursor() {
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, lot: &Lot, other: ObjectId) {\n        stack_obj = other;\n        for p in objects_of::<Self>() {\n            for q in objects_of::<Self>() {\n                q.m = 2;\n            }\n            p.m = 1;\n        } else {\n            temp[3] = 1;\n        }\n    }",
        ));
        assert!(
            t.contains("let __pre_stack_obj_2 = stack_obj;\n            let __v_q_3 = 0;"),
            "{t}"
        );
        assert!(
            t.contains("            }\n            stack_obj := __pre_stack_obj_2;"),
            "{t}"
        );
        assert!(
            t.contains("stack_obj := __pre_stack_obj_0;\n        temp[3] := 1;"),
            "{t}"
        );
    }

    /// A raw block before the loop that may move the cursor counts; one in the loop's own body
    /// does not (the cursor the loop starts on is still the entry object).
    #[test]
    fn raw_moves_count_only_before_the_loop() {
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, lot: &Lot) {\n        raw { stack_obj := 9; }\n        for p in objects_of::<Self>() {\n            p.m = 2;\n        }\n    }",
        ));
        assert!(
            t.contains("stack_obj := 9;\n    let __pre_stack_obj_0 = stack_obj;"),
            "{t}"
        );
        assert!(
            t.contains("    }\n    stack_obj := __pre_stack_obj_0;"),
            "{t}"
        );
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, lot: &Lot) {\n        for p in objects_of::<Self>() {\n            raw { stack_obj := 9; }\n        } else {\n            temp[1] = 1;\n        }\n    }",
        ));
        assert!(!t.contains("__pre_stack_obj"), "{t}");
        assert!(
            t.contains("stack_obj := __self_obj;\n        temp[1] := 1;"),
            "{t}"
        );
    }

    /// A loop in a tree that never moves the cursor still restores the entry object.
    #[test]
    fn a_tree_that_keeps_the_cursor_restores_the_entry_object() {
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, lot: &Lot) { for p in objects_of::<Self>() { p.m = 2; } stack_obj.attr[0] = 4; }",
        ));
        assert!(!t.contains("__pre_stack_obj"), "{t}");
        assert!(
            t.contains("stack_obj := __saved_stack_obj;\n    stack.attr[0] := 4;"),
            "{t}"
        );
    }

    /// On `sims-vm`: a Sim's tree moves the cursor to the Sim and locks the Sim's word around
    /// an object loop. The unlock clears the Sim's word and leaves the object's alone.
    #[test]
    fn runs_unlocking_the_cell_locked_before_the_loop() {
        run_specs(
            "loop",
            &object(
                "    #[bhav(id = 4200)] fn go(&mut self, actor: &mut Sim, lot: &Lot) {\n        mv(actor);\n        with lock(self.busy) {\n            for p in objects_of::<Self>() {\n                p.m = 2;\n            }\n        }\n    }",
            ),
            r#"[[test]]
name = "unlocks the Sim it locked"
tree = "go"
me = "sim"
stack_obj = "object"
given = { attrs = { busy = 1 }, sim = { attrs = { 2 = 3 } } }
expect = { attrs = { busy = 1 }, sim = { attrs = { 2 = 0 } } }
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
        // A foreign read is put back before the store.
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { stack_obj.wall_placement.set(if other.attr[0] > 0 { WallPlacement::NoCorner } else { WallPlacement::NoWallLeft }); }",
        ));
        assert!(t.contains("stack.data[13] |= __ifv_0;"), "{t}");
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
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { random(&mut self.n, change(other)); }",
        ));
        assert!(t.contains("stack_obj := param[0];"), "{t}");
    }

    /// `=` and `op=` evaluate the value first and then the place, as Rust does: the store goes
    /// to the object the cursor holds after the value, and the value's own reads go left to
    /// right.
    #[test]
    fn assignments_evaluate_the_value_first() {
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { stack_obj.attr[0] = change(other); }",
        ));
        assert!(
            t.contains("stack_obj := param[0];\n    stack.attr[0] := 9;"),
            "{t}"
        );
        let t = tree_air(&object(
            "    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { stack_obj.attr[0] = stack_obj.attr[1] + change(other); }",
        ));
        let read = t.find("= stack.attr[1];").expect(&t);
        let moved = t.find("stack_obj := param[0];").expect(&t);
        assert!(read < moved, "{t}");
    }
}
