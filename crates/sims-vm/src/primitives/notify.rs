//! Notify Stack Object out of Idle (opcode 49): end another object's wait.
//!
//! Ported from the old prototype's `notify_idle`
//! (legacy-final:crates/sims-vm/src/idle.rs), recovered from the original's
//! 0x4521a0 (which masks the frame's flag via 0x47536b) and 0x4521bb.
//!
//! The stack object must exist (native error 0x15). The primitive looks at
//! the instruction that object's thread is waiting on. If it is a Sleep
//! (opcode 0) or an Idle For Input (opcode 17), the waiting frame's first
//! parameter becomes 0, and for a Sleep the scheduler's countdown for the
//! object becomes 0 too, so its next turn finishes the wait.
//!
//! The waiting frame is the one 0x474f4d picks (0x45218e,
//! [`Machine::thread_depth`]): the top frame of the object's own thread,
//! below the outermost synchronous run (callback) on its stack, if any.
//! That holds for any target: me notifying myself from my Load tree, me
//! inside a callback nested in another, or another object that is itself
//! in the middle of a callback further up the chain of calls.
//!
//! Verified against the 1.91 handler 0x452159 (dispatched from the
//! general table 0x45246a, entry 49 -> 0x4522e5): registry lookup
//! 0x40743b, error 0x15 at 0x45217f, the frame 0x474f4d, the tree
//! 0x402052 looked up by the frame's tree word masked (0x47536b) and the
//! instruction's opcode masked (0x4521b5), the parameter cleared through
//! 0x47518b at 0x4521c2 / 0x4521ea, and for a Sleep the scheduler's
//! countdown set to 0 (0x4521d6, 0x431dc9). The true branch (0x4521ee) is
//! also where no frame (0x452195) or no instruction (0x4521b0) goes.
//! The port's difference: a waiting frame whose tree is missing or whose
//! node is past its tree fails loudly here, as no frame can wait there.
//! No live capture exercises it yet.

use crate::fault::Trap;
use crate::interpreter::Machine;
use crate::program::Tree;

impl Machine<'_, '_> {
    pub(crate) fn notify(&mut self) -> Result<bool, Trap> {
        let target = u16::try_from(self.frame()?.stack_object)
            .ok()
            .filter(|id| self.world.objects.contains_key(id))
            .ok_or_else(|| Trap::native(0x15, "Notify stack object is missing"))?;
        let depth = self.thread_depth(target)?;
        let object = &self.world.objects[&target];
        let Some(index) = depth.checked_sub(1) else {
            return Ok(true);
        };
        let frame = &object.stack[index];
        let tree = frame.tree_id();
        let Tree::Behavior(_, behavior) = self.program.tree(self.owner(frame)?, tree) else {
            return Err(Trap::missing_tree(tree));
        };
        let opcode = behavior
            .instructions
            .get(usize::from(frame.node))
            .ok_or_else(|| Trap::invalid("a waiting frame is outside its tree".into()))?
            .opcode
            & 0x7fff;
        if opcode == 0 || opcode == 17 {
            let object = self
                .world
                .objects
                .get_mut(&target)
                .ok_or_else(|| Trap::native(10, "missing object"))?;
            *object.stack[index]
                .parameters
                .first_mut()
                .ok_or_else(|| Trap::invalid("a waiting frame has no parameter".into()))? = 0;
            if opcode == 0 {
                object.set_countdown(0);
            }
            crate::interpreter::mark_frame_dirty(self.world, target, index);
        }
        Ok(true)
    }
}
