//! The inline-test runner's contract (`run_inline_tests_source`), on synthetic objects: what
//! passes, what fails and why, `sim` tests, guards and `on_drop`, isolation between tests,
//! multi-tile objects, and timeouts.

use sims_antics::{PackResolverConfig, TestExit};
use sims_antics_verify::{
    InlineTestOptions, InlineTestOutcome, InlineTestReport, run_inline_tests_file,
    run_inline_tests_source,
};
use std::path::Path;

/// A synthetic object with one test per case the runner must judge. A test's name says what
/// the runner must make of it: `pass_*` passes, `fail_*` fails.
const PROBE: &str = r#"
#[derive(Default)]
struct Probe {
    occupied: Mutex<()>,
    n: i16,
    refunds: i16,
}

impl Object for Probe {
    const NAME: &str = "Inline Probe";
    const GUID: u32 = 0x7E00_6E20;
}

impl Probe {
    #[bhav(id = 4400)]
    fn claim(&mut self, sim: &mut Sim) -> bool {
        let Some(_g) = self.occupied.try_lock() else {
            return false;
        };
        self.n += 1;
        true
    }

    #[bhav(id = 4401)]
    #[ret(temp = 0)]
    fn twice(&mut self, by: i16) -> i16 {
        by * 2
    }

    /// Spends one `n` behind a refund guard, which gives it back unless `keep` is set.
    #[bhav(id = 4402)]
    fn spend(&mut self, keep: i16) {
        self.n -= 1;
        let refund = on_drop(|| {
            self.refunds += 1;
            self.n += 1;
        });
        if keep != 0 {
            refund.defuse();
            return;
        }
    }

    /// Calls itself without end: the VM's stack limit traps, which is not an error exit.
    #[bhav(id = 4403)]
    fn recurse(&mut self) {
        self.recurse();
    }

    #[test]
    fn pass_unit(&mut self) {
        assert_eq!(self.twice(4), 8);
    }

    #[test]
    fn pass_bool(&self) -> bool {
        self.n == 0
    }

    #[test]
    fn fail_bool(&self) -> bool {
        self.n == 1
    }

    #[test]
    fn fail_assert(&mut self) {
        assert!(self.n == 1);
    }

    #[test]
    fn fail_assert_eq(&mut self) {
        assert_eq!(self.twice(2), 5);
    }

    #[test]
    fn fail_assert_ne(&mut self) {
        assert_ne!(self.twice(2), 4);
    }

    #[test]
    #[should_panic]
    fn pass_should_panic_assert(&mut self) {
        assert_eq!(self.twice(2), 5);
    }

    #[test]
    #[should_panic]
    fn pass_should_panic_explicit(&mut self) {
        self.n = 3;
        panic!();
    }

    #[test]
    #[should_panic]
    fn fail_did_not_panic(&mut self) {
        self.n = 1;
    }

    #[test]
    #[should_panic]
    fn fail_trap_is_not_a_panic(&mut self) {
        self.recurse();
    }

    #[test]
    fn pass_sim(&mut self, sim: &mut Sim) {
        assert!(self.claim(sim));
        assert_eq!(self.n, 1);
        assert!(!self.occupied.is_locked());
    }

    #[test]
    fn pass_sim_over_turns(&mut self, sim: &mut Sim) {
        sleep(3);
        assert!(self.claim(sim));
    }

    // A `cancel_on_abort` loop leaves when the Sim's running action has priority zero: the
    // test runs as a player-picked action, so the loop runs to its end.
    #[test]
    fn pass_sim_cancel_on_abort_loop(&mut self, sim: &mut Sim) {
        let mut laps: i16 = 0;
        for _ in 0..3 cancel_on_abort {
            sleep(1);
            laps += 1;
        }
        assert_eq!(laps, 3);
    }

    #[test]
    #[should_panic]
    fn pass_sim_should_panic(&mut self, sim: &mut Sim) {
        assert!(!self.claim(sim));
    }

