//! Integration tests for v2.24: the whole draw of the Random Number primitive,
//! `place = random(n)?;` and `let x = random(n)?;`, which lowers exactly as
//! `random(&mut place, n)?;`, the lint `prefer_random_value` that writes it, and the lift. The
//! plain value `random(n)` keeps its v2.14 lowering (a fresh local, then an assignment).
//!
//! Every object, identifier and GUID (`0x7E24_xxxx`) here is synthetic.

use sims_antics::v2::decompile::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::v2::fmt::{format_v2_source, is_v2_formatted};
use sims_antics::v2::lint::{
    LINT_RULES, LintDiagnostic, LintInput, fix_v2_input, is_advisory_rule, lint_v2_source,
};
use sims_antics::v2::{PackResolverConfig, compile_v2_source};
use sims_formats::iff::Iff;

const PREFER_RANDOM_VALUE: &str = "prefer_random_value";

fn try_compile(src: &str) -> Result<Vec<u8>, String> {
    compile_v2_source("v2_24.antics", src, &PackResolverConfig::default())
        .map(|c| c.iff_bytes)
        .map_err(|e| e.to_string())
}

fn compile(src: &str) -> Vec<u8> {
    try_compile(src)
        .unwrap_or_else(|e| panic!("expected compile ok, got: {e}\n--- source ---\n{src}"))
}

/// An object with `members` in it.
fn object(members: &str) -> String {
    format!(
        "object \"Synth Draws\" {{\n    guid: 0x7E24_0001;\n    price: 10;\n    state n: i16 = 0;\n    state m: i16 = 0;\n{members}\n}}\n"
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
        "    interaction \"Poke\" {{\n        run(&mut self, sim) {{\n{body}\n        }}\n    }}"
    ))
}

// ---- the compiler ----

/// Each place and range the whole draw takes: `place = random(n)?;` builds the statement's
/// bytes.
#[test]
fn a_draw_into_a_place_builds_the_statement_bytes() {
    for (decl, place, range) in [
        ("        let mut r: i16 = 1;\n", "r", "5"),
        ("", "temp[0]", "2"),
        ("", "temp[3]", "self.m"),
        ("", "temp[3]", "-(4)"),
        ("", "temp[3]", "temp[1]"),
        ("", "self.n", "7"),
        ("", "me.attr[3]", "self.m as i16"),
        ("", "stack_obj.attr[3]", "4"),
        ("        let k: i16 = 3;\n", "temp[0]", "k"),
    ] {
        let tail = "        self.m = 1;";
        let stmt = tree(&format!(
            "{decl}        random(&mut {place}, {range})?;\n{tail}"
        ));
        let value = tree(&format!(
            "{decl}        {place} = random({range})?;\n{tail}"
        ));
        assert_eq!(compile(&stmt), compile(&value), "{place} {range}");
    }
    // A parameter word.
    let with_param = |body: &str| {
        object(&format!(
            "    #[bhav(id = 4300, args = 1)]\n    fn work(&mut self, mut a: i16) {{\n{body}\n        self.m = a;\n    }}"
        ))
    };
    assert_eq!(
        compile(&with_param("        random(&mut a, 9)?;")),
        compile(&with_param("        a = random(9)?;"))
    );
}

/// The plain value `place = random(n);` is the v2.14 draw into a fresh local, then an
/// assignment, wherever it stands: its bytes, its frame and an assignment's rules (a motive's
/// clamp) are kept. (The `$Local:N` tests in `v2_lint/locals.rs` pin the frame of
/// `let x = random(n);`.)
#[test]
fn the_plain_value_keeps_its_fresh_local() {
    for place in ["temp[0]", "self.n"] {
        let stmt = tree(&format!(
            "        random(&mut {place}, 7);\n        self.m = 1;"
        ));
        let value = tree(&format!(
            "        {place} = random(7);\n        self.m = 1;"
        ));
        assert_ne!(compile(&stmt), compile(&value), "{place}");
    }
    // A motive keeps the assignment's clamp: the draw does not store there itself.
    let stmt = interaction("            random(&mut sim.motive.energy, 200);");
    let value = interaction("            sim.motive.energy = random(200);");
    assert_ne!(compile(&stmt), compile(&value));
}

