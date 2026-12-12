//! The `check_bhav_live_equivalent` entry point, the as-written check, path comparison and witnesses.

use super::*;

// ============================================================================
// Comparison
// ============================================================================

/// Checks whether two `BHAV` trees have the same observable behavior by comparing the
/// summaries of all their paths (see the module docs).
///
/// `ctx_a` / `ctx_b` describe where each tree runs (its file's callee arities and
/// tuning constants). Returns [`EquivResult::Inconclusive`] when a tree exceeds the
/// bounds in `opts`, uses an unmodeled construct (Global 34), or the trees differ only
/// in ways the checker cannot decide.
#[must_use]
pub fn check_bhav_live_equivalent(
    a: &BhavChunk,
    ctx_a: &LiveContext,
    b: &BhavChunk,
    ctx_b: &LiveContext,
    opts: &LiveOptions,
) -> EquivResult {
    let result = check_as_written(a, ctx_a, b, ctx_b, opts);
    // The behavioral relation does not observe frame storage, so locals that hold the
    // same values under different slot numbers may be renamed first (`super::rename`).
    // Only a proof counts: a renaming that does not prove the trees equivalent says
    // nothing about them.
    // A tree with a node that reads or writes locals its operands do not name
    // (`reads_unlisted_locals`) keeps its numbering.
    if !opts.behavioral
        || !matches!(result, EquivResult::Inconclusive { .. })
        || reads_unlisted_locals(a, opts)
        || reads_unlisted_locals(b, opts)
    {
        return result;
    }
    for (renamed_a, renamed_b) in super::rename::candidates(a, ctx_a, b, ctx_b) {
        let renamed = check_as_written(&renamed_a, ctx_a, &renamed_b, ctx_b, opts);
        if matches!(renamed, EquivResult::Equivalent { .. }) {
            return renamed;
        }
    }
    result
}

