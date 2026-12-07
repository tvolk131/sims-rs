//! Tree builders and verdict assertions shared by the BHAV equivalence test modules
//! (`behavioral_equiv`, `equiv_pilot_upgrades`, `equiv_round2`, `equiv_round3`, `live_equiv`,
//! and the synthetic trees of `v2_9_ladder_cost_and_loop_check` and `v2_15_zero_temp_phase2`).

use sims_antics::encode::encode_bhav;
use sims_antics::ir::BhavChunk;
use sims_antics_verify::{
    EquivResult, IffEquivOptions, IffEquivReport, LiveContext, LiveOptions, ResourceVerdict,
    check_bhav_live_equivalent, check_iff_equivalent,
};
use sims_formats::behavior::Instruction;
use sims_formats::iff::{ChunkData, write as write_iff};

// ---- trees ---------------------------------------------------------------------------------

/// An instruction: primitive `opcode` with `operands`, branching to `on_true` / `on_false`.
pub fn prim(opcode: u16, operands: [u8; 8], on_true: u8, on_false: u8) -> Instruction {
    Instruction {
        opcode,
        on_true,
        on_false,
        operands,
    }
}

/// An Expression (opcode 2) instruction comparing or assigning `lhs` `op` `rhs`, each a
/// `(scope, data)` pair.
pub fn expr(lhs: (u8, i16), op: u8, rhs: (u8, i16), on_true: u8, on_false: u8) -> Instruction {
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

/// Tree `id` (labelled `Tree{id}`) with `args` arguments, `locals` locals and `instructions`.
pub fn tree(id: u16, args: u8, locals: u16, instructions: Vec<Instruction>) -> BhavChunk {
    BhavChunk {
        id,
        label: format!("Tree{id}"),
        format: 0x8002,
        kind: 0,
        args,
        locals,
        revision: 0,
        instructions,
        trailing: Vec::new(),
    }
}

/// `bhav` as an IFF BHAV chunk under its own label.
#[track_caller]
pub fn bhav_chunk(bhav: &BhavChunk) -> ChunkData {
    ChunkData {
        tag: *b"BHAV",
        id: bhav.id,
        flags: 0x10,
        label: bhav.label.clone(),
        data: encode_bhav(bhav).expect("encode_bhav"),
    }
}

/// An IFF file of `chunks`.
#[track_caller]
pub fn file(chunks: Vec<ChunkData>) -> Vec<u8> {
    write_iff(&chunks).expect("write")
}

/// Alter Budget (25) operands taking the amount from `local[slot]`.
pub fn budget_from(slot: i16) -> [u8; 8] {
    let mut ops = [2, 0, 0, 0, 0, 0, 0, 0];
    ops[2..4].copy_from_slice(&slot.to_le_bytes());
    ops
}

// ---- checks --------------------------------------------------------------------------------

/// Live options with behavioral mode on.
pub fn behavioral() -> LiveOptions {
    LiveOptions {
        behavioral: true,
        ..LiveOptions::default()
    }
}

/// The live verdict on `a` and `b`, each under an empty context.
pub fn live_with(a: &BhavChunk, b: &BhavChunk, opts: &LiveOptions) -> EquivResult {
    let ctx = LiveContext::default();
    check_bhav_live_equivalent(a, &ctx, b, &ctx, opts)
}

/// The whole-file verdict on IFF files `a` and `b` with `live` options.
#[track_caller]
pub fn check(a: &[u8], b: &[u8], live: LiveOptions) -> IffEquivReport {
    let opts = IffEquivOptions {
        live,
        ..IffEquivOptions::default()
    };
    check_iff_equivalent(a, b, &opts).expect("check")
}

/// The verdict `report` gives resource `id`.
#[track_caller]
pub fn verdict_of(report: &IffEquivReport, id: u16) -> &ResourceVerdict {
    let Some(resource) = report.resources.iter().find(|r| r.id == id) else {
        panic!("no resource #{id}: {report:#?}");
    };
    &resource.verdict
}

/// Asserts `result` is `Equivalent`.
#[track_caller]
pub fn assert_equivalent(result: &EquivResult) {
    assert!(
        matches!(result, EquivResult::Equivalent { .. }),
        "expected Equivalent, got {result:?}"
    );
}

/// Asserts `result` is not `Equivalent`.
#[track_caller]
pub fn assert_not_equivalent(result: &EquivResult) {
    assert!(
        !matches!(result, EquivResult::Equivalent { .. }),
        "expected a non-Equivalent verdict, got {result:?}"
    );
}

/// Asserts `result` is `Inconclusive`.
#[track_caller]
pub fn assert_inconclusive(result: &EquivResult) {
    assert!(
        matches!(result, EquivResult::Inconclusive { .. }),
        "expected Inconclusive, got {result:?}"
    );
}
