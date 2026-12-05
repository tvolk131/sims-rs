//! `.antics` v2.2 step 2: `wall_placement` (`std::flags::WallPlacement`) and `world.expansions`
//! (`std::flags::Expansions`) are lenient engine `bitflags` words, and `panic!()` is the one
//! spelling of the error exit (`return error;` returns a value named `error`).
//! All sources are synthetic.

use crate::v2_helpers::{air_named, expect_err_named};
use sims_antics::v2::lint::lint_v2_source;
use sims_antics::v2::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::{PackResolverConfig, compile_v2_source};
use sims_formats::iff::Iff;

fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_v2_source(name, src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{name} must compile: {e}\n{src}"))
        .iff_bytes
}

/// The `.air` body of tree `t`, its lines trimmed, without the header and closing brace.
fn tree_t(air: &str) -> Vec<String> {
    let at = air.find("\"t\"").expect("tree t in .air");
    air[at..]
        .lines()
        .skip(1)
        .take_while(|l| *l != "}")
        .map(|l| l.trim().to_owned())
        .collect()
}

const USES: &str = "use std::flags::*;";

/// The contexts tree `t` declares for `text`: the world where it reads or changes it, the lot
/// where it walks the lot's objects or people (v3.0 checks every tree's contexts).
fn contexts(text: &str) -> String {
    let mut ctx = String::new();
    if text.contains("world.") || text.contains("global[") {
        ctx.push_str(", world: &mut World");
    }
    if text.contains("lot.") || text.contains("SetToNext::") {
        ctx.push_str(", lot: &Lot");
    }
    ctx
}

/// A synthetic object: `items` as members of its `impl`, then one object-context tree `t`.
fn obj(items: &str, body: &str) -> String {
    let ctx = contexts(&format!("{items} {body}"));
    format!(
        r#"{USES}
#[derive(Default)]
struct StepTwo {{
    n: i16,
}}

impl Object for StepTwo {{
    const NAME: &str = "Step Two";
    const GUID: u32 = 0x7F40_02B0;
}}

impl StepTwo {{
    {items}
    #[bhav] fn t(&mut self{ctx}) {{ {body} }}
}}
"#
    )
}

/// The same object with a Sim tree `t(sim: &mut Sim)`.
fn sim_obj(body: &str) -> String {
    format!(
        r#"{USES}
#[derive(Default)]
struct StepTwo {{
    n: i16,
}}

impl Object for StepTwo {{
    const NAME: &str = "Step Two";
    const GUID: u32 = 0x7F40_02B0;
}}

impl StepTwo {{
    #[bhav] fn t(&mut self, sim: &mut Sim) {{ {body} }}
}}
"#
    )
}

/// Asserts that two sources compile to the same `.iff` bytes.
fn same_bytes(case: &str, a: &str, b: &str) {
    assert!(
        iff("a.antics", a) == iff("b.antics", b),
        "{case}: .iff bytes differ\n--- a\n{:#?}\n--- b\n{:#?}",
        tree_t(&air_named("a.antics", a)),
        tree_t(&air_named("b.antics", b)),
    );
}

fn same_iff(case: &str, a: &str, b: &str) {
    same_bytes(case, &obj("", a), &obj("", b));
}

mod wall_placement {
    use super::*;

    #[test]
    fn methods_build_the_raw_operators_bytes() {
        for (method, raw) in [
            (
                "self.wall_placement.set(WallPlacement::NoWallLeft);",
                "self.wall_placement.set_bit(12);",
            ),
            (
                "self.wall_placement.clear(WallPlacement::NoCorner);",
                "self.wall_placement.clear_bit(5);",
            ),
            (
                "if self.wall_placement.contains(WallPlacement::NeedsCorner) { self.n = 1; }",
                "if self.wall_placement.has_bit(6) { self.n = 1; }",
            ),
            (
                "if !self.wall_placement.contains(WallPlacement::NoWallFront) { self.n = 1; }",
                "if !self.wall_placement.has_bit(9) { self.n = 1; }",
            ),
            (
                "stack_obj.wall_placement.set(WallPlacement::NoWallRight);",
                "stack_obj.wall_placement.set_bit(10);",
            ),
            // A typed constant on `.set_bit` is the same bit.
            (
                "self.wall_placement.set(WallPlacement::NoWallBehind);",
                "self.wall_placement.set_bit(WallPlacement::NoWallBehind);",
            ),
        ] {
            same_iff(method, method, raw);
        }
    }

