//! Symbolic values, cells and keys, scratch effects, and which parameters and temps a tree reads or writes first.

use super::*;

// ============================================================================
// Symbolic values
// ============================================================================

/// A 16-bit value: a literal, or an interned symbol (see [`SymKey`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Val {
    Const(i16),
    Sym(u32),
}

/// A tracked shared cell of the running object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Cell {
    Temp(i16),
    Attr(i16),
    /// The running frame's stack object (scope 10, index 0; `memory.rs:478`,
    /// `memory.rs:781`, `memory.rs:943`). Tracked only under the behavioral relation;
    /// the strict relation keeps writing it as an opaque event. Its value at the start
    /// of an epoch is [`SymKey::StackObject`] ([`epoch_key`]).
    StackObj,
}

/// The symbol for `cell`'s value at the start of epoch `ep`.
pub(super) fn epoch_key(ep: u32, cell: Cell) -> SymKey {
    match cell {
        Cell::StackObj => SymKey::StackObject(ep),
        cell => SymKey::Cell(ep, cell),
    }
}

/// Whether resolving, reading or writing operand `(scope, idx)` in `sims-vm` may use the
/// running frame's stack object (`memory.rs:398-710`): the stack object's attributes
/// (1, 22), data (4), temp-indexed data, slots or sprites (13, 16, 21, 27), motives (15,
/// 17), person data (19, 31), the neighbor it names (24 via `memory.rs:282`, 32, 38),
/// its object-array entries (35) and type attributes (37), and Global 3, which in co-op
/// mode resolves and stores through it (`memory.rs:758-767`, `memory.rs:870-877`). Scope
/// 10 itself is the tracked cell (index 0) or a trap.
pub(super) fn scope_reads_stack_obj(scope: u8, idx: i16) -> bool {
    matches!(
        scope,
        1 | 4 | 13 | 15 | 16 | 17 | 19 | 21 | 22 | 24 | 27 | 31 | 32 | 35 | 37 | 38
    ) || (scope == 6 && idx == 3)
}

/// What a symbol stands for. Every key names a value that is fully determined by the
/// key, so the same key in tree A and tree B is the same value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SymKey {
    /// The tree's parameter `i` on entry.
    InitParam(u16),
    /// The frame-storage word a local starts from on entry (`args + i`).
    InitLocal(u16),
    /// A tracked cell's value at the start of epoch `prefix` (entry, or the last event
    /// that may have written shared memory).
    Cell(u32, Cell),
    /// The value an opaque read returned; `prefix` is the read event.
    EventValue(u32),
    /// The running frame's stack object at the start of epoch `prefix`. Under the strict
    /// relation only an event changes it (an `Expression` writing scope 10 is an opaque
    /// write, and every primitive and call ends its epoch); under the behavioral relation
    /// it is the start-of-epoch value of [`Cell::StackObj`].
    StackObject(u32),
    /// A frame slot after event `prefix` that may have written it; it was `old` before.
    FrameMaybe(u32, u8, i16, Val),
    /// The number Random Number event `prefix` drew and stored in its destination.
    Drawn(u32),
    /// The running object's data word `idx` after the event that ends at `prefix`
    /// ([`MY_DATA_WORDS`]).
    MyData(u32, i16),
    /// Global `idx` after the event that ends at `prefix`, under the behavioral relation
    /// ([`PURE_GLOBALS`]).
    Global(u32, i16),
    /// The running object's person data word `idx` after the event that ends at
    /// `prefix`, under the behavioral relation ([`MY_PERSON_WORDS`]).
    MyPerson(u32, i16),
    /// An arithmetic `Expression` operator applied to two values.
    Op(u8, Val, Val),
    /// Equivalence class `k` of the product state that cut `prefix` starts
    /// ([`PrefixNode::Cut`]): a frame slot or tracked cell both runs hold some value in,
    /// the same value wherever the class is the same.
    CutClass(u32, u16),
}

impl SymKey {
    pub(super) fn is_leaf(&self) -> bool {
        !matches!(self, Self::Op(..))
    }
}

