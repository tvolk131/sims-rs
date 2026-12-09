//! Trial compiles against the base, and the extern declaration comparisons they use.

use super::*;

impl IncrementalV2Base {
    /// Runs an incremental trial compile of `trial_text`.
    ///
    /// When `bytes_only` is `true`, skips rebuilding `iff_bytes` and `behaviors` if any dirty
    /// tree's encoded BHAV bytes differ from the base (returning [`IncrementalOutcome::DifferentBytes`]).
    pub fn try_compile(&self, trial_text: &str, bytes_only: bool) -> IncrementalOutcome {
        let mut hooks_dirty = false;
        match self.try_compile_inner(trial_text, bytes_only, &mut hooks_dirty) {
            // A trial that relowers a hook parses and lowers its units in another order than
            // the full build (the hooks come first, wherever the file puts them): a refusal
            // goes through the full build, which reports the file's first error.
            IncrementalOutcome::V2Err { .. } | IncrementalOutcome::AirErr { .. } if hooks_dirty => {
                IncrementalOutcome::Fallback
            }
            outcome => outcome,
        }
    }

    /// [`Self::try_compile`], setting `hooks_dirty` once it knows the trial relowers a
    /// lifecycle hook.
    fn try_compile_inner(
        &self,
        trial_text: &str,
        bytes_only: bool,
        hooks_dirty: &mut bool,
    ) -> IncrementalOutcome {
        if crate::v2::thread_modes() != self.modes {
            return IncrementalOutcome::Fallback;
        }
        // A `#[test] fn` (v3.2 Wave 6E-1) is checked across the whole file (one test
        // namespace), which a slice-by-slice trial does not see: the full build decides.
        if may_hold_test_attr(trial_text) {
            return IncrementalOutcome::Fallback;
        }
        let Some(split) = split_single_object(trial_text) else {
            return IncrementalOutcome::Fallback;
        };
        if split.members.len() != self.members.len() {
            return IncrementalOutcome::Fallback;
        }
        // The lifecycle hooks whose bodies alone changed; any other header change builds in
        // full.
        let Some(dirty_hooks) = self.dirty_hooks(&split) else {
            return IncrementalOutcome::Fallback;
        };
        *hooks_dirty = !dirty_hooks.is_empty();

        // 1. Check preamble (`use std::...;` and module-level `extern mod` updates are handled
        // incrementally and memoized across trials; anything else falls back to full compile).
        let cached_preamble: Option<std::rc::Rc<CachedPreamble>> =
            if split.preamble != self.preamble {
                // A changed preamble is checked against the base header's hooks: a trial that
                // changes both builds in full.
                if !dirty_hooks.is_empty() {
                    return IncrementalOutcome::Fallback;
                }
                // A top-level `extern mod` fn's `#[stack_obj]` parameter changes its callers'
                // arguments: a preamble that has one builds in full (however it is spaced).
                if mentions_stack_obj(split.preamble) || mentions_stack_obj(&self.preamble) {
                    return IncrementalOutcome::Fallback;
                }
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
                    // A tree's attributes feed tables a trial does not rebuild (its
                    // `#[interaction]` entries are the object's interaction table, its
                    // `#[callback(N)]` and `#[functional(..)]` the callback table), which read
                    // nothing else of the tree but its pinned ID: a tree whose attributes
                    // changed builds in full.
                    if leading_attrs(trial_m.slice)
                        .is_none_or(|a| Some(a) != leading_attrs(&base_m.slice))
                    {
                        return IncrementalOutcome::Fallback;
                    }
                    dirty_trees.insert(tree_idx);
                    // A changed signature dirties the tree's callers (below), which a
                    // `#[stack_obj]` parameter added, moved or dropped gives other arguments:
                    // they are desugared against the trial's cursor parameters.
                    if &trial_m.slice[..sig_end] != self.trees[tree_idx].sig_slice.as_str() {
                        let parsed = match parse_v2_object_members_at(
                            trial_m.slice,
                            trial_m.start_line,
                            trial_m.start_col,
                        ) {
                            Ok(Some(ms)) if ms.len() == 1 => ms.into_iter().next().expect("len 1"),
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
                        // Pinned ID, name and chunk label must stay unchanged; variant trees fall
                        // back. A renamed tree goes through the full build: the object-level
                        // name checks (a built-in `self.f()` method, a lifecycle hook, an inline
                        // `fn` of the same name) are not repeated here.
                        if decl.pinned_id != Some(base_t.id)
                            || decl.ident != base_t.ident
                            || self.captured.variant_tree_idents.contains(&base_t.ident)
                        {
                            return IncrementalOutcome::Fallback;
                        }
                        // Nor are those that read its receiver: a tree that takes `self` may
                        // not be named like a built-in `self.f()` method or a lifecycle hook.
                        if decl.receiver != SelfReceiver::None
                            && (crate::v2::lower::is_self_builtin_method(&decl.ident)
                                || matches!(
                                    decl.ident.as_str(),
                                    "init" | "run" | "main" | "load" | "reset" | "cleanup"
                                ))
                        {
                            return IncrementalOutcome::Fallback;
                        }
                        extra_dirty_idents.insert(base_t.ident.clone());
                        sig_changed_trees.push((tree_idx, decl));
                    }
                }
                (SplitMemberKind::ExternMod, SplitMemberKind::ExternMod) => {
                    if mentions_stack_obj(trial_m.slice) || mentions_stack_obj(&base_m.slice) {
                        return IncrementalOutcome::Fallback;
                    }
                    let parsed = match parse_v2_object_members_at(
                        trial_m.slice,
                        trial_m.start_line,
                        trial_m.start_col,
                    ) {
                        Ok(Some(ms)) if ms.len() == 1 => ms.into_iter().next().expect("len 1"),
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
            // The header's lifecycle hooks are not rebuilt by a trial: one that mentions a
            // changed tree or extern fn builds in full.
            if extra_dirty_idents
                .iter()
                .any(|id| slice_mentions_ident(split.object_header, id))
            {
                return IncrementalOutcome::Fallback;
            }
            // Nor are the preamble's helpers (a top-level `fn` calling `Self::tree()`), which
            // the full build's cursor desugar visits too.
            if extra_dirty_idents
                .iter()
                .any(|id| slice_mentions_ident(split.preamble, id))
            {
                return IncrementalOutcome::Fallback;
            }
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

        if dirty_trees.is_empty()
            && dirty_hooks.is_empty()
            && sig_changed_trees.is_empty()
            && extern_mod_updates.is_empty()
        {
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
            dialog_strings: RefCell::new(Rc::new(self.captured.dialog_strings_final.clone())),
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
            negations: RefCell::new(BTreeMap::new()),
            judged_extern_read: Cell::new(false),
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
            enum_tables: RefCell::default(),
            person_object: self.captured.units.person_object,
        };

        // The cursor parameters the trial's trees are desugared against: the base's, with each
        // changed signature's `#[stack_obj]` slot and Sim entry as the full build notes them.
        let cursor_params: std::borrow::Cow<'_, crate::v2::cursor::CursorParams> =
            if sig_changed_trees.is_empty() {
                std::borrow::Cow::Borrowed(&self.cursor_params)
            } else {
                let mut params = self.cursor_params.clone();
                for (_, decl) in &sig_changed_trees {
                    params.note_tree(decl);
                }
                std::borrow::Cow::Owned(params)
            };

        // Update `env.trees` signatures for any signature-changed standalone trees, as the
        // full build resolves them: after the cursor desugar (a `#[stack_obj]` parameter is
        // then the tree's cursor).
        let mut parsed_decls: BTreeMap<usize, TreeMemberDecl> = BTreeMap::new();
        for (tree_idx, decl) in sig_changed_trees {
            let base_t = &self.trees[tree_idx];
            let mut one = [ObjectMember::Tree(decl.clone())];
            if let Err(e) = crate::v2::cursor::desugar_members(&mut one, &cursor_params) {
                return IncrementalOutcome::V2Err {
                    line: e.span.map(|s| s.line),
                    message: e.message,
                };
            }
            let [ObjectMember::Tree(desugared)] = one else {
                unreachable!("one tree member");
            };
            let owned = OwnedTree {
                owner_module: base_t.owner_module.clone(),
                decl: desugared,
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

        let mut dirty_sibling_calls: Vec<SiblingCall> = Vec::new();
        let mut any_frame_header_changed = false;

        // 4a. Parse the dirty lifecycle hooks and, after the dirty trees are parsed and the
        // contexts checked (as the full build checks them before lowering), lower and
        // `.air`-compile them: the full build lowers them before the standalone trees, from the
        // dialog strings it had before each.
        let mut hook_compiled: BTreeMap<usize, (BhavChunk, Vec<u8>, TreeEmitFacts)> =
            BTreeMap::new();
        let mut dirty_hook_blocks: BTreeMap<&'static str, OwnedStmtBlock> = BTreeMap::new();
        let mut parsed_hooks: Vec<(usize, OwnedStmtBlock)> = Vec::with_capacity(dirty_hooks.len());
        for &(header_idx, hook_idx) in &dirty_hooks {
            let Some(t) = split.hooks.as_ref().and_then(|hooks| hooks.get(header_idx)) else {
                return IncrementalOutcome::Fallback;
            };
            let base_h = &self.captured.hooks[hook_idx];
            let hook = match parse_v2_lifecycle_hook_at(t.slice, t.start_line, t.start_col) {
                Ok(Some(h)) => h,
                Ok(None) => return IncrementalOutcome::Fallback,
                Err(e) => {
                    return IncrementalOutcome::V2Err {
                        line: e.span.map(|s| s.line),
                        message: e.message,
                    };
                }
            };
            if hook.kind.bhav_label() != base_h.tree.tree_label {
                return IncrementalOutcome::Fallback;
            }
            // Cursor handles read as the cursor (`crate::v2::cursor`), as in the full build.
            let mut one = [ObjectMember::ImplObject(ImplObjectDecl {
                span: hook.span,
                hooks: vec![hook],
            })];
            if let Err(e) = crate::v2::cursor::desugar_members(&mut one, &cursor_params) {
                return IncrementalOutcome::V2Err {
                    line: e.span.map(|s| s.line),
                    message: e.message,
                };
            }
            let [ObjectMember::ImplObject(ImplObjectDecl { hooks, .. })] = one else {
                unreachable!("one impl Object member");
            };
            let Some(hook) = hooks.into_iter().next() else {
                unreachable!("one hook");
            };
            let block = OwnedStmtBlock {
                owner_module: base_h.blocks[0].owner_module.clone(),
                span: hook.span,
                receiver: hook.receiver,
                ctx: hook.ctx,
                returns_bool: hook.returns_bool,
                stmts: hook.body,
            };
            dirty_hook_blocks.insert(base_h.tree.hook_name, block.clone());
            parsed_hooks.push((hook_idx, block));
        }

        // 4. Parse ONLY `dirty_trees`; they are lowered and `.air`-compiled below.
        let mut dirty_compiled: BTreeMap<usize, (BhavChunk, Vec<u8>, TreeEmitFacts)> =
            BTreeMap::new();
        // Each dirty tree as the trial declares it, by its base name.
        let mut dirty_owned: BTreeMap<String, OwnedTree> = BTreeMap::new();
        let mut parsed_trees: Vec<(usize, OwnedTree)> = Vec::with_capacity(dirty_trees.len());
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
                            Ok(Some(ms)) if ms.len() == 1 => ms.into_iter().next().expect("len 1"),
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
            // Cursor handles read as the cursor (`crate::v2::cursor`), as in the full build.
            let mut one = [ObjectMember::Tree(decl)];
            if let Err(e) = crate::v2::cursor::desugar_members(&mut one, &cursor_params) {
                return IncrementalOutcome::V2Err {
                    line: e.span.map(|s| s.line),
                    message: e.message,
                };
            }
            let [ObjectMember::Tree(decl)] = one else {
                unreachable!("one tree member");
            };
            let owned = OwnedTree {
                owner_module: base_t.owner_module.clone(),
                decl,
            };
            dirty_owned.insert(base_t.ident.clone(), owned.clone());
            parsed_trees.push((tree_idx, owned));
        }

        // 4b. Check the object-wide context contracts, before lowering as in the full build. On
        // refusal the full build reports the line, since an edit may have moved a clean unit's
        // source span.
        if self
            .check_contexts(&env, &dirty_owned, &dirty_hook_blocks)
            .is_err()
        {
            return IncrementalOutcome::Fallback;
        }

        // 4c. Lower the dirty hooks. A unit's `.air` refusal waits for the others: it is
        // assembled against the base's symbols (tree labels, dialog strings), which a later
        // unit that changes them makes stale, and that unit then builds in full.
        let mut air_err: Option<IncrementalOutcome> = None;
        for (hook_idx, block) in parsed_hooks {
            let base_h = &self.captured.hooks[hook_idx];
            TreeEmitFacts::take(&env, 0);
            let dialog_len_before = base_h.facts.dialog_len_before;
            *env.dialog_strings.borrow_mut() =
                Rc::new(self.captured.dialog_strings_final.prefix(dialog_len_before));
            let mut hook_air = AirTrees::default();
            if let Err(e) = emit_hook_tree(
                &mut hook_air,
                &env,
                &resolved_ref.module_id,
                &base_h.tree,
                std::slice::from_ref(&block),
            ) {
                return IncrementalOutcome::V2Err {
                    line: e.span.map(|s| s.line),
                    message: e.message,
                };
            }
            let facts = TreeEmitFacts::take(&env, dialog_len_before);
            if facts.added_dialog_strings {
                return IncrementalOutcome::Fallback;
            }
            let Some(base_bhav) = self.base_behaviors.get(&base_h.tree.id) else {
                return IncrementalOutcome::Fallback;
            };
            let (bhav, encoded_bhav, calls) = match self.compile_tree_air(hook_air, base_bhav) {
                Ok(r) => r,
                Err(outcome @ IncrementalOutcome::AirErr { .. }) => {
                    air_err.get_or_insert(outcome);
                    continue;
                }
                Err(outcome) => return outcome,
            };
            if (bhav.format, bhav.args) != (base_bhav.format, base_bhav.args) {
                any_frame_header_changed = true;
            }
            dirty_sibling_calls.extend(calls);
            hook_compiled.insert(hook_idx, (bhav, encoded_bhav, facts));
        }

        // 4d. Lower and `.air`-compile the dirty trees.
        for (tree_idx, owned) in parsed_trees {
            let base_t = &self.trees[tree_idx];
            // Reset per-tree side-effect collectors and restore the exact dialog-string prefix
            // present immediately before `base_t` during the base lowering pass so an earlier
            // tree cannot silently hit a string interned by a later tree.
            env.saw_global_34.set(false);
            env.saw_layout_staging.set(false);
            env.saw_in_place.set(false);
            env.saw_keep_layout.set(false);
            env.saw_text_tree.set(false);
            *env.inherit_calls.borrow_mut() = Rc::default();
            *env.dialog_strings.borrow_mut() = Rc::new(
                self.captured
                    .dialog_strings_final
                    .prefix(base_t.facts.dialog_len_before),
            );
            let mut tree_air = AirTrees::default();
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
                inherit_calls: Rc::unwrap_or_clone(std::mem::take(
                    &mut *env.inherit_calls.borrow_mut(),
                )),
            };
            let (bhav, encoded_bhav, calls) = match self.compile_tree_air(tree_air, &base_t.bhav) {
                Ok(r) => r,
                Err(outcome @ IncrementalOutcome::AirErr { .. }) => {
                    air_err.get_or_insert(outcome);
                    continue;
                }
                Err(outcome) => return outcome,
            };
            if (bhav.format, bhav.args) != (base_t.bhav.format, base_t.bhav.args) {
                any_frame_header_changed = true;
            }
            dirty_sibling_calls.extend(calls);
            dirty_compiled.insert(tree_idx, (bhav, encoded_bhav, facts));
        }
        if let Some(outcome) = air_err {
            return outcome;
        }

        // 5. Verify converged object-wide lowering flags still match `base`. The facts of the
        // units before the standalone trees are the base's, or with dirty hooks, the units
        // before the hooks, each hook (as the trial lowers a dirty one) and the units after,
        // joined in lowering order.
        let relowered_pre_tree = (!hook_compiled.is_empty()).then(|| {
            let mut pre = self.captured.pre_hook_facts.clone();
            for (hook_idx, h) in self.captured.hooks.iter().enumerate() {
                pre.join(hook_compiled.get(&hook_idx).map_or(&h.facts, |(_, _, f)| f));
            }
            pre.join(&self.captured.post_hook_facts);
            pre
        });
        let mut any_global_34 = relowered_pre_tree
            .as_ref()
            .map_or(self.captured.pre_tree_saw_global_34, |f| f.saw_global_34);
        let mut any_layout_staging = relowered_pre_tree
            .as_ref()
            .map_or(self.captured.pre_tree_saw_layout_staging, |f| {
                f.saw_layout_staging
            });
        let mut any_in_place = relowered_pre_tree
            .as_ref()
            .map_or(self.captured.pre_tree_saw_in_place, |f| f.saw_in_place);
        let mut any_keep_layout = relowered_pre_tree
            .as_ref()
            .map_or(self.captured.pre_tree_saw_keep_layout, |f| {
                f.saw_keep_layout
            });
        let mut any_text_tree = relowered_pre_tree
            .as_ref()
            .map_or(self.captured.pre_tree_saw_text_tree, |f| f.saw_text_tree);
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
            // only when pass 1 itself triggered `copy_staging = true` and untouched units (the
            // units before the trees, less any dirty hook, and the clean trees) alone still
            // witness that trigger (guaranteeing a full compile also converges with
            // `copy_staging = true`).
            self.captured.pass1_staging.as_ref().is_some_and(|p1| {
                if p1.per_hook.len() != self.captured.hooks.len() {
                    return false;
                }
                let (mut u_layout, mut u_in_place, mut u_keep) = if hook_compiled.is_empty() {
                    (
                        p1.pre_tree_saw_layout_staging,
                        p1.pre_tree_saw_in_place,
                        p1.pre_tree_saw_keep_layout,
                    )
                } else {
                    let clean_hooks = p1
                        .per_hook
                        .iter()
                        .enumerate()
                        .filter(|(hook_idx, _)| !hook_compiled.contains_key(hook_idx))
                        .map(|(_, &f)| f);
                    [p1.pre_hook, p1.post_hook]
                        .into_iter()
                        .chain(clean_hooks)
                        .fold((false, false, false), |(l, i, k), (ls, ip, kl)| {
                            (l | ls, i | ip, k | kl)
                        })
                };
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
        let mut combined_inherit = relowered_pre_tree.map_or_else(
            || self.captured.pre_tree_inherit_calls.clone(),
            |f| f.inherit_calls,
        );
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
            for (bhav, _, _) in hook_compiled.values().chain(dirty_compiled.values()) {
                merged_behaviors.insert(bhav.id, bhav.clone());
            }
            if let Err(e) = check_sibling_frames(&dirty_sibling_calls, &merged_behaviors) {
                return IncrementalOutcome::AirErr {
                    tree: None,
                    message: e.message,
                };
            }
            if any_frame_header_changed {
                let dirty_id_set: BTreeSet<u16> = hook_compiled
                    .values()
                    .chain(dirty_compiled.values())
                    .map(|(b, _, _)| b.id)
                    .collect();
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
        }) && hook_compiled
            .iter()
            .all(|(&hook_idx, (_, bytes, _))| self.hook_encoded[hook_idx].as_ref() == Some(bytes));
        if all_same_bytes {
            return IncrementalOutcome::SameAsBase;
        }
        if bytes_only {
            return IncrementalOutcome::DifferentBytes;
        }

        // 9. Splice dirty BHAV chunks into cached chunk list and re-encode IFF (zero sprites/WAVs).
        let mut behaviors = self.base_behaviors.clone();
        let mut chunks = self.base_chunks.clone();
        let mut dirty_ids = Vec::with_capacity(hook_compiled.len() + dirty_compiled.len());
        for (bhav, bytes, _) in hook_compiled
            .into_values()
            .chain(dirty_compiled.into_values())
        {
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

fn abi_params_equal(a: &[crate::v2::ast::AbiParam], b: &[crate::v2::ast::AbiParam]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.name == y.name && x.ty == y.ty && x.slot == y.slot)
}

pub(super) fn extern_bcon_equal(a: &ExternBconDecl, b: &ExternBconDecl) -> bool {
    a.is_pub == b.is_pub
        && a.name == b.name
        && a.entries.len() == b.entries.len()
        && a.entries
            .iter()
            .zip(&b.entries)
            .all(|(x, y)| x.name == y.name && x.address == y.address)
}

pub(super) fn extern_mod_equal(a: &ExternModDecl, b: &ExternModDecl) -> bool {
    if a.library != b.library || a.fns.len() != b.fns.len() {
        return false;
    }
    a.fns.iter().zip(&b.fns).all(|(x, y)| {
        x.id == y.id
            && x.name == y.name
            && abi_params_equal(&x.params, &y.params)
            && x.ret == y.ret
            && x.frame == y.frame
            && x.ctx.same_requirements(&y.ctx)
    })
}

pub(super) fn collect_changed_extern_fn_names(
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
                && of.ctx.same_requirements(&f.ctx)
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
pub(super) fn slice_mentions_ident(slice: &str, ident: &str) -> bool {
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

impl IncrementalV2Base {
    /// The trial header's lifecycle hooks whose bodies alone differ from the base's, as
    /// `(index in split.hooks, index in captured.hooks)`; `None` when the header changed
    /// otherwise (a struct field, a catalog const, a trait header, a hook's attributes or
    /// signature) or a changed hook is one a trial does not relower.
    fn dirty_hooks(&self, split: &SplitObject<'_>) -> Option<Vec<(usize, usize)>> {
        if split.object_header == self.object_header {
            return Some(Vec::new());
        }
        let (Some(base), Some(trial)) = (&self.header_hooks, &split.hooks) else {
            return None;
        };
        if base.len() != trial.len() {
            return None;
        }
        let (base_header, trial_header) = (self.object_header.as_str(), split.object_header);
        let (mut base_at, mut trial_at) = (0, 0);
        let mut dirty = Vec::new();
        for (header_idx, (b, t)) in base.iter().zip(trial).enumerate() {
            if b.name != t.name
                || base_header.get(base_at..b.offset)? != trial_header.get(trial_at..t.offset)?
                || b.slice[..b.sig_end] != t.slice[..t.sig_end]
            {
                return None;
            }
            base_at = b.offset + b.slice.len();
            trial_at = t.offset + t.slice.len();
            if b.slice == t.slice {
                continue;
            }
            // A `dead_nodes` footer is read into the hook's frame.
            if b.slice.contains("dead_nodes") || t.slice.contains("dead_nodes") {
                return None;
            }
            let hook_idx = self
                .captured
                .hooks
                .iter()
                .position(|h| h.tree.hook_name == b.name)?;
            self.hook_encoded[hook_idx].as_ref()?;
            dirty.push((header_idx, hook_idx));
        }
        (base_header.get(base_at..)? == trial_header.get(trial_at..)?).then_some(dirty)
    }

    /// Assembles one relowered tree that replaces `base_bhav` (the same id and label) against
    /// the base's module symbols: its BHAV, encoded bytes and sibling calls. The tree is built
    /// from its header and MIR body ([`AirTree::decl`]), or parsed from its `.air` text where
    /// only that gives it (so an error is the text's own).
    fn compile_tree_air(
        &self,
        air: AirTrees,
        base_bhav: &BhavChunk,
    ) -> std::result::Result<(BhavChunk, Vec<u8>, Vec<SiblingCall>), IncrementalOutcome> {
        let typed = match air.into_single() {
            Some(tree) => crate::deep_stack::run(|| tree.decl(1).map(|(decl, _)| decl).ok_or(tree)),
            None => return Err(IncrementalOutcome::Fallback),
        };
        let parsed;
        let tree_decl = match &typed {
            Ok(decl) => decl,
            Err(tree) => {
                parsed = crate::parser::parse_module(&tree.text()).map_err(|e| {
                    IncrementalOutcome::AirErr {
                        tree: Some(base_bhav.id),
                        message: e.message,
                    }
                })?;
                let [crate::ast::Item::Tree(tree_decl)] = parsed.items.as_slice() else {
                    return Err(IncrementalOutcome::Fallback);
                };
                tree_decl
            }
        };
        if tree_decl.id != base_bhav.id || tree_decl.label != base_bhav.label {
            return Err(IncrementalOutcome::Fallback);
        }
        let (bhav, calls) =
            lower_single_tree_with_symbols(tree_decl, &self.air_symbols, &self.module_trees)
                .map_err(|e| IncrementalOutcome::AirErr {
                    tree: Some(base_bhav.id),
                    message: e.message,
                })?;
        let encoded = encode_bhav(&bhav).map_err(|_| IncrementalOutcome::Fallback)?;
        Ok((bhav, encoded, calls))
    }

    /// [`super::capabilities::check_object`] over the base object's units, each tree of
    /// `dirty` (keyed by its base name) in place of the base's declaration.
    fn check_contexts(
        &self,
        env: &ObjectEnv<'_>,
        dirty: &BTreeMap<String, OwnedTree>,
        dirty_hooks: &BTreeMap<&'static str, OwnedStmtBlock>,
    ) -> Result<()> {
        let units = &self.captured.units;
        let hooks: Vec<(&'static str, &OwnedStmtBlock)> = units
            .hooks
            .iter()
            .map(|(name, b)| (*name, dirty_hooks.get(name).unwrap_or(b)))
            .collect();
        let trees = units
            .trees
            .iter()
            .map(|t| dirty.get(&t.decl.ident).unwrap_or(t));
        let explicit =
            |ctx: &ContextSig| !ctx.contexts.is_empty() || ctx.sim_access != SimAccess::Value;
        let handler = |run: &ContextSig, guard: Option<&GuardDecl>| {
            explicit(run) || guard.is_some_and(|g| explicit(&g.ctx))
        };
        // A typed extern contributes needs but has no body of its own to check. Only the
        // lift's syntax skips a unit without explicit contexts (`check_unit`): v3.0 checks
        // every unit. The person-runner check refuses only at a lifecycle hook, whatever the
        // contexts, so an object with a hook is always checked.
        if crate::v2::lift_syntax_allowed()
            && (units.person_object || hooks.is_empty())
            && !trees.clone().any(|t| explicit(&t.decl.ctx))
            && !hooks.iter().any(|(_, b)| explicit(&b.ctx))
            && !units
                .interactions
                .iter()
                .any(|i| handler(&i.decl.run_ctx, i.decl.guard.as_ref()))
            && !units
                .functionals
                .iter()
                .any(|f| handler(&f.decl.run_ctx, f.decl.guard.as_ref()))
        {
            return Ok(());
        }
        let trees: Vec<&OwnedTree> = trees.collect();
        super::capabilities::check_object(
            env,
            &trees,
            &units.interactions,
            &units.functionals,
            &hooks,
            &units.hook_labels,
            units.person_object,
        )
        .map(drop)
    }
}

/// Whether `slice` names `stack_obj` at all: a `#[stack_obj]` parameter however it is spaced
/// (`#[ stack_obj ]`), conservatively including a comment or a string that mentions it.
fn mentions_stack_obj(slice: &str) -> bool {
    slice.contains("stack_obj")
}

/// The tokens of the attributes leading a member (`#[..]` groups up to the first other
/// token), whitespace-blind, but for its `#[bhav(..)]`, whose words the trial rebuilds from
/// the member; `None` when the slice does not tokenize.
fn leading_attrs(slice: &str) -> Option<Vec<crate::v2::lexer::TokenKind>> {
    use crate::v2::lexer::TokenKind;
    let toks = crate::v2::lexer::tokenize(slice).ok()?;
    let mut out = Vec::new();
    let mut i = 0;
    while toks
        .get(i)
        .is_some_and(|t| t.kind == TokenKind::HashBracket)
    {
        let mut group = Vec::new();
        let mut depth = 0usize;
        while let Some(t) = toks.get(i) {
            match t.kind {
                TokenKind::HashBracket | TokenKind::LBracket => depth += 1,
                TokenKind::RBracket => depth = depth.saturating_sub(1),
                _ => {}
            }
            group.push(t.kind.clone());
            i += 1;
            if depth == 0 {
                break;
            }
        }
        if !matches!(group.get(1), Some(TokenKind::Ident(n)) if n == "bhav") {
            out.extend(group);
        }
    }
    Some(out)
}

/// Whether `text` may hold a `#[test]` or `#[should_panic]` attribute: `#`, `[` and the word,
/// with any whitespace between. A comment or string that holds one also counts (the full
/// build then decides, which is always sound).
fn may_hold_test_attr(text: &str) -> bool {
    text.match_indices('#').any(|(at, _)| {
        let rest = text[at + 1..].trim_start();
        let Some(rest) = rest.strip_prefix('[') else {
            return false;
        };
        let rest = rest.trim_start();
        ["test", "should_panic"].iter().any(|word| {
            rest.strip_prefix(word).is_some_and(|after| {
                !after
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
        })
    })
}
