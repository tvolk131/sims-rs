//! `.antics` v3.3 Wave 7H-1: mixed `&&` / `||` / `!` conditions lower as test-node jumps.
//!
//! A condition that nests `&&` and `||` (`a && (b || c)`, `(a && b) || c`, `!(a && b)`), each
//! test a simple `.air` condition, lowers as one node per test whose exits go to the next test
//! or an arm, with no `__cond` local. Without an `else`, an `&&` tree is the nest of `if`s it
//! spells and builds the same bytes. Labelled blocks join the exits, so arms may `break`,
//! `continue` or `return`. The tests run in source order and short-circuit. `if` expressions
//! and `while` conditions take the same lowering. All sources are synthetic.

use crate::v2_helpers::{air, compile_err, compile_named, tree_lines};

/// An object with states `n`, `m`, `k`, a tree `ok` (4402, `-> bool`, which bumps `k`), and a
/// tree `t` (4400, `-> bool`) running `body`.
fn obj(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    n: i16,
    m: i16,
    k: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0714;
}}

impl Ledger {{
    #[bhav(id = 4402)]
    fn ok(&mut self, sim: &mut Sim) -> bool {{
        self.k += 1;
        self.n > 3
    }}

    #[bhav(id = 4400)]
    fn t(&mut self, sim: &mut Sim) -> bool {{
        {body}
    }}
}}
"#
    )
}

fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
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

/// The lines of tree `t` for `body`, its header dropped.
#[track_caller]
fn lines(body: &str) -> Vec<String> {
    tree_lines(&air(&obj(body)), "t")[1..].to_vec()
}

/// Asserts tree `t` declares no local (`__cond`, `__wcond`, `__ifv` and the like).
#[track_caller]
fn no_locals(case: &str, body: &str) {
    let got = lines(body);
    assert!(
        got.iter().all(|l| !l.starts_with("let ")),
        "{case}: a local was declared\n{}",
        got.join("\n")
    );
}

// ---- without `else`: the nested spelling ---------------------------------------------------

#[test]
fn and_then_or_is_the_nested_if() {
    same(
        "a && b && (c || d)",
        "if self.n > 1 && self.m != 2 && (self.k == 3 || self.ok(sim)) { return false; } true",
        "if self.n > 1 && self.m != 2 { if self.k == 3 || self.ok(sim) { return false; } } true",
    );
    no_locals(
        "a && b && (c || d)",
        "if self.n > 1 && self.m != 2 && (self.k == 3 || self.ok(sim)) { return false; } true",
    );
}

#[test]
fn a_negated_call_first_then_an_or_is_the_nested_if() {
    // The shape a lifted guard takes: `!helper() && x != K && (y != 1 || z != K2)`.
    same(
        "!f() && a && (b || c)",
        "if !self.ok(sim) && self.n != 2 && (self.m != 1 || self.k != 3) { return false; } true",
        "if !self.ok(sim) { if self.n != 2 { if self.m != 1 || self.k != 3 { return false; } } } true",
    );
}

#[test]
fn an_or_in_the_middle_is_the_nested_if() {
    same(
        "a && (b || c) && d",
        "if self.n > 1 && (self.m == 2 || self.k == 3) && self.ok(sim) { self.n = 9; } true",
        "if self.n > 1 { if self.m == 2 || self.k == 3 { if self.ok(sim) { self.n = 9; } } } true",
    );
    same(
        "(a || b) && (c || d)",
        "if (self.n > 1 || self.m == 2) && (self.k == 3 || self.ok(sim)) { self.n = 9; } true",
        "if self.n > 1 || self.m == 2 { if self.k == 3 || self.ok(sim) { self.n = 9; } } true",
    );
}

