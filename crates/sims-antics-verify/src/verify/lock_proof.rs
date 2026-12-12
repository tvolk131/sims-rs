//! The cancel-safety proof for an interaction's lock and the expression evaluators it uses.

use super::*;

/// The most states one exploration may visit before it gives up as `Inconclusive`.
const MAX_EXPLORED_STATES: usize = 8192;

/// How one interaction's lock proof ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LockProofRun {
    /// States the relevance-sliced exploration visited.
    pub(super) sliced_states: usize,
    /// States the exact (unsliced) exploration visited, when it ran.
    pub(super) full_states: Option<usize>,
    /// Whether the reported verdict is the sliced exploration's proof.
    pub(super) proved_by_slice: bool,
}

/// Which explorations [`prove_interaction_lock_safety`] runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LockProofMode {
    /// Sliced first; the exact exploration only when the sliced one fails (the verdict).
    Sliced,
    /// Both, always, reporting the same verdict as [`Self::Sliced`] (state-count measurement).
    Measure,
    /// The sliced exploration alone, failures included (tests of the slice itself).
    SlicedOnly,
    /// The exact exploration alone (the pre-slice prover).
    Exact,
}

/// Proves every tracked lock of the interaction rooted at `root_tree` is released on every
/// reachable exit. The sliced exploration runs first; its proof is sound on its own
/// ([`super::lock_slice`]). Its failure may come from a projected slot, so the exact
/// exploration then decides the verdict.
///
/// With `held_entry` (a tracked scalar lock's attribute), the exploration starts with that word
/// held by another Sim (1 rather than 0) and also proves every exit leaves it held: a tree that
/// finds a lock taken never releases it (`docs/decisions/20261208-antics-v3-2-wave6d2a-open-pack-mutex.md`).
pub(super) fn prove_interaction_lock_safety(
    model: &ObjectModel,
    root_tree: u16,
    tracked_locks: &BTreeSet<LockKey>,
    held_entry: Option<i16>,
    mode: LockProofMode,
) -> (std::result::Result<usize, LockProofFailure>, LockProofRun) {
    if mode == LockProofMode::Exact {
        let (result, states, _) =
            explore_lock_states(model, root_tree, tracked_locks, held_entry, None);
        let run = LockProofRun {
            sliced_states: states,
            full_states: Some(states),
            proved_by_slice: false,
        };
        return (result, run);
    }
    let relevance = compute_lock_relevance(model, root_tree, tracked_locks);
    let (sliced, sliced_states, _) = explore_lock_states(
        model,
        root_tree,
        tracked_locks,
        held_entry,
        Some(&relevance),
    );
    let proved_by_slice = sliced.is_ok();
    let mut run = LockProofRun {
        sliced_states,
        full_states: None,
        proved_by_slice,
    };
    // Unit tests cross-check every sliced proof against the exact exploration: the exact
    // exploration must find neither a leak nor a reachable instruction it cannot model (every
    // `Inconclusive` but the state limit) that the slice proved absent. A leak the exact
    // exploration finds only after its loop widening dropped a constant is exempt: the widening
    // counts visits per node, so the exact exploration, with more states per node, can widen a
    // counter the sliced one keeps, and report a path the VM never takes.
    #[cfg(test)]
    if proved_by_slice && mode == LockProofMode::Sliced {
        let (exact, _, widened) =
            explore_lock_states(model, root_tree, tracked_locks, held_entry, None);
        let only_state_limit = matches!(
            &exact,
            Err(LockProofFailure::Inconclusive { reason, .. })
                if reason.starts_with("exceeded symbolic state limit")
        );
        let widened_leak = widened
            && matches!(
                exact,
                Err(LockProofFailure::Leak { .. } | LockProofFailure::ForeignRelease { .. })
            );
        assert!(
            exact.is_ok() || only_state_limit || widened_leak,
            "slice proved tree #{root_tree} the exact exploration refutes: {exact:?}"
        );
    }
    if mode == LockProofMode::SlicedOnly || (proved_by_slice && mode == LockProofMode::Sliced) {
        return (sliced, run);
    }
    let (full, full_states, _) =
        explore_lock_states(model, root_tree, tracked_locks, held_entry, None);
    run.full_states = Some(full_states);
    (if proved_by_slice { sliced } else { full }, run)
}

/// Which edge of an instruction a [`Step`] took.
#[derive(Debug, Clone, Copy)]
enum Edge {
    True,
    False,
    Trap,
}

impl std::fmt::Display for Edge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::True => "true",
            Self::False => "false",
            Self::Trap => "trap",
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum StepKind {
    Expr(u8, Edge),
    Cond(u8, Edge),
    NamedNoMatch,
    NamedEmpty(u16),
    NamedEnter(u16, u8),
    CallEmpty(u16),
    Enter(u16, u8),
    Prim(u16, Edge),
}

/// One step of an exploration path, formatted only when a failure reports its trace.
#[derive(Debug, Clone, Copy)]
struct Step {
    tree: u16,
    pc: u8,
    kind: StepKind,
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tree#{}@n{}:", self.tree, self.pc)?;
        match self.kind {
            StepKind::Expr(op, e) => write!(f, "expr(op={op})->{e}"),
            StepKind::Cond(op, e) => write!(f, "cond(op={op})->{e}"),
            StepKind::NamedNoMatch => f.write_str("run_tree_by_name(nomatch)->false"),
            StepKind::NamedEmpty(c) => write!(f, "run_tree_by_name#{c}(empty)->true"),
            StepKind::NamedEnter(c, p) => write!(f, "run_tree_by_name#{c}@{p}"),
            StepKind::CallEmpty(c) => write!(f, "call#{c}(empty)->true"),
            StepKind::Enter(c, p) => write!(f, "enter#{c}@{p}"),
            StepKind::Prim(op, e) => write!(f, "prim({op})->{e}"),
        }
    }
}

