//! Primitive steps, event operands and operand construction.

use super::*;

impl<'a> Explorer<'a> {
    pub(super) fn primitive(
        &self,
        mut state: PathState,
        ins: &Instruction,
        interner: &mut Interner,
    ) -> Result<Vec<Step>, String> {
        let argless = self.ctx.call_reads_no_operands(ins.opcode);
        let ops = &self.operands(ins);
        let pc = usize::from(state.pc);
        match ins.opcode {
            // Random / GetDirectionTo redirect their store to Global 34 after some
            // primitives (`random.rs:38`, `direction.rs:65`).
            8 => {
                let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                let rng_scope = u16::from_le_bytes([ops[6], ops[7]]);
                if (rng_scope == 6 && word_i16(ops, 4) == 34) || dst_scope == 22 {
                    return Err(
                        "Random with Global 34 / scope 22 aliasing is not modeled".to_owned()
                    );
                }
                if let Some(steps) =
                    self.try_behavioral_random(state.clone(), ins, ops, interner)?
                {
                    return Ok(steps);
                }
            }
            11 => {
                if let Some(steps) =
                    self.try_behavioral_distance(state.clone(), ins, ops, interner)?
                {
                    return Ok(steps);
                }
            }
            26 => {
                if let Some(steps) =
                    self.try_behavioral_relationship(state.clone(), ins, ops, interner)?
                {
                    return Ok(steps);
                }
            }
            12 => {
                let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                let from_g34 = ops[4] & 1 != 0 && ops[5] == 6 && word_i16(ops, 6) == 34;
                if from_g34 || dst_scope == 22 {
                    return Err(
                        "GetDirectionTo with Global 34 / scope 22 aliasing is not modeled"
                            .to_owned(),
                    );
                }
            }
            _ => {}
        }

        let mut inline_args = Vec::new();
        let mut unknown_arity_suffix = None;
        let callee_arity = (ins.opcode >= 256)
            .then(|| {
                self.ctx
                    .callee_arities
                    .as_ref()
                    .and_then(|m| m.get(&ins.opcode).copied())
            })
            .flatten();
        if ins.opcode >= 256 && *ops != [0xFF; 8] {
            match callee_arity {
                Some(arity) if arity <= 4 => {}
                Some(arity) => {
                    inline_args = collect_inline_call_arg_bytes(self.bhav, pc, arity * 2)
                        .ok_or_else(|| {
                            format!(
                                "call #{} at node {pc} needs {arity} inline arguments past the end of tree {}",
                                ins.opcode, self.bhav.id
                            )
                        })?;
                }
                None => {
                    let mut suffix = Vec::new();
                    for next in self.bhav.instructions.iter().skip(pc + 1) {
                        suffix.extend_from_slice(&next.opcode.to_le_bytes());
                        suffix.push(next.on_true);
                        suffix.push(next.on_false);
                        suffix.extend_from_slice(&next.operands);
                    }
                    unknown_arity_suffix = Some(suffix);
                }
            }
        }

        // What the primitive reads from the frame, and which frame slots it may write.
        let mut frame = Vec::new();
        // A call to a tree that overwrites some parameters unseen passes the others by
        // value, from its operand words or the temps (`interpreter.rs:1539`).
        let dead_args = self.ctx.dead_args(self.bhav.id, ins.opcode);
        if let (Some(dead), Some(arity)) = (dead_args, callee_arity) {
            let from_temps = *ops == [0xFF; 8];
            let mut args = Vec::with_capacity(arity);
            for i in 0..arity {
                args.push(if dead.contains(&i) {
                    None
                } else if from_temps {
                    let temp = Loc::Tracked(Cell::Temp(i as i16));
                    Some(
                        self.tracked(&state, temp, interner)
                            .expect("temps are tracked"),
                    )
                } else {
                    Some(Val::Const(word_i16(ops, 2 * i)))
                });
            }
            frame.push(FrameVal::CallArgs(args));
        }
        let mut written: BTreeSet<(u8, i16)> = BTreeSet::new();
        let in_frame = |scope: u8, idx: i16| match scope {
            9 => idx >= 0 && (idx as usize) < self.args,
            25 => idx >= 0 && (idx as usize) < self.locals,
            _ => false,
        };
        let fit = |scope: u8, idx: i16| {
            if in_frame(scope, idx) {
                return Ok(());
            }
            let count = if scope == 9 { self.args } else { self.locals };
            Err(Outside(i32::from(idx) - count as i32))
        };
        let slot_val = |state: &PathState, scope: u8, idx: i16| match scope {
            9 => state.params[idx as usize],
            _ => state.locals[idx as usize],
        };
        // Generic operands read by value replace both their frame reads and, below,
        // the local numbers `value_read_locals` would show by value.
        let value_ops = self.value_operands(&state, ins.opcode, ops, interner);
        let by_value = if value_ops.is_some() {
            BTreeSet::new()
        } else {
            self.value_read_locals(ins.opcode, ops)
        };
        if let Some(value_ops) = &value_ops {
            frame.extend(value_ops.iter().map(|v| FrameVal::Value(v.val)));
        }
        // The locals renamable operands name, and which of them the event shows by value
        // and keys writes to by operand instead of slot (`local_names`).
        let value_bytes: BTreeSet<usize> = value_ops
            .iter()
            .flatten()
            .flat_map(|v| v.bytes.iter().copied())
            .collect();
        let (renamable, local_names) =
            match self.local_names(ins.opcode, ops, &by_value, &value_bytes) {
                Some((positions, names)) => (positions, Some(names)),
                None => (Vec::new(), None),
            };
        let mut shown_by_value = by_value.clone();
        let mut renamed_writes: BTreeMap<i16, u8> = BTreeMap::new();
        if let Some(names) = &local_names {
            for (&pos, name) in renamable.iter().zip(names) {
                match *name {
                    LocalName::Read => {
                        shown_by_value.insert(pos.get(ops));
                    }
                    LocalName::Written(k) => {
                        shown_by_value.insert(pos.get(ops));
                        renamed_writes.insert(pos.get(ops), k);
                    }
                    LocalName::Exact(_) => {}
                }
            }
        }
        for frame_use in primitive_frame_uses(ins.opcode, ops) {
            match frame_use {
                FrameUse::Read(scope, idx, _)
                    if value_ops
                        .as_ref()
                        .is_some_and(|vs| vs.iter().any(|v| (v.scope, v.idx) == (scope, idx))) => {}
                FrameUse::Read(scope, idx, _) | FrameUse::Dst(scope @ 22, idx, _) => {
                    let scope = if scope == 22 { 9 } else { scope };
                    if matches!(scope, 9 | 25) {
                        let val = fit(scope, idx).map(|()| slot_val(&state, scope, idx));
                        let unwritten = val.is_ok() && scope == 25 && state.unwritten[idx as usize];
                        let shown = if scope == 25 && shown_by_value.contains(&idx) {
                            BY_VALUE
                        } else {
                            idx
                        };
                        frame.push(FrameVal::Read(scope, shown, val, unwritten));
                    }
                }
                FrameUse::Dst(scope, idx, _) => {
                    if matches!(scope, 9 | 25) {
                        let shown = if scope == 25 && renamed_writes.contains_key(&idx) {
                            BY_VALUE
                        } else {
                            idx
                        };
                        frame.push(FrameVal::Dst(scope, shown, fit(scope, idx)));
                        written.insert((scope, idx));
                    }
                }
                FrameUse::AllLocals(_) => {
                    frame.push(match self.ctx.text_reads(self.bhav.id, ins.opcode, ops) {
                        Some(slots) => FrameVal::TextLocals(
                            slots
                                .into_iter()
                                .map(|idx| {
                                    let val = fit(25, idx).map(|()| slot_val(&state, 25, idx));
                                    let unwritten = val.is_ok() && state.unwritten[idx as usize];
                                    (idx, val, unwritten)
                                })
                                .collect(),
                        ),
                        None => FrameVal::AllLocals(state.locals.clone(), state.unwritten.clone()),
                    });
                }
                FrameUse::WholeFrame => {
                    frame.push(FrameVal::WholeFrame(
                        state.params.clone(),
                        state.locals.clone(),
                        state.unwritten.clone(),
                    ));
                    written.extend((0..self.args).map(|i| (9, i as i16)));
                    written.extend((0..self.locals).map(|i| (25, i as i16)));
                }
            }
        }
        // With no parameters, Set To Next mode 6 reads `local[0]` where the frame-use
        // table lists `param[0]` (`set_to_next_word0_local`): its value, by number.
        if self.set_to_next_word0_local(ins.opcode, ops) {
            let val = fit(25, 0).map(|()| slot_val(&state, 25, 0));
            let unwritten = val.is_ok() && state.unwritten[0];
            frame.push(FrameVal::Read(25, 0, val, unwritten));
        }
        // Special Effect naming a caption formats its text, which may read any local
        // (`caption_reads_locals`); the frame-use table lists only the duration.
        if caption_reads_locals(ins.opcode, ops) {
            frame.push(FrameVal::AllLocals(
                state.locals.clone(),
                state.unwritten.clone(),
            ));
        }
        written.extend(primitive_frame_writes(ins.opcode, ops));
        written.extend(self.unlisted_frame_writes(ins.opcode, ops));
        written.retain(|&(scope, idx)| in_frame(scope, idx));
        if let Some(names) = local_names {
            frame.push(FrameVal::Locals(names));
        }

        // A primitive that cannot observe the scratch-pointer state does not record it
        // (`scratch_effect`); one that sets it first leaves its value at a fault too.
        let scratch_effect = if ins.opcode < 256 {
            scratch_effect(ins.opcode, ops)
        } else {
            None
        };
        if let Some(Some(set)) = scratch_effect {
            state.scratch = set;
        }

        // In behavioral mode, built-in primitives that never yield, run trees, or write
        // `me.temps` (`builtin_temp_reads_no_write`) and direct private callees with
        // known `(may_read, may_write)` temp effects (`callee_temp_effects`) only observe
        // and havoc the temps they may touch.
        let (prim_temp_mask, prim_temp_havoc) = if self.opts.behavioral {
            if ins.opcode < 256 {
                match builtin_temp_reads_no_write(ins.opcode, ops) {
                    // The values the event records are all such a primitive reads of
                    // the temps (`value_operands`).
                    Some(_) if value_ops.is_some() => (0, 0u8),
                    Some(read_mask) => (read_mask, 0u8),
                    None => (0xFF, 0xFF),
                }
            } else if let Some((may_read, may_write)) =
                self.ctx.callee_temp_effects(self.bhav.id, ins.opcode)
            {
                let arg_temps = if *ops == [0xFF; 8] {
                    arity_temp_mask(callee_arity)
                } else {
                    0
                };
                let touched = may_read | may_write | arg_temps;
                (touched, touched)
            } else {
                (0xFF, 0xFF)
            }
        } else {
            (0xFF, 0xFF)
        };

        let frame_has_locals = frame.iter().any(|f| matches!(f, FrameVal::Locals(_)));
        let prefix = self.record_with_temps(
            &state,
            EventKind::Primitive {
                // The behavioral relation observes neither the node a yield leaves the
                // frame at nor where in frame storage a callee's frame starts.
                node: if self.opts.behavioral { 0 } else { state.pc },
                opcode: ins.opcode,
                operands: {
                    let mut operands = event_operands(ins.opcode, *ops);
                    if dead_args.is_some() {
                        operands = [0; 8];
                    }
                    // Reached through `FrameVal::Value` instead (`value_operands`).
                    if let Some(value_ops) = &value_ops {
                        for v in value_ops {
                            for &at in v.bytes {
                                operands[at] = 0;
                            }
                        }
                    }
                    // Reached through `Read(25, BY_VALUE, ..)` instead (`value_read_locals`).
                    if !by_value.is_empty() {
                        for (pos, _) in local_operands(ins.opcode, ops) {
                            if by_value.contains(&pos.get(ops)) {
                                let _ = pos.set(&mut operands, 0);
                            }
                        }
                    }
                    // Reached through `FrameVal::Locals` instead (`local_names`).
                    if frame_has_locals {
                        for pos in &renamable {
                            let _ = pos.set(&mut operands, 0);
                        }
                    }
                    operands
                },
                inline_args,
                unknown_arity_suffix,
                callee_arity,
                argless,
                caller_frame: if self.opts.behavioral {
                    (0, 0)
                } else {
                    (self.args, self.locals)
                },
            },
            frame,
            // When faults are assumed not to expose it, a node that sets the last
            // result before anything reads it hides the value it had. Each side
            // records the value unless its own node hides it, so two values are
            // equated only when both sides hide them.
            (self.opts.observes_last_result()
                && (self.opts.observes_fault_last_result()
                    || !self.ctx.overwrites_last_result(self.bhav.id, ins)))
            .then_some(state.last_result),
            scratch_effect.is_none(),
            prim_temp_mask,
            interner,
        );
        state.prefix = prefix;
        if let Some(at) = state.at.as_mut() {
            at.event = Some(prefix);
        }
        if self.stop_at_primitive {
            // Only the history up to this event and the condition for reaching it matter.
            return Ok(vec![self.finish(state, Exit::PrimitiveFault, interner)]);
        }

        let mut out = Vec::new();
        // Any primitive or call may fault: Random with a zero range (`random.rs`), a
        // bad operand, a missing object or tree, a trap in a tree it runs. The checker
        // does not model when, so each one gets a faulting path whose condition is a
        // fresh atom of the event: two trees agree on it only for the same event from
        // the same history, and their faults are equal only from the same state at the
        // same node ([`FaultPoint`]).
        let faults = interner.prefix(PrefixNode::Fault(prefix));
        out.push(self.finish_branch(
            &state,
            (Atom::Outcome(faults), true),
            None,
            Exit::PrimitiveFault,
            interner,
        ));
        state.cond.push((Atom::Outcome(faults), false));

        // Random never takes its false branch: it succeeds or faults (`random.rs`). Nor, in
        // behavioral mode, does a call to a private tree that never returns `false`
        // (`LiveContext::never_false_callees`).
        let never_false_call =
            self.opts.behavioral && self.ctx.never_false_call(self.bhav.id, ins.opcode);
        let outcomes: Vec<(Option<bool>, u8)> = if never_branches_false(ins) || never_false_call {
            vec![(None, ins.on_true)]
        } else {
            vec![(Some(true), ins.on_true), (Some(false), ins.on_false)]
        };
        let last = outcomes.len() - 1;
        let mut state = Some(state);
        for (i, (outcome, target)) in outcomes.into_iter().enumerate() {
            // The last outcome takes the state itself; the others take a fork.
            let mut s = match (i == last, &state) {
                (false, Some(state)) => state.fork(),
                _ => state.take().expect("one state per outcome"),
            };
            if let Some(value) = outcome {
                s.prefix = interner.prefix(PrefixNode::Branch(prefix, value));
                s.cond.push((Atom::Outcome(prefix), value));
            }
            for &(scope, idx) in &written {
                // Random Number's only write is its destination, which it always stores
                // its draw in when it takes its one branch (`random.rs`; the global-34
                // redirect is refused above). The draw depends on the world and the
                // range, which the event records, so not on the slot.
                if ins.opcode == 8 {
                    let new = interner.sym(SymKey::Drawn(s.prefix));
                    match scope {
                        9 => s.params[idx as usize] = new,
                        _ => {
                            s.locals[idx as usize] = new;
                            s.unwritten[idx as usize] = false;
                        }
                    }
                    continue;
                }
                let old = slot_val(&s, scope, idx);
                // A local the event shows by value is keyed by the operand that first
                // names it (`local_names`).
                let key = match renamed_writes.get(&idx) {
                    Some(&k) if scope == 25 => renamed_write(k),
                    _ => idx,
                };
                let new = interner.sym(SymKey::FrameMaybe(s.prefix, scope, key, old));
                match scope {
                    9 => s.params[idx as usize] = new,
                    _ => s.locals[idx as usize] = new,
                }
            }
            let scratch = s.scratch;
            Self::havoc_with_temp_mask(&mut s, prim_temp_havoc);
            if scratch_effect.is_some() {
                s.scratch = scratch;
            }
            s.last_result = Some(outcome.unwrap_or(true));
            s.pc = target;
            out.push(Step::Continue(s));
        }
        Ok(out)
    }
}