#[test]
fn an_and_inside_an_or_needs_no_local() {
    for (case, body) in [
        (
            "(a && b) || c",
            "if (self.n > 1 && self.m == 2) || self.k == 3 { return false; } true",
        ),
        (
            "a || (b && c)",
            "if self.n > 1 || self.m == 2 && self.ok(sim) { return false; } true",
        ),
        (
            "(a && b) || (c && d)",
            "if self.n > 1 && self.m == 2 || self.k == 3 && self.ok(sim) { self.n = 0; } true",
        ),
        // Under a `!`, a test's exits carry the opposite of the condition's value: each arm
        // they reach overwrites the last result first.
        (
            "!(a && b)",
            "if !(self.n > 1 && self.m == 2) { unsafe { temp[0] = 1; } } else { unsafe { temp[0] = 2; } } true",
        ),
        (
            "!(a || b) && c",
            "if !(self.n > 1 || self.m == 2) && self.ok(sim) { self.n = 0; } else { unsafe { temp[0] = 2; } } true",
        ),
    ] {
        no_locals(case, body);
    }
    // Each exit that reaches the `then` body leaves through the one `return false`: the same
    // graph as the guards written out.
    same(
        "(a && b) || c",
        "if (self.n > 1 && self.m == 2) || self.k == 3 { return false; } true",
        "if self.n > 1 { if self.m == 2 { return false; } } if self.k == 3 { return false; } true",
    );
}

// ---- with `else` ----------------------------------------------------------------------------

#[test]
fn an_and_tree_shares_its_else() {
    let body =
        "if self.n > 1 && (self.m == 2 || self.k == 3) { self.n = 7; } else { self.n = 0; } true";
    no_locals("a && (b || c), else", body);
    same(
        "a && (b || c), else",
        body,
        "'done: { if self.n > 1 { 'x: { if !(self.m == 2) { if !(self.k == 3) { break 'x; } } self.n = 7; break 'done; } } self.n = 0; } true",
    );
    let got = lines(body);
    assert_eq!(
        got.iter().filter(|l| *l == "stack.attr[0] := 0;").count(),
        1,
        "the else body is written once:\n{}",
        got.join("\n")
    );
}

#[test]
fn an_or_tree_writes_its_else_inside_the_tests() {
    // One operand suffices: the tests guard the `else` body for the opposite outcome, then
    // the `then` body follows, as `if a || b { .. } else { .. }` lowers.
    let body =
        "if (self.n > 1 && self.m == 2) || self.k == 3 { self.n = 7; } else { self.n = 0; } true";
    no_locals("(a && b) || c, else", body);
    same(
        "(a && b) || c, else",
        body,
        "'done: { 'x: { if self.n > 1 { if self.m == 2 { break 'x; } } if !(self.k == 3) { self.n = 0; break 'done; } } self.n = 7; } true",
    );
}

#[test]
fn arms_that_leave_need_no_join() {
    for (case, body) in [
        (
            "both return",
            "if self.n > 1 && (self.m == 2 || self.k == 3) { return true; } else { return false; }",
        ),
        (
            "or tree, both return",
            "if (self.n > 1 && self.m == 2) || self.k == 3 { return true; } else { return false; }",
        ),
    ] {
        no_locals(case, body);
        let got = lines(body);
        assert!(
            got.iter().filter(|l| l.contains("'__l_sc")).count() <= 2,
            "{case}: no join block\n{}",
            got.join("\n")
        );
    }
}

// ---- loops -----------------------------------------------------------------------------------

#[test]
fn arms_may_break_and_continue_the_loop_around() {
    for (case, body) in [
        (
            "break, no else",
            "while self.n < 9 { self.n += 1; if self.m > 0 && (self.k == 1 || self.n == 4) { break; } } true",
        ),
        (
            "continue, no else",
            "while self.n < 9 { self.n += 1; if (self.m > 0 && self.k == 1) || self.n == 4 { continue; } self.m += 1; } true",
        ),
        (
            "break and continue, else",
            "while self.n < 9 { self.n += 1; if self.m > 0 && (self.k == 1 || self.n == 4) { self.m = 0; break; } else { self.k += 1; continue; } } true",
        ),
        (
            "or tree, statements then break",
            "while self.n < 9 { self.n += 1; if (self.m > 0 && self.k == 1) || self.n == 4 { self.m = 0; break; } } true",
        ),
    ] {
        no_locals(case, body);
    }
    // A `break` in the `then` body leaves the loop, not a labelled block of the tree. (The
    // nested spelling `if m > 0 { if k == 1 || n == 4 { break; } }` holds its `||` in a
    // `__cond` local: its tests read state words, so the jump-only `||` refuses them.)
    same(
        "break, no else",
        "while self.n < 9 { self.n += 1; if self.m > 0 && (self.k == 1 || self.n == 4) { break; } } true",
        "'lp: while self.n < 9 { self.n += 1; if self.m > 0 { 'x: { if !(self.k == 1) { if !(self.n == 4) { break 'x; } } break 'lp; } } } true",
    );
}

