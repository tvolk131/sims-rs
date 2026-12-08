//! Describing nodes, conditions and paths, and the trace steps a counterexample reports.

use super::*;

pub(super) fn describe_args(args: &[Option<Val>], interner: &Interner) -> String {
    let words: Vec<String> = args
        .iter()
        .map(|a| a.map_or_else(|| "unread".to_owned(), |v| interner.describe(v)))
        .collect();
    format!("({})", words.join(", "))
}

pub(super) fn is_primitive(node: &&PrefixNode) -> bool {
    matches!(
        node,
        PrefixNode::Event(
            _,
            LiveEvent {
                kind: EventKind::Primitive { .. }
                    | EventKind::RandomDraw { .. }
                    | EventKind::DistanceTo { .. }
                    | EventKind::RelationshipRead { .. }
                    | EventKind::RelationshipWrite { .. },
                ..
            }
        )
    )
}

pub(super) fn is_read(node: &&PrefixNode) -> bool {
    matches!(node, PrefixNode::Event(_, LiveEvent { kind, .. }) if is_read_kind(kind))
}

/// Whether `kind` is a read: an `Expression` read of an untracked operand, or the
/// behavioral check that the running object is a person ([`EventKind::RequirePerson`]).
/// Either may fault but changes nothing.
pub(super) fn is_read_kind(kind: &EventKind) -> bool {
    matches!(kind, EventKind::Read { .. } | EventKind::RequirePerson)
}

pub(super) fn same_shape(a: &EventKind, b: &EventKind) -> bool {
    match (a, b) {
        (
            EventKind::Primitive {
                node: na,
                opcode: oa,
                operands: xa,
                inline_args: ia,
                unknown_arity_suffix: sa,
                callee_arity: ca,
                argless: ga,
                caller_frame: fa,
            },
            EventKind::Primitive {
                node: nb,
                opcode: ob,
                operands: xb,
                inline_args: ib,
                unknown_arity_suffix: sb,
                callee_arity: cb,
                argless: gb,
                caller_frame: fb,
            },
        ) => {
            na == nb
                && oa == ob
                && xa == xb
                && ia == ib
                && sa == sb
                && ca == cb
                && ga == gb
                && fa == fb
        }
        (
            EventKind::Read {
                scope: sa, idx: ia, ..
            },
            EventKind::Read {
                scope: sb, idx: ib, ..
            },
        ) => sa == sb && ia == ib,
        (
            EventKind::Write {
                op: oa,
                scope: sa,
                idx: ia,
                ..
            },
            EventKind::Write {
                op: ob,
                scope: sb,
                idx: ib,
                ..
            },
        ) => oa == ob && sa == sb && ia == ib,
        (EventKind::RequirePerson, EventKind::RequirePerson) => true,
        (EventKind::RandomDraw { range: ra }, EventKind::RandomDraw { range: rb }) => ra == rb,
        (
            EventKind::DistanceTo {
                from: fa,
                stack_object: sa,
            },
            EventKind::DistanceTo {
                from: fb,
                stack_object: sb,
            },
        ) => fa == fb && sa == sb,
        (
            EventKind::RelationshipRead {
                column: ca,
                direction: da,
                flags: fa,
                named: na,
                stack_object: sa,
            },
            EventKind::RelationshipRead {
                column: cb,
                direction: db,
                flags: fb,
                named: nb,
                stack_object: sb,
            },
        ) => (ca, da, fa, na, sa) == (cb, db, fb, nb, sb),
        (
            EventKind::RelationshipWrite {
                column: ca,
                direction: da,
                flags: fa,
                named: na,
                stack_object: sa,
                value: va,
            },
            EventKind::RelationshipWrite {
                column: cb,
                direction: db,
                flags: fb,
                named: nb,
                stack_object: sb,
                value: vb,
            },
        ) => (ca, da, fa, na, sa, va) == (cb, db, fb, nb, sb, vb),
        _ => false,
    }
}

