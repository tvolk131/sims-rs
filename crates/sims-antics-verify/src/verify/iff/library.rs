//! Runnable nodes, inline call words, `par_map`, and the library temp-effect and private-caller audits.

use super::*;

/// Which nodes of `bhav` the VM can run: those reachable from an entry over the edges
/// the VM can take. A kind-4 tree is entered at any node (`interpreter.rs:964`); every
/// other tree at node 0. Node indices past 250 never run: a target there is invalid or
/// an exit (`interpreter.rs:1695`). An instruction that always succeeds (an assignment,
/// say) never takes its false edge, and Random never does (`random.rs`).
pub(super) fn runnable_nodes(bhav: &Behavior) -> Vec<bool> {
    const LAST_NODE: usize = 250;
    let n = bhav.instructions.len();
    let runnable = n.min(LAST_NODE + 1);
    let mut runs = vec![false; n];
    let mut stack: Vec<usize> = if bhav.kind == 4 {
        (0..runnable).collect()
    } else {
        vec![0]
    };
    while let Some(node) = stack.pop() {
        if node >= runnable || runs[node] {
            continue;
        }
        runs[node] = true;
        let ins = &bhav.instructions[node];
        stack.push(usize::from(ins.on_true));
        let always_true = never_branches_false(ins);
        if !always_true {
            stack.push(usize::from(ins.on_false));
        }
    }
    runs
}

/// The `arity` argument words a call at `node` passes inline: its operand words, then
/// (past four) the bytes of the following nodes (`interpreter.rs:1539`). `None` when they
/// run past the tree's end.
pub(super) fn inline_call_words(
    instructions: &[sims_formats::behavior::Instruction],
    node: usize,
    arity: usize,
) -> Option<Vec<i16>> {
    let mut bytes: Vec<u8> = instructions.get(node)?.operands.to_vec();
    for next in &instructions[node + 1..] {
        if bytes.len() >= 2 * arity {
            break;
        }
        bytes.extend_from_slice(&next.opcode.to_le_bytes());
        bytes.extend_from_slice(&[next.on_true, next.on_false]);
        bytes.extend_from_slice(&next.operands);
    }
    if bytes.len() < 2 * arity {
        return None;
    }
    Some(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .take(arity)
            .map(|&w| i16::from_le_bytes(w))
            .collect(),
    )
}

