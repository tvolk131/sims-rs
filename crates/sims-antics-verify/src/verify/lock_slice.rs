//! The relevance slice of the lock prover: which frame slots, temps and target attributes can
//! influence whether a tracked lock is released, computed over the call graph of an
//! interaction before [`super::prove_interaction_lock_safety`] explores it.
//!
//! The slice only decides which slots the exploration keeps exact. Every other slot is projected
//! to `Unknown` (attributes are dropped from the state, which reads as `Unknown`) on each state
//! the exploration stores. `Unknown` stands for every value and every transfer function of the
//! prover already handles it for any slot (parameters, locals and temps start `Unknown`; an
//! attribute starts absent), so a projected exploration covers every concrete path the exact one
//! covers: a slice can cost precision, never soundness. Tracked lock attributes and `stack_obj`
//! are never projected. When the sliced exploration fails, the prover reruns the exact one and
//! reports its verdict (`docs/decisions/20261207-antics-v3-1-wave5a-sliced-lock-prover.md`).

use super::*;

/// One storage slot the lock prover tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Loc {
    /// `stack_obj.attr[i]` of the interaction's target.
    Attr(i16),
    /// Any target attribute (an indirect `stack.attr[param[i]]` access).
    AnyAttr,
    /// `temp[i]` (`0..8`), shared by every frame of the thread.
    Temp(u8),
    /// Any temp (an indirect `temp[temp[i]]` access or a `Run Tree By Name` mode 1 return).
    AnyTemp,
    /// `param[i]` of every frame running tree `.0`.
    Param(u16, i16),
    /// `local[i]` of every frame running tree `.0`.
    Local(u16, i16),
    /// The frame's `stack_obj`.
    StackObj,
}

/// The slots a lock proof keeps exact; [`LockRelevance::project`] widens the rest to `Unknown`.
#[derive(Debug, Clone, Default)]
pub(super) struct LockRelevance {
    all_attrs: bool,
    attrs: BTreeSet<i16>,
    temps: [bool; 8],
    /// Per tree: which `param[i]` / `local[i]` slots stay exact.
    frames: BTreeMap<u16, FrameMask>,
}

#[derive(Debug, Clone, Default)]
struct FrameMask {
    params: Vec<bool>,
    locals: Vec<bool>,
}

impl FrameMask {
    fn set(slots: &mut Vec<bool>, idx: i16) {
        if let Ok(i) = usize::try_from(idx) {
            if slots.len() <= i {
                slots.resize(i + 1, false);
            }
            slots[i] = true;
        }
    }
}

impl LockRelevance {
    /// Whether the slice keeps target attribute `attr` exact.
    #[cfg(test)]
    pub(super) fn keeps_attr(&self, attr: i16) -> bool {
        self.all_attrs || self.attrs.contains(&attr)
    }

    /// Whether the slice keeps `temp[idx]` exact.
    #[cfg(test)]
    pub(super) fn keeps_temp(&self, idx: usize) -> bool {
        self.temps.get(idx).copied().unwrap_or(false)
    }

    /// Whether the slice keeps `local[idx]` of tree `tree` exact.
    #[cfg(test)]
    pub(super) fn keeps_local(&self, tree: u16, idx: usize) -> bool {
        self.frames
            .get(&tree)
            .and_then(|m| m.locals.get(idx))
            .copied()
            .unwrap_or(false)
    }

    /// Widens every slot outside the slice to `Unknown`. `stack_obj`, the frame stack, the
    /// `synchronous` flags and the acquired set are kept as they are.
    pub(super) fn project(&self, state: &mut LockState) {
        for (i, slot) in state.temps.iter_mut().enumerate() {
            if !self.temps[i] {
                *slot = SymWord::Unknown;
            }
        }
        for frame in &mut state.frames {
            let mask = self.frames.get(&frame.tree_id);
            let keep = |slots: Option<&Vec<bool>>, i: usize| {
                slots.and_then(|s| s.get(i)).copied().unwrap_or(false)
            };
            for (i, slot) in frame.params.iter_mut().enumerate() {
                if !keep(mask.map(|m| &m.params), i) {
                    *slot = SymWord::Unknown;
                }
            }
            for (i, slot) in frame.locals.iter_mut().enumerate() {
                if !keep(mask.map(|m| &m.locals), i) {
                    *slot = SymWord::Unknown;
                }
            }
            if let Some(saved) = &mut frame.saved_caller_temps {
                for (i, slot) in saved.iter_mut().enumerate() {
                    if !self.temps[i] {
                        *slot = SymWord::Unknown;
                    }
                }
            }
        }
        if !self.all_attrs {
            state.target_attrs.retain(|a, _| self.attrs.contains(a));
        }
    }
}

