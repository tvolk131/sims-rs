//! Lint entry points: single sources, spellings, engine fields, behavioral idioms, paths and the file-set driver.

use super::*;

/// Controls which byte-checked proof stages [`lint_v2_sources_inner`] runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LintMode {
    /// All lint rules and all byte-checked proof stages.
    Full,
    /// [`Self::Full`] for the lift's gates and late fixes: the joins of a branch written twice
    /// (`collapsible_duplicate_else`, `collapsible_same_arms`) are not built, since the lift
    /// counts no join in a gate and writes them in its common-tail rounds alone.
    LiftFull,
    /// Only `UNTYPED_ENGINE_FIELD` byte proofs (isolated `field_budget`/`joint_budget`).
    EngineFieldsOnly,
    /// Only the `verified` byte proofs of the [`LIFT_SPELLING_RULES`] (isolated
    /// `TRIAL_BUDGET`), skipping `unwrap_proofs`, `layout_pins` and every other rule's.
    SpellingsOnly,
    /// [`Self::SpellingsOnly`] for `prefer_random_value` alone: the lift's last spelling but one.
    RandomValues,
    /// [`Self::SpellingsOnly`] for `prefer_rel_value` alone: the lift's `Rel` value forms.
    RelValues,
    /// [`Self::SpellingsOnly`] for `manual_range_loop` alone: the lift's last spelling.
    RangeLoops,
    /// [`Self::SpellingsOnly`] for `never_loop` alone: the lift's rewrite of a `while` its
    /// structurer wrote that never goes round again.
    NeverLoops,
    /// [`Self::SpellingsOnly`] for `collapsible_if_chain` alone: the lift's `match` of an
    /// `if x == a .. else if x == b ..` chain on one place.
    MatchChains,
    /// [`Self::SpellingsOnly`] for `hoist_common_tail` alone: the lift's tail chains (a
    /// `match` [`Self::MatchChains`] wrote among them) with their shared last statement once.
    CommonTails,
    /// [`Self::CommonTails`] without the joins of a branch written twice: the hoists of the
    /// lift's earlier rounds, before the typed pass-through calls.
    CommonTailHoists,
    /// [`Self::SpellingsOnly`] for `prefer_positional_param` alone: the lift's last rewrite,
    /// after the `mut` of every binding is settled.
    PositionalParams,
    /// [`Self::SpellingsOnly`] for `explicit_contexts` alone: the lift's v3 capability
    /// contexts, after [`Self::PositionalParams`]. The only mode lowering's context needs
    /// reach the linter in, so no other mode proposes the rule.
    ExplicitContexts,
    /// [`Self::SpellingsOnly`] for `narrow_contexts` alone: the lift's last pass over the
    /// signatures, each `&mut` the body no longer needs written `&` (v3.3 Wave 7E-2). Gets
    /// lowering's context needs, as [`Self::ExplicitContexts`] does.
    NarrowContexts,
    /// [`Self::SpellingsOnly`] for `manual_anim_loop` alone: the lift's loops over an
    /// animation's events, after the passes that move a `let`.
    AnimLoops,
    IterAnys,
    /// [`Self::SpellingsOnly`] for `prefer_void_fn` alone: the lift's void `fn`s.
    VoidFns,
    /// [`Self::SpellingsOnly`] for `quarantine_raw_registers` alone: the behavioral lift's
    /// last rewrite, each run of statements naming a raw register inside `unsafe { }`. The
    /// only mode that proposes the rule.
    Quarantine,
    /// [`Self::SpellingsOnly`] for `cursor_handle` alone: the behavioral lift's runs of
    /// cursor reads written with a handle, before [`Self::Quarantine`]. The only mode that
    /// proposes the rule.
    CursorHandles,
    /// [`Self::CursorHandles`] for the strict lift: a spawn's guard alone folded into the
    /// `Some(o)` its block or the statements after it read (`if let Some(o) = S.spawn()`,
    /// `let Some(o) = S.spawn() else { .. };`), and no other handle (v3.3 Wave 8A-2).
    SpawnHandles,
    /// [`Self::SpellingsOnly`] for `cursor_walk` alone: the lift's `SetToNext` step loops
    /// written as walks, after [`Self::CursorHandles`]. The only mode that proposes the rule.
    CursorWalks,
    /// [`Self::SpellingsOnly`] for `cursor_target` alone: the lift's moves of the cursor
    /// right before a primitive acting on its object written as that primitive's `.on(o)`,
    /// after [`Self::CursorWalks`]. The only mode that proposes the rule.
    CursorTargets,
    /// [`Self::SpellingsOnly`] for `temp_args` alone: the lift's runs of `temp[k] = v;` right
    /// before a call taking its arguments in the temps written as its `temps(..)`, after
    /// [`Self::CursorTargets`]. The only mode that proposes the rule.
    TempArgs,
    /// [`Self::SpellingsOnly`] for `temp_binding` alone: the lift's stores `temp[k] = v;` whose
    /// register later statements read written as a `#[temp(k)] let`, after
    /// [`Self::TempArgs`]. The only mode that proposes the rule.
    TempBindings,
    /// [`Self::SpellingsOnly`] proposing `collapsible_guard_chain` and `prefer_if_let` alone:
    /// the lift's last try of the shapes its passes after its spellers may still make.
    LateGated,
    /// Only the `manual_raw_has_builtin` findings of raw blocks naming `local[N]`, each with
    /// the fix its layout trial proved (the lift's raw-block spelling of such a block).
    RawLocalBlocks,
    /// Skips all `same_bytes` proof trials (`unwrap_proofs`, `layout_pins`, `verified`);
    /// preserves every AST/frame diagnostic (`FRAME_HEADROOM`, `UNBOUNDED_LOOP_WITHOUT_YIELD`,
    /// `NEGATED_COMPARISON`, and `STALE_LINT_ALLOW` on non-byte-checked rules).
    NoByteTrials,
    /// Pure AST + token walk with zero lowering or compilation (for purely syntactic rules
    /// such as `COLLAPSIBLE_ELSE_IF`).
    AstOnly,
    /// [`Self::AstOnly`]'s walk, returning only the rewrites a behavioral lift may verify and
    /// apply (`prefer_std_rng`): changes that build different bytes, never reported by `lint`.
    BehavioralIdioms,
    /// [`Self::AstOnly`]'s walk, returning the proposals of `hoist_common_tail`,
    /// `collapsible_if`, `collapsible_duplicate_else` and `collapsible_same_arms` untried and
    /// `collapsible_else_if`'s findings: the candidates a behavioral lift proves by tree where
    /// they build other bytes.
    CommonTailCandidates,
}

