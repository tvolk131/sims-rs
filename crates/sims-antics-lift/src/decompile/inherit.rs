//! Trial drops of a callee's inherited frame and the report-cost comparison that keeps them.

use super::*;

/// Initial build budget [`try_drop_callee_inherit`] grants for trial compiles (covering
/// `run_ladder`, locals censuses, `restore_idioms_for`, and `finalize_lift`).
const CALLEE_INHERIT_BUILDS: usize = 160;
/// Builds refunded (up to [`CALLEE_INHERIT_BUILDS`] remaining) on each accepted improvement.
const CALLEE_INHERIT_REFUND: usize = 64;
/// Hard cumulative build ceiling across all trials and refunds for a single object.
const CALLEE_INHERIT_MAX_BUILDS: usize = 512;

/// Whether tree `t` (paired with its initial state `initial` and finalized report entry) gave
/// up any spelling on the ladder or failed its code proof (`unproven`), so dropping a callee's
/// `context = inherit` could potentially recover idioms or improve standing for it.
///
/// Trees whose code proved cleanly and that carry only a settled resource/object/sound gap
/// (`Inconclusive` outside `unproven`) are not considered degraded unless they also gave up
/// spellings or raw statements on the ladder.
fn caller_degraded(
    t: &TreeModel,
    initial: &TreeModel,
    plan: &Plan,
    unproven: &[u16],
    report_tree: &DecompiledTree,
) -> bool {
    if t.omitted.is_some() {
        return false;
    }
    if unproven.contains(&t.id) {
        return true;
    }
    if t.body.is_none() {
        return false;
    }
    if plan.level(t) != Level::Idiomatic || plan.inherit_dropped.contains(&t.id) {
        return true;
    }
    if report_tree.raw_statements == 0 {
        return false;
    }
    plan.tree_drops(t.id) != 0
        || plan.builtin_locals_only.contains(&t.id)
        || plan.unnamed_locals.contains(&t.id)
        || plan.literal_compares_raw.contains(&t.id)
        || plan.i16_locals.contains(&t.id)
        || plan.unmerged.contains(&t.id)
        || plan.raw_stmts.get(&t.id).is_some_and(|s| !s.is_empty())
        || plan.swapped.contains_key(&t.id)
        || (t.other_tails.is_none() && initial.other_tails.is_some())
}

/// Whether every tree that was non-omitted in `best_trees` remains non-omitted in
/// `cand_trees`. Omissions cannot be recovered by `restore_idioms_for` or `finalize_lift`, so
/// a trial that introduces an omission can be rejected immediately without skipping any
/// possible post-finalization proof recovery.
fn preserves_omissions(cand_trees: &[TreeModel], best_trees: &[TreeModel]) -> bool {
    cand_trees
        .iter()
        .zip(best_trees)
        .all(|(ct, bt)| bt.omitted.is_some() || ct.omitted.is_none())
}

/// Whether finalized `cand` preserves every non-omitted tree's omission and verification
/// standing relative to finalized `best` (after `type_engine_fields`, `flip_negations`, and
/// `propagate_unproven_callees`); in behavioral mode `Identical` and `Equivalent` are one
/// proven standing ([`super::idioms::same_standing`]).
pub(super) fn preserves_report_standing(
    cand: &[DecompiledTree],
    best: &[DecompiledTree],
    behavioral: bool,
) -> bool {
    let rank = |c: &TreeCheck| match c {
        TreeCheck::Identical if behavioral => verdict_rank(&TreeCheck::Equivalent),
        other => verdict_rank(other),
    };
    for (ct, bt) in cand.iter().zip(best) {
        if !matches!(bt.check, TreeCheck::Omitted(_)) {
            if matches!(ct.check, TreeCheck::Omitted(_) | TreeCheck::Different(_)) {
                return false;
            }
            if rank(&ct.check) < rank(&bt.check) {
                return false;
            }
        }
    }
    true
}