    #[test]
    fn flag_lists_build_the_union_bytes() {
        same_iff(
            "set_all",
            "self.wall_placement.set_all([WallPlacement::NoWallLeft, WallPlacement::NoWallRight]);",
            "self.wall_placement.set(WallPlacement::NoWallLeft | WallPlacement::NoWallRight);",
        );
        same_iff(
            "clear_all",
            "self.wall_placement.clear_all([WallPlacement::NoCorner, WallPlacement::NeedsCorner]);",
            "self.wall_placement.clear(WallPlacement::NoCorner | WallPlacement::NeedsCorner);",
        );
        same_iff(
            "contains_any",
            "if self.wall_placement.contains_any([WallPlacement::NoWallLeft, WallPlacement::NoWallRight]) { self.n = 1; }",
            "if self.wall_placement.intersects(WallPlacement::NoWallLeft | WallPlacement::NoWallRight) { self.n = 1; }",
        );
    }

    #[test]
    fn the_sim_and_handles_have_it_too() {
        same_bytes(
            "sim",
            &sim_obj("sim.wall_placement.set(WallPlacement::NoWallLeft);"),
            &sim_obj("sim.wall_placement.set_bit(12);"),
        );
        same_iff(
            "handle local",
            "let h = stack_obj; if h.wall_placement.contains(WallPlacement::NoCorner) { self.n = 1; }",
            "let h = stack_obj; if h.wall_placement.has_bit(5) { self.n = 1; }",
        );
    }

    /// Every numeric use it had as an `i16` still builds, with the bytes of the `i16` cell
    /// written by number (`self.data[13]`, which stays `i16`).
    #[test]
    fn keeps_every_i16_use() {
        let body = |w: &str| {
            format!(
                "{w}.set_bit(12); if {w} == 0 {{ self.n = 1; }} {w} = 5; {w} += 1; \
                 self.n = {w}; self.n = {w} * 2 + 1; let x: i16 = {w}; self.n = x; \
                 random(&mut {w}, 6); if {w} > 3 {{ self.n = 2; }} \
                 match {w} {{ 1 | 2 => {{ self.n = 9; }} _ => {{}} }} \
                 for i in 0..{w} {{ self.n += i; }} temp[0] = {w}; \
                 {w} = self.n & 4;"
            )
        };
        same_iff(
            "i16 uses",
            &body("self.wall_placement"),
            &body("self.data[13]"),
        );
        // A local inferred from it is the lenient type, and still takes numbers.
        same_iff(
            "local",
            "let w = self.wall_placement; let v: i16 = w; w.set(WallPlacement::NoCorner); self.n = w + v;",
            "let w = self.data[13]; let v: i16 = w; w.set_bit(5); self.n = w + v;",
        );
    }

    /// Like every typed engine word, it refuses a flag of another type.
    #[test]
    fn refuses_another_flag_type() {
        expect_err_named(
            "other type.antics",
            &obj("", "self.wall_placement.set_bit(WallAdjacency::WallFront);"),
            "type mismatch: expected bitflags 'WallPlacement', found 'WallAdjacency'",
        );
        expect_err_named(
            "other method.antics",
            &obj("", "self.wall_placement.set(ObjectFlags::InTheWay);"),
            "WallPlacement",
        );
        // Written by number, the word is an `i16`: no methods.
        expect_err_named(
            "by number.antics",
            &obj("", "self.data[13].set(WallPlacement::NoCorner);"),
            "requires a bitflags target, found 'i16'",
        );
    }
}

mod expansions {
    use super::*;

    #[test]
    fn methods_build_the_raw_operators_bytes() {
        for (method, raw) in [
            (
                "if world.expansions.contains(Expansions::Pets) { self.n = 1; }",
                "if world.expansions.has_bit(6) { self.n = 1; }",
            ),
            (
                "if world.expansions.contains(Expansions::Magic) { self.n = 1; }",
                "if world.expansions.has_bit(Expansions::Magic) { self.n = 1; }",
            ),
            (
                "if !world.expansions.contains(Expansions::Dating) { self.n = 1; }",
                "if !world.expansions.has_bit(3) { self.n = 1; }",
            ),
            // `global[20]` written out is the same word.
            (
                "if global[20].contains(Expansions::Fame) { self.n = 1; }",
                "if world.expansions.has_bit(7) { self.n = 1; }",
            ),
            // Writable, as it was.
            (
                "world.expansions.set(Expansions::Vacations);",
                "world.expansions.set_bit(4);",
            ),
            (
                "world.expansions.clear(Expansions::Vacations);",
                "world.expansions.clear_bit(4);",
            ),
        ] {
            same_iff(method, method, raw);
        }
        same_iff(
            "contains_any",
            "if world.expansions.contains_any([Expansions::Pets, Expansions::Magic]) { self.n = 1; }",
            "if world.expansions.intersects(Expansions::Pets | Expansions::Magic) { self.n = 1; }",
        );
        same_iff(
            "contains_all",
            "if world.expansions.contains_all([Expansions::Pets, Expansions::Magic]) { self.n = 1; }",
            "if world.expansions.contains(Expansions::Pets | Expansions::Magic) { self.n = 1; }",
        );
    }

