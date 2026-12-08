//! Locating, reading and writing tracked state, havoc, guards and branches.

use super::*;

impl<'a> Explorer<'a> {
    // ------------------------------------------------------------------------
    // Operands
    // ------------------------------------------------------------------------

    pub(super) fn locate(&self, state: &PathState, scope: u8, idx: i16) -> Result<Loc, String> {
        let in_range = |count: usize| idx >= 0 && (idx as usize) < count;
        Ok(match scope {
            7 => Loc::Literal(idx),
            9 if in_range(self.args) => Loc::Param(idx as usize),
            9 => Loc::Trap(8),
            25 if in_range(self.locals) => Loc::Local(idx as usize),
            25 => Loc::Trap(8),
            8 if (0..TEMP_COUNT).contains(&idx) => Loc::Tracked(Cell::Temp(idx)),
            8 => Loc::Trap(2),
            0 if idx < 0 => Loc::Trap(6),
            0 if in_range(self.ctx.my_attribute_count) => Loc::Tracked(Cell::Attr(idx)),
            6 if idx == 34 => {
                return Err(
                    "Global 34 operand (scratch-pointer redirection, expression.rs:31) is not modeled"
                        .to_owned(),
                );
            }
            10 if idx != 0 => Loc::Trap(0xf),
            // The behavioral relation tracks the stack object as a frame cell
            // ([`Cell::StackObj`]); the strict relation writes it as an opaque event.
            10 if self.opts.behavioral => Loc::Tracked(Cell::StackObj),
            22 if in_range(self.args) => Loc::Opaque(Some(state.params[idx as usize])),
            22 => Loc::Trap(8),
            26 => match self.bcon(idx) {
                Some(v) => Loc::Literal(v),
                None => Loc::Opaque(None),
            },
            2 | 5 | 39..=255 => Loc::Trap(9),
            _ => Loc::Opaque(None),
        })
    }

    /// The locals primitive `opcode` with `ops` only reads, under the behavioral
    /// relation: those a renamable operand names ([`local_operands`]) that the primitive
    /// does not also write ([`primitive_frame_uses`]' destinations,
    /// [`primitive_frame_writes`]). The relation does not observe frame storage, and a
    /// primitive acts on such a local's value only, which nothing but the running tree
    /// writes, also across a yield (Notify Out of Idle writes only parameters). So the
    /// event records each one's value under [`BY_VALUE`], and its operand bytes as 0.
    pub(super) fn value_read_locals(&self, opcode: u16, ops: &[u8; 8]) -> BTreeSet<i16> {
        if !self.opts.behavioral || opcode >= 256 {
            return BTreeSet::new();
        }
        let mut written: BTreeSet<i16> = primitive_frame_writes(opcode, ops)
            .into_iter()
            .filter(|&(scope, _)| scope == 25)
            .map(|(_, idx)| idx)
            .collect();
        for frame_use in primitive_frame_uses(opcode, ops) {
            match frame_use {
                FrameUse::Dst(25, idx, _) => {
                    written.insert(idx);
                }
                FrameUse::Read(..) | FrameUse::Dst(..) => {}
                // Never with a renamable operand; nothing is read by value.
                FrameUse::AllLocals(_) | FrameUse::WholeFrame => return BTreeSet::new(),
            }
        }
        local_operands(opcode, ops)
            .into_iter()
            .filter(|&(_, writes)| !writes)
            .map(|(pos, _)| pos.get(ops))
            .filter(|idx| !written.contains(idx))
            .collect()
    }

    fn bcon(&self, idx: i16) -> Option<i16> {
        let bcons = self.ctx.local_bcons.as_ref()?;
        if !(4096..=8191).contains(&self.bhav.id) {
            return None;
        }
        let address = idx as u16;
        let table = address >> 7;
        if table > 63 {
            return None;
        }
        bcons
            .get(&(table + 4096))?
            .get(usize::from(address & 127))
            .copied()
    }

    pub(super) fn tracked(
        &self,
        state: &PathState,
        loc: Loc,
        interner: &mut Interner,
    ) -> Option<Val> {
        Some(match loc {
            Loc::Literal(v) => Val::Const(v),
            Loc::Param(i) => state.params[i],
            Loc::Local(i) => state.locals[i],
            Loc::Tracked(cell) => match state.store.get(&cell) {
                Some(&v) => v,
                None => interner.sym(Self::start_key(state, cell)),
            },
            Loc::Trap(_) | Loc::Opaque(_) => return None,
        })
    }