/// The exploration's visited set, work queue and path arena (each queued state points at the
/// step that reached it, so a path is rebuilt only when a failure reports it).
struct Frontier<'r> {
    visited: BTreeSet<LockState>,
    queue: VecDeque<(LockState, Option<usize>)>,
    trail: Vec<(Option<usize>, Step)>,
    relevance: Option<&'r LockRelevance>,
    /// The attribute of the lock held by another Sim at entry, which every exit must leave held.
    held_entry: Option<i16>,
    /// Whether the loop widening turned some local's constant into `Unknown`.
    widened: bool,
}

impl Frontier<'_> {
    fn trace(&self, mut at: Option<usize>) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(i) = at {
            let (parent, step) = self.trail[i];
            out.push(step.to_string());
            at = parent;
        }
        out.reverse();
        out
    }

    fn trace_with(&self, at: Option<usize>, step: Step) -> Vec<String> {
        let mut out = self.trace(at);
        out.push(step.to_string());
        out
    }

    /// Projects `state` onto the slice (if any) and queues it unless already visited.
    fn push(&mut self, mut state: LockState, from: Option<usize>, step: Step) {
        if let Some(r) = self.relevance {
            r.project(&mut state);
        }
        if !self.visited.contains(&state) {
            self.trail.push((from, step));
            self.visited.insert(state.clone());
            self.queue.push_back((state, Some(self.trail.len() - 1)));
        }
    }
}

/// Explores the interaction's symbolic states, projecting every stored state onto `relevance`
/// when given. Returns the verdict and the number of states visited.
/// One exploration's verdict, the number of states it stored, and whether its loop widening
/// lost a local's constant.
type Exploration = (std::result::Result<usize, LockProofFailure>, usize, bool);

fn explore_lock_states(
    model: &ObjectModel,
    root_tree: u16,
    tracked_locks: &BTreeSet<LockKey>,
    held_entry: Option<i16>,
    relevance: Option<&LockRelevance>,
) -> Exploration {
    let mut frontier = Frontier {
        visited: BTreeSet::new(),
        queue: VecDeque::new(),
        trail: Vec::new(),
        relevance,
        held_entry,
        widened: false,
    };
    let result = explore_into(model, root_tree, tracked_locks, &mut frontier);
    (result, frontier.visited.len(), frontier.widened)
}

