//! `.antics` v3.2 Wave 6D-1: scope-exit drop glue, `Mutex<T>` fields with `MutexGuard`s, and
//! `on_drop` `ScopeGuard`s. All sources are synthetic.

use crate::v2_helpers::{air, expect_err, tree_lines, try_compile};
use sims_antics::v2::fmt::format_v2_source;

/// An object with a `Mutex<()>` field `occupied`, a `Mutex<ObjectId>` field `user`, the state
/// `n`, and a tree `t` (4300) returning `ret` that runs `body`.
fn obj_full(ret: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Bench {{
    occupied: Mutex<()>,
    user: Mutex<ObjectId>,
    n: i16,
}}

impl Object for Bench {{
    const NAME: &str = "Bench";
    const GUID: u32 = 0x7F40_02D0;
}}

impl Bench {{
    #[bhav(id = 4301)]
    fn poke(&mut self, sim: &mut Sim, n: i16) {{
        self.n = n;
    }}

    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim){ret} {{ {body} }}
}}
"#
    )
}

fn obj(body: &str) -> String {
    obj_full("", body)
}

fn obj_bool(body: &str) -> String {
    obj_full(" -> bool", body)
}

/// The lines of tree `t` in `src`'s `.air`, its header and closing brace dropped.
#[track_caller]
fn t_lines(src: &str) -> Vec<String> {
    let lines = tree_lines(&air(src), "t");
    lines[1..].to_vec()
}

#[track_caller]
fn same_lines(src: &str, want: &[&str]) {
    let got = t_lines(src);
    assert_eq!(got, want, "tree t of:\n{src}\ngot:\n{}", got.join("\n"));
}

/// The `.air` locals (`let ..`) tree `t` declares.
fn t_locals(src: &str) -> usize {
    t_lines(src)
        .iter()
        .filter(|l| l.starts_with("let "))
        .count()
}

// ---- zero-cost MutexGuard patterns ---------------------------------------------------------

#[test]
fn let_else_try_lock_is_the_minimal_sequence() {
    let src = obj_bool(
        "let Some(_g) = self.occupied.try_lock() else { return false; }; self.n = 1; true",
    );
    same_lines(
        &src,
        &[
            "if stack.attr[0] != 0 {",
            "return false;",
            "}",
            "stack.attr[0] := 1;",
            "stack.attr[2] := 1;",
            "stack.attr[0] := 0;",
            "return true;",
        ],
    );
    assert_eq!(t_locals(&src), 0);
}

#[test]
fn try_lock_question_mark_is_the_error_exit() {
    let src = obj("let _g = self.occupied.try_lock()?; self.n = 1;");
    same_lines(
        &src,
        &[
            "if stack.attr[0] != 0 {",
            "return error;",
            "}",
            "stack.attr[0] := 1;",
            "stack.attr[2] := 1;",
            "stack.attr[0] := 0;",
            "return true;",
        ],
    );
    assert_eq!(t_locals(&src), 0);
}

#[test]
fn if_let_try_lock_scopes_the_guard_to_its_block() {
    let src = obj(
        "if let Some(_g) = self.occupied.try_lock() { self.n = 1; } else { self.n = 2; } self.n += 3;",
    );
    same_lines(
        &src,
        &[
            "if stack.attr[0] == 0 {",
            "stack.attr[0] := 1;",
            "stack.attr[2] := 1;",
            "stack.attr[0] := 0;",
            "} else {",
            "stack.attr[2] := 2;",
            "}",
            "stack.attr[2] += 3;",
            "return true;",
        ],
    );
    assert_eq!(t_locals(&src), 0);
}

#[test]
fn is_locked_tests_the_word_in_place() {
    same_lines(
        &obj_bool("!self.occupied.is_locked() && self.n > 0"),
        &[
            "if stack.attr[0] != 0 {",
            "return false;",
            "}",
            "if stack.attr[2] > 0 {",
            "return true;",
            "}",
            "return false;",
        ],
    );
    // A `Mutex<ObjectId>` holds an ID: `is_locked()` as a value is 0 or 1.
    same_lines(
        &obj_bool("self.user.is_locked()"),
        &[
            "if stack.attr[1] != 0 {",
            "return true;",
            "}",
            "return false;",
        ],
    );
}

