//! Reachable nodes, known primitives and scopes, and the constant sets parameters and nodes may hold.

use super::*;

pub(super) fn reachable_nodes(instructions: &[Instruction]) -> Vec<bool> {
    let n = instructions.len();
    let mut visited = vec![false; n];
    if n == 0 {
        return visited;
    }
    let mut queue = VecDeque::new();
    visited[0] = true;
    queue.push_back(0usize);
    while let Some(idx) = queue.pop_front() {
        let ins = &instructions[idx];
        let always_true = is_always_true_instruction(ins);
        let targets: &[u8] = if always_true {
            &[ins.on_true]
        } else {
            &[ins.on_true, ins.on_false]
        };
        for &t in targets {
            if !matches!(t, TARGET_ERROR..=TARGET_FALSE) {
                let next = usize::from(t);
                if next < n && !visited[next] {
                    visited[next] = true;
                    queue.push_back(next);
                }
            }
        }
    }
    visited
}

/// Returns true iff `opcode` is implemented in `sims-vm/src/primitives.rs` (0..=37, 41..=51).
pub(super) fn is_known_primitive(opcode: u16) -> bool {
    matches!(opcode, 0..=37 | 41..=51)
}

/// Returns true iff `scope` is a valid SimAntics memory scope implemented in `sims-vm/src/memory.rs`.
pub(super) fn is_valid_memory_scope(scope: u8) -> bool {
    matches!(scope, 0 | 1 | 3 | 4 | 6..=38)
}

/// Returns true iff `scope` is read-only in `sims-vm/src/memory.rs` (writes trap with 0x13).
pub(super) fn is_read_only_scope(scope: u8) -> bool {
    matches!(scope, 7 | 21 | 23 | 24 | 26 | 32 | 33 | 34 | 35 | 38)
}

/// Returns true iff `routine` is implemented in `sims-vm/src/primitives/generic.rs`.
pub(super) fn is_known_generic_call(routine: i16) -> bool {
    matches!(
        routine,
        2 | 6 | 10 | 11 | 12 | 14 | 15 | 18 | 26 | 28 | 35 | 43
    )
}

/// Legacy OBJD callback word indices matching `sims-vm/src/program.rs:213` (`DEFINITION_CALLBACKS`).
const OBJD_CALLBACK_WORDS: [usize; 30] = [
    0x56 / 2,
    0x0a / 2,
    0x5e / 2,
    0x68 / 2,
    0x78 / 2,
    0x2a / 2,
    0x7c / 2,
    0x64 / 2,
    0x9c / 2,
    0x58 / 2,
    0x94 / 2,
    0x60 / 2,
    0x5a / 2,
    0x6a / 2,
    0x6e / 2,
    0x22 / 2,
    0x0c / 2,
    0x18 / 2,
    0x30 / 2,
    0x32 / 2,
    0x34 / 2,
    0x36 / 2,
    0x38 / 2,
    0x3a / 2,
    0x3c / 2,
    0x3e / 2,
    0x40 / 2,
    0x42 / 2,
    0x76 / 2,
    0xa0 / 2,
];

