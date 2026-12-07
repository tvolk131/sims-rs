//! Instructions that never take `on_false`, and operand words.

use super::*;

/// Returns whether a SimAntics instruction never takes `on_false` when it succeeds
/// without trapping (meaning its `on_false` branch is architecturally unreachable).
///
/// NOTE: This predicate does **not** mean the instruction is trap-free — see
/// `primitive_may_trap_in_lock_prover` for lock-safety trap modeling.
pub fn is_always_true_instruction(ins: &Instruction) -> bool {
    match ins.opcode {
        0 => true,                             // Sleep (yields until done, then branches true)
        6 => true,                             // ChangeSuit (`change_suit.rs:66`)
        7 => true,                             // Refresh (`refresh.rs:36,42,53,56`)
        11 => true,                            // GetDistanceTo (`distance.rs:69`)
        12 => true,                            // GetDirectionTo (`direction.rs:88`)
        15 => true,                            // Breakpoint (`debug.rs:37`)
        16 => ins.operands[0] == 1, // FindLocation mode 1 (take off lot, `find_location.rs:122`)
        21 => true,                 // ShowString (`debug.rs:41`)
        22 => word_i16(&ins.operands, 0) == 0, // LookTowards mode 0 (`look_towards.rs:84`)
        23 => true,                 // PlaySound (`sound.rs:61`)
        24 => ins.operands[4] & 1 == 0, // OldRelationship without fail-if-missing (`relationship.rs:62,161`)
        26 => ins.operands[2] & 1 == 0, // Relationship without fail-if-missing (`relationship.rs:161`)
        29 => true, // SetMotiveChange / ClearMotiveChanges (`motive_change.rs:54,70`)
        33 => true, // FindWorstMotives (`worst_motives.rs:97`)
        34 => true, // UiEffect (`ui_effect.rs:358`)
        35 => true, // SpecialEffect (`special_effect.rs:110,113`)
        41 => true, // SetHeadline (`headline.rs:123..176`)
        48 => true, // StopAllSounds (`sound.rs:71`)
        49 => true, // NotifyIdle (`notify.rs:36,64`)
        50 => true, // ActionString (`action_string.rs:102,105,120`)
        2 => matches!(ins.operands[5], 3..=7 | 9 | 10 | 12 | 13 | 18 | 19 | 20),
        _ => false,
    }
}

/// Whether `ins` never takes its false branch: [`is_always_true_instruction`], or Random
/// Number (opcode 8), which draws or faults and never branches false (`random.rs` returns
/// `Ok(true)` on every path that does not trap). Random stays out of
/// [`is_always_true_instruction`] because the checkers model its draw on their own; this is
/// the predicate the compiler's `dead_false = error` and the lift's pins use.
pub(crate) fn never_branches_false(ins: &Instruction) -> bool {
    ins.opcode == 8 || is_always_true_instruction(ins)
}

pub fn word_i16(ops: &[u8; 8], offset: usize) -> i16 {
    i16::from_le_bytes([ops[offset], ops[offset + 1]])
}
