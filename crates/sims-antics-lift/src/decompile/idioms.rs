//! `std` RNG idioms, negation flips and tree renames.

use super::*;

/// The most rounds [`Model::same_exit_guards`] runs (each takes at most one guard a tree).
const SAME_EXIT_ROUNDS: usize = 3;

impl Model {
    /// In behavioral mode, the final `text` with `prefer_std_rng`'s rewrites
    /// ([`sims_antics_lint::lint_v2_behavioral_idioms`], the rule `lint` shares): a draw into a
    /// plain local only the next `if` reads is written `if one_in(n)` / `coin_flip()` /
    /// `chance_percent(p)`. The helper draws into a local of its own, so the bytes differ (and
    /// the tree's `locals = N` pin goes, so it can take the slot): a rewrite is kept only as
    /// [`Self::flip_negations`] keeps a flip (only in a tree whose BHAV code proves
    /// `Equivalent` or `Identical` before and after, per-tree bisection, every tree's reported
    /// verdict standing as it did, [`same_standing`]), and only if no lint rule reports more.
    pub(super) fn std_rng_idioms(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("random(&mut ") {
            return (text, recompiled, checks);
        }
        self.behavioral_rewrites(
            text,
            (recompiled, checks),
            cache,
            sims_antics_lint::PREFER_STD_RNG,
            true,
        )
    }

    /// In behavioral mode, the final `text` with `if_same_then_else`'s collapses
    /// ([`sims_antics_lint::lint_v2_behavioral_idioms`], the rule `lint` shares): `if c { A }
    /// else { A }` with a pure `c` is `A`. The test node goes, so the bytes differ: each is
    /// kept as [`Self::std_rng_idioms`] keeps a rewrite (per-tree proof, every reported verdict
    /// standing as it did, no lint rule reporting more).
    pub(super) fn if_same_collapses(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("} else {") {
            return (text, recompiled, checks);
        }
        self.behavioral_rewrites(
            text,
            (recompiled, checks),
            cache,
            sims_antics_lint::IF_SAME_THEN_ELSE,
            false,
        )
    }

    /// In behavioral mode, the final `text` with `constant_slot_param`'s folds
    /// ([`sims_antics_lint::lint_v2_behavioral_idioms`], the rule `lint` shares): each
    /// argument word's slot-parameter uses that only `param[i] = K;` reaches are `to(K)`, and
    /// its writes go when nothing else reads it. The operand mode changes, so the bytes
    /// differ: each word's fold is kept as [`Self::std_rng_idioms`] keeps a rewrite (per-tree
    /// proof, every reported verdict standing as it did, no lint rule reporting more).
    pub(super) fn const_slot_params(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("::to") {
            return (text, recompiled, checks);
        }
        self.behavioral_rewrites(
            text,
            (recompiled, checks),
            cache,
            sims_antics_lint::CONSTANT_SLOT_PARAM,
            false,
        )
    }

    /// In behavioral mode, the final `text` with `manual_range_loop`'s rewrites
    /// ([`sims_antics_lint::lint_v2_behavioral_idioms`], the rule `lint` shares): a counter that
    /// only counts hand-written bottom-tested loops counts range loops instead. The `for`
    /// counter is declared where its loop is, so its frame word may land elsewhere and the
    /// bytes differ: each is kept as [`Self::std_rng_idioms`] keeps a rewrite (per-tree proof,
    /// every reported verdict standing as it did, no lint rule reporting more). Those that build the same bytes are also written by [`Self::range_loops`].
    pub(super) fn range_loops_behavioral(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || (!text.contains("inc_lt(&mut ") && !text.contains("dec_gt(&mut ")) {
            return (text, recompiled, checks);
        }
        self.behavioral_rewrites(
            text,
            (recompiled, checks),
            cache,
            sims_antics_lint::MANUAL_RANGE_LOOP,
            false,
        )
    }

