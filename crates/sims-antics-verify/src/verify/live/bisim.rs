//! Cut-point bisimulation: segments, abstraction, widening and divergence.

use super::*;

// ============================================================================
// Cut-point bisimulation
// ============================================================================

/// Most product states one cut-point bisimulation explores before giving up.
const MAX_PRODUCT_STATES: usize = 4096;

/// Visits to a pair of nodes after which literals that changed between visits are
/// widened into classes, so a counter that never bounds a loop does not unroll it.
const WIDEN_AFTER: usize = 4;

/// Where one side's segment ends ([`Explorer::segment`]).
enum SegmentEnd {
    Done(PathSummary),
    /// Right after a cut node, ready to start the next segment.
    Cut(PathState),
}

impl SegmentEnd {
    fn cond(&self) -> &[(Atom, bool)] {
        match self {
            Self::Done(p) => &p.cond,
            Self::Cut(s) => &s.cond,
        }
    }
}

/// A frame slot or tracked cell of a product state: a literal, or an equivalence class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Abs {
    Const(i16),
    Class(u16),
}

/// Both runs' state at a cut, up to which of their values are equal. Shared memory needs
/// nothing more: both runs have the same history, so it is the same on both sides.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ProductState {
    pc: (u8, u8),
    /// The tracked cells either side may hold a value in that differs from the epoch's.
    cells: Vec<Cell>,
    /// A's parameters, locals and `cells`, then B's.
    slots: Vec<Abs>,
    unwritten: (Vec<bool>, Vec<bool>),
    scratch: (Scratch, Scratch),
    last_result: (Option<bool>, Option<bool>),
    /// Whether each side has seen the running object be a person ([`MY_PERSON_WORDS`]).
    me_is_person: (bool, bool),
}

/// Per pair of nodes: visits so far, and each slot's literal if every visit had the same.
type WidenTable = BTreeMap<((u8, u8), Vec<Cell>), (usize, Vec<Option<i16>>)>;

/// Where [`bisimulate`] cuts the runs.
#[derive(Clone, Copy)]
pub(super) enum Cuts<'h> {
    /// After each primitive or call.
    Primitives,
    /// After any node that recorded an event.
    EveryEvent,
    /// After each primitive or call, and on reaching a loop head of this side's tree
    /// (`.0` for A, `.1` for B; [`Explorer::loop_heads`]), so a loop that records no
    /// event is cut too.
    LoopHeads(&'h BTreeSet<u8>, &'h BTreeSet<u8>),
}