/// Runs only the `untyped_engine_field` verification path of [`lint_v2_source`] on one file,
/// avoiding unrelated `same_bytes` proof compiles (`untyped_engine_constant`, `prefer_method_syntax`,
/// `prefer_question_mark`, `unused_label`, `redundant_keep_layout`) that `engine_field_fixes`
/// discards. Produces the exact same `UNTYPED_ENGINE_FIELD` diagnostics because their proof groups
/// and budget in `verified` are isolated from every other rule.
pub fn lint_v2_engine_fields(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::EngineFieldsOnly)
}

/// Runs only the `verified` proof path of [`lint_v2_source`] on one file, for the
/// [`LIFT_SPELLING_RULES`] alone: it produces their suggestions while skipping
/// `unwrap_proofs`, `layout_pins` and every other rule's byte checks.
pub fn lint_v2_spellings(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::SpellingsOnly)
}

/// `prefer_random_value`'s byte-checked proposals and the other rules' diagnostics of one
/// file, as [`lint_v2_spellings`] finds them: the lift writes the value form of a draw after
/// every pass that reads the statement form.
pub fn lint_v2_random_values(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::RandomValues)
}

/// `prefer_rel_value`'s byte-checked proposals and the other rules' diagnostics of one file,
/// as [`lint_v2_spellings`] finds them (v3.3 Wave 7C-2): the lift writes the value forms of
/// `Rel` reads after every pass that reads or moves their out-parameter's `let`.
pub fn lint_v2_rel_values(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::RelValues)
}

/// `manual_range_loop`'s byte-checked proposals and the other rules' diagnostics of one
/// file, as [`lint_v2_spellings`] finds them: the lift writes range loops after every pass
/// that reads the hand-written loop (its counter assignment and step).
pub fn lint_v2_range_loops(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::RangeLoops)
}

/// `never_loop`'s byte-checked proposals and the other rules' diagnostics of one file, as
/// [`lint_v2_spellings`] finds them: the lift writes a single-shot `while` as `if` before
/// it flips negated tests (a guard's `!b` may be one).
pub fn lint_v2_never_loops(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::NeverLoops)
}

/// `collapsible_if_chain`'s byte-checked proposals and the other rules' diagnostics of one
/// file, as [`lint_v2_spellings`] finds them: the lift writes each `if` chain on one place as
/// its `match` with these fixes, the chains in an arm on the round after their own.
pub fn lint_v2_match_chains(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::MatchChains)
}

/// `prefer_positional_param`'s byte-checked proposals and the other rules' diagnostics of
/// one file, as [`lint_v2_spellings`] finds them: the lift declares each tree's
/// `#[param(N)] let` bindings as its parameters last.
pub fn lint_v2_positional_params(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::PositionalParams)
}

/// `explicit_contexts`' byte-checked proposals for one file: the lift's last rewrite, which
/// declares each tree's and hook's capability contexts (v3 Stage 1) and passes them at its
/// calls. No other entry point proposes the rule: the forms it rewrites are lift-internal.
pub fn lint_v2_explicit_contexts(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::ExplicitContexts)
}