/// [`check_bhav_live_equivalent`] on the trees as they are, without renaming locals.
fn check_as_written(
    a: &BhavChunk,
    ctx_a: &LiveContext,
    b: &BhavChunk,
    ctx_b: &LiveContext,
    opts: &LiveOptions,
) -> EquivResult {
    if let Some(reason) = super::context_mismatch(a, ctx_a, b, ctx_b) {
        return EquivResult::Inconclusive { reason };
    }
    // A fault names its tree (`fault.rs`, `Location`), and every tree can fault on
    // entry, before any node runs, on inputs both runs share: more than 255 arguments,
    // a negative kind-4 entry, a full stack (`interpreter.rs:931`). So two trees with
    // different IDs never fault alike.
    if a.id != b.id {
        return EquivResult::Inconclusive {
            reason: format!(
                "the trees have different IDs (#{} vs #{}), and a fault names its tree; any \
                 tree can fault on entry",
                a.id, b.id
            ),
        };
    }
    // Only a kind-4 tree is entered at a node other than 0 (`interpreter.rs:1792`), but
    // whether other kinds differ anywhere else is not modeled.
    if a.kind != b.kind {
        return EquivResult::Inconclusive {
            reason: format!(
                "the trees have different kinds ({} vs {}), which the checker does not model",
                a.kind, b.kind
            ),
        };
    }
    // How the VM enters a tree depends on its frame's shape, whatever the relation:
    // - a caller supplies at most so many arguments, and entry faults when the tree
    //   wants more (`factory.rs:494`);
    // - Create New Object Instance (flag 0x02) writes into the new object's bottom frame:
    //   its first argument, else its first local, and fails when the frame has neither
    //   (`create.rs:537`). With an argument it never looks at the locals, so whether
    //   there is a local matters only to a tree that takes no argument.
    // The frame-residue and fault checks observe both in strict mode only when the frame
    // is compared, so check them up front, on the counts the VM uses (the format caps
    // them and the local count is a byte), not the header's.
    let ((args_a, locals_a), (args_b, locals_b)) = (frame_dims(a), frame_dims(b));
    let locals_zero_mismatch = args_a == 0
        && (locals_a == 0) != (locals_b == 0)
        && !(opts.behavioral && opts.allow_locals_from_zero);
    if args_a != args_b || locals_zero_mismatch {
        return EquivResult::Inconclusive {
            reason: format!(
                "the trees' frames differ in shape ({args_a} arguments and {locals_a} locals \
                 vs {args_b} and {locals_b}): a caller or Create New Object Instance may \
                 write or supply a frame word only one of them has"
            ),
        };
    }
    // The VM enters only formats 0x8000 to 0x8002 (`interpreter.rs:1768`).
    if let Some(format) = [a.format, b.format]
        .into_iter()
        .find(|f| !(0x8000..=0x8002).contains(f))
    {
        return EquivResult::Inconclusive {
            reason: format!("BHAV format {format:#06x} faults when entered"),
        };
    }
    // An empty tree faults on entry (`interpreter.rs:1786`).
    if a.instructions.is_empty() || b.instructions.is_empty() {
        return EquivResult::Inconclusive {
            reason: format!(
                "an empty tree faults when entered (A has {} nodes, B has {})",
                a.instructions.len(),
                b.instructions.len()
            ),
        };
    }
    // An object's `Main` sits at node 0 before it first runs, while its Init and other
    // objects run, and Notify Stack Object out of Idle looks at that node: at a Sleep or
    // Idle for Input it writes `param[0]`, or faults without one (`notify.rs`). So a tree
    // that may be `Main` must agree on whether node 0 waits.
    if may_be_main(opts)
        && waits_for_notify(&a.instructions[0]) != waits_for_notify(&b.instructions[0])
    {
        return EquivResult::Inconclusive {
            reason: "only one tree starts at a Sleep or Idle for Input, which Notify Stack \
                     Object out of Idle may find before the tree first runs, if it is an \
                     object's Main"
                .into(),
        };
    }
    // Kind-4 trees can be entered at any node; the VM clamps the entry to the last
    // node (`interpreter.rs:1790`), and a node past 250 fails (`interpreter.rs:766`).
    // Entries from the longer tree's length on all map to the same pair of nodes.
    let (len_a, len_b) = (a.instructions.len(), b.instructions.len());
    let entries = if a.kind == 4 { len_a.max(len_b) } else { 1 };

    // Assumed parameter domains (never for kind 4, whose first parameter is the entry):
    // the entry is split into regions that cover the domain exactly, each explored from
    // a path condition bounding the parameters to it. A replay witness outside the
    // domain is not a run the assumption covers, so it is never replayed.
    let domains = (a.kind != 4)
        .then(|| ctx_a.param_domains.get(&a.id))
        .flatten();
    let regions = super::domains::entry_regions(domains, frame_dims(a).0);
    let in_domain = |w: &Witness| {
        domains.is_none_or(|d| {
            d.iter().all(|(&i, domain)| {
                w.params
                    .get(usize::from(i))
                    .is_none_or(|&v| domain.contains(v))
            })
        })
    };

    let mut interner = Interner::new();
    let mut steps = 0usize;
    let mut paths = 0usize;
    let mut undecided: Option<String> = None;
    let mut replays = 0usize;
    for entry in 0..entries {
        let (entry_a, entry_b) = (entry.min(len_a - 1), entry.min(len_b - 1));
        if entry_a > LAST_NODE || entry_b > LAST_NODE {
            // The frame is pushed at the clamped entry node, which then faults with
            // 0x44c (`interpreter.rs:766`), leaving the frame at that node. Two such
            // faults are the same only at the same node with the same frame.
            if a.id == b.id && entry_a == entry_b && frame_dims(a) == frame_dims(b) {
                continue;
            }
            return EquivResult::Inconclusive {
                reason: format!(
                    "entry {entry} faults past node {LAST_NODE} on {} (entered at node {entry_a} on A, \
                     {entry_b} on B)",
                    if entry_a > LAST_NODE && entry_b > LAST_NODE {
                        "both sides, at different nodes or with different frames"
                    } else {
                        "one side only"
                    }
                ),
            };
        }
        // Entries below the last pair are passed exactly; the last pair stands for every
        // larger entry too. A negative entry fails alike on both sides.
        let entry_param = (a.kind == 4).then(|| {
            (
                i16::try_from(entry).unwrap_or(i16::MAX),
                entry + 1 < entries,
            )
        });
        for region in &regions {
            let explore =
                |bhav: &BhavChunk, ctx: &LiveContext, entry: usize, interner: &mut Interner| {
                    Explorer::new(bhav, ctx, opts, entry, entry_param, region).explore(interner)
                };
            // Where the comparison cannot decide, a wrong operand on the first primitive
            // both trees run is still a counterexample (`decisive_difference`).
            let first_primitive = |interner: &mut Interner| {
                // Only for a tree that runs as itself with a witness that says how it is
                // entered. A frame's tree word with bit 15 set selects the dispatch hook
                // and is looked up without it (`saved_objects.rs:29`), so tree 0x9000
                // runs 0x1000's nodes. A kind-4 tree's entry picks its first node, which
                // the witness's parameters do not pin down.
                if a.id & sims_formats::saved_objects::Frame::TREE_FLAG != 0
                    || entry_param.is_some()
                {
                    return None;
                }
                let mut xa = Explorer::new(a, ctx_a, opts, entry_a, entry_param, region);
                let mut xb = Explorer::new(b, ctx_b, opts, entry_b, entry_param, region);
                xa.stop_at_primitive = true;
                xb.stop_at_primitive = true;
                decisive_difference(
                    &xa,
                    &xb,
                    interner,
                    entry_param,
                    frame_dims(a).0.max(frame_dims(b).0),
                    &in_domain,
                )
            };
            let explored = explore(a, ctx_a, entry_a, &mut interner)
                .map_err(|e| format!("A: {e}"))
                .and_then(|pa| {
                    explore(b, ctx_b, entry_b, &mut interner)
                        .map(|pb| (pa, pb))
                        .map_err(|e| format!("B: {e}"))
                });
            let ((paths_a, steps_a), (paths_b, steps_b)) = match explored {
                Ok(r) => r,
                Err(reason) => {
                    // Too many paths, or a loop the literals do not bound: cut both runs at
                    // their events instead (`bisimulate`).
                    let (xa, xb) = (
                        Explorer::new(a, ctx_a, opts, entry_a, entry_param, region),
                        Explorer::new(b, ctx_b, opts, entry_b, entry_param, region),
                    );
                    let proof = bisimulate(&xa, &xb, Cuts::Primitives, &mut interner)
                        .or_else(|first| {
                            bisimulate(&xa, &xb, Cuts::EveryEvent, &mut interner)
                                .map_err(|every| (first, every))
                        })
                        .or_else(|(first, every)| {
                            let (heads_a, heads_b) = (xa.loop_heads(), xb.loop_heads());
                            bisimulate(&xa, &xb, Cuts::LoopHeads(&heads_a, &heads_b), &mut interner)
                                .map_err(|heads| {
                                    format!(
                                        "cut at primitives: {first}; cut at every event: {every}; \
                                     cut at loop heads: {heads}"
                                    )
                                })
                        });
                    match proof {
                        Ok((segments, states)) => {
                            steps += segments;
                            paths += states;
                            continue;
                        }
                        Err(why) => {
                            if let Some((path, divergence)) = first_primitive(&mut interner) {
                                return EquivResult::Counterexample { path, divergence };
                            }
                            return EquivResult::Inconclusive {
                                reason: format!("{reason}; cut-point bisimulation failed: {why}"),
                            };
                        }
                    }
                }
            };
            steps += steps_a + steps_b;
            paths += paths_a.len() + paths_b.len();
            // A difference counts only if both trees, run in `sims-vm` from the same world
            // built from a witness, end differently.
            let mut confirm = |w: &Witness| -> Option<String> {
                if replays >= MAX_REPLAYS
                    || !in_domain(w)
                    || !replay::replayable(a, entry_a)
                    || !replay::replayable(b, entry_b)
                {
                    return None;
                }
                replays += 1;
                replay::replay(a, ctx_a, b, ctx_b, opts, w)
            };
            match compare_paths(
                &paths_a,
                &paths_b,
                &interner,
                opts,
                entry_param,
                frame_dims(a).0.max(frame_dims(b).0),
                &mut confirm,
            ) {
                PairVerdict::Same => {}
                PairVerdict::Differ(path, divergence) => {
                    return EquivResult::Counterexample { path, divergence };
                }
                PairVerdict::Undecided(reason) => {
                    if let Some((path, divergence)) = first_primitive(&mut interner) {
                        return EquivResult::Counterexample { path, divergence };
                    }
                    undecided.get_or_insert(reason);
                }
            }
        }
    }
    match undecided {
        Some(reason) => EquivResult::Inconclusive { reason },
        None => EquivResult::Equivalent {
            states_checked: steps,
            paths_verified: paths,
        },
    }
}

