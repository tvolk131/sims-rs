//! Entering trees and the frame stack: pushing, popping, syncing frames to storage, and the locals.

use super::*;

impl<'a> Machine<'a, '_> {
    /// Pushes an entry frame for `tree`, running the object's own code.
    /// Mirrors the old prototype's `spawn` (legacy lib.rs:498). A tree that
    /// takes more than `most` arguments is refused: the original would copy
    /// words from beyond the caller's argument buffer.
    pub(crate) fn enter(
        &mut self,
        tree: u16,
        stack_object: i16,
        args: &[i16],
        most: usize,
        callback: bool,
    ) -> Result<(), Trap> {
        self.enter_as(self.me, tree, stack_object, args, most, callback)
    }

    /// [`Machine::enter`] with the code of `owner`'s type.
    pub(crate) fn enter_as(
        &mut self,
        owner: u16,
        tree: u16,
        stack_object: i16,
        args: &[i16],
        most: usize,
        callback: bool,
    ) -> Result<(), Trap> {
        let guid = self
            .world
            .objects
            .get(&owner)
            .ok_or_else(|| Trap::native(0x15, "missing object"))?
            .guid;
        let owner_type = self.world.type_id_for_guid(guid).ok_or_else(|| {
            Trap::invalid(format!("GUID 0x{guid:08X} is not in the lot's type table"))
        })?;
        let code_owner_type = i16::try_from(owner_type)
            .map_err(|_| Trap::invalid(format!("type ID {owner_type} does not fit a frame")))?;
        let owner = self.definition(guid)?.resource;
        let behavior = self.behavior(owner, tree)?;
        let (argc, locals) = dimensions(behavior)?;
        if args.len() > 255 {
            return Err(Trap::invalid(
                "entry arguments exceed the native limit of 255".into(),
            ));
        }
        if argc > most {
            return Err(Trap::unsupported(format!(
                "tree {tree:#06x} takes {argc} arguments; its caller supplies {most}"
            )));
        }
        let node = entry_node(behavior, args.first().copied().unwrap_or(0))?;
        let mut parameters = InlineWords::from(args);
        parameters.resize(argc, 0);
        if self.me()?.stack.len() >= MAX_STACK {
            return Err(Trap::stack_overflow());
        }
        self.push_frame(
            Frame {
                stack_object,
                tree,
                node,
                parameters,
                locals: InlineWords::from_elem(0, locals),
                primitive_state: 0,
                code_owner_type,
            },
            callback,
        )
    }

    /// Like [`Machine::enter_on`], returning `Ok(false)` on the three
    /// non-throwing push rejections of `0x47484a` (`0x4748b0` missing tree,
    /// `0x474917` negative indexed entry on kind-4 BHAV, `0x474921` empty
    /// BHAV with `node >= instruction count`). Used by `Idle For Input`
    /// (`0x45dcaf`) so declined pushes fall through to action cancellation.
    pub(crate) fn try_enter_on(
        &mut self,
        target: u16,
        tree: u16,
        args: &[i16],
    ) -> Result<bool, Trap> {
        self.try_enter_on_with_state(target, tree, args, None)
    }

    /// Like [`Self::try_enter_on`], optionally updating the caller frame's
    /// `primitive_state` right before [`Self::push_frame`] (only when the push
    /// is accepted and validated), so `push_frame`'s `sync_top_frame` flushes
    /// the new state into `frame_storage` immediately while a declined push
    /// leaves the caller frame untouched.
    pub(crate) fn try_enter_on_with_state(
        &mut self,
        target: u16,
        tree: u16,
        args: &[i16],
        caller_state: Option<i32>,
    ) -> Result<bool, Trap> {
        let guid = self
            .world
            .objects
            .get(&target)
            .ok_or_else(|| Trap::native(0x15, "missing object"))?
            .guid;
        let owner = self.definition(guid)?.resource;
        let behavior = match self.program.tree(owner, tree) {
            Tree::Behavior(_, behavior) => behavior,
            // 0x47484a -> 0x401ffb -> 0x402154: IDs below 0x100 return null
            // from GetFile, so PushTree returns false identically to a missing
            // BHAV.
            Tree::Missing | Tree::Primitive(_) => return Ok(false),
        };
        if !can_push_behavior(behavior, args) {
            return Ok(false);
        }
        self.enter_on_with_state(target, tree, args, caller_state)?;
        Ok(true)
    }

    /// Pushes a frame that runs a tree of another object's type, with
    /// that object as its stack object (Run Tree By Name, 0x44e9d2).
    pub(crate) fn enter_on(&mut self, target: u16, tree: u16, args: &[i16]) -> Result<(), Trap> {
        self.enter_on_with_state(target, tree, args, None)
    }

    fn enter_on_with_state(
        &mut self,
        target: u16,
        tree: u16,
        args: &[i16],
        caller_state: Option<i32>,
    ) -> Result<(), Trap> {
        let guid = self
            .world
            .objects
            .get(&target)
            .ok_or_else(|| Trap::native(0x15, "missing object"))?
            .guid;
        let owner_type = self.world.type_id_for_guid(guid).ok_or_else(|| {
            Trap::invalid(format!("GUID 0x{guid:08X} is not in the lot's type table"))
        })?;
        let owner = self.definition(guid)?.resource;
        let behavior = self.behavior(owner, tree)?;
        let (argc, locals) = dimensions(behavior)?;
        let parameters = InlineWords::from(args.get(..argc).ok_or_else(|| {
            Trap::unsupported(format!(
                "tree {tree:#06x} of object {target} takes {argc} arguments, more than the {} \
                 supplied (0x47484a reads past the caller's argument buffer)",
                args.len()
            ))
        })?);
        let node = entry_node(behavior, args.first().copied().unwrap_or(0))?;
        if self.me()?.stack.len() >= MAX_STACK {
            return Err(Trap::stack_overflow());
        }
        if let Some(state) = caller_state {
            self.frame_mut()?.primitive_state = state;
        }
        self.push_frame(
            Frame {
                stack_object: target as i16,
                tree,
                node,
                parameters,
                locals: InlineWords::from_elem(0, locals),
                primitive_state: 0,
                code_owner_type: owner_type as i16,
            },
            false,
        )
    }

    /// Brings the object's frame storage up to date with its live frames
    /// ([`sims_sim::FrameStorage`]). The storage of an object that has
    /// none yet is the live frames one after another, as the original
    /// lays out a saved thread when it reads it.
    ///
    /// What the words beyond the frames start as, checked against the 1.91
    /// disassembly:
    ///
    /// - A new object's block, and a save before version 0x19: zero. The
    ///   block allocator (0x4745b7) zeroes the part it grows (0x474605 to
    ///   0x47460f) before copying the old words over, and an older save's
    ///   frames (0x474fc3) are pushed one by one (0x4752be) into an empty
    ///   block.
    /// - A save from version 0x19: zero here is a deliberate substitute.
    ///   The read allocates the saved capacity (0x4750ed) and zeroes only
    ///   its first four bytes (0x4750fc); the frames are then placed one
    ///   after another (0x475128 to 0x475217) and each reads only its
    ///   header, parameters and locals (0x474694). The rest of the block is
    ///   whatever the heap held, which nothing deterministic can match.
    pub(super) fn sync_frames(&mut self) -> Result<(), Trap> {
        let me = self.me;
        let object = self
            .world
            .objects
            .get(&me)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        let storage = self.world.frame_storage.entry(me).or_insert_with(|| {
            let mut storage = sims_sim::FrameStorage::default();
            let mut at = 0;
            for frame in &object.stack {
                storage.offsets.push(at as u32);
                at += frame_words(frame.parameters.len(), frame.locals.len());
            }
            storage
        });
        if storage.offsets.len() != object.stack.len() {
            return Err(Trap::invalid(format!(
                "object {me} has {} frames and storage for {}",
                object.stack.len(),
                storage.offsets.len()
            )));
        }
        for (depth, frame) in object.stack.iter().enumerate() {
            let offset = storage.offsets[depth];
            write_frame_to_storage(storage, depth, frame, offset);
        }
        Ok(())
    }

    /// Incrementally syncs only the top frame (plus any lower frames marked
    /// dirty by cross-frame mutations) into `frame_storage` when
    /// `frame_storage` already exists and matches stack depth; falls back to
    /// full [`Self::sync_frames`] on first sync.
    pub(super) fn sync_top_frame(&mut self) -> Result<(), Trap> {
        let me = self.me;
        let Some(object) = self.world.objects.get(&me) else {
            return Err(Trap::native(10, "missing object"));
        };
        let stack_len = object.stack.len();
        let Some(existing) = self.world.frame_storage.get(&me) else {
            if self.world.dirty_frames.contains_key(&me) {
                self.world.dirty_frames.as_mut().remove(&me);
            }
            return self.sync_frames();
        };
        if existing.offsets.len() != stack_len {
            return Err(Trap::invalid(format!(
                "object {me} has {} frames and storage for {}",
                stack_len,
                existing.offsets.len()
            )));
        }
        let dirty_mask = if self.world.dirty_frames.contains_key(&me) {
            self.world.dirty_frames.as_mut().remove(&me).unwrap_or(0)
        } else {
            0
        };
        if stack_len == 0 {
            return Ok(());
        }
        if dirty_mask == u64::MAX {
            return self.sync_frames();
        }
        let top = stack_len - 1;
        let storage = self
            .world
            .frame_storage
            .get_mut(&me)
            .expect("checked present");
        if dirty_mask != 0 {
            let mut mask = dirty_mask;
            while mask != 0 {
                let depth = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                if depth < top {
                    let offset = storage.offsets[depth];
                    write_frame_to_storage(storage, depth, &object.stack[depth], offset);
                }
            }
        }
        let offset = storage.offsets[top];
        write_frame_to_storage(storage, top, &object.stack[top], offset);
        Ok(())
    }

    /// Where the next frame would start: after the top live frame.
    fn frames_end(&self) -> usize {
        let object = self.world.objects.get(&self.me);
        let storage = self.world.frame_storage.get(&self.me);
        match (
            object.and_then(|o| o.stack.last()),
            storage.and_then(|s| s.offsets.last()),
        ) {
            (Some(frame), Some(&offset)) => {
                offset as usize + frame_words(frame.parameters.len(), frame.locals.len())
            }
            _ => 0,
        }
    }

    /// How many of object `id`'s frames belong to its own thread, below
    /// any synchronous run (0x474f4d). The top one of them is the frame
    /// a Sleep or Idle For Input waits in, which Notify (0x45218e) and
    /// the wake (0x44576b) look at.
    ///
    /// 0x474f4d walks the frames up from the bottom, stops at the first
    /// whose tree word is -1 (the mark 0x4749b5 pushes, 0x4749d9 ->
    /// 0x4752be) and takes the frame below it. With no mark it takes the
    /// top frame. A mark at the bottom, or no frames, gives none (0). So
    /// with synchronous runs nested on one object, the frame is the one
    /// below the outermost run, not below the innermost.
    ///
    /// The port keeps the mark it writes in the frame storage: the eight
    /// words [`Machine::write_mark`] writes between the frame below and
    /// the first frame of the run, which is the only way two live frames
    /// are not contiguous there. A mark the original saved stays a frame
    /// of its own with tree 0xffff when a save is imported, and the raw
    /// tree word compared (0x474f70..0x474f77) finds it the same way.
    pub(crate) fn thread_depth(&self, id: u16) -> Result<usize, Trap> {
        let object = self
            .world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        let saved_mark = object.stack.iter().position(|f| f.tree == u16::MAX);
        let Some(storage) = self.world.frame_storage.get(&id) else {
            return Ok(saved_mark.unwrap_or(object.stack.len()));
        };
        if storage.offsets.len() != object.stack.len() {
            return Err(Trap::invalid(format!(
                "object {id} has {} frames and storage for {}",
                object.stack.len(),
                storage.offsets.len()
            )));
        }
        let mut end = 0;
        for (depth, frame) in object.stack.iter().enumerate() {
            let offset = storage.offsets[depth] as usize;
            if Some(depth) == saved_mark
                || (offset == end + 8 && storage.words.get(end) == Some(&Some(-1)))
            {
                return Ok(depth);
            }
            end = offset + frame_words(frame.parameters.len(), frame.locals.len());
        }
        Ok(object.stack.len())
    }

    /// Writes the mark the original puts above the top frame before it
    /// runs a tree synchronously (0x4749b5): eight words, -1, three
    /// zeros, 1 and three zeros. Returns where the tree's frame starts.
    /// The mark is written even when the tree turns out to be missing.
    pub(crate) fn write_mark(&mut self) -> Result<usize, Trap> {
        self.sync_top_frame()?;
        let start = self.frames_end();
        let storage = self
            .world
            .frame_storage
            .get_mut(&self.me)
            .ok_or_else(|| Trap::invalid("no frame storage".into()))?;
        if storage.words.len() < start + 8 {
            storage.words.resize(start + 8, Some(0));
        }
        for (word, value) in storage.words[start..start + 8]
            .iter_mut()
            .zip([-1, 0, 0, 0, 1, 0, 0, 0])
        {
            *word = Some(value);
        }
        Ok(start + 8)
    }

    /// What the synchronous run (0x4749b5) leaves when it cannot push its
    /// tree (0x47484a returns false): the mark is written
    /// ([`Machine::write_mark`]), popped again (0x474ada, 0x4752f6), and the
    /// thread's virtual function 8 runs (0x474ae5), as after every pop. For
    /// an object that is a bare `ret` (0x46fb64, vtables 0x666d34 and
    /// 0x666c20); for a person it looks at the last object use
    /// (0x45e5fd, [`Machine::release_use`]), with the frame count the pop
    /// leaves. A use made by the port always has a live frame here, so
    /// this ends only a use a save brought in deeper than the thread is.
    /// **Kept**: the original's frame count (0x474fb9) counts the marks of
    /// the synchronous runs still open below as frames, and the port's
    /// counts (here, at every pop and in the depths it notes) leave them
    /// out. That is consistent for the uses the port makes; for such a
    /// deep use, inside a synchronous run nested in another, the two counts
    /// differ by the marks open.
    pub(crate) fn refuse_sync_run(&mut self) -> Result<(), Trap> {
        self.write_mark()?;
        let last_result = self.me()?.last_result;
        self.release_use(last_result)
    }

    /// Pushes a frame. Its locals start as the words the frame storage
    /// holds where they land, not as zero. `callback` says the frame is the
    /// first of a tree run synchronously, which goes above a mark.
    /// A new frame's header copy clears the tree flag (0x4751bd).
    pub(super) fn push_frame(&mut self, mut frame: Frame, callback: bool) -> Result<(), Trap> {
        self.active_frame = None;
        frame.tree = frame.tree_id();
        let start = if callback {
            self.write_mark()?
        } else {
            self.sync_top_frame()?;
            self.frames_end()
        };
        let me = self.me;
        let depth = self.me()?.stack.len() as u32;
        let storage = self
            .world
            .frame_storage
            .get_mut(&me)
            .ok_or_else(|| Trap::invalid("no frame storage".into()))?;
        let (args, locals) = (frame.parameters.len(), frame.locals.len());
        let end = start + frame_words(args, locals);
        if storage.words.len() < end {
            storage.words.resize(end, Some(0));
        }
        for (i, local) in frame.locals.iter_mut().enumerate() {
            match storage.words[start + 8 + args + i] {
                Some(value) => *local = value,
                None => {
                    storage.unknown.insert((depth, i as u32));
                }
            }
        }
        storage.offsets.push(start as u32);
        self.me_mut()?.stack.push(frame);
        Ok(())
    }

    /// Pops the top frame (0x4752f6). What it held stays in the frame
    /// storage. Then, for a person, the objects it uses are looked at (the
    /// object's virtual function 8; [`Machine::release_use`]).
    pub(crate) fn pop_frame(&mut self) -> Result<(), Trap> {
        self.active_frame = None;
        self.sync_top_frame()?;
        let me = self.me;
        self.me_mut()?.stack.pop();
        let depth = self.me()?.stack.len();
        self.world.forget_trip_tail_below(me, depth);
        if let Some(storage) = self.world.frame_storage.get_mut(&me) {
            storage.offsets.pop();
            let depth = storage.offsets.len() as u32;
            if !storage.unknown.is_empty() {
                storage.unknown.retain(|&(frame, _)| frame != depth);
            }
        }
        let last_result = self.me()?.last_result;
        self.release_use(last_result)
    }

    /// Drops every frame. What they held stays in the frame storage. A
    /// person using an object fails: how the original ends those uses
    /// here is not known.
    pub(crate) fn clear_frames(&mut self) -> Result<(), Trap> {
        self.active_frame = None;
        if self
            .me()?
            .person
            .as_ref()
            .is_some_and(|p| !p.object_uses.is_empty())
        {
            return Err(Trap::unsupported(
                "dropping the frames of a person that is using an object".into(),
            ));
        }
        self.sync_frames()?;
        let me = self.me;
        if self.world.dirty_frames.contains_key(&me) {
            self.world.dirty_frames.as_mut().remove(&me);
        }
        self.me_mut()?.stack.clear();
        self.world.forget_trip_tail_below(me, 0);
        let storage = self.world.frame_storage.entry(me).or_default();
        storage.offsets.clear();
        storage.unknown.clear();
        storage.restarts = storage.restarts.wrapping_add(1);
        Ok(())
    }

    /// Returns whether a local of the top frame still holds half of a pointer.
    pub(crate) fn is_unknown_local(&self, local: usize) -> Result<bool, Trap> {
        let depth = self.me()?.stack.len().saturating_sub(1) as u32;
        Ok(self
            .world
            .frame_storage
            .get(&self.me)
            .is_some_and(|s| s.unknown.contains(&(depth, local as u32))))
    }

    /// Returns which half of a 32-bit `code_owner` pointer (`+6` low half or
    /// `+7` high half) `local` of the top frame overlaps, if it still holds
    /// an unwritten pointer half.
    ///
    /// Because every frame offset and `frame_words` size is a multiple of 4
    /// words (`0x475198`), header word `+6` (`lo16`) always sits at
    /// `word_index % 4 == 2` and header word `+7` (`hi16`) always sits at
    /// `word_index % 4 == 3`.
    pub(crate) fn unknown_local_pointer_half(
        &self,
        local: usize,
    ) -> Result<Option<PointerHalf>, Trap> {
        let me = self.me()?;
        let Some(frame) = me.stack.last() else {
            return Ok(None);
        };
        let depth = me.stack.len() - 1;
        let Some(storage) = self.world.frame_storage.get(&self.me) else {
            return Ok(None);
        };
        if !storage.unknown.contains(&(depth as u32, local as u32)) {
            return Ok(None);
        }
        let Some(&offset) = storage.offsets.get(depth) else {
            return Ok(None);
        };
        let word = offset as usize + 8 + frame.parameters.len() + local;
        Ok(match word % 4 {
            2 => Some(PointerHalf::Low),
            3 => Some(PointerHalf::High),
            _ => None,
        })
    }

    /// Fails if a local of the top frame still holds half of a pointer.
    pub(crate) fn check_local(&self, local: usize) -> Result<(), Trap> {
        if self.is_unknown_local(local)? {
            return Err(Trap::unsupported(format!(
                "reading local {local}, which starts as half of a pointer the original left \
                 in the frame storage"
            )));
        }
        Ok(())
    }

    /// Notes that a local of the top frame has been written.
    pub(crate) fn wrote_local(&mut self, local: usize) {
        let depth = self
            .world
            .objects
            .get(&self.me)
            .map_or(0, |o| o.stack.len().saturating_sub(1)) as u32;
        let key = (depth, local as u32);
        if self
            .world
            .frame_storage
            .get(&self.me)
            .is_some_and(|s| s.unknown.contains(&key))
            && let Some(storage) = self.world.frame_storage.get_mut(&self.me)
        {
            storage.unknown.remove(&key);
        }
    }
}