/// A cell the Random Number node stores by its own rules (a motive, a personality or skill
/// word, object data) keeps the statement: `place = random(n)?;` there is refused.
#[test]
fn a_draw_into_an_engine_cell_is_refused() {
    for place in [
        "sim.motive.energy",
        "sim.personality.nice",
        "sim.skill.body",
    ] {
        compile(&interaction(&format!(
            "            random(&mut {place}, 10)?;"
        )));
        let err = try_compile(&interaction(&format!("            {place} = random(10)?;")))
            .expect_err(place);
        assert!(
            err.contains("draws into the place itself"),
            "{place}\n{err}"
        );
    }
    let err = try_compile(&tree("        stack_obj.data[3] = random(4)?;")).expect_err("data");
    assert!(err.contains("draws into the place itself"), "{err}");
}

/// `let x = random(n)?` is `let x: i16;` and the draw into it, a pinned slot included.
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
            "        {attr}let r: i16;\n        random(&mut r, 6)?;\n{tail}"
        ));
        let value = tree(&format!("        {attr}let r{ann} = random(6)?;\n{tail}"));
        assert_eq!(compile(&stmt), compile(&value), "{attr}{ann}");
        let assigned = tree(&format!(
            "        {attr}let r: i16;\n        r = random(6)?;\n{tail}"
        ));
        assert_eq!(compile(&stmt), compile(&assigned), "{attr}{ann}");
    }
}

/// `random(n)?` is a whole draw: a compound assignment or a larger expression refuses it,
/// each at its own span.
#[test]
fn random_try_outside_a_whole_draw_is_refused() {
    for (body, want) in [
        ("        self.n += random(3)?;", "compound assignment"),
        ("        self.n = 1 + random(3)?;", "'?' in an expression"),
        (
            "        let r = random(3)? + 1;\n        self.m = r;",
            "'?' in an expression",
        ),
        (
            "        if random(3)? == 0 {\n            self.m = 1;\n        }",
            "'?' in an expression",
        ),
        (
            "        let r = 2;\n        let r = random(r)?;\n        self.m = r;",
            "shadows",
        ),
        (
            "        let r: bool = random(2)?;\n        self.m = 1;",
            "writes an i16",
        ),
        // A computed range needs a scratch word or more nodes: the statement takes it.
        ("        self.n = random(self.m + 1)?;", "takes a literal"),
        (
            "        self.n = random(if self.m == 0 { 3 } else { 5 })?;",
            "takes a literal",
        ),
        (
            "        let r = random(self.m * 2)?;\n        self.m = r;",
            "takes a literal",
        ),
        // A global range may turn the draw onto itself.
        ("        self.n = random(global[3])?;", "takes a literal"),
    ] {
        let err = try_compile(&tree(body)).expect_err(body);
        assert!(err.contains(want), "{body}\n{err}");
    }
}

/// The plain value form keeps compiling where the draw cannot go straight into the place: a
/// compound assignment, a larger expression and a shadowed range read a fresh local, as since
/// v2.14.
#[test]
fn the_plain_value_form_still_draws_into_a_fresh_local_elsewhere() {
    for body in [
        "        self.n = random(3);",
        "        let r = random(3);\n        self.m = r;",
        "        self.n += random(3);",
        "        self.n = 1 + random(3);",
        "        if random(3) == 0 {\n            self.m = 1;\n        }",
        "        let r = 2;\n        let r = random(r);\n        self.m = r;",
    ] {
        compile(&tree(body));
    }
}

/// A user function named `random` is called, not drawn.
#[test]
fn a_user_random_shadows_the_draw() {
    let src = object(
        "    fn random(x: i16) -> i16 {\n        x + 1\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        self.n = random(4);\n        let r = random(5);\n        self.m = r;\n    }",
    );
    let bytes = compile(&src);
    let drawn =
        tree("        self.n = random(4);\n        let r = random(5);\n        self.m = r;");
    assert_ne!(bytes, compile(&drawn));
}

