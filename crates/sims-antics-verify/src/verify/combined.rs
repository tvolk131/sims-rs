//! `BHAV` extraction, call contexts and the combined lockstep and live check.

use super::*;

/// Convenience helper for CLI `sims-antics equiv`: parses a raw IFF file in memory,
/// extracts a single [`BhavChunk`] by tree ID, and also collects all BHAV arities present
/// in that IFF for sound inline-call checking.
pub fn extract_bhav_from_iff(iff_bytes: &[u8], tree_id: u16) -> Result<BhavChunk> {
    let iff = Iff::parse(iff_bytes.to_vec())?;
    let chunk = iff
        .get(b"BHAV", tree_id)
        .ok_or_else(|| Error::new(format!("IFF does not contain BHAV #{tree_id}")))?;
    sims_antics::lift::lift_bhav(chunk.id, &chunk.label, iff.data(chunk))
}

/// Which checker proved (or refuted) equivalence in [`check_bhav_equivalent_combined`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquivMethod {
    /// The node-for-node lockstep bisimulation ([`check_bhav_equivalent_with_arities`]).
    Lockstep,
    /// The symbolic live-output checker ([`check_bhav_live_equivalent`]).
    LiveOutput,
}

impl std::fmt::Display for EquivMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Lockstep => "lockstep",
            Self::LiveOutput => "live-output",
        })
    }
}

/// Merges two files' callee arity maps, keeping only the trees both agree on (or that
/// only one of them knows).
fn merge_arities(
    a: Option<&BTreeMap<u16, usize>>,
    b: Option<&BTreeMap<u16, usize>>,
) -> Option<BTreeMap<u16, usize>> {
    match (a, b) {
        (None, None) => None,
        (Some(m), None) | (None, Some(m)) => Some(m.clone()),
        (Some(a), Some(b)) => {
            let mut merged = a.clone();
            for (&id, &arity) in b {
                if merged.get(&id).is_some_and(|&other| other != arity) {
                    merged.remove(&id);
                } else {
                    merged.insert(id, arity);
                }
            }
            Some(merged)
        }
    }
}

/// Why two trees cannot be compared as if they ran against the same game data: their
/// files give them different tuning constants (`BCON`), which neither checker can see
/// through when a primitive or an unfolded operand reads them. `None` when the files
/// agree on everything the trees may read.
#[must_use]
pub fn context_mismatch(
    a: &BhavChunk,
    ctx_a: &LiveContext,
    b: &BhavChunk,
    ctx_b: &LiveContext,
) -> Option<String> {
    let may_read_constants = |bhav: &BhavChunk| {
        bhav.instructions
            .iter()
            .any(|ins| ins.opcode != 2 || ins.operands[6] == 26 || ins.operands[7] == 26)
    };
    if ctx_a.param_domains.get(&a.id) != ctx_b.param_domains.get(&b.id) {
        return Some("the sides assume different parameter domains for the tree".to_owned());
    }
    (ctx_a.local_bcons != ctx_b.local_bcons && (may_read_constants(a) || may_read_constants(b)))
        .then(|| "the files' constant tables (BCON) differ and the trees may read them".to_owned())
}

/// Whether some path through `bhav` may read a local before writing it.
///
/// A forward must-be-written analysis: only `:=` (op 5) and op 20, which mark the
/// local written before reading it (`expression.rs:75`), count as writes; other
/// operators read the left side first. Primitive writes are not counted, so the
/// answer errs towards "may". Every node of a kind-4 tree is an entry point.
fn may_read_unwritten_local(bhav: &BhavChunk) -> bool {
    let locals = live::frame_dims(bhav).1;
    if locals == 0 {
        return false;
    }
    let local = |idx: i16| usize::try_from(idx).ok().filter(|&i| i < locals);
    let len = bhav.instructions.len().min(251);
    let all = vec![true; locals];
    // `written[n]`: locals written on every path reaching node `n` (None: unreached).
    let mut written: Vec<Option<Vec<bool>>> = vec![None; len];
    let mut work: Vec<usize> = Vec::new();
    for (n, w) in written.iter_mut().enumerate() {
        if n == 0 || bhav.kind == 4 {
            *w = Some(vec![false; locals]);
            work.push(n);
        }
    }
    while let Some(n) = work.pop() {
        let ins = &bhav.instructions[n];
        let mut out = written[n].clone().unwrap_or_else(|| all.clone());
        if ins.opcode == 2 {
            let ops = &ins.operands;
            let (lhs, rhs) = (word_i16(ops, 0), word_i16(ops, 2));
            let op = ops[5];
            if ops[7] == 25
                && let Some(i) = local(rhs)
                && !out[i]
            {
                return true;
            }
            if ops[6] == 25
                && let Some(i) = local(lhs)
            {
                if matches!(op, 5 | 20) {
                    out[i] = true;
                } else if !out[i] {
                    return true;
                }
            }
        } else {
            for u in primitive_frame_uses(ins.opcode, &ins.operands) {
                match u {
                    FrameUse::Read(25, idx, _) => {
                        if local(idx).is_some_and(|i| !out[i]) {
                            return true;
                        }
                    }
                    FrameUse::AllLocals(_) | FrameUse::WholeFrame if out.iter().any(|w| !w) => {
                        return true;
                    }
                    _ => {}
                }
            }
        }
        for target in [ins.on_true, ins.on_false] {
            let t = usize::from(target);
            if t >= len {
                continue;
            }
            let merged = match &written[t] {
                None => out.clone(),
                Some(prev) => prev.iter().zip(&out).map(|(&p, &o)| p && o).collect(),
            };
            if written[t].as_ref() != Some(&merged) {
                written[t] = Some(merged);
                work.push(t);
            }
        }
    }
    false
}

