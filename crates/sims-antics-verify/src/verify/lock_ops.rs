//! The lock operations a tree performs and the per-object lock check.

use super::*;

/// Collects scalar/bitmask lock acquires and releases reachable from `root_tree`
/// (inlining private BHAV callees with constant param propagation).
fn collect_tree_lock_ops(
    model: &ObjectModel,
    root_tree: u16,
    initial_params: &[SymWord],
    depth: usize,
    out: &mut TreeLockOps,
) {
    if depth > 6 {
        out.truncated = true;
        return;
    }
    let Some((_, bhav)) = model.behaviors.get(&root_tree) else {
        return;
    };
    let reachable = if bhav.kind == 4 {
        vec![true; bhav.instructions.len()]
    } else {
        reachable_nodes(&bhav.instructions)
    };
    let mutated_params = collect_mutated_params(bhav, &reachable);
    let resolve_val = |scope: u8, idx: i16| -> Option<i16> {
        match scope {
            7 => Some(idx),
            9 => {
                if mutated_params.contains(&idx) {
                    return None;
                }
                match initial_params.get(idx as usize).copied() {
                    Some(SymWord::Const(v)) => Some(v),
                    _ => None,
                }
            }
            26 => lookup_bcon(model, idx),
            _ => None,
        }
    };

    let record_unknown_dst_write = |scope: u8, idx: i16, out: &mut TreeLockOps| {
        if scope == 1 {
            out.acquires.insert(LockKey::Scalar(idx));
            out.written_attrs.insert(idx);
        } else if scope == 22 {
            if let Some(attr_idx) = resolve_val(9, idx) {
                out.acquires.insert(LockKey::Scalar(attr_idx));
                out.written_attrs.insert(attr_idx);
            } else {
                out.wildcard_attr_write = true;
            }
        }
    };

    for (idx, ins) in bhav.instructions.iter().enumerate() {
        if !reachable[idx] {
            continue;
        }
        if ins.opcode == 2 {
            let lhs_idx = word_i16(&ins.operands, 0);
            let rhs_idx = word_i16(&ins.operands, 2);
            let op = ins.operands[5];
            let lhs_scope = ins.operands[6];
            let rhs_scope = ins.operands[7];
            if lhs_scope == 1 {
                match op {
                    5 => {
                        if let Some(v) = resolve_val(rhs_scope, rhs_idx) {
                            if v == 0 {
                                out.releases.insert(LockKey::Scalar(lhs_idx));
                            } else {
                                out.acquires.insert(LockKey::Scalar(lhs_idx));
                            }
                        } else {
                            // Unknown/symbolic write to stack.attr[lhs_idx] can acquire it.
                            out.acquires.insert(LockKey::Scalar(lhs_idx));
                            out.written_attrs.insert(lhs_idx);
                        }
                    }
                    9 => {
                        if let Some(b) = resolve_val(rhs_scope, rhs_idx)
                            && (1..=16).contains(&b)
                        {
                            out.acquires.insert(LockKey::Bit(lhs_idx, b as u8));
                        } else {
                            out.acquires.insert(LockKey::Scalar(lhs_idx));
                            out.written_attrs.insert(lhs_idx);
                        }
                    }
                    10 => {
                        if let Some(b) = resolve_val(rhs_scope, rhs_idx)
                            && (1..=16).contains(&b)
                        {
                            out.releases.insert(LockKey::Bit(lhs_idx, b as u8));
                        }
                    }
                    3 | 4 | 6 | 7 | 12 | 13 | 18 | 19 | 20 => {
                        out.acquires.insert(LockKey::Scalar(lhs_idx));
                        out.written_attrs.insert(lhs_idx);
                    }
                    _ => {}
                }
            } else if lhs_scope == 22 && matches!(op, 3..=7 | 9..=13 | 17..=20) {
                // Scope 22 writes `stack.attr[param[lhs_idx]]`.
                if let Some(attr_idx) = resolve_val(9, lhs_idx) {
                    if op == 5 && resolve_val(rhs_scope, rhs_idx) == Some(0) {
                        out.releases.insert(LockKey::Scalar(attr_idx));
                    } else {
                        out.acquires.insert(LockKey::Scalar(attr_idx));
                        out.written_attrs.insert(attr_idx);
                    }
                } else {
                    out.wildcard_attr_write = true;
                }
            }
        } else if matches!(ins.opcode, 8 | 12) {
            let dst_scope = u16::from_le_bytes([ins.operands[2], ins.operands[3]]);
            if dst_scope <= 255 {
                record_unknown_dst_write(dst_scope as u8, word_i16(&ins.operands, 0), out);
            }
        } else if ins.opcode == 26 && ins.operands[2] & 4 == 0 {
            // Relationship read writes an arbitrary value into `(ops[4], word_i16(ops, 6))`
            // on the true branch (`relationship.rs:178-195`).
            record_unknown_dst_write(ins.operands[4], word_i16(&ins.operands, 6), out);
        } else if ins.opcode == 31 && ins.operands[4] & 0x80 != 0 {
            record_unknown_dst_write(ins.operands[5], i16::from(ins.operands[7]), out);
        } else if matches!(ins.opcode, 3 | 30 | 47) {
            // FindBestInteraction (3, TTAB check trees), GosubFoundAction (30), and
            // Reach (47, CT - Grab/Put) invoke dynamic trees.
            out.has_dynamic_call = true;
        } else if matches!(ins.opcode, 20 | 28) {
            let resolution = if ins.opcode == 20 {
                resolve_functional_tree(model, &ins.operands)
            } else {
                resolve_named_tree_local(model, &ins.operands)
            };
            match resolution {
                NamedTreeResolution::NoMatchFalse => {}
                // Mode 1 runs the tree as the target, whose own attributes this scan would
                // take for the actor's; the prover gives up there too.
                NamedTreeResolution::Private(callee_id)
                    if ins.opcode == 28
                        && ins.operands[5] == 1
                        && may_depend_on_identity(model, callee_id, 0) =>
                {
                    out.has_dynamic_call = true;
                }
                NamedTreeResolution::Private(callee_id) => {
                    let call_params = vec![SymWord::Unknown; 8];
                    collect_tree_lock_ops(model, callee_id, &call_params, depth + 1, out);
                }
                NamedTreeResolution::Unresolved(_) => {
                    out.has_dynamic_call = true;
                }
            }
        } else if (4096..=8191).contains(&ins.opcode) {
            let call_params = if ins.operands == [0xFF; 8] {
                vec![SymWord::Unknown; 8]
            } else {
                (0..4)
                    .map(|i| SymWord::Const(word_i16(&ins.operands, i * 2)))
                    .collect()
            };
            collect_tree_lock_ops(model, ins.opcode, &call_params, depth + 1, out);
        }
    }
}

