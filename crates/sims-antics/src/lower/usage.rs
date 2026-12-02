//! Usage scans over a tree's statements: the locals it names, its `let` declarations, raw ops, `idle` and `param[0]` use, and whether it is written as explicit nodes only.

use super::*;

/// The local-slot facts `.air` allocation works from: the explicitly named slots, the `let`
/// names in declaration order, and whether raw `op` bytes may name slots no scan can see.
#[derive(Debug)]
pub(crate) struct AirLocalUsage {
    pub(crate) explicit: BTreeSet<usize>,
    pub(crate) lets: Vec<String>,
    pub(crate) has_raw_ops: bool,
    /// The tree uses both `param[0]` and `idle()`, so `.air` keeps `param[0]` in the word after
    /// the named locals around each `idle`.
    pub(crate) uses_idle_scratch: bool,
}

/// [`AirLocalUsage`] of a parsed tree body.
pub(crate) fn air_local_usage(stmts: &[Stmt]) -> AirLocalUsage {
    let usage = scan_tree_usage(stmts);
    AirLocalUsage {
        explicit: usage.explicit_locals,
        lets: usage.let_decls.into_iter().map(|(_, name)| name).collect(),
        has_raw_ops: usage.has_raw_ops,
        uses_idle_scratch: usage.uses_idle && usage.uses_param0,
    }
}

pub(super) fn scan_tree_usage(stmts: &[Stmt]) -> TreeUsage {
    let mut usage = TreeUsage {
        is_verbatim_explicit: true,
        ..TreeUsage::default()
    };
    scan_stmts(stmts, &mut usage);
    usage
}

fn scan_operand(op: &OperandRef, usage: &mut TreeUsage) {
    if let OperandRef::Direct(direct) = op {
        if matches!(direct.scope, 9 | 22) && direct.index == 0 {
            usage.uses_param0 = true;
        } else if direct.scope == 25 && direct.index >= 0 {
            let idx = direct.index as usize;
            usage.explicit_locals.insert(idx);
        }
    }
}

fn scan_local_ref(local: &LocalRef, usage: &mut TreeUsage) {
    if let LocalRef::Index(idx) = local {
        let idx = usize::from(*idx);
        usage.explicit_locals.insert(idx);
    }
}

fn scan_primitive(prim: &PrimitiveCall, usage: &mut TreeUsage) {
    match prim {
        PrimitiveCall::Sleep { param_index } | PrimitiveCall::IdleForInput { param_index, .. } => {
            if *param_index == 0 {
                usage.uses_param0 = true;
            }
        }
        PrimitiveCall::ExprRaw { lhs, rhs, .. } => {
            scan_operand(lhs, usage);
            scan_operand(rhs, usage);
        }
        PrimitiveCall::Random { dst, range } => {
            scan_operand(dst, usage);
            scan_operand(range, usage);
        }
        PrimitiveCall::GetDistanceTo { flags, from, .. } => {
            if flags & 1 != 0
                && let Some(op) = from
            {
                scan_operand(op, usage);
            }
        }
        PrimitiveCall::GetDirectionTo { dst, flags, from } => {
            scan_operand(dst, usage);
            if flags & 1 != 0
                && let Some(op) = from
            {
                scan_operand(op, usage);
            }
        }
        PrimitiveCall::Breakpoint { cond } => {
            scan_operand(cond, usage);
        }
        PrimitiveCall::Padded { call, .. } => scan_primitive(call, usage),
        PrimitiveCall::MakeNewCharacter { skin, age, sex, .. } => {
            scan_local_ref(skin, usage);
            scan_local_ref(age, usage);
            scan_local_ref(sex, usage);
        }
        PrimitiveCall::OldRelationship {
            param, direction, ..
        } => {
            if *param == 0 || matches!(direction, 2 | 3) {
                usage.uses_param0 = true;
            }
        }
        PrimitiveCall::UiEffect { mode, target, .. } => {
            if *mode <= 2
                && let Some(op) = target
            {
                scan_operand(op, usage);
            }
        }
        PrimitiveCall::SpecialEffect {
            duration, flags, ..
        } => {
            if flags & 0x20 != 0 && *duration >= 0 {
                let idx = *duration as usize;
                usage.explicit_locals.insert(idx);
            }
        }
        PrimitiveCall::Reach {
            mode, slot_param, ..
        } => {
            if *mode == 1 && *slot_param == 0 {
                usage.uses_param0 = true;
            }
        }
        PrimitiveCall::PushInteraction {
            object_slot,
            flags,
            icon_local,
            ..
        } => {
            if flags & 2 != 0 {
                let idx = usize::from(*object_slot);
                usage.explicit_locals.insert(idx);
            } else if *object_slot == 0 {
                usage.uses_param0 = true;
            }
            if flags & 1 != 0 {
                scan_local_ref(icon_local, usage);
            }
        }
        PrimitiveCall::FindBestObject { flags, origin, .. } => {
            if flags & 8 != 0
                && let Some(op) = origin
            {
                scan_operand(op, usage);
            }
        }
        PrimitiveCall::FindLocation { local, flags, .. } => {
            if flags & 1 != 0 {
                scan_local_ref(local, usage);
            }
        }
        PrimitiveCall::AlterBudget { amount, .. } => {
            scan_operand(amount, usage);
        }
        PrimitiveCall::Relationship {
            direction,
            local,
            value,
            ..
        } => {
            if matches!(direction, 2 | 3) {
                scan_local_ref(local, usage);
            }
            scan_operand(value, usage);
        }
        PrimitiveCall::SetMotiveChange {
            delta_per_hour,
            stop_at,
            ..
        } => {
            scan_operand(delta_per_hour, usage);
            scan_operand(stop_at, usage);
        }
        PrimitiveCall::SetToNext {
            mode, dest, local, ..
        } => {
            if mode & 0x7F == 6 {
                // Mode 6 matches objects whose data word 59 equals param[0] (`set_to_next.rs:28`).
                usage.uses_param0 = true;
            }
            if mode & 0x7F == 9 {
                scan_local_ref(local, usage);
            }
            if let Some(d) = dest {
                scan_operand(d, usage);
            }
        }
        PrimitiveCall::TestObjectType { object, .. } => {
            scan_operand(object, usage);
        }
        PrimitiveCall::TestSimInteractingWith { person: Some(p) } => {
            scan_operand(p, usage);
        }
        PrimitiveCall::SetHeadline {
            kind, index, local, ..
        } => {
            if *kind == 7 && *index == 2 {
                scan_local_ref(local, usage);
            }
        }
        PrimitiveCall::CreateObject { mode, local, .. } => {
            if *mode == 7 {
                usage.uses_param0 = true;
            } else if *mode == 8 || *mode == 9 {
                scan_local_ref(local, usage);
            }
        }
        PrimitiveCall::DropOnto { src, dst } => {
            if matches!(src, SlotSpec::Param(0)) || matches!(dst, SlotSpec::Param(0)) {
                usage.uses_param0 = true;
            }
        }
        PrimitiveCall::Animate {
            clip_id,
            flags,
            events,
            local_index,
            ..
        } => {
            // Flag bit 0x04 takes the clip number from param[clip_id].
            if flags & 0x04 != 0 && *clip_id == 0 {
                usage.uses_param0 = true;
            }
            // Flag bit 0x20 stores events in local[local_index]; otherwise foreground
            // animation events write to param[0] (`animate.rs:13`).
            if flags & 0x20 != 0 {
                scan_local_ref(local_index, usage);
            } else if *events != 0 && matches!(flags & 0x11, 0x00 | 0x11) {
                usage.uses_param0 = true;
            }
        }
        PrimitiveCall::RouteTo { slot, source, .. } if *source == 0 && *slot == 0 => {
            usage.uses_param0 = true;
        }
        PrimitiveCall::Snap { slot, mode, .. } if *mode == 0 && *slot == 0 => {
            usage.uses_param0 = true;
        }
        _ => {}
    }
}

