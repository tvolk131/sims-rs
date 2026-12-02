//! Run Tree By Name (opcode 28): run a tree of the stack object's type,
//! found by its name.
//!
//! Ported from the old prototype's `run_named_tree`, `named_tree_binding`
//! and `push_target_tree` (legacy/crates/sims-vm/src/person.rs), recovered
//! from the original's 0x44e9d2 and 0x4021f2.
//!
//! Operands: the string table that holds the name (word 0), whether that
//! table is the global file's or the running code's (byte 2 bit 0), the
//! name's number in the table, from 1 (byte 4), and how to run the tree
//! (byte 5).
//!
//! The name is looked up among the trees of the stack object's file, its
//! semi-global file and the global file ([`crate::Program::named_tree`]).
//! No name, or no tree with it, is the false branch.
//!
//! The handler is 0x44ba26. It loads `STR#` table `word 0` through `0x47028b`
//! (argument 3 zero) from the global file when `byte 2 bit 0` is set
//! (`0x44ba57`–`0x44ba65`), from the running code owner's own file (`0x416920`,
//! `[module + 8]`) when `byte 2 bit 0` is clear and the running frame's tree ID
//! is private (`0x1000..=0x1fff`, `0x44ba6a`–`0x44ba86`), or from the code
//! owner's semi-global file (`vtable[0](0x2000)`, `[module + 0xc]`) otherwise
//! (`0x44ba88`–`0x44baa3`). Byte 5 picks how the tree runs:
//!
//! - Mode 2: the tree is pushed on the running thread as a frame of the
//!   stack object's type, with the running object's temps as its
//!   arguments. When it returns, the instruction takes the branch of its
//!   result. Before the push the running object is woken (its scheduler
//!   countdown goes back into the Sleep it waits in). A person that runs a
//!   tree this way also starts using the stack object (the person's
//!   virtual function 0x34, 0x45e59b; [`Machine::count_use`]), which its
//!   return ends.
//! - Mode 1: the tree runs at once, to its end, on the stack object's own
//!   thread (0x44bb4b picks that thread; 0x44bc1b calls 0x4749b5). It is a
//!   tree of the stack object's file, the stack object is its own stack
//!   object, and the arguments pointer is null, so the arguments are the
//!   stack object's temps (0x47484a). True takes the true branch and false
//!   the false one; nobody is woken and no use is counted. A tree that
//!   would wait fails, as in the original (native error 0x44f). The
//!   original returns false at once if the stack object's thread is in an
//!   error state (0x4749cc); objects here are never in one.
//! - Mode 0 runs the tree the same way, but on the running object's own
//!   thread (0x44bb75 picks it): I stay me, the stack object is still its
//!   stack object, and the arguments are my temps. 0x4749b5 treats the
//!   running thread like any other: it pushes a stop frame (tree -1) and
//!   the tree's frame above the frames already there, runs until the stop
//!   frame is reached, and puts back the thread's +4 word it cleared. So
//!   the tree runs above my frames and they are untouched. Mode 1 when the
//!   stack object is me is the same run.
//!
//! The advertisements a check tree may change are one global record
//! (0x6c437c, [`sims_sim::World::advertisement_record`]), the same through
//! any run.

use crate::factory::TURN_BUDGET;
use crate::fault::Trap;
use crate::interpreter::{Flow, Machine, RAN_TREE, word};
use crate::program::TREE_NAMES;

