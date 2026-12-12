//! Symbolic live-output equivalence checker for SimAntics `BHAV` trees.
//!
//! The lockstep checker ([`super::check_bhav_equivalent`]) walks both trees node for node,
//! so two trees that do the same thing in a different number of steps fail it: Edith's
//! all-zero "dummy" nodes such as `my.attr[0] > my.attr[0] -> true / true`, a self
//! assignment `temp[0] = temp[0]`, a temp written twice, or a local that nothing reads.
//!
//! This checker instead runs each tree on its own over symbolic inputs and records, for
//! every path, a *summary* of what the rest of the game can observe:
//!
//! - how the tree exits (`true`, `false`, error, a modeled VM trap);
//! - the ordered trace of observable events: primitives and subroutine calls with their
//!   canonical operands, reads of memory whose read can trap or has side effects, and
//!   writes to memory the checker does not track. Each event carries a snapshot of the
//!   state it may read: the tracked cells below, the scratch pointer, and the frame
//!   slots the primitive reads (`super::primitive_frame_uses`);
//! - the final values of the *tracked* cells: the running object's eight temps and its
//!   attributes `0..my_attribute_count` (every object has at least 8,
//!   `sims-vm/src/factory.rs:314`), whose reads and writes never trap and have no side
//!   effects (`sims-vm/src/memory.rs:364`);
//! - the scratch-pointer state every `Expression` sets (`expression.rs:51`), which a later
//!   read of Global 34 observes;
//! - unless turned off, the frame's final parameters and locals, which stay in the
//!   frame storage after the tree returns and seed a later frame (`interpreter.rs:1216`).
//!
//! Two trees are equivalent when every pair of paths whose path conditions can hold
//! together has the same summary. Pure reads of tracked cells, self assignments, and
//! overwritten writes leave no trace, so they drop out of the comparison; writes to
//! dead frame slots do too when frame residue is not observed.
//!
//! Verdicts are conservative: `Equivalent` must be sound, a counterexample must be a
//! concrete run, and everything else is `Inconclusive`.
//!
//! - **Counterexamples come from `sims-vm`.** A symbolic difference is only a candidate.
//!   The checker picks concrete inputs that satisfy the combined path condition, runs
//!   both trees in `sims-vm` from the same world and frame (`super::replay`), and
//!   reports a counterexample only when the two runs observably differ. A candidate it
//!   cannot replay (a reachable primitive or call, an inexact path condition, more than
//!   `MAX_REPLAYS` (32) candidates) or whose runs agree is `Inconclusive`.
//! - **Faults are never a difference.** A fault aborts the tick and leaves the faulting
//!   frame at its node, with whatever the node had done to the frame and the last
//!   branch result by then (`interpreter.rs:809`). Any node may fault: a modeled trap,
//!   a branch to the error exit or a missing node, and any primitive or call (each gets
//!   a faulting path of its own). Two faulting paths are equal only when they fault at
//!   the same node, with the same opcode and operands, from the same state before it
//!   (see `FaultPoint`); any other pairing is `Inconclusive`, never a counterexample (the
//!   replay fails on a fault).
//! - **The instruction budget is a model assumption.** `Equivalent` means equivalent
//!   when neither run exhausts the VM's per-tick instruction budget. Dummy nodes change
//!   the instruction count by design, so requiring equal counts would reject the very
//!   trees this checker exists for. Likewise, faults the world can raise on its own
//!   (an object deleted under the tree, a stack overflow from deep calls) are outside
//!   the model.
//!
//! Soundness: values are named by what determines them (initial inputs, or an event
//! together with the whole event history before it), so equal names always mean equal
//! values. Branches are pruned only when the path condition provably rules them out.
//! The checker never reports `Equivalent` for trees it cannot fully explore within its
//! bounds.

use super::rename::{Pos, local_operands};
use super::replay::{self, Witness};
use super::{
    EquivResult, FrameUse, TraceStep, canonicalize_primitive_operands,
    collect_inline_call_arg_bytes, never_branches_false, primitive_frame_uses, word_i16,
};
use sims_antics::ir::BhavChunk;
use sims_antics::lower::{TARGET_ERROR, TARGET_FALSE, TARGET_TRUE};
use sims_formats::behavior::Instruction;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

