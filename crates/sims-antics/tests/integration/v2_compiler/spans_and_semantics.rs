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
        r#"
object "Bad Color" {
    guid: 0x7F10_0001;
    sprite: Sprite::procedural("cot", #12345, #AABBCC, #112233);
}
"#,
        &empty_cfg,
    )
    .expect_err("5-digit hex color must fail");
    assert!(err.span.is_some(), "expected span on error: {err}");
    assert!(err.message.contains("invalid hex color"), "{err}");

    // 1b. Nested `state { ... }` block rejected explicitly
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

    // 1c. Missing required template parameter
    let err = compile_v2_source(
        "missing_param.antics",
        r#"
template BedBase {
    const energy_step: i16;
    const cycles: i16 = 3;
}
object "Incomplete Cot" from BedBase {
    guid: 0x7F10_0003;
}
"#,
        &empty_cfg,
    )
    .expect_err("missing required param must fail");
    assert!(err.span.is_some(), "{err}");
    assert!(
        err.message
            .contains("missing required constant 'energy_step'"),
        "{err}"
    );

    // 1d. Unknown parameter assignment
    let err = compile_v2_source(
        "unknown_param.antics",
        r#"
template BedBase {
    const cycles: i16 = 3;
}
object "Bad Param Cot" from BedBase {
    guid: 0x7F10_0004;
    const bogus_param = true;
}
"#,
        &empty_cfg,
    )
    .expect_err("unknown param must fail");
    assert!(err.span.is_some(), "{err}");
    assert!(
        err.message
            .contains("unknown template constant 'bogus_param'"),
        "{err}"
    );

    // 1e. Duplicate state declaration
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

    // 1f. Context safety: `sim` referenced in `init`
    let err = compile_v2_source(
        "sim_in_init.antics",
        r#"
object "Bad Init" {
    guid: 0x7F10_0006;
    impl Object {
        fn init(&mut self) {
            sim.motive.energy += 10;
        }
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
        r#"
object "Self Motive" {
    guid: 0x7F10_0007;
    interaction "Oops" {
        run(&mut self, sim) {
            self.motive.energy += 10;
            return true;
        }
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
        r#"
object "Sim State" {
    guid: 0x7F10_0008;
    state occupied: bool = false;
    interaction "Oops" {
        guard(&self, sim) => !sim.occupied,
        run(&mut self, sim) { return true; }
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
        r#"
fn secret_helper(sim: Sim) {
    sim.motive.fun += 5;
}
"#
        .to_owned(),
    );
    let err = compile_v2_source(
        "import_priv.antics",
        r#"
use demo::helpers::secret_helper;
object "Try Private" {
    guid: 0x7F10_0009;
    interaction "Run" {
        run(&mut self, sim) {
            secret_helper(sim);
            return true;
        }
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
        "use demo::b::fb;\npub fn fa(sim: Sim) { fb(sim); }\n".to_owned(),
    );
    cycle_cfg.virtual_modules.insert(
        "demo::b".to_owned(),
        "use demo::a::fa;\npub fn fb(sim: Sim) { fa(sim); }\n".to_owned(),
    );
    let err = compile_v2_source(
        "cycle_use.antics",
        r#"
use demo::a::fa;
object "Cycle" {
    guid: 0x7F10_000A;
    interaction "Go" { run(&mut self, sim) { fa(sim); return true; } }
}
"#,
        &cycle_cfg,
    )
    .expect_err("cyclic use import must fail");
    assert!(err.message.contains("cyclic module import"), "{err}");

    // 1k. Recursive helper function cycle rejected
    let err = compile_v2_source(
        "rec_fn.antics",
        r#"
fn ping(sim: Sim) { pong(sim); }
fn pong(sim: Sim) { ping(sim); }
object "Recursive" {
    guid: 0x7F10_000B;
    interaction "Go" {
        run(&mut self, sim) {
            ping(sim);
            return true;
        }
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
        r#"
object "Bad Defer" {
    guid: 0x7F10_000C;
    interaction "Go" {
        run(&mut self, sim) {
            defer {
                return false;
            }
            return true;
        }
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

    let src = r#"
use test_pack::util::{bump_and_report, clear_done, mark_done};

object "Semantics Probe" {
    guid: 0x7F10_0100;
    price: 50;
    description: "Exercises LIFO defer, short-circuit &&/||, and &mut helpers.";
    sprite: Sprite::procedural("box", #6688AA, #99BBDD, #334455);

    const enable_bonus: bool = true;
    const skip_branch: bool = false;

    state occupied: bool = false;
    state trace: i16 = 0;
    state side_effects: i16 = 0;
    state flag: bool = false;

    const front: Slot = Slot {
        kind: routing,
        offset: [0.0, -0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    };

    // LIFO defer test: pushes 1 (defer A), then 2 (defer B) -> executes B (*10+2), then A (*10+1) = 21!
    interaction "Test LIFO Defer" {
        guard(&self, sim) => !self.occupied && enable_bonus && !skip_branch,
        run(&mut self, sim) {
            with lock(self.occupied) {
                defer {
                    self.trace *= 10;
                    self.trace += 1;
                }
                defer {
                    self.trace *= 10;
                    self.trace += 2;
                }
                if skip_branch {
                    self.trace = 999;
                }
                return true;
            }
        }
    }

    // Short-circuit && / || test:
    // - `false && bump_and_report(&mut self.side_effects, 100, true)` MUST NOT run RHS!
    // - `true || bump_and_report(&mut self.side_effects, 100, true)` MUST NOT run RHS!
    // - `bump_and_report(&mut self.side_effects, 1, false) && bump_and_report(&mut self.side_effects, 50, true)`
    //   runs LHS (+1, returns false) and skips RHS!
    // - `bump_and_report(&mut self.side_effects, 2, true) || bump_and_report(&mut self.side_effects, 50, true)`
    //   runs LHS (+2, returns true) and skips RHS!
    // Total side_effects MUST equal 3!
    interaction "Test Short Circuit" {
        guard(&self, sim) => !self.occupied,
        run(&mut self, sim) {
            with lock(self.occupied) {
                if bump_and_report(&mut self.side_effects, 1, false)
                    && bump_and_report(&mut self.side_effects, 50, true)
                {
                    self.side_effects += 500;
                }
                if bump_and_report(&mut self.side_effects, 2, true)
                    || bump_and_report(&mut self.side_effects, 50, true)
                {
                    mark_done(&mut self.flag);
                }
            }
            return true;
        }
    }

    interaction "Reset Flag" {
        guard(&self, sim) => !self.occupied && self.flag,
        run(&mut self, sim) {
            clear_done(&mut self.flag);
            return true;
        }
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
