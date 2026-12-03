//! Integration tests for v2.25: the bottom-tested counted loop `for i in K..N do { .. }`
//! (and `K..=N`, `(K..N).rev()`, `(K..=N).rev()`), which lowers exactly as
//! `i = first; loop { ..; if !inc_lt(&mut i, bound) { break; } }`; the lint
//! `manual_counted_loop` that writes it, and the lift; and the statement draw's saved-`self`
//! bookkeeping.
//!
//! Every object, identifier and GUID (`0x7E25_xxxx`) here is synthetic.

use sims_antics::v2::decompile::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::v2::fmt::{format_v2_source, is_v2_formatted};
use sims_antics::v2::lint::{
    LINT_RULES, LintDiagnostic, LintInput, fix_v2_input, is_advisory_rule, lint_v2_source,
};
use sims_antics::v2::{PackResolverConfig, compile_v2_source};
use sims_formats::iff::Iff;

const MANUAL_COUNTED_LOOP: &str = "manual_counted_loop";

fn try_compile(src: &str) -> Result<Vec<u8>, String> {
    compile_v2_source("v2_25.antics", src, &PackResolverConfig::default())
        .map(|c| c.iff_bytes)
        .map_err(|e| e.to_string())
}

fn compile(src: &str) -> Vec<u8> {
    try_compile(src)
        .unwrap_or_else(|e| panic!("expected compile ok, got: {e}\n--- source ---\n{src}"))
}

fn compile_err(src: &str) -> String {
    match try_compile(src) {
        Ok(_) => panic!("expected a compile error\n--- source ---\n{src}"),
        Err(e) => e,
    }
}

/// An object with `members` in it.
fn object(members: &str) -> String {
    format!(
        "object \"Synth Loops\" {{\n    guid: 0x7E25_0001;\n    price: 10;\n    state n: i16 = 0;\n    state m: i16 = 0;\n{members}\n}}\n"
    )
}

/// `#[bhav(id = 4300, args = 1)] fn work(&mut self, mut a: i16)` running `body`.
fn tree(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300, args = 1)]\n    fn work(&mut self, mut a: i16) {{\n{body}\n    }}"
    ))
}

fn lints(src: &str) -> Vec<LintDiagnostic> {
    lint_v2_source(src, "v2_25.antics").expect("lint runs")
}

fn rule_hits(src: &str, rule: &str) -> usize {
    lints(src).iter().filter(|d| d.rule == rule).count()
}

fn fixed(src: &str) -> String {
    fix_v2_input(&LintInput {
        name: "v2_25.antics".to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    })
    .expect("fix runs")
    .fixed_source
}

// ---- the compiler ----

/// Each range form builds the bytes of the hand-written loop it means: the counter starts at the
/// range's first value, and the step compares against one past its last.
#[test]
fn each_range_builds_the_hand_written_loop() {
    for (range, first, step, bound) in [
        ("0..4", "0", "inc_lt", "4"),
        ("2..=5", "2", "inc_lt", "6"),
        ("-3..2", "-3", "inc_lt", "2"),
        ("(0..6).rev()", "5", "dec_gt", "-1"),
        ("(1..=5).rev()", "5", "dec_gt", "0"),
        ("(-2..=-1).rev()", "-1", "dec_gt", "-3"),
        ("7..8", "7", "inc_lt", "8"),
    ] {
        for (decl, counter) in [
            ("        let mut i: i16;\n", "i"),
            ("", "a"),
            ("", "temp[0]"),
            ("", "temp[3]"),
        ] {
            let body = "            self.m += 1;\n            self.n = self.m;";
            let tail = "        self.n += 2;";
            let sugar = tree(&format!(
                "{decl}        for {counter} in {range} do {{\n{body}\n        }}\n{tail}"
            ));
            let manual = tree(&format!(
                "{decl}        {counter} = {first};\n        loop {{\n{body}\n            if !{step}(&mut {counter}, {bound}) {{\n                break;\n            }}\n        }}\n{tail}"
            ));
            assert_eq!(compile(&sugar), compile(&manual), "{counter} in {range}");
        }
    }
}