#[derive(Debug)]
pub(super) enum LockProofFailure {
    Leak {
        lock: LockKey,
        exit_label: &'static str,
        trace: Vec<String>,
    },
    Inconclusive {
        reason: String,
        trace: Vec<String>,
    },
    /// A lock another Sim held at entry is released on a reachable exit.
    ForeignRelease {
        lock: LockKey,
        exit_label: &'static str,
        trace: Vec<String>,
    },
}

pub(super) fn lookup_bcon(model: &ObjectModel, addr: i16) -> Option<i16> {
    let raw = addr as u16;
    let table = raw >> 7;
    let entry = usize::from(raw & 127);
    if table < 64 {
        model.bcons.get(&(4096 + table))?.get(entry).copied()
    } else {
        None
    }
}

pub(super) fn verify_object_locks(
    model: &ObjectModel,
    mode: LockProofMode,
    violations: &mut Vec<SafetyViolation>,
    stats: &mut Vec<LockProofStats>,
) -> (usize, usize) {
    // First collect all (action, test) pairs from TTABs and gather releases across all interactions
    // so persistent state toggles (e.g. TurnOn sets attr[1]:=1, TurnOff sets attr[1]:=0) are
    // cleanly distinguished from leaked occupancy locks.
    let mut interactions: Vec<(u16, u16)> = Vec::new();
    for ttab in model.ttabs.values() {
        for inter in &ttab.interactions {
            if inter.action >= 4096 && model.behaviors.contains_key(&inter.action) {
                interactions.push((inter.action, inter.test));
            }
        }
    }

    let mut per_inter_ops: Vec<(TreeLockOps, BTreeSet<LockKey>)> =
        Vec::with_capacity(interactions.len());
    for &(action, test) in &interactions {
        let mut ops = TreeLockOps::default();
        collect_tree_lock_ops(model, action, &[], 0, &mut ops);
        let guard_mutexes = model
            .behaviors
            .get(&test)
            .map(|(_, b)| collect_guard_mutexes(b))
            .unwrap_or_default();
        per_inter_ops.push((ops, guard_mutexes));
    }

    // Identify attributes that act as scoped mutexes anywhere on this object (acquired AND released
    // within at least one interaction). A persistent multi-interaction toggle (like TV power or
    // lamp on/off) has separate TurnOn (only sets) and TurnOff (only clears) interactions.
    let mut scoped_mutexes: BTreeSet<LockKey> = BTreeSet::new();
    let mut all_guarded_mutexes: BTreeSet<LockKey> = BTreeSet::new();
    for (ops, guards) in &per_inter_ops {
        all_guarded_mutexes.extend(guards.iter().copied());
        for &lock in &ops.acquires {
            if ops.releases.contains(&lock) {
                scoped_mutexes.insert(lock);
            }
        }
    }

    let mut locks_verified = 0usize;
    let mut held_locks_verified = 0usize;
    let mut checked_actions = BTreeSet::new();

    for (idx, &(action, _test)) in interactions.iter().enumerate() {
        if !checked_actions.insert(action) {
            continue;
        }
        let (ops, guard_mutexes) = &per_inter_ops[idx];
        let (tree_name, _) = &model.behaviors[&action];
        if ops.truncated {
            violations.push(SafetyViolation {
                object: model.name.clone(),
                tree_id: Some(action),
                tree_name: tree_name.clone(),
                category: SafetyCategory::InconclusiveProof,
                node: None,
                message: "lock discovery exceeded private call-depth limit (6)".to_owned(),
                path: Vec::new(),
            });
            continue;
        }

        let mut tracked_locks = BTreeSet::new();
        for &lock in &ops.acquires {
            if ops.releases.contains(&lock) || scoped_mutexes.contains(&lock) {
                // Acquired and released in this interaction (or a known scoped mutex on this object).
                tracked_locks.insert(lock);
            } else if guard_mutexes.contains(&lock) {
                // Guarded as mutex and acquired here; only exempt if another interaction
                // acts strictly as a dedicated release toggle (releases without acquiring).
                let is_persistent_toggle =
                    per_inter_ops.iter().enumerate().any(|(j, (other_ops, _))| {
                        j != idx
                            && other_ops.releases.contains(&lock)
                            && !other_ops.acquires.contains(&lock)
                    });
                if !is_persistent_toggle {
                    tracked_locks.insert(lock);
                }
            }
        }
        // Any arbitrary write to `stack.attr[a]` (e.g. Relationship read, Random, SetToNext)
        // can set any scalar or bitmask mutex living on attribute `a`.
        if !ops.written_attrs.is_empty() {
            for &lock in scoped_mutexes.iter().chain(all_guarded_mutexes.iter()) {
                let attr = match lock {
                    LockKey::Scalar(a) | LockKey::Bit(a, _) => a,
                };
                if ops.written_attrs.contains(&attr) {
                    tracked_locks.insert(lock);
                }
            }
        }
        // If this interaction writes through scope 22 with an unknown index or invokes an
        // unresolved `Run Tree By Name`, it can alias any known scoped or guarded mutex.
        if ops.wildcard_attr_write || ops.has_dynamic_call {
            tracked_locks.extend(scoped_mutexes.iter().copied());
            tracked_locks.extend(all_guarded_mutexes.iter().copied());
        }

        if tracked_locks.is_empty() {
            if ops.has_dynamic_call {
                violations.push(SafetyViolation {
                    object: model.name.clone(),
                    tree_id: Some(action),
                    tree_name: tree_name.clone(),
                    category: SafetyCategory::InconclusiveProof,
                    node: None,
                    message: "reachable dynamic tree call prevents complete lock safety proof"
                        .to_owned(),
                    path: Vec::new(),
                });
            }
            continue;
        }

        let (verdict, run) =
            prove_interaction_lock_safety(model, action, &tracked_locks, None, mode);
        stats.push(LockProofStats {
            tree_id: action,
            tree_name: tree_name.clone(),
            sliced_states: run.sliced_states,
            full_states: run.full_states,
            proved_by_slice: run.proved_by_slice,
        });
        match verdict {
            Ok(verified_count) => locks_verified += verified_count,
            Err(failure) => report_lock_failure(model, action, tree_name, failure, violations),
        }
        // A lock the action tests before taking it (`try_lock`) may be found held by another
        // Sim: explored again from that state, every exit must leave it held.
        for attr in collect_entry_tests(&model.behaviors[&action].1) {
            if !tracked_locks.contains(&LockKey::Scalar(attr)) {
                continue;
            }
            let (held, _) =
                prove_interaction_lock_safety(model, action, &tracked_locks, Some(attr), mode);
            match held {
                Ok(_) => {
                    locks_verified += 1;
                    held_locks_verified += 1;
                }
                Err(failure) => report_lock_failure(model, action, tree_name, failure, violations),
            }
        }
    }

    (locks_verified, held_locks_verified)
}

