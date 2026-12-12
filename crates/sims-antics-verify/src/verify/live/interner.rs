//! Event kinds, frame values and trace prefix nodes.

use super::*;

// ============================================================================
// Events and trace prefixes
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum EventKind {
    /// A primitive or subroutine call.
    Primitive {
        /// The node it runs at: a primitive that yields (or a tree it runs) keeps this
        /// frame on the stack at that node.
        node: u8,
        opcode: u16,
        operands: [u8; 8],
        /// Extended inline call arguments read from the following instructions.
        inline_args: Vec<u8>,
        /// The whole instruction suffix after a call whose callee arity is unknown.
        unknown_arity_suffix: Option<Vec<u8>>,
        /// The called tree's argument count in this side's file, for subroutine calls.
        callee_arity: Option<usize>,
        /// Whether this side's file says the called tree reads no operand bytes, so
        /// `operands` is the normalized `[0xFF; 8]` ([`LiveContext::argless_callees`]).
        argless: bool,
        /// `(params, locals)` of the running frame. Frame storage is one word stack,
        /// so a tree the primitive runs (a call, or a callback such as a routing door
        /// tree or Idle For Input's interaction) starts after this frame and its
        /// initial locals are whatever an earlier frame left there
        /// (`interpreter.rs:1195`).
        caller_frame: (usize, usize),
    },
    /// An `Expression` read of an untracked operand.
    Read {
        scope: u8,
        idx: i16,
        indirect: Option<Val>,
    },
    /// Behavioral-mode check that the running object is a person, made by the first read
    /// of one of its person data words `0..MY_PERSON_WORDS` other than word 37 on a path
    /// ([`MY_PERSON_WORDS`]). It fails with native error 0x1c exactly when the object is
    /// not a person, whichever word is read, and changes nothing.
    RequirePerson,
    /// An `Expression` that writes an untracked operand (or a mutating compare on one).
    Write {
        op: u8,
        scope: u8,
        idx: i16,
        indirect: Option<Val>,
        rhs: Val,
    },
    /// Behavioral-mode `RandomNumber` (opcode 8) with a safe tracked destination
    /// (`Temp(0..8)`, `Local(0..locals)`, `Param(0..args)`, or `Attr(0..my_attr)`).
    /// Destination-independent so `temp[k]` vs `local[m]` draws equate when live outputs match.
    RandomDraw { range: RandomRange },
    /// Behavioral-mode `GetDistanceTo` (opcode 11) with a valid temp destination (`0..8`).
    /// Destination-independent so `temp[k]` vs `temp[j]` draws equate when live outputs match.
    DistanceTo {
        from: DistanceFrom,
        stack_object: Val,
    },
    /// Behavioral-mode `Relationship` (opcode 26, read mode) with a safe tracked destination.
    RelationshipRead {
        column: u8,
        direction: u8,
        flags: u8,
        named: Option<Val>,
        stack_object: Val,
    },
    /// Behavioral-mode `Relationship` (opcode 26, write mode) with a safe tracked value.
    RelationshipWrite {
        column: u8,
        direction: u8,
        flags: u8,
        named: Option<Val>,
        stack_object: Val,
        value: Val,
    },
}

/// A frame slot a primitive reads or writes, with what the checker knows about it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum FrameVal {
    /// A read of `param`/`local` `idx`: its value, or where it falls outside the frame
    /// ([`Outside`]), and whether it is a local the tree may not have written yet.
    Read(u8, i16, Result<Val, Outside>, bool),
    /// A destination `param`/`local` `idx`: inside the frame, or where outside it.
    Dst(u8, i16, Result<(), Outside>),
    /// Every local, and which may be unwritten (text formatting `$Local` tokens).
    AllLocals(Vec<Val>, Vec<bool>),
    /// The locals text formatting may read, from the file's own strings
    /// ([`LiveContext::text_reads`]): each slot, its value or where it falls outside the
    /// frame, and whether it may be unwritten.
    TextLocals(Vec<(i16, Result<Val, Outside>, bool)>),
    /// Every parameter and local, and which locals may be unwritten (unmodeled primitive).
    WholeFrame(Vec<Val>, Vec<Val>, Vec<bool>),
    /// A generic operand a primitive reads and acts on by value only, under the
    /// behavioral relation (`Explorer::value_operands`): its value, whatever scope and
    /// slot spell it. The event's operand bytes for it are 0.
    Value(Val),
    /// The arguments a call passes, whether from its operand words or the temps; `None`
    /// for one the callee overwrites unseen ([`LiveContext::dead_args`]). The call's
    /// operands are then compared as zeros: with at most 4 arguments and a callee that is
    /// not indexed, the VM reads nothing else of them (`interpreter.rs:1539`,
    /// `entry_node`).
    CallArgs(Vec<Option<Val>>),
    /// The locals a built-in primitive's renamable operands name, under the behavioral
    /// relation (`Explorer::local_names`), in operand order. The event's operand bytes
    /// for them are 0.
    Locals(Vec<LocalName>),
}

/// What a primitive event records for a local one of its renamable operands names
/// ([`FrameVal::Locals`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum LocalName {
    /// A local in the frame the primitive only reads; its frame reads show it
    /// [`BY_VALUE`].
    Read,
    /// A local in the frame the primitive may write, first named by operand `k`; its
    /// frame uses show it [`BY_VALUE`], and its new value is keyed by
    /// [`renamed_write`]`(k)`.
    Written(u8),
    /// This local number, as written: outside the frame, or where an operand the
    /// renaming does not follow may name it too.
    Exact(i16),
}

/// The slot number a [`SymKey::FrameMaybe`] records for a local first named by
/// renamable operand `k` ([`LocalName::Written`]). In-frame slot numbers are never
/// negative, so it is never one of them.
pub(super) fn renamed_write(k: u8) -> i16 {
    i16::MIN + 1 + i16::from(k)
}

/// The local number a [`FrameVal::Read`] shows for a local a primitive acts on by value
/// only, under the behavioral relation (`Explorer::value_read_locals`).
pub(super) const BY_VALUE: i16 = i16::MIN;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum PrefixNode {
    Root,
    Event(u32, LiveEvent),
    Branch(u32, bool),
    /// Names the atom "the event at this prefix faulted".
    Fault(u32),
    /// The start of a segment of the cut-point bisimulation ([`bisimulate`]): whatever
    /// equal history both runs had when they reached that product state. Unique per
    /// product state.
    Cut(u32),
}
