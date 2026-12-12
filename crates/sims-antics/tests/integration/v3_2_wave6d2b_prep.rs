//! `.antics` v3.2 Wave 6D-2B-Prep: the typed Find Best Object fallback on a `Mutex` guard,
//! tails inside `unsafe { .. }`, the formatter's line before a `dead_nodes` footer, person
//! words by name on `me: &Actor`, and `#[temp(k)]` bindings across a bitflags test. All
//! sources are synthetic.

use crate::v2_helpers::{air, expect_err, tree_lines, try_compile};
use sims_antics::v2::fmt::format_v2_source;

/// An object with a `Mutex<()>` field `occupied`, a `Mutex<ObjectId>` field `user`, a
/// `bool` field `busy` and the states `n` and `m`, whose `prep` functional is guarded by
/// `guard` (a guard method's body), and whose tree `t` (4400) runs `body`.
fn obj(guard: &str, ret: &str, ctx: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Board {{
    occupied: Mutex<()>,
    user: Mutex<ObjectId>,
    busy: bool,
    n: i16,
    m: i16,
}}

impl Object for Board {{
    const NAME: &str = "Board";
    const GUID: u32 = 0x7E00_6D40;
}}

impl Board {{
    #[functional(prep, score = 10, guard = Self::can_prep)]
    fn prep(&mut self, sim: &mut Sim) -> i16 {{
        return 1;
    }}

    fn can_prep(&self, sim: &Sim) -> bool {{
        {guard}
    }}

    #[bhav(id = 4401)]
    fn poke(&mut self, sim: &mut Sim) {{
        self.n = 2;
    }}

    #[bhav(id = 4400)]
    fn t(&mut self, sim: &mut Sim{ctx}){ret} {{
        {body}
    }}
}}
"#
    )
}