fn explore_into(
    model: &ObjectModel,
    root_tree: u16,
    tracked_locks: &BTreeSet<LockKey>,
    frontier: &mut Frontier<'_>,
) -> std::result::Result<usize, LockProofFailure> {
    let Some((_, root_bhav)) = model.behaviors.get(&root_tree) else {
        return Ok(0);
    };
    if root_bhav.instructions.is_empty() {
        return Ok(tracked_locks.len());
    }

    // Every tracked lock starts free, except the word another Sim holds at entry: that one is
    // some non-zero holder (any `Mutex<T>` value), whatever bit views of it are also tracked.
    let mut initial_attrs = BTreeMap::new();
    for &lock in tracked_locks {
        match lock {
            LockKey::Scalar(a) if frontier.held_entry == Some(a) => {}
            LockKey::Scalar(a) => {
                initial_attrs.insert(a, LockVal::Concrete(0));
            }
            LockKey::Bit(a, _) if frontier.held_entry == Some(a) => {}
            LockKey::Bit(a, b) => {
                let cur = initial_attrs.get(&a).copied().unwrap_or(LockVal::Unknown);
                initial_attrs.insert(a, cur.with_flag_clear(b));
            }
        }
    }
    if let Some(a) = frontier.held_entry {
        initial_attrs.insert(a, LockVal::NonZero);
    }

    let mut init_state = LockState {
        frames: vec![SymFrame {
            tree_id: root_tree,
            pc: 0,
            stack_obj: SymWord::InitialTarget,
            params: vec![SymWord::Unknown; bhav_param_limit(root_bhav).max(4)],
            // Frame locals can inherit nonzero values from prior frames (`interpreter.rs:1210`).
            locals: vec![SymWord::Unknown; bhav_local_limit(root_bhav)],
            saved_caller_temps: None,
            synchronous: false,
        }],
        temps: [SymWord::Unknown; 8],
        target_attrs: initial_attrs,
        acquired: BTreeSet::new(),
    };
    if let Some(r) = frontier.relevance {
        r.project(&mut init_state);
    }
    frontier.visited.insert(init_state.clone());
    frontier.queue.push_back((init_state, None));

    // Track per-node visit counts so counter-increment loops widen cleanly instead of exploding.
    let mut pc_visits: BTreeMap<(u16, u8), usize> = BTreeMap::new();

    while let Some((state, cur_trail)) = frontier.queue.pop_front() {
        if frontier.visited.len() > MAX_EXPLORED_STATES {
            return Err(LockProofFailure::Inconclusive {
                reason: format!("exceeded symbolic state limit ({MAX_EXPLORED_STATES})"),
                trace: frontier.trace(cur_trail),
            });
        }
        let frame = state.frames.last().expect("frame stack non-empty");
        let cur_tree = frame.tree_id;
        let cur_pc = frame.pc;
        let Some((_, bhav)) = model.behaviors.get(&cur_tree) else {
            continue;
        };
        let Some(ins) = bhav.instructions.get(usize::from(cur_pc)) else {
            continue;
        };

        let visits = pc_visits.entry((cur_tree, cur_pc)).or_insert(0);
        *visits += 1;
        let widen_counters = *visits > 12;

        // Helper to push a successor state (handling return from nested calls & terminal checks).
        let at = |kind: StepKind| Step {
            tree: cur_tree,
            pc: cur_pc,
            kind,
        };
        let advance = |mut next_state: LockState,
                       target: u8,
                       step: Step,
                       frontier: &mut Frontier<'_>|
         -> std::result::Result<(), LockProofFailure> {
            if widen_counters {
                // Abstract loop-varying locals (except those holding InitialTarget or small bit flags)
                // so symbolic loop exploration converges quickly without losing lock/target precision.
                if let Some(top) = next_state.frames.last_mut() {
                    for loc in &mut top.locals {
                        if matches!(*loc, SymWord::Const(v) if !(1..=16).contains(&v)) {
                            *loc = SymWord::Unknown;
                            frontier.widened = true;
                        }
                    }
                }
            }

            let mut cur_target = target;
            loop {
                match cur_target {
                    TARGET_TRUE | TARGET_FALSE | TARGET_ERROR => {
                        let exit_label = match cur_target {
                            TARGET_TRUE => "return true",
                            TARGET_FALSE => "return false",
                            _ => "error",
                        };
                        let popped = next_state.frames.pop();
                        // Returning from `Run Tree By Name` mode 1 (which runs on the target's
                        // thread with target's temps, `named_tree.rs:102`): join saved caller
                        // temps with callee temps so distinct caller/target never falsely inherits
                        // callee temp writes, while same-thread aliasing is also preserved.
                        if let Some(saved) = popped.and_then(|f| f.saved_caller_temps) {
                            for (slot, orig) in next_state.temps.iter_mut().zip(saved) {
                                if *slot != orig {
                                    *slot = SymWord::Unknown;
                                }
                            }
                        }
                        if next_state.frames.is_empty() {
                            // Top-level interaction exited: check EVERY acquired tracked lock!
                            for &lock in &next_state.acquired {
                                if !tracked_locks.contains(&lock) {
                                    continue;
                                }
                                let released = match lock {
                                    LockKey::Scalar(a) => next_state
                                        .target_attrs
                                        .get(&a)
                                        .copied()
                                        .unwrap_or(LockVal::Unknown)
                                        .is_released_scalar(),
                                    LockKey::Bit(a, b) => next_state
                                        .target_attrs
                                        .get(&a)
                                        .copied()
                                        .unwrap_or(LockVal::Unknown)
                                        .is_released_bit(b),
                                };
                                if !released {
                                    return Err(LockProofFailure::Leak {
                                        lock,
                                        exit_label,
                                        trace: frontier.trace_with(cur_trail, step),
                                    });
                                }
                            }
                            // A lock another Sim held at entry is still held: this tree never
                            // took it, so it must not release it.
                            if let Some(a) = frontier.held_entry
                                && !next_state
                                    .target_attrs
                                    .get(&a)
                                    .is_some_and(|v| v.is_held_scalar())
                            {
                                return Err(LockProofFailure::ForeignRelease {
                                    lock: LockKey::Scalar(a),
                                    exit_label,
                                    trace: frontier.trace_with(cur_trail, step),
                                });
                            }
                            return Ok(());
                        }
                        // Return to caller frame along on_true / on_false / error.
                        let caller = next_state.frames.last().expect("caller frame");
                        let caller_ins = &model.behaviors[&caller.tree_id].1.instructions
                            [usize::from(caller.pc)];
                        cur_target = match cur_target {
                            TARGET_TRUE => caller_ins.on_true,
                            TARGET_FALSE => caller_ins.on_false,
                            _ => TARGET_ERROR,
                        };
                    }
                    node => {
                        next_state.frames.last_mut().expect("frame").pc = node;
                        frontier.push(next_state, cur_trail, step);
                        return Ok(());
                    }
                }
            }
        };

        let ops = &ins.operands;
        let held_entry = frontier.held_entry;
        let mark_attr_unknown_acquired = |next: &mut LockState, attr_idx: i16| {
            next.target_attrs.insert(attr_idx, LockVal::Unknown);
            for &lock in tracked_locks {
                match lock {
                    LockKey::Scalar(a) | LockKey::Bit(a, _) if a == attr_idx => {
                        next.acquired.insert(lock);
                    }
                    _ => {}
                }
            }
        };
        let mark_all_tracked_unknown_acquired = |next: &mut LockState| {
            let attrs: Vec<i16> = tracked_locks
                .iter()
                .map(|k| match *k {
                    LockKey::Scalar(a) | LockKey::Bit(a, _) => a,
                })
                .collect();
            for a in attrs {
                mark_attr_unknown_acquired(next, a);
            }
        };
        let apply_unknown_write = |next: &mut LockState, scope: u8, idx: i16| {
            let cur_stack_obj = next.frames.last().expect("frame").stack_obj;
            let may_alias_initial = cur_stack_obj.may_alias_initial_target();
            if scope == 1 {
                if may_alias_initial {
                    mark_attr_unknown_acquired(next, idx);
                }
            } else if scope == 22 {
                if may_alias_initial {
                    match next
                        .frames
                        .last()
                        .expect("frame")
                        .params
                        .get(idx as usize)
                        .copied()
                    {
                        Some(SymWord::Const(a)) => mark_attr_unknown_acquired(next, a),
                        _ => mark_all_tracked_unknown_acquired(next),
                    }
                }
            } else {
                write_sym_operand(next, scope, idx, SymWord::Unknown);
            }
        };

        match ins.opcode {
            2 => {
                let lhs_idx = word_i16(ops, 0);
                let rhs_idx = word_i16(ops, 2);
                let op = ops[5];
                let lhs_scope = ops[6];
                let rhs_scope = ops[7];
                let lhs_val = eval_sym_operand(model, &state, lhs_scope, lhs_idx);
                let rhs_val = eval_sym_operand(model, &state, rhs_scope, rhs_idx);

                // Model potential trap edges (div/mod by unproved/zero, invalid flag bit, negative sqrt)
                // so a trap while holding a lock is caught as a Leak on error exit!
                let may_trap = match op {
                    7 | 12 => !matches!(rhs_val, SymWord::Const(r) if r != 0),
                    8..=10 => !matches!(rhs_val, SymWord::Const(b) if (0..=16).contains(&b)),
                    20 => !matches!(rhs_val, SymWord::Const(v) if v >= 0),
                    _ => !is_valid_memory_scope(lhs_scope) || !is_valid_memory_scope(rhs_scope),
                };
                if may_trap {
                    advance(
                        state.clone(),
                        TARGET_ERROR,
                        at(StepKind::Expr(op, Edge::Trap)),
                        frontier,
                    )?;
                }

                let is_assign = matches!(op, 3..=7 | 9 | 10 | 12 | 13 | 18 | 19 | 20);
                if is_assign {
                    let mut next = state.clone();
                    let cur_stack_obj = next.frames.last().expect("frame").stack_obj;
                    let on_initial_target = cur_stack_obj == SymWord::InitialTarget;
                    let may_alias_initial = cur_stack_obj.may_alias_initial_target();

                    // Resolve direct `stack.attr[lhs_idx]` (scope 1) or indirect `stack.attr[param[lhs_idx]]` (scope 22).
                    let resolved_target_attr = if may_alias_initial && lhs_scope == 1 {
                        Some(Some(lhs_idx))
                    } else if may_alias_initial && lhs_scope == 22 {
                        match next
                            .frames
                            .last()
                            .expect("frame")
                            .params
                            .get(lhs_idx as usize)
                            .copied()
                        {
                            Some(SymWord::Const(a)) => Some(Some(a)),
                            _ => Some(None), // unknown target attribute index -> aliases all tracked attrs!
                        }
                    } else {
                        None
                    };

                    if let Some(maybe_attr) = resolved_target_attr {
                        if on_initial_target {
                            if let Some(attr_idx) = maybe_attr {
                                match op {
                                    5 => {
                                        if let SymWord::Const(v) = rhs_val {
                                            next.target_attrs
                                                .insert(attr_idx, LockVal::Concrete(v));
                                            if v != 0
                                                && tracked_locks
                                                    .contains(&LockKey::Scalar(attr_idx))
                                            {
                                                next.acquired.insert(LockKey::Scalar(attr_idx));
                                            }
                                        } else {
                                            mark_attr_unknown_acquired(&mut next, attr_idx);
                                        }
                                    }
                                    9 => {
                                        if let SymWord::Const(b) = rhs_val
                                            && (1..=16).contains(&b)
                                        {
                                            let b = b as u8;
                                            let cur = next
                                                .target_attrs
                                                .get(&attr_idx)
                                                .copied()
                                                .unwrap_or(LockVal::Unknown);
                                            next.target_attrs
                                                .insert(attr_idx, cur.with_flag_set(b));
                                            if tracked_locks.contains(&LockKey::Bit(attr_idx, b)) {
                                                next.acquired.insert(LockKey::Bit(attr_idx, b));
                                            }
                                        } else {
                                            mark_attr_unknown_acquired(&mut next, attr_idx);
                                        }
                                    }
                                    10 => {
                                        if let SymWord::Const(b) = rhs_val
                                            && (1..=16).contains(&b)
                                        {
                                            let b = b as u8;
                                            let cur = next
                                                .target_attrs
                                                .get(&attr_idx)
                                                .copied()
                                                .unwrap_or(LockVal::Unknown);
                                            next.target_attrs
                                                .insert(attr_idx, cur.with_flag_clear(b));
                                        } else {
                                            mark_attr_unknown_acquired(&mut next, attr_idx);
                                        }
                                    }
                                    _ => {
                                        mark_attr_unknown_acquired(&mut next, attr_idx);
                                    }
                                }
                            } else {
                                // Indirect write to unknown `stack.attr[?]` can alias any tracked attribute.
                                mark_all_tracked_unknown_acquired(&mut next);
                            }
                        } else {
                            // `stack_obj` is `Unknown` and may alias `InitialTarget`:
                            // never credit a release (might be a different object), but any write
                            // that can set a nonzero value/bit conservatively marks acquired!
                            let definitely_clearing =
                                (op == 5 && rhs_val == SymWord::Const(0)) || op == 10;
                            if !definitely_clearing {
                                if let Some(attr_idx) = maybe_attr {
                                    mark_attr_unknown_acquired(&mut next, attr_idx);
                                } else {
                                    mark_all_tracked_unknown_acquired(&mut next);
                                }
                            } else if let Some(a) = held_entry
                                && maybe_attr.is_none_or(|attr_idx| attr_idx == a)
                            {
                                // A clear that may land on the target can release the lock
                                // another Sim holds: it is no longer surely held.
                                next.target_attrs.insert(a, LockVal::Unknown);
                            }
                        }
                    } else {
                        let new_val = eval_expr_assign(lhs_val, op, rhs_val);
                        write_sym_operand(&mut next, lhs_scope, lhs_idx, new_val);
                    }

                    advance(
                        next,
                        ins.on_true,
                        at(StepKind::Expr(op, Edge::True)),
                        frontier,
                    )?;
                } else {
                    // Comparison (or inc_lt / dec_gt).
                    let mut next = state.clone();
                    let mut pre_lhs = lhs_val;
                    if matches!(op, 11 | 17) {
                        let updated = match lhs_val {
                            SymWord::Const(v) => {
                                SymWord::Const(v.wrapping_add(if op == 11 { 1 } else { -1 }))
                            }
                            _ => SymWord::Unknown,
                        };
                        pre_lhs = updated;
                        if matches!(lhs_scope, 1 | 22) {
                            apply_unknown_write(&mut next, lhs_scope, lhs_idx);
                        } else {
                            write_sym_operand(&mut next, lhs_scope, lhs_idx, updated);
                        }
                    }
                    // A word known only to be non-zero (a lock another Sim holds) decides its
                    // own zero tests.
                    let nonzero_test = matches!(op, 2 | 16)
                        && rhs_val == SymWord::Const(0)
                        && attr_surely_held(&state, lhs_scope, lhs_idx);
                    let known_truth = match (pre_lhs, rhs_val) {
                        _ if nonzero_test => Some(op == 16),
                        (SymWord::Const(l), SymWord::Const(r)) => eval_expr_compare(l, op, r),
                        (SymWord::InitialTarget, SymWord::InitialTarget) if op == 2 => Some(true),
                        (SymWord::InitialTarget, SymWord::InitialTarget) if op == 16 => Some(false),
                        (SymWord::InitialTarget, SymWord::OtherObject)
                        | (SymWord::OtherObject, SymWord::InitialTarget)
                            if op == 2 =>
                        {
                            Some(false)
                        }
                        (SymWord::InitialTarget, SymWord::OtherObject)
                        | (SymWord::OtherObject, SymWord::InitialTarget)
                            if op == 16 =>
                        {
                            Some(true)
                        }
                        _ => None,
                    };
                    // Path-sensitive refinement for `x == InitialTarget` / `x != InitialTarget`
                    // where `x` is a tracked variable (temp, param, stack_obj, or local):
                    // e.g. multi-tile `for part in self.parts()` checks `if part == __self_obj { break; }`
                    // so the fallthrough branch proves `part` is `OtherObject` (distinct from `InitialTarget`).
                    let refine_target = if matches!(op, 2 | 16) {
                        if rhs_val == SymWord::InitialTarget
                            && matches!(lhs_scope, 8 | 9 | 10 | 25)
                            && pre_lhs == SymWord::Unknown
                        {
                            Some((lhs_scope, lhs_idx))
                        } else if pre_lhs == SymWord::InitialTarget
                            && matches!(rhs_scope, 8 | 9 | 10 | 25)
                            && rhs_val == SymWord::Unknown
                        {
                            Some((rhs_scope, rhs_idx))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if known_truth != Some(false) {
                        let mut true_state = next.clone();
                        if let Some((r_scope, r_idx)) = refine_target {
                            let refined = if op == 2 {
                                SymWord::InitialTarget
                            } else {
                                SymWord::OtherObject
                            };
                            write_sym_operand(&mut true_state, r_scope, r_idx, refined);
                        }
                        advance(
                            true_state,
                            ins.on_true,
                            at(StepKind::Cond(op, Edge::True)),
                            frontier,
                        )?;
                    }
                    if known_truth != Some(true) {
                        let mut false_state = next;
                        if let Some((r_scope, r_idx)) = refine_target {
                            let refined = if op == 2 {
                                SymWord::OtherObject
                            } else {
                                SymWord::InitialTarget
                            };
                            write_sym_operand(&mut false_state, r_scope, r_idx, refined);
                        }
                        advance(
                            false_state,
                            ins.on_false,
                            at(StepKind::Cond(op, Edge::False)),
                            frontier,
                        )?;
                    }
                }
            }
            28 => {
                // Run Tree By Name (`named_tree.rs:57`): resolve private callee if target is
                // `InitialTarget` and name lives in local `STR# 303`; otherwise `Inconclusive`.
                let cur_stack_obj = state.frames.last().expect("frame").stack_obj;
                if cur_stack_obj != SymWord::InitialTarget {
                    return Err(LockProofFailure::Inconclusive {
                        reason: format!(
                            "reachable Run Tree By Name at tree#{cur_tree}@n{cur_pc} targets non-initial stack object"
                        ),
                        trace: frontier.trace(cur_trail),
                    });
                }
                match resolve_named_tree_local(model, ops) {
                    NamedTreeResolution::NoMatchFalse => {
                        advance(state, ins.on_false, at(StepKind::NamedNoMatch), frontier)?;
                    }
                    NamedTreeResolution::Private(callee_id)
                        if ops[5] == 1 && may_depend_on_identity(model, callee_id, 0) =>
                    {
                        // Mode 1 runs the tree as the target (`named_tree.rs:134`), so its
                        // own attributes are the target's, which the frames here do not map,
                        // and the target need not be a person.
                        return Err(LockProofFailure::Inconclusive {
                            reason: format!(
                                "reachable Run Tree By Name at tree#{cur_tree}@n{cur_pc} runs \
                                 BHAV #{callee_id} as the target, and it may write its own \
                                 attributes or depend on who runs it"
                            ),
                            trace: frontier.trace(cur_trail),
                        });
                    }
                    NamedTreeResolution::Private(callee_id) => {
                        if state.frames.len() >= 8 {
                            return Err(LockProofFailure::Inconclusive {
                                reason: format!(
                                    "exceeded call depth limit (8) calling named BHAV #{callee_id}"
                                ),
                                trace: frontier.trace(cur_trail),
                            });
                        }
                        let callee = &model.behaviors[&callee_id].1;
                        if callee.instructions.is_empty() {
                            advance(
                                state,
                                ins.on_true,
                                at(StepKind::NamedEmpty(callee_id)),
                                frontier,
                            )?;
                        } else {
                            // Mode 1 runs on target's thread with target's own temps (unknown),
                            // preserving caller's temps on return; modes 0 & 1 are synchronous.
                            let is_mode_1 = ops[5] == 1;
                            let is_sync = ops[5] == 0
                                || is_mode_1
                                || state.frames.last().expect("frame").synchronous;
                            let mut params = if is_mode_1 {
                                vec![SymWord::Unknown; 8]
                            } else {
                                state.temps.to_vec()
                            };
                            let needed = bhav_param_limit(callee).max(4);
                            if params.len() < needed {
                                params.resize(needed, SymWord::Const(0));
                            }
                            let entry_pcs: Vec<u8> = if callee.kind == 4 {
                                (0..callee.instructions.len())
                                    .filter_map(|p| u8::try_from(p).ok())
                                    .collect()
                            } else {
                                vec![0]
                            };
                            for entry_pc in entry_pcs {
                                let mut next = state.clone();
                                let saved_caller_temps = if is_mode_1 {
                                    let saved = next.temps;
                                    next.temps = [SymWord::Unknown; 8];
                                    Some(saved)
                                } else {
                                    None
                                };
                                next.frames.push(SymFrame {
                                    tree_id: callee_id,
                                    pc: entry_pc,
                                    stack_obj: cur_stack_obj,
                                    params: params.clone(),
                                    locals: vec![SymWord::Unknown; bhav_local_limit(callee)],
                                    saved_caller_temps,
                                    synchronous: is_sync,
                                });
                                frontier.push(
                                    next,
                                    cur_trail,
                                    at(StepKind::NamedEnter(callee_id, entry_pc)),
                                );
                            }
                        }
                    }
                    NamedTreeResolution::Unresolved(why) => {
                        return Err(LockProofFailure::Inconclusive {
                            reason: format!(
                                "reachable Run Tree By Name at tree#{cur_tree}@n{cur_pc}: {why}"
                            ),
                            trace: frontier.trace(cur_trail),
                        });
                    }
                }
            }
            20 => {
                // Run Functional Tree (`run_functional_tree.rs`): the target's callback tree
                // runs as a call on this thread, with the temps as its arguments.
                let caller_frame = state.frames.last().expect("frame");
                if caller_frame.stack_obj != SymWord::InitialTarget {
                    // A missing stack object fails natively (0x15). A literal ID may name no
                    // object; an object the tree found or was given is taken to exist, as
                    // the prover has no record of which objects do (the ADR's assumptions).
                    if matches!(caller_frame.stack_obj, SymWord::Const(_)) {
                        advance(
                            state.clone(),
                            TARGET_ERROR,
                            at(StepKind::Prim(ins.opcode, Edge::Trap)),
                            frontier,
                        )?;
                    }
                    // Another object's tree is foreign code, as a global call is: it may
                    // return either way, and is taken not to fail or touch the lock words.
                    // It runs on this thread, so it may change the temps.
                    let mut foreign = state.clone();
                    foreign.temps = [SymWord::Unknown; 8];
                    advance(
                        foreign.clone(),
                        ins.on_true,
                        at(StepKind::Prim(ins.opcode, Edge::True)),
                        frontier,
                    )?;
                    advance(
                        foreign,
                        ins.on_false,
                        at(StepKind::Prim(ins.opcode, Edge::False)),
                        frontier,
                    )?;
                    // A stack object that may be the initial one may also run its own tree.
                    if !caller_frame.stack_obj.may_alias_initial_target() {
                        continue;
                    }
                }
                match resolve_functional_tree(model, ops) {
                    NamedTreeResolution::NoMatchFalse => {
                        advance(state, ins.on_false, at(StepKind::NamedNoMatch), frontier)?;
                    }
                    NamedTreeResolution::Private(callee_id) => {
                        if state.frames.len() >= 8 {
                            return Err(LockProofFailure::Inconclusive {
                                reason: format!(
                                    "exceeded call depth limit (8) calling functional BHAV #{callee_id}"
                                ),
                                trace: frontier.trace(cur_trail),
                            });
                        }
                        let callee = &model.behaviors[&callee_id].1;
                        let caller_stack_obj = caller_frame.stack_obj;
                        let caller_sync = caller_frame.synchronous;
                        // The callee's frame takes exactly its declared arguments from the
                        // temps (`frames.rs:145`); more than 8 is a port refusal.
                        let mut params = state.temps.to_vec();
                        params.resize(bhav_param_limit(callee), SymWord::Unknown);
                        let entry_pcs: Vec<u8> = if callee.kind == 4 {
                            (0..callee.instructions.len())
                                .filter_map(|p| u8::try_from(p).ok())
                                .collect()
                        } else {
                            vec![0]
                        };
                        for entry_pc in entry_pcs {
                            let mut next = state.clone();
                            next.frames.push(SymFrame {
                                tree_id: callee_id,
                                pc: entry_pc,
                                stack_obj: caller_stack_obj,
                                params: params.clone(),
                                locals: vec![SymWord::Unknown; bhav_local_limit(callee)],
                                saved_caller_temps: None,
                                synchronous: caller_sync,
                            });
                            frontier.push(
                                next,
                                cur_trail,
                                at(StepKind::Enter(callee_id, entry_pc)),
                            );
                        }
                    }
                    NamedTreeResolution::Unresolved(why) => {
                        return Err(LockProofFailure::Inconclusive {
                            reason: format!(
                                "reachable Run Functional Tree at tree#{cur_tree}@n{cur_pc}: {why}"
                            ),
                            trace: frontier.trace(cur_trail),
                        });
                    }
                }
            }
            3 | 30 | 47 => {
                let name = match ins.opcode {
                    3 => "Find Best Interaction",
                    30 => "Gosub Found Action",
                    _ => "Reach",
                };
                return Err(LockProofFailure::Inconclusive {
                    reason: format!(
                        "reachable {name} at tree#{cur_tree}@n{cur_pc} can invoke dynamic trees"
                    ),
                    trace: frontier.trace(cur_trail),
                });
            }
            opcode if (4096..=8191).contains(&opcode) && model.behaviors.contains_key(&opcode) => {
                if state.frames.len() >= 8 {
                    return Err(LockProofFailure::Inconclusive {
                        reason: format!(
                            "exceeded call depth limit (8) calling private BHAV #{opcode}"
                        ),
                        trace: frontier.trace(cur_trail),
                    });
                } else {
                    let callee = &model.behaviors[&opcode].1;
                    if callee.instructions.is_empty() {
                        advance(
                            state,
                            ins.on_true,
                            at(StepKind::CallEmpty(opcode)),
                            frontier,
                        )?;
                    } else {
                        let caller_frame = state.frames.last().expect("frame");
                        let caller_stack_obj = caller_frame.stack_obj;
                        let caller_sync = caller_frame.synchronous;
                        let argc = bhav_param_limit(callee);
                        let needed = argc.max(4);
                        let mut params = if *ops == [0xFF; 8] {
                            state.temps.to_vec()
                        } else if needed <= 4 {
                            (0..4)
                                .map(|i| SymWord::Const(word_i16(ops, i * 2)))
                                .collect()
                        } else {
                            let mut raw = Vec::with_capacity(needed * 2 + 12);
                            raw.extend_from_slice(ops);
                            for next_ins in bhav.instructions.iter().skip(usize::from(cur_pc) + 1) {
                                if raw.len() >= needed * 2 {
                                    break;
                                }
                                raw.extend_from_slice(&next_ins.opcode.to_le_bytes());
                                raw.push(next_ins.on_true);
                                raw.push(next_ins.on_false);
                                raw.extend_from_slice(&next_ins.operands);
                            }
                            (0..needed)
                                .map(|i| {
                                    raw.get(i * 2..i * 2 + 2)
                                        .map(|b| SymWord::Const(i16::from_le_bytes([b[0], b[1]])))
                                        .unwrap_or(SymWord::Unknown)
                                })
                                .collect()
                        };
                        // The callee's frame holds exactly its declared arguments
                        // (`frames.rs:145`), so a parameter past them fails to read.
                        params.resize(argc, SymWord::Const(0));
                        // Kind-4 indexed trees can enter at any instruction index selected by
                        // param[0] (`interpreter.rs:1609`), so explore every valid entry PC.
                        let entry_pcs: Vec<u8> = if callee.kind == 4 {
                            (0..callee.instructions.len())
                                .filter_map(|p| u8::try_from(p).ok())
                                .collect()
                        } else {
                            vec![0]
                        };
                        for entry_pc in entry_pcs {
                            let mut next = state.clone();
                            next.frames.push(SymFrame {
                                tree_id: opcode,
                                pc: entry_pc,
                                stack_obj: caller_stack_obj,
                                params: params.clone(),
                                // Frame locals can inherit nonzero values from prior frames.
                                locals: vec![SymWord::Unknown; bhav_local_limit(callee)],
                                saved_caller_temps: None,
                                synchronous: caller_sync,
                            });
                            frontier.push(next, cur_trail, at(StepKind::Enter(opcode, entry_pc)));
                        }
                    }
                }
            }
            _ => {
                // Model potential trap exits so a fault between acquiring and releasing a lock
                // is caught as a Leak even when `is_always_true_instruction` holds (no false branch).
                if primitive_may_trap_in_lock_prover(model, &state, ins) {
                    advance(
                        state.clone(),
                        TARGET_ERROR,
                        at(StepKind::Prim(ins.opcode, Edge::Trap)),
                        frontier,
                    )?;
                }

                // World-interacting primitive: compute branch-specific mutations cleanly so
                // false branches never inherit true-only stack_obj/destination mutations.
                let mut next_true = state.clone();
                let mut next_false = state.clone();
                match ins.opcode {
                    0 => {
                        // Sleep zeroes its param slot.
                        let p = word_i16(ops, 0);
                        write_sym_operand(&mut next_true, 9, p, SymWord::Const(0));
                        write_sym_operand(&mut next_false, 9, p, SymWord::Const(0));
                    }
                    19 => {
                        // MakeNewCharacter (19) overwrites `stack_obj` on `true` (`make_character.rs:30`).
                        write_sym_operand(&mut next_true, 10, 0, SymWord::Unknown);
                    }
                    8 => {
                        let dst_idx = word_i16(ops, 0);
                        let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                        if dst_scope <= 255 {
                            apply_unknown_write(&mut next_true, dst_scope as u8, dst_idx);
                            apply_unknown_write(&mut next_false, dst_scope as u8, dst_idx);
                        }
                    }
                    11 => {
                        // GetDistanceTo writes distance into `temps[word(ops, 0)]` (`distance.rs:68`).
                        if let Ok(t) = usize::try_from(word_i16(ops, 0))
                            && t < 8
                        {
                            next_true.temps[t] = SymWord::Unknown;
                        }
                    }
                    12 => {
                        // GetDirectionTo writes direction into `(word_u16(ops, 2), word_i16(ops, 0))`.
                        let dst_idx = word_i16(ops, 0);
                        let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                        if dst_scope <= 255 {
                            apply_unknown_write(&mut next_true, dst_scope as u8, dst_idx);
                        }
                    }
                    14 => {
                        // FindBestObject updates `stack_obj` ONLY on `true` (`find_best_object.rs:280`);
                        // on `false`, `stack_obj` remains unchanged.
                        // On `true`, if the search looks for a specific OBJf callback (`find_best_object.rs:128`)
                        // that none of this object's OBJf tables implement, the result cannot be `InitialTarget`.
                        let func = word_i16(ops, 0);
                        let callback = match func {
                            0 => Some(0x12usize),
                            1 => Some(0x13),
                            2 => Some(0x14),
                            3 => Some(0x15),
                            6 => Some(0x18),
                            7 => Some(0x19),
                            8 => Some(0x1a),
                            10 => Some(0x0e),
                            11 => Some(0x1c),
                            12 => Some(0x10),
                            13 => Some(0x11),
                            14 => Some(0x1d),
                            _ => None,
                        };
                        let cannot_match_self = callback.is_some_and(|cb| {
                            !model.objds.is_empty()
                                && model.objds.keys().all(|objd_id| {
                                    model.objfs.get(objd_id).is_some_and(|objf| {
                                        objf.entries.get(cb).is_none_or(|e| e.action == 0)
                                    })
                                })
                        });
                        let found_obj = if cannot_match_self {
                            SymWord::OtherObject
                        } else {
                            SymWord::Unknown
                        };
                        write_sym_operand(&mut next_true, 10, 0, found_obj);
                    }
                    17 => {
                        // IdleForInput decrements/zeroes its param slot.
                        let p = word_i16(ops, 0);
                        write_sym_operand(&mut next_true, 9, p, SymWord::Unknown);
                        write_sym_operand(&mut next_false, 9, p, SymWord::Unknown);
                    }
                    24 if ops[0] == 0 => {
                        // OldRelationship read writes `param[ops[2] as i8]` on `true` only.
                        write_sym_operand(
                            &mut next_true,
                            9,
                            i16::from(ops[2] as i8),
                            SymWord::Unknown,
                        );
                    }
                    26 if ops[2] & 4 == 0 => {
                        // Relationship read writes into `(ops[4], word_i16(ops, 6))` on `true` only
                        // (`relationship.rs:178-195`); `false` exits before writing.
                        apply_unknown_write(&mut next_true, ops[4], word_i16(ops, 6));
                    }
                    33 => {
                        // FindWorstMotives overwrites temps 0..5 (`worst_motives.rs:93`).
                        for slot in &mut next_true.temps[..5] {
                            *slot = SymWord::Unknown;
                        }
                    }
                    31 => {
                        // SetToNext writes dest (or stack_obj if bit 7 clear) on `true`;
                        // on `false`:
                        // - modes 1/3/5/7 store `0` (`set_to_next.rs:14, 188, 203`)
                        // - mode 4 stores `0` when GUID exists or keeps cursor when missing (`set_to_next.rs:230`),
                        //   so `stack_obj` becomes `Unknown` (refuses release credit while still catching acquires!)
                        // - other modes preserve the cursor.
                        let mode = ops[4];
                        let base = mode & 0x7F;
                        if mode & 0x80 != 0 {
                            let dst_scope = ops[5];
                            let dst_idx = i16::from(ops[7]);
                            apply_unknown_write(&mut next_true, dst_scope, dst_idx);
                            if matches!(base, 1 | 3 | 4 | 5 | 7) {
                                apply_unknown_write(&mut next_false, dst_scope, dst_idx);
                            }
                        } else {
                            write_sym_operand(&mut next_true, 10, 0, SymWord::Unknown);
                            if matches!(base, 1 | 3 | 5 | 7) {
                                write_sym_operand(&mut next_false, 10, 0, SymWord::Const(0));
                            } else if base == 4 {
                                write_sym_operand(&mut next_false, 10, 0, SymWord::Unknown);
                            }
                        }
                    }
                    36 => {
                        // Dialog writes result into selected temp slot.
                        let t = usize::from((ops[7] >> 4) & 7);
                        next_true.temps[t] = SymWord::Unknown;
                        next_false.temps[t] = SymWord::Unknown;
                    }
                    42 => {
                        // CreateObject replaces `stack_obj` with the newly created object ONLY on
                        // `true` (`create.rs:581`); on `false`, `stack_obj` remains unchanged.
                        write_sym_operand(&mut next_true, 10, 0, SymWord::OtherObject);
                    }
                    44 => {
                        // Animate (`animate.rs:197`): firing an animation event takes `on_false`
                        // and writes the event ID into local[ops[2]] (flag 0x20) or param[0].
                        if ops[5] & 0x20 != 0 {
                            write_sym_operand(
                                &mut next_false,
                                25,
                                i16::from(ops[2]),
                                SymWord::Unknown,
                            );
                        } else {
                            write_sym_operand(&mut next_false, 9, 0, SymWord::Unknown);
                        }
                    }
                    51 if ops[0] == 3 => {
                        // ManageInventory op 3 (`inventory.rs:219-236`): writes count then index on
                        // `true`; leaves both temps unchanged on `false`.
                        let flags = u16::from_le_bytes([ops[2], ops[3]]);
                        next_true.temps[usize::from((flags >> 5) & 3)] = SymWord::Unknown;
                        next_true.temps[usize::from((flags >> 11) & 3)] = SymWord::Unknown;
                    }
                    51 if ops[0] == 4 => {
                        // ManageInventory op 4 (`inventory.rs:238-265`): writes count then index on
                        // both branches; on `false`, writes `count = 0` then `index = -1` in VM order.
                        let flags = u16::from_le_bytes([ops[2], ops[3]]);
                        let count_t = usize::from((flags >> 5) & 3);
                        let index_t = usize::from((flags >> 11) & 3);
                        next_true.temps[count_t] = SymWord::Unknown;
                        next_true.temps[index_t] = SymWord::Unknown;
                        next_false.temps[count_t] = SymWord::Const(0);
                        next_false.temps[index_t] = SymWord::Const(-1);
                    }
                    // A global or semi-global call is foreign code: taken not to fail or to
                    // touch the lock words, but it runs on this thread and may change the
                    // temps.
                    opcode if opcode >= 256 => {
                        next_true.temps = [SymWord::Unknown; 8];
                        next_false.temps = [SymWord::Unknown; 8];
                    }
                    _ => {}
                }

                if is_always_true_instruction(ins) {
                    advance(
                        next_true,
                        ins.on_true,
                        at(StepKind::Prim(ins.opcode, Edge::True)),
                        frontier,
                    )?;
                } else {
                    advance(
                        next_true,
                        ins.on_true,
                        at(StepKind::Prim(ins.opcode, Edge::True)),
                        frontier,
                    )?;
                    advance(
                        next_false,
                        ins.on_false,
                        at(StepKind::Prim(ins.opcode, Edge::False)),
                        frontier,
                    )?;
                }
            }
        }
    }

    Ok(tracked_locks.len())
}

fn eval_expr_assign(lhs: SymWord, op: u8, rhs: SymWord) -> SymWord {
    if op == 5 {
        return rhs;
    }
    match (lhs, rhs) {
        (SymWord::Const(l), SymWord::Const(r)) => {
            let l32 = i32::from(l);
            let r32 = i32::from(r);
            let res = match op {
                3 => l32 + r32,
                4 => l32 - r32,
                6 => l32 * r32,
                7 if r32 != 0 => l32 / r32,
                9 if (0..=16).contains(&r32) => l32 | 1i32.wrapping_shl((r32 - 1) as u32),
                10 if (0..=16).contains(&r32) => l32 & !1i32.wrapping_shl((r32 - 1) as u32),
                12 if r32 != 0 => i32::from(l.wrapping_abs()) % i32::from(r.wrapping_abs()),
                13 => l32 & r32,
                18 => l32 | r32,
                19 => l32 ^ r32,
                20 if r32 >= 0 => (r32 as u32).isqrt() as i32,
                _ => return SymWord::Unknown,
            };
            SymWord::Const(res as i16)
        }
        _ => SymWord::Unknown,
    }
}

pub(super) fn eval_expr_compare(l: i16, op: u8, r: i16) -> Option<bool> {
    let l32 = i32::from(l);
    let r32 = i32::from(r);
    match op {
        0 => Some(l32 > r32),
        1 | 11 => Some(l32 < r32),
        2 => Some(l32 == r32),
        8 if (0..=16).contains(&r32) => Some(l32 & 1i32.wrapping_shl((r32 - 1) as u32) != 0),
        14 => Some(l32 >= r32),
        15 => Some(l32 <= r32),
        16 => Some(l32 != r32),
        17 => Some(l32 > r32),
        _ => None,
    }
}

/// Whether operand `scope`/`idx` reads a target word the state holds surely non-zero
/// ([`LockVal::NonZero`] or a mask with a bit surely set) without a concrete value.
fn attr_surely_held(state: &LockState, scope: u8, idx: i16) -> bool {
    let frame = state.frames.last().expect("non-empty frame stack");
    if frame.stack_obj != SymWord::InitialTarget {
        return false;
    }
    let attr = match scope {
        1 => idx,
        22 => match frame.params.get(idx as usize).copied() {
            Some(SymWord::Const(a)) => a,
            _ => return false,
        },
        _ => return false,
    };
    matches!(
        state.target_attrs.get(&attr),
        Some(LockVal::NonZero | LockVal::BitMask { .. })
    ) && state.target_attrs[&attr].is_held_scalar()
}
