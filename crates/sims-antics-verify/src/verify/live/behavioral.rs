//! Safe tracked destinations and reads, and behavioral models of the random, distance and relationship primitives.

use super::*;

impl<'a> Explorer<'a> {
    // ------------------------------------------------------------------------
    // Primitives and subroutine calls
    // ------------------------------------------------------------------------

    /// Resolves a safe, never-faulting, no-callback writable destination (`Temp(0..8)`,
    /// `Local(0..locals)`, `Param(0..args)`, or `Attr(0..my_attribute_count)`).
    fn safe_tracked_dst(&self, scope: u8, idx: i16) -> Option<Loc> {
        let in_range = |count: usize| idx >= 0 && (idx as usize) < count;
        match scope {
            8 if (0..TEMP_COUNT).contains(&idx) => Some(Loc::Tracked(Cell::Temp(idx))),
            25 if in_range(self.locals) => Some(Loc::Local(idx as usize)),
            9 if in_range(self.args) => Some(Loc::Param(idx as usize)),
            0 if in_range(self.ctx.my_attribute_count) => Some(Loc::Tracked(Cell::Attr(idx))),
            _ => None,
        }
    }

    /// Resolves a safe, never-faulting readable value for behavioral primitive modeling
    /// (excluding unwritten locals, traps, Global 34, and opaque scopes; my data words,
    /// the pure globals, [`PURE_GLOBALS`], and person data words whose read is pure on
    /// this path, [`MY_PERSON_WORDS`], count).
    fn safe_tracked_read(
        &self,
        state: &PathState,
        scope: u8,
        idx: i16,
        interner: &mut Interner,
    ) -> Result<Option<Val>, String> {
        if scope == 3 && (0..MY_DATA_WORDS).contains(&idx) && idx != MY_DATA_LOCKOUT {
            return Ok(Some(interner.sym(SymKey::MyData(state.prefix, idx))));
        }
        if self.pure_global(scope, idx) {
            return Ok(Some(interner.sym(SymKey::Global(state.prefix, idx))));
        }
        if let Some(v) = self.pure_my_person(state, scope, idx, interner) {
            return Ok(Some(v));
        }
        let loc = self.locate(state, scope, idx)?;
        if let Loc::Local(i) = loc
            && state.unwritten[i]
        {
            return Ok(None);
        }
        Ok(self.tracked(state, loc, interner))
    }

    /// Behavioral-mode symbolic model of `RandomNumber` (opcode 8, `random.rs`) when its
    /// destination is a safe tracked cell (`Temp`, `Local`, `Param`, or `Attr`).
    /// Returns `Ok(None)` to fall back to the generic primitive handler.
    pub(super) fn try_behavioral_random(
        &self,
        mut state: PathState,
        ins: &Instruction,
        ops: &[u8; 8],
        interner: &mut Interner,
    ) -> Result<Option<Vec<Step>>, String> {
        if !self.opts.behavioral {
            return Ok(None);
        }
        let dst_idx = word_i16(ops, 0);
        let Ok(dst_scope) = u8::try_from(u16::from_le_bytes([ops[2], ops[3]])) else {
            return Ok(None);
        };
        let Some(dst_loc) = self.safe_tracked_dst(dst_scope, dst_idx) else {
            return Ok(None);
        };
        let rng_idx = word_i16(ops, 4);
        let Ok(rng_scope) = u8::try_from(u16::from_le_bytes([ops[6], ops[7]])) else {
            return Ok(None);
        };
        // Global 34 / scope 22 aliasing is already rejected before this helper runs.
        let (range, temp_mask) =
            if let Some(val) = self.safe_tracked_read(&state, rng_scope, rng_idx, interner)? {
                (RandomRange::Tracked(val), 0u8)
            } else {
                match self.locate(&state, rng_scope, rng_idx)? {
                    Loc::Opaque(indirect) => (
                        RandomRange::Opaque {
                            scope: rng_scope,
                            idx: rng_idx,
                            indirect,
                        },
                        scope_reads_temps(rng_scope, rng_idx),
                    ),
                    _ => return Ok(None),
                }
            };
        // `random.rs:22` sets the scratch pointer before resolving destination or range.
        state.scratch = Scratch::ArgSlot;
        let last_result = (self.opts.observe_last_result
            && (self.opts.observe_fault_last_result
                || !self.ctx.overwrites_last_result(self.bhav.id, ins)))
        .then_some(state.last_result);
        let prefix = self.record_with_temps(
            &state,
            EventKind::RandomDraw { range },
            Vec::new(),
            last_result,
            false,
            temp_mask,
            interner,
        );
        state.prefix = prefix;
        if let Some(at) = state.at.as_mut() {
            at.event = Some(prefix);
        }
        if self.stop_at_primitive {
            return Ok(Some(vec![self.finish(
                state,
                Exit::PrimitiveFault,
                interner,
            )]));
        }
        let mut out = Vec::new();
        let faults = interner.prefix(PrefixNode::Fault(prefix));
        out.push(self.finish_branch(
            &state,
            (Atom::Outcome(faults), true),
            None,
            Exit::PrimitiveFault,
            interner,
        ));
        state.cond.push((Atom::Outcome(faults), false));
        // `random.rs` never takes its false branch: on success it stores `Drawn(prefix)`
        // into `dst_loc` alone and leaves every other cell untouched.
        let drawn = interner.sym(SymKey::Drawn(state.prefix));
        self.write(&mut state, dst_loc, drawn);
        state.last_result = Some(true);
        state.pc = ins.on_true;
        out.push(Step::Continue(state));
        Ok(Some(out))
    }

