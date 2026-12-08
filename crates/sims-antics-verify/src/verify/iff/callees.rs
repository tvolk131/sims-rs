//! Dead arguments and last-result overwriters, tree reach, and checking a tree together with its callees.

use super::*;

/// The private trees of `trees` that never return `false` ([`LiveContext::never_false_callees`]):
/// not indexed (kind 4: a call may enter one at any node), entered at node 0
/// (`interpreter.rs` `entry_node`), and with no edge to the false exit (0xFF) on any node
/// they can run. A node that never takes its false branch (an always-true primitive, Random,
/// or a call to a tree already in the set) has only its true edge followed. The set grows
/// from empty until no tree joins: a tree joins only on what the trees before it showed, so
/// by induction on call depth a call to one returns `true` or faults (a return pops the
/// frame and branches the caller on its value, `interpreter/step.rs` `branch`).
pub fn never_false_trees(trees: &BTreeMap<u16, BhavChunk>) -> BTreeSet<u16> {
    const LAST_NODE: usize = 250;
    let mut set = BTreeSet::new();
    loop {
        let mut grew = false;
        for (&id, tree) in trees {
            if set.contains(&id)
                || !runs_from_own_file(id)
                || tree.kind == 4
                || tree.instructions.is_empty()
            {
                continue;
            }
            let n = tree.instructions.len().min(LAST_NODE + 1);
            let mut seen = vec![false; n];
            let mut stack = vec![0usize];
            let mut returns_false = false;
            while let Some(node) = stack.pop() {
                if node >= n || seen[node] {
                    continue;
                }
                seen[node] = true;
                let ins = &tree.instructions[node];
                let never_false = never_branches_false(ins)
                    || (runs_from_own_file(ins.opcode) && set.contains(&ins.opcode));
                let mut edges = vec![ins.on_true];
                if !never_false {
                    edges.push(ins.on_false);
                }
                for e in edges {
                    if e == sims_antics::lower::TARGET_FALSE {
                        returns_false = true;
                    }
                    stack.push(usize::from(e));
                }
            }
            if !returns_false {
                set.insert(id);
                grew = true;
            }
        }
        if !grew {
            return set;
        }
    }
}

/// The private trees of `trees` a call runs from their first node, and whose first node
/// sets the last branch result before anything reads it
/// ([`LiveContext::last_result_overwriters`]).
pub(super) fn last_result_overwriters(trees: &BTreeMap<u16, BhavChunk>) -> BTreeSet<u16> {
    trees
        .iter()
        .filter(|&(&id, tree)| {
            runs_from_own_file(id)
                && tree.kind != 4
                && tree
                    .instructions
                    .first()
                    .is_some_and(|ins| overwrites_last_result_first(ins.opcode, &ins.operands))
        })
        .map(|(&id, _)| id)
        .collect()
}

/// The private trees of a file whose callers' arguments they partly overwrite unseen
/// ([`LiveContext::dead_args`]): only trees whose argument count is the one the VM's
/// loader keeps for the ID (`arities`).
pub(super) fn dead_args(
    trees: &BTreeMap<u16, BhavChunk>,
    arities: &BTreeMap<u16, usize>,
    behavioral: bool,
) -> BTreeMap<u16, BTreeSet<usize>> {
    trees
        .iter()
        .filter(|&(&id, tree)| {
            runs_from_own_file(id)
                && tree.kind != 4
                && arities.get(&id) == Some(&usize::from(tree.args))
        })
        .map(|(&id, tree)| (id, params_written_first(tree, behavioral)))
        .filter(|(_, dead)| !dead.is_empty())
        .collect()
}

/// The arguments both files' callees overwrite unseen: each side's set is sound for that
/// side, and so is any part of it, while the call events the two sides record must agree
/// on which arguments they leave out (`super::live::FrameVal`'s `CallArgs`).
pub(super) fn common_dead_args(
    a: BTreeMap<u16, BTreeSet<usize>>,
    b: &BTreeMap<u16, BTreeSet<usize>>,
) -> BTreeMap<u16, BTreeSet<usize>> {
    a.into_iter()
        .filter_map(|(id, dead)| {
            let both: BTreeSet<usize> = dead.intersection(b.get(&id)?).copied().collect();
            (!both.is_empty()).then_some((id, both))
        })
        .collect()
}

