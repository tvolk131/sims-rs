//! Incremental per-tree / affected-subset `.antics` v2 trial compiler.
//!
//! During decompilation (`decompile.rs`) and byte-checked linting (`lint.rs`), hundreds of trial
//! compiles modify only 1–10 standalone `#[bhav] fn` trees (or a single `extern mod` / `use std::`
//! import plus its callers) inside an otherwise unchanged object.
//!
//! [`IncrementalV2Base`] caches the converged object-level lowering environment (`ObjectEnv`
//! inputs, per-tree `.air` / `BhavChunk` / encoded BHAV bytes, per-tree object-wide lowering
//! facts, `.air` `ModuleSymbols`, and pre-encoded non-BHAV IFF chunks) from one full compile.
//! Subsequent trials parse, lower, and assemble **only** the modified tree(s) (standalone trees,
//! and lifecycle hooks of `impl Object for` whose bodies alone changed) plus any trees affected
//! by a signature, `extern mod`, or `use std::...` change, falling back transparently to a full
//! compile whenever any object-wide lowering flag or structural invariant changes.

use super::*;
use crate::compile::CompiledObject;
use crate::encode::{encode_bhav, encode_iff_with_rsmp};
use crate::ir::{BhavChunk, IFF_CONVERTED_FLAG};
use crate::lower::{
    ModuleSymbols, SiblingCall, check_sibling_frames, lower_single_tree_with_symbols,
};
use crate::v2::ast::{ExternModDecl, ImplObjectDecl, ObjectMember, TreeMemberDecl};
use crate::v2::loader::{PackResolverConfig, ResolvedModule, resolve_v2_source};
use crate::v2::parser::{
    parse_v2_for_lowering, parse_v2_lifecycle_hook_at, parse_v2_object_members_at,
};
use sims_formats::iff::{ChunkData, Iff};

mod build;
mod split;
#[cfg(test)]
mod tests;
mod trial;

use split::split_single_object;
use trial::{
    collect_changed_extern_fn_names, extern_bcon_equal, extern_mod_equal, slice_mentions_ident,
};

/// Per-standalone-tree lowering side effects recorded during the converged pass of
/// `lower_object_with`.
#[derive(Clone, Default)]
pub(super) struct TreeEmitFacts {
    pub(super) saw_global_34: bool,
    pub(super) saw_layout_staging: bool,
    pub(super) saw_in_place: bool,
    pub(super) saw_keep_layout: bool,
    pub(super) saw_text_tree: bool,
    pub(super) dialog_len_before: usize,
    pub(super) added_dialog_strings: bool,
    pub(super) inherit_calls: InheritCallFacts,
}

impl TreeEmitFacts {
    /// Takes the facts `env` collected since they were last taken, leaving it collecting
    /// afresh, for a unit lowered from a dialog-string table of `dialog_len_before` entries.
    pub(super) fn take(env: &ObjectEnv<'_>, dialog_len_before: usize) -> Self {
        Self {
            saw_global_34: env.saw_global_34.replace(false),
            saw_layout_staging: env.saw_layout_staging.replace(false),
            saw_in_place: env.saw_in_place.replace(false),
            saw_keep_layout: env.saw_keep_layout.replace(false),
            saw_text_tree: env.saw_text_tree.replace(false),
            dialog_len_before,
            added_dialog_strings: env.dialog_strings.borrow().entries.len() != dialog_len_before,
            inherit_calls: Rc::unwrap_or_clone(std::mem::take(
                &mut *env.inherit_calls.borrow_mut(),
            )),
        }
    }

    /// Adds the facts of a unit lowered after these (the flags any unit saw, the call facts
    /// merged in lowering order).
    pub(super) fn join(&mut self, later: &Self) {
        self.saw_global_34 |= later.saw_global_34;
        self.saw_layout_staging |= later.saw_layout_staging;
        self.saw_in_place |= later.saw_in_place;
        self.saw_keep_layout |= later.saw_keep_layout;
        self.saw_text_tree |= later.saw_text_tree;
        merge_inherit_facts(&mut self.inherit_calls, &later.inherit_calls);
    }

    /// The staging flags: `(saw_layout_staging, saw_in_place, saw_keep_layout)`.
    pub(super) fn staging(&self) -> (bool, bool, bool) {
        (
            self.saw_layout_staging,
            self.saw_in_place,
            self.saw_keep_layout,
        )
    }

