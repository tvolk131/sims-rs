//! `.antics` v2.1 Rust-idiom polish: `panic!()` (the SimAntics error exit, its one spelling
//! since v2.2 step 2) and `let _ = expr;` (evaluate and discard). All sources are synthetic.

use crate::v2_helpers::{air_named, expect_err_named};
use sims_antics::v2::{format_v2_source, is_v2_formatted};
use sims_antics::{PackResolverConfig, compile_v2_source};

fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_v2_source(name, src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{name} must compile: {e}\n{src}"))
        .iff_bytes
}

/// The `.air` of the object's tree `t` (from its header to the end).
fn tree_t(air: &str) -> &str {
    let at = air.find("\"t\" {").expect("tree t in .air");
    &air[at..]
}

/// A synthetic object: `items` as object members, then one Sim tree `t` running `body`.
fn sim_obj(uses: &str, items: &str, body: &str) -> String {
    sim_obj_in(uses, items, "", body)
}

/// [`sim_obj`] whose tree `t` also declares the contexts `ctx` (`", lot: &mut Lot"`).
fn sim_obj_in(uses: &str, items: &str, ctx: &str, body: &str) -> String {
    format!(
        r#"{uses}
#[derive(Default)]
struct Polish {{
    n: i16,
}}

impl Object for Polish {{
    const NAME: &str = "Polish";
    const GUID: u32 = 0x7F40_0280;
}}

impl Polish {{
    {items}
    #[bhav] fn t(&mut self, sim: &mut Sim{ctx}) {{ {body} }}
}}
"#
    )
}

/// Asserts that two bodies of `t` compile to the same `.iff` bytes.
fn same_iff(case: &str, uses: &str, items: &str, a: &str, b: &str) {
    same_iff_in(case, uses, items, "", a, b);
}

/// [`same_iff`] whose tree `t` also declares the contexts `ctx` ([`sim_obj_in`]).
fn same_iff_in(case: &str, uses: &str, items: &str, ctx: &str, a: &str, b: &str) {
    let (sa, sb) = (
        sim_obj_in(uses, items, ctx, a),
        sim_obj_in(uses, items, ctx, b),
    );
    let (ia, ib) = (iff("a.antics", &sa), iff("b.antics", &sb));
    assert!(
        ia == ib,
        "{case}: .iff bytes differ\n--- a\n{}\n--- b\n{}",
        tree_t(&air_named("a.antics", &sa)),
        tree_t(&air_named("b.antics", &sb)),
    );
}

mod panic_macro {
    use super::*;

    /// `body` builds, and tree `t` takes the error exit (`.air` `return error;`).
    fn exits(case: &str, body: &str) {
        let src = sim_obj("", "", body);
        iff("exit.antics", &src);
        let air = air_named("exit.antics", &src);
        assert!(tree_t(&air).contains("return error;"), "{case}\n{air}");
    }

    #[test]
    fn statement_and_tail_forms_are_the_error_exit() {
        exits("statement", "if self.n == 1 { panic!(); } self.n = 2;");
        same_iff(
            "block tail without ';'",
            "",
            "",
            "if self.n == 1 { panic!() } self.n = 2;",
            "if self.n == 1 { panic!(); } self.n = 2;",
        );
        exits("last statement of the tree", "self.n = 2; panic!();");
        exits(
            "after cleanups",
            "let _c = on_drop(|| { self.n = 0; }); if self.n == 1 { panic!(); } self.n = 2;",
        );
    }

    #[test]
    fn match_arms_are_the_error_exit() {
        same_iff(
            "value match arm",
            "",
            "",
            "let z = match self.n { 1 => 4, 2 => panic!(), _ => 5, }; self.n = z;",
            "let z = match self.n { 1 => 4, 2 => { panic!(); } _ => 5, }; self.n = z;",
        );
        exits(
            "value match wildcard arm",
            "let z = match self.n { 1 => 4, _ => panic!() }; self.n = z;",
        );
        same_iff(
            "statement match arm",
            "",
            "",
            "match self.n { 1 => panic!(), _ => self.n = 3, }",
            "match self.n { 1 => { panic!(); } _ => { self.n = 3; } }",
        );
        exits(
            "statement match block arm",
            "match self.n { 1 => { panic!() } _ => { self.n = 3; } }",
        );
    }

