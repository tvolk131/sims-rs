//! Definite locals, operands that cannot fault, and the temp effects a callee has.

use super::*;

/// Frame local count as `sims-vm` allocates it (`sims-formats/src/behavior.rs:157`,
/// [`super::live::frame_dims`]).
fn bhav_local_count(bhav: &BhavChunk) -> usize {
    frame_dims(bhav).1
}

/// Frame parameter count as `sims-vm` allocates it (`sims-formats/src/behavior.rs:157`,
/// [`super::live::frame_dims`]).
fn bhav_arg_count(bhav: &BhavChunk) -> usize {
    frame_dims(bhav).0
}

/// Forward must-analysis: for each node `pc` in `bhav`, returns the bitmask of local
/// slots `0..min(locals, 32)` that are definitely written on every path reaching `pc`
/// before `pc` executes. Reading a local in this bitmask cannot fault in `check_local`
/// (`sims-vm/src/memory.rs:774`).
pub(super) fn compute_def_locals(bhav: &BhavChunk, runs: &[bool]) -> Vec<u32> {
    let n = bhav.instructions.len();
    let locals = bhav_local_count(bhav).min(32);
    if n == 0 || locals == 0 {
        return vec![0u32; n];
    }
    let mut in_mask: Vec<Option<u32>> = vec![None; n];
    in_mask[0] = Some(0);
    loop {
        let mut changed = false;
        for pc in 0..n {
            if !runs[pc] {
                continue;
            }
            let Some(cur) = in_mask[pc] else {
                continue;
            };
            let ins = &bhav.instructions[pc];
            let ops = &ins.operands;
            let written_bit = match ins.opcode {
                2 if matches!(ops[5], 5 | 20) && ops[6] == 25 => {
                    let idx = word_i16(ops, 0);
                    if idx >= 0 && (idx as usize) < locals {
                        1u32 << (idx as u32)
                    } else {
                        0
                    }
                }
                8 => {
                    let dst_idx = word_i16(ops, 0);
                    let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                    if dst_scope == 25 && dst_idx >= 0 && (dst_idx as usize) < locals {
                        1u32 << (dst_idx as u32)
                    } else {
                        0
                    }
                }
                _ => 0,
            };
            let always_true = never_branches_false(ins);
            let mut prop = |target: u8, out: u32| {
                let t = usize::from(target);
                if t < n && runs[t] {
                    let next = match in_mask[t] {
                        None => out,
                        Some(prev) => prev & out,
                    };
                    if in_mask[t] != Some(next) {
                        in_mask[t] = Some(next);
                        changed = true;
                    }
                }
            };
            prop(ins.on_true, cur | written_bit);
            if !always_true {
                prop(ins.on_false, cur);
            }
        }
        if !changed {
            break;
        }
    }
    in_mask.into_iter().map(|m| m.unwrap_or(0)).collect()
}

/// Whether reading `(scope, idx)` inside `bhav` is guaranteed never to fault or trigger
/// a callback (`sims-vm/src/memory.rs`) under behavioral mode, assuming `me` has at least
/// `my_attribute_count` attributes and locals in `def_locals` have definitely been written.
fn safe_read_operand(
    bhav: &BhavChunk,
    scope: u8,
    idx: i16,
    my_attribute_count: usize,
    def_locals: u32,
) -> bool {
    let args = bhav_arg_count(bhav);
    let locals = bhav_local_count(bhav);
    match scope {
        0 => idx >= 0 && (idx as usize) < my_attribute_count,
        3 => (0..MY_DATA_WORDS).contains(&idx) && idx != MY_DATA_LOCKOUT,
        7 => true,
        8 => (0..8).contains(&idx),
        9 => idx >= 0 && (idx as usize) < args,
        10 => idx == 0,
        25 => {
            idx >= 0
                && (idx as usize) < locals
                && (idx as u32) < 32
                && (def_locals & (1u32 << (idx as u32))) != 0
        }
        _ => false,
    }
}