/// For private helper BHAVs that are NOT external entry points (OBJD/OBJf/TTAB) and are
/// invoked exclusively via inline constant calls (`operands != [0xFF; 8]`), computes the
/// exact finite set of constant values each parameter `0..4` can take across all callers.
pub(super) fn compute_private_helper_param_consts(
    model: &ObjectModel,
) -> BTreeMap<u16, [Option<BTreeSet<i16>>; 4]> {
    let mut entry_points = BTreeSet::new();
    for objd in model.objds.values() {
        for &idx in &OBJD_CALLBACK_WORDS {
            let id = objd.words.get(idx).copied().unwrap_or(0);
            if id >= 4096 {
                entry_points.insert(id);
            }
        }
    }
    for objf in model.objfs.values() {
        for e in &objf.entries {
            if e.condition >= 4096 {
                entry_points.insert(e.condition);
            }
            if e.action >= 4096 {
                entry_points.insert(e.action);
            }
        }
    }
    for ttab in model.ttabs.values() {
        for inter in &ttab.interactions {
            if inter.action >= 4096 {
                entry_points.insert(inter.action);
            }
            if inter.test >= 4096 {
                entry_points.insert(inter.test);
            }
        }
    }

    let mut result: BTreeMap<u16, [Option<BTreeSet<i16>>; 4]> = BTreeMap::new();
    let mut poisoned: BTreeSet<u16> = entry_points;
    let mut called: BTreeSet<u16> = BTreeSet::new();
    let mut has_dynamic_tree_dispatch = false;

    for (_, bhav) in model.behaviors.values() {
        let reach = if bhav.kind == 4 {
            vec![true; bhav.instructions.len()]
        } else {
            reachable_nodes(&bhav.instructions)
        };
        for (i, ins) in bhav.instructions.iter().enumerate() {
            if !reach[i] {
                continue;
            }
            // `FindBestInteraction` (3), `RunFunctionalTree` (20), `RunTreeByName` (28),
            // `GosubFoundAction` (30), and `Reach` (47, which runs `"CT - Grab"` / `"CT - Put"`
            // by name) can invoke private trees dynamically, so no private helper has a closed
            // inline caller set.
            if matches!(ins.opcode, 3 | 20 | 28 | 30 | 47) {
                has_dynamic_tree_dispatch = true;
            }
            if !(4096..=8191).contains(&ins.opcode) {
                continue;
            }
            called.insert(ins.opcode);
            if ins.operands == [0xFF; 8] {
                poisoned.insert(ins.opcode);
                continue;
            }
            let entry = result
                .entry(ins.opcode)
                .or_insert_with(|| std::array::from_fn(|_| Some(BTreeSet::new())));
            for (p, slot) in entry.iter_mut().enumerate() {
                if let Some(set) = slot {
                    set.insert(word_i16(&ins.operands, p * 2));
                    if set.len() > 16 {
                        *slot = None;
                    }
                }
            }
        }
    }

    if has_dynamic_tree_dispatch {
        return BTreeMap::new();
    }
    result.retain(|id, _| called.contains(id) && !poisoned.contains(id));
    result
}

type SlotConstMap = BTreeMap<i16, Option<BTreeSet<i16>>>;