/// The slots `(scope, idx)` reads in tree `tree` (as [`eval_sym_operand`] evaluates them).
fn read_locs(tree: u16, scope: u8, idx: i16, out: &mut Vec<Loc>) {
    match scope {
        1 => out.push(Loc::Attr(idx)),
        8 => {
            if let Ok(t) = u8::try_from(idx)
                && t < 8
            {
                out.push(Loc::Temp(t));
            }
        }
        9 => out.push(Loc::Param(tree, idx)),
        10 => out.push(Loc::StackObj),
        11 => {
            if let Ok(t) = u8::try_from(idx)
                && t < 8
            {
                out.push(Loc::Temp(t));
            }
            out.push(Loc::AnyTemp);
        }
        22 => {
            out.push(Loc::Param(tree, idx));
            out.push(Loc::AnyAttr);
        }
        25 => out.push(Loc::Local(tree, idx)),
        _ => {}
    }
}

/// The slot a write to `(scope, idx)` in tree `tree` can change (as [`write_sym_operand`] and the
/// prover's attribute writes apply it).
fn write_loc(tree: u16, scope: u8, idx: i16) -> Option<Loc> {
    let temp = || u8::try_from(idx).ok().filter(|t| *t < 8).map(Loc::Temp);
    match scope {
        1 => Some(Loc::Attr(idx)),
        22 => Some(Loc::AnyAttr),
        8 | 13 => temp(),
        9 => Some(Loc::Param(tree, idx)),
        10 => Some(Loc::StackObj),
        11 => Some(Loc::AnyTemp),
        25 => Some(Loc::Local(tree, idx)),
        _ => None,
    }
}

/// Index slots that decide WHICH slot an access in `(scope, idx)` touches: `param[idx]` of a
/// scope-22 access, `temp[idx]` of a scope-11 access. The prover's lock attribution and trap
/// edges depend on them wherever they are used, so the slice always keeps them.
fn index_locs(tree: u16, scope: u8, idx: i16, out: &mut Vec<Loc>) {
    match scope {
        22 => out.push(Loc::Param(tree, idx)),
        11 => {
            if let Ok(t) = u8::try_from(idx)
                && t < 8
            {
                out.push(Loc::Temp(t));
            }
        }
        _ => {}
    }
}

/// How the prover treats one instruction.
enum NodeKind {
    /// Expression assignment (`on_true` only, plus a trap edge).
    Assign,
    /// Expression comparison (both branches).
    Compare,
    /// Call to private tree `.0` (`Run Tree By Name` with `.1 = Some(mode)`).
    Call(u16, Option<u8>),
    /// Ends the proof as `Inconclusive` when reached.
    Inconclusive,
    /// Any other primitive; `.0` when it never takes its false branch.
    Prim(bool),
}

fn node_kind(model: &ObjectModel, ins: &Instruction) -> NodeKind {
    match ins.opcode {
        2 => {
            if matches!(ins.operands[5], 3..=7 | 9 | 10 | 12 | 13 | 18 | 19 | 20) {
                NodeKind::Assign
            } else {
                NodeKind::Compare
            }
        }
        28 => match resolve_named_tree_local(model, &ins.operands) {
            NamedTreeResolution::Private(callee) => NodeKind::Call(callee, Some(ins.operands[5])),
            // A missing entry takes `on_false`; anything else is `Inconclusive`.
            NamedTreeResolution::NoMatchFalse => NodeKind::Prim(false),
            NamedTreeResolution::Unresolved(_) => NodeKind::Inconclusive,
        },
        // Run Functional Tree is a call that fills its arguments from temps, as a named
        // call's mode 0 does.
        20 => match resolve_functional_tree(model, &ins.operands) {
            NamedTreeResolution::Private(callee) => NodeKind::Call(callee, Some(0)),
            NamedTreeResolution::NoMatchFalse => NodeKind::Prim(false),
            NamedTreeResolution::Unresolved(_) => NodeKind::Inconclusive,
        },
        3 | 30 | 47 => NodeKind::Inconclusive,
        op if (4096..=8191).contains(&op) && model.behaviors.contains_key(&op) => {
            NodeKind::Call(op, None)
        }
        _ => NodeKind::Prim(is_always_true_instruction(ins)),
    }
}