    #[test]
    fn keeps_every_i16_use() {
        let a = air_named(
            "compat.antics",
            &format!(
                r#"{USES}
#[derive(Default)]
struct StepTwo {{
    n: i16,
}}

impl Object for StepTwo {{
    const NAME: &str = "Step Two";
    const GUID: u32 = 0x7F40_02B0;
}}

impl StepTwo {{
    #[bhav] #[ret(temp = 0)] fn g(&mut self, v: i16) -> i16 {{ return v; }}
    #[bhav] #[ret(temp = 0)] fn h(&mut self, world: &World) -> i16 {{ return world.expansions; }}
    #[bhav] fn t(&mut self, world: &mut World) {{
        if world.expansions == 0 {{ self.n = 1; }}
        if world.expansions > 3 {{ self.n = 2; }}
        self.n = world.expansions + 1;
        self.n = self.g(world.expansions);
        random(&mut self.n, world.expansions);
        world.expansions = temp[0];
        global[20] = 7;
        temp[1] = world.expansions;
        match world.expansions {{ 0 => {{ self.n = 5; }} _ => {{}} }}
        self.n = WallPlacement::from_raw(world.expansions) as i16;
    }}
}}
"#
            ),
        );
        let t = tree_t(&a);
        for line in [
            "if global[20] == 0 {",
            "if global[20] > 3 {",
            "my.attr[0] += 1;",
            "temp[0] := global[20];",
            "global[20] := temp[0];",
            "global[20] := 7;",
            "temp[1] := global[20];",
        ] {
            assert!(t.iter().any(|l| l == line), "missing {line:?} in {t:#?}");
        }
    }

    #[test]
    fn refuses_another_flag_type() {
        expect_err_named(
            "other type.antics",
            &obj(
                "",
                "if world.expansions.has_bit(WallPlacement::NoCorner) { self.n = 1; }",
            ),
            "type mismatch: expected bitflags 'Expansions', found 'WallPlacement'",
        );
        expect_err_named(
            "other method.antics",
            &obj("", "world.expansions.set(WallPlacement::NoCorner);"),
            "Expansions",
        );
    }
}

/// Former `i16` uses (Sol review round 1): each builds as it did with an untyped cell in the
/// word's place. `self.data[13]` stands for `wall_placement` (same bytes); `global[19]` for
/// `world.expansions` (the same `.air` once renumbered).
mod former_i16_uses {
    use super::*;

    const ITEMS: &str = "fn bump(x: &mut i16) { *x += 1; }\n    \
                         fn pass(v: i16) -> i16 { v }\n    \
                         fn pick(error: bool) -> bool { return error; }";

    fn same_as_untyped(case: &str, body: &str) {
        let wall = |w: &str| obj(ITEMS, &body.replace('W', w));
        same_bytes(case, &wall("self.wall_placement"), &wall("self.data[13]"));
        let typed = air_named("typed.antics", &wall("world.expansions"));
        let untyped =
            air_named("untyped.antics", &wall("global[19]")).replace("global[19]", "global[20]");
        assert_eq!(typed, untyped, "{case}");
    }

    #[test]
    fn compound_operators() {
        same_as_untyped("compound", "let w = W; w += 3; w -= self.n; self.n = w;");
        same_as_untyped("compound on the word", "W += W; W *= 2; W -= self.n;");
    }

    /// A runtime value of a typed flag word is a mask, never a bit number, and so is refused
    /// on `flag_set` / `flag_clear` (as for `flags2` and the other typed engine words).
    #[test]
    fn a_runtime_bit_number_from_the_words_is_refused() {
        for w in ["self.wall_placement", "world.expansions"] {
            expect_err_named(
                "index.antics",
                &obj("", &format!("temp[0].set_bit({w});")),
                "takes a single flag constant or an i16 bit number",
            );
            expect_err_named(
                "local.antics",
                &obj("", &format!("let w = {w}; temp[0].clear_bit(w);")),
                "takes a single flag constant or an i16 bit number",
            );
            expect_err_named(
                "test.antics",
                &obj("", &format!("if temp[0].has_bit({w}) {{ self.n = 1; }}")),
                "'.has_bit(...)' requires matching bitflags or i16 operands",
            );
        }
    }