/// The scratch-pointer state an `Expression` leaves (`expression.rs:51`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Scratch {
    /// Whatever it was at the start of the current epoch.
    Inherited,
    /// `SCRATCH_PTR_SET | SCRATCH_PTR_EXPRESSION`, set by an `Expression`.
    Expression,
    /// `SCRATCH_PTR_SET | SCRATCH_PTR_ARG_SLOT`, set by Random Number or Get Direction
    /// To (`random.rs`, `direction.rs`).
    ArgSlot,
    /// `SCRATCH_PTR_SET_TO_NEXT`, set by Set To Next (`set_to_next.rs:117`).
    SetToNext,
    /// `SCRATCH_PTR_SET`, set by Relationship (`relationship.rs:174`).
    Relationship,
}

/// The parameters tree `bhav` overwrites before anything can see the value its caller
/// passed ([`LiveContext::dead_args`]). Empty for an indexed (kind 4) tree, whose entry
/// node comes from the call.
///
/// The VM enters any other tree at node 0 (`entry_node`). From there the tree runs a
/// chain of `Expression` assignments (operator 5, which writes without using the old
/// value and returns true, `expression.rs:75`), each to a temp or a parameter in range
/// and from a literal, a temp or a parameter in range. None of those can fault
/// (`memory.rs:472`, `memory.rs:752`, `memory.rs:969`). A parameter the chain assigns
/// before it reads it is overwritten before any node can read it, fault with it in the
/// frame, or return with it in frame storage. The chain ends at the first other node.
///
/// Under the behavioral relation (`behavioral`), which observes no frame at a fault and
/// no frame storage, the chain may also read memory the frame does not address: the
/// running or stack object's attributes or data words (scopes 0, 1, 3, 4), the stack
/// object (scope 10, index 0), a tuning constant (26), or a global other than 34. Such
/// a read may fault or be an event, but neither depends on a parameter's value, and a
/// fault there leaves nothing the relation compares that does.
#[must_use]
pub fn params_written_first(bhav: &BhavChunk, behavioral: bool) -> BTreeSet<usize> {
    let mut written = BTreeSet::new();
    if bhav.kind == 4 {
        return written;
    }
    let args = usize::from(bhav.args);
    let param = |idx: i16| usize::try_from(idx).ok().filter(|&i| i < args);
    let mut read = BTreeSet::new();
    let mut pc = 0usize;
    for _ in 0..bhav.instructions.len() {
        let Some(ins) = bhav.instructions.get(pc) else {
            break;
        };
        let ops = &ins.operands;
        if ins.opcode != 2 || ops[5] != 5 {
            break;
        }
        let (lhs_idx, rhs_idx, lhs_scope, rhs_scope) =
            (word_i16(ops, 0), word_i16(ops, 2), ops[6], ops[7]);
        match rhs_scope {
            7 => {}
            8 if (0..8).contains(&rhs_idx) => {}
            0 | 1 | 3 | 4 | 26 if behavioral => {}
            10 if behavioral && rhs_idx == 0 => {}
            6 if behavioral && rhs_idx != 34 => {}
            9 => match param(rhs_idx) {
                Some(i) => {
                    if !written.contains(&i) {
                        read.insert(i);
                    }
                }
                None => break,
            },
            _ => break,
        }
        match lhs_scope {
            8 if (0..8).contains(&lhs_idx) => {}
            9 => match param(lhs_idx) {
                Some(i) => {
                    if !read.contains(&i) {
                        written.insert(i);
                    }
                }
                None => break,
            },
            _ => break,
        }
        pc = usize::from(ins.on_true);
    }
    if behavioral {
        written.extend(params_never_read(bhav));
    }
    written
}