#[test]
fn a_while_condition_tree_needs_no_local() {
    // The `__wcond` lowering enters the body with the last result `false` and leaves the loop
    // with `true`; a test's own result differs, so both overwrite it first.
    let body = "while self.n < 9 && (self.m == 1 || self.k == 2) { unsafe { temp[0] = 1; } self.n += 1; } unsafe { temp[1] = 0; } true";
    no_locals("while a && (b || c)", body);
    let body = "while !(self.n > 8 || self.m == 1) || self.k == 2 { unsafe { temp[0] = 1; } self.n += 1; self.k = 0; } unsafe { temp[1] = 0; } true";
    no_locals("while !(a || b) || c", body);
}

#[test]
fn a_while_tree_whose_body_may_see_the_last_result_keeps_its_local() {
    let got = lines("while self.n < 9 && (self.m == 1 || self.k == 2) { self.n += 1; } true");
    assert!(
        got.iter().any(|l| l.starts_with("let ")),
        "{}",
        got.join("\n")
    );
}

#[test]
fn a_while_over_a_negated_flat_chain_keeps_its_local() {
    // As `while a && b` does: the loop keeps its bytes, so `loop { if a && b { break; } .. }`
    // is not the same loop, and keeps its own spelling.
    let got = lines("while !(self.n > 8 && self.m == 1) { self.n += 1; } true");
    assert!(
        got.iter().any(|l| l.starts_with("let ")),
        "{}",
        got.join("\n")
    );
}

// ---- `if` expressions ----------------------------------------------------------------------

#[test]
fn an_if_expression_tree_writes_its_value_once_per_arm() {
    let body =
        "let v = if self.n > 1 && (self.m == 2 || self.k == 3) { 4 } else { 5 }; self.n = v; true";
    let got = lines(body);
    assert!(
        got.iter().all(|l| !l.contains("__cond")),
        "no __cond:\n{}",
        got.join("\n")
    );
    same(
        "if-expr tree",
        body,
        "let v: i16; if self.n > 1 && (self.m == 2 || self.k == 3) { v = 4; } else { v = 5; } self.n = v; true",
    );
}

// ---- order and short circuit ---------------------------------------------------------------

#[test]
fn a_call_after_a_failing_test_is_never_reached() {
    // `ok()` (a tree call that bumps `k`) runs only when `n > 1` held and `m == 2` did not.
    let got = lines("if self.n > 1 && (self.m == 2 || self.ok(sim)) { return false; } true");
    let test_n = got
        .iter()
        .position(|l| l.contains("stack.attr[0] > 1"))
        .expect("n test");
    let test_m = got
        .iter()
        .position(|l| l.contains("stack.attr[1] == 2"))
        .expect("m test");
    let call = got
        .iter()
        .position(|l| l.contains("4402"))
        .expect("ok call");
    assert!(test_n < test_m && test_m < call, "{}", got.join("\n"));
}

#[test]
fn a_flat_chain_keeps_its_own_lowering() {
    // Flat chains are not trees: `a || b` without an `else` keeps its single-pass loop.
    let got = lines("if self.n > 1 || self.m == 2 { self.n = 0; } true");
    assert!(
        got.iter().any(|l| l == "while true {"),
        "{}",
        got.join("\n")
    );
    assert!(
        got.iter().all(|l| !l.contains("'__l_sc")),
        "{}",
        got.join("\n")
    );
}

