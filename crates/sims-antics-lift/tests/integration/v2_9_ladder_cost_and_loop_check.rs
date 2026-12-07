//! Tests for Track 8/9 follow-ups:
//! 1. Verifier `havoc_after_write`: preserving non-aliased tracked cells (`temp[0..8]` and
//!    `my.attr[..]`) across opaque `Expression` writes so literal-bounded `inc_lt`/`dec_gt`
//!    loops finish directly without hitting `max_steps`, while keeping full havoc for
//!    aliasing or callback-capable scopes.
//! 2. Cost-aware post-convergence `try_drop_callee_inherit`: eliminating mid-ladder
//!    collateral damage to `context = inherit` callees and rejecting net-worse drops.
//!
//! Every tree, object name, GUID, and string here is synthetic.

use crate::equiv_helpers::expr;
use sims_antics::compile_v2_source;
use sims_antics::ir::BhavChunk;
use sims_antics::v2::PackResolverConfig;
use sims_antics_lift::{
    DecompileV2Options, DecompileV2Report, TreeCheck, decompile_iff_to_v2_report,
};
use sims_antics_verify::{EquivResult, LiveContext, LiveOptions, check_bhav_live_equivalent};
use sims_formats::behavior::Instruction;
use sims_formats::iff::Iff;

const T: u8 = 0xFE;
const F: u8 = 0xFF;

// Expression scopes and operators.
const MY_ATTR: u8 = 0;
const STACK_ATTR: u8 = 1;
const STACK_DATA: u8 = 4;
const GLOBAL: u8 = 6;
const LIT: u8 = 7;
const TEMP: u8 = 8;
const STACK_OBJ: u8 = 10;
const TEMP_BY_TEMP: u8 = 11;
const STACK_TEMP: u8 = 13;
const MY_PERSON: u8 = 18;
const LOCAL: u8 = 25;

const ADD: u8 = 3;
const SET: u8 = 5;
const FLAG_CLEAR: u8 = 10;
const INC_LT: u8 = 11;
const DEC_GT: u8 = 17;

fn tree(id: u16, args: u8, locals: u16, instructions: Vec<Instruction>) -> BhavChunk {
    BhavChunk {
        id,
        label: format!("SynthTree{id}"),
        format: 0x8002,
        kind: 0,
        args,
        locals,
        revision: 0,
        instructions,
        trailing: Vec::new(),
    }
}

fn live_with(a: &BhavChunk, b: &BhavChunk, ctx: &LiveContext, opts: &LiveOptions) -> EquivResult {
    check_bhav_live_equivalent(a, ctx, b, ctx, opts)
}

mod opaque_write_havoc {
    use super::*;

