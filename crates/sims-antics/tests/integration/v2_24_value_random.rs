//! Integration tests for the whole draw of the Random Number primitive (v2.24, infallible since
//! v3.1 Wave 2B): `place = random(n);` and `let x = random(n);`, which lower exactly as
//! `random(&mut place, n);` where the place is an `i16` local or temp and the range plain, the
//! lint `prefer_random_value` that writes it, and the lift. Any other place or range keeps the
//! v2.14 lowering (a fresh local, then an assignment). `random` never fails: `random(..)?` and
//! the draw as a condition are refused.
//!
//! Every object, identifier and GUID (`0x7E24_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, fixed, lint, of, try_compile};
use sims_antics::v2::decompile::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::v2::fmt::{format_v2_source, is_v2_formatted};
use sims_antics::v2::lint::{LINT_RULES, is_advisory_rule};
use sims_formats::iff::Iff;

const PREFER_RANDOM_VALUE: &str = "prefer_random_value";

/// An object with `members` in it.
fn object(members: &str) -> String {
    format!(
        "struct SynthDraws {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthDraws {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthDraws {{\n    const NAME: &str = \"Synth Draws\";\n    const GUID: u32 = 0x7E24_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthDraws {{\n{members}\n}}\n"
    )
}

/// `#[bhav(id = 4300)] fn work` running `body`.
fn tree(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n{body}\n    }}"
    ))
}

/// An interaction whose run body (`sim` is the Sim) is `body`.
fn interaction(body: &str) -> String {
    object(&format!(
        "    #[interaction(\"Poke\")]\n    fn poke(&mut self, sim: &mut Sim) {{\n{body}\n    }}"
    ))
}

// ---- the compiler ----

/// Each place and range the whole draw takes: `place = random(n);` builds the statement's
/// bytes.
#[test]
fn a_draw_into_a_place_builds_the_statement_bytes() {
    for (decl, place, range) in [
        ("        let mut r: i16 = 1;\n", "r", "5"),
        ("", "temp[0]", "2"),
        ("", "temp[3]", "self.m"),
        ("", "temp[3]", "-(4)"),
        ("", "temp[3]", "temp[1]"),
        ("", "temp[7]", "me.attr[3]"),
        ("        let k: i16 = 3;\n", "temp[0]", "k"),
    ] {
        let tail = "        self.m = 1;";
        let stmt = tree(&format!(
            "{decl}        random(&mut {place}, {range});\n{tail}"
        ));
        let value = tree(&format!("{decl}        {place} = random({range});\n{tail}"));
        assert_eq!(
            compile_bytes(&stmt),
            compile_bytes(&value),
            "{place} {range}"
        );
    }
}

/// A place that can fault (a parameter past the frame's count, an attribute past the
/// object's) keeps the value's lowering: the Random Number node probes its destination before
/// it draws, the assignment stores after the draw, so a fault there would leave the random
/// stream where it was.
#[test]
fn a_draw_into_a_place_that_can_fault_keeps_its_fresh_local() {
    for place in ["self.n", "me.attr[3]", "stack_obj.attr[3]"] {
        let stmt = tree(&format!("        random(&mut {place}, 4);"));
        let value = tree(&format!("        {place} = random(4);"));
        assert_ne!(compile_bytes(&stmt), compile_bytes(&value), "{place}");
    }
    let unsafe_attr = |body: &str| tree(&format!("        unsafe {{\n{body}\n        }}"));
    assert_ne!(
        compile_bytes(&unsafe_attr(
            "            random(&mut stack_obj.attr[100], 10);"
        )),
        compile_bytes(&unsafe_attr(
            "            stack_obj.attr[100] = random(10);"
        ))
    );
    let with_param = |body: &str| {
        object(&format!(
            "    #[bhav(id = 4300, args = 1)]\n    fn work(&mut self, mut a: i16) {{\n{body}\n        self.m = a;\n    }}"
        ))
    };
    assert_ne!(
        compile_bytes(&with_param("        random(&mut a, 9);")),
        compile_bytes(&with_param("        a = random(9);"))
    );
    // A `let` that shadows the range's base reads the old binding.
    compile_bytes(&tree(
        "        unsafe {\n            let me = random(me.attr[0]);\n            temp[1] = me;\n        }",
    ));
}

