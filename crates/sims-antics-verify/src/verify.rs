//! Formal static/symbolic safety prover and bounded behavioral trace-equivalence
//! verifier for SimAntics (`BHAV`) programs and compiled `open-pack/` objects.
//!
//! Pure deterministic safe Rust (`unsafe_code = "forbid"`, zero external solver
//! dependencies, `BTreeMap`/`BTreeSet` exclusively).

use sims_antics::compile::{CompiledObject, CompiledPack};
use sims_antics::error::{Error, Result};
use sims_antics::ir::{BhavChunk, ObjdChunk};
use sims_antics::lift::lift_objd;
use sims_antics::lower::{TARGET_ERROR, TARGET_FALSE, TARGET_TRUE};
use sims_formats::behavior::{Behavior, Instruction, InteractionTable};
use sims_formats::execution::{ObjectFunctions, Slots, constants};
use sims_formats::iff::{DELETED, Iff};
use sims_formats::sprite::{DrawGroup, Palette, SpriteSet};
use sims_formats::strings::StringTable;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use sims_antics::analysis::domains;
mod iff;
pub use iff::compute_live_out_temps;
pub use iff::{
    common_callee_temp_effects, compute_callee_temp_effects, main_callback_trees, never_false_trees,
};
pub mod live;
use sims_antics::analysis::rename;
mod replay;
pub use domains::{
    ParamDomain, ParamDomains, V2EnumDomain, parse_param_domain_arg, v2_enum_param_domains,
};
pub use iff::{
    IffEquivOptions, IffEquivReport, IffVerdict, LibraryPrivateCallers, Reach, ResourceReport,
    ResourceVerdict, check_iff_equivalent, check_tree_with_callees, library_argless_from_iff,
    library_arities_from_iff, library_private_callers_from_iff, library_temp_effects_from_iff,
    not_run_from_file, runs_from_own_file, same_tree_bytes, single_file_problem, tree_reach,
};
pub use live::{GUARANTEED_ATTRIBUTES, LiveContext, LiveOptions, check_bhav_live_equivalent};
use sims_antics::analysis::text;
pub use text::{TableLocals, TextLocals, string_locals};

mod canon;
mod combined;
mod equiv;
mod frames;
mod lock_ops;
mod lock_proof;
mod lock_slice;
mod lock_state;
mod lockstep;
mod memo;
mod node_consts;
mod primitives;
mod safety;
mod static_check;
#[cfg(test)]
mod tests;

use canon::{CanonEvent, bhav_uses_global_34, canonicalize_compare, is_global_34};
pub use combined::{
    EquivMethod, check_bhav_equivalent_combined, context_mismatch, extract_bhav_arities_from_iff,
    extract_bhav_from_iff,
};
use equiv::advance_silent;
pub use equiv::{check_bhav_equivalent, check_bhav_equivalent_with_arities};
use frames::{FrameCheckErr, check_primitive_frame_reads, format_pc};
use lock_ops::{
    LockProofFailure, eval_sym_operand, lookup_bcon, verify_object_locks, write_sym_operand,
};
use lock_proof::{LockProofMode, eval_expr_compare, prove_interaction_lock_safety};
use lock_slice::{LockRelevance, compute_lock_relevance};
use lock_state::{
    LockKey, NamedTreeResolution, collect_entry_tests, collect_guard_mutexes,
    collect_mutated_params, may_depend_on_identity, resolve_functional_tree,
    resolve_named_tree_local,
};
use lockstep::{collect_inline_call_arg_bytes, lockstep_traced};
use node_consts::{
    compute_node_const_sets, compute_private_helper_param_consts, is_known_generic_call,
    is_read_only_scope, is_valid_memory_scope, reachable_nodes,
};
use primitives::primitive_may_trap_in_lock_prover;
use safety::bhav_local_limit;
pub(crate) use safety::{bhav_param_limit, call_operands, is_argless_call, reads_no_call_operands};
#[cfg(test)]
use safety::{build_object_model, verify_iff_safety_with};
pub use safety::{
    verify_iff_safety, verify_object_safety, verify_object_safety_measuring_locks,
    verify_pack_safety,
};
pub use sims_antics::analysis::canon::canonicalize_primitive_operands;
pub use sims_antics::analysis::frames::{FrameUse, primitive_frame_uses};
pub use sims_antics::analysis::primitives::{
    is_always_true_instruction, never_branches_false, word_i16,
};
use sims_antics::prim_schema::is_known_primitive;
use static_check::verify_bhav_static;