    /// A `temp[0] inc_lt 17` loop whose body clears flags on `stack.attr[6]` finishes in ~20
    /// instructions rather than blowing past `max_steps`, because `stack.attr` cannot alias
    /// `me.temps`.
    #[test]
    fn temp_inc_lt_loop_with_stack_attr_write_proves_under_tight_step_cap() {
        // Tree A: do-while loop clearing flags 9..17 on stack.attr[6].
        let a = tree(
            4400,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 9), 1, F),
                expr((STACK_ATTR, 6), FLAG_CLEAR, (TEMP, 0), 2, F),
                expr((TEMP, 0), INC_LT, (LIT, 17), 1, T),
            ],
        );
        // Tree B: same loop laid out in reverse node order (tests live-output proof, not
        // byte-identity).
        let b = tree(
            4400,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 9), 2, F),
                expr((TEMP, 0), INC_LT, (LIT, 17), 2, T),
                expr((STACK_ATTR, 6), FLAG_CLEAR, (TEMP, 0), 1, F),
            ],
        );
        let ctx = LiveContext::default();
        let opts = LiveOptions {
            behavioral: true,
            max_steps: 64,
            ..LiveOptions::default()
        };
        let res = live_with(&a, &b, &ctx, &opts);
        assert!(
            matches!(res, EquivResult::Equivalent { .. }),
            "expected Equivalent under max_steps=64, got {res:?}"
        );
    }

    /// A `temp[0] inc_lt 6` loop writing `my.person[8]` or `stack.data[0]` also keeps its
    /// `temp[0]` counter concrete and proves under a tight step cap.
    #[test]
    fn temp_inc_lt_loop_with_person_and_data_writes_proves() {
        let a = tree(
            4401,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 0), 1, F),
                expr((MY_PERSON, 8), SET, (TEMP, 0), 2, F),
                expr((STACK_DATA, 0), ADD, (TEMP, 0), 3, F),
                expr((TEMP, 0), INC_LT, (LIT, 6), 1, T),
            ],
        );
        let b = tree(
            4401,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 0), 3, F),
                expr((TEMP, 0), INC_LT, (LIT, 6), 3, T),
                expr((STACK_DATA, 0), ADD, (TEMP, 0), 1, F),
                expr((MY_PERSON, 8), SET, (TEMP, 0), 2, F),
            ],
        );
        let ctx = LiveContext::default();
        let opts = LiveOptions {
            behavioral: true,
            max_steps: 64,
            ..LiveOptions::default()
        };
        let res = live_with(&a, &b, &ctx, &opts);
        assert!(
            matches!(res, EquivResult::Equivalent { .. }),
            "expected Equivalent, got {res:?}"
        );
    }

    /// A `my.attr[0] inc_lt 6` loop writing `stack.data[0]` preserves `my.attr[0]` because
    /// object data words never alias attributes.
    #[test]
    fn attr_inc_lt_loop_with_stack_data_write_proves() {
        let a = tree(
            4402,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 0), 1, F),
                expr((STACK_DATA, 0), ADD, (MY_ATTR, 0), 2, F),
                expr((MY_ATTR, 0), INC_LT, (LIT, 6), 1, T),
            ],
        );
        let b = tree(
            4402,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 0), 2, F),
                expr((MY_ATTR, 0), INC_LT, (LIT, 6), 2, T),
                expr((STACK_DATA, 0), ADD, (MY_ATTR, 0), 1, F),
            ],
        );
        let ctx = LiveContext {
            my_attribute_count: 4,
            ..LiveContext::default()
        };
        let opts = LiveOptions {
            behavioral: true,
            max_steps: 64,
            ..LiveOptions::default()
        };
        let res = live_with(&a, &b, &ctx, &opts);
        assert!(
            matches!(res, EquivResult::Equivalent { .. }),
            "expected Equivalent, got {res:?}"
        );
    }

    fn assert_not_equiv_by_cell(res: &EquivResult, what: &str) {
        assert!(
            !matches!(res, EquivResult::Equivalent { .. }),
            "{what} must not prove Equivalent, got {res:?}"
        );
        if let EquivResult::Inconclusive { reason } = res {
            assert!(
                !reason.contains("scratch-pointer") && !reason.contains("last result"),
                "{what} must fail on cell value rather than scratch/last_result: {reason}"
            );
        }
    }

    /// Adversarial: writing `stack.attr[0]` CAN overwrite `my.attr[0]` when `stack_obj == me`,
    /// so `my.attr[0]` must NOT be treated as preserved across a `stack.attr` write.
    #[test]
    fn stack_attr_write_still_havocs_my_attr() {
        // Both trees end with an `Expression` write into `temp[0]` so scratch-pointer state and
        // `last_result` match; only the preserved vs havoced `my.attr[0]` value differs.
        let a = tree(
            4403,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 1), 1, F),
                expr((STACK_ATTR, 0), SET, (LIT, 2), 2, F),
                expr((TEMP, 0), SET, (MY_ATTR, 0), T, F),
            ],
        );
        let b = tree(
            4403,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 1), 1, F),
                expr((STACK_ATTR, 0), SET, (LIT, 2), 2, F),
                expr((TEMP, 0), SET, (LIT, 1), T, F),
            ],
        );
        let ctx = LiveContext {
            my_attribute_count: 4,
            ..LiveContext::default()
        };
        let opts = LiveOptions {
            behavioral: true,
            ..LiveOptions::default()
        };
        let res = live_with(&a, &b, &ctx, &opts);
        assert_not_equiv_by_cell(&res, "stack.attr write havocing my.attr");
    }

    /// Adversarial: writing `stack.temp[0]` (scope 13) CAN overwrite `temp[0]` when
    /// `stack_obj == me`, so `temp[0]` must NOT be preserved across it.
    #[test]
    fn stack_temp_write_still_havocs_temp() {
        let a = tree(
            4404,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 1), 1, F),
                expr((STACK_TEMP, 0), SET, (LIT, 2), 2, F),
                expr((TEMP, 1), SET, (TEMP, 0), T, F),
            ],
        );
        let b = tree(
            4404,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 1), 1, F),
                expr((STACK_TEMP, 0), SET, (LIT, 2), 2, F),
                expr((TEMP, 1), SET, (LIT, 1), T, F),
            ],
        );
        let ctx = LiveContext::default();
        let opts = LiveOptions {
            behavioral: true,
            ..LiveOptions::default()
        };
        let res = live_with(&a, &b, &ctx, &opts);
        assert_not_equiv_by_cell(&res, "stack.temp write havocing temp");
    }

    /// Adversarial: writing `temp[temp[1]]` (scope 11) CAN overwrite `temp[0]`, so `temp[0]`
    /// must NOT be preserved across it.
    #[test]
    fn indirect_temp_write_still_havocs_temp() {
        let a = tree(
            4405,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 1), 1, F),
                expr((TEMP, 1), SET, (LIT, 0), 2, F),
                expr((TEMP_BY_TEMP, 1), SET, (LIT, 2), 3, F),
                expr((TEMP, 2), SET, (TEMP, 0), T, F),
            ],
        );
        let b = tree(
            4405,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 1), 1, F),
                expr((TEMP, 1), SET, (LIT, 0), 2, F),
                expr((TEMP_BY_TEMP, 1), SET, (LIT, 2), 3, F),
                expr((TEMP, 2), SET, (LIT, 1), T, F),
            ],
        );
        let ctx = LiveContext::default();
        let opts = LiveOptions {
            behavioral: true,
            ..LiveOptions::default()
        };
        let res = live_with(&a, &b, &ctx, &opts);
        assert_not_equiv_by_cell(&res, "scope 11 write havocing temp");
    }

    /// Adversarial: writing `global[3]` (scope 6) can trigger a placement callback in co-op
    /// mode, so it must havoc both `temp` and `my.attr`.
    #[test]
    fn global_write_still_havocs_temps_and_attrs() {
        let ctx = LiveContext {
            my_attribute_count: 4,
            ..LiveContext::default()
        };
        let opts = LiveOptions {
            behavioral: true,
            ..LiveOptions::default()
        };

        // Temp check:
        let a_temp = tree(
            4406,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 1), 1, F),
                expr((GLOBAL, 3), SET, (LIT, 5), 2, F),
                expr((TEMP, 1), SET, (TEMP, 0), T, F),
            ],
        );
        let b_temp = tree(
            4406,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 1), 1, F),
                expr((GLOBAL, 3), SET, (LIT, 5), 2, F),
                expr((TEMP, 1), SET, (LIT, 1), T, F),
            ],
        );
        let res_temp = live_with(&a_temp, &b_temp, &ctx, &opts);
        assert_not_equiv_by_cell(&res_temp, "global write havocing temp");

        // Attribute check:
        let a_attr = tree(
            4406,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 1), 1, F),
                expr((GLOBAL, 3), SET, (LIT, 5), 2, F),
                expr((TEMP, 1), SET, (MY_ATTR, 0), T, F),
            ],
        );
        let b_attr = tree(
            4406,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 1), 1, F),
                expr((GLOBAL, 3), SET, (LIT, 5), 2, F),
                expr((TEMP, 1), SET, (LIT, 1), T, F),
            ],
        );
        let res_attr = live_with(&a_attr, &b_attr, &ctx, &opts);
        assert_not_equiv_by_cell(&res_attr, "global write havocing my.attr");
    }

    /// Adversarial: writing `stack_obj` (scope 10) must still advance the epoch so
    /// `SymKey::StackObject(epoch)` is invalidated.
    #[test]
    fn stack_obj_write_still_invalidates_stack_obj_symbol() {
        let a = tree(
            4407,
            0,
            1,
            vec![
                expr((LOCAL, 0), SET, (STACK_OBJ, 0), 1, F),
                expr((STACK_OBJ, 0), SET, (LIT, 1), 2, F),
                expr((TEMP, 0), SET, (STACK_OBJ, 0), T, F),
            ],
        );
        let b = tree(
            4407,
            0,
            1,
            vec![
                expr((LOCAL, 0), SET, (STACK_OBJ, 0), 1, F),
                expr((STACK_OBJ, 0), SET, (LIT, 1), 2, F),
                expr((TEMP, 0), SET, (LOCAL, 0), T, F),
            ],
        );
        let ctx = LiveContext::default();
        let opts = LiveOptions {
            behavioral: true,
            ..LiveOptions::default()
        };
        let res = live_with(&a, &b, &ctx, &opts);
        assert_not_equiv_by_cell(&res, "stack_obj write invalidating StackObject symbol");
    }

    /// Adversarial: a real divergence in `temp[0]` after a `stack.attr` write is still
    /// caught.
    #[test]
    fn temp_divergence_after_stack_attr_write_is_caught() {
        let a = tree(
            4408,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 5), 1, F),
                expr((STACK_ATTR, 2), SET, (LIT, 1), T, F),
            ],
        );
        let b = tree(
            4408,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 5), 1, F),
                expr((STACK_ATTR, 2), SET, (LIT, 1), 2, F),
                expr((TEMP, 0), SET, (LIT, 6), T, F),
            ],
        );
        let ctx = LiveContext::default();
        let opts = LiveOptions {
            behavioral: true,
            ..LiveOptions::default()
        };
        let res = live_with(&a, &b, &ctx, &opts);
        assert!(
            !matches!(res, EquivResult::Equivalent { .. }),
            "divergent final temp[0] must not prove Equivalent, got {res:?}"
        );
    }

    /// Opaque `INC_LT` (`op = 11`) on `stack.attr[0]` exercises both successors of the
    /// `matches!(op, 11 | 17)` branch in `havoc_after_write`, preserving `temp[0]` along both
    /// the true and false paths.
    #[test]
    fn opaque_inc_lt_preserves_temp_on_both_branches() {
        // Tree A reads `temp[0]` into `temp[1]` on both the true and false successors of
        // `stack.attr[0] inc_lt 5`; Tree B writes literal `7` directly on both successors.
        // Both end with `scratch = Expression`, so equivalence holds iff `temp[0] == 7` is
        // preserved across both successors of the opaque `INC_LT`.
        let a = tree(
            4409,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 7), 1, F),
                expr((STACK_ATTR, 0), INC_LT, (LIT, 5), 2, 3),
                expr((TEMP, 1), SET, (TEMP, 0), T, F),
                expr((TEMP, 1), SET, (TEMP, 0), F, T),
            ],
        );
        let b = tree(
            4409,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 7), 1, F),
                expr((STACK_ATTR, 0), INC_LT, (LIT, 5), 2, 3),
                expr((TEMP, 1), SET, (LIT, 7), T, F),
                expr((TEMP, 1), SET, (LIT, 7), F, T),
            ],
        );
        let ctx = LiveContext::default();
        let opts = LiveOptions {
            behavioral: true,
            ..LiveOptions::default()
        };
        let res = live_with(&a, &b, &ctx, &opts);
        assert!(
            matches!(res, EquivResult::Equivalent { .. }),
            "expected Equivalent across both opaque INC_LT successors, got {res:?}"
        );
    }

    /// Adversarial: opaque `DEC_GT` (`op = 17`) on `stack.attr[0]` must still havoc
    /// `my.attr[0]` independently along BOTH the true and false successors, with identical
    /// scratch-pointer state and `last_result` on every exit.
    #[test]
    fn opaque_dec_gt_still_havocs_my_attr_on_both_branches() {
        let ctx = LiveContext {
            my_attribute_count: 4,
            ..LiveContext::default()
        };
        let opts = LiveOptions {
            behavioral: true,
            ..LiveOptions::default()
        };

        // True successor only differs (false successor is identical in A and B):
        let a_true = tree(
            4410,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 3), 1, F),
                expr((STACK_ATTR, 0), DEC_GT, (LIT, 0), 2, 3),
                expr((TEMP, 0), SET, (MY_ATTR, 0), T, F),
                expr((TEMP, 0), SET, (LIT, 9), F, T),
            ],
        );
        let b_true = tree(
            4410,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 3), 1, F),
                expr((STACK_ATTR, 0), DEC_GT, (LIT, 0), 2, 3),
                expr((TEMP, 0), SET, (LIT, 3), T, F),
                expr((TEMP, 0), SET, (LIT, 9), F, T),
            ],
        );
        let res_true = live_with(&a_true, &b_true, &ctx, &opts);
        assert_not_equiv_by_cell(&res_true, "opaque DEC_GT true successor havocing my.attr");

        // False successor only differs (true successor is identical in A and B):
        let a_false = tree(
            4410,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 3), 1, F),
                expr((STACK_ATTR, 0), DEC_GT, (LIT, 0), 2, 3),
                expr((TEMP, 0), SET, (LIT, 9), T, F),
                expr((TEMP, 0), SET, (MY_ATTR, 0), F, T),
            ],
        );
        let b_false = tree(
            4410,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 3), 1, F),
                expr((STACK_ATTR, 0), DEC_GT, (LIT, 0), 2, 3),
                expr((TEMP, 0), SET, (LIT, 9), T, F),
                expr((TEMP, 0), SET, (LIT, 3), F, T),
            ],
        );
        let res_false = live_with(&a_false, &b_false, &ctx, &opts);
        assert_not_equiv_by_cell(&res_false, "opaque DEC_GT false successor havocing my.attr");
    }
}