// `check` names these as `super::…`, as it did before the split.
use super::{context_mismatch, domains, rename};

mod behavioral;
mod bisim;
mod check;
mod conditions;
use sims_antics::analysis::context;
mod describe;
mod difference;
mod explore;
mod expressions;
mod interner;
mod options;
mod paths;
mod primitives;
mod routes;
mod state;
mod values;

use bisim::{Cuts, bisimulate};
pub use check::check_bhav_live_equivalent;
use check::{concrete, satisfies, witnesses};
use conditions::{
    Atom, Facts, Feasibility, PathCond, decide, eq_atom, feasibility, flag_bit, fold, range_of,
};
pub(crate) use context::overwrites_last_result_first;
pub use context::{GUARANTEED_ATTRIBUTES, LiveContext};
use describe::{
    describe_args, describe_kind, describe_node, format_cond, format_nodes, is_primitive, is_read,
    is_read_kind, same_shape, trace_steps,
};
use difference::first_difference;
use interner::{BY_VALUE, EventKind, FrameVal, LocalName, PrefixNode, renamed_write};
pub use options::LiveOptions;
use paths::{Exit, Loc, Step};
use primitives::mk_op;
use routes::{Difference, can_differ, decisive_difference};
pub(super) use sims_antics::analysis::frames::{frame_dims, primitive_frame_writes};
use state::{caption_reads_locals, may_be_main, reads_unlisted_locals};
pub(super) use state::{may_yield, waits_for_notify};
pub use values::params_written_first;
use values::{
    Cell, DistanceFrom, RandomRange, Scratch, SymKey, Val, epoch_key, scope_reads_stack_obj,
    scratch_effect,
};
pub(crate) use values::{arity_temp_mask, builtin_temp_reads_no_write, scope_reads_temps};

/// Native error for a branch target or instruction index past node 250
/// (`interpreter.rs:766`, `interpreter.rs:1695`).
const INVALID_NODE: u16 = 0x44c;

/// The last node index a tree can run (`interpreter.rs:29`).
const LAST_NODE: usize = 250;

/// Temps every object has (`sims-vm/src/memory.rs:438`).
const TEMP_COUNT: i16 = 8;

/// Most concrete replays one comparison runs before leaving the rest undecided.
const MAX_REPLAYS: usize = 32;

/// Reading the running object's data words `0..MY_DATA_WORDS` (scope 3) cannot fail
/// and changes nothing, except the lockout word ([`MY_DATA_LOCKOUT`]), so it is not an
/// event. `sims-vm` resolves scope 3 to `Cell::Data(me, index)` after checking
/// `index < 72` and `index < data.len()` (`memory.rs:448`), and the running object
/// always exists. Every object has at least 72 data words: the factory makes 72
/// (`factory.rs:325`), a saved object is loaded with 72 (`saved_objects.rs:385`,
/// `objects.rs:579`), co-op and placement make 128 (`coop.rs:3467`,
/// `placement.rs:2864`); only test fixtures make fewer. Reading a `Cell::Data` is a
/// plain array read (`memory.rs:742`).
pub(super) const MY_DATA_WORDS: i16 = 72;

/// Under the behavioral relation, reading a global `0..PURE_GLOBALS` other than
/// [`COOP_GLOBAL`] cannot fail and changes nothing, so it is not an event: its value is
/// [`SymKey::Global`], keyed by the last event, as [`MY_DATA_WORDS`] are.
///
/// - `sims-vm` resolves scope 6 index `i` to `Cell::Global(i)` after checking `i < 64`
///   and `i < world.globals.len()` (`memory.rs:463`). Resolving a global has no side
///   effect: only the lockout data word wakes an object (`memory.rs:137`), and only
///   person words with write intent queue anything (`memory.rs:146`).
/// - Reading `Cell::Global(i)` is a plain array read (`memory.rs:769`), except Global 3
///   in co-op mode, which resolves through the stack object and the session
///   (`memory.rs:758`, [`COOP_GLOBAL`]).
/// - Every world has at least 32 globals, as every object has [`MY_DATA_WORDS`] data
///   words: `World::empty` makes 64 (`sims-sim/src/world/construction.rs:60`), a save
///   holds 32 (before SIMI version 0x41) or 64 (`sims-formats/src/lot.rs:728`), and
///   applying the load context refuses any other count and pads to 64
///   (`sims-sim/src/load.rs:575`). Globals 32 to 63 are missing from a world that
///   holds a pre-0x41 save's 32 before its context is applied, so reading them stays
///   an event. Only test code builds a world with fewer than 32
///   (`sims-vm/src/selection.rs:793`, under `#[cfg(test)]`); `run_tree` does not check.
/// - Only events change a global: an `Expression` that writes scope 6 is an opaque write
///   event (`sims-vm` refuses one except for globals 3, 34 and 36, `memory.rs:722`), and
///   primitives and calls are events. The engine changes globals only between ticks,
///   after a yield, which is an event. A value is keyed by the last event of
///   any kind (`state.prefix`, not the epoch), so even an event that does not end the
///   epoch (a read, or a behavioral Random, Get Distance To or Relationship) starts a
///   new value.
///
/// Global 34 is refused anywhere (scratch-pointer redirection, `expression.rs:31`).
pub(super) const PURE_GLOBALS: i16 = 32;