/// Category of safety violation reported by [`verify_object_safety`] / [`verify_pack_safety`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SafetyCategory {
    DanglingJump,
    UnreachableNode,
    OutOfBoundsBcon,
    OutOfBoundsString,
    OutOfBoundsSlot,
    MissingSound,
    InvalidLocal,
    InvalidParam,
    InvalidOpcode,
    MissingSubroutine,
    ArityMismatch,
    InvalidResourceRef,
    PotentialTrap,
    LockLeak,
    InconclusiveProof,
}

/// One concrete safety finding detected during static or symbolic verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyViolation {
    pub object: String,
    pub tree_id: Option<u16>,
    pub tree_name: String,
    pub category: SafetyCategory,
    pub node: Option<usize>,
    pub message: String,
    pub path: Vec<String>,
}

/// Safety verification summary for a single compiled object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyReport {
    pub object_name: String,
    pub guid: u32,
    pub trees_checked: usize,
    /// Lock invariants proven: each tracked lock of each interaction released on every exit,
    /// plus each [`Self::held_locks_verified`] invariant.
    pub locks_verified: usize,
    /// Of [`Self::locks_verified`], the held-at-entry invariants: an interaction that tests a lock
    /// before taking it (`try_lock`) leaves it held on every exit when another Sim held it first.
    pub held_locks_verified: usize,
    pub violations: Vec<SafetyViolation>,
    /// How the lock prover explored each interaction it ran on.
    pub lock_proofs: Vec<LockProofStats>,
}

/// How the lock prover explored one interaction (`docs/decisions/20261207-antics-v3-1-wave5a-sliced-lock-prover.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockProofStats {
    pub tree_id: u16,
    pub tree_name: String,
    /// Symbolic states the relevance-sliced exploration visited.
    pub sliced_states: usize,
    /// Symbolic states the exact (unsliced) exploration visited, when it ran: after a sliced
    /// failure, or always under [`verify_object_safety_measuring_locks`].
    pub full_states: Option<usize>,
    /// Whether the verdict is the sliced exploration's proof.
    pub proved_by_slice: bool,
}

impl SafetyReport {
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.violations.is_empty()
    }
}

/// Safety verification summary for an entire compiled pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackSafetyReport {
    pub pack_name: String,
    pub objects: Vec<SafetyReport>,
}

impl PackSafetyReport {
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.objects.iter().all(SafetyReport::is_ok)
    }

    #[must_use]
    pub fn total_violations(&self) -> usize {
        self.objects.iter().map(|o| o.violations.len()).sum()
    }

    #[must_use]
    pub fn total_trees_checked(&self) -> usize {
        self.objects.iter().map(|o| o.trees_checked).sum()
    }

    #[must_use]
    pub fn total_locks_verified(&self) -> usize {
        self.objects.iter().map(|o| o.locks_verified).sum()
    }

    #[must_use]
    pub fn total_held_locks_verified(&self) -> usize {
        self.objects.iter().map(|o| o.held_locks_verified).sum()
    }
}

/// Options bounding symbolic bisimulation in [`check_bhav_equivalent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquivOptions {
    /// Maximum synchronized product states explored before returning `Inconclusive`.
    pub max_states: usize,
    /// Maximum path depth explored before returning `Inconclusive`.
    pub max_depth: usize,
    /// Maximum consecutive silent local/no-op steps per side before returning `Inconclusive`.
    /// Zero turns silent steps off, so every node is matched with a node of the other tree.
    pub max_silent_steps: usize,
    /// Require the thread's last branch result to agree at exit and before primitives
    /// (see [`LiveOptions::observe_last_result`]). Off by default: a structured lift may
    /// word a final test the other way round. Needs `max_silent_steps == 0`, since a
    /// silent step changes the result on one side only.
    pub observe_last_result: bool,
}

impl Default for EquivOptions {
    fn default() -> Self {
        Self {
            max_states: 4096,
            max_depth: 512,
            max_silent_steps: 64,
            observe_last_result: false,
        }
    }
}

/// One synchronized step in a counterexample trace returned by [`check_bhav_equivalent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceStep {
    pub pc_a: u8,
    pub pc_b: u8,
    pub event: String,
    pub branch: Option<bool>,
}