impl Explorer<'_> {
    /// The targets of the back edges of a depth-first walk from the entry, following
    /// the true branch first: every cycle the walk reaches passes through one. The
    /// walk follows the graph, not the node numbers, so a tree laid out differently
    /// has the same loop heads.
    pub(super) fn loop_heads(&self) -> BTreeSet<u8> {
        let len = self.bhav.instructions.len().min(LAST_NODE + 1);
        let next = |n: usize| -> Vec<usize> {
            let ins = &self.bhav.instructions[n];
            let mut out = Vec::new();
            for t in [ins.on_true, ins.on_false] {
                let t = usize::from(t);
                if t < len && !out.contains(&t) {
                    out.push(t);
                }
            }
            out
        };
        let mut heads = BTreeSet::new();
        if self.entry >= len {
            return heads;
        }
        // 0 unvisited, 1 on the walk's stack, 2 finished.
        let mut color = vec![0u8; len];
        let mut stack: Vec<(usize, Vec<usize>)> = vec![(self.entry, next(self.entry))];
        color[self.entry] = 1;
        while let Some((node, succ)) = stack.last_mut() {
            if succ.is_empty() {
                color[*node] = 2;
                stack.pop();
                continue;
            }
            let t = succ.remove(0);
            match color[t] {
                0 => {
                    color[t] = 1;
                    stack.push((t, next(t)));
                }
                1 => {
                    heads.insert(t as u8);
                }
                _ => {}
            }
        }
        heads
    }

    /// Runs `start` until each path has run a cut node (see [`Cuts`]) or has ended.
    fn segment(
        &self,
        start: PathState,
        cuts: Cuts,
        side_b: bool,
        interner: &mut Interner,
    ) -> Result<Vec<SegmentEnd>, String> {
        let every_event = matches!(cuts, Cuts::EveryEvent);
        let heads = match cuts {
            Cuts::LoopHeads(a, b) => Some(if side_b { b } else { a }),
            _ => None,
        };
        let mut ends = Vec::new();
        let mut stack = vec![start];
        while let Some(state) = stack.pop() {
            if ends.len() + stack.len() > self.opts.max_paths {
                return Err(format!(
                    "tree {} has more than {} paths between two cuts",
                    self.bhav.id, self.opts.max_paths
                ));
            }
            let primitive = usize::from(state.pc) <= LAST_NODE
                && self
                    .bhav
                    .instructions
                    .get(usize::from(state.pc))
                    .is_some_and(|ins| ins.opcode != 2);
            let before = state.prefix;
            for next in self.step(state, interner)? {
                // A branch to an exit or a missing node finishes in this segment, where
                // strict mode still knows the node it faults at (`PathState::at`).
                let to_node = |s: &PathState| {
                    usize::from(s.pc) <= LAST_NODE
                        && usize::from(s.pc) < self.bhav.instructions.len()
                };
                match next {
                    Step::Done(summary) => ends.push(SegmentEnd::Done(summary)),
                    Step::Continue(s)
                        if s.prefix != before && (primitive || every_event) && to_node(&s) =>
                    {
                        ends.push(SegmentEnd::Cut(s));
                    }
                    Step::Continue(s)
                        if heads.is_some_and(|h| h.contains(&s.pc)) && to_node(&s) =>
                    {
                        ends.push(SegmentEnd::Cut(s));
                    }
                    Step::Continue(s) => stack.push(s),
                }
            }
        }
        Ok(ends)
    }

    /// This side's state at the start of product state `ps`'s segment: values of class
    /// `k` become the symbol `CutClass(root, k)`, and shared memory is named by `root`.
    fn instantiate(
        &self,
        ps: &ProductState,
        side_b: bool,
        root: u32,
        interner: &mut Interner,
    ) -> PathState {
        let width = |x: &Explorer| x.args + x.locals + ps.cells.len();
        let start = if side_b {
            ps.slots.len() - width(self)
        } else {
            0
        };
        let mut vals = ps.slots[start..start + width(self)]
            .iter()
            .map(|&v| match v {
                Abs::Const(c) => Val::Const(c),
                Abs::Class(k) => interner.sym(SymKey::CutClass(root, k)),
            });
        let params = vals.by_ref().take(self.args).collect();
        let locals = vals.by_ref().take(self.locals).collect();
        let store = ps.cells.iter().copied().zip(vals).collect();
        PathState {
            pc: if side_b { ps.pc.1 } else { ps.pc.0 },
            prefix: root,
            epoch: root,
            temp_epoch: [root; 8],
            params,
            locals,
            store,
            scratch: if side_b { ps.scratch.1 } else { ps.scratch.0 },
            last_result: if side_b {
                ps.last_result.1
            } else {
                ps.last_result.0
            },
            unwritten: if side_b {
                ps.unwritten.1.clone()
            } else {
                ps.unwritten.0.clone()
            },
            cond: PathCond::default(),
            steps: 0,
            nodes: Vec::new(),
            at: None,
            me_is_person: if side_b {
                ps.me_is_person.1
            } else {
                ps.me_is_person.0
            },
            // The cut is a new event history, so no read of word 37 is the last event.
            unknown_word_read: None,
        }
    }
}

/// The product state covering the pair of states `sa` and `sb` reach after the same
/// history. Each value becomes a literal or a class, with two values in the same class
/// only when they are the same symbol (or, once widened, the same literal). The path
/// condition is dropped. So the product state stands for every pair of states with those
/// literals and equalities, which includes this one.
fn abstraction(
    (xa, sa): (&Explorer, &PathState),
    (xb, sb): (&Explorer, &PathState),
    widen: &mut WidenTable,
    interner: &mut Interner,
) -> ProductState {
    let (store_a, store_b) = (
        xa.normalized_store(sa, interner),
        xb.normalized_store(sb, interner),
    );
    let cells: Vec<Cell> = store_a
        .iter()
        .chain(&store_b)
        .map(|&(c, _)| c)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut raw: Vec<Val> = Vec::new();
    for (state, store) in [(sa, &store_a), (sb, &store_b)] {
        raw.extend(&state.params);
        raw.extend(&state.locals);
        for &cell in &cells {
            let v = match store.iter().find(|&&(c, _)| c == cell) {
                Some(&(_, v)) => v,
                None => interner.sym(Explorer::start_key(state, cell)),
            };
            raw.push(v);
        }
    }
    let pc = (sa.pc, sb.pc);
    let literals: Vec<Option<i16>> = raw
        .iter()
        .map(|v| match *v {
            Val::Const(c) => Some(c),
            Val::Sym(_) => None,
        })
        .collect();
    let (visits, stable) = widen
        .entry((pc, cells.clone()))
        .or_insert_with(|| (0, literals.clone()));
    *visits += 1;
    for (kept, now) in stable.iter_mut().zip(&literals) {
        if kept != now {
            *kept = None;
        }
    }
    let widened = *visits > WIDEN_AFTER;
    let mut classes: BTreeMap<Val, u16> = BTreeMap::new();
    let slots = raw
        .iter()
        .zip(stable.iter())
        .map(|(&v, kept)| match v {
            Val::Const(c) if !widened || kept.is_some() => Abs::Const(c),
            v => {
                let next = classes.len() as u16;
                Abs::Class(*classes.entry(v).or_insert(next))
            }
        })
        .collect();
    ProductState {
        pc,
        cells,
        slots,
        unwritten: (sa.unwritten.clone(), sb.unwritten.clone()),
        scratch: (sa.scratch, sb.scratch),
        last_result: (sa.last_result, sb.last_result),
        me_is_person: (sa.me_is_person, sb.me_is_person),
    }
}