impl Machine<'_, '_> {
    pub(crate) fn run_named_tree(&mut self, operands: &[u8; 8]) -> Result<Flow, Trap> {
        let frame = self.frame()?;
        let target = frame.stack_object;
        let table = word(operands, 0) as u16;
        // 0x44ba57..0x44baa3: global when bit 0 of byte 2 is set; otherwise
        // the code owner's private file ([module + 8], 0x416920) when the
        // running frame's tree is private (0x1000..=0x1fff, 0x4021ab == 2),
        // or the code owner's semi-global file (vtable[0](0x2000), [module + 0xc]).
        let strings = if operands[2] & 1 != 0 {
            Some(self.program.global)
        } else {
            let owner = self.owner(frame)?;
            if matches!(frame.tree, 0x1000..=0x1fff) {
                Some(owner)
            } else {
                self.fast.map_or_else(
                    || self.program.semi_globals.get(&owner).copied().flatten(),
                    |fast| fast.semi_global(owner),
                )
            }
        };
        let name = match strings.and_then(|res| self.program.libraries.get(&res)) {
            None => None,
            Some(library) => {
                if let Some(why) = library.unported_strings.get(&table) {
                    return Err(Trap::unsupported(format!(
                        "Run Tree By Name's STR# {table} {why}: not ported"
                    )));
                }
                let entries = match library.loaded_strings.get(&table) {
                    Some(loaded) => loaded.as_deref(),
                    None => library.strings.get(&table).map(Vec::as_slice).or_else(|| {
                        (table == TREE_NAMES && !library.tree_names.is_empty())
                            .then_some(library.tree_names.as_slice())
                    }),
                };
                if entries.is_none() && library.legacy_strings.contains(&table) {
                    return Err(Trap::unsupported(format!(
                        "Run Tree By Name's file has no STR# {table} but a legacy CST {table}, \
                         which the original's loader reads instead (0x4702c7, 0x47018e to \
                         0x4701e6): not ported"
                    )));
                }
                entries
                    .and_then(|entries| {
                        usize::from(operands[4])
                            .checked_sub(1)
                            .and_then(|i| entries.get(i))
                    })
                    .filter(|name| !name.is_empty())
            }
        };
        let Some(name) = name else {
            return Ok(Flow::Branch(false));
        };
        if operands[5] > 2 {
            return Err(Trap::native(0x2c, "invalid Run Tree By Name mode"));
        }
        let object = u16::try_from(target)
            .ok()
            .and_then(|id| self.world.objects.get(&id))
            .ok_or_else(|| Trap::native(0x15, "Run Tree By Name target is missing"))?;
        let owner = self.definition(object.guid)?.resource;
        let Some(tree) = self
            .program
            .named_tree(owner, name)
            .map_err(Trap::unsupported)?
        else {
            return Ok(Flow::Branch(false));
        };
        let target = target as u16;
        if operands[5] != 2 {
            // Mode 0 runs on my thread and mode 1 on the stack object's.
            let thread = if operands[5] == 0 { self.me } else { target };
            let temps = self.world.objects[&thread].temps.clone();
            // 0x4749b5 -> 0x47484a -> 0x474ada..0x474ae8: if PushTree rejects
            // the tree (missing, primitive/out-of-range, empty BHAV, or kind-4
            // with negative entry arg), 0x4749b5 still writes its synchronous
            // mark on `thread`, pops the stop frame, and returns false cleanly.
            let pushable = match self.program.tree(owner, tree) {
                crate::program::Tree::Behavior(_, behavior) => {
                    !behavior.instructions.is_empty()
                        && !(behavior.kind == 4 && temps.first().copied().unwrap_or(0) < 0)
                }
                crate::program::Tree::Missing | crate::program::Tree::Primitive(_) => false,
            };
            if !pushable {
                self.interpreter()
                    .machine(self.world, thread, 0, true)
                    .write_mark()?;
                return Ok(Flow::Branch(false));
            }
            let result = self.interpreter().call_as(
                self.world,
                thread,
                target,
                tree,
                target as i16,
                &temps,
                temps.len(),
                TURN_BUDGET,
                self.checking,
            );
            let result = result.map_err(|fault: crate::fault::Fault| {
                fault.unsupported_in(format!(
                    "Run Tree By Name mode {}: tree {tree:#06x} of object {target} on \
                         object {thread}'s thread",
                    operands[5]
                ))
            })?;
            return Ok(Flow::Branch(result));
        }
        // 0x44bc30..0x44bc47: wake me, then call vtable[0x34] (PushTree). If
        // PushTree returns false (0x47484a: missing, primitive/out-of-range,
        // empty, or kind-4 negative entry), 0x44bc3b branches false without
        // writing RAN_TREE or counting a use.
        let temps = self.me()?.temps.clone();
        self.wake(self.me)?;
        if !self.try_enter_on(target, tree, &temps)? {
            return Ok(Flow::Branch(false));
        }
        let me = self.me;
        let below_depth = self
            .me()?
            .stack
            .len()
            .checked_sub(2)
            .ok_or_else(|| Trap::invalid("no caller frame below Run Tree By Name".into()))?;
        self.me_mut()?
            .stack
            .get_mut(below_depth)
            .ok_or_else(|| Trap::invalid("no caller frame below Run Tree By Name".into()))?
            .primitive_state = RAN_TREE;
        crate::interpreter::mark_frame_dirty(self.world, me, below_depth);
        if self.me()?.person.is_some() {
            self.count_use(target, false)?;
        }
        Ok(Flow::Pushed)
    }
}