#[test]
fn mutex_object_id_records_the_holder_and_reads_it_back() {
    same_lines(
        &obj("let Some(_g) = self.user.try_lock(sim.id) else { return; }; self.n = 1;"),
        &[
            "if stack.attr[1] != 0 {",
            "return true;",
            "}",
            "stack.attr[1] := my.id;",
            "stack.attr[2] := 1;",
            "stack.attr[1] := 0;",
            "return true;",
        ],
    );
    assert!(
        t_lines(&obj("let _g = self.user.try_lock(self.id)?;"))
            .contains(&"stack.attr[1] := stack.id;".to_owned())
    );
    same_lines(
        &obj("let Some(h) = self.user.holder() else { return; }; self.n = 1;"),
        &[
            "let __v_h_0 = stack.attr[1];",
            "if __v_h_0 == 0 {",
            "return true;",
            "}",
            "stack.attr[2] := 1;",
            "return true;",
        ],
    );
    let lines = t_lines(&obj("if let Some(h) = self.user.holder() { self.n = 1; }"));
    assert!(lines.contains(&"if __v_h_0 != 0 {".to_owned()), "{lines:?}");
}

#[test]
fn a_holder_must_be_a_live_id_read_in_place() {
    expect_err(
        &obj("let h = sim.id; let _g = self.user.try_lock(h)?;"),
        "a stored ID may be 0",
    );
    expect_err(
        &obj("let _g = self.user.try_lock()?;"),
        "takes the holder's ID",
    );
    expect_err(
        &obj("let _g = self.occupied.try_lock(sim.id)?;"),
        "takes no holder",
    );
}

// ---- drop on every exit ----------------------------------------------------------------------

#[test]
fn break_and_continue_drop_the_guards_they_leave() {
    same_lines(
        &obj(
            "while self.n < 5 { let _g = self.occupied.try_lock()?; if self.n == 2 { break; } if self.n == 3 { continue; } self.n += 1; }",
        ),
        &[
            "while stack.attr[2] < 5 {",
            "if stack.attr[0] != 0 {",
            "return error;",
            "}",
            "stack.attr[0] := 1;",
            "if stack.attr[2] == 2 {",
            "stack.attr[0] := 0;",
            "break;",
            "}",
            "if stack.attr[2] == 3 {",
            "stack.attr[0] := 0;",
            "continue;",
            "}",
            "stack.attr[2] += 1;",
            "stack.attr[0] := 0;",
            "}",
            "return true;",
        ],
    );
}

#[test]
fn labelled_jumps_drop_every_guard_they_leave_last_first() {
    same_lines(
        &obj(
            "'outer: while self.n < 5 { let _g = self.occupied.try_lock()?; while self.n < 9 { let Some(_h) = self.user.try_lock(sim.id) else { break 'outer; }; if self.n == 2 { continue 'outer; } self.n += 1; } }",
        ),
        &[
            "'__l_outer_0: while stack.attr[2] < 5 {",
            "if stack.attr[0] != 0 {",
            "return error;",
            "}",
            "stack.attr[0] := 1;",
            "while stack.attr[2] < 9 {",
            "if stack.attr[1] != 0 {",
            "stack.attr[0] := 0;",
            "break '__l_outer_0;",
            "}",
            "stack.attr[1] := my.id;",
            "if stack.attr[2] == 2 {",
            "stack.attr[1] := 0;",
            "stack.attr[0] := 0;",
            "continue '__l_outer_0;",
            "}",
            "stack.attr[2] += 1;",
            "stack.attr[1] := 0;",
            "}",
            "stack.attr[0] := 0;",
            "}",
            "return true;",
        ],
    );
}

#[test]
fn returns_drop_nested_guards_last_first() {
    same_lines(
        &obj_bool(
            "let Some(_a) = self.occupied.try_lock() else { return false; }; let Some(_b) = self.user.try_lock(sim.id) else { return false; }; if self.n == 1 { return true; } self.n = 2; true",
        ),
        &[
            "if stack.attr[0] != 0 {",
            "return false;",
            "}",
            "stack.attr[0] := 1;",
            "if stack.attr[1] != 0 {",
            "stack.attr[0] := 0;",
            "return false;",
            "}",
            "stack.attr[1] := my.id;",
            "if stack.attr[2] == 1 {",
            "stack.attr[1] := 0;",
            "stack.attr[0] := 0;",
            "return true;",
            "}",
            "stack.attr[2] := 2;",
            "stack.attr[1] := 0;",
            "stack.attr[0] := 0;",
            "return true;",
        ],
    );
}