/// A cell the Random Number node stores by its own rules (a motive, a personality or skill
/// word, object data) keeps the value's lowering: a draw into a fresh local, then an
/// assignment with the assignment's rules (a motive's clamp).
#[test]
fn a_draw_into_an_engine_cell_keeps_its_fresh_local() {
    for place in [
        "sim.motive.energy",
        "sim.personality.nice",
        "sim.skill.body",
    ] {
        let stmt = interaction(&format!("            random(&mut {place}, 200);"));
        let value = interaction(&format!("            {place} = random(200);"));
        assert_ne!(compile_bytes(&stmt), compile_bytes(&value), "{place}");
    }
    let stmt = tree("        random(&mut stack_obj.data[3], 4);");
    let value = tree("        stack_obj.data[3] = random(4);");
    assert_ne!(compile_bytes(&stmt), compile_bytes(&value));
}

/// `let x = random(n)` is `let x: i16;` and the draw into it, a pinned slot included.
#[test]
fn a_let_draw_builds_the_uninit_let_and_statement_bytes() {
    for (attr, ann) in [
        ("", ""),
        ("", ": i16"),
        ("#[slot(2)] ", ""),
        ("#[slot(2)] ", ": i16"),
    ] {
        let tail = "        self.m = r;";
        let stmt = tree(&format!(
            "        {attr}let r: i16;\n        random(&mut r, 6);\n{tail}"
        ));
        let value = tree(&format!("        {attr}let r{ann} = random(6);\n{tail}"));
        assert_eq!(compile_bytes(&stmt), compile_bytes(&value), "{attr}{ann}");
        let assigned = tree(&format!(
            "        {attr}let r: i16;\n        r = random(6);\n{tail}"
        ));
        assert_eq!(
            compile_bytes(&stmt),
            compile_bytes(&assigned),
            "{attr}{ann}"
        );
    }
}

/// `random` never fails: `random(..)?` and the draw as a condition are refused wherever they
/// stand, each at its own span.
#[test]
fn random_never_fails_so_try_and_tests_are_refused() {
    for body in [
        "        random(&mut temp[0], 3)?;",
        "        self.n = random(3)?;",
        "        let r = random(3)?;\n        self.m = r;",
        "        self.n += random(3)?;",
        "        self.n = 1 + random(3)?;",
        "        if random(3)? == 0 {\n            self.m = 1;\n        }",
        "        if random(&mut temp[0], 3) {\n            self.m = 1;\n        }",
        "        if !random(&mut temp[0], 3) {\n            return;\n        }",
        "        while random(&mut temp[0], 3) {\n            sleep(1);\n        }",
        "        let ok = random(&mut temp[0], 3);\n        self.m = 1;",
    ] {
        let err = try_compile(&tree(body)).expect_err(body);
        assert!(err.contains("'random' never fails"), "{body}\n{err}");
    }
}

/// The plain value form keeps compiling where the draw cannot go straight into the place: a
/// compound assignment, a larger expression, a computed or global range and a shadowed range
/// read a fresh local, as since v2.14.
#[test]
fn the_plain_value_form_draws_into_a_fresh_local_elsewhere() {
    for body in [
        "        self.n += random(3);",
        "        self.n = 1 + random(3);",
        "        if random(3) == 0 {\n            self.m = 1;\n        }",
        "        let r = 2;\n        let r = random(r);\n        self.m = r;",
        "        self.n = random(self.m + 1);",
        "        let r = random(self.m * 2);\n        self.m = r;",
    ] {
        compile_bytes(&tree(body));
    }
    // A computed range is not the statement's.
    assert_ne!(
        compile_bytes(&tree("        self.n = random(self.m + 1);")),
        compile_bytes(&tree(
            "        temp[0] = self.m + 1;\n        random(&mut self.n, temp[0]);"
        ))
    );
}

/// A user function named `random` is called, not drawn.
#[test]
fn a_user_random_shadows_the_draw() {
    let src = object(
        "    fn random(x: i16) -> i16 {\n        x + 1\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.n = random(4);\n        let r = random(5);\n        self.m = r;\n    }",
    );
    let bytes = compile_bytes(&src);
    let drawn =
        tree("        self.n = random(4);\n        let r = random(5);\n        self.m = r;");
    assert_ne!(bytes, compile_bytes(&drawn));
}