/// Whether writing `(scope, idx)` inside `bhav` is guaranteed never to fault or trigger
/// a callback (`sims-vm/src/memory.rs`), assuming `me` has at least `my_attribute_count`
/// attributes.
fn safe_write_operand(bhav: &BhavChunk, scope: u8, idx: i16, my_attribute_count: usize) -> bool {
    let args = bhav_arg_count(bhav);
    let locals = bhav_local_count(bhav);
    match scope {
        0 => idx >= 0 && (idx as usize) < my_attribute_count,
        8 => (0..8).contains(&idx),
        9 => idx >= 0 && (idx as usize) < args,
        25 => idx >= 0 && (idx as usize) < locals,
        _ => false,
    }
}

/// Whether an `Expression` (opcode 2) instruction is guaranteed never to fault
/// (`sims-vm/src/primitives/expression.rs:64-255`) assuming `my_attribute_count` and
/// definitely-written local mask `def_locals`.
pub(super) fn expr_cannot_fault(
    bhav: &BhavChunk,
    ops: &[u8; 8],
    my_attribute_count: usize,
    def_locals: u32,
) -> bool {
    let (lhs_idx, rhs_idx) = (word_i16(ops, 0), word_i16(ops, 2));
    let (op, lhs_scope, rhs_scope) = (ops[5], ops[6], ops[7]);
    if !safe_read_operand(bhav, rhs_scope, rhs_idx, my_attribute_count, def_locals) {
        return false;
    }
    match op {
        0 | 1 | 2 | 14 | 15 | 16 => {
            safe_read_operand(bhav, lhs_scope, lhs_idx, my_attribute_count, def_locals)
        }
        8 => {
            rhs_scope == 7
                && (0..=16).contains(&rhs_idx)
                && safe_read_operand(bhav, lhs_scope, lhs_idx, my_attribute_count, def_locals)
        }
        // Pure assignment (`:=`, op 5) and sqrt (`:= sqrt(rhs)`, op 20) call `wrote_local`
        // before `value(destination)` (`expression.rs:69-76`), so `lhs` need not be in `def_locals`.
        5 => safe_write_operand(bhav, lhs_scope, lhs_idx, my_attribute_count),
        20 => {
            rhs_scope == 7
                && rhs_idx >= 0
                && safe_write_operand(bhav, lhs_scope, lhs_idx, my_attribute_count)
        }
        // All read-modify-write ops read `lhs` via `value(destination)` (`expression.rs:120`),
        // which calls `check_local` when `lhs` is an unwritten local.
        3 | 4 | 6 | 11 | 13 | 17 | 18 | 19 => {
            safe_write_operand(bhav, lhs_scope, lhs_idx, my_attribute_count)
                && safe_read_operand(bhav, lhs_scope, lhs_idx, my_attribute_count, def_locals)
        }
        7 | 12 => {
            rhs_scope == 7
                && rhs_idx != 0
                && safe_write_operand(bhav, lhs_scope, lhs_idx, my_attribute_count)
                && safe_read_operand(bhav, lhs_scope, lhs_idx, my_attribute_count, def_locals)
        }
        9 | 10 => {
            rhs_scope == 7
                && (0..=16).contains(&rhs_idx)
                && safe_write_operand(bhav, lhs_scope, lhs_idx, my_attribute_count)
                && safe_read_operand(bhav, lhs_scope, lhs_idx, my_attribute_count, def_locals)
        }
        _ => false,
    }
}

/// Whether a `RandomNumber` (opcode 8) instruction is guaranteed never to fault
/// (`sims-vm/src/primitives/random.rs:19-40`): safe writable destination and nonzero literal range.
pub(super) fn random_cannot_fault(
    bhav: &BhavChunk,
    ops: &[u8; 8],
    my_attribute_count: usize,
) -> bool {
    let dst_idx = word_i16(ops, 0);
    let Ok(dst_scope) = u8::try_from(u16::from_le_bytes([ops[2], ops[3]])) else {
        return false;
    };
    let rng_idx = word_i16(ops, 4);
    let rng_scope = u16::from_le_bytes([ops[6], ops[7]]);
    rng_scope == 7
        && rng_idx != 0
        && safe_write_operand(bhav, dst_scope, dst_idx, my_attribute_count)
}

