//! The decompile entry point and the per-tree ladder: finalizing the core lift, running the ladder and ranking verdicts.

use super::*;

pub(super) fn decompile_iff_to_v2_report_inner(
    iff: &Iff,
    options: &DecompileV2Options,
) -> Result<DecompileV2Report> {
    use raw_animates::RawAnimates;
    // The Animates the decoder leaves raw (events past the frame) are read typed only where
    // that costs a tree none of its idiom floors against the lift that leaves them raw
    // ([`raw_animates`], v3.3 Wave 8C-2): a typed op can take apart the raw region around it.
    let typed = lift_file(iff, options, &RawAnimates::All)?;
    if !options.validate || !mentions_event_local(&typed.source) {
        return Ok(typed);
    }
    let base = lift_file(iff, options, &RawAnimates::None)?;
    let no_worse = |cand: &DecompileV2Report| {
        no_worse_standing(cand, &base, options.behavioral)
            && match (
                raw_animates::file_floors(&cand.source),
                raw_animates::file_floors(&base.source),
            ) {
                (Some(c), Some(b)) => !c.worse_than(&b),
                _ => false,
            }
    };
    let Some(worse) = raw_animates::worse_trees(&typed.source, &base.source) else {
        return Ok(base);
    };
    if worse.is_empty() {
        return Ok(if no_worse(&typed) { typed } else { base });
    }
    // A worse stretch outside any tree (the declarations) has no tree to leave raw.
    if worse.contains(&None) {
        return Ok(base);
    }
    let off: BTreeSet<u16> = worse.into_iter().flatten().collect();
    let mixed = lift_file(iff, options, &RawAnimates::Except(off))?;
    let mixed_clean =
        raw_animates::worse_trees(&mixed.source, &base.source).is_some_and(|w| w.is_empty());
    Ok(if mixed_clean && no_worse(&mixed) {
        mixed
    } else {
        base
    })
}

/// Whether `source` spells `event_local` outside a comment or string (a lexed identifier).
fn mentions_event_local(source: &str) -> bool {
    sims_antics::v2::lexer::tokenize(source).is_ok_and(|tokens| {
        tokens.iter().any(|t| {
            matches!(&t.kind, sims_antics::v2::lexer::TokenKind::Ident(x) if x == "event_local")
        })
    })
}

/// Whether `cand` stands where `best` does for every tree: none loses its omission or
/// verdict standing (in behavioral mode `Identical` and `Equivalent` are one), none `best`
/// wrote idiomatic is written raw, and it writes no more raw statements.
fn no_worse_standing(cand: &DecompileV2Report, best: &DecompileV2Report, behavioral: bool) -> bool {
    let (c, b) = (&cand.trees, &best.trees);
    c.len() == b.len()
        && c.iter().zip(b).all(|(c, b)| {
            c.id == b.id
                && (b.style != TreeStyle::Idiomatic || c.style == TreeStyle::Idiomatic)
                && c.raw_statements <= b.raw_statements
                && (!matches!(c.check, TreeCheck::Different(_))
                    || matches!(b.check, TreeCheck::Different(_)))
        })
        && inherit::preserves_report_standing(c, b, behavioral)
}

/// One lift of the file with the raw-op Animates of `raw_animates`'s trees read typed: the
/// lift, then its retries with the trees whose Sim context failed in the object's and with
/// the inherit trees that wrote raw calls in a fixed context.
fn lift_file(
    iff: &Iff,
    options: &DecompileV2Options,
    raw_animates: &raw_animates::RawAnimates,
) -> Result<DecompileV2Report> {
    // The generated text names argument words `param[N]` until its last pass names them
    // (`name_param_words`): every build before then accepts them.
    let _ambient = sims_antics::v2::AmbientParamsGuard::set(true);
    // The passes write lift-internal signature forms (`context = inherit`, a by-value
    // `sim: Sim`, ambient context access) until `explicit_contexts` gives the v3.0 spelling.
    let _lift_syntax = sims_antics::v2::LiftSyntaxGuard::set(true);
    // An overlay lift builds as `build --overlay` does (`Model::overlay_base`).
    let _overlay = sims_antics::v2::OverlayLoweringGuard::set(
        options.overlay && sims_antics::overlay::check_base(iff).is_ok(),
    );
    // Every lint below runs in these modes, outside any trial budget but where paused.
    let _lint_memo = lint_memo::LintMemoScope::open();
    let none = BTreeSet::new();
    let (mut report, mut retry, fallbacks) = lift(iff, options, &none, &none, raw_animates)?;
    // A tree whose Sim context failed is written in the object's (`Level::IdiomaticObject`),
    // but the trees it calls and the trees calling it were given their contexts before that:
    // each call between it and a Sim tree builds only raw. Lift the file again with those
    // trees in the object's context from the start, so that their callees follow them and a
    // callee of both contexts starts `context = inherit`, and keep that lift when it is
    // better (behavioral mode only, where callers decide their callees' contexts).
    let mut object_trees = BTreeSet::new();
    if options.behavioral && !fallbacks.is_empty() {
        let mut tried = fallbacks;
        for _ in 0..OBJECT_FALLBACK_LIFTS {
            match lift(iff, options, &none, &tried, raw_animates) {
                Ok((cand, cand_retry, more))
                    if fewer_raw_statements(&cand, &report, options.behavioral) =>
                {
                    report = cand;
                    retry = cand_retry;
                    object_trees.clone_from(&tried);
                    // The new lift may fall back on more trees: try again with them too.
                    if more.is_subset(&tried) {
                        break;
                    }
                    tried.extend(more);
                }
                _ => break,
            }
        }
    }
    // An inherit tree's calls into a tree of a fixed context build only raw. When such a
    // tree wrote a raw statement, lift the file again with it (and the inherit trees
    // calling it) in the context it is written in, and keep that lift when it is better.
    if retry.is_empty() {
        return Ok(report);
    }
    match lift(iff, options, &retry, &object_trees, raw_animates) {
        Ok((cand, _, _)) if fewer_raw_statements(&cand, &report, options.behavioral) => Ok(cand),
        _ => Ok(report),
    }
}

