//! Incremental per-tree / affected-subset `.antics` v2 trial compiler.
//!
//! During decompilation (`decompile.rs`) and byte-checked linting (`lint.rs`), hundreds of trial
//! compiles modify only 1–10 standalone `#[bhav] fn` trees (or a single `extern mod` / `use std::`
//! import plus its callers) inside an otherwise unchanged object.
//!
//! [`IncrementalV2Base`] caches the converged object-level lowering environment (`ObjectEnv`
//! inputs, per-tree `.air` / `BhavChunk` / encoded BHAV bytes, per-tree object-wide lowering
//! facts, `.air` `ModuleSymbols`, and pre-encoded non-BHAV IFF chunks) from one full compile.
//! Subsequent trials parse, lower, and assemble **only** the modified tree(s) plus any trees
//! affected by a signature, `extern mod`, or `use std::...` change, falling back transparently to
//! a full compile whenever any object-wide lowering flag or structural invariant changes.

use super::*;
use crate::compile::CompiledObject;
use crate::encode::{encode_bhav, encode_iff_with_rsmp};
use crate::ir::{BhavChunk, IFF_CONVERTED_FLAG};
use crate::lower::{
    ModuleSymbols, SiblingCall, check_sibling_frames, lower_single_tree_with_symbols,
};
use crate::v2::ast::{ExternModDecl, ObjectMember, TreeMemberDecl};
use crate::v2::loader::{PackResolverConfig, ResolvedModule, resolve_v2_source};
use crate::v2::parser::{parse_v2_file, parse_v2_object_members_at};
use sims_formats::iff::{ChunkData, Iff};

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

/// Pass-1 (`copy_staging = false`) staging flags captured when pass 1 itself triggered
/// `copy_staging = true`. Allows incremental trials on `copy_staging = true` objects whenever
/// untouched trees alone still witness `copy_staging = true` on pass 1.
#[derive(Clone, Debug)]
pub(super) struct Pass1StagingFacts {
    pub(super) pre_tree_saw_layout_staging: bool,
    pub(super) pre_tree_saw_in_place: bool,
    pub(super) pre_tree_saw_keep_layout: bool,
    pub(super) per_tree: Vec<(bool, bool, bool)>,
}

/// Snapshot of the converged object lowering state captured on the final pass of
/// `lower_object_with` so incremental trials can reconstruct `ObjectEnv` in O(1).
pub(super) struct CapturedObjectLower {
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
}

/// Result of attempting an incremental trial compile against [`IncrementalV2Base`].
pub(crate) enum IncrementalOutcome {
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
    members: Vec<SplitMember<'a>>,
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
pub(crate) struct IncrementalV2Base {
    source_name: String,
    base_text: String,
    preamble: String,
    object_header: String,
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
pub(crate) struct IncrementalBuilt {
    pub(crate) compiled: CompiledObject,
    pub(crate) air_source: String,
    pub(crate) self_attr_indices: BTreeSet<i64>,
    pub(crate) base: Option<IncrementalV2Base>,
}

impl IncrementalV2Base {
    /// Builds an incremental base alongside the full compiled object from `base_text`.
    /// `base` is `Some` when `base_text` is a single template-free object suitable for
    /// incremental trials.
    pub(crate) fn build_with_compile(
        source_name: &str,
        base_text: &str,
    ) -> std::result::Result<IncrementalBuilt, IncrementalBuildErr> {
        let resolved = resolve_v2_source(source_name, base_text, &PackResolverConfig::default())
            .map_err(|e| IncrementalBuildErr::V2 {
                line: e.span.map(|s| s.line),
                message: e.message,
            })?;
        if resolved.objects.len() != 1 {
            return Err(IncrementalBuildErr::V2 {
                line: None,
                message: format!("the source declares {} objects", resolved.objects.len()),
            });
        }
        // Validate module helpers identically to `lower_resolved_module_on_stack`.
        for scope in resolved.module_scopes.values() {
            for (_, fn_decl) in scope.functions.values() {
                validate_helper_self_usage(fn_decl, false).map_err(|e| {
                    IncrementalBuildErr::V2 {
                        line: e.span.map(|s| s.line),
                        message: e.message,
                    }
                })?;
            }
            for (_, tpl) in scope.templates.values() {
                for m in &tpl.members {
                    if let ObjectMember::Fn(fn_decl) = m {
                        validate_helper_self_usage(fn_decl, true).map_err(|e| {
                            IncrementalBuildErr::V2 {
                                line: e.span.map(|s| s.line),
                                message: e.message,
                            }
                        })?;
                    }
                }
            }
        }
        let split = split_single_object(base_text);
        let capture_wanted = split.is_some() && resolved.objects[0].from_template.is_none();
        let (expanded, captured) =
            lower_object_capturing(&resolved, &resolved.objects[0], capture_wanted).map_err(
                |e| IncrementalBuildErr::V2 {
                    line: e.span.map(|s| s.line),
                    message: e.message,
                },
            )?;
        let air_source = expanded.air_source.clone();
        let self_attr_indices = expanded.self_attr_indices.clone();
        let (compiled, air_symbols, module_trees, base_sibling_calls) =
            crate::v2::compile_expanded_v2_object_with_symbols(expanded).map_err(|e| {
                IncrementalBuildErr::Air {
                    air_source: air_source.clone(),
                    line: e.span.map(|s| s.line),
                    message: e.message,
                }
            })?;
        let base = match (split, captured) {
            (Some(split), Some(captured)) => Self::assemble(
                source_name,
                base_text,
                split,
                resolved,
                captured,
                &compiled,
                air_symbols,
                module_trees,
                base_sibling_calls,
            ),
            _ => None,
        };
        Ok(IncrementalBuilt {
            compiled,
            air_source,
            self_attr_indices,
            base,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        source_name: &str,
        base_text: &str,
        split: SplitObject<'_>,
        mut resolved: ResolvedModule,
        captured: CapturedObjectLower,
        compiled: &CompiledObject,
        air_symbols: ModuleSymbols,
        module_trees: BTreeSet<u16>,
        base_sibling_calls: Vec<SiblingCall>,
    ) -> Option<Self> {
        // Strip full object member ASTs from `resolved` (only object names are ever read
        // during per-tree lowering; full object schemas live in `captured.object_schemas`).
        resolved.objects.clear();
        for scope in resolved.module_scopes.values_mut() {
            for (_, obj_decl) in scope.objects.values_mut() {
                obj_decl.members.clear();
            }
        }
        let standalone_member_indices: Vec<usize> = split
            .members
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                matches!(m.kind, SplitMemberKind::StandaloneBhav { .. }).then_some(i)
            })
            .collect();
        if standalone_member_indices.len() != captured.standalone_trees.len() {
            return None;
        }
        let iff = Iff::parse(compiled.iff_bytes.clone()).ok()?;
        let mut base_chunks = Vec::with_capacity(iff.chunks.len());
        let mut bhav_chunk_index = BTreeMap::new();
        for c in &iff.chunks {
            if &c.tag == b"rsmp" {
                continue;
            }
            let idx = base_chunks.len();
            if &c.tag == b"BHAV" {
                bhav_chunk_index.insert(c.id, idx);
            }
            base_chunks.push(ChunkData {
                tag: c.tag,
                id: c.id,
                flags: c.flags,
                label: c.label.clone(),
                data: iff.data(c).to_vec(),
            });
        }
        let mut trees = Vec::with_capacity(standalone_member_indices.len());
        let mut member_to_tree = BTreeMap::new();
        for (tree_idx, (&member_idx, (id, ident, owner_module, facts))) in standalone_member_indices
            .iter()
            .zip(captured.standalone_trees.iter())
            .enumerate()
        {
            let m = &split.members[member_idx];
            let SplitMemberKind::StandaloneBhav { sig_end } = m.kind else {
                return None;
            };
            let bhav = compiled.behaviors.get(id)?.clone();
            let encoded_bhav = encode_bhav(&bhav).ok()?;
            member_to_tree.insert(member_idx, tree_idx);
            trees.push(CachedTree {
                member_idx,
                id: *id,
                ident: ident.clone(),
                owner_module: owner_module.clone(),
                sig_slice: m.slice[..sig_end].to_owned(),
                bhav,
                encoded_bhav,
                facts: facts.clone(),
            });
        }
        let mut member_extern_mod_names = BTreeMap::new();
        for (member_idx, m) in split.members.iter().enumerate() {
            if matches!(m.kind, SplitMemberKind::ExternMod) {
                let parsed = parse_v2_object_members_at(m.slice, m.start_line, m.start_col).ok()?;
                if parsed.len() != 1 {
                    return None;
                }
                let ObjectMember::ExternMod(ext) = parsed.into_iter().next()? else {
                    return None;
                };
                member_extern_mod_names.insert(member_idx, ext.name);
            }
        }
        let members = split
            .members
            .into_iter()
            .map(|m| OwnedSplitMember {
                slice: m.slice.to_owned(),
                kind: m.kind,
            })
            .collect();
        Some(Self {
            source_name: source_name.to_owned(),
            base_text: base_text.to_owned(),
            preamble: split.preamble.to_owned(),
            object_header: split.object_header.to_owned(),
            members,
            resolved,
            captured,
            air_symbols,
            module_trees,
            base_sibling_calls,
            base_behaviors: compiled.behaviors.clone(),
            base_chunks,
            bhav_chunk_index,
            base_iff_bytes: compiled.iff_bytes.clone(),
            trees,
            member_to_tree,
            member_extern_mod_names,
            preamble_cache: RefCell::new(BTreeMap::new()),
        })
    }

