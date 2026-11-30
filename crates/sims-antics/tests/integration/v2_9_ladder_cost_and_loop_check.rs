//! Tests for Track 8/9 follow-ups:
//! 1. Verifier `havoc_after_write`: preserving non-aliased tracked cells (`temp[0..8]` and
//!    `my.attr[..]`) across opaque `Expression` writes so literal-bounded `inc_lt`/`dec_gt`
//!    loops finish directly without hitting `max_steps`, while keeping full havoc for
//!    aliasing or callback-capable scopes.
//! 2. Cost-aware post-convergence `try_drop_callee_inherit`: eliminating mid-ladder
//!    collateral damage to `context = inherit` callees and rejecting net-worse drops.
//!
//! Every tree, object name, GUID, and string here is synthetic.

use sims_antics::ir::BhavChunk;
use sims_antics::v2::{
    DecompileV2Options, DecompileV2Report, PackResolverConfig, TreeCheck,
    decompile_iff_to_v2_report,
};
use sims_antics::{
    EquivResult, LiveContext, LiveOptions, check_bhav_live_equivalent, compile_v2_source,
};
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

const EQ: u8 = 2;
const ADD: u8 = 3;
const SET: u8 = 5;
const FLAG_CLEAR: u8 = 10;
const INC_LT: u8 = 11;

fn expr(lhs: (u8, i16), op: u8, rhs: (u8, i16), on_true: u8, on_false: u8) -> Instruction {
    let mut operands = [0u8; 8];
    operands[0..2].copy_from_slice(&lhs.1.to_le_bytes());
    operands[2..4].copy_from_slice(&rhs.1.to_le_bytes());
    operands[5] = op;
    operands[6] = lhs.0;
    operands[7] = rhs.0;
    Instruction {
        opcode: 2,
        on_true,
        on_false,
        operands,
    }
}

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

    /// Adversarial: writing `stack.attr[0]` CAN overwrite `my.attr[0]` when `stack_obj == me`,
    /// so `my.attr[0]` must NOT be treated as preserved across a `stack.attr` write.
    #[test]
    fn stack_attr_write_still_havocs_my_attr() {
        let a = tree(
            4403,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 1), 1, F),
                expr((STACK_ATTR, 0), SET, (LIT, 2), 2, F),
                expr((MY_ATTR, 0), EQ, (LIT, 1), T, F),
            ],
        );
        let b = tree(
            4403,
            0,
            0,
            vec![
                expr((MY_ATTR, 0), SET, (LIT, 1), 1, F),
                expr((STACK_ATTR, 0), SET, (LIT, 2), T, F),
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
        assert!(
            !matches!(res, EquivResult::Equivalent { .. }),
            "stack.attr write must havoc my.attr, got {res:?}"
        );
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
                expr((TEMP, 0), EQ, (LIT, 1), T, F),
            ],
        );
        let b = tree(
            4404,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 1), 1, F),
                expr((STACK_TEMP, 0), SET, (LIT, 2), T, F),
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
            "stack.temp write must havoc temp, got {res:?}"
        );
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
                expr((TEMP, 0), EQ, (LIT, 1), T, F),
            ],
        );
        let b = tree(
            4405,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 1), 1, F),
                expr((TEMP, 1), SET, (LIT, 0), 2, F),
                expr((TEMP_BY_TEMP, 1), SET, (LIT, 2), T, F),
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
            "scope 11 write must havoc temp, got {res:?}"
        );
    }

    /// Adversarial: writing `global[3]` (scope 6) can trigger a placement callback in co-op
    /// mode, so it must havoc both `temp` and `my.attr`.
    #[test]
    fn global_write_still_havocs_temps_and_attrs() {
        let a = tree(
            4406,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 1), 1, F),
                expr((GLOBAL, 3), SET, (LIT, 5), 2, F),
                expr((TEMP, 0), EQ, (LIT, 1), T, F),
            ],
        );
        let b = tree(
            4406,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (LIT, 1), 1, F),
                expr((GLOBAL, 3), SET, (LIT, 5), T, F),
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
            "global write must havoc temp, got {res:?}"
        );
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
                expr((STACK_OBJ, 0), EQ, (LOCAL, 0), T, F),
            ],
        );
        let b = tree(
            4407,
            0,
            1,
            vec![
                expr((LOCAL, 0), SET, (STACK_OBJ, 0), 1, F),
                expr((STACK_OBJ, 0), SET, (LIT, 1), T, F),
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
            "stack_obj write must invalidate StackObject symbol, got {res:?}"
        );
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
        let src = r#"object "Synth Shared Callee" {
    guid: 0x7E00_0411;
    state slot_a: i16;
    state slot_b: i16;

    // Sim-context caller with an unspellable raw op that calls shared callee 4310.
    #[bhav(id = 4300, label = "Use A", locals = 1)]
    fn use_a(sim: Sim) {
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
    fn obj_b() {
        self.slot_a = 1;
        shared_step()?;
        return true;
    }

    #[bhav(id = 4302, label = "Obj C", locals = 0)]
    fn obj_c() {
        self.slot_b = 2;
        shared_step()?;
        return true;
    }

    #[bhav(id = 4303, label = "Obj D", locals = 0)]
    fn obj_d() {
        self.slot_a = 3;
        shared_step()?;
        return true;
    }

    // Shared callee: proves cleanly with `context = inherit` and `keep_layout` (duplicate
    // `return true` tails in both branches).
    #[bhav(id = 4310, label = "Shared Step", locals = 0, context = inherit, keep_layout)]
    fn shared_step() {
        if temp[0] == 1 {
            temp[1] = 10;
            return true;
        } else {
            temp[1] = 20;
            return true;
        }
    }
}"#;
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
            report.source.contains("context = inherit"),
            "callee 4310 should retain context = inherit:\n{}",
            report.source
        );
    }
}