// ---- what the `__cond` lowering hands on -----------------------------------------------------

/// Asserts tree `t` declares a local: the condition keeps the `__cond` lowering.
#[track_caller]
fn keeps_local(case: &str, body: &str) {
    let got = lines(body);
    assert!(
        got.iter().any(|l| l.starts_with("let ")),
        "{case}: expected the `__cond` lowering\n{}",
        got.join("\n")
    );
}

#[test]
fn an_arm_that_may_see_a_flipped_last_result_keeps_the_local() {
    // Under the `!`, `x == 0`'s false exit would enter the arm with the last result `false`;
    // `__cond != 0` enters it with `true`, and starting an action reads it.
    keeps_local(
        "!(a && b) into a reading arm",
        "if !(self.n == 0 && self.m == 0) { gosub_found_action(); } true",
    );
    // Without an arm, the code after the `if` is reached the same way.
    keeps_local(
        "!(a || b) && c falling through",
        "if !(self.n > 1 || self.m == 2) && self.ok(sim) { self.n = 0; } true",
    );
    // A test spelled negated keeps its node's result, as in a flat chain.
    no_locals(
        "!(a == b) && (c || d)",
        "if !(self.n == 0) && (self.m == 1 || self.k == 2) { gosub_found_action(); } true",
    );
}

#[test]
fn an_object_that_reads_global_34_keeps_the_local() {
    // Each `__cond` store is an Expression, which sets the scratch pointer that global 34
    // reads: the object keeps the stores.
    let src = obj(
        "if (self.n == 1 && self.m == 2) || self.ok(sim) { unsafe { UiEffect::relationship(global[34]).run(); } } true",
    )
    .replace(
        "fn t(&mut self, sim: &mut Sim)",
        "fn t(&mut self, sim: &mut Sim, world: &World)",
    );
    let got = tree_lines(&air(&src), "t");
    assert!(
        got.iter().any(|l| l.contains("let __cond")),
        "{}",
        got.join("\n")
    );
}

#[test]
fn an_arm_that_returns_hands_no_cursor_state_on() {
    // The `then` arm moves the cursor to `self` and returns: the code after the `if` still sees
    // the cursor at object 10, so the write through it is no mutation of `self`.
    let src = r#"#[derive(Default)]
struct Ledger {
    n: i16,
}

impl Object for Ledger {
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0714;
}

impl Ledger {
    #[bhav(id = 4400)]
    fn t(&self, sim: &mut Sim, x: i16, y: i16) -> bool {
        unsafe { stack_obj = 10; }
        if x == 1 && (y == 2 || y == 3) {
            unsafe { stack_obj = self.id; }
            return false;
        }
        unsafe { stack_obj.attr[0] = 1; }
        true
    }
}
"#;
    compile_named("cursor.antics", src);
    assert!(
        tree_lines(&air(src), "t")
            .iter()
            .all(|l| !l.starts_with("let "))
    );
}

#[test]
fn a_test_after_a_skippable_helper_sees_every_cursor_state() {
    // With `x == 1`, `move_off` is skipped and the cursor may still be `self`, so `poke` (a
    // `&mut self` tree) through it is refused in a `&self` tree.
    let src = r#"#[derive(Default)]
struct Ledger {
    n: i16,
}

impl Object for Ledger {
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0714;
}

impl Ledger {
    fn move_off(&self, sim: &mut Sim) -> bool {
        unsafe { stack_obj = 10; }
        true
    }

    #[bhav(id = 4401)]
    fn poke(&mut self, sim: &mut Sim) -> bool {
        self.n = 1;
        true
    }

    #[bhav(id = 4400)]
    fn t(&self, sim: &mut Sim, x: i16, y: i16) -> bool {
        if (x == 1 || self.move_off(sim)) && (stack_obj.poke(sim) || y == 3) {
            return false;
        }
        true
    }
}
"#;
    let err = compile_err(src);
    assert!(err.contains("'poke'"), "expected a refusal, got {err:?}");
}