/// The body may read the counter, `break` (leaving it at that pass's value), and nest loops
/// with their own `continue`; a label names the loop.
#[test]
fn reads_breaks_labels_and_nested_loops() {
    let sugar = tree(
        "        let mut i: i16;\n        'outer: for i in 1..10 do {\n            self.m = i;\n            if self.n == i {\n                break;\n            }\n            for _ in 0..3 {\n                if self.m > 2 {\n                    continue;\n                }\n                if self.n > 4 {\n                    break 'outer;\n                }\n            }\n        }\n        self.n = i;",
    );
    let manual = tree(
        "        let mut i: i16;\n        i = 1;\n        'outer: loop {\n            self.m = i;\n            if self.n == i {\n                break;\n            }\n            for _ in 0..3 {\n                if self.m > 2 {\n                    continue;\n                }\n                if self.n > 4 {\n                    break 'outer;\n                }\n            }\n            if !inc_lt(&mut i, 10) {\n                break;\n            }\n        }\n        self.n = i;",
    );
    assert_eq!(compile(&sugar), compile(&manual));
}

/// After the loop the counter holds one step past the last value, so a read there is of an
/// initialized local: `let i: i16;` then the loop is definite initialization.
#[test]
fn the_counter_is_initialized_after_the_loop() {
    let src = tree(
        "        let mut i: i16;\n        for i in (0..3).rev() do {\n            self.m += i;\n        }\n        self.n = i;",
    );
    compile(&src);
    let reads = rule_hits(&src, "uninitialized_local_read");
    assert_eq!(reads, 0, "{:?}", lints(&src));
}

/// What a counted `do` loop refuses, each with its own spanned error.
#[test]
fn the_compiler_refuses_what_a_do_loop_cannot_mean() {
    let local = "        let mut i: i16;\n";
    for (body, want) in [
        (
            format!("{local}        for i in 0..3 do {{\n            if self.n == 1 {{\n                continue;\n            }}\n            self.m = i;\n        }}"),
            "'continue' in a counted 'do' loop",
        ),
        (
            format!("{local}        'a: for i in 0..3 do {{\n            for _ in 0..2 {{\n                continue 'a;\n            }}\n        }}"),
            "'continue' in a counted 'do' loop",
        ),
        (
            format!("{local}        for i in 0..3 do {{\n            i = 2;\n        }}"),
            "writes its counter 'i'",
        ),
        (
            format!("{local}        for i in 0..3 do {{\n            i += 1;\n        }}"),
            "writes its counter 'i'",
        ),
        (
            "        for temp[1] in 0..3 do {\n            temp[1] = 2;\n        }".to_owned(),
            "frame word (temp[1])",
        ),
        (
            "        for a in 0..3 do {\n            random(&mut a, 2)?;\n        }".to_owned(),
            "writes its counter 'a'",
        ),
        (
            format!("{local}        for i in 0..self.n do {{\n            self.m = i;\n        }}"),
            "bounds are integer literals",
        ),
        (
            format!("{local}        for i in 3..3 do {{\n            self.m = i;\n        }}"),
            "is empty",
        ),
        (
            format!("{local}        for i in (4..=2).rev() do {{\n            self.m = i;\n        }}"),
            "is empty",
        ),
        (
            format!("{local}        for i in 0..=32767 do {{\n            self.m = i;\n        }}"),
            "past the end of i16",
        ),
        (
            format!("{local}        for i in (-32768..0).rev() do {{\n            self.m = i;\n        }}"),
            "past the end of i16",
        ),
        (
            "        for _ in 0..3 do {\n            self.m += 1;\n        }".to_owned(),
            "not '_'",
        ),
        (
            "        for i in 0..3 do {\n            self.m += 1;\n        }".to_owned(),
            "counts in an i16 local or parameter declared before it",
        ),
        (
            "        let mut b: bool;\n        for b in 0..3 do {\n            self.m += 1;\n        }".to_owned(),
            "counts in an i16 local or parameter declared before it",
        ),
        (
            format!("{local}        for i in 0..3 do {{\n            self.m = i;\n        }} else {{\n            self.n = 1;\n        }}"),
            "takes no 'else'",
        ),
        (
            "        for temp[0] in 0..3 {\n            self.m += 1;\n        }".to_owned(),
            "is the counted 'do' loop",
        ),
        (
            "        #[temp(2)]\n        for temp[0] in 0..3 do {\n            self.m += 1;\n        }".to_owned(),
            "names its counter itself",
        ),
    ] {
        let err = compile_err(&tree(&body));
        assert!(err.contains(want), "{body}\n{err}");
    }
}