    /// Value branches must agree on one type, as for `flags2`: a typed word beside an `i16`
    /// is refused (write `self.data[13]` / `global[20]` for the number).
    #[test]
    fn value_branches_with_an_i16_are_refused() {
        for w in ["self.wall_placement", "world.expansions"] {
            for body in [
                format!("let w = if self.n > 0 {{ {w} }} else {{ 0 }}; self.n = w;"),
                format!("let w = match self.n {{ 1 => {w}, _ => 0, }}; self.n = w;"),
            ] {
                expect_err_named("branch.antics", &obj("", &body), "have different types");
            }
        }
    }

    #[test]
    fn mut_i16_parameters_and_builtins() {
        same_as_untyped("&mut field", "bump(&mut W);");
        same_as_untyped("&mut local", "let w = W; bump(&mut w); self.n = w;");
        same_as_untyped("sprite value", "set_dynamic_sprite(2, W);");
        same_as_untyped(
            "cursor local",
            "let w = W; SetToNext::person().step(&mut w);",
        );
        same_as_untyped("helper argument", "self.n = pass(W);");
        same_as_untyped("relationship cell", "Rel::from_me().get(&mut W);");
        same_as_untyped(
            "relationship local",
            "let w = W; Rel::from_me().get(&mut w); self.n = w;",
        );
    }

    #[test]
    fn a_numeric_receiver() {
        same_as_untyped("receiver", "let w = W; w.run_functional(4);");
    }

    /// The words keep the `ObjectId` and cross-type refusals every typed engine word has.
    #[test]
    fn object_ids_and_other_engine_words_do_not_mix() {
        for (w, other) in [
            ("self.wall_placement", "world.expansions"),
            ("world.expansions", "self.flags2"),
        ] {
            for (body, needle) in [
                (
                    format!("let o: ObjectId = {w}; stack_obj = o;"),
                    "cannot initialize 'ObjectId' variable",
                ),
                (
                    format!("{w} = stack_obj;"),
                    "cannot assign 'ObjectId' expression",
                ),
                (
                    format!("self.n = {w} & {other};"),
                    "mismatched operand types",
                ),
                (
                    format!("if {w} < {other} {{ self.n = 2; }}"),
                    "ordering comparison is not supported",
                ),
                (format!("{w} = {other};"), "cannot assign"),
            ] {
                expect_err_named("mix.antics", &obj("", &body), needle);
            }
        }
    }

    /// Arithmetic between two engine words builds as numbers, as with `flags2`.
    #[test]
    fn two_engine_words_in_arithmetic() {
        let body = "self.n = A + B; if A.has_bit(3) { self.n = 3; }";
        let src = |a: &str, b: &str| obj("", &body.replace('A', a).replace('B', b));
        same_bytes(
            "two words",
            &src("self.wall_placement", "world.expansions"),
            &src("self.data[13]", "world.expansions"),
        );
    }

    /// `pick(error)` returns its parameter `error` with the lowering it had when
    /// `return error;` parsed as the error exit: no tail-condition shortcut, which the same
    /// helper takes under another parameter name.
    #[test]
    fn a_bound_return_error_keeps_its_lowering() {
        let body = "while pick(self.n == 0) { self.n = 2; }";
        let bound = obj(ITEMS, body);
        let renamed = obj(&ITEMS.replace("error", "e"), body);
        assert_ne!(
            iff("bound.antics", &bound),
            iff("renamed.antics", &renamed),
            "{}",
            air_named("bound.antics", &bound)
        );
    }
}

mod lint_and_lift {
    use super::*;

    fn method_suggestions(source: &str) -> Vec<String> {
        lint_v2_source(source, "probe.antics")
            .unwrap_or_else(|e| panic!("lint failed: {e}\n{source}"))
            .into_iter()
            .filter(|d| d.rule == "prefer_method_syntax")
            .filter_map(|d| d.suggestion)
            .collect()
    }