/// Which 16-bit half of a 32-bit `code_owner` pointer (`cObjectModule*`,
/// frame header words `+6` and `+7`) an uninitialized local overlaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PointerHalf {
    /// Header word `+6` (`word_index % 4 == 2`): low 16 bits of `code_owner`.
    Low,
    /// Header word `+7` (`word_index % 4 == 3`): high 16 bits of `code_owner`.
    High,
}

/// Writes one frame's header, parameters, and locals into `storage` at
/// `offset`.
fn write_frame_to_storage(
    storage: &mut sims_sim::FrameStorage,
    depth: usize,
    frame: &Frame,
    offset: u32,
) {
    let start = offset as usize;
    let (args, locals) = (frame.parameters.len(), frame.locals.len());
    let end = start + frame_words(args, locals);
    if storage.words.len() < end {
        storage.words.resize(end, Some(0));
    }
    let state = frame.primitive_state;
    let header = [
        Some(frame.tree as i16),
        Some(frame.node as i16),
        Some(frame.stack_object),
        Some((locals | (args << 8)) as i16),
        Some(state as i16),
        Some((state >> 16) as i16),
        None,
        None,
    ];
    storage.words[start..start + 8].copy_from_slice(&header);
    for (i, &value) in frame.parameters.iter().enumerate() {
        storage.words[start + 8 + i] = Some(value);
    }
    if storage.unknown.is_empty() {
        for (i, &value) in frame.locals.iter().enumerate() {
            storage.words[start + 8 + args + i] = Some(value);
        }
    } else {
        for (i, &value) in frame.locals.iter().enumerate() {
            let unknown = storage.unknown.contains(&(depth as u32, i as u32));
            storage.words[start + 8 + args + i] = (!unknown).then_some(value);
        }
    }
}