#[test]
fn error_exits_drop_the_guard_first() {
    for (case, stmt) in [
        ("assert", "assert!(self.n > 0);"),
        ("?", "(self.n > 0)?;"),
        ("panic", "if self.n <= 0 { panic!(); }"),
    ] {
        let lines = t_lines(&obj(&format!(
            "let _g = self.occupied.try_lock()?; {stmt} self.n = 1;"
        )));
        let err = lines
            .iter()
            .enumerate()
            .skip(3)
            .find(|(_, l)| *l == "return error;")
            .map(|(i, _)| i)
            .unwrap_or_else(|| panic!("{case}: {lines:?}"));
        assert_eq!(lines[err - 1], "stack.attr[0] := 0;", "{case}: {lines:?}");
    }
}

#[test]
fn a_cancelled_loop_inside_a_guard_still_drops_it() {
    let lines = t_lines(&obj(
        "let _g = self.occupied.try_lock()?; #[cancel_on_abort] while self.n < 9 { self.n += 1; } self.n = 0;",
    ));
    assert_eq!(
        lines[lines.len() - 3..],
        ["stack.attr[2] := 0;", "stack.attr[0] := 0;", "return true;"],
        "{lines:?}"
    );
    // A guard in a cancel loop's body is dropped before the next pass tests the abort.
    let lines = t_lines(&obj(
        "#[cancel_on_abort] while self.n < 9 { let _g = self.occupied.try_lock()?; self.n += 1; }",
    ));
    let inc = lines
        .iter()
        .position(|l| l == "stack.attr[2] += 1;")
        .unwrap();
    assert_eq!(lines[inc + 1], "stack.attr[0] := 0;", "{lines:?}");
}

#[test]
fn a_cancel_propagating_out_of_a_nested_loop_drops_the_guard() {
    let src = obj(
        "#[cancel_on_abort] while self.n < 9 { let _g = self.occupied.try_lock()?; #[cancel_on_abort] while self.n < 5 { self.n += 1; } self.n += 2; }",
    );
    let lines = t_lines(&src);
    // Each way out of the outer body after the acquire passes an unlock: count them against
    // the acquires.
    let unlocks = lines.iter().filter(|l| *l == "stack.attr[0] := 0;").count();
    assert!(unlocks >= 2, "{}", lines.join("\n"));
    let joined = lines.join("\n");
    let prop = joined
        .find("__abort_1 != 0")
        .or_else(|| joined.find("__abort_0 != 0"));
    if let Some(at) = prop {
        let after = &joined[at..];
        let brk = after.find("break").unwrap();
        assert!(after[..brk].contains("stack.attr[0] := 0;"), "{joined}");
    }
}

#[test]
fn drop_releases_at_once_and_skips_the_scope_end() {
    same_lines(
        &obj("let _g = self.occupied.try_lock()?; self.n = 1; drop(_g); self.n = 2;"),
        &[
            "if stack.attr[0] != 0 {",
            "return error;",
            "}",
            "stack.attr[0] := 1;",
            "stack.attr[2] := 1;",
            "stack.attr[0] := 0;",
            "stack.attr[2] := 2;",
            "return true;",
        ],
    );
    // In a branch that then returns: that path drops once, the other at the end.
    same_lines(
        &obj(
            "let _g = self.occupied.try_lock()?; if self.n == 1 { drop(_g); self.n = 3; return; } self.n = 2;",
        ),
        &[
            "if stack.attr[0] != 0 {",
            "return error;",
            "}",
            "stack.attr[0] := 1;",
            "if stack.attr[2] == 1 {",
            "stack.attr[0] := 0;",
            "stack.attr[2] := 3;",
            "return true;",
            "}",
            "stack.attr[2] := 2;",
            "stack.attr[0] := 0;",
            "return true;",
        ],
    );
}

#[test]
fn a_guard_on_a_cursor_handle_points_the_cursor_at_it_to_unlock() {
    let src = obj_full("", "let _g = other.occupied.try_lock()?; other.n = 1;")
        .replace("sim: &mut Sim)", "sim: &mut Sim, other: Bench)");
    let lines = t_lines(&src);
    let unlock = lines
        .iter()
        .position(|l| l == "stack.attr[0] := 0;")
        .unwrap();
    assert_eq!(lines[unlock - 1], "stack_obj := param[0];", "{lines:?}");
}

// ---- on_drop -----------------------------------------------------------------------------------

#[test]
fn on_drop_runs_on_every_exit() {
    same_lines(
        &obj("let _g = on_drop(|| { self.n = 9; }); if self.n == 1 { return; } self.n = 2;"),
        &[
            "if stack.attr[2] == 1 {",
            "stack.attr[2] := 9;",
            "return true;",
            "}",
            "stack.attr[2] := 2;",
            "stack.attr[2] := 9;",
            "return true;",
        ],
    );
}

