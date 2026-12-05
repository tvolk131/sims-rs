//! Integration tests for v2.25: the lint `manual_range_loop` (and the lift) writing a counter
//! that only counts hand-written bottom-tested loops,
//! `i = K; loop { ..; if !inc_lt(&mut i, N) { break; } }`, as the range loop
//! `for i in K..N { .. }` (which a literal range that runs lowers to, bottom-tested), or
//! `#[temp(N)] for i in K..N { .. }` for a `temp[N]` counter; and the statement draw's
//! saved-`self` bookkeeping.
//!
//! Every object, identifier and GUID (`0x7E25_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, try_compile};
use sims_antics::v2::PackResolverConfig;
use sims_antics::v2::decompile::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::v2::fmt::is_v2_formatted;
use sims_antics::v2::lint::{
    LINT_RULES, LintDiagnostic, LintInput, fix_v2_input, is_advisory_rule, lint_v2_source,
};
use sims_formats::iff::Iff;

const MANUAL_RANGE_LOOP: &str = "manual_range_loop";

fn compile_err(src: &str) -> String {
    match try_compile(src) {
        Ok(_) => panic!("expected a compile error\n--- source ---\n{src}"),
        Err(e) => e,
    }
}

/// An object with `members` in it.
fn object(members: &str) -> String {
    format!(
        "struct SynthLoops {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthLoops {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthLoops {{\n    const NAME: &str = \"Synth Loops\";\n    const GUID: u32 = 0x7E25_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthLoops {{\n{members}\n}}\n"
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

/// A hand-written bottom-tested loop: `counter = first;` then the body and the step last.
fn manual(counter: &str, first: &str, body: &str, step: &str, bound: &str) -> String {
    format!(
        "        {counter} = {first};\n        loop {{\n{body}            if !{step}(&mut {counter}, {bound}) {{\n                break;\n            }}\n        }}\n"
    )
}

// ---- the compiler ----

/// Each literal range a `for` runs builds the bytes of the hand-written loop over a local of
/// its own: the counter starts at the range's first value, and the step compares against one
/// past its last. `for _` keeps the head-tested repeat it always built.
#[test]
fn each_literal_range_builds_the_hand_written_loop() {
    for (range, first, step, bound) in [
        ("0..4", "0", "inc_lt", "4"),
        ("2..=5", "2", "inc_lt", "6"),
        ("-3..2", "-3", "inc_lt", "2"),
        ("(0..6).rev()", "5", "dec_gt", "-1"),
        ("(1..=5).rev()", "5", "dec_gt", "0"),
        ("(-2..=-1).rev()", "-1", "dec_gt", "-3"),
        ("7..8", "7", "inc_lt", "8"),
    ] {
        let body = "            self.m += i;\n            self.n = self.m;\n";
        let tail = "        self.n += 2;";
        let sugar = tree(&format!(
            "        for i in {range} {{\n{body}        }}\n{tail}"
        ));
        let hand = tree(&format!(
            "        let mut i: i16;\n{}{tail}",
            manual("i", first, body, step, bound)
        ));
        assert_eq!(
            compile_bytes(&sugar),
            compile_bytes(&hand),
            "for i in {range}"
        );
        // In a temp, with the binding reading it.
        let sugar = tree(&format!(
            "        #[temp(3)]\n        for i in {range} {{\n{body}        }}\n{tail}"
        ));
        let hand = tree(&format!(
            "{}{tail}",
            manual(
                "temp[3]",
                first,
                &body.replace("+= i;", "+= temp[3];"),
                step,
                bound
            )
        ));
        assert_eq!(
            compile_bytes(&sugar),
            compile_bytes(&hand),
            "#[temp(3)] for i in {range}"
        );
    }
    let repeat = tree("        for _ in 0..3 {\n            self.m += 1;\n        }");
    let air = sims_antics::v2::expand_v2_source_to_objects(
        "v2_25.antics",
        &repeat,
        &PackResolverConfig::default(),
    )
    .expect("expand")[0]
        .air_source
        .clone();
    assert!(air.contains("while __rep_0 < 3 {"), "{air}");
}

/// The binding is read-only, as in Rust: writing it is refused as before.
#[test]
fn the_binding_stays_read_only() {
    for body in [
        "        for i in 0..3 {\n            i = 2;\n        }",
        "        for i in 0..3 {\n            random(&mut i, 2)?;\n        }",
        "        #[temp(1)]\n        for i in 0..3 {\n            temp[1] = 4;\n        }",
    ] {
        compile_err(&tree(body));
    }
}

// ---- the lint ----

#[test]
fn the_rule_is_registered_and_gated() {
    assert!(LINT_RULES.iter().any(|r| r.name == MANUAL_RANGE_LOOP));
    assert!(!is_advisory_rule(MANUAL_RANGE_LOOP));
}

/// Each counter the lint finds, and what its fix writes: the same bytes, and a clean lint
/// after. A local's declaration goes; loops of one counter keep one name (the backend gives a
/// name one frame local, as the counter had), `_i` when no body reads it; a temp counter's
/// reads in the body read the binding.
#[test]
fn the_lint_writes_each_counter_that_only_counts() {
    let tail = "        self.n = self.m;";
    for (src, wants) in [
        (
            format!(
                "        let mut i: i16 = 0;\n        loop {{\n            self.m += i;\n            if !inc_lt(&mut i, 4) {{\n                break;\n            }}\n        }}\n{tail}"
            ),
            vec!["        for i in 0..4 {\n            self.m += i;\n        }\n"],
        ),
        (
            format!(
                "        let mut j: i16;\n{}{}{tail}",
                manual("j", "5", "            self.m += 1;\n", "dec_gt", "1"),
                manual("j", "0", "            self.m += j;\n", "inc_lt", "3"),
            ),
            vec![
                "        for j in (2..6).rev() {\n            self.m += 1;\n        }\n",
                "        for j in 0..3 {\n            self.m += j;\n        }\n",
            ],
        ),
        (
            format!(
                "        let mut k: i16;\n{}{tail}",
                manual("k", "0", "            self.m += 1;\n", "inc_lt", "3")
            ),
            vec!["        for _k in 0..3 {\n            self.m += 1;\n        }\n"],
        ),
        (
            format!(
                "{}{tail}",
                manual(
                    "temp[1]",
                    "2",
                    "            self.m += temp[1];\n",
                    "inc_lt",
                    "7"
                )
            ),
            vec!["        #[temp(1)] for i in 2..7 {\n            self.m += i;\n        }\n"],
        ),
        (
            format!(
                "{}{tail}",
                manual("temp[0]", "5", "            self.m += 1;\n", "dec_gt", "0")
            ),
            vec![
                "        #[temp(0)] for _i in (1..6).rev() {\n            self.m += 1;\n        }\n",
            ],
        ),
        (
            format!(
                "        let mut s: i16;\n        s = -3;\n        'scan: loop {{\n            if self.n == s {{\n                break 'scan;\n            }}\n            if !inc_lt(&mut s, 2) {{\n                break 'scan;\n            }}\n        }}\n{tail}"
            ),
            vec![
                "        'scan: for s in -3..2 {\n            if self.n == s {\n                break 'scan;\n            }\n        }\n",
            ],
        ),
    ] {
        let src = tree(&src);
        assert_eq!(rule_hits(&src, MANUAL_RANGE_LOOP), 1, "{src}");
        let out = fixed(&src);
        for want in wants {
            assert!(out.contains(want), "{want}\n---\n{out}");
        }
        assert!(
            !out.contains("inc_lt(") && !out.contains("dec_gt("),
            "{out}"
        );
        assert_eq!(compile_bytes(&out), compile_bytes(&src), "{out}");
        let left: Vec<_> = lints(&out)
            .into_iter()
            .filter(|d| !is_advisory_rule(d.rule))
            .collect();
        assert!(left.is_empty(), "{left:#?}\n{out}");
    }
}

/// What the lint leaves: a counter read after its loop (a local, or a temp before it is
/// written again), a `continue` (which skips the hand-written step but runs `for`'s), a body
/// that writes the counter, a parameter counter, a computed bound or start, an empty range,
/// a step not last, a counter `raw` code names, a comment the rewrite would drop, and a fn
/// named like the step.
#[test]
fn the_lint_leaves_a_counter_that_does_more_than_count() {
    let body = "            self.m += 1;\n";
    let lp = |c: &str, first: &str, body: &str, step: &str, bound: &str| {
        manual(c, first, body, step, bound)
    };
    for src in [
        format!(
            "        let mut i: i16;\n{}        self.n = i;",
            lp("i", "0", body, "inc_lt", "4")
        ),
        format!(
            "{}        self.n = temp[2];",
            lp("temp[2]", "0", body, "inc_lt", "4")
        ),
        format!(
            "        let mut i: i16;\n{}",
            lp(
                "i",
                "0",
                "            if self.n == 1 {\n                continue;\n            }\n",
                "inc_lt",
                "4"
            )
        ),
        format!(
            "        let mut i: i16;\n{}",
            lp("i", "0", "            i += 1;\n", "inc_lt", "4")
        ),
        lp("a", "0", body, "inc_lt", "4"),
        format!(
            "        let mut i: i16;\n{}",
            lp("i", "self.n", body, "inc_lt", "4")
        ),
        format!(
            "        let mut i: i16;\n{}",
            lp("i", "0", body, "inc_lt", "self.n")
        ),
        format!(
            "        let mut i: i16;\n{}",
            lp("i", "4", body, "inc_lt", "4")
        ),
        format!(
            "        let mut i: i16;\n{}",
            lp("i", "0", body, "dec_gt", "0")
        ),
        "        let mut i: i16;\n        i = 0;\n        loop {\n            if !inc_lt(&mut i, 4) {\n                break;\n            }\n            self.m += i;\n        }".to_owned(),
        format!(
            "        let mut i: i16;\n{}        raw {{\n            my.attr[0] := __v_i_0;\n        }}",
            lp("i", "0", body, "inc_lt", "4")
        ),
        format!(
            "        let mut i: i16;\n{}",
            lp("i", "0", body, "inc_lt", "4").replace(
                "{\n                break;",
                "{\n                // done\n                break;"
            )
        ),
    ] {
        let src = tree(&src);
        assert_eq!(rule_hits(&src, MANUAL_RANGE_LOOP), 0, "{src}");
    }
    let shadowed = object(&format!(
        "    fn inc_lt(x: &mut i16, n: i16) -> bool {{\n        return false;\n    }}\n\n    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n        let mut i: i16;\n{}    }}",
        manual("i", "0", "            self.n += i;\n", "inc_lt", "3")
    ));
    assert_eq!(rule_hits(&shadowed, MANUAL_RANGE_LOOP), 0, "{shadowed}");
}

/// A counter whose `for` local would land in another frame word (a local declared after it
/// is placed first once its declaration goes) builds other bytes: the byte trial leaves it.
#[test]
fn the_lint_reports_only_what_builds_the_same_bytes() {
    let src = tree(&format!(
        "        let mut i: i16;\n        let mut j: i16;\n        j = self.n;\n{}        self.m = j;",
        manual("i", "0", "            self.m += i;\n", "inc_lt", "4")
    ));
    assert_eq!(rule_hits(&src, MANUAL_RANGE_LOOP), 0, "{src}");
    let moved = src
        .replace("        let mut i: i16;\n", "")
        .replace(
            "        i = 0;\n        loop {\n            self.m += i;\n            if !inc_lt(&mut i, 4) {\n                break;\n            }\n        }\n",
            "        for i in 0..4 {\n            self.m += i;\n        }\n",
        );
    assert!(moved.contains("for i in 0..4"), "{moved}");
    assert_ne!(compile_bytes(&moved), compile_bytes(&src), "{moved}");
}

// ---- the lift ----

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
    let left: Vec<_> = lints(&report.source)
        .into_iter()
        .filter(|d| !is_advisory_rule(d.rule))
        .collect();
    assert!(left.is_empty(), "{left:#?}\n{}", report.source);
    let rebuilt = compile_bytes(&report.source);
    if !behavioral {
        assert_eq!(rebuilt, compile_bytes(src), "{}", report.source);
    }
    report.source
}

/// Both lift modes write the counters that only count as range loops (in a temp and in a
/// local, up and down) and leave a counter read after its loop as the hand-written loop. The
/// local is the last one declared, so its `for` local takes the same frame word.
#[test]
fn the_lift_writes_range_loops() {
    let src = tree(&format!(
        "        let mut live: i16;\n        let mut i: i16;\n{}{}{}        self.m = live;",
        manual(
            "temp[0]",
            "0",
            "            self.m += temp[0];\n",
            "inc_lt",
            "3"
        ),
        manual("live", "0", "            self.n += 1;\n", "inc_lt", "2"),
        manual("i", "5", "            self.n += i;\n", "dec_gt", "0"),
    ));
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let start = lifted.find("#[bhav(id = 4300").expect("tree 4300");
        let work = &lifted[start..];
        assert!(work.contains("for i in 0..3 {"), "{lifted}");
        assert!(work.contains(" in (1..6).rev() {"), "{lifted}");
        assert_eq!(work.matches("inc_lt(&mut ").count(), 1, "{lifted}");
        assert!(!work.contains("dec_gt("), "{lifted}");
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
    let with = |write: &str| {
        object(&format!(
            "    #[bhav(id = 4301)]\n    fn callee(&mut self, actor: &mut Sim) {{\n        self.m = 1;\n    }}\n\n    #[bhav(id = 4300)]\n    fn work(&mut self, actor: &mut Sim) {{\n        let mut x: i16 = self;\n        {write}\n        stack_obj = x;\n        self.callee(actor);\n    }}"
        ))
    };
    compile_bytes(&with("x = self;"));
    let overwritten = compile_err(&with("x = 7;"));
    assert!(
        overwritten.contains("after 'stack_obj' moved"),
        "{overwritten}"
    );
    for draw in [
        "random(&mut x, 2)?;",
        "x = random(2)?;",
        "inc_lt(&mut x, 9);",
        "dec_gt(&mut x, 0);",
    ] {
        assert_eq!(compile_err(&with(draw)), overwritten, "{draw}");
    }
}

/// `negated_comparison` reports `!(a == b)` only where both branches start with a node that
/// cannot fault or call. A `#[temp(N)] for` over a literal range that runs at least once
/// starts with the store `temp[N] := K`, as the hand-written loop it replaces did, so the
/// rewrite keeps the finding (and an `allow` of it is not stale). An edge range starts with
/// its guard instead, a test of a temp against a literal, which is quiet as well.
#[test]
fn a_temp_range_loop_starts_with_a_quiet_store() {
    let with = |range: &str| {
        tree(&format!(
            "        if !(a == 0) {{\n            #[temp(0)]\n            for i in {range} {{\n                self.n += i;\n            }}\n        }} else {{\n            temp[1] = 2;\n        }}\n        self.m = 1;"
        ))
    };
    // v2.36: an edge range's guard is a test that cannot fault, which lowering proves
    // overwrites the last result too, so it is reported as well.
    for (range, hits) in [("0..3", 1), ("(1..=4).rev()", 1), ("32760..=32767", 1)] {
        assert_eq!(
            rule_hits(&with(range), "negated_comparison"),
            hits,
            "{range}"
        );
    }
    let allowed = with("0..3").replace(
        "        if !(a == 0)",
        "        // antics-lint: allow(negated_comparison): kept as the original's node\n        if !(a == 0)",
    );
    assert_eq!(rule_hits(&allowed, "stale_lint_allow"), 0);
    assert_eq!(rule_hits(&allowed, "negated_comparison"), 0);
}

/// A counter's `let` goes with its loops. Where that leaves the `let` declared next to it right
/// before its first assignment, the lift folds the two (`separate_let_init`), so no finding
/// the hand-written loop hid is left behind.
#[test]
fn the_lift_folds_the_let_a_counter_leaves_alone() {
    let src = tree(&format!(
        "        let mut s: i16;\n        let mut i: i16;\n        s = self.n;\n        if a == 1 {{\n{}        }}\n        self.m = s;",
        manual("i", "5", "            self.n += 1;\n", "dec_gt", "0").replace('\n', "\n    "),
    ));
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        let start = lifted.find("#[bhav(id = 4300").expect("tree 4300");
        let work = &lifted[start..];
        assert!(work.contains(" in (1..6).rev() {"), "{lifted}");
        assert!(work.contains("let slot_0: i16 = self.attr_0;"), "{lifted}");
    }
}