/// Marks a frame `depth` of `object_id` as dirty when `frame_storage` already
/// tracks `object_id`, so its next `sync_top_frame` flushes that frame into
/// `frame_storage` at the exact same point full `sync_frames` would have.
pub(crate) fn mark_frame_dirty(world: &mut World, object_id: u16, depth: usize) {
    if !world.frame_storage.contains_key(&object_id) {
        return;
    }
    let bit = if depth < 64 { 1u64 << depth } else { u64::MAX };
    let entry = world.dirty_frames.as_mut().entry(object_id).or_insert(0);
    *entry |= bit;
}

/// A tree's argument and local counts, as its format limits them
/// (legacy lib.rs:1550). Format 0x8000 always has four arguments and no
/// locals, and 0x8001 caps both at four. The local count is a byte.
/// Shared with callers that predict a call's argument count
/// ([`Behavior::frame_dimensions`]).
pub(super) fn dimensions(behavior: &Behavior) -> Result<(usize, usize), Trap> {
    behavior.frame_dimensions().map_err(|e| match e {
        FrameDimensionsError::Empty => Trap::invalid("BHAV has no instructions".into()),
        FrameDimensionsError::Format(format) => {
            Trap::unsupported(format!("BHAV format {format:#06x}"))
        }
    })
}

/// The words a frame takes in the frame storage: eight for its header,
/// then its parameters and locals, padded to a multiple of four.
fn frame_words(parameters: usize, locals: usize) -> usize {
    8 + ((parameters + locals + 3) & !3)
}

/// The node a call enters at (legacy lib.rs:1783). Only indexed trees
/// (kind 4) use the entry argument, clamped to the last node.
pub(super) fn entry_node(behavior: &Behavior, entry: i16) -> Result<u16, Trap> {
    if behavior.kind != 4 {
        return Ok(0);
    }
    let entry = u16::try_from(entry)
        .map_err(|_| Trap::unsupported("negative indexed BHAV entry".into()))?;
    let last = behavior.instructions.len().saturating_sub(1);
    Ok(entry.min(u16::try_from(last).unwrap_or(u16::MAX)))
}

/// The little-endian word at `offset` in an instruction's operands.
pub(crate) fn word(operands: &[u8; 8], offset: usize) -> i16 {
    i16::from_le_bytes([operands[offset], operands[offset + 1]])
}
