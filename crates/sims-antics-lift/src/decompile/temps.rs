//! The zero-`temp` polish passes, strict and behavioral.

use super::idioms::same_standing;
use super::*;

/// The most builds [`Model::bound_temp_calls`] spends.
const BOUND_TEMP_CALL_BUILDS: usize = 8;

impl Model {
    /// Runs the Phase 1 byte-identical zero-`temp` polish passes (active in both strict and
    /// behavioral modes). Every rewrite/group is accepted only when the file compiles to the exact
    /// same IFF bytes as `recompiled` and adds no lint warning.
    pub(super) fn polish_zero_temp(&self, mut text: String, recompiled: &RecompiledFile) -> String {
        use crate::zero_temp::{
            TextRewrite, ZeroTempCache, builtin_temp_arg_rewrites_with_cache,
            distance_and_if_expr_rewrites_with_cache, existing_param_call_arg_rewrites_with_cache,
            extern_temp_param_groups_with_cache, private_param_groups_with_cache,
            tuple_return_groups_with_cache, value_return_groups_with_cache,
        };
        use sims_antics_lint::lint_v2_source;
        if !text.contains("temp[") {
            return text;
        }
        self.refresh_incremental_base(&text, &recompiled.iff_bytes);
        let mut zt_cache = ZeroTempCache::default();
        let std_globals: BTreeMap<&'static str, usize> = std_global_table()
            .values()
            .map(|g| (g.name, g.params))
            .collect();
        let same = |t: &str| self.same_bytes(t, &recompiled.iff_bytes);
        type LintCounts = Option<BTreeMap<&'static str, usize>>;
        let last_lint: std::cell::RefCell<Option<(String, LintCounts)>> =
            std::cell::RefCell::new(None);
        let lint_counts = |t: &str| -> Option<BTreeMap<&'static str, usize>> {
            if let Some((prev, counts)) = last_lint.borrow().as_ref()
                && prev == t
            {
                return counts.clone();
            }
            let counts = lint_v2_source(t, "decompiled.antics").ok().map(|diags| {
                let mut m = BTreeMap::new();
                for d in diags {
                    if sims_antics_lint::gates_lift_rewrites(d.rule) {
                        *m.entry(d.rule).or_insert(0) += 1;
                    }
                }
                m
            });
            *last_lint.borrow_mut() = Some((t.to_owned(), counts.clone()));
            counts
        };
        let no_new_lints = |before: &Option<BTreeMap<&'static str, usize>>, t: &str| -> bool {
            let Some(before) = before else {
                return true;
            };
            let Some(after) = lint_counts(t) else {
                return false;
            };
            after
                .iter()
                .all(|(rule, &n)| n <= before.get(rule).copied().unwrap_or(0))
        };
        let polish_budget = if self.trees.len() > 150 {
            4
        } else {
            POLISH_ZERO_TEMP_BUILDS
        };
        let to_rw = |r: TextRewrite| Rewrite {
            range: r.range,
            text: r.text,
        };

        // Fast 1-build prefilter for per-statement rewrites: compile ALL at once; if bytes match,
        // keep all immediately; else keep only those whose owning tree kept identical bytes.
        let apply_rewrites_fast = |text: String, mut rws: Vec<Rewrite>| -> String {
            rws.retain(|r| r.range.start <= r.range.end && r.range.end <= text.len());
            rws.sort_by_key(|r| (r.range.start, r.range.end));
            let mut clean: Vec<Rewrite> = Vec::with_capacity(rws.len());
            for r in rws {
                if let Some(prev) = clean.last()
                    && r.range.start < prev.range.end
                {
                    continue;
                }
                clean.push(r);
            }
            let rws = clean;
            if rws.is_empty() {
                return text;
            }
            let base = text.clone();
            let all = apply_rewrites(&base, &rws);
            let likely = match self.compile(&all) {
                Ok(built) if built.iff_bytes == recompiled.iff_bytes => rws,
                Ok(built) => rws
                    .into_iter()
                    .filter(|r| {
                        tree_id_at(&base, r.range.start).is_some_and(|id| {
                            matches!(
                                (recompiled.trees.get(&id), built.trees.get(&id)),
                                (Some(a), Some(b)) if same_tree_bytes(a, b)
                            )
                        })
                    })
                    .collect(),
                Err(_) => rws,
            };
            if likely.is_empty() {
                return text;
            }
            let ok = |rs: &[Rewrite]| same(&apply_rewrites(&base, rs));
            let kept = if ok(&likely) {
                likely
            } else {
                keep_joint(&likely, &ok, polish_budget)
            };
            if kept.is_empty() {
                return text;
            }
            let cand = apply_rewrites(&base, &kept);
            let base_lints = lint_counts(&base);
            if no_new_lints(&base_lints, &cand) {
                cand
            } else {
                let ok_lint = |rs: &[Rewrite]| {
                    let t = apply_rewrites(&base, rs);
                    same(&t) && no_new_lints(&base_lints, &t)
                };
                let kept2 = keep_joint(&kept, &ok_lint, polish_budget);
                if kept2.is_empty() {
                    text
                } else {
                    apply_rewrites(&base, &kept2)
                }
            }
        };

        let apply_groups_fast = |mut text: String, groups: Vec<Vec<Rewrite>>| -> String {
            if groups.is_empty() {
                return text;
            }
            // Keep valid, pairwise-disjoint groups so overlapping cross-group rewrites (e.g., two
            // callees sharing a statement boundary) never collide inside `apply_groups`.
            let mut disjoint: Vec<Vec<Rewrite>> = Vec::with_capacity(groups.len());
            for g in groups {
                if g.is_empty()
                    || g.iter()
                        .any(|r| r.range.start > r.range.end || r.range.end > text.len())
                {
                    continue;
                }
                let overlaps = disjoint.iter().any(|existing| {
                    existing.iter().any(|a| {
                        g.iter().any(|b| {
                            (a.range.start < b.range.end && b.range.start < a.range.end)
                                || (a.range.is_empty()
                                    && b.range.is_empty()
                                    && a.range.start == b.range.start)
                                || (a.range.is_empty()
                                    && b.range.start <= a.range.start
                                    && a.range.start <= b.range.end)
                                || (b.range.is_empty()
                                    && a.range.start <= b.range.start
                                    && b.range.start <= a.range.end)
                        })
                    })
                });
                if !overlaps {
                    disjoint.push(g);
                }
            }
            let groups = disjoint;
            if groups.is_empty() {
                return text;
            }
            let base = text.clone();
            let all = apply_groups(&base, &groups);
            let likely = match self.compile(&all) {
                Ok(built) if built.iff_bytes == recompiled.iff_bytes => groups,
                Ok(built) => {
                    // Track which tree IDs are touched by >1 group: if a shared caller tree
                    // changed bytes, another group sharing that caller may have caused it, so
                    // keep groups whose only dirty trees are shared and let `keep_joint` bisect.
                    let mut tree_touch_count: BTreeMap<u16, usize> = BTreeMap::new();
                    for g in &groups {
                        let ids: BTreeSet<u16> = g
                            .iter()
                            .filter_map(|r| tree_id_at(&base, r.range.start))
                            .collect();
                        for id in ids {
                            *tree_touch_count.entry(id).or_default() += 1;
                        }
                    }
                    groups
                        .into_iter()
                        .filter(|g| {
                            g.iter().all(|r| {
                                tree_id_at(&base, r.range.start).is_none_or(|id| {
                                    tree_touch_count.get(&id).copied().unwrap_or(0) > 1
                                        || matches!(
                                            (recompiled.trees.get(&id), built.trees.get(&id)),
                                            (Some(a), Some(b)) if same_tree_bytes(a, b)
                                        )
                                })
                            })
                        })
                        .collect()
                }
                Err(_) => groups,
            };
            if likely.is_empty() {
                return text;
            }
            let ok = |gs: &[Vec<Rewrite>]| same(&apply_groups(&base, gs));
            let kept = if ok(&likely) {
                likely
            } else {
                keep_joint(&likely, &ok, polish_budget)
            };
            if kept.is_empty() {
                return text;
            }
            let cand = apply_groups(&base, &kept);
            let base_lints = lint_counts(&base);
            if no_new_lints(&base_lints, &cand) {
                text = cand;
            } else {
                let ok_lint = |gs: &[Vec<Rewrite>]| {
                    let t = apply_groups(&base, gs);
                    same(&t) && no_new_lints(&base_lints, &t)
                };
                let kept2 = keep_joint(&kept, &ok_lint, polish_budget);
                if !kept2.is_empty() {
                    text = apply_groups(&base, &kept2);
                }
            }
            text
        };

        // 1E first: compound arithmetic `temp[k] = a; temp[k] <op>= b;` -> `temp[k] = a <op> b;`,
        // `distance_to` condition folding, and `if/else` temp-assign expression folding.
        // Running this before call folding lets `temp[0] = a; temp[0] -= 1; f()?;` fold directly
        // into `f(a - 1)?;`.
        if sims_antics::v2::trial_exhausted() {
            return text;
        }
        let rws: Vec<Rewrite> = distance_and_if_expr_rewrites_with_cache(&text, &mut zt_cache)
            .into_iter()
            .map(to_rw)
            .collect();
        text = apply_rewrites_fast(text, rws);

        // 1A: Builtin temp-arg folding (`run_tree_by_name`, `generic_call`, `manage_inventory`).
        if sims_antics::v2::trial_exhausted() {
            return text;
        }
        let rws: Vec<Rewrite> = builtin_temp_arg_rewrites_with_cache(&text, &mut zt_cache)
            .into_iter()
            .map(to_rw)
            .collect();
        text = apply_rewrites_fast(text, rws);

        // 1B-i: Call-site folding for already-parameterized `std::globals` / `extern` / private calls.
        if sims_antics::v2::trial_exhausted() {
            return text;
        }
        let rws: Vec<Rewrite> =
            existing_param_call_arg_rewrites_with_cache(&text, &std_globals, &mut zt_cache)
                .into_iter()
                .map(to_rw)
                .collect();
        text = apply_rewrites_fast(text, rws);

        // 1B-ii: `extern` 0-param fns -> `#[temp(k)]` params + call-site folding
        // (full pass first, then atomic-only fallback for `copy_staging` callers).
        for atomic_only in [false, true] {
            if sims_antics::v2::trial_exhausted() {
                return text;
            }
            let groups: Vec<Vec<Rewrite>> =
                extern_temp_param_groups_with_cache(&text, atomic_only, &mut zt_cache)
                    .into_iter()
                    .map(|g| g.into_iter().map(to_rw).collect())
                    .collect();
            text = apply_groups_fast(text, groups);
        }

        // 1C: Private standalone `#[bhav]` `args = 1..=8` & read-only/leading/pass-through
        // `#[temp(k)]` params (full pass first, then atomic-only fallback for `copy_staging`).
        for atomic_only in [false, true] {
            if sims_antics::v2::trial_exhausted() {
                return text;
            }
            let groups: Vec<Vec<Rewrite>> =
                private_param_groups_with_cache(&text, atomic_only, &mut zt_cache)
                    .into_iter()
                    .map(|g| g.into_iter().map(to_rw).collect())
                    .collect();
            text = apply_groups_fast(text, groups);
        }

        if self.behavioral && !sims_antics::v2::trial_exhausted() {
            let groups = tuple_return_groups_with_cache(&text, &mut zt_cache)
                .into_iter()
                .map(|g| g.into_iter().map(to_rw).collect())
                .collect();
            text = apply_groups_fast(text, groups);
        }

        // 1D: Value-returning `#[ret(temp = 0)] -> Option<i16>` / `-> i16` on private & extern fns.
        if sims_antics::v2::trial_exhausted() {
            return text;
        }
        let groups: Vec<Vec<Rewrite>> = value_return_groups_with_cache(&text, &mut zt_cache)
            .into_iter()
            .map(|g| g.into_iter().map(to_rw).collect())
            .collect();
        text = apply_groups_fast(text, groups);

        // 1B-i (second pass): fold any `temp[k] = ...;` newly exposed by 1C/1D into outer calls.
        if sims_antics::v2::trial_exhausted() {
            return text;
        }
        let rws: Vec<Rewrite> =
            existing_param_call_arg_rewrites_with_cache(&text, &std_globals, &mut zt_cache)
                .into_iter()
                .map(to_rw)
                .collect();
        text = apply_rewrites_fast(text, rws);

        text
    }

    /// Each pass-through `f([contexts,] temps)` whose temps are all `#[temp(k)]` bindings in
    /// scope, as `f([contexts,] b0, ..)` or `f([contexts,] temps(b0, ..))` (v3.2 Wave 6B-Lift,
    /// [`crate::zero_temp::bound_temp_call_rewrites_with_cache`]), kept where the object
    /// still builds `recompiled`'s bytes: tried together, then in halves (both modes; after
    /// `temp_bindings`, which writes the bindings).
    pub(super) fn bound_temp_calls(&self, text: String, recompiled: &RecompiledFile) -> String {
        use crate::zero_temp::{ZeroTempCache, bound_temp_call_rewrites_with_cache};
        let std_globals: BTreeMap<&'static str, usize> = std_global_table()
            .values()
            .map(|g| (g.name, g.params))
            .collect();
        let groups: Vec<Vec<Rewrite>> =
            bound_temp_call_rewrites_with_cache(&text, &std_globals, &mut ZeroTempCache::default())
                .into_iter()
                .map(|r| {
                    vec![Rewrite {
                        range: r.range,
                        text: r.text,
                    }]
                })
                .collect();
        if groups.is_empty() {
            return text;
        }
        let ok =
            |g: &[Vec<Rewrite>]| self.same_bytes(&apply_groups(&text, g), &recompiled.iff_bytes);
        let kept = keep_joint(&groups, &ok, BOUND_TEMP_CALL_BUILDS);
        if kept.is_empty() {
            text
        } else {
            apply_groups(&text, &kept)
        }
    }

    /// Behavioral-mode equivalence-verified dead-`temp` elimination (`random(n)`, dead single-use
    /// temp folding, `stack_obj` hoisting across temp staging, dead literal positional calls, and
    /// out-of-order builtin `args: [...]`). Never touches `Identical` trees, requires direct BHAV
    /// proof (`check_tree` in `{Equivalent, Identical}`) before and after, preserves every
    /// reported verdict, and adds zero lint warnings.
    pub(super) fn behavioral_zero_temp(
        &self,
        mut text: String,
        (mut recompiled, mut checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("temp[") {
            return (text, recompiled, checks);
        }
        let mut zt_cache = crate::zero_temp::ZeroTempCache::default();
        // Up to 2 passes so newly dead/promoted temp ranges unlock cascading folds.
        for _ in 0..2 {
            if !text.contains("temp[") {
                break;
            }
            let (next_text, next_recompiled, next_checks, changed) =
                self.behavioral_zero_temp_pass(text, (recompiled, checks), cache, &mut zt_cache);
            text = next_text;
            recompiled = next_recompiled;
            checks = next_checks;
            if !changed {
                break;
            }
        }
        (text, recompiled, checks)
    }

    fn behavioral_zero_temp_pass(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
        zt_cache: &mut crate::zero_temp::ZeroTempCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>, bool) {
        use crate::zero_temp::{BehavioralTempEdit, behavioral_temp_edits_with_cache};
        use sims_antics_lint::lint_v2_source;
        if !self.behavioral || !text.contains("temp[") {
            return (text, recompiled, checks, false);
        }
        self.refresh_incremental_base(&text, &recompiled.iff_bytes);
        let mut eligible: BTreeSet<u16> = BTreeSet::new();
        for t in &self.trees {
            if t.omitted.is_some() || !checks.contains_key(&t.id) {
                continue;
            }
            if matches!(
                self.check_tree(t, &recompiled, cache),
                TreeCheck::Equivalent | TreeCheck::Identical
            ) {
                eligible.insert(t.id);
            }
        }
        if eligible.is_empty() {
            return (text, recompiled, checks, false);
        }
        let std_globals: BTreeMap<&'static str, usize> = std_global_table()
            .values()
            .map(|g| (g.name, g.params))
            .collect();
        let std_global_ids: BTreeMap<&'static str, u16> = std_global_table()
            .iter()
            .map(|(&id, g)| (g.name, id))
            .collect();
        let meta = self.recompiled_beh_meta(&recompiled);
        let merged_live_out: BTreeMap<u16, u8> = eligible
            .iter()
            .map(|&id| {
                let m = self.live_out_temps.get(&id).copied().unwrap_or(0xFF)
                    | meta.live_out_temps.get(&id).copied().unwrap_or(0xFF);
                (id, m)
            })
            .collect();
        let allow_zero_trees: BTreeSet<u16> = match (&self.main_trees, &meta.main_trees) {
            (Some(ma), Some(mb)) => eligible
                .iter()
                .copied()
                .filter(|id| !ma.contains(id) && !mb.contains(id))
                .collect(),
            _ => BTreeSet::new(),
        };
        let by_tree = behavioral_temp_edits_with_cache(
            &text,
            &eligible,
            &merged_live_out,
            &meta.merged_callee_temp_effects,
            &allow_zero_trees,
            &std_globals,
            &std_global_ids,
            zt_cache,
        );
        if by_tree.is_empty() {
            return (text, recompiled, checks, false);
        }
        let lint_counts = |t: &str| -> Option<BTreeMap<&'static str, usize>> {
            let diags = lint_v2_source(t, "decompiled.antics").ok()?;
            let mut m = BTreeMap::new();
            for d in diags {
                if sims_antics_lint::gates_lift_rewrites(d.rule) {
                    *m.entry(d.rule).or_insert(0) += 1;
                }
            }
            Some(m)
        };
        let before_lints = lint_counts(&text);

        let mut header_unpins: BTreeMap<u16, BehavioralTempEdit> = BTreeMap::new();
        let mut todo: BTreeMap<u16, Vec<Vec<BehavioralTempEdit>>> = BTreeMap::new();
        for (id, (unpin, edits)) in by_tree {
            if let Some(u) = unpin {
                header_unpins.insert(id, u);
            }
            todo.insert(id, vec![edits]);
        }

        let apply_edits = |edits: &[&BehavioralTempEdit], unpin_ids: &BTreeSet<u16>| -> String {
            let mut sorted: Vec<&BehavioralTempEdit> = edits.to_vec();
            for &id in unpin_ids {
                if let Some(u) = header_unpins.get(&id) {
                    sorted.push(u);
                }
            }
            sorted.sort_by_key(|e| std::cmp::Reverse((e.range.start, e.range.end)));
            let mut out = text.clone();
            for e in sorted {
                out.replace_range(e.range.clone(), &e.text);
            }
            out
        };

        let beh_budget = if self.trees.len() > 150 {
            4
        } else {
            BEHAVIORAL_ZERO_TEMP_BUILDS
        };
        let mut kept: BTreeMap<u16, Vec<BehavioralTempEdit>> = BTreeMap::new();
        let mut batch_queue: std::collections::VecDeque<Vec<(u16, Vec<BehavioralTempEdit>)>> =
            std::collections::VecDeque::new();
        for _ in 0..beh_budget {
            let active = if let Some(b) = batch_queue.pop_front() {
                b
            } else {
                let mut next = Vec::new();
                let ids: Vec<u16> = todo.keys().copied().collect();
                for id in ids {
                    if let Some(stack) = todo.get_mut(&id) {
                        if let Some(chunk) = stack.pop() {
                            next.push((id, chunk));
                        }
                        if stack.is_empty() {
                            todo.remove(&id);
                        }
                    }
                }
                next
            };
            if active.is_empty() {
                break;
            }
            let mut trial: Vec<&BehavioralTempEdit> =
                kept.values().flat_map(|v| v.iter()).collect();
            let mut unpin_ids: BTreeSet<u16> = kept
                .iter()
                .filter(|(_, v)| v.iter().any(|e| e.needs_local))
                .map(|(&id, _)| id)
                .collect();
            for (id, chunk) in &active {
                if chunk.iter().any(|e| e.needs_local) {
                    unpin_ids.insert(*id);
                }
                trial.extend(chunk.iter());
            }
            let edited = apply_edits(&trial, &unpin_ids);
            let Ok(rebuilt) = self.compile(&edited) else {
                // Isolate a compile failure across trees first so one bad tree never
                // drops all other trees' valid edits; then bisect within a single tree.
                if active.len() > 1 {
                    let mid = active.len() / 2;
                    let (left, right) = active.split_at(mid);
                    batch_queue.push_back(left.to_vec());
                    batch_queue.push_back(right.to_vec());
                } else if let Some((id, chunk)) = active.into_iter().next()
                    && chunk.len() > 1
                {
                    let mid = chunk.len() / 2;
                    let (a, b) = chunk.split_at(mid);
                    let stack = todo.entry(id).or_default();
                    stack.push(b.to_vec());
                    stack.push(a.to_vec());
                }
                continue;
            };
            for (id, chunk) in active {
                let Some(t) = self.tree(id) else {
                    continue;
                };
                let ok = matches!(
                    self.check_tree(t, &rebuilt, cache),
                    TreeCheck::Equivalent | TreeCheck::Identical
                );
                if ok {
                    kept.entry(id).or_default().extend(chunk);
                } else if chunk.len() > 1 {
                    let mid = chunk.len() / 2;
                    let (a, b) = chunk.split_at(mid);
                    let stack = todo.entry(id).or_default();
                    stack.push(b.to_vec());
                    stack.push(a.to_vec());
                }
            }
        }
        let final_edits: Vec<&BehavioralTempEdit> = kept.values().flat_map(|v| v.iter()).collect();
        if final_edits.is_empty() {
            return (text, recompiled, checks, false);
        }
        let kept_unpin_ids: BTreeSet<u16> = kept
            .iter()
            .filter(|(_, v)| v.iter().any(|e| e.needs_local))
            .map(|(&id, _)| id)
            .collect();
        let edited = apply_edits(&final_edits, &kept_unpin_ids);
        let lint_ok = match (&before_lints, lint_counts(&edited)) {
            (Some(before), Some(after)) => after
                .iter()
                .all(|(rule, &n)| n <= before.get(rule).copied().unwrap_or(0)),
            (None, _) => true,
            (Some(_), None) => false,
        };
        if !lint_ok {
            return (text, recompiled, checks, false);
        }
        let Ok(rebuilt) = self.compile(&edited) else {
            return (text, recompiled, checks, false);
        };
        let (new_checks, _) = self.check_all(&rebuilt, cache);
        let verdicts_preserved = checks.len() == new_checks.len()
            && checks
                .iter()
                .all(|(id, old)| match (old, new_checks.get(id)) {
                    (a, Some(b)) if same_standing(a, b, self.behavioral) => true,
                    (TreeCheck::Identical, Some(TreeCheck::Equivalent))
                        if kept.contains_key(id) =>
                    {
                        true
                    }
                    _ => false,
                });
        let codes_proven = kept.keys().all(|&id| {
            self.tree(id).is_some_and(|t| {
                matches!(
                    self.check_tree(t, &rebuilt, cache),
                    TreeCheck::Equivalent | TreeCheck::Identical
                )
            })
        });
        if verdicts_preserved && codes_proven {
            (edited, rebuilt, new_checks, true)
        } else {
            (text, recompiled, checks, false)
        }
    }
}