    /// The symbol for `cell`'s value at the start of its epoch in `state`.
    pub(super) fn start_key(state: &PathState, cell: Cell) -> SymKey {
        let ep = match cell {
            Cell::Temp(i) if (0..TEMP_COUNT).contains(&i) => state.temp_epoch[i as usize],
            _ => state.epoch,
        };
        epoch_key(ep, cell)
    }

    fn snapshot_with(
        &self,
        state: &PathState,
        temp_mask: u8,
        stack_obj: bool,
        interner: &Interner,
    ) -> (Vec<(Cell, Val)>, Option<Scratch>) {
        (
            self.normalized_store_observed(state, temp_mask, stack_obj, interner),
            self.opts.observe_scratch_pointer.then_some(state.scratch),
        )
    }

    /// Records an event and returns the prefix after it, leaving the scratch-pointer
    /// state out unless `scratch_observed` and restricting temp snapshots to `temp_mask`
    /// in behavioral mode (`0xFF` in strict).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_with_temps(
        &self,
        state: &PathState,
        kind: EventKind,
        frame: Vec<FrameVal>,
        last_result: Option<Option<bool>>,
        scratch_observed: bool,
        temp_mask: u8,
        interner: &mut Interner,
    ) -> u32 {
        let effective_mask = if self.opts.behavioral {
            temp_mask
        } else {
            0xFF
        };
        // An `Expression` read or write observes the stack object only through a scope
        // that resolves through it ([`scope_reads_stack_obj`]); every other event (a
        // primitive, a call, a modeled draw, distance or relationship) is assumed to.
        let stack_obj = match &kind {
            EventKind::Read { scope, idx, .. } | EventKind::Write { scope, idx, .. } => {
                scope_reads_stack_obj(*scope, *idx)
            }
            _ => true,
        };
        let (store, scratch) = self.snapshot_with(state, effective_mask, stack_obj, interner);
        let scratch = scratch.filter(|_| scratch_observed);
        let event = LiveEvent {
            kind,
            frame,
            epoch: state.epoch,
            temp_epoch: state.temp_epoch,
            temp_mask: effective_mask,
            store,
            scratch,
            last_result,
        };
        interner.prefix(PrefixNode::Event(state.prefix, event))
    }

    /// Reads an operand: a value, or the trap reading it raises. A read the VM may fail
    /// in a way the checker does not model (memory it does not track, a local the tree
    /// may not have written) also leaves a faulting path in `out` ([`Self::may_fault`]).
    pub(super) fn read(
        &self,
        state: &mut PathState,
        scope: u8,
        idx: i16,
        out: &mut Vec<Step>,
        interner: &mut Interner,
    ) -> Result<Result<Val, u16>, String> {
        if scope == 10 && idx == 0 && !self.opts.behavioral {
            // The stack object is a field of the running frame (`memory.rs:474`,
            // `memory.rs:777`): reading it cannot fail and changes nothing, so it is
            // not an event. (The behavioral relation tracks it: `locate`.)
            return Ok(Ok(interner.sym(SymKey::StackObject(state.epoch))));
        }
        if scope == 3 && (0..MY_DATA_WORDS).contains(&idx) && idx != MY_DATA_LOCKOUT {
            // See `MY_DATA_WORDS`. Only events change the running object's data words
            // (writes to scope 3 are opaque write events), so the value is keyed by the
            // last event, whatever kind: a read event of the lockout word wakes the
            // object (`memory.rs:137`) without ending the epoch.
            return Ok(Ok(interner.sym(SymKey::MyData(state.prefix, idx))));
        }
        let loc = self.locate(state, scope, idx)?;
        if let Loc::Trap(code) = loc {
            return Ok(Err(code));
        }
        self.note_unwritten_read(state, loc, scope, idx, out, interner);
        if let Some(v) = self.tracked(state, loc, interner) {
            return Ok(Ok(v));
        }
        let Loc::Opaque(indirect) = loc else {
            unreachable!("tracked locations return above")
        };
        // A read observes no scratch-pointer state: only an `Expression` or `UI Effect`
        // reading Global 34 does (`scratch_effect`), and Global 34 is refused. When it
        // faults, the state at the fault is compared at that exit. In behavioral mode,
        // an opaque read observes only the temps its scope may read (`scope_reads_temps`),
        // and never havocs any temp.
        let prefix = self.record_with_temps(
            state,
            EventKind::Read {
                scope,
                idx,
                indirect,
            },
            Vec::new(),
            None,
            false,
            scope_reads_temps(scope, idx),
            interner,
        );
        state.prefix = prefix;
        // Any untracked operand may fail to resolve or read (`memory.rs:364`): an index
        // out of range (`global[64]`), a missing object, a scope the VM does not hold.
        self.may_fault(state, prefix, out, interner);
        Ok(Ok(interner.sym(SymKey::EventValue(prefix))))
    }

    /// Splits off a path on which the running node faults, after the event that ends at
    /// `prefix`, for a failure the checker does not model. As for primitives, the
    /// fault's condition is a fresh atom of the event: two trees agree on it only for
    /// the same event from the same history, and their faults are equal only from the
    /// same state at the same node ([`FaultPoint`]).
    pub(super) fn may_fault(
        &self,
        state: &mut PathState,
        prefix: u32,
        out: &mut Vec<Step>,
        interner: &mut Interner,
    ) {
        let faults = interner.prefix(PrefixNode::Fault(prefix));
        out.push(self.finish_branch(
            state,
            (Atom::Outcome(faults), true),
            Some(prefix),
            Exit::OperandFault,
            interner,
        ));
        state.cond.push((Atom::Outcome(faults), false));
    }

    /// Records the read of a local the tree may not have written yet as an event: the
    /// VM can fail reading it (`interpreter.rs:1277`), so it is not a pure read, and
    /// leaves a faulting path in `out`.
    pub(super) fn note_unwritten_read(
        &self,
        state: &mut PathState,
        loc: Loc,
        scope: u8,
        idx: i16,
        out: &mut Vec<Step>,
        interner: &mut Interner,
    ) {
        if let Loc::Local(i) = loc
            && state.unwritten[i]
        {
            let prefix = self.record_with_temps(
                state,
                EventKind::Read {
                    scope,
                    idx,
                    indirect: None,
                },
                Vec::new(),
                None,
                false,
                0,
                interner,
            );
            state.prefix = prefix;
            self.may_fault(state, prefix, out, interner);
        }
    }

    pub(super) fn write(&self, state: &mut PathState, loc: Loc, val: Val) {
        match loc {
            Loc::Param(i) => state.params[i] = val,
            Loc::Local(i) => {
                state.locals[i] = val;
                state.unwritten[i] = false;
            }
            Loc::Tracked(cell) => {
                state.store.insert(cell, val);
            }
            _ => unreachable!("only writable tracked locations are written"),
        }
    }

    /// After an event that may write shared memory: tracked cells and the scratch
    /// pointer are whatever the event left.
    fn havoc_shared(state: &mut PathState) {
        state.epoch = state.prefix;
        state.temp_epoch = [state.prefix; 8];
        state.store.clear();
        state.scratch = Scratch::Inherited;
    }

    /// After an event that may write shared memory (attributes, stack object, etc.) and
    /// only the temp registers whose bits are set in `temp_havoc_mask`: preserves every
    /// untouched `Cell::Temp(k)` and its `temp_epoch[k]`.
    pub(super) fn havoc_with_temp_mask(state: &mut PathState, temp_havoc_mask: u8) {
        if temp_havoc_mask == 0xFF {
            Self::havoc_shared(state);
            return;
        }
        state.epoch = state.prefix;
        state.scratch = Scratch::Inherited;
        state.store.retain(|&cell, _| match cell {
            Cell::Temp(i) if (0..TEMP_COUNT).contains(&i) => {
                (temp_havoc_mask & (1u8 << (i as u8))) == 0
            }
            _ => false,
        });
        for k in 0..8usize {
            if (temp_havoc_mask & (1u8 << (k as u8))) != 0 {
                state.temp_epoch[k] = state.prefix;
            }
        }
    }

    /// After an opaque `Expression` write to `scope`: advances the shared epoch and
    /// resets `scratch`, while retaining tracked cells in `state.store` that `sims-vm`
    /// (`memory.rs::resolve` / `store`) guarantees `scope` can neither alias nor reach
    /// through a callback:
    /// - `Cell::Temp(_)` (`me.temps[0..8]`) cannot be modified by writes to stack
    ///   attributes (`1`, `22`), object data (`3`, `4`), `stack_obj` (`10`),
    ///   advertisements (`12`, `28`, `29`), motives (`14`, `15`, `17`), person data
    ///   (`18`, `19`, `30`, `31`), dynamic sprites (`27`), or type attributes
    ///   (`36`, `37`).
    /// - `Cell::Attr(_)` (`me.attributes`) cannot be modified by those scopes other than
    ///   `1` and `22` (which alias `my.attr` when `stack_obj == me`), nor by temp writes
    ///   (`11`, `13`).
    /// - `Cell::StackObj` (the running frame's stack object, tracked only under the
    ///   behavioral relation) is stored only through scope 10 index 0 (`memory.rs:943`),
    ///   which is the tracked cell itself.
    /// - `Global` (`6`, where global 3 runs `PLACED` in co-op mode) and any other scope
    ///   fall back to [`Self::havoc_shared`].
    ///
    /// Entries equal to their previous epoch's value are dropped before `epoch` advances
    /// so an untouched cell never keeps an older epoch's symbol in `store`.
    pub(super) fn havoc_after_write(state: &mut PathState, scope: u8, interner: &Interner) {
        let keep_temps = matches!(
            scope,
            1 | 3 | 4 | 10 | 12 | 14 | 15 | 17 | 18 | 19 | 22 | 27 | 28 | 29 | 30 | 31 | 36 | 37
        );
        let keep_attrs = matches!(
            scope,
            3 | 4 | 10 | 11 | 12 | 13 | 14 | 15 | 17 | 18 | 19 | 27 | 28 | 29 | 30 | 31 | 36 | 37
        );
        if !keep_temps && !keep_attrs {
            Self::havoc_shared(state);
            return;
        }
        let old_epoch = state.epoch;
        state.store.retain(|&cell, &mut val| match cell {
            Cell::Temp(i) if (0..TEMP_COUNT).contains(&i) => {
                keep_temps
                    && interner.lookup(&SymKey::Cell(state.temp_epoch[i as usize], cell))
                        != Some(val)
            }
            Cell::Temp(_) => false,
            Cell::Attr(_) => {
                keep_attrs && interner.lookup(&SymKey::Cell(old_epoch, cell)) != Some(val)
            }
            // Only scope 10 index 0 stores the stack object (`memory.rs:943`), and that
            // is the tracked cell, never an opaque write.
            Cell::StackObj => interner.lookup(&epoch_key(old_epoch, cell)) != Some(val),
        });
        state.epoch = state.prefix;
        if !keep_temps {
            state.temp_epoch = [state.prefix; 8];
        }
        state.scratch = Scratch::Inherited;
    }

    /// Splits `state` on `atom`, appending to `out` the branch that traps (`trap_when`)
    /// and returning the state that continues, if that branch is feasible.
    pub(super) fn guard(
        &self,
        mut state: PathState,
        atom: Atom,
        trap_when: bool,
        code: u16,
        out: &mut Vec<Step>,
        interner: &mut Interner,
    ) -> Option<PathState> {
        match decide(&state.cond, atom) {
            Some(v) if v == trap_when => {
                out.push(self.finish(state, Exit::Trap(code), interner));
                None
            }
            Some(_) => Some(state),
            None => {
                out.push(self.finish_branch(
                    &state,
                    (atom, trap_when),
                    None,
                    Exit::Trap(code),
                    interner,
                ));
                state.cond.push((atom, !trap_when));
                Some(state)
            }
        }
    }

    /// Continues at `on_true` where `atom` holds and `on_false` where it does not. The
    /// instruction's own result (`last_result`) is the atom's value, negated for the
    /// `>=`, `<=` and `!=` tests, which take their false branch when the atom holds.
    pub(super) fn branch(
        &self,
        state: PathState,
        atom: Atom,
        on_true: u8,
        on_false: u8,
        negated: bool,
        out: &mut Vec<Step>,
    ) {
        let go = |mut s: PathState, value: bool| {
            s.pc = if value { on_true } else { on_false };
            s.last_result = Some(value != negated);
            Step::Continue(s)
        };
        match decide(&state.cond, atom) {
            Some(value) => out.push(go(state, value)),
            None => {
                let mut t = state.fork();
                t.cond.push((atom, true));
                out.push(go(t, true));
                let mut f = state;
                f.cond.push((atom, false));
                out.push(go(f, false));
            }
        }
    }
}
