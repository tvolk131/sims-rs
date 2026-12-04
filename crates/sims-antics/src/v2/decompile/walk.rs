//! `for` loop parts and statement walkers over the lifted `.air` AST.

use super::*;

/// `local[v] := 0; while set_to_next(person|all, dest: local[v]) { .. } stack_obj :=
/// local[a];`, the loop v2 writes for `for x in lot.sims()` / `lot.objects()`.
pub(super) struct ForEachParts<'a> {
    /// The local `stack_obj` is restored from.
    pub(super) saved: i16,
    /// `set_to_next` mode: 1 = people, 0 = all objects.
    pub(super) mode: u8,
    /// Whether `stack_obj` itself is the cursor (no loop local).
    pub(super) stack_cursor: bool,
    pub(super) body: &'a [Stmt],
}

pub(super) fn for_each_parts<'a>(
    init: &Stmt,
    w: &'a Stmt,
    restore: &Stmt,
) -> Option<ForEachParts<'a>> {
    let Stmt::Assign {
        lhs: rl,
        op: AssignOp::Set,
        rhs: rr,
        ..
    } = restore
    else {
        return None;
    };
    let saved = direct_local(rr)?;
    if !is_operand(rl, 10, 0) {
        return None;
    }
    for_each_core(init, w, Some(saved)).map(|(mode, stack_cursor, body)| ForEachParts {
        saved,
        mode,
        stack_cursor,
        body,
    })
}

pub(super) fn direct_local(r: &OperandRef) -> Option<i16> {
    match r {
        OperandRef::Direct(Operand { scope: 25, index }) => Some(*index),
        _ => None,
    }
}

/// Whether a body may assign `stack_obj` (`verify.rs` lists the primitives that write it).
pub(super) fn assigns_stack_obj(body: &[Stmt]) -> bool {
    fn prim_moves(p: &PrimitiveCall) -> bool {
        match unpadded(p) {
            // Searches and creations select what they find or make.
            PrimitiveCall::FindBestInteraction
            | PrimitiveCall::FindBestObject { .. }
            | PrimitiveCall::MakeNewCharacter { .. }
            | PrimitiveCall::CreateObject { .. } => true,
            PrimitiveCall::ExprRaw { lhs, operator, .. } => {
                is_operand(lhs, 10, 0)
                    && (assign_op_of(*operator).is_some()
                        || matches!(
                            compare_op_of(*operator),
                            Some(CompareOp::IncLt | CompareOp::DecGt)
                        ))
            }
            PrimitiveCall::Random { dst, .. } | PrimitiveCall::GetDirectionTo { dst, .. } => {
                is_operand(dst, 10, 0)
            }
            PrimitiveCall::Relationship { value, .. } => is_operand(value, 10, 0),
            // Without bit 7 the step writes `stack_obj`, whatever `dest` says.
            PrimitiveCall::SetToNext { mode, dest, .. } => {
                mode & 0x80 == 0 || dest.as_ref().is_some_and(|d| is_operand(d, 10, 0))
            }
            _ => false,
        }
    }
    // An unparsed node of an opcode that can write `stack_obj` (expression, random,
    // direction, searches, new character, relationship, set-to-next, create) may.
    fn raw_moves(opcode: u16) -> bool {
        matches!(opcode, 2 | 8 | 12 | 14 | 19 | 26 | 31 | 42)
    }
    fn cond_moves(c: &Condition) -> bool {
        match c {
            Condition::Primitive { prim, .. } => prim_moves(prim),
            Condition::RawOp { opcode, .. } => raw_moves(*opcode),
            Condition::Compare {
                lhs,
                op: CompareOp::IncLt | CompareOp::DecGt,
                ..
            } => is_operand(lhs, 10, 0),
            Condition::Not(inner) => cond_moves(inner),
            _ => false,
        }
    }
    let mut found = false;
    walk_stmts(body, &mut |s| {
        found |= match s {
            Stmt::Assign { lhs, .. } => is_operand(lhs, 10, 0),
            Stmt::Primitive { prim, .. } => prim_moves(prim),
            Stmt::RawOp { opcode, .. } | Stmt::InlineRawOp { opcode, .. } => raw_moves(*opcode),
            Stmt::If { cond, .. } | Stmt::While { cond, .. } => cond_moves(cond),
            _ => false,
        };
    });
    found
}