    /// Resolves and caches a modified preamble (`use std::...;` / `extern mod` updates).
    /// Returns `None` when the preamble change requires a full compile fallback.
    fn resolve_preamble_cached(&self, preamble: &str) -> Option<std::rc::Rc<CachedPreamble>> {
        if let Some(hit) = self.preamble_cache.borrow().get(preamble) {
            return hit.clone();
        }
        let computed = self
            .resolve_preamble_uncached(preamble)
            .map(std::rc::Rc::new);
        self.preamble_cache
            .borrow_mut()
            .insert(preamble.to_owned(), computed.clone());
        computed
    }

    fn resolve_preamble_uncached(&self, preamble: &str) -> Option<CachedPreamble> {
        let parsed_pre = parse_v2_file(preamble).ok()?;
        if !parsed_pre
            .uses
            .iter()
            .all(|u| u.module_path.first().map(String::as_str) == Some("std"))
            || !parsed_pre.items.iter().all(|item| {
                matches!(
                    item,
                    crate::v2::ast::V2Item::ExternMod(_) | crate::v2::ast::V2Item::ExternBcon(_)
                )
            })
        {
            return None;
        }
        let new_pre_mod =
            resolve_v2_source(&self.source_name, preamble, &PackResolverConfig::default()).ok()?;
        let root_id = &self.resolved.module_id;
        let old_scope = self.resolved.module_scopes.get(root_id)?;
        let new_scope = new_pre_mod.module_scopes.get(root_id)?;
        // Reject any preamble binding whose name collides with the object's derived type name
        // (omitted from preamble-only resolution) so full compilation validates duplicate names.
        let collides_with_object = |name: &String| old_scope.objects.contains_key(name);
        if new_scope.extern_mods.keys().any(collides_with_object)
            || new_scope.extern_bcons.keys().any(collides_with_object)
            || new_scope.enums.keys().any(collides_with_object)
            || new_scope.bitflags.keys().any(collides_with_object)
            || new_scope.functions.keys().any(collides_with_object)
            || new_scope.templates.keys().any(collides_with_object)
            || new_scope.consts.keys().any(collides_with_object)
        {
            return None;
        }
        fn same_scope_owners<T>(
            a: &BTreeMap<String, (String, T)>,
            b: &BTreeMap<String, (String, T)>,
        ) -> bool {
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|((ka, (oa, _)), (kb, (ob, _)))| ka == kb && oa == ob)
        }
        if !same_scope_owners(&old_scope.functions, &new_scope.functions)
            || !same_scope_owners(&old_scope.templates, &new_scope.templates)
            || !new_scope.objects.is_empty()
            || !same_scope_owners(&old_scope.consts, &new_scope.consts)
            || old_scope.extern_bcons.len() != new_scope.extern_bcons.len()
            || old_scope.extern_bcons.iter().any(|(k, (oa, a))| {
                new_scope
                    .extern_bcons
                    .get(k)
                    .is_none_or(|(ob, b)| oa != ob || !extern_bcon_equal(a, b))
            })
        {
            return None;
        }
        let mut preamble_idents: BTreeSet<String> = BTreeSet::new();
        for (mod_name, (new_owner, new_ext)) in &new_scope.extern_mods {
            if self.captured.local_extern_mods.contains_key(mod_name) {
                let unchanged =
                    old_scope
                        .extern_mods
                        .get(mod_name)
                        .is_some_and(|(old_owner, old_ext)| {
                            old_owner == new_owner && extern_mod_equal(old_ext, new_ext)
                        });
                if !unchanged {
                    return None;
                }
                continue;
            }
            match old_scope.extern_mods.get(mod_name) {
                Some((old_owner, old_ext)) => {
                    if old_owner != new_owner || old_ext.library != new_ext.library {
                        return None;
                    }
                    collect_changed_extern_fn_names(old_ext, new_ext, &mut preamble_idents);
                }
                None => {
                    for f in &new_ext.fns {
                        preamble_idents.insert(f.name.clone());
                    }
                }
            }
        }
        for (mod_name, (_, old_ext)) in &old_scope.extern_mods {
            if !new_scope.extern_mods.contains_key(mod_name) {
                if self.captured.local_extern_mods.contains_key(mod_name) {
                    return None;
                }
                for f in &old_ext.fns {
                    preamble_idents.insert(f.name.clone());
                }
            }
        }
        for (k, (new_owner, _)) in &new_scope.enums {
            if old_scope
                .enums
                .get(k)
                .is_none_or(|(old_owner, _)| old_owner != new_owner)
            {
                preamble_idents.insert(k.clone());
            }
        }
        for k in old_scope.enums.keys() {
            if !new_scope.enums.contains_key(k) {
                preamble_idents.insert(k.clone());
            }
        }
        for (k, (new_owner, _)) in &new_scope.bitflags {
            if old_scope
                .bitflags
                .get(k)
                .is_none_or(|(old_owner, _)| old_owner != new_owner)
            {
                preamble_idents.insert(k.clone());
            }
        }
        for k in old_scope.bitflags.keys() {
            if !new_scope.bitflags.contains_key(k) {
                preamble_idents.insert(k.clone());
            }
        }
        let mut preamble_dirty_trees = Vec::new();
        if !preamble_idents.is_empty() {
            for (member_idx, base_m) in self.members.iter().enumerate() {
                if preamble_idents
                    .iter()
                    .any(|id| slice_mentions_ident(&base_m.slice, id))
                {
                    if let Some(&tree_idx) = self.member_to_tree.get(&member_idx) {
                        preamble_dirty_trees.push(tree_idx);
                    } else {
                        return None;
                    }
                }
            }
        }
        let mut merged = self.resolved.clone();
        merged.enums = new_pre_mod.enums;
        merged.bitflags = new_pre_mod.bitflags;
        for (k, mut v) in new_pre_mod.module_scopes {
            if k == *root_id {
                v.objects = old_scope.objects.clone();
            }
            merged.module_scopes.insert(k, v);
        }
        let mut all_enums = self.captured.all_enums.clone();
        for (owner_mod, decl) in merged.enums.values() {
            let key = format!("enum::{owner_mod}::{}", decl.name);
            all_enums
                .entry(key.clone())
                .or_insert_with(|| resolve_enum_decl(key, decl));
        }
        let mut all_bitflags = self.captured.all_bitflags.clone();
        for (owner_mod, decl) in merged.bitflags.values() {
            let key = format!("bitflags::{owner_mod}::{}", decl.name);
            all_bitflags
                .entry(key.clone())
                .or_insert_with(|| resolve_bitflags_decl(key, decl));
        }
        Some(CachedPreamble {
            resolved: merged,
            all_enums,
            all_bitflags,
            preamble_dirty_trees,
        })
    }

    pub(crate) fn base_text(&self) -> &str {
        &self.base_text
    }

    pub(crate) fn base_iff_bytes(&self) -> &[u8] {
        &self.base_iff_bytes
    }

    pub(crate) fn base_behaviors(&self) -> &BTreeMap<u16, BhavChunk> {
        &self.base_behaviors
    }