/// The slots instruction `ins` of tree `tree` can write (any value), mirroring the prover.
fn node_writes(model: &ObjectModel, tree: u16, ins: &Instruction, out: &mut Vec<Loc>) {
    let ops = &ins.operands;
    let dst = |scope: u8, idx: i16, out: &mut Vec<Loc>| {
        if let Some(l) = write_loc(tree, scope, idx) {
            out.push(l);
        }
    };
    let flags_dst = |ops: &[u8; 8]| u16::from_le_bytes([ops[2], ops[3]]);
    match ins.opcode {
        2 => {
            let (lhs_scope, rhs_scope, op) = (ops[6], ops[7], ops[5]);
            if matches!(node_kind(model, ins), NodeKind::Assign) || matches!(op, 11 | 17) {
                dst(lhs_scope, word_i16(ops, 0), out);
            } else if matches!(op, 2 | 16) {
                // Path refinement against `InitialTarget` can write either operand.
                if matches!(lhs_scope, 8 | 9 | 10 | 25) {
                    dst(lhs_scope, word_i16(ops, 0), out);
                }
                if matches!(rhs_scope, 8 | 9 | 10 | 25) {
                    dst(rhs_scope, word_i16(ops, 2), out);
                }
            }
        }
        0 | 17 => out.push(Loc::Param(tree, word_i16(ops, 0))),
        14 | 19 | 42 => out.push(Loc::StackObj),
        8 | 12 => {
            let scope = flags_dst(ops);
            if scope <= 255 {
                dst(scope as u8, word_i16(ops, 0), out);
            }
        }
        11 => dst(8, word_i16(ops, 0), out),
        24 if ops[0] == 0 => out.push(Loc::Param(tree, i16::from(ops[2] as i8))),
        26 if ops[2] & 4 == 0 => dst(ops[4], word_i16(ops, 6), out),
        31 => {
            if ops[4] & 0x80 != 0 {
                dst(ops[5], i16::from(ops[7]), out);
            } else {
                out.push(Loc::StackObj);
            }
        }
        33 => out.extend((0..5).map(Loc::Temp)),
        36 => out.push(Loc::Temp((ops[7] >> 4) & 7)),
        44 => {
            if ops[5] & 0x20 != 0 {
                out.push(Loc::Local(tree, i16::from(ops[2])));
            } else {
                out.push(Loc::Param(tree, 0));
            }
        }
        51 if matches!(ops[0], 3 | 4) => {
            let flags = flags_dst(ops);
            out.push(Loc::Temp(((flags >> 5) & 3) as u8));
            out.push(Loc::Temp(((flags >> 11) & 3) as u8));
        }
        28 if ops[5] == 1 => out.push(Loc::AnyTemp),
        // Foreign code on this thread: another object's callback, or a global or
        // semi-global call.
        20 => out.push(Loc::AnyTemp),
        op if op >= 256 && !((4096..=8191).contains(&op) && model.behaviors.contains_key(&op)) => {
            out.push(Loc::AnyTemp);
        }
        _ => {}
    }
}

/// The slots whose values feed what instruction `ins` writes (its data dependences).
fn node_sources(model: &ObjectModel, tree: u16, ins: &Instruction, out: &mut Vec<Loc>) {
    if ins.opcode != 2 {
        return;
    }
    let ops = &ins.operands;
    let (lhs, rhs) = ((ops[6], word_i16(ops, 0)), (ops[7], word_i16(ops, 2)));
    let op = ops[5];
    if matches!(node_kind(model, ins), NodeKind::Assign) {
        read_locs(tree, rhs.0, rhs.1, out);
        if op != 5 {
            read_locs(tree, lhs.0, lhs.1, out);
        }
    } else if matches!(op, 11 | 17) {
        read_locs(tree, lhs.0, lhs.1, out);
    } else if matches!(op, 2 | 16) {
        // A refinement copies the other operand's `InitialTarget` into this one.
        read_locs(tree, lhs.0, lhs.1, out);
        read_locs(tree, rhs.0, rhs.1, out);
    }
}