pub(super) fn describe_kind(kind: &EventKind, interner: &Interner) -> String {
    match kind {
        EventKind::Primitive {
            opcode, operands, ..
        } if *opcode >= 256 => format!("call #{opcode} {operands:02x?}"),
        EventKind::Primitive {
            opcode, operands, ..
        } => format!("primitive {opcode:#06x} {operands:02x?}"),
        EventKind::Read {
            scope,
            idx,
            indirect,
        } => match indirect {
            Some(v) => format!("read scope {scope}[param {}]", interner.describe(*v)),
            None => format!("read scope {scope}[{idx}]"),
        },
        EventKind::RequirePerson => "require me to be a person (scope 18)".to_owned(),
        EventKind::Write { op, scope, idx, .. } => format!("write op{op} scope {scope}[{idx}]"),
        EventKind::RandomDraw { range } => match range {
            RandomRange::Tracked(v) => format!("random({})", interner.describe(*v)),
            RandomRange::Opaque { scope, idx, .. } => {
                format!("random(scope {scope}[{idx}])")
            }
        },
        EventKind::DistanceTo { from, .. } => match from {
            DistanceFrom::Tracked(v) => format!("distance_to({})", interner.describe(*v)),
            DistanceFrom::Opaque { scope, idx, .. } => {
                format!("distance_to(scope {scope}[{idx}])")
            }
        },
        EventKind::RelationshipRead {
            column,
            direction,
            flags,
            ..
        } => format!("relationship_read(col={column}, dir={direction}, flags={flags:#x})"),
        EventKind::RelationshipWrite {
            column,
            direction,
            flags,
            value,
            ..
        } => format!(
            "relationship_write(col={column}, dir={direction}, flags={flags:#x}, val={})",
            interner.describe(*value)
        ),
    }
}

pub(super) fn describe_node(node: &PrefixNode) -> String {
    match node {
        PrefixNode::Root => "entry".to_owned(),
        PrefixNode::Event(_, e) => format!("{:?}", e.kind),
        PrefixNode::Branch(_, v) => format!("branch {v}"),
        PrefixNode::Fault(_) => "fault".to_owned(),
        PrefixNode::Cut(_) => "cut".to_owned(),
    }
}

pub(super) fn format_nodes(p: &PathSummary) -> String {
    let mut s = String::new();
    for n in &p.nodes {
        s.push_str(&format!("n{n}->"));
    }
    s.push_str(&p.out.exit.to_string());
    if p.entry != 0 {
        s = format!("[entry n{}] {s}", p.entry);
    }
    s
}

pub(super) fn format_cond(cond: &[(Atom, bool)], interner: &Interner) -> String {
    let parts: Vec<String> = cond
        .iter()
        .filter(|(a, _)| !matches!(a, Atom::Outcome(_)))
        .map(|&(atom, v)| {
            let body = match atom {
                Atom::Lt(l, r) => format!("{} < {}", interner.describe(l), interner.describe(r)),
                Atom::Eq(l, r) => format!("{} == {}", interner.describe(l), interner.describe(r)),
                Atom::Flag(l, r) => {
                    format!("{} has flag {}", interner.describe(l), interner.describe(r))
                }
                Atom::Outcome(p) => format!("event {p} true"),
            };
            if v { body } else { format!("!({body})") }
        })
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!("; when {}", parts.join(" && "))
    }
}

pub(super) fn trace_steps(pa: &PathSummary, pb: &PathSummary) -> Vec<TraceStep> {
    let n = pa.nodes.len().max(pb.nodes.len());
    (0..n)
        .map(|i| TraceStep {
            pc_a: pa.nodes.get(i).copied().unwrap_or(0xFF),
            pc_b: pb.nodes.get(i).copied().unwrap_or(0xFF),
            event: "live-output path".to_owned(),
            branch: None,
        })
        .collect()
}