/// Whether a lockstep proof (with silent steps off) also covers everything the
/// live-output checker observes under `live`, faults included.
fn lockstep_suffices(
    a: &BhavChunk,
    ctx_a: &LiveContext,
    b: &BhavChunk,
    ctx_b: &LiveContext,
    live: &LiveOptions,
    trace: &LockstepTrace,
) -> bool {
    // Any node may fault (a trap, the error target, a bad branch), and a fault leaves
    // the faulting frame on the stack at its node with the thread's last result
    // (`interpreter.rs:809`). So the proof stands only if every matched pair is the
    // same node on both sides, the frames have the same layout, and the last results
    // never differ while a node runs. With silent steps off, lockstep matches every
    // frame write (expression destinations and primitive operands), so equal layouts
    // also end with equal contents, which covers frame residue.
    if trace.pairs.iter().any(|&(pa, pb)| pa != pb) {
        return false;
    }
    // Lockstep matches what nodes do, not how: two nodes that compute the same thing
    // with different operands can still fault differently, or leave different partial
    // state when they fault (`expression.rs:69`). So every node it ran must be the same
    // bytes on both sides, and a call the same inline arguments after it too. Then the
    // two runs are the same run.
    // A call to a tree that reads none of its operand bytes is the same run with any of
    // them ([`call_operands`]), and has no inline arguments after it.
    let argless = shared_argless(ctx_a, ctx_b);
    let argless = argless.as_ref();
    let bytes = |ins: &Instruction| (ins.opcode, ins.on_true, ins.on_false, ins.operands);
    let used = |ins: &Instruction| {
        let ops = call_operands(ins, argless);
        (ins.opcode, ins.on_true, ins.on_false, ops)
    };
    for p in trace.pairs.iter().map(|&(p, _)| usize::from(p)) {
        let (Some(ia), Some(ib)) = (a.instructions.get(p), b.instructions.get(p)) else {
            return false;
        };
        if used(ia) != used(ib) {
            return false;
        }
        if ia.opcode >= 256
            && !is_argless_call(ia, argless)
            && !a.instructions[p..]
                .iter()
                .map(bytes)
                .eq(b.instructions[p..].iter().map(bytes))
        {
            return false;
        }
    }
    if live.observes_last_result() && trace.last_differs_mid_run {
        return false;
    }
    if live::frame_dims(a) != live::frame_dims(b) {
        return false;
    }
    // A fault names the tree, a jump to a missing node carries the tree's length
    // (`interpreter.rs:1484`), and the VM enters a tree by its format and kind.
    if (a.id, a.format, a.kind, a.instructions.len())
        != (b.id, b.format, b.kind, b.instructions.len())
    {
        return false;
    }
    // Lockstep runs nodes past 250 and branches to 251 and 252, which the VM rejects
    // (`interpreter.rs:766`, `interpreter.rs:1695`).
    let past_last_node = |bhav: &BhavChunk| {
        bhav.instructions.len() > 251
            || bhav
                .instructions
                .iter()
                .any(|ins| matches!(ins.on_true, 251 | 252) || matches!(ins.on_false, 251 | 252))
    };
    if past_last_node(a) || past_last_node(b) {
        return false;
    }
    // Reading a local the tree has not written yet can fail in the VM
    // (`interpreter.rs:1277`), but lockstep folds such reads (`local[0] == local[0]`
    // becomes `true`). Leave trees that may do so to the live-output checker, which
    // records those reads.
    if may_read_unwritten_local(a) || may_read_unwritten_local(b) {
        return false;
    }
    // A call whose target has different argument counts in the two files runs
    // different trees; lockstep only sees the call.
    let arity =
        |ctx: &LiveContext, id: u16| ctx.callee_arities.as_ref().map(|m| m.get(&id).copied());
    !a.instructions
        .iter()
        .chain(&b.instructions)
        .filter(|ins| ins.opcode >= 256)
        .any(|ins| arity(ctx_a, ins.opcode) != arity(ctx_b, ins.opcode))
}