/// Global 3, which in co-op mode resolves through the stack object (`memory.rs:758`):
/// reading it stays an event.
pub(super) const COOP_GLOBAL: i16 = 3;

/// The data word whose resolution wakes the object (`memory.rs:22`, `LOCKOUT`, and
/// `memory.rs:137`): reading it stays an event.
pub(super) const MY_DATA_LOCKOUT: i16 = 25;

/// Under the behavioral relation, reading the running object's person data words
/// `0..MY_PERSON_WORDS` (scope 18) fails only when the object is not a person, except
/// [`UNKNOWN_PERSON_WORD`], and changes nothing. So the first read on a path is one
/// [`EventKind::RequirePerson`] event, whatever the word, which may fault; once a path
/// has passed it ([`PathState::me_is_person`]), every read of these words is
/// [`SymKey::MyPerson`], keyed by the last event as [`MY_DATA_WORDS`] are
/// (`docs/decisions/20261207-antics-v3-1-wave5d3-me-is-person.md`).
///
/// - `sims-vm` resolves scope 18 index `i` with `person(me, i)` (`memory.rs:416`,
///   `memory.rs:500`): the running object (which exists), then `object.person`, or
///   native error 0x1c when it has none, then `i < 256` and `i < person.data.len()`.
///   Resolving with read intent has no side effect: only data word 25 wakes an object,
///   and only person words with write intent queue anything (`memory.rs:136`,
///   `memory.rs:146`, `memory.rs:156`).
/// - Every person holds at least 80 words: a save holds 80 (before version 0x47) or
///   256 (`sims-formats/src/saved_objects.rs:225`), and building the object from it
///   grows them to 256 (`objects.rs:684`); the factory makes 256 (`factory.rs:697`).
///   Only test fixtures make fewer. Words 80 to 255 stay events.
/// - Reading `Cell::Person` is a plain array read (`memory.rs:754`), except a word in
///   `world.routing.unknown_words`, which fails (`memory.rs:748`).
/// - No code clears `object.person` or shrinks its words (Routine 15 replaces them with
///   a copy of the same length, `primitives/generic.rs:1104`), so a path that has seen
///   the running object be a person keeps it one. A value may change at any event: an
///   `Expression` that writes scope 18 is an opaque write event, and primitives and calls
///   are events.
/// - Only an `Expression` read (`Machine::read`, read intent, `memory.rs:962`) takes this
///   path. A primitive operand naming a person word stays opaque: Relationship resolves
///   its value operand with write intent (`primitives/relationship.rs:179`), which queues
///   indicators or releases portraits for words 68, 74, 77, 81 and 84.
///
/// These hold for worlds `sims-vm` builds; a hand-built or decoded world with fewer than
/// 80 person words, or another word in `unknown_words`, is outside the model, as a world
/// with fewer than [`MY_DATA_WORDS`] data words is.
pub(super) const MY_PERSON_WORDS: i16 = 80;