#[test]
fn an_unconditional_defuse_leaves_no_code_on_the_commit_path() {
    let src = obj(
        "let rollback = on_drop(|| { self.n = 5; }); if self.n == 3 { return; } rollback.defuse(); self.n = 4;",
    );
    same_lines(
        &src,
        &[
            "if stack.attr[2] == 3 {",
            "stack.attr[2] := 5;",
            "return true;",
            "}",
            "stack.attr[2] := 4;",
            "return true;",
        ],
    );
    assert_eq!(t_locals(&src), 0);
}

#[test]
fn drop_of_an_on_drop_guard_runs_its_closure_there() {
    same_lines(
        &obj("let g = on_drop(|| { self.n = 9; }); self.n = 2; drop(g); self.n = 3;"),
        &[
            "stack.attr[2] := 2;",
            "stack.attr[2] := 9;",
            "stack.attr[2] := 3;",
            "return true;",
        ],
    );
}

#[test]
fn a_defuse_in_a_branch_that_returns_needs_no_flag() {
    let src = obj(
        "let g = on_drop(|| { self.n = 9; }); if self.n == 1 { g.defuse(); return; } self.n = 2;",
    );
    same_lines(
        &src,
        &[
            "if stack.attr[2] == 1 {",
            "return true;",
            "}",
            "stack.attr[2] := 2;",
            "stack.attr[2] := 9;",
            "return true;",
        ],
    );
    assert_eq!(t_locals(&src), 0);
}

#[test]
fn guards_drop_in_one_last_first_order() {
    let lines = t_lines(&obj(
        "let _a = on_drop(|| { self.n = 1; }); let _c = on_drop(|| { self.n = 2; }); let _b = self.occupied.try_lock()?; self.n = 7;",
    ));
    let tail: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .skip_while(|l| *l != "stack.attr[2] := 7;")
        .collect();
    assert_eq!(
        tail,
        [
            "stack.attr[2] := 7;",
            "stack.attr[0] := 0;",
            "stack.attr[2] := 2;",
            "stack.attr[2] := 1;",
            "return true;"
        ],
        "{lines:?}"
    );
}

// ---- refusals ------------------------------------------------------------------------------------

#[test]
fn lock_is_refused_with_the_reason() {
    expect_err(
        &obj("let g = self.occupied.lock();"),
        "single-threaded and cooperatively",
    );
}

#[test]
fn taking_a_held_mutex_again_is_refused() {
    expect_err(
        &obj("let _a = self.occupied.try_lock()?; let _b = self.occupied.try_lock()?;"),
        "already locked by a guard in scope",
    );
    expect_err(
        &obj(
            "let _a = self.occupied.try_lock()?; if let Some(_b) = self.occupied.try_lock() { self.n = 1; }",
        ),
        "already locked by a guard in scope",
    );
}

#[test]
fn a_guard_is_consumed_once() {
    expect_err(
        &obj("let g = self.occupied.try_lock()?; drop(g); self.n = 1; drop(g);"),
        "already released",
    );
    expect_err(
        &obj("let g = on_drop(|| { self.n = 9; }); g.defuse(); g.defuse();"),
        "already released",
    );
    expect_err(
        &obj("let g = on_drop(|| { self.n = 9; }); g.defuse(); drop(g);"),
        "already released",
    );
    expect_err(
        &obj("let g = self.occupied.try_lock()?; g.defuse();"),
        "is a 'MutexGuard'",
    );
}

#[test]
fn a_guard_is_no_value() {
    for stmt in [
        "return g;",
        "let h = g;",
        "self.n = g;",
        "Self::poke(self, sim, g);",
    ] {
        expect_err(
            &obj_bool(&format!("let g = self.occupied.try_lock()?; {stmt} true")),
            "is a guard, not a value",
        );
    }
    expect_err(
        &obj("let g = self.occupied.try_lock()?; let g = 1; self.n = g;"),
        "names a guard for the rest of its block",
    );
    expect_err(
        &obj("let mut _g = self.occupied.try_lock()?;"),
        "takes no 'mut'",
    );
    expect_err(&obj("let _ = self.occupied.try_lock()?;"), "binds no guard");
    expect_err(&obj("self.occupied.try_lock();"), "would unlock at once");
}