    #[test]
    fn fail_sim_assert(&mut self, sim: &mut Sim) {
        sleep(2);
        assert_eq!(self.n, 9);
    }

    #[test]
    fn pass_mutex_held_refuses_claim(&mut self, sim: &mut Sim) -> bool {
        let Some(_g) = self.occupied.try_lock() else {
            return false;
        };
        assert!(self.occupied.is_locked());
        !self.claim(sim)
    }

    #[test]
    fn pass_mutex_released_at_scope_end(&mut self) {
        if self.n == 0 {
            let Some(_g) = self.occupied.try_lock() else {
                panic!();
            };
            assert!(self.occupied.is_locked());
        }
        assert!(!self.occupied.is_locked());
    }

    #[test]
    fn pass_on_drop_refunds(&mut self) {
        self.spend(0);
        assert_eq!(self.refunds, 1);
        assert_eq!(self.n, 0);
    }

    #[test]
    fn pass_defuse_keeps_the_spend(&mut self) {
        self.spend(1);
        assert_eq!(self.refunds, 0);
        assert_eq!(self.n, -1);
    }

    #[test]
    fn pass_isolation_a(&mut self) {
        assert_eq!(self.n, 0);
        assert_eq!(self.refunds, 0);
        self.n = 5;
        self.refunds = 5;
    }

    #[test]
    fn pass_isolation_b(&mut self, sim: &mut Sim) {
        assert_eq!(self.n, 0);
        assert_eq!(self.refunds, 0);
        assert!(!self.occupied.is_locked());
        self.n = 6;
    }

    #[test]
    fn fail_timeout_object(&mut self) {
        loop {
            self.n += 1;
        }
    }

    #[test]
    #[should_panic]
    fn fail_should_panic_timeout(&mut self) {
        loop {
            self.n += 1;
        }
    }

    #[test]
    fn fail_timeout_sim(&mut self, sim: &mut Sim) {
        loop {
            sleep(1);
        }
    }
}

#[test]
fn pass_top_level() {
    assert_eq!(2 + 2, 4);
}
"#;

fn options() -> InlineTestOptions {
    InlineTestOptions {
        budget: 5_000,
        turns: 20,
    }
}

fn run(name: &str, source: &str) -> InlineTestReport {
    run_inline_tests_source(name, source, &PackResolverConfig::default(), &options())
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn outcome<'a>(report: &'a InlineTestReport, name: &str) -> &'a InlineTestOutcome {
    report
        .tests
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("no test {name} in {:#?}", report.tests))
}

fn reason(t: &InlineTestOutcome) -> &str {
    t.reason.as_deref().unwrap_or("")
}

#[test]
fn every_probe_test_is_judged_by_its_name() {
    let report = run("inline-probe.antics", PROBE);
    assert_eq!(report.tests.len(), 25, "{:#?}", report.tests);
    for t in &report.tests {
        let want = t.name.starts_with("pass_");
        assert!(
            want || t.name.starts_with("fail_"),
            "test {} names no verdict",
            t.name
        );
        assert_eq!(t.passed, want, "{t:#?}");
        assert_eq!(t.reason.is_none(), t.passed, "{t:#?}");
    }
    assert_eq!(report.passed(), 15);
    assert_eq!(report.failed(), 10);
    assert_eq!(report.failures().len(), 10);
    // The probe's Main does not return, so no test needed the idle loop.
    assert!(report.tests.iter().all(|t| t.assumptions.is_empty()));
}