fn scan_condition(cond: &Condition, usage: &mut TreeUsage) {
    match cond {
        Condition::Not(inner) => scan_condition(inner, usage),
        Condition::Compare { lhs, rhs, .. } => {
            scan_operand(lhs, usage);
            scan_operand(rhs, usage);
        }
        Condition::Call { .. } => {}
        Condition::Primitive { prim, .. } => scan_primitive(prim, usage),
        Condition::RawOp { .. } => {
            usage.has_raw_ops = true;
        }
    }
}

fn scan_stmts(stmts: &[Stmt], usage: &mut TreeUsage) {
    for stmt in stmts {
        match stmt {
            Stmt::Label { .. } => {}
            Stmt::Let { span, name, init } => {
                usage.is_verbatim_explicit = false;
                usage.let_decls.push((*span, name.clone()));
                if let Some(op) = init {
                    scan_operand(op, usage);
                }
            }
            Stmt::RawOp { .. } => {
                usage.has_raw_ops = true;
            }
            Stmt::InlineRawOp { .. } => {
                usage.is_verbatim_explicit = false;
                usage.has_raw_ops = true;
            }
            Stmt::Primitive { prim, branches, .. } => {
                if branches.is_none() {
                    usage.is_verbatim_explicit = false;
                }
                scan_primitive(prim, usage);
            }
            Stmt::Call { branches, .. } => {
                if branches.is_none() {
                    usage.is_verbatim_explicit = false;
                }
            }
            Stmt::Assign { lhs, rhs, .. } => {
                usage.is_verbatim_explicit = false;
                scan_operand(lhs, usage);
                scan_operand(rhs, usage);
            }
            Stmt::Idle { ticks, .. } => {
                usage.is_verbatim_explicit = false;
                usage.uses_idle = true;
                scan_operand(ticks, usage);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                usage.is_verbatim_explicit = false;
                scan_condition(cond, usage);
                scan_stmts(then_body, usage);
                scan_stmts(else_body, usage);
            }
            Stmt::While { cond, body, .. } => {
                usage.is_verbatim_explicit = false;
                scan_condition(cond, usage);
                scan_stmts(body, usage);
            }
            Stmt::Loop { body, .. } | Stmt::Block { body, .. } => {
                usage.is_verbatim_explicit = false;
                scan_stmts(body, usage);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } | Stmt::Return { .. } => {
                usage.is_verbatim_explicit = false;
            }
        }
    }
}
