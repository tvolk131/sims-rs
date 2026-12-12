//! The first difference between two path summaries: last results, stores and events.

use super::*;

pub(super) fn first_difference(
    a: &Outputs,
    b: &Outputs,
    cond: &[(Atom, bool)],
    interner: &Interner,
) -> Difference {
    // A primitive both paths ran may never succeed, or never take the branch the
    // paths took after it (a `Random` with a zero bound always fails), so a difference
    // after one is only a possible one.
    let ha = interner.history(a.prefix);
    let hb = interner.history(b.prefix);
    let common = ha.iter().zip(&hb).take_while(|(x, y)| x == y).count();
    let after_primitive = ha[..common].iter().any(is_primitive);
    match first_difference_inner(a, b, &ha, &hb, cond, interner) {
        Difference::Definite(what) if after_primitive => Difference::Possible(format!(
            "{what}, after a primitive both trees run, which may not succeed or return on that branch"
        )),
        d => d,
    }
}

fn first_difference_inner(
    a: &Outputs,
    b: &Outputs,
    ha: &[&PrefixNode],
    hb: &[&PrefixNode],
    cond: &[(Atom, bool)],
    interner: &Interner,
) -> Difference {
    if a.prefix != b.prefix {
        for k in 0..ha.len().max(hb.len()) {
            match (ha.get(k), hb.get(k)) {
                (Some(x), Some(y)) if x == y => continue,
                // Two different events at the same point may still end the same way
                // (both primitives may fail before doing anything), and a difference in
                // what an opaque primitive is handed shows only if it reads it. Only
                // differences the checker models through to the end are definite.
                (Some(PrefixNode::Event(_, ea)), Some(PrefixNode::Event(_, eb))) => {
                    return match event_difference(k, ea, eb, cond, interner) {
                        Difference::Definite(what) => Difference::Possible(what),
                        d => d,
                    };
                }
                // A read that neither traps nor has side effects is unobservable, so an
                // extra or different read alone does not prove the trees differ.
                (Some(x), y) | (y @ Some(_), Some(x)) if is_read(x) || y.is_some_and(is_read) => {
                    return Difference::Possible(format!(
                        "traces differ in a memory read at event {k}: {}",
                        describe_node(x)
                    ));
                }
                (Some(x), None) | (None, Some(x)) if is_read(x) => {
                    return Difference::Possible(format!(
                        "one trace has an extra memory read at event {k}: {}",
                        describe_node(x)
                    ));
                }
                (Some(x), Some(y)) => {
                    return Difference::Possible(format!(
                        "trace diverges at event {k}: A {} vs B {}",
                        describe_node(x),
                        describe_node(y)
                    ));
                }
                (Some(x), None) => {
                    return Difference::Definite(format!(
                        "A has an extra event {k}: {}",
                        describe_node(x)
                    ));
                }
                (None, Some(y)) => {
                    return Difference::Definite(format!(
                        "B has an extra event {k}: {}",
                        describe_node(y)
                    ));
                }
                (None, None) => break,
            }
        }
    }
    if a.exit != b.exit {
        return Difference::Definite(format!("exit differs: A {} vs B {}", a.exit, b.exit));
    }
    if let (Some(fa), Some(fb)) = (&a.fault, &b.fault)
        && fa != fb
    {
        return Difference::Possible(if fa.node == fb.node {
            format!(
                "both fault with {} at node {}, but from different states or instructions",
                a.exit, fa.node
            )
        } else {
            format!("both fault with {}, but at different nodes", a.exit)
        });
    }
    if a.scratch != b.scratch {
        return Difference::Definite(format!(
            "scratch-pointer state at exit differs: A {:?} vs B {:?}",
            a.scratch, b.scratch
        ));
    }
    if let Some(d) = last_result_difference("at exit", a.last_result, b.last_result) {
        return d;
    }
    if let Some(d) = store_difference(
        "final",
        &a.store,
        &b.store,
        a.epoch,
        &a.temp_epoch,
        cond,
        interner,
    ) {
        return d;
    }
    // What the frame leaves behind shows only if a later frame reads a local before
    // writing it, so a difference in it is only a possible one.
    if let (Some((pa, la, ua)), Some((pb, lb, ub))) = (&a.residue, &b.residue) {
        if la.len() != lb.len() || pa.len() != pb.len() {
            return Difference::Possible(
                "frame residue layout differs (a later frame may read what this one leaves)"
                    .to_owned(),
            );
        }
        let slots = pa
            .iter()
            .zip(pb)
            .enumerate()
            .map(|(i, p)| (format!("final param[{i}]"), p))
            .chain(
                la.iter()
                    .zip(lb)
                    .enumerate()
                    .map(|(i, p)| (format!("final local[{i}]"), p)),
            );
        for (what, (&x, &y)) in slots {
            if can_differ(x, y, cond, interner) != Some(false) {
                return Difference::Possible(format!(
                    "{what} left in the frame storage: A={} vs B={} (a later frame may read it)",
                    interner.describe(x),
                    interner.describe(y)
                ));
            }
        }
        if ua != ub {
            return Difference::Possible(
                "final locals differ in which may still hold what an earlier frame left".to_owned(),
            );
        }
    }
    Difference::Possible("outputs differ".to_owned())
}