/// The callees both sides say read no call operand bytes
/// ([`LiveContext::call_reads_no_operands`]).
fn shared_argless(ctx_a: &LiveContext, ctx_b: &LiveContext) -> Option<BTreeSet<u16>> {
    let (a, b) = (
        ctx_a.argless_callees.as_ref()?,
        ctx_b.argless_callees.as_ref()?,
    );
    Some(
        a.intersection(b)
            .copied()
            .filter(|&id| ctx_a.call_reads_no_operands(id) && ctx_b.call_reads_no_operands(id))
            .collect(),
    )
}

/// Checks two trees with the lockstep checker first and, when it cannot prove them
/// equivalent, with the live-output checker, which also accepts trees that differ by
/// pure reads and dummy nodes (and dead frame writes, with frame residue ignored).
///
/// Lockstep runs with silent steps off (so every `Expression` is matched, which keeps
/// the scratch pointer and uninitialized-local reads in step) and, when `live` observes
/// it, with the last branch result compared. Its proof is taken only when it covers
/// what `live` observes (`lockstep_suffices`): among other things it must have paired
/// every node with the node of the same number, since a fault leaves the node number
/// behind. A lockstep counterexample is a divergence in the stricter node-for-node
/// trace and is never reported; only a live-output counterexample, which a `sims-vm`
/// replay has confirmed, is. Otherwise the result is `Inconclusive`.
///
/// The live check's verdict is kept in a bounded process-wide memo keyed by all of its
/// inputs (`memo.rs`), so asking the same question again does not check again.
#[must_use]
pub fn check_bhav_equivalent_combined(
    a: &BhavChunk,
    ctx_a: &LiveContext,
    b: &BhavChunk,
    ctx_b: &LiveContext,
    lockstep: &EquivOptions,
    live: &LiveOptions,
) -> (EquivMethod, EquivResult) {
    if let Some(reason) = context_mismatch(a, ctx_a, b, ctx_b) {
        return (
            EquivMethod::LiveOutput,
            EquivResult::Inconclusive { reason },
        );
    }
    let arities = merge_arities(ctx_a.callee_arities.as_ref(), ctx_b.callee_arities.as_ref());
    let strict = EquivOptions {
        max_silent_steps: 0,
        observe_last_result: live.observes_last_result(),
        ..*lockstep
    };
    let mut trace = LockstepTrace::default();
    let argless = shared_argless(ctx_a, ctx_b);
    let first = lockstep_traced(
        a,
        b,
        &strict,
        arities.as_ref(),
        argless.as_ref(),
        &mut trace,
    );
    if matches!(first, EquivResult::Equivalent { .. })
        && lockstep_suffices(a, ctx_a, b, ctx_b, live, &trace)
    {
        return (EquivMethod::Lockstep, first);
    }
    match super::memo::check_live_memoized(a, ctx_a, b, ctx_b, live) {
        EquivResult::Inconclusive { reason } => {
            let lockstep_note = match first {
                EquivResult::Counterexample { divergence, .. } => {
                    format!("lockstep counterexample: {divergence}")
                }
                EquivResult::Inconclusive { reason } => format!("lockstep: {reason}"),
                EquivResult::Equivalent { .. } => "lockstep: equivalent node for node, but that \
                     does not cover renumbered nodes (where a fault would differ), frame layout, \
                     invalid nodes or differing callee arities here"
                    .to_owned(),
            };
            (
                EquivMethod::LiveOutput,
                EquivResult::Inconclusive {
                    reason: format!("{reason} ({lockstep_note})"),
                },
            )
        }
        other => (EquivMethod::LiveOutput, other),
    }
}

/// Extracts `(tree_id -> arg_count)` for every valid BHAV chunk inside a raw IFF.
pub fn extract_bhav_arities_from_iff(iff_bytes: &[u8]) -> Result<BTreeMap<u16, usize>> {
    let iff = Iff::parse(iff_bytes.to_vec())?;
    let mut arities = BTreeMap::new();
    for chunk in iff.all(b"BHAV") {
        if chunk.flags & DELETED != 0 {
            continue;
        }
        if let Ok(bhav) = Behavior::parse(iff.data(chunk)) {
            arities.insert(chunk.id, bhav_param_limit(&bhav));
        }
    }
    Ok(arities)
}
