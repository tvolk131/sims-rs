//! Object attribute counts and the primitives the lock prover treats as trapping.

use super::*;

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
    // Whether reading an operand (`memory.rs` locate) may fail: only a literal, a temp in
    // `0..8`, a parameter or local inside the frame and a known constant are sure reads.
    let read_may_fault = |scope: u8, idx: i16| match scope {
        7 => false,
        8 => !(0..8).contains(&idx),
        9 => check_param(idx),
        25 => check_local(idx),
        26 => lookup_bcon(model, idx).is_none(),
        _ => true,
    };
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
        // Burn creates and places fire, which runs the fire's own trees (`burn.rs`).
        9 => true,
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
        // Find Location takes the object off the lot and puts it back, running its
        // placement callback, and each step can fail (`find_location.rs`).
        16 => true,
        // Idle For Input reads its parameter slot (`idle.rs:100`) even when it waits.
        17 => frame.synchronous || check_param(word_i16(ops, 0)),
        // Go To Relative Position fails natively only for an actor that is not a person
        // (`go_to_slot.rs:434`), and an interaction's actor is one.
        27 => frame.synchronous,
        // Animate Sim reads a parameter for its clip and names the clip from the stack
        // object under flag 0x04 (`animate.rs:174`, `animate.rs:762`), and stores an event
        // in a local under flag 0x20, else in parameter 0 (`animate.rs:341`).
        44 => {
            let flags = ops[5];
            frame.synchronous
                || (flags & 0x04 != 0
                    && (check_param(word_i16(ops, 0)) || frame.stack_obj != SymWord::InitialTarget))
                || if flags & 0x20 != 0 {
                    check_local(i16::from(ops[2]))
                } else {
                    frame.params.is_empty()
                }
        }
        // Go To Routing Slot fails without its stack object (0x34), for a source other
        // than a parameter, a number or a lot slot (0x25), and for a parameter past the
        // frame (`go_to_slot.rs:340`).
        45 => {
            let source = word_i16(ops, 2);
            frame.synchronous
                || frame.stack_obj != SymWord::InitialTarget
                || !(0..=2).contains(&source)
                || (source == 0 && check_param(word_i16(ops, 0)))
        }
        // Set To Next resolves its destination for writing (0x13) and then fails for an
        // unknown mode (0x1e), a family cursor that is not a person (0x1c) or a beside
        // reference that is missing (`set_to_next.rs:127`, `:383`, `:481`, `:555`).
        31 => {
            let dest_may_fail = ops[4] & 0x80 != 0 && {
                let idx = i16::from(ops[7]);
                match ops[5] {
                    8 => !(0..8).contains(&idx),
                    9 => check_param(idx),
                    25 => check_local(idx),
                    _ => true,
                }
            };
            dest_may_fail || !matches!(ops[4] & 0x7f, 0..=6 | 8)
        }
        // Remove Object Instance fails natively only for a mode past 2; a missing object
        // gives false (`remove.rs:47`).
        18 => !(0..=2).contains(&word_i16(ops, 0)),
        // Find Best Object fails natively only for an origin read from an operand
        // (`find_best_object.rs:170`); otherwise it measures from the actor.
        14 => ops[6] & 8 != 0,
        // Alter Budget fails for a category past 8 and on its amount's read (`budget.rs:44`).
        25 => {
            let scope = match ops[0] {
                0 => 7,
                1 => 9,
                2 => 25,
                _ => ops[1],
            };
            ops[6] > 8 || read_may_fault(scope, word_i16(ops, 2))
        }
        // Dialog waits for its answer unless it only informs, and opens a special panel
        // from kind 5 on, whose pickers check people (`dialog.rs`, `dialog/pickers.rs`). Its
        // text's tokens fail natively only for an actor that is not a person
        // (`dialog/passes.rs:178`); the rest of their failures are the port's.
        36 => (ops[5] & 0x7f) >= 5 || (frame.synchronous && ops[7] & 1 == 0),
        // Manage Inventory fails when its owner, read from temp 4 under flag 0x2000, is not a
        // person (`inventory.rs:102`); the actor itself is one.
        51 => u16::from_le_bytes([ops[2], ops[3]]) & 0x2000 != 0,
        19 | 24 | 26 | 30 => true,
        22 => {
            let m = word_i16(ops, 0);
            !(0..=3).contains(&m)
                || (m != 0 && frame.synchronous)
                || (matches!(m, 2 | 3) && frame.stack_obj != SymWord::InitialTarget)
        }
        // Set Motive Change reads its amount and stop (`motive_change.rs:58`).
        29 => {
            ops[3] & 1 == 0
                && (!matches!(ops[2], 5..=9 | 14..=15)
                    || read_may_fault(ops[0], word_i16(ops, 4))
                    || read_may_fault(ops[1], word_i16(ops, 6)))
        }
        // Find 5 Worst Motives fails when the chosen object is not a person
        // (`worst_motives.rs:65`), which the stack object may be.
        33 => {
            let target = u16::from_le_bytes([ops[4], ops[5]]);
            let mode = u16::from_le_bytes([ops[6], ops[7]]);
            target != 0 || mode > 2
        }
        // UI Effect reads its operand; modes 0 and 1 also run the portrait lookup, which
        // can fail (`ui_effect.rs:491`).
        34 => match ops[0] {
            0 | 1 => true,
            2 => read_may_fault(ops[1], word_i16(ops, 2)),
            _ => false,
        },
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
        // Show String and the two sound primitives only read the frame.
        21 | 23 | 48 => false,
        // A tree this object does not hold (a global or semi-global call) is foreign code,
        // which the prover takes neither to fail nor to write this object's lock words.
        opcode if opcode >= 256 => false,
        // Every other primitive has a native failing path in `sims-vm` (an operand read, a
        // missing or wrong kind of object, an unknown mode), or no port at all.
        _ => true,
    }
}
