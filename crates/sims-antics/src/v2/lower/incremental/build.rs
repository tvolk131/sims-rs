//! Building the base: full compiles, assembly and the cached preamble.

use super::*;

/// How many builds [`BUILD_MEMO`] keeps.
const BUILD_MEMO_LEN: usize = 4;

/// One kept build: the file name, its text, the thread's modes it was built under
/// ([`crate::v2::thread_modes`]) and the result.
type MemoBuild = (
    String,
    String,
    crate::v2::ThreadModes,
    std::result::Result<IncrementalBuilt, IncrementalBuildErr>,
);

thread_local! {
    /// This thread's last [`BUILD_MEMO_LEN`] builds, oldest first. A build reads only its
    /// file name, text and the thread's modes, so a kept one is that text's build for good.
    static BUILD_MEMO: RefCell<std::collections::VecDeque<MemoBuild>> =
        const { RefCell::new(std::collections::VecDeque::new()) };
}

impl IncrementalV2Base {
    /// Builds an incremental base alongside the full compiled object from `base_text`.
    /// `base` is `Some` when `base_text` is a single template-free object suitable for
    /// incremental trials.
    ///
    /// The last few builds of this thread are kept (`BUILD_MEMO`): the lifter and its
    /// linter often build a text just built (a lint run starts with a build of the text the
    /// pass before it built).
    pub fn build_with_compile(
        source_name: &str,
        base_text: &str,
    ) -> std::result::Result<IncrementalBuilt, IncrementalBuildErr> {
        let modes = crate::v2::thread_modes();
        let hit = BUILD_MEMO.with_borrow(|memo| {
            memo.iter()
                .find(|(name, text, m, _)| name == source_name && text == base_text && *m == modes)
                .map(|(.., built)| built.clone())
        });
        if let Some(built) = hit {
            return built;
        }
        let built = Self::build_with_compile_uncached(source_name, base_text);
        BUILD_MEMO.with_borrow_mut(|memo| {
            if memo.len() == BUILD_MEMO_LEN {
                memo.pop_front();
            }
            memo.push_back((
                source_name.to_owned(),
                base_text.to_owned(),
                modes,
                built.clone(),
            ));
        });
        built
    }