pub(super) fn lift_all(iff: &Iff) -> BTreeMap<u16, BhavChunk> {
    iff.chunks
        .iter()
        .filter(|c| &c.tag == b"BHAV")
        .filter_map(|c| lift(iff, c).ok().map(|b| (c.id, b)))
        .collect()
}

/// The observation policy a tree in another tree's reach is proven under: the
/// caller's, except that the last result and the frame residue are always observed.
///
/// `--ignore-last-result` and `--ignore-frame-residue` describe how the checked tree is
/// run: by `run_tree`, whose frame records no object use, so its return releases none
/// and cannot fault once its frame is written (`interpreter.rs:1230`,
/// `object_uses.rs:128`). A tree in its reach may instead be run by a primitive as an
/// object use (Run Tree By Name in mode 2, `count_use`). Its return then releases the
/// use, may end the running action with the returning node's result
/// (`Machine::end_action`), and can fault after its frame is written to the frame
/// storage, so both are observable there. (Behavioral mode observes neither, whatever
/// these say: [`LiveOptions::observes_last_result`], [`LiveOptions::observes_residue`].)
pub(super) fn dependency_options(live: &LiveOptions) -> LiveOptions {
    LiveOptions {
        observe_last_result: true,
        observe_frame_residue: true,
        ..*live
    }
}

/// `verdict` for tree `id`, unless a tree it may run was not shown to behave the same.
///
/// Both checkers treat a call (and a primitive that runs a tree) as an event: equal
/// events from equal states do the same thing only if the trees they run do. So a tree
/// is the same only if every tree in its reach ([`tree_reach`]) is the same bytes or was
/// itself proven equivalent. Cycles are fine: by induction on the length of a run
/// within the instruction budget, every tree of a reach whose trees were each proven
/// equivalent under that assumption behaves the same.
pub(super) fn needs_callees(
    id: u16,
    verdict: ResourceVerdict,
    ids: &BTreeSet<u16>,
    trees_a: &BTreeMap<u16, BhavChunk>,
    trees_b: &BTreeMap<u16, BhavChunk>,
    verdicts: &BTreeMap<u16, (ResourceVerdict, Vec<String>)>,
) -> ResourceVerdict {
    if !matches!(
        verdict,
        ResourceVerdict::Identical | ResourceVerdict::Equivalent { .. }
    ) {
        return verdict;
    }
    let reach = tree_reach(id, ids, trees_a, trees_b);
    // With a primitive in reach, the tree itself may be run as an object use too.
    let unproven: Vec<u16> = reach
        .trees
        .iter()
        .copied()
        .filter(|&t| t != id || reach.opaque)
        .filter(|dep| {
            !matches!(
                verdicts.get(dep).map(|(v, _)| v),
                Some(ResourceVerdict::Identical | ResourceVerdict::Equivalent { .. })
            )
        })
        .collect();
    let others: Vec<u16> = unproven.iter().copied().filter(|&t| t != id).collect();
    if let Some((&dep, rest)) = others.split_first() {
        // Every tree it waits on, so one run shows what to prove (or `--assume-equiv`).
        let rest = if rest.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = rest.iter().map(|t| format!("#{t}")).collect();
            format!(" (and {})", list.join(", "))
        };
        let itself = if unproven.contains(&id) {
            ", and may itself be run as an object use"
        } else {
            ""
        };
        return ResourceVerdict::Inconclusive {
            why: format!(
                "tree #{id} may run tree #{dep}{rest}{}{itself}, which {} not shown to behave \
                 the same",
                if reach.opaque {
                    " (a primitive or a call outside the file may run any tree of the object)"
                } else {
                    ""
                },
                if rest.is_empty() { "was" } else { "were" },
            ),
        };
    }
    if unproven.contains(&id) {
        return ResourceVerdict::Inconclusive {
            why: format!(
                "a primitive in the reach of tree #{id} may run it as an object use, whose \
                 return records its last result and frame, and it was not shown to behave the \
                 same with those observed"
            ),
        };
    }
    verdict
}