    /// Runs an incremental trial compile of `trial_text`.
    ///
    /// When `bytes_only` is `true`, skips rebuilding `iff_bytes` and `behaviors` if any dirty
    /// tree's encoded BHAV bytes differ from the base (returning [`IncrementalOutcome::DifferentBytes`]).
    pub(crate) fn try_compile(&self, trial_text: &str, bytes_only: bool) -> IncrementalOutcome {
        let Some(split) = split_single_object(trial_text) else {
            return IncrementalOutcome::Fallback;
        };
        if split.object_header != self.object_header || split.members.len() != self.members.len() {
            return IncrementalOutcome::Fallback;
        }

        // 1. Check preamble (`use std::...;` and module-level `extern mod` updates are handled
        // incrementally and memoized across trials; anything else falls back to full compile).
        let cached_preamble: Option<std::rc::Rc<CachedPreamble>> =
            if split.preamble != self.preamble {
                match self.resolve_preamble_cached(split.preamble) {
                    Some(p) => Some(p),
                    None => return IncrementalOutcome::Fallback,
                }
            } else {
                None
            };
        let mut extra_dirty_idents: BTreeSet<String> = BTreeSet::new();

        // 2. Diff members against base.
        let mut dirty_trees: BTreeSet<usize> = BTreeSet::new();
        if let Some(p) = &cached_preamble {
            dirty_trees.extend(p.preamble_dirty_trees.iter().copied());
        }
        let mut sig_changed_trees: Vec<(usize, TreeMemberDecl)> = Vec::new();
        let mut extern_mod_updates: Vec<ExternModDecl> = Vec::new();

        for (member_idx, (trial_m, base_m)) in
            split.members.iter().zip(self.members.iter()).enumerate()
        {
            if trial_m.slice == base_m.slice {
                continue;
            }
            match (trial_m.kind, base_m.kind) {
                (
                    SplitMemberKind::StandaloneBhav { sig_end },
                    SplitMemberKind::StandaloneBhav { .. },
                ) => {
                    let Some(&tree_idx) = self.member_to_tree.get(&member_idx) else {
                        return IncrementalOutcome::Fallback;
                    };
                    dirty_trees.insert(tree_idx);
                    if &trial_m.slice[..sig_end] != self.trees[tree_idx].sig_slice.as_str() {
                        let parsed = match parse_v2_object_members_at(
                            trial_m.slice,
                            trial_m.start_line,
                            trial_m.start_col,
                        ) {
                            Ok(ms) if ms.len() == 1 => ms.into_iter().next().expect("len 1"),
                            Ok(_) => return IncrementalOutcome::Fallback,
                            Err(e) => {
                                return IncrementalOutcome::V2Err {
                                    line: e.span.map(|s| s.line),
                                    message: e.message,
                                };
                            }
                        };
                        let ObjectMember::Tree(decl) = parsed else {
                            return IncrementalOutcome::Fallback;
                        };
                        let base_t = &self.trees[tree_idx];
                        // Pinned ID and chunk label must stay unchanged; variant trees fall back.
                        if decl.pinned_id != Some(base_t.id)
                            || self.captured.variant_tree_idents.contains(&base_t.ident)
                        {
                            return IncrementalOutcome::Fallback;
                        }
                        extra_dirty_idents.insert(base_t.ident.clone());
                        if decl.ident != base_t.ident {
                            extra_dirty_idents.insert(decl.ident.clone());
                        }
                        sig_changed_trees.push((tree_idx, decl));
                    }
                }
                (SplitMemberKind::ExternMod, SplitMemberKind::ExternMod) => {
                    let parsed = match parse_v2_object_members_at(
                        trial_m.slice,
                        trial_m.start_line,
                        trial_m.start_col,
                    ) {
                        Ok(ms) if ms.len() == 1 => ms.into_iter().next().expect("len 1"),
                        Ok(_) => return IncrementalOutcome::Fallback,
                        Err(e) => {
                            return IncrementalOutcome::V2Err {
                                line: e.span.map(|s| s.line),
                                message: e.message,
                            };
                        }
                    };
                    let ObjectMember::ExternMod(ext) = parsed else {
                        return IncrementalOutcome::Fallback;
                    };
                    if self
                        .member_extern_mod_names
                        .get(&member_idx)
                        .is_none_or(|base_name| base_name != &ext.name)
                    {
                        return IncrementalOutcome::Fallback;
                    }
                    let Some((_, old_ext)) = self.captured.local_extern_mods.get(&ext.name) else {
                        return IncrementalOutcome::Fallback;
                    };
                    if old_ext.library != ext.library {
                        return IncrementalOutcome::Fallback;
                    }
                    // Find changed/added/removed extern fn names to dirty only their callers.
                    collect_changed_extern_fn_names(old_ext, &ext, &mut extra_dirty_idents);
                    extern_mod_updates.push(ext);
                }
                _ => return IncrementalOutcome::Fallback,
            }
        }

        // Propagate caller/mentioning trees for any changed signatures, extern fns, or imports.
        if !extra_dirty_idents.is_empty() {
            // If any non-standalone member (init/main/interaction/functional) mentions a changed
            // tree or extern fn, fall back to full compile.
            for (member_idx, trial_m) in split.members.iter().enumerate() {
                if !matches!(trial_m.kind, SplitMemberKind::StandaloneBhav { .. })
                    && !matches!(trial_m.kind, SplitMemberKind::ExternMod)
                    && extra_dirty_idents
                        .iter()
                        .any(|id| slice_mentions_ident(trial_m.slice, id))
                {
                    return IncrementalOutcome::Fallback;
                }
                if let Some(&tree_idx) = self.member_to_tree.get(&member_idx)
                    && !dirty_trees.contains(&tree_idx)
                    && extra_dirty_idents
                        .iter()
                        .any(|id| slice_mentions_ident(trial_m.slice, id))
                {
                    dirty_trees.insert(tree_idx);
                }
            }
        }

        if dirty_trees.is_empty() && sig_changed_trees.is_empty() && extern_mod_updates.is_empty() {
            return IncrementalOutcome::SameAsBase;
        }
        // When `bytes_only == false` (full recompile for `Model::compile`), if many trees have
        // drifted from the cached base, fall back so `compile_full_unchecked` re-anchors the base
        // to the accumulated edits instead of re-compiling a growing dirty set on every trial.
        if !bytes_only && dirty_trees.len() > 24 && dirty_trees.len() * 3 >= self.trees.len() {
            return IncrementalOutcome::Fallback;
        }

        // 3. Reconstruct `ObjectEnv` with any updated `resolved`, `local_extern_mods`, `trees`.
        let resolved_ref = cached_preamble
            .as_ref()
            .map_or(&self.resolved, |p| &p.resolved);
        let all_enums = cached_preamble
            .as_ref()
            .map_or_else(|| self.captured.all_enums.clone(), |p| p.all_enums.clone());
        let all_bitflags = cached_preamble.as_ref().map_or_else(
            || self.captured.all_bitflags.clone(),
            |p| p.all_bitflags.clone(),
        );
        let mut local_extern_mods = self.captured.local_extern_mods.clone();
        for ext in extern_mod_updates {
            let owner = resolved_ref.module_id.clone();
            let mut merged_ext = ext;
            let mut merged_owner = owner;
            if let Some((scope_owner, scope_decl)) = resolved_ref
                .module_scopes
                .get(merged_owner.as_str())
                .and_then(|sc| sc.extern_mods.get(&merged_ext.name))
            {
                if scope_decl
                    .fns
                    .iter()
                    .any(crate::v2::loader::names_module_types)
                {
                    return IncrementalOutcome::Fallback;
                }
                match crate::v2::loader::merge_extern_mods(
                    &merged_owner,
                    &merged_ext,
                    scope_owner,
                    scope_decl,
                    merged_ext.span,
                ) {
                    Ok((o, d)) => {
                        merged_owner = o;
                        merged_ext = d;
                    }
                    Err(e) => {
                        return IncrementalOutcome::V2Err {
                            line: e.span.map(|s| s.line),
                            message: e.message,
                        };
                    }
                }
            }
            local_extern_mods.insert(merged_ext.name.clone(), (merged_owner, merged_ext));
        }

        let mut env = ObjectEnv {
            resolved: resolved_ref,
            name: self.captured.name.clone(),
            i16_params: self.captured.i16_params.clone(),
            i16_param_order: self.captured.i16_param_order.clone(),
            bool_params: self.captured.bool_params.clone(),
            states: self.captured.states.clone(),
            state_order: self.captured.state_order.clone(),
            sounds: self.captured.sounds.clone(),
            slots: self.captured.slots.clone(),
            strings: self.captured.strings.clone(),
            string_const_tables: self.captured.string_const_tables.clone(),
            dialog_strings: RefCell::new(self.captured.dialog_strings_final.clone()),
            inherit_calls: RefCell::default(),
            text_reads: self.captured.text_reads.clone(),
            text_reads_besides_me: self.captured.text_reads_besides_me.clone(),
            reads_global_34: self.captured.reads_global_34,
            saw_global_34: Cell::new(false),
            text_trees: self.captured.text_trees,
            saw_text_tree: Cell::new(false),
            copy_staging: self.captured.copy_staging,
            saw_layout_staging: Cell::new(false),
            saw_in_place: Cell::new(false),
            saw_keep_layout: Cell::new(false),
            self_attr_indices: RefCell::new(BTreeSet::new()),
            local_fns: self.captured.local_fns.clone(),
            local_enums: self.captured.local_enums.clone(),
            local_bitflags: self.captured.local_bitflags.clone(),
            all_enums,
            all_bitflags,
            object_schemas: self.captured.object_schemas.clone(),
            self_object_key: self.captured.self_object_key.clone(),
            local_extern_mods,
            local_extern_bcons: self.captured.local_extern_bcons.clone(),
            semi_global: self.captured.semi_global.clone(),
            local_consts: self.captured.local_consts.clone(),
            bcon_tables: self.captured.bcon_tables.clone(),
            trees: self.captured.trees.clone(),
            lifecycle_trees: self.captured.lifecycle_trees.clone(),
        };

        // Update `env.trees` signatures for any signature-changed standalone trees.
        let mut parsed_decls: BTreeMap<usize, TreeMemberDecl> = BTreeMap::new();
        for (tree_idx, decl) in sig_changed_trees {
            let base_t = &self.trees[tree_idx];
            if decl.ident != base_t.ident {
                env.trees.remove(&base_t.ident);
                if env.trees.contains_key(&decl.ident) {
                    return IncrementalOutcome::V2Err {
                        line: Some(decl.span.line),
                        message: format!("duplicate tree '{}'", decl.ident),
                    };
                }
            }
            let owned = OwnedTree {
                owner_module: base_t.owner_module.clone(),
                decl: decl.clone(),
            };
            let mut resolved_sig =
                match resolve_tree_sigs(&env, &[owned], &self.captured.member_modules) {
                    Ok(mut map) => match map.remove(&decl.ident) {
                        Some(s) => s,
                        None => return IncrementalOutcome::Fallback,
                    },
                    Err(e) => {
                        return IncrementalOutcome::V2Err {
                            line: e.span.map(|s| s.line),
                            message: e.message,
                        };
                    }
                };
            resolved_sig.id = base_t.id;
            env.trees.insert(decl.ident.clone(), resolved_sig);
            parsed_decls.insert(tree_idx, decl);
        }

        // 4. Parse, lower, and `.air`-compile ONLY `dirty_trees`.
        let mut dirty_compiled: BTreeMap<usize, (BhavChunk, Vec<u8>, TreeEmitFacts)> =
            BTreeMap::new();
        let mut dirty_sibling_calls: Vec<SiblingCall> = Vec::new();
        let mut any_frame_header_changed = false;

        for &tree_idx in &dirty_trees {
            let base_t = &self.trees[tree_idx];
            if base_t.facts.added_dialog_strings {
                return IncrementalOutcome::Fallback;
            }
            let decl = match parsed_decls.remove(&tree_idx) {
                Some(d) => d,
                None => {
                    let m = &split.members[base_t.member_idx];
                    let parsed =
                        match parse_v2_object_members_at(m.slice, m.start_line, m.start_col) {
                            Ok(ms) if ms.len() == 1 => ms.into_iter().next().expect("len 1"),
                            Ok(_) => return IncrementalOutcome::Fallback,
                            Err(e) => {
                                return IncrementalOutcome::V2Err {
                                    line: e.span.map(|s| s.line),
                                    message: e.message,
                                };
                            }
                        };
                    match parsed {
                        ObjectMember::Tree(d) => d,
                        _ => return IncrementalOutcome::Fallback,
                    }
                }
            };
            if decl.pinned_id != Some(base_t.id) {
                return IncrementalOutcome::Fallback;
            }
            let owned = OwnedTree {
                owner_module: base_t.owner_module.clone(),
                decl,
            };
            // Reset per-tree side-effect collectors and restore the exact dialog-string prefix
            // present immediately before `base_t` during the base lowering pass so an earlier
            // tree cannot silently hit a string interned by a later tree.
            env.saw_global_34.set(false);
            env.saw_layout_staging.set(false);
            env.saw_in_place.set(false);
            env.saw_keep_layout.set(false);
            env.saw_text_tree.set(false);
            *env.inherit_calls.borrow_mut() = InheritCallFacts::default();
            *env.dialog_strings.borrow_mut() = self
                .captured
                .dialog_strings_final
                .prefix(base_t.facts.dialog_len_before);
            let mut tree_air = String::new();
            if let Err(e) = emit_standalone_tree(&mut tree_air, &env, &owned) {
                return IncrementalOutcome::V2Err {
                    line: e.span.map(|s| s.line),
                    message: e.message,
                };
            }
            if env.dialog_strings.borrow().entries.len() != base_t.facts.dialog_len_before {
                return IncrementalOutcome::Fallback;
            }
            let facts = TreeEmitFacts {
                saw_global_34: env.saw_global_34.get(),
                saw_layout_staging: env.saw_layout_staging.get(),
                saw_in_place: env.saw_in_place.get(),
                saw_keep_layout: env.saw_keep_layout.get(),
                saw_text_tree: env.saw_text_tree.get(),
                dialog_len_before: base_t.facts.dialog_len_before,
                added_dialog_strings: false,
                inherit_calls: std::mem::take(&mut *env.inherit_calls.borrow_mut()),
            };
            let air_mod = match crate::parser::parse_module(&tree_air) {
                Ok(m) => m,
                Err(e) => {
                    return IncrementalOutcome::AirErr {
                        tree: Some(base_t.id),
                        message: e.message,
                    };
                }
            };
            if air_mod.items.len() != 1 {
                return IncrementalOutcome::Fallback;
            }
            let crate::ast::Item::Tree(tree_decl) = &air_mod.items[0] else {
                return IncrementalOutcome::Fallback;
            };
            if tree_decl.id != base_t.id || tree_decl.label != base_t.bhav.label {
                return IncrementalOutcome::Fallback;
            }
            let (bhav, calls) = match lower_single_tree_with_symbols(
                tree_decl,
                &self.air_symbols,
                &self.module_trees,
            ) {
                Ok(r) => r,
                Err(e) => {
                    return IncrementalOutcome::AirErr {
                        tree: Some(base_t.id),
                        message: e.message,
                    };
                }
            };
            if (bhav.format, bhav.args) != (base_t.bhav.format, base_t.bhav.args) {
                any_frame_header_changed = true;
            }
            let Ok(encoded_bhav) = encode_bhav(&bhav) else {
                return IncrementalOutcome::Fallback;
            };
            dirty_sibling_calls.extend(calls);
            dirty_compiled.insert(tree_idx, (bhav, encoded_bhav, facts));
        }

        // 5. Verify converged object-wide lowering flags still match `base`.
        let mut any_global_34 = self.captured.pre_tree_saw_global_34;
        let mut any_layout_staging = self.captured.pre_tree_saw_layout_staging;
        let mut any_in_place = self.captured.pre_tree_saw_in_place;
        let mut any_keep_layout = self.captured.pre_tree_saw_keep_layout;
        let mut any_text_tree = self.captured.pre_tree_saw_text_tree;
        for (tree_idx, base_t) in self.trees.iter().enumerate() {
            let f = dirty_compiled
                .get(&tree_idx)
                .map_or(&base_t.facts, |(_, _, f)| f);
            any_global_34 |= f.saw_global_34;
            any_layout_staging |= f.saw_layout_staging;
            any_in_place |= f.saw_in_place;
            any_keep_layout |= f.saw_keep_layout;
            any_text_tree |= f.saw_text_tree;
        }
        let copy_staging_matches = if self.captured.copy_staging {
            // When `copy_staging == true`, the converged pass never stages in place, so its own
            // `saw_layout_staging` / `saw_in_place` flags are false. Stay on the incremental path
            // only when pass 1 itself triggered `copy_staging = true` and untouched trees alone
            // still witness that trigger (guaranteeing a full compile also converges with
            // `copy_staging = true`).
            self.captured.pass1_staging.as_ref().is_some_and(|p1| {
                let mut u_layout = p1.pre_tree_saw_layout_staging;
                let mut u_in_place = p1.pre_tree_saw_in_place;
                let mut u_keep = p1.pre_tree_saw_keep_layout;
                for (tree_idx, &(ls, ip, kl)) in p1.per_tree.iter().enumerate() {
                    if !dirty_trees.contains(&tree_idx) {
                        u_layout |= ls;
                        u_in_place |= ip;
                        u_keep |= kl;
                    }
                }
                u_layout || (u_in_place && u_keep)
            })
        } else {
            let need_copy_staging = any_layout_staging || (any_in_place && any_keep_layout);
            !need_copy_staging
        };
        let need_text_trees = any_text_tree && mir::reads_a_word(&self.captured.text_reads);
        if any_global_34 != self.captured.reads_global_34
            || !copy_staging_matches
            || need_text_trees != self.captured.text_trees
        {
            return IncrementalOutcome::Fallback;
        }

        // 6. Verify cross-tree `context = inherit` call rules across all trees.
        let mut combined_inherit = self.captured.pre_tree_inherit_calls.clone();
        for (tree_idx, base_t) in self.trees.iter().enumerate() {
            let f = dirty_compiled
                .get(&tree_idx)
                .map_or(&base_t.facts, |(_, _, f)| f);
            merge_inherit_facts(&mut combined_inherit, &f.inherit_calls);
        }
        if let Err(e) = check_inherit_calls(&combined_inherit) {
            return IncrementalOutcome::V2Err {
                line: e.span.map(|s| s.line),
                message: e.message,
            };
        }

        // 7. Verify `.air` sibling-frame checks (`check_sibling_frames`).
        if !dirty_sibling_calls.is_empty() || any_frame_header_changed {
            let mut merged_behaviors = self.base_behaviors.clone();
            for (bhav, _, _) in dirty_compiled.values() {
                merged_behaviors.insert(bhav.id, bhav.clone());
            }
            if let Err(e) = check_sibling_frames(&dirty_sibling_calls, &merged_behaviors) {
                return IncrementalOutcome::AirErr {
                    tree: None,
                    message: e.message,
                };
            }
            if any_frame_header_changed {
                let dirty_id_set: BTreeSet<u16> =
                    dirty_compiled.values().map(|(b, _, _)| b.id).collect();
                let affected_base_calls: Vec<SiblingCall> = self
                    .base_sibling_calls
                    .iter()
                    .filter(|c| {
                        !dirty_id_set.contains(&c.caller) && dirty_id_set.contains(&c.callee)
                    })
                    .cloned()
                    .collect();
                if let Err(e) = check_sibling_frames(&affected_base_calls, &merged_behaviors) {
                    return IncrementalOutcome::AirErr {
                        tree: None,
                        message: e.message,
                    };
                }
            }
        }

        // 8. Compare dirty BHAV bytes against `base`.
        let all_same_bytes = dirty_compiled.iter().all(|(&tree_idx, (bhav, bytes, _))| {
            let base_t = &self.trees[tree_idx];
            bhav.label == base_t.bhav.label && *bytes == base_t.encoded_bhav
        });
        if all_same_bytes {
            return IncrementalOutcome::SameAsBase;
        }
        if bytes_only {
            return IncrementalOutcome::DifferentBytes;
        }

        // 9. Splice dirty BHAV chunks into cached chunk list and re-encode IFF (zero sprites/WAVs).
        let mut behaviors = self.base_behaviors.clone();
        let mut chunks = self.base_chunks.clone();
        let mut dirty_ids = Vec::with_capacity(dirty_compiled.len());
        for (bhav, bytes, _) in dirty_compiled.into_values() {
            let id = bhav.id;
            let Some(&chunk_idx) = self.bhav_chunk_index.get(&id) else {
                return IncrementalOutcome::Fallback;
            };
            chunks[chunk_idx] = ChunkData {
                tag: *b"BHAV",
                id,
                flags: IFF_CONVERTED_FLAG,
                label: bhav.label.clone(),
                data: bytes,
            };
            behaviors.insert(id, bhav);
            dirty_ids.push(id);
        }
        let Ok(iff_bytes) = encode_iff_with_rsmp(&chunks) else {
            return IncrementalOutcome::Fallback;
        };
        IncrementalOutcome::Recompiled {
            iff_bytes,
            behaviors,
            dirty_ids,
        }
    }
}

#[derive(Debug)]
pub(crate) enum IncrementalBuildErr {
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

fn abi_params_equal(a: &[crate::v2::ast::AbiParam], b: &[crate::v2::ast::AbiParam]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.name == y.name && x.ty == y.ty && x.slot == y.slot)
}

fn extern_bcon_equal(a: &ExternBconDecl, b: &ExternBconDecl) -> bool {
    a.is_pub == b.is_pub
        && a.name == b.name
        && a.entries.len() == b.entries.len()
        && a.entries
            .iter()
            .zip(&b.entries)
            .all(|(x, y)| x.name == y.name && x.address == y.address)
}

fn extern_mod_equal(a: &ExternModDecl, b: &ExternModDecl) -> bool {
    if a.library != b.library || a.fns.len() != b.fns.len() {
        return false;
    }
    a.fns.iter().zip(&b.fns).all(|(x, y)| {
        x.id == y.id
            && x.name == y.name
            && abi_params_equal(&x.params, &y.params)
            && x.ret == y.ret
            && x.frame == y.frame
    })
}

fn collect_changed_extern_fn_names(
    old_ext: &ExternModDecl,
    new_ext: &ExternModDecl,
    out: &mut BTreeSet<String>,
) {
    let mut old_by_name: BTreeMap<&str, &crate::v2::ast::ExternFnDecl> = BTreeMap::new();
    for f in &old_ext.fns {
        old_by_name.insert(f.name.as_str(), f);
    }
    let mut new_names = BTreeSet::new();
    for f in &new_ext.fns {
        new_names.insert(f.name.as_str());
        let unchanged = old_by_name.get(f.name.as_str()).is_some_and(|of| {
            of.id == f.id
                && abi_params_equal(&of.params, &f.params)
                && of.ret == f.ret
                && of.frame == f.frame
        });
        if !unchanged {
            out.insert(f.name.clone());
        }
    }
    for name in old_by_name.keys() {
        if !new_names.contains(name) {
            out.insert((*name).to_owned());
        }
    }
}

/// Conservative whole-identifier occurrence check inside `slice`.
fn slice_mentions_ident(slice: &str, ident: &str) -> bool {
    if ident.is_empty() {
        return false;
    }
    let bytes = slice.as_bytes();
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut from = 0;
    while let Some(rel) = slice[from..].find(ident) {
        let start = from + rel;
        let end = start + ident.len();
        let before_ok = start == 0 || !is_id(bytes[start - 1]);
        let after_ok = end == bytes.len() || !is_id(bytes[end]);
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

/// Fast byte-level scanner splitting a single template-free `object "..." { ... }` v2 file into
/// `(preamble, object_header, members)` without lexing or parsing unchanged tree bodies.
struct Scanner<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    line: usize,
    col: usize,
}

impl<'a> Scanner<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            line: 1,
            col: 1,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        if b == b'\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(b)
    }