#[test]
fn pass_and_fail_reasons_follow_the_contract() {
    let report = run("inline-probe.antics", PROBE);

    let unit = outcome(&report, "pass_unit");
    assert_eq!(unit.exit, Some(TestExit::True));
    assert!(!unit.needs_sim && unit.turns == 0);
    assert!(unit.steps > 0, "{unit:?}");

    let t = outcome(&report, "fail_bool");
    assert_eq!(t.exit, Some(TestExit::False));
    assert_eq!(reason(t), "returned false");

    for name in ["fail_assert", "fail_assert_eq", "fail_assert_ne"] {
        let t = outcome(&report, name);
        assert_eq!(t.exit, Some(TestExit::Error), "{t:?}");
        assert!(reason(t).starts_with("panicked: "), "{t:?}");
        assert!(reason(t).contains("explicit error branch (253)"), "{t:?}");
    }

    for name in ["pass_should_panic_assert", "pass_should_panic_explicit"] {
        let t = outcome(&report, name);
        assert!(t.should_panic && t.passed, "{t:?}");
        assert_eq!(t.exit, Some(TestExit::Error));
    }

    let t = outcome(&report, "fail_did_not_panic");
    assert_eq!(t.exit, Some(TestExit::True));
    assert_eq!(
        reason(t),
        "did not panic: the test returned normally (#[should_panic])"
    );

    // A trap that is not the error exit is no panic: the call stack's limit.
    let t = outcome(&report, "fail_trap_is_not_a_panic");
    assert_eq!(t.exit, None, "{t:?}");
    assert!(reason(t).starts_with("the VM stopped the test"), "{t:?}");
    assert!(reason(t).contains("call stack limit"), "{t:?}");
}

#[test]
fn sim_tests_run_on_the_sims_thread_over_turns() {
    let report = run("inline-probe.antics", PROBE);
    let t = outcome(&report, "pass_sim");
    assert!(t.needs_sim && t.passed, "{t:?}");
    assert_eq!((t.steps, t.turns), (0, 1));

    // `sleep(3)` yields: the test returns on a later lot update.
    let t = outcome(&report, "pass_sim_over_turns");
    assert!(t.passed, "{t:?}");
    assert!(t.turns > 1, "{t:?}");

    // A `cancel_on_abort` loop is not cut short by the test thread.
    let t = outcome(&report, "pass_sim_cancel_on_abort_loop");
    assert!(t.passed, "{t:?}");
    assert!(t.turns > 3, "{t:?}");

    let t = outcome(&report, "pass_sim_should_panic");
    assert_eq!(t.exit, Some(TestExit::Error), "{t:?}");

    let t = outcome(&report, "fail_sim_assert");
    assert_eq!(t.exit, Some(TestExit::Error), "{t:?}");
    assert!(reason(t).starts_with("panicked: "), "{t:?}");
}

#[test]
fn each_test_starts_from_a_fresh_object() {
    // Each isolation test checks the object's state is fresh, then changes it; both pass
    // whichever runs first, as does every later test that reads `n`.
    let report = run("inline-probe.antics", PROBE);
    for name in ["pass_isolation_a", "pass_isolation_b", "pass_bool"] {
        assert!(outcome(&report, name).passed, "{name}");
    }
    let names: Vec<&str> = report.tests.iter().map(|t| t.name.as_str()).collect();
    let a = names.iter().position(|n| *n == "pass_isolation_a").unwrap();
    let b = names.iter().position(|n| *n == "pass_isolation_b").unwrap();
    assert!(a < b, "tests run in source order");
}

#[test]
fn timeouts_fail_even_with_should_panic() {
    let report = run("inline-probe.antics", PROBE);
    for name in ["fail_timeout_object", "fail_should_panic_timeout"] {
        let t = outcome(&report, name);
        assert_eq!(t.exit, None, "{t:?}");
        assert_eq!(t.steps, options().budget, "{t:?}");
        assert_eq!(
            reason(t),
            "timed out: the instruction budget of 5000 ran out",
            "{t:?}"
        );
    }
    let t = outcome(&report, "fail_timeout_sim");
    assert_eq!(t.exit, None, "{t:?}");
    assert_eq!(t.turns, options().turns, "{t:?}");
    assert!(
        reason(t).starts_with("timed out: still running after 20 turns"),
        "{t:?}"
    );
}