/// The most extra lifts [`decompile_iff_to_v2_report_inner`] makes with the trees whose Sim
/// context failed written in the object's from the start.
const OBJECT_FALLBACK_LIFTS: usize = 2;

/// The trees `plan` writes in the object's context after their Sim context failed
/// ([`Plan::lower_tree`]).
fn object_fallbacks(model: &Model, plan: &Plan) -> BTreeSet<u16> {
    model
        .trees
        .iter()
        .filter(|t| plan.level(t) == Level::IdiomaticObject)
        .map(|t| t.id)
        .collect()
}

/// Whether `cand` writes fewer raw statements than `best`, in no more `raw { }` blocks, and
/// is no worse for any tree: no tree loses its omission or verdict standing (in behavioral
/// mode `Identical` and `Equivalent` are one), none that `best` omitted comes out
/// `Different`, and none that `best` wrote idiomatic is written raw.
fn fewer_raw_statements(
    cand: &DecompileV2Report,
    best: &DecompileV2Report,
    behavioral: bool,
) -> bool {
    let blocks = |r: &DecompileV2Report| raw_blocks(&r.source);
    let (cand, best, more_blocks) = (&cand.trees, &best.trees, blocks(cand) > blocks(best));
    !more_blocks
        && cand.len() == best.len()
        && cand.iter().zip(best).all(|(c, b)| {
            c.id == b.id
                && (b.style != TreeStyle::Idiomatic || c.style == TreeStyle::Idiomatic)
                && (!matches!(c.check, TreeCheck::Different(_))
                    || matches!(b.check, TreeCheck::Different(_)))
        })
        && inherit::preserves_report_standing(cand, best, behavioral)
        && report_cost(cand).4 < report_cost(best).4
}

/// The `raw { }` blocks in `source`, as the lexer reads them (text in a comment, label or
/// string does not count), or `usize::MAX` when it does not lex.
fn raw_blocks(source: &str) -> usize {
    sims_antics::v2::lexer::tokenize(source).map_or(usize::MAX, |tokens| {
        tokens
            .iter()
            .filter(|t| matches!(t.kind, sims_antics::v2::lexer::TokenKind::RawBlock(_)))
            .count()
    })
}