/// A range naming a constant or enum variant spelled like the binding does not read it.
#[test]
fn a_path_range_is_not_the_binding() {
    let src = format!(
        "enum Range {{ limit = 6 }}\n{}",
        tree("        let limit = random(Range::limit as i16);\n        self.m = limit;")
    );
    let stmt = format!(
        "enum Range {{ limit = 6 }}\n{}",
        tree(
            "        let limit: i16;\n        random(&mut limit, Range::limit as i16);\n        self.m = limit;"
        )
    );
    assert_eq!(compile_bytes(&src), compile_bytes(&stmt));
}

// ---- fmt ----

#[test]
fn the_value_form_is_formatted_as_written() {
    let src = format_v2_source(&tree(
        "        let r = random(6);\n        self.n = random(r);\n        temp[0] = random(2);\n        self.m = r;",
    ))
    .expect("fmt");
    assert!(is_v2_formatted(&src).expect("fmt"), "{src}");
    for line in [
        "        let r = random(6);\n",
        "        self.n = random(r);\n",
        "        temp[0] = random(2);\n",
    ] {
        assert!(src.contains(line), "{line}\n{src}");
    }
}

// ---- prefer_random_value ----

#[test]
fn prefer_random_value_is_registered_and_gated() {
    assert!(LINT_RULES.iter().any(|r| r.name == PREFER_RANDOM_VALUE));
    assert!(!is_advisory_rule(PREFER_RANDOM_VALUE));
}

/// Each whole statement draw is reported with its value form, which the fix writes with the
/// same bytes.
#[test]
fn a_statement_draw_is_written_as_a_value() {
    for (stmt, value) in [
        ("random(&mut temp[0], 7);", "temp[0] = random(7);"),
        ("random(&mut temp[1], self.m);", "temp[1] = random(self.m);"),
        ("random(& mut temp[0], 7);", "temp[0] = random(7);"),
        ("random(&mut temp[0], 7,);", "temp[0] = random(7);"),
        (
            "random(&mut temp[2], me.attr[2]);",
            "temp[2] = random(me.attr[2]);",
        ),
    ] {
        let src = tree(&format!("        {stmt}\n        self.m = 1;"));
        let found = of(&src, PREFER_RANDOM_VALUE);
        assert_eq!(found.len(), 1, "{stmt}\n{found:#?}");
        assert_eq!(found[0].suggestion.as_deref(), Some(value), "{found:#?}");
        let after = fixed(&src);
        assert!(after.contains(&format!("        {value}\n")), "{after}");
        assert_eq!(compile_bytes(&src), compile_bytes(&after), "{stmt}");
        assert!(of(&after, PREFER_RANDOM_VALUE).is_empty(), "{after}");
    }
}

/// The fix chains with `separate_let_init`: a `let x: i16;` just before its draw takes it.
#[test]
fn a_declared_draw_folds_into_its_let() {
    for attr in ["", "#[slot(1)] "] {
        let src = tree(&format!(
            "        {attr}let r: i16;\n        random(&mut r, 6);\n        self.m = r + self.n;"
        ));
        let after = fixed(&src);
        assert!(
            after.contains(&format!("        {attr}let r: i16 = random(6);\n")),
            "{after}"
        );
        assert_eq!(compile_bytes(&src), compile_bytes(&after), "{attr}");
        let left: Vec<_> = lint(&after)
            .into_iter()
            .filter(|d| !is_advisory_rule(d.rule))
            .collect();
        assert!(left.is_empty(), "{left:#?}\n{after}");
    }
}

#[test]
fn other_draws_are_not_reported() {
    for body in [
        // A comment would be lost.
        "        random(&mut self.n, /* odds */ 7);",
        // A computed range, and a cell the node stores by its own rules.
        "        random(&mut self.n, (self.m + 1));",
        "        random(&mut stack_obj.data[3], 4);",
        // A place that can fault.
        "        random(&mut self.n, 7);",
        "        random(&mut stack_obj.attr[3], me.attr[2]);",
    ] {
        let src = tree(body);
        compile_bytes(&src);
        assert!(of(&src, PREFER_RANDOM_VALUE).is_empty(), "{src}");
    }
    // A user `random` is not the draw.
    let src = object(
        "    fn random(x: &mut i16, n: i16) {\n        *x = n;\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        let mut r: i16 = 0;\n        random(&mut r, 6);\n        self.m = r;\n    }",
    );
    compile_bytes(&src);
    assert!(of(&src, PREFER_RANDOM_VALUE).is_empty(), "{src}");
}

// ---- the lift ----

