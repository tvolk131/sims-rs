//! Starting an exploration, walking paths and summarizing where they end.

use super::*;

impl<'a> Explorer<'a> {
    pub(super) fn new(
        bhav: &'a BhavChunk,
        ctx: &'a LiveContext,
        opts: &'a LiveOptions,
        entry: usize,
        entry_param: Option<(i16, bool)>,
        region: &'a [(usize, i16, i16)],
    ) -> Self {
        let (args, locals) = frame_dims(bhav);
        Self {
            bhav,
            ctx,
            opts,
            args,
            locals,
            entry,
            entry_param,
            region,
            stop_at_primitive: false,
        }
    }

    pub(super) fn initial(&self, interner: &mut Interner) -> PathState {
        let params = (0..self.args)
            .map(|i| interner.sym(SymKey::InitParam(i as u16)))
            .collect();
        let locals = (0..self.locals)
            .map(|i| interner.sym(SymKey::InitLocal((self.args + i) as u16)))
            .collect();
        let mut params: Vec<Val> = params;
        let mut cond = Vec::new();
        if let (Some((raw, exact)), Some(first)) = (self.entry_param, params.first_mut()) {
            if exact {
                *first = Val::Const(raw);
            } else if raw > 0 {
                cond.push((Atom::Lt(Val::Const(raw - 1), *first), true));
            }
        }
        for &(i, lo, hi) in self.region {
            let Some(&p) = params.get(i) else { continue };
            if lo > i16::MIN {
                cond.push((Atom::Lt(p, Val::Const(lo)), false));
            }
            if hi < i16::MAX {
                cond.push((Atom::Lt(Val::Const(hi), p), false));
            }
        }
        PathState {
            // An entry past the last node index fails before running anything; 251 is
            // the invalid target `step` treats that way.
            pc: if self.entry > LAST_NODE {
                251
            } else {
                self.entry as u8
            },
            prefix: 0,
            epoch: 0,
            temp_epoch: [0; 8],
            params,
            locals,
            store: BTreeMap::new(),
            scratch: Scratch::Inherited,
            last_result: None,
            unwritten: vec![true; self.locals],
            cond,
            steps: 0,
            nodes: Vec::new(),
            at: None,
            me_is_person: false,
            unknown_word_read: None,
        }
    }

    /// The state before node `node` (`ins`) runs; see [`FaultPoint`].
    fn fault_point(
        &self,
        state: &PathState,
        node: u8,
        ins: Option<&Instruction>,
        interner: &Interner,
    ) -> FaultPoint {
        FaultPoint {
            tree: self.bhav.id,
            node,
            instruction: ins.map(|i| (i.opcode, self.operands(i))),
            prefix: state.prefix,
            event: None,
            epoch: state.epoch,
            store: self.normalized_store(state, interner),
            scratch: state.scratch,
            last_result: state.last_result,
            params: state.params.clone(),
            locals: state.locals.clone(),
            unwritten: state.unwritten.clone(),
        }
    }

    /// `ins`'s operands as the VM uses them: `[0xFF; 8]` for a call that reads none
    /// ([`LiveContext::call_reads_no_operands`]).
    pub(super) fn operands(&self, ins: &Instruction) -> [u8; 8] {
        if self.ctx.call_reads_no_operands(ins.opcode) {
            [0xFF; 8]
        } else {
            ins.operands
        }
    }

    pub(super) fn explore(
        &self,
        interner: &mut Interner,
    ) -> Result<(Vec<PathSummary>, usize), String> {
        let mut done = Vec::new();
        let mut stack = vec![self.initial(interner)];
        let mut steps = 0usize;
        while let Some(state) = stack.pop() {
            if done.len() + stack.len() > self.opts.max_paths {
                return Err(format!(
                    "tree {} has more than {} paths from entry node {}",
                    self.bhav.id, self.opts.max_paths, self.entry
                ));
            }
            steps += 1;
            for next in self.step(state, interner)? {
                match next {
                    Step::Continue(s) => stack.push(s),
                    Step::Done(summary) => done.push(summary),
                }
            }
        }
        Ok((done, steps))
    }

    pub(super) fn finish(&self, mut state: PathState, exit: Exit, interner: &mut Interner) -> Step {
        let cond = std::mem::take(&mut state.cond);
        let nodes = std::mem::take(&mut state.nodes);
        let at = state.at.take();
        Step::Done(self.summarize(&state, at, cond, nodes, exit, interner))
    }

    /// Finishes a copy of `state` that also assumes `literal`, without copying the
    /// state: a faulting branch off a path that goes on. `event`, when given, is the
    /// event the fault point records.
    pub(super) fn finish_branch(
        &self,
        state: &PathState,
        literal: (Atom, bool),
        event: Option<u32>,
        exit: Exit,
        interner: &mut Interner,
    ) -> Step {
        let mut cond = Vec::with_capacity(state.cond.len() + 1);
        cond.extend_from_slice(&state.cond);
        cond.push(literal);
        let mut at = state.at.clone();
        if let (Some(at), Some(event)) = (at.as_mut(), event) {
            at.event = Some(event);
        }
        Step::Done(self.summarize(state, at, cond, state.nodes.clone(), exit, interner))
    }