/// Result of formal behavioral trace-equivalence checking between two BHAVs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EquivResult {
    /// All reachable paths and bisimulation cycles matched with identical
    /// observable events, state updates, and terminal outcomes.
    Equivalent {
        states_checked: usize,
        paths_verified: usize,
    },
    /// Found a concrete path where the two BHAVs diverge in observable event,
    /// expression semantics, or exit code.
    Counterexample {
        path: Vec<TraceStep>,
        divergence: String,
    },
    /// Verification exhausted bounds or encountered an unsupported pattern;
    /// never reported as a false positive.
    Inconclusive { reason: String },
}

/// Parsed object resources extracted from a compiled `.iff` for verification.
struct ObjectModel {
    name: String,
    behaviors: BTreeMap<u16, (String, Behavior)>,
    bcons: BTreeMap<u16, Vec<i16>>,
    strings: BTreeMap<u16, usize>,
    string_entries: BTreeMap<u16, Vec<String>>,
    ttas: BTreeMap<u16, usize>,
    ttabs: BTreeMap<u16, InteractionTable>,
    slots: BTreeMap<u16, usize>,
    routing_slots: BTreeMap<u16, usize>,
    fwavs: BTreeSet<u16>,
    dgrps: BTreeMap<u16, DrawGroup>,
    spr2s: BTreeMap<u16, SpriteSet>,
    palts: BTreeSet<u16>,
    ctss: BTreeSet<u16>,
    objds: BTreeMap<u16, ObjdChunk>,
    objfs: BTreeMap<u16, ObjectFunctions>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LockVal {
    Unknown,
    Concrete(i16),
    /// Some non-zero value: a lock another Sim holds, whoever it names.
    NonZero,
    /// Symbolic bitmask tracking guaranteed-set and guaranteed-clear bits (`1..=16` -> bit `b-1`).
    BitMask {
        must_set: u16,
        must_clear: u16,
    },
}

impl LockVal {
    fn is_released_scalar(self) -> bool {
        matches!(self, Self::Concrete(0))
    }

    /// Whether the word is surely non-zero (still held).
    fn is_held_scalar(self) -> bool {
        match self {
            Self::Concrete(v) => v != 0,
            Self::NonZero => true,
            Self::BitMask { must_set, .. } => must_set != 0,
            Self::Unknown => false,
        }
    }

    fn is_released_bit(self, bit_1based: u8) -> bool {
        if !(1..=16).contains(&bit_1based) {
            return true;
        }
        let mask = 1u16 << (bit_1based - 1);
        match self {
            Self::Concrete(v) => (v as u16) & mask == 0,
            Self::BitMask { must_clear, .. } => must_clear & mask != 0,
            Self::Unknown | Self::NonZero => false,
        }
    }

    fn with_flag_set(self, bit_1based: u8) -> Self {
        if !(1..=16).contains(&bit_1based) {
            return self;
        }
        let mask = 1u16 << (bit_1based - 1);
        match self {
            Self::Concrete(v) => Self::Concrete(((v as u16) | mask) as i16),
            Self::BitMask {
                must_set,
                must_clear,
            } => Self::BitMask {
                must_set: must_set | mask,
                must_clear: must_clear & !mask,
            },
            Self::Unknown | Self::NonZero => Self::BitMask {
                must_set: mask,
                must_clear: 0,
            },
        }
    }