/// Lifts the object `src` compiles to: every tree proven (strict: identical and the same
/// bytes), formatted, and clean of all but the advisory rules.
fn lift(src: &str, behavioral: bool) -> String {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
    assert!(report.compiled, "{}", report.source);
    let want = |c: &TreeCheck| {
        if behavioral {
            matches!(c, TreeCheck::Identical | TreeCheck::Equivalent)
        } else {
            matches!(c, TreeCheck::Identical)
        }
    };
    assert!(
        report.trees.iter().all(|t| want(&t.check)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    assert!(
        is_v2_formatted(&report.source).expect("fmt"),
        "{}",
        report.source
    );
    let lints: Vec<_> = lint(&report.source)
        .into_iter()
        .filter(|d| !is_advisory_rule(d.rule))
        .collect();
    assert!(lints.is_empty(), "{lints:#?}\n{}", report.source);
    let rebuilt = compile_bytes(&report.source);
    if !behavioral {
        assert_eq!(rebuilt, compile_bytes(src), "{}", report.source);
    }
    report.source
}

#[test]
fn the_lift_writes_draws_as_values() {
    let src = tree(
        "        self.n = random(7);\n        temp[2] = random(self.m);\n        let r = random(5);\n        self.m = r + temp[2];",
    );
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let start = lifted.find("#[bhav(id = 4300").expect("tree 4300");
        let work = &lifted[start..];
        assert!(!work.contains("random(&mut "), "{lifted}");
        assert_eq!(work.matches(" = random(").count(), 3, "{lifted}");
    }
}

/// A run of `let`s declared together, assigned in order with a draw among them, folds whole.
#[test]
fn the_lift_folds_a_run_of_lets_with_a_draw() {
    let src = tree(
        "        let a: i16;\n        let b: i16;\n        a = self.n;\n        random(&mut b, 3);\n        self.m = a + b;",
    );
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let start = lifted.find("#[bhav(id = 4300").expect("tree 4300");
        let work = &lifted[start..];
        assert!(!work.contains("random(&mut "), "{lifted}");
        assert!(
            work.lines()
                .any(|l| l.contains("let ") && l.contains(": i16 = random(3);")),
            "{lifted}"
        );
    }
}

// ---- review round 2 ----

/// The whole draw keeps the statement's own bookkeeping: a local that held `self` and takes a
/// draw is not treated as still holding it (nor the reverse), byte for byte.
#[test]
fn a_draw_into_a_saved_self_local_builds_the_statement_bytes() {
    let with = |draw: &str| {
        object(&format!(
            "    #[bhav(id = 4301)]\n    fn callee(&mut self) {{\n        self.m = 1;\n    }}\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n        let mut saved: i16 = self;\n        {draw}\n        stack_obj = saved;\n        self.callee();\n    }}"
        ))
    };
    assert_eq!(
        compile_bytes(&with("random(&mut saved, 2);")),
        compile_bytes(&with("saved = random(2);"))
    );
}

/// A range that needs a scratch word is the value's own lowering, not the statement's: a
/// negated local. `-3` is one literal word, and the statement's.
#[test]
fn ranges_with_scratch_keep_the_fresh_local() {
    assert_ne!(
        compile_bytes(&tree(
            "        let k: i16 = 3;\n        self.n = random(-k);"
        )),
        compile_bytes(&tree(
            "        let k: i16 = 3;\n        temp[0] = -k;\n        random(&mut self.n, temp[0]);"
        ))
    );
    assert_eq!(
        compile_bytes(&tree("        random(&mut temp[0], -3);")),
        compile_bytes(&tree("        temp[0] = random(-3);"))
    );
}

/// `x = random(n);` writes `x`, as `random(&mut x, n);` does, so a `defer` reading `x` is
/// fine.
#[test]
fn a_defer_reading_the_drawn_local_sees_it_written() {
    for draw in ["random(&mut a, 5);", "a = random(5);"] {
        let src = tree(&format!(
            "        let a: i16;\n        defer {{\n            self.m = a;\n        }}\n        {draw}"
        ));
        compile_bytes(&src);
        let reads: Vec<_> = lint(&src)
            .into_iter()
            .filter(|d| d.rule == "uninitialized_local_read")
            .collect();
        assert!(reads.is_empty(), "{draw}\n{reads:#?}");
    }
}