/// Review regressions: the temp counter is live after the loop where a `defer` registered
/// before it reads it, or a `break` may leave an enclosing loop for a read past the next
/// write; and a body whose own `defer` reads the counter (it runs after the hand-written step,
/// before `for`'s) or that holds an event closure is left as it is. Each is reported once the
/// shape is gone.
#[test]
fn the_lint_leaves_a_temp_counter_a_defer_jump_or_closure_sees() {
    let sim_tree = |body: &str| {
        object(&format!(
            "    #[bhav(id = 4300)]\n    fn work(&mut self, actor: &mut Sim) {{\n{body}    }}"
        ))
    };
    let counted = |inner: &str| {
        format!(
            "        temp[2] = 0;\n        loop {{\n{inner}            if !inc_lt(&mut temp[2], 3) {{\n                break;\n            }}\n        }}\n"
        )
    };
    let plain = counted("            self.n += temp[2];\n");
    // The event closure (`.play_events(|i| { .. })`) is a retired form: v3.0 writes the
    // loop `for i in Anim::..event_param() { .. }`, which holds no closure. The lift runs
    // this lint on its own text in that legacy spelling, so the case is held in its scope.
    let cases = [
        (
            format!("        defer {{\n            self.n = temp[2];\n        }}\n{plain}"),
            plain.clone(),
            false,
        ),
        (
            counted("            defer {\n                self.n += temp[2];\n            }\n"),
            plain.clone(),
            false,
        ),
        (
            counted(
                "            Anim::new(1).events(2).play_events(|i| {\n                self.n += temp[2];\n            });\n",
            ),
            plain.clone(),
            true,
        ),
    ];
    for (live, dead, legacy) in &cases {
        let _legacy = legacy.then(sims_antics::v2::legacy_syntax_scope);
        let (live, dead) = (sim_tree(live), sim_tree(dead));
        compile_bytes(&live);
        assert_eq!(rule_hits(&live, "manual_range_loop"), 0, "{live}");
        assert_eq!(rule_hits(&dead, "manual_range_loop"), 1, "{dead}");
    }
    let outer = sim_tree(&format!(
        "        loop {{\n{}            break;\n        }}\n        self.n = temp[2];\n",
        plain.replace("\n        ", "\n            ").replacen(
            "        temp",
            "            temp",
            1
        )
    ));
    compile_bytes(&outer);
    assert_eq!(rule_hits(&outer, "manual_range_loop"), 0, "{outer}");
}

