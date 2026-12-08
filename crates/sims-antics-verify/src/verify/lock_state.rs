//! Lock keys, guard mutexes, named-tree lookups and the parameters a tree mutates.

use super::*;

// ============================================================================
// Part 1B: Symbolic Lock & Cancel-Safety Invariant Prover
// ============================================================================

/// Identifier of an occupancy lock on the interaction's target object (`stack_obj`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum LockKey {
    /// Whole attribute `stack.attr[attr]` set to non-zero and cleared to `0`.
    Scalar(i16),
    /// Single 1-based bit flag `bit` (`1..=16`) in `stack.attr[attr]` set via `flag_set` / cleared via `flag_clear`.
    Bit(i16, u8),
}

impl std::fmt::Display for LockKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Scalar(a) => write!(f, "stack.attr[{a}]"),
            Self::Bit(a, b) => write!(f, "stack.attr[{a}].bit({b})"),
        }
    }
}

/// Scans a guard tree for mutex checks of the form `stack.attr[k] != 0 => false`
/// or `stack.attr[k] flag_test b => false`.
pub(super) fn collect_guard_mutexes(bhav: &Behavior) -> BTreeSet<LockKey> {
    let mut out = BTreeSet::new();
    for ins in &bhav.instructions {
        if ins.opcode != 2 {
            continue;
        }
        let lhs_idx = word_i16(&ins.operands, 0);
        let rhs_idx = word_i16(&ins.operands, 2);
        let op = ins.operands[5];
        let lhs_scope = ins.operands[6];
        let rhs_scope = ins.operands[7];
        if lhs_scope == 1 && rhs_scope == 7 {
            // `if stack.attr[k] != 0 { return false; }` or `if stack.attr[k] == 1 { return false; }`
            if ((op == 16 && rhs_idx == 0) || (op == 2 && rhs_idx != 0))
                && ins.on_true == TARGET_FALSE
            {
                out.insert(LockKey::Scalar(lhs_idx));
            }
            // `if stack.attr[k] == 0 { ... } else { return false; }`
            if op == 2 && rhs_idx == 0 && ins.on_false == TARGET_FALSE {
                out.insert(LockKey::Scalar(lhs_idx));
            }
            // `if stack.attr[k] flag_test b { return false; }`
            if op == 8 && (1..=16).contains(&rhs_idx) && ins.on_true == TARGET_FALSE {
                out.insert(LockKey::Bit(lhs_idx, rhs_idx as u8));
            }
        }
    }
    out
}

/// Scans an action tree for the attributes it tests before taking them, the shape a
/// `Mutex<T>` `try_lock` compiles to: `if stack.attr[k] != 0 { return false; }` (or
/// `return error;`, the `?` form), or `if stack.attr[k] == 0 { .. } else { return false; }`.
/// Each such word is one the tree may find held by another Sim and must then leave held.
///
/// A gate is a zero test of the word whose held edge gives up: nothing reachable from it takes
/// the word (stores anything but `0` in it). Whatever the held branch does before it leaves,
/// clearing the word included, is left to the proof. A word counts when the tree reaches a gate
/// from its entry and every take of the word lies behind one: no path from the entry reaches a
/// take without passing a gate. A tree that can take the word untested (the legacy `lock =` /
/// `with lock` shape, whose later tests are about its own lock) asks for no held proof.
pub(super) fn collect_entry_tests(bhav: &Behavior) -> BTreeSet<i16> {
    let n = bhav.instructions.len();
    let candidates: BTreeSet<i16> = bhav
        .instructions
        .iter()
        .filter_map(|ins| zero_test(ins).map(|(attr, _)| attr))
        .collect();
    let mut out = BTreeSet::new();
    'attrs: for attr in candidates {
        let mut seen = vec![false; n];
        let mut stack = if n > 0 { vec![0usize] } else { Vec::new() };
        let mut gated = false;
        while let Some(pc) = stack.pop() {
            if pc >= n || seen[pc] {
                continue;
            }
            seen[pc] = true;
            let ins = &bhav.instructions[pc];
            if let Some((a, held_edge)) = zero_test(ins)
                && a == attr
                && !branch_takes(bhav, held_edge, attr)
            {
                gated = true;
                continue;
            }
            if attr_write(ins, attr) == Some(true) {
                continue 'attrs;
            }
            stack.extend([usize::from(ins.on_true), usize::from(ins.on_false)]);
        }
        if gated {
            out.insert(attr);
        }
    }
    out
}

/// `stack.attr[k] != 0` or `stack.attr[k] == 0`: the word and the edge taken when it is held.
fn zero_test(ins: &Instruction) -> Option<(i16, u8)> {
    if ins.opcode != 2 || ins.operands[6] != 1 || ins.operands[7] != 7 {
        return None;
    }
    if word_i16(&ins.operands, 2) != 0 {
        return None;
    }
    let attr = word_i16(&ins.operands, 0);
    match ins.operands[5] {
        16 => Some((attr, ins.on_true)),
        2 => Some((attr, ins.on_false)),
        _ => None,
    }
}