    #[test]
    fn diverging_value_branches_are_the_error_exit() {
        same_iff(
            "let-if else",
            "",
            "",
            "let y = if self.n == 1 { 2 } else { panic!() }; self.n = y;",
            "let y = if self.n == 1 { 2 } else { panic!(); }; self.n = y;",
        );
        exits(
            "let-if then",
            "let y = if self.n == 1 { panic!() } else { 3 }; self.n = y;",
        );
        exits(
            "nested diverging if",
            "let y = if self.n == 1 { 2 } else if self.n == 2 { 3 } else { panic!() }; self.n = y;",
        );
    }

    #[test]
    fn inline_helper_panic_exits_the_bhav() {
        same_iff(
            "helper",
            "",
            "fn check(v: i16) { if v == 1 { panic!(); } }",
            "check(self.n); self.n = 2;",
            "check(self.n); self.n = 2;",
        );
        let a = sim_obj(
            "",
            "fn check(v: i16) { if v == 1 { panic!(); } }",
            "check(self.n); self.n = 2;",
        );
        let air = air_named("a.antics", &a);
        assert!(tree_t(&air).contains("return error;"), "{air}");
    }

    /// `return error;` returns a binding named `error`; `panic!()` always errors.
    #[test]
    fn panic_ignores_a_binding_named_error() {
        let tree = |body: &str| {
            format!(
                r#"#[derive(Default)]
struct Polish {{}}

impl Object for Polish {{
    const NAME: &str = "Polish";
    const GUID: u32 = 0x7F40_0281;
}}

impl Polish {{
    #[bhav] #[ret(temp = 0)] fn t(&mut self, sim: &mut Sim) -> i16 {{
{body}
    }}
}}
"#
            )
        };
        let panics = air_named("p.antics", &tree("let error = 3; panic!();"));
        assert!(tree_t(&panics).contains("return error;"), "{panics}");
        let returns = air_named("r.antics", &tree("let error = 3; return error;"));
        assert!(!tree_t(&returns).contains("return error;"), "{returns}");
        assert_eq!(
            iff("p.antics", &tree("let error = 3; panic!();")),
            iff("e.antics", &tree("panic!();")),
        );
    }

    #[test]
    fn rejects_arguments_on_drop_and_value_position() {
        for args in ["1", "\"oops\"", "self.n"] {
            expect_err_named(
                "args.antics",
                &sim_obj("", "", &format!("panic!({args});")),
                "'panic!()' takes no arguments: the SimAntics error exit (253) carries no message",
            );
        }
        expect_err_named(
            "on_drop.antics",
            &sim_obj("", "", "let _c = on_drop(|| { panic!(); }); self.n = 1;"),
            "'panic!()' cannot leave an 'on_drop' closure",
        );
        expect_err_named(
            "value.antics",
            &sim_obj("", "", "let x = panic!(); self.n = x;"),
            "'panic!()' is not a value",
        );
        expect_err_named(
            "missing semicolon.antics",
            &sim_obj("", "", "panic!() self.n = 1;"),
            "expected ';'",
        );
        // `return error;` is no error exit any more: with no `error` in scope it names
        // `panic!()`.
        expect_err_named(
            "return error.antics",
            &sim_obj("", "", "if self.n == 1 { return error; }"),
            "'return error;' is no longer the error exit; write 'panic!();'",
        );
    }

    #[test]
    fn fmt_prints_panic_tight() {
        let src = sim_obj(
            "",
            "",
            "if self.n == 1 { panic ! ( ) ; } let z = match self.n { 1 => 4, _ => panic !() }; let y = if z == 1 { 2 } else { panic!( ) }; self.n = y; let a = !(self.n == 1); self.n = if a { 1 } else { 0 };",
        );
        let out = format_v2_source(&src).expect("formats");
        assert!(out.contains("            panic!();\n"), "{out}");
        assert!(out.contains("            _ => panic!()\n"), "{out}");
        assert!(
            out.contains("let y = if z == 1 { 2 } else { panic!() };"),
            "{out}"
        );
        assert_eq!(out.matches("panic!()").count(), 3, "{out}");
        assert!(out.contains("let a = !(self.n == 1);"), "{out}");
        assert!(!out.contains("panic !"), "{out}");
        assert!(is_v2_formatted(&out).expect("checks"), "{out}");
        assert_eq!(format_v2_source(&out).expect("formats"), out);
        assert_eq!(iff("src.antics", &src), iff("out.antics", &out));
    }
}

mod discard_let {
    use super::*;