    /// Sets `env`'s collected facts to these.
    pub(super) fn restore(&self, env: &ObjectEnv<'_>) {
        env.saw_global_34.set(self.saw_global_34);
        env.saw_layout_staging.set(self.saw_layout_staging);
        env.saw_in_place.set(self.saw_in_place);
        env.saw_keep_layout.set(self.saw_keep_layout);
        env.saw_text_tree.set(self.saw_text_tree);
        *env.inherit_calls.borrow_mut() = Rc::new(self.inherit_calls.clone());
    }
}

/// Pass-1 (`copy_staging = false`) staging flags captured when pass 1 itself triggered
/// `copy_staging = true`. Allows incremental trials on `copy_staging = true` objects whenever
/// untouched units (trees and lifecycle hooks) alone still witness `copy_staging = true` on
/// pass 1.
#[derive(Clone, Debug)]
pub(super) struct Pass1StagingFacts {
    pub(super) pre_tree_saw_layout_staging: bool,
    pub(super) pre_tree_saw_in_place: bool,
    pub(super) pre_tree_saw_keep_layout: bool,
    pub(super) per_tree: Vec<(bool, bool, bool)>,
    /// The flags of the units lowered before the lifecycle hooks, of each hook (in
    /// [`CapturedObjectLower::hooks`] order) and of the units after them: together the
    /// `pre_tree_*` flags.
    pub(super) pre_hook: (bool, bool, bool),
    pub(super) per_hook: Vec<(bool, bool, bool)>,
    pub(super) post_hook: (bool, bool, bool),
}

/// Snapshot of the converged object lowering state captured on the final pass of
/// `lower_object_with` so incremental trials can reconstruct `ObjectEnv` in O(1).
pub(super) struct CapturedObjectLower {
    /// The units the capability check reads, for a trial of a file that declares contexts.
    pub(super) units: CapturedUnits,
    pub(super) name: String,
    pub(super) i16_params: BTreeMap<String, i16>,
    pub(super) i16_param_order: Vec<String>,
    pub(super) bool_params: BTreeMap<String, bool>,
    pub(super) states: BTreeMap<String, ResolvedState>,
    pub(super) state_order: Vec<String>,
    pub(super) sounds: BTreeMap<String, ResolvedSound>,
    pub(super) slots: BTreeMap<String, (Option<u16>, SlotDecl)>,
    pub(super) strings: BTreeMap<u16, StringsDecl>,
    pub(super) string_const_tables: BTreeMap<String, u16>,
    pub(super) dialog_strings_final: DialogStringTable,
    pub(super) text_reads: mir::TableLocals,
    pub(super) text_reads_besides_me: mir::TableLocals,
    pub(super) reads_global_34: bool,
    pub(super) text_trees: bool,
    pub(super) copy_staging: bool,
    pub(super) pass1_staging: Option<Pass1StagingFacts>,
    pub(super) pre_tree_saw_global_34: bool,
    pub(super) pre_tree_saw_layout_staging: bool,
    pub(super) pre_tree_saw_in_place: bool,
    pub(super) pre_tree_saw_keep_layout: bool,
    pub(super) pre_tree_saw_text_tree: bool,
    pub(super) pre_tree_inherit_calls: InheritCallFacts,
    pub(super) local_fns: BTreeMap<String, (String, FnDecl)>,
    pub(super) local_enums: BTreeMap<String, String>,
    pub(super) local_bitflags: BTreeMap<String, String>,
    pub(super) all_enums: BTreeMap<String, ResolvedEnum>,
    pub(super) all_bitflags: BTreeMap<String, ResolvedBitflags>,
    pub(super) object_schemas: BTreeMap<String, ResolvedObjectSchema>,
    pub(super) self_object_key: String,
    pub(super) local_extern_mods: BTreeMap<String, (String, ExternModDecl)>,
    pub(super) local_extern_bcons: BTreeMap<String, (String, ExternBconDecl)>,
    pub(super) semi_global: Option<String>,
    pub(super) local_consts: BTreeMap<String, i64>,
    pub(super) bcon_tables: BTreeMap<String, ResolvedBconTable>,
    pub(super) trees: BTreeMap<String, CallableSig>,
    pub(super) lifecycle_trees: BTreeMap<&'static str, std::result::Result<CallableSig, String>>,
    pub(super) member_modules: BTreeSet<String>,
    pub(super) variant_tree_idents: BTreeSet<String>,
    /// Standalone trees in exact declaration order: `(id, ident, owner_module, facts)`.
    pub(super) standalone_trees: Vec<(u16, String, String, TreeEmitFacts)>,
    /// The facts of the units lowered before the lifecycle hook trees.
    pub(super) pre_hook_facts: TreeEmitFacts,
    /// The lifecycle hook trees in lowering order (`Init`, `Main`, `Load`, `Reset`,
    /// `Cleanup`), with their own facts.
    pub(super) hooks: Vec<CapturedHook>,
    /// The facts of the units lowered after the hooks and before the standalone trees (the
    /// `pre_tree_*` facts join these three in order).
    pub(super) post_hook_facts: TreeEmitFacts,
}