/// The operand bytes a primitive event compares: [`canonicalize_primitive_operands`],
/// and also Animate's event local (byte 2), which the VM reads only with flag 0x20
/// (`animate.rs:271`).
///
/// This is narrower than the canonical operands on purpose. `pad` clauses and lifting use
/// those, and a call before the node may read byte 2 as an inline argument. The call's
/// event records that read itself (`inline_args`).
fn event_operands(opcode: u16, ops: [u8; 8]) -> [u8; 8] {
    let mut out = canonicalize_primitive_operands(opcode, ops);
    if opcode == 44 && ops[5] & 0x20 == 0 {
        out[2] = 0;
    }
    out
}

/// `lhs op rhs` for an assignment operator, folded when both are literals
/// (`expression.rs:181`), and otherwise in a canonical form. Every rewrite holds for all
/// 16-bit values in `sims-vm`'s arithmetic, where each operator computes in 32 bits on
/// sign-extended words and the store keeps the low 16 bits (`expression.rs:181`), so `+`,
/// `-` and `*` wrap modulo 2^16 and the bit operators act on the 16 bits alone:
///
/// - identities: `x + 0`, `x - 0`, `x * 1`, `x / 1`, `x | 0`, `x ^ 0`, `x & -1`, `x & x`
///   and `x | x` are `x`; Set Flag and Clear Flag of flag 0 change only bit 31, which
///   the store drops, so they are `x` too;
/// - annihilators: `x * 0`, `x & 0`, `x - x`, `x ^ x`, `x % 1` and `x % -1` are 0, and
///   `x | -1` is -1;
/// - constants gather: `x - c` is `x + (-c)` (wrapping; `-(-32768)` is `-32768`, and
///   `x + 32768` is `x - 32768` modulo 2^16), and `(x + c1) + c2`, `(x * c1) * c2`,
///   `(x & c1) & c2`, `(x | c1) | c2` and `(x ^ c1) ^ c2` fold their constants;
/// - Set Flag and Clear Flag of the same flag `s` (`1..=16`) twice in a row keep only the
///   last one;
/// - `+`, `*`, `&`, `|` and `^` commute, so their operands are kept in order;
/// - a square root reads only its right operand, and stores 0 for a negative one.
///
/// The integration tests check each of these in `sims-vm` for every 16-bit `x`
/// (`tests/integration/algebra_reads.rs`).
pub(super) fn mk_op(op: u8, lhs: Val, rhs: Val, interner: &mut Interner) -> Val {
    if op == 5 {
        return rhs;
    }
    // A square root's value depends on its right operand alone (`expression.rs:240`).
    let lhs = if op == 20 { Val::Const(0) } else { lhs };
    if let (Val::Const(l), Val::Const(r)) = (lhs, rhs)
        && let Some(v) = fold(op, l, r)
    {
        return Val::Const(v);
    }
    // Identities and annihilators that hold for every 16-bit value.
    match (op, lhs, rhs) {
        (3 | 4 | 18 | 19, x, Val::Const(0))
        | (3 | 18 | 19, Val::Const(0), x)
        | (6 | 7, x, Val::Const(1))
        | (6, Val::Const(1), x)
        | (13, x, Val::Const(-1))
        | (13, Val::Const(-1), x)
        | (9 | 10, x, Val::Const(0)) => return x,
        (6 | 13, _, Val::Const(0)) | (6 | 13, Val::Const(0), _) | (12, _, Val::Const(1 | -1)) => {
            return Val::Const(0);
        }
        (18, _, Val::Const(-1)) | (18, Val::Const(-1), _) => return Val::Const(-1),
        (13 | 18, x, y) if x == y => return x,
        (4 | 19, x, y) if x == y => return Val::Const(0),
        // `x - c` is `x + (-c)`.
        (4, x, Val::Const(c)) => return mk_op(3, x, Val::Const(c.wrapping_neg()), interner),
        _ => {}
    }
    // Constants gather: `(x op c1) op c2` is `x op (c1 op c2)` for the associative ones.
    if matches!(op, 3 | 6 | 13 | 18 | 19) {
        let split = |v: Val, interner: &Interner| match v {
            Val::Sym(s) => match *interner.key(s) {
                SymKey::Op(o, Val::Const(c), x) if o == op => Some((c, x)),
                _ => None,
            },
            Val::Const(_) => None,
        };
        let gathered = match (lhs, rhs) {
            (Val::Const(c2), other) | (other, Val::Const(c2)) => {
                split(other, interner).map(|(c1, x)| (fold(op, c1, c2), x))
            }
            _ => None,
        };
        if let Some((Some(c), x)) = gathered {
            return mk_op(op, x, Val::Const(c), interner);
        }
    }
    // Set Flag and Clear Flag of one flag overwrite each other.
    if matches!(op, 9 | 10)
        && let (Val::Sym(s), Val::Const(f)) = (lhs, rhs)
        && (1..=16).contains(&f)
        && let SymKey::Op(9 | 10, x, Val::Const(g)) = *interner.key(s)
        && g == f
    {
        return mk_op(op, x, rhs, interner);
    }
    let (a, b) = if matches!(op, 3 | 6 | 13 | 18 | 19) && rhs < lhs {
        (rhs, lhs)
    } else {
        (lhs, rhs)
    };
    interner.sym(SymKey::Op(op, a, b))
}