#[test]
fn steps_count_the_instructions_run() {
    // `pass_bool` is one expression and a return; `pass_unit` calls `twice` and compares.
    let report = run("inline-probe.antics", PROBE);
    let small = outcome(&report, "pass_bool").steps;
    let call = outcome(&report, "pass_unit").steps;
    assert!(small >= 1 && call > small, "{small} {call}");
    // A tighter budget than a test's length times it out; its own length is enough.
    let tight = InlineTestOptions {
        budget: call - 1,
        ..options()
    };
    let cut = run_inline_tests_source(
        "inline-probe.antics",
        PROBE,
        &PackResolverConfig::default(),
        &tight,
    )
    .expect("run");
    assert!(!outcome(&cut, "pass_unit").passed);
    let exact = InlineTestOptions {
        budget: call,
        ..options()
    };
    let fits = run_inline_tests_source(
        "inline-probe.antics",
        PROBE,
        &PackResolverConfig::default(),
        &exact,
    )
    .expect("run");
    assert!(outcome(&fits, "pass_unit").passed);
}

/// An object whose Init takes the error exit: every test fails in setup, a
/// `#[should_panic]` one too, since the test never ran.
const PANICKING_INIT: &str = r#"
#[derive(Default)]
struct BadInit {
    n: i16,
}

impl Object for BadInit {
    const NAME: &str = "Bad Init";
    const GUID: u32 = 0x7E00_6E21;

    fn init(&mut self) {
        assert_eq!(self.n, 1);
    }
}

impl BadInit {
    #[test]
    #[should_panic]
    fn panics(&mut self) {
        panic!();
    }

    #[test]
    #[should_panic]
    fn panics_with_sim(&mut self, sim: &mut Sim) {
        panic!();
    }

    #[test]
    fn passes(&self) {}
}
"#;

#[test]
fn setup_failures_are_not_panics() {
    let report = run("bad-init.antics", PANICKING_INIT);
    assert_eq!(report.tests.len(), 3);
    for t in &report.tests {
        assert!(!t.passed, "{t:?}");
        assert_eq!(t.exit, None, "{t:?}");
        assert!(
            reason(t).starts_with("setup: creating the object: faulted:"),
            "{t:?}"
        );
    }
}

/// A two-tile object: the factory makes both tiles, and a test reaches the other one through
/// `parts()` (which walks the object's other tiles, not itself).
const TWO_TILES: &str = r#"
#[derive(Default)]
struct TwoTiles {
    marks: i16,
}

impl Object for TwoTiles {
    const NAME: &str = "Two Tiles";
    const GUID: u32 = 0x7E00_6E32;
    const MASTER_ID: u16 = 1;
    const TILES: &[Tile] = &[
        Tile {
            name: "Two Tiles (Lead)",
            guid: 0x7E00_6E30,
            objd_id: 129,
            offset: [0, 0],
            lead: true,
            interaction_group: -1,
            dgrp_id: 101,
            shape: "double_bed_left",
        },
        Tile {
            name: "Two Tiles (Other)",
            guid: 0x7E00_6E31,
            objd_id: 130,
            offset: [1, 0],
            lead: false,
            interaction_group: 1,
            dgrp_id: 102,
            shape: "double_bed_right",
        },
    ];
}

impl TwoTiles {
    fn mark_parts(&mut self) {
        for part in self.parts() {
            part.marks += 1;
        }
    }

    #[test]
    fn the_other_tile_is_made(&mut self) {
        let mut others: i16 = 0;
        for part in self.parts() {
            assert_eq!(part.marks, 0);
            others += 1;
        }
        assert_eq!(others, 1);
    }

    #[test]
    fn marks_reach_every_tile(&mut self, sim: &mut Sim) {
        self.mark_parts();
        for part in self.parts() {
            assert_eq!(part.marks, 1);
        }
    }

    #[test]
    fn the_next_test_sees_fresh_tiles(&mut self) {
        for part in self.parts() {
            assert_eq!(part.marks, 0);
        }
    }
}
"#;

#[test]
fn multi_tile_objects_are_made_whole() {
    let report = run("two-tiles.antics", TWO_TILES);
    assert_eq!(report.tests.len(), 3);
    for t in &report.tests {
        assert!(t.passed, "{t:#?}");
    }
}

