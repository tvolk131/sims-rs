//! Route slots, decisive differences and whether two values can differ.

use super::*;

/// The routing slot Go To Routing Slot (opcode 45) names, as far as it decides the
/// outcome (`go_to_slot.rs:333`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RouteSlot {
    /// Slot `index` of the stack object's own definition (sources 0 and 1).
    Own(i16),
    /// The lot's global routing slot `number` (source 2).
    Global(i16),
    /// Any other source: native error 0x25 once the slot is looked up.
    NoSlot,
}

impl std::fmt::Display for RouteSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Own(i) => write!(f, "the stack object's own slot {i}"),
            Self::Global(n) => write!(f, "global routing slot {n}"),
            Self::NoSlot => write!(f, "no slot (an invalid source, native error 0x25)"),
        }
    }
}

/// The slot a Go To Routing Slot event names under witness `w`: source 0 names it by
/// the parameter `number`, whose value the event's frame snapshot holds.
fn route_slot(event: &LiveEvent, w: &Witness, interner: &Interner) -> Option<RouteSlot> {
    let EventKind::Primitive {
        opcode: 45,
        operands,
        ..
    } = &event.kind
    else {
        return None;
    };
    let number = word_i16(operands, 0);
    Some(match u16::from_le_bytes([operands[2], operands[3]]) {
        0 => {
            let val = event.frame.iter().find_map(|f| match f {
                FrameVal::Read(9, idx, Ok(val), _) if *idx == number => Some(*val),
                _ => None,
            })?;
            RouteSlot::Own(concrete(val, w, interner)?)
        }
        1 => RouteSlot::Own(number),
        2 => RouteSlot::Global(number),
        _ => RouteSlot::NoSlot,
    })
}

/// Why two Go To Routing Slot runs from the same state behave differently in some
/// world, or `None` when the checker cannot tell. Both test the same things first (a
/// person runs it, a stack object exists and stands on the lot), then look the slot up
/// (`go_to_slot.rs:313`). A stack object's definition is part of the world, and its
/// slots are an array: index `i` exists exactly when `0 <= i < len`. The lot's global
/// slots are fixed game data the checker does not know.
/// - Two different own slots, one of them at least 0: a definition with both, placed
///   apart (or, when the other is negative, with the one) routes them differently.
/// - An own slot at least 0 against a global slot or an invalid source: a definition
///   with the own slot, when the global one is missing, or without it, when it exists,
///   makes exactly one of them fail with native error 0x25.
///
/// Two global slots, or a global slot against an invalid source, depend on the fixed
/// table, so they are not decisive.
fn route_slots_differ(a: RouteSlot, b: RouteSlot) -> bool {
    match (a, b) {
        (RouteSlot::Own(x), RouteSlot::Own(y)) => x != y && x.max(y) >= 0,
        (RouteSlot::Own(x), RouteSlot::Global(_) | RouteSlot::NoSlot)
        | (RouteSlot::Global(_) | RouteSlot::NoSlot, RouteSlot::Own(x)) => x >= 0,
        _ => false,
    }
}

/// Whether a path reached its last event with no event before it, from the entry (not a
/// cut), and with no condition on an event's outcome. Then the world (the running object,
/// its stack object, the stack object's definition and position) is whatever the entry
/// had, and the witness's literal bounds are all the path needs, so the world a decisive
/// difference picks is one the trees can meet. Any earlier event could rule that world
/// out: a write can set the stack object to an ID no object has (`stack_obj := -1`; in
/// behavioral mode a tracked cell, which [`decisive_difference`] checks separately), and
/// an opaque read may fault in every world (`global[-1]`, `memory.rs:103`), which
/// [`satisfies`] cannot check because it skips outcome atoms.
fn reached_without_events(parent: u32, cond: &[(Atom, bool)]) -> bool {
    parent == 0
        && !cond
            .iter()
            .any(|(atom, _)| matches!(atom, Atom::Outcome(_)))
}