/// The one person data word `sims-vm` may mark unknown: Go To Routing Slot inserts
/// `(person, 37)` into `world.routing.unknown_words` (`routing/slot.rs:1257`, from
/// 0x45c418), and reading a word in that set fails (`memory.rs:748`). So reading word
/// 37 stays an [`EventKind::Read`] event that names the word and may fault. Its value is
/// still [`SymKey::MyPerson`]: reading it again with no event in between
/// ([`PathState::unknown_word_read`]) is pure, since only an event can change it or
/// the set.
pub(super) const UNKNOWN_PERSON_WORD: i16 = 37;

/// How far past the end of its scope a frame operand falls (`idx - count`; negative for
/// an index below zero).
///
/// Primitives check frame bounds themselves and fail differently one slot past the end
/// than further out (Push Interaction, `push.rs`). Strict mode already observes the frame
/// size through `caller_frame`; the behavioral relation does not, so a primitive's frame
/// operand keeps this instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Outside(i32);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LiveEvent {
    kind: EventKind,
    frame: Vec<FrameVal>,
    /// The epoch the store snapshot is relative to (fixed by the history before it).
    epoch: u32,
    /// Per-temp epochs (`temp[0..8]`) the store snapshot is relative to.
    temp_epoch: [u32; 8],
    /// Bitmask of `me.temps[0..8]` observed in `store` (`0xFF` in strict mode).
    temp_mask: u8,
    store: Vec<(Cell, Val)>,
    scratch: Option<Scratch>,
    /// The thread's last branch result before a primitive (`None` inside: entry value).
    last_result: Option<Option<bool>>,
}

/// Shared by both trees so identical keys get identical ids.
struct Interner {
    syms: BTreeMap<SymKey, u32>,
    sym_keys: Vec<SymKey>,
    prefixes: BTreeMap<PrefixNode, u32>,
    prefix_nodes: Vec<PrefixNode>,
    /// Cut roots handed out so far ([`Interner::fresh_cut`]).
    cuts: u32,
}

impl Interner {
    fn new() -> Self {
        let mut prefixes = BTreeMap::new();
        prefixes.insert(PrefixNode::Root, 0);
        Self {
            syms: BTreeMap::new(),
            sym_keys: Vec::new(),
            prefixes,
            prefix_nodes: vec![PrefixNode::Root],
            cuts: 0,
        }
    }

    /// A new segment root, distinct from every prefix handed out before.
    fn fresh_cut(&mut self) -> u32 {
        self.cuts += 1;
        self.prefix(PrefixNode::Cut(self.cuts))
    }

    fn sym(&mut self, key: SymKey) -> Val {
        // One search, hit or miss: keys can be long to compare.
        match self.syms.entry(key) {
            Entry::Occupied(e) => Val::Sym(*e.get()),
            Entry::Vacant(e) => {
                let id = self.sym_keys.len() as u32;
                self.sym_keys.push(e.key().clone());
                Val::Sym(*e.insert(id))
            }
        }
    }

    fn lookup(&self, key: &SymKey) -> Option<Val> {
        self.syms.get(key).map(|&id| Val::Sym(id))
    }

    fn key(&self, id: u32) -> &SymKey {
        &self.sym_keys[id as usize]
    }

    /// Whether symbol `id` is an input the checker may pick freely: a value the tree
    /// starts from. Values a primitive produced or may have changed can be constrained
    /// by what the primitive does (a `Random` result is below its bound), and a read of
    /// unmodeled memory may only ever return some values (`memory.rs:542`), so a
    /// difference in them is only a possible one.
    fn is_input(&self, id: u32) -> bool {
        matches!(
            self.key(id),
            SymKey::InitParam(_) | SymKey::InitLocal(_) | SymKey::Cell(0, _)
        )
    }

    fn is_input_val(&self, v: Val) -> bool {
        matches!(v, Val::Sym(id) if self.is_input(id))
    }

    fn prefix(&mut self, node: PrefixNode) -> u32 {
        match self.prefixes.entry(node) {
            Entry::Occupied(e) => *e.get(),
            Entry::Vacant(e) => {
                let id = self.prefix_nodes.len() as u32;
                self.prefix_nodes.push(e.key().clone());
                *e.insert(id)
            }
        }
    }

