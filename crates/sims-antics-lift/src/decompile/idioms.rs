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
        self.behavioral_fixes_gated(
            text,
            (recompiled, checks),
            cache,
            fixes,
            (unpin, relative),
            &[],
        )
    }

    /// [`Self::behavioral_fixes_in`] (`unpin`, `relative`), where the rules in `ungated` may
    /// also report more: the joins a common-tail hoist leaves (`if a { if b { .. } }`), which
    /// [`Self::final_common_tails`] settles in its next rounds.
    pub(super) fn behavioral_fixes_gated(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
        fixes: Vec<sims_antics_lint::LintFix>,
        (unpin, relative): (bool, bool),
        ungated: &[&str],
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        self.behavioral_fixes_accepting(
            text,
            (recompiled, checks),
            cache,
            fixes,
            ((unpin, relative), ungated),
            &|_, _| true,
        )
    }

    /// [`Self::behavioral_fixes_gated`], where a tree keeps its rewrites only where `accept`
    /// also holds of it: `accept(id, rebuilt)` for tree `id` of the build `rebuilt` holding
    /// them (an inlined binding's tree takes no more nodes or locals, v3.3 Wave 7F).
    pub(super) fn behavioral_fixes_accepting(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
        fixes: Vec<sims_antics_lint::LintFix>,
        ((unpin, relative), ungated): ((bool, bool), &[&str]),
        accept: &dyn Fn(u16, &RecompiledFile) -> bool,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        use sims_antics::v2::lexer::tokenize;
        use sims_antics_lint::{LintFix, apply_fix_plan_raw};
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
        // A tree's one fix in a joint trial that does not build, tried alone once the trees
        // tried together are done (another tree's fix may be the one that does not build).
        let mut alone: Vec<(u16, Vec<LintFix>)> = Vec::new();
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
                let Some(next) = alone.pop() else {
                    break;
                };
                active.push(next);
            }
            let joint = active.len() > 1;
            let mut trial: Vec<&LintFix> = kept.values().flatten().collect();
            for (_, chunk) in &active {
                trial.extend(chunk.iter());
            }
            let candidate = apply(
                &trial,
                &mut kept.keys().chain(active.iter().map(|(id, _)| id)).copied(),
            );
            let built = match candidate.as_deref().map(|t| (t, self.compile(t))) {
                Some((_, Ok(rebuilt))) => Some(rebuilt),
                Some((t, Err(failure))) => {
                    // A build error naming a tree of a joint trial blames that tree alone:
                    // its chunk is split (one fix is tried alone later), and the other trees
                    // go again unchanged.
                    let blamed = match failure {
                        labels::Failure::Air { tree, .. } => tree,
                        labels::Failure::V2 { line, .. } => line.and_then(|l| tree_at_line(t, l)),
                        labels::Failure::Budget => None,
                    }
                    .filter(|b| joint && active.iter().any(|(id, _)| id == b));
                    if let Some(b) = blamed {
                        for (id, chunk) in active {
                            if id != b {
                                todo.entry(id).or_default().push(chunk);
                            } else if chunk.len() == 1 {
                                alone.push((id, chunk));
                            } else {
                                split(&mut todo, id, chunk);
                            }
                        }
                        continue;
                    }
                    None
                }
                None => None,
            };
            let Some(rebuilt) = built else {
                for (id, chunk) in active {
                    if joint && chunk.len() == 1 {
                        alone.push((id, chunk));
                    } else {
                        split(&mut todo, id, chunk);
                    }
                }
                continue;
            };
            for (id, chunk) in active {
                let ok = accept(id, &rebuilt)
                    && self.tree(id).is_some_and(|t| {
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
        // No gated rule may report more in the file. Where one does, each tree it reports more
        // in gives up all its rewrites and the others stand without them: one tree's new
        // finding does not cost every tree its proven rewrites. A grown count no kept tree
        // shows (a finding outside a tree, or one that moved) gives up the lot.
        let Some(before) = gated_counts_by_tree(&text, ungated) else {
            return (text, recompiled, checks);
        };
        let mut edited = None;
        for _ in 0..=LINT_DROP_ROUNDS {
            let final_fixes: Vec<&LintFix> = kept.values().flatten().collect();
            let Some(candidate) = (!final_fixes.is_empty())
                .then(|| apply(&final_fixes, &mut kept.keys().copied()))
                .flatten()
            else {
                return (text, recompiled, checks);
            };
            // Behavioral: a size `allow` a rewrite leaves stale becomes its note.
            let candidate = if self.behavioral {
                stale_size_notes(candidate)
            } else {
                candidate
            };
            let Some(after) = gated_counts_by_tree(&candidate, ungated) else {
                return (text, recompiled, checks);
            };
            let by_rule = |m: &BTreeMap<(Option<u16>, &'static str), usize>| {
                let mut r: BTreeMap<&'static str, usize> = BTreeMap::new();
                for ((_, rule), n) in m {
                    *r.entry(*rule).or_insert(0) += n;
                }
                r
            };
            let (rules_before, rules_after) = (by_rule(&before), by_rule(&after));
            let grown: BTreeSet<&'static str> = rules_after
                .iter()
                .filter(|(rule, n)| **n > rules_before.get(*rule).copied().unwrap_or(0))
                .map(|(rule, _)| *rule)
                .collect();
            if grown.is_empty() {
                edited = Some(candidate);
                break;
            }
            // The trees a grown rule reports more in.
            let worse: BTreeSet<Option<u16>> = after
                .iter()
                .filter(|((_, rule), _)| grown.contains(rule))
                .filter(|(key, n)| **n > before.get(*key).copied().unwrap_or(0))
                .map(|((tree, _), _)| *tree)
                .collect();
            if worse.is_empty()
                || worse
                    .iter()
                    .any(|t| !t.is_some_and(|t| kept.contains_key(&t)))
            {
                return (text, recompiled, checks);
            }
            kept.retain(|id, _| !worse.contains(&Some(*id)));
        }
        let Some(edited) = edited else {
            return (text, recompiled, checks);
        };
        let Ok(rebuilt) = self.compile(&edited) else {
            return (text, recompiled, checks);
        };
        let (new_checks, _) = self.check_all(&rebuilt, cache);
        let codes_proven = kept.keys().all(|&id| {
            accept(id, &rebuilt)
                && self.tree(id).is_some_and(|t| {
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
    /// branches swapped back: it reads the same operands and takes the same branch, and only
    /// the node's own result (the thread's last branch result) differs, which the behavioral
    /// relation never observes (Wave 5D-4). So every flip is tried at once, and the build is
    /// still checked, since a flipped test need not lower to one node:
    /// - a tree whose BHAV code is proven (`check_tree`: `Equivalent` or `Identical`) takes
    ///   its flips where its rebuilt code is proven too;
    /// - a tree reported `Inconclusive` takes them where [`Self::rebuild_equivalent`] proves
    ///   its rebuilt code behaves as the build before the flips did (a relative proof);
    /// - a tree that fails is bisected (per-tree halves, [`NEGATION_BUILDS`] rounds of proofs,
    ///   a build failing in one tree bisecting that tree's alone), and no flip is kept unless
    ///   no tree's reported verdict gets worse ([`no_verdict_regressed`]).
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
        let mut by_tree: BTreeMap<u16, Vec<Flip>> = BTreeMap::new();
        for f in negated_comparisons(&text) {
            by_tree.entry(f.tree).or_default().push(f);
        }
        // Each tree's flips, and the trees proven against the build before them.
        let mut todo: BTreeMap<u16, Vec<Vec<Flip>>> = BTreeMap::new();
        let mut relative: BTreeSet<u16> = BTreeSet::new();
        for (id, flips) in by_tree {
            let Some(t) = self.tree(id).filter(|t| t.omitted.is_none()) else {
                continue;
            };
            match checks.get(&id) {
                None => continue,
                Some(TreeCheck::Inconclusive(_)) => {
                    relative.insert(id);
                }
                Some(_) => {
                    if !matches!(
                        self.check_tree(t, &recompiled, cache),
                        TreeCheck::Equivalent | TreeCheck::Identical
                    ) {
                        continue;
                    }
                }
            }
            todo.insert(id, vec![flips]);
        }
        if todo.is_empty() {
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
        let proven = |id: u16, rebuilt: &RecompiledFile, cache: &mut TreeCheckCache| {
            self.tree(id).is_some_and(|t| {
                if relative.contains(&id) {
                    self.rebuild_equivalent(t, &recompiled, rebuilt)
                } else {
                    matches!(
                        self.check_tree(t, rebuilt, cache),
                        TreeCheck::Equivalent | TreeCheck::Identical
                    )
                }
            })
        };
        let split = |todo: &mut BTreeMap<u16, Vec<Vec<Flip>>>, id: u16, chunk: Vec<Flip>| {
            if chunk.len() > 1 {
                let mid = chunk.len() / 2;
                let (a, b) = chunk.split_at(mid);
                let stack = todo.entry(id).or_default();
                stack.push(b.to_vec());
                stack.push(a.to_vec());
            }
        };
        let mut kept: BTreeMap<u16, Vec<Flip>> = BTreeMap::new();
        // [`NEGATION_BUILDS`] rounds of proofs. A build that fails proves nothing and costs no
        // round, within twice as many builds: trees whose flips fail one at a time do not use
        // up the rounds of the trees whose flips would hold.
        let (mut proofs, mut builds) = (0, 0);
        while proofs < NEGATION_BUILDS && builds < 2 * NEGATION_BUILDS {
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
            let mut trial: Vec<&Flip> = kept.values().flatten().collect();
            for (_, chunk) in &active {
                trial.extend(chunk.iter());
            }
            let trial_text = apply_flips(&trial);
            builds += 1;
            let rebuilt = match self.compile(&trial_text) {
                Ok(rebuilt) => rebuilt,
                Err(e) => {
                    // A build failing in one tried tree (named by the `.air` compiler, or by
                    // the line the front end names: a flipped test that needs a scratch local
                    // its `locals = N` pin does not give it) bisects that tree's flips alone;
                    // the other trees' go back untried, so a lone flip elsewhere is not
                    // dropped with it. Any other failure bisects every tree's.
                    let failed = match &e {
                        super::labels::Failure::Air { tree: Some(t), .. } => Some(*t),
                        super::labels::Failure::V2 { line: Some(l), .. } => {
                            tree_at_line(&trial_text, *l)
                        }
                        _ => None,
                    }
                    .filter(|f| active.iter().any(|(id, _)| id == f));
                    for (id, chunk) in active {
                        if failed.is_none_or(|f| f == id) {
                            split(&mut todo, id, chunk);
                        } else {
                            todo.entry(id).or_default().push(chunk);
                        }
                    }
                    continue;
                }
            };
            proofs += 1;
            for (id, chunk) in active {
                if proven(id, &rebuilt, cache) {
                    kept.entry(id).or_default().extend(chunk);
                } else {
                    split(&mut todo, id, chunk);
                }
            }
        }
        let flips: Vec<&Flip> = kept.values().flatten().collect();
        if flips.is_empty() {
            return (text, recompiled, checks);
        }
        let flipped = apply_flips(&flips);
        let Ok(rebuilt) = self.compile(&flipped) else {
            return (text, recompiled, checks);
        };
        let (new_checks, _) = self.check_all(&rebuilt, cache);
        if no_verdict_regressed(&checks, &new_checks, true)
            && kept.keys().all(|&id| proven(id, &rebuilt, cache))
        {
            (flipped, rebuilt, new_checks)
        } else {
            (text, recompiled, checks)
        }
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

    /// `text` without each `allow(negated_comparison)` line [`Self::allow_kept_negations`]
    /// wrote that the full lint (byte trials on, as `check-corpus` runs it) calls stale: a
    /// compare whose flip builds other bytes is no finding there (v3.2 Wave 6G-2).
    ///
    /// An allow first in a loop's body hides the body from `never_loop`, so dropping it may
    /// show that the loop never goes round again (v3.3 Wave 9D-2: a common-tail hoist joined
    /// the guard it covered). Then the loop is written as its `if` ([`Self::never_loops`],
    /// byte-checked), and the allows are settled again; that stands only where the full lint
    /// then reports fewer findings than before and no rule reports more, and no tree's idiom
    /// floors get worse but for the negations the loop's tests take
    /// ([`raw_animates::worse_trees_past_negations`]).
    pub(super) fn drop_stale_negation_allows(
        &self,
        text: String,
        recompiled: &RecompiledFile,
    ) -> String {
        use sims_antics_lint::NEVER_LOOP;
        let Some((out, found, stale)) = stale_negation_allows_dropped(&text) else {
            return text;
        };
        let Ok(after) = lint_memo::lint_full(&out) else {
            return text;
        };
        if after.len() + stale <= found.len() {
            return out;
        }
        let loops = |d: &[sims_antics_lint::LintDiagnostic]| {
            d.iter().filter(|d| d.rule == NEVER_LOOP).count()
        };
        if loops(&after) <= loops(&found) {
            return text;
        }
        let fixed = self.never_loops(out, recompiled);
        let fixed = self.allow_kept_negations(fixed);
        let fixed = stale_negation_allows_dropped(&fixed).map_or(fixed, |(o, _, _)| o);
        let by_rule = |d: &[sims_antics_lint::LintDiagnostic]| {
            let mut m: BTreeMap<&'static str, usize> = BTreeMap::new();
            for d in d {
                *m.entry(d.rule).or_default() += 1;
            }
            m
        };
        let (was, floors) = (
            by_rule(&found),
            raw_animates::worse_trees_past_negations(&fixed, &text),
        );
        // No rule reports more, and no tree's floors get worse but for the loop's negations.
        match lint_memo::lint_full(&fixed) {
            Ok(f)
                if f.len() < found.len()
                    && by_rule(&f)
                        .iter()
                        .all(|(rule, n)| *n <= was.get(rule).copied().unwrap_or(0))
                    && floors.is_some_and(|w| w.is_empty()) =>
            {
                fixed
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

/// `text` without each `allow(negated_comparison)` line of the lift's own
/// ([`Model::allow_kept_negations`]) the full lint calls stale, with the findings before and
/// how many lines went: `None` where there is no such line, or the text does not lint.
fn stale_negation_allows_dropped(
    text: &str,
) -> Option<(String, Vec<sims_antics_lint::LintDiagnostic>, usize)> {
    use sims_antics_lint::{NEGATED_COMPARISON, STALE_LINT_ALLOW};
    let marker = format!("// antics-lint: allow({NEGATED_COMPARISON}): the original's");
    if !text.contains(&marker) {
        return None;
    }
    let found = lint_memo::lint_full(text).ok()?;
    let stale: BTreeSet<usize> = found
        .iter()
        .filter(|d| d.rule == STALE_LINT_ALLOW && d.message.contains(NEGATED_COMPARISON))
        .map(|d| d.line)
        .collect();
    let mut dropped = 0;
    let out: String = text
        .split_inclusive('\n')
        .enumerate()
        .filter(|(n, line)| {
            let drop = stale.contains(&(n + 1)) && line.trim_start().starts_with(&marker);
            dropped += usize::from(drop);
            !drop
        })
        .map(|(_, line)| line)
        .collect();
    (dropped > 0).then_some((out, found, dropped))
}

/// The most rounds [`Model::behavioral_fixes_in`] gives up the rewrites of the trees a
/// gated rule reports more in (one tree's rewrites may be what hides another's finding).
const LINT_DROP_ROUNDS: usize = 3;

/// The tree holding 1-based `line` of `text`, as a build error names a line: `None` unless
/// every token on it is that one tree's (a line may close one tree and open the next).
fn tree_at_line(text: &str, line: usize) -> Option<u16> {
    let tokens = sims_antics::v2::lexer::tokenize(text).ok()?;
    let trees = token_trees(&tokens);
    let mut on_line = tokens
        .iter()
        .zip(&trees)
        .filter(|(t, _)| t.span.line == line)
        .map(|(_, tree)| *tree);
    let first = on_line.next()??;
    on_line.all(|t| t == Some(first)).then_some(first)
}

/// Each gated lint finding of `text` ([`sims_antics_lint::gates_lift_rewrites`]): its rule,
/// its line, and the tree it is in (that of the last token at or before it; `None` outside
/// one). A finding on a line holding no token (a comment's: the size `allow` written between
/// a tree's attributes and its header line) is in the tree of the next token, the one the
/// comment is over, since an attribute's tokens carry the tree before it.
pub(super) fn gated_findings_in(text: &str) -> Option<Vec<(Option<u16>, &'static str, usize)>> {
    let diags = lint_memo::lint_full(text).ok()?;
    let tokens = sims_antics::v2::lexer::tokenize(text).ok()?;
    let trees = token_trees(&tokens);
    let at: Vec<((usize, usize), Option<u16>)> = tokens
        .iter()
        .zip(&trees)
        .map(|(t, tree)| ((t.span.line, t.span.column), *tree))
        .collect();
    Some(
        diags
            .iter()
            .filter(|d| sims_antics_lint::gates_lift_rewrites(d.rule))
            .map(|d| {
                let i = at.partition_point(|(pos, _)| *pos <= (d.line, d.column));
                (finding_tree(&at, i, d.line), d.rule, d.line)
            })
            .collect(),
    )
}

/// The tree of a finding on `line`, where `i` is the first of `at` (each token's line,
/// column and tree, in order) past it: that of the token before it, or, where no token is on
/// `line` (a comment's line), that of the token after it.
fn finding_tree(at: &[((usize, usize), Option<u16>)], i: usize, line: usize) -> Option<u16> {
    let before = i.checked_sub(1).map(|i| at[i]);
    let on_line =
        |t: Option<&((usize, usize), Option<u16>)>| t.is_some_and(|((l, _), _)| *l == line);
    match at.get(i) {
        Some((_, next)) if !on_line(before.as_ref()) && !on_line(at.get(i)) => *next,
        _ => before.and_then(|(_, tree)| tree),
    }
}

/// [`gated_findings_in`] counted by tree and rule, but for the rules in `ungated`.
fn gated_counts_by_tree(
    text: &str,
    ungated: &[&str],
) -> Option<BTreeMap<(Option<u16>, &'static str), usize>> {
    let mut m = BTreeMap::new();
    for (tree, rule, _) in gated_findings_in(text)? {
        if !ungated.contains(&rule) {
            *m.entry((tree, rule)).or_insert(0) += 1;
        }
    }
    Some(m)
}

/// Whether no rule that gates the lift's rewrites
/// ([`sims_antics_lint::gates_lift_rewrites`]) reports more in `after` than in `before`.
pub(super) fn lint_counts_kept(before: &str, after: &str) -> bool {
    let counts = |t: &str| -> Option<BTreeMap<&'static str, usize>> {
        let diags = lint_memo::lint_full(t).ok()?;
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

#[cfg(test)]
mod tests {
    use super::*;

    const TREES: &str = "object X {
    #[bhav(id = 4096)]
    fn a(&mut self) -> bool {
        true
    } #[bhav(id = 4097)] fn b(&mut self) -> bool { true }
    #[bhav(id = 4098)]
    // a note
    fn c(&mut self) -> bool {
        true
    }
}
";

    #[test]
    fn a_build_error_blames_a_line_of_one_tree_only() {
        assert_eq!(tree_at_line(TREES, 4), Some(4096));
        // The line closing one tree and opening the next blames neither.
        assert_eq!(tree_at_line(TREES, 5), None);
        assert_eq!(tree_at_line(TREES, 9), Some(4098));
    }

    #[test]
    fn a_finding_on_a_comment_line_is_in_the_tree_it_is_over() {
        let tokens = sims_antics::v2::lexer::tokenize(TREES).expect("lex");
        let trees = token_trees(&tokens);
        let at: Vec<((usize, usize), Option<u16>)> = tokens
            .iter()
            .zip(&trees)
            .map(|(t, tree)| ((t.span.line, t.span.column), *tree))
            .collect();
        let tree = |line: usize, column: usize| {
            let i = at.partition_point(|(pos, _)| *pos <= (line, column));
            finding_tree(&at, i, line)
        };
        // The attribute's tokens carry the tree before it; the comment under it is over `c`.
        assert_eq!(tree(6, 5), Some(4097));
        assert_eq!(tree(7, 5), Some(4098));
        assert_eq!(tree(4, 9), Some(4096));
    }
}
