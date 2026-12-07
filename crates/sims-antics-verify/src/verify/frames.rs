//! Frame reads the lockstep checker compares, and program counters as it prints them.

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

pub(super) fn format_pc(pc: u8) -> String {
    match pc {
        TARGET_ERROR => "error".to_owned(),
        TARGET_TRUE => "return true".to_owned(),
        TARGET_FALSE => "return false".to_owned(),
        n => format!("node {n}"),
    }
}