/// Slots that decide whether instruction `ins` can trap or which slot it touches.
fn node_roots(tree: u16, ins: &Instruction, out: &mut Vec<Loc>) {
    let ops = &ins.operands;
    match ins.opcode {
        2 => {
            let (lhs, rhs) = ((ops[6], word_i16(ops, 0)), (ops[7], word_i16(ops, 2)));
            index_locs(tree, lhs.0, lhs.1, out);
            index_locs(tree, rhs.0, rhs.1, out);
            // Division, modulo, flag bits and square root trap on some right-hand values.
            if matches!(ops[5], 7..=10 | 12 | 20) {
                read_locs(tree, rhs.0, rhs.1, out);
            }
        }
        8 | 12 => {
            let scope = u16::from_le_bytes([ops[2], ops[3]]);
            if let Ok(scope) = u8::try_from(scope) {
                index_locs(tree, scope, word_i16(ops, 0), out);
            }
        }
        15 => {
            if let Ok(scope) = u8::try_from(word_i16(ops, 2)) {
                read_locs(tree, scope, word_i16(ops, 0), out);
            }
        }
        26 if ops[2] & 4 == 0 => index_locs(tree, ops[4], word_i16(ops, 6), out),
        31 if ops[4] & 0x80 != 0 => index_locs(tree, ops[5], i16::from(ops[7]), out),
        _ => {}
    }
}

/// A fixed-size bit set over a tree's nodes plus its virtual exits.
#[derive(Clone, PartialEq, Eq)]
struct Bits(Vec<u64>);

impl Bits {
    fn empty(n: usize) -> Self {
        Self(vec![0; n.div_ceil(64)])
    }
    fn full(n: usize) -> Self {
        let mut b = Self(vec![u64::MAX; n.div_ceil(64)]);
        if !n.is_multiple_of(64)
            && let Some(last) = b.0.last_mut()
        {
            *last = (1u64 << (n % 64)) - 1;
        }
        b
    }
    fn insert(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
    fn contains(&self, i: usize) -> bool {
        self.0[i / 64] & (1 << (i % 64)) != 0
    }
    fn remove(&mut self, i: usize) {
        self.0[i / 64] &= !(1 << (i % 64));
    }
    fn intersect(&mut self, other: &Self) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a &= b;
        }
    }
    fn union(&mut self, other: &Self) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a |= b;
        }
    }
    fn minus(&mut self, other: &Self) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a &= !b;
        }
    }
    fn intersects(&self, other: &Self) -> bool {
        self.0.iter().zip(&other.0).any(|(a, b)| a & b != 0)
    }
}

/// The control-flow facts of one tree the slice needs, on the tree's quotient by bisimilarity:
/// two instructions are one node when they are the same instruction with equivalent successors
/// (e.g. the `stack.attr[k] := 0` before a `return true` and the one before a `return false`
/// once the exits are one), so a branch whose arms behave alike is no branch.
struct TreeCfg {
    /// The node of each instruction.
    node_of: Vec<usize>,
    /// One instruction of each node below `first_exit`.
    rep: Vec<usize>,
    /// Nodes `first_exit..sink` are the exits; `sink` is the node every exit (and every
    /// `Inconclusive` end) flows to; `sink + 1` nodes in all.
    exits: [usize; 3],
    sink: usize,
    /// For each branching node: the nodes control dependent on it.
    control_deps: BTreeMap<usize, Bits>,
}

impl TreeCfg {
    fn size(&self) -> usize {
        self.sink + 1
    }

