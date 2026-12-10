//! `.antics` v3.3 Wave 7E-1: Rust 2024 `if` `let` chains.
//!
//! `if a && let Some(v) = f() && b(v) { .. } else { .. }` joins boolean tests and `let Some(..)`
//! clauses with `&&`, left to right, short-circuit. A `let` clause's binding is in scope in the
//! links after it and in the `then` body, not in the `else` body.
//!
//! Each chain compiles to the same IFF bytes as its written-out form: nested `if`s without an
//! `else`, and with one the same nest inside a labelled block that the `then` body leaves, so
//! every failing link reaches the one `else` body (as `if a && b { .. } else { .. }` does). No
//! form adds a local. `||` next to a `let` clause and a `try_lock` guard in a chain are
//! refused.
//!
//! A `SetToNext::..step(..)` chain writes only its cursor (and the runner's scratch
//! destination pointer, which is no cell of the runner), so a tree that steps one needs only
//! `me: &Actor`. All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, tree_lines, try_compile};

/// An object with a `Mutex<()>` field `occupied`, states `n` and `m`, a tree `ok` (4302,
/// `-> bool`), an `#[ret(temp = 0)] -> Option<i16>` tree `find` (4301), the `members`, and a
/// tree `t` (4300) running `body`.
fn obj(members: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    occupied: Mutex<()>,
    n: i16,
    m: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0712;
}}

impl Ledger {{
    #[bhav(id = 4301)]
    #[ret(temp = 0)]
    fn find(&mut self, sim: &mut Sim) -> Option<i16> {{
        if self.m > 1 {{
            return Some(self.m);
        }}
        None
    }}

    #[bhav(id = 4302)]
    fn ok(&mut self, sim: &mut Sim) -> bool {{
        self.n > 3
    }}

{members}

    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim) {{
        {body}
    }}
}}
"#
    )
}

fn body(b: &str) -> String {
    obj("", b)
}

fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    assert!(
        iff("a.antics", a) == iff("b.antics", b),
        "{case}: the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        air(a),
        air(b)
    );
}

/// The lines of tree `name`, its header dropped.
#[track_caller]
fn lines(src: &str, name: &str) -> Vec<String> {
    tree_lines(&air(src), name)[1..].to_vec()
}

// ---- without `else`: nested `if`s ----------------------------------------------------------

#[test]
fn a_test_then_a_let_is_the_nested_if_let() {
    same(
        "cond && let",
        &body("if self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; }"),
        &body("if self.ok(sim) { if let Some(v) = self.find(sim) { self.m = v; } }"),
    );
}

#[test]
fn a_let_then_a_test_reading_its_binding_is_the_nested_if() {
    same(
        "let && cond(v)",
        &body("if let Some(v) = self.find(sim) && v > 2 { self.m = v; }"),
        &body("if let Some(v) = self.find(sim) { if v > 2 { self.m = v; } }"),
    );
}

#[test]
fn a_boolean_link_splits_at_its_own_ands() {
    // Each `&&` operand is one `if`: no `__cond` local, even for tests that call trees.
    let chain =
        body("if self.ok(sim) && self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; }");
    same(
        "a && b && let",
        &chain,
        &body(
            "if self.ok(sim) { if self.ok(sim) { if let Some(v) = self.find(sim) { self.m = v; } } }",
        ),
    );
    assert!(
        lines(&chain, "t").iter().all(|l| !l.starts_with("let ")),
        "{}",
        lines(&chain, "t").join("\n")
    );
}

#[test]
fn two_lets_and_tests_between_them_nest_in_order() {
    same(
        "multi-link",
        &body(
            "if self.n > 0 && let Some(a) = self.find(sim) && a > 1 && let Some(b) = self.find(sim) && b < a { self.m = a + b; }",
        ),
        &body(
            "if self.n > 0 { if let Some(a) = self.find(sim) { if a > 1 { if let Some(b) = self.find(sim) { if b < a { self.m = a + b; } } } } }",
        ),
    );
}

#[test]
fn a_parenthesized_or_is_one_link() {
    same(
        "(a || b) && let",
        &body("if (self.n > 1 || self.m > 1) && let Some(v) = self.find(sim) { self.m = v; }"),
        &body("if self.n > 1 || self.m > 1 { if let Some(v) = self.find(sim) { self.m = v; } }"),
    );
}

// ---- with `else`: one shared `else` body ---------------------------------------------------