#[test]
fn a_release_in_a_branch_must_return() {
    expect_err(
        &obj("let g = on_drop(|| { self.n = 9; }); if self.n == 1 { g.defuse(); } self.n = 2;"),
        "must be followed by a return on every path",
    );
    expect_err(
        &obj("let g = self.occupied.try_lock()?; while self.n < 3 { drop(g); }"),
        "must be followed by a return on every path",
    );
}

#[test]
fn nothing_leaves_an_on_drop_closure() {
    for (glue, what) in [
        ("return;", "'return' cannot leave"),
        ("(self.n > 0)?;", "'?' cannot leave"),
        ("assert!(self.n > 0);", "'assert!' cannot leave"),
        ("panic!();", "'panic!()' cannot leave"),
        ("raw { idle(1); }", "'raw { .. }' is not allowed"),
        (
            "let _h = on_drop(|| { self.n = 1; });",
            "a guard cannot be taken",
        ),
        (
            "let _h = self.occupied.try_lock()?;",
            "a guard cannot be taken",
        ),
    ] {
        expect_err(&obj(&format!("let _g = on_drop(|| {{ {glue} }});")), what);
    }
    expect_err(
        &obj("while true { let _g = on_drop(|| { break; }); }"),
        "'break' cannot leave",
    );
    expect_err(
        &obj("'o: while true { let _g = on_drop(|| { while self.n < 3 { continue 'o; } }); }"),
        "a jump to 'o cannot leave",
    );
    // A defused closure is checked too.
    expect_err(
        &obj("let g = on_drop(|| { return; }); g.defuse();"),
        "'return' cannot leave",
    );
    // Jumps inside the closure's own loops are fine.
    try_compile(&obj(
        "let _g = on_drop(|| { 'w: while self.n < 3 { if self.n == 2 { break 'w; } self.n += 1; } });",
    ))
    .unwrap();
}

#[test]
fn a_raw_edge_out_of_its_block_is_refused_with_a_guard() {
    for raw in ["raw { -> true: 4 }", "raw { -> true: @far }"] {
        for src in [
            obj(&format!("let _g = self.occupied.try_lock()?; {raw}")),
            obj(&format!(
                "{raw} let _g = self.occupied.try_lock()?; self.n = 1;"
            )),
            obj(&format!(
                "if let Some(_g) = self.occupied.try_lock() {{ self.n = 1; }} {raw}"
            )),
        ] {
            expect_err(&src, "an edge out of it");
        }
    }
    // A raw block whose edges stay in it is fine.
    try_compile(&obj(
        "let _g = self.occupied.try_lock()?; raw { expr(stack.attr[2] := 1) -> true: @x, false: @x; @x: expr(stack.attr[2] := 2); }",
    ))
    .unwrap();
}

#[test]
fn drop_and_defuse_name_a_guard() {
    expect_err(&obj("let x = 1; drop(x);"), "releases a guard in scope");
    expect_err(
        &obj("let x = 1; x.defuse();"),
        "an 'on_drop' guard in scope",
    );
}

// ---- Mutex fields ---------------------------------------------------------------------------------

#[test]
fn a_mutex_field_is_no_value() {
    expect_err(&obj("let x = self.occupied;"), "is no value");
    expect_err(&obj("self.occupied = 1;"), "is no value");
    expect_err(&obj("self.user += 1;"), "is no value");
    expect_err(
        &obj("let _g = self.n.try_lock()?;"),
        "needs a 'Mutex<()>' or 'Mutex<ObjectId>' field",
    );
}

#[test]
fn init_frees_every_mutex_and_default_gives_none_a_value() {
    let air = air(&obj("self.n = 1;"));
    let init = tree_lines(&air, "Init");
    assert_eq!(
        init[1..],
        ["my.attr[0] := 0;", "my.attr[1] := 0;", "return true;"],
        "{air}"
    );
    let src = obj("self.n = 1;").replace("#[derive(Default)]\n", "")
        + "impl Default for Bench { fn default() -> Self { Self { occupied: 1, user: 0, n: 2 } } }\n";
    expect_err(&src, "starts free (0)");
}

#[test]
fn a_declared_reset_hook_frees_every_mutex_first() {
    let src = obj("self.n = 1;").replace(
        "    const GUID: u32 = 0x7F40_02D0;\n",
        "    const GUID: u32 = 0x7F40_02D0;\n    fn reset(&mut self) { self.n = 4; }\n",
    );
    let air = air(&src);
    let reset = tree_lines(&air, "Reset");
    assert_eq!(
        reset[1..4],
        ["my.attr[0] := 0;", "my.attr[1] := 0;", "my.attr[2] := 4;"],
        "{air}"
    );
}