    /// The events (with branch outcomes) leading to `prefix`, oldest first, back to the
    /// entry or to the cut the segment started at.
    fn history(&self, mut prefix: u32) -> Vec<&PrefixNode> {
        let mut out = Vec::new();
        while prefix != 0 {
            let node = &self.prefix_nodes[prefix as usize];
            prefix = match node {
                PrefixNode::Root | PrefixNode::Cut(_) => break,
                PrefixNode::Event(parent, _)
                | PrefixNode::Branch(parent, _)
                | PrefixNode::Fault(parent) => *parent,
            };
            out.push(node);
        }
        out.reverse();
        out
    }

    fn describe(&self, v: Val) -> String {
        self.describe_depth(v, 0)
    }

    /// Renders `v`, cutting operator terms off below a few levels: terms share
    /// subterms, so a loop that doubles a value would otherwise print exponentially.
    fn describe_depth(&self, v: Val, depth: usize) -> String {
        match v {
            Val::Const(c) => c.to_string(),
            Val::Sym(id) => match self.key(id) {
                SymKey::InitParam(i) => format!("param[{i}]@entry"),
                SymKey::InitLocal(w) => format!("frame_word[{w}]@entry"),
                SymKey::Cell(p, Cell::Temp(i)) => format!("temp[{i}]@epoch{p}"),
                SymKey::Cell(p, Cell::Attr(i)) => format!("my.attr[{i}]@epoch{p}"),
                SymKey::Cell(p, Cell::StackObj) | SymKey::StackObject(p) => {
                    format!("stack_obj@epoch{p}")
                }
                SymKey::EventValue(p) => format!("read#{p}"),
                SymKey::FrameMaybe(p, s, i, _) => format!("frame({s},{i})@event{p}"),
                SymKey::Drawn(p) => format!("random@event{p}"),
                SymKey::MyData(p, i) => format!("my.data[{i}]@event{p}"),
                SymKey::Global(p, i) => format!("global[{i}]@event{p}"),
                SymKey::MyPerson(p, i) => format!("me.person[{i}]@event{p}"),
                SymKey::CutClass(p, k) => format!("class{k}@cut{p}"),
                SymKey::Op(..) if depth >= 3 => format!("t{id}"),
                SymKey::Op(op, a, b) => format!(
                    "({} op{op} {})",
                    self.describe_depth(*a, depth + 1),
                    self.describe_depth(*b, depth + 1)
                ),
            },
        }
    }
}

/// Interval `[lo, hi]` minus `excluded` that a symbol may take under a path condition.
#[derive(Debug, Clone)]
struct Range {
    lo: i32,
    hi: i32,
    excluded: BTreeSet<i32>,
}

impl Range {
    fn full() -> Self {
        Self {
            lo: i32::from(i16::MIN),
            hi: i32::from(i16::MAX),
            excluded: BTreeSet::new(),
        }
    }

    fn apply(&mut self, atom: Atom, value: bool, sym: u32) {
        let is = |v: Val| v == Val::Sym(sym);
        match atom {
            Atom::Lt(t, Val::Const(c)) if is(t) => {
                if value {
                    self.hi = self.hi.min(i32::from(c) - 1);
                } else {
                    self.lo = self.lo.max(i32::from(c));
                }
            }
            Atom::Lt(Val::Const(c), t) if is(t) => {
                if value {
                    self.lo = self.lo.max(i32::from(c) + 1);
                } else {
                    self.hi = self.hi.min(i32::from(c));
                }
            }
            Atom::Eq(Val::Const(c), t) | Atom::Eq(t, Val::Const(c)) if is(t) => {
                if value {
                    self.lo = self.lo.max(i32::from(c));
                    self.hi = self.hi.min(i32::from(c));
                } else {
                    self.excluded.insert(i32::from(c));
                }
            }
            _ => {}
        }
    }

    fn count(&self) -> i64 {
        if self.lo > self.hi {
            return 0;
        }
        let span = i64::from(self.hi) - i64::from(self.lo) + 1;
        let holes = self.excluded.range(self.lo..=self.hi).count() as i64;
        span - holes
    }

    /// The allowed value closest to `target`, if any.
    fn pick_near(&self, target: i16) -> Option<i16> {
        if self.count() <= 0 {
            return None;
        }
        let t = i32::from(target).clamp(self.lo, self.hi);
        let ok = |v: i32| (self.lo..=self.hi).contains(&v) && !self.excluded.contains(&v);
        (0..=self.excluded.len() as i32 + 1)
            .flat_map(|d| [t + d, t - d])
            .find(|&v| ok(v))
            .map(|v| v as i16)
    }