/// Review round 1: the step is the builtin (a fn of the file by its name is refused), the
/// counter's word may not be written under another spelling, `temp[N]` is a real temp, and a
/// body that declares another binding of the counter's name says so.
#[test]
fn the_counter_and_step_cannot_be_reached_another_way() {
    let shadow = object(
        "    fn inc_lt(x: &mut i16, n: i16) -> bool {\n        return false;\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        let mut i: i16;\n        for i in 0..3 do {\n            self.n += i;\n        }\n    }",
    );
    let err = compile_err(&shadow);
    assert!(err.contains("steps with the builtin 'inc_lt'"), "{err}");
    let local = "        let mut i: i16;\n";
    for (body, want) in [
        (
            "        for temp[0] in 0..3 do {\n            temp[0 as i16] = -1;\n        }".to_owned(),
            "frame word (temp[0])",
        ),
        (
            "        let k: i16 = 0;\n        for temp[2] in 0..3 do {\n            temp[k] = -1;\n        }".to_owned(),
            "frame word (temp[2])",
        ),
        (
            "        for temp[1] in 0..3 do {\n            raw {\n                temp[1] := 0;\n            }\n        }".to_owned(),
            "raw",
        ),
        (
            "        #[slot(0)] let mut i: i16;\n        for i in 0..3 do {\n            local[0] = -1;\n        }".to_owned(),
            "frame word (local[0])",
        ),
        (
            "        for a in 0..3 do {\n            param[0] = -1;\n        }".to_owned(),
            "frame word (param[0])",
        ),
        (
            "        for temp[3] in 0..3 do {\n            #[temp(3)]\n            for k in 0..2 {\n                self.m = k;\n            }\n        }".to_owned(),
            "frame word (temp[3])",
        ),
        (
            format!("{local}        for i in 0..3 do {{\n            if self.n != 0 {{\n                let i = 7;\n                self.n = i;\n            }}\n        }}"),
            "declares another 'i'",
        ),
        (
            "        for temp[8] in 0..3 do {\n            self.m += 1;\n        }".to_owned(),
            "out of range",
        ),
    ] {
        let err = compile_err(&tree(&body));
        assert!(err.contains(want), "{body}\n{err}");
    }
    // A different literal word, and another unpinned local, are not the counter.
    compile(&tree(
        "        let mut j: i16;\n        #[slot(1)] let mut i: i16;\n        for i in 0..3 do {\n            local[2] = i;\n            j = i;\n            temp[0] = j;\n        }",
    ));
    compile(&tree(
        "        for temp[0] in 0..3 do {\n            temp[1] = temp[0];\n        }",
    ));
}

/// Review round 2: what only the emitted code shows (an inlined helper, a builtin staging
/// its operands in temps, a helper's `raw`) is checked as `#[temp(N)] for` checks it, and a
/// `defer` of the body's own scope, which would run after the step, is refused (one in an
/// `if` runs before it).
#[test]
fn the_emitted_body_never_writes_the_counter() {
    let helpers = "    fn clobber(&mut self) {\n        temp[0] = 9;\n    }\n\n    fn raw_clobber(&mut self) {\n        raw {\n            temp[0] := 9;\n        }\n    }\n\n    fn lclob(&mut self) {\n        local[0] = 9;\n    }\n\n    fn reads(&mut self, k: i16) {\n        self.m = k;\n    }\n\n";
    let with = |body: &str| {
        object(&format!(
            "{helpers}    #[bhav(id = 4300, args = 1)]\n    fn work(&mut self, mut a: i16) {{\n{body}\n    }}"
        ))
    };
    for (body, want) in [
        (
            "        for temp[0] in 0..3 do {\n            self.n = job_data(1, 2, 3);\n        }",
            "writes its counter 'temp[0]'",
        ),
        (
            "        for temp[0] in 0..3 do {\n            self.clobber();\n        }",
            "writes its counter 'temp[0]'",
        ),
        (
            "        for temp[0] in 0..3 do {\n            self.raw_clobber();\n        }",
            "contains 'raw",
        ),
        (
            "        #[slot(0)] let mut i: i16;\n        for i in 0..3 do {\n            self.lclob();\n        }",
            "writes its counter 'local[0]'",
        ),
        (
            "        let mut i: i16;\n        for i in 0..3 do {\n            defer {\n                self.n += i;\n            }\n            self.m += 1;\n        }",
            "would run after the step",
        ),
    ] {
        let err = compile_err(&with(body));
        assert!(err.contains(want), "{body}\n{err}");
    }
    // Reads through a helper, and a `defer` in a nested block (it runs before the step).
    for body in [
        "        #[slot(0)] let mut i: i16;\n        for i in 0..3 do {\n            self.reads(i);\n        }",
        "        for temp[1] in 0..3 do {\n            self.reads(temp[1]);\n        }",
        "        let mut i: i16;\n        for i in 0..3 do {\n            if self.m == 0 {\n                defer {\n                    self.n += i;\n                }\n                self.m += 1;\n            }\n        }",
    ] {
        compile(&with(body));
    }
}