// ---- analyses -------------------------------------------------------------------------------------

const UNSET_X: &str = "local 'x' may be read before it is initialized";

#[test]
fn definite_initialization_sees_one_branch_of_a_guard() {
    // The `else` leaves: a write there initializes nothing after the guard.
    expect_err(
        &obj(
            "let x: i16; let Some(_g) = self.occupied.try_lock() else { x = 1; return; }; self.n = x;",
        ),
        UNSET_X,
    );
    // An `if let` with a write in one arm only.
    expect_err(
        &obj("let x: i16; if let Some(_g) = self.occupied.try_lock() { x = 1; } self.n = x;"),
        UNSET_X,
    );
    try_compile(&obj(
        "let x: i16; if let Some(_g) = self.occupied.try_lock() { x = 1; } else { x = 2; } self.n = x;",
    ))
    .unwrap();
    try_compile(&obj(
        "let x: i16; let Some(_g) = self.occupied.try_lock() else { return; }; x = 3; self.n = x;",
    ))
    .unwrap();
    // A defused closure may never run: its write is not definite.
    expect_err(
        &obj(
            "let x: i16; 's: { let g = on_drop(|| { x = 1; }); if self.n == 1 { return; } g.defuse(); } self.n = x;",
        ),
        UNSET_X,
    );
    // Without one it runs as the block ends, on every path.
    try_compile(&obj(
        "let x: i16; 's: { let _g = on_drop(|| { x = 1; }); self.n = 1; } self.n = x;",
    ))
    .unwrap();
    // A closure reading an unset local at the scope's end is refused.
    expect_err(
        &obj("let x: i16; let _g = on_drop(|| { self.n = x; }); if self.n == 1 { return; } x = 2;"),
        UNSET_X,
    );
}

#[test]
fn an_on_drop_closure_takes_no_temp_binding() {
    expect_err(
        &obj("#[temp(0)] let t: i16; t = 1; let _g = on_drop(|| { self.n = 1; }); self.n = t;"),
        "on_drop",
    );
}

// ---- format --------------------------------------------------------------------------------------

#[test]
fn every_new_form_formats_canonically() {
    let src = r#"#[derive(Default)]
struct Bench {
    occupied: Mutex<()>,
    user: Mutex<ObjectId>,
    n: i16,
}

impl Object for Bench {
    const NAME: &str = "Bench";
    const GUID: u32 = 0x7F40_02D0;
}

impl Bench {
    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim) -> bool {
        let Some(_g) = self.occupied.try_lock() else {
            return false;
        };
        let _h = self.user.try_lock(sim.id)?;
        if let Some(_k) = self.occupied.try_lock() {
            self.n = 1;
        } else {
            self.n = 2;
        }
        let rollback = on_drop(|| {
            self.n = 5;
        });
        if self.user.is_locked() {
            drop(_h);
            return true;
        }
        rollback.defuse();
        !self.occupied.is_locked()
    }
}
"#;
    assert_eq!(format_v2_source(src).unwrap(), src);
}
#[test]
fn a_guard_whose_body_moves_the_cursor_unlocks_through_a_snapshot() {
    same_lines(
        &obj("let _g = self.occupied.try_lock()?; unsafe { stack_obj = self.n; } self.n = 1;"),
        &[
            "if stack.attr[0] != 0 {",
            "return error;",
            "}",
            "stack.attr[0] := 1;",
            "let __lock_obj_0 = stack_obj;",
            "stack_obj := stack.attr[2];",
            "stack.attr[2] := 1;",
            "let __pre_stack_obj_1 = stack_obj;",
            "stack_obj := __lock_obj_0;",
            "stack.attr[0] := 0;",
            "stack_obj := __pre_stack_obj_1;",
            "return true;",
        ],
    );
}

#[test]
fn a_shared_receiver_tests_a_mutex_but_cannot_take_it() {
    let shared = |ret: &str, body: &str| {
        obj_full(ret, body).replace("fn t(&mut self, sim: &mut Sim)", "fn t(&self, sim: &Sim)")
    };
    expect_err(
        &shared("", "let _g = self.occupied.try_lock()?;"),
        "cannot lock a mutex on 'self' in '&self'",
    );
    same_lines(
        &shared(" -> bool", "self.occupied.is_locked()"),
        &[
            "if stack.attr[0] != 0 {",
            "return true;",
            "}",
            "return false;",
        ],
    );
}

// ---- review regressions --------------------------------------------------------------------------