#[test]
fn an_else_is_shared_by_every_link_with_no_local() {
    let chain = body(
        "if self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; } else { self.m = 0; }",
    );
    same(
        "cond && let, else",
        &chain,
        &body(
            "'done: { if self.ok(sim) { if let Some(v) = self.find(sim) { self.m = v; break 'done; } } self.m = 0; }",
        ),
    );
    let got = lines(&chain, "t");
    assert_eq!(
        got.iter().filter(|l| *l == "stack.attr[2] := 0;").count(),
        1,
        "the else body is written once:\n{}",
        got.join("\n")
    );
    assert!(
        got.iter().all(|l| !l.starts_with("let ")),
        "{}",
        got.join("\n")
    );
}

#[test]
fn the_shared_else_has_the_shape_of_a_short_circuit_and() {
    // `if a && b { .. } else { .. }` lowers to the labelled-block shape a chain with an `else`
    // is spelled with: both reach the `else` body from each failing test.
    same(
        "&& vs labelled block",
        &body("if self.ok(sim) && self.ok(sim) { self.m = 1; } else { self.m = 0; }"),
        &body(
            "'done: { if self.ok(sim) { if self.ok(sim) { self.m = 1; break 'done; } } self.m = 0; }",
        ),
    );
}

#[test]
fn the_birthday_cake_shape_compiles_with_its_else() {
    // `if can_bring_sims(..) && let Some(val) = need_neighbors(..) { .. } else { slot_0 = 0; }`.
    let members = "    #[bhav(id = 4303)]
    fn can_bring(&mut self, sim: &mut Sim) -> bool {
        self.n > 0
    }

    #[bhav(id = 4304)]
    #[ret(temp = 0)]
    fn need(&mut self, sim: &mut Sim) -> Option<i16> {
        if self.n >= 4 { return None; }
        let mut slot_1: i16 = 4;
        slot_1 -= self.n;
        Some(slot_1)
    }
";
    let chain = obj(
        members,
        "let mut slot_0 = 1;
        if self.can_bring(sim) && let Some(val) = self.need(sim) {
            self.m = val;
            slot_0 = 2;
        } else {
            slot_0 = 0;
        }
        self.n = slot_0;",
    );
    same(
        "birthday cake",
        &chain,
        &obj(
            members,
            "let mut slot_0 = 1;
        'chain: {
            if self.can_bring(sim) {
                if let Some(val) = self.need(sim) {
                    self.m = val;
                    slot_0 = 2;
                    break 'chain;
                }
            }
            slot_0 = 0;
        }
        self.n = slot_0;",
        ),
    );
}

#[test]
fn a_chain_with_tests_and_two_lets_shares_its_else() {
    same(
        "multi-link, else",
        &body(
            "if self.n > 0 && let Some(a) = self.find(sim) && a > 1 && let Some(b) = self.find(sim) && b < a { self.m = a + b; } else { self.m = 0; }",
        ),
        &body(
            "'done: { if self.n > 0 { if let Some(a) = self.find(sim) { if a > 1 { if let Some(b) = self.find(sim) { if b < a { self.m = a + b; break 'done; } } } } } self.m = 0; }",
        ),
    );
}

#[test]
fn a_then_body_that_returns_needs_no_break() {
    same(
        "diverging then",
        &body(
            "if self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; return; } else { self.m = 0; }",
        ),
        &body(
            "if self.ok(sim) { if let Some(v) = self.find(sim) { self.m = v; return; } } self.m = 0;",
        ),
    );
}

#[test]
fn the_chain_label_is_used_or_gone() {
    // A `then` arm that leaves on its own: the chain's `break` ends the `else` arm instead.
    let chain = body(
        "if self.ok(sim) && let Some(v) = self.find(sim) { if v > 2 { return; } else { self.m = v; return; } } else { self.m = 0; } self.n = 1;",
    );
    same(
        "then leaves, break in else",
        &chain,
        &body(
            "if self.ok(sim) { if let Some(v) = self.find(sim) { if v > 2 { return; } else { self.m = v; return; } } } self.m = 0; self.n = 1;",
        ),
    );
    // Both arms leave: no block, no label, no dead `break`.
    for (case, a, b) in [
        (
            "both return",
            "if self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; return; } else { return; }",
            "if self.ok(sim) { if let Some(v) = self.find(sim) { self.m = v; return; } } return;",
        ),
        (
            "break / continue",
            "while self.n < 5 { self.n += 1; if self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; break; } else { continue; } }",
            "while self.n < 5 { self.n += 1; if self.ok(sim) { if let Some(v) = self.find(sim) { self.m = v; break; } } continue; }",
        ),
        (
            "after else if",
            "if self.n > 5 { self.m = 5; } else if let Some(v) = self.find(sim) && v > 1 { return; } else { return; }",
            "if self.n > 5 { self.m = 5; } else { if let Some(v) = self.find(sim) { if v > 1 { return; } } return; }",
        ),
    ] {
        let chain = body(a);
        same(case, &chain, &body(b));
        let got = lines(&chain, "t");
        assert!(
            got.iter().all(|l| !l.contains("'__l_")),
            "{case}: no labelled block\n{}",
            got.join("\n")
        );
    }
}

