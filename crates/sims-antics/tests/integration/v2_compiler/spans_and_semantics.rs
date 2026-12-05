//! Span error diagnostics, LIFO `defer`, short-circuit operators and `mut` reference helpers.

use super::*;

// ===========================================================================
// 1. Lexer, Parser & Semantic Span Error Tests
// ===========================================================================

#[test]
fn v2_span_error_diagnostics() {
    let empty_cfg = PackResolverConfig::default();

    // 1a. Invalid hex color
    let err = compile_v2_source(
        "bad_color.antics",
        r#"#[derive(Default)]
struct BadColor {}

impl Object for BadColor {
    const NAME: &str = "Bad Color";
    const GUID: u32 = 0x7F10_0001;
    const SPRITE: Sprite = Sprite::procedural("cot", #12345, #AABBCC, #112233);
}
"#,
        &empty_cfg,
    )
    .expect_err("5-digit hex color must fail");
    assert!(err.span.is_some(), "expected span on error: {err}");
    assert!(err.message.contains("invalid hex color"), "{err}");

    // 1b. Nested `state { ... }` block rejected explicitly (a member of the retired `object`
    // spelling, built in a `legacy_syntax_scope`).
    let legacy = sims_antics::v2::legacy_syntax_scope();
    let err = compile_v2_source(
        "nested_state.antics",
        r#"
object "Nested State" {
    guid: 0x7F10_0002;
    state {
        occupied: bool = false;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("state { ... } wrapper must be rejected");
    assert!(err.span.is_some(), "{err}");
    assert!(err.message.contains("flat top-level"), "{err}");
    drop(legacy);

    // 1c. Missing required template parameter
    let err = compile_v2_source(
        "missing_param.antics",
        r#"trait BedBase: Object {
    const ENERGY_STEP: i16;
    const CYCLES: i16 = 3;
}

#[derive(Default)]
struct IncompleteCot {}

impl Object for IncompleteCot {
    const NAME: &str = "Incomplete Cot";
    const GUID: u32 = 0x7F10_0003;
}

impl BedBase for IncompleteCot {}
"#,
        &empty_cfg,
    )
    .expect_err("missing required param must fail");
    assert!(err.span.is_some(), "{err}");
    assert!(
        err.message
            .contains("missing required constant 'ENERGY_STEP'"),
        "{err}"
    );

    // 1d. Unknown parameter assignment
    let err = compile_v2_source(
        "unknown_param.antics",
        r#"trait BedBase: Object {
    const CYCLES: i16 = 3;
}

#[derive(Default)]
struct BadParamCot {}

impl Object for BadParamCot {
    const NAME: &str = "Bad Param Cot";
    const GUID: u32 = 0x7F10_0004;
}

impl BedBase for BadParamCot {
    const BOGUS_PARAM = true;
}
"#,
        &empty_cfg,
    )
    .expect_err("unknown param must fail");
    assert!(err.span.is_some(), "{err}");
    assert!(
        err.message
            .contains("unknown template constant 'BOGUS_PARAM'"),
        "{err}"
    );

    // 1e. Duplicate state declaration (the retired `state` member names this diagnostic; a
    // v3.0 struct reports "duplicate field").
    let legacy = sims_antics::v2::legacy_syntax_scope();
    let err = compile_v2_source(
        "dup_state.antics",
        r#"
object "Dup State" {
    guid: 0x7F10_0005;
    state occupied: bool = false;
    state occupied: bool = false;
}
"#,
        &empty_cfg,
    )
    .expect_err("duplicate state must fail");
    assert!(err.span.is_some(), "{err}");
    assert!(err.message.contains("duplicate state"), "{err}");
    drop(legacy);

    // 1f. Context safety: `sim` referenced in `init`
    let err = compile_v2_source(
        "sim_in_init.antics",
        r#"#[derive(Default)]
struct BadInit {}

impl Object for BadInit {
    const NAME: &str = "Bad Init";
    const GUID: u32 = 0x7F10_0006;

    fn init(&mut self) {
        sim.motive.energy += 10;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("sim in init must fail");
    assert!(err.span.is_some(), "{err}");
    assert!(err.message.contains("'sim' is not available"), "{err}");

    // 1g. Context safety: `self.motive.energy` (Object vs Sim mismatch)
    let err = compile_v2_source(
        "self_motive.antics",
        r#"#[derive(Default)]
struct SelfMotive {}

impl Object for SelfMotive {
    const NAME: &str = "Self Motive";
    const GUID: u32 = 0x7F10_0007;
}

impl SelfMotive {
    #[interaction("Oops")]
    fn oops(&mut self, sim: &mut Sim) {
        self.motive.energy += 10;
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("self.motive must fail");
    assert!(err.span.is_some(), "{err}");
    assert!(
        err.message.contains("'self' is an Object, not a Sim"),
        "{err}"
    );

    // 1h. Context safety: `sim.occupied` (Sim vs Object state mismatch)
    let err = compile_v2_source(
        "sim_state.antics",
        r#"struct SimState {
    occupied: bool,
}

impl Default for SimState {
    fn default() -> Self {
        Self {
            occupied: false,
        }
    }
}

impl Object for SimState {
    const NAME: &str = "Sim State";
    const GUID: u32 = 0x7F10_0008;
}

impl SimState {
    #[interaction("Oops", guard = Self::can_oops)]
    fn oops(&mut self, sim: &mut Sim) {
        return true;
    }

    fn can_oops(&self, sim: &Sim) -> bool {
        !sim.occupied
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("sim.occupied must fail");
    assert!(err.span.is_some(), "{err}");
    assert!(err.message.contains("use 'self.<state>'"), "{err}");

    // 1i. Private item import rejected
    let mut priv_cfg = PackResolverConfig::default();
    priv_cfg.virtual_modules.insert(
        "demo::helpers".to_owned(),
        r#"fn secret_helper(sim: &mut Sim) {
    sim.motive.fun += 5;
}
"#
        .to_owned(),
    );
    let err = compile_v2_source(
        "import_priv.antics",
        r#"use demo::helpers::secret_helper;
#[derive(Default)]
struct TryPrivate {}

impl Object for TryPrivate {
    const NAME: &str = "Try Private";
    const GUID: u32 = 0x7F10_0009;
}

impl TryPrivate {
    #[interaction("Run")]
    fn run(&mut self, sim: &mut Sim) {
        secret_helper(sim);
        return true;
    }
}
"#,
        &priv_cfg,
    )
    .expect_err("importing private fn must fail");
    assert!(err.span.is_some(), "{err}");
    assert!(err.message.contains("is private"), "{err}");

    // 1j. Cyclic `use` import rejected
    let mut cycle_cfg = PackResolverConfig::default();
    cycle_cfg.virtual_modules.insert(
        "demo::a".to_owned(),
        "use demo::b::fb;\n\npub fn fa(sim: &mut Sim) {\n    fb(sim);\n}\n".to_owned(),
    );
    cycle_cfg.virtual_modules.insert(
        "demo::b".to_owned(),
        "use demo::a::fa;\n\npub fn fb(sim: &mut Sim) {\n    fa(sim);\n}\n".to_owned(),
    );
    let err = compile_v2_source(
        "cycle_use.antics",
        r#"use demo::a::fa;
#[derive(Default)]
struct Cycle {}

impl Object for Cycle {
    const NAME: &str = "Cycle";
    const GUID: u32 = 0x7F10_000A;
}

impl Cycle {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        fa(sim);
        return true;
    }
}
"#,
        &cycle_cfg,
    )
    .expect_err("cyclic use import must fail");
    assert!(err.message.contains("cyclic module import"), "{err}");

    // 1k. Recursive helper function cycle rejected
    let err = compile_v2_source(
        "rec_fn.antics",
        r#"fn ping(sim: &mut Sim) {
    pong(sim);
}

fn pong(sim: &mut Sim) {
    ping(sim);
}

#[derive(Default)]
struct Recursive {}

impl Object for Recursive {
    const NAME: &str = "Recursive";
    const GUID: u32 = 0x7F10_000B;
}

impl Recursive {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        ping(sim);
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("recursive fn cycle must fail");
    assert!(
        err.message.contains("recursive function call cycle"),
        "{err}"
    );

    // 1l. `return` inside `defer` rejected
    let err = compile_v2_source(
        "defer_return.antics",
        r#"#[derive(Default)]
struct BadDefer {}

impl Object for BadDefer {
    const NAME: &str = "Bad Defer";
    const GUID: u32 = 0x7F10_000C;
}

impl BadDefer {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        defer {
            return false;
        }
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("return inside defer must fail");
    assert!(
        err.message.contains("cannot exit out of a 'defer'"),
        "{err}"
    );
}

// ===========================================================================
// 2. Semantic Tests: LIFO `defer`, Short-Circuit `&&`/`||`/`!`, `&mut` Helpers,
//    `bool` Params, Extra Template Interactions, Multi-Tile & Multi-Graphic
// ===========================================================================

#[test]
fn lifo_defer_short_circuit_and_mut_ref_helpers_execute_exact_in_vm() {
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "test_pack::util".to_owned(),
        r#"
pub fn bump_and_report(counter: &mut i16, amount: i16, ok: bool) -> bool {
    *counter += amount;
    if !ok {
        return false;
    }
    return true;
}

pub fn mark_done(flag: &mut bool) {
    *flag = true;
}

pub fn clear_done(flag: &mut bool) {
    *flag = false;
}
"#
        .to_owned(),
    );

    let src = r#"use test_pack::util::{bump_and_report, clear_done, mark_done};

struct SemanticsProbe {
    occupied: bool,
    trace: i16,
    side_effects: i16,
    flag: bool,
}

impl Default for SemanticsProbe {
    fn default() -> Self {
        Self {
            occupied: false,
            trace: 0,
            side_effects: 0,
            flag: false,
        }
    }
}

impl Object for SemanticsProbe {
    const NAME: &str = "Semantics Probe";
    const GUID: u32 = 0x7F10_0100;
    const PRICE: u16 = 50;
    const DESCRIPTION: &str = "Exercises LIFO defer, short-circuit &&/||, and &mut helpers.";
    const SPRITE: Sprite = Sprite::procedural("box", #6688AA, #99BBDD, #334455);
}

impl SemanticsProbe {
    const ENABLE_BONUS: bool = true;
    const SKIP_BRANCH: bool = false;

    const FRONT: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    };

    // LIFO defer test: pushes 1 (defer A), then 2 (defer B) -> executes B (*10+2), then A (*10+1) = 21!
    #[interaction("Test LIFO Defer", guard = Self::can_test_lifo_defer)]
    fn test_lifo_defer(&mut self, sim: &mut Sim) {
        with lock(self.occupied) {
            defer {
                self.trace *= 10;
                self.trace += 1;
            }
            defer {
                self.trace *= 10;
                self.trace += 2;
            }
            if SKIP_BRANCH {
                self.trace = 999;
            }
            return true;
        }
    }

    fn can_test_lifo_defer(&self, sim: &Sim) -> bool {
        !self.occupied && ENABLE_BONUS && !SKIP_BRANCH
    }

    // Short-circuit && / || test:
    // - `false && bump_and_report(&mut self.side_effects, 100, true)` MUST NOT run RHS!
    // - `true || bump_and_report(&mut self.side_effects, 100, true)` MUST NOT run RHS!
    // - `bump_and_report(&mut self.side_effects, 1, false) && bump_and_report(&mut self.side_effects, 50, true)`
    //   runs LHS (+1, returns false) and skips RHS!
    // - `bump_and_report(&mut self.side_effects, 2, true) || bump_and_report(&mut self.side_effects, 50, true)`
    //   runs LHS (+2, returns true) and skips RHS!
    // Total side_effects MUST equal 3!
    #[interaction("Test Short Circuit", guard = Self::can_test_short_circuit)]
    fn test_short_circuit(&mut self, sim: &mut Sim) {
        with lock(self.occupied) {
            if bump_and_report(&mut self.side_effects, 1, false) && bump_and_report(&mut self.side_effects, 50, true) {
                self.side_effects += 500;
            }
            if bump_and_report(&mut self.side_effects, 2, true) || bump_and_report(&mut self.side_effects, 50, true) {
                mark_done(&mut self.flag);
            }
        }
        return true;
    }

    fn can_test_short_circuit(&self, sim: &Sim) -> bool {
        !self.occupied
    }

    #[interaction("Reset Flag", guard = Self::can_reset_flag)]
    fn reset_flag(&mut self, sim: &mut Sim) {
        clear_done(&mut self.flag);
        return true;
    }

    fn can_reset_flag(&self, sim: &Sim) -> bool {
        !self.occupied && self.flag
    }
}
"#;

    let compiled = compile_v2_source("probe.antics", src, &cfg).expect("compile probe");
    let report = verify_object_safety(&compiled).expect("verify probe");
    assert!(report.is_ok(), "safety violations: {:?}", report.violations);

    let mut vm = V2VmFixture::from_objects(&[&compiled], 500);
    let obj_id = vm.spawn(0x7F10_0100, 4, 4);

    vm.run_interaction(obj_id, "Test LIFO Defer", None);
    assert_eq!(
        vm.obj_attr(obj_id, 0),
        0,
        "lock released after early return"
    );
    assert_eq!(
        vm.obj_attr(obj_id, 1),
        21,
        "defers must run in strict LIFO order (2 then 1)"
    );

    vm.run_interaction(obj_id, "Test Short Circuit", None);
    assert_eq!(vm.obj_attr(obj_id, 0), 0, "lock released");
    assert_eq!(
        vm.obj_attr(obj_id, 2),
        3,
        "short-circuit && and || must NOT evaluate skipped RHS"
    );
    assert_eq!(
        vm.obj_attr(obj_id, 3),
        1,
        "mark_done(&mut self.flag) must set flag to true"
    );
    vm.run_interaction(obj_id, "Reset Flag", None);
    assert_eq!(
        vm.obj_attr(obj_id, 3),
        0,
        "clear_done(&mut self.flag) must clear flag back to false"
    );
}