/// The trees a run of a tree may enter, over both sides' trees.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reach {
    /// The tree itself and every tree it may run.
    pub trees: BTreeSet<u16>,
    /// Whether one of them has a primitive or calls a tree neither side defines: those
    /// may run any tree of the object (Run Tree By Name, functional trees, found
    /// actions, Idle For Input, routing callbacks, Create, ...), and read any resource
    /// of its file.
    pub opaque: bool,
    /// Whether one of them reads a tuning constant (scope 26), a `BCON` of a file.
    pub reads_constants: bool,
}

impl Reach {
    /// Whether a run may read resources of the trees' files other than the trees.
    #[must_use]
    pub fn reads_file(&self) -> bool {
        self.opaque || self.reads_constants
    }
}

/// `root` and every tree a run of it may enter. `ids` is every tree either side
/// defines; `a` and `b` are the ones that lift. Every instruction counts, reachable or
/// not (inline call arguments included): a call enters its callee, and a primitive, a
/// call to a tree outside `ids` or a store to the selected Sim (`writes_selected_sim`)
/// may enter every tree in `ids`.
#[must_use]
pub fn tree_reach(
    root: u16,
    ids: &BTreeSet<u16>,
    a: &BTreeMap<u16, BhavChunk>,
    b: &BTreeMap<u16, BhavChunk>,
) -> Reach {
    let mut reach = Reach::default();
    let mut work = vec![root];
    while let Some(id) = work.pop() {
        if !reach.trees.insert(id) {
            continue;
        }
        for bhav in [a.get(&id), b.get(&id)].into_iter().flatten() {
            for ins in &bhav.instructions {
                match ins.opcode {
                    2 if !writes_selected_sim(&ins.operands) => {
                        reach.reads_constants |= ins.operands[6] == 26 || ins.operands[7] == 26;
                    }
                    callee if callee >= 256 && ids.contains(&callee) => work.push(callee),
                    _ => {
                        if !reach.opaque {
                            reach.opaque = true;
                            work.extend(ids.iter().copied());
                        }
                    }
                }
            }
        }
    }
    reach
}

/// Whether an `Expression` with these operands stores to global 3, the selected Sim.
/// In co-op that store selects the Sim, which can run object callbacks (the selection
/// indicator's placement, `memory.rs:846`), so it runs trees like a primitive does.
/// Comparisons and the flag test only read (`expression.rs`).
fn writes_selected_sim(ops: &[u8; 8]) -> bool {
    let (op, lhs_scope, lhs) = (ops[5], ops[6], i16::from_le_bytes([ops[0], ops[1]]));
    lhs_scope == 6 && lhs == 3 && !matches!(op, 0 | 1 | 2 | 8 | 14 | 15 | 16)
}

/// Whether two trees are the same bytes where the VM reads them: header words and
/// every instruction.
#[must_use]
pub fn same_tree_bytes(a: &BhavChunk, b: &BhavChunk) -> bool {
    let words = |x: &BhavChunk| {
        (
            x.format,
            x.kind,
            x.args,
            x.locals,
            x.instructions
                .iter()
                .map(|i| (i.opcode, i.on_true, i.on_false, i.operands))
                .collect::<Vec<_>>(),
        )
    };
    words(a) == words(b)
}