#[test]
fn value_tails_that_leave_or_branch_need_no_dead_break() {
    for (case, chain, nested) in [
        (
            "then returns, else tail",
            "if self.ok(sim) && let Some(v) = self.find(sim) { return v > 2; } else { false }",
            "if self.ok(sim) { if let Some(v) = self.find(sim) { return v > 2; } } false",
        ),
        (
            "then branches",
            "if self.ok(sim) && let Some(v) = self.find(sim) { if v > 2 { true } else { false } } else { false }",
            "if self.ok(sim) { if let Some(v) = self.find(sim) { if v > 2 { return true; } else { return false; } } } false",
        ),
    ] {
        let member = |b: &str| {
            format!(
                "    #[bhav(id = 4305)]\n    fn v(&mut self, sim: &mut Sim) -> bool {{\n        {b}\n    }}\n"
            )
        };
        same(case, &obj(&member(chain), ""), &obj(&member(nested), ""));
    }
}

#[test]
fn a_continue_in_a_chain_still_counts_a_take() {
    // Review finding: the `.take(n)` counter is stepped by the jumps that `continue` the loop,
    // and a chain's block is no loop between them.
    let walk = |b: &str| {
        obj(
            &format!(
                "    #[bhav(id = 4306)]\n    fn walk(&mut self, sim: &mut Sim, lot: &Lot) {{\n        {b}\n    }}\n"
            ),
            "",
        )
    };
    same(
        "take + continue",
        &walk(
            "for o in lot.objects().take(1) { if self.n < 3 && let Some(v) = self.find(sim) { self.n += 1; continue; } else { self.n += 10; } }",
        ),
        &walk(
            "for o in lot.objects().take(1) { if self.n < 3 { if let Some(v) = self.find(sim) { self.n += 1; continue; } } self.n += 10; }",
        ),
    );
    same(
        "take + break in the else arm",
        &walk(
            "for o in lot.objects().take(2) { if self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; } else { self.n += 1; break; } }",
        ),
        &walk(
            "'outer: for o in lot.objects().take(2) { 'done: { if self.ok(sim) { if let Some(v) = self.find(sim) { self.m = v; break 'done; } } self.n += 1; break 'outer; } }",
        ),
    );
}

#[test]
fn a_variable_named_let_after_and_is_part_of_the_test() {
    // Review finding: only `&& let Some(` starts a link.
    same(
        "`let` as a name",
        &body("let let = self.n; if self.m > 0 && let as i16 > 0 { self.n = 7; }"),
        &body("let let = self.n; if self.m > 0 && (let as i16) > 0 { self.n = 7; }"),
    );
    same(
        "`let` as a name before `||`",
        &body("let let = self.n; if self.m > 0 || let > 1 { self.n = 7; }"),
        &body("let let = self.n; if self.m > 0 || (let > 1) { self.n = 7; }"),
    );
    same(
        "`let` as a name after a `let` link",
        &body("let let = self.n; if let Some(v) = self.find(sim) && let > v { self.n = 7; }"),
        &body("let let = self.n; if let Some(v) = self.find(sim) { if let > v { self.n = 7; } }"),
    );
}

#[test]
fn a_then_arm_that_leaves_through_a_nested_if_ends_a_let_else() {
    // Review finding: no dead `break` follows a `then` arm that leaves on every path.
    same(
        "let-else, nested leave",
        &body(
            "let Some(w) = self.find(sim) else { if let Some(v) = self.find(sim) && v > 0 { if self.n == 1 { return; } else { self.m = v; return; } } else { return; } }; self.n = w;",
        ),
        &body(
            "let Some(w) = self.find(sim) else { if let Some(v) = self.find(sim) { if v > 0 { if self.n == 1 { return; } else { self.m = v; return; } } } return; }; self.n = w;",
        ),
    );
}