/// `obj_full` with extra parameters after `sim`.
fn obj_with_params(params: &str, ret: &str, body: &str) -> String {
    obj_full(ret, body).replace(
        "fn t(&mut self, sim: &mut Sim)",
        &format!("fn t(&mut self, sim: &mut Sim, {params})"),
    )
}

#[test]
fn a_nested_release_whose_block_can_jump_out_is_refused() {
    // The `break` leaves the loop with `g` consumed, so its closure would run twice.
    expect_err(
        &obj(
            "let g = on_drop(|| { self.n += 1; }); while self.n < 5 { drop(g); if self.n == 1 { break; } return; }",
        ),
        "with no 'break' or 'continue' out of that block",
    );
    expect_err(
        &obj(
            "let g = on_drop(|| { self.n += 1; }); while self.n < 5 { g.defuse(); if self.n == 0 { break; } return; }",
        ),
        "with no 'break' or 'continue' out of that block",
    );
    expect_err(
        &obj(
            "let g = self.occupied.try_lock()?; while self.n < 3 { drop(g); if self.n == 0 { continue; } return; }",
        ),
        "with no 'break' or 'continue' out of that block",
    );
    // A jump that stays inside the rest of the block is fine.
    try_compile(&obj(
        "let g = self.occupied.try_lock()?; if self.n == 4 { drop(g); while self.n < 3 { if self.n == 2 { break; } self.n += 1; } return; } self.n = 1;",
    ))
    .expect("a loop of its own may break");
}

#[test]
fn a_release_leaves_later_guards_to_the_scope_end() {
    let lines = t_lines(&obj(
        "let g = self.occupied.try_lock()?; let _c = on_drop(|| { self.n = 1; }); drop(g); self.n = 2;",
    ));
    let tail: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .skip_while(|l| *l != "stack.attr[0] := 1;")
        .collect();
    assert_eq!(
        tail,
        [
            "stack.attr[0] := 1;",
            "stack.attr[0] := 0;",
            "stack.attr[2] := 2;",
            "stack.attr[2] := 1;",
            "return true;"
        ],
        "{lines:?}"
    );
    let lines = t_lines(&obj(
        "let g = on_drop(|| { self.n = 3; }); let _c = on_drop(|| { self.n = 1; }); g.defuse(); self.n = 2;",
    ));
    assert_eq!(
        lines,
        ["stack.attr[2] := 2;", "stack.attr[2] := 1;", "return true;"],
        "{lines:?}"
    );
}

#[test]
fn an_on_drop_after_a_defused_guard_initializes_nothing_early() {
    expect_err(
        &obj(
            "let x: i16; let g = on_drop(|| { self.n = 3; }); let _c = on_drop(|| { x = 1; }); g.defuse(); self.n = x;",
        ),
        "may be read before it is initialized",
    );
}

#[test]
fn a_locked_handle_is_not_reassigned_in_the_guard_scope() {
    expect_err(
        &obj_with_params(
            "other: Bench, another: Bench",
            "",
            "let mut q: Bench = other; let _g = q.occupied.try_lock()?; q = another; self.n = 3;",
        ),
        "is assigned while this guard holds",
    );
    try_compile(&obj_with_params(
        "other: Bench, another: Bench",
        "",
        "let mut q: Bench = other; let _g = q.occupied.try_lock()?; self.n = 3;",
    ))
    .expect("a handle the scope keeps");
}

#[test]
fn a_holder_is_never_the_raw_cursor_and_self_id_always_is_one() {
    expect_err(
        &obj_with_params(
            "other: Bench",
            " -> bool",
            "unsafe { stack_obj = 0; let _g = other.user.try_lock(stack_obj)?; return other.user.is_locked(); }",
        ),
        "not the raw 'stack_obj'",
    );
    try_compile(&obj_with_params(
        "lot: &Lot",
        "",
        "for o in SetToNext::part() { let _g = self.user.try_lock(self.id)?; o.attr[2] = 3; }",
    ))
    .expect("self.id is live inside an object loop");
}

#[test]
fn a_defused_closure_is_still_checked() {
    expect_err(
        &obj("let g = on_drop(|| { self.missing = 1; }); g.defuse();"),
        "missing",
    );
    expect_err(
        &obj_with_params(
            "lot: &Lot",
            "",
            "let g = on_drop(|| { 'inner: for x in lot.objects() { self.n = x.attr[0]; } else { continue 'inner; } }); g.defuse();",
        ),
        "in 'for ... else' cannot target an enclosing loop",
    );
}