    /// Behavioral-mode symbolic model of `GetDistanceTo` (opcode 11, `distance.rs`) when
    /// its destination temp index is in `0..8`.
    pub(super) fn try_behavioral_distance(
        &self,
        mut state: PathState,
        ins: &Instruction,
        ops: &[u8; 8],
        interner: &mut Interner,
    ) -> Result<Option<Vec<Step>>, String> {
        if !self.opts.behavioral {
            return Ok(None);
        }
        let temp_idx = word_i16(ops, 0);
        if !(0..TEMP_COUNT).contains(&temp_idx) {
            return Ok(None);
        }
        let (from_scope, from_idx) = if ops[2] & 1 != 0 {
            (ops[3], word_i16(ops, 4))
        } else {
            (3, 11)
        };
        if from_scope == 6 && from_idx == 34 {
            return Err("GetDistanceTo with Global 34 is not modeled".to_owned());
        }
        let (from, temp_mask) =
            if let Some(val) = self.safe_tracked_read(&state, from_scope, from_idx, interner)? {
                (DistanceFrom::Tracked(val), 0u8)
            } else {
                match self.locate(&state, from_scope, from_idx)? {
                    Loc::Opaque(indirect) => (
                        DistanceFrom::Opaque {
                            scope: from_scope,
                            idx: from_idx,
                            indirect,
                        },
                        scope_reads_temps(from_scope, from_idx),
                    ),
                    _ => return Ok(None),
                }
            };
        let stack_object = self
            .tracked(&state, Loc::Tracked(Cell::StackObj), interner)
            .expect("the stack object is tracked");
        let last_result = (self.opts.observe_last_result
            && (self.opts.observe_fault_last_result
                || !self.ctx.overwrites_last_result(self.bhav.id, ins)))
        .then_some(state.last_result);
        let prefix = self.record_with_temps(
            &state,
            EventKind::DistanceTo { from, stack_object },
            Vec::new(),
            last_result,
            false,
            temp_mask,
            interner,
        );
        state.prefix = prefix;
        if let Some(at) = state.at.as_mut() {
            at.event = Some(prefix);
        }
        if self.stop_at_primitive {
            return Ok(Some(vec![self.finish(
                state,
                Exit::PrimitiveFault,
                interner,
            )]));
        }
        let mut out = Vec::new();
        let faults = interner.prefix(PrefixNode::Fault(prefix));
        out.push(self.finish_branch(
            &state,
            (Atom::Outcome(faults), true),
            None,
            Exit::PrimitiveFault,
            interner,
        ));
        state.cond.push((Atom::Outcome(faults), false));
        let dist = interner.sym(SymKey::EventValue(state.prefix));
        state.store.insert(Cell::Temp(temp_idx), dist);
        state.last_result = Some(true);
        state.pc = ins.on_true;
        out.push(Step::Continue(state));
        Ok(Some(out))
    }