/// One lifecycle hook tree of the base, as `lower_object_with` lowered it.
pub(super) struct CapturedHook {
    pub(super) tree: HookTree,
    /// The blocks it was lowered over (one per `impl Object for` hook; none for an idle
    /// `Main`).
    pub(super) blocks: Vec<OwnedStmtBlock>,
    pub(super) facts: TreeEmitFacts,
}

/// The base object's capability-check units ([`super::capabilities::check_object`]): a trial
/// of a file that declares contexts reruns the check over them with its dirty trees swapped in.
pub(super) struct CapturedUnits {
    pub(super) trees: Vec<OwnedTree>,
    pub(super) interactions: Vec<OwnedInteraction>,
    pub(super) functionals: Vec<OwnedFunctional>,
    pub(super) hooks: Vec<(&'static str, OwnedStmtBlock)>,
    /// A relabelled hook's label, by its engine label (`check_object`'s `hook_labels`).
    pub(super) hook_labels: BTreeMap<&'static str, String>,
    /// The object is a person (`const OBJECT_TYPE: u16 = 2`): its hooks run on a person.
    pub(super) person_object: bool,
}

/// Result of attempting an incremental trial compile against [`IncrementalV2Base`].
pub enum IncrementalOutcome {
    /// Compiled cleanly and produced byte-for-byte identical IFF bytes to the base.
    SameAsBase,
    /// Compiled cleanly with different IFF bytes (returned only when `bytes_only == true`).
    DifferentBytes,
    /// Compiled cleanly with updated BHAVs and rebuilt IFF bytes (`bytes_only == false`).
    Recompiled {
        iff_bytes: Vec<u8>,
        behaviors: BTreeMap<u16, BhavChunk>,
        dirty_ids: Vec<u16>,
    },
    /// Rejected by v2 parsing/lowering with exact file-relative error line & message.
    V2Err {
        line: Option<usize>,
        message: String,
    },
    /// Rejected by `.air` compilation on a specific standalone tree.
    AirErr { tree: Option<u16>, message: String },
    /// Structural or object-wide change requires a full compile.
    Fallback,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SplitMemberKind {
    StandaloneBhav {
        /// Byte offset relative to `slice` start where the body `{` begins.
        sig_end: usize,
    },
    ExternMod,
    Other,
}

struct SplitMember<'a> {
    slice: &'a str,
    start_line: usize,
    start_col: usize,
    kind: SplitMemberKind,
}

struct SplitObject<'a> {
    preamble: &'a str,
    object_header: &'a str,
    /// The lifecycle hooks of the header's `impl Object for` block in source order; `None`
    /// when the block did not scan as consts and hooks (any header change then builds in
    /// full).
    hooks: Option<Vec<SplitHook<'a>>>,
    members: Vec<SplitMember<'a>>,
}

/// One lifecycle hook `fn` in the object header: its attributes through its body's `}`.
struct SplitHook<'a> {
    /// `init`, `run`, `load`, `reset` or `cleanup`.
    name: &'a str,
    /// Byte offset of `slice` in the object header.
    offset: usize,
    slice: &'a str,
    start_line: usize,
    start_col: usize,
    /// Byte offset in `slice` of the body's `{`: the attributes and signature precede it.
    sig_end: usize,
}

/// A base [`SplitHook`], kept for comparing trial headers.
struct OwnedSplitHook {
    name: String,
    offset: usize,
    slice: String,
    sig_end: usize,
}

struct OwnedSplitMember {
    slice: String,
    kind: SplitMemberKind,
}

struct CachedTree {
    member_idx: usize,
    id: u16,
    ident: String,
    owner_module: String,
    sig_slice: String,
    bhav: BhavChunk,
    encoded_bhav: Vec<u8>,
    facts: TreeEmitFacts,
}