    fn build_with_compile_uncached(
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
        let air = expanded.air.clone();
        let self_attr_indices = expanded.self_attr_indices.clone();
        let quiet_negations = expanded.quiet_negations.clone();
        let context_needs = expanded.context_needs.clone();
        let (compiled, air_symbols, module_trees, base_sibling_calls) =
            crate::v2::compile_expanded_v2_object_with_symbols(expanded).map_err(|e| {
                IncrementalBuildErr::Air {
                    air_source: air.text(),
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
            air,
            self_attr_indices,
            quiet_negations,
            context_needs,
            base: base.map(std::rc::Rc::new),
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
                let parsed =
                    parse_v2_object_members_at(m.slice, m.start_line, m.start_col).ok()??;
                if parsed.len() != 1 {
                    return None;
                }
                let ObjectMember::ExternMod(ext) = parsed.into_iter().next()? else {
                    return None;
                };
                member_extern_mod_names.insert(member_idx, ext.name);
            }
        }
        // A hook a trial may relower: the object's one block for its tree (no template's),
        // written into the IFF, with no `dead_nodes` footer and no dialog string of its own.
        let hook_encoded = captured
            .hooks
            .iter()
            .map(|h| {
                let relowerable = h.tree.write
                    && h.blocks.len() == 1
                    && h.blocks[0].owner_module == resolved.module_id
                    && !h.facts.added_dialog_strings
                    && bhav_chunk_index.contains_key(&h.tree.id);
                relowerable
                    .then(|| encode_bhav(compiled.behaviors.get(&h.tree.id)?).ok())
                    .flatten()
            })
            .collect();
        let header_hooks = split.hooks.map(|hooks| {
            hooks
                .into_iter()
                .map(|h| OwnedSplitHook {
                    name: h.name.to_owned(),
                    offset: h.offset,
                    slice: h.slice.to_owned(),
                    sig_end: h.sig_end,
                })
                .collect()
        });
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
            modes: crate::v2::thread_modes(),
            cursor_params: crate::v2::cursor::params_in_source(
                base_text,
                &resolved.imported_moving_fns,
                &resolved.imported_extern_slots,
            ),
            preamble: split.preamble.to_owned(),
            object_header: split.object_header.to_owned(),
            header_hooks,
            hook_encoded,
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
    pub(super) fn resolve_preamble_cached(
        &self,
        preamble: &str,
    ) -> Option<std::rc::Rc<CachedPreamble>> {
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
        let parsed_pre = parse_v2_for_lowering(preamble, false).ok()?;
        // The trial desugars against the base's cursor parameters, whose guards of
        // `temp_bindings` (a callable named `random`, `Rel` or a `std::rel` try helper of the
        // file's own) the preamble's imports and `extern mod` blocks feed: one that changes them
        // builds in full (`use std::rel::try_lifetime as try_daily;`).
        let parsed_old = parse_v2_for_lowering(&self.preamble, false).ok()?;
        if crate::v2::cursor::FileGuards::of(&parsed_pre)
            != crate::v2::cursor::FileGuards::of(&parsed_old)
        {
            return None;
        }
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
        // Each local name binds the same declaration: the same owner and the same declared name
        // (`use std::time::A as B;` → `use std::time::C as B;` keeps the owner).
        fn same_scope_owners<T>(
            a: &BTreeMap<String, (String, T)>,
            b: &BTreeMap<String, (String, T)>,
            name: impl Fn(&T) -> &str,
        ) -> bool {
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|((ka, (oa, da)), (kb, (ob, db)))| {
                        ka == kb && oa == ob && name(da) == name(db)
                    })
        }
        // A `std` helper imported or dropped (`use std::rng::one_in;`) changes only the trees
        // that name it, which the trial rebuilds (no `std` helper moves the cursor, so the
        // cursor parameters stay the base's).
        let mut preamble_idents: BTreeSet<String> = BTreeSet::new();
        let binding = |scope: &crate::v2::loader::ModuleScope, k: &String| {
            scope
                .functions
                .get(k)
                .map(|(owner, d)| (owner.clone(), d.name.clone()))
        };
        for k in old_scope.functions.keys().chain(new_scope.functions.keys()) {
            let (old, new) = (binding(old_scope, k), binding(new_scope, k));
            if old != new {
                if [&old, &new]
                    .into_iter()
                    .flatten()
                    .any(|(owner, _)| !owner.starts_with("std::"))
                {
                    return None;
                }
                // A newly bound name that a tree also takes is a collision the full build
                // reports (`resolve_tree_sigs`).
                if new.is_some() && self.trees.iter().any(|t| t.ident == *k) {
                    return None;
                }
                preamble_idents.insert(k.clone());
            }
        }
        let functions_changed = !preamble_idents.is_empty();
        if !same_scope_owners(&old_scope.templates, &new_scope.templates, |d| &d.name)
            || !new_scope.objects.is_empty()
            || !same_scope_owners(&old_scope.consts, &new_scope.consts, |d| &d.name)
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
        for (k, (new_owner, new_decl)) in &new_scope.enums {
            // `use std::engine::A as B;` keeps `B`'s owner but binds another declaration.
            if old_scope.enums.get(k).is_none_or(|(old_owner, old_decl)| {
                old_owner != new_owner || old_decl.name != new_decl.name
            }) {
                preamble_idents.insert(k.clone());
            }
        }
        for k in old_scope.enums.keys() {
            if !new_scope.enums.contains_key(k) {
                preamble_idents.insert(k.clone());
            }
        }
        for (k, (new_owner, new_decl)) in &new_scope.bitflags {
            // `use std::engine::A as B;` keeps `B`'s owner but binds another declaration.
            if old_scope
                .bitflags
                .get(k)
                .is_none_or(|(old_owner, old_decl)| {
                    old_owner != new_owner || old_decl.name != new_decl.name
                })
            {
                preamble_idents.insert(k.clone());
            }
        }
        for k in old_scope.bitflags.keys() {
            if !new_scope.bitflags.contains_key(k) {
                preamble_idents.insert(k.clone());
            }
        }
        // A prelude name and an explicit import of the same type resolve alike, except that a
        // BCON table of that name shadows only the prelude one.
        preamble_idents.extend(
            old_scope
                .prelude_types
                .symmetric_difference(&new_scope.prelude_types)
                .cloned(),
        );
        let mut preamble_dirty_trees = Vec::new();
        if !preamble_idents.is_empty() {
            // The header's lifecycle hooks and catalog consts are not rebuilt by a trial.
            if preamble_idents
                .iter()
                .any(|id| slice_mentions_ident(&self.object_header, id))
            {
                return None;
            }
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
        if functions_changed {
            merged.functions = new_pre_mod.functions;
        }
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

    pub fn base_text(&self) -> &str {
        &self.base_text
    }

    pub fn base_iff_bytes(&self) -> &[u8] {
        &self.base_iff_bytes
    }

    pub fn base_behaviors(&self) -> &BTreeMap<u16, BhavChunk> {
        &self.base_behaviors
    }
}
