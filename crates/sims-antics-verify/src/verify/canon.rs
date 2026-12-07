//! Canonical events and operands and compare canonicalization.

use super::*;

/// Canonical operand key for symbolic equivalence, stripping architecturally ignored
/// padding bytes verified against `sims-vm/src/primitives/*.rs`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum CanonEvent {
    /// Observable `Expression` assignment (to external/shared state, or mutating compare).
    ExprAssign {
        lhs_scope: u8,
        lhs_idx: i16,
        op: u8,
        rhs: CanonOperand,
    },
    /// World-interacting primitive or subroutine call with canonicalized effective operands.
    Primitive { opcode: u16, operands: [u8; 8] },
}

pub(super) fn is_global_34(scope: u8, idx: i16) -> bool {
    scope == 6 && idx == 34
}

pub(super) fn bhav_uses_global_34(bhav: &BhavChunk) -> bool {
    bhav.instructions.iter().any(|ins| match ins.opcode {
        2 => {
            is_global_34(ins.operands[6], word_i16(&ins.operands, 0))
                || is_global_34(ins.operands[7], word_i16(&ins.operands, 2))
        }
        8 => {
            (u16::from_le_bytes([ins.operands[2], ins.operands[3]]) == 6
                && word_i16(&ins.operands, 0) == 34)
                || (u16::from_le_bytes([ins.operands[6], ins.operands[7]]) == 6
                    && word_i16(&ins.operands, 4) == 34)
        }
        11 => ins.operands[2] & 1 != 0 && is_global_34(ins.operands[3], word_i16(&ins.operands, 4)),
        12 => {
            (u16::from_le_bytes([ins.operands[2], ins.operands[3]]) == 6
                && word_i16(&ins.operands, 0) == 34)
                || (ins.operands[4] & 1 != 0
                    && is_global_34(ins.operands[5], word_i16(&ins.operands, 6)))
        }
        15 => word_i16(&ins.operands, 2) == 6 && word_i16(&ins.operands, 0) == 34,
        // `UI Effect` (opcode 34) reads Global 34 / scratch pointers (`ui_effect.rs:371`), and
        // any dynamic tree callback (`FindBestInteraction`, `FindBestObject`, `RunFunctionalTree`,
        // `RunTreeByName`, `GosubFoundAction`, `Reach`) or subroutine call can invoke a callee on
        // the actor's stack that observes the scratch pointer.
        3 | 14 | 20 | 28 | 30 | 34 | 47 | 256..=u16::MAX => true,
        _ => false,
    })
}

pub(super) fn canonicalize_compare(
    op: u8,
    lhs: CanonOperand,
    rhs: CanonOperand,
    on_true: u8,
    on_false: u8,
    can_commute: bool,
) -> Option<(CanonPred, u8, u8)> {
    let both_pure = can_commute && lhs.is_pure() && rhs.is_pure();
    // Constant-fold only when both sides are concrete pure constants.
    if let (CanonOperand::Const(l), CanonOperand::Const(r)) = (lhs, rhs)
        && both_pure
        && let Some(val) = eval_expr_compare(l, op, r)
    {
        return Some((CanonPred::Const(val), on_true, on_false));
    }

    match op {
        // lhs == rhs
        2 => {
            if lhs == rhs && both_pure {
                return Some((CanonPred::Const(true), on_true, on_false));
            }
            let (a, b) = if both_pure && rhs < lhs {
                (rhs, lhs)
            } else {
                (lhs, rhs)
            };
            Some((CanonPred::Eq(a, b), on_true, on_false))
        }
        // lhs != rhs  <=>  !(lhs == rhs)
        16 => {
            if lhs == rhs && both_pure {
                return Some((CanonPred::Const(false), on_true, on_false));
            }
            let (a, b) = if both_pure && rhs < lhs {
                (rhs, lhs)
            } else {
                (lhs, rhs)
            };
            Some((CanonPred::Eq(a, b), on_false, on_true))
        }
        // lhs < rhs
        1 => Some(canonicalize_lt(lhs, rhs, on_true, on_false, both_pure)),
        // lhs >= rhs  <=>  !(lhs < rhs)
        14 => Some(canonicalize_lt(lhs, rhs, on_false, on_true, both_pure)),
        // lhs > rhs
        0 => {
            if both_pure {
                Some(canonicalize_lt(rhs, lhs, on_true, on_false, true))
            } else {
                // Keep exact LHS/RHS evaluation order for external memory operands.
                match rhs {
                    CanonOperand::Const(c) if c < i16::MAX => Some((
                        CanonPred::Lt(lhs, CanonOperand::Const(c + 1)),
                        on_false,
                        on_true,
                    )),
                    _ => Some((CanonPred::Gt(lhs, rhs), on_true, on_false)),
                }
            }
        }
        // lhs <= rhs  <=>  !(lhs > rhs)
        15 => {
            if both_pure {
                Some(canonicalize_lt(rhs, lhs, on_false, on_true, true))
            } else {
                match rhs {
                    CanonOperand::Const(c) if c < i16::MAX => Some((
                        CanonPred::Lt(lhs, CanonOperand::Const(c + 1)),
                        on_true,
                        on_false,
                    )),
                    _ => Some((CanonPred::Gt(lhs, rhs), on_false, on_true)),
                }
            }
        }
        // flag_test
        8 => Some((CanonPred::FlagTest(lhs, rhs), on_true, on_false)),
        _ => None,
    }
}

/// Normalizes integer `<` inequalities with literal bounds without reordering external memory reads.
fn canonicalize_lt(
    lhs: CanonOperand,
    rhs: CanonOperand,
    on_true: u8,
    on_false: u8,
    both_pure: bool,
) -> (CanonPred, u8, u8) {
    if lhs == rhs && both_pure {
        return (CanonPred::Const(false), on_true, on_false);
    }
    // `Const(c) < x` <=> `x > c` <=> `!(x < c + 1)` when both are pure and `c < i16::MAX`.
    if both_pure
        && let CanonOperand::Const(c) = lhs
        && !matches!(rhs, CanonOperand::Const(_))
        && c < i16::MAX
    {
        return (
            CanonPred::Lt(rhs, CanonOperand::Const(c + 1)),
            on_false,
            on_true,
        );
    }
    // `x < Const(i16::MIN)` is always false (only fold when `lhs` is pure so faults/LOCKOUT aren't dropped).
    if both_pure && matches!(rhs, CanonOperand::Const(i16::MIN)) {
        return (CanonPred::Const(false), on_true, on_false);
    }
    (CanonPred::Lt(lhs, rhs), on_true, on_false)
}
