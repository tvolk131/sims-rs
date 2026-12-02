//! Canonical assignments, silent steps and the `check_bhav_equivalent` entry points.

use super::*;

fn eval_canon_assign(
    lhs: CanonOperand,
    op: u8,
    rhs: CanonOperand,
    interner: &mut SymInterner,
) -> CanonOperand {
    if op == 5 {
        return rhs;
    }
    if let (CanonOperand::Const(l), CanonOperand::Const(r)) = (lhs, rhs) {
        let l32 = i32::from(l);
        let r32 = i32::from(r);
        let computed = match op {
            3 => Some(l32 + r32),
            4 => Some(l32 - r32),
            6 => Some(l32 * r32),
            7 if r32 != 0 => Some(l32 / r32),
            9 if (0..=16).contains(&r32) => Some(l32 | 1i32.wrapping_shl((r32 - 1) as u32)),
            10 if (0..=16).contains(&r32) => Some(l32 & !1i32.wrapping_shl((r32 - 1) as u32)),
            12 if r32 != 0 => Some(i32::from(l.wrapping_abs()) % i32::from(r.wrapping_abs())),
            13 => Some(l32 & r32),
            18 => Some(l32 | r32),
            19 => Some(l32 ^ r32),
            20 if r32 >= 0 => Some((r32 as u32).isqrt() as i32),
            _ => None,
        };
        if let Some(v) = computed {
            return CanonOperand::Const(v as i16);
        }
    }
    interner.intern_op(op, lhs, rhs)
}

/// Checks whether a node is a pure silent step (a no-op comparison like `0 == 0`
/// or a non-trapping write to a frame-private local/param).
///
/// Disabled when `uses_global_34` is true because every `Expression` initializes the
/// VM scratch pointer (`expression.rs:51`), which is observable to subsequent Global 34 reads.
fn try_silent_step(
    bhav: &BhavChunk,
    pc: u8,
    env: &mut LocalEnv,
    interner: &mut SymInterner,
    uses_global_34: bool,
) -> Option<u8> {
    if uses_global_34 || matches!(pc, TARGET_ERROR..=TARGET_FALSE) {
        return None;
    }
    let ins = bhav.instructions.get(usize::from(pc))?;
    if ins.opcode != 2 {
        return None;
    }
    let lhs_idx = word_i16(&ins.operands, 0);
    let rhs_idx = word_i16(&ins.operands, 2);
    let op = ins.operands[5];
    let lhs_scope = ins.operands[6];
    let rhs_scope = ins.operands[7];

    // 1. Constant-folded pure comparison (e.g., `0 == 0` jump node emitted by `lower.rs`).
    //    Never fold a read of an uninitialized `InitLocal` (the VM may trap on unreadable
    //    pointer fragments inherited from prior frames, `interpreter.rs:1271`).
    if matches!(op, 0 | 1 | 2 | 8 | 14 | 15 | 16)
        && (lhs_scope == 7 || env.is_frame_private(lhs_scope, lhs_idx))
        && (rhs_scope == 7 || env.is_frame_private(rhs_scope, rhs_idx))
    {
        let lhs = env.read(lhs_scope, lhs_idx);
        let rhs = env.read(rhs_scope, rhs_idx);
        if matches!(lhs, CanonOperand::InitLocal(_)) || matches!(rhs, CanonOperand::InitLocal(_)) {
            return None;
        }
        if let Some((CanonPred::Const(b), t, f)) =
            canonicalize_compare(op, lhs, rhs, ins.on_true, ins.on_false, true)
        {
            return Some(if b { t } else { f });
        }
        // Non-trapping pure comparison with identical targets is a pure jump.
        if ins.on_true == ins.on_false
            && (op != 8 || matches!(rhs, CanonOperand::Const(r) if (0..=16).contains(&r)))
        {
            return Some(ins.on_true);
        }
    }

    // 2. Pure non-trapping assignment to a frame-private local/param from a literal or
    //    frame-private slot (e.g., `idle()` saving/restoring `param[0]`, or constant folding).
    if matches!(op, 3..=7 | 9 | 10 | 12 | 13 | 18 | 19 | 20)
        && env.is_frame_private(lhs_scope, lhs_idx)
        && (rhs_scope == 7 || env.is_frame_private(rhs_scope, rhs_idx))
    {
        let lhs = env.read(lhs_scope, lhs_idx);
        let rhs = env.read(rhs_scope, rhs_idx);
        // Plain overwrite (`=`, `sqrt`) only reads RHS; read-modify-write ops also read LHS.
        let reads_uninit_local = matches!(rhs, CanonOperand::InitLocal(_))
            || (!matches!(op, 5 | 20) && matches!(lhs, CanonOperand::InitLocal(_)));
        if reads_uninit_local {
            return None;
        }
        // Only step silently if guaranteed not to trap (no div/mod by 0, valid flag/sqrt).
        let safe = match op {
            7 | 12 => matches!(rhs, CanonOperand::Const(r) if r != 0),
            9 | 10 => matches!(rhs, CanonOperand::Const(r) if (0..=16).contains(&r)),
            20 => matches!(rhs, CanonOperand::Const(r) if r >= 0),
            _ => true,
        };
        if safe {
            let new_val = eval_canon_assign(lhs, op, rhs, interner);
            env.write(lhs_scope, lhs_idx, new_val);
            return Some(ins.on_true);
        }
    }

    None
}

pub(super) fn advance_silent(
    bhav: &BhavChunk,
    mut pc: u8,
    env: &mut LocalEnv,
    interner: &mut SymInterner,
    limit: usize,
    uses_global_34: bool,
) -> std::result::Result<u8, String> {
    if limit == 0 {
        return Ok(pc);
    }
    for _ in 0..limit {
        let Some(next) = try_silent_step(bhav, pc, env, interner, uses_global_34) else {
            return Ok(pc);
        };
        pc = next;
    }
    Err(format!(
        "exceeded {limit} silent local/no-op steps (possible silent cycle at node {pc})"
    ))
}

/// Checks whether two BHAV chunks `a` and `b` are behaviorally trace-equivalent
/// using CFG canonicalization + bounded symbolic bisimulation.
///
/// - Ignores dead/unreachable nodes, Edith node renumbering/reordering, unused
///   operand padding bytes, and unreachable `on_false` targets on always-true primitives.
/// - Models pure `Expression` (`0x0002`) arithmetic and comparisons over symbolic/concrete `i16`.
/// - Models world-interacting primitives and subroutines as canonical trace events.
/// - Never reports false positives: returns [`EquivResult::Inconclusive`] if
///   bounds are exceeded or a layout-dependent call's callee arity is unknown.
#[must_use]
pub fn check_bhav_equivalent(a: &BhavChunk, b: &BhavChunk, opts: &EquivOptions) -> EquivResult {
    check_bhav_equivalent_with_arities(a, b, opts, None)
}

/// Like [`check_bhav_equivalent`], additionally accepting a known `(tree_id -> arg_count)`
/// map so inline subroutine calls (`opcode >= 256`) can be verified soundly even when
/// callers are reordered or pass >4 inline arguments across adjacent instruction bytes.
#[must_use]
pub fn check_bhav_equivalent_with_arities(
    a: &BhavChunk,
    b: &BhavChunk,
    opts: &EquivOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
) -> EquivResult {
    lockstep_traced(
        a,
        b,
        opts,
        callee_arities,
        None,
        &mut LockstepTrace::default(),
    )
}