/// The cursor passes after the walk commutes, in their order: each `SetToNext` step loop
/// written as a walk, each cursor move right before a primitive as `.on(o)`, and each body's
/// remaining cursor moves through a `mut` handle.
fn cursor_passes(model: &Model, text: String, recompiled: &RecompiledFile) -> Result<String> {
    // Each `SetToNext` step loop walking the cursor, as the walk `for obj in SetToNext::..`.
    let text = model.cursor_walks(text, recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each move of the cursor right before a primitive acting on its object, as `.on(o)`.
    let text = model.cursor_targets(text, recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each body's remaining cursor moves through a `mut` handle (`obj = E;`, `step(&mut obj)`),
    // after the targets (whose `.on(o)` takes a move) and before the quarantine (both modes).
    let text = model.mut_cursors(text, recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    Ok(text)
}

/// One lift of the file, where no tree in `blocked` is written `context = inherit` and the
/// trees in `object_trees` start in the object's context ([`Model::build_with`]). When
/// `blocked` is empty, also returns the trees [`inherit_raw_callers`] finds in the final
/// plan. Last, the trees whose Sim context failed ([`object_fallbacks`]).
fn lift(
    iff: &Iff,
    options: &DecompileV2Options,
    blocked: &BTreeSet<u16>,
    object_trees: &BTreeSet<u16>,
    raw_animates: &raw_animates::RawAnimates,
) -> Result<(DecompileV2Report, BTreeSet<u16>, BTreeSet<u16>)> {
    let mut model = Model::build_with(iff, options, object_trees)?;
    model.raw_animates = raw_animates.clone();
    let mut plan = Plan::initial_blocking(&model, blocked);
    if !options.validate {
        // No `polish` runs here, so a GUID constant kept for its raw-block step goes.
        let text = clear_unused_guid_consts(&model.generate(&plan).text, &model.guid_consts, &[]);
        // Unbuilt, so unproven: the names lower as the words do.
        let text = apply_groups(&text, &params::param_word_groups(&text));
        let source = format_v2_source(&text)?;
        let trees = model
            .trees
            .iter()
            .map(|t| DecompiledTree {
                id: t.id,
                style: plan.style(t),
                standalone_lifecycle: t.lifecycle.is_some() && plan.standalone.contains(&t.id),
                raw_statements: 0,
                check: t
                    .omitted
                    .clone()
                    .map_or(TreeCheck::NotChecked, TreeCheck::Omitted),
            })
            .collect();
        return Ok((
            DecompileV2Report {
                source,
                trees,
                compiled: false,
                resources_not_reproduced: Vec::new(),
            },
            BTreeSet::new(),
            BTreeSet::new(),
        ));
    }

    let mut cache = TreeCheckCache::default();
    let mut first_compiled: Option<(Vec<TreeModel>, Plan)> = None;
    let capture_first = !model.behavioral && !plan.inherit.is_empty();
    let converged = run_ladder(
        &mut model,
        &mut plan,
        &mut cache,
        capture_first.then_some(&mut first_compiled),
    )?;
    settle_pads(&model, &mut plan, &converged);
    let restored = restore_idioms(&model, &mut plan, &mut cache, converged);
    let report = if let Some((initial_trees, initial_plan)) = first_compiled {
        try_drop_callee_inherit(
            &mut model,
            &mut plan,
            &mut cache,
            &initial_trees,
            &initial_plan,
            restored,
        )?
    } else {
        finalize_lift(&model, &plan, &mut cache, restored)?
    };
    let retry = if blocked.is_empty() {
        inherit_raw_callers(&model, &plan, &report.trees)
    } else {
        BTreeSet::new()
    };
    let fallbacks = object_fallbacks(&model, &plan);
    Ok((report, retry, fallbacks))
}

/// The inherit trees in `plan` that call a tree written in a fixed context, the one they
/// would be written in without `context = inherit` ([`TreeModel::own_sim`]), and wrote a
/// raw statement (`trees`, the finished report), with the inherit trees that call them in
/// turn. The compiler refuses a call from an inherit tree into a tree of one context (an
/// inherit tree is lowered in both), so the lift writes each such call raw.
fn inherit_raw_callers(model: &Model, plan: &Plan, trees: &[DecompiledTree]) -> BTreeSet<u16> {
    fn calls(t: &TreeModel) -> impl Iterator<Item = u16> + '_ {
        t.original
            .instructions
            .iter()
            .map(|ins| ins.opcode)
            .filter(move |&id| id != t.id && PRIVATE_TREES.contains(&id))
    }
    let mut set: BTreeSet<u16> = model
        .trees
        .iter()
        .filter(|t| {
            plan.inherits(t)
                && trees.iter().any(|r| r.id == t.id && r.raw_statements > 0)
                && calls(t).any(|id| {
                    model
                        .tree(id)
                        .is_some_and(|c| !plan.inherits(c) && plan.sim(c) == t.own_sim())
                })
        })
        .map(|t| t.id)
        .collect();
    loop {
        let before = set.len();
        for t in &model.trees {
            if plan.inherits(t) && calls(t).any(|id| set.contains(&id)) {
                set.insert(t.id);
            }
        }
        if set.len() == before {
            return set;
        }
    }
}

/// State produced by the cost- and verdict-determining stages of finalization
/// (`pads_for_identity`, `dead_false_for_identity`, `read_locals_in_place`, and
/// `type_engine_fields`).
///
/// Everything that runs after this point in strict mode (`lint_spellings`, `polish` other than
/// `raw_builtin_spellings`, `flag_methods`, `loop_allows`, `allow_kept_negations`, and
/// `format_v2_source`) strictly preserves `recompiled.iff_bytes`, `checks`, and `style`.
pub(super) struct FinalizedCore {
    pub(super) final_plan: Plan,
    pub(super) generated: Generated,
    pub(super) text: String,
    pub(super) recompiled: RecompiledFile,
    pub(super) checks: BTreeMap<u16, TreeCheck>,
}

/// Runs `pads_for_identity`, `dead_false_for_identity`, `read_locals_in_place`, and
/// `type_engine_fields` without mutating `plan`. Stops early and returns an error if the
/// active trial build budget runs out.
pub(super) fn finalize_core(
    model: &Model,
    plan: &Plan,
    cache: &mut TreeCheckCache,
    restored: Checked,
) -> Result<FinalizedCore> {
    let mut final_plan = plan.clone();
    let padded = pads_for_identity(model, &mut final_plan, cache, restored);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let Checked {
        generated,
        recompiled,
        checks,
        unproven,
    } = dead_false_for_identity(model, &mut final_plan, cache, padded);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let generated = read_locals_in_place(model, &mut final_plan, generated, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) =
        model.type_engine_fields(&generated.text, (recompiled, checks, &unproven), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    Ok(FinalizedCore {
        final_plan,
        generated,
        text,
        recompiled,
        checks,
    })
}

/// Builds the finalized `DecompiledTree` summaries for a strict-mode [`FinalizedCore`] by
/// measuring `polish_raw_builtins` (`raw_spelled`) and running `propagate_unproven_callees`,
/// skipping the purely cosmetic formatting and lint passes that cannot alter `style`,
/// `raw_statements`, or `check` in strict mode.
pub(super) fn strict_core_trees(
    model: &Model,
    core: &FinalizedCore,
) -> Result<Vec<DecompiledTree>> {
    debug_assert!(!model.behavioral);
    let (_, raw_spelled) = model.polish_raw_builtins(&core.text, &core.recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let mut trees: Vec<DecompiledTree> = model
        .trees
        .iter()
        .map(|t| DecompiledTree {
            id: t.id,
            style: core.final_plan.style(t),
            standalone_lifecycle: t.lifecycle.is_some()
                && core.final_plan.standalone.contains(&t.id),
            raw_statements: core
                .generated
                .raw_counts
                .get(&t.id)
                .copied()
                .unwrap_or(0)
                .saturating_sub(raw_spelled.get(&t.id).copied().unwrap_or(0)),
            check: match &t.omitted {
                Some(why) => TreeCheck::Omitted(why.clone()),
                None => core
                    .checks
                    .get(&t.id)
                    .cloned()
                    .unwrap_or(TreeCheck::NotChecked),
            },
        })
        .collect();
    model.propagate_unproven_callees(&mut trees, &core.recompiled);
    Ok(trees)
}

/// Finishes the remaining cosmetic/behavioral finalization passes on a [`FinalizedCore`] and
/// formats the final [`DecompileV2Report`].
pub(super) fn finish_finalize_lift(
    model: &Model,
    core: FinalizedCore,
    cache: &mut TreeCheckCache,
) -> Result<DecompileV2Report> {
    let FinalizedCore {
        final_plan,
        generated,
        text,
        recompiled,
        checks,
    } = core;
    let text = model.lint_spellings(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, raw_spelled) = model.polish(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // The single-shot loops polish writes as `while`, written as `if` before the spellings
    // after it (a guard may become `if !f() { panic!(); }`) and the negated-test flips (its
    // `!b` may be one).
    let text = model.never_loops(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Polish may write what wave 3 spells (a raw sound as a call with a method
    // form), and changes what a self-loop's `allow` covers.
    let polished = text.clone();
    let text = model.lint_spellings(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // The lint may name a flag constant only now (it skips some on the first
    // pass), so the flag it tests may take a method now.
    let text = if text == polished {
        text
    } else {
        model.flag_methods(text, &recompiled)
    };
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = loop_allows(text);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.std_rng_idioms(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.const_slot_params(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.demote_scratch_params(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.if_same_collapses(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: `if C { X } else { X }` on a pure `C` the lint's rule leaves (a constant
    // path, a state it would leave unread), as `X` (Wave 6F-2).
    let (text, recompiled, checks) = model.pure_twin_ifs(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.needless_ifs(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.same_exit_guards(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: a `match` arm whose body is its `_` arm's goes (Wave 6C-2).
    let (text, recompiled, checks) = model.wildcard_arms(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: the pad clauses no tree needs (v3.3 Wave 7B-2).
    let (text, recompiled, checks) = model.drop_pads(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: a labelled block's guard exits as `if` / `else` (v3.3 Wave 7B-2), before
    // the `else if` merges and the negation flips below tidy what it writes.
    let (text, recompiled, checks) = model.label_blocks(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: an `else` opening with a `!(C)` guard is its own `else if C` before the
    // flips below write the guard `!=` / `<=`, which the merge does not read (Wave 6C-2).
    let text = if model.behavioral {
        let text = model.final_else_ifs(text, &recompiled);
        if sims_antics::v2::trial_exhausted() {
            return Err(Error::new("trial build budget exhausted"));
        }
        model.else_guard_chains(text, &recompiled)
    } else {
        text
    };
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let unflipped = text.clone();
    let (text, recompiled, checks) = model.flip_negations(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // A flip may write a comparison a spelling names (`!(x.object_type != 2)` becomes
    // `x.object_type == 2`, which is `is_person(x)`, Wave 5D-4): the spellings again, on the
    // flipped build's bytes.
    let text = if text == unflipped {
        text
    } else {
        model.lint_spellings(text, &recompiled)
    };
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.behavioral_zero_temp(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let before_loops = text.len();
    let (text, recompiled, checks) =
        model.range_loops_behavioral(text, (recompiled, checks), cache);
    let had_loops = text.len() != before_loops;
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = model.allow_kept_negations(text);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = model.name_param_words(text, &recompiled.iff_bytes);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = model.random_values(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // A `Rel` read's out-parameter as the value form naming it (v3.3 Wave 7C-2), with the
    // draws: before the passes that move a `let` or settle its `mut`.
    let text = model.rel_values(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = model.range_loops(text, &recompiled, had_loops);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = model.final_else_ifs(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = model.else_guard_chains(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // The passes since polish may leave a loop that never goes round (a guard spelled or
    // flipped into the shape).
    let text = model.never_loops(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = model.final_gated_fixes(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = model.unread_bcon_entries(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: final returns as tails before the passes that move a `let` (v2.34).
    let text = if model.behavioral {
        model.tail_expressions(text, &recompiled)
    } else {
        text
    };
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: an early `return` before a short tail as an `if` around the tail, where
    // its test negates with no new `!` and the tree's proof holds (Wave 6F-2).
    let (text, recompiled, checks) =
        model.behavioral_tail_guards(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = model.plain_headers(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // After the pins go: a pinned `let` keeps its place.
    let text = model.sink_lets(text, &recompiled, false);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: the pins left that the checker proves each tree does not need.
    let (text, recompiled, checks) = model.unpin_slots(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: the declarations the pins held in place, sunk onto their first assignment
    // where the bytes stay and no read is lost, then into the block holding their uses
    // (Wave 6C-2).
    let text = model.sink_lets(text, &recompiled, true);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.scope_lets(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // A local unpinned above may now be a range loop's counter or a `let` the lint folds
    // onto its assignment (a pinned one is neither).
    let text = if model.behavioral {
        let text = model.range_loops(text, &recompiled, true);
        if sims_antics::v2::trial_exhausted() {
            return Err(Error::new("trial build budget exhausted"));
        }
        model.final_gated_fixes(text, &recompiled)
    } else {
        text
    };
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let before_loops = text.clone();
    // A search loop over objects returning as soon as one passes, as the tree's `.any(..)`.
    let text = model.iter_anys(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // An animation's step loop with a local of its own, as the loop over its events: after
    // the passes that move a `let`.
    let text = model.anim_loops(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // A private always-`true` tree its calls drop the result of, as a void `fn`.
    let text = model.void_fns(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: one a caller tries (`f(..)?;`), or a TTAB action nothing calls.
    let (text, recompiled, checks) = model.behavioral_void_fns(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // A dropped `let` (the step loop's, a search's) may leave a declaration right above its
    // first store, which the gated fixes fold.
    let text = if text == before_loops {
        text
    } else {
        model.final_gated_fixes(text, &recompiled)
    };
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // An `if let` storing a tree's `Some` value over a default, as `.unwrap_or(d)`: after the
    // passes that sink a `let` onto its default.
    let text = model.option_defaults(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Last: every pass above may write or move a `let` or a write of its binding.
    let text = model.mut_bindings(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // A tree's `#[param(N)] let` bindings, their `mut` settled, as its parameters.
    let text = model.positional_params(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each tree's and hook's capability contexts, declared and passed at its calls.
    let text = model.explicit_contexts(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each run of cursor reads written with a handle (behavioral only).
    let text = model.cursor_handles(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: the pure initializations between `stack_obj = 0;` and the step loop after
    // it moved above it, where the loop then reads as a walk (v3.3 Wave 7F).
    let before_commutes = text.clone();
    let checks_before_commutes = checks.clone();
    let (text, recompiled, checks) = model.walk_commutes(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let commuted = text != before_commutes;
    let text = cursor_passes(model, text, &recompiled)?;
    // A walk ends a body's naming of the cursor as a handle of its own (`mut_cursors`), and
    // a tree's cursor parameter its callers read: the commutes are kept only where the file
    // reaches the cursor through no more `unsafe` blocks or raw `stack_obj` words than
    // without them.
    let (text, recompiled, checks) = match commuted.then(|| model.compile(&before_commutes)) {
        Some(Ok(base)) => {
            let without = cursor_passes(model, before_commutes, &base)?;
            let raw = |t: &str| arith_lets::raw_cursor_uses(t);
            let (with_u, with_r) = raw(&text);
            let (without_u, without_r) = raw(&without);
            if with_u <= without_u && with_r <= without_r {
                (text, recompiled, checks)
            } else {
                (without, base, checks_before_commutes)
            }
        }
        _ => (text, recompiled, checks),
    };
    // Strict: each spawn guard folded into the `Some(o)` naming its reads, after the cursor
    // passes (whose handles take the file's `obj` first).
    let text = model.spawn_handles(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each run of temp stores right before a call taking its arguments in the temps, as the
    // call's `temps(..)`.
    let text = model.temp_args(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each temp the statements after its store read by register, as a `#[temp(k)] let`.
    let text = model.temp_bindings(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each pass-through call whose temps are all bindings in scope, naming them.
    let text = model.bound_temp_calls(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Wave 6B-2's person words and `Expansions` bits, which the lint does not propose yet:
    // after the temp bindings (the lint's `temp_binding` does not bind a temp across a
    // `contains(Expansions::..)` test it would across `has_bit(N)`), before the quarantine
    // (a named word needs no `unsafe { }`).
    let text = model.engine_names(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // The argument words no parameter names, read by number, then each run of statements
    // naming a raw register, inside `unsafe { }`. A file whose words do not all end up
    // inside `unsafe { }` (which alone accepts a word by number) keeps its bindings.
    let bound = text.clone();
    let text = model.unbind_param_words(text, &recompiled.iff_bytes);
    let unbound = text != bound;
    let mut text = model.quarantine_registers(text, &recompiled);
    if unbound && !model.builds_without_ambient_params(&text, &recompiled.iff_bytes) {
        text = model.quarantine_registers(bound.clone(), &recompiled);
    }
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // A quarantined guard leaves the guards after it a chain of their own, which the gated
    // fixes join.
    let text = if text == bound {
        text
    } else {
        model.final_gated_fixes(text, &recompiled)
    };
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // The interaction table as `#[interaction(..)]` attributes on its trees.
    let (text, recompiled) = model.table_entries(text, recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // The callback table as `#[functional(..)]` / `#[callback(..)]` attributes on its trees.
    let (text, recompiled) = model.callback_entries(text, recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Attribute words used only as locks, as `Mutex` fields (both modes): before the tails,
    // whose `return`s the unlocks it drops stood before.
    let text = model.mutex_locks(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Final returns as tails (both modes), after the registers' quarantine and the tables:
    // a strict body the quarantine wraps whole in `unsafe { }` takes its tail inside the
    // block, and a body ending in a `dead_nodes { .. }` footer takes it before the footer
    // (v3.2 Wave 6D-Lift).
    let text = model.tail_expressions(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // A guard `if C { return X; }` before a body's last plain statements and its tail `X`, as
    // `if !C { .. } X` where `!C` spells no more `!` (both modes, Wave 6F-2): after the tails.
    let text = model.tail_guards(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each `Option` call a condition still tests bare, with `.is_some()` / `.is_none()`: last,
    // after every pass that reads such a test's `Some` value as an `if let`.
    let text = model.option_tests(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // The fields named from the attribute label table (the same bytes).
    let text = model.name_fields(text, &recompiled.iff_bytes);
    // The private trees other files run, `pub fn` (the same bytes).
    let text = model.mark_public(text, &recompiled.iff_bytes);
    // The sounds no code names, in the object's `SOUNDS` list (the same bytes).
    let text = sounds::list_unnamed_sounds(text);
    // Each pass-through call left (`f(.., temps)`, `f(.., temps(..))`): the typed call its
    // callee's parameters name (the same bytes, or behavioral, a proof), else written with
    // `call_with_temps!(<call>)` (v3.2 Wave 6G-2). Last, since the passes above read the
    // pass-through as `temps`.
    let typed_from = text.clone();
    let (text, recompiled, checks) = model.typed_temp_calls(text, (recompiled, checks), cache);
    let text = model.with_temps_calls(text, &recompiled.iff_bytes);
    // Strict: a labelled block's guard exits as `if` / `else`, each kept where the object
    // builds the same bytes (v3.3 Wave 8B-1), after the passes that spell a guard's cursor
    // move or temp; the fixes below tidy what it writes.
    let text = model.same_bytes_label_blocks(text, &recompiled);
    // A call that no longer stages words before its statement (or an `if` in a labelled
    // block's place) may let a lint fix build that did not (the guards around it join, a
    // comparison flips), and may show the lint a negated compare the lift keeps, which takes
    // its `allow`.
    let text = if text == typed_from {
        text
    } else {
        let text = model.final_gated_fixes(text, &recompiled);
        let text = model.late_lint_fixes(text, &recompiled);
        let text = model.allow_kept_negations(text);
        model.drop_stale_negation_allows(text, &recompiled)
    };
    // Each search for the first object of a kind (`let mut obj: Object = 0;` and the step
    // after it) as `SetToNext::X(..).first()` (v3.3 Wave 7G-2): after every pass that writes
    // the cursor's handles or tails, before the passes that tidy the chains and `let`s.
    let before_first = text.clone();
    let (text, recompiled, checks) = model.first_finds(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each `let x: T;` and the `if` / `match` after it assigning `x` on every arm, as `let x =
    // if ..;` / `let x = match ..;` (v3.3 Wave 6I): after every pass that reads or moves a
    // `let` or writes its binding (the temp bindings' `#[temp(k)] let`s, the pass-through
    // calls), before `mut` is settled.
    // Each chain's shared last statement once after it, and the nested `if`s a hoist leaves
    // joined (v3.3 Wave 7D-2): byte-checked in both modes, then (behavioral) each tree's proof
    // keeping what builds other bytes. After the passes that may make the shape, before the
    // `let` folds (a hoist may leave `let x; if c { x = a; } else { x = b; }`).
    let before_tails = text.clone();
    // Each `SetToNext` step loop after its handle's reset (`x = 0; while S.step(&mut x)`,
    // `unsafe { stack_obj = 0; while .. }`), as the resuming walk `for mut x in S` (v3.3 Wave
    // 8C-2): after the cursor handles and first finds, whose handles it steps, and counted
    // as the tails' change, so the gated and late lint fixes run again.
    let text = model.for_mut_walks(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: a walk whose reset one statement parts from its loop, that statement
    // first (v3.4 Wave 10B-1), kept where its tree's proof holds.
    let (text, recompiled, checks) = model.commuted_walks(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each spawn no one reads in the cursor after it, in its `Option` form (v3.3 Wave 8A-2):
    // `.spawn().is_some()` / `.is_none()` in a test, `let _ = S.spawn();` as a last statement.
    // After the cursor handles and first finds, before the final joins (which may take the
    // shorter tests), and counted as their change: the gated and late lint fixes run again.
    let text = model.spawn_forms(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each `if a { P; if T { X } } else if T { X }` as `if a { P; } if T { X }` (v3.3 Wave
    // 9B-2): byte-checked, then (behavioral) proven; before the final joins, which write the
    // `if` it leaves in the `then` joined.
    let (text, recompiled, checks) = model.else_if_tail_hoists(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.final_common_tails(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // What these rounds changed (v3.3 Wave 8B-1): an `else` dropped after a block that leaves
    // may set two guards side by side with the same jump (`collapsible_guard_chain`, a build
    // here) or end a void body in the `return;` its block ended in (`needless_return`), which
    // the gated and late fixes take as `lint --fix` would; and a loop they leave never going round again is an `if` whose test may negate a
    // comparison (`while c { if a == b { break; } .. }` is `if c && !(a == b) { .. }`):
    // behavioral, each flipped where its tree's proof holds, as above. In both modes the
    // negations kept take their `allow`, and an `allow` whose compare went is dropped.
    let (text, recompiled, checks) = if text == before_tails {
        (text, recompiled, checks)
    } else {
        let text = model.final_gated_fixes(text, &recompiled);
        let text = model.late_lint_fixes(text, &recompiled);
        let (text, recompiled, checks) = if model.behavioral
            && frames::negated_comparisons(&text).len()
                > frames::negated_comparisons(&before_tails).len()
        {
            model.flip_negations(text, (recompiled, checks), cache)
        } else {
            (text, recompiled, checks)
        };
        let text = model.allow_kept_negations(text);
        (
            model.drop_stale_negation_allows(text, &recompiled),
            recompiled,
            checks,
        )
    };
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // A join of these rounds (a guarded `||` test, v3.3 Wave 7H-3) may leave a search loop's
    // body one `if` returning `true`, which reads as the tree's `.any(..)`.
    let text = if text == before_tails {
        text
    } else {
        model.iter_anys(text, &recompiled)
    };
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: each `#[temp(k)] let` on a temp its tree leaves dead, as a plain `let`
    // (v3.3 Wave 9C-2): before the folds, which may then take it.
    let (text, recompiled, checks) = model.dead_temp_pins(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Behavioral: a binding read once where the next statement first evaluates anything
    // moved into that read, or its live range split and folded as `let x = if ..`
    // (v3.3 Wave 7H-3): before the `let` folds.
    let (text, recompiled, checks) = model.live_ranges(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // An index binding that only feeds the stack object's sprite flags, as the literal index
    // (v3.3 Wave 7I-2): before the `let` folds and `mut` is settled.
    let (text, recompiled, checks) = model.sprite_indexes(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.let_branch_inits(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // The forms written once the control flow is settled (v3.3 Wave 9B-2): `while let` find
    // loops, in-place `x op= if ..` values, boolean tails (`C || E`, `!C && E`) and adjacent
    // `unsafe { }` blocks joined; after the `let` folds, whose `let x = if` an in-place value
    // would take, and before `mut` is settled.
    let (text, recompiled, checks) = model.late_forms(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each binding's initialization and the compound assignments after it as one expression
    // (`let x = (a + b) * c;`, byte-checked), then (behavioral) each arithmetic binding used
    // once right after it moved into that use (v3.3 Wave 7F): after the `let` folds, before
    // `mut` is settled.
    let before_arith = text.clone();
    let (text, recompiled, checks) = model.arith_lets(text, (recompiled, checks), cache);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // A fold may leave a declaration's only write its initialization, and a first find a
    // handle no step moves: `mut` settled again.
    let text = if text == before_arith && before_arith == before_first {
        text
    } else {
        model.mut_bindings(text, &recompiled)
    };
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each handle of this object read once as a call's argument right after it, as `self.id`
    // in that call (v3.3 Wave 8B-1): after the folds that move a read, before the contexts
    // are narrowed.
    let text = model.self_id_args(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each `&mut self` and `&mut` context a signature no longer needs, as `&` (v3.3 Wave
    // 7E-2): last, after every pass that drops a raw write (the contexts were declared before
    // them).
    let text = model.narrow_contexts(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each `let` a pass after `mut_bindings` left without the `mut` its writes need, which the
    // final build asks (the same bytes).
    let text = polish::with_needed_mut(&text).unwrap_or(text);
    // Each `extern` declaration's temps note its parameters now say (v3.3 Wave 8B-1).
    let text = polish::settled_temp_arg_notes(&text);
    // A typed flag word a pass after the lint spellings named (`unsafe { me.person[N]
    // .set_bit(1); }` unwrapped, its handle now `self`) takes its method form, as
    // `lint --fix` would (v3.4 Wave 11B-1): byte-checked, nothing to build when none is left.
    let text = model.flag_methods(text, &recompiled);
    if sims_antics::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Each one-line `match` arm holding one plain statement, brace-less (v3.4 Wave 10D-2): on
    // the formatted source, where the formatter's one-line arms are known (the same bytes).
    let text = model.braceless_arms(format_v2_source(&text)?, &recompiled);
    // Final full-file compile + full-file verify check: unconditionally verify the exact emitted
    // source via an end-to-end full build (even when only byte-checked polish/lint passes edited
    // `text` after a prior full compile) and fail loudly instead of emitting uncompilable output.
    drop(checks);
    drop(recompiled);
    // Built as the user's file is: an ambient `param[N]` left outside `raw { }` fails it, and
    // so does a form v3.0 retired.
    let strict_params = sims_antics::v2::AmbientParamsGuard::set(false);
    let strict_syntax = sims_antics::v2::LiftSyntaxGuard::set(false);
    let recompiled = model.compile_full_unchecked(&text);
    drop(strict_syntax);
    drop(strict_params);
    let recompiled = recompiled.map_err(|err| match err {
        Failure::Budget => Error::new("trial build budget exhausted"),
        Failure::V2 { line, message } => Error::new(format!(
            "final full-file compile check failed{}: {message}",
            line.map(|l| format!(" at line {l}")).unwrap_or_default()
        )),
        Failure::Air { tree, message } => Error::new(format!(
            "final full-file .air compile check failed{}: {message}",
            tree.map(|t| format!(" in tree {t}")).unwrap_or_default()
        )),
    })?;
    let (mut checks, _) = model.check_all(&recompiled, cache);
    let source = format_v2_source(&text)?;
    let mut trees: Vec<DecompiledTree> = model
        .trees
        .iter()
        .map(|t| DecompiledTree {
            id: t.id,
            style: final_plan.style(t),
            standalone_lifecycle: t.lifecycle.is_some() && final_plan.standalone.contains(&t.id),
            raw_statements: generated
                .raw_counts
                .get(&t.id)
                .copied()
                .unwrap_or(0)
                .saturating_sub(raw_spelled.get(&t.id).copied().unwrap_or(0)),
            check: match &t.omitted {
                Some(why) => TreeCheck::Omitted(why.clone()),
                None => checks.remove(&t.id).unwrap_or(TreeCheck::NotChecked),
            },
        })
        .collect();
    model.propagate_unproven_callees(&mut trees, &recompiled);
    Ok(DecompileV2Report {
        source,
        trees,
        compiled: true,
        resources_not_reproduced: model.resources_not_reproduced(&recompiled),
    })
}

/// Runs the post-convergence finalization stages (`pads_for_identity`,
/// `dead_false_for_identity`, `read_locals_in_place`,
/// `type_engine_fields`, `lint_spellings`, `polish`, `flag_methods`, `loop_allows`,
/// `flip_negations`, `allow_kept_negations`, formatting, and callee-check propagation) without
/// mutating `plan`.
fn finalize_lift(
    model: &Model,
    plan: &Plan,
    cache: &mut TreeCheckCache,
    restored: Checked,
) -> Result<DecompileV2Report> {
    let core = finalize_core(model, plan, cache, restored)?;
    finish_finalize_lift(model, core, cache)
}

/// Runs the compilation and verification fallback ladder until every tree converges.
///
/// When a trial budget is active on this thread ([`sims_antics::v2::TrialBudgetGuard`]), hitting
/// zero builds aborts via [`Failure::Budget`] without mutating further. When `first_compiled` is
/// `Some(slot)`, the first round that compiles cleanly is snapshotted before any verification
/// fallback runs, so trial resets never replay serial compile-error recovery rounds.
pub(super) fn run_ladder(
    model: &mut Model,
    plan: &mut Plan,
    cache: &mut TreeCheckCache,
    mut first_compiled: Option<&mut Option<(Vec<TreeModel>, Plan)>>,
) -> Result<Checked> {
    // Every round lowers at least one tree or statement (or swaps a tree's branch order, at
    // most once per tree and level), so this bound is never reached by
    // a run that converges; it only guards against a bug turning into a hang.
    let max_rounds = 8 + model.trees.len() * 8 + model.statement_count() * 2;
    let mut waited_for_callee: BTreeSet<(u16, u16)> = BTreeSet::new();
    for _ in 0..max_rounds {
        let generated = model.generate(plan);
        if plan.no_stack_for(&generated) {
            continue;
        }
        match model.compile(&generated.text) {
            Err(Failure::Budget) => {
                return Err(Error::new("trial build budget exhausted"));
            }
            Err(Failure::V2 { line, message })
                if plan.drop_strings(model, &generated, line, &message)
                    || plan.drop_variants(model, &generated, line, &message) => {}
            Err(Failure::Air {
                tree: None,
                message,
            }) if plan.drop_strings(model, &generated, None, &message)
                || plan.drop_variants(model, &generated, None, &message) => {}
            Err(Failure::V2 { line, message }) => {
                let tree = line.and_then(|l| generated.tree_at_line(l.saturating_sub(1)));
                let text = line
                    .and_then(|l| generated.text.lines().nth(l.saturating_sub(1)))
                    .unwrap_or("");
                // An extra idiom is turned off before anything is lowered: it may be what
                // clashes with the rest of the tree.
                let unblamed = tree.is_none()
                    && (plan.drop_all_wave3(&generated)
                        || plan.drop_all_wave2(&generated)
                        || plan.drop_all_extras(&generated)
                        || plan.unname_all_locals(&generated)
                        || plan.number_all_raw_bcons(&generated));
                if !unblamed
                    // A local declared `ObjectId` for a type test that the failing line
                    // uses as a number goes back to `i16` first.
                    && !tree.is_some_and(|id| plan.keep_i16_locals(id, &generated, Some(text)))
                    && !tree.is_some_and(|id| plan.drop_pin(id, &generated))
                    && !tree.is_some_and(|id| plan.drop_layout(id, &generated))
                    && !tree.is_some_and(|id| plan.add_frame(model, id))
                    && !tree.is_some_and(|id| plan.unname_lifecycle_locals(model, id, &generated))
                    && !tree.is_some_and(|id| plan.keep_temps_raw(id, &generated))
                    && !tree.is_some_and(|id| plan.unmerge(id, &generated))
                    && !tree.is_some_and(|id| plan.keep_i16_locals(id, &generated, None))
                    && !tree.is_some_and(|id| plan.drop_wave3(id, &generated))
                    && !tree.is_some_and(|id| plan.drop_wave2(id, &generated))
                    && !tree.is_some_and(|id| plan.name_builtin_locals_only(id, &generated))
                    && !tree.is_some_and(|id| plan.drop_inherit(model, id))
                    && !tree.is_some_and(|id| plan.drop_extras(id, &generated))
                    && !tree.is_some_and(|id| plan.unname_locals(id, &generated))
                    && !tree.is_some_and(|id| plan.number_raw_bcons(id, &generated))
                    && !tree.is_some_and(|id| plan.copy_tails(model, id))
                    && !plan.lower_at_line(model, &generated, line)
                    // A tree that fails at its lowest level is left out.
                    && !tree.is_some_and(|id| model.omit(id, &message))
                {
                    return Err(no_compile(&message));
                }
            }
            Err(Failure::Air { tree, message }) => {
                let handled = match tree {
                    Some(id) => {
                        let handled = plan.air_fallback(model, &generated, id, &message)
                            || model.omit(id, &message);
                        if handled && message.contains(LOCALS_SHORT) {
                            // The build stops at the first tree short of locals: one build with
                            // the counts left out finds every other one, so each takes its
                            // next step now instead of a round of its own. One left out
                            // (`omit`) still is, in its own round, with its own message.
                            for (other, (declared, needed)) in model.locals_needed(&generated.text)
                            {
                                if other != id && needed > declared {
                                    let message =
                                        format!("tree declares {declared}{LOCALS_SHORT}{needed}");
                                    plan.air_fallback(model, &generated, other, &message);
                                }
                            }
                            if sims_antics::v2::trial_exhausted() {
                                return Err(Error::new("trial build budget exhausted"));
                            }
                        }
                        handled
                    }
                    None => {
                        plan.drop_all_wave3(&generated)
                            || plan.drop_all_wave2(&generated)
                            || plan.drop_all_extras(&generated)
                            || plan.unname_all_locals(&generated)
                            || plan.number_all_raw_bcons(&generated)
                            || plan.lower_all(model)
                    }
                };
                if !handled {
                    return Err(no_compile(&message));
                }
            }
            Ok(recompiled) => {
                if let Some(slot) = first_compiled.as_deref_mut()
                    && slot.is_none()
                {
                    *slot = Some((model.trees.clone(), plan.clone()));
                }
                let (checks, unproven) = model.check_all(&recompiled, cache);
                // A block given its header may be all its callers were missing (a caller is
                // proven only with its callees), so such a round lowers nothing else.
                let mut changed = false;
                for &id in &unproven {
                    changed |= plan.add_frame(model, id);
                }
                if !changed {
                    // Pass 1: steps before `drop_wave3` (none of which drop a tree's own
                    // spellings).
                    let mut stepped = BTreeSet::new();
                    for &id in &unproven {
                        let took = plan.keep_pads(id, &generated)
                            || plan.keep_save(id, &generated)
                            || plan.pin_nodes(model, id, &generated, &recompiled)
                            || plan.keep_layout(model, id, &generated)
                            || plan.unname_lifecycle_locals(model, id, &generated)
                            || plan.keep_temps_raw(id, &generated)
                            || plan.fix_locals(id)
                            || plan.unmerge(id, &generated)
                            || plan.keep_i16_locals(id, &generated, None);
                        if took {
                            changed = true;
                            stepped.insert(id);
                        }
                    }
                    // Pass 2: in strict mode, if any remaining unproven callee is taking
                    // `drop_inherit` in this round, apply it before callers step down to
                    // `drop_wave3` so callers checked while the callee still inherited wait
                    // one build instead of giving up their own spellings prematurely.
                    let mut dropped_inherit_now = BTreeSet::new();
                    if !model.behavioral {
                        for &id in &unproven {
                            if stepped.contains(&id) {
                                continue;
                            }
                            let has_earlier = (generated.wave3.contains(&id)
                                && !plan.pre_wave3.contains(&id))
                                || (generated.wave2.contains(&id) && !plan.pre_wave2.contains(&id))
                                || (generated.named_other_locals.contains(&id)
                                    && !plan.builtin_locals_only.contains(&id));
                            if !has_earlier && plan.drop_inherit(model, id) {
                                changed = true;
                                stepped.insert(id);
                                dropped_inherit_now.insert(id);
                            }
                        }
                    }
                    // Pass 3: remaining ladder steps, letting unproven callers of a callee
                    // that just dropped `inherit` wait once for the next build.
                    for &id in &unproven {
                        if stepped.contains(&id) {
                            continue;
                        }
                        if !dropped_inherit_now.is_empty()
                            && let Some(t) = model.tree(id)
                            && t.original.instructions.iter().any(|ins| {
                                PRIVATE_TREES.contains(&ins.opcode)
                                    && ins.opcode != id
                                    && dropped_inherit_now.contains(&ins.opcode)
                                    && waited_for_callee.insert((id, ins.opcode))
                            })
                        {
                            continue;
                        }
                        changed |= plan.drop_wave3(id, &generated)
                            || plan.drop_wave2(id, &generated)
                            || plan.name_builtin_locals_only(id, &generated)
                            || plan.drop_inherit(model, id)
                            || plan.drop_extras(id, &generated)
                            || plan.unname_locals(id, &generated)
                            || plan.keep_literal_compares(id, &generated)
                            || plan.other_order(model, id)
                            || plan.copy_tails(model, id)
                            || plan.lower_tree(model, id)
                            || plan.number_raw_bcons(id, &generated);
                    }
                }
                if changed || plan.share_large(model, &generated, &recompiled) {
                    continue;
                }
                return Ok(Checked {
                    generated,
                    recompiled,
                    checks,
                    unproven,
                });
            }
        }
    }
    Err(Error::new("decompiler validation did not converge"))
}

/// Standing rank of a single tree's check verdict (`Identical` > `Equivalent` >
/// `Inconclusive`/`NotChecked` > `Different`/`Omitted`).
///
/// Unlike [`Checked::standing`], this inspects the actual [`TreeCheck`] rather than the
/// ladder's `unproven` scheduling list, so a settled-gap `Equivalent -> Inconclusive` change
/// is always recognized as a regression.
pub(super) fn verdict_rank(check: &TreeCheck) -> u8 {
    match check {
        TreeCheck::Identical => 3,
        TreeCheck::Equivalent => 2,
        TreeCheck::Inconclusive(_) | TreeCheck::NotChecked => 1,
        TreeCheck::Different(_) | TreeCheck::Omitted(_) => 0,
    }
}

/// Whole-object cost of a finalized lift report, compared lexicographically (smaller is better).
///
/// Omissions, `Different` verdicts, and unproven trees (including propagated callee failures
/// and settled gaps) dominate raw tree count, which dominates final reported raw statements
/// (after `read_locals_in_place` and `polish`), which dominates byte-identity count.
pub(super) fn report_cost(trees: &[DecompiledTree]) -> (usize, usize, usize, usize, usize, usize) {
    let mut omitted = 0usize;
    let mut different = 0usize;
    let mut unproven = 0usize;
    let mut raw_trees = 0usize;
    let mut raw_stmts = 0usize;
    let mut not_identical = 0usize;
    for t in trees {
        if matches!(t.check, TreeCheck::Omitted(_)) {
            omitted += 1;
            continue;
        }
        if matches!(t.check, TreeCheck::Different(_)) {
            different += 1;
        }
        if !matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent) {
            unproven += 1;
        }
        if t.style != TreeStyle::Idiomatic {
            raw_trees += 1;
        }
        raw_stmts += t.raw_statements;
        if !matches!(t.check, TreeCheck::Identical) {
            not_identical += 1;
        }
    }
    (
        omitted,
        different,
        unproven,
        raw_trees,
        raw_stmts,
        not_identical,
    )
}