/// The draw into a statically zero range faults on every run: `unconditional_trap` reports
/// it, as it does a literal `/ 0`, `% 0` and a flag bit outside `0..=16`. A negative range is
/// read unsigned and draws.
#[test]
fn unconditional_traps_are_reported() {
    for body in [
        "        temp[0] = random(0);",
        "        random(&mut temp[0], 0);",
        "        self.n = self.m / 0;",
        "        self.n %= 0;",
        "        if self.m.has_bit(17) {\n            self.n = 1;\n        }",
        "        self.n.set_bit(-1);",
    ] {
        let src = tree(body);
        let found = of(&src, "unconditional_trap");
        assert_eq!(found.len(), 1, "{body}\n{found:#?}");
    }
    for body in [
        "        temp[0] = random(-3);",
        "        self.n = self.m / 2;",
        "        if self.m.has_bit(16) {\n            self.n = 1;\n        }",
        "        self.n.clear_bit(0);",
    ] {
        assert!(of(&tree(body), "unconditional_trap").is_empty(), "{body}");
    }
}

/// A raw `while random(..)` loop (the draw never branches false) lifts as a `loop` that draws
/// first; a strict lift builds the bytes again (a loop's head draw sends its dead false branch
/// out of the loop).
#[test]
fn a_while_random_loop_lifts_as_a_loop_that_draws_first() {
    let src = tree(
        "        raw {\n            while random(temp[0], 3) {\n                my.attr[0] += 1;\n                if my.attr[0] > 5 {\n                    return true;\n                }\n            }\n        }",
    );
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let start = lifted.find("#[bhav(id = 4300").expect("tree 4300");
        let work = &lifted[start..];
        assert!(!work.contains("raw {"), "{lifted}");
        assert!(!work.contains("while random"), "{lifted}");
        assert!(work.contains("loop {"), "{lifted}");
        assert!(
            work.contains("random(3)") || work.contains("random(&mut "),
            "{lifted}"
        );
        // Strict lifts keep the draw's false edge with the header flag; behavioral ones
        // leave the layout to the compiler.
        assert_eq!(work.contains("loop_draws = break"), !behavioral, "{lifted}");
    }
}

/// `loop_draws = break` sends a loop's leading draw's false branch to the loop's exit, as a
/// `while random(..)` loop builds it; without it the branch goes to the next node.
#[test]
fn loop_draws_break_builds_the_while_loop_bytes() {
    let body = "        loop {\n            random(&mut temp[0], 3);\n            self.n += 1;\n            if self.n > 5 {\n                return true;\n            }\n        }";
    let with_header = |attrs: &str| {
        object(&format!(
            "    #[bhav(id = 4300{attrs})]\n    fn work(&mut self) -> bool {{\n{body}\n    }}"
        ))
    };
    let raw_while = tree(
        "        raw {\n            while random(temp[0], 3) {\n                my.attr[0] += 1;\n                if my.attr[0] > 5 {\n                    return true;\n                }\n            }\n        }",
    );
    let flagged = compile_bytes(&with_header(", loop_draws = break"));
    let plain = compile_bytes(&with_header(""));
    assert_ne!(flagged, plain);
    // The raw `while` writes the same nodes (its fields differ only in the cell named).
    let lifted = lift(&raw_while, false);
    assert!(lifted.contains("loop_draws = break"), "{lifted}");
    assert_eq!(
        compile_bytes(&lifted),
        compile_bytes(&raw_while),
        "{lifted}"
    );
    let err = try_compile(&with_header(", loop_draws = next")).expect_err("only 'break'");
    assert!(err.contains("'loop_draws' takes 'break'"), "{err}");
}

/// A draw whose false edge goes somewhere else (only the original's data writes one) is dead
/// there: a strict lift pins it `dead_false` and builds the bytes again, with no `?`.
#[test]
fn a_draw_with_a_dead_false_edge_lifts_without_a_try() {
    let src = tree(
        "        raw {\n            if random(temp[0], 3) {\n                return true;\n            } else {\n                return error;\n            }\n        }",
    );
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let start = lifted.find("#[bhav(id = 4300").expect("tree 4300");
        let work = &lifted[start..];
        assert!(!work.contains("raw {"), "{lifted}");
        assert!(!work.contains(")?"), "{lifted}");
        assert!(work.contains("random(3)"), "{lifted}");
        if !behavioral {
            assert!(lifted.contains("dead_false"), "{lifted}");
        }
    }
}