/// Compares the thread's last branch result (`None` inside: the caller's, unknown).
fn last_result_difference(
    when: &str,
    a: Option<Option<bool>>,
    b: Option<Option<bool>>,
) -> Option<Difference> {
    if a == b {
        return None;
    }
    let show = |v: Option<Option<bool>>| match v {
        Some(Some(r)) => r.to_string(),
        _ => "the caller's".to_owned(),
    };
    let what = format!(
        "last branch result {when} differs: A {} vs B {}",
        show(a),
        show(b)
    );
    Some(match (a, b) {
        (Some(Some(_)), Some(Some(_))) => Difference::Definite(what),
        _ => Difference::Possible(what),
    })
}

/// Compares tracked-cell maps (absent cells hold their epoch value).
fn store_difference(
    when: &str,
    a: &[(Cell, Val)],
    b: &[(Cell, Val)],
    epoch: u32,
    temp_epoch: &[u32; 8],
    cond: &[(Atom, bool)],
    interner: &Interner,
) -> Option<Difference> {
    let ma: BTreeMap<Cell, Val> = a.iter().copied().collect();
    let mb: BTreeMap<Cell, Val> = b.iter().copied().collect();
    let cells: BTreeSet<Cell> = ma.keys().chain(mb.keys()).copied().collect();
    for cell in cells {
        let (x, y) = (ma.get(&cell), mb.get(&cell));
        if x == y {
            continue;
        }
        let cell_epoch = match cell {
            Cell::Temp(i) if (0..TEMP_COUNT).contains(&i) => temp_epoch[i as usize],
            _ => epoch,
        };
        let name = match cell {
            Cell::Temp(i) => format!("{when} temp[{i}]"),
            Cell::Attr(i) => format!("{when} my.attr[{i}]"),
            Cell::StackObj => format!("{when} stack_obj"),
        };
        let untouched = || format!("unchanged since epoch {cell_epoch}");
        let (dx, dy) = (
            x.map_or_else(untouched, |&v| interner.describe(v)),
            y.map_or_else(untouched, |&v| interner.describe(v)),
        );
        // An untouched cell still holds its value from the start of the epoch. If no
        // path ever read that value it was never interned, and it is an unconstrained
        // input distinct from every other value.
        let decided = match (x, y) {
            (Some(&x), Some(&y)) => can_differ(x, y, cond, interner),
            (Some(&v), None) | (None, Some(&v)) => {
                match interner.lookup(&epoch_key(cell_epoch, cell)) {
                    Some(old) => can_differ(v, old, cond, interner),
                    None if cell_epoch == 0
                        && (matches!(v, Val::Const(_)) || interner.is_input_val(v)) =>
                    {
                        Some(true)
                    }
                    None => None,
                }
            }
            (None, None) => Some(false),
        };
        match decided {
            Some(false) => continue,
            Some(true) => {
                return Some(Difference::Definite(format!("{name}: A={dx} vs B={dy}")));
            }
            None => return Some(Difference::Possible(format!("{name}: A={dx} vs B={dy}"))),
        }
    }
    None
}