/// Records why an interaction's lock proof failed.
fn report_lock_failure(
    model: &ObjectModel,
    action: u16,
    tree_name: &str,
    failure: LockProofFailure,
    violations: &mut Vec<SafetyViolation>,
) {
    let (category, message, path) = match failure {
        LockProofFailure::Leak {
            lock,
            exit_label,
            trace,
        } => (
            SafetyCategory::LockLeak,
            format!("occupancy lock {lock} remains held on reachable {exit_label} exit"),
            trace,
        ),
        LockProofFailure::ForeignRelease {
            lock,
            exit_label,
            trace,
        } => (
            SafetyCategory::LockLeak,
            format!(
                "occupancy lock {lock} held by another Sim at entry is released on reachable {exit_label} exit"
            ),
            trace,
        ),
        LockProofFailure::Inconclusive { reason, trace } => (
            SafetyCategory::InconclusiveProof,
            format!("lock safety proof incomplete: {reason}"),
            trace,
        ),
    };
    violations.push(SafetyViolation {
        object: model.name.clone(),
        tree_id: Some(action),
        tree_name: tree_name.to_owned(),
        category,
        node: None,
        message,
        path,
    });
}

pub(super) fn eval_sym_operand(
    model: &ObjectModel,
    state: &LockState,
    scope: u8,
    idx: i16,
) -> SymWord {
    let frame = state.frames.last().expect("non-empty frame stack");
    match scope {
        7 => SymWord::Const(idx),
        8 => state
            .temps
            .get(idx as usize)
            .copied()
            .unwrap_or(SymWord::Unknown),
        9 => frame
            .params
            .get(idx as usize)
            .copied()
            .unwrap_or(SymWord::Unknown),
        10 => frame.stack_obj,
        11 => match state.temps.get(idx as usize).copied() {
            Some(SymWord::Const(t)) => state
                .temps
                .get(t as usize)
                .copied()
                .unwrap_or(SymWord::Unknown),
            _ => SymWord::Unknown,
        },
        22 => {
            // Scope 22 is `stack.attr[param[idx]]` (`sims-vm/src/memory.rs:461`).
            if frame.stack_obj == SymWord::InitialTarget
                && let Some(SymWord::Const(attr_idx)) = frame.params.get(idx as usize).copied()
            {
                match state.target_attrs.get(&attr_idx) {
                    Some(LockVal::Concrete(v)) => SymWord::Const(*v),
                    _ => SymWord::Unknown,
                }
            } else {
                SymWord::Unknown
            }
        }
        25 => frame
            .locals
            .get(idx as usize)
            .copied()
            .unwrap_or(SymWord::Unknown),
        26 => lookup_bcon(model, idx).map_or(SymWord::Unknown, SymWord::Const),
        1 if frame.stack_obj == SymWord::InitialTarget => match state.target_attrs.get(&idx) {
            Some(LockVal::Concrete(v)) => SymWord::Const(*v),
            _ => SymWord::Unknown,
        },
        _ => SymWord::Unknown,
    }
}

