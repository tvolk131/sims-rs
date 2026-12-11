//! Multi-statement patterns: value builtins, pairs, `for` loops and animations.

use super::*;

impl Translator<'_> {
    /// Folds the setup and result store of a value builtin within one structured block.
    pub(super) fn value_builtin(&mut self, rest: &[Stmt], out: &mut Out) -> Option<usize> {
        let id = self.next_id;
        // Not even looked for in a statement without the extras: the reads below note what
        // they name.
        if self.forced_raw(id) {
            return None;
        }
        if self.plan.stmt_drops(self.tree.id, id) & DROP_EXTRAS != 0 {
            // Noted as refused when it may be one, so the extras can be given back.
            if value_builtin_shape(rest) {
                self.dropped(DROP_EXTRAS);
            }
            return None;
        }
        let (used, text) = self.job_data(rest).or_else(|| self.distance_to(rest))?;
        if (id + 1..id + used).any(|i| self.forced_raw(i)) || !self.extra() {
            return None;
        }
        self.next_id += used;
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(text);
        self.record(id, start, out);
        Some(used)
    }

    /// `temp[0] := career; temp[1] := level; dest := scope(33, field)`.
    fn job_data(&self, rest: &[Stmt]) -> Option<(usize, String)> {
        let (career, rest) = if let Some(career) = assigned_to(rest.first()?, 8, 0) {
            (Some(career), &rest[1..])
        } else {
            // The optimizer drops an identity career store before a plain level store.
            (None, rest)
        };
        let [level, read, ..] = rest else {
            return None;
        };
        let level = assigned_to(level, 8, 1)?;
        let Stmt::Assign {
            lhs,
            op: AssignOp::Set,
            rhs: OperandRef::Direct(Operand { scope: 33, index }),
            ..
        } = read
        else {
            return None;
        };
        if *index < 0 || is_operand(level, 8, 0) {
            return None;
        }
        let (lhs, level) = (self.lvalue(lhs)?, self.rvalue(level)?);
        let career_arg = match career {
            Some(operand) => self.rvalue(operand)?,
            None => "temp[0]".to_owned(),
        };
        Some((
            usize::from(career.is_some()) + 2,
            format!("{lhs} = job_data({career_arg}, {level}, {index});"),
        ))
    }

    /// Get Distance To writes a temp. An adjacent assignment can use the builtin's return
    /// value directly. A move can be folded when the distance is the only use of the entry save.
    fn distance_to(&self, rest: &[Stmt]) -> Option<(usize, String)> {
        if self.cursor.is_some() {
            return None;
        }
        let (target, get, tail, used) = match rest {
            [get @ Stmt::Primitive { prim, .. }, tail @ ..]
                if matches!(unpadded(prim), PrimitiveCall::GetDistanceTo { .. }) =>
            {
                ("stack_obj".to_owned(), get, tail, 1)
            }
            [save, move_to, get, restore, tail @ ..] if self.next_id == 0 => {
                let saved = self_save_local(save)?;
                let target = self.distance_handle(assigned_to(move_to, 10, 0)?)?;
                if target == "stack_obj" || !is_operand(assigned_to(restore, 10, 0)?, 25, saved) {
                    return None;
                }
                let needle = format!("local[{saved}]");
                if self
                    .tree
                    .lifted
                    .iter()
                    .map(|l| l.matches(&needle).count())
                    .sum::<usize>()
                    != 2
                {
                    return None;
                }
                (target, get, tail, 4)
            }
            _ => return None,
        };
        let Stmt::Primitive {
            prim,
            branches: None,
            ..
        } = get
        else {
            return None;
        };
        let PrimitiveCall::GetDistanceTo { temp, flags, from } = unpadded(prim) else {
            return None;
        };
        // `id_word`: the `from` is an `i16` word holding an object's ID, not a handle.
        let (from, id_word) = match (flags, from) {
            (0, None) => (None, false),
            (1, Some(from)) => {
                if used > 1
                    && matches!(from, OperandRef::Direct(o) if matches!(o.scope, 4 | 10 | 16))
                {
                    // With a move, v2 reads a stack-relative 'from' before changing stack_obj.
                    return None;
                }
                match self.distance_handle(from) {
                    Some(handle) => (Some(handle), false),
                    None => (Some(self.measure_from(from)?), true),
                }
            }
            _ => return None,
        };
        let mut chain = format!("Distance::to({target})");
        if let Some(f) = &from {
            chain.push_str(&format!(".from({f})"));
        }
        if *temp != 0 {
            chain.push_str(&format!(".temp({temp})"));
        }
        let call = if from.is_none() && *temp == 0 {
            format!("distance_to({target})")
        } else {
            format!("{chain}.get()")
        };
        let store = match tail {
            [
                Stmt::Assign {
                    lhs,
                    op: AssignOp::Set,
                    rhs,
                    ..
                },
                ..,
            ] if is_operand(rhs, 8, i16::from(*temp)) => Some(lhs),
            _ => None,
        };
        if let Some(lhs) = store
            && let Some(lhs) = self.lvalue(lhs)
        {
            // From an ID word the measure goes straight into the place (`.into(&mut place)`
            // stores `temp[N]` there, as the node and the store do). The value form copies it
            // through a new frame word first, which a tree with every local in use has no
            // room for (the same holds for a handle, whose spelling predates this one).
            if id_word && lhs != format!("temp[{temp}]") {
                return Some((used + 1, format!("{chain}.into(&mut {lhs});")));
            }
            if !id_word {
                return Some((used + 1, format!("{lhs} = {call};")));
            }
        }
        // From an ID word only where frame storage is not compared: in strict mode the value's
        // copy through a frame word, which lowering keeps where a tree's locals are declared by
        // slot, is compared, so the spelling rarely builds the same bytes there and costs the
        // tree a ladder step when it does not.
        // Nor where the next statement stores the value into a place not yet spelled (a frame
        // word before the lift reads them in place): the value form's copy would need a frame
        // word the tree may not have, and a failed build there costs the tree every frame word
        // it reads by number.
        if id_word && (!self.model.behavioral || store.is_some()) {
            return None;
        }
        // Lowering can eliminate the resulting temp-to-itself store before an Expression.
        Some((used, format!("temp[{temp}] = {call};")))
    }

    /// The `from` of a measure (Get Distance To, Get Direction To): an object handle, or an
    /// `i16` word of the frame or of this object holding an object's ID (a temp, a parameter,
    /// a frame word, an attribute or an object data word). A global stays raw: Get Direction
    /// To stores into global 34 when it names the object by it.
    pub(super) fn measure_from(&self, operand: &OperandRef) -> Option<String> {
        self.distance_handle(operand).or_else(|| match operand {
            OperandRef::Direct(o) if matches!(o.scope, 0 | 3 | 8 | 9 | 25) => self.rvalue(operand),
            _ => None,
        })
    }

    pub(super) fn distance_handle(&self, operand: &OperandRef) -> Option<String> {
        let OperandRef::Direct(o) = operand else {
            return None;
        };
        // In an inherit tree `self` is refused: `me` is whatever runs the tree.
        if self.inherit {
            return match (o.scope, o.index) {
                (10, 0) => Some("stack_obj".to_owned()),
                (3, 11) => Some("me.id".to_owned()),
                _ => None,
            };
        }
        match (o.scope, o.index, self.sim) {
            (10, 0, _) => Some("stack_obj".to_owned()),
            (3, 11, true) => Some("sim".to_owned()),
            (3, 11, false) => Some("self.id".to_owned()),
            (4, 11, true) => Some("self.id".to_owned()),
            (3, 2, true) => Some("sim.container".to_owned()),
            (16, 0..=255, true) | (20, 0..=255, false) => self.rvalue(operand),
            _ => None,
        }
    }

    /// Two-statement idioms, each the exact lowering of its v2 spelling. Returns how many
    /// statements it consumed.
    ///
    /// - `local[0] := <object>; push_interaction(.., object: 0, flags: f | 2)` as
    ///   `push_interaction(.., object: <object>, flags: f)`;
    /// - in a Sim context, `temp[0] := i; scope(27, 0) := v` as
    ///   `set_dynamic_sprite(index: i, value: v)`;
    /// - `param[0] := n; sleep(param[0])` as `sleep(n)`.
    pub(super) fn pair(&mut self, rest: &[Stmt], out: &mut Out) -> Option<usize> {
        let [first, second, ..] = rest else {
            return None;
        };
        let id = self.next_id;
        if self.forced_raw(id) || self.forced_raw(id + 1) {
            return None;
        }
        let set = assigned_to;
        let text = if let Some(object) = set(first, 25, 0)
            && let Stmt::Primitive {
                prim:
                    PrimitiveCall::PushInteraction {
                        menu,
                        object_slot: LocalRef::Index(0),
                        priority,
                        flags,
                        icon_local: LocalRef::Index(0),
                    },
                branches: None,
                ..
            } = second
            && flags & 0x03 == 0x02
        {
            let object = match object {
                OperandRef::Direct(Operand {
                    scope: 3,
                    index: 11,
                }) if self.sim => "sim",
                OperandRef::Direct(Operand {
                    scope: 3,
                    index: 11,
                }) => "self",
                OperandRef::Direct(Operand {
                    scope: 10,
                    index: 0,
                }) if self.sim => "self",
                OperandRef::Direct(Operand {
                    scope: 10,
                    index: 0,
                }) => "stack_obj",
                _ => return None,
            };
            let mut chain = format!("PushInteraction::new({menu}, {object})");
            if *priority != 0 {
                chain.push_str(&format!(".priority({priority})"));
            }
            let eff_flags = flags & !0x02;
            if eff_flags != 0 {
                chain.push_str(&format!(".flags({eff_flags})"));
            }
            format!("{chain}.run();")
        } else if self.sim
            && let Some(index) = set(first, 8, 0)
            && let Some(value) = set(second, 27, 0)
        {
            let index = self.rvalue(index)?;
            let value = self.rvalue(value)?;
            if index.contains("temp[0]") || value.contains("temp[0]") {
                return None;
            }
            format!("set_dynamic_sprite({index}, {value});")
        } else if self.cursor.is_none()
            && let Some(index) = set(first, 8, 0)
            && let Stmt::Assign { lhs, op, rhs, .. } = second
        {
            let index = self.rvalue(index)?;
            let sprite = format!("stack_obj.sprite_flags[{index}]");
            let op = assign_operator(op)?;
            let (dest, source) = if is_operand(lhs, 27, 0) {
                let source = self.rvalue(rhs)?;
                // The source is read after temp[0] is set. The compiler would
                // snapshot a temp[0] operand before setting it.
                if is_operand(rhs, 8, 0) {
                    return None;
                }
                (sprite, source)
            } else if is_operand(rhs, 27, 0) {
                (self.lvalue(lhs)?, sprite)
            } else {
                return None;
            };
            format!("{dest} {op} {source};")
        } else if let Some(ticks) = set(first, 9, 0)
            && let Stmt::Primitive {
                prim: PrimitiveCall::Sleep { param_index: 0 },
                branches: None,
                ..
            } = second
        {
            let ticks = self.rvalue(ticks)?;
            if ticks.contains("param[") {
                return None;
            }
            format!("sleep({ticks});")
        } else if let Stmt::Call {
            target: CallTarget::Id(callee),
            args,
            pass_temps,
            branches: None,
            ..
        } = first
            && let Stmt::Return {
                target: Target::ReturnTrue,
                ..
            } = second
            && !self.in_handler
        {
            // A standalone call exits false on failure, so with `return true;` after it the
            // tree returns the call's result: the same node as `return f();`.
            format!("return {};", self.call(*callee, args, *pass_temps)?)
        } else {
            return None;
        };
        if !self.extra() {
            return None;
        }
        self.next_id += 2;
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(text);
        self.record(id, start, out);
        Some(2)
    }

    /// `local[a] := stack_obj; local[v] := 0; while set_to_next(person|all, dest: local[v])
    /// { .. } stack_obj := local[a];` as `for p in lot.sims() { .. }` (or `lot.objects()`).
    /// Without its own save, the loop restores from the tree's hoisted `local[a]` save
    /// (see [`hoisted_self_save`]). Returns how many statements it consumed.
    pub(super) fn for_each_loop(&mut self, rest: &[Stmt], out: &mut Out) -> Option<usize> {
        // (statements before the body, whether a restore follows it, mode, body)
        let with_save = |save: &Stmt, init, w, restore| {
            let p = for_each_parts(init, w, restore)?;
            (self_save_local(save) == Some(p.saved)).then_some((
                3,
                true,
                p.mode,
                p.stack_cursor,
                p.body,
            ))
        };
        let hoisted = |init, w, restore| {
            let p = for_each_parts(init, w, restore)?;
            (self.hoisted_save.map(|(saved, _)| saved) == Some(p.saved)).then_some((
                2,
                true,
                p.mode,
                p.stack_cursor,
                p.body,
            ))
        };
        // v2's optimizer drops a save and restore nothing reads (a restore just before
        // `return`), leaving the bare loop.
        let bare = |init, w| for_each_core(init, w, None).map(|(m, c, b)| (2, false, m, c, b));
        let (head, restores, mode, stack_cursor, body) = match rest {
            [save, init, w, restore, ..] if self_save_local(save).is_some() => {
                with_save(save, init, w, restore)
            }
            [init, w, restore, ..] => hoisted(init, w, restore).or_else(|| bare(init, w)),
            [init, w, ..] => bare(init, w),
            _ => None,
        }?;
        // The zero-local form is v2 PR F's: a tree that does not prove keeps it raw. In a
        // tree that also steps `stack_obj` itself, v2 runs the loop on a local of its own
        // (`explicit_stack_obj`), not the original's nodes ([`Plan::no_stack_for`]).
        if stack_cursor && (!self.extra() || self.plan.no_stack_for.contains(&self.tree.id)) {
            return None;
        }
        let used = head + usize::from(restores);
        let id = self.next_id;
        // The save (if any), the init and the `while` come first in pre-order; the restore
        // follows the loop body.
        let restore = restores.then_some(id + head + count_stmts(body));
        if (id..id + head).chain(restore).any(|i| self.forced_raw(i)) {
            return None;
        }
        self.next_id += head;
        self.flush_raw(out);
        let start = out.lines.len();
        let (var_name, source) = if mode == 1 {
            ("p", "lot.sims()")
        } else {
            ("o", "lot.objects()")
        };
        let suffix = if self.loop_depth > 0 {
            self.loop_depth.to_string()
        } else {
            String::new()
        };
        out.line(format!("for {var_name}{suffix} in {source} {{"));
        out.indent += 1;
        self.loop_depth += 1;
        let outer_sims = std::mem::replace(
            &mut self.sims_loop,
            (mode == 1).then(|| format!("{var_name}{suffix}")),
        );
        let outer_cursor = std::mem::replace(
            &mut self.cursor,
            stack_cursor.then(|| format!("{var_name}{suffix}")),
        );
        self.for_depth += 1;
        self.block(body, out);
        self.for_depth -= 1;
        self.cursor = outer_cursor;
        self.sims_loop = outer_sims;
        self.loop_depth -= 1;
        self.flush_raw(out);
        out.indent -= 1;
        out.line("}");
        if restores {
            self.next_id += 1;
        }
        if head == 2 && restores {
            self.hoisted_used += 1;
        }
        self.stack_for |= stack_cursor;
        self.record(id, start, out);
        Some(used)
    }

    /// `while !animate(...)` whose events can be exposed through a v2 handler.
    pub(super) fn animate_loop(
        &self,
        cond: &Condition,
        empty_body: bool,
    ) -> Option<(String, Option<String>)> {
        let Condition::Not(inner) = cond else {
            return None;
        };
        let raw = self.raw_animate(inner);
        let prim = match (inner.as_ref(), &raw) {
            (Condition::Primitive { prim, .. }, _) => prim,
            (_, Some(prim)) => prim,
            _ => return None,
        };
        if !empty_body && matches!(prim, PrimitiveCall::Animate { flags, .. } if flags & 0x20 != 0)
        {
            return None;
        }
        self.animate_parts(prim)
    }

    /// An Animate the decoder leaves a raw op because its events go past the frame (flag
    /// `0x20`, operand byte 2 at or past the tree's locals; bytes 3 and 7 zero), as the
    /// primitive it is: [`Self::animate_parts`] writes it `.event_local(N)` (v3.3 Wave 8C-2).
    pub(super) fn raw_animate(&self, c: &Condition) -> Option<PrimitiveCall> {
        let Condition::RawOp {
            opcode: 0x2c,
            operands,
            ..
        } = c
        else {
            return None;
        };
        (operands[3] == 0
            && operands[7] == 0
            && operands[5] & 0x20 != 0
            && u16::from(operands[2]) >= self.tree.frame_locals()
            && self.model.raw_animates.allows(self.tree.id)
            && self.extra())
        .then(|| PrimitiveCall::Animate {
            clip_id: u16::from_le_bytes([operands[0], operands[1]]),
            table: operands[4],
            flags: operands[5],
            events: operands[6] as i8,
            local_index: LocalRef::Index(operands[2]),
        })
    }

    fn animate_parts(&self, prim: &PrimitiveCall) -> Option<(String, Option<String>)> {
        let PrimitiveCall::Animate {
            clip_id,
            table,
            flags,
            events,
            local_index: LocalRef::Index(local),
        } = prim
        else {
            return None;
        };
        let flags_without_local = flags & !0x20;
        // Events stored past the end of the frame (v3.3 Wave 8C-2): `.event_local(N)`, which
        // the tree's `locals = K` pin (K <= N) keeps outside its frame. The compiler refuses
        // it in a tree that sleeps or whose locals reach the slot; the ladder then writes the
        // statement raw again.
        let mut outside_frame = None;
        let event_local = if flags & 0x20 != 0 {
            match self.local_name(u16::from(*local)) {
                Some(name) => Some(name),
                None if u16::from(*local) >= self.tree.frame_locals() && self.extra() => {
                    outside_frame = Some(*local);
                    None
                }
                None => return None,
            }
        } else if *local != 0 && !self.extra() {
            return None;
        } else {
            None
        };
        let mut chain = format!("Anim::new({clip_id})");
        if *table != 0 {
            chain.push_str(&format!(".table({table})"));
        }
        if flags_without_local != 0 {
            chain.push_str(&format!(".flags({flags_without_local})"));
        }
        if *events != 0 {
            chain.push_str(&format!(".events({events})"));
        }
        if let Some(slot) = outside_frame {
            chain.push_str(&format!(".event_local({slot})"));
        }
        Some((chain, event_local))
    }

    pub(super) fn animate(&self, prim: &PrimitiveCall) -> Option<String> {
        let (chain, event_local) = self.animate_parts(prim)?;
        Some(match event_local {
            Some(loc) => format!("{chain}.step(&mut {loc})"),
            None => format!("{chain}.step()"),
        })
    }

    pub(super) fn simple(&self, s: &Stmt) -> Option<String> {
        match s {
            Stmt::Assign { lhs, op, rhs, .. } => {
                if let Some(lhs) = self.flags_place(lhs)
                    && let Some(rhs) = self.flags_place(rhs)
                    && matches!(
                        op,
                        AssignOp::Set | AssignOp::BitAnd | AssignOp::BitOr | AssignOp::BitXor
                    )
                    && self.extra()
                {
                    return Some(format!("{lhs} {} {rhs};", assign_operator(op)?));
                }
                if matches!(op, AssignOp::FlagSet | AssignOp::FlagClear) && self.extra() {
                    let method = if *op == AssignOp::FlagSet {
                        "set_bit"
                    } else {
                        "clear_bit"
                    };
                    let (lhs, rhs) = (self.lvalue(lhs)?, self.rvalue(rhs)?);
                    return Some(format!("{lhs}.{method}({rhs});"));
                }
                let op = assign_operator(op)?;
                let (lhs, mut rhs) = (self.lvalue(lhs)?, self.rvalue(rhs)?);
                // `stack_obj` takes a handle: an object's data word 11 is its id.
                if lhs == "stack_obj"
                    && op == "="
                    && let Some(base) = rhs.strip_suffix(".data[11]")
                    && matches!(base, "self" | "sim" | "stack_obj" | "me")
                    && self.extra()
                {
                    rhs = format!("{base}.id");
                }
                Some(format!("{lhs} {op} {rhs};"))
            }
            // An `expr(..)` written for its operand padding is the plain assignment, or
            // `#[pad4(0xNN)] a = b;` where the tree keeps its pads (strict mode, or a behavioral
            // tree the pads make identical) and the target is a cell (`#[pad4]` refuses a local
            // or `stack_obj`, which are bare names).
            Stmt::Primitive {
                span,
                prim,
                branches: None,
            } if let Some((lhs, code, rhs)) = expr_parts(prim)
                && let Some(op) = assign_op_of(code)
                && self.extra() =>
            {
                let plain = self.simple(&Stmt::Assign {
                    span: *span,
                    lhs: lhs.clone(),
                    op,
                    rhs: rhs.clone(),
                })?;
                if let PrimitiveCall::Padded { pad, .. } = prim
                    && let Some(byte) = expression_pad_byte(pad)
                    && self.wave3()
                    && self.pads()
                    && pads_as_cell_assignment(&plain)
                {
                    return Some(format!("#[pad4({byte:#04x})] {plain}"));
                }
                Some(plain)
            }
            Stmt::Return {
                target: Target::ReturnTrue,
                ..
            } => Some("return true;".to_owned()),
            // An animation event handler is a closure: `return` there is v2's to place.
            Stmt::Return {
                target: Target::Error,
                ..
            } if self.may_panic() => Some("panic!();".to_owned()),
            Stmt::Return {
                target: Target::ReturnFalse,
                ..
            } => Some("return false;".to_owned()),
            Stmt::Break { label: Some(l), .. } => self.labelled_jump("break", l),
            Stmt::Continue { label: Some(l), .. } => self.labelled_jump("continue", l),
            Stmt::Break { .. } if self.loop_depth > 0 => Some("break;".to_owned()),
            Stmt::Continue { .. } if self.loop_depth > 0 => Some("continue;".to_owned()),
            Stmt::Call {
                target: CallTarget::Id(id),
                args,
                pass_temps,
                branches: None,
                ..
            } => {
                let call = self.call(*id, args, *pass_temps)?;
                // A standalone AIR call exits false on failure.
                Some(format!("if !{call} {{ return false; }}"))
            }
            // A type test both of whose exits go on: its result is discarded. Its object must
            // be a handle ([`Translator::type_test_object`]).
            Stmt::Primitive {
                prim: prim @ PrimitiveCall::TestObjectType { object, .. },
                branches: None,
                ..
            } if self.type_test_object(object) => {
                let test = self.prim_cond(prim)?;
                self.wave3().then(|| format!("let _ = {test};"))
            }
            Stmt::Primitive {
                prim,
                branches: None,
                ..
            } => self.prim_stmt(prim).map(|p| format!("{p};")),
            _ => None,
        }
    }
}
