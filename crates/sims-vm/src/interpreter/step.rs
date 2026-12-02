//! Running a thread: where it is, stepping a node, calling a tree and branching.

use super::*;

/// Where an object's thread is, for telling whether a primitive
/// restarted it ([`Machine::step`]): its depth, its top frame's tree and
/// node, and how many times it has been restarted
/// ([`sims_sim::FrameStorage::restarts`]), so that a restart onto the same
/// tree and node is seen too. The stack object is not part of it: an
/// expression can set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThreadPlace {
    depth: usize,
    top: Option<(u16, u16)>,
    restarts: u32,
}

/// Whether `PushTree` (`0x47484a`, `0x4748f8`–`0x474921`) accepts `behavior`
/// with `args`: the signed 16-bit instruction count (`word ptr [bhav + 2]`)
/// must be strictly positive (`0x47491d`–`0x474921`), and for kind 4
/// (`0x4748f8`–`0x474917`) the first argument must be non-negative.
pub(crate) fn can_push_behavior(behavior: &Behavior, args: &[i16]) -> bool {
    let Ok(count) = i16::try_from(behavior.instructions.len()) else {
        return false;
    };
    if count <= 0 {
        return false;
    }
    !(behavior.kind == 4 && args.first().copied().unwrap_or(0) < 0)
}

/// Runs a tree synchronously for [`Interpreter::call_as`].
#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    machine: &mut Machine<'_, '_>,
    object: u16,
    owner: u16,
    tree: u16,
    stack_object: i16,
    args: &[i16],
    most: usize,
    budget: usize,
) -> Result<bool, Fault> {
    machine
        .enter_as(owner, tree, stack_object, args, most, true)
        .map_err(|trap| Fault {
            object,
            at: Some(Location { tree, node: 0 }),
            trap,
        })?;
    for _ in 0..budget {
        match machine.step() {
            Ok(Status::Running) => {}
            Ok(Status::Returned(value)) => return Ok(value),
            Ok(Status::Yielded) => {
                if machine
                    .inline_special_panel
                    .is_some_and(|inline| inline.has_unanswered())
                {
                    return Ok(false);
                }
                let trap = Trap::native(0x44f, "a synchronous tree yielded");
                return Err(machine.fault(trap));
            }
            Err(trap) => return Err(machine.fault(trap)),
        }
    }
    Err(machine.fault(Trap::budget_exhausted(budget)))
}

