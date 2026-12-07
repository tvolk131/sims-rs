//! Instructions that never take `on_false`, and operand words.

use super::*;

/// Returns whether a SimAntics instruction never takes `on_false` when it succeeds
/// without trapping (meaning its `on_false` branch is architecturally unreachable):
/// [`crate::prim_schema::Prim::always_true`].
///
/// NOTE: This predicate does **not** mean the instruction is trap-free — see
/// `primitive_may_trap_in_lock_prover` for lock-safety trap modeling.
pub fn is_always_true_instruction(ins: &Instruction) -> bool {
    crate::prim_schema::always_true(ins.opcode, &ins.operands)
}

/// Whether `ins` never takes its false branch: [`is_always_true_instruction`], or Random
/// Number, which draws and branches true ([`crate::prim_schema::Branch::Draws`]). Random stays
/// out of [`is_always_true_instruction`] because the checkers model its draw on their own; this
/// is the predicate the compiler's `dead_false = error`, the lift's pins and the checkers'
/// successor sets use.
pub fn never_branches_false(ins: &Instruction) -> bool {
    crate::prim_schema::never_branches_false(ins.opcode, &ins.operands)
}

pub fn word_i16(ops: &[u8; 8], offset: usize) -> i16 {
    i16::from_le_bytes([ops[offset], ops[offset + 1]])
}