pub(super) fn is_operand(r: &OperandRef, scope: u8, index: i16) -> bool {
    matches!(r, OperandRef::Direct(o) if o.scope == scope && o.index == index)
}

/// `local[v] := 0; while set_to_next(mode, dest: local[v]) { body }`: the mode, whether the
/// cursor is `stack_obj` itself (v2 PR F's zero-local form, `stack_obj := 0; while
/// set_to_next(mode, dest: stack_obj)`), and the body, when the body names neither `local[v]`
/// nor the local `stack_obj` is saved in.
pub(super) fn for_each_core<'a>(
    init: &Stmt,
    w: &'a Stmt,
    saved: Option<i16>,
) -> Option<(u8, bool, &'a [Stmt])> {
    let local = direct_local;
    let Stmt::Assign {
        lhs: il,
        op: AssignOp::Set,
        rhs: ir,
        ..
    } = init
    else {
        return None;
    };
    // A labelled loop keeps its label: a jump inside may name it.
    let Stmt::While {
        cond,
        body,
        label: None,
        ..
    } = w
    else {
        return None;
    };
    // `None`: v2 PR F's zero-local form, with `stack_obj` itself as the cursor.
    let var = if is_operand(il, 10, 0) {
        None
    } else {
        Some(local(il)?)
    };
    if !is_operand(ir, 7, 0) || (var.is_some() && saved == var) {
        return None;
    }
    let Condition::Primitive {
        prim:
            PrimitiveCall::SetToNext {
                mode,
                guid: 0,
                dest: Some(dest),
                local: LocalRef::Index(0),
            },
        ..
    } = cond
    else {
        return None;
    };
    let dest_ok = match var {
        Some(v) => local(dest) == Some(v),
        None => is_operand(dest, 10, 0),
    };
    if !dest_ok || !matches!(mode, 0 | 1) {
        return None;
    }
    // The body must not name either local: v2 gives the loop its own slots. A
    // `stack_obj` cursor must not be written by a plain store either.
    // A primitive names locals in its other fields as well ([`stmt_frame_locals`]).
    let mut names_local = false;
    walk_stmts(body, &mut |s| {
        let named = |l: i16| Some(l) == var || Some(l) == saved;
        names_local |= stmt_operands(s).iter().any(|r| local(r).is_some_and(named))
            || stmt_frame_locals(s).is_none_or(|ls| ls.into_iter().any(named));
        if var.is_none()
            && let Stmt::Assign { lhs, .. } = s
        {
            names_local |= is_operand(lhs, 10, 0);
        }
    });
    (!names_local).then_some((*mode, var.is_none(), body.as_slice()))
}

/// The local a tree's first statement saves `stack_obj` into, when nothing but the
/// restores closing `for`-shaped loops reads it again. v2 hoists that save to the top of a
/// tree whose loops clobber `stack_obj`, so the decompiled tree leaves it to v2.
///
/// The `.air` text is searched for the local as well, so a use the statement walker does
/// not see (a primitive operand, a raw op) keeps the save.
pub(super) fn hoisted_self_save(body: &[Stmt], lifted: &[String]) -> Option<(i16, usize)> {
    let saved = self_save_local(body.first()?)?;
    fn count(block: &[Stmt], saved: i16, n: &mut usize) {
        for (i, s) in block.iter().enumerate() {
            if i >= 2
                && for_each_parts(&block[i - 2], &block[i - 1], s).is_some_and(|p| p.saved == saved)
            {
                *n += 1;
            }
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    count(then_body, saved, n);
                    count(else_body, saved, n);
                }
                Stmt::While { body, .. } | Stmt::Loop { body, .. } | Stmt::Block { body, .. } => {
                    count(body, saved, n);
                }
                _ => {}
            }
        }
    }
    let mut loops = 0;
    count(&body[1..], saved, &mut loops);
    let needle = format!("local[{saved}]");
    let mentions: usize = lifted.iter().map(|l| l.matches(&needle).count()).sum();
    (loops > 0 && mentions == 1 + loops).then_some((saved, loops))
}