/// Whether entering `callee` from a call node with operands `ops` cannot fault at frame entry
/// (`sims-vm/src/interpreter.rs:1768-1786`, `factory.rs:494`).
pub(super) fn callee_entry_safe(callee: &BhavChunk, ops: &[u8; 8]) -> bool {
    let args = bhav_arg_count(callee);
    (0x8000..=0x8002).contains(&callee.format)
        && !callee.instructions.is_empty()
        && callee.kind != 4
        && (args <= 4 || (*ops == [0xFF; 8] && args <= 8))
}

pub(super) fn compute_temp_effects_in_range(
    trees: &BTreeMap<u16, BhavChunk>,
    arities: &BTreeMap<u16, usize>,
    known_effects: &BTreeMap<u16, (u8, u8)>,
    in_range: impl Fn(u16) -> bool,
) -> BTreeMap<u16, (u8, u8)> {
    let mut effects: BTreeMap<u16, (u8, u8)> = trees
        .iter()
        .filter(|&(&id, b)| in_range(id) && b.kind != 4)
        .map(|(&id, _)| (id, (0u8, 0u8)))
        .collect();
    let temp_bit_or_all = |idx: i16| -> u8 {
        if (0..8).contains(&idx) {
            1u8 << (idx as u8)
        } else {
            0xFF
        }
    };
    let runnable: BTreeMap<u16, Vec<bool>> = trees
        .iter()
        .filter(|&(&id, b)| in_range(id) && b.kind != 4)
        .map(|(&id, b)| (id, runnable_chunk_nodes(b)))
        .collect();
    let def_locals_map: BTreeMap<u16, Vec<u32>> = trees
        .iter()
        .filter(|&(&id, b)| in_range(id) && b.kind != 4)
        .map(|(&id, b)| (id, compute_def_locals(b, &runnable[&id])))
        .collect();
    loop {
        let mut changed = false;
        for (&id, bhav) in trees {
            if !in_range(id) || bhav.kind == 4 {
                continue;
            }
            let runs = &runnable[&id];
            let def_locals = &def_locals_map[&id];
            let n = bhav.instructions.len();
            if n == 0 || !(0x8000..=0x8002).contains(&bhav.format) {
                if effects[&id] != (0xFF, 0xFF) {
                    effects.insert(id, (0xFF, 0xFF));
                    changed = true;
                }
                continue;
            }
            // 1. Flow-insensitive `may_write` over all reachable nodes.
            let mut w = effects[&id].1;
            for (pc, ins) in bhav.instructions.iter().enumerate() {
                if !runs[pc] {
                    continue;
                }
                let ops = &ins.operands;
                match ins.opcode {
                    2 => {
                        let (lhs_idx, op, lhs_scope) = (word_i16(ops, 0), ops[5], ops[6]);
                        if !matches!(op, 0 | 1 | 2 | 8 | 14 | 15 | 16) {
                            match lhs_scope {
                                8 | 13 => w |= temp_bit_or_all(lhs_idx),
                                11 | 6 => w |= 0xFF,
                                _ => {}
                            }
                        }
                    }
                    8 => {
                        let dst_idx = word_i16(ops, 0);
                        let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                        let rng_idx = word_i16(ops, 4);
                        let rng_scope = u16::from_le_bytes([ops[6], ops[7]]);
                        if (rng_scope == 6 && rng_idx == 34) || dst_scope == 22 {
                            w |= 0xFF;
                        } else {
                            match dst_scope {
                                8 => w |= temp_bit_or_all(dst_idx),
                                0 | 9 | 25 => {}
                                _ => w |= 0xFF,
                            }
                        }
                    }
                    11 => w |= temp_bit_or_all(word_i16(ops, 0)),
                    26 => {
                        let writing = (ops[2] & 4) != 0;
                        if !writing {
                            match ops[4] {
                                8 => w |= temp_bit_or_all(word_i16(ops, 6)),
                                0 | 9 | 25 => {}
                                _ => w |= 0xFF,
                            }
                        }
                    }
                    op if op < 256 => {
                        if builtin_temp_reads_no_write(op, ops).is_none() {
                            w |= 0xFF;
                        }
                    }
                    callee => {
                        let found = if in_range(callee) {
                            effects.get(&callee).copied()
                        } else if !runs_from_own_file(callee) {
                            known_effects.get(&callee).copied()
                        } else {
                            None
                        };
                        if let Some((_, cw)) = found {
                            w |= cw;
                        } else {
                            w |= 0xFF;
                        }
                    }
                }
            }

            // 2. Flow-sensitive, fault-safe `may_read` (entry `live_in` with normal exit = 0
            //    and any potentially-faulting instruction forcing `0xFF`, because faults
            //    observe all 8 temps). Uses `my_attribute_count = 0` so library summaries hold
            //    for any caller's `my_attribute_count`.
            let mut node_in = vec![0u8; n];
            let target_live = |t: u8, node_in: &[u8]| -> u8 {
                match t {
                    TARGET_TRUE | TARGET_FALSE => 0u8,
                    TARGET_ERROR | 251..=252 => 0xFF,
                    idx => {
                        let i = usize::from(idx);
                        if i < node_in.len() { node_in[i] } else { 0xFF }
                    }
                }
            };
            loop {
                let mut inner_changed = false;
                for pc in (0..n).rev() {
                    if !runs[pc] {
                        continue;
                    }
                    let ins = &bhav.instructions[pc];
                    let ops = &ins.operands;
                    let out_true = target_live(ins.on_true, &node_in);
                    let always_true = never_branches_false(ins);
                    let out_false = if always_true {
                        0u8
                    } else {
                        target_live(ins.on_false, &node_in)
                    };
                    let out_all = out_true | out_false;

                    let new_in = match ins.opcode {
                        2 => {
                            if !expr_cannot_fault(bhav, ops, 0, def_locals[pc]) {
                                0xFF
                            } else {
                                let (lhs_idx, rhs_idx) = (word_i16(ops, 0), word_i16(ops, 2));
                                let (op, lhs_scope, rhs_scope) = (ops[5], ops[6], ops[7]);
                                let rhs_read = scope_reads_temps(rhs_scope, rhs_idx);
                                if matches!(op, 0 | 1 | 2 | 8 | 14 | 15 | 16) {
                                    out_all | rhs_read | scope_reads_temps(lhs_scope, lhs_idx)
                                } else if matches!(op, 5 | 20)
                                    && lhs_scope == 8
                                    && (0..8).contains(&lhs_idx)
                                {
                                    (out_true & !(1u8 << (lhs_idx as u8))) | rhs_read
                                } else {
                                    let lhs_read = match lhs_scope {
                                        8 => temp_bit_or_all(lhs_idx),
                                        _ => scope_reads_temps(lhs_scope, lhs_idx),
                                    };
                                    out_all | rhs_read | lhs_read
                                }
                            }
                        }
                        8 => {
                            if !random_cannot_fault(bhav, ops, 0) {
                                0xFF
                            } else {
                                let dst_idx = word_i16(ops, 0);
                                let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                                if dst_scope == 8 && (0..8).contains(&dst_idx) {
                                    out_true & !(1u8 << (dst_idx as u8))
                                } else {
                                    out_true
                                }
                            }
                        }
                        // All other primitives (11, 26, etc.) may fault on invalid target/state,
                        // observing all 8 temps at the fault exit.
                        op if op < 256 => 0xFF,
                        callee => {
                            let found = if in_range(callee) {
                                trees
                                    .get(&callee)
                                    .filter(|c| callee_entry_safe(c, ops))
                                    .and_then(|_| effects.get(&callee).copied())
                            } else if !runs_from_own_file(callee)
                                && arities
                                    .get(&callee)
                                    .is_some_and(|&a| a <= 4 || (*ops == [0xFF; 8] && a <= 8))
                            {
                                known_effects.get(&callee).copied()
                            } else {
                                None
                            };
                            if let Some((cr, _)) = found {
                                let arg_temps = if *ops == [0xFF; 8] {
                                    arity_temp_mask(arities.get(&callee).copied())
                                } else {
                                    0
                                };
                                out_all | cr | arg_temps
                            } else {
                                0xFF
                            }
                        }
                    };
                    if new_in != node_in[pc] {
                        node_in[pc] = new_in;
                        inner_changed = true;
                    }
                }
                if !inner_changed {
                    break;
                }
            }

            let r = effects[&id].0 | node_in[0];
            if (r, w) != effects[&id] {
                effects.insert(id, (r, w));
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    effects
}

/// Conservative union of both sides' [`compute_callee_temp_effects`] so both sides agree on
/// which temp registers each private callee may touch.
pub fn common_callee_temp_effects(
    a: &BTreeMap<u16, (u8, u8)>,
    b: &BTreeMap<u16, (u8, u8)>,
) -> BTreeMap<u16, (u8, u8)> {
    let mut out = BTreeMap::new();
    for (&id, &(ra, wa)) in a {
        if let Some(&(rb, wb)) = b.get(&id) {
            out.insert(id, (ra | rb, wa | wb));
        }
    }
    out
}

/// Returns the set of private BHAV IDs (`4096..=8191`) registered as `Callback::Main`
/// (slot 1) in any `OBJD` or `OBJf` chunk of `iff`. Returns `None` if any `OBJf` chunk
/// fails to parse (callers must then conservatively assume any tree could be `Main`).
pub fn main_callback_trees(iff: &Iff) -> Option<BTreeSet<u16>> {
    let mut mains = BTreeSet::new();
    for objd in iff.chunks.iter().filter(|c| &c.tag == b"OBJD") {
        if let Some(objf_chunk) = iff.get(b"OBJf", objd.id) {
            let objf = ObjectFunctions::parse(iff.data(objf_chunk)).ok()?;
            if let Some(entry) = objf.entries.get(1)
                && runs_from_own_file(entry.action)
            {
                mains.insert(entry.action);
            }
        } else if let Some(bytes) = iff
            .data(objd)
            .get(DEFINITION_CALLBACKS[1]..DEFINITION_CALLBACKS[1] + 2)
        {
            let tid = u16::from_le_bytes([bytes[0], bytes[1]]);
            if runs_from_own_file(tid) {
                mains.insert(tid);
            }
        }
    }
    for objf_chunk in iff.chunks.iter().filter(|c| &c.tag == b"OBJf") {
        let objf = ObjectFunctions::parse(iff.data(objf_chunk)).ok()?;
        if let Some(entry) = objf.entries.get(1)
            && runs_from_own_file(entry.action)
        {
            mains.insert(entry.action);
        }
    }
    Some(mains)
}

/// Hard-coded engine tree names that `sims-vm` looks up via `Program::named_tree` or
/// `broadcast_tree` (`primitives/create.rs:125`, `lifecycle/residents.rs:99`,
/// `lifecycle/evict.rs:267`, `primitives/go_to_slot.rs:231-235`, `primitives/reach.rs:89-90`,
/// `primitives/animate.rs:121`, `boot/types.rs:718`).
/// Any private tree whose lowercased (untrimmed) label matches one of these is pinned to `0xFF`.
pub(super) const ENGINE_NAMED_TREES: &[&str] = &[
    "init visitor",
    "reset lot",
    "evict lot",
    "route failure feedback",
    "route ask to move animation",
    "route waiting animation",
    "ct - grab",
    "ct - put",
    "missing animation tree",
    "show situation info",
];