/// A difference both trees definitely reach: their first primitive (or call), after the
/// same history, from the same state, with operands that make the VM behave differently
/// in some world. Used where the full comparison cannot decide (a loop the checker
/// cannot close, a difference after a primitive), so a wrong operand on a primitive
/// both trees run is still reported.
///
/// Every path ends at its first primitive event, and only paths with no event before it
/// count ([`reached_without_events`]): nothing earlier might fail, never return the way
/// the path needs, or pin the world. The paths' joint condition must hold for a concrete
/// witness on its literal bounds. Only primitives whose operand
/// semantics are modeled here count ([`route_slots_differ`]); the VM replay never runs
/// primitives, so the counterexample says it is not replayed.
pub(super) fn decisive_difference(
    xa: &Explorer,
    xb: &Explorer,
    interner: &mut Interner,
    entry_param: Option<(i16, bool)>,
    args: usize,
    in_domain: &dyn Fn(&Witness) -> bool,
) -> Option<(Vec<TraceStep>, String)> {
    let (paths_a, _) = xa.explore(interner).ok()?;
    let (paths_b, _) = xb.explore(interner).ok()?;
    let last_event = |p: &PathSummary| match interner.prefix_nodes[p.out.prefix as usize] {
        PrefixNode::Event(parent, ref event) => Some((parent, event.clone())),
        _ => None,
    };
    for pa in &paths_a {
        let Some((parent_a, ea)) = last_event(pa) else {
            continue;
        };
        for pb in &paths_b {
            let Some((parent_b, eb)) = last_event(pb) else {
                continue;
            };
            if parent_a != parent_b || ea == eb {
                continue;
            }
            let (
                EventKind::Primitive {
                    opcode: oa,
                    operands: _,
                    node: na,
                    inline_args: ia,
                    unknown_arity_suffix: ua,
                    callee_arity: ca,
                    argless: ga,
                    caller_frame: fa,
                },
                EventKind::Primitive {
                    opcode: ob,
                    operands: _,
                    node: nb,
                    inline_args: ib,
                    unknown_arity_suffix: ub,
                    callee_arity: cb,
                    argless: gb,
                    caller_frame: fb,
                },
            ) = (&ea.kind, &eb.kind)
            else {
                continue;
            };
            // The same primitive at the same point from the same state; the frame
            // snapshot is left out because it is what source 0 reads, which
            // `route_slot` resolves.
            if (oa, na, ia, ua, ca, ga, fa) != (ob, nb, ib, ub, cb, gb, fb)
                || *oa != 45
                || (
                    ea.epoch,
                    ea.temp_epoch,
                    ea.temp_mask,
                    &ea.store,
                    ea.scratch,
                    ea.last_result,
                ) != (
                    eb.epoch,
                    eb.temp_epoch,
                    eb.temp_mask,
                    &eb.store,
                    eb.scratch,
                    eb.last_result,
                )
            {
                continue;
            }
            if !matches!(
                feasibility(&[&pa.cond, &pb.cond], interner),
                Feasibility::Sat { exact: true }
            ) {
                continue;
            }
            let mut cond = pa.cond.clone();
            cond.extend_from_slice(&pb.cond);
            // A written stack object is not the entry's: the write may have set it to an
            // ID no object has (`stack_obj := -1`), which fails the route on both sides.
            // Behavioral mode tracks that write as a cell, not an event, so the event's
            // store shows it ([`Cell::StackObj`]).
            if !reached_without_events(parent_a, &cond)
                || ea.store.iter().any(|&(cell, _)| cell == Cell::StackObj)
            {
                continue;
            }
            for w in witnesses(&cond, interner, entry_param, args) {
                if !in_domain(&w) || satisfies(&cond, &w, interner) != Some(true) {
                    continue;
                }
                let (Some(sa), Some(sb)) =
                    (route_slot(&ea, &w, interner), route_slot(&eb, &w, interner))
                else {
                    continue;
                };
                if !route_slots_differ(sa, sb) {
                    continue;
                }
                return Some((
                    trace_steps(pa, pb),
                    format!(
                        "both trees reach Go To Routing Slot as their first primitive, after the \
                         same events and from the same state, but A routes to {sa} and B to {sb} \
                         (A path {}, B path {}; witness: {w}). Not replayed in sims-vm, which \
                         does not run primitives: a stack object whose definition has one slot \
                         and not the other, or both placed apart, tells them apart",
                        format_nodes(pa),
                        format_nodes(pb),
                    ),
                ));
            }
        }
    }
    None
}

pub(super) enum Difference {
    /// The outputs differ for some input satisfying the path condition's literal bounds.
    Definite(String),
    /// The outputs differ syntactically but may be equal (arithmetic terms, unknown arity).
    Possible(String),
}

/// Whether `x` and `y` can take different values under `cond` (for inputs the checker
/// treats as independent).
pub(super) fn can_differ(
    x: Val,
    y: Val,
    cond: &[(Atom, bool)],
    interner: &Interner,
) -> Option<bool> {
    // Equal symbols, pinned values and operator terms over them ([`Facts`]) make two
    // spellings of one value equal. A condition that cannot hold says nothing here.
    if let Some(facts) = Facts::solve(cond, interner)
        && facts.resolve(x, interner) == facts.resolve(y, interner)
    {
        return Some(false);
    }
    let pin = |v: Val| match v {
        Val::Sym(s) if interner.key(s).is_leaf() => range_of(cond, s).single().map(Val::Const),
        _ => None,
    };
    let (x, y) = (pin(x).unwrap_or(x), pin(y).unwrap_or(y));
    if x == y {
        return Some(false);
    }
    match (x, y) {
        (Val::Const(_), Val::Const(_)) => Some(true),
        _ if (matches!(x, Val::Const(_)) || interner.is_input_val(x))
            && (matches!(y, Val::Const(_)) || interner.is_input_val(y)) =>
        {
            Some(true)
        }
        _ => None,
    }
}