/// `narrow_contexts`' byte-checked proposals for one file (v3.3 Wave 7E-2): each `&mut self`
/// receiver and `&mut` context a lifted signature declares that its body no longer needs,
/// written `&`. Like [`lint_v2_explicit_contexts`], no other entry point proposes the rule.
///
/// # Errors
///
/// When the file does not parse or tokenize.
pub fn lint_v2_narrow_contexts(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::NarrowContexts)
}

/// `quarantine_raw_registers`'s byte-checked proposals of one file (the lift's quarantine
/// mode).
pub fn lint_v2_quarantine(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::Quarantine)
}

/// `cursor_handle`'s byte-checked proposals of one file (the behavioral lift's runs of
/// cursor reads written with a handle), and the other rules' diagnostics.
pub fn lint_v2_cursor_handles(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::CursorHandles)
}

/// [`lint_v2_cursor_handles`] for the strict lift: only the folds of a spawn's guard into the
/// `Some(o)` pattern of `CreateObject::new(..)..spawn()` that its reads then name (its
/// `cursor_handle` diagnostics alone).
pub fn lint_v2_spawn_handles(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    let mut out = lint_one(source, filename, LintMode::SpawnHandles)?;
    out.retain(|d| d.rule == CURSOR_HANDLE);
    Ok(out)
}

/// `cursor_walk`'s byte-checked proposals of one file (the lift's `SetToNext` step loops
/// written as walks, `for obj in SetToNext::X(..)`), and the other rules' diagnostics.
pub fn lint_v2_cursor_walks(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::CursorWalks)
}

/// `cursor_target`'s byte-checked proposals of one file (the lift's `stack_obj = o;` right
/// before a primitive acting on the cursor's object, written as its `.on(o)`), and the other
/// rules' diagnostics.
pub fn lint_v2_cursor_targets(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::CursorTargets)
}

/// `temp_args`'s byte-checked proposals of one file (the lift's `temp[0] = v0; ..` right
/// before a call taking its arguments in the temps, written as its `temps(v0, ..)`), and the
/// other rules' diagnostics.
pub fn lint_v2_temp_args(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::TempArgs)
}

/// `temp_binding`'s byte-checked proposals of one file (the lift's `temp[k] = v;` whose
/// register later statements read, written as a `#[temp(k)] let` those reads name), and the
/// other rules' diagnostics.
pub fn lint_v2_temp_bindings(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::TempBindings)
}

/// [`lint_v2_cursor_handles`] for files that may share a pack (`lint --fix --cursor-handles`).
pub(crate) fn lint_v2_cursor_handle_sources(inputs: &[LintInput]) -> Result<Vec<LintDiagnostic>> {
    lint_v2_sources_inner(inputs, LintMode::CursorHandles)
}

/// `manual_anim_loop`'s byte-checked proposals and the other rules' diagnostics of one file,
/// as [`lint_v2_spellings`] finds them: the lift writes each animation's step loop with a
/// local of its own as the loop over its events, after the passes that move a `let`.
pub fn lint_v2_anim_loops(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::AnimLoops)
}

/// `manual_any`'s byte-checked proposals and the other rules' diagnostics of one file, as
/// [`lint_v2_spellings`] finds them: the lift writes each search loop that returns as soon as
/// an object passes as the tree's result `ITER.any(|p| test)`.
pub fn lint_v2_iter_anys(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::IterAnys)
}

/// `prefer_void_fn`'s byte-checked proposals and the other rules' diagnostics of one file,
/// as [`lint_v2_spellings`] finds them: the lift writes each private always-`true` tree its
/// file only calls as a statement as a void `fn`.
pub fn lint_v2_void_fns(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::VoidFns)
}

/// `hoist_common_tail`'s and `collapsible_if`'s byte-checked proposals and the other rules'
/// diagnostics of one file, as [`lint_v2_spellings`] finds them: the lift writes a tail
/// chain's shared last statement once, after its chains became `match`es, and joins the
/// nested `if` (or `else { if .. }`) the hoist leaves.
pub fn lint_v2_common_tails(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::CommonTails)
}

/// [`lint_v2_common_tails`] without the joins of a branch written twice
/// ([`COLLAPSIBLE_DUPLICATE_ELSE`], [`COLLAPSIBLE_SAME_ARMS`]), which it builds no trial for:
/// the lift's hoists before its typed pass-through calls.
pub fn lint_v2_common_tail_hoists(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::CommonTailHoists)
}

/// [`crate::lint_v2_source`] as the lift's gates and late fixes read it: the joins of a branch
/// written twice ([`COLLAPSIBLE_DUPLICATE_ELSE`], [`COLLAPSIBLE_SAME_ARMS`]) get no trial
/// build and are not reported. Every other finding stands as in the full lint (the joins are
/// built after all of them there).
pub fn lint_v2_source_for_lift(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::LiftFull)
}