/// Review regressions: a temp counter is live where an enclosing `while` whose test may end it
/// is followed by a read, or where a labelled `break` in the body skips the write after the
/// loop; a local counter is left alone (not even a behavioral candidate) where the tree reads
/// a frame word by number, which may be the counter's.
#[test]
fn the_lint_leaves_counters_a_loop_exit_or_numbered_word_sees() {
    let loop_on = |counter: &str, inner: &str| {
        format!(
            "{counter} = 0;\n            loop {{\n{inner}                if !inc_lt(&mut {counter}, 3) {{\n                    break;\n                }}\n            }}\n"
        )
    };
    let while_exit = object(&format!(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n        while self.n < 1 {{\n            {}            self.n += 1;\n        }}\n        self.m = temp[2];\n    }}",
        loop_on("temp[2]", "                self.m += temp[2];\n")
    ));
    let labelled = object(&format!(
        "    #[bhav(id = 4300)]\n    fn work(&mut self) {{\n        'outer: loop {{\n            {}            temp[2] = 9;\n            break;\n        }}\n        self.m = temp[2];\n    }}",
        loop_on(
            "temp[2]",
            "                if self.n == 0 {\n                    break 'outer;\n                }\n"
        )
    ));
    for src in [&while_exit, &labelled] {
        compile_bytes(src);
        assert_eq!(rule_hits(src, "manual_range_loop"), 0, "{src}");
    }
    let numbered = |read: &str| {
        object(&format!(
            "    #[bhav(id = 4300, locals = 4)]\n    fn work(&mut self) {{\n        #[slot(2)]\n        let mut i: i16;\n        {}        self.m = {read};\n    }}",
            loop_on("i", "                self.n += i;\n")
        ))
    };
    let candidates = |src: &str| {
        compile_bytes(src);
        sims_antics::v2::lint::lint_v2_behavioral_idioms(src, "v2_25.antics")
            .expect("lint runs")
            .into_iter()
            .filter(|d| d.rule == "manual_range_loop")
            .count()
    };
    assert_eq!(candidates(&numbered("local[2]")), 0);
    assert_eq!(candidates(&numbered("7")), 1);
}