/// A range naming a constant or enum variant spelled like the binding does not read it.
#[test]
fn a_path_range_is_not_the_binding() {
    let src = format!(
        "enum Range {{ limit = 6 }}\n{}",
        tree("        let limit = random(Range::limit as i16)?;\n        self.m = limit;")
    );
    let stmt = format!(
        "enum Range {{ limit = 6 }}\n{}",
        tree(
            "        let limit: i16;\n        random(&mut limit, Range::limit as i16)?;\n        self.m = limit;"
        )
    );
    assert_eq!(compile(&src), compile(&stmt));
}

// ---- fmt ----

#[test]
fn the_value_form_is_formatted_as_written() {
    let src = format_v2_source(&tree(
        "        let r = random(6)?;\n        self.n = random(r)?;\n        temp[0] = random(2);\n        self.m = r;",
    ))
    .expect("fmt");
    assert!(is_v2_formatted(&src).expect("fmt"), "{src}");
    for line in [
        "        let r = random(6)?;\n",
        "        self.n = random(r)?;\n",
        "        temp[0] = random(2);\n",
    ] {
        assert!(src.contains(line), "{line}\n{src}");
    }
}

// ---- prefer_random_value ----

fn lint(src: &str) -> Vec<LintDiagnostic> {
    lint_v2_source(src, "v2_24.antics").unwrap_or_else(|e| panic!("lint: {e}\n{src}"))
}

fn of_rule(src: &str, rule: &str) -> Vec<LintDiagnostic> {
    lint(src).into_iter().filter(|d| d.rule == rule).collect()
}

/// `lint --fix` on `src`.
fn fixed(src: &str) -> String {
    let input = LintInput {
        name: "v2_24.antics".to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    };
    fix_v2_input(&input).expect("fix").fixed_source
}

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
        ("random(&mut self.n, 7)?;", "self.n = random(7)?;"),
        (
            "random(&mut temp[1], self.m)?;",
            "temp[1] = random(self.m)?;",
        ),
        ("random(& mut self.n, 7)?;", "self.n = random(7)?;"),
        ("random(&mut self.n, 7,)?;", "self.n = random(7)?;"),
        (
            "random(&mut stack_obj.attr[3], me.attr[2])?;",
            "stack_obj.attr[3] = random(me.attr[2])?;",
        ),
    ] {
        let src = tree(&format!("        {stmt}\n        self.m = 1;"));
        let found = of_rule(&src, PREFER_RANDOM_VALUE);
        assert_eq!(found.len(), 1, "{stmt}\n{found:#?}");
        assert_eq!(found[0].suggestion.as_deref(), Some(value), "{found:#?}");
        let after = fixed(&src);
        assert!(after.contains(&format!("        {value}\n")), "{after}");
        assert_eq!(compile(&src), compile(&after), "{stmt}");
        assert!(of_rule(&after, PREFER_RANDOM_VALUE).is_empty(), "{after}");
    }
}

/// The fix chains with `separate_let_init`: a `let x: i16;` just before its draw takes it.
#[test]
fn a_declared_draw_folds_into_its_let() {
    for attr in ["", "#[slot(1)] "] {
        let src = tree(&format!(
            "        {attr}let r: i16;\n        random(&mut r, 6)?;\n        self.m = r + self.n;"
        ));
        let after = fixed(&src);
        assert!(
            after.contains(&format!("        {attr}let r: i16 = random(6)?;\n")),
            "{after}"
        );
        assert_eq!(compile(&src), compile(&after), "{attr}");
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
        // A test of the draw's exit, not a statement.
        "        if random(&mut temp[0], 3) {\n            self.m = 1;\n        }",
        "        while random(&mut temp[0], 3) {\n            sleep(1);\n        }",
        // A comment would be lost.
        "        random(&mut self.n, /* odds */ 7)?;",
        // Without `?`, `place = random(n);` is the plain value, with its fresh local.
        "        random(&mut self.n, 7);",
        // A computed range, and a cell the node stores by its own rules.
        "        random(&mut self.n, (self.m + 1))?;",
        "        random(&mut stack_obj.data[3], 4)?;",
    ] {
        let src = tree(body);
        compile(&src);
        assert!(of_rule(&src, PREFER_RANDOM_VALUE).is_empty(), "{src}");
    }
    // A user `random` is not the draw.
    let src = object(
        "    fn random(x: &mut i16, n: i16) {\n        *x = n;\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        let mut r: i16 = 0;\n        random(&mut r, 6);\n        self.m = r;\n    }",
    );
    compile(&src);
    assert!(of_rule(&src, PREFER_RANDOM_VALUE).is_empty(), "{src}");
}