/// Checks tree `root` of two sides that are not whole files compared chunk for chunk
/// (`sims-antics equiv`: a compiled source against an IFF). The tree must be
/// equivalent, and so must every tree it may run ([`tree_reach`]): each the same bytes
/// on both sides, or proven equivalent by [`check_bhav_equivalent_combined`]. A tree in
/// reach that only one side defines makes the result `Inconclusive`. When a run may
/// read other resources of its file (a primitive, a call into the game, a tuning
/// constant), both sides must be IFF files that differ in `BHAV` bodies alone.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn check_tree_with_callees(
    root: u16,
    a: &BTreeMap<u16, BhavChunk>,
    file_a: Option<&[u8]>,
    b: &BTreeMap<u16, BhavChunk>,
    file_b: Option<&[u8]>,
    arities: (&BTreeMap<u16, usize>, &BTreeMap<u16, usize>),
    lockstep: &EquivOptions,
    live: &LiveOptions,
) -> (EquivMethod, EquivResult) {
    let inconclusive = |reason: String| {
        (
            EquivMethod::LiveOutput,
            EquivResult::Inconclusive { reason },
        )
    };
    let parsed = |file: Option<&[u8]>| file.and_then(|f| Iff::parse(f.to_vec()).ok());
    let (iff_a, iff_b) = (parsed(file_a), parsed(file_b));
    // The trees and arities a side's file is given with drive its summaries, dead
    // arguments and last-result overwriters, so they must be what the VM loads from it.
    for (side, file, iff, trees, arity) in [
        ("A", file_a, &iff_a, a, arities.0),
        ("B", file_b, &iff_b, b, arities.1),
    ] {
        let problem = match (file, iff) {
            (None, _) => None,
            (Some(_), None) => Some("its file does not parse".to_owned()),
            (Some(_), Some(iff)) => given_differs_from_file(trees, arity, iff),
        };
        if let Some(problem) = problem {
            return inconclusive(format!("side {side}: {problem}"));
        }
    }
    // Constant tables only when both sides have a file; a run that may read them then
    // needs the two files to match outside BHAV bodies (below).
    let both = iff_a.is_some() && iff_b.is_some();
    if let Some(why) = not_run_from_file(root) {
        return inconclusive(why);
    }
    // Only private arities come from the sides' trees (see [`arities`]).
    let private = |m: &BTreeMap<u16, usize>| -> BTreeMap<u16, usize> {
        m.iter()
            .filter(|&(&id, _)| runs_from_own_file(id))
            .map(|(&id, &n)| (id, n))
            .collect()
    };
    let (arities_a, arities_b) = (private(arities.0), private(arities.1));
    let common_dead = common_dead_args(
        dead_args(a, &arities_a, live.behavioral),
        &dead_args(b, &arities_b, live.behavioral),
    );
    let empty_effects = BTreeMap::new();
    let common_temp_effects = live.behavioral.then(|| {
        common_callee_temp_effects(
            &compute_callee_temp_effects(a, &arities_a, &empty_effects),
            &compute_callee_temp_effects(b, &arities_b, &empty_effects),
        )
    });
    // A private callee reads no operand bytes when this side's argument count for it
    // is 0 and this side's tree is not indexed. Library trees are not known here.
    let ctx = |arities: &BTreeMap<u16, usize>,
               trees: &BTreeMap<u16, BhavChunk>,
               iff: &Option<Iff>| LiveContext {
        callee_arities: Some(arities.clone()),
        local_bcons: iff.as_ref().filter(|_| both).map(bcons),
        text_locals: iff.as_ref().map(TextLocals::from_iff),
        last_result_overwriters: Some(last_result_overwriters(trees)),
        dead_args: Some(common_dead.clone()),
        callee_temp_effects: common_temp_effects.clone(),
        never_false_callees: live.behavioral.then(|| never_false_trees(trees)),
        argless_callees: Some(
            arities
                .iter()
                .filter(|&(id, &n)| {
                    n == 0 && runs_from_own_file(*id) && trees.get(id).is_some_and(|t| t.kind != 4)
                })
                .map(|(&id, _)| id)
                .collect(),
        ),
        ..LiveContext::default()
    };
    let (ctx_a, ctx_b) = (ctx(&arities_a, a, &iff_a), ctx(&arities_b, b, &iff_b));
    let (Some(ra), Some(rb)) = (a.get(&root), b.get(&root)) else {
        return inconclusive(format!("tree #{root} is not defined on both sides"));
    };
    let first = check_bhav_equivalent_combined(ra, &ctx_a, rb, &ctx_b, lockstep, live);
    if !matches!(first.1, EquivResult::Equivalent { .. }) {
        return first;
    }
    let ids: BTreeSet<u16> = a
        .keys()
        .chain(b.keys())
        .copied()
        .filter(|&id| runs_from_own_file(id))
        .collect();
    let reach = tree_reach(root, &ids, a, b);
    if reach.reads_file() {
        let problem = match (&iff_a, &iff_b) {
            (Some(x), Some(y)) => structure_problem(x, y),
            _ => Some("one side is not an IFF file".to_owned()),
        };
        if let Some(problem) = problem {
            return inconclusive(format!(
                "a run of tree #{root} may read other resources of its file ({}), and {problem}",
                if reach.opaque {
                    "a primitive or a call outside the file"
                } else {
                    "a tuning constant"
                }
            ));
        }
    }
    let strict = dependency_options(live);
    if reach.opaque
        && strict != *live
        && !matches!(
            check_bhav_equivalent_combined(ra, &ctx_a, rb, &ctx_b, lockstep, &strict).1,
            EquivResult::Equivalent { .. }
        )
    {
        return inconclusive(format!(
            "a primitive in the reach of tree #{root} may run it as an object use, whose \
             return records its last result and frame, and it was not shown to behave the \
             same with those observed"
        ));
    }
    for dep in reach.trees.iter().filter(|&&t| t != root) {
        let (Some(da), Some(db)) = (a.get(dep), b.get(dep)) else {
            return inconclusive(format!(
                "tree #{root} may run tree #{dep}, which only {} defines",
                if a.contains_key(dep) { "A" } else { "B" }
            ));
        };
        if same_tree_bytes(da, db) {
            continue;
        }
        let proven = super::live::frame_dims(da).0 == super::live::frame_dims(db).0
            && matches!(
                check_bhav_equivalent_combined(da, &ctx_a, db, &ctx_b, lockstep, &strict).1,
                EquivResult::Equivalent { .. }
            );
        if !proven {
            return inconclusive(format!(
                "tree #{root} may run tree #{dep}, which differs between the sides and was \
                 not proven equivalent"
            ));
        }
    }
    first
}

