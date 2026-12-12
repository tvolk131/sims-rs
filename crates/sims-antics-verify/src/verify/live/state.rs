//! Locating, reading and writing tracked state, havoc, guards and branches.

use super::*;

/// A generic primitive operand read by value ([`Explorer::value_operands`]).
pub(super) struct ValueOperand {
    pub(super) scope: u8,
    pub(super) idx: i16,
    pub(super) val: Val,
    /// The operand bytes that spell it.
    pub(super) bytes: &'static [usize],
}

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
    /// writes, also across a yield, except `local[0]` of a tree that may be an object's
    /// `Main` ([`Self::yield_word`]), which is left out at a primitive that may yield. So
    /// the event records each one's value under [`BY_VALUE`], and its operand bytes as 0.
    pub(super) fn value_read_locals(&self, opcode: u16, ops: &[u8; 8]) -> BTreeSet<i16> {
        if !self.opts.behavioral || opcode >= 256 {
            return BTreeSet::new();
        }
        let volatile_local_0 = self.local_0_may_change_at(opcode, ops);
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
            .filter(|idx| !written.contains(idx) && !(volatile_local_0 && *idx == 0))
            .collect()
    }

    /// How the event of built-in primitive `opcode` with `ops` shows the locals its
    /// renamable operands name ([`local_operands`], and Animate's event local with flag
    /// 0x20), under the behavioral relation, with the operands it covers; `None` when it
    /// names none, or may read every local. `by_value` is [`Self::value_read_locals`];
    /// operands spelled by `value_bytes` are generic operands the event already records by
    /// value whatever scope spells them ([`Self::value_operands`]), so they are left out.
    ///
    /// The relation does not observe frame storage, and a built-in primitive acts on an
    /// in-frame local only through its slot: what it reads there, and what it may store
    /// there. So when no other operand names one of those slots (two renamings of the
    /// operands must move every scope-25 frame use and write that names them, as
    /// [`rename::renamed`] checks for a whole tree), the event need not record their
    /// numbers, only:
    ///
    /// - each one's value before the primitive runs, in the frame reads, [`BY_VALUE`];
    /// - which operands name the same slot as one the primitive may write
    ///   ([`LocalName::Written`]), since then one may see the other's store; two reads of
    ///   one slot see the same value as reads of two slots with that value;
    /// - for a slot the primitive may write, its old value, which the new value's symbol
    ///   records with the operand that first names it ([`renamed_write`]) instead of the
    ///   slot.
    ///
    /// A local outside the frame keeps its number ([`LocalName::Exact`]): the VM traps or
    /// reaches past the frame by an amount the number decides.
    pub(super) fn local_names(
        &self,
        opcode: u16,
        ops: &[u8; 8],
        by_value: &BTreeSet<i16>,
        value_bytes: &BTreeSet<usize>,
    ) -> Option<(Vec<Pos>, Vec<LocalName>)> {
        if !self.opts.behavioral || opcode >= 256 {
            return None;
        }
        let positions: Vec<Pos> = renamable_local_positions(opcode, ops)
            .into_iter()
            .filter(|&pos| {
                let (Pos::Word(at) | Pos::Byte(at) | Pos::SignedByte(at)) = pos;
                !value_bytes.contains(&at)
            })
            .collect();
        if positions.is_empty() {
            return None;
        }
        let uses = primitive_frame_uses(opcode, ops);
        if caption_reads_locals(opcode, ops)
            || uses
                .iter()
                .any(|u| matches!(u, FrameUse::AllLocals(_) | FrameUse::WholeFrame))
        {
            return None;
        }
        let writes = primitive_frame_writes(opcode, ops);
        let slots: Vec<i16> = positions.iter().map(|p| p.get(ops)).collect();
        let in_frame = |idx: i16| idx >= 0 && (idx as usize) < self.locals;
        let renamed: Vec<i16> = slots
            .iter()
            .copied()
            .filter(|&idx| in_frame(idx))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        // Set To Next's word-0 read names `local[0]` by number in a frame with no
        // parameters (`set_to_next_word0_local`).
        let only_named_by_operands = !(self.set_to_next_word0_local(opcode, ops)
            && renamed.contains(&0))
            && [100, 110].into_iter().all(|base| {
                only_renamable_operands_name(
                    opcode, ops, &positions, &renamed, base, &uses, &writes,
                )
            });
        let written: BTreeSet<i16> = uses
            .iter()
            .filter_map(|u| match *u {
                FrameUse::Dst(25, idx, _) => Some(idx),
                _ => None,
            })
            .chain(
                writes
                    .iter()
                    .filter(|&&(scope, _)| scope == 25)
                    .map(|&(_, idx)| idx),
            )
            .collect();
        let volatile_local_0 = self.local_0_may_change_at(opcode, ops);
        let names = slots
            .iter()
            .map(|&idx| {
                if by_value.contains(&idx) {
                    LocalName::Read
                } else if !only_named_by_operands
                    || !in_frame(idx)
                    || (volatile_local_0 && idx == 0)
                {
                    LocalName::Exact(idx)
                } else if written.contains(&idx) {
                    let first = slots.iter().position(|&s| s == idx).expect("named");
                    LocalName::Written(first as u8)
                } else {
                    LocalName::Read
                }
            })
            .collect();
        Some((positions, names))
    }

    /// Whether primitive `opcode` with `ops` is Set To Next mode 6 in a frame with no
    /// parameters. Mode 6 compares against word 0 of frame storage, parameters followed by
    /// locals (`set_to_next.rs`): `param[0]`, which [`primitive_frame_uses`] lists, or
    /// with no parameters `local[0]`, which it does not.
    pub(super) fn set_to_next_word0_local(&self, opcode: u16, ops: &[u8; 8]) -> bool {
        opcode == 31 && ops[4] & 0x7F == 6 && self.args == 0
    }

    /// The frame word Create New Object Instance may write while this tree waits at a
    /// yield, when the tree may be an object's `Main` ([`may_be_main`]): flags 0x02 and 0x10 write word 0 of the new object's bottom frame,
    /// `param[0]` or with no parameters `local[0]`, after its first turn
    /// (`factory.rs`, `create.rs`). A turn ends only at a yield or when `Main` returns,
    /// since running out of budget faults. Its value depends on the creator, which both
    /// runs share, so the word is havocked like any other frame write.
    pub(super) fn yield_word(&self) -> Option<(u8, i16)> {
        if !may_be_main(self.opts) {
            None
        } else if self.args > 0 {
            Some((9, 0))
        } else if self.locals > 0 {
            Some((25, 0))
        } else {
            None
        }
    }

    /// The frame words others may write while primitive or call `opcode` with `ops` runs,
    /// which [`primitive_frame_writes`] does not list:
    /// - Sleep and Idle for Input (0, 17): Notify Stack Object out of Idle clears the
    ///   waiting frame's `param[0]` (`notify.rs`), and waking a sleeping object stores
    ///   the time it had left there (`memory.rs`, `wake`), whichever parameter the
    ///   operand names;
    /// - anything that may yield ([`may_yield`]), in a tree that may be `Main`:
    ///   [`Self::yield_word`].
    pub(super) fn unlisted_frame_writes(&self, opcode: u16, ops: &[u8; 8]) -> Vec<(u8, i16)> {
        let mut writes = Vec::new();
        if matches!(opcode, 0 | 17) && self.args > 0 {
            writes.push((9, 0));
        }
        if may_yield(opcode, ops) {
            writes.extend(self.yield_word());
        }
        writes
    }

    /// Whether `local[0]` may change while primitive or call `opcode` with `ops` runs
    /// ([`Self::yield_word`]): then a value it reads there after yielding may not be the
    /// one it found, and the event keeps the slot's number.
    pub(super) fn local_0_may_change_at(&self, opcode: u16, ops: &[u8; 8]) -> bool {
        may_yield(opcode, ops) && self.yield_word() == Some((25, 0))
    }

    /// Whether `(scope, idx)` is one of the running object's person data words the
    /// behavioral relation models ([`MY_PERSON_WORDS`]).
    fn my_person_word(&self, scope: u8, idx: i16) -> bool {
        self.opts.behavioral && scope == 18 && (0..MY_PERSON_WORDS).contains(&idx)
    }

    /// The value of person data word `(scope, idx)` when reading it is pure on this path
    /// ([`MY_PERSON_WORDS`]): the path has seen the running object be a person, and for
    /// [`UNKNOWN_PERSON_WORD`], the last event read that word.
    pub(super) fn pure_my_person(
        &self,
        state: &PathState,
        scope: u8,
        idx: i16,
        interner: &mut Interner,
    ) -> Option<Val> {
        let pure = self.my_person_word(scope, idx)
            && state.me_is_person
            && (idx != UNKNOWN_PERSON_WORD || state.unknown_word_read == Some(state.prefix));
        pure.then(|| interner.sym(SymKey::MyPerson(state.prefix, idx)))
    }

    /// Reads person data word `(scope, idx)` under the behavioral relation
    /// ([`MY_PERSON_WORDS`]), or `None` for any other operand. Unless the read is pure
    /// ([`Self::pure_my_person`]), it records the event that may fail first, leaving a
    /// faulting path in `out`: [`EventKind::RequirePerson`], or for
    /// [`UNKNOWN_PERSON_WORD`] a read event that names the word.
    fn read_my_person(
        &self,
        state: &mut PathState,
        scope: u8,
        idx: i16,
        out: &mut Vec<Step>,
        interner: &mut Interner,
    ) -> Option<Val> {
        if !self.my_person_word(scope, idx) {
            return None;
        }
        if let Some(v) = self.pure_my_person(state, scope, idx, interner) {
            return Some(v);
        }
        let unknown = idx == UNKNOWN_PERSON_WORD;
        let kind = if unknown {
            EventKind::Read {
                scope,
                idx,
                indirect: None,
            }
        } else {
            EventKind::RequirePerson
        };
        // A person data word read observes no temp (`scope_reads_temps`) and no
        // scratch-pointer state.
        let prefix = self.record_with_temps(state, kind, Vec::new(), None, false, 0, interner);
        state.prefix = prefix;
        self.may_fault(state, prefix, out, interner);
        // Either event fails when the running object is not a person (`memory.rs:421`).
        state.me_is_person = true;
        if unknown {
            state.unknown_word_read = Some(prefix);
        }
        Some(interner.sym(SymKey::MyPerson(prefix, idx)))
    }

    /// Whether reading `(scope, idx)` is a pure read of a global under the behavioral
    /// relation ([`PURE_GLOBALS`]).
    pub(super) fn pure_global(&self, scope: u8, idx: i16) -> bool {
        self.opts.behavioral && scope == 6 && (0..PURE_GLOBALS).contains(&idx) && idx != COOP_GLOBAL
    }

    /// The generic operands primitive `opcode` with `ops` reads and acts on by value
    /// only, under the behavioral relation: each one's value and the operand bytes that
    /// spell it (scope and index), or `None` unless every such operand qualifies.
    ///
    /// These primitives return `bool` from their handler (`primitives.rs:144`–`174`), so they
    /// never yield, run no tree, and write no temp ([`builtin_temp_reads_no_write`]);
    /// each reads its operands with `Machine::read` (`memory.rs:962`) and uses only the
    /// value read, never the scope or index that spelled it:
    ///
    /// - Breakpoint 15 (`debug.rs:33`): word 0 in the scope word 2 (bytes 0..4);
    /// - Alter Budget 25 (`budget.rs:38`): word 2 in scope 7, 9 or 25 by byte 0, or the
    ///   scope in byte 1 (bytes 0..4);
    /// - Set Motive Change 29 without flag 1 (`motive_change.rs:59`): word 4 in scope
    ///   byte 0, then word 6 in scope byte 1 (bytes 0, 4, 5 and 1, 6, 7);
    /// - Test Object Type 32 (`object_type.rs:31`): word 4 in scope byte 6 (bytes 4..7);
    /// - Sim Interacting With 37 with byte 0 at 1 (`interacting.rs:28`): word 2 in scope
    ///   byte 1 (bytes 1..4).
    ///
    /// An operand qualifies when reading it can neither fail nor change anything, so
    /// where it sits among the primitive's other checks does not matter: a literal
    /// (scope 7), a temp `0..8` (8), a parameter in range (9), or a local in range the
    /// tree has written (25; an unwritten one may fail, `memory.rs:778`). Two
    /// spellings with the same value then run the primitive the same way. The value is
    /// what the event records ([`FrameVal::Value`]), so the temps it reads need not be in
    /// the event's snapshot either.
    pub(super) fn value_operands(
        &self,
        state: &PathState,
        opcode: u16,
        ops: &[u8; 8],
        interner: &mut Interner,
    ) -> Option<Vec<ValueOperand>> {
        if !self.opts.behavioral {
            return None;
        }
        let spelled: Vec<(u8, i16, &'static [usize])> = match opcode {
            15 => vec![(
                u8::try_from(word_i16(ops, 2)).ok()?,
                word_i16(ops, 0),
                &[0, 1, 2, 3],
            )],
            25 => {
                let scope = match ops[0] {
                    0 => 7,
                    1 => 9,
                    2 => 25,
                    _ => ops[1],
                };
                vec![(scope, word_i16(ops, 2), &[0, 1, 2, 3])]
            }
            29 if ops[3] & 1 == 0 => vec![
                (ops[0], word_i16(ops, 4), &[0, 4, 5]),
                (ops[1], word_i16(ops, 6), &[1, 6, 7]),
            ],
            32 => vec![(ops[6], word_i16(ops, 4), &[4, 5, 6])],
            37 if ops[0] == 1 => vec![(ops[1], word_i16(ops, 2), &[1, 2, 3])],
            _ => return None,
        };
        let in_range = |idx: i16, count: usize| idx >= 0 && (idx as usize) < count;
        spelled
            .into_iter()
            .map(|(scope, idx, bytes)| {
                let val = match scope {
                    7 => Val::Const(idx),
                    8 if (0..TEMP_COUNT).contains(&idx) => {
                        self.tracked(state, Loc::Tracked(Cell::Temp(idx)), interner)?
                    }
                    9 if in_range(idx, self.args) => state.params[idx as usize],
                    25 if in_range(idx, self.locals) && !state.unwritten[idx as usize] => {
                        state.locals[idx as usize]
                    }
                    _ => return None,
                };
                Some(ValueOperand {
                    scope,
                    idx,
                    val,
                    bytes,
                })
            })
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
            EventKind::RequirePerson => false,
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
        if self.pure_global(scope, idx) {
            // See `PURE_GLOBALS`: never fails, changes nothing, and only events write it.
            return Ok(Ok(interner.sym(SymKey::Global(state.prefix, idx))));
        }
        if let Some(v) = self.read_my_person(state, scope, idx, out, interner) {
            return Ok(Ok(v));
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
    /// VM can fail reading it (`memory.rs:778`), so it is not a pure read, and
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
        match decide(&state.cond, atom, interner) {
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

    /// Continues at `on_true` where `atom` holds and `on_false` where it does not
    /// (`targets`). The instruction's own result (`last_result`) is the atom's value,
    /// negated for the `>=`, `<=` and `!=` tests, which take their false branch when the
    /// atom holds.
    pub(super) fn branch(
        &self,
        state: PathState,
        atom: Atom,
        (on_true, on_false): (u8, u8),
        negated: bool,
        out: &mut Vec<Step>,
        interner: &Interner,
    ) {
        let go = |mut s: PathState, value: bool| {
            s.pc = if value { on_true } else { on_false };
            s.last_result = Some(value != negated);
            Step::Continue(s)
        };
        match decide(&state.cond, atom, interner) {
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

/// Whether built-in primitive `opcode` with `ops` is Special Effect naming a caption
/// (`ops[5]`, 1-based; 0 is none): the VM formats the caption's text when it shows the
/// effect (`special_effect.rs`, `caption`), and the text's `$Local` tokens may read any
/// local, which [`primitive_frame_uses`] does not list.
pub(super) fn caption_reads_locals(opcode: u16, ops: &[u8; 8]) -> bool {
    opcode == 35 && ops[5] != 0
}

/// Whether a tree checked with `opts` may be an object's `Main`: unless the behavioral
/// relation's caller ruled it out (`allow_locals_from_zero`, which strict mode ignores).
pub(super) fn may_be_main(opts: &LiveOptions) -> bool {
    !(opts.behavioral && opts.allow_locals_from_zero)
}

/// Whether instruction `ins` waits where Notify Stack Object out of Idle or a wake looks
/// for one (`notify.rs`, `memory.rs`): Sleep or Idle for Input, with the opcode's flag
/// bit masked as they mask it.
pub(crate) fn waits_for_notify(ins: &Instruction) -> bool {
    matches!(ins.opcode & 0x7FFF, 0 | 17)
}

/// Whether primitive or call `opcode` with `ops` may yield. A call may; so may every
/// built-in primitive but those that return their result directly ([`scratch_effect`]
/// lists them).
pub(crate) fn may_yield(opcode: u16, ops: &[u8; 8]) -> bool {
    opcode >= 256 || scratch_effect(opcode, ops).is_none()
}

/// Whether some node of `bhav` reads or writes locals by number where
/// [`primitive_frame_uses`] and [`primitive_frame_writes`] do not list them:
/// - a Special Effect naming a caption ([`caption_reads_locals`]);
/// - with no parameters, a Set To Next mode 6 (`Explorer::set_to_next_word0_local`);
/// - with no parameters, in a tree that may be `Main` (`opts`), anything that may yield,
///   while Create New Object Instance may write `local[0]` (`Explorer::yield_word`).
///
/// Renaming the whole tree's locals (`super::rename`) follows the operands that list,
/// so it would move what those nodes read and write.
pub(super) fn reads_unlisted_locals(bhav: &BhavChunk, opts: &LiveOptions) -> bool {
    let (args, locals) = frame_dims(bhav);
    let no_params = args == 0;
    let local_0_written = no_params && locals > 0 && may_be_main(opts);
    bhav.instructions.iter().any(|ins| {
        let ops = &ins.operands;
        caption_reads_locals(ins.opcode, ops)
            || (no_params && ins.opcode == 31 && ops[4] & 0x7F == 6)
            || (local_0_written && may_yield(ins.opcode, ops))
    })
}

/// The operands of built-in primitive `opcode` with `ops` that hold a local's number
/// the renaming follows: [`local_operands`], and Animate's event local with flag 0x20
/// (`animate.rs:269`).
pub(super) fn renamable_local_positions(opcode: u16, ops: &[u8; 8]) -> Vec<Pos> {
    let mut positions: Vec<Pos> = local_operands(opcode, ops)
        .into_iter()
        .map(|(pos, _)| pos)
        .collect();
    if opcode == 44 && ops[5] & 0x20 != 0 {
        positions.push(Pos::Byte(2));
    }
    positions
}

/// Whether moving the in-frame locals `renamed` to `base`, `base + 1`, ... at
/// `positions` moves exactly the scope-25 frame uses and writes of the primitive that
/// name them: then no other operand names one of them.
fn only_renamable_operands_name(
    opcode: u16,
    ops: &[u8; 8],
    positions: &[Pos],
    renamed: &[i16],
    base: i16,
    uses: &[FrameUse],
    writes: &[(u8, i16)],
) -> bool {
    let map = |idx: i16| {
        renamed
            .iter()
            .position(|&s| s == idx)
            .map_or(idx, |k| base + k as i16)
    };
    let mut moved = *ops;
    for pos in positions {
        let idx = pos.get(ops);
        if renamed.contains(&idx) && pos.set(&mut moved, map(idx)).is_none() {
            return false;
        }
    }
    let expected: Vec<FrameUse> = uses
        .iter()
        .map(|&u| match u {
            FrameUse::Read(25, idx, w) => FrameUse::Read(25, map(idx), w),
            FrameUse::Dst(25, idx, w) => FrameUse::Dst(25, map(idx), w),
            other => other,
        })
        .collect();
    let expected_writes: Vec<(u8, i16)> = writes
        .iter()
        .map(|&(scope, idx)| {
            if scope == 25 {
                (scope, map(idx))
            } else {
                (scope, idx)
            }
        })
        .collect();
    primitive_frame_uses(opcode, &moved) == expected
        && primitive_frame_writes(opcode, &moved) == expected_writes
        && renamable_local_positions(opcode, &moved) == renamable_local_positions(opcode, ops)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Relationship (26) reading its object from `local[0]` (operand byte 3) and storing
    /// into `local[0]` (operand word 6): both renamable operands name the slot.
    const RELATIONSHIP: [u8; 8] = [0, 2, 0, 0, 25, 0, 0, 0];

    #[test]
    fn a_slot_only_renamable_operands_name_passes_the_check() {
        let ops = RELATIONSHIP;
        let positions = renamable_local_positions(26, &ops);
        assert_eq!(positions.len(), 2);
        let (uses, writes) = (
            primitive_frame_uses(26, &ops),
            primitive_frame_writes(26, &ops),
        );
        for base in [100, 110] {
            assert!(only_renamable_operands_name(
                26,
                &ops,
                &positions,
                &[0],
                base,
                &uses,
                &writes
            ));
        }
    }

    /// Guard against the operand tables drifting apart: when an operand the renaming
    /// does not move (here, the destination left out of `positions`) names a renamed
    /// slot, the slot keeps its number.
    #[test]
    fn a_slot_another_operand_names_fails_the_check() {
        let ops = RELATIONSHIP;
        let positions = &renamable_local_positions(26, &ops)[..1];
        let (uses, writes) = (
            primitive_frame_uses(26, &ops),
            primitive_frame_writes(26, &ops),
        );
        assert!(!only_renamable_operands_name(
            26,
            &ops,
            positions,
            &[0],
            100,
            &uses,
            &writes
        ));
    }
}
