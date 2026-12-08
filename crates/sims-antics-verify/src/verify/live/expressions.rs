//! The expression primitive (opcode 2).

use super::*;

impl<'a> Explorer<'a> {
    // ------------------------------------------------------------------------
    // Expression (opcode 2, `sims-vm/src/primitives/expression.rs`)
    // ------------------------------------------------------------------------

    pub(super) fn expression(
        &self,
        mut state: PathState,
        ins: &Instruction,
        interner: &mut Interner,
    ) -> Result<Vec<Step>, String> {
        let ops = &ins.operands;
        let (lhs_idx, rhs_idx) = (word_i16(ops, 0), word_i16(ops, 2));
        let (op, lhs_scope, rhs_scope) = (ops[5], ops[6], ops[7]);
        if op > 20 {
            return Err(format!("unknown expression operator {op}"));
        }
        let mut out = Vec::new();
        // The right operand is read first (`expression.rs:43`).
        let rhs = match self.read(&mut state, rhs_scope, rhs_idx, &mut out, interner)? {
            Ok(v) => v,
            Err(code) => {
                out.push(self.finish(state, Exit::Trap(code), interner));
                return Ok(out);
            }
        };
        state.scratch = Scratch::Expression;
        let lhs_loc = self.locate(&state, lhs_scope, lhs_idx)?;
        if let Loc::Trap(code) = lhs_loc {
            {
                out.push(self.finish(state, Exit::Trap(code), interner));
                return Ok(out);
            };
        }

        // Comparisons read the left operand without writing it.
        if matches!(op, 0 | 1 | 2 | 8 | 14 | 15 | 16) {
            let lhs = match self.read(&mut state, lhs_scope, lhs_idx, &mut out, interner)? {
                Ok(v) => v,
                Err(code) => {
                    out.push(self.finish(state, Exit::Trap(code), interner));
                    return Ok(out);
                }
            };
            let (atom, t, f, negated) = match op {
                0 => (Atom::Lt(rhs, lhs), ins.on_true, ins.on_false, false),
                1 => (Atom::Lt(lhs, rhs), ins.on_true, ins.on_false, false),
                2 => (eq_atom(lhs, rhs), ins.on_true, ins.on_false, false),
                14 => (Atom::Lt(lhs, rhs), ins.on_false, ins.on_true, true),
                15 => (Atom::Lt(rhs, lhs), ins.on_false, ins.on_true, true),
                16 => (eq_atom(lhs, rhs), ins.on_false, ins.on_true, true),
                _ => {
                    // Flag test: the flag index must be 0..=16 (`expression.rs:139`).
                    let Some(s) = self.guard(
                        state,
                        Atom::Lt(rhs, Val::Const(0)),
                        true,
                        0x0d,
                        &mut out,
                        interner,
                    ) else {
                        return Ok(out);
                    };
                    let Some(s) = self.guard(
                        s,
                        Atom::Lt(Val::Const(16), rhs),
                        true,
                        0x0d,
                        &mut out,
                        interner,
                    ) else {
                        return Ok(out);
                    };
                    state = s;
                    (Atom::Flag(lhs, rhs), ins.on_true, ins.on_false, false)
                }
            };
            self.branch(state, atom, (t, f), negated, &mut out, interner);
            return Ok(out);
        }

        // Writes to memory the checker does not track are events.
        if let Loc::Opaque(indirect) = lhs_loc {
            let write_keep_temps = matches!(
                lhs_scope,
                1 | 3
                    | 4
                    | 10
                    | 12
                    | 14
                    | 15
                    | 17
                    | 18
                    | 19
                    | 22
                    | 27
                    | 28
                    | 29
                    | 30
                    | 31
                    | 36
                    | 37
            );
            let write_temp_mask = if write_keep_temps {
                scope_reads_temps(lhs_scope, lhs_idx)
            } else {
                0xFF
            };
            let prefix = self.record_with_temps(
                &state,
                EventKind::Write {
                    op,
                    scope: lhs_scope,
                    idx: lhs_idx,
                    indirect,
                    rhs,
                },
                Vec::new(),
                // A global's store may run code on this object: the only writable one
                // the checker does not refuse is global 3, which in co-op mode selects a
                // person and runs PLACED on them (`memory.rs:846`,
                // `overwrites_last_result_first`). So it records the last result.
                (self.opts.observe_last_result && lhs_scope == 6).then_some(state.last_result),
                true,
                write_temp_mask,
                interner,
            );
            state.prefix = prefix;
            // Resolving, reading or storing an untracked destination may fail
            // (`expression.rs:63`, `memory.rs:797`).
            self.may_fault(&mut state, prefix, &mut out, interner);
            // The `Expression` set the scratch pointer before the store, but the store
            // can run code (selecting a Sim runs its placement callback, `memory.rs:846`)
            // that leaves it in another state. So `scratch` is whatever the write event
            // left, while tracked cells `lhs_scope` cannot alias stay in `store`
            // (`havoc_after_write`).
            if matches!(op, 11 | 17) {
                let taken = state.fork();
                for (value, mut s) in [(true, taken), (false, state)] {
                    s.prefix = interner.prefix(PrefixNode::Branch(prefix, value));
                    s.cond.push((Atom::Outcome(prefix), value));
                    Self::havoc_after_write(&mut s, lhs_scope, interner);
                    s.last_result = Some(value);
                    s.pc = if value { ins.on_true } else { ins.on_false };
                    out.push(Step::Continue(s));
                }
            } else {
                Self::havoc_after_write(&mut state, lhs_scope, interner);
                state.last_result = Some(true);
                state.pc = ins.on_true;
                out.push(Step::Continue(state));
            }
            return Ok(out);
        }

        let writable = !matches!(lhs_loc, Loc::Literal(_));
        // `=` and square root mark a local written before reading it (`expression.rs:75`);
        // the other operators read it first.
        if !matches!(op, 5 | 20) {
            self.note_unwritten_read(&mut state, lhs_loc, lhs_scope, lhs_idx, &mut out, interner);
        }
        let lhs = self
            .tracked(&state, lhs_loc, interner)
            .expect("tracked left operand");

        if matches!(op, 11 | 17) {
            let delta = if op == 11 { 1 } else { -1 };
            let value = mk_op(3, lhs, Val::Const(delta), interner);
            if !writable {
                {
                    out.push(self.finish(state, Exit::Trap(0x13), interner));
                    return Ok(out);
                };
            }
            self.write(&mut state, lhs_loc, value);
            let atom = if op == 11 {
                Atom::Lt(value, rhs)
            } else {
                Atom::Lt(rhs, value)
            };
            self.branch(
                state,
                atom,
                (ins.on_true, ins.on_false),
                false,
                &mut out,
                interner,
            );
            return Ok(out);
        }

        // Operator traps, in the order `expression.rs` checks them.
        let mut state = Some(state);
        match op {
            7 => {
                state = self.guard(
                    state.take().unwrap(),
                    eq_atom(rhs, Val::Const(0)),
                    true,
                    0x26,
                    &mut out,
                    interner,
                );
            }
            9 | 10 => {
                state = self.guard(
                    state.take().unwrap(),
                    Atom::Lt(rhs, Val::Const(0)),
                    true,
                    0x0d,
                    &mut out,
                    interner,
                );
                if let Some(s) = state.take() {
                    state = self.guard(
                        s,
                        Atom::Lt(Val::Const(16), rhs),
                        true,
                        0x0d,
                        &mut out,
                        interner,
                    );
                }
            }
            12 => {
                if !writable {
                    let s = state.take().unwrap();
                    out.push(self.finish(s, Exit::Trap(0x13), interner));
                } else {
                    state = self.guard(
                        state.take().unwrap(),
                        eq_atom(rhs, Val::Const(0)),
                        true,
                        0x26,
                        &mut out,
                        interner,
                    );
                }
            }
            20 => {
                // A negative square root needs the original's x87 policy (`expression.rs:206`).
                state = self.guard(
                    state.take().unwrap(),
                    Atom::Lt(rhs, Val::Const(0)),
                    true,
                    NEGATIVE_SQRT,
                    &mut out,
                    interner,
                );
            }
            _ => {}
        }
        let Some(mut state) = state else {
            return Ok(out);
        };
        if !writable {
            out.push(self.finish(state, Exit::Trap(0x13), interner));
            return Ok(out);
        }
        let value = mk_op(op, lhs, rhs, interner);
        self.write(&mut state, lhs_loc, value);
        state.last_result = Some(true);
        state.pc = ins.on_true;
        out.push(Step::Continue(state));
        Ok(out)
    }
}