/// Whether finalized `cand` strictly improves on finalized `best` without regressing any
/// tree's omission or verification standing (strict mode: `Identical` outranks `Equivalent`).
pub(super) fn is_report_improvement(cand: &[DecompiledTree], best: &[DecompiledTree]) -> bool {
    preserves_report_standing(cand, best, false) && report_cost(cand) < report_cost(best)
}

/// Strict mode, after [`restore_idioms`]: tests whether dropping `context = inherit` on
/// one or more callees of degraded callers ([`caller_degraded`]) improves the finalized
/// report across the whole object, and returns the winning finalized [`DecompileV2Report`].
///
/// Running after convergence avoids mid-ladder collateral damage to callees (which would
/// otherwise lose `keep_layout` or drop their own spellings while temporarily stripped of
/// `inherit`) and compares exact finalized raw-statement counts and verdicts (after
/// `read_locals_in_place`, `type_engine_fields`, `polish`, `flip_negations`, and callee
/// propagation). Every trial compile—including `run_ladder`, locals censuses,
/// `restore_idioms_for`, and `finalize_lift`—is charged against one shared budget; if a
/// trial runs out of budget before finishing, it is rolled back cleanly.
pub(super) fn try_drop_callee_inherit(
    model: &mut Model,
    plan: &mut Plan,
    cache: &mut TreeCheckCache,
    initial_trees: &[TreeModel],
    initial_plan: &Plan,
    best: Checked,
) -> Result<DecompileV2Report> {
    let mut best_unproven = best.unproven.clone();
    let mut best_pre_texts = best.generated.tree_texts.clone();
    let mut best_pre_checks = best.checks.clone();
    let mut best_core = finalize_core(model, plan, cache, best)?;
    let mut best_trees = strict_core_trees(model, &best_core)?;
    let tree_ids: BTreeSet<u16> = initial_trees.iter().map(|t| t.id).collect();
    let mut direct_callees: BTreeMap<u16, BTreeSet<u16>> = BTreeMap::new();
    let mut direct_callers: BTreeMap<u16, BTreeSet<u16>> = BTreeMap::new();
    for t in initial_trees {
        for ins in &t.original.instructions {
            if PRIVATE_TREES.contains(&ins.opcode)
                && ins.opcode != t.id
                && tree_ids.contains(&ins.opcode)
            {
                direct_callees.entry(t.id).or_default().insert(ins.opcode);
                direct_callers.entry(ins.opcode).or_default().insert(t.id);
            }
        }
    }

    let transitive_callers = |seeds: &BTreeSet<u16>| -> BTreeSet<u16> {
        let mut seen = seeds.clone();
        let mut work: Vec<u16> = seeds.iter().copied().collect();
        while let Some(node) = work.pop() {
            if let Some(callers) = direct_callers.get(&node) {
                for &caller in callers {
                    if seen.insert(caller) {
                        work.push(caller);
                    }
                }
            }
        }
        seen
    };

    let mut tried: BTreeSet<BTreeSet<u16>> = BTreeSet::new();
    let mut builds_left = CALLEE_INHERIT_BUILDS;
    let mut total_used = 0usize;

    loop {
        let report_by_id: BTreeMap<u16, &DecompiledTree> =
            best_trees.iter().map(|t| (t.id, t)).collect();
        let degraded: BTreeSet<u16> = model
            .trees
            .iter()
            .zip(initial_trees)
            .filter(|(t, init)| {
                report_by_id
                    .get(&t.id)
                    .is_some_and(|rt| caller_degraded(t, init, plan, &best_unproven, rt))
            })
            .map(|(t, _)| t.id)
            .collect();
        if degraded.is_empty() || builds_left == 0 {
            break;
        }

        // Collect singleton direct inherit callees of degraded callers first, followed by
        // per-caller multi-callee groups (`>= 2` direct inherit callees). Estimates order the
        // queue so the most promising candidates run first, while exact finalized cost decides
        // acceptance without hard-pruning candidates that might still save statements or win
        // the byte-identity tiebreaker.
        let mut raw_candidates: Vec<BTreeSet<u16>> = Vec::new();
        let mut singletons: BTreeSet<u16> = BTreeSet::new();
        for &caller in &degraded {
            if let Some(callees) = direct_callees.get(&caller) {
                for &callee in callees {
                    if model.tree(callee).is_some_and(|t| plan.inherits(t)) {
                        singletons.insert(callee);
                    }
                }
            }
        }
        for callee in singletons {
            let set = BTreeSet::from([callee]);
            if !tried.contains(&set) {
                raw_candidates.push(set);
            }
        }
        for &caller in &degraded {
            let Some(callees) = direct_callees.get(&caller) else {
                continue;
            };
            let group: BTreeSet<u16> = callees
                .iter()
                .copied()
                .filter(|&c| model.tree(c).is_some_and(|t| plan.inherits(t)))
                .collect();
            if group.len() >= 2 && !tried.contains(&group) && !raw_candidates.contains(&group) {
                raw_candidates.push(group);
            }
        }

        // Order key: (multi_callee, unfavorable_estimate, Reverse(priority), forced_raw_calls,
        // group_len, drop_set).
        let mut candidates: Vec<(bool, bool, usize, usize, BTreeSet<u16>)> = Vec::new();
        for drop_set in raw_candidates {
            let affected = transitive_callers(&drop_set);
            let mut unproven_or_raw_trees = 0usize;
            let mut max_raw_gain = 0usize;
            for &id in &affected {
                if (drop_set.contains(&id) || degraded.contains(&id))
                    && let Some(rt) = report_by_id.get(&id)
                    && !matches!(rt.check, TreeCheck::Omitted(_))
                {
                    if best_unproven.contains(&id) || rt.style != TreeStyle::Idiomatic {
                        unproven_or_raw_trees += 1;
                    }
                    max_raw_gain += rt.raw_statements;
                }
            }
            let mut forced_raw_calls = 0usize;
            for &callee in &drop_set {
                let Some(callee_tree) = model.tree(callee) else {
                    continue;
                };
                if let Some(callers) = direct_callers.get(&callee) {
                    for &caller in callers {
                        if drop_set.contains(&caller) || degraded.contains(&caller) {
                            continue;
                        }
                        if let Some(ct) = model.tree(caller)
                            && ct.omitted.is_none()
                            && plan.level(ct).idiomatic()
                            && (plan.inherits(ct) || plan.sim(ct) != callee_tree.sim_ctx)
                        {
                            forced_raw_calls += 1;
                        }
                    }
                }
            }
            let unfavorable = unproven_or_raw_trees == 0 && forced_raw_calls >= max_raw_gain;
            let net_upper = max_raw_gain.saturating_sub(forced_raw_calls);
            let priority = net_upper + unproven_or_raw_trees * 8;
            candidates.push((
                drop_set.len() > 1,
                unfavorable,
                priority,
                forced_raw_calls,
                drop_set,
            ));
        }
        candidates.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.3.cmp(&b.3))
                .then_with(|| a.4.len().cmp(&b.4.len()))
                .then_with(|| a.4.cmp(&b.4))
        });

        let mut improved = false;
        for (_, _, _, _, drop_set) in candidates {
            if builds_left == 0 {
                break;
            }
            tried.insert(drop_set.clone());

            let affected = transitive_callers(&drop_set);
            // Reset `drop_set` itself and degraded callers in `affected`: clean callers keep
            // their converged state unless losing `inherit` forces them down on `run_ladder`
            // (which invalidates their `restored` overrides before stepping down).
            let mut to_reset = drop_set.clone();
            for &id in &affected {
                if degraded.contains(&id) {
                    to_reset.insert(id);
                }
            }
            let mut cand_plan = plan.clone();
            cand_plan.inherit_blocked.extend(drop_set.iter().copied());
            let saved_trees = model.trees.clone();
            for &id in &to_reset {
                cand_plan.reset_tree(initial_plan, id);
                if let Some(pos) = model.trees.iter().position(|t| t.id == id) {
                    model.trees[pos] = initial_trees[pos].clone();
                }
            }

            struct TrialOutcome {
                unproven: Vec<u16>,
                pre_texts: BTreeMap<u16, String>,
                pre_checks: BTreeMap<u16, TreeCheck>,
                core: FinalizedCore,
                trees: Vec<DecompiledTree>,
            }
            let started = builds_left;
            // A lint in the trial charges its budget: what it reports depends on what is left.
            let pause = lint_memo::LintMemoPause::open();
            let guard = sims_antics::v2::TrialBudgetGuard::start(started);
            let trial_result: Option<TrialOutcome> =
                match run_ladder(model, &mut cand_plan, cache, None) {
                    Ok(conv)
                        if !sims_antics::v2::trial_exhausted()
                            && preserves_omissions(&model.trees, &saved_trees) =>
                    {
                        let cand =
                            restore_idioms_for(model, &mut cand_plan, cache, conv, Some(&affected));
                        // Provable no-op skip: if every non-`drop_set` tree generated the
                        // exact same text as `best`, all pre-finalization checks and unproven
                        // lists match, and every tree in `drop_set` already has the globally
                        // minimal cost (`Identical`, `Idiomatic`, 0 raw statements) in
                        // `best_trees`, finalizing cannot improve `report_cost`.
                        let provably_noop = !sims_antics::v2::trial_exhausted()
                            && cand.unproven == best_unproven
                            && cand.checks == best_pre_checks
                            && model.trees.iter().all(|t| {
                                drop_set.contains(&t.id)
                                    || cand.generated.tree_texts.get(&t.id)
                                        == best_pre_texts.get(&t.id)
                            })
                            && drop_set.iter().all(|id| {
                                report_by_id.get(id).is_some_and(|rt| {
                                    rt.style == TreeStyle::Idiomatic
                                        && rt.raw_statements == 0
                                        && matches!(rt.check, TreeCheck::Identical)
                                })
                            });
                        if sims_antics::v2::trial_exhausted() || provably_noop {
                            None
                        } else {
                            let unproven = cand.unproven.clone();
                            let pre_texts = cand.generated.tree_texts.clone();
                            let pre_checks = cand.checks.clone();
                            match finalize_core(model, &cand_plan, cache, cand).and_then(|core| {
                                let trees = strict_core_trees(model, &core)?;
                                Ok((core, trees))
                            }) {
                                Ok((core, trees))
                                    if !sims_antics::v2::trial_exhausted()
                                        && is_report_improvement(&trees, &best_trees) =>
                                {
                                    Some(TrialOutcome {
                                        unproven,
                                        pre_texts,
                                        pre_checks,
                                        core,
                                        trees,
                                    })
                                }
                                _ => None,
                            }
                        }
                    }
                    _ => None,
                };
            let (remaining, exhausted) = guard.finish();
            drop(pause);
            total_used += started.saturating_sub(remaining);
            let cap_left = CALLEE_INHERIT_MAX_BUILDS.saturating_sub(total_used);
            builds_left = remaining.min(cap_left);

            if !exhausted && let Some(outcome) = trial_result {
                *plan = cand_plan;
                best_unproven = outcome.unproven;
                best_pre_texts = outcome.pre_texts;
                best_pre_checks = outcome.pre_checks;
                best_core = outcome.core;
                best_trees = outcome.trees;
                tried.clear();
                builds_left = (builds_left + CALLEE_INHERIT_REFUND)
                    .min(CALLEE_INHERIT_BUILDS)
                    .min(cap_left);
                improved = true;
                break;
            }
            model.trees = saved_trees;
            if exhausted {
                break;
            }
        }
        if !improved {
            break;
        }
    }
    let report = finish_finalize_lift(model, best_core, cache)?;
    debug_assert_eq!(
        report_cost(&report.trees),
        report_cost(&best_trees),
        "strict_core_trees must match full finalization cost"
    );
    Ok(report)
}