/// `f` of every item, in order, computed on up to `available_parallelism` threads.
/// Items are handed out one at a time, so one slow item does not hold up a batch.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(items.len());
    if threads <= 1 {
        return items.iter().map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else {
                            break out;
                        };
                        out.push((i, f(item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| match w.join() {
                Ok(out) => out,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    });
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}

/// OBJD byte offsets of the 30 callback slots when no `OBJf` table exists
/// (`sims-vm` `program.rs` `DEFINITION_CALLBACKS`).
pub(super) const DEFINITION_CALLBACKS: [usize; 30] = [
    0x56, 0x0a, 0x5e, 0x68, 0x78, 0x2a, 0x7c, 0x64, 0x9c, 0x58, 0x94, 0x60, 0x5a, 0x6a, 0x6e, 0x22,
    0x0c, 0x18, 0x30, 0x32, 0x34, 0x36, 0x38, 0x3a, 0x3c, 0x3e, 0x40, 0x42, 0x76, 0xa0,
];

/// Reachable nodes of a lifted [`BhavChunk`], matching [`runnable_nodes`].
pub(super) fn runnable_chunk_nodes(bhav: &BhavChunk) -> Vec<bool> {
    const LAST_NODE: usize = 250;
    let n = bhav.instructions.len();
    let runnable = n.min(LAST_NODE + 1);
    let mut runs = vec![false; n];
    let mut stack: Vec<usize> = if bhav.kind == 4 {
        (0..runnable).collect()
    } else if runnable > 0 {
        vec![0]
    } else {
        Vec::new()
    };
    while let Some(node) = stack.pop() {
        if node >= runnable || runs[node] {
            continue;
        }
        runs[node] = true;
        let ins = &bhav.instructions[node];
        stack.push(usize::from(ins.on_true));
        let always_true = never_branches_false(ins);
        if !always_true {
            stack.push(usize::from(ins.on_false));
        }
    }
    runs
}

/// Conservatively computes `(may_read_temps, may_write_temps)` bitmasks over
/// `me.temps[0..8]` for every non-indexed private tree (`4096..=8191`, `kind != 4`),
/// using `known_effects` for trusted global/semi-global library callees.
/// Used in behavioral mode so direct calls to private/library helpers only observe and
/// havoc temp registers that the callee may read or modify.
pub fn compute_callee_temp_effects(
    trees: &BTreeMap<u16, BhavChunk>,
    arities: &BTreeMap<u16, usize>,
    known_effects: &BTreeMap<u16, (u8, u8)>,
) -> BTreeMap<u16, (u8, u8)> {
    compute_temp_effects_in_range(trees, arities, known_effects, runs_from_own_file)
}

/// Conservatively computes `(may_read_temps, may_write_temps)` bitmasks for every
/// non-indexed BHAV in a trusted global (`is_global == true`: `256..=4095`) or semi-global
/// (`is_global == false`: `8192..=65535`) library IFF, using `known_effects` for already-
/// analyzed libraries (e.g., globals when analyzing a semi-global file).
///
/// Uses the exact same chunk-selection order as `sims-vm`'s library loader ([`vm_kept_bhavs`]);
/// any tree that fails to lift or has `kind == 4` is omitted (so callers conservatively treat
/// it as `(0xFF, 0xFF)`).
pub fn library_temp_effects_from_iff(
    iff_bytes: &[u8],
    arities: &BTreeMap<u16, usize>,
    known_effects: &BTreeMap<u16, (u8, u8)>,
    is_global: bool,
) -> Result<BTreeMap<u16, (u8, u8)>> {
    let iff = Iff::parse(iff_bytes.to_vec())?;
    let in_range = |id: u16| {
        if is_global {
            (256..=4095).contains(&id)
        } else {
            id >= 8192
        }
    };
    let kept = vm_kept_bhavs(&iff);
    let mut trees = BTreeMap::new();
    for c in kept.chunks {
        if in_range(c.id)
            && (c.flags & DELETED) == 0
            && !kept.duplicates.contains_key(&c.id)
            && let Ok(bhav) = lift(&iff, c)
            && (0x8000..=0x8002).contains(&bhav.format)
            && !bhav.instructions.is_empty()
        {
            trees.insert(c.id, bhav);
        }
    }
    Ok(compute_temp_effects_in_range(
        &trees,
        arities,
        known_effects,
        in_range,
    ))
}

/// Audits a trusted global (`is_global == true`: `256..=4095`) or semi-global
/// (`is_global == false`: `8192..=65535`) library IFF for any direct calls back into an
/// object's private trees (`4096..=8191`, `sims-vm/src/interpreter.rs:781`) and, for
/// `Global.iff`, for all tree names in `STR# 303`. A semi-global file's `TTAB` actions and
/// guards in the private range count as calls too: an object can inherit that table.
///
/// Scans every BHAV chunk in range — including chunks with the `DELETED` flag, kind-4
/// trees, and duplicate IDs — because `sims-vm`'s library loader loads every `BHAV` chunk
/// regardless of `DELETED` (`sims-vm/src/program.rs:661-664`). Likewise parses every
/// global `STR# 303` chunk regardless of `DELETED`, ignoring parse failure only on a
/// `DELETED` `STR#` (`program.rs:666-672`). If any BHAV in range fails to lift, or any
/// non-deleted global `STR# 303` fails to parse, sets `incomplete = true` so callers
/// conservatively pin all private trees to `0xFF`.
pub fn library_private_callers_from_iff(
    iff_bytes: &[u8],
    is_global: bool,
) -> Result<LibraryPrivateCallers> {
    let iff = Iff::parse(iff_bytes.to_vec())?;
    let in_range = |id: u16| {
        if is_global {
            (256..=4095).contains(&id)
        } else {
            id >= 8192
        }
    };
    let mut out = LibraryPrivateCallers {
        globals_audited: is_global,
        semiglobal_audited: !is_global,
        ..LibraryPrivateCallers::default()
    };
    for c in &iff.chunks {
        if &c.tag != b"BHAV" || !in_range(c.id) {
            continue;
        }
        let Ok(bhav) = lift(&iff, c) else {
            out.incomplete = true;
            continue;
        };
        for ins in &bhav.instructions {
            if runs_from_own_file(ins.opcode) {
                out.called_private_ids.insert(ins.opcode);
            } else if !is_global
                && ((256..=4095).contains(&ins.opcode)
                    || (ins.opcode == 28 && (ins.operands[2] & 1 != 0)))
            {
                out.calls_globals = true;
            }
        }
    }
    if !is_global {
        // An object whose definition names an interaction table its own file lacks uses the
        // semi-global file's table of that ID (`sims-vm/src/program/lookup.rs:233-237`),
        // and the actions and guards it names run from the object's file. A table the VM
        // cannot parse is never run (`program/loading.rs:84`, `lookup.rs:243`).
        for c in iff.chunks.iter().filter(|c| &c.tag == b"TTAB") {
            let Ok(table) = InteractionTable::parse(iff.data(c)) else {
                continue;
            };
            for entry in &table.interactions {
                for id in [entry.action, entry.test] {
                    if runs_from_own_file(id) {
                        out.called_private_ids.insert(id);
                    }
                }
            }
        }
    }
    if is_global {
        for c in &iff.chunks {
            if &c.tag != b"STR#" || c.id != 303 {
                continue;
            }
            let Ok(table) = StringTable::parse_chunk(iff.data(c), c.flags) else {
                if (c.flags & DELETED) == 0 {
                    out.incomplete = true;
                }
                continue;
            };
            for entry in &table.entries {
                if !entry.text.is_empty() {
                    out.global_named_trees
                        .insert(entry.text.to_ascii_lowercase());
                }
            }
        }
    }
    Ok(out)
}