    fn skip_ws_and_comments(&mut self) -> bool {
        loop {
            while let Some(b) = self.peek() {
                if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                    self.bump();
                } else {
                    break;
                }
            }
            if self.bytes[self.pos..].starts_with(b"//") {
                while let Some(b) = self.bump() {
                    if b == b'\n' {
                        break;
                    }
                }
                continue;
            }
            if self.bytes[self.pos..].starts_with(b"/*") {
                self.bump();
                self.bump();
                let mut depth = 1usize;
                while depth > 0 {
                    if self.bytes[self.pos..].starts_with(b"/*") {
                        self.bump();
                        self.bump();
                        depth += 1;
                    } else if self.bytes[self.pos..].starts_with(b"*/") {
                        self.bump();
                        self.bump();
                        depth -= 1;
                    } else if self.bump().is_none() {
                        return false;
                    }
                }
                continue;
            }
            break;
        }
        true
    }

    fn skip_string(&mut self) -> bool {
        if self.bump() != Some(b'"') {
            return false;
        }
        while let Some(b) = self.bump() {
            if b == b'\\' {
                if self.bump().is_none() {
                    return false;
                }
            } else if b == b'"' {
                return true;
            }
        }
        false
    }

    /// Skips a `raw { ... }` block using `.air` comment/string rules (matching `v2/lexer.rs`).
    fn skip_raw_block(&mut self) -> bool {
        if self.bump() != Some(b'{') {
            return false;
        }
        let mut depth = 1usize;
        while depth > 0 {
            let Some(b) = self.peek() else {
                return false;
            };
            if b == b'"' {
                if !self.skip_string() {
                    return false;
                }
                continue;
            }
            if b == b'#' || self.bytes[self.pos..].starts_with(b"//") {
                while let Some(c) = self.bump() {
                    if c == b'\n' {
                        break;
                    }
                }
                continue;
            }
            if self.bytes[self.pos..].starts_with(b"/*") {
                self.bump();
                self.bump();
                while !self.bytes[self.pos..].starts_with(b"*/") {
                    if self.bump().is_none() {
                        return false;
                    }
                }
                self.bump();
                self.bump();
                continue;
            }
            self.bump();
            if b == b'{' {
                depth += 1;
            } else if b == b'}' {
                depth -= 1;
            }
        }
        true
    }

    fn read_ident(&mut self) -> Option<&'a str> {
        let start = self.pos;
        let first = self.peek()?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.bump();
            } else {
                break;
            }
        }
        Some(&self.src[start..self.pos])
    }

    /// Skips a balanced `[...]`, `(...)`, or `{...}` group starting at its opening delimiter.
    fn skip_balanced(&mut self, open: u8, close: u8) -> bool {
        if self.bump() != Some(open) {
            return false;
        }
        let mut depth = 1usize;
        while depth > 0 {
            if !self.skip_ws_and_comments() {
                return false;
            }
            let Some(b) = self.peek() else {
                return false;
            };
            if b == b'"' {
                if !self.skip_string() {
                    return false;
                }
                continue;
            }
            if b == b'\'' {
                // Label `'ident` (not a char literal).
                self.bump();
                while let Some(c) = self.peek() {
                    if c.is_ascii_alphanumeric() || c == b'_' {
                        self.bump();
                    } else {
                        break;
                    }
                }
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'_' {
                if let Some(ident) = self.read_ident()
                    && ident == "raw"
                {
                    let saved = (self.pos, self.line, self.col);
                    if self.skip_ws_and_comments() && self.peek() == Some(b'{') {
                        if !self.skip_raw_block() {
                            return false;
                        }
                        continue;
                    }
                    (self.pos, self.line, self.col) = saved;
                }
                continue;
            }
            self.bump();
            if b == open {
                depth += 1;
            } else if b == close {
                depth -= 1;
            }
        }
        true
    }
}