/// An event closure the counter does not touch leaves the rewrite to it: the binding skips
/// the closure's parameter name, and a local counter elsewhere in the tree still counts.
#[test]
fn the_lint_names_the_binding_past_a_closure_parameter() {
    let sim_tree = |body: &str| {
        object(&format!(
            "    #[bhav(id = 4300)]\n    fn work(&mut self, actor: &mut Sim) {{\n{body}    }}"
        ))
    };
    let temp = sim_tree(
        "        temp[2] = 0;\n        loop {\n            self.m += temp[2];\n            for i in Anim::new(1).events(2).event_param() {\n                self.n += 1;\n            }\n            if !inc_lt(&mut temp[2], 3) {\n                break;\n            }\n        }\n",
    );
    compile_bytes(&temp);
    assert_eq!(rule_hits(&temp, "manual_range_loop"), 1, "{temp}");
    let out = fixed(&temp);
    assert!(out.contains("for j in 0..3 {"), "{out}");
    let local = sim_tree(
        "        for event in Anim::new(1).events(2).event_param() {\n            self.n += 1;\n        }\n        let mut k: i16 = 0;\n        loop {\n            self.m += k;\n            if !inc_lt(&mut k, 3) {\n                break;\n            }\n        }\n",
    );
    compile_bytes(&local);
    assert_eq!(rule_hits(&local, "manual_range_loop"), 1, "{local}");
}