    /// Behavioral-mode symbolic model of `Relationship` (opcode 26, `relationship.rs`)
    /// when its value/destination operand (and optional direction-2/3 local) are safe and
    /// tracked.
    pub(super) fn try_behavioral_relationship(
        &self,
        mut state: PathState,
        ins: &Instruction,
        ops: &[u8; 8],
        interner: &mut Interner,
    ) -> Result<Option<Vec<Step>>, String> {
        if !self.opts.behavioral {
            return Ok(None);
        }
        let column = ops[0];
        let direction = ops[1];
        let flags = ops[2];
        let writing = (flags & 4) != 0;
        let fail_if_missing = (flags & 1) != 0;
        let named = if matches!(direction, 2 | 3) {
            let local = usize::from(ops[3]);
            if local >= self.locals || state.unwritten[local] {
                return Ok(None);
            }
            Some(state.locals[local])
        } else {
            None
        };
        let val_scope = ops[4];
        let val_idx = word_i16(ops, 6);
        let stack_object = self
            .tracked(&state, Loc::Tracked(Cell::StackObj), interner)
            .expect("the stack object is tracked");
        let (kind, dst_loc) = if writing {
            let Some(value) = self.safe_tracked_read(&state, val_scope, val_idx, interner)? else {
                return Ok(None);
            };
            (
                EventKind::RelationshipWrite {
                    column,
                    direction,
                    flags,
                    named,
                    stack_object,
                    value,
                },
                None,
            )
        } else {
            let Some(dst) = self.safe_tracked_dst(val_scope, val_idx) else {
                return Ok(None);
            };
            (
                EventKind::RelationshipRead {
                    column,
                    direction,
                    flags,
                    named,
                    stack_object,
                },
                Some(dst),
            )
        };
        let last_result = (self.opts.observe_last_result && self.opts.observe_fault_last_result)
            .then_some(state.last_result);
        // `relationship.rs` never reads `scratch_ptr` (our operand is never Global 34)
        // and never reads `me.temps` beyond the already-evaluated `value` above.
        let prefix =
            self.record_with_temps(&state, kind, Vec::new(), last_result, false, 0, interner);
        state.prefix = prefix;
        if let Some(at) = state.at.as_mut() {
            at.event = Some(prefix);
        }
        if self.stop_at_primitive {
            return Ok(Some(vec![self.finish(
                state,
                Exit::PrimitiveFault,
                interner,
            )]));
        }
        let mut out = Vec::new();
        let faults = interner.prefix(PrefixNode::Fault(prefix));
        // Because the value/dst operand is guaranteed safe and never faults, any fault
        // happens before `relationship.rs:173` sets `SCRATCH_PTR_SET`.
        out.push(self.finish_branch(
            &state,
            (Atom::Outcome(faults), true),
            None,
            Exit::PrimitiveFault,
            interner,
        ));
        state.cond.push((Atom::Outcome(faults), false));

        if fail_if_missing {
            let mut s_true = state.fork();
            s_true.prefix = interner.prefix(PrefixNode::Branch(prefix, true));
            s_true.cond.push((Atom::Outcome(prefix), true));
            s_true.scratch = Scratch::Relationship;
            if let Some(dst) = dst_loc {
                let v = interner.sym(SymKey::EventValue(s_true.prefix));
                self.write(&mut s_true, dst, v);
            }
            s_true.last_result = Some(true);
            s_true.pc = ins.on_true;
            out.push(Step::Continue(s_true));

            // False branch returns at `relationship.rs:162` before touching scratch or dst.
            let mut s_false = state;
            s_false.prefix = interner.prefix(PrefixNode::Branch(prefix, false));
            s_false.cond.push((Atom::Outcome(prefix), false));
            s_false.last_result = Some(false);
            s_false.pc = ins.on_false;
            out.push(Step::Continue(s_false));
        } else {
            state.scratch = Scratch::Relationship;
            if let Some(dst) = dst_loc {
                let v = interner.sym(SymKey::EventValue(state.prefix));
                self.write(&mut state, dst, v);
            }
            state.last_result = Some(true);
            state.pc = ins.on_true;
            out.push(Step::Continue(state));
        }
        Ok(Some(out))
    }
}