/// Whether `ins` writes `stack.attr[attr]`: `Some(true)` when it may store a non-zero value
/// (an indexed `stack.attr[param[i]]` write counts, its index unknown), `Some(false)` for a
/// literal `:= 0`.
fn attr_write(ins: &Instruction, attr: i16) -> Option<bool> {
    if ins.opcode != 2 {
        return None;
    }
    let op = ins.operands[5];
    let assigns = matches!(op, 3..=7 | 9..=13 | 17..=20);
    let lhs_scope = ins.operands[6];
    let hits = (lhs_scope == 1 && word_i16(&ins.operands, 0) == attr) || lhs_scope == 22;
    if !assigns || !hits {
        return None;
    }
    let clears =
        lhs_scope == 1 && op == 5 && ins.operands[7] == 7 && word_i16(&ins.operands, 2) == 0;
    Some(!clears)
}

/// Whether some node reachable from `target` (within the tree) may store a non-zero value in
/// `stack.attr[attr]`.
fn branch_takes(bhav: &Behavior, target: u8, attr: i16) -> bool {
    let n = bhav.instructions.len();
    let mut seen = vec![false; n];
    let mut stack = vec![usize::from(target)];
    while let Some(pc) = stack.pop() {
        if pc >= n || seen[pc] {
            continue;
        }
        seen[pc] = true;
        let ins = &bhav.instructions[pc];
        if attr_write(ins, attr) == Some(true) {
            return true;
        }
        stack.extend([usize::from(ins.on_true), usize::from(ins.on_false)]);
    }
    false
}

/// Resolves a local `Run Tree By Name` (opcode 28) instruction against `model`'s `STR# 303`
/// and private `BHAV`s when `table == 303`, local table (`ops[2] & 1 == 0`), and `mode <= 2`.
pub(super) enum NamedTreeResolution {
    /// Entry is missing or empty in local `STR# 303` -> VM takes `on_false` without calling.
    NoMatchFalse,
    /// Resolved to a private `BHAV` in this object (`4096..=8191`).
    Private(u16),
    /// Dynamic/external/global/invalid target that cannot be resolved from this object alone.
    Unresolved(String),
}

pub(super) fn resolve_named_tree_local(model: &ObjectModel, ops: &[u8; 8]) -> NamedTreeResolution {
    let table = u16::from_le_bytes([ops[0], ops[1]]);
    if table != 303 {
        return NamedTreeResolution::Unresolved(format!(
            "Run Tree By Name uses non-303 string table {table}"
        ));
    }
    if ops[2] & 1 != 0 {
        return NamedTreeResolution::Unresolved(
            "Run Tree By Name reads global STR# 303".to_owned(),
        );
    }
    if ops[5] > 2 {
        return NamedTreeResolution::Unresolved(format!(
            "Run Tree By Name uses invalid mode {}",
            ops[5]
        ));
    }
    let Some(idx) = usize::from(ops[4]).checked_sub(1) else {
        return NamedTreeResolution::NoMatchFalse;
    };
    let Some(name) = model
        .string_entries
        .get(&303)
        .and_then(|t| t.get(idx))
        .filter(|s| !s.is_empty())
    else {
        return NamedTreeResolution::NoMatchFalse;
    };
    // Match `sims-vm/src/program.rs:1236` (`Program::named_tree`):
    // Exact name lookup checks the local library FIRST before semi-global/global, and traps
    // on duplicates. Only a UNIQUE exact match in this object is guaranteed not to be shadowed
    // by a semi-global or global exact match! A case-insensitive-only match may be shadowed.
    let mut exact_matches = model
        .behaviors
        .iter()
        .filter(|(_, (label, _))| label.as_str() == name.as_str());
    if let Some((&callee_id, _)) = exact_matches.next() {
        if exact_matches.next().is_some() {
            return NamedTreeResolution::Unresolved(format!(
                "duplicate local trees named '{name}' trap in Program::named_tree"
            ));
        }
        return NamedTreeResolution::Private(callee_id);
    }
    NamedTreeResolution::Unresolved(format!(
        "Run Tree By Name '{name}' has no unique exact local match and may resolve to a semi-global or global tree"
    ))
}

/// Collects parameter indices that may be mutated anywhere in the reachable instructions of `bhav`
/// so lock discovery never uses stale caller-passed `initial_params` values.
pub(super) fn collect_mutated_params(bhav: &Behavior, reachable: &[bool]) -> BTreeSet<i16> {
    let mut mutated = BTreeSet::new();
    for (idx, ins) in bhav.instructions.iter().enumerate() {
        if !reachable[idx] {
            continue;
        }
        let ops = &ins.operands;
        match ins.opcode {
            0 | 17 => {
                mutated.insert(word_i16(ops, 0));
            }
            2 => {
                let op = ops[5];
                if ops[6] == 9 && matches!(op, 3..=7 | 9..=13 | 17..=20) {
                    mutated.insert(word_i16(ops, 0));
                }
            }
            8 | 12 => {
                if u16::from_le_bytes([ops[2], ops[3]]) == 9 {
                    mutated.insert(word_i16(ops, 0));
                }
            }
            24 if ops[0] == 0 => {
                mutated.insert(i16::from(ops[2] as i8));
            }
            26 if ops[2] & 4 == 0 && ops[4] == 9 => {
                mutated.insert(word_i16(ops, 6));
            }
            31 if ops[4] & 0x80 != 0 && ops[5] == 9 => {
                mutated.insert(i16::from(ops[7]));
            }
            44 if ops[5] & 0x20 == 0 => {
                mutated.insert(0);
            }
            _ => {}
        }
    }
    mutated
}