    /// The ordered successors of instruction `ins` (`n` instructions; `exit(t)` maps the exit
    /// targets and `sink` the sink) as the prover follows them.
    fn successors(
        model: &ObjectModel,
        n: usize,
        ins: &Instruction,
        exit: impl Fn(u8) -> usize,
        sink: usize,
    ) -> Vec<usize> {
        let target = |t: u8| match t {
            TARGET_TRUE | TARGET_FALSE | TARGET_ERROR => exit(t),
            t if usize::from(t) < n => usize::from(t),
            _ => sink,
        };
        if ins.opcode == 20 {
            // Run Functional Tree on another object returns either way as foreign code or
            // fails natively; on the initial one it calls the callback or takes `on_false`.
            return vec![
                target(ins.on_true),
                target(ins.on_false),
                exit(TARGET_ERROR),
                sink,
            ];
        }
        match node_kind(model, ins) {
            NodeKind::Assign | NodeKind::Prim(true) => vec![target(ins.on_true)],
            NodeKind::Prim(false) if ins.opcode == 28 => vec![target(ins.on_false)],
            NodeKind::Compare | NodeKind::Prim(false) => {
                vec![target(ins.on_true), target(ins.on_false)]
            }
            NodeKind::Call(callee, mode) => {
                let mut s = vec![target(ins.on_true)];
                if !model.behaviors[&callee].1.instructions.is_empty() {
                    s.push(target(ins.on_false));
                }
                if mode.is_some() {
                    // A named call on a non-initial stack object ends `Inconclusive`.
                    s.push(sink);
                }
                s
            }
            NodeKind::Inconclusive => vec![sink],
        }
    }

    /// Builds the quotient CFG of `bhav` and its control dependences (postdominator based,
    /// every exit flowing to one sink). With `merge_exits` the `true`, `false` and `error`
    /// exits are one node: the tree is the root (every exit runs the same lock check) or a
    /// callee whose result no relevant node depends on. A node that cannot reach the sink
    /// postdominates nothing useful: its paths never end, so no lock check runs on them.
    fn build(model: &ObjectModel, bhav: &Behavior, merge_exits: bool) -> Self {
        let n = bhav.instructions.len();
        // Raw graph: instructions `0..n`, exits `n..n + 3`, sink `n + 3`.
        let raw_exit = |t: u8| match t {
            TARGET_TRUE => n,
            TARGET_FALSE => n + 1,
            _ => n + 2,
        };
        let raw_succs: Vec<Vec<usize>> = bhav
            .instructions
            .iter()
            .map(|ins| Self::successors(model, n, ins, raw_exit, n + 3))
            .collect();

        // Coarsest bisimulation: start from instructions grouped by their bytes, refine by the
        // classes of their ordered successors until stable.
        let exit_class = |raw: usize| -> usize { if merge_exits { 0 } else { raw - n } };
        let fixed = if merge_exits { 2 } else { 4 }; // exit classes + sink class
        let sink_class = fixed - 1;
        let class_of_raw = |raw: usize, class: &[usize]| -> usize {
            if raw < n {
                class[raw]
            } else if raw == n + 3 {
                sink_class
            } else {
                exit_class(raw)
            }
        };
        let mut class: Vec<usize> = {
            let mut ids: BTreeMap<(u16, [u8; 8]), usize> = BTreeMap::new();
            bhav.instructions
                .iter()
                .map(|ins| {
                    let next = fixed + ids.len();
                    *ids.entry((ins.opcode, ins.operands)).or_insert(next)
                })
                .collect()
        };
        loop {
            let mut ids: BTreeMap<(usize, Vec<usize>), usize> = BTreeMap::new();
            let refined: Vec<usize> = (0..n)
                .map(|i| {
                    let succ: Vec<usize> = raw_succs[i]
                        .iter()
                        .map(|&r| class_of_raw(r, &class))
                        .collect();
                    let next = fixed + ids.len();
                    *ids.entry((class[i], succ)).or_insert(next)
                })
                .collect();
            let stable = ids.len() == class.iter().collect::<BTreeSet<_>>().len();
            class = refined;
            if stable {
                break;
            }
        }

        // Renumber: instruction nodes `0..k`, then the exits, then the sink.
        let mut renumber: BTreeMap<usize, usize> = BTreeMap::new();
        let mut rep = Vec::new();
        for (i, &c) in class.iter().enumerate() {
            renumber.entry(c).or_insert_with(|| {
                rep.push(i);
                rep.len() - 1
            });
        }
        let k = rep.len();
        let node_of: Vec<usize> = class.iter().map(|c| renumber[c]).collect();
        let exits = if merge_exits {
            [k; 3]
        } else {
            [k, k + 1, k + 2]
        };
        let sink = if merge_exits { k + 1 } else { k + 3 };
        let node_of_raw = |raw: usize| -> usize {
            if raw < n {
                node_of[raw]
            } else if raw == n + 3 {
                sink
            } else {
                exits[raw - n]
            }
        };
        let size = sink + 1;
        let mut succs: Vec<Vec<usize>> = vec![Vec::new(); size];
        for (node, &i) in rep.iter().enumerate() {
            let mut s: Vec<usize> = raw_succs[i].iter().map(|&r| node_of_raw(r)).collect();
            s.sort_unstable();
            s.dedup();
            succs[node] = s;
        }
        for &e in &exits {
            succs[e] = vec![sink];
        }

        // Postdominators: pdom(v) = {v} ∪ ⋂ pdom(succ(v)), from all-nodes down to the fixpoint.
        let mut pdom: Vec<Bits> = vec![Bits::full(size); size];
        pdom[sink] = Bits::empty(size);
        pdom[sink].insert(sink);
        let mut changed = true;
        while changed {
            changed = false;
            for v in (0..sink).rev() {
                let mut next = Bits::full(size);
                for &s in &succs[v] {
                    next.intersect(&pdom[s]);
                }
                next.insert(v);
                if next != pdom[v] {
                    pdom[v] = next;
                    changed = true;
                }
            }
        }

        // m is control dependent on branch b iff m postdominates a successor of b and does not
        // strictly postdominate b.
        let mut control_deps = BTreeMap::new();
        for (b, s) in succs.iter().enumerate() {
            if s.len() < 2 {
                continue;
            }
            let mut deps = Bits::empty(size);
            for &succ in s {
                deps.union(&pdom[succ]);
            }
            let mut strict = pdom[b].clone();
            strict.remove(b);
            deps.minus(&strict);
            control_deps.insert(b, deps);
        }
        Self {
            node_of,
            rep,
            exits,
            sink,
            control_deps,
        }
    }
}

