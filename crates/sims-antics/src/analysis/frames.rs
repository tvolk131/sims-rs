//! Frame reads and writes of each primitive.

use super::*;

/// One frame-private operand a primitive touches (`sims-vm/src/primitives/*.rs`).
///
/// Shared by the lockstep checker (`check_primitive_frame_reads`) and the live-output
/// checker (`live`) so both model exactly the same per-primitive frame reads, and by the
/// capability check's decoding of a raw `op N(..)` node (`v2::lower::capabilities`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameUse {
    /// Reads `(scope, idx)`; scope 22 reads `param[idx]` as its indirection.
    Read(u8, i16, &'static str),
    /// Writes (or bounds-checks as a destination) `(scope, idx)`; scope 22 reads `param[idx]`.
    Dst(u8, i16, &'static str),
    /// Text formatting may read any frame local (`Dialog` / `ActionString` `$Local` tokens, and
    /// a `SpecialEffect` caption's).
    AllLocals(&'static str),
    /// Unmodeled primitive: every frame-private slot may be read.
    WholeFrame,
}

/// Lists the frame-private operands primitive `opcode` reads or writes, whatever the frame.
///
/// Set To Next mode 6 reads frame word 0: `param[0]`, or `local[0]` in a frame with no
/// parameters. Both are listed; [`primitive_frame_uses_in`] drops the one the frame rules out.
pub fn primitive_frame_uses(opcode: u16, ops: &[u8; 8]) -> Vec<FrameUse> {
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
                uses.push(FrameUse::Read(25, 0, SET_TO_NEXT_WORD0_LOCAL));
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
            // A caption (entry `ops[5]` of the tree's captions, 1-based; 0 is none) is formatted
            // when the effect shows, after the duration is read (`special_effect.rs`,
            // `caption`), and its text's `$Local` tokens may read any local.
            if ops[5] != 0 {
                uses.push(FrameUse::AllLocals("SpecialEffect caption"));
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

/// What [`primitive_frame_uses`] calls Set To Next mode 6's read of `local[0]`: frame word 0 in a
/// frame with no parameters. The slot is fixed by the frame, not by an operand.
pub const SET_TO_NEXT_WORD0_LOCAL: &str = "SetToNext word 0 local[0]";

/// [`primitive_frame_uses`] in a frame with `args` parameters. Mode 6 of Set To Next compares
/// against word 0 of frame storage, parameters followed by locals (`set_to_next.rs`): with a
/// parameter that word is `param[0]`, and its `local[0]` read
/// ([`SET_TO_NEXT_WORD0_LOCAL`]) is dropped. With none it is `local[0]`; the `param[0]` read
/// stays listed, outside such a frame, as the table's reads of parameters a frame does not
/// have always are.
pub fn primitive_frame_uses_in(opcode: u16, ops: &[u8; 8], args: usize) -> Vec<FrameUse> {
    let mut uses = primitive_frame_uses(opcode, ops);
    if args > 0 {
        uses.retain(|u| *u != FrameUse::Read(25, 0, SET_TO_NEXT_WORD0_LOCAL));
    }
    uses
}

/// `(params, locals)` the VM gives a frame running `bhav` (`sims_vm::interpreter::dimensions`).
pub fn frame_dims(bhav: &BhavChunk) -> (usize, usize) {
    let args = match bhav.format {
        0x8000 => 4,
        0x8001 => usize::from(bhav.args).min(4),
        _ => usize::from(bhav.args),
    };
    // `sims_vm::interpreter::dimensions` truncates the local count to a byte.
    let locals = match bhav.format {
        0x8000 => 0,
        0x8001 => usize::from(bhav.locals as u8).min(4),
        _ => usize::from(bhav.locals as u8),
    };
    (args, locals)
}

/// Frame slots primitives write beyond their listed destinations (mirrors the lockstep
/// checker's per-opcode frame updates).
pub fn primitive_frame_writes(opcode: u16, ops: &[u8; 8]) -> Vec<(u8, i16)> {
    match opcode {
        // Sleep / IdleForInput write their parameter back (`sleep.rs`, `idle.rs`).
        0 | 17 => vec![(9, word_i16(ops, 0))],
        8 | 12 => {
            let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
            match u8::try_from(dst_scope) {
                Ok(scope @ (9 | 25)) => vec![(scope, word_i16(ops, 0))],
                _ => Vec::new(),
            }
        }
        24 => vec![(9, i16::from(ops[2] as i8))],
        26 => vec![(ops[4], word_i16(ops, 6))],
        31 if ops[4] & 0x80 != 0 => vec![(ops[5], i16::from(ops[7]))],
        // Animate stores its event in `local[ops[2]]` (flag 0x20) or `param[0]`
        // (`animate.rs:269`).
        44 if ops[5] & 0x20 != 0 => vec![(25, i16::from(ops[2]))],
        44 => vec![(9, 0)],
        _ => Vec::new(),
    }
}