/// The lint checks the shadowing of its own step only.
#[test]
fn the_lint_checks_only_its_steps_name() {
    let src = object(
        "    fn dec_gt(x: &mut i16, n: i16) -> bool {\n        return false;\n    }\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {\n        let mut i: i16;\n        i = 0;\n        loop {\n            self.n += i;\n            if !inc_lt(&mut i, 3) {\n                break;\n            }\n        }\n        self.m = 1;\n    }",
    );
    assert_eq!(rule_hits(&src, MANUAL_COUNTED_LOOP), 1, "{src}");
    let shadowed = src.replace("fn dec_gt", "fn inc_lt");
    assert_eq!(rule_hits(&shadowed, MANUAL_COUNTED_LOOP), 0, "{shadowed}");
}

/// The head-tested `for` is untouched: `for _ in 0..n { .. }` builds
/// what it did, a test before the first pass, and is no counted loop for the lint.
#[test]
fn the_head_tested_for_is_untouched() {
    for header in ["for _ in 0..3", "for k in 0..self.n"] {
        let src = tree(&format!(
            "        {header} {{\n            self.m += 1;\n        }}"
        ));
        compile(&src);
        assert_eq!(rule_hits(&src, MANUAL_COUNTED_LOOP), 0, "{header}");
    }
    // `for k in 0..3` counts in a fresh local and tests first: not the `do` loop's bytes.
    let head = tree(
        "        let mut i: i16;\n        for k in 0..3 {\n            self.m = k;\n        }",
    );
    let bottom = tree(
        "        let mut i: i16;\n        for i in 0..3 do {\n            self.m = i;\n        }",
    );
    assert_ne!(compile(&head), compile(&bottom));
}

// ---- fmt ----

/// `fmt` lays the `do` loop out as any loop, and keeps the header's spelling.
#[test]
fn fmt_keeps_the_do_loop() {
    let src = format_v2_source(&tree(
        "        let mut i: i16;\n        'o:   for   i in (1..=5).rev()   do{\n self.m = i;\n   }\n        for temp[2] in -2..2 do {\n            self.n = temp[2];\n        }",
    ))
    .expect("fmt");
    assert!(is_v2_formatted(&src).expect("fmt"), "{src}");
    assert!(
        src.contains(
            "        'o: for i in (1..=5).rev() do {\n            self.m = i;\n        }\n"
        ),
        "{src}"
    );
    assert!(src.contains("        for temp[2] in -2..2 do {\n"), "{src}");
    compile(&src);
}

// ---- the lint ----

#[test]
fn the_rule_is_registered_and_gated() {
    assert!(LINT_RULES.iter().any(|r| r.name == MANUAL_COUNTED_LOOP));
    assert!(!is_advisory_rule(MANUAL_COUNTED_LOOP));
}