/// The value of `s` when it is `scope(scope, index) := value`.
pub(super) fn assigned_to(s: &Stmt, scope: u8, index: i16) -> Option<&OperandRef> {
    match s {
        Stmt::Assign {
            lhs: OperandRef::Direct(o),
            op: AssignOp::Set,
            rhs,
            ..
        } if o.scope == scope && o.index == index => Some(rhs),
        _ => None,
    }
}

/// Whether `rest` may start a value builtin's setup ([`Translator::value_builtin`]): a
/// distance read, possibly after a stack-object save and move, or a job-data level store.
pub(super) fn value_builtin_shape(rest: &[Stmt]) -> bool {
    let distance = |s: Option<&Stmt>| {
        matches!(s, Some(Stmt::Primitive { prim, .. })
            if matches!(unpadded(prim), PrimitiveCall::GetDistanceTo { .. }))
    };
    distance(rest.first())
        || distance(rest.get(2))
        || rest
            .iter()
            .take(2)
            .any(|s| assigned_to(s, 8, 0).is_some() || assigned_to(s, 8, 1).is_some())
}

pub(super) fn walk_stmts(body: &[Stmt], f: &mut impl FnMut(&Stmt)) {
    for s in body {
        f(s);
        match s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                walk_stmts(then_body, f);
                walk_stmts(else_body, f);
            }
            Stmt::While { body, .. } | Stmt::Loop { body, .. } | Stmt::Block { body, .. } => {
                walk_stmts(body, f);
            }
            _ => {}
        }
    }
}