struct CachedPreamble {
    resolved: ResolvedModule,
    all_enums: BTreeMap<String, ResolvedEnum>,
    all_bitflags: BTreeMap<String, ResolvedBitflags>,
    /// Standalone tree indices in `self.trees` whose base slice mentions any preamble
    /// enum/bitflags/extern fn that changed relative to `self.preamble`.
    preamble_dirty_trees: Vec<usize>,
}

/// Cached compilation base for one single-object `.antics` v2 source file.
pub struct IncrementalV2Base {
    source_name: String,
    base_text: String,
    /// The thread's parse and lowering modes the base was built under: a trial under others
    /// falls back.
    modes: crate::v2::ThreadModes,
    /// The base's `#[stack_obj]` signatures and inline helpers that may move the cursor (a
    /// trial that changes either falls back), for desugaring a reparsed tree's cursor handles.
    cursor_params: crate::v2::cursor::CursorParams,
    preamble: String,
    object_header: String,
    /// The header's lifecycle hooks ([`SplitObject::hooks`]).
    header_hooks: Option<Vec<OwnedSplitHook>>,
    /// The encoded BHAV of each captured hook tree a trial may relower (by index in
    /// `captured.hooks`; `None` for one it never relowers).
    hook_encoded: Vec<Option<Vec<u8>>>,
    members: Vec<OwnedSplitMember>,
    resolved: ResolvedModule,
    captured: CapturedObjectLower,
    air_symbols: ModuleSymbols,
    module_trees: BTreeSet<u16>,
    base_sibling_calls: Vec<SiblingCall>,
    base_behaviors: BTreeMap<u16, BhavChunk>,
    /// Final base IFF chunks (excluding `rsmp`), ready for fast BHAV splicing.
    base_chunks: Vec<ChunkData>,
    /// `bhav_id -> index in base_chunks`.
    bhav_chunk_index: BTreeMap<u16, usize>,
    base_iff_bytes: Vec<u8>,
    trees: Vec<CachedTree>,
    /// `member_idx -> index in self.trees`.
    member_to_tree: BTreeMap<usize, usize>,
    /// `member_idx -> base extern mod name` for every object-scoped `extern mod` member.
    member_extern_mod_names: BTreeMap<usize, String>,
    /// Memoized preamble resolutions keyed by `split.preamble` (`None` = must fall back).
    preamble_cache: RefCell<BTreeMap<String, Option<std::rc::Rc<CachedPreamble>>>>,
}

/// Full compilation output paired with an optional [`IncrementalV2Base`] for subsequent trials.
#[derive(Clone)]
pub struct IncrementalBuilt {
    pub compiled: CompiledObject,
    /// The object's lowered `.air` module ([`super::AirModule::text`] prints it).
    pub air: super::AirModule,
    pub self_attr_indices: BTreeSet<i64>,
    pub quiet_negations: BTreeSet<(usize, usize, String)>,
    pub context_needs: Vec<super::capabilities::ContextNeed>,
    pub base: Option<std::rc::Rc<IncrementalV2Base>>,
}

#[derive(Debug, Clone)]
pub enum IncrementalBuildErr {
    V2 {
        line: Option<usize>,
        message: String,
    },
    Air {
        air_source: String,
        line: Option<usize>,
        message: String,
    },
}

pub(super) fn merge_inherit_facts(dst: &mut InheritCallFacts, src: &InheritCallFacts) {
    if src.calls_sim.is_empty()
        && src.edges.is_empty()
        && src.mutates_me.is_empty()
        && src.mutates_stack_obj.is_empty()
        && src.inherit_edges.is_empty()
        && src.ro_object_calls.is_empty()
        && src.ro_sim_calls.is_empty()
    {
        return;
    }
    for (k, &v) in &src.calls_sim {
        dst.calls_sim.entry(k.clone()).or_insert(v);
    }
    dst.edges.extend(src.edges.iter().cloned());
    dst.mutates_me.extend(src.mutates_me.iter().cloned());
    dst.mutates_stack_obj
        .extend(src.mutates_stack_obj.iter().cloned());
    dst.inherit_edges.extend(src.inherit_edges.iter().cloned());
    dst.ro_object_calls
        .extend(src.ro_object_calls.iter().cloned());
    dst.ro_sim_calls.extend(src.ro_sim_calls.iter().cloned());
}
