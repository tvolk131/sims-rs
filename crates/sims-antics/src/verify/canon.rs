//! Canonical events and operands, compare canonicalization and the operand pads compared trees may differ in.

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

/// Canonicalizes primitive operands by zeroing verified-ignored padding bytes, and by
/// rewriting an encoding the VM reads exactly as another one to that one (Set To Next's
/// explicit stack-object destination).
pub(crate) fn canonicalize_primitive_operands(opcode: u16, ops: [u8; 8]) -> [u8; 8] {
    match opcode {
        // Sleep: word 0 (param_index) only (`sleep.rs:29`).
        0 => [ops[0], ops[1], 0, 0, 0, 0, 0, 0],
        // GenericCall: word 0 (routine) only.
        1 => [ops[0], ops[1], 0, 0, 0, 0, 0, 0],
        // Expression: words 0 and 1 (indices), bytes 5..8 (operator, scopes); byte 4 is
        // never read (`expression.rs:26-27`).
        2 => [ops[0], ops[1], ops[2], ops[3], 0, ops[5], ops[6], ops[7]],
        // FindBestInteraction / Grab / Drop / GosubFoundAction: operands ignored.
        3 | 4 | 5 | 30 => [0; 8],
        // ChangeSuit: index, scope, bit 0 of flags (`change_suit.rs:49-50`).
        6 => [ops[0], ops[1], ops[2] & 1, 0, 0, 0, 0, 0],
        // Refresh: word 0 (target) + word 1 (mode) (`refresh.rs:25`).
        7 => [ops[0], ops[1], ops[2], ops[3], 0, 0, 0, 0],
        // Burn: byte 0 == 1 (in_front), byte 1 bit 0 (any_state) (`burn.rs:136,172`).
        9 => [u8::from(ops[0] == 1), ops[1] & 1, 0, 0, 0, 0, 0, 0],
        // Tutorial: byte 0 (mode) only (`events.rs:22`).
        10 => [ops[0], 0, 0, 0, 0, 0, 0, 0],
        // GetDistanceTo: word 0 (temp), byte 2 bit 0 (has_from), optional from (3..6) (`distance.rs:47-55`).
        11 => {
            if ops[2] & 1 != 0 {
                [ops[0], ops[1], 1, ops[3], ops[4], ops[5], 0, 0]
            } else {
                [ops[0], ops[1], 0, 0, 0, 0, 0, 0]
            }
        }
        // GetDirectionTo: dst (0..4), byte 4 bit 0 (has_from), optional from (5..8) (`direction.rs:45-59`).
        12 => {
            if ops[4] & 1 != 0 {
                [ops[0], ops[1], ops[2], ops[3], 1, ops[5], ops[6], ops[7]]
            } else {
                [ops[0], ops[1], ops[2], ops[3], 0, 0, 0, 0]
            }
        }
        // PushInteraction: menu, object_slot, priority, flags & 0x0F, icon (when bit 0 set) (`push.rs:65-165`).
        13 => [
            ops[0],
            ops[1],
            ops[2],
            ops[3] & 0x0F,
            if ops[3] & 1 != 0 { ops[4] } else { 0 },
            0,
            0,
            0,
        ],
        // FindBestObject: word 0 (func), optional origin when flags & 8, byte 6 (flags) (`find_best_object.rs:153-168`).
        14 => {
            if ops[6] & 8 != 0 {
                [ops[0], ops[1], ops[2], ops[3], ops[4], ops[5], ops[6], 0]
            } else {
                [ops[0], ops[1], 0, 0, 0, 0, ops[6], 0]
            }
        }
        // Breakpoint: word 0 (index) + word 1 (scope) (`debug.rs:32-34`).
        15 => [ops[0], ops[1], ops[2], ops[3], 0, 0, 0, 0],
        // FindLocation: mode, local (when flags & 1), flags & 7 (`find_location.rs:70-128`).
        16 => [
            ops[0],
            if ops[2] & 1 != 0 { ops[1] } else { 0 },
            ops[2] & 7,
            0,
            0,
            0,
            0,
            0,
        ],
        // IdleForInput: word 0 (param_index) + word 1 (allow_push) (`idle.rs:7-9`).
        17 => [ops[0], ops[1], ops[2], ops[3], 0, 0, 0, 0],
        // RemoveObject: word 0 (target) + byte 2 (flags) (`remove.rs:47-53`).
        18 => [ops[0], ops[1], ops[2], 0, 0, 0, 0, 0],
        // MakeNewCharacter: bytes 0..4 (skin, age, sex, species) (`make_character.rs:8-16`).
        19 => [ops[0], ops[1], ops[2], ops[3], 0, 0, 0, 0],
        // RunFunctionalTree: word 0 (function) + byte 2 bit 0 (`run_functional_tree.rs:75-93`).
        20 => [ops[0], ops[1], ops[2] & 1, 0, 0, 0, 0, 0],
        // ShowString: word 0 (table) + word 1 (index); bytes 4..8 unused (`debug.rs:12`).
        21 => [ops[0], ops[1], ops[2], ops[3], 0, 0, 0, 0],
        // LookTowards: word 0 (mode) only (`look_towards.rs:66`).
        22 => [ops[0], ops[1], 0, 0, 0, 0, 0, 0],
        // PlaySound: word 0 (sound_id) + effective stack_obj flag (`sound.rs:41-47`).
        23 => {
            let use_stack = ops[4] != 0xFF && ops[4] & 2 != 0;
            [ops[0], ops[1], 0, 0, if use_stack { 2 } else { 0 }, 0, 0, 0]
        }
        // OldRelationship: byte 0 != 0 (write), col, param, dir, flags & 3 (`relationship.rs:45-64`).
        24 => [
            u8::from(ops[0] != 0),
            ops[1],
            ops[2],
            ops[3],
            ops[4] & 3,
            0,
            0,
            0,
        ],
        // AlterBudget: resolved scope, index, flags & 3, category (`budget.rs:38-50`).
        25 => {
            let scope = match ops[0] {
                0 => 7,
                1 => 9,
                2 => 25,
                _ => ops[1],
            };
            let sel = match scope {
                7 => 0,
                9 => 1,
                25 => 2,
                _ => 3,
            };
            [sel, scope, ops[2], ops[3], ops[4] & 3, 0, ops[6], 0]
        }
        // Relationship: col, dir, flags & 7, local (when dir 2|3), value scope, pad 0, value idx (`relationship.rs:78-179`).
        26 => [
            ops[0],
            ops[1],
            ops[2] & 7,
            if matches!(ops[1], 2 | 3) { ops[3] } else { 0 },
            ops[4],
            0,
            ops[6],
            ops[7],
        ],
        // GoToRelative: byte 2 (location), byte 3 (facing), byte 6 bits 1..=2 (`go_to_slot.rs:278-302`).
        27 => [0, 0, ops[2], ops[3], 0, 0, ops[6] & 6, 0],
        // RunTreeByName: word 0 (table), byte 2 bit 0 (global), byte 4 (index), byte 5 (mode) (`named_tree.rs:60-85`).
        28 => [ops[0], ops[1], ops[2] & 1, 0, ops[4], ops[5], 0, 0],
        // SetMotiveChange: if flags & 1 != 0, clear all (other bytes ignored; `motive_change.rs:52`).
        29 => {
            if ops[3] & 1 != 0 {
                [0, 0, 0, 1, 0, 0, 0, 0]
            } else {
                [ops[0], ops[1], ops[2], 0, ops[4], ops[5], ops[6], ops[7]]
            }
        }
        // SetToNext: when bit 7 of mode is clear, dest scope/index bytes 5 and 7 are ignored
        // and the destination is the stack object, scope 10 index 0 (`set_to_next.rs:119`).
        // A destination that names exactly that (bit 7, scope 10, index byte 0) resolves the
        // same cell through the same `resolve(10, 0, true)` call, so it reads as the default.
        31 => {
            if ops[4] & 0x80 != 0 && !(ops[5] == 10 && ops[7] == 0) {
                ops
            } else {
                [ops[0], ops[1], ops[2], ops[3], ops[4] & 0x7F, 0, ops[6], 0]
            }
        }
        // TestObjectType: GUID (0..4), index (4..6), scope (6); byte 7 ignored (`object_type.rs:6-7`).
        32 => [ops[0], ops[1], ops[2], ops[3], ops[4], ops[5], ops[6], 0],
        // FindWorstMotives: words 2..4 (target, mode); bytes 0..4 unread (`worst_motives.rs:56-68`).
        33 => [0, 0, 0, 0, ops[4], ops[5], ops[6], ops[7]],
        // UiEffect: mode (0); for mode <= 2: scope (1), index (2..4), highlight bit 0 (4) (`ui_effect.rs:324-356`).
        34 => {
            if ops[0] <= 2 {
                [ops[0], ops[1], ops[2], ops[3], ops[4] & 1, 0, 0, 0]
            } else {
                [ops[0], 0, 0, 0, 0, 0, 0, 0]
            }
        }
        // SpecialEffect: bytes 0..6 (duration, kind, size, flags, str_index); bytes 6..8 unread (`special_effect.rs:5-7`).
        35 => [ops[0], ops[1], ops[2], ops[3], ops[4], ops[5], 0, 0],
        // Dialog: every byte is kept. The kind is the low 7 bits of byte 5
        // (`dialog.rs:569`), but the record the dialog leaves in the world copies all
        // eight operands (`dialog.rs:593`, `dialog.rs:641`).
        36 => ops,
        // TestSimInteractingWith: byte 0 == 1 reads scope/index (1..4); otherwise ignores all (`interacting.rs:27-39`).
        37 => {
            if ops[0] == 1 {
                [1, ops[1], ops[2], ops[3], 0, 0, 0, 0]
            } else {
                [0; 8]
            }
        }
        // SetHeadline: word 0 upper bits only read when kind == 7 && index == 2 (`headline.rs:111,198`).
        41 => {
            let (b0, b1) = if ops[3] == 7 && ops[2] == 2 {
                (ops[0], ops[1])
            } else {
                (ops[0] & 1, 0)
            };
            [b0, b1, ops[2], ops[3], ops[4], ops[5], ops[6], ops[7]]
        }
        // CreateObject: bytes 0..7; byte 7 unused (`create.rs:9-10`).
        42 => [ops[0], ops[1], ops[2], ops[3], ops[4], ops[5], ops[6], 0],
        // DropOnto: kind words are zero vs nonzero booleans (`drop_onto.rs:120`).
        43 => {
            let sk = u8::from(word_i16(&ops, 0) != 0);
            let dk = u8::from(word_i16(&ops, 4) != 0);
            [sk, 0, ops[2], ops[3], dk, 0, ops[6], ops[7]]
        }
        // Animate: bytes 3 and 7 unused (`animate.rs:8-10`).
        44 => [ops[0], ops[1], ops[2], 0, ops[4], ops[5], ops[6], 0],
        // RouteTo: word 0 (slot), word 1 (source), byte 4 bit 0 (`go_to_slot.rs:338-388`).
        45 => [ops[0], ops[1], ops[2], ops[3], ops[4] & 1, 0, 0, 0],
        // Snap: word 0 (slot; ignored in modes 1/2), word 1 (mode), byte 4 (flags) (`snap.rs:4-14`).
        46 => {
            let mode = word_i16(&ops, 2);
            if mode == 1 || mode == 2 {
                [0, 0, ops[2], ops[3], ops[4], 0, 0, 0]
            } else {
                [ops[0], ops[1], ops[2], ops[3], ops[4], 0, 0, 0]
            }
        }
        // Reach: word 0 (mode), word 1 != 0 (moves), word 2 (slot_param, mode 1 only) (`reach.rs:106-107,213`).
        47 => {
            let mode = word_i16(&ops, 0);
            let moves = u8::from(word_i16(&ops, 2) != 0);
            if mode == 1 {
                [ops[0], ops[1], moves, 0, ops[4], ops[5], 0, 0]
            } else {
                [ops[0], ops[1], moves, 0, 0, 0, 0, 0]
            }
        }
        // StopAllSounds: word 0 != 0 boolean (`sound.rs:65`).
        48 => {
            let flag = u8::from(i16::from_le_bytes([ops[0], ops[1]]) != 0);
            [flag, 0, 0, 0, 0, 0, 0, 0]
        }
        // NotifyIdle: operands ignored (`notify.rs:24`).
        49 => [0; 8],
        // ActionString: word 0 (table) + byte 4 (index) (`action_string.rs:126-127`).
        50 => [ops[0], ops[1], 0, 0, ops[4], 0, 0, 0],
        // ManageInventory: all 8 bytes used (`inventory.rs:98-121`).
        51 => ops,
        _ => ops,
    }
}