/// The labels `s` jumps to without defining them: a raw block holding `s` would jump out of
/// itself, which v2 refuses.
pub(super) fn escaped_labels(s: &Stmt) -> BTreeSet<String> {
    fn walk(body: &[Stmt], defined: &mut Vec<String>, out: &mut BTreeSet<String>) {
        for s in body {
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    walk(then_body, defined, out);
                    walk(else_body, defined, out);
                }
                Stmt::While { body, label, .. } | Stmt::Loop { body, label, .. } => {
                    defined.extend(label.clone());
                    walk(body, defined, out);
                    if label.is_some() {
                        defined.pop();
                    }
                }
                Stmt::Block { body, label, .. } => {
                    defined.push(label.clone());
                    walk(body, defined, out);
                    defined.pop();
                }
                Stmt::Break {
                    label: Some(label), ..
                }
                | Stmt::Continue {
                    label: Some(label), ..
                } if !defined.contains(label) => {
                    out.insert(label.clone());
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(std::slice::from_ref(s), &mut Vec::new(), &mut out);
    out
}

pub(super) fn count_stmts(body: &[Stmt]) -> usize {
    let mut n = 0;
    walk_stmts(body, &mut |_| n += 1);
    n
}

pub(super) fn stmt_span_line(s: &Stmt) -> usize {
    match s {
        Stmt::Label { span, .. }
        | Stmt::Let { span, .. }
        | Stmt::RawOp { span, .. }
        | Stmt::InlineRawOp { span, .. }
        | Stmt::Primitive { span, .. }
        | Stmt::Call { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::Idle { span, .. }
        | Stmt::If { span, .. }
        | Stmt::While { span, .. }
        | Stmt::Loop { span, .. }
        | Stmt::Block { span, .. }
        | Stmt::Break { span, .. }
        | Stmt::Continue { span, .. }
        | Stmt::Return { span, .. } => span.line,
    }
}

fn cond_operands<'a>(c: &'a Condition, out: &mut Vec<&'a OperandRef>) {
    match c {
        Condition::Compare { lhs, rhs, .. } => {
            out.push(lhs);
            out.push(rhs);
        }
        Condition::Primitive { prim, .. } => prim_operands(prim, out),
        Condition::Not(inner) => cond_operands(inner, out),
        Condition::Call { .. } | Condition::RawOp { .. } => {}
    }
}

fn prim_operands<'a>(p: &'a PrimitiveCall, out: &mut Vec<&'a OperandRef>) {
    match p {
        PrimitiveCall::ExprRaw { lhs, rhs, .. } => {
            out.push(lhs);
            out.push(rhs);
        }
        PrimitiveCall::Random { dst, range } => {
            out.push(dst);
            out.push(range);
        }
        PrimitiveCall::AlterBudget { amount, .. } => out.push(amount),
        PrimitiveCall::TestObjectType { object, .. } => out.push(object),
        PrimitiveCall::Breakpoint { cond } => out.push(cond),
        PrimitiveCall::Padded { call, .. } => prim_operands(call, out),
        _ => {}
    }
}

/// Operands a statement itself reads or writes (not its nested statements).
pub(super) fn stmt_operands(s: &Stmt) -> Vec<&OperandRef> {
    let mut out = Vec::new();
    match s {
        Stmt::Assign { lhs, rhs, .. } => {
            out.push(lhs);
            out.push(rhs);
        }
        Stmt::Primitive { prim, .. } => prim_operands(prim, &mut out),
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => cond_operands(cond, &mut out),
        _ => {}
    }
    out
}

/// The locals primitive `p` names by number in its own fields rather than in an operand: the
/// `local:` fields its mode reads, and the numbers its flags make a local (Special Effect's
/// duration, Push Interaction's icon and object). v2 builds each from an `i16` local, and
/// Relationship's and Set To Next's `local:` and Push Interaction's from a handle too.
fn prim_local_indices(p: &PrimitiveCall, out: &mut Vec<i16>) {
    let mut local = |r: &LocalRef| {
        if let LocalRef::Index(i) = r {
            out.push(i16::from(*i));
        }
    };
    match p {
        PrimitiveCall::PushInteraction {
            icon_local,
            object_slot,
            flags,
            ..
        } => {
            if flags & 1 != 0 {
                local(icon_local);
            }
            if flags & 2 != 0 {
                out.push(i16::from(*object_slot));
            }
        }
        // A `local:` field the mode does not read parses as local 0, which is where a
        // hoisted save usually lives: each is gated as the verifier's
        // `primitive_frame_uses` (and `lower.rs`'s usage scan) gates it.
        PrimitiveCall::FindLocation {
            local: l, flags, ..
        } if flags & 1 != 0 => local(l),
        PrimitiveCall::Relationship {
            local: l,
            direction: 2 | 3,
            ..
        } => local(l),
        PrimitiveCall::SetToNext { local: l, mode, .. } if mode & 0x7F == 9 => local(l),
        PrimitiveCall::SetHeadline {
            local: l,
            kind: 7,
            index: 2,
            ..
        } => local(l),
        PrimitiveCall::CreateObject {
            local: l,
            mode: 8 | 9,
            ..
        } => local(l),
        PrimitiveCall::Animate {
            local_index: l,
            flags,
            ..
        } if flags & 0x20 != 0 => local(l),
        PrimitiveCall::MakeNewCharacter { skin, age, sex, .. } => {
            local(skin);
            local(age);
            local(sex);
        }
        PrimitiveCall::SpecialEffect {
            duration, flags, ..
        } if flags & 0x20 != 0 => out.push(*duration),
        _ => {}
    }
}

/// The locals statement `s` itself may read or write, beyond the operands
/// [`stmt_operands`] lists: every operand field of its primitive, the `local:` fields, and
/// the numbers a primitive's flags make a local (Special Effect's duration, Push
/// Interaction's object), whether or not its mode reads them (an over-approximation, after
/// `verify.rs`'s `primitive_frame_uses`). `None` when it may read any local: a dialog's or
/// action string's `$Local` tokens, or an op the lift does not model.
fn stmt_frame_locals(s: &Stmt) -> Option<Vec<i16>> {
    fn prim(p: &PrimitiveCall, out: &mut Vec<i16>) -> Option<()> {
        let mut operand = |r: &OperandRef| out.extend(direct_local(r));
        match p {
            PrimitiveCall::Dialog { .. } | PrimitiveCall::ActionString { .. } => return None,
            PrimitiveCall::Padded { call, .. } => return prim(call, out),
            PrimitiveCall::GetDistanceTo { from, .. }
            | PrimitiveCall::FindBestObject { origin: from, .. }
            | PrimitiveCall::UiEffect { target: from, .. }
            | PrimitiveCall::TestSimInteractingWith { person: from }
            | PrimitiveCall::SetToNext { dest: from, .. } => from.iter().for_each(operand),
            PrimitiveCall::GetDirectionTo { dst, from, .. } => {
                operand(dst);
                from.iter().for_each(operand);
            }
            PrimitiveCall::Relationship { value, .. } => operand(value),
            PrimitiveCall::SetMotiveChange {
                delta_per_hour,
                stop_at,
                ..
            } => {
                operand(delta_per_hour);
                operand(stop_at);
            }
            _ => {}
        }
        prim_local_indices(p, out);
        Some(())
    }
    fn cond(c: &Condition, out: &mut Vec<i16>) -> Option<()> {
        match c {
            Condition::Primitive { prim: p, .. } => prim(p, out),
            Condition::Not(inner) => cond(inner, out),
            Condition::RawOp { .. } => None,
            Condition::Compare { .. } | Condition::Call { .. } => Some(()),
        }
    }
    let mut out = Vec::new();
    match s {
        Stmt::Primitive { prim: p, .. } => prim(p, &mut out)?,
        Stmt::If { cond: c, .. } | Stmt::While { cond: c, .. } => cond(c, &mut out)?,
        Stmt::RawOp { .. } | Stmt::InlineRawOp { .. } => return None,
        _ => {}
    }
    Some(out)
}

fn prim_guids(p: &PrimitiveCall, out: &mut Vec<u32>) {
    match p {
        PrimitiveCall::TestObjectType { guid, .. }
        | PrimitiveCall::ManageInventory { guid, .. } => out.push(*guid),
        PrimitiveCall::SetToNext { guid, .. } | PrimitiveCall::CreateObject { guid, .. }
            if *guid != 0 =>
        {
            out.push(*guid);
        }
        PrimitiveCall::Padded { call, .. } => prim_guids(call, out),
        _ => {}
    }
}

pub(super) fn stmt_guids(s: &Stmt) -> Vec<u32> {
    let mut out = Vec::new();
    let cond = |c: &Condition, out: &mut Vec<u32>| {
        let mut c = c;
        while let Condition::Not(inner) = c {
            c = inner;
        }
        if let Condition::Primitive { prim, .. } = c {
            prim_guids(prim, out);
        }
    };
    match s {
        Stmt::Primitive { prim, .. } => prim_guids(prim, &mut out),
        Stmt::If { cond: c, .. } | Stmt::While { cond: c, .. } => cond(c, &mut out),
        _ => {}
    }
    out
}

/// The callee and argument encoding of a structured call.
pub(super) fn stmt_call(s: &Stmt) -> Option<(u16, bool)> {
    let call = |target: &CallTarget, pass_temps: bool| match target {
        CallTarget::Id(id) => Some((*id, pass_temps)),
        _ => None,
    };
    match s {
        Stmt::Call {
            target, pass_temps, ..
        } => call(target, *pass_temps),
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => {
            let mut c = cond;
            while let Condition::Not(inner) = c {
                c = inner;
            }
            match c {
                Condition::Call {
                    target, pass_temps, ..
                } => call(target, *pass_temps),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The interaction comment lines: with more than one distinct table, each starts with a
/// line naming its TTAB chunk(s).
pub(super) fn interaction_comments(tables: Vec<(Vec<u16>, Vec<String>)>) -> Vec<String> {
    let headed = tables.len() > 1;
    let mut out = Vec::new();
    for (ids, lines) in tables {
        if headed {
            let ids: Vec<String> = ids.iter().map(u16::to_string).collect();
            out.push(format!("TTAB {}:", ids.join(", ")));
        }
        out.extend(lines);
    }
    out
}

/// The frame words `0..named` a type test reads as its object, anywhere in `body`: the
/// locals [`Translator::type_test_object`] may spell as `slot_N.is_type(..)`, which v2 builds
/// only on an `ObjectId` local. A word anywhere in `body` that arithmetic or a flag reads or
/// writes, written or padded, or that a primitive names by number in a field only an `i16`
/// fills ([`prim_local_indices`]), is a number, not a handle, and stays `i16`.
pub(super) fn type_test_locals(body: &[Stmt], named: u16) -> BTreeSet<i16> {
    fn local(o: &OperandRef) -> Option<i16> {
        match o {
            OperandRef::Direct(Operand { scope: 25, index }) => Some(*index),
            _ => None,
        }
    }
    fn prim(p: &PrimitiveCall, named: u16, out: &mut BTreeSet<i16>, numbers: &mut BTreeSet<i16>) {
        let p = unpadded(p);
        match p {
            PrimitiveCall::TestObjectType { object, .. } => {
                if let Some(index) = local(object)
                    && u16::try_from(index).is_ok_and(|i| i < named)
                {
                    out.insert(index);
                }
            }
            // A raw expression: only `=` (5) and the plain compares (`>`, `<`, `==`, `>=`,
            // `<=`, `!=`) leave a handle a handle.
            PrimitiveCall::ExprRaw { lhs, operator, rhs } if !matches!(operator, 0..=2 | 5 | 14..=16) =>
            {
                numbers.extend(local(lhs).into_iter().chain(local(rhs)));
            }
            _ => {}
        }
        // Relationship's and Set To Next's `local:` and Push Interaction's icon and object
        // also take a handle; every other local a primitive names by number is an `i16`.
        if !matches!(
            p,
            PrimitiveCall::Relationship { .. }
                | PrimitiveCall::SetToNext { .. }
                | PrimitiveCall::PushInteraction { .. }
        ) {
            let mut indices = Vec::new();
            prim_local_indices(p, &mut indices);
            numbers.extend(indices);
        }
    }
    fn cond(c: &Condition, named: u16, out: &mut BTreeSet<i16>, numbers: &mut BTreeSet<i16>) {
        match c {
            Condition::Primitive { prim: p, .. } => prim(p, named, out, numbers),
            Condition::Compare {
                lhs,
                op: CompareOp::FlagTest | CompareOp::IncLt | CompareOp::DecGt,
                rhs,
                ..
            } => {
                numbers.extend(local(lhs).into_iter().chain(local(rhs)));
            }
            Condition::Not(inner) => cond(inner, named, out, numbers),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    let mut numbers = BTreeSet::new();
    walk_stmts(body, &mut |s| match s {
        Stmt::Primitive { prim: p, .. } => prim(p, named, &mut out, &mut numbers),
        Stmt::Assign { lhs, op, rhs, .. } if *op != AssignOp::Set => {
            numbers.extend(local(lhs).into_iter().chain(local(rhs)));
        }
        Stmt::If { cond: c, .. } | Stmt::While { cond: c, .. } => {
            cond(c, named, &mut out, &mut numbers);
        }
        _ => {}
    });
    out.retain(|i| !numbers.contains(i));
    out
}