    #[test]
    fn lint_suggests_the_methods() {
        let source = obj(
            "",
            "self.wall_placement.set_bit(WallPlacement::NoWallLeft);\n        \
             if world.expansions.has_bit(Expansions::Pets) { self.n = 1; }\n        \
             stack_obj.wall_placement.clear_bit(WallPlacement::NoCorner);",
        );
        let got = method_suggestions(&source);
        assert_eq!(
            got,
            [
                "self.wall_placement.set(WallPlacement::NoWallLeft)",
                "world.expansions.contains(Expansions::Pets)",
                "stack_obj.wall_placement.clear(WallPlacement::NoCorner)",
            ],
            "{source}"
        );
        // Each suggestion builds the same bytes.
        let fixed = source
            .replace(
                "self.wall_placement.set_bit(WallPlacement::NoWallLeft)",
                &got[0],
            )
            .replace("world.expansions.has_bit(Expansions::Pets)", &got[1])
            .replace(
                "stack_obj.wall_placement.clear_bit(WallPlacement::NoCorner)",
                &got[2],
            );
        same_bytes("lint fixes", &source, &fixed);
        // `global[20]` written out gets `untyped_engine_field` first, no method form.
        let source = obj(
            "",
            "if global[20].has_bit(Expansions::Pets) { self.n = 1; }",
        );
        assert!(method_suggestions(&source).is_empty(), "{source}");
        // On an object-loop handle too (v2.3 step 2): the method form there builds the
        // operator's bytes (`v2_3_if_let_and_fixes`).
        let source = obj(
            "",
            "for o in lot.objects() { o.wall_placement.set_bit(WallPlacement::NoCorner); }",
        );
        let got = method_suggestions(&source);
        assert_eq!(
            got,
            ["o.wall_placement.set(WallPlacement::NoCorner)"],
            "{source}"
        );
        let fixed = source.replace("o.wall_placement.set_bit(WallPlacement::NoCorner)", &got[0]);
        same_bytes("loop-handle fix", &source, &fixed);
    }

    #[test]
    fn lift_writes_the_methods() {
        let source = r#"use std::flags::*;
#[derive(Default)]
struct FableStepTwo {}

impl Object for FableStepTwo {
    const NAME: &str = "Fable Step Two";
    const GUID: u32 = 0x7E00_0190;
}

impl FableStepTwo {
    #[bhav(id = 4300, locals = 0)]
    fn t(&mut self, world: &World) {
        self.wall_placement.set_bit(12);
        if world.expansions.has_bit(6) {
            temp[0] = 1;
        }
        stack_obj.wall_placement.clear_bit(5);
    }
}
"#;
        for behavioral in [false, true] {
            let options = DecompileV2Options {
                behavioral,
                ..DecompileV2Options::default()
            };
            let parsed = Iff::parse(iff("lift.antics", source)).expect("parse IFF");
            let report = decompile_iff_to_v2_report(&parsed, &options).expect("lift");
            assert!(report.compiled, "{}", report.source);
            assert!(
                report
                    .trees
                    .iter()
                    .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
                "{:?}\n{}",
                report.trees,
                report.source
            );
            for want in [
                "self.wall_placement.set(WallPlacement::NoWallLeft);",
                "world.expansions.contains(Expansions::Pets)",
                "stack_obj.wall_placement.clear(WallPlacement::NoCorner);",
            ] {
                assert!(
                    crate::common::spells(&report.source, want),
                    "missing {want:?} in:\n{}",
                    report.source
                );
            }
        }
    }
}

mod return_error {
    use super::*;

    const HINT: &str = "'return error;' is no longer the error exit; write 'panic!();'";