/// Each hand-written counted loop the lint finds, and the loop its fix writes: the same bytes,
/// and a clean lint after.
#[test]
fn the_lint_writes_each_hand_written_loop() {
    for (decl, manual, want) in [
        (
            "        let mut i: i16;\n",
            "        i = 0;\n        loop {\n            self.m += i;\n            if !inc_lt(&mut i, 4) {\n                break;\n            }\n        }",
            "        for i in 0..4 do {\n            self.m += i;\n        }",
        ),
        (
            "",
            "        temp[1] = 5;\n        loop {\n            self.m += temp[1];\n            if !dec_gt(&mut temp[1], 0) {\n                break;\n            }\n        }",
            "        for temp[1] in (1..=5).rev() do {\n            self.m += temp[1];\n        }",
        ),
        (
            "",
            "        a = -3;\n        'scan: loop {\n            if self.n == a {\n                break 'scan;\n            }\n            if !inc_lt(&mut a, 2) {\n                break 'scan;\n            }\n        }",
            "        'scan: for a in -3..2 do {\n            if self.n == a {\n                break 'scan;\n            }\n        }",
        ),
        (
            "",
            "        a = 0;\n        loop {\n            if !dec_gt(&mut a, -3) {\n                break;\n            }\n        }",
            "        for a in (-2..=0).rev() do {}",
        ),
    ] {
        let tail = "\n        self.n = 1;";
        let src = tree(&format!("{decl}{manual}{tail}"));
        assert_eq!(rule_hits(&src, MANUAL_COUNTED_LOOP), 1, "{src}");
        let out = fixed(&src);
        assert!(out.contains(want), "{out}");
        assert_eq!(compile(&out), compile(&src), "{out}");
        assert_eq!(rule_hits(&out, MANUAL_COUNTED_LOOP), 0, "{out}");
    }
}

/// A counter started by its own `let` keeps the declaration (an untyped one gains `: i16`); a
/// separate `let` then `i = K;` (which `separate_let_init` folds) ends at the same loop.
#[test]
fn the_lint_keeps_the_counters_let() {
    let body = "        loop {\n            self.m += i;\n            if !inc_lt(&mut i, 4) {\n                break;\n            }\n        }\n        self.n = i;";
    let want = "        let mut i: i16;\n        for i in 1..4 do {\n            self.m += i;\n        }\n        self.n = i;";
    for (start, want) in [
        ("        let mut i: i16 = 1;\n", want.to_owned()),
        ("        let mut i: i16;\n        i = 1;\n", want.to_owned()),
        (
            "        let i: i16 = 1;\n",
            want.replace("let mut i", "let i"),
        ),
        ("        let i = 1;\n", want.replace("let mut i", "let i")),
        ("        let mut i = 1;\n", want.to_owned()),
    ] {
        let src = tree(&format!("{start}{body}"));
        let out = fixed(&src);
        assert!(out.contains(&want), "{out}");
        assert_eq!(compile(&out), compile(&src), "{out}");
        let left: Vec<_> = lints(&out)
            .into_iter()
            .filter(|d| !is_advisory_rule(d.rule))
            .collect();
        assert!(left.is_empty(), "{left:#?}\n{out}");
    }
}

/// Other rules read a `do` loop as the statements it means: its first node is the counter's
/// start, so `!(a == b)` before one still flips quietly (`negated_comparison`), as before the
/// hand-written loop.
#[test]
fn other_rules_see_the_do_loops_first_node() {
    let with = |then: &str| {
        tree(&format!(
            "        if !(self.n == 0) {{\n{then}\n        }} else {{\n            temp[1] = 2;\n        }}\n        self.m = 1;"
        ))
    };
    let sugar =
        with("            for temp[0] in 0..3 do {\n                self.m += 1;\n            }");
    let manual = with(
        "            temp[0] = 0;\n            loop {\n                self.m += 1;\n                if !inc_lt(&mut temp[0], 3) {\n                    break;\n                }\n            }",
    );
    assert_eq!(compile(&sugar), compile(&manual));
    assert_eq!(rule_hits(&manual, "negated_comparison"), 1, "{manual}");
    assert_eq!(rule_hits(&sugar, "negated_comparison"), 1, "{sugar}");
}

