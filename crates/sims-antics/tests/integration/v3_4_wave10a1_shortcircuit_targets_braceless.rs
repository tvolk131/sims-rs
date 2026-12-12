//! `.antics` v3.4 Wave 10A-1: where `||` exit guards join for free, `.on(o)` on Run Tree By Name,
//! Find Location and Special Effect, and brace-less `match` arms.
//!
//! - `if a || b { return ..; }` is the guards `if a { return ..; } if b { return ..; }` it
//!   joins. `if a || b { break; }` (or `continue`) is, where each test overwrites the last
//!   result without reading it, faulting or calling; elsewhere it keeps its `__cond` local,
//!   which leaves the last result as one test would (the guards apart do not).
//! - `RunTreeByName`, `FindLocation` and `SpecialEffect` act on the cursor's object, so
//!   `P.on(o)` names it: `stack_obj = o;` and then the statement with `P`.
//! - A `match` arm may be a bare statement or expression (`pat => stmt,`), which builds the
//!   bytes of `pat => { stmt; }`, and the formatter keeps it as written.
//!
//! All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, tree_lines};
use sims_antics::v2::format_v2_source;

/// An object with states `n`, `m`, `k`, a tree `ok` (4402, `-> bool`, which bumps `k`), and a
/// tree `t` (4400, `-> bool`, with a Sim and a value `x`) running `body`.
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
    const GUID: u32 = 0x7F40_0A01;
}}

impl Ledger {{
    #[bhav(id = 4402)]
    fn ok(&mut self, sim: &mut Sim) -> bool {{
        self.k += 1;
        self.n > 3
    }}

    #[bhav(id = 4400)]
    fn t(&mut self, sim: &mut Sim, x: i16) -> bool {{
        {body}
    }}
}}
"#
    )
}

fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// Asserts two whole sources compile to the same IFF bytes.
#[track_caller]
fn same_src(case: &str, a: &str, b: &str) {
    assert!(
        iff("a.antics", a) == iff("b.antics", b),
        "{case}: the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        tree_lines(&air(a), "t").join("\n"),
        tree_lines(&air(b), "t").join("\n"),
    );
}

/// Asserts two tree bodies compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    same_src(case, &obj(a), &obj(b));
}

/// Whether tree `t` of `src` declares a `__cond` local.
#[track_caller]
fn has_cond(src: &str) -> bool {
    tree_lines(&air(src), "t")
        .iter()
        .any(|l| l.starts_with("let __cond"))
}

/// Whether tree `t` of `src` joins its `||` tests with jumps alone: no `__cond` local and no
/// single-pass `while true` loop (sources here spell none).
#[track_caller]
fn joined_directly(src: &str) -> bool {
    !has_cond(src)
        && !tree_lines(&air(src), "t")
            .iter()
            .any(|l| l == "while true {")
}

// ---- Target 1: `||` exit guards ------------------------------------------------------------

#[test]
fn an_or_guard_that_leaves_a_loop_over_quiet_tests_is_the_guards_it_joins() {
    for (case, joined, apart) in [
        (
            "break",
            "while self.n < 9 { if temp[0] == 1 || temp[1] != 3 { break; } self.n += 1; } true",
            "while self.n < 9 { if temp[0] == 1 { break; } if temp[1] != 3 { break; } self.n += 1; } true",
        ),
        (
            "continue",
            "while self.n < 9 { self.n += 1; if temp[0] == 1 || temp[1] > 3 { continue; } self.k += 1; } true",
            "while self.n < 9 { self.n += 1; if temp[0] == 1 { continue; } if temp[1] > 3 { continue; } self.k += 1; } true",
        ),
    ] {
        same(case, joined, apart);
        assert!(
            joined_directly(&obj(joined)),
            "{case}: not joined directly\n{}",
            tree_lines(&air(&obj(joined)), "t").join("\n")
        );
    }
}