enum PairVerdict {
    Same,
    Differ(Vec<TraceStep>, String),
    Undecided(String),
}

/// Compares every pair of paths with different summaries. A pair that may differ is
/// undecided unless `confirm` (a concrete VM replay) shows it does for a witness built
/// from the pair's path condition.
fn compare_paths(
    paths_a: &[PathSummary],
    paths_b: &[PathSummary],
    interner: &Interner,
    opts: &LiveOptions,
    entry_param: Option<(i16, bool)>,
    args: usize,
    confirm: &mut dyn FnMut(&Witness) -> Option<String>,
) -> PairVerdict {
    fn group(paths: &[PathSummary]) -> BTreeMap<&Outputs, Vec<usize>> {
        let mut groups: BTreeMap<&Outputs, Vec<usize>> = BTreeMap::new();
        for (i, p) in paths.iter().enumerate() {
            groups.entry(&p.out).or_default().push(i);
        }
        groups
    }
    let groups_a = group(paths_a);
    let groups_b = group(paths_b);
    // Pairs that take one branch both ways are infeasible (the first test
    // `feasibility` makes), and need neither a check nor budget.
    let index = ConflictIndex::new(paths_b.iter().map(|p| p.cond.as_slice()));
    let conflicts: Vec<Vec<u64>> = paths_a.iter().map(|p| index.conflicts(&p.cond)).collect();
    let mut checks = 0usize;
    let mut undecided: Option<String> = None;
    for (out_a, idx_a) in &groups_a {
        for (out_b, idx_b) in &groups_b {
            if out_a == out_b {
                continue;
            }
            for &i in idx_a {
                for &j in idx_b {
                    if ConflictIndex::has(&conflicts[i], j) {
                        continue;
                    }
                    checks += 1;
                    if checks > opts.max_pair_checks {
                        return PairVerdict::Undecided(format!(
                            "more than {} pairs of paths with different outputs to check",
                            opts.max_pair_checks
                        ));
                    }
                    let (pa, pb) = (&paths_a[i], &paths_b[j]);
                    let exact = match feasibility(&[&pa.cond, &pb.cond], interner) {
                        Feasibility::Unsat => continue,
                        Feasibility::Sat { exact } => exact,
                    };
                    let mut cond = pa.cond.clone();
                    cond.extend_from_slice(&pb.cond);
                    match first_difference(&pa.out, &pb.out, &cond, interner) {
                        Difference::Definite(what) if exact => {
                            let shown = witnesses(&cond, interner, entry_param, args)
                                .iter()
                                .find_map(&mut *confirm);
                            if let Some(vm) = shown {
                                return PairVerdict::Differ(
                                    trace_steps(pa, pb),
                                    format!(
                                        "{what} (A path {}, B path {}{}); {vm}",
                                        format_nodes(pa),
                                        format_nodes(pb),
                                        format_cond(&cond, interner)
                                    ),
                                );
                            }
                            undecided.get_or_insert_with(|| {
                                format!(
                                    "paths may differ, but no sims-vm replay confirmed it: {what} (A path {}, B path {}{})",
                                    format_nodes(pa),
                                    format_nodes(pb),
                                    format_cond(&cond, interner)
                                )
                            });
                        }
                        Difference::Definite(what) | Difference::Possible(what) => {
                            undecided.get_or_insert_with(|| {
                                format!(
                                    "paths may differ but the checker cannot decide it: {what} (A path {}, B path {}{})",
                                    format_nodes(pa),
                                    format_nodes(pb),
                                    format_cond(&cond, interner)
                                )
                            });
                        }
                    }
                }
            }
        }
    }
    match undecided {
        Some(reason) => PairVerdict::Undecided(reason),
        None => PairVerdict::Same,
    }
}