    fn single(&self) -> Option<i16> {
        if self.count() != 1 {
            return None;
        }
        (self.lo..=self.hi)
            .find(|v| !self.excluded.contains(v))
            .map(|v| v as i16)
    }
}

/// Everything about a path the rest of the game can observe.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Outputs {
    exit: Exit,
    /// For a path that faults (a trap, the error target, a bad branch, a primitive or
    /// call that fails): where, and from what state (see [`FaultPoint`]).
    fault: Option<FaultPoint>,
    /// The event history (interned), which fixes the ordered trace.
    prefix: u32,
    /// The epoch `store` is relative to (fixed by `prefix`).
    epoch: u32,
    /// Per-temp epochs (`temp[0..8]`) `store` is relative to (fixed by `prefix`).
    temp_epoch: [u32; 8],
    store: Vec<(Cell, Val)>,
    scratch: Option<Scratch>,
    /// The last branch result at exit (`Some(None)`: the caller's, nothing ran).
    last_result: Option<Option<bool>>,
    /// Final parameters, locals, and which locals may be unwritten.
    residue: Option<(Vec<Val>, Vec<Val>, Vec<bool>)>,
}

/// Where a path faults: the node it faults at, that node's instruction, and the whole
/// state before the node ran. A fault leaves the faulting frame on the stack at that
/// node, with whatever the node had done to the frame words, their unknown markers and
/// the last branch result by then (`interpreter.rs:809`, `expression.rs:69`). The
/// checker does not model that partial state; it only relies on it being a function of
/// the state before the node and the node's bytes, so two faults are equal only when
/// all of those are.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct FaultPoint {
    /// The tree's ID: a fault names the tree it happened in (`fault.rs`, `Location`).
    /// Trees with different IDs are already Inconclusive on entry; this keeps the
    /// fault point a whole description of the VM's error location on its own.
    tree: u16,
    /// `u8::MAX` for an entry past the last node, which faults before any node runs.
    node: u8,
    /// Opcode and operands. The branch targets are left out: a node that faults
    /// inside never reaches them, and one that faults by branching (to the error exit
    /// or a missing node) shows the target in its exit.
    instruction: Option<(u16, [u8; 8])>,
    prefix: u32,
    /// For a primitive or call, the prefix after its event (which also fixes the inline
    /// arguments it reads from the following nodes).
    event: Option<u32>,
    epoch: u32,
    store: Vec<(Cell, Val)>,
    scratch: Scratch,
    last_result: Option<bool>,
    params: Vec<Val>,
    locals: Vec<Val>,
    unwritten: Vec<bool>,
}