/// The parameters no node of `bhav` reads (the behavioral part of
/// [`params_written_first`]). An `Expression` reads a parameter it names on its right, on
/// its left unless it assigns (operators 5 and 20, `expression.rs:75`), and through
/// scope 22 on either side (`memory.rs:511`). A primitive reads the frame slots
/// [`primitive_frame_uses`] lists, scope 22 included, and every one when it lists the
/// whole frame. A call reads none: its arguments are operand bytes or temps
/// (`interpreter.rs:1539`). The behavioral relation observes no frame storage and no
/// frame at a fault, so the value of a parameter nothing reads is never seen.
fn params_never_read(bhav: &BhavChunk) -> BTreeSet<usize> {
    let args = usize::from(bhav.args);
    let mut read = vec![false; args];
    let mut mark = |scope: u8, idx: i16| {
        if matches!(scope, 9 | 22)
            && let Some(slot) = usize::try_from(idx).ok().and_then(|i| read.get_mut(i))
        {
            *slot = true;
        }
    };
    for ins in &bhav.instructions {
        let ops = &ins.operands;
        match ins.opcode {
            2 => {
                let (op, lhs_scope, rhs_scope) = (ops[5], ops[6], ops[7]);
                mark(rhs_scope, word_i16(ops, 2));
                if !matches!(op, 5 | 20) || lhs_scope == 22 {
                    mark(lhs_scope, word_i16(ops, 0));
                }
            }
            0..=255 => {
                for use_ in primitive_frame_uses(ins.opcode, ops) {
                    match use_ {
                        FrameUse::Read(scope, idx, _) | FrameUse::Dst(scope, idx, _) => {
                            mark(scope, idx);
                        }
                        FrameUse::WholeFrame => return BTreeSet::new(),
                        FrameUse::AllLocals(_) => {}
                    }
                }
            }
            _ => {}
        }
    }
    (0..args).filter(|&i| !read[i]).collect()
}

/// What a built-in primitive that cannot observe the scratch-pointer state does to it,
/// or `None` for one that may observe it.
///
/// In `sims-vm` only two readers look at the state (`ScratchPtrs::get`/`has`):
/// `Expression` with a Global 34 right operand (`expression.rs:34`) and `UI Effect`
/// reading Global 34 (`ui_effect.rs:371`). A primitive therefore observes the state its
/// node starts with only if it is one of those, or if code reads it while the primitive
/// runs: a tree it runs (Push Interaction runs an at-once interaction's trees,
/// `in_way.rs:674`; Find Best Object, Create, Reach, Run Tree, Idle, ...), or anything
/// that runs while it yields. The primitives listed here return `bool` from their
/// handler (`primitives.rs:126`), so they never yield, and none of them runs a tree,
/// removes an object or calls a routine that does:
///
/// - these leave the state as it was (`Some(None)`): Change Suit/Accessory 6
///   (`change_suit.rs:41`), Refresh 7, Own Events 10, Get Distance To 11, Breakpoint 15,
///   Show String 21, Play Sound 23, Old Relationship 24 (`relationship.rs:171`), Alter
///   Budget 25, Set Motive Change 29, Test Object Type 32, Find Worst Motives 33, Sim
///   Interacting With 37, Set Balloon/Headline 41 (`headline.rs:126`; it may wake an
///   object, which only sets its countdown and a Sleep's parameter, `memory.rs:189`),
///   Stop All Sounds 48, Notify Stack Object out of Idle 49 (`notify.rs:37`, which
///   writes a waiting frame's parameter) and Add/Change Action String 50
///   (`action_string.rs:80`; its formatting, `format_text`, takes the machine by shared
///   reference);
/// - these set it before anything else, so before any fault too (`Some(Some(_))`):
///   Random Number 8 (`random.rs:22`; its scope check comes after), Set To Next 31
///   (`set_to_next.rs:116`), and Get Direction To 12 (`direction.rs:49`) when its
///   destination scope word fits a byte: it checks that word first (`direction.rs:45`),
///   and a fault there leaves the state as it was, so then it counts as observing.
///
/// For these, the state before the node is observed only through what follows: the
/// state they leave (compared at the next event or exit) and, when they fault, the state
/// at the fault (compared at that exit).
pub(super) fn scratch_effect(opcode: u16, ops: &[u8; 8]) -> Option<Option<Scratch>> {
    match opcode {
        6 | 7 | 10 | 11 | 15 | 21 | 23 | 24 | 25 | 29 | 32 | 33 | 37 | 41 | 48 | 49 | 50 => {
            Some(None)
        }
        8 => Some(Some(Scratch::ArgSlot)),
        12 if u16::from_le_bytes([ops[2], ops[3]]) <= 255 => Some(Some(Scratch::ArgSlot)),
        31 => Some(Some(Scratch::SetToNext)),
        _ => None,
    }
}