#[test]
fn is_locked_as_a_value_takes_no_argument() {
    expect_err(
        &obj("let b = self.occupied.is_locked(123); if b { self.n = 2; }"),
        "'is_locked()' takes no argument",
    );
}

#[test]
fn a_method_named_try_lock_is_still_a_call() {
    let src = obj("let v = self.try_lock(sim)?; self.n = v;").replace(
        "    #[bhav(id = 4301)]\n    fn poke",
        "    #[bhav(id = 4302)]\n    #[ret(temp = 0)]\n    fn try_lock(&self, sim: &mut Sim) -> Option<i16> { Some(4) }\n\n    #[bhav(id = 4301)]\n    fn poke",
    );
    try_compile(&src).expect("a user method named try_lock");
}

#[test]
fn a_mutex_drop_keeps_a_temp_binding() {
    try_compile(&obj(
        "let g = self.occupied.try_lock()?; #[temp(0)] let t: i16 = 1; drop(g); self.n = t;",
    ))
    .expect("an unlock writes only the mutex word");
}

/// An `on_drop` closure runs after the cursor may have moved, so it cannot name a cursor
/// handle.
#[test]
fn an_on_drop_closure_cannot_name_a_cursor_handle() {
    expect_err(
        &obj("let o: Object = self.id; let _g = on_drop(|| { o.attr[0] = 1; }); stack_obj = 7;"),
        "an 'on_drop' closure runs as its scope ends, after the cursor may have moved, so it cannot name cursor handle 'o'",
    );
}

/// The removed `#[interaction(.., lock = ..)]`, `with lock(..) { .. }` and `defer { .. }`
/// each fail to parse, with an error that names the `Mutex<()>` / `on_drop` form to write.
#[test]
fn the_removed_lock_and_defer_forms_name_their_replacements() {
    expect_err(
        &obj("with lock(self.occupied) { self.n = 1; }"),
        "'with lock(..) { .. }' was removed: make the field a 'Mutex<()>'",
    );
    expect_err(
        &obj("defer { self.n = 1; } self.n = 2;"),
        "'defer { .. }' was removed: bind an 'on_drop' guard",
    );
    expect_err(
        &obj("let _g = on_drop(|| { defer { self.n = 1; } });"),
        "'defer { .. }' was removed",
    );
    let src = obj("self.n = 1;").replace(
        "    #[bhav(id = 4301)]\n    fn poke",
        "    #[interaction(\"Sit\", lock = self.occupied)]\n    fn sit(&mut self, sim: &mut Sim) {}\n\n    #[bhav(id = 4301)]\n    fn poke",
    );
    assert!(src.contains("lock = self.occupied"), "{src}");
    expect_err(
        &src,
        "'#[interaction(.., lock = ..)]' was removed: make the field a 'Mutex<()>'",
    );
    // Neither word is reserved: only the removed statement shapes are refused.
    try_compile(&obj(
        "let with: i16 = 1; let defer: i16 = with; self.n = defer;",
    ))
    .expect("'with' and 'defer' stay plain names");
    // Nor as an `unsafe { .. }` block's tail value.
    try_compile(&obj(
        "let with: i16 = 1; let defer: i16 = 2; self.n = unsafe { defer } + unsafe { with + 1 };",
    ))
    .expect("an unsafe block's tail can name 'with' and 'defer'");
}

/// A lock is taken only on a declared `Mutex<T>` field: an unknown field, a plain word and a
/// foreign object's indexed word each fail where they are taken.
#[test]
fn a_try_lock_needs_a_declared_mutex_field() {
    let foreign = "let Some(other) = find_best_object(prep) else { return; }; ";
    for (body, want) in [
        (
            "let Some(_g) = self.missing.try_lock() else { return; }; self.n = 1;".to_owned(),
            "unknown object state or field 'self.missing'",
        ),
        (
            "let Some(_g) = self.n.try_lock() else { return; }; self.n = 1;".to_owned(),
            "'.try_lock()' needs a 'Mutex<()>' or 'Mutex<ObjectId>' field, found 'i16'",
        ),
        (
            format!(
                "{foreign}let Some(_g) = other.attr[0].try_lock() else {{ return; }}; sleep(1);"
            ),
            "'.try_lock()' needs a 'Mutex<()>' or 'Mutex<ObjectId>' field, found 'i16'",
        ),
        (
            format!(
                "{foreign}let Some(_g) = other.occupied.try_lock() else {{ return; }}; sleep(1);"
            ),
            "unknown field 'other.occupied' on an object handle",
        ),
    ] {
        expect_err(&obj_with_params("lot: &Lot", "", &body), want);
    }
}