    fn summarize(
        &self,
        state: &PathState,
        at: Option<FaultPoint>,
        cond: Vec<(Atom, bool)>,
        nodes: Vec<u8>,
        exit: Exit,
        interner: &mut Interner,
    ) -> PathSummary {
        let faults = !matches!(exit, Exit::True | Exit::False);
        let exit_temp_mask = if self.opts.behavioral && !faults {
            self.opts.live_out_temps
        } else {
            0xFF
        };
        // A normal exit pops the frame (`frames.rs:433`), and with it the stack object:
        // the caller resumes with its own, and the behavioral relation observes no frame
        // storage (where the popped header stays as residue, `frames.rs:578`). A fault
        // leaves the frame on the stack, so a faulting path compares it.
        let exit_stack_obj = !(self.opts.behavioral && !faults);
        let store = self.normalized_store_observed(state, exit_temp_mask, exit_stack_obj, interner);
        // A fault leaves the faulting frame on the stack and the thread's last result
        // in the object (`interpreter.rs:809`), so a faulting path compares the whole
        // state at the faulting node, whatever the observation policy says.
        let fault = faults.then(|| {
            if self.opts.behavioral {
                return FaultPoint::behavioral(self.bhav.id);
            }
            // An entry past the last node faults before any node runs; it is never
            // compared (`check_bhav_live_equivalent`).
            let mut at = at.unwrap_or_else(|| self.fault_point(state, u8::MAX, None, interner));
            if !self.opts.observe_fault_last_result {
                at.last_result = None;
            }
            if !self.opts.observe_fault_scratch_pointer {
                at.scratch = Scratch::Inherited;
            }
            at
        });
        // The behavioral relation does not observe node numbers: a jump to a missing
        // node is the same fault whatever its target and the tree's length.
        let exit = match exit {
            Exit::BadNode(..) if self.opts.behavioral => Exit::BadNode(0, 0),
            other => other,
        };
        let residue =
            (self.opts.observes_residue() || (faults && !self.opts.behavioral)).then(|| {
                (
                    state.params.clone(),
                    state.locals.clone(),
                    state.unwritten.clone(),
                )
            });
        let observed = if faults {
            self.opts.observe_fault_last_result
        } else {
            self.opts.observe_last_result
                && !(self.opts.behavioral && self.opts.exit_last_result_dead)
        };
        let last_result = observed.then_some(state.last_result);
        PathSummary {
            out: Outputs {
                exit,
                fault,
                prefix: state.prefix,
                epoch: state.epoch,
                temp_epoch: state.temp_epoch,
                store,
                scratch: if faults {
                    self.opts.observe_fault_scratch_pointer
                } else {
                    self.opts.observe_scratch_pointer
                }
                .then_some(state.scratch),
                last_result,
                residue,
            },
            cond,
            nodes,
            entry: self.entry,
        }
    }

    /// The tracked cells that differ from their value at the start of their epoch.
    pub(super) fn normalized_store(
        &self,
        state: &PathState,
        interner: &Interner,
    ) -> Vec<(Cell, Val)> {
        self.normalized_store_masked(state, 0xFF, interner)
    }

    /// The tracked cells (restricting `Cell::Temp(k)` to bits set in `temp_mask`) that
    /// differ from their value at the start of their epoch.
    pub(super) fn normalized_store_masked(
        &self,
        state: &PathState,
        temp_mask: u8,
        interner: &Interner,
    ) -> Vec<(Cell, Val)> {
        self.normalized_store_observed(state, temp_mask, true, interner)
    }

    /// [`Self::normalized_store_masked`], leaving out [`Cell::StackObj`] unless
    /// `stack_obj`.
    pub(super) fn normalized_store_observed(
        &self,
        state: &PathState,
        temp_mask: u8,
        stack_obj: bool,
        interner: &Interner,
    ) -> Vec<(Cell, Val)> {
        state
            .store
            .iter()
            .filter(|&(&cell, &val)| match cell {
                Cell::Temp(i) if (0..TEMP_COUNT).contains(&i) => {
                    (temp_mask & (1u8 << (i as u8))) != 0
                        && interner.lookup(&SymKey::Cell(state.temp_epoch[i as usize], cell))
                            != Some(val)
                }
                Cell::Temp(_) => false,
                Cell::Attr(_) => interner.lookup(&SymKey::Cell(state.epoch, cell)) != Some(val),
                Cell::StackObj => {
                    stack_obj && interner.lookup(&epoch_key(state.epoch, cell)) != Some(val)
                }
            })
            .map(|(&c, &v)| (c, v))
            .collect()
    }

    pub(super) fn step(
        &self,
        mut state: PathState,
        interner: &mut Interner,
    ) -> Result<Vec<Step>, String> {
        let pc = state.pc;
        match pc {
            TARGET_TRUE => return Ok(vec![self.finish(state, Exit::True, interner)]),
            TARGET_FALSE => return Ok(vec![self.finish(state, Exit::False, interner)]),
            TARGET_ERROR => return Ok(vec![self.finish(state, Exit::Error, interner)]),
            // Targets past the last node index (250) other than the three exits are
            // invalid, whatever the tree's length (`interpreter.rs:1695`).
            251..=252 => {
                return Ok(vec![self.finish(state, Exit::Trap(INVALID_NODE), interner)]);
            }
            _ => {}
        }
        let Some(ins) = self.bhav.instructions.get(usize::from(pc)) else {
            let count = self.bhav.instructions.len();
            return Ok(vec![self.finish(state, Exit::BadNode(pc, count), interner)]);
        };
        state.steps += 1;
        if state.steps > self.opts.max_steps {
            return Err(format!(
                "a path through tree {} runs more than {} instructions (loop not bounded by literals)",
                self.bhav.id, self.opts.max_steps
            ));
        }
        state.nodes.push(pc);
        state.at = Some(self.fault_point(&state, pc, Some(ins), interner));
        if ins.opcode == 2 {
            self.expression(state, ins, interner)
        } else {
            self.primitive(state, ins, interner)
        }
    }
}
