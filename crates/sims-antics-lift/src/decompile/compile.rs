//! Locals censuses, recompiling the generated object and checking trees against the original.

use super::*;

impl Model {
    /// The local block's name for library trees: `globals`, which merges with the
    /// `std::globals` import, unless a local declaration clashes with it.
    /// The v2 path of the object's own BCON entry at operand address `addr`
    /// (`Table.entry`). A raw block resolves the path to the same address.
    pub(super) fn bcon_path(&self, addr: u16) -> Option<String> {
        let (table, entry) = (addr >> 7, addr & 0x7F);
        if table >= 64 {
            return None;
        }
        let bcon = self.bcons.iter().find(|b| b.id == 4096 + table)?;
        let (field, _) = bcon.entries.get(usize::from(entry))?;
        Some(format!("{}.{field}", bcon.label))
    }

    /// `line` (lifted `.air`) with each `bcon[addr]` of the object's own tables written as
    /// its v2 path, except under a label `.air` reserves.
    pub(super) fn name_bcons(&self, line: &str) -> String {
        rewrite_bcons(line, |addr| {
            self.bcon_path(addr).filter(|path| {
                path.split('.')
                    .next()
                    .is_some_and(|label| !sims_antics::parser::is_reserved_ident(label))
            })
        })
    }