/// An object whose Main returns on its first turn: a `sim` test's lot updates would stop on
/// it, so the runner gives it an idle loop and says so; a test that runs as the object
/// needs no lot update and assumes nothing.
const RETURNING_MAIN: &str = r#"
#[derive(Default)]
struct Brief {
    n: i16,
}

impl Object for Brief {
    const NAME: &str = "Brief";
    const GUID: u32 = 0x7E00_6E23;

    fn run(&mut self) {
        self.n = 2;
    }
}

impl Brief {
    #[test]
    fn main_ran_once(&mut self, sim: &mut Sim) {
        sleep(4);
        assert_eq!(self.n, 2);
    }

    #[test]
    fn as_the_object(&mut self) {
        assert_eq!(self.n, 2);
    }
}
"#;

#[test]
fn a_main_that_returns_is_replaced_for_sim_tests_only() {
    let report = run("brief.antics", RETURNING_MAIN);
    let t = outcome(&report, "main_ran_once");
    assert!(t.passed, "{t:#?}");
    assert!(t.turns > 1, "{t:?}");
    assert_eq!(t.assumptions.len(), 1, "{t:?}");
    assert!(
        t.assumptions[0].contains("replaced by an idle loop"),
        "{t:?}"
    );
    let t = outcome(&report, "as_the_object");
    assert!(t.passed && t.assumptions.is_empty(), "{t:#?}");
}

#[test]
fn a_file_without_tests_reports_none() {
    let src = r#"
#[derive(Default)]
struct Plain {
    n: i16,
}

impl Object for Plain {
    const NAME: &str = "Plain";
    const GUID: u32 = 0x7E00_6E22;
}
"#;
    let report = run("plain.antics", src);
    assert!(report.tests.is_empty());
    assert_eq!((report.passed(), report.failed()), (0, 0));
}

#[test]
fn a_broken_test_body_is_an_error_not_a_failure() {
    let src = PROBE.replace(
        "assert_eq!(self.twice(4), 8);",
        "assert_eq!(self.no_such_method(), 8);",
    );
    let err = run_inline_tests_source(
        "broken.antics",
        &src,
        &PackResolverConfig::default(),
        &options(),
    )
    .expect_err("an undefined name in a test body fails the test build");
    assert!(err.to_string().contains("broken.antics"), "{err}");
}

#[test]
fn the_wave6e1_synthetic_object_runs_as_its_adr_describes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .join("sims-antics/tests/vm/wave6e1-inline-tests.antics");
    let report = run_inline_tests_file(&path, None, &InlineTestOptions::default()).expect("run");
    let verdicts: Vec<(&str, bool)> = report
        .tests
        .iter()
        .map(|t| (t.name.as_str(), t.passed))
        .collect();
    assert_eq!(
        verdicts,
        [
            ("bump_counts_once", true),
            ("bump_on_a_held_mutex_fails", true),
            ("twice_doubles", true),
            ("on_drop_runs_when_dropped", true),
            ("wrong_double_panics", true),
            ("failing_assert_ne", false),
            ("arithmetic_holds", true),
        ]
    );
}

/// What a `sim` test's action holds, and how long a `sim` test may run.
const ACTION: &str = r#"
#[derive(Default)]
struct Action {
    n: i16,
}

impl Object for Action {
    const NAME: &str = "Inline Action";
    const GUID: u32 = 0x7E00_6E40;
}

impl Action {
    // Starting the action counts the Sim as a user of the object.
    #[test]
    fn sim_counts_as_a_user(&mut self, sim: &mut Sim) {
        assert_eq!(self.use_count, 1);
    }

    #[test]
    #[should_panic]
    fn sim_use_is_not_a_panic(&mut self, sim: &mut Sim) {
        assert_eq!(self.use_count, 1);
    }

    #[test]
    fn object_has_no_user(&self) {
        assert_eq!(self.use_count, 0);
    }