/// Forward constant-set dataflow over reachable CFG nodes for sound static trap checking.
pub(super) fn compute_node_const_sets(
    model: &ObjectModel,
    bhav: &Behavior,
    reachable: &[bool],
    init_params: Option<&[Option<BTreeSet<i16>>; 4]>,
) -> Vec<(SlotConstMap, SlotConstMap)> {
    let n = bhav.instructions.len();
    let mut in_states: Vec<Option<(SlotConstMap, SlotConstMap)>> = vec![None; n];
    if n == 0 {
        return Vec::new();
    }

    let mut init_p = BTreeMap::new();
    if let Some(pconsts) = init_params {
        for (i, slot) in pconsts.iter().enumerate() {
            if let Some(set) = slot {
                init_p.insert(i as i16, Some(set.clone()));
            }
        }
    }
    let init_l = BTreeMap::new(); // Uninitialized locals are Top (None) — never assumed 0!
    let mut work = VecDeque::new();
    if bhav.kind == 4 {
        for (i, state) in in_states.iter_mut().enumerate() {
            *state = Some((init_p.clone(), init_l.clone()));
            work.push_back(i);
        }
    } else {
        in_states[0] = Some((init_p, init_l));
        work.push_back(0usize);
    }

    let join_slot = |dst: &mut BTreeMap<i16, Option<BTreeSet<i16>>>,
                     src: &BTreeMap<i16, Option<BTreeSet<i16>>>|
     -> bool {
        let mut changed = false;
        let keys: BTreeSet<i16> = dst.keys().chain(src.keys()).copied().collect();
        for k in keys {
            let a = dst.get(&k).and_then(|v| v.as_ref());
            let b = src.get(&k).and_then(|v| v.as_ref());
            let merged = match (a, b) {
                (Some(sa), Some(sb)) => {
                    let mut u = sa.clone();
                    u.extend(sb.iter().copied());
                    if u.len() <= 16 { Some(u) } else { None }
                }
                _ => None,
            };
            if dst.get(&k) != Some(&merged) {
                dst.insert(k, merged);
                changed = true;
            }
        }
        changed
    };

    while let Some(u) = work.pop_front() {
        if !reachable[u] {
            continue;
        }
        let Some((cur_p, cur_l)) = in_states[u].clone() else {
            continue;
        };
        let ins = &bhav.instructions[u];
        let ops = &ins.operands;
        // Compute branch-specific outgoing const sets:
        // - Relationship read (opcode 26) writes its destination ONLY on `on_true` (`relationship.rs:190`).
        // - Animate (opcode 44) writes its event destination ONLY on `on_false` (`animate.rs:197`).
        let mut true_p = cur_p.clone();
        let mut true_l = cur_l.clone();
        let mut false_p = cur_p;
        let mut false_l = cur_l;

        match ins.opcode {
            0 => {
                let p = word_i16(ops, 0);
                true_p.insert(p, Some(BTreeSet::from([0])));
                false_p.insert(p, Some(BTreeSet::from([0])));
            }
            2 => {
                let lhs_idx = word_i16(ops, 0);
                let rhs_idx = word_i16(ops, 2);
                let op = ops[5];
                let lhs_scope = ops[6];
                let rhs_scope = ops[7];
                if matches!(op, 3..=7 | 9..=13 | 17..=20) && matches!(lhs_scope, 9 | 25) {
                    let rhs_vals = if op == 5 {
                        match rhs_scope {
                            7 => Some(BTreeSet::from([rhs_idx])),
                            9 => true_p.get(&rhs_idx).and_then(|v| v.clone()),
                            25 => true_l.get(&rhs_idx).and_then(|v| v.clone()),
                            26 => lookup_bcon(model, rhs_idx).map(|v| BTreeSet::from([v])),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if lhs_scope == 9 {
                        true_p.insert(lhs_idx, rhs_vals.clone());
                        false_p.insert(lhs_idx, rhs_vals);
                    } else {
                        true_l.insert(lhs_idx, rhs_vals.clone());
                        false_l.insert(lhs_idx, rhs_vals);
                    }
                }
            }
            8 | 12 => {
                let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                let dst_idx = word_i16(ops, 0);
                if dst_scope == 9 {
                    true_p.insert(dst_idx, None);
                    false_p.insert(dst_idx, None);
                } else if dst_scope == 25 {
                    true_l.insert(dst_idx, None);
                    false_l.insert(dst_idx, None);
                }
            }
            17 => {
                let p = word_i16(ops, 0);
                true_p.insert(p, None);
                false_p.insert(p, None);
            }
            24 if ops[0] == 0 => {
                // Old Relationship read writes `param[ops[2] as i8]` on `on_true` only (`relationship.rs:61`).
                true_p.insert(i16::from(ops[2] as i8), None);
            }
            26 if ops[2] & 4 == 0 => {
                // Relationship read writes into `(ops[4], word_i16(ops, 6))` on `on_true` only.
                if ops[4] == 9 {
                    true_p.insert(word_i16(ops, 6), None);
                } else if ops[4] == 25 {
                    true_l.insert(word_i16(ops, 6), None);
                }
            }
            31 if ops[4] & 0x80 != 0 => {
                let idx = i16::from(ops[7]);
                if ops[5] == 9 {
                    true_p.insert(idx, None);
                    false_p.insert(idx, None);
                } else if ops[5] == 25 {
                    true_l.insert(idx, None);
                    false_l.insert(idx, None);
                }
            }
            44 => {
                // Animate stores event into local/param[0] on `on_false` only (`animate.rs:197`).
                if ops[5] & 0x20 != 0 {
                    false_l.insert(i16::from(ops[2]), None);
                } else {
                    false_p.insert(0, None);
                }
            }
            _ => {}
        }

        let mut propagate =
            |t: u8,
             out_p: &BTreeMap<i16, Option<BTreeSet<i16>>>,
             out_l: &BTreeMap<i16, Option<BTreeSet<i16>>>| {
                if !matches!(t, TARGET_ERROR..=TARGET_FALSE) && usize::from(t) < n {
                    let v = usize::from(t);
                    match &mut in_states[v] {
                        None => {
                            in_states[v] = Some((out_p.clone(), out_l.clone()));
                            work.push_back(v);
                        }
                        Some((vp, vl)) => {
                            let cp = join_slot(vp, out_p);
                            let cl = join_slot(vl, out_l);
                            if cp || cl {
                                work.push_back(v);
                            }
                        }
                    }
                }
            };
        propagate(ins.on_true, &true_p, &true_l);
        if !is_always_true_instruction(ins) {
            propagate(ins.on_false, &false_p, &false_l);
        }
    }

    in_states
        .into_iter()
        .map(|s| s.unwrap_or_default())
        .collect()
}