impl FaultPoint {
    /// A fault as the behavioral relation sees it: only the tree it happened in. The
    /// rest of what a fault leaves that the world can see is in the path's [`Outputs`]
    /// at the moment it faulted: the kind of fault (`exit`), the event history up to the
    /// failing event (which names a failing primitive, call or operand, and what a
    /// primitive did before failing), the tracked cells, the scratch pointer, and the
    /// last result. That relies on the checker applying a node's effects on those in the
    /// VM's order: an `Expression` sets the scratch pointer after reading its right
    /// operand and before resolving its left one (`expression.rs:43`, `expression.rs:51`),
    /// writes its destination last, and a node sets the last result only once it
    /// succeeds (`interpreter.rs:1479`). The node number and the frame are not observed.
    fn behavioral(tree: u16) -> Self {
        Self {
            tree,
            node: 0,
            instruction: None,
            prefix: 0,
            event: None,
            epoch: 0,
            store: Vec::new(),
            scratch: Scratch::Inherited,
            last_result: None,
            params: Vec::new(),
            locals: Vec::new(),
            unwritten: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct PathSummary {
    out: Outputs,
    cond: Vec<(Atom, bool)>,
    nodes: Vec<u8>,
    entry: usize,
}

#[derive(Debug, Clone)]
struct PathState {
    pc: u8,
    /// The trace so far.
    prefix: u32,
    /// The last point that may have written shared memory; untouched tracked attributes
    /// hold their value from then.
    epoch: u32,
    /// Per-temp epochs (`temp[0..8]`); untouched `temp[k]` holds its value from
    /// `temp_epoch[k]`.
    temp_epoch: [u32; 8],
    params: Vec<Val>,
    locals: Vec<Val>,
    store: BTreeMap<Cell, Val>,
    scratch: Scratch,
    /// The thread's last branch result (`None`: still the caller's).
    last_result: Option<bool>,
    /// Locals the tree may not have written yet. Reading one can fail in the VM when
    /// it starts as half of a pointer an earlier frame left (`interpreter.rs:1277`).
    unwritten: Vec<bool>,
    cond: PathCond,
    steps: usize,
    nodes: Vec<u8>,
    /// The node running now and the state before it ran (`None` before the first).
    at: Option<FaultPoint>,
    /// Under the behavioral relation, whether this path has passed an event that fails
    /// unless the running object is a person ([`MY_PERSON_WORDS`]).
    me_is_person: bool,
    /// The event that last read [`UNKNOWN_PERSON_WORD`]: while it is still the last
    /// event (`prefix`), reading the word again is pure.
    unknown_word_read: Option<u32>,
}

impl PathState {
    /// A copy for one side of a split. Unlike `clone`, it leaves room for the next few
    /// conditions and nodes, so the push that follows does not copy them again.
    fn fork(&self) -> Self {
        let cond = self.cond.fork();
        let mut nodes = Vec::with_capacity(self.nodes.len() + 16);
        nodes.extend_from_slice(&self.nodes);
        Self {
            pc: self.pc,
            prefix: self.prefix,
            epoch: self.epoch,
            temp_epoch: self.temp_epoch,
            params: self.params.clone(),
            locals: self.locals.clone(),
            store: self.store.clone(),
            scratch: self.scratch,
            last_result: self.last_result,
            unwritten: self.unwritten.clone(),
            cond,
            steps: self.steps,
            nodes,
            at: self.at.clone(),
            me_is_person: self.me_is_person,
            unknown_word_read: self.unknown_word_read,
        }
    }
}

struct Explorer<'a> {
    bhav: &'a BhavChunk,
    ctx: &'a LiveContext,
    opts: &'a LiveOptions,
    args: usize,
    locals: usize,
    entry: usize,
    /// For a kind-4 tree, the raw entry the call passed, which is also `param[0]`
    /// (`interpreter.rs:964`): exactly this value, or (`false`) at least it, for the
    /// last node, which every larger entry is clamped to.
    entry_param: Option<(i16, bool)>,
    /// Bounds the entry assumes on parameters, `(index, lo, hi)` (a domain region).
    region: &'a [(usize, i16, i16)],
    /// End every path right after its first primitive or call event
    /// ([`decisive_difference`]).
    stop_at_primitive: bool,
}

/// For a list of path conditions, which of them take a branch the other way: a
/// condition that holds `(atom, v)` conflicts with every one holding `(atom, !v)`.
struct ConflictIndex {
    /// `(atom, value)` -> bitset of the conditions holding `(atom, !value)`.
    by_literal: BTreeMap<(Atom, bool), Vec<u64>>,
    words: usize,
}

impl ConflictIndex {
    fn new<'c>(conds: impl ExactSizeIterator<Item = &'c [(Atom, bool)]>) -> Self {
        let words = conds.len().div_ceil(64);
        let mut by_literal: BTreeMap<(Atom, bool), Vec<u64>> = BTreeMap::new();
        for (j, cond) in conds.enumerate() {
            for &(atom, value) in cond {
                by_literal
                    .entry((atom, !value))
                    .or_insert_with(|| vec![0; words])[j / 64] |= 1 << (j % 64);
            }
        }
        Self { by_literal, words }
    }

    /// The conditions that conflict with `cond`, as a bitset.
    fn conflicts(&self, cond: &[(Atom, bool)]) -> Vec<u64> {
        let mut out = vec![0u64; self.words];
        for literal in cond {
            if let Some(bits) = self.by_literal.get(literal) {
                for (o, b) in out.iter_mut().zip(bits) {
                    *o |= b;
                }
            }
        }
        out
    }

    fn has(bits: &[u64], j: usize) -> bool {
        bits[j / 64] & (1 << (j % 64)) != 0
    }
}