#[test]
fn a_chain_whose_arms_both_diverge_ends_a_let_else() {
    same(
        "let-else chain",
        &body(
            "let Some(w) = self.find(sim) else { if self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; return; } else { return; } }; self.n = w;",
        ),
        &body(
            "let Some(w) = self.find(sim) else { if self.ok(sim) { if let Some(v) = self.find(sim) { self.m = v; return; } } return; }; self.n = w;",
        ),
    );
    // A `then` body that falls out of the chain does not diverge.
    let err = try_compile(&body(
        "let Some(w) = self.find(sim) else { if self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; } else { return; } }; self.n = w;",
    ))
    .expect_err("a then body that falls through is no diverging else");
    assert!(err.to_string().contains("diverge"), "{err}");
}

#[test]
fn else_if_chains_compose_with_let_chains() {
    // A chain after `else if`.
    same(
        "else if chain",
        &body(
            "if self.n > 5 { self.m = 5; } else if self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; } else { self.m = 0; }",
        ),
        &body(
            "if self.n > 5 { self.m = 5; } else { 'done: { if self.ok(sim) { if let Some(v) = self.find(sim) { self.m = v; break 'done; } } self.m = 0; } }",
        ),
    );
    // A chain followed by `else if`.
    same(
        "chain else if",
        &body(
            "if let Some(v) = self.find(sim) && v > 3 { self.m = v; } else if self.n > 1 { self.m = 1; } else { self.m = 0; }",
        ),
        &body(
            "'done: { if let Some(v) = self.find(sim) { if v > 3 { self.m = v; break 'done; } } if self.n > 1 { self.m = 1; } else { self.m = 0; } }",
        ),
    );
}

#[test]
fn jumps_in_either_arm_still_reach_the_enclosing_loop() {
    // The chain's block is no source label: an unlabelled `break` / `continue` in either arm
    // leaves or restarts the loop, as from the nested `if`s the chain means (a written
    // labelled block would need the loop's label).
    same(
        "loop jumps",
        &body(
            "while self.n < 5 { if self.ok(sim) && let Some(v) = self.find(sim) { self.m = v; break; } else { self.n += 1; continue; } }",
        ),
        &body(
            "'outer: while self.n < 5 { 'done: { if self.ok(sim) { if let Some(v) = self.find(sim) { self.m = v; break 'outer; } } self.n += 1; continue 'outer; } }",
        ),
    );
}

#[test]
fn a_value_tail_in_either_arm_is_the_function_value() {
    let members = "    #[bhav(id = 4305)]
    fn v(&mut self, sim: &mut Sim) -> bool {
        if self.ok(sim) && let Some(v) = self.find(sim) { v > 2 } else { false }
    }
";
    let nested = "    #[bhav(id = 4305)]
    fn v(&mut self, sim: &mut Sim) -> bool {
        if self.ok(sim) {
            if let Some(v) = self.find(sim) {
                return v > 2;
            }
        }
        false
    }
";
    same("value tails", &obj(members, ""), &obj(nested, ""));
}

// ---- scope ---------------------------------------------------------------------------------

#[test]
fn a_let_binding_is_not_in_scope_in_the_else_body() {
    let err = try_compile(&body(
        "if let Some(v) = self.find(sim) && v > 1 { self.m = v; } else { self.m = v; }",
    ))
    .expect_err("v is not bound in else");
    assert!(err.contains('v'), "{err}");
    // An outer `v` is the one the `else` body reads.
    same(
        "outer v in else",
        &body(
            "let v = 7; if let Some(v) = self.find(sim) && v > 1 { self.m = v; } else { self.m = v; }",
        ),
        &body(
            "let v = 7; 'done: { if let Some(v) = self.find(sim) { if v > 1 { self.m = v; break 'done; } } self.m = v; }",
        ),
    );
}

#[test]
fn a_later_link_reads_an_earlier_binding() {
    same(
        "binding in later scrutinee",
        &body(
            "if let Some(a) = self.find(sim) && a > 0 && let Some(b) = self.find(sim) && a != b { self.m = b; }",
        ),
        &body(
            "if let Some(a) = self.find(sim) { if a > 0 { if let Some(b) = self.find(sim) { if a != b { self.m = b; } } } }",
        ),
    );
}

// ---- refused -------------------------------------------------------------------------------

#[test]
fn or_next_to_a_let_clause_is_refused() {
    for b in [
        "if let Some(v) = self.find(sim) || self.n > 1 { self.m = 1; }",
        "if self.n > 1 || let Some(v) = self.find(sim) { self.m = 1; }",
        "if self.n > 1 || self.m > 2 && let Some(v) = self.find(sim) { self.m = v; }",
        "if let Some(v) = self.find(sim) && self.n > 1 || self.m > 2 { self.m = v; }",
        "if self.ok(sim) && let Some(v) = self.find(sim) && v > 1 || v < 0 { self.m = v; }",
    ] {
        expect_err(&body(b), "'||' cannot join the links of a 'let' chain");
    }
}