    pub(super) fn globals_module(&self) -> &'static str {
        if self.std_globals.is_empty() || !self.local_globals_clash {
            "globals"
        } else {
            "more_globals"
        }
    }

    pub(super) fn statement_count(&self) -> usize {
        self.trees
            .iter()
            .filter_map(|t| t.body.as_ref())
            .map(|b| count_stmts(b))
            .sum()
    }

    pub(super) fn tree(&self, id: u16) -> Option<&TreeModel> {
        self.trees.iter().find(|t| t.id == id)
    }

    /// Swaps tree `id`'s lifts for [`TreeModel::other_tails`], once. `false` when it has
    /// none (left).
    pub(super) fn copy_tails(&mut self, id: u16) -> bool {
        let Some(t) = self.trees.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        if t.other_tails.is_none() {
            return false;
        }
        swap_tails(t);
        t.other_tails = None;
        true
    }

    /// Swaps tree `id`'s structured lift for its other branch order.
    pub(super) fn swap_order(&mut self, id: u16) {
        if let Some(t) = self.trees.iter_mut().find(|t| t.id == id) {
            swap_lift(t);
        }
    }

    /// For each tree whose `.air` header in `text` declares its locals, the count it
    /// declares and the count it requires, from one build with the headers' counts left out
    /// (the build then gives each tree what it needs). Empty when that build fails.
    pub(super) fn locals_needed(&self, text: &str) -> BTreeMap<u16, (u16, u16)> {
        self.try_locals_needed(text).unwrap_or_default()
    }

    /// [`Model::locals_needed`], or `None` when the build fails.
    fn try_locals_needed(&self, text: &str) -> Option<BTreeMap<u16, (u16, u16)>> {
        if !sims_antics::v2::take_trial_build() {
            return None;
        }
        let mut expanded =
            expand_v2_source_to_objects("decompiled.antics", text, &PackResolverConfig::default())
                .ok()?;
        if expanded.len() != 1 {
            return None;
        }
        let mut expanded = expanded.remove(0);
        let mut declared = BTreeMap::new();
        for tree in expanded.air.tree_texts_mut() {
            let (air, tree_declared) = without_locals(tree);
            *tree = air;
            declared.extend(tree_declared);
        }
        let compiled = compile_expanded_v2_object_for_check(expanded).ok()?;
        Some(
            declared
                .into_iter()
                .filter_map(|(id, declared)| {
                    Some((id, (declared, compiled.behaviors.get(&id)?.locals)))
                })
                .collect(),
        )
    }

    /// The trees that rewrite groups `groups` of `base` leave short of locals: one build with
    /// every group, and when one of them keeps that from building, its halves, breadth first
    /// so the halves that build are counted before a failing one is split further (at most
    /// `budget` builds; a part still failing then names no tree).
    pub(super) fn short_of_locals(
        &self,
        base: &str,
        groups: &[Vec<Rewrite>],
        budget: usize,
    ) -> BTreeSet<u16> {
        let mut short = BTreeSet::new();
        let mut parts = std::collections::VecDeque::from([groups]);
        let mut budget = budget;
        while budget > 0
            && let Some(part) = parts.pop_front()
        {
            if part.is_empty() {
                continue;
            }
            budget -= 1;
            match self.try_locals_needed(&apply_groups(base, part)) {
                Some(needed) => short.extend(
                    needed
                        .into_iter()
                        .filter(|(_, (declared, needed))| needed > declared)
                        .map(|(id, _)| id),
                ),
                None if part.len() > 1 => {
                    let (a, b) = part.split_at(part.len() / 2);
                    parts.extend([a, b]);
                }
                None => {}
            }
        }
        short
    }

    pub(super) fn compile(&self, text: &str) -> std::result::Result<RecompiledFile, Failure> {
        if !sims_antics::v2::take_trial_build() {
            return Err(Failure::Budget);
        }
        if let Some(outcome) = self
            .inc_cache
            .borrow()
            .as_ref()
            .map(|st| st.base.try_compile(text, false))
        {
            match outcome {
                sims_antics::v2::lower::IncrementalOutcome::SameAsBase => {
                    let borrow = self.inc_cache.borrow();
                    let st = borrow.as_ref().expect("present");
                    return Ok(RecompiledFile {
                        iff_bytes: st.base.base_iff_bytes().to_vec(),
                        trees: st.base.base_behaviors().clone(),
                        ctx: st.base_ctx.clone(),
                        sounds: st.sounds.clone(),
                        resources: st.resources.clone(),
                        definitions: st.definitions.clone(),
                        strings: st.strings.clone(),
                        attributes: st.attributes,
                        lookup: st.lookup.clone(),
                        callbacks: st.callbacks.clone(),
                        beh_meta: std::cell::OnceCell::new(),
                    });
                }
                sims_antics::v2::lower::IncrementalOutcome::Recompiled {
                    iff_bytes,
                    behaviors,
                    dirty_ids,
                } => {
                    let borrow = self.inc_cache.borrow();
                    let st = borrow.as_ref().expect("present");
                    let ctx =
                        update_live_context_for_dirty_bhavs(&st.base_ctx, &behaviors, &dirty_ids);
                    return Ok(RecompiledFile {
                        iff_bytes,
                        trees: behaviors,
                        ctx,
                        sounds: st.sounds.clone(),
                        resources: st.resources.clone(),
                        definitions: st.definitions.clone(),
                        strings: st.strings.clone(),
                        attributes: st.attributes,
                        lookup: st.lookup.clone(),
                        callbacks: st.callbacks.clone(),
                        beh_meta: std::cell::OnceCell::new(),
                    });
                }
                sims_antics::v2::lower::IncrementalOutcome::V2Err { line, message } => {
                    return Err(Failure::V2 { line, message });
                }
                sims_antics::v2::lower::IncrementalOutcome::AirErr { tree, message } => {
                    return Err(Failure::Air { tree, message });
                }
                sims_antics::v2::lower::IncrementalOutcome::DifferentBytes => unreachable!(),
                sims_antics::v2::lower::IncrementalOutcome::Fallback => {}
            }
        }
        self.compile_full_unchecked(text)
    }

    /// Byte-identity trial check: returns `true` iff `text` compiles to the exact bytes of
    /// `expected_iff_bytes`. Uses the incremental base with `bytes_only = true` (zero IFF
    /// re-encoding and zero `Iff::parse`) whenever the cached base matches `expected_iff_bytes`.
    pub(super) fn same_bytes(&self, text: &str, expected_iff_bytes: &[u8]) -> bool {
        if !sims_antics::v2::take_trial_build() {
            return false;
        }
        let inc_outcome = self.inc_cache.borrow().as_ref().and_then(|st| {
            (st.base.base_iff_bytes() == expected_iff_bytes)
                .then(|| st.base.try_compile(text, true))
        });
        if let Some(outcome) = inc_outcome {
            match outcome {
                sims_antics::v2::lower::IncrementalOutcome::SameAsBase => return true,
                sims_antics::v2::lower::IncrementalOutcome::DifferentBytes
                | sims_antics::v2::lower::IncrementalOutcome::V2Err { .. }
                | sims_antics::v2::lower::IncrementalOutcome::AirErr { .. } => return false,
                sims_antics::v2::lower::IncrementalOutcome::Recompiled { .. } => unreachable!(),
                sims_antics::v2::lower::IncrementalOutcome::Fallback => {}
            }
        }
        self.compile_full_unchecked(text)
            .is_ok_and(|r| r.iff_bytes == expected_iff_bytes)
    }

    /// Rebuilds the cached incremental base from `text` without charging `TrialBudgetGuard`
    /// (called between major finalization passes so accepted edits start with zero dirty trees).
    pub(super) fn refresh_incremental_base(&self, text: &str, expected_iff_bytes: &[u8]) {
        if self
            .inc_cache
            .borrow()
            .as_ref()
            .is_some_and(|st| st.base.base_text() == text)
        {
            return;
        }
        if let Ok(built) =
            sims_antics::v2::lower::IncrementalV2Base::build_with_compile("decompiled.antics", text)
            && built.compiled.iff_bytes == expected_iff_bytes
            && let Some(base) = built.base
            && let Ok(iff) = self.envelope(built.compiled.iff_bytes)
        {
            let ctx = live_context(&iff, &self.library_arities, &self.library_argless);
            *self.inc_cache.borrow_mut() = Some(CachedCompileState {
                base,
                base_ctx: ctx,
                sounds: fwav_sounds(&iff),
                resources: resource_chunks(&iff),
                definitions: definition_data(&iff),
                strings: string_texts(&iff),
                attributes: objd_attributes(&iff),
                lookup: NameLookup::of(&iff),
                callbacks: callback_slots(&iff),
            });
        }
    }

    /// The file a build's checks read: the compiled `bytes`, or their overlay on the
    /// original ([`sims_antics::overlay::overlay_assets`]) in an overlay lift. A build's
    /// `iff_bytes` stay the compiled bytes, which byte-identity trials compare: the overlay
    /// is a function of them.
    pub(super) fn envelope(&self, bytes: Vec<u8>) -> std::result::Result<Iff, String> {
        let bytes = match &self.overlay_base {
            Some(base) => {
                sims_antics::overlay::overlay_assets(&bytes, base)
                    .map_err(|e| format!("the overlay does not build: {}", e.message))?
                    .iff_bytes
            }
            None => bytes,
        };
        Iff::parse(bytes).map_err(|e| format!("the compiled IFF does not parse: {e}"))
    }

    pub(super) fn compile_full_unchecked(
        &self,
        text: &str,
    ) -> std::result::Result<RecompiledFile, Failure> {
        let built = sims_antics::v2::lower::IncrementalV2Base::build_with_compile(
            "decompiled.antics",
            text,
        )
        .map_err(|e| match e {
            sims_antics::v2::lower::IncrementalBuildErr::V2 { line, message } => {
                Failure::V2 { line, message }
            }
            sims_antics::v2::lower::IncrementalBuildErr::Air {
                air_source,
                line,
                message,
            } => Failure::Air {
                tree: line.and_then(|l| air_tree_at_line(&air_source, l)),
                message,
            },
        })?;
        let iff_bytes = built.compiled.iff_bytes.clone();
        let iff = self
            .envelope(built.compiled.iff_bytes)
            .map_err(|message| Failure::Air {
                tree: None,
                message,
            })?;
        let ctx = live_context(&iff, &self.library_arities, &self.library_argless);
        let sounds = fwav_sounds(&iff);
        let resources = resource_chunks(&iff);
        let definitions = definition_data(&iff);
        let strings = string_texts(&iff);
        let lookup = NameLookup::of(&iff);
        let callbacks = callback_slots(&iff);
        let attributes = objd_attributes(&iff);
        if let Some(base) = built.base {
            *self.inc_cache.borrow_mut() = Some(CachedCompileState {
                base,
                base_ctx: ctx.clone(),
                sounds: sounds.clone(),
                resources: resources.clone(),
                definitions: definitions.clone(),
                strings: strings.clone(),
                attributes,
                lookup: lookup.clone(),
                callbacks: callbacks.clone(),
            });
        }
        Ok(RecompiledFile {
            iff_bytes,
            trees: built.compiled.behaviors,
            ctx,
            sounds,
            resources,
            definitions,
            strings,
            lookup,
            callbacks,
            attributes,
            beh_meta: std::cell::OnceCell::new(),
        })
    }

    pub(super) fn recompiled_beh_meta<'a>(
        &self,
        recompiled: &'a RecompiledFile,
    ) -> &'a RecompiledBehMeta {
        recompiled.beh_meta.get_or_init(|| {
            if !self.behavioral {
                return RecompiledBehMeta::default();
            }
            let Ok(iff) = self.envelope(recompiled.iff_bytes.clone()) else {
                return RecompiledBehMeta::default();
            };
            let arities = recompiled
                .ctx
                .callee_arities
                .as_ref()
                .unwrap_or(&self.library_arities);
            let callee_temp_effects =
                compute_callee_temp_effects(&recompiled.trees, arities, &self.library_temp_effects);
            let mut merged_callee_temp_effects =
                common_callee_temp_effects(&self.callee_temp_effects, &callee_temp_effects);
            for (&id, &e) in &self.library_temp_effects {
                merged_callee_temp_effects.insert(id, e);
            }
            RecompiledBehMeta {
                live_out_temps: compute_live_out_temps(
                    &iff,
                    &recompiled.trees,
                    arities,
                    &self.library_temp_effects,
                    &self.library_private_callers,
                    recompiled.ctx.my_attribute_count,
                ),
                merged_callee_temp_effects,
                main_trees: main_callback_trees(&iff),
                never_false: never_false_trees(&recompiled.trees),
            }
        })
    }

    pub(super) fn check_tree(
        &self,
        t: &TreeModel,
        recompiled: &RecompiledFile,
        cache: &mut TreeCheckCache,
    ) -> TreeCheck {
        let Some(b) = recompiled.trees.get(&t.id) else {
            return TreeCheck::Inconclusive(
                "the recompiled object has no tree with this ID".into(),
            );
        };
        if let Some(gap) = header_gap(&t.original, b) {
            return TreeCheck::Inconclusive(gap);
        }
        // Byte comparisons prove nothing when the tree runs against different constants
        // or callees; the checker takes both contexts into account.
        let same_context = self.same_context_for(&t.original, recompiled);
        if same_context && same_tree_bytes(&t.original, b) {
            return TreeCheck::Identical;
        }
        let original = &t.original_without_unused;
        let candidate = without_unused_operands(b, &recompiled.ctx);
        if same_context
            && (same_tree_bytes(original, &candidate)
                || same_but_unreachable_tail(original, &candidate, &self.ctx_original))
        {
            return TreeCheck::Equivalent;
        }
        let mut live_opts = lift_live_options(self.behavioral);
        let (mask, allow_zero, merged_effects, never_false) = if self.behavioral {
            let meta = self.recompiled_beh_meta(recompiled);
            let mask = self.live_out_temps.get(&t.id).copied().unwrap_or(0xFF)
                | meta.live_out_temps.get(&t.id).copied().unwrap_or(0xFF);
            live_opts.live_out_temps = mask;
            let allow_zero = match (&self.main_trees, &meta.main_trees) {
                (Some(ma), Some(mb)) => !ma.contains(&t.id) && !mb.contains(&t.id),
                _ => false,
            };
            live_opts.allow_locals_from_zero = allow_zero;
            (
                mask,
                allow_zero,
                Some(&meta.merged_callee_temp_effects),
                Some(&meta.never_false),
            )
        } else {
            (
                live_opts.live_out_temps,
                live_opts.allow_locals_from_zero,
                None,
                None,
            )
        };
        // Project `LiveContext` onto ONLY the callee opcodes (`>= 256`) appearing in `t`'s
        // original or candidate instructions, plus the interned object-level context. Changes in
        // unrelated trees never invalidate cached verdicts for untouched trees.
        let key = cache.make_key(
            t.id,
            &t.original_callees,
            b,
            &recompiled.ctx,
            merged_effects,
            never_false,
            mask,
            allow_zero,
        );
        if let Some(hit) = cache.get(&key) {
            return hit.clone();
        }
        let (ctx_a, ctx_b) = if let Some(effects) = merged_effects {
            let mut ca = self.ctx_original.clone();
            let mut cb = recompiled.ctx.clone();
            ca.callee_temp_effects = Some(effects.clone());
            cb.callee_temp_effects = Some(effects.clone());
            ca.never_false_callees = Some(self.never_false_callees.clone());
            cb.never_false_callees = never_false.cloned();
            (Cow::Owned(ca), Cow::Owned(cb))
        } else {
            (
                Cow::Borrowed(&self.ctx_original),
                Cow::Borrowed(&recompiled.ctx),
            )
        };
        let (_, result) = check_bhav_equivalent_combined(
            original,
            &ctx_a,
            &candidate,
            &ctx_b,
            &EquivOptions::default(),
            &live_opts,
        );
        let check = match result {
            EquivResult::Equivalent { .. } => TreeCheck::Equivalent,
            EquivResult::Counterexample { divergence, .. } => TreeCheck::Different(divergence),
            EquivResult::Inconclusive { reason } => TreeCheck::Inconclusive(reason),
        };
        cache.insert(key, check.clone());
        check
    }

    /// Whether tree `t` of `rebuilt` provably behaves as it does in `base`, a build of the same
    /// object before a rewrite: the same bytes in the same context, or the behavioral checker
    /// proves the two builds equivalent (`sims-antics`'s `analysis/rename.rs` renumbers clean
    /// locals). This is a relative proof: whatever `check_tree` reports for `base` against the
    /// original holds for `rebuilt` too, so a tree the checker leaves `Inconclusive` against the
    /// original can take a rewrite that only moves its locals. Both sides use the conservative
    /// union of both builds' callee temp effects and live-out temps; the revision must match.
    pub(super) fn rebuild_equivalent(
        &self,
        t: &TreeModel,
        base: &RecompiledFile,
        rebuilt: &RecompiledFile,
    ) -> bool {
        let (Some(a), Some(b)) = (base.trees.get(&t.id), rebuilt.trees.get(&t.id)) else {
            return false;
        };
        if a.revision != b.revision || a.kind != b.kind || a.format != b.format || a.args != b.args
        {
            return false;
        }
        let same_context = self.same_context_for(a, rebuilt) && self.same_context_for(a, base);
        if same_context && same_tree_bytes(a, b) {
            return true;
        }
        if !self.behavioral {
            return false;
        }
        let (meta_a, meta_b) = (
            self.recompiled_beh_meta(base),
            self.recompiled_beh_meta(rebuilt),
        );
        let mut live_opts = lift_live_options(true);
        live_opts.live_out_temps = self.live_out_temps.get(&t.id).copied().unwrap_or(0xFF)
            | meta_a.live_out_temps.get(&t.id).copied().unwrap_or(0xFF)
            | meta_b.live_out_temps.get(&t.id).copied().unwrap_or(0xFF);
        live_opts.allow_locals_from_zero =
            match (&self.main_trees, &meta_a.main_trees, &meta_b.main_trees) {
                (Some(m), Some(ma), Some(mb)) => {
                    !m.contains(&t.id) && !ma.contains(&t.id) && !mb.contains(&t.id)
                }
                _ => false,
            };
        let effects = common_callee_temp_effects(
            &meta_a.merged_callee_temp_effects,
            &meta_b.merged_callee_temp_effects,
        );
        let mut ca = base.ctx.clone();
        let mut cb = rebuilt.ctx.clone();
        ca.callee_temp_effects = Some(effects.clone());
        cb.callee_temp_effects = Some(effects);
        ca.never_false_callees = Some(meta_a.never_false.clone());
        cb.never_false_callees = Some(meta_b.never_false.clone());
        let (_, result) = check_bhav_equivalent_combined(
            &without_unused_operands(a, &base.ctx),
            &ca,
            &without_unused_operands(b, &rebuilt.ctx),
            &cb,
            &EquivOptions::default(),
            &live_opts,
        );
        matches!(result, EquivResult::Equivalent { .. })
    }

    /// Checks every tree that is written: each tree's check, and the trees not proven.
    pub(super) fn check_all(
        &self,
        recompiled: &RecompiledFile,
        cache: &mut TreeCheckCache,
    ) -> (BTreeMap<u16, TreeCheck>, Vec<u16>) {
        let mut checks = BTreeMap::new();
        let mut unproven = Vec::new();
        for t in self.trees.iter().filter(|t| t.omitted.is_none()) {
            let mut check = self.check_tree(t, recompiled, cache);
            if !matches!(check, TreeCheck::Identical | TreeCheck::Equivalent) {
                unproven.push(t.id);
            } else if let Some(gap) = self.settled_gap(t, recompiled) {
                check = TreeCheck::Inconclusive(gap);
            }
            checks.insert(t.id, check);
        }
        (checks, unproven)
    }

    /// Why tree `t`, whose code is proven, is still not proven as a whole: what it reads
    /// that the rebuilt object does not reproduce. Settled: each is a member of the object
    /// (its FWAV events, `STR#` tables, data and callees), which no other spelling of the
    /// tree changes, so the tree keeps its spelling and its check says why.
    /// - The checker does not model sounds: a tree that plays one whose event the
    ///   decompiled object names differently is not proven.
    /// - Nor does it read string tables: a tree that shows one the decompiled object does
    ///   not reproduce byte for byte is not proven by its code alone.
    fn settled_gap(&self, t: &TreeModel, recompiled: &RecompiledFile) -> Option<String> {
        self.sound_gap(&t.original, recompiled)
            .or_else(|| self.string_gap(&t.original, recompiled))
            .or_else(|| self.object_gap(t, recompiled))
    }

    /// The final `text` with engine cells that have a typed name written by it (lint
    /// `untyped_engine_field`'s structured [`sims_antics_lint::LintFix`]es), with what it
    /// compiles to and its checks.
    /// - Every fix is taken when the object builds to the same bytes, or when every tree
    ///   proven with the numbers is still proven (a typed name may lower to other nodes:
    ///   `stack_obj = self.id` is not a copy of data word 11).
    /// - Otherwise the fixes that keep the bytes are taken, and each cell left by number
    ///   carries an `allow` saying why.
    pub(super) fn type_engine_fields(
        &self,
        text: &str,
        (recompiled, checks, unproven): (RecompiledFile, BTreeMap<u16, TreeCheck>, &[u16]),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        let fixes: Vec<sims_antics_lint::LintDiagnostic> =
            sims_antics_lint::lint_v2_engine_fields(text, "decompiled.antics")
                .unwrap_or_default()
                .into_iter()
                .filter(|d| d.rule == sims_antics_lint::UNTYPED_ENGINE_FIELD && d.fix.is_some())
                .collect();
        let typed = |fixes: &[sims_antics_lint::LintDiagnostic]| {
            let t = apply_lint_fixes(text, fixes)?;
            let r = self.compile(&t).ok()?;
            Some((t, r))
        };
        let Some((all, all_compiled)) = (!fixes.is_empty()).then(|| typed(&fixes)).flatten() else {
            return (text.to_owned(), recompiled, checks);
        };
        if all_compiled.iff_bytes == recompiled.iff_bytes {
            return (all, recompiled, checks);
        }
        let (all_checks, all_unproven) = self.check_all(&all_compiled, cache);
        if all_unproven.iter().all(|id| unproven.contains(id)) {
            return (all, all_compiled, all_checks);
        }
        let same = |fixes: &[sims_antics_lint::LintDiagnostic]| {
            typed(fixes).is_some_and(|(_, r)| r.iff_bytes == recompiled.iff_bytes)
        };
        let mut kept = keep_fixes(&fixes, &same);
        let base = match (!kept.is_empty()).then(|| typed(&kept)).flatten() {
            Some((t, r)) if r.iff_bytes == recompiled.iff_bytes => t,
            _ => {
                kept.clear();
                text.to_owned()
            }
        };
        let left: Vec<sims_antics_lint::LintDiagnostic> =
            fixes.into_iter().filter(|f| !kept.contains(f)).collect();
        (allow_engine_fields(&base, &left), recompiled, checks)
    }
}