/// Byte `i` is free when no value of it changes what the VM reads from `ops`.
fn free_operand_bytes(opcode: u16, ops: [u8; 8]) -> [bool; 8] {
    let canon = canonicalize_primitive_operands(opcode, ops);
    std::array::from_fn(|i| {
        (0..=u8::MAX).all(|x| {
            let mut probe = ops;
            probe[i] = x;
            canonicalize_primitive_operands(opcode, probe) == canon
        })
    })
}

/// Applies an `.air` `pad` clause to `base`, the plain encoding of a named primitive.
///
/// The result must differ from `base` and read the same in the VM (equal
/// [`canonicalize_primitive_operands`]), so a pad never changes behaviour and every
/// operand string has one spelling.
pub(crate) fn apply_operand_pad(
    opcode: u16,
    base: [u8; 8],
    pad: &OperandPad,
) -> std::result::Result<[u8; 8], String> {
    let mut out = base;
    match pad {
        OperandPad::Fill(value) => {
            let free = free_operand_bytes(opcode, base);
            for (byte, free) in out.iter_mut().zip(free) {
                if free {
                    *byte = *value;
                }
            }
        }
        OperandPad::Bytes(bytes) => {
            let mut previous = None;
            for &(index, value) in bytes {
                let i = usize::from(index);
                if i >= 8 {
                    return Err(format!("pad byte {index} is not an operand byte (0..=7)"));
                }
                if previous.is_some_and(|p| p >= index) {
                    return Err("pad bytes must be listed in ascending order, each once".into());
                }
                previous = Some(index);
                if base[i] == value {
                    return Err(format!("pad byte {index} already holds {value:#04x}"));
                }
                out[i] = value;
            }
        }
    }
    if out == base {
        return Err("pad changes no operand byte".into());
    }
    if canonicalize_primitive_operands(opcode, out) != canonicalize_primitive_operands(opcode, base)
    {
        return Err(format!(
            "pad changes operand bytes primitive {opcode} reads (only bytes the VM ignores can be padded)"
        ));
    }
    Ok(out)
}

/// The `pad` clause that turns `canon` (an encoding the named form spells) into `raw`,
/// preferring `pad 0xNN`. `None` when `raw` reads differently or equals `canon`.
pub(crate) fn operand_pad_for(opcode: u16, canon: [u8; 8], raw: [u8; 8]) -> Option<OperandPad> {
    let first = (0..8).find(|&i| raw[i] != canon[i])?;
    let fill = OperandPad::Fill(raw[first]);
    if apply_operand_pad(opcode, canon, &fill).ok() == Some(raw) {
        return Some(fill);
    }
    let bytes = OperandPad::Bytes(
        (0..8u8)
            .filter(|&i| raw[usize::from(i)] != canon[usize::from(i)])
            .map(|i| (i, raw[usize::from(i)]))
            .collect(),
    );
    (apply_operand_pad(opcode, canon, &bytes).ok() == Some(raw)).then_some(bytes)
}