// ---- the lift ----

/// Lifts the object `src` compiles to: every tree proven (strict: identical and the same
/// bytes), formatted, and clean of all but the advisory rules.
fn lift(src: &str, behavioral: bool) -> String {
    let iff = Iff::parse(compile(src)).expect("parse IFF");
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
    let rebuilt = compile(&report.source);
    if !behavioral {
        assert_eq!(rebuilt, compile(src), "{}", report.source);
    }
    report.source
}

#[test]
fn the_lift_writes_draws_as_values() {
    let src = tree(
        "        self.n = random(7)?;\n        temp[2] = random(self.m)?;\n        let r = random(5)?;\n        self.m = r + temp[2];",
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
        "        let a: i16;\n        let b: i16;\n        a = self.n;\n        random(&mut b, 3)?;\n        self.m = a + b;",
    );
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let start = lifted.find("#[bhav(id = 4300").expect("tree 4300");
        let work = &lifted[start..];
        assert!(!work.contains("random(&mut "), "{lifted}");
        assert!(
            work.lines()
                .any(|l| l.contains("let ") && l.contains(": i16 = random(3)?;")),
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
        compile(&with("random(&mut saved, 2)?;")),
        compile(&with("saved = random(2)?;"))
    );
}

/// A range that needs a scratch word or a cursor switch is the statement's: a negated local,
/// and a word of a local that shadows `me`.
#[test]
fn ranges_with_scratch_or_a_shadowed_object_are_refused() {
    for body in [
        "        let k: i16 = 3;\n        self.n = random(-k)?;",
        "        let k: i16 = 3;\n        let r = random(-k)?;\n        self.m = r;",
    ] {
        let err = try_compile(&tree(body)).expect_err(body);
        assert!(err.contains("takes a literal"), "{body}\n{err}");
    }
    // `-3` is one literal word.
    assert_eq!(
        compile(&tree("        random(&mut temp[0], -3)?;")),
        compile(&tree("        temp[0] = random(-3)?;"))
    );
}

/// `x = random(n)?;` writes `x` before its `?` can exit, as `random(&mut x, n)?;` does, so a
/// `defer` reading `x` is fine.
#[test]
fn a_defer_reading_the_drawn_local_sees_it_written() {
    for draw in ["random(&mut a, 5)?;", "a = random(5)?;"] {
        let src = tree(&format!(
            "        let a: i16;\n        defer {{\n            self.m = a;\n        }}\n        {draw}"
        ));
        compile(&src);
        let reads: Vec<_> = lint(&src)
            .into_iter()
            .filter(|d| d.rule == "uninitialized_local_read")
            .collect();
        assert!(reads.is_empty(), "{draw}\n{reads:#?}");
    }
}

/// The whole draw writes a plain `i16`: an engine bitflags type is refused.
#[test]
fn a_draw_into_a_bitflags_local_is_refused() {
    let src = format!(
        "use std::flags::Expansions;\n{}",
        tree("        let a: Expansions = random(5)?;\n        self.m = 1;")
    );
    let err = try_compile(&src).expect_err("bitflags");
    assert!(err.contains("writes an i16"), "{err}");
}
