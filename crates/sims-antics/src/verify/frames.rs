//! Frame reads and writes of each primitive.

use super::*;

pub(super) enum FrameCheckErr {
    Divergence(String),
    Inconclusive(String),
}

pub(super) fn check_primitive_frame_reads(
    opcode: u16,
    ops: &[u8; 8],
    env_a: &LocalEnv,
    env_b: &LocalEnv,
) -> std::result::Result<(), FrameCheckErr> {
    let check_op = |scope: u8, idx: i16, label: &str| -> std::result::Result<(), FrameCheckErr> {
        let effective_scope = if scope == 22 { 9 } else { scope };
        if matches!(effective_scope, 9 | 25) {
            if env_a.has_slot(effective_scope, idx) != env_b.has_slot(effective_scope, idx) {
                return Err(FrameCheckErr::Divergence(format!(
                    "{label} frame-bounds divergence for scope {effective_scope}[{idx}]"
                )));
            }
            let va = env_a.read(effective_scope, idx);
            let vb = env_b.read(effective_scope, idx);
            if va != vb {
                return Err(FrameCheckErr::Divergence(format!(
                    "{label} value divergence: {va:?} != {vb:?}"
                )));
            }
        }
        Ok(())
    };
    let check_dst = |scope: u8, idx: i16, label: &str| -> std::result::Result<(), FrameCheckErr> {
        if scope == 22 {
            return check_op(9, idx, label);
        }
        if matches!(scope, 9 | 25) && env_a.has_slot(scope, idx) != env_b.has_slot(scope, idx) {
            return Err(FrameCheckErr::Divergence(format!(
                "{label} destination frame-bounds divergence for scope {scope}[{idx}]"
            )));
        }
        Ok(())
    };
    for frame_use in primitive_frame_uses(opcode, ops) {
        match frame_use {
            FrameUse::Read(scope, idx, label) => check_op(scope, idx, label)?,
            FrameUse::Dst(scope, idx, label) => check_dst(scope, idx, label)?,
            FrameUse::AllLocals(name) => {
                if env_a.local_count != env_b.local_count || env_a.locals != env_b.locals {
                    return Err(FrameCheckErr::Inconclusive(format!(
                        "{name} text formatting may read frame locals via $Local tokens and local state differs"
                    )));
                }
            }
            FrameUse::WholeFrame => {
                if env_a != env_b {
                    return Err(FrameCheckErr::Divergence(format!(
                        "frame-private state divergence before primitive opcode {opcode:#06x}"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// One frame-private operand a primitive touches (`sims-vm/src/primitives/*.rs`).
///
/// Shared by the lockstep checker ([`check_primitive_frame_reads`]) and the live-output
/// checker (`live`) so both model exactly the same per-primitive frame reads, and by the
/// capability check's decoding of a raw `op N(..)` node (`v2::lower::capabilities`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameUse {
    /// Reads `(scope, idx)`; scope 22 reads `param[idx]` as its indirection.
    Read(u8, i16, &'static str),
    /// Writes (or bounds-checks as a destination) `(scope, idx)`; scope 22 reads `param[idx]`.
    Dst(u8, i16, &'static str),
    /// Text formatting may read any frame local (`Dialog` / `ActionString` `$Local` tokens).
    AllLocals(&'static str),
    /// Unmodeled primitive: every frame-private slot may be read.
    WholeFrame,
}

/// Lists the frame-private operands primitive `opcode` reads or writes.
pub(crate) fn primitive_frame_uses(opcode: u16, ops: &[u8; 8]) -> Vec<FrameUse> {
    let mut uses = Vec::new();
    match opcode {
        0 => uses.push(FrameUse::Read(9, word_i16(ops, 0), "Sleep param")),
        1 | 3 | 4 | 5 | 6 | 7 | 9 | 10 | 18 | 20 | 21 | 22 | 23 | 27 | 28 | 30 | 33 | 48 | 49
        | 51 => {}
        8 => {
            let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
            if dst_scope <= 255 {
                uses.push(FrameUse::Dst(
                    dst_scope as u8,
                    word_i16(ops, 0),
                    "Random destination",
                ));
            }
            let rng_scope = u16::from_le_bytes([ops[6], ops[7]]);
            if rng_scope <= 255 {
                uses.push(FrameUse::Read(
                    rng_scope as u8,
                    word_i16(ops, 4),
                    "Random range",
                ));
            }
        }
        11 => {
            if ops[2] & 1 != 0 {
                uses.push(FrameUse::Read(
                    ops[3],
                    word_i16(ops, 4),
                    "GetDistanceTo from",
                ));
            }
        }
        12 => {
            let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
            if dst_scope <= 255 {
                uses.push(FrameUse::Dst(
                    dst_scope as u8,
                    word_i16(ops, 0),
                    "GetDirectionTo destination",
                ));
            }
            if ops[4] & 1 != 0 {
                uses.push(FrameUse::Read(
                    ops[5],
                    word_i16(ops, 6),
                    "GetDirectionTo from",
                ));
            }
        }
        13 => {
            if ops[3] & 2 != 0 {
                uses.push(FrameUse::Read(
                    25,
                    i16::from(ops[1]),
                    "PushInteraction object local",
                ));
            } else {
                uses.push(FrameUse::Read(
                    9,
                    i16::from(ops[1]),
                    "PushInteraction object param",
                ));
            }
            if ops[3] & 1 != 0 {
                uses.push(FrameUse::Read(
                    25,
                    i16::from(ops[4]),
                    "PushInteraction icon local",
                ));
            }
        }
        14 => {
            if ops[6] & 8 != 0 {
                let scope = u16::from_le_bytes([ops[4], ops[5]]);
                if scope <= 255 {
                    uses.push(FrameUse::Read(
                        scope as u8,
                        word_i16(ops, 2),
                        "FindBestObject origin",
                    ));
                }
            }
        }
        15 => {
            let scope = word_i16(ops, 2);
            if (0..=255).contains(&scope) {
                uses.push(FrameUse::Read(
                    scope as u8,
                    word_i16(ops, 0),
                    "Breakpoint cond",
                ));
            }
        }
        16 => {
            if ops[2] & 1 != 0 {
                uses.push(FrameUse::Read(25, i16::from(ops[1]), "FindLocation local"));
            }
        }
        17 => uses.push(FrameUse::Read(9, word_i16(ops, 0), "IdleForInput param")),
        19 => {
            uses.push(FrameUse::Read(
                25,
                i16::from(ops[0]),
                "MakeNewCharacter skin",
            ));
            uses.push(FrameUse::Read(
                25,
                i16::from(ops[1]),
                "MakeNewCharacter age",
            ));
            uses.push(FrameUse::Read(
                25,
                i16::from(ops[2]),
                "MakeNewCharacter sex",
            ));
        }
        24 => {
            if matches!(ops[3], 2 | 3) {
                uses.push(FrameUse::Read(9, 0, "OldRelationship param[0]"));
            }
            let p = i16::from(ops[2] as i8);
            uses.push(FrameUse::Dst(9, p, "OldRelationship param"));
            if ops[0] != 0 {
                uses.push(FrameUse::Read(9, p, "OldRelationship param"));
            }
        }
        25 => {
            let scope = match ops[0] {
                0 => 7,
                1 => 9,
                2 => 25,
                _ => ops[1],
            };
            uses.push(FrameUse::Read(
                scope,
                word_i16(ops, 2),
                "AlterBudget amount",
            ));
        }
        26 => {
            if matches!(ops[1], 2 | 3) {
                uses.push(FrameUse::Read(25, i16::from(ops[3]), "Relationship local"));
            }
            // `relationship.rs:179` resolves the operand in both read and write directions;
            // validate destination frame bounds even on read write-back (`ops[2] & 4 == 0`).
            uses.push(FrameUse::Dst(
                ops[4],
                word_i16(ops, 6),
                "Relationship value",
            ));
            if ops[2] & 4 != 0 || ops[4] == 22 {
                uses.push(FrameUse::Read(
                    ops[4],
                    word_i16(ops, 6),
                    "Relationship value",
                ));
            }
        }
        29 => {
            if ops[3] & 1 == 0 {
                uses.push(FrameUse::Read(
                    ops[0],
                    word_i16(ops, 4),
                    "SetMotiveChange delta",
                ));
                uses.push(FrameUse::Read(
                    ops[1],
                    word_i16(ops, 6),
                    "SetMotiveChange stop_at",
                ));
            }
        }
        31 => {
            if ops[4] & 0x80 != 0 {
                uses.push(FrameUse::Read(
                    ops[5],
                    i16::from(ops[7]),
                    "SetToNext destination cursor",
                ));
            }
            let base = ops[4] & 0x7F;
            if base == 6 {
                uses.push(FrameUse::Read(9, 0, "SetToNext param[0]"));
            } else if base == 9 {
                uses.push(FrameUse::Read(25, i16::from(ops[6]), "SetToNext local"));
            }
        }
        32 => uses.push(FrameUse::Read(
            ops[6],
            word_i16(ops, 4),
            "TestObjectType object",
        )),
        34 => {
            if ops[0] <= 2 {
                uses.push(FrameUse::Read(ops[1], word_i16(ops, 2), "UiEffect target"));
            }
        }
        35 => {
            if ops[4] & 0x20 != 0 {
                uses.push(FrameUse::Read(
                    25,
                    word_i16(ops, 0),
                    "SpecialEffect duration local",
                ));
            }
        }
        36 | 50 => {
            // Both `Dialog` (`dialog.rs:1498`) and `ActionString` (`action_string.rs:85`)
            // run `format_text`, which reads frame locals via `$Local` / `$NeighborLocal` /
            // `$TimeLocal` tokens (`dialog.rs:1605`). Without string tables loaded, require
            // identical local frame layout and values, otherwise return `Inconclusive`.
            uses.push(FrameUse::AllLocals(if opcode == 36 {
                "Dialog"
            } else {
                "ActionString"
            }));
        }
        37 => {
            if ops[0] == 1 {
                uses.push(FrameUse::Read(
                    ops[1],
                    word_i16(ops, 2),
                    "TestSimInteractingWith person",
                ));
            }
        }
        41 => {
            if ops[3] == 7 && ops[2] == 2 {
                uses.push(FrameUse::Read(
                    25,
                    word_i16(ops, 0) >> 1,
                    "SetHeadline local",
                ));
            }
        }
        42 => {
            if ops[4] == 7 {
                uses.push(FrameUse::Read(9, 0, "CreateObject param[0]"));
            } else if ops[4] == 8 || ops[4] == 9 {
                // `create.rs:177` sign-extends `operands[6] as i8`.
                uses.push(FrameUse::Read(
                    25,
                    i16::from(ops[6] as i8),
                    "CreateObject local",
                ));
            }
        }
        43 => {
            if word_i16(ops, 0) != 0 {
                uses.push(FrameUse::Read(9, word_i16(ops, 2), "DropOnto src param"));
            }
            if word_i16(ops, 4) != 0 {
                uses.push(FrameUse::Read(9, word_i16(ops, 6), "DropOnto dst param"));
            }
        }
        44 => {
            let clip_id = word_i16(ops, 0);
            let flags = ops[5];
            let can_emit_events =
                matches!(flags & 0x11, 0x00 | 0x11) && (flags & 0x04 != 0 || clip_id != 0);
            if flags & 0x04 != 0 {
                uses.push(FrameUse::Read(9, clip_id, "Animate clip param"));
            }
            if flags & 0x20 != 0 {
                uses.push(FrameUse::Dst(25, i16::from(ops[2]), "Animate event local"));
            } else if can_emit_events {
                uses.push(FrameUse::Dst(9, 0, "Animate event param[0]"));
            }
        }
        45 => {
            if u16::from_le_bytes([ops[2], ops[3]]) == 0 {
                uses.push(FrameUse::Read(9, word_i16(ops, 0), "RouteTo param"));
            }
        }
        46 => {
            if u16::from_le_bytes([ops[2], ops[3]]) == 0 {
                uses.push(FrameUse::Read(9, word_i16(ops, 0), "Snap param"));
            }
        }
        47 => {
            if word_i16(ops, 0) == 1 {
                uses.push(FrameUse::Read(9, word_i16(ops, 4), "Reach slot param"));
            }
        }
        id if id >= 256 => {}
        // Conservative soundness guard for any unmodeled primitive opcode.
        _ => uses.push(FrameUse::WholeFrame),
    }
    uses
}

pub(super) fn format_pc(pc: u8) -> String {
    match pc {
        TARGET_ERROR => "error".to_owned(),
        TARGET_TRUE => "return true".to_owned(),
        TARGET_FALSE => "return false".to_owned(),
        n => format!("node {n}"),
    }
}