    #[test]
    fn without_a_binding_names_panic() {
        expect_err_named(
            "statement.antics",
            &obj("", "if self.n == 1 { return error; } self.n = 2;"),
            HINT,
        );
        expect_err_named(
            "match arm.antics",
            &obj("", "match self.n { 1 => return error, _ => self.n = 3, }"),
            HINT,
        );
        expect_err_named(
            "bool tree.antics",
            r#"#[derive(Default)]
struct StepTwo {}

impl Object for StepTwo {
    const NAME: &str = "Step Two";
    const GUID: u32 = 0x7F40_02B0;
}

impl StepTwo {
    #[bhav] fn t(&mut self) -> bool {
        if temp[0] == 1 {
            return error;
        }
        return true;
    }
}
"#,
            HINT,
        );
        expect_err_named(
            "inline helper.antics",
            &obj(
                "fn check(v: i16) { if v == 1 { return error; } }",
                "check(self.n);",
            ),
            HINT,
        );
    }

    /// `let error = true; return error;` returns the bool, through the true exit.
    #[test]
    fn a_binding_named_error_is_returned() {
        let tree = |body: &str| {
            format!(
                r#"#[derive(Default)]
struct StepTwo {{}}

impl Object for StepTwo {{
    const NAME: &str = "Step Two";
    const GUID: u32 = 0x7F40_02B0;
}}

impl StepTwo {{
    #[bhav] fn t(&mut self) -> bool {{
{body}
    }}
}}
"#
            )
        };
        let a = air_named("bound.antics", &tree("let error = true; return error;"));
        let t = tree_t(&a);
        assert!(!t.iter().any(|l| l == "return error;"), "{t:#?}");
        same_bytes(
            "bound bool",
            &tree("let error = true; return error;"),
            &tree("let e = true; return e;"),
        );
        // A parameter named `error`, and an `i16` value.
        let a = air_named(
            "param.antics",
            r#"#[derive(Default)]
struct StepTwo {}

impl Object for StepTwo {
    const NAME: &str = "Step Two";
    const GUID: u32 = 0x7F40_02B0;
}

impl StepTwo {
    #[bhav] fn t(&mut self, error: bool) -> bool {
        return error;
    }

    #[bhav] #[ret(temp = 0)] fn u(&mut self) -> i16 {
        let error = 7;
        return error;
    }
}
"#,
        );
        assert!(!a.contains("return error;"), "{a}");
    }

    /// A `const error` alone never made `return error;` a return: it was the error exit.
    #[test]
    fn a_const_named_error_is_refused() {
        expect_err_named(
            "const.antics",
            r#"#[derive(Default)]
struct StepTwo {}

impl Object for StepTwo {
    const NAME: &str = "Step Two";
    const GUID: u32 = 0x7F40_02B0;
}

impl StepTwo {
    const error = 7;

    #[bhav] #[ret(temp = 0)] fn t(&mut self) -> i16 {
        return error;
    }
}
"#,
            "'return error;' names only the const 'error', and was the error exit before v2.2",
        );
        // Not through an inline helper's tail either.
        expect_err_named(
            "inline tail.antics",
            &obj(
                "fn check() -> bool { return error; }",
                "while check() { self.n = 2; }",
            ),
            HINT,
        );
        expect_err_named(
            "short circuit.antics",
            &obj(
                "fn check() -> bool { return error; }",
                "if self.n == 1 && check() { self.n = 2; }",
            ),
            HINT,
        );
    }

    /// Only the bare spelling was the error exit: `return (error);` and a tail `error` were
    /// always values, and still read a `const error` or a parameter with their old bytes.
    #[test]
    fn other_spellings_were_always_values() {
        for ret in ["return (error);", "error"] {
            let consts = |name: &str| {
                format!(
                    r#"#[derive(Default)]
struct StepTwo {{}}

impl Object for StepTwo {{
    const NAME: &str = "Step Two";
    const GUID: u32 = 0x7F40_02B0;
}}

impl StepTwo {{
    const {name} = 7;

    #[bhav] #[ret(temp = 0)] fn t(&mut self) -> i16 {{
{}
    }}
}}
"#,
                    ret.replace("error", name)
                )
            };
            same_bytes(ret, &consts("error"), &consts("e"));
            let helper = |name: &str| {
                obj(
                    &format!(
                        "fn pick({name}: bool) -> bool {{ {} }}",
                        ret.replace("error", name)
                    ),
                    "while pick(self.n == 0) { self.n = 2; }",
                )
            };
            same_bytes(ret, &helper("error"), &helper("e"));
        }
    }

    #[test]
    fn raw_air_keeps_its_own_return_error() {
        let a = air_named(
            "raw.antics",
            &obj("", "raw { if temp[0] == 1 { return error; } } self.n = 2;"),
        );
        assert!(tree_t(&a).iter().any(|l| l == "return error;"), "{a}");
    }

    #[test]
    fn panic_and_question_mark_are_the_exit() {
        let a = air_named("panic.antics", &obj("", "if self.n == 1 { panic!(); }"));
        assert!(tree_t(&a).iter().any(|l| l == "return error;"), "{a}");
        // A binding named `error` changes neither.
        same_iff(
            "panic beside error",
            "let error = 3; self.n = error; if self.n == 1 { panic!(); }",
            "let e = 3; self.n = e; if self.n == 1 { panic!(); }",
        );
        expect_err_named(
            "try in defer.antics",
            &obj("", "defer { (self.n > 1)?; } self.n = 2;"),
            "'?' cannot exit out of a 'defer' block",
        );
    }
}