    const EXTERN: &str = r#"extern mod g {
    #[id(258)] fn try_light(power: i16) -> Result;
}"#;

    const HELPERS: &str = "    fn ok(&mut self) -> bool {\n        self.n == 1\n    }\n\n    fn fallible(&mut self) -> Result {\n        if self.n == 2 {\n            panic!();\n        }\n        true\n    }\n\n    fn val(&mut self) -> i16 {\n        self.n = 3;\n        7\n    }\n\n    fn noop(&mut self) {\n        self.n = 4;\n    }\n\n    #[bhav] fn b(&mut self, sim: &mut Sim) -> bool {\n        self.n == 5\n    }";

    /// A bool, `Result` or predicate expression: the same nodes as `if expr {}`.
    #[test]
    fn bool_and_result_discards_match_empty_if() {
        for expr in [
            "self.ok()",
            "self.fallible()",
            "self.b(sim)",
            "g::try_light(3)",
            "globals::set_up_object()",
            "stack_obj.run_functional(4)",
            "self.n == 6",
            "!self.ok()",
        ] {
            same_iff(
                expr,
                &format!("use std::globals::*;\n{EXTERN}"),
                HELPERS,
                &format!("let _ = {expr}; self.n = 9;"),
                &format!("if {expr} {{}} self.n = 9;"),
            );
        }
    }

    /// A void or i16 call: the same nodes as the call statement.
    #[test]
    fn value_calls_match_call_statement() {
        for expr in [
            "self.noop()",
            "self.val()",
            "sleep(1)",
            "stack_obj.play_sound(3)",
            // Builtins whose statement differs from their condition: the statement wins.
            "Anim::new(3).play()",
            "CreateObject::new(0x7F40_0280).at(0).spawn_into_stack()",
            "find_best_interaction()",
        ] {
            // Creating an object changes the lot, which the tree then declares.
            let ctx = if expr.starts_with("CreateObject") {
                ", lot: &mut Lot"
            } else {
                ""
            };
            same_iff_in(
                expr,
                "",
                HELPERS,
                ctx,
                &format!("let _ = {expr}; self.n = 9;"),
                &format!("{expr}; self.n = 9;"),
            );
        }
    }

    /// `let _ = expr?;`: the same nodes as the statement `expr?;` (the error exit still runs).
    #[test]
    fn try_discards_match_try_statement() {
        let ext = r#"extern mod g {
    #[id(258)] fn try_light(power: i16) -> Result;
    #[id(8192)] #[ret(temp = 1)] fn doubled(x: i16) -> Result<i16>;
}"#;
        for expr in [
            "g::try_light(3)?",
            "g::doubled(3)?",
            "(self.n == 1)?",
            "self.fallible()?",
        ] {
            same_iff(
                expr,
                ext,
                HELPERS,
                &format!("let _ = {expr}; self.n = 9;"),
                &format!("{expr}; self.n = 9;"),
            );
        }
    }

    /// A literal has nothing to evaluate: no node, no local.
    #[test]
    fn literals_emit_nothing() {
        for expr in ["1", "-3", "true"] {
            same_iff(
                expr,
                "",
                "",
                &format!("let _ = {expr}; self.n = 9;"),
                "self.n = 9;",
            );
        }
    }

    /// Any other value is exactly an unused `let y = expr;`: the optimizer keeps what it keeps
    /// for one, since even a node over locals moves the scratch pointer `global[34]` reads.
    #[test]
    fn values_match_an_unused_let() {
        for expr in ["x", "x + 1", "-x", "x * 3 - 1", "x / 2"] {
            same_iff(
                expr,
                "",
                "",
                &format!("let x = temp[0]; let _ = {expr}; self.n = x;"),
                &format!("let x = temp[0]; let y = {expr}; self.n = x;"),
            );
        }
    }

    /// A cell read (it may fault, or wake a VM wait on the word) or a division (it may trap)
    /// is evaluated exactly as `let x = expr;` with `x` unused.
    #[test]
    fn observable_values_are_evaluated() {
        for (expr, want) in [
            ("self.in_use + 1", "in_use"),
            ("stack_obj.attr[0]", "stack.attr[0]"),
            ("7 / self.n", "/="),
            ("temp[2] * 3", "temp[2]"),
            // A tunable divisor is read at runtime, whatever its default.
            ("10 / divisor", "/="),
            ("10 % divisor", "%="),
            ("divisor + 1", "bcon.divisor"),
        ] {
            let items = "const divisor: i16 = 2;";
            let a = air_named(
                "eval.antics",
                &sim_obj("", items, &format!("let _ = {expr};")),
            );
            let t = tree_t(&a);
            assert!(t.contains(want), "{expr}: missing `{want}` in:\n{t}");
            let named = air_named(
                "named.antics",
                &sim_obj("", items, &format!("let y = {expr};")),
            );
            assert_eq!(
                t.replace("__v___", "__v_y_"),
                tree_t(&named),
                "{expr}: differs from a named let"
            );
        }
    }

    /// A call argument the statement form specializes (a value `if`) works the same way.
    #[test]
    fn call_discards_are_specialized_like_statements() {
        same_iff_in(
            "CreateObject::new(if ..).spawn_into_stack()",
            "",
            "",
            ", lot: &mut Lot",
            "let _ = CreateObject::new(if temp[0] == 0 { 0x7F40_0280 } else { 0x7F40_0281 }).at(0).spawn_into_stack();",
            "CreateObject::new(if temp[0] == 0 { 0x7F40_0280 } else { 0x7F40_0281 }).at(0).spawn_into_stack();",
        );
    }

    /// `let _` declares no local, so a block `const`'s region may hold one even where the tree
    /// formats `$Local:N`.
    #[test]
    fn discard_in_a_const_region() {
        let src = r#"#[derive(Default)]
struct Polish {}

impl Object for Polish {
    const NAME: &str = "Polish";
    const GUID: u32 = 0x7F40_0282;
}

impl Polish {
    #[bhav] fn t(&mut self) {
        let shown = 7;
        const K: i16 = 1;
        let _ = 0;
        temp[1] = K;
        Dialog::ok("T", "Value: $Local:0").show();
    }
}
"#;
        iff("const.antics", src);
    }

    /// A trial lowering keeps the diagnostic positions of the statements before it.
    #[test]
    fn diagnostics_point_at_the_right_statement() {
        let src = |tail: &str| {
            format!(
                r#"#[derive(Default)]
struct Polish {{}}

impl Object for Polish {{
    const NAME: &str = "Polish";
    const GUID: u32 = 0x7F40_0283;
}}

impl Polish {{
    const ding: Sound = Sound::preset("ui_click");

    #[bhav()]
    fn t(me: &mut Actor) {{
        play_sound(ding);
        {tail}
    }}
}}
"#
            )
        };
        let at = |tail: &str| {
            compile_v2_source("inherit.antics", &src(tail), &PackResolverConfig::default())
                .expect_err("an inherit tree using the caller's context")
                .to_string()
        };
        assert_eq!(at("let _ = true;"), at("if true {}"));
        assert!(
            at("let _ = true;").starts_with("14:9:"),
            "{}",
            at("let _ = true;")
        );
    }

    #[test]
    fn discards_allocate_no_local() {
        let src = sim_obj(
            &format!("use std::globals::*;\n{EXTERN}"),
            HELPERS,
            "let _ = self.ok(); let _ = self.fallible(); let _ = self.b(sim); let _ = g::try_light(3); \
             let _ = stack_obj.run_functional(4); let _ = self.noop(); let _ = 1; \
             let _ = 2; let _ = sim;",
        );
        let air = air_named("noloc.antics", &src);
        let t = tree_t(&air);
        assert!(!t.contains("__v__"), "{t}");
        assert!(!t.contains("let "), "{t}");
    }

    /// Operands that make calls still run.
    #[test]
    fn value_with_calls_runs_them() {
        let src = sim_obj(
            "",
            "fn bump() -> i16 { temp[3] = 11; 7 }",
            "let _ = bump() + bump(); self.n = 9;",
        );
        let a = air_named("calls.antics", &src);
        assert_eq!(tree_t(&a).matches("temp[3] := 11;").count(), 2, "{a}");
        let src = sim_obj(
            "",
            "fn bump() -> i16 { temp[3] = 11; 7 }",
            "let _ = if self.n == 1 { bump() } else { 2 }; self.n = 9;",
        );
        let a = air_named("if.antics", &src);
        assert_eq!(tree_t(&a).matches("temp[3] := 11;").count(), 1, "{a}");
    }

    /// `let _ = f()?;` on a `Result<bool>` does not test the payload: it is `f()?;`.
    #[test]
    fn try_on_result_bool_does_not_test_the_payload() {
        let items = "    #[bhav] #[ret(temp = 1)] fn flag(&mut self, sim: &mut Sim) -> Result<bool> {\n        temp[1] == 2\n    }";
        same_iff(
            "self.flag(sim)?",
            "",
            items,
            "let _ = self.flag(sim)?; self.n = 9;",
            "self.flag(sim)?; self.n = 9;",
        );
    }

    /// A helper named like a statement builtin: `let _` runs what the statement runs.
    #[test]
    fn helper_named_like_a_builtin_follows_the_statement() {
        same_iff(
            "sleep helper",
            "",
            "fn sleep(n: i16) -> bool { temp[1] = n; true }",
            "let _ = sleep(1); temp[0] = 9;",
            "sleep(1); temp[0] = 9;",
        );
    }

    /// `let _ = animate(..);` is the statement (it waits for the clip); a parenthesized
    /// `(animate(..))` is the one-node value, as the statement `(animate(..));` is.
    #[test]
    fn animate_discards_follow_the_statement() {
        same_iff(
            "animate",
            "",
            "",
            "let _ = Anim::new(3).play(); temp[0] = 9;",
            "Anim::new(3).play(); temp[0] = 9;",
        );
        same_iff(
            "prelude animate",
            "",
            "",
            "let _ = animate(3); temp[0] = 9;",
            "animate(3); temp[0] = 9;",
        );
        same_iff(
            "(animate)",
            "",
            "",
            "let _ = (Anim::new(3).step()); temp[0] = 9;",
            "(Anim::new(3).step()); temp[0] = 9;",
        );
        let waits = air_named("w.antics", &sim_obj("", "", "let _ = Anim::new(3).play();"));
        assert!(tree_t(&waits).contains("while !animate("), "{waits}");
    }

    /// Nested helpers that discard each other are lowered once per level.
    #[test]
    fn nested_helper_discards_lower_once() {
        let mut items = String::new();
        for i in 0..15 {
            items.push_str(&format!("fn f{i}() {{ let _ = f{}(); }}\n    ", i + 1));
        }
        items.push_str("fn f15() { temp[0] = 1; }");
        // Lowered once per level (a trial per level would double the work at each one).
        same_iff("chain", "", &items, "let _ = f0();", "f0();");
    }

    #[test]
    fn underscore_binds_nothing() {
        expect_err_named(
            "mut.antics",
            &sim_obj("", "", "let mut _ = 1;"),
            "'let mut _' has nothing to mutate",
        );
        expect_err_named(
            "typed.antics",
            &sim_obj("", "", "let _: i16 = 1;"),
            "'let _' takes no type",
        );
        expect_err_named(
            "uninit.antics",
            &sim_obj("", "", "let _;"),
            "'let _' needs a value to discard",
        );
        expect_err_named(
            "slot.antics",
            &sim_obj("", "", "#[slot(0)] let _ = 1;"),
            "'let _' binds no variable, so it has no slot to place",
        );
        // `for _ in` still binds nothing a body can read.
        iff(
            "for.antics",
            &sim_obj("", "", "for _ in 0..2 { self.n += 1; }"),
        );
        for read in [
            "for _ in 0..2 { self.n = _; }",
            "let _ = 1; self.n = _;",
            "let _ = self.ok(); if _ { self.n = 1; }",
            "let _ = self.val() + 1; self.n = _ + 1;",
        ] {
            expect_err_named(
                "read.antics",
                &sim_obj("", HELPERS, read),
                "'_' is not a value",
            );
        }
    }

    #[test]
    fn errors_match_the_plain_forms() {
        expect_err_named(
            "unknown fn.antics",
            &sim_obj("", "", "let _ = no_such_fn();"),
            "unknown function 'no_such_fn'",
        );
        expect_err_named(
            "unknown name.antics",
            &sim_obj("", "", "let _ = no_such_name;"),
            "unknown identifier 'no_such_name'",
        );
        expect_err_named(
            "unknown name in call.antics",
            &sim_obj(EXTERN, "", "let _ = g::try_light(no_such_name);"),
            "no_such_name",
        );
    }

    #[test]
    fn named_lets_are_unchanged() {
        same_iff(
            "named",
            "",
            HELPERS,
            "let x = self.val(); let _ = self.ok(); self.n = x;",
            "let x = self.val(); if self.ok() {} self.n = x;",
        );
        let src = sim_obj("", "", "let mut x = 1; x += 1; self.n = x;");
        iff("mut.antics", &src);
    }
}