/// Bitmask of `me.temps[0..8]` (bit `k` = `temp[k]`) that resolving or reading operand
/// `(scope, idx)` in `sims-vm` (`memory.rs:398-710`) may observe.
pub(crate) fn scope_reads_temps(scope: u8, idx: i16) -> u8 {
    let bit_or_all = |i: i16| {
        if (0..TEMP_COUNT).contains(&i) {
            1u8 << (i as u8)
        } else {
            0xFF
        }
    };
    match scope {
        8 => bit_or_all(idx),
        11 => 0xFF,
        13 | 17 | 27 | 30 | 31 => bit_or_all(idx),
        23 => 1u8 << 0,
        33 => (1u8 << 0) | (1u8 << 1),
        6 if idx == 34 => 0xFF,
        _ => 0,
    }
}

/// For built-in primitives that return `bool` directly (never yield, never run a tree or
/// callback, and never write `me.temps`): returns `Some(read_mask)` giving the bitmask of
/// `me.temps[0..8]` the primitive may read. Returns `None` for any primitive that may
/// yield, run a tree, write `me.temps`, or read Global 34.
pub(crate) fn builtin_temp_reads_no_write(opcode: u16, ops: &[u8; 8]) -> Option<u8> {
    let no_g34 = |scope: u8, idx: i16| !(scope == 6 && idx == 34);
    match opcode {
        6 | 7 | 10 | 21 | 23 | 24 | 48 | 49 | 50 => Some(0),
        15 => {
            let scope = u8::try_from(word_i16(ops, 2)).ok()?;
            let idx = word_i16(ops, 0);
            no_g34(scope, idx).then(|| scope_reads_temps(scope, idx))
        }
        25 => {
            let scope = match ops[0] {
                0 => 7,
                1 => 9,
                2 => 25,
                _ => ops[1],
            };
            let idx = word_i16(ops, 2);
            no_g34(scope, idx).then(|| scope_reads_temps(scope, idx))
        }
        29 => {
            if ops[3] & 1 != 0 {
                Some(0)
            } else {
                let (s0, i0) = (ops[0], word_i16(ops, 4));
                let (s1, i1) = (ops[1], word_i16(ops, 6));
                (no_g34(s0, i0) && no_g34(s1, i1))
                    .then(|| scope_reads_temps(s0, i0) | scope_reads_temps(s1, i1))
            }
        }
        31 if ops[4] & 0x80 == 0 || (ops[5] == 10 && ops[7] == 0) => Some(0),
        32 => {
            let (scope, idx) = (ops[6], word_i16(ops, 4));
            no_g34(scope, idx).then(|| scope_reads_temps(scope, idx))
        }
        37 => {
            if ops[0] == 1 {
                let (scope, idx) = (ops[1], word_i16(ops, 2));
                no_g34(scope, idx).then(|| scope_reads_temps(scope, idx))
            } else {
                Some(0)
            }
        }
        41 => Some(if (word_i16(ops, 6) as u16) & 0x1000 != 0 {
            1
        } else {
            0
        }),
        _ => None,
    }
}

/// Bitmask of `me.temps[0..8]` read as call arguments when a call passes `[0xFF; 8]`.
pub(crate) fn arity_temp_mask(arity: Option<usize>) -> u8 {
    match arity {
        None => 0xFF,
        Some(0) => 0,
        Some(n) if n >= 8 => 0xFF,
        Some(n) => ((1u16 << n) - 1) as u8,
    }
}

/// The range operand of a symbolically modeled `RandomNumber` (opcode 8) in behavioral mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum RandomRange {
    Tracked(Val),
    Opaque {
        scope: u8,
        idx: i16,
        indirect: Option<Val>,
    },
}

/// The source-object operand of a symbolically modeled `GetDistanceTo` (opcode 11) in
/// behavioral mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum DistanceFrom {
    Tracked(Val),
    Opaque {
        scope: u8,
        idx: i16,
        indirect: Option<Val>,
    },
}