mod cost_aware_callee_inherit {
    use super::*;

    fn compile_and_lift(src: &str, behavioral: bool) -> DecompileV2Report {
        let obj = compile_v2_source("synth_ladder.antics", src, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("must compile: {e}\n{src}"));
        let iff = Iff::parse(obj.iff_bytes).expect("parse iff");
        let opts = DecompileV2Options {
            validate: true,
            behavioral,
            ..DecompileV2Options::default()
        };
        decompile_iff_to_v2_report(&iff, &opts).expect("decompile")
    }

    /// A shared `context = inherit` callee called from both contexts must NOT be knocked off
    /// `keep_layout` or suffer collateral damage when a caller has raw statements; and
    /// dropping `inherit` must be rejected when it would force multiple other callers raw.
    #[test]
    fn shared_inherit_callee_is_not_damaged_and_keeps_inherit_when_drop_is_worse() {
        let src = r#"struct SynthSharedCallee {
    slot_a: i16,
    slot_b: i16,
}

impl Default for SynthSharedCallee {
    fn default() -> Self {
        Self {
            slot_a: 0,
            slot_b: 0,
        }
    }
}

impl Object for SynthSharedCallee {
    const NAME: &str = "Synth Shared Callee";
    const GUID: u32 = 0x7E00_0411;
}

impl SynthSharedCallee {
    // Sim-context caller with an unspellable raw op that calls shared callee 4310.
    #[bhav(id = 4300, label = "Use A", locals = 1)]
    fn use_a(&mut self, sim: &mut Sim) {
        raw {
            my.motive[1] := 2;
            op 0x0002 (0x00, 0x00, 0x01, 0x00, 0x77, 0x05, 0x0a, 0x07);
            if !call 4310(temps) {
                return error;
            }
            return true;
        }
    }

