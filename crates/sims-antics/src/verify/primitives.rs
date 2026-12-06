//! Instructions that never take `on_false`, object attribute counts and the primitives the lock prover treats as trapping.

use super::*;

// ============================================================================
// Part 2: Behavioral Trace-Equivalence Checker (`check_bhav_equivalent`)
// ============================================================================

/// Returns whether a SimAntics instruction never takes `on_false` when it succeeds
/// without trapping (meaning its `on_false` branch is architecturally unreachable).
///
/// NOTE: This predicate does **not** mean the instruction is trap-free — see
/// [`primitive_may_trap_in_lock_prover`] for lock-safety trap modeling.
pub(crate) fn is_always_true_instruction(ins: &Instruction) -> bool {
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

/// Conservative trap predicate for primitives inside [`prove_interaction_lock_safety`]:
/// Returns the attribute array length `sims-vm` allocates for an `OBJD` chunk:
/// word 58 read as signed `i16`, clamped to at least 8 (`sims-vm/src/factory.rs:314`).
fn objd_attribute_count(objd: &ObjdChunk) -> usize {
    let raw = objd.words.get(58).copied().unwrap_or(0) as i16;
    usize::try_from(raw).unwrap_or(0).max(8)
}

/// Returns `true` whenever the instruction can raise a VM trap under the current symbolic
/// state (even if `is_always_true_instruction` is true because `on_false` is unreachable).
pub(super) fn primitive_may_trap_in_lock_prover(
    model: &ObjectModel,
    state: &LockState,
    ins: &Instruction,
) -> bool {
    let frame = state.frames.last().expect("non-empty frame stack");
    let ops = &ins.operands;
    let check_param = |p: i16| p < 0 || (p as usize) >= frame.params.len();
    let check_local = |l: i16| l < 0 || (l as usize) >= frame.locals.len();
    match ins.opcode {
        0 => frame.synchronous || check_param(word_i16(ops, 0)),
        6 => ops[1] != 1, // scope > 2 traps 0x2f; accessory lookup (0|2) can trap 0x2f/0x30
        7 => {
            let selector = word_i16(ops, 0);
            let mode = word_i16(ops, 2);
            !(0..=1).contains(&selector)
                || !(0..=2).contains(&mode)
                || (selector == 1 && frame.stack_obj != SymWord::InitialTarget)
        }
        9 => frame.stack_obj != SymWord::InitialTarget,
        10 => ops[0] > 1,
        11 => {
            !(0..=7).contains(&word_i16(ops, 0))
                || frame.stack_obj != SymWord::InitialTarget
                || (ops[2] & 1 != 0)
        }
        12 => {
            let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
            let dst_idx = word_i16(ops, 0);
            let dst_may_trap = if dst_scope > 255 || !is_valid_memory_scope(dst_scope as u8) {
                true
            } else {
                match dst_scope as u8 {
                    // Read-only, float motive, or object/room/world scopes that may trap on write.
                    0 | 3 | 4 | 7 | 14..=21 | 23 | 24 | 26..=38 => true,
                    1 => {
                        frame.stack_obj != SymWord::InitialTarget
                            || dst_idx < 0
                            || model.objds.is_empty()
                            || !model
                                .objds
                                .values()
                                .all(|o| usize::from(dst_idx as u16) < objd_attribute_count(o))
                    }
                    6 => !matches!(dst_idx, 34 | 36),
                    8 => !(0..8).contains(&dst_idx),
                    9 => check_param(dst_idx),
                    10 => dst_idx != 0,
                    11 => {
                        !(0..8).contains(&dst_idx)
                            || !matches!(
                                state.temps[dst_idx as usize],
                                SymWord::Const(t) if (0..8).contains(&t)
                            )
                    }
                    13 => !(0..8).contains(&dst_idx) || frame.stack_obj != SymWord::InitialTarget,
                    22 => {
                        check_param(dst_idx)
                            || frame.stack_obj != SymWord::InitialTarget
                            || model.objds.is_empty()
                            || !matches!(
                                frame.params[dst_idx as usize],
                                SymWord::Const(a)
                                    if a >= 0
                                        && model.objds.values().all(|o| {
                                            usize::from(a as u16) < objd_attribute_count(o)
                                        })
                            )
                    }
                    25 => check_local(dst_idx),
                    _ => true,
                }
            };
            dst_may_trap || frame.stack_obj != SymWord::InitialTarget || (ops[4] & 1 != 0)
        }
        15 => {
            let scope = word_i16(ops, 2);
            let cond_idx = word_i16(ops, 0);
            let safe_read = match scope {
                7 => true,
                8 => (0..8).contains(&cond_idx),
                9 => !check_param(cond_idx),
                25 => !check_local(cond_idx),
                26 => lookup_bcon(model, cond_idx).is_some(),
                _ => false,
            };
            !(safe_read
                && eval_sym_operand(model, state, scope as u8, cond_idx) == SymWord::Const(0))
        }
        16 => {
            frame.stack_obj != SymWord::InitialTarget
                || (ops[2] & 1 != 0)
                || matches!(ops[0], 3 | 4)
        }
        17 | 27 | 44 | 45 => frame.synchronous,
        19 | 24 | 26 | 30 => true,
        21 | 23 | 48 => false,
        22 => {
            let m = word_i16(ops, 0);
            !(0..=3).contains(&m)
                || (m != 0 && frame.synchronous)
                || (matches!(m, 2 | 3) && frame.stack_obj != SymWord::InitialTarget)
        }
        29 => {
            ops[3] & 1 == 0
                && (!matches!(ops[2], 5..=9 | 14..=15)
                    || !is_valid_memory_scope(ops[0])
                    || !is_valid_memory_scope(ops[1]))
        }
        33 => {
            let target = u16::from_le_bytes([ops[4], ops[5]]);
            let mode = u16::from_le_bytes([ops[6], ops[7]]);
            target == 2 || mode > 2 || (target == 1 && frame.stack_obj != SymWord::InitialTarget)
        }
        34 => {
            ops[0] <= 2
                && (!is_valid_memory_scope(ops[1])
                    || (ops[1] == 6 && word_i16(ops, 2) == 34)
                    || (ops[1] == 9 && check_param(word_i16(ops, 2)))
                    || (ops[1] == 25 && check_local(word_i16(ops, 2))))
        }
        35 => {
            frame.synchronous
                || frame.stack_obj != SymWord::InitialTarget
                || (ops[4] & 0x20 != 0 && check_local(word_i16(ops, 0)))
        }
        41 => {
            (ops[0] & 1 != 0 && frame.stack_obj != SymWord::InitialTarget)
                || (ops[3] == 7 && ops[2] == 2 && check_local(word_i16(ops, 0) >> 1))
        }
        47 => frame.synchronous || (word_i16(ops, 0) == 1 && check_param(word_i16(ops, 4))),
        49 => frame.stack_obj != SymWord::InitialTarget,
        50 => {
            // `action_string.rs:83-107`: traps if synchronous, if string is missing, or if
            // `format_text` encounters any `$`-token that can trap (`$Family`, `$Local`, etc.).
            if frame.synchronous {
                return true;
            }
            let table = u16::from_le_bytes([ops[0], ops[1]]);
            let Some(idx) = usize::from(ops[4]).checked_sub(1) else {
                return true;
            };
            match model.string_entries.get(&table).and_then(|t| t.get(idx)) {
                Some(text) => text.contains('$'),
                None => true,
            }
        }
        _ => false,
    }
}

pub(super) fn word_i16(ops: &[u8; 8], offset: usize) -> i16 {
    i16::from_le_bytes([ops[offset], ops[offset + 1]])
}