/// Where two histories first differ.
fn divergence(a: u32, b: u32, interner: &Interner) -> String {
    let (ha, hb) = (interner.history(a), interner.history(b));
    let k = ha.iter().zip(&hb).take_while(|(x, y)| x == y).count();
    let show = |n: Option<&&PrefixNode>| n.map_or("nothing".to_owned(), |n| describe_node(n));
    format!(
        "event {k} after the cut: A {} vs B {}",
        show(ha.get(k)),
        show(hb.get(k))
    )
}

/// Proves two runs equivalent by cutting both at primitive events
/// (`docs/decisions/20261123-verifier-behavioral-mode.md`, Decision 3).
///
/// From each product state, both sides run one segment. Every pair of segment ends
/// whose path conditions can hold together must either end with the same outputs or run
/// the same events to the same outcome, after which the pair of states is abstracted
/// into a product state of its own. Product states are explored once, which closes
/// loops and merges diamonds. Induction on the number of cuts: two runs from the same
/// inputs reach every cut with the same history and frames that the product state
/// covers, so they end the same.
///
/// Returns the segments and product states explored, or why the proof failed. A
/// failure is never a counterexample: the abstraction drops path conditions.
pub(super) fn bisimulate(
    xa: &Explorer,
    xb: &Explorer,
    cuts: Cuts,
    interner: &mut Interner,
) -> Result<(usize, usize), String> {
    let opts = xa.opts;
    let mut seen: BTreeSet<ProductState> = BTreeSet::new();
    let mut widen = WidenTable::new();
    let mut work = vec![(xa.initial(interner), xb.initial(interner))];
    let mut segments = 0usize;
    let mut checks = 0usize;
    while let Some((sa, sb)) = work.pop() {
        segments += 1;
        let ends_a = xa
            .segment(sa, cuts, false, interner)
            .map_err(|e| format!("A: {e}"))?;
        let ends_b = xb
            .segment(sb, cuts, true, interner)
            .map_err(|e| format!("B: {e}"))?;
        let index = ConflictIndex::new(ends_b.iter().map(SegmentEnd::cond));
        for ea in &ends_a {
            let conflicts = index.conflicts(ea.cond());
            for (j, eb) in ends_b.iter().enumerate() {
                if let (SegmentEnd::Done(pa), SegmentEnd::Done(pb)) = (ea, eb)
                    && pa.out == pb.out
                {
                    continue;
                }
                // Infeasible together (see `compare_paths`).
                if ConflictIndex::has(&conflicts, j) {
                    continue;
                }
                checks += 1;
                if checks > opts.max_pair_checks {
                    return Err(format!(
                        "more than {} pairs of segment ends to check",
                        opts.max_pair_checks
                    ));
                }
                if feasibility(&[ea.cond(), eb.cond()], interner) == Feasibility::Unsat {
                    continue;
                }
                match (ea, eb) {
                    (SegmentEnd::Done(pa), SegmentEnd::Done(pb)) => {
                        let mut cond = pa.cond.clone();
                        cond.extend_from_slice(&pb.cond);
                        let what = match first_difference(&pa.out, &pb.out, &cond, interner) {
                            Difference::Definite(w) | Difference::Possible(w) => w,
                        };
                        return Err(format!(
                            "segment ends may differ: {what} (A path {}, B path {})",
                            format_nodes(pa),
                            format_nodes(pb)
                        ));
                    }
                    (SegmentEnd::Cut(sa), SegmentEnd::Cut(sb)) if sa.prefix == sb.prefix => {
                        let ps = abstraction((xa, sa), (xb, sb), &mut widen, interner);
                        if !seen.contains(&ps) {
                            if seen.len() >= MAX_PRODUCT_STATES {
                                return Err(format!(
                                    "more than {MAX_PRODUCT_STATES} product states"
                                ));
                            }
                            let root = interner.fresh_cut();
                            work.push((
                                xa.instantiate(&ps, false, root, interner),
                                xb.instantiate(&ps, true, root, interner),
                            ));
                            seen.insert(ps);
                        }
                    }
                    (SegmentEnd::Cut(sa), SegmentEnd::Cut(sb)) => {
                        return Err(format!(
                            "segments may run different events: {}",
                            divergence(sa.prefix, sb.prefix, interner)
                        ));
                    }
                    (SegmentEnd::Done(p), SegmentEnd::Cut(s)) => {
                        return Err(format!(
                            "A may end ({}, path {}) where B runs on: {}",
                            p.out.exit,
                            format_nodes(p),
                            divergence(p.out.prefix, s.prefix, interner)
                        ));
                    }
                    (SegmentEnd::Cut(s), SegmentEnd::Done(p)) => {
                        return Err(format!(
                            "B may end ({}, path {}) where A runs on: {}",
                            p.out.exit,
                            format_nodes(p),
                            divergence(s.prefix, p.out.prefix, interner)
                        ));
                    }
                }
            }
        }
    }
    Ok((segments, seen.len()))
}
