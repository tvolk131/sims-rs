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
        let by_value = self.value_read_locals(ins.opcode, ops);
        for frame_use in primitive_frame_uses(ins.opcode, ops) {
            match frame_use {
                FrameUse::Read(scope, idx, _) | FrameUse::Dst(scope @ 22, idx, _) => {
                    let scope = if scope == 22 { 9 } else { scope };
                    if matches!(scope, 9 | 25) {
                        let val = fit(scope, idx).map(|()| slot_val(&state, scope, idx));
                        let unwritten = val.is_ok() && scope == 25 && state.unwritten[idx as usize];
                        let shown = if scope == 25 && by_value.contains(&idx) {
                            BY_VALUE
                        } else {
                            idx
                        };
                        frame.push(FrameVal::Read(scope, shown, val, unwritten));
                    }
                }
                FrameUse::Dst(scope, idx, _) => {
                    if matches!(scope, 9 | 25) {
                        frame.push(FrameVal::Dst(scope, idx, fit(scope, idx)));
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
        written.extend(primitive_frame_writes(ins.opcode, ops));
        written.retain(|&(scope, idx)| in_frame(scope, idx));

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
                    // Reached through `Read(25, BY_VALUE, ..)` instead (`value_read_locals`).
                    if !by_value.is_empty() {
                        for (pos, _) in local_operands(ins.opcode, ops) {
                            if by_value.contains(&pos.get(ops)) {
                                let _ = pos.set(&mut operands, 0);
                            }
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
            (self.opts.observe_last_result
                && (self.opts.observe_fault_last_result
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
        let outcomes: Vec<(Option<bool>, u8)> =
            if is_always_true_instruction(ins) || ins.opcode == 8 || never_false_call {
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
                let new = interner.sym(SymKey::FrameMaybe(s.prefix, scope, idx, old));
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
/// (`expression.rs:181`).
pub(super) fn mk_op(op: u8, lhs: Val, rhs: Val, interner: &mut Interner) -> Val {
    if op == 5 {
        return rhs;
    }
    if let (Val::Const(l), Val::Const(r)) = (lhs, rhs) {
        let (l32, r32) = (i32::from(l), i32::from(r));
        let folded = match op {
            3 => Some(l32 + r32),
            4 => Some(l32 - r32),
            6 => Some(l32.wrapping_mul(r32)),
            7 if r32 != 0 => Some(l32 / r32),
            9 if (0..=16).contains(&r32) => Some(l32 | flag_bit(r32)),
            10 if (0..=16).contains(&r32) => Some(l32 & !flag_bit(r32)),
            12 if r32 != 0 => Some(i32::from(l.wrapping_abs()) % i32::from(r.wrapping_abs())),
            13 => Some(l32 & r32),
            18 => Some(l32 | r32),
            19 => Some(l32 ^ r32),
            20 if r32 >= 0 => Some((r32 as u32).isqrt() as i32),
            _ => None,
        };
        if let Some(v) = folded {
            return Val::Const(v as i16);
        }
    }
    // Identities that hold for every 16-bit value.
    match (op, lhs, rhs) {
        (3 | 4 | 18 | 19, x, Val::Const(0)) => return x,
        (3 | 18 | 19, Val::Const(0), x) => return x,
        (6, x, Val::Const(1)) | (6, Val::Const(1), x) => return x,
        (13 | 18, x, y) if x == y => return x,
        (4 | 19, x, y) if x == y => return Val::Const(0),
        _ => {}
    }
    let (a, b) = if matches!(op, 3 | 6 | 13 | 18 | 19) && rhs < lhs {
        (rhs, lhs)
    } else {
        (lhs, rhs)
    };
    interner.sym(SymKey::Op(op, a, b))
}