#[test]
fn an_or_guard_that_leaves_a_loop_keeps_its_local_where_the_last_result_shows() {
    for (case, body) in [
        // An object's attribute may not exist on the object the cursor holds: the read faults.
        (
            "a fallible operand",
            "while self.n < 9 { if self.m != 1 || temp[1] != 3 { break; } self.n += 1; } true",
        ),
        // The tree a test calls sees the last result it is entered with.
        (
            "a call",
            "while self.n < 9 { if self.ok(sim) || temp[1] == 2 { break; } self.n += 1; } true",
        ),
        // A negated test leaves the loop with the last result false, which the next statement
        // reads.
        (
            "a negated test",
            "while self.n < 9 { if !(temp[0] == 1) || temp[1] == 2 { break; } self.n += 1; } gosub_found_action(); true",
        ),
    ] {
        let src = obj(body);
        assert!(
            has_cond(&src),
            "{case}: expected a __cond local\n{}",
            tree_lines(&air(&src), "t").join("\n")
        );
    }
}

#[test]
fn an_or_guard_that_returns_is_the_guards_it_joins() {
    // A single-pass `while true` loop holds the tests, with no node of its own.
    same(
        "return",
        "if self.n != 1 || self.m > 2 || x != 4 { return true; } self.k = 1; false",
        "if self.n != 1 { return true; } if self.m > 2 { return true; } if x != 4 { return true; } self.k = 1; false",
    );
}

#[test]
fn a_temp_read_after_a_call_is_refused_joined_or_apart() {
    // `w` lives in temp 0, which a call may write: a read after one is refused whether the
    // guards are joined or apart (a source rule, before any lowering).
    expect_err(
        &obj(
            "#[temp(0)] let w = self.n; if self.ok(sim) { return false; } if w == 1 { return false; } true",
        ),
        "may no longer hold it",
    );
    expect_err(
        &obj("#[temp(0)] let w = self.n; if self.ok(sim) || w == 1 { return false; } true"),
        "read after a call of the same statement",
    );
    // A read before the call builds both ways, to the same bytes.
    same(
        "read before the call",
        "#[temp(0)] let w = self.n; if w == 1 || self.ok(sim) { return false; } true",
        "#[temp(0)] let w = self.n; if w == 1 { return false; } if self.ok(sim) { return false; } true",
    );
}

// ---- Target 2: `.on(o)` --------------------------------------------------------------------

#[test]
fn on_names_the_object_run_tree_by_name_find_location_and_special_effect_act_on() {
    for (case, on, cursor) in [
        (
            "RunTreeByName",
            "RunTreeByName::new(303, 1).mode(NamedTreeMode::PushFrame).on(x).run(); true",
            "unsafe { stack_obj = x; } RunTreeByName::new(303, 1).mode(NamedTreeMode::PushFrame).run(); true",
        ),
        (
            "RunTreeByName, condition",
            "if !RunTreeByName::new(303, 2).mode(NamedTreeMode::PushFrame).on(x).run() { return false; } true",
            "unsafe { stack_obj = x; } if !RunTreeByName::new(303, 2).mode(NamedTreeMode::PushFrame).run() { return false; } true",
        ),
        (
            "FindLocation",
            "FindLocation::new(FindLocationMode::OffLot).on(x).run(); true",
            "unsafe { stack_obj = x; } FindLocation::new(FindLocationMode::OffLot).run(); true",
        ),
        (
            "FindLocation, condition",
            "if FindLocation::new(FindLocationMode::OffLot).flags(FindLocationFlags::AllowOccupied).on(self.n).run() { self.k = 1; } true",
            "unsafe { stack_obj = self.n; } if FindLocation::new(FindLocationMode::OffLot).flags(FindLocationFlags::AllowOccupied).run() { self.k = 1; } true",
        ),
        (
            "SpecialEffect",
            "SpecialEffect::new(1).duration(5).size(2).on(x).run(); true",
            "unsafe { stack_obj = x; } SpecialEffect::new(1).duration(5).size(2).run(); true",
        ),
        (
            "SpecialEffect, a flags conversion",
            "SpecialEffect::new(1).flags(SpecialEffectFlags::from_raw(2)).on(x).run(); true",
            "unsafe { stack_obj = x; } SpecialEffect::new(1).flags(SpecialEffectFlags::from_raw(2)).run(); true",
        ),
    ] {
        same(case, on, cursor);
    }
}