    // Multiple object-context callers that depend on 4310 keeping `context = inherit`.
    #[bhav(id = 4301, label = "Obj B", locals = 0)]
    fn obj_b(&mut self) -> bool {
        self.slot_a = 1;
        shared_step(me)?;
        return true;
    }

    #[bhav(id = 4302, label = "Obj C", locals = 0)]
    fn obj_c(&mut self) -> bool {
        self.slot_b = 2;
        shared_step(me)?;
        return true;
    }

    #[bhav(id = 4303, label = "Obj D", locals = 0)]
    fn obj_d(&mut self) -> bool {
        self.slot_a = 3;
        shared_step(me)?;
        return true;
    }

    // Shared callee: proves cleanly with `context = inherit` and `keep_layout` (duplicate
    // `return true` tails in both branches).
    #[bhav(id = 4310, label = "Shared Step", locals = 0, keep_layout)]
    fn shared_step(me: &mut Actor) -> bool {
        if temp[0] == 1 {
            temp[1] = 10;
            return true;
        } else {
            temp[1] = 20;
            return true;
        }
    }
}
"#;
        let report = compile_and_lift(src, false);
        assert!(
            !report
                .trees
                .iter()
                .any(|t| matches!(t.check, TreeCheck::Different(_))),
            "must have 0 Different: {:?}",
            report.trees
        );
        let callee = report.trees.iter().find(|t| t.id == 4310).expect("4310");
        assert_eq!(
            callee.raw_statements, 0,
            "callee 4310 must stay 0 raw:\n{}",
            report.source
        );
        for cid in [4301, 4302, 4303] {
            let t = report.trees.iter().find(|t| t.id == cid).expect("caller");
            assert_eq!(
                t.raw_statements, 0,
                "object caller {cid} must stay 0 raw (callee must keep inherit):\n{}",
                report.source
            );
        }
        assert!(
            report.source.contains("fn shared_step(me: &"),
            "callee 4310 should keep its `me` parameter:\n{}",
            report.source
        );
    }

    /// Positive + rollback end-to-end test:
    /// - With one degraded Sim-context caller `4300` calling neutral callee `4310`, dropping
    ///   `context = inherit` from `4310` lets `4300` shed raw statements while preserving every
    ///   tree's final verdict, so `try_drop_callee_inherit` accepts the drop (whereas behavioral
    ///   mode leaves `4310` with `context = inherit`).
    /// - Adding enough clean Sim-context callers of `4310` makes the exact same drop net-worse,
    ///   so `try_drop_callee_inherit` attempts the drop, rolls it back cleanly, and keeps
    ///   `context = inherit` on `4310` with 0 raw statements on every clean caller.
    #[test]
    fn beneficial_drop_removes_callee_inherit_and_extra_callers_roll_it_back() {
        let base_body = r#"#[derive(Default)]
struct SynthInheritTradeoff {
    slot_a: i16,
    slot_b: i16,
}

impl Object for SynthInheritTradeoff {
    const NAME: &str = "Synth Inherit Tradeoff";
    const GUID: u32 = 0x7E00_0412;
}

impl SynthInheritTradeoff {
    #[bhav(id = 4300, label = "Use Main", locals = 1)]
    fn use_main(&mut self, sim: &mut Sim, lot: &mut Lot, world: &mut World) -> bool {
        if sim.motive.energy < 50 {
            sim.motive.energy += 10;
        }
        raw {
            // A constant comparison triggers `keep_literal_compares` on the ladder so `4300`
            // is eligible for `try_drop_callee_inherit`; the three padded `stack_obj` writes
            // stay raw (`#[pad4]` refuses `stack_obj`). While `4310` has `context = inherit`,
            // `while check_helper()` splits them into three separate `raw` statements;
            // dropping `inherit` from `4310` merges them into one `raw` block.
            if 1 == 1 {
                my.motive[5] += 1;
            }
            op 0x0002 (0x00, 0x00, 0x01, 0x00, 0x77, 0x05, 0x0a, 0x07);
            while call 4310(temps) {
                op 0x0002 (0x00, 0x00, 0x02, 0x00, 0x77, 0x05, 0x0a, 0x07);
                op 0x0002 (0x00, 0x00, 0x04, 0x00, 0x77, 0x05, 0x0a, 0x07);
                op 0x0002 (0x00, 0x00, 0x05, 0x00, 0x77, 0x05, 0x0a, 0x07);
            }
            op 0x0002 (0x00, 0x00, 0x03, 0x00, 0x77, 0x05, 0x0a, 0x07);
        }
        return true;
    }

    // Neutral callee (`sim_ctx = false`): eligible for `context = inherit` because `4300`
    // calls it from Sim context.
    #[bhav(id = 4310, label = "Check Helper", args = 0, locals = 0)]
    fn check_helper(&mut self) -> bool {
        return temp[0] == 0;
    }
EXTRA_CALLERS
}"#;
        let single_caller = base_body.replace("EXTRA_CALLERS", "");
        // 1. Behavioral mode does NOT run `try_drop_callee_inherit`, confirming `4310` is
        //    initially eligible for `context = inherit`.
        let report_beh = compile_and_lift(&single_caller, true);
        assert!(
            report_beh.source.contains("fn check_helper(me: &"),
            "callee 4310 must be inherit-eligible in behavioral mode:\n{}",
            report_beh.source
        );
        let beh_4300 = report_beh
            .trees
            .iter()
            .find(|t| t.id == 4300)
            .expect("4300");

        // 2. Strict mode drops `context = inherit` from `4310` because folding `while call 4310`
        //    into one raw statement strictly reduces `4300`'s reported raw statements while
        //    keeping every tree proven.
        let report_single = compile_and_lift(&single_caller, false);
        assert!(
            !report_single
                .trees
                .iter()
                .any(|t| matches!(t.check, TreeCheck::Different(_))),
            "single-caller strict lift must have 0 Different: {:?}",
            report_single.trees
        );
        assert!(
            !report_single.source.contains("fn check_helper(me: &"),
            "strict mode should drop the `me` parameter of 4310:\n{}",
            report_single.source
        );
        let strict_4300 = report_single
            .trees
            .iter()
            .find(|t| t.id == 4300)
            .expect("4300");
        let strict_4310 = report_single
            .trees
            .iter()
            .find(|t| t.id == 4310)
            .expect("4310");
        assert!(
            matches!(
                strict_4300.check,
                TreeCheck::Identical | TreeCheck::Equivalent
            ) && matches!(
                strict_4310.check,
                TreeCheck::Identical | TreeCheck::Equivalent
            ),
            "both trees must stay proven: 4300={:?}, 4310={:?}",
            strict_4300.check,
            strict_4310.check
        );
        // Dropping `inherit` merges the padded writes and the loop into one `raw` block.
        // (Since v3.1 Wave 2B a behavioral lift spells the padded writes, which it may
        // since it compares no bytes, so it is no yardstick for the strict count.)
        let _ = beh_4300;
        let strict_use_main = report_single
            .source
            .split("fn use_main")
            .nth(1)
            .and_then(|rest| rest.split("fn check_helper").next())
            .expect("use_main");
        assert_eq!(
            strict_use_main.matches("raw {").count(),
            1,
            "dropping inherit should leave 4300 one raw block:\n{}",
            report_single.source
        );
        assert!(
            strict_use_main.contains("while call 4310(temps)"),
            "{}",
            report_single.source
        );

        // 3. Adding three clean Sim-context callers of `4310` makes dropping `inherit` net-worse
        //    (+3 forced raw calls > 2 saved raw statements), so `try_drop_callee_inherit` rolls
        //    back and retains `context = inherit`.
        let extra = r#"
    #[bhav(id = 4301, label = "Sim B", locals = 0)]
    fn sim_b(&mut self, sim: &mut Sim) -> bool {
        sim.motive.energy += 1;
        raw { if !call 4310(temps) { return false; } }
        return true;
    }

    #[bhav(id = 4302, label = "Sim C", locals = 0)]
    fn sim_c(&mut self, sim: &mut Sim) -> bool {
        sim.motive.hunger += 1;
        raw { if !call 4310(temps) { return false; } }
        return true;
    }

    #[bhav(id = 4303, label = "Sim D", locals = 0)]
    fn sim_d(&mut self, sim: &mut Sim) -> bool {
        sim.motive.comfort += 1;
        raw { if !call 4310(temps) { return false; } }
        return true;
    }
"#;
        let many_callers = base_body.replace("EXTRA_CALLERS", extra);
        let report_many = compile_and_lift(&many_callers, false);
        assert!(
            !report_many
                .trees
                .iter()
                .any(|t| matches!(t.check, TreeCheck::Different(_))),
            "multi-caller strict lift must have 0 Different: {:?}",
            report_many.trees
        );
        assert!(
            report_many.source.contains("fn check_helper(me: &"),
            "with extra Sim callers, 4310 must keep its `me` parameter:\n{}",
            report_many.source
        );
        for cid in [4301, 4302, 4303, 4310] {
            let t = report_many
                .trees
                .iter()
                .find(|t| t.id == cid)
                .expect("tree");
            assert_eq!(
                t.raw_statements, 0,
                "tree {cid} must remain 0 raw after rollback:\n{}",
                report_many.source
            );
        }
    }
}