#[test]
fn a_try_lock_guard_in_a_chain_is_refused() {
    for b in [
        "if self.ok(sim) && let Some(g) = self.occupied.try_lock() { self.m = 1; }",
        "if let Some(g) = self.occupied.try_lock() && self.n > 1 { self.m = 1; }",
    ] {
        expect_err(
            &body(b),
            "a 'try_lock' guard cannot be a link of a 'let' chain",
        );
    }
    // A standalone `if let` guard still compiles.
    try_compile(&body(
        "if let Some(g) = self.occupied.try_lock() { self.m = 1; } else { self.m = 0; }",
    ))
    .unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_let_clause_inside_parentheses_or_a_call_is_refused() {
    for b in [
        "if (self.ok(sim) && let Some(v) = self.find(sim)) { self.m = v; }",
        "if self.ok(sim) && (let Some(v) = self.find(sim)) { self.m = v; }",
        "if !(let Some(v) = self.find(sim)) { self.m = 1; }",
    ] {
        assert!(try_compile(&body(b)).is_err(), "must be refused: {b}");
    }
}

// ---- capabilities: a `SetToNext` step leaves its runner as it was --------------------------

/// An object whose tree `need` (4310) has the signature `sig` and runs `body`.
fn cap(sig: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    n: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0713;
}}

impl Ledger {{
    #[bhav(id = 4310)]
    #[ret(temp = 0)]
    fn need({sig}) -> Option<i16> {{
        {body}
    }}
}}
"#
    )
}

/// The `need neighbors` shape: a local cursor stepped by `SetToNext`, counted and returned.
const COUNT_PEOPLE: &str = "let mut obj: Object = 0;
        let mut slot_0 = 0;
        while SetToNext::person().step(&mut obj) {
            if obj.attr[2] == 1 {
                slot_0 += 1;
            }
        }
        if slot_0 >= 4 {
            return None;
        }
        let mut slot_1: i16 = 4;
        slot_1 -= slot_0;
        Some(slot_1)";

#[test]
fn a_set_to_next_step_into_a_local_needs_only_a_shared_runner() {
    // Set To Next writes its cursor and the runner's scratch destination pointer, which is no
    // cell of the runner: `me: &Actor` is enough, and the bytes are those of `&mut Actor`.
    same(
        "SetToNext with &Actor",
        &cap("me: &Actor, lot: &Lot", COUNT_PEOPLE),
        &cap("me: &mut Actor, lot: &Lot", COUNT_PEOPLE),
    );
    // Every mode's step, into a local or the stack object.
    for step in [
        "let mut c: Object = 0; while SetToNext::all().step(&mut c) { if c.attr[0] > 0 { return Some(1); } } None",
        "let mut c: Object = 0; while SetToNext::guid(0x7F40_0713).step(&mut c) {} None",
        "while SetToNext::non_person().step() {} None",
        "if SetToNext::person().step() { return Some(1); } None",
    ] {
        try_compile(&cap("me: &Actor, lot: &Lot", step)).unwrap_or_else(|e| panic!("{step}: {e}"));
    }
}

#[test]
fn a_set_to_next_step_still_reads_the_lot_and_writes_a_named_runner_cell() {
    // It searches the lot: a signature that declares contexts names `lot`.
    expect_err(&cap("me: &Actor, world: &World", COUNT_PEOPLE), "lot");
    // A cursor in one of the runner's cells is a store to it.
    expect_err(
        &cap(
            "me: &Actor, lot: &Lot",
            "while SetToNext::person().step(&mut me.attr[0]) {} None",
        ),
        "declares 'me: &Actor': declare 'me: &mut Actor'",
    );
    // An extern module named `SetToNext` is no builder: its calls run on the runner.
    expect_err(
        &format!(
            "extern mod SetToNext {{ #[id(300)] #[ret(temp = 0)] fn lookup(me: &Actor) -> ObjectId; }}\n\n{}",
            cap(
                "me: &Actor, lot: &Lot",
                "SetToNext::lookup().run_functional(0); None",
            )
        ),
        "declares 'me: &Actor': declare 'me: &mut Actor'",
    );
    // Any other builder chain still runs a primitive on the runner.
    expect_err(
        &cap(
            "me: &Actor, lot: &Lot",
            "CreateObject::new(0x7F40_0713).at(0).spawn_into_stack(); None",
        ),
        "declares 'me: &Actor': declare 'me: &mut Actor'",
    );
}