    fn with_flag_clear(self, bit_1based: u8) -> Self {
        if !(1..=16).contains(&bit_1based) {
            return self;
        }
        let mask = 1u16 << (bit_1based - 1);
        match self {
            Self::Concrete(v) => Self::Concrete(((v as u16) & !mask) as i16),
            Self::BitMask {
                must_set,
                must_clear,
            } => Self::BitMask {
                must_set: must_set & !mask,
                must_clear: must_clear | mask,
            },
            Self::Unknown | Self::NonZero => Self::BitMask {
                must_set: 0,
                must_clear: mask,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SymWord {
    Unknown,
    Const(i16),
    InitialTarget,
    /// Freshly created object (`CreateObject`) or proven-distinct object (`x != InitialTarget`).
    OtherObject,
}

impl SymWord {
    /// Returns `true` whenever this symbolic object ID could alias `InitialTarget` at runtime.
    /// Any positive literal ID (`Const(v)` with `v > 0`) could equal the target's runtime ID;
    /// `Const(0)` / negative IDs and `OtherObject` can never alias `InitialTarget`.
    fn may_alias_initial_target(self) -> bool {
        match self {
            Self::InitialTarget | Self::Unknown => true,
            Self::Const(v) => v > 0,
            Self::OtherObject => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct SymFrame {
    tree_id: u16,
    pc: u8,
    stack_obj: SymWord,
    params: Vec<SymWord>,
    locals: Vec<SymWord>,
    /// For `Run Tree By Name` mode 1 (which runs on the target's thread with target's temps,
    /// `named_tree.rs:102`), saves the caller's temps to restore/join on return.
    saved_caller_temps: Option<[SymWord; 8]>,
    /// True when executing inside a synchronous `Run Tree By Name` (mode 0 or 1), where
    /// yielding primitives trap (`named_tree.rs:33`).
    synchronous: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LockState {
    frames: Vec<SymFrame>,
    temps: [SymWord; 8],
    target_attrs: BTreeMap<i16, LockVal>,
    acquired: BTreeSet<LockKey>,
}

/// Summary of lock operations discovered across reachable paths of an interaction.
#[derive(Default)]
struct TreeLockOps {
    acquires: BTreeSet<LockKey>,
    releases: BTreeSet<LockKey>,
    /// Attributes targeted by an arbitrary/unknown write (e.g. `Relationship` read, `Random`,
    /// `SetToNext`), which can set any scalar or bitmask lock on that attribute.
    written_attrs: BTreeSet<i16>,
    /// True if a reachable scope-22 write has an unknown index (can alias any tracked mutex).
    wildcard_attr_write: bool,
    /// True if a reachable `Run Tree By Name` (opcode 28) could not be resolved to a local tree.
    has_dynamic_call: bool,
    /// True if call-depth recursion cap was hit before completing discovery.
    truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CanonOperand {
    /// Concrete known `i16` value (literal or constant-propagated frame-private slot).
    Const(i16),
    /// Initial frame parameter `param[i]`.
    InitParam(u16),
    /// The frame word a local starts as (`args + i` for `local[i]`), possibly inherited.
    InitLocal(u16),
    /// Interned symbolic expression or post-event value (disjoint from widened tokens).
    Sym(u32),
    /// Widened loop-header local `local[i]` (distinct namespace, never collides with `Sym`).
    WidenedLocal(u16),
    /// Widened loop-header parameter `param[i]` (distinct namespace, never collides with `Sym`).
    WidenedParam(u16),
    /// External/shared memory operand `(scope, index)`.
    Mem(u8, i16),
}

impl CanonOperand {
    fn is_pure(self) -> bool {
        !matches!(self, Self::Mem(..))
    }
}

/// Canonicalized pure comparison predicate `(lhs op rhs)` normalized so equivalent
/// formulations (`a != b` vs `!(a == b)`, `a >= b` vs `!(a < b)`, `a <= b` vs `!(a > b)`,
/// `a >= c` vs `a > c-1`) map to the exact same canonical predicate without reordering
/// external memory reads or erasing `LOCKOUT`/fault side effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CanonPred {
    /// Always true or always false (constant-folded pure comparison).
    Const(bool),
    /// `lhs == rhs` (commuted only when both operands are pure/side-effect-free).
    Eq(CanonOperand, CanonOperand),
    /// `lhs < rhs`.
    Lt(CanonOperand, CanonOperand),
    /// `lhs > rhs` (preserved without operand swap when an external memory operand is involved).
    Gt(CanonOperand, CanonOperand),
    /// `lhs flag_test rhs`.
    FlagTest(CanonOperand, CanonOperand),
}

impl CanonPred {
    fn touches_mem(self) -> bool {
        match self {
            Self::Const(_) => false,
            Self::Eq(a, b) | Self::Lt(a, b) | Self::Gt(a, b) | Self::FlagTest(a, b) => {
                !a.is_pure() || !b.is_pure()
            }
        }
    }

    fn touches_scope_22(self) -> bool {
        let is_22 = |op: CanonOperand| matches!(op, CanonOperand::Mem(22, _));
        match self {
            Self::Const(_) => false,
            Self::Eq(a, b) | Self::Lt(a, b) | Self::Gt(a, b) | Self::FlagTest(a, b) => {
                is_22(a) || is_22(b)
            }
        }
    }
}

/// Frame-private symbolic environment for one BHAV during equivalence checking.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LocalEnv {
    arg_count: usize,
    local_count: usize,
    params: BTreeMap<i16, CanonOperand>,
    locals: BTreeMap<i16, CanonOperand>,
}

impl LocalEnv {
    fn new(arg_count: usize, local_count: usize) -> Self {
        let mut params = BTreeMap::new();
        for i in 0..arg_count {
            params.insert(i as i16, CanonOperand::InitParam(i as u16));
        }
        let mut locals = BTreeMap::new();
        for i in 0..local_count {
            // Frame locals can inherit nonzero values from prior frames (`interpreter.rs:1210`).
            // The value is the frame word after the arguments (`frames.rs:388`), so two trees
            // with different argument counts see different words in the same local.
            locals.insert(i as i16, CanonOperand::InitLocal((arg_count + i) as u16));
        }
        Self {
            arg_count,
            local_count,
            params,
            locals,
        }
    }

    fn has_slot(&self, scope: u8, idx: i16) -> bool {
        match scope {
            9 => idx >= 0 && (idx as usize) < self.arg_count,
            25 => idx >= 0 && (idx as usize) < self.local_count,
            _ => true,
        }
    }

    fn read(&self, scope: u8, idx: i16) -> CanonOperand {
        match scope {
            7 => CanonOperand::Const(idx),
            9 => self
                .params
                .get(&idx)
                .copied()
                .unwrap_or(CanonOperand::Mem(scope, idx)),
            25 => self
                .locals
                .get(&idx)
                .copied()
                .unwrap_or(CanonOperand::Mem(scope, idx)),
            // Scope 22 (`stack.attr[param[idx]]`) is external memory, NOT frame-private.
            _ => CanonOperand::Mem(scope, idx),
        }
    }

    fn write(&mut self, scope: u8, idx: i16, val: CanonOperand) {
        if !self.has_slot(scope, idx) {
            return;
        }
        match scope {
            9 => {
                self.params.insert(idx, val);
            }
            25 => {
                self.locals.insert(idx, val);
            }
            _ => {}
        }
    }

    fn is_frame_private(&self, scope: u8, idx: i16) -> bool {
        match scope {
            9 => self.has_slot(9, idx),
            25 => self.has_slot(25, idx),
            _ => false,
        }
    }
}

/// Deterministic hash-consing interner for symbolic expressions computed during
/// silent frame-private arithmetic so both trees `A` and `B` receive identical
/// symbolic tokens for structurally identical computations.
struct SymInterner {
    next_id: u32,
    exprs: BTreeMap<(u8, CanonOperand, CanonOperand), u32>,
}

impl SymInterner {
    fn new() -> Self {
        Self {
            next_id: 1000,
            exprs: BTreeMap::new(),
        }
    }

    fn fresh_event(&mut self) -> CanonOperand {
        self.next_id += 1;
        CanonOperand::Sym(self.next_id)
    }

    fn intern_op(&mut self, op: u8, lhs: CanonOperand, rhs: CanonOperand) -> CanonOperand {
        // Canonicalize commutative operators (`+`, `*`, `&`, `|`, `^`) so `a + b` == `b + a`.
        let (a, b) = if matches!(op, 3 | 6 | 13 | 18 | 19) && rhs < lhs {
            (rhs, lhs)
        } else {
            (lhs, rhs)
        };
        let id = *self.exprs.entry((op, a, b)).or_insert_with(|| {
            self.next_id += 1;
            self.next_id
        });
        CanonOperand::Sym(id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ProductState {
    pc_a: u8,
    pc_b: u8,
    env_a: LocalEnv,
    env_b: LocalEnv,
    constraints: BTreeMap<CanonPred, bool>,
    /// Whether the two threads' last branch results may differ (only tracked with
    /// [`EquivOptions::observe_last_result`]).
    last_differs: bool,
    /// What each side's scratch pointer holds ([`LockScratch`]).
    scratch: [LockScratch; 2],
}

/// What one side's scratch pointer holds, as far as the lockstep walk knows. Every
/// `Expression` that reads its right operand sets it (`expression.rs:51`), and a later
/// read of Global 34 by the tree, a callee, the caller or a `UI Effect` observes it
/// (`expression.rs:31`, `ui_effect.rs:371`). Matched nodes do the same to both sides, so
/// only a silent step, which runs on one side alone, can make the sides differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LockScratch {
    /// The state the tree was entered with.
    Entry,
    /// The state an `Expression` sets.
    Expression,
    /// Whatever the last matched primitive or call left: the same on both sides.
    Matched,
}

/// Which node pairs a lockstep run visited.
#[derive(Debug, Default)]
struct LockstepTrace {
    /// Every `(node in A, node in B)` pair the product ran.
    pairs: BTreeSet<(u8, u8)>,
    /// Whether some pair ran while the two sides' last branch results may differ.
    last_differs_mid_run: bool,
}