fn split_single_object(source: &str) -> Option<SplitObject<'_>> {
    let mut sc = Scanner::new(source);
    // Walk top-level items until we find `object`.
    let obj_start = loop {
        if !sc.skip_ws_and_comments() {
            return None;
        }
        sc.peek()?;
        let item_start = sc.pos;
        // Skip leading attributes on top-level items.
        let mut has_attrs = false;
        while sc.bytes[sc.pos..].starts_with(b"#[") {
            has_attrs = true;
            sc.bump();
            if !sc.skip_balanced(b'[', b']') {
                return None;
            }
            if !sc.skip_ws_and_comments() {
                return None;
            }
        }
        let kw = sc.read_ident()?;
        if kw == "object" && !has_attrs {
            break item_start;
        }
        // Skip this top-level item up to its terminating `;` or `{ ... }` at depth 0.
        // Note: `use std::engine::{A, B};` has a braced group followed by `;`, so `use` items
        // always terminate at `;`, never at `}`.
        let ends_at_semi_only = kw == "use" || kw == "const";
        loop {
            if !sc.skip_ws_and_comments() {
                return None;
            }
            let b = sc.peek()?;
            match b {
                b';' => {
                    sc.bump();
                    break;
                }
                b'{' => {
                    if !sc.skip_balanced(b'{', b'}') {
                        return None;
                    }
                    if !ends_at_semi_only {
                        break;
                    }
                }
                b'(' => {
                    if !sc.skip_balanced(b'(', b')') {
                        return None;
                    }
                }
                b'[' => {
                    if !sc.skip_balanced(b'[', b']') {
                        return None;
                    }
                }
                b'"' => {
                    if !sc.skip_string() {
                        return None;
                    }
                }
                _ => {
                    sc.bump();
                }
            }
        }
    };

    // Parse object header: `"Name" {` (bail if `from Template` is present).
    if !sc.skip_ws_and_comments() || sc.peek() != Some(b'"') || !sc.skip_string() {
        return None;
    }
    if !sc.skip_ws_and_comments() || sc.peek() != Some(b'{') {
        return None;
    }
    let body_open = sc.pos;
    sc.bump(); // consume `{`

    let mut members = Vec::new();
    loop {
        if !sc.skip_ws_and_comments() {
            return None;
        }
        if sc.peek()? == b'}' {
            sc.bump();
            break;
        }
        let m_start = sc.pos;
        let start_line = sc.line;
        let start_col = sc.col;

        // Scan leading attributes, noting whether `#[bhav...]` or `#[bcon...]` appears.
        let mut has_bhav_attr = false;
        let mut has_bcon_attr = false;
        while sc.bytes[sc.pos..].starts_with(b"#[") {
            let attr_start = sc.pos;
            sc.bump();
            if !sc.skip_balanced(b'[', b']') {
                return None;
            }
            let attr_text = &source[attr_start + 2..sc.pos.saturating_sub(1)].trim_start();
            if attr_text.starts_with("bhav")
                && attr_text
                    .as_bytes()
                    .get(4)
                    .is_none_or(|&b| !(b.is_ascii_alphanumeric() || b == b'_'))
            {
                has_bhav_attr = true;
            }
            if attr_text.starts_with("bcon")
                && attr_text
                    .as_bytes()
                    .get(4)
                    .is_none_or(|&b| !(b.is_ascii_alphanumeric() || b == b'_'))
            {
                has_bcon_attr = true;
            }
            if !sc.skip_ws_and_comments() {
                return None;
            }
        }

        let kw1 = sc.read_ident()?;
        let is_pub = kw1 == "pub";
        let kw = if is_pub {
            if !sc.skip_ws_and_comments() {
                return None;
            }
            sc.read_ident()?
        } else {
            kw1
        };

        let is_extern_mod = if kw == "extern" && !has_bcon_attr {
            let saved = (sc.pos, sc.line, sc.col);
            let mut ok = sc.skip_ws_and_comments();
            if ok && sc.peek() == Some(b'"') {
                ok = sc.skip_string() && sc.skip_ws_and_comments();
            }
            ok = ok && sc.read_ident() == Some("mod");
            (sc.pos, sc.line, sc.col) = saved;
            ok
        } else {
            false
        };
        let is_standalone_bhav = has_bhav_attr && kw == "fn" && !is_pub;

        // Scan forward to member terminator: `;` or matching `{ ... }` at depth 0.
        let mut sig_end: Option<usize> = None;
        loop {
            if !sc.skip_ws_and_comments() {
                return None;
            }
            let b = sc.peek()?;
            match b {
                b';' => {
                    sc.bump();
                    break;
                }
                b'{' => {
                    if is_standalone_bhav && sig_end.is_none() {
                        sig_end = Some(sc.pos - m_start);
                    }
                    if !sc.skip_balanced(b'{', b'}') {
                        return None;
                    }
                    // Handle optional `dead_nodes { ... }` footer after a standalone `#[bhav] fn`
                    // or `impl` block (actually `dead_nodes` is inside `#[bhav]` fn after `}`!).
                    let saved = (sc.pos, sc.line, sc.col);
                    if sc.skip_ws_and_comments()
                        && sc.read_ident() == Some("dead_nodes")
                        && sc.skip_ws_and_comments()
                        && sc.peek() == Some(b'{')
                    {
                        if !sc.skip_balanced(b'{', b'}') {
                            return None;
                        }
                    } else {
                        (sc.pos, sc.line, sc.col) = saved;
                    }
                    // Handle optional trailing `;` after `const ... = { ... };` (not typical in
                    // object members, but safe).
                    let saved2 = (sc.pos, sc.line, sc.col);
                    if sc.skip_ws_and_comments() && sc.peek() == Some(b';') {
                        sc.bump();
                    } else {
                        (sc.pos, sc.line, sc.col) = saved2;
                    }
                    break;
                }
                b'(' => {
                    if !sc.skip_balanced(b'(', b')') {
                        return None;
                    }
                }
                b'[' => {
                    if !sc.skip_balanced(b'[', b']') {
                        return None;
                    }
                }
                b'"' => {
                    if !sc.skip_string() {
                        return None;
                    }
                }
                _ => {
                    sc.bump();
                }
            }
        }
        let kind = if is_standalone_bhav {
            let sig_end = sig_end?;
            SplitMemberKind::StandaloneBhav { sig_end }
        } else if is_extern_mod {
            SplitMemberKind::ExternMod
        } else {
            SplitMemberKind::Other
        };
        members.push(SplitMember {
            slice: &source[m_start..sc.pos],
            start_line,
            start_col,
            kind,
        });
    }

    // Must have no trailing items after the single `object { ... }`.
    if !sc.skip_ws_and_comments() || sc.peek().is_some() {
        return None;
    }

    Some(SplitObject {
        preamble: &source[..obj_start],
        object_header: &source[obj_start..body_open],
        members,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v2::{compile_expanded_v2_object, expand_v2_source_to_objects};

    fn compile_v2_object_source(
        name: &str,
        source: &str,
        _pack: Option<&std::path::Path>,
    ) -> Result<CompiledObject> {
        let mut objs = expand_v2_source_to_objects(name, source, &PackResolverConfig::default())?;
        assert_eq!(objs.len(), 1);
        compile_expanded_v2_object(objs.remove(0))
    }

    fn base_source() -> String {
        r#"extern mod globals {
    #[id(256)]
    fn ping(#[temp(0)] a: i16);
}

#[bcon]
extern mod lib_consts {
    #[addr(4096)]
    const BASE_VAL: i16;
}

object "TestLamp" {
    guid: 0x0010_0001;
    #[slot(0)] state level: i16;

    #[bcon(id = 4096, label = "Tuning")]
    mod Tuning {
        const step: i16 = 5;
    }

    #[bhav(id = 4096, args = 0, locals = 1, format = 0x8002, revision = 0)]
    fn helper(&mut self) {
        let x: i16 = 1;
        self.level = x;
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn caller(&mut self) {
        self.helper();
        return;
    }

    #[bhav(id = 4098, args = 0, locals = 1, format = 0x8002, revision = 0)]
    fn unrelated(&mut self) {
        const LOCAL_STEP = if self.level == 0 { 5 } else { 6 };
        raw {
            local[0] := const[4096];
        }
        self.level = LOCAL_STEP;
        return;
    }
}
"#
        .to_owned()
    }

    #[test]
    fn incremental_body_edit_matches_full_compile_and_only_dirties_changed_tree() {
        let base_src = base_source();
        let built =
            IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
        let base = built.base.expect("incremental base built");

        // 1. Identical text -> SameAsBase.
        assert!(matches!(
            base.try_compile(&base_src, true),
            IncrementalOutcome::SameAsBase
        ));

        // 2. Edit body of `helper` (4096) only.
        let edited = base_src.replace("let x: i16 = 1;", "let x: i16 = 2;");
        let full = compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
        assert!(matches!(
            base.try_compile(&edited, true),
            IncrementalOutcome::DifferentBytes
        ));
        match base.try_compile(&edited, false) {
            IncrementalOutcome::Recompiled {
                iff_bytes,
                behaviors,
                dirty_ids,
            } => {
                assert_eq!(dirty_ids, vec![4096]);
                assert_eq!(iff_bytes, full.iff_bytes);
                assert_eq!(behaviors.len(), full.behaviors.len());
                for (id, bhav) in &behaviors {
                    assert_eq!(
                        encode_bhav(bhav).expect("encode inc"),
                        encode_bhav(&full.behaviors[id]).expect("encode full")
                    );
                }
            }
            _ => panic!("expected IncrementalOutcome::Recompiled"),
        }

        // 3. Edit tree with block `const` and `raw { ... const[4096] ... }` -> must NOT fall back.
        let edited_raw2 = base_src.replace("local[0] := const[4096];", "temp[0] := const[4096];");
        let full_raw2 =
            compile_v2_object_source("test.antics", &edited_raw2, None).expect("full raw2");
        match base.try_compile(&edited_raw2, false) {
            IncrementalOutcome::Recompiled {
                iff_bytes,
                dirty_ids,
                ..
            } => {
                assert_eq!(dirty_ids, vec![4098]);
                assert_eq!(iff_bytes, full_raw2.iff_bytes);
            }
            _ => panic!("expected incremental compile for tree containing raw `const` operand"),
        }
    }

    #[test]
    fn incremental_preamble_use_addition_caches_and_matches_full_compile() {
        let base_src = base_source();
        let built =
            IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
        let base = built.base.expect("incremental base built");

        // Adding a `use std::flags::ObjectFlags;` shifts every `extern mod` / `#[bcon]` down
        // by 1 line (changing Span.line); incremental compile must ignore Span differences and
        // memoize the preamble resolution.
        let with_use = format!("use std::flags::ObjectFlags;\n{base_src}");
        assert!(matches!(
            base.try_compile(&with_use, true),
            IncrementalOutcome::SameAsBase
        ));
        assert_eq!(base.preamble_cache.borrow().len(), 1);

        let with_use_and_edit = with_use.replace("let x: i16 = 1;", "let x: i16 = 3;");
        let full = compile_v2_object_source("test.antics", &with_use_and_edit, None)
            .expect("full compiles");
        match base.try_compile(&with_use_and_edit, false) {
            IncrementalOutcome::Recompiled {
                iff_bytes,
                dirty_ids,
                ..
            } => {
                assert_eq!(dirty_ids, vec![4096]);
                assert_eq!(iff_bytes, full.iff_bytes);
            }
            _ => panic!("expected incremental compile with cached preamble"),
        }
        assert_eq!(
            base.preamble_cache.borrow().len(),
            1,
            "identical modified preamble must hit preamble_cache"
        );
    }

    #[test]
    fn incremental_signature_change_dirties_callee_and_caller_and_matches_full() {
        // Without a `raw` keep-layout tree, `copy_staging` stays false when `caller` stages
        // `self.helper(k)` in place; changing `#[temp(0)]` -> `#[temp(1)]` dirties both `helper`
        // and `caller` and takes the incremental fast path.
        let base_src = base_source()
            .replace(
                "#[bhav(id = 4096, args = 0, locals = 1, format = 0x8002, revision = 0)]\n    fn helper(&mut self) {\n        let x: i16 = 1;\n        self.level = x;\n        return;\n    }",
                "#[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]\n    fn helper(&mut self, #[temp(0)] v: i16) {\n        self.level = v;\n        return;\n    }",
            )
            .replace(
                "#[bhav(id = 4097, args = 0, locals = 0, format = 0x8002, revision = 0)]\n    fn caller(&mut self) {\n        self.helper();",
                "#[bhav(id = 4097, args = 0, locals = 1, format = 0x8002, revision = 0)]\n    fn caller(&mut self) {\n        let k: i16 = 7;\n        self.helper(k);",
            )
            .replace("        raw {\n            local[0] := const[4096];\n        }\n", "");
        let built =
            IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
        let base = built.base.expect("incremental base built");
        assert!(!base.captured.copy_staging);

        let edited = base_src.replace(
            "fn helper(&mut self, #[temp(0)] v: i16)",
            "fn helper(&mut self, #[temp(1)] v: i16)",
        );
        let full = compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
        match base.try_compile(&edited, false) {
            IncrementalOutcome::Recompiled {
                iff_bytes,
                behaviors,
                mut dirty_ids,
            } => {
                dirty_ids.sort_unstable();
                assert_eq!(dirty_ids, vec![4096, 4097]);
                assert_eq!(iff_bytes, full.iff_bytes);
                assert_eq!(behaviors.len(), full.behaviors.len());
                for (id, bhav) in &behaviors {
                    assert_eq!(
                        encode_bhav(bhav).expect("encode inc"),
                        encode_bhav(&full.behaviors[id]).expect("encode full")
                    );
                }
            }
            IncrementalOutcome::SameAsBase => panic!("got SameAsBase"),
            IncrementalOutcome::DifferentBytes => panic!("got DifferentBytes"),
            IncrementalOutcome::V2Err { line, message } => {
                panic!("got V2Err({line:?}, {message})")
            }
            IncrementalOutcome::AirErr { tree, message } => {
                panic!("got AirErr({tree:?}, {message})")
            }
            IncrementalOutcome::Fallback => panic!("got Fallback"),
        }
    }

    #[test]
    fn incremental_copy_staging_witness_handles_untouched_and_dirty_witnesses() {
        // `witness` stages `self.sink(7)` in place alongside a `raw` keep-layout block,
        // triggering `copy_staging = true` on pass 1. Editing an unrelated tree (`other`) keeps
        // `witness` untouched and stays on the incremental fast path; editing `witness` itself
        // dirties the sole witness and must fall back conservatively.
        let src = r#"object "CopyStageObj" {
    guid: 0x0011_2244;
    #[slot(0)] state level: i16;

    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn sink(&mut self, #[temp(0)] v: i16) {
        self.level = v;
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 1, format = 0x8002, revision = 0)]
    fn witness(&mut self) {
        self.sink(7);
        raw {
            local[0] := 1;
        }
        return;
    }

    #[bhav(id = 4098, args = 0, locals = 1, format = 0x8002, revision = 0)]
    fn other(&mut self) {
        let x: i16 = 1;
        self.level = x;
        return;
    }
}
"#;
        let built =
            IncrementalV2Base::build_with_compile("test.antics", src).expect("base compiles");
        let base = built.base.expect("incremental base built");
        assert!(base.captured.copy_staging);
        assert!(base.captured.pass1_staging.is_some());

        // Editing `other` leaves `witness` untouched -> incremental fast path matches full compile.
        let edit_other = src.replace("let x: i16 = 1;", "let x: i16 = 2;");
        let full =
            compile_v2_object_source("test.antics", &edit_other, None).expect("full compiles");
        match base.try_compile(&edit_other, false) {
            IncrementalOutcome::Recompiled {
                iff_bytes,
                dirty_ids,
                ..
            } => {
                assert_eq!(dirty_ids, vec![4098]);
                assert_eq!(iff_bytes, full.iff_bytes);
            }
            _ => panic!("expected incremental recompile when copy_staging witness is untouched"),
        }

        // Editing `witness` dirties the sole copy_staging witness -> must fall back conservatively.
        let edit_witness = src.replace("self.sink(7);", "self.sink(8);");
        assert!(matches!(
            base.try_compile(&edit_witness, false),
            IncrementalOutcome::Fallback
        ));
    }

    #[test]
    fn incremental_reports_exact_v2_error_line_and_falls_back_on_object_flag_flip() {
        let base_src = base_source();
        let built =
            IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
        let base = built.base.expect("incremental base built");

        // Error in dirty tree reports exact line matching full compile.
        let bad = base_src.replace("self.level = x;", "self.no_such_state = x;");
        let full_err = compile_v2_object_source("test.antics", &bad, None)
            .expect_err("full compile must fail");
        match base.try_compile(&bad, false) {
            IncrementalOutcome::V2Err { line, .. } => {
                assert_eq!(line, full_err.span.map(|s| s.line));
            }
            _ => panic!("expected V2Err"),
        }

        // Introducing a `global[34]` read flips `reads_global_34` object-wide -> must fall back.
        let flip = base_src.replace("let x: i16 = 1;", "let x: i16 = global[34];");
        assert!(matches!(
            base.try_compile(&flip, false),
            IncrementalOutcome::Fallback
        ));
    }

    #[test]
    fn incremental_dialog_intern_order_falls_back_when_early_tree_interns_later_string() {
        // Early tree uses slot 2 by index; later tree interns "alpha" (1) then "beta" (2).
        // Editing the early tree to intern "beta" must fall back instead of falsely hitting
        // slot 2 from the final dialog table.
        let src = r#"object "DialogOrderObj" {
    guid: 0x0011_2255;

    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn early(&mut self) {
        Dialog::new().message(2).show();
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn late(&mut self) {
        Dialog::new().message("alpha").show();
        Dialog::new().message("beta").show();
        return;
    }
}
"#;
        let built =
            IncrementalV2Base::build_with_compile("test.antics", src).expect("base compiles");
        let base = built.base.expect("incremental base built");

        let edited = src.replace(".message(2)", ".message(\"beta\")");
        let full = compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
        assert_ne!(
            full.iff_bytes, built.compiled.iff_bytes,
            "full compile changes string order and BHAV bytes"
        );
        assert!(matches!(
            base.try_compile(&edited, true),
            IncrementalOutcome::Fallback
        ));
        assert!(matches!(
            base.try_compile(&edited, false),
            IncrementalOutcome::Fallback
        ));
    }

    #[test]
    fn incremental_extern_mod_rename_and_object_name_collision_fall_back() {
        // 1. Renaming the second empty object-scoped extern mod to the first's name must fall back
        //    so full compilation catches the duplicate binding.
        let src = r#"object "ExtCollisionObj" {
    guid: 0x0011_2266;
    extern mod first_ext {}
    extern mod second_ext {}

    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn noop(&mut self) {
        return;
    }
}
"#;
        let built =
            IncrementalV2Base::build_with_compile("test.antics", src).expect("base compiles");
        let base = built.base.expect("incremental base built");

        let dup_local = src.replace("extern mod second_ext {}", "extern mod first_ext {}");
        assert!(compile_v2_object_source("test.antics", &dup_local, None).is_err());
        assert!(matches!(
            base.try_compile(&dup_local, true),
            IncrementalOutcome::Fallback
        ));

        // 2. Adding a top-level extern mod named after the object's derived type must fall back
        //    so full compilation catches the duplicate top-level item.
        let top_collision = format!("extern mod ExtCollisionObj {{}}\n{src}");
        assert!(compile_v2_object_source("test.antics", &top_collision, None).is_err());
        assert!(matches!(
            base.try_compile(&top_collision, true),
            IncrementalOutcome::Fallback
        ));
    }

    #[test]
    fn incremental_sibling_frame_check_drops_calls_from_dirty_caller() {
        // Start with a `share_tails` caller passing 4 inline args to a 4-arg callee.
        // In one trial, widen the callee to 5 args and switch the caller to pass temps.
        // Both versions compile cleanly; incremental must not reject using the stale cached call.
        let src = r#"object "SiblingFrameObj" {
    guid: 0x0011_2277;
    #[slot(0)] state level: i16;

    #[bhav(id = 4096, args = 4, locals = 0, format = 0x8002, revision = 0)]
    fn callee(&mut self, a: i16, b: i16, c: i16, d: i16) {
        self.level = a;
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 0, format = 0x8002, revision = 0, share_tails)]
    fn caller(&mut self) {
        raw {
            call 4096(1, 2, 3, 4);
        }
        return;
    }
}
"#;
        let built =
            IncrementalV2Base::build_with_compile("test.antics", src).expect("base compiles");
        let base = built.base.expect("incremental base built");

        let edited = src
            .replace(
                "#[bhav(id = 4096, args = 4, locals = 0, format = 0x8002, revision = 0)]\n    fn callee(&mut self, a: i16, b: i16, c: i16, d: i16)",
                "#[bhav(id = 4096, args = 5, locals = 0, format = 0x8002, revision = 0)]\n    fn callee(&mut self, a: i16, b: i16, c: i16, d: i16, e: i16)",
            )
            .replace("call 4096(1, 2, 3, 4);", "call 4096(temps);");
        let full = compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
        match base.try_compile(&edited, false) {
            IncrementalOutcome::Recompiled { iff_bytes, .. } => {
                assert_eq!(iff_bytes, full.iff_bytes);
            }
            other => panic!(
                "expected Recompiled, got unexpected outcome ({})",
                match other {
                    IncrementalOutcome::SameAsBase => "SameAsBase".to_owned(),
                    IncrementalOutcome::DifferentBytes => "DifferentBytes".to_owned(),
                    IncrementalOutcome::Fallback => "Fallback".to_owned(),
                    IncrementalOutcome::V2Err { message, .. } => message,
                    IncrementalOutcome::AirErr { message, .. } => message,
                    IncrementalOutcome::Recompiled { .. } => unreachable!(),
                }
            ),
        }
    }

    #[test]
    fn incremental_rejects_form_feed_trailing_whitespace() {
        let base_src = base_source();
        let built =
            IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
        let base = built.base.expect("incremental base built");

        let with_ff = format!("{base_src}\x0c");
        assert!(compile_v2_object_source("test.antics", &with_ff, None).is_err());
        assert!(!matches!(
            base.try_compile(&with_ff, true),
            IncrementalOutcome::SameAsBase | IncrementalOutcome::Recompiled { .. }
        ));
    }
}