    /// In behavioral mode, the final `text` with `needless_if`'s deletions
    /// ([`sims_antics_lint::lint_v2_behavioral_idioms`], the rule `lint` shares): `if c {}` with
    /// a pure `c` and no `else` goes. The test node goes, so the bytes differ: each is kept as
    /// [`Self::std_rng_idioms`] keeps a rewrite (per-tree proof, every reported verdict
    /// standing as it did, no lint rule reporting more).
    pub(super) fn needless_ifs(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("if ") {
            return (text, recompiled, checks);
        }
        self.behavioral_rewrites(
            text,
            (recompiled, checks),
            cache,
            sims_antics_lint::NEEDLESS_IF,
            false,
        )
    }

    /// In behavioral mode, the final `text` with `short_same_exit_guard`'s rewrites
    /// ([`sims_antics_lint::lint_v2_behavioral_idioms`]): a guard returning the value a
    /// `-> bool` body's tail returns, before a short body, is the `if` it stands for (`if c {
    /// return V; } A V` is `if !c { A } V`, a `let .. else` is an `if let`, and a guard with
    /// nothing after it goes, its condition's call kept as `let _ = f(..);`). The guard's exit
    /// node goes, so the bytes differ: each is kept as [`Self::behavioral_fixes_in`] keeps a
    /// relative rewrite (a tree reported `Inconclusive` takes one where its rebuilt code is
    /// proven to behave as the build before it did). A tree takes one guard per round, so the
    /// pass runs until none is kept.
    pub(super) fn same_exit_guards(
        &self,
        mut text: String,
        (mut recompiled, mut checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("return ") {
            return (text, recompiled, checks);
        }
        for _ in 0..SAME_EXIT_ROUNDS {
            let before = text.clone();
            let fixes = behavioral_candidates(&text, sims_antics_lint::SHORT_SAME_EXIT_GUARD);
            (text, recompiled, checks) =
                self.behavioral_fixes_in(text, (recompiled, checks), cache, fixes, false, true);
            if text == before || sims_antics::v2::trial_exhausted() {
                break;
            }
        }
        (text, recompiled, checks)
    }

    /// The candidates of behavioral-only rule `rule`, each kept only where its tree's proof
    /// holds (see [`Self::std_rng_idioms`]). `unpin`: a tree tried drops its `locals = N` pin
    /// (the rewrite may take a local of its own).
    fn behavioral_rewrites(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
        rule: &'static str,
        unpin: bool,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        let fixes = behavioral_candidates(&text, rule);
        self.behavioral_fixes(text, (recompiled, checks), cache, fixes, unpin)
    }

    /// [`Self::behavioral_rewrites`] for the candidate `fixes` given: each in the tree its
    /// first edit that writes text starts in (a deletion from the end of the statement before,
    /// just after one of its tokens), kept per tree as that keeps a rewrite.
    pub(super) fn behavioral_fixes(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
        fixes: Vec<sims_antics_lint::LintFix>,
        unpin: bool,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        self.behavioral_fixes_in(text, (recompiled, checks), cache, fixes, unpin, false)
    }

    /// [`Self::behavioral_fixes`], and with `relative` a tree reported `Inconclusive` takes
    /// its rewrites too where [`Self::rebuild_equivalent`] proves its rebuilt code behaves as
    /// the build before them did (a relative proof: its verdict against the original cannot
    /// get worse). With `relative`, a verdict may then improve; none may get worse, and an
    /// `Inconclusive` tree may report another reason.
    pub(super) fn behavioral_fixes_in(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
        fixes: Vec<sims_antics_lint::LintFix>,
        unpin: bool,
        relative: bool,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        use sims_antics::v2::lexer::tokenize;
        use sims_antics_lint::{LintFix, apply_fix_plan_raw, lint_v2_source};
        if fixes.is_empty() {
            return (text, recompiled, checks);
        }
        let Ok(tokens) = tokenize(&text) else {
            return (text, recompiled, checks);
        };
        let offsets = TokenOffsets::new(&text);
        let trees = token_trees(&tokens);
        let tree_at: BTreeMap<usize, u16> = tokens
            .iter()
            .zip(&trees)
            .filter_map(|(t, tree)| Some((offsets.of(t)?, (*tree)?)))
            .collect();
        self.refresh_incremental_base(&text, &recompiled.iff_bytes);
        let mut by_tree: BTreeMap<u16, Vec<LintFix>> = BTreeMap::new();
        for fix in fixes {
            // The test's edit starts in the tree: at one of its tokens, or (a deletion from
            // the end of the statement before) just after one.
            if let Some(&tree) = fix
                .edits
                .iter()
                .find(|e| !e.replacement.is_empty())
                .or(fix.edits.first())
                .and_then(|e| tree_at.range(..=e.start).next_back())
                .map(|(_, tree)| tree)
            {
                by_tree.entry(tree).or_default().push(fix);
            }
        }
        let mut todo: BTreeMap<u16, Vec<Vec<LintFix>>> = BTreeMap::new();
        // Trees proven against the build before the rewrites, not against the original.
        let mut relative_ids: BTreeSet<u16> = BTreeSet::new();
        // In strict mode a tree reported `Identical` takes a rewrite only where it stays
        // `Identical`; behavioral mode compares no bytes, so a proof is a proof
        // ([`same_standing`]).
        let identical: BTreeSet<u16> = checks
            .iter()
            .filter(|(_, c)| !self.behavioral && matches!(c, TreeCheck::Identical))
            .map(|(&id, _)| id)
            .collect();
        for (id, fixes) in by_tree {
            if !checks.contains_key(&id) {
                continue;
            }
            let Some(t) = self.tree(id).filter(|t| t.omitted.is_none()) else {
                continue;
            };
            if matches!(
                self.check_tree(t, &recompiled, cache),
                TreeCheck::Equivalent | TreeCheck::Identical
            ) {
                todo.insert(id, vec![fixes]);
            } else if relative && matches!(checks.get(&id), Some(TreeCheck::Inconclusive(_))) {
                relative_ids.insert(id);
                todo.insert(id, vec![fixes]);
            }
        }
        if todo.is_empty() {
            return (text, recompiled, checks);
        }
        // The helper's local is one more than a tree may pin: each tree tried drops its pin.
        let unpins: BTreeMap<u16, LintFix> = todo
            .keys()
            .filter(|_| unpin)
            .filter_map(|&id| {
                unpin_tree_locals(&text, &tokens, &offsets, id).map(|e| {
                    (
                        id,
                        LintFix {
                            edits: vec![e],
                            imports: Vec::new(),
                            applicability: sims_antics_lint::Applicability::MachineApplicable,
                        },
                    )
                })
            })
            .collect();
        let apply = |fixes: &[&LintFix], trees: &mut dyn Iterator<Item = u16>| -> Option<String> {
            let mut all = fixes.to_vec();
            all.extend(trees.filter_map(|id| unpins.get(&id)));
            apply_fix_plan_raw(&text, &all).ok().map(|p| p.source)
        };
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
        let split = |todo: &mut BTreeMap<u16, Vec<Vec<LintFix>>>, id: u16, chunk: Vec<LintFix>| {
            if chunk.len() > 1 {
                let mid = chunk.len() / 2;
                let (a, b) = chunk.split_at(mid);
                let stack = todo.entry(id).or_default();
                stack.push(b.to_vec());
                stack.push(a.to_vec());
            }
        };
        let mut kept: BTreeMap<u16, Vec<LintFix>> = BTreeMap::new();
        for _ in 0..NEGATION_BUILDS {
            let mut active: Vec<(u16, Vec<LintFix>)> = Vec::new();
            let ids: Vec<u16> = todo.keys().copied().collect();
            for id in ids {
                if let Some(stack) = todo.get_mut(&id) {
                    if let Some(chunk) = stack.pop() {
                        active.push((id, chunk));
                    }
                    if stack.is_empty() {
                        todo.remove(&id);
                    }
                }
            }
            if active.is_empty() {
                break;
            }
            let mut trial: Vec<&LintFix> = kept.values().flatten().collect();
            for (_, chunk) in &active {
                trial.extend(chunk.iter());
            }
            let Some(rebuilt) = apply(
                &trial,
                &mut kept.keys().chain(active.iter().map(|(id, _)| id)).copied(),
            )
            .and_then(|t| self.compile(&t).ok()) else {
                for (id, chunk) in active {
                    split(&mut todo, id, chunk);
                }
                continue;
            };
            for (id, chunk) in active {
                let ok = self.tree(id).is_some_and(|t| {
                    if relative_ids.contains(&id) {
                        return self.rebuild_equivalent(t, &recompiled, &rebuilt);
                    }
                    match self.check_tree(t, &rebuilt, cache) {
                        TreeCheck::Identical => true,
                        TreeCheck::Equivalent => !identical.contains(&id),
                        _ => false,
                    }
                });
                if ok {
                    kept.entry(id).or_default().extend(chunk);
                } else {
                    split(&mut todo, id, chunk);
                }
            }
        }
        let final_fixes: Vec<&LintFix> = kept.values().flatten().collect();
        if final_fixes.is_empty() {
            return (text, recompiled, checks);
        }
        let Some(edited) = apply(&final_fixes, &mut kept.keys().copied()) else {
            return (text, recompiled, checks);
        };
        let lint_ok = match (lint_counts(&text), lint_counts(&edited)) {
            (Some(before), Some(after)) => after
                .iter()
                .all(|(rule, &n)| n <= before.get(rule).copied().unwrap_or(0)),
            _ => false,
        };
        if !lint_ok {
            return (text, recompiled, checks);
        }
        let Ok(rebuilt) = self.compile(&edited) else {
            return (text, recompiled, checks);
        };
        let (new_checks, _) = self.check_all(&rebuilt, cache);
        let codes_proven = kept.keys().all(|&id| {
            self.tree(id).is_some_and(|t| {
                if relative_ids.contains(&id) {
                    return self.rebuild_equivalent(t, &recompiled, &rebuilt);
                }
                matches!(
                    self.check_tree(t, &rebuilt, cache),
                    TreeCheck::Equivalent | TreeCheck::Identical
                )
            })
        });
        let verdicts_kept = if relative {
            no_verdict_regressed(&checks, &new_checks, self.behavioral)
        } else {
            same_verdicts(&checks, &new_checks, self.behavioral)
        };
        if verdicts_kept && codes_proven {
            (edited, rebuilt, new_checks)
        } else {
            (text, recompiled, checks)
        }
    }

    /// Behavioral: each private always-`true` tree `prefer_void_fn` leaves `-> bool` written
    /// as the void `fn` it is ([`sims_antics_lint::void_helper_candidates`]'s rewrite):
    /// - one some call of which is `f(..)?;`: the `?` goes. Its false exit is dead, since the
    ///   callee never returns `false` ([`sims_antics_verify::verify::never_false_trees`]: the
    ///   behavioral checker knows so of each build's private trees), but the caller's node is
    ///   not the same bytes;
    /// - one nothing in the file calls, when it is a TTAB action nothing else runs
    ///   ([`Model::void_actions`]: never a guard, callback, name-table entry, library callee
    ///   or lifecycle tree, whose result something reads). Its bytes do not change.
    ///
    /// All trees at once, or else one at a time: kept where every tree of the rebuild is
    /// proven to behave as in the build before it ([`Self::rebuild_equivalent`]), no verdict gets worse and no lint
    /// rule reports more.
    pub(super) fn behavioral_void_fns(
        &self,
        mut text: String,
        (mut recompiled, mut checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        use sims_antics_lint::{
            Applicability, LintFix, apply_fix_plan_raw, void_helper_candidates,
        };
        if !self.behavioral || !text.contains("-> bool") {
            return (text, recompiled, checks);
        }
        // A template another file declares may call the tree (the lift writes none).
        let Ok(ast) = sims_antics::v2::parser::parse_v2_file(&text) else {
            return (text, recompiled, checks);
        };
        if ast.items.iter().any(
            |i| matches!(i, sims_antics::v2::ast::V2Item::Object(o) if o.from_template.is_some()),
        ) {
            return (text, recompiled, checks);
        }
        let wanted = |c: &sims_antics_lint::VoidHelperCandidate| {
            PRIVATE_TREES.contains(&c.id)
                && (c.tries != 0 || (c.calls == 0 && self.void_actions.contains(&c.id)))
        };
        let ids: Vec<u16> = void_helper_candidates(&text)
            .iter()
            .filter(|c| wanted(c))
            .map(|c| c.id)
            .collect();
        // All at once (each candidate is found again in `text`, whose offsets move with each
        // rewrite kept), then, when that is refused, one at a time.
        let mut batches: Vec<Vec<u16>> = vec![ids.clone()];
        if ids.len() > 1 {
            batches.extend(ids.iter().map(|&id| vec![id]));
        }
        for batch in batches {
            if sims_antics::v2::trial_exhausted() {
                break;
            }
            let fixes: Vec<LintFix> = void_helper_candidates(&text)
                .into_iter()
                .filter(|c| batch.contains(&c.id) && wanted(c))
                .map(|c| LintFix {
                    edits: c.edits,
                    imports: Vec::new(),
                    applicability: Applicability::MaybeIncorrect,
                })
                .collect();
            if fixes.is_empty() {
                continue;
            }
            let all: Vec<&LintFix> = fixes.iter().collect();
            let Ok(edited) = apply_fix_plan_raw(&text, &all).map(|p| p.source) else {
                continue;
            };
            if !lint_counts_kept(&text, &edited) {
                continue;
            }
            self.refresh_incremental_base(&text, &recompiled.iff_bytes);
            let Ok(rebuilt) = self.compile(&edited) else {
                continue;
            };
            let proven = self.trees.iter().filter(|t| t.omitted.is_none()).all(|t| {
                match (recompiled.trees.get(&t.id), rebuilt.trees.get(&t.id)) {
                    (None, None) => true,
                    (Some(_), Some(_)) => self.rebuild_equivalent(t, &recompiled, &rebuilt),
                    _ => false,
                }
            });
            if !proven {
                continue;
            }
            let (new_checks, _) = self.check_all(&rebuilt, cache);
            if no_verdict_regressed(&checks, &new_checks, true) {
                (text, recompiled, checks) = (edited, rebuilt, new_checks);
                if batch.len() > 1 {
                    break;
                }
            }
        }
        (text, recompiled, checks)
    }

    /// In behavioral mode, the final `text` with `!(a op b)` tests written as the flipped
    /// comparison (`a <= b` for `!(a > b)`). The flip is the opposite compare node with its
    /// branches swapped back, so it changes the node's own result: it is taken only where
    /// `verify/live.rs` (with `observe_last_result: true` unchanged) formally proves the tree's
    /// BHAV code equivalent:
    /// - (in strict mode) never in a tree reported `Identical`, which would regress to
    ///   `Equivalent` (behavioral mode compares no bytes: [`same_standing`]), and never
    ///   in a tree whose direct BHAV proof (`check_tree`) is not `Equivalent` or `Identical`
    ///   (trees whose BHAV code IS proven `Equivalent` and only masked by a settled resource /
    ///   object / sound gap remain eligible so long as their post-flip BHAV code still proves
    ///   `Equivalent` and their reported verdict does not change);
    /// - per-tree bisection keeps all provably equivalent flips in a tree even when another
    ///   flip in the same tree is observable;
    /// - no flip is kept unless every tree's reported verdict stands as it did too.
    ///
    /// In a tree reported `Inconclusive` (since v2.36) a flip is also taken on `lint`'s proof:
    /// `negated_comparison` reports it when lowering finds both successors overwrite the last
    /// result before anything reads it, in every copy lowered, so no run observes the node's
    /// opposite result. The tree must stay `Inconclusive`; if the build or any other verdict
    /// changes, only the checker's flips are kept.
    ///
    /// Strict mode keeps every `!(a op b)`: the flipped node is never the same bytes.
    pub(super) fn flip_negations(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral {
            return (text, recompiled, checks);
        }
        self.refresh_incremental_base(&text, &recompiled.iff_bytes);
        let all_flips = negated_comparisons(&text);
        if all_flips.is_empty() {
            return (text, recompiled, checks);
        }
        // In a tree reported `Inconclusive` the checker cannot prove a flip, but `lint` may:
        // `negated_comparison` reports one whose both successors overwrite the last result
        // before anything reads it (lowering's own liveness, in every copy lowered), so the
        // flip changes nothing a run observes. Those are kept on that proof.
        let lint_starts: BTreeSet<usize> = if all_flips
            .iter()
            .any(|f| matches!(checks.get(&f.tree), Some(TreeCheck::Inconclusive(_))))
        {
            sims_antics_lint::lint_v2_no_byte_trials(&text, "decompiled.antics")
                .map(|diags| {
                    diags
                        .iter()
                        .filter(|d| d.rule == sims_antics_lint::NEGATED_COMPARISON)
                        .filter_map(|d| d.fix.as_ref()?.edits.first().map(|e| e.start))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            BTreeSet::new()
        };
        let lint_flips: Vec<Flip> = all_flips
            .iter()
            .filter(|f| {
                lint_starts.contains(&f.range.start)
                    && matches!(checks.get(&f.tree), Some(TreeCheck::Inconclusive(_)))
            })
            .cloned()
            .collect();
        let mut by_tree: BTreeMap<u16, Vec<Flip>> = BTreeMap::new();
        for f in all_flips {
            by_tree.entry(f.tree).or_default().push(f);
        }
        // Only trees whose direct BHAV code proof is already `Equivalent` or `Identical`; in
        // strict mode none reported `Identical` (no `Identical -> Equivalent` regression).
        let mut todo: BTreeMap<u16, Vec<Vec<Flip>>> = BTreeMap::new();
        for (id, flips) in by_tree {
            let frozen = !self.behavioral && matches!(checks.get(&id), Some(TreeCheck::Identical));
            if frozen || !checks.contains_key(&id) {
                continue;
            }
            let Some(t) = self.tree(id).filter(|t| t.omitted.is_none()) else {
                continue;
            };
            if matches!(
                self.check_tree(t, &recompiled, cache),
                TreeCheck::Equivalent | TreeCheck::Identical
            ) {
                todo.insert(id, vec![flips]);
            }
        }
        if todo.is_empty() && lint_flips.is_empty() {
            return (text, recompiled, checks);
        }

        let apply_flips = |flips: &[&Flip]| -> String {
            let mut sorted: Vec<&Flip> = flips.to_vec();
            sorted.sort_by_key(|f| std::cmp::Reverse(f.range.start));
            let mut out = text.clone();
            for f in sorted {
                out.replace_range(f.range.clone(), &f.text);
            }
            out
        };

        let mut kept: BTreeMap<u16, Vec<Flip>> = BTreeMap::new();
        for _ in 0..NEGATION_BUILDS {
            let mut active: Vec<(u16, Vec<Flip>)> = Vec::new();
            let ids: Vec<u16> = todo.keys().copied().collect();
            for id in ids {
                if let Some(stack) = todo.get_mut(&id) {
                    if let Some(chunk) = stack.pop() {
                        active.push((id, chunk));
                    }
                    if stack.is_empty() {
                        todo.remove(&id);
                    }
                }
            }
            if active.is_empty() {
                break;
            }
            let mut trial: Vec<&Flip> = kept.values().flat_map(|v| v.iter()).collect();
            for (_, chunk) in &active {
                trial.extend(chunk.iter());
            }
            let flipped = apply_flips(&trial);
            let Ok(rebuilt) = self.compile(&flipped) else {
                for (id, chunk) in active {
                    if chunk.len() > 1 {
                        let mid = chunk.len() / 2;
                        let (a, b) = chunk.split_at(mid);
                        let stack = todo.entry(id).or_default();
                        stack.push(b.to_vec());
                        stack.push(a.to_vec());
                    }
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
        let proven: Vec<&Flip> = kept.values().flat_map(|v| v.iter()).collect();
        let mut with_lint = proven.clone();
        with_lint.extend(
            lint_flips
                .iter()
                .filter(|l| !proven.iter().any(|p| p.range.start == l.range.start)),
        );
        let lint_trees: BTreeSet<u16> = lint_flips.iter().map(|f| f.tree).collect();
        // The lint-proven flips with the checker's, then the checker's alone.
        for (final_flips, lint) in [(with_lint, true), (proven, false)] {
            if final_flips.is_empty() || (lint && lint_flips.is_empty()) {
                continue;
            }
            let flipped = apply_flips(&final_flips);
            let Ok(rebuilt) = self.compile(&flipped) else {
                continue;
            };
            let (new_checks, _) = self.check_all(&rebuilt, cache);
            // A lint-proven tree stays `Inconclusive` (its reason may read differently); every
            // other verdict is unchanged.
            let verdicts_preserved = new_checks.len() == checks.len()
                && new_checks
                    .iter()
                    .all(|(id, new)| match (checks.get(id), new) {
                        (Some(TreeCheck::Inconclusive(_)), TreeCheck::Inconclusive(_)) => {
                            lint && lint_trees.contains(id) || checks.get(id) == Some(new)
                        }
                        (Some(old), new) => same_standing(old, new, self.behavioral),
                        (None, _) => false,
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
                return (flipped, rebuilt, new_checks);
            }
        }
        (text, recompiled, checks)
    }

    /// The final `text` with an `allow` above each `!(a op b)` lint `negated_comparison`
    /// still reports: one the lift keeps on purpose, as the original's compare node (strict
    /// mode keeps every node's bytes, and behavioral mode flips one only where the tree's
    /// check proves it). Unchanged when the result does not lint cleaner.
    pub(super) fn allow_kept_negations(&self, text: String) -> String {
        use sims_antics_lint::{NEGATED_COMPARISON, lint_v2_no_byte_trials};
        // Cheap first: a file with no negated test needs no lint run.
        if !text.contains("!(") {
            return text;
        }
        let Ok(before) = lint_v2_no_byte_trials(&text, "decompiled.antics") else {
            return text;
        };
        let lines: BTreeSet<usize> = before
            .iter()
            .filter(|d| d.rule == NEGATED_COMPARISON)
            .map(|d| d.line)
            .collect();
        if lines.is_empty() {
            return text;
        }
        let mut out = String::with_capacity(text.len());
        for (n, line) in text.split_inclusive('\n').enumerate() {
            if lines.contains(&(n + 1)) {
                let indent = &line[..line.len() - line.trim_start().len()];
                out.push_str(&format!(
                    "{indent}// antics-lint: allow({NEGATED_COMPARISON}): the original's compare node, kept as it is\n"
                ));
            }
            out.push_str(line);
        }
        match lint_v2_no_byte_trials(&out, "decompiled.antics") {
            Ok(after)
                if after.len() + lines.len() <= before.len()
                    && after.iter().all(|d| d.rule != NEGATED_COMPARISON) =>
            {
                out
            }
            _ => text,
        }
    }

    /// `(ident, short name)` for each tree that may drop its `_{id}` suffix: its label's
    /// `snake_case` form is no other tree's, is no word of `text` (a local, state, sound,
    /// constant or declaration), and is not reserved ([`reserved_tree_names`]).
    pub(super) fn tree_renames(&self, text: &str) -> Vec<(String, String)> {
        let short = |t: &TreeModel| {
            t.ident
                .strip_suffix(&format!("_{}", t.id))
                .filter(|base| !base.is_empty())
                .map(str::to_owned)
        };
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for t in &self.trees {
            if let Some(base) = short(t) {
                *count.entry(base).or_default() += 1;
            }
        }
        let Some(used) = code_words(text) else {
            return Vec::new();
        };
        let reserved = reserved_tree_names();
        self.trees
            .iter()
            .filter_map(|t| {
                let base = short(t)?;
                (count[&base] == 1
                    && !used.contains(base.as_str())
                    && !reserved.contains(base.as_str())
                    && !sims_antics::parser::is_reserved_ident(&base)
                    && used.contains(t.ident.as_str()))
                .then(|| (t.ident.clone(), base))
            })
            .collect()
    }
}

/// Whether no rule that gates the lift's rewrites
/// ([`sims_antics_lint::gates_lift_rewrites`]) reports more in `after` than in `before`.
fn lint_counts_kept(before: &str, after: &str) -> bool {
    let counts = |t: &str| -> Option<BTreeMap<&'static str, usize>> {
        let diags = sims_antics_lint::lint_v2_source(t, "decompiled.antics").ok()?;
        let mut m = BTreeMap::new();
        for d in diags {
            if sims_antics_lint::gates_lift_rewrites(d.rule) {
                *m.entry(d.rule).or_insert(0) += 1;
            }
        }
        Some(m)
    };
    match (counts(before), counts(after)) {
        (Some(b), Some(a)) => a
            .iter()
            .all(|(rule, &n)| n <= b.get(rule).copied().unwrap_or(0)),
        _ => false,
    }
}

/// The fixes behavioral-only rule `rule` offers for `text`
/// ([`sims_antics_lint::lint_v2_behavioral_idioms`]).
fn behavioral_candidates(text: &str, rule: &str) -> Vec<sims_antics_lint::LintFix> {
    sims_antics_lint::lint_v2_behavioral_idioms(text, "decompiled.antics")
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.rule == rule)
        .filter_map(|d| d.fix)
        .collect()
}

/// Whether verdict `new` stands as `old` does: the same verdict, or (in behavioral mode, which
/// compares no bytes) `Identical` and `Equivalent` either way, both a proof that the tree
/// behaves as the original does.
pub(super) fn same_standing(old: &TreeCheck, new: &TreeCheck, behavioral: bool) -> bool {
    old == new
        || (behavioral
            && matches!(old, TreeCheck::Identical | TreeCheck::Equivalent)
            && matches!(new, TreeCheck::Identical | TreeCheck::Equivalent))
}

/// Whether `after` reports every tree `before` does, each as it stood ([`same_standing`]).
pub(super) fn same_verdicts(
    before: &BTreeMap<u16, TreeCheck>,
    after: &BTreeMap<u16, TreeCheck>,
    behavioral: bool,
) -> bool {
    before.len() == after.len()
        && before.iter().all(|(id, b)| {
            after
                .get(id)
                .is_some_and(|a| same_standing(b, a, behavioral))
        })
}

/// Whether `after` reports every tree `before` does, none worse: `Identical` stays
/// `Identical` (in behavioral mode, proven: [`same_standing`]), `Equivalent` stays proven,
/// and an `Inconclusive` tree may report another reason or a proof.
pub(super) fn no_verdict_regressed(
    before: &BTreeMap<u16, TreeCheck>,
    after: &BTreeMap<u16, TreeCheck>,
    behavioral: bool,
) -> bool {
    let rank = |c: &TreeCheck| match c {
        TreeCheck::Identical if !behavioral => 3,
        TreeCheck::Identical => 2,
        TreeCheck::Equivalent => 2,
        TreeCheck::Inconclusive(_) => 1,
        _ => 0,
    };
    before.len() == after.len()
        && before.iter().all(|(id, b)| {
            after.get(id).is_some_and(|a| match (b, a) {
                (TreeCheck::Inconclusive(_), _)
                | (TreeCheck::Identical | TreeCheck::Equivalent, _) => rank(a) >= rank(b),
                _ => a == b,
            })
        })
}