/// The lines of tree `t` in `src`'s `.air`, its header and closing brace dropped.
#[track_caller]
fn t_lines(src: &str) -> Vec<String> {
    tree_lines(&air(src), "t")[1..].to_vec()
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(a: &str, b: &str) {
    let (ia, ib) = (try_compile(a), try_compile(b));
    assert!(ia.is_ok(), "{ia:?}\n{a}");
    assert_eq!(ia, ib, "\n--- a ---\n{a}\n--- b ---\n{b}");
}

// ---- the typed Find Best Object fallback ---------------------------------------------------

mod find_best_guard {
    use super::*;

    const FIND: &str = "let Some(b) = find_best_object::<Board>(prep) else { return false; }; true";

    /// The fallback's candidate tests in tree `t` with `guard` as the functional's guard, or
    /// `None` when the tree has no fallback scan (the guard counts as complex).
    fn fallback_tests(guard: &str) -> Option<Vec<String>> {
        let lines = t_lines(&obj(guard, " -> bool", ", lot: &Lot", FIND));
        let at = lines.iter().position(|l| l == "if stack.in_use == 0 {")?;
        Some(
            lines[at..]
                .iter()
                .take_while(|l| l.starts_with("if "))
                .cloned()
                .collect(),
        )
    }

    #[test]
    fn a_free_mutex_guard_keeps_the_fallback() {
        assert_eq!(
            fallback_tests("!self.occupied.is_locked()").unwrap(),
            [
                "if stack.in_use == 0 {",
                "if !stack.data[8] flag_test 10 {",
                "if stack.attr[0] == 0 {",
                "if stack.prep_score != 0 {",
                "if __v_b_0 == 0 {",
            ]
        );
    }

    /// A `Mutex<ObjectId>` word holds the holder's ID: held is any value but 0, as
    /// `is_locked()` tests it.
    #[test]
    fn an_object_id_mutex_tests_its_word_against_zero() {
        let tests = fallback_tests("!self.user.is_locked()").unwrap();
        assert_eq!(tests[2], "if stack.attr[1] == 0 {");
        let tests = fallback_tests("self.user.is_locked()").unwrap();
        assert_eq!(tests[2], "if stack.attr[1] != 0 {");
    }

    #[test]
    fn the_bool_guard_is_unchanged() {
        assert_eq!(
            fallback_tests("!self.busy").unwrap()[2],
            "if stack.attr[2] == 0 {"
        );
        assert_eq!(
            fallback_tests("self.busy").unwrap()[2],
            "if stack.attr[2] != 0 {"
        );
    }

    /// Anything but one word's test stays complex, and the fallback stays off, as for a
    /// `bool` field: a compound guard, a comparison, a block guard.
    #[test]
    fn other_guards_keep_the_fallback_off() {
        for guard in [
            "!self.occupied.is_locked() && self.n > 0",
            "!self.busy && !self.occupied.is_locked()",
            "self.n == 0",
            "if self.occupied.is_locked() { return false; } true",
        ] {
            assert_eq!(fallback_tests(guard), None, "{guard}");
        }
    }

    /// A `Mutex` method takes no type argument, so no guard the summary leaves complex
    /// builds as `is_locked()` does.
    #[test]
    fn mutex_methods_refuse_type_arguments() {
        let msg = "takes no type argument";
        expect_err(
            &obj("!self.occupied.is_locked::<i16>()", "", "", "self.n = 1;"),
            msg,
        );
        expect_err(
            &obj(
                "!self.busy",
                "",
                "",
                "if self.user.is_locked::<i16>() { self.n = 1; }",
            ),
            msg,
        );
        // As `try_lock` already did.
        expect_err(
            &obj(
                "!self.busy",
                "",
                "",
                "let Some(_g) = self.occupied.try_lock::<i16>() else { return; }; self.n = 1;",
            ),
            "'try_lock' takes no argument",
        );
    }
}

// ---- tails inside `unsafe { .. }` ----------------------------------------------------------

mod unsafe_tails {
    use super::*;

    fn bool_tree(body: &str) -> String {
        obj("!self.busy", " -> bool", "", body)
    }

    #[test]
    fn a_tail_ends_an_unsafe_block_as_its_return() {
        same(
            &bool_tree("unsafe { temp[0] = 1; self.n = temp[0]; true }"),
            &bool_tree("unsafe { temp[0] = 1; self.n = temp[0]; return true; }"),
        );
        same(
            &bool_tree("self.m = 1; unsafe { self.n = temp[0]; temp[1] == 2 }"),
            &bool_tree("self.m = 1; unsafe { self.n = temp[0]; return temp[1] == 2; }"),
        );
    }

    #[test]
    fn nested_and_branching_tails() {
        same(
            &bool_tree("unsafe { self.n = 1; unsafe { self.m = temp[0]; false } }"),
            &bool_tree("unsafe { self.n = 1; unsafe { self.m = temp[0]; return false; } }"),
        );
        same(
            &bool_tree("unsafe { self.n = 1; if temp[0] == 1 { true } else { false } }"),
            &bool_tree(
                "unsafe { self.n = 1; if temp[0] == 1 { return true; } else { return false; } }",
            ),
        );
        same(
            &bool_tree("unsafe { self.n = 1; match temp[0] { 1 => true, _ => false } }"),
            &bool_tree(
                "unsafe { self.n = 1; match temp[0] { 1 => { return true; } _ => { return false; } } }",
            ),
        );
    }

    /// The value is read before the block's guards drop, as `return value;` reads it.
    #[test]
    fn the_tail_is_read_before_the_guards_drop() {
        same(
            &bool_tree(
                "unsafe { let Some(_g) = self.occupied.try_lock() else { return false; }; \
                 self.n = temp[0]; self.occupied.is_locked() }",
            ),
            &bool_tree(
                "unsafe { let Some(_g) = self.occupied.try_lock() else { return false; }; \
                 self.n = temp[0]; return self.occupied.is_locked(); }",
            ),
        );
    }

    #[test]
    fn a_tail_only_ends_the_body() {
        // Not the body's last statement.
        expect_err(
            &bool_tree("unsafe { self.n = temp[0]; true } self.m = 1; true"),
            "expected ';'",
        );
        // A tree that returns no value has no tail.
        expect_err(
            &obj("!self.busy", "", "", "unsafe { self.n = 1; temp[0] }"),
            "expected ';'",
        );
        // A labelled block is no `unsafe` block.
        expect_err(&bool_tree("'a: { self.n = 1; true }"), "expected ';'");
    }

    /// An item after the block that builds no node (an empty `unsafe { }`, a block `const`)
    /// still follows it: the tail is not the body's last, in the compiler and the formatter.
    #[test]
    fn an_item_that_builds_nothing_still_follows_the_tail() {
        for body in [
            "unsafe { let x = 1; self.n = x; true } unsafe {}",
            "unsafe { self.n = 1; true } unsafe {}",
            "unsafe { let x = 1; self.n = x; true } const UNUSED = 0;",
            "unsafe { self.n = 1; true } const UNUSED = 0;",
            "if self.n > 0 { true } else { false } const UNUSED = 0;",
            "unsafe { unsafe { let x = 1; self.n = x; true } unsafe {} }",
        ] {
            let src = bool_tree(body);
            expect_err(&src, "expected ';'");
            assert!(format_v2_source(&src).is_err(), "{body}");
        }
        // A `match`'s bare arms stay statements, so the body does not return.
        expect_err(
            &bool_tree("match self.n { 0 => true, _ => false } const UNUSED = 0;"),
            "must return on all control-flow paths",
        );
        // A block `const` before the tail is no item after it.
        same(
            &bool_tree("const K = 1; unsafe { self.n = K; true }"),
            &bool_tree("const K = 1; unsafe { self.n = K; return true; }"),
        );
    }

    #[test]
    fn the_formatter_keeps_the_tail_on_its_own_line() {
        let src = bool_tree("unsafe { self.n = temp[0]; true }");
        let out = format_v2_source(&src).expect("formats");
        assert!(
            out.contains(
                "        unsafe {\n            self.n = temp[0];\n            true\n        }\n"
            ),
            "{out}"
        );
        assert_eq!(format_v2_source(&out).expect("formats"), out, "idempotent");
        same(&src, &out);
    }
}

// ---- the `dead_nodes` footer after a tail --------------------------------------------------

mod dead_nodes_footer {
    use super::*;

    const ONE: &str = "dead_nodes { 1: op 2(0, 0, 0, 0, 0, 0, 0, 0) -> true: true, false: true; }";

    #[test]
    fn a_tail_before_the_footer_keeps_its_line() {
        let src = obj(
            "!self.busy",
            " -> bool",
            "",
            &format!("self.n = 1; true {ONE}"),
        );
        let out = format_v2_source(&src).expect("formats");
        assert!(
            out.contains("        self.n = 1;\n        true\n        dead_nodes {\n"),
            "{out}"
        );
        assert_eq!(format_v2_source(&out).expect("formats"), out, "idempotent");
        same(&src, &out);
        same(
            &out,
            &obj(
                "!self.busy",
                " -> bool",
                "",
                &format!("self.n = 1; return true; {ONE}"),
            ),
        );
    }

    #[test]
    fn an_unsafe_tail_before_the_footer() {
        for body in [
            format!("self.n = 1; unsafe {{ temp[0] == 1 }} {ONE}"),
            format!("unsafe {{ self.n = temp[0]; true }} {ONE}"),
        ] {
            let src = obj("!self.busy", " -> bool", "", &body);
            let out = format_v2_source(&src).expect("formats");
            assert!(out.contains("}\n        dead_nodes {\n"), "{out}");
            assert_eq!(format_v2_source(&out).expect("formats"), out, "idempotent");
            same(&src, &out);
        }
    }

    /// A variable named `dead_nodes` in an operand opens no footer, in a tree's body or in
    /// a nested block.
    #[test]
    fn a_variable_named_dead_nodes_is_no_footer() {
        for (body, line) in [
            (
                "let dead_nodes = self.n > 0; if dead_nodes { self.n = 1; }",
                "        if dead_nodes {\n            self.n = 1;\n        }\n",
            ),
            (
                "let dead_nodes = self.n > 0; if self.m > 0 { if !dead_nodes { self.n = 1; } }",
                "            if !dead_nodes {\n                self.n = 1;\n            }\n",
            ),
        ] {
            let src = obj("!self.busy", "", "", body);
            let out = format_v2_source(&src).expect("formats");
            assert!(out.contains(line), "{out}");
            assert_eq!(format_v2_source(&out).expect("formats"), out, "idempotent");
            same(&src, &out);
        }
    }

    /// A footer after a `raw { .. }` block is a footer: its entries keep a line each.
    #[test]
    fn a_footer_after_a_raw_block() {
        let src = obj(
            "!self.busy",
            "",
            "",
            &format!("self.n = 1; raw {{ return true; }} {ONE}"),
        );
        let out = format_v2_source(&src).expect("formats");
        assert!(
            out.contains(
                "        raw { return true; }\n        dead_nodes {\n            1: op 2("
            ),
            "{out}"
        );
        assert_eq!(format_v2_source(&out).expect("formats"), out, "idempotent");
    }

    /// A footer after a statement keeps the layout it had.
    #[test]
    fn a_footer_after_a_statement_is_unchanged() {
        let src = obj("!self.busy", "", "", &format!("self.n = 1; {ONE}"));
        let out = format_v2_source(&src).expect("formats");
        assert!(
            out.contains("        self.n = 1;\n        dead_nodes {\n            1: op 2("),
            "{out}"
        );
    }
}

// ---- person words by name on `me: &Actor` --------------------------------------------------

mod actor_person_words {
    use super::*;

    fn actor_tree(sig: &str, body: &str) -> String {
        format!(
            r#"#[derive(Default)]
struct Board {{
    n: i16,
}}

impl Object for Board {{
    const NAME: &str = "Board";
    const GUID: u32 = 0x7E00_6D41;
}}

impl Board {{
    #[bhav(id = 4400)]
    fn t({sig}) {{
        {body}
    }}
}}
"#
        )
    }

    /// On `me: &Actor` / `&mut Actor` (whoever runs the tree) and on a Sim's `me`, a person
    /// word's name is its number: `my.person[N]`, read and written.
    #[test]
    fn names_build_the_numbered_words() {
        for (sig, named, numbered) in [
            (
                "me: &mut Actor",
                "if me.interest_sixties >= 700 && me.zodiac == 3 { me.person[1] = 1; }",
                "if me.person[49] >= 700 && me.person[70] == 3 { me.person[1] = 1; }",
            ),
            (
                "me: &mut Actor",
                "me.interest_travel = 3; me.next_footprint_extension += me.interest_romance;",
                "me.person[46] = 3; me.person[72] += me.person[55];",
            ),
            (
                "&mut self, sim: &mut Sim",
                "if me.interest_politics > 1 { self.n = me.interest_weather; }",
                "if me.person[48] > 1 { self.n = me.person[50]; }",
            ),
        ] {
            same(&actor_tree(sig, named), &actor_tree(sig, numbered));
        }
    }

    /// In an object's own tree `me` is whichever object runs the frame, as `me.person[N]`
    /// already says: since v3.4 Wave 11A-2 the names build the same `my.person[N]` words
    /// there, and the capability check refuses either spelling a lifecycle hook reaches.
    #[test]
    fn an_object_tree_s_me_names_its_runner_s_person_words() {
        same(
            &actor_tree("&self", "if me.interest_travel == 3 { return; }"),
            &actor_tree("&self", "if me.person[46] == 3 { return; }"),
        );
    }
}

// ---- `#[temp(k)]` bindings across a bitflags test ------------------------------------------

mod temp_binding_flags {
    use super::*;

    fn tree(body: &str) -> String {
        obj("!self.busy", "", ", world: &World", body)
    }

    /// `flags.contains(F)` writes no temp, as `flags.has_bit(N)` does not: a binding is
    /// read after it, and builds the bytes of the `has_bit` spelling.
    #[test]
    fn a_binding_is_read_across_contains() {
        for (named, numbered) in [
            (
                "#[temp(0)] let value = 3; if world.expansions.contains(Expansions::Parties) { self.n = value; } self.m = value;",
                "#[temp(0)] let value = 3; if world.expansions.has_bit(2) { self.n = value; } self.m = value;",
            ),
            (
                "#[temp(1)] let mut v = 4; if !world.expansions.contains(Expansions::Pets) && v > 1 { v += 1; } self.m = v;",
                "#[temp(1)] let mut v = 4; if !world.expansions.has_bit(6) && v > 1 { v += 1; } self.m = v;",
            ),
            (
                "#[temp(0)] let value = 3; if world.expansions.intersects(Expansions::Dating) { self.n = value; } self.m = value;",
                "#[temp(0)] let value = 3; if world.expansions.has_bit(3) { self.n = value; } self.m = value;",
            ),
        ] {
            same(&tree(named), &tree(numbered));
        }
    }

    /// Multi-bit and empty tests build on locals of their own, never a temp: the binding's
    /// register is stored once.
    #[test]
    fn multi_bit_tests_write_no_temp() {
        for body in [
            "#[temp(0)] let value = 3; if world.expansions.contains(Expansions::Pets | Expansions::Magic) { self.n = value; } self.m = value;",
            "#[temp(0)] let value = 3; if world.expansions.contains_all([Expansions::Pets, Expansions::Magic]) { self.n = value; } self.m = value;",
            "#[temp(0)] let value = 3; if world.expansions.is_empty() { self.n = value; } self.m = value;",
        ] {
            let lines = t_lines(&tree(body));
            let stores = lines.iter().filter(|l| l.starts_with("temp[")).count();
            assert_eq!(stores, 1, "{body}\n{lines:#?}");
        }
    }

    /// `intersects` and `is_empty` are no reserved names: in a file with a tree, helper or
    /// import so named, `x.is_empty()` may call it, which may write any temp.
    #[test]
    fn a_callable_named_like_a_test_is_a_call() {
        for (decl, call) in [
            (
                "#[bhav(id = 4402)] fn is_empty(&mut self) { unsafe { temp[0] = 9; } }",
                "self.is_empty();",
            ),
            (
                "#[bhav(id = 4402)] fn intersects(&mut self, k: i16) { unsafe { temp[0] = k; } }",
                "self.intersects(2);",
            ),
            (
                "fn is_empty(&mut self) { unsafe { temp[0] = 9; } }",
                "self.is_empty();",
            ),
            (
                "#[bhav(id = 4402)] fn is_empty(&mut self) -> bool { unsafe { temp[0] = 9; } true }",
                "if world.expansions.is_empty() { self.n = 1; }",
            ),
        ] {
            let src = tree(&format!("#[temp(0)] let x = 3; {call} self.m = x;")).replace(
                "    #[bhav(id = 4401)]",
                &format!("    {decl}\n\n    #[bhav(id = 4401)]"),
            );
            expect_err(&src, "x");
        }
    }

    /// A tree call between the store and the read still ends the binding.
    #[test]
    fn a_call_still_ends_it() {
        expect_err(
            &tree(
                "#[temp(0)] let value = 3; if world.expansions.contains(Expansions::Parties) { self.poke(sim); } self.m = value;",
            ),
            "value",
        );
    }
}