    // Past the Sim's first motive decay, whatever `turns` says.
    #[test]
    #[should_panic]
    fn panic_after_the_decay(&mut self, sim: &mut Sim) {
        sleep(60);
        panic!();
    }

    #[test]
    fn spins_in_one_turn(&mut self, sim: &mut Sim) {
        loop {
            self.n += 1;
        }
    }
}
"#;

#[test]
fn a_sim_test_runs_as_an_action_that_uses_the_object() {
    let report = run("action.antics", ACTION);
    for name in ["sim_counts_as_a_user", "object_has_no_user"] {
        let t = outcome(&report, name);
        assert!(t.passed, "{t:#?}");
    }
    let t = outcome(&report, "sim_use_is_not_a_panic");
    assert!(!t.passed, "{t:#?}");
    assert!(reason(t).starts_with("did not panic"), "{t:?}");
}

#[test]
fn sim_tests_never_run_past_the_first_decay() {
    let long = InlineTestOptions {
        budget: 5_000,
        turns: 100,
    };
    let report = run_inline_tests_source(
        "action.antics",
        ACTION,
        &PackResolverConfig::default(),
        &long,
    )
    .expect("run");
    let t = outcome(&report, "panic_after_the_decay");
    assert!(!t.passed, "{t:#?}");
    assert_eq!(t.turns, 60, "{t:?}");
    assert!(reason(t).starts_with("timed out: "), "{t:?}");
    assert!(reason(t).contains("motive decay"), "{t:?}");

    // A thread that never yields runs out of one turn's instructions: a timeout too.
    let t = outcome(&report, "spins_in_one_turn");
    assert!(!t.passed, "{t:#?}");
    assert_eq!(t.turns, 1, "{t:?}");
    assert!(
        reason(t).starts_with("timed out: the Sim's thread ran past the instruction limit"),
        "{t:?}"
    );
}

/// An object whose Main sits at the VM's call-stack limit, so a test cannot push its first
/// frame.
const FULL_STACK: &str = r#"
#[derive(Default)]
struct FullStack {
    n: i16,
}

impl Object for FullStack {
    const NAME: &str = "Inline Full Stack";
    const GUID: u32 = 0x7E00_6E41;

    fn run(&mut self) {
        self.dive(126);
    }
}

impl FullStack {
    #[bhav(id = 4410)]
    fn dive(&mut self, depth: i16) {
        if depth > 0 {
            self.dive(depth - 1);
        }
        loop {
            sleep(100);
        }
    }

    #[test]
    fn cannot_start(&self) {
        assert_eq!(self.n, 0);
    }
}
"#;

#[test]
fn a_test_that_runs_no_instruction_counts_none() {
    let report = run("full_stack.antics", FULL_STACK);
    let t = outcome(&report, "cannot_start");
    assert!(!t.passed, "{t:#?}");
    assert_eq!(t.exit, None, "{t:?}");
    assert_eq!(t.steps, 0, "{t:?}");
    assert!(reason(t).contains("call stack limit"), "{t:?}");
}

/// An object whose Main returns on its second turn, during a `sim` test.
const LATE_RETURN: &str = r#"
#[derive(Default)]
struct LateReturn {
    n: i16,
}

impl Object for LateReturn {
    const NAME: &str = "Inline Late Return";
    const GUID: u32 = 0x7E00_6E42;

    fn run(&mut self) {
        sleep(1);
    }
}

impl LateReturn {
    #[test]
    fn waits(&mut self, sim: &mut Sim) {
        sleep(5);
    }
}
"#;

#[test]
fn a_main_returning_mid_test_is_named_for_the_turn_it_returned() {
    let report = run("late_return.antics", LATE_RETURN);
    let t = outcome(&report, "waits");
    assert!(!t.passed, "{t:#?}");
    assert!(t.assumptions.is_empty(), "{t:?}");
    assert!(
        reason(t).contains("whose Main returned on this turn"),
        "{t:?}"
    );
    assert!(!reason(t).contains("idle_main"), "{t:?}");
}