fn event_difference(
    k: usize,
    a: &LiveEvent,
    b: &LiveEvent,
    cond: &[(Atom, bool)],
    interner: &Interner,
) -> Difference {
    let at = format!("event {k}");
    match (&a.kind, &b.kind) {
        (
            EventKind::Primitive {
                opcode: oa,
                callee_arity: ca,
                ..
            },
            EventKind::Primitive {
                opcode: ob,
                callee_arity: cb,
                ..
            },
        ) if oa == ob && ca != cb => {
            // Checked before the operands and inline arguments: the inline span follows
            // the arity, and the call may fail before reading either.
            return Difference::Possible(format!(
                "{at}: call #{oa} names trees with different argument counts in the two files \
                 ({ca:?} vs {cb:?})"
            ));
        }
        (
            EventKind::Primitive {
                opcode: oa,
                operands: xa,
                inline_args: ia,
                unknown_arity_suffix: sa,
                caller_frame: fa,
                ..
            },
            EventKind::Primitive {
                opcode: ob,
                operands: xb,
                inline_args: ib,
                unknown_arity_suffix: sb,
                caller_frame: fb,
                ..
            },
        ) if oa == ob && xa == xb && ia == ib && (sa != sb || fa != fb) => {
            if sa != sb {
                return Difference::Possible(format!(
                    "{at}: call #{oa} has unknown callee arity and the instructions after it differ"
                ));
            }
            return Difference::Possible(format!(
                "{at}: opcode {oa:#06x} may run a tree whose frame starts at a different \
                 frame-storage offset (caller params/locals A {fa:?} vs B {fb:?}), so its \
                 uninitialized locals may differ"
            ));
        }
        (
            EventKind::Primitive {
                node: na,
                opcode: oa,
                ..
            },
            EventKind::Primitive { node: nb, .. },
        ) if na != nb => {
            // A primitive that yields, or fails, leaves this frame at its node.
            return Difference::Possible(format!(
                "{at}: opcode {oa:#06x} runs at node {na} in A but node {nb} in B, which a \
                 fault or a yield leaves on the stack"
            ));
        }
        (x, y) if !same_shape(x, y) => {
            if is_read_kind(x) || is_read_kind(y) {
                return Difference::Possible(format!(
                    "traces differ in a memory read at {at}: A {} vs B {}",
                    describe_kind(x, interner),
                    describe_kind(y, interner)
                ));
            }
            return Difference::Definite(format!(
                "trace diverges at {at}: A {} vs B {}",
                describe_kind(x, interner),
                describe_kind(y, interner)
            ));
        }
        (x, y) => {
            let pair = match (x, y) {
                (EventKind::Read { indirect: va, .. }, EventKind::Read { indirect: vb, .. }) => {
                    va.zip(*vb).map(|(p, q)| ("indirect index", p, q))
                }
                (
                    EventKind::Write {
                        indirect: va,
                        rhs: ra,
                        ..
                    },
                    EventKind::Write {
                        indirect: vb,
                        rhs: rb,
                        ..
                    },
                ) => {
                    if ra != rb {
                        Some(("written value", *ra, *rb))
                    } else {
                        va.zip(*vb).map(|(p, q)| ("indirect index", p, q))
                    }
                }
                _ => None,
            };
            if let Some((what, p, q)) = pair
                && p != q
            {
                return match can_differ(p, q, cond, interner) {
                    Some(false) => {
                        Difference::Possible(format!("{at}: {what} spelled differently"))
                    }
                    Some(true) => Difference::Definite(format!(
                        "{at} {}: {what} A={} vs B={}",
                        describe_kind(x, interner),
                        interner.describe(p),
                        interner.describe(q)
                    )),
                    None => Difference::Possible(format!(
                        "{at} {}: {what} A={} vs B={}",
                        describe_kind(x, interner),
                        interner.describe(p),
                        interner.describe(q)
                    )),
                };
            }
        }
    }
    // A built-in primitive may overwrite the scratch pointer, the last branch result and
    // the tracked cells without reading them (`Stop All Sounds` sets its own result,
    // `sound.rs:64`), so a difference in them before one is only a possible one. Idle
    // and Gosub Found Action read the last result first (`idle.rs:187`,
    // `found_action.rs:102`). A called tree is handed all of them.
    let builtin = match a.kind {
        EventKind::Primitive { opcode, .. } if opcode < 256 => Some(opcode),
        _ => None,
    };
    let opaque = |d: Difference, reads_last_result: bool| match d {
        Difference::Definite(what)
            if builtin.is_some_and(|op| !(reads_last_result && matches!(op, 17 | 30))) =>
        {
            Difference::Possible(format!("{what}, but the primitive may overwrite it unread"))
        }
        d => d,
    };
    if a.scratch != b.scratch {
        let what = format!(
            "scratch-pointer state before {at} ({}) differs: A {:?} vs B {:?}",
            describe_kind(&a.kind, interner),
            a.scratch,
            b.scratch
        );
        return opaque(Difference::Definite(what), false);
    }
    if let Some(d) = last_result_difference(
        &format!("before {at} ({})", describe_kind(&a.kind, interner)),
        a.last_result,
        b.last_result,
    ) {
        return opaque(d, true);
    }
    if let Some(d) = store_difference(
        &format!("before {at} ({})", describe_kind(&a.kind, interner)),
        &a.store,
        &b.store,
        a.epoch,
        &a.temp_epoch,
        cond,
        interner,
    ) {
        return opaque(d, false);
    }
    if a.frame.len() != b.frame.len() {
        return Difference::Definite(format!("{at}: frame operands differ"));
    }
    for (fa, fb) in a.frame.iter().zip(&b.frame) {
        if fa == fb {
            continue;
        }
        return match (fa, fb) {
            (FrameVal::Read(s, i, _, ua), FrameVal::Read(t, j, _, ub))
                if s == t && i == j && ua != ub =>
            {
                Difference::Possible(format!(
                    "{at}: frame operand scope {s}[{i}] may still hold what an earlier frame left on one side"
                ))
            }
            (FrameVal::Read(s, i, Err(_), _), FrameVal::Read(t, j, Err(_), _))
            | (FrameVal::Dst(s, i, Err(_)), FrameVal::Dst(t, j, Err(_)))
                if s == t && i == j =>
            {
                Difference::Possible(format!(
                    "{at}: frame operand scope {s}[{i}] lies outside the frame by different amounts"
                ))
            }
            (FrameVal::Read(s, i, Ok(x), _), FrameVal::Read(t, j, Ok(y), _))
                if s == t && i == j =>
            {
                match can_differ(*x, *y, cond, interner) {
                    Some(true) => Difference::Definite(format!(
                        "{at} {}: frame operand scope {s}[{i}] A={} vs B={}",
                        describe_kind(&a.kind, interner),
                        interner.describe(*x),
                        interner.describe(*y)
                    )),
                    _ => Difference::Possible(format!(
                        "{at}: frame operand scope {s}[{i}] may differ"
                    )),
                }
            }
            (FrameVal::Value(x), FrameVal::Value(y)) => match can_differ(*x, *y, cond, interner) {
                Some(true) => Difference::Definite(format!(
                    "{at} {}: operand value A={} vs B={}",
                    describe_kind(&a.kind, interner),
                    interner.describe(*x),
                    interner.describe(*y)
                )),
                _ => Difference::Possible(format!("{at}: operand values may differ")),
            },
            (
                FrameVal::AllLocals(..) | FrameVal::TextLocals(..),
                FrameVal::AllLocals(..) | FrameVal::TextLocals(..),
            ) => Difference::Possible(format!(
                "{at}: text formatting may read frame locals via $Local tokens and local state differs"
            )),
            (FrameVal::WholeFrame(..), FrameVal::WholeFrame(..)) => Difference::Possible(format!(
                "{at}: an unmodeled primitive may read the frame and frame state differs"
            )),
            (FrameVal::Locals(x), FrameVal::Locals(y)) => Difference::Possible(format!(
                "{at} {}: the primitive's operands name locals differently (A {x:?} vs B {y:?})",
                describe_kind(&a.kind, interner)
            )),
            (FrameVal::CallArgs(x), FrameVal::CallArgs(y)) => Difference::Possible(format!(
                "{at} {}: call arguments may differ (A {} vs B {})",
                describe_kind(&a.kind, interner),
                describe_args(x, interner),
                describe_args(y, interner)
            )),
            _ => Difference::Definite(format!(
                "{at} {}: frame operands differ ({fa:?} vs {fb:?})",
                describe_kind(&a.kind, interner)
            )),
        };
    }
    Difference::Possible(format!("{at}: events differ"))
}