/// `collapsible_guard_chain`'s and `prefer_if_let`'s byte-checked proposals and the other
/// rules' diagnostics of one file, as [`lint_v2_spellings`] finds them: the lift tries them
/// once more after its last pass, which may make the shapes they read.
pub fn lint_v2_late_gated(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::LateGated)
}

/// The `manual_raw_has_builtin` findings of one file's raw blocks naming a frame word
/// `local[N]`, each with the fix its build proved (`layout_pins`): the spelling of such a
/// block the lint gives (`stack_obj.attr[5] = local[4];`), which the lift writes for the blocks
/// the locals pass left raw in a tree it blamed as a whole.
pub fn lint_v2_raw_local_blocks(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::RawLocalBlocks)
}

/// Runs [`lint_v2_source`] without byte-checked `same_bytes` proof trials (used by lifter passes
/// that only inspect non-byte-checked rules such as `FRAME_HEADROOM`, `UNBOUNDED_LOOP_WITHOUT_YIELD`,
/// `NEGATED_COMPARISON`, and their `STALE_LINT_ALLOW` directives).
pub fn lint_v2_no_byte_trials(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::NoByteTrials)
}

/// The behavioral-only idiom rewrites of one file (`prefer_std_rng`, and `manual_range_loop`
/// for counters whose `for` may take another frame word), each with a
/// `MaybeIncorrect` fix: they build different bytes and are candidates, which a behavioral lift
/// applies only where its equivalence check proves the tree unchanged. `lint` never reports
/// them.
///
/// # Errors
///
/// When the file does not parse or tokenize.
pub fn lint_v2_behavioral_idioms(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::BehavioralIdioms)
}

/// Runs pure AST/token lint rules on one file without lowering or compiling (used by lifter
/// passes for purely syntactic rules such as `COLLAPSIBLE_ELSE_IF`).
pub fn lint_v2_ast_only(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::AstOnly)
}

/// The `hoist_common_tail`, `collapsible_if`, `collapsible_duplicate_else` and
/// `collapsible_same_arms` rewrites of one file as proposed, without the build that decides
/// whether `lint` reports them, and its `collapsible_else_if` findings (v3.3 Waves 7D-2 and
/// 7E-2): the candidates a behavioral lift keeps where the tree they rewrite is proven to
/// behave as before (a hoist or a join merging two copies of a statement builds other bytes).
/// No lowering or compiling.
///
/// # Errors
///
/// When the file does not parse or tokenize.
pub fn lint_v2_common_tail_candidates(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_one(source, filename, LintMode::CommonTailCandidates)
}

/// Lints the `.antics` files named by `paths` (directories walked for `*.antics`)
/// together. Returns the diagnostics and each file's source, keyed by its shown name.
pub fn lint_v2_paths(paths: &[PathBuf]) -> Result<(Vec<LintDiagnostic>, BTreeMap<String, String>)> {
    let files = sims_antics::v2::fmt::collect_antics_files(paths)?;
    let mut inputs = Vec::new();
    for path in files {
        let source = std::fs::read_to_string(&path)
            .map_err(|e| Error::new(format!("failed to read {}: {e}", path.display())))?;
        // `.air` shares the extension; it is not v2.
        if !sims_antics::v2::is_v2_source(&source) {
            continue;
        }
        inputs.push(LintInput {
            name: path.display().to_string(),
            pack_dir: pack_dir_of(&path),
            path: Some(path),
            source,
        });
    }
    let diagnostics = lint_v2_sources(&inputs)?;
    let sources = inputs.into_iter().map(|i| (i.name, i.source)).collect();
    Ok((diagnostics, sources))
}

/// The nearest ancestor directory of `path` holding a `pack.toml`.
#[must_use]
pub fn pack_dir_of(path: &Path) -> Option<PathBuf> {
    let abs = std::fs::canonicalize(path).ok()?;
    abs.ancestors()
        .skip(1)
        .find(|d| d.join("pack.toml").is_file())
        .map(Path::to_path_buf)
}

/// [`lint_v2_sources_inner`] on the one in-memory file `source`, named `filename`.
fn lint_one(source: &str, filename: &str, mode: LintMode) -> Result<Vec<LintDiagnostic>> {
    lint_v2_sources_inner(
        &[LintInput {
            name: filename.to_owned(),
            source: source.to_owned(),
            path: None,
            pack_dir: None,
        }],
        mode,
    )
}

/// Lints a set of files sharing one symbol table.
pub fn lint_v2_sources(inputs: &[LintInput]) -> Result<Vec<LintDiagnostic>> {
    lint_v2_sources_inner(inputs, LintMode::Full)
}