/// Concrete inputs for a pair of paths: each input the path condition bounds gets a
/// value inside its bounds, and each other input a default. Two variants: unbounded
/// inputs all zero, and unbounded inputs pairwise distinct (so outputs that copy
/// different inputs differ). The replay decides whether a witness shows anything, so
/// these need not satisfy every constraint.
pub(super) fn witnesses(
    cond: &[(Atom, bool)],
    interner: &Interner,
    entry_param: Option<(i16, bool)>,
    args: usize,
) -> Vec<Witness> {
    let mut out: Vec<Witness> = Vec::new();
    // Inputs near 0, then pairwise distinct, then at the bottom and at the top of what
    // the condition allows, then alternating bottom and top from one input to the next:
    // a difference that shows only at one end of a range (a parameter domain's bound,
    // say), or only when two inputs sit at different ends, still gets a witness.
    for seed in 0..6 {
        let mut nth_input = 0usize;
        // A kind-4 entry is passed as the first argument even to a tree that takes none.
        let mut w = Witness {
            params: vec![0; args.max(usize::from(entry_param.is_some()))],
            ..Witness::default()
        };
        let mut feasible = true;
        for (id, key) in interner.sym_keys.iter().enumerate() {
            let id = id as u32;
            if !interner.is_input(id) {
                continue;
            }
            let range = range_of(cond, id);
            let clamp = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            let low_end = match seed {
                4 => nth_input.is_multiple_of(2),
                _ => !nth_input.is_multiple_of(2),
            };
            nth_input += 1;
            let base = match seed {
                0 => 0,
                1 => i16::try_from(3 * (id + 1)).unwrap_or(i16::MAX),
                2 => clamp(range.lo),
                3 => clamp(range.hi),
                _ if low_end => clamp(range.lo),
                _ => clamp(range.hi),
            };
            let Some(v) = range.pick_near(base) else {
                feasible = false;
                break;
            };
            match key {
                SymKey::InitParam(i) => {
                    if let Some(slot) = w.params.get_mut(usize::from(*i)) {
                        *slot = v;
                    }
                }
                SymKey::InitLocal(word) => {
                    w.frame_words.insert(*word, v);
                }
                SymKey::Cell(_, Cell::Temp(i)) => {
                    w.temps.insert(*i, v);
                }
                SymKey::Cell(_, Cell::Attr(i)) => {
                    w.attrs.insert(*i, v);
                }
                _ => {}
            }
        }
        // An exact kind-4 entry is a literal first parameter, not an input.
        if let (Some((raw, true)), Some(first)) = (entry_param, w.params.first_mut()) {
            *first = raw;
        }
        if feasible && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// The value `v` takes under witness `w`, when `v` is a literal or an input.
pub(super) fn concrete(v: Val, w: &Witness, interner: &Interner) -> Option<i16> {
    match v {
        Val::Const(c) => Some(c),
        Val::Sym(id) => match interner.key(id) {
            SymKey::InitParam(i) => w.params.get(usize::from(*i)).copied(),
            SymKey::InitLocal(word) => Some(w.frame_words.get(word).copied().unwrap_or(0)),
            SymKey::Cell(0, Cell::Temp(i)) => Some(w.temps.get(i).copied().unwrap_or(0)),
            SymKey::Cell(0, Cell::Attr(i)) => Some(w.attrs.get(i).copied().unwrap_or(0)),
            _ => None,
        },
    }
}

/// Whether witness `w` satisfies every literal of `cond` that is not a primitive's or
/// read's outcome. `None` when a literal is not over literals and inputs only.
pub(super) fn satisfies(cond: &[(Atom, bool)], w: &Witness, interner: &Interner) -> Option<bool> {
    for &(atom, value) in cond {
        let holds = match atom {
            Atom::Outcome(_) => continue,
            Atom::Lt(l, r) => concrete(l, w, interner)? < concrete(r, w, interner)?,
            Atom::Eq(l, r) => concrete(l, w, interner)? == concrete(r, w, interner)?,
            Atom::Flag(l, r) => {
                let r = concrete(r, w, interner)?;
                if !(0..=16).contains(&r) {
                    return None;
                }
                i32::from(concrete(l, w, interner)?) & flag_bit(i32::from(r)) != 0
            }
        };
        if holds != value {
            return Some(false);
        }
    }
    Some(true)
}