/// Why the private trees and arities given for a side differ from the ones the VM
/// loads from its file `iff` ([`vm_kept_bhavs`], [`arities`]), or `None` when each
/// given one is the file's. A tree or an arity left out is unknown, which every
/// checker already treats as a possible difference.
fn given_differs_from_file(
    trees: &BTreeMap<u16, BhavChunk>,
    arities_given: &BTreeMap<u16, usize>,
    iff: &Iff,
) -> Option<String> {
    let kept: BTreeMap<u16, &Chunk> = vm_kept_bhavs(iff)
        .chunks
        .into_iter()
        .map(|c| (c.id, c))
        .collect();
    for (&id, given) in trees.iter().filter(|&(&id, _)| runs_from_own_file(id)) {
        let Some(chunk) = kept.get(&id) else {
            return Some(format!("tree #{id} is given but not in its file"));
        };
        match lift(iff, chunk) {
            Ok(file_tree) if same_tree_bytes(given, &file_tree) => {}
            Ok(_) => return Some(format!("tree #{id} is not the one its file holds")),
            Err(e) => return Some(format!("tree #{id} of its file does not lift: {e}")),
        }
    }
    let loaded = arities(iff, &BTreeMap::new());
    arities_given
        .iter()
        .filter(|&(&id, _)| runs_from_own_file(id))
        .find(|&(id, n)| loaded.get(id) != Some(n))
        .map(|(id, n)| {
            format!(
                "tree #{id} is given {n} argument(s), and its file's has {:?}",
                loaded.get(id)
            )
        })
}
