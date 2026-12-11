//! The temps live out of each tree.

use super::*;

/// Computes conservative per-tree `live_out_temps` bitmasks (`0..8`, bit `k` = `temp[k]`)
/// for private BHAVs (`4096..=8191`) of `iff` via inter-procedural backward liveness over
/// the object's call graph and VM-verified entry points:
///
/// - Kind-4 indexed trees (and every private callee referenced by any instruction of a
///   kind-4 tree), every `OBJD`/`OBJf` callback slot (`Main` included), `TTAB` actions and
///   guards, trees whose label matches `STR# 303`, `Global.iff`'s `STR# 303`,
///   `ENGINE_NAMED_TREES`, or `CT*` cross-tree conventions, private IDs called directly by
///   audited libraries, and private trees with no non-kind-4 local callers stay pinned to
///   `0xFF`. See `docs/decisions/20261211-antics-verify-live-out-temps-audit.md` for the
///   `sims-vm` audit of each entry point:
///   - An object's temps outlive every callback and action. The running thread resumes, the
///     next callback takes them as its arguments, and any tree whose stack object is the
///     object reads them through scope 13.
///   - A return from `Main` is fault `0x3e9`. Recovery then runs the Cancelled and Reset
///     callbacks on those temps.
///   - A guard's temps outlive it too, before the scan puts them back:
///     - other files' guards in the same autonomy scan read them (`autonomy.rs:1085-1204`);
///     - the Cancelled callback reads them through scope 13 (`primitives/idle.rs:137-213`);
///     - a pie menu's offer to join leaves another person's temps as its guard set them
///       (`orders.rs:502-548`, `autonomy.rs:1490`).
/// - If the object references globals (`256..=4095`) or semi-globals (`8192..` / `GLOB`)
///   whose library scope was not audited in `library_callers` (or if `library_callers.incomplete`),
///   conservatively returns `0xFF` for all private trees.
/// - Internal private helpers accumulate `live_after_call` from every reachable intra-IFF
///   call site (across branches, loops, and recursive cycles) until fixed point.
/// - Any `RunTreeByName` using the global string table (`ops[2] & 1 != 0`) or a non-303
///   table propagates its post-call `live_after` into every non-empty-label private tree.
pub fn compute_live_out_temps(
    iff: &Iff,
    trees: &BTreeMap<u16, BhavChunk>,
    arities: &BTreeMap<u16, usize>,
    known_effects: &BTreeMap<u16, (u8, u8)>,
    library_callers: &LibraryPrivateCallers,
    my_attribute_count: usize,
) -> BTreeMap<u16, u8> {
    let all_ff = || -> BTreeMap<u16, u8> {
        trees
            .keys()
            .filter(|&&id| runs_from_own_file(id))
            .map(|&id| (id, 0xFFu8))
            .collect()
    };
    if library_callers.incomplete {
        return all_ff();
    }
    // If any private BHAV chunk in the file failed to lift, fall back to 0xFF everywhere.
    for c in vm_kept_bhavs(iff).chunks {
        if runs_from_own_file(c.id) && !trees.contains_key(&c.id) {
            return all_ff();
        }
    }

    let mut pinned_ff: BTreeSet<u16> = library_callers.called_private_ids.clone();
    let mut uses_globals = false;
    let mut uses_semiglobal = iff.chunks.iter().any(|c| &c.tag == b"GLOB");
    let mut note_ref = |tid: u16| {
        if (256..=4095).contains(&tid) {
            uses_globals = true;
        } else if tid >= 8192 {
            uses_semiglobal = true;
        }
    };

    // 1. OBJD + OBJf callbacks: every slot's action and condition pins 0xFF, `Main` (slot 1)
    //    included (`sims-vm/src/tick/ticks.rs:47-51` turns a return from `Main` into fault
    //    0x3e9; `recover` (`:400`) then resets the object, and `reset`
    //    (`removal.rs`, `Interpreter::reset`) runs its Reset callback with the temps as its
    //    arguments (`visits.rs:142`, `:201`) without clearing them).
    let mut pin_callback = |tid: u16, pinned_ff: &mut BTreeSet<u16>| {
        note_ref(tid);
        if runs_from_own_file(tid) {
            pinned_ff.insert(tid);
        }
    };
    for objd in iff.chunks.iter().filter(|c| &c.tag == b"OBJD") {
        if let Some(objf_chunk) = iff.get(b"OBJf", objd.id) {
            let Ok(objf) = ObjectFunctions::parse(iff.data(objf_chunk)) else {
                return all_ff();
            };
            for entry in &objf.entries {
                pin_callback(entry.action, &mut pinned_ff);
                pin_callback(entry.condition, &mut pinned_ff);
            }
        } else {
            let data = iff.data(objd);
            for &off in &DEFINITION_CALLBACKS {
                let Some(bytes) = data.get(off..off + 2) else {
                    continue;
                };
                pin_callback(u16::from_le_bytes([bytes[0], bytes[1]]), &mut pinned_ff);
            }
        }
    }
    // Also inspect any standalone OBJf chunk whose ID didn't match an OBJD.
    for objf_chunk in iff.chunks.iter().filter(|c| &c.tag == b"OBJf") {
        let Ok(objf) = ObjectFunctions::parse(iff.data(objf_chunk)) else {
            return all_ff();
        };
        for entry in &objf.entries {
            pin_callback(entry.action, &mut pinned_ff);
            pin_callback(entry.condition, &mut pinned_ff);
        }
    }

    // 2. TTAB interactions: actions and guards pin 0xFF (see the function's documentation).
    for ttab_chunk in iff.chunks.iter().filter(|c| &c.tag == b"TTAB") {
        let Ok(table) = InteractionTable::parse(iff.data(ttab_chunk)) else {
            return all_ff();
        };
        for entry in &table.interactions {
            note_ref(entry.action);
            note_ref(entry.test);
            for tree in [entry.action, entry.test] {
                if runs_from_own_file(tree) {
                    pinned_ff.insert(tree);
                }
            }
        }
    }

    // 3. STR# 303 tree names (exact untrimmed case-insensitive match per `program.rs:1279`),
    //    global STR# 303 names, hard-coded engine names, CT* labels, and kind-4 trees.
    let mut str303_names: BTreeSet<String> = BTreeSet::new();
    for str_chunk in iff
        .chunks
        .iter()
        .filter(|c| &c.tag == b"STR#" && c.id == 303)
    {
        let Ok(table) = StringTable::parse_chunk(iff.data(str_chunk), str_chunk.flags) else {
            return all_ff();
        };
        for entry in &table.entries {
            if !entry.text.is_empty() {
                str303_names.insert(entry.text.to_ascii_lowercase());
            }
        }
    }

    let mut non_empty_label_trees: Vec<u16> = Vec::new();
    let mut has_local_caller: BTreeSet<u16> = BTreeSet::new();
    let mut runnable: BTreeMap<u16, Vec<bool>> = BTreeMap::new();
    for (&id, bhav) in trees {
        if !runs_from_own_file(id) {
            continue;
        }
        for ins in &bhav.instructions {
            note_ref(ins.opcode);
            if ins.opcode == 28 && (ins.operands[2] & 1 != 0) {
                note_ref(256);
            }
        }
        let runs = runnable_chunk_nodes(bhav);
        if bhav.kind == 4 {
            // Kind-4 trees can enter at any node and are skipped by the fixed-point loop;
            // pin both the kind-4 tree and every private callee referenced anywhere inside it.
            pinned_ff.insert(id);
            for ins in &bhav.instructions {
                if runs_from_own_file(ins.opcode) {
                    pinned_ff.insert(ins.opcode);
                }
            }
        } else {
            if bhav.instructions.is_empty() || !(0x8000..=0x8002).contains(&bhav.format) {
                pinned_ff.insert(id);
            }
            for (pc, ins) in bhav.instructions.iter().enumerate() {
                if runs[pc] && runs_from_own_file(ins.opcode) {
                    has_local_caller.insert(ins.opcode);
                }
            }
        }
        runnable.insert(id, runs);
        if !bhav.label.is_empty() {
            non_empty_label_trees.push(id);
            let lbl = bhav.label.to_ascii_lowercase();
            let trimmed = lbl.trim_start();
            let is_ct = |s: &str| {
                s == "ct" || s.starts_with("ct ") || s.starts_with("ct-") || s.starts_with("ct_")
            };
            if str303_names.contains(&lbl)
                || library_callers.global_named_trees.contains(&lbl)
                || ENGINE_NAMED_TREES.contains(&lbl.as_str())
                || is_ct(&lbl)
                || is_ct(trimmed)
            {
                pinned_ff.insert(id);
            }
        }
    }

    // If this object can execute global or semi-global trees whose library scope was not
    // audited for calls back into private trees (`interpreter.rs:781`), stay conservative.
    if uses_semiglobal && !library_callers.semiglobal_audited {
        return all_ff();
    }
    if (uses_globals || (uses_semiglobal && library_callers.calls_globals))
        && !library_callers.globals_audited
    {
        return all_ff();
    }

    for &id in trees.keys() {
        if runs_from_own_file(id) && !has_local_caller.contains(&id) {
            pinned_ff.insert(id);
        }
    }

    // 4. Inter-procedural backward liveness fixed point.
    let mut live_out: BTreeMap<u16, u8> = BTreeMap::new();
    let mut live_in: BTreeMap<u16, u8> = BTreeMap::new();
    for (&id, bhav) in trees {
        if !runs_from_own_file(id) {
            continue;
        }
        live_out.insert(id, if pinned_ff.contains(&id) { 0xFF } else { 0x00 });
        let init_in = if bhav.kind == 4
            || bhav.instructions.is_empty()
            || !(0x8000..=0x8002).contains(&bhav.format)
        {
            0xFF
        } else {
            0x00
        };
        live_in.insert(id, init_in);
    }

    let temp_bit_or_all = |idx: i16| -> u8 {
        if (0..8).contains(&idx) {
            1u8 << (idx as u8)
        } else {
            0xFF
        }
    };

    let def_locals_map: BTreeMap<u16, Vec<u32>> = trees
        .iter()
        .filter(|&(&id, b)| runs_from_own_file(id) && b.kind != 4)
        .map(|(&id, b)| (id, compute_def_locals(b, &runnable[&id])))
        .collect();
    // A call to one of these returns `true` or faults (see [`never_false_trees`]), so its
    // false edge never runs: the caller's false-branch liveness is not live after the call,
    // and it does not reach the callee's exit either.
    let never_false = never_false_trees(trees);

    loop {
        let mut changed = false;
        let mut callee_out_updates: BTreeMap<u16, u8> = BTreeMap::new();
        let mut global_named_tree_out: u8 = 0;

        for (&id, bhav) in trees {
            if !runs_from_own_file(id) || bhav.kind == 4 {
                continue;
            }
            let n = bhav.instructions.len();
            if n == 0 {
                continue;
            }
            let runs = &runnable[&id];
            let def_locals = &def_locals_map[&id];
            let tree_exit = live_out[&id];
            let mut node_in = vec![0u8; n];
            let target_live = |t: u8, node_in: &[u8]| -> u8 {
                match t {
                    TARGET_TRUE | TARGET_FALSE => tree_exit,
                    TARGET_ERROR => 0xFF,
                    251..=252 => 0xFF,
                    idx => {
                        let i = usize::from(idx);
                        if i < node_in.len() { node_in[i] } else { 0xFF }
                    }
                }
            };

            // Intra-tree backward liveness to local fixed point.
            loop {
                let mut inner_changed = false;
                for pc in (0..n).rev() {
                    if !runs[pc] {
                        continue;
                    }
                    let ins = &bhav.instructions[pc];
                    let ops = &ins.operands;
                    let out_true = target_live(ins.on_true, &node_in);
                    let always_true = never_branches_false(ins)
                        || (runs_from_own_file(ins.opcode) && never_false.contains(&ins.opcode));
                    let out_false = if always_true {
                        0u8
                    } else {
                        target_live(ins.on_false, &node_in)
                    };
                    let out_all = out_true | out_false;

                    let new_in = match ins.opcode {
                        2 => {
                            if !expr_cannot_fault(bhav, ops, my_attribute_count, def_locals[pc]) {
                                // Any Expression that may fault observes all 8 temps (`0xFF`)
                                // at the fault exit before its write occurs.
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
                            if !random_cannot_fault(bhav, ops, my_attribute_count) {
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
                        28 => {
                            // RunTreeByName: if global table or non-303, propagate post-call
                            // liveness into all non-empty-label private trees.
                            let table = u16::from_le_bytes([ops[0], ops[1]]);
                            if (ops[2] & 1 != 0) || table != 303 {
                                global_named_tree_out |= out_all;
                            }
                            0xFF
                        }
                        // All other primitives (11, 26, etc.) may fault on invalid target/state,
                        // observing all 8 temps (`0xFF`) at the fault exit.
                        op if op < 256 => 0xFF,
                        callee if runs_from_own_file(callee) => {
                            if let Some(callee_bhav) = trees.get(&callee)
                                && let Some(&cin) = live_in.get(&callee)
                            {
                                *callee_out_updates.entry(callee).or_insert(0) |= out_all;
                                if callee_entry_safe(callee_bhav, ops) {
                                    let arg_temps = if *ops == [0xFF; 8] {
                                        arity_temp_mask(arities.get(&callee).copied())
                                    } else {
                                        0
                                    };
                                    out_all | cin | arg_temps
                                } else {
                                    0xFF
                                }
                            } else {
                                0xFF
                            }
                        }
                        callee => {
                            if let Some(&(cr, _)) = known_effects.get(&callee)
                                && let Some(&arity) = arities.get(&callee)
                                && (arity <= 4 || (*ops == [0xFF; 8] && arity <= 8))
                            {
                                let arg_temps = if *ops == [0xFF; 8] {
                                    arity_temp_mask(Some(arity))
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

            let entry_in = node_in[0];
            let prev_in = live_in[&id];
            if (prev_in | entry_in) != prev_in {
                live_in.insert(id, prev_in | entry_in);
                changed = true;
            }
        }

        // Propagate caller post-call liveness into callees.
        for (callee, mask) in callee_out_updates {
            if let Some(slot) = live_out.get_mut(&callee) {
                let next = *slot | mask;
                if next != *slot {
                    *slot = next;
                    changed = true;
                }
            }
        }
        // Propagate global RunTreeByName post-call liveness into all non-empty-label trees.
        if global_named_tree_out != 0 {
            for &id in &non_empty_label_trees {
                if let Some(slot) = live_out.get_mut(&id) {
                    let next = *slot | global_named_tree_out;
                    if next != *slot {
                        *slot = next;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    live_out
}