pub(super) fn write_sym_operand(state: &mut LockState, scope: u8, idx: i16, val: SymWord) {
    let frame = state.frames.last_mut().expect("non-empty frame stack");
    match scope {
        8 => {
            if let Some(slot) = state.temps.get_mut(idx as usize) {
                *slot = val;
            }
        }
        9 => {
            if let Some(slot) = frame.params.get_mut(idx as usize) {
                *slot = val;
            }
        }
        10 => {
            frame.stack_obj = val;
        }
        11 => {
            // Scope 11 writes `temp[temp[idx]]` (`sims-vm/src/memory.rs:446`).
            match state.temps.get(idx as usize).copied() {
                Some(SymWord::Const(t)) => {
                    if let Some(slot) = state.temps.get_mut(t as usize) {
                        *slot = val;
                    }
                }
                _ => {
                    state.temps.fill(SymWord::Unknown);
                }
            }
        }
        13 => {
            // Scope 13 writes `stack_obj.temp[idx]`; if `stack_obj == me`, this aliases
            // the actor's `temp[idx]` (`sims-vm/src/memory.rs:447`), so conservatively clear
            // any known constant in `state.temps[idx]`.
            if let Some(slot) = state.temps.get_mut(idx as usize) {
                *slot = SymWord::Unknown;
            }
        }
        25 => {
            if let Some(slot) = frame.locals.get_mut(idx as usize) {
                *slot = val;
            }
        }
        _ => {}
    }
}