fn lint_v2_sources_inner(inputs: &[LintInput], mode: LintMode) -> Result<Vec<LintDiagnostic>> {
    let mut parsed = Vec::with_capacity(inputs.len());
    for input in inputs {
        let (ast, expr_syntax) = sims_antics::v2::parser::parse_v2_with_expr_syntax(&input.source)
            .map_err(|e| {
                let at = e
                    .span
                    .map(|s| format!(":{}:{}", s.line, s.column))
                    .unwrap_or_default();
                Error::new(format!("{}{at}: {}", input.name, e.message))
            })?;
        let tokens = tokenize(&input.source)?;
        parsed.push((input, ast, tokens, expr_syntax));
    }
    let mut symbols = Symbols::default();
    for (input, ast, tokens, _) in &parsed {
        symbols.add_file(ast, tokens);
        symbols
            .bcon_paths
            .extend(bcon_path_reads(input, ast, tokens));
    }

    let mut out = Vec::new();
    let mut recording: Option<super::memo::Recording> = None;
    for (input, ast, tokens, expr_syntax) in &parsed {
        if !super::memo::take_build() {
            return Ok(Vec::new());
        }
        let directives = Directives::scan(&input.source, tokens);
        let mut inc_base: Option<std::rc::Rc<sims_antics::v2::lower::IncrementalV2Base>> = None;
        let fast_single = input.pack_dir.is_none()
            && !matches!(
                mode,
                LintMode::NoByteTrials
                    | LintMode::AstOnly
                    | LintMode::BehavioralIdioms
                    | LintMode::CommonTailCandidates
            )
            && ast
                .items
                .iter()
                .filter(|i| matches!(i, V2Item::Object(_)))
                .count()
                == 1;
        let (
            lower_error,
            lowers,
            frames,
            (self_attr_indices, quiet_negations, context_needs),
            compiled,
        ) = if matches!(
            mode,
            LintMode::AstOnly | LintMode::BehavioralIdioms | LintMode::CommonTailCandidates
        ) {
            (
                None,
                false,
                None,
                (BTreeMap::new(), BTreeSet::new(), Vec::new()),
                None,
            )
        } else if fast_single
            && let Ok(built) = sims_antics::v2::lower::IncrementalV2Base::build_with_compile(
                &input.name,
                &input.source,
            )
        {
            // A run of one file whose build gave an incremental base may be kept, and one
            // kept is answered with its builds charged again (`memo`).
            if let [_] = inputs
                && let Some(base) = &built.base
            {
                if let Some(kept) = super::memo::answer(mode, input, base) {
                    return Ok(kept);
                }
                recording = Some(super::memo::Recording::start(mode, input, base));
            }
            let frames = BTreeMap::from([(built.compiled.name.clone(), air_frames(&built.air))]);
            let self_attr_indices =
                BTreeMap::from([(built.compiled.name.clone(), built.self_attr_indices)]);
            inc_base = built.base;
            (
                None,
                true,
                Some(frames),
                (
                    self_attr_indices,
                    built.quiet_negations,
                    built.context_needs,
                ),
                Some(vec![built.compiled]),
            )
        } else {
            let lowered = expand_for_lint(input);
            let lower_error = lowered.as_ref().err().copied();
            let expanded = lowered.ok();
            let lowers = expanded.is_some();
            let frames = expanded.as_ref().map(|objects| {
                objects
                    .iter()
                    .map(|e| (e.name.clone(), air_frames(&e.air)))
                    .collect()
            });
            let self_attr_indices: BTreeMap<String, BTreeSet<i64>> = expanded
                .as_ref()
                .map(|objects| {
                    objects
                        .iter()
                        .map(|e| (e.name.clone(), e.self_attr_indices.clone()))
                        .collect()
                })
                .unwrap_or_default();
            // Quiet only where no object lowers the test loud (a shared helper's copies).
            let loud: BTreeSet<&(usize, usize, String)> = expanded
                .iter()
                .flatten()
                .flat_map(|e| &e.loud_negations)
                .collect();
            let quiet_negations: BTreeSet<(usize, usize, String)> = expanded
                .iter()
                .flatten()
                .flat_map(|e| &e.quiet_negations)
                .filter(|k| !loud.contains(k))
                .cloned()
                .collect();
            let context_needs: Vec<sims_antics::v2::lower::capabilities::ContextNeed> = expanded
                .iter()
                .flatten()
                .flat_map(|e| e.context_needs.iter().cloned())
                .collect();
            let compiled: Option<Vec<sims_antics::compile::CompiledObject>> =
                expanded.and_then(|objects| {
                    objects
                        .into_iter()
                        .enumerate()
                        .map(|(i, e)| {
                            if i > 0 && !super::memo::take_build() {
                                return None;
                            }
                            sims_antics::v2::compile_expanded_v2_object_for_check(e).ok()
                        })
                        .collect()
                });
            (
                lower_error,
                lowers,
                frames,
                (self_attr_indices, quiet_negations, context_needs),
                compiled,
            )
        };
        if sims_antics::v2::trial_exhausted() {
            return Ok(Vec::new());
        }
        let compiles = compiled.is_some();
        let frames = frames.map(|f| verified_frames(f, compiled.as_deref()));
        // The attribute slots the `#[test] fn`s use (v3.2 Wave 6E-1): a production build
        // leaves them out, so a state only a test reads by slot is still used.
        let mut self_attr_indices = self_attr_indices;
        if !ast.tests.is_empty()
            && compiles
            && !matches!(
                mode,
                LintMode::AstOnly | LintMode::BehavioralIdioms | LintMode::CommonTailCandidates
            )
        {
            let built = match pack_config(input) {
                Some(Ok((label, config))) => {
                    sims_antics::v2::expand_v2_source_with_tests(&label, &input.source, &config)
                }
                Some(Err(e)) => Err(e),
                None => sims_antics::v2::expand_v2_source_with_tests(
                    &input.name,
                    &input.source,
                    &sims_antics::v2::PackResolverConfig::default(),
                ),
            };
            if let Ok(Some(e)) = built {
                self_attr_indices
                    .entry(e.name.clone())
                    .or_default()
                    .extend(e.self_attr_indices.iter().copied());
            }
        }
        let mut cx = FileLinter {
            expr_syntax,
            file: &input.name,
            inline_helpers: file_inline_helpers(ast),
            extern_mods: file_extern_mods(ast),
            foreign_uses: file_has_foreign_uses(ast),
            slot_names: file_slot_names(ast),
            lines: input.source.lines().collect(),
            symbols: &symbols,
            callables: file_callables(ast, &symbols, None),
            own_callables: file_callables_with(ast, &symbols, None, false),
            sure_callables: file_sure_callables(ast),
            std_rel_try: file_std_rel_try(ast),
            std_rel_column: file_std_rel_column(ast),
            enums: file_enums(input, ast),
            enum_value_heads: BTreeSet::new(),
            states: file_states(ast),
            body_scope: None,
            frames,
            self_attr_indices,
            quiet_negations,
            // The lift's mode alone: no other mode proposes `explicit_contexts`.
            context_needs: if matches!(mode, LintMode::ExplicitContexts | LintMode::NarrowContexts)
            {
                context_needs
            } else {
                Vec::new()
            },
            quarantine: mode == LintMode::Quarantine,
            cursor_handles: matches!(mode, LintMode::CursorHandles | LintMode::SpawnHandles),
            spawn_handles_only: mode == LintMode::SpawnHandles,
            cursor_walks: mode == LintMode::CursorWalks,
            narrow_contexts: mode == LintMode::NarrowContexts,
            invert_tails: mode != LintMode::CommonTailHoists,
            mixed_ifs: !matches!(
                mode,
                LintMode::CommonTailHoists | LintMode::CommonTailCandidates
            ),
            cursor_targets: mode == LintMode::CursorTargets,
            temp_args: mode == LintMode::TempArgs,
            temp_bindings: mode == LintMode::TempBindings,
            object: None,
            object_template: None,
            object_template_params: None,
            object_template_states: None,
            object_semi_global: false,
            template_lifecycle_hooks: BTreeMap::new(),
            foreign_template: false,
            string_tables_by_name: BTreeMap::new(),
            dialog_strings: Vec::new(),
            tables: BTreeMap::new(),
            tree: None,
            self_handles: BTreeSet::new(),
            clobber_cleanups: Vec::new(),
            sim_body: false,
            temp_places: BTreeMap::new(),
            body_has_glue: false,
            void_tail: None,
            in_block: 0,
            in_guard: 0,
            in_unsafe: 0,
            in_cancel_loop: 0,
            negating_loops: Vec::new(),
            consts: file_consts(ast),
            raw_bodies: directives.raw_bodies.clone(),
            raw_ends: directives.raw_ends.clone(),
            pin_sites: pin_sites(tokens),
            layout_pin: None,
            layout_trials: Vec::new(),
            unwrap_trials: Vec::new(),
            unwrap_tried: BTreeSet::new(),
            brace_pairs: brace_pairs(tokens),
            line_starts: directives.line_starts.clone(),
            sims: Vec::new(),
            sim_bindings: BTreeSet::new(),
            object_me: false,
            object_tree: false,
            me_bcon: symbols.bcon_names.contains("me"),
            bound: BTreeSet::new(),
            loop_handles: BTreeSet::new(),
            raw_declared: BTreeSet::new(),
            raw_blocks: Vec::new(),
            raw_edges: false,
            written: BTreeSet::new(),
            assigned: None,
            air_consts: BTreeMap::new(),
            source: &input.source,
            tokens,
            only_called: std::cell::OnceCell::new(),
            else_named: else_named(tokens),
            uses: &ast.uses,
            item_names: ast
                .items
                .iter()
                .filter_map(item_name)
                .map(str::to_owned)
                .collect(),
            std_globals: ast.uses.iter().any(|u| {
                (u.module_path == ["std", "globals"] && u.items.iter().any(|i| i.name == "*"))
                    || (u.module_path == ["std"]
                        && u.items
                            .iter()
                            .any(|i| i.name == "globals" && i.alias.is_none()))
            }),
            pending: Vec::new(),
            secondary: false,
            stmt: None,
            stmt_flows: false,
            body: 0,
            unbuilt: false,
            in_template: false,
            const_names: const_bindings(tokens)
                .into_iter()
                .flat_map(|b| b.names.into_iter().map(|(_, n)| n))
                .collect(),
            block_const_names: block_const_names(tokens, ast),
            guid_scope: BTreeMap::new(),
            wide: wide_strings(tokens),
            diags: Vec::new(),
            behavioral: Vec::new(),
            draw_sites: BTreeMap::new(),
            draw_opaque: false,
        };
        cx.enum_value_heads = file_enum_value_heads(ast, &cx.enums);
        cx.lint_file(ast);
        cx.const_scopes(ast, tokens);
        cx.duplicate_std_globals(ast);
        cx.frame_headroom(ast, compiled.as_deref());
        let pending = std::mem::take(&mut cx.pending);
        let layout_trials = std::mem::take(&mut cx.layout_trials);
        let unwrap_trials = std::mem::take(&mut cx.unwrap_trials);
        let behavioral = std::mem::take(&mut cx.behavioral);
        let mut diags = match mode {
            LintMode::BehavioralIdioms => behavioral,
            LintMode::CommonTailCandidates => cx
                .diags
                .into_iter()
                .filter(|d| d.rule == COLLAPSIBLE_ELSE_IF)
                .chain(
                    pending
                        .iter()
                        .filter(|p| COMMON_TAIL_RULES.contains(&p.diag.rule))
                        .map(|p| p.diag.clone()),
                )
                .collect(),
            _ => cx.diags,
        };
        // The two errors that cannot be allowed stand only where `check` rejects the file
        // (the lint reads lowering's rules approximately): lowering stops on the line of one
        // of them, or the `.air` it emits does not compile.
        let stops_at = |rule: &str, diags: &[LintDiagnostic]| {
            lower_error
                .flatten()
                .is_some_and(|at| diags.iter().any(|d| d.rule == rule && d.line == at.line))
        };
        let me_stands = stops_at(OBJECT_TREE_ME_FIELD, &diags);
        let raw_stands = (lowers && !compiles) || stops_at(RAW_SYNTAX, &diags);
        diags.retain(|d| match d.rule {
            OBJECT_TREE_ME_FIELD => me_stands,
            RAW_SYNTAX => raw_stands,
            _ => true,
        });
        for (line, column, name) in &directives.unknown {
            diags.push(LintDiagnostic {
                rule: UNKNOWN_LINT_RULE,
                severity: Severity::Warning,
                file: input.name.clone(),
                line: *line,
                column: *column,
                message: format!("unknown lint rule `{name}`"),
                help: Some(format!(
                    "known rules: {}",
                    LINT_RULES
                        .iter()
                        .filter(|r| r.name != UNKNOWN_LINT_RULE)
                        .map(|r| r.name)
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
                suggestion: None,
                note: None,
                fix: None,
            });
        }
        if let Some(original) = compiled.as_deref() {
            match mode {
                LintMode::AstOnly | LintMode::BehavioralIdioms | LintMode::CommonTailCandidates => {
                }
                LintMode::EngineFieldsOnly => {
                    let pending: Vec<Pending> = pending
                        .into_iter()
                        .filter(|p| p.diag.rule == UNTYPED_ENGINE_FIELD)
                        .collect();
                    let (stand, _) =
                        verified(input, original, pending, &diags, inc_base.as_deref());
                    if sims_antics::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                    diags.extend(stand);
                }
                LintMode::SpellingsOnly
                | LintMode::RandomValues
                | LintMode::RelValues
                | LintMode::RangeLoops
                | LintMode::NeverLoops
                | LintMode::MatchChains
                | LintMode::CommonTails
                | LintMode::CommonTailHoists
                | LintMode::PositionalParams
                | LintMode::ExplicitContexts
                | LintMode::NarrowContexts
                | LintMode::AnimLoops
                | LintMode::IterAnys
                | LintMode::VoidFns
                | LintMode::Quarantine
                | LintMode::CursorHandles
                | LintMode::SpawnHandles
                | LintMode::CursorWalks
                | LintMode::CursorTargets
                | LintMode::TempArgs
                | LintMode::TempBindings
                | LintMode::LateGated => {
                    // The lift writes the value form of a draw, then range loops, last (after
                    // the passes that read `random(&mut ..)` and the hand-written loops), so
                    // the spelling passes do not try them; each of those modes tries its rule
                    // alone.
                    let only: &[&str] = match mode {
                        LintMode::RandomValues => &[PREFER_RANDOM_VALUE],
                        LintMode::RelValues => &[PREFER_REL_VALUE],
                        LintMode::RangeLoops => &[MANUAL_RANGE_LOOP],
                        LintMode::NeverLoops => &[NEVER_LOOP],
                        LintMode::MatchChains => &[COLLAPSIBLE_IF_CHAIN],
                        LintMode::CommonTails => COMMON_TAIL_RULES,
                        LintMode::CommonTailHoists => &[HOIST_COMMON_TAIL, COLLAPSIBLE_IF],
                        LintMode::PositionalParams => &[PREFER_POSITIONAL_PARAM],
                        LintMode::ExplicitContexts => &[EXPLICIT_CONTEXTS],
                        LintMode::NarrowContexts => &[NARROW_CONTEXTS],
                        LintMode::AnimLoops => &[MANUAL_ANIM_LOOP],
                        LintMode::IterAnys => &[MANUAL_ANY],
                        LintMode::VoidFns => &[PREFER_VOID_FN],
                        LintMode::Quarantine => &[QUARANTINE_RAW_REGISTERS],
                        LintMode::CursorHandles | LintMode::SpawnHandles => &[CURSOR_HANDLE],
                        LintMode::CursorWalks => &[CURSOR_WALK],
                        LintMode::CursorTargets => &[CURSOR_TARGET],
                        LintMode::TempArgs => &[TEMP_ARGS],
                        LintMode::TempBindings => &[TEMP_BINDING],
                        LintMode::LateGated => {
                            &[COLLAPSIBLE_GUARD_CHAIN, PREFER_IF_LET, UNUSED_UNSAFE]
                        }
                        // The spelling passes write these rules alone: a proposal of another
                        // rule would only spend builds they need.
                        _ => LIFT_SPELLING_RULES,
                    };
                    let pending: Vec<Pending> = pending
                        .into_iter()
                        .filter(|p| only.contains(&p.diag.rule))
                        .collect();
                    let (stand, _) =
                        verified(input, original, pending, &diags, inc_base.as_deref());
                    if sims_antics::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                    diags.extend(stand);
                }
                LintMode::RawLocalBlocks => {
                    let trials: Vec<LayoutTrial> = layout_trials
                        .into_iter()
                        .filter(|t| t.finding.is_some())
                        .collect();
                    // Only the findings a build proved: the others are not reported.
                    diags.clear();
                    layout_pins(input, original, &trials, &mut diags, inc_base.as_deref());
                    if sims_antics::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                }
                LintMode::NoByteTrials => {
                    let seen: Vec<LintDiagnostic> = diags
                        .iter()
                        .chain(pending.iter().map(|p| &p.diag))
                        .cloned()
                        .collect();
                    diags.extend(stale_allows(&directives, &seen, &input.name));
                }
                LintMode::Full | LintMode::LiftFull => {
                    let pending: Vec<Pending> = if mode == LintMode::LiftFull {
                        pending
                            .into_iter()
                            .filter(|p| {
                                ![COLLAPSIBLE_DUPLICATE_ELSE, COLLAPSIBLE_SAME_ARMS]
                                    .contains(&p.diag.rule)
                            })
                            .collect()
                    } else {
                        pending
                    };
                    let shown: Vec<UnwrapTrial> = unwrap_trials
                        .into_iter()
                        .filter(|t| !directives.allows(UNUSED_LABEL, t.at.line))
                        .collect();
                    unwrap_proofs(input, original, &shown, &mut diags, inc_base.as_deref());
                    if sims_antics::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                    let mut untried = layout_pins(
                        input,
                        original,
                        &layout_trials,
                        &mut diags,
                        inc_base.as_deref(),
                    );
                    if sims_antics::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                    let (stand, later) =
                        verified(input, original, pending, &diags, inc_base.as_deref());
                    if sims_antics::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                    untried.extend(later);
                    diags.extend(stand);
                    let seen: Vec<LintDiagnostic> = diags.iter().chain(&untried).cloned().collect();
                    diags.extend(stale_allows(&directives, &seen, &input.name));
                    // A tree `prefer_void_fn` proved void is the advice `always_returns_const`
                    // gives it: one finding, with the fix.
                    let void_fns: BTreeSet<usize> = diags
                        .iter()
                        .filter(|d| d.rule == PREFER_VOID_FN)
                        .map(|d| d.line)
                        .collect();
                    diags.retain(|d| {
                        !(d.rule == ALWAYS_RETURNS_CONST && void_fns.contains(&d.line))
                    });
                }
            }
        }
        for mut d in diags {
            if !directives.allows(d.rule, d.line) {
                out.push(d);
                continue;
            }
            if rule(d.rule).is_some_and(|r| r.suppressible) {
                continue;
            }
            d.note = Some(unsuppressible_note(d.rule));
            out.push(d);
        }
    }
    out.sort_by(|a, b| {
        (&a.file, a.line, a.column, a.rule).cmp(&(&b.file, b.line, b.column, b.rule))
    });
    out.dedup();
    if let Some(recording) = recording {
        recording.keep(&out);
    }
    Ok(out)
}