impl<'a> Machine<'a, '_> {
    /// Fails if primitive `opcode` may read an animator that is not
    /// settled: a person took itself off the lot and its animator's tick
    /// has not run yet ([`Interpreter::take_self_off`]), or the running
    /// person is queued for removal. The refresh at the take-off may or
    /// may not have been made, and what it writes is what such a
    /// primitive could read. Remove Object Instance checks for itself
    /// (`Machine::remove`) while the refresh is pending. While a step runs
    /// both ways (`crate::both_ways`) the refresh is taken out, so the
    /// step may read the animator.
    pub(crate) fn refuse_unsettled_animator(&self, opcode: u16) -> Result<(), Trap> {
        if let Some(refreshing) = self.refreshing
            && let Some(person) = refreshing
                .borrow()
                .pending
                .as_ref()
                .map(|_| refreshing.borrow().person)
            && opcode != 18
        {
            return Err(Trap::unsupported(format!(
                "{} (opcode {opcode}) after person {person} left the lot and before its \
                 animator's tick: the animator's refresh at the take-off (0x58da12), if the \
                 house view drew the person, may have written what it reads",
                crate::primitives::primitive_name(opcode),
            )));
        }
        // A person whose own thread queued it for removal in this tick,
        // with its refresh pending, has that removal's refresh in the
        // pending one: the removal joins it (`Interpreter::refresh_again`)
        // or sets it (`Interpreter::refresh_before_removal`), and a step
        // that reads its animator runs both ways (`crate::both_ways`).
        let both_ways = self
            .refreshing
            .is_some_and(|r| r.borrow().both_ways && r.borrow().person == self.me);
        if self.world.removals.contains(&self.me) && self.me()?.person.is_some() && !both_ways {
            return Err(Trap::unsupported(format!(
                "{} (opcode {opcode}) on the thread of person {}, which is queued for removal: its \
                 animator's refresh as it left the lot (0x58da12), if the house view drew it, \
                 may have written what it reads",
                crate::primitives::primitive_name(opcode),
                self.me
            )));
        }
        Ok(())
    }

    /// Executes one instruction. At 0x474b99 a flagged frame dispatches
    /// through vtable slot +0xc. The object's implementation (0x44aa96)
    /// calls 0x474b13, which clears the flag in place and redispatches
    /// the same frame before counting or executing an instruction.
    pub fn step(&mut self) -> Result<Status, Trap> {
        if self.frame()?.tree & Frame::TREE_FLAG != 0 {
            let frame = self.frame_mut()?;
            frame.tree = frame.tree_id();
        }
        let (_owner_res, behavior, instruction) = self.current_cached()?;
        if instruction_refused(instruction.opcode) {
            // The separate instruction-flag hook writes to the shared
            // BHAV resource (0x474bf4 -> 0x474b33).
            return Err(Trap::unsupported(format!(
                "flagged instruction {:#06x} (0x474bf4)",
                instruction.opcode
            )));
        }
        if instruction.opcode >= 256 {
            self.call(behavior, instruction)?;
            return Ok(Status::Running);
        }
        // With a person's animator refresh pending, a primitive that may
        // read an animator runs both ways (`crate::both_ways`). Remove
        // Object Instance checks for itself (`Machine::remove`).
        if let Some(refreshing) = self.refreshing
            && refreshing.borrow().pending.is_some()
            && instruction.opcode != 18
            && !crate::placement::reads_no_animator(instruction.opcode, &instruction.operands)
        {
            return self.step_both_ways(refreshing, instruction.opcode);
        }
        let state = self.frame()?.primitive_state;
        // Go To Routing Slot applies these checks itself on its first run,
        // once it has named its slot and found its stack object on the lot
        // (`Machine::go_to_slot`), where it would go on to read an animator.
        let checks_itself = instruction.opcode == 45 && state == 0;
        if !crate::placement::reads_no_animator(instruction.opcode, &instruction.operands)
            && !checks_itself
        {
            self.refuse_unsettled_animator(instruction.opcode)?;
        }
        if state == RAN_TREE && instruction.opcode == 28 {
            // Run Tree By Name ran its tree: it takes the branch of the
            // tree's result.
            let result = self.me()?.last_result;
            self.frame_mut()?.primitive_state = 0;
            return self.branch(if result {
                instruction.on_true
            } else {
                instruction.on_false
            });
        }
        // Go To Routing Slot and Go To Relative Position keep the step
        // their route is at in the frame's primitive state and go on from
        // there (0x45abce, 0x45c634); Look Towards keeps whether its turn
        // started (0x45ab79).
        // Idle For Input keeps whether it started an action (0x45dce4).
        // Special Effect keeps its step (0x44aaa6), and Reach its
        // (0x45c9ba).
        // Generic Sims Call routines 39 and 40 keep whether their
        // neighborhood request is queued (0x45130b).
        // Non-person objects dispatch all 11 person-only opcodes through
        // `cXObject::RunPrimitive` (`0x452248` -> `0x45246a` -> `0x452455`),
        // raising native error 5 before reading operands or primitive state.
        let non_person_native_5 = self.me()?.person.is_none()
            && matches!(
                instruction.opcode,
                3 | 6 | 17 | 22 | 27 | 29 | 30 | 37 | 44 | 45 | 47
            );
        let resumes = non_person_native_5
            || matches!(instruction.opcode, 17 | 22 | 27 | 35 | 45 | 47)
            || (instruction.opcode == 1 && matches!(word(&instruction.operands, 0), 39 | 40));
        if state != 0 && !resumes {
            return Err(Trap::unsupported(format!(
                "resuming primitive {} with saved state {state:#x}",
                instruction.opcode
            )));
        }
        let place = self.thread_place();
        let flow = match self.primitive(instruction) {
            Ok(flow) => flow,
            Err(trap) => {
                if self
                    .inline_special_panel
                    .is_some_and(|inline| inline.has_unanswered())
                {
                    return Ok(Status::Yielded);
                }
                return Err(trap);
            }
        };
        if !matches!(instruction.opcode, 2 | 8 | 21 | 22 | 24 | 26 | 31 | 38 | 39) {
            self.order_validated = false;
            self.order_unique = false;
            self.last_order_cursor = None;
        }
        if self
            .inline_special_panel
            .is_some_and(|inline| inline.has_unanswered())
        {
            return Ok(Status::Yielded);
        }
        let result = match flow {
            Flow::Branch(result) => result,
            Flow::Yield => return Ok(Status::Yielded),
            Flow::Pushed => return Ok(Status::Running),
        };
        if self.thread_place() != place {
            // The primitive restarted the thread running it, as a reset
            // it set off does (a person Burn moves, or one that uses this
            // object and lets go of it). Its branch would land on the new
            // thread; what the original does then was not seen. The work
            // the primitive did stays, as for any fault partway through.
            let (tree, node) = place.and_then(|place| place.top).unwrap_or_default();
            return Err(Trap::unsupported(format!(
                "{} (opcode {}) at tree {tree:#06x} node {node} restarted the thread of object \
                 {}, which runs it, so its branch would land on the new thread",
                crate::primitives::primitive_name(instruction.opcode),
                instruction.opcode,
                self.me
            )));
        }
        let target = if result {
            instruction.on_true
        } else {
            instruction.on_false
        };
        // Fast path for the common case: branching to another instruction node
        // in the same BHAV with a single `me_mut()` CoW lookup.
        if target <= LAST_NODE {
            let count = behavior.instructions.len();
            let me = self.me_mut()?;
            me.last_result = result;
            let frame = me
                .stack
                .last_mut()
                .ok_or_else(|| Trap::invalid("empty stack".into()))?;
            frame.primitive_state = 0;
            if usize::from(target) >= count {
                return Err(Trap::invalid_branch(target, count));
            }
            frame.node = u16::from(target);
            return Ok(Status::Running);
        }
        {
            let me = self.me_mut()?;
            me.last_result = result;
            me.stack
                .last_mut()
                .ok_or_else(|| Trap::invalid("empty stack".into()))?
                .primitive_state = 0;
        }
        self.branch(target)
    }

    /// Where the running object's thread is ([`ThreadPlace`]). None for
    /// an object no longer on the lot.
    fn thread_place(&self) -> Option<ThreadPlace> {
        let stack = &self.world.objects.get(&self.me)?.stack;
        Some(ThreadPlace {
            depth: stack.len(),
            top: stack.last().map(|f| (f.tree, f.node)),
            restarts: self
                .world
                .frame_storage
                .get(&self.me)
                .map_or(0, |storage| storage.restarts),
        })
    }

    /// Calls the tree an instruction names (legacy lib.rs:1578).
    fn call(&mut self, caller_tree: &'a Behavior, instruction: &Instruction) -> Result<(), Trap> {
        let (stack_len, parent_node, parent_stack_object, parent_code_owner_type, first_temp) = {
            let me = self.me()?;
            let parent = me
                .stack
                .last()
                .ok_or_else(|| Trap::invalid("empty stack".into()))?;
            (
                me.stack.len(),
                parent.node,
                parent.stack_object,
                parent.code_owner_type,
                me.temps.first().copied(),
            )
        };
        if stack_len >= MAX_STACK {
            return Err(Trap::stack_overflow());
        }
        let owner = self.resolve_owner(parent_code_owner_type)?;
        let callee = self.behavior_from_owner(owner, instruction.opcode)?;
        let (argc, locals) = dimensions(callee)?;
        let from_temps = instruction.operands == [255; 8];
        let args: InlineWords = if from_temps {
            // All-0xFF operands pass the caller's temps as arguments.
            InlineWords::from(self.me()?.temps.get(..argc).ok_or_else(|| {
                Trap::unsupported("native argument read beyond eight temporaries".into())
            })?)
        } else {
            // Native copies a contiguous argc-word span beginning at the
            // instruction's operands, running on into the instructions that
            // follow it in memory (12 bytes each: opcode, branches, operands).
            let need = argc * 2;
            if need <= 8 {
                let mut args = InlineWords::new();
                for &pair in instruction.operands[..need].as_chunks::<2>().0 {
                    args.push(i16::from_le_bytes(pair));
                }
                args
            } else if need <= 16 {
                let mut buf = [0u8; 20];
                buf[..8].copy_from_slice(&instruction.operands);
                let mut len = 8usize;
                for next in caller_tree
                    .instructions
                    .iter()
                    .skip(usize::from(parent_node) + 1)
                {
                    if len >= need {
                        break;
                    }
                    buf[len..len + 2].copy_from_slice(&next.opcode.to_le_bytes());
                    buf[len + 2] = next.on_true;
                    buf[len + 3] = next.on_false;
                    buf[len + 4..len + 12].copy_from_slice(&next.operands);
                    len += 12;
                }
                if len < need {
                    return Err(Trap::unsupported(
                        "native call argument read past the end of the BHAV resource".into(),
                    ));
                }
                let mut args = InlineWords::new();
                for &pair in buf[..need].as_chunks::<2>().0 {
                    args.push(i16::from_le_bytes(pair));
                }
                args
            } else {
                let mut bytes = Vec::with_capacity(need + 12);
                bytes.extend_from_slice(&instruction.operands);
                for next in caller_tree
                    .instructions
                    .iter()
                    .skip(usize::from(parent_node) + 1)
                {
                    if bytes.len() >= need {
                        break;
                    }
                    bytes.extend_from_slice(&next.opcode.to_le_bytes());
                    bytes.extend_from_slice(&[next.on_true, next.on_false]);
                    bytes.extend_from_slice(&next.operands);
                }
                bytes
                    .get(..need)
                    .ok_or_else(|| {
                        Trap::unsupported(
                            "native call argument read past the end of the BHAV resource".into(),
                        )
                    })?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&b| i16::from_le_bytes(b))
                    .collect()
            }
        };
        let entry = if from_temps {
            first_temp.ok_or_else(|| Trap::invalid("object has no temps".into()))?
        } else {
            word(&instruction.operands, 0)
        };
        let node = entry_node(callee, entry)?;
        // The frame's locals start as whatever an earlier frame left in
        // the frame storage ([`Machine::push_frame`]).
        let frame = Frame {
            stack_object: parent_stack_object,
            tree: instruction.opcode,
            node,
            parameters: args,
            locals: InlineWords::from_elem(0, locals),
            primitive_state: 0,
            code_owner_type: parent_code_owner_type,
        };
        self.push_frame(frame, false)
    }

    /// Follows a branch target from the top frame (legacy lib.rs:1665).
    /// Returns pop the frame and branch the caller on the returned value,
    /// which may return again. The interpreter folds consecutive returns
    /// into this step, including clearing each returning frame's dispatch
    /// bit at 0x474b99/0x474b28 before its pop at 0x474d7e.
    fn branch(&mut self, mut target: u8) -> Result<Status, Trap> {
        let base = self.base;
        loop {
            match target {
                ERROR => return Err(Trap::error_branch()),
                RETURN_TRUE | RETURN_FALSE => {
                    let value = target == RETURN_TRUE;
                    // The original writes every branch target, a return
                    // too, into the frame's node word before it acts on it
                    // (0x474cea, 0x474d1b), so a popped frame leaves 0xfe or
                    // 0xff there in the frame storage. The capture of the
                    // Goth house's second tick shows it: a person's new
                    // frame finds 254 in a local that lands on such a word.
                    let frame = self.frame_mut()?;
                    frame.node = u16::from(target);
                    frame.tree = frame.tree_id();
                    self.pop_frame()?;
                    // A return counts as the thread's last result too
                    // (legacy lib.rs:1714), written once the frame is
                    // popped and a person's uses looked at (0x474da0).
                    let (stack_len, state) = {
                        let me = self.me_mut()?;
                        me.last_result = value;
                        (
                            me.stack.len(),
                            me.stack.last().map_or(0, |f| f.primitive_state),
                        )
                    };
                    if stack_len <= base {
                        return Ok(Status::Returned(value));
                    }
                    if state == RAN_TREE && self.current_cached()?.2.opcode == 28 {
                        // The frame's next step finishes the primitive.
                        return Ok(Status::Running);
                    }
                    if state != 0 && matches!(self.current_cached()?.2.opcode, 17 | 27 | 45) {
                        // A route that ran a door's tree goes on from the
                        // step its frame holds, and Idle For Input that
                        // started an action looks at the queue again
                        // (0x474daa: a frame with a primitive state runs
                        // its instruction again).
                        return Ok(Status::Running);
                    }
                    if state != 0 {
                        // A primitive that ran a tree and keeps a state
                        // (Idle For Input and others) resumes instead of
                        // branching (legacy lib.rs:1737). Run Functional
                        // Tree keeps none, so its call branches below.
                        return Err(Trap::unsupported(format!(
                            "return into a primitive with saved state {state:#x}"
                        )));
                    }
                    let call = self.current_cached()?.2;
                    target = if value { call.on_true } else { call.on_false };
                }
                _ if target > LAST_NODE => {
                    return Err(Trap::native(0x44c, "invalid branch target"));
                }
                _ => {
                    let (_, behavior, _) = self.resolve_active_frame()?;
                    let count = behavior.instructions.len();
                    if usize::from(target) >= count {
                        return Err(Trap::invalid_branch(target, count));
                    }
                    self.frame_mut()?.node = u16::from(target);
                    return Ok(Status::Running);
                }
            }
        }
    }
}