/// What the lint leaves: a loop that does not run its first pass on the literal start, a
/// computed bound, a step not last, a body that writes the counter, a `continue`, an empty
/// range, an attribute counter, a comment, and a shadowing `inc_lt`.
#[test]
fn the_lint_leaves_what_is_not_a_counted_loop() {
    let decl = "        let mut i: i16;\n        let k: i16 = 4;\n";
    let lp = |init: &str, body: &str, step: &str| {
        tree(&format!(
            "{decl}        {init}\n        loop {{\n{body}            if !{step} {{\n                break;\n            }}\n        }}"
        ))
    };
    let body = "            self.m += i;\n";
    for src in [
        lp("i = k;", body, "inc_lt(&mut i, 4)"),
        lp("i = 0;", body, "inc_lt(&mut i, k)"),
        lp("i = 4;", body, "inc_lt(&mut i, 4)"),
        lp("i = 0;", body, "dec_gt(&mut i, 0)"),
        lp("i = 0;", "            i += 1;\n", "inc_lt(&mut i, 4)"),
        lp(
            "i = 0;",
            "            if self.n == 1 {\n                continue;\n            }\n",
            "inc_lt(&mut i, 4)",
        ),
        lp("self.n = 0;", body, "inc_lt(&mut self.n, 4)"),
        lp(
            "i = 0;",
            "            // the scan\n            self.m += i;\n",
            "inc_lt(&mut i, 4)",
        ),
        lp("i = 0;", body, "inc_lt(&mut temp[0], 4)"),
        tree(&format!(
            "{decl}        i = 0;\n        loop {{\n            if !inc_lt(&mut i, 4) {{\n                break;\n            }}\n            self.m += i;\n        }}"
        )),
    ] {
        assert_eq!(rule_hits(&src, MANUAL_COUNTED_LOOP), 0, "{src}");
    }
}

// ---- the lift ----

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
    let left: Vec<_> = lints(&report.source)
        .into_iter()
        .filter(|d| !is_advisory_rule(d.rule))
        .collect();
    assert!(left.is_empty(), "{left:#?}\n{}", report.source);
    let rebuilt = compile(&report.source);
    if !behavioral {
        assert_eq!(rebuilt, compile(src), "{}", report.source);
    }
    report.source
}

/// Both lift modes write the hand-written counted loops of a tree as `do` loops: up and down,
/// in a temp and in a parameter word.
#[test]
fn the_lift_writes_counted_loops() {
    let src = tree(
        "        temp[0] = 0;\n        loop {\n            self.m += temp[0];\n            if !inc_lt(&mut temp[0], 3) {\n                break;\n            }\n        }\n        a = 5;\n        loop {\n            self.n += a;\n            if !dec_gt(&mut a, 0) {\n                break;\n            }\n        }\n        self.m = 1;",
    );
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let start = lifted.find("#[bhav(id = 4300").expect("tree 4300");
        let work = &lifted[start..];
        assert!(
            !work.contains("inc_lt(") && !work.contains("dec_gt("),
            "{lifted}"
        );
        assert_eq!(work.matches(" do {").count(), 2, "{lifted}");
        assert!(work.contains("in 0..3 do {"), "{lifted}");
        assert!(work.contains("in (1..=5).rev() do {"), "{lifted}");
    }
}

// ---- the saved-`self` bookkeeping of a draw ----

/// A word that held `self` and then takes a draw holds a number, as after `x = 7;`: after
/// `stack_obj = x;` the cursor has moved, so `self.callee()` in a tree without an explicit
/// cursor is refused, exactly as after the plain overwrite. Before v2.25 the draw left the word
/// marked as holding `self`, and the call compiled to `stack_obj`. Each in-place writer: both
/// draws, `inc_lt` and `dec_gt`.
#[test]
fn a_draw_into_a_saved_self_local_forgets_it_held_self() {
    for (decl, x) in [("        let mut x: i16 = self;\n", "x")] {
        let with = |write: &str| {
            object(&format!(
                "    #[bhav(id = 4301)]\n    fn callee(&mut self, actor: Sim) {{\n        self.m = 1;\n    }}\n\n    #[bhav(id = 4300)]\n    fn work(&mut self, actor: Sim) {{\n{decl}        {write}\n        stack_obj = {x};\n        self.callee(actor);\n    }}"
            ))
        };
        compile(&with(&format!("{x} = self;")));
        let overwritten = compile_err(&with(&format!("{x} = 7;")));
        assert!(
            overwritten.contains("after 'stack_obj' moved"),
            "{overwritten}"
        );
        for draw in [
            format!("random(&mut {x}, 2)?;"),
            format!("{x} = random(2)?;"),
            format!("inc_lt(&mut {x}, 9);"),
            format!("dec_gt(&mut {x}, 0);"),
        ] {
            assert_eq!(compile_err(&with(&draw)), overwritten, "{draw}");
        }
    }
}