#[test]
fn on_reads_a_temp_binding_before_the_primitive_runs() {
    // `.on(t)` is `stack_obj = t;` before the statement: no call of it runs before the read.
    for (case, on, cursor) in [
        (
            "SpecialEffect",
            "#[temp(0)] let t = x; SpecialEffect::new(1).duration(5).on(t).run(); true",
            "#[temp(0)] let t = x; unsafe { stack_obj = t; } SpecialEffect::new(1).duration(5).run(); true",
        ),
        (
            "RunTreeByName, condition",
            "#[temp(0)] let t = x; if !RunTreeByName::new(303, 2).mode(NamedTreeMode::PushFrame).on(t).run() { return false; } true",
            "#[temp(0)] let t = x; unsafe { stack_obj = t; } if !RunTreeByName::new(303, 2).mode(NamedTreeMode::PushFrame).run() { return false; } true",
        ),
    ] {
        same(case, on, cursor);
    }
}

#[test]
fn on_refuses_an_operand_that_calls() {
    // A call may read the cursor without naming it (`is_using_stack_obj()`), after the move.
    for body in [
        "RunTreeByName::new(303, 1).mode(NamedTreeMode::PushFrame).args([if is_using_stack_obj() { 1 } else { 0 }]).on(x).run(); true",
        "RunTreeByName::new(303, 1).mode(NamedTreeMode::PushFrame).args([0, self.n.max(x)]).on(x).run(); true",
        "PushInteraction::new(0, x, self.ok(sim)).on(x).run(); true",
    ] {
        expect_err(&obj(body), "they cannot call anything");
    }
}

#[test]
fn on_still_refuses_a_primitive_that_does_not_act_on_the_cursor() {
    expect_err(
        &obj("look_towards(1).on(x); true"),
        "'RunTreeByName', 'FindLocation', 'SpecialEffect'",
    );
}

// ---- Target 3: brace-less `match` arms -----------------------------------------------------

#[test]
fn a_bare_arm_is_the_braced_arm() {
    for (case, bare, braced) in [
        (
            "statement match",
            "match self.n {\n            0 => self.n = 1,\n            1 => return true,\n            2 => self.n += 1,\n            3 => self.ok(sim),\n            _ => return false,\n        }\n        true",
            "match self.n {\n            0 => { self.n = 1; }\n            1 => { return true; }\n            2 => { self.n += 1; }\n            3 => { self.ok(sim); }\n            _ => { return false; }\n        }\n        true",
        ),
        (
            "loop exits",
            "while self.n < 9 {\n            match self.n {\n                0 => break,\n                1 => continue,\n                _ => self.n += 2,\n            }\n        }\n        true",
            "while self.n < 9 {\n            match self.n {\n                0 => { break; }\n                1 => { continue; }\n                _ => { self.n += 2; }\n            }\n        }\n        true",
        ),
        (
            "last arm without a comma",
            "match self.n {\n            0 => self.n = 1,\n            _ => self.n = 4\n        }\n        true",
            "match self.n {\n            0 => { self.n = 1; }\n            _ => { self.n = 4; }\n        }\n        true",
        ),
        (
            "value match",
            "let v = match self.n {\n            0 => 1,\n            1 => return false,\n            _ => 3,\n        };\n        self.n = v;\n        true",
            "let v = match self.n {\n            0 => 1,\n            1 => {\n                return false;\n            }\n            _ => 3,\n        };\n        self.n = v;\n        true",
        ),
    ] {
        same(case, bare, braced);
    }
}

#[test]
fn the_formatter_keeps_bare_and_braced_arms_as_written() {
    for body in [
        "match self.n {\n            0 => self.n = 1,\n            1 => return true,\n            _ => self.ok(sim),\n        }\n        true",
        "match self.n {\n            0 => { self.n = 1; }\n            _ => { return false; }\n        }\n        true",
    ] {
        let src = obj(body);
        let formatted = format_v2_source(&src).expect("formats");
        assert_eq!(
            format_v2_source(&formatted).expect("formats again"),
            formatted
        );
        let arms: Vec<&str> = body
            .lines()
            .filter(|l| l.contains("=>"))
            .map(str::trim)
            .collect();
        for arm in arms {
            assert!(
                formatted.lines().any(|l| l.trim() == arm),
                "the formatter rewrote '{arm}':\n{formatted}"
            );
        }
    }
}