/// Whether slot `loc` is in the relevant set `r`.
fn is_relevant(r: &BTreeSet<Loc>, loc: Loc) -> bool {
    match loc {
        Loc::Attr(_) => r.contains(&loc) || r.contains(&Loc::AnyAttr),
        Loc::AnyAttr => r.iter().any(|l| matches!(l, Loc::Attr(_) | Loc::AnyAttr)),
        Loc::Temp(_) => r.contains(&loc) || r.contains(&Loc::AnyTemp),
        Loc::AnyTemp => r.iter().any(|l| matches!(l, Loc::Temp(_) | Loc::AnyTemp)),
        _ => r.contains(&loc),
    }
}

/// Computes the relevance slice of the interaction rooted at `root_tree` for `tracked_locks`.
///
/// Seeds: the tracked lock attributes, `stack_obj`, and every slot that decides a trap edge or
/// which slot an indirect access touches. Closure, to a fixpoint over every tree reachable
/// through private and local named calls:
/// - a node is relevant when it writes a relevant slot, calls a tree with a relevant node,
///   can end the proof `Inconclusive`, or is an exit of a tree whose result matters;
/// - a write to a relevant slot makes the slots it reads relevant (data dependence), and a
///   relevant callee parameter passed from temps makes those temps relevant;
/// - a branch some relevant node is control dependent on makes its condition slots relevant,
///   and when that branch is a call, the callee's result matters (its exits become relevant).
pub(super) fn compute_lock_relevance(
    model: &ObjectModel,
    root_tree: u16,
    tracked_locks: &BTreeSet<LockKey>,
) -> LockRelevance {
    // Trees reachable from the root.
    let mut trees: BTreeSet<u16> = BTreeSet::new();
    let mut work = vec![root_tree];
    while let Some(t) = work.pop() {
        let Some((_, bhav)) = model.behaviors.get(&t) else {
            continue;
        };
        if !trees.insert(t) {
            continue;
        }
        for ins in &bhav.instructions {
            if let NodeKind::Call(callee, _) = node_kind(model, ins) {
                work.push(callee);
            }
        }
    }
    let build = |t: u16, result_matters: &BTreeSet<u16>| {
        let merge = t == root_tree || !result_matters.contains(&t);
        TreeCfg::build(model, &model.behaviors[&t].1, merge)
    };

    let mut relevant: BTreeSet<Loc> = BTreeSet::new();
    relevant.insert(Loc::StackObj);
    for &lock in tracked_locks {
        let (LockKey::Scalar(a) | LockKey::Bit(a, _)) = lock;
        relevant.insert(Loc::Attr(a));
    }
    let mut scratch = Vec::new();
    for &t in &trees {
        for ins in &model.behaviors[&t].1.instructions {
            node_roots(t, ins, &mut scratch);
        }
    }
    relevant.extend(scratch.drain(..));

    let mut result_matters: BTreeSet<u16> = BTreeSet::new();
    let mut has_effect: BTreeSet<u16> = BTreeSet::new();
    loop {
        let before = (relevant.len(), result_matters.len(), has_effect.len());
        for &t in &trees {
            let cfg = build(t, &result_matters);
            let bhav = &model.behaviors[&t].1;
            let mut nodes = Bits::empty(cfg.size());
            for (i, ins) in bhav.instructions.iter().enumerate() {
                scratch.clear();
                node_writes(model, t, ins, &mut scratch);
                let writes_relevant = scratch.iter().any(|&l| is_relevant(&relevant, l));
                let kind = node_kind(model, ins);
                let is_relevant_node = writes_relevant
                    || matches!(ins.opcode, 20 | 28)
                    || matches!(kind, NodeKind::Inconclusive)
                    || matches!(kind, NodeKind::Call(c, _) if has_effect.contains(&c));
                if is_relevant_node {
                    nodes.insert(cfg.node_of[i]);
                }
                if writes_relevant {
                    scratch.clear();
                    node_sources(model, t, ins, &mut scratch);
                    relevant.extend(scratch.drain(..));
                }
                if let NodeKind::Call(callee, mode) = kind {
                    // Parameters a call fills from temps (`0xFF` operands, named modes 0 and 2).
                    let from_temps = match mode {
                        Some(m) => m != 1,
                        None => ins.operands == [0xFF; 8],
                    };
                    if from_temps {
                        for i in 0..8u8 {
                            if relevant.contains(&Loc::Param(callee, i16::from(i))) {
                                relevant.insert(Loc::Temp(i));
                            }
                        }
                    }
                }
            }
            if result_matters.contains(&t) {
                for e in cfg.exits {
                    nodes.insert(e);
                }
            }
            // A branch a relevant node depends on is itself relevant (transitive control
            // dependence: the branches that decide whether it runs decide that node too).
            let mut grew = true;
            while grew {
                grew = false;
                for (&b, deps) in &cfg.control_deps {
                    if !nodes.contains(b) && deps.intersects(&nodes) {
                        nodes.insert(b);
                        grew = true;
                    }
                }
            }
            if nodes.0.iter().any(|w| *w != 0) {
                has_effect.insert(t);
            }
            for &b in cfg.control_deps.keys() {
                if !nodes.contains(b) {
                    continue;
                }
                let ins = &bhav.instructions[cfg.rep[b]];
                match node_kind(model, ins) {
                    NodeKind::Compare => {
                        let ops = &ins.operands;
                        scratch.clear();
                        read_locs(t, ops[6], word_i16(ops, 0), &mut scratch);
                        read_locs(t, ops[7], word_i16(ops, 2), &mut scratch);
                        relevant.extend(scratch.drain(..));
                    }
                    NodeKind::Call(callee, _) => {
                        result_matters.insert(callee);
                    }
                    // Other primitives branch on the world, which the prover never knows.
                    _ => {}
                }
            }
        }
        if before == (relevant.len(), result_matters.len(), has_effect.len()) {
            break;
        }
    }

    let mut out = LockRelevance::default();
    for loc in relevant {
        match loc {
            Loc::Attr(a) => {
                out.attrs.insert(a);
            }
            Loc::AnyAttr => out.all_attrs = true,
            Loc::Temp(t) => out.temps[usize::from(t)] = true,
            Loc::AnyTemp => out.temps = [true; 8],
            Loc::Param(tree, i) => {
                FrameMask::set(&mut out.frames.entry(tree).or_default().params, i)
            }
            Loc::Local(tree, i) => {
                FrameMask::set(&mut out.frames.entry(tree).or_default().locals, i)
            }
            Loc::StackObj => {}
        }
    }
    out
}
