//! High-level `.antics` v2 decompiler: compiled object `.iff` -> readable v2 source.
//!
//! Every private tree is lifted with the structured `.air` lifter, parsed with the `.air`
//! parser and translated statement by statement into v2 idioms. Anything without a v2
//! spelling stays a minimal `raw { ... }` statement holding the lifted `.air`.
//!
//! The decompiler checks what it writes. It compiles the generated object with the real
//! v2 compiler and compares every original private tree with its recompiled twin using
//! [`check_bhav_equivalent_combined`]. A statement the compiler rejects falls back to
//! `raw`, and a tree that is not shown equivalent falls back to an all-`raw` body (see
//! `docs/decisions/20261123-antics-v2-fmt-and-decompiler.md`). The finished text always
//! goes through [`format_v2_source`].

use crate::arity_catalog::{bhav_arities_in_range, vm_kept_bhavs};
use crate::ast::{
    AssignOp, CallTarget, CompareOp, Condition, LocalRef, Operand, OperandRef, PrimitiveCall,
    SlotSpec, Stmt, StringRef, Target,
};
use crate::error::{Error, Result};
use crate::ir::BhavChunk;
use crate::lift::{format_bhav_labeled_air_with_arities, lift_bhav};
use crate::node_order::{QuarantinedPin, TreePin, match_tree_pin_quarantined};
use crate::structure_lift::{
    LiftOptions, StructuredLiftOutcome, lift_bhav_structured_copying_tails,
    lift_bhav_structured_in_node_order, lift_bhav_structured_labelled,
    lift_bhav_structured_with_arities,
};
use crate::v2::ast::{is_reserved_type_name, object_type_ident};
use crate::v2::fmt::format_v2_source;
use crate::v2::parser::snake_case_ident;
use crate::v2::{
    PackResolverConfig, compile_expanded_v2_object_for_check, expand_v2_source_to_objects,
};
use crate::verify::{
    EquivOptions, EquivResult, LibraryPrivateCallers, LiveContext, LiveOptions, apply_operand_pad,
    canonicalize_primitive_operands, check_bhav_equivalent_combined, common_callee_temp_effects,
    compute_callee_temp_effects, compute_live_out_temps, main_callback_trees, same_tree_bytes,
};
use sims_formats::behavior::{Instruction, InteractionTable, ObjectDefinition};
use sims_formats::iff::{Chunk, Iff};
use sims_formats::strings::StringTable;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// Private BHAV IDs a decompiled object declares as its own trees.
const PRIVATE_TREES: std::ops::RangeInclusive<u16> = 4096..=8191;
/// Private BCON chunk IDs a v2 `bcon` table can declare.
const PRIVATE_BCONS: std::ops::RangeInclusive<u16> = 4096..=4159;
/// Highest attribute slot a v2 `state` may bind (`parser::MAX_STATE_SLOT`).
const MAX_STATE_SLOT: i16 = 255;
/// OBJD words holding the main and init tree IDs (after the 32-bit version).
const OBJD_MAIN_WORD: usize = 3;
const OBJD_INIT_WORD: usize = 41;
/// The Run Tree By Name primitive, and the string table its names are in.
const RUN_TREE_BY_NAME: u16 = 28;
const TREE_NAMES_TABLE: u16 = 303;
/// Primitives that look a tree up by a fixed name (the other `sims-vm`
/// `Program::named_tree` callers): Create Object Instance runs `init visitor`, Go To
/// Relative Position and Go To Routing Slot (one routing state machine) ask or wait by
/// name and run `Route failure feedback`, and Reach runs `CT - Grab`/`CT - Put`. Which
/// object's file is searched first varies, so the names are checked in this file
/// whichever it is.
const FIXED_NAME_LOOKUPS: [(u16, &[&str]); 4] = [
    // Only with `FROM_RECORD` (byte 5 bit 2): see `fixed_names`.
    (42, &["init visitor"]),
    (
        27,
        &[
            "route ask to move animation",
            "route waiting animation",
            "Route failure feedback",
        ],
    ),
    (
        45,
        &[
            "route ask to move animation",
            "route waiting animation",
            "Route failure feedback",
        ],
    ),
    (47, &["CT - Grab", "CT - Put"]),
];
/// Create Object Instance's operand byte and flag under which it runs `init visitor`.
const CREATE_OBJECT: u16 = 42;
const CREATE_FROM_RECORD: u8 = 0x04;
/// Run Functional Tree: the stack object runs the callback a function names.
const RUN_FUNCTIONAL_TREE: u16 = 20;
/// Primitives whose VM work may run object callbacks (`sims-vm` `.callback(`): of the
/// object they move, of its container, or of the target of a queued action they
/// cancel. Grab (4), Drop (5), Burn (9), Push Interaction (13), Find Location For (16),
/// Idle For Input (17), Remove Object Instance (18), Go To Relative Position (27), UI
/// Effect (34), Create Object Instance (42), Drop Onto (43), Go To Routing Slot (45),
/// Snap (46) and Reach (47); Dialog (36) too when it builds a portrait person
/// ([`runs_callbacks`]).
const CALLBACK_PRIMITIVES: [u16; 14] = [4, 5, 9, 13, 16, 17, 18, 27, 34, 42, 43, 45, 46, 47];
const DIALOG: u16 = 36;
/// Expression, and the operand scopes through which it reads object definitions
/// (`sims-vm` `memory.rs`): the stack object's words (21), the type-attribute record
/// that definition words 92 and 93 of me (36) or the stack object (37) may name, and
/// a neighbor's linked definition (38); and whether the stack object's callback table
/// names a tree (35).
const EXPRESSION: u16 = 2;
const DEFINITION_SCOPES: [u8; 4] = [21, 36, 37, 38];
const CALLBACK_SCOPE: u8 = 35;
/// When an OBJD has no OBJf table, the VM reads its callbacks from these OBJD byte
/// offsets, in callback order (`sims-vm` `program.rs` `DEFINITION_CALLBACKS`).
const DEFINITION_CALLBACKS: [usize; 30] = [
    0x56, 0x0a, 0x5e, 0x68, 0x78, 0x2a, 0x7c, 0x64, 0x9c, 0x58, 0x94, 0x60, 0x5a, 0x6a, 0x6e, 0x22,
    0x0c, 0x18, 0x30, 0x32, 0x34, 0x36, 0x38, 0x3a, 0x3c, 0x3e, 0x40, 0x42, 0x76, 0xa0,
];
/// OBJD word (after the version) holding how many attributes an instance gets.
const OBJD_ATTRIBUTES_WORD: usize = 56;

/// Options for [`decompile_iff_to_v2`].
#[derive(Debug, Clone)]
pub struct DecompileV2Options {
    /// Argument counts of library trees the object calls (global `256..=4095`,
    /// semi-global `8192+`), e.g. from an install's arity catalog. Private trees' counts
    /// always come from the file itself.
    pub library_arities: BTreeMap<u16, usize>,
    /// Optional BHAV labels for the same global and semi-global libraries.
    pub library_names: BTreeMap<u16, String>,
    /// Conservative `(may_read_temps, may_write_temps)` bitmasks for trusted global
    /// (`256..=4095`) and semi-global (`8192+`) library trees (behavioral mode only).
    pub library_temp_effects: BTreeMap<u16, (u8, u8)>,
    /// Audit of external global/semi-global libraries for calls back into private trees
    /// (behavioral mode only).
    pub library_private_callers: LibraryPrivateCallers,
    /// Compile the generated source and check every tree against the original, falling
    /// back to `raw` where needed (default `true`). Without it the output is the most
    /// readable translation, unchecked.
    pub validate: bool,
    /// Check trees under the behavioral relation (`lift --v2 --behavioral`, the relation of
    /// `verify-equiv --behavioral`, `docs/decisions/20261123-verifier-behavioral-mode.md`)
    /// instead of the strict one (default `false`). Node numbers and frame storage are
    /// then not compared, so a proof holds only for runs that start and end under one
    /// build. Every other check (headers, sounds, strings, object gaps, unproven callees)
    /// is unchanged. The source says so in its header.
    pub behavioral: bool,
}

impl Default for DecompileV2Options {
    fn default() -> Self {
        Self {
            library_arities: BTreeMap::new(),
            library_names: BTreeMap::new(),
            library_temp_effects: BTreeMap::new(),
            library_private_callers: LibraryPrivateCallers::default(),
            validate: true,
            behavioral: false,
        }
    }
}

/// How a tree's body was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TreeStyle {
    /// v2 idioms, with `raw { ... }` only for statements without a v2 spelling.
    Idiomatic,
    /// The whole structured lifted body in one `raw { ... }` block.
    Raw,
    /// The labeled-CFG lift (`@n0:` nodes) in one `raw { ... }` block: the original
    /// nodes, one for one.
    RawLabeled,
}

/// What the validation found for one original tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeCheck {
    /// The recompiled tree has the original's exact bytes.
    Identical,
    /// The equivalence checker proved the recompiled tree equivalent.
    Equivalent,
    /// The checker could not decide.
    Inconclusive(String),
    /// The checker found a counterexample even for the all-`raw` body.
    Different(String),
    /// The tree is not in the output (unsupported header, see the reason).
    Omitted(String),
    /// Validation was off.
    NotChecked,
}

/// One original private tree in a [`DecompileV2Report`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecompiledTree {
    pub id: u16,
    pub style: TreeStyle,
    /// An `init`/`main` tree written as a plain `#[bhav] fn`, because an `init`/`main` block
    /// (which takes no `#[frame]`) did not reproduce it. The compiler then adds its own
    /// lifecycle tree at a fresh ID.
    pub standalone_lifecycle: bool,
    /// Statements left as `raw` inside an idiomatic body.
    pub raw_statements: usize,
    pub check: TreeCheck,
}

/// Decompiled source plus per-tree validation results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecompileV2Report {
    pub source: String,
    pub trees: Vec<DecompiledTree>,
    /// Whether the final source compiled (always `false` when validation is off).
    pub compiled: bool,
    /// Behaviour-relevant resource chunks of the original (`"STR# 300"`) that the
    /// recompiled object does not carry byte for byte. Tree checks cover code,
    /// constants, callee shapes and sounds; trees that read these resources (strings,
    /// interaction tables, slots) may still behave differently.
    pub resources_not_reproduced: Vec<String>,
}

impl DecompileV2Report {
    /// Trees whose check found a counterexample.
    #[must_use]
    pub fn counterexamples(&self) -> usize {
        self.trees
            .iter()
            .filter(|t| matches!(t.check, TreeCheck::Different(_)))
            .count()
    }
}

/// Decompiles a compiled object `.iff` into canonical `.antics` v2 source.
///
/// See [`decompile_iff_to_v2_report`] for the per-tree validation results.
pub fn decompile_iff_to_v2(iff: &Iff, options: &DecompileV2Options) -> Result<String> {
    Ok(decompile_iff_to_v2_report(iff, options)?.source)
}

/// Decompiles a compiled object `.iff` and reports how each private tree was written and
/// what validation found.
pub fn decompile_iff_to_v2_report(
    iff: &Iff,
    options: &DecompileV2Options,
) -> Result<DecompileV2Report> {
    // Run the entire lift on one deep-stack thread so recursive passes (v2 parser, lowering,
    // `.air` compiler, linter) reuse `ON_DEEP_STACK` instead of spawning an OS thread per build.
    let iff_clone = iff.clone();
    let opts_clone = options.clone();
    crate::deep_stack::run(move || decompile_iff_to_v2_report_inner(&iff_clone, &opts_clone))
}

fn decompile_iff_to_v2_report_inner(
    iff: &Iff,
    options: &DecompileV2Options,
) -> Result<DecompileV2Report> {
    let mut model = Model::build(iff, options)?;
    let mut plan = Plan::initial(&model);
    if !options.validate {
        // No `polish` runs here, so a GUID constant kept for its raw-block step goes.
        let text = clear_unused_guid_consts(&model.generate(&plan).text, &model.guid_consts, &[]);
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
        return Ok(DecompileV2Report {
            source,
            trees,
            compiled: false,
            resources_not_reproduced: Vec::new(),
        });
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
    if let Some((initial_trees, initial_plan)) = first_compiled {
        try_drop_callee_inherit(
            &mut model,
            &mut plan,
            &mut cache,
            &initial_trees,
            &initial_plan,
            restored,
        )
    } else {
        finalize_lift(&model, &plan, &mut cache, restored)
    }
}

/// State produced by the cost- and verdict-determining stages of finalization
/// (`pads_for_identity`, `read_locals_in_place`, and `type_engine_fields`).
///
/// Everything that runs after this point in strict mode (`lint_spellings`, `polish` other than
/// `raw_builtin_spellings`, `flag_methods`, `loop_allows`, `allow_kept_negations`, and
/// `format_v2_source`) strictly preserves `recompiled.iff_bytes`, `checks`, and `style`.
struct FinalizedCore {
    final_plan: Plan,
    generated: Generated,
    text: String,
    recompiled: RecompiledFile,
    checks: BTreeMap<u16, TreeCheck>,
}

/// Runs `pads_for_identity`, `read_locals_in_place`, and `type_engine_fields` without mutating
/// `plan`. Stops early and returns an error if the active trial build budget runs out.
fn finalize_core(
    model: &Model,
    plan: &Plan,
    cache: &mut TreeCheckCache,
    restored: Checked,
) -> Result<FinalizedCore> {
    let mut final_plan = plan.clone();
    let Checked {
        generated,
        recompiled,
        checks,
        unproven,
    } = pads_for_identity(model, &mut final_plan, cache, restored);
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let generated = read_locals_in_place(model, &mut final_plan, generated, &recompiled);
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) =
        model.type_engine_fields(&generated.text, (recompiled, checks, &unproven), cache);
    if crate::v2::trial_exhausted() {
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
fn strict_core_trees(model: &Model, core: &FinalizedCore) -> Result<Vec<DecompiledTree>> {
    debug_assert!(!model.behavioral);
    let (_, raw_spelled) = model.polish_raw_builtins(&core.text, &core.recompiled);
    if crate::v2::trial_exhausted() {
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
fn finish_finalize_lift(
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
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, raw_spelled) = model.polish(text, &recompiled);
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Polish may write what wave 3 spells (a raw sound as a call with a method
    // form), and changes what a self-loop's `allow` covers.
    let polished = text.clone();
    let text = model.lint_spellings(text, &recompiled);
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // The lint may name a flag constant only now (it skips some on the first
    // pass), so the flag it tests may take a method now.
    let text = if text == polished {
        text
    } else {
        model.flag_methods(text, &recompiled)
    };
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = loop_allows(text);
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.std_rng_idioms(text, (recompiled, checks), cache);
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.flip_negations(text, (recompiled, checks), cache);
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let (text, recompiled, checks) = model.behavioral_zero_temp(text, (recompiled, checks), cache);
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    let text = model.allow_kept_negations(text);
    if crate::v2::trial_exhausted() {
        return Err(Error::new("trial build budget exhausted"));
    }
    // Final full-file compile + full-file verify check: unconditionally verify the exact emitted
    // source via an end-to-end full build (even when only byte-checked polish/lint passes edited
    // `text` after a prior full compile) and fail loudly instead of emitting uncompilable output.
    drop(checks);
    drop(recompiled);
    let recompiled = model
        .compile_full_unchecked(&text)
        .map_err(|err| match err {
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

/// Runs the post-convergence finalization stages (`pads_for_identity`, `read_locals_in_place`,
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
/// When a trial budget is active on this thread ([`crate::v2::TrialBudgetGuard`]), hitting zero
/// builds aborts via [`Failure::Budget`] without mutating further. When `first_compiled` is
/// `Some(slot)`, the first round that compiles cleanly is snapshotted before any verification
/// fallback runs, so trial resets never replay serial compile-error recovery rounds.
fn run_ladder(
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
                // An extra idiom is turned off before anything is lowered: it may be what
                // clashes with the rest of the tree.
                let unblamed = tree.is_none()
                    && (plan.drop_all_wave3(&generated)
                        || plan.drop_all_wave2(&generated)
                        || plan.drop_all_extras(&generated)
                        || plan.unname_all_locals(&generated)
                        || plan.number_all_raw_bcons(&generated));
                if !unblamed
                    && !tree.is_some_and(|id| plan.drop_pin(id, &generated))
                    && !tree.is_some_and(|id| plan.drop_layout(id, &generated))
                    && !tree.is_some_and(|id| plan.add_frame(model, id))
                    && !tree.is_some_and(|id| plan.unname_lifecycle_locals(model, id, &generated))
                    && !tree.is_some_and(|id| plan.keep_temps_raw(id, &generated))
                    && !tree.is_some_and(|id| plan.unmerge(id, &generated))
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
                            if crate::v2::trial_exhausted() {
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
                            || plan.unmerge(id, &generated);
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
fn verdict_rank(check: &TreeCheck) -> u8 {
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
fn report_cost(trees: &[DecompiledTree]) -> (usize, usize, usize, usize, usize, usize) {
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
/// `propagate_unproven_callees`).
fn preserves_report_standing(cand: &[DecompiledTree], best: &[DecompiledTree]) -> bool {
    for (ct, bt) in cand.iter().zip(best) {
        if !matches!(bt.check, TreeCheck::Omitted(_)) {
            if matches!(ct.check, TreeCheck::Omitted(_) | TreeCheck::Different(_)) {
                return false;
            }
            if verdict_rank(&ct.check) < verdict_rank(&bt.check) {
                return false;
            }
        }
    }
    true
}

/// Whether finalized `cand` strictly improves on finalized `best` without regressing any
/// tree's omission or verification standing.
fn is_report_improvement(cand: &[DecompiledTree], best: &[DecompiledTree]) -> bool {
    preserves_report_standing(cand, best) && report_cost(cand) < report_cost(best)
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
fn try_drop_callee_inherit(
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
            let guard = crate::v2::TrialBudgetGuard::start(started);
            let trial_result: Option<TrialOutcome> =
                match run_ladder(model, &mut cand_plan, cache, None) {
                    Ok(conv)
                        if !crate::v2::trial_exhausted()
                            && preserves_omissions(&model.trees, &saved_trees) =>
                    {
                        let cand =
                            restore_idioms_for(model, &mut cand_plan, cache, conv, Some(&affected));
                        // Provable no-op skip: if every non-`drop_set` tree generated the
                        // exact same text as `best`, all pre-finalization checks and unproven
                        // lists match, and every tree in `drop_set` already has the globally
                        // minimal cost (`Identical`, `Idiomatic`, 0 raw statements) in
                        // `best_trees`, finalizing cannot improve `report_cost`.
                        let provably_noop = !crate::v2::trial_exhausted()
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
                        if crate::v2::trial_exhausted() || provably_noop {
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
                                    if !crate::v2::trial_exhausted()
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

/// The most builds each stage of [`read_locals_in_place`] takes.
const LOCAL_READ_BUILDS: usize = 4;

/// The builds [`restore_idioms`] may take, past the round the lift converged on, in strict
/// mode. More gives back little there (a strict tree must keep its node layout, which most
/// given-back idioms change): 64 builds gave back 88 more statements in the corpus and took
/// the slowest object from 51 s to 59 s.
const RESTORE_BUILDS: usize = 24;

/// [`RESTORE_BUILDS`] in behavioral mode, where most parts are kept: 64 builds gave back 360
/// more statements in the corpus than 24 (no object worse), for about 6% more lift time.
const RESTORE_BUILDS_BEHAVIORAL: usize = 64;

/// A round the lift built and checked: its text, its build, and the trees' checks.
struct Checked {
    generated: Generated,
    recompiled: RecompiledFile,
    checks: BTreeMap<u16, TreeCheck>,
    unproven: Vec<u16>,
}

impl Checked {
    /// How well tree `id` came out: proven identical (2), proven (1) or not (0), and its
    /// raw statements (fewer is better).
    fn standing(&self, id: u16) -> (u8, usize) {
        let rank = if self.unproven.contains(&id) {
            0
        } else if matches!(self.checks.get(&id), Some(TreeCheck::Identical)) {
            2
        } else {
            1
        };
        (
            rank,
            self.generated.raw_counts.get(&id).copied().unwrap_or(0),
        )
    }
}

/// Whether standing `new` is no worse than `old` ([`Checked::standing`]).
fn no_worse(new: (u8, usize), old: (u8, usize)) -> bool {
    new.0 >= old.0 && new.1 <= old.1
}

/// One try of [`restore_idioms`]: statements of a tree written with `drops` in place of
/// the tree's own, and what they were written with before.
struct RestoreTry {
    tree: u16,
    stmts: Vec<usize>,
    drops: u8,
    before: Vec<(usize, Option<u8>)>,
    locals: Option<u16>,
}

/// After the lift converged: gives back, statement by statement, the idioms a tree turned
/// off as a whole ([`Plan::tree_drops`]: the wave 2 and 3 spellings, the extras, named
/// temps calls). The ladder turns a switch off for the whole tree when one statement's
/// spelling breaks the build or the proof, and it is never turned back on, although the
/// statement that broke may be one of many, or a later step may have fixed it.
///
/// - Each tree with refused statements ([`Generated::refused`]) that is proven and
///   idiomatic splits them into halves. A round writes one part of each such tree with no
///   drops; a part whose tree comes out no worse ([`Checked::standing`]) keeps it, and a
///   part that does not is split again. A single statement that still breaks tries the
///   smaller sets of drops (wave 3; wave 3 and temps; wave 2, 3 and temps) before it keeps
///   the tree's.
/// - A round that breaks the build undoes every part. The blamed tree's part splits (every
///   part, when no tree with one is blamed); the others run again as they were. A part
///   short of locals gets them instead (within the `frame_headroom` limit) and the round
///   runs again. A round in which a tree with no
///   part comes out worse drops every part.
/// - Within [`RESTORE_BUILDS`] builds ([`RESTORE_BUILDS_BEHAVIORAL`] in behavioral mode).
///   When the parts kept were not built together, one more build checks them; if any tree
///   there is worse than at `base`, `base` stands.
fn restore_idioms(
    model: &Model,
    plan: &mut Plan,
    cache: &mut TreeCheckCache,
    base: Checked,
) -> Checked {
    restore_idioms_for(model, plan, cache, base, None)
}

fn restore_idioms_for(
    model: &Model,
    plan: &mut Plan,
    cache: &mut TreeCheckCache,
    base: Checked,
    only: Option<&BTreeSet<u16>>,
) -> Checked {
    let mut queues: BTreeMap<u16, std::collections::VecDeque<(Vec<usize>, u8)>> = BTreeMap::new();
    for (&id, stmts) in &base.generated.refused {
        if only.is_some_and(|allowed| !allowed.contains(&id)) {
            continue;
        }
        let Some(t) = model.tree(id) else {
            continue;
        };
        if t.omitted.is_some()
            || !plan.level(t).idiomatic()
            || base.unproven.contains(&id)
            || plan.tree_drops(id) == 0
        {
            continue;
        }
        let stmts: Vec<usize> = stmts.iter().copied().collect();
        let mut queue = std::collections::VecDeque::new();
        for half in halves(&stmts) {
            queue.push_back((half, 0));
        }
        queues.insert(id, queue);
    }
    if queues.is_empty() {
        return base;
    }
    let base_plan = plan.clone();
    let fingerprint = |plan: &Plan| (plan.restored.clone(), plan.locals.clone());
    let base_print = fingerprint(plan);
    let mut standing: BTreeMap<u16, (u8, usize)> = model
        .trees
        .iter()
        .filter(|t| t.omitted.is_none())
        .map(|t| (t.id, base.standing(t.id)))
        .collect();
    // The last build every try of its round was kept from, and what the plan wrote then.
    let mut last: Option<(_, Checked)> = None;
    let mut tries: Vec<RestoreTry> = Vec::new();
    let builds = if model.behavioral {
        RESTORE_BUILDS_BEHAVIORAL
    } else {
        RESTORE_BUILDS
    };
    for _ in 0..builds {
        if tries.is_empty() {
            for (&id, queue) in &mut queues {
                let Some((stmts, drops)) = queue.pop_front() else {
                    continue;
                };
                let entry = plan.restored.entry(id).or_default();
                let before = stmts.iter().map(|&s| (s, entry.insert(s, drops))).collect();
                tries.push(RestoreTry {
                    tree: id,
                    stmts,
                    drops,
                    before,
                    locals: plan.locals.get(&id).copied(),
                });
            }
            if tries.is_empty() {
                break;
            }
        }
        let tried: Vec<u16> = tries.iter().map(|t| t.tree).collect();
        let generated = model.generate(plan);
        let (blamed, built): (Vec<u16>, bool) = match model.compile(&generated.text) {
            Err(Failure::Budget) => {
                *plan = base_plan;
                return base;
            }
            Err(Failure::Air {
                tree: Some(id),
                message,
            }) if message.contains(LOCALS_SHORT) && tried.contains(&id) => {
                // The idioms given back name locals the header lacks.
                let fixed = plan.fixed_locals.remove(&id);
                let grown = plan.grow_locals(model, id, &message);
                if fixed {
                    plan.fixed_locals.insert(id);
                }
                if grown {
                    continue;
                }
                (vec![id], false)
            }
            Err(Failure::Air { tree, .. }) => (tree.into_iter().collect(), false),
            Err(Failure::V2 { line, .. }) => (
                line.and_then(|l| generated.tree_at_line(l.saturating_sub(1)))
                    .into_iter()
                    .collect(),
                false,
            ),
            Ok(recompiled) => {
                let (checks, unproven) = model.check_all(&recompiled, cache);
                let round = Checked {
                    generated,
                    recompiled,
                    checks,
                    unproven,
                };
                let others_hold = standing
                    .iter()
                    .all(|(id, &old)| tried.contains(id) || no_worse(round.standing(*id), old));
                let worse: Vec<u16> = if others_hold {
                    tried
                        .iter()
                        .copied()
                        .filter(|&id| !no_worse(round.standing(id), standing[&id]))
                        .collect()
                } else {
                    tried.clone()
                };
                for &id in tried.iter().filter(|id| !worse.contains(id)) {
                    standing.insert(id, round.standing(id));
                }
                if worse.is_empty() {
                    tries.clear();
                    last = Some((fingerprint(plan), round));
                    continue;
                }
                (worse, true)
            }
        };
        // The blamed tree's try splits, or every try when the round blames no tree that has
        // one. A build that checked keeps the other tries, which it proved no worse; a
        // build that failed proved nothing, so it undoes them too and they run again as
        // they were.
        let split: Vec<u16> = if blamed.iter().any(|id| tried.contains(id)) {
            blamed
        } else {
            tried
        };
        for t in std::mem::take(&mut tries) {
            if built && !split.contains(&t.tree) {
                continue;
            }
            let (tree, stmts, drops) = (t.tree, t.stmts.clone(), t.drops);
            undo_try(plan, t);
            let queue = queues.entry(tree).or_default();
            if !split.contains(&tree) {
                queue.push_front((stmts, drops));
            } else if stmts.len() > 1 {
                for half in halves(&stmts).into_iter().rev() {
                    queue.push_front((half, 0));
                }
            } else if let Some(next) = fewer_drops(plan.tree_drops(tree), drops) {
                queue.push_front((stmts, next));
            }
        }
    }
    // Tries still out when the builds ran out are undone.
    for t in std::mem::take(&mut tries) {
        undo_try(plan, t);
    }
    let now = fingerprint(plan);
    if let Some((print, round)) = last
        && print == now
    {
        return round;
    }
    if now == base_print {
        return base;
    }
    let generated = model.generate(plan);
    if let Ok(recompiled) = model.compile(&generated.text) {
        let (checks, unproven) = model.check_all(&recompiled, cache);
        let round = Checked {
            generated,
            recompiled,
            checks,
            unproven,
        };
        if model
            .trees
            .iter()
            .filter(|t| t.omitted.is_none())
            .all(|t| no_worse(round.standing(t.id), base.standing(t.id)))
        {
            return round;
        }
    }
    *plan = base_plan;
    base
}

/// Behavioral mode, once the idioms are given back: the trees that left out `padN:` bytes
/// ([`Translator::pads`]) and are proven only equivalent get them back when that makes them
/// identical ([`Plan::keep_pads`]). The bytes change nothing the VM reads, so the tree is
/// proven either way; with them it may compare byte for byte.
///
/// One build writes the bytes in every such tree. A tree that comes out identical keeps
/// them. When only some do, one more build checks those alone. If any tree is worse than
/// at `base` in either build, `base` stands.
fn pads_for_identity(
    model: &Model,
    plan: &mut Plan,
    cache: &mut TreeCheckCache,
    base: Checked,
) -> Checked {
    let tried: BTreeSet<u16> = base
        .generated
        .pads_omitted
        .keys()
        .copied()
        .filter(|id| matches!(base.checks.get(id), Some(TreeCheck::Equivalent)))
        .collect();
    if tried.is_empty() {
        return base;
    }
    let base_pads = plan.keep_pads.clone();
    let build = |plan: &Plan, cache: &mut TreeCheckCache| {
        let generated = model.generate(plan);
        let recompiled = model.compile(&generated.text).ok()?;
        let (checks, unproven) = model.check_all(&recompiled, cache);
        Some(Checked {
            generated,
            recompiled,
            checks,
            unproven,
        })
    };
    let holds = |round: &Checked| {
        model
            .trees
            .iter()
            .filter(|t| t.omitted.is_none())
            .all(|t| no_worse(round.standing(t.id), base.standing(t.id)))
    };
    plan.keep_pads.extend(&tried);
    let Some(round) = build(plan, cache).filter(|r| holds(r)) else {
        plan.keep_pads = base_pads;
        return base;
    };
    let kept: BTreeSet<u16> = tried
        .iter()
        .copied()
        .filter(|&id| round.standing(id).0 == 2)
        .collect();
    if kept == tried {
        return round;
    }
    plan.keep_pads = base_pads.union(&kept).copied().collect();
    if kept.is_empty() {
        return base;
    }
    match build(plan, cache).filter(|r| holds(r) && kept.iter().all(|&id| r.standing(id).0 == 2)) {
        Some(round) => round,
        None => {
            plan.keep_pads = base_pads;
            base
        }
    }
}

/// Behavioral mode, once the lift converges: from now on a statement leaves its `padN:`
/// bytes out only if it did in `round` ([`Plan::settled_pads`]). The text stays the same.
/// A statement spelled later ([`restore_idioms`], or [`read_locals_in_place`] naming the
/// locals a `push_interaction` reads) keeps its bytes. Without them, the build is not the
/// bytes [`read_locals_in_place`] requires. A tree proven by its bytes
/// ([`without_unused_operands`] does not ignore pads) may also be proven no longer, and the
/// stage would give the spelling up. The trees that did leave bytes out are
/// [`pads_for_identity`]'s.
fn settle_pads(model: &Model, plan: &mut Plan, round: &Checked) {
    if model.behavioral {
        plan.settled_pads = Some(round.generated.pads_omitted.clone());
    }
}

/// Puts back what try `t` changed in `plan`.
fn undo_try(plan: &mut Plan, t: RestoreTry) {
    let entry = plan.restored.entry(t.tree).or_default();
    for (s, before) in t.before {
        match before {
            Some(d) => entry.insert(s, d),
            None => entry.remove(&s),
        };
    }
    // An empty map would make the plan's fingerprint differ from one that never had it.
    if entry.is_empty() {
        plan.restored.remove(&t.tree);
    }
    match t.locals {
        Some(n) => plan.locals.insert(t.tree, n),
        None => plan.locals.remove(&t.tree),
    };
}

/// `stmts` in two halves (one part when it holds a single statement).
fn halves(stmts: &[usize]) -> Vec<Vec<usize>> {
    if stmts.len() < 2 {
        return vec![stmts.to_vec()];
    }
    let (a, b) = stmts.split_at(stmts.len() / 2);
    vec![a.to_vec(), b.to_vec()]
}

/// The next set of drops a single statement tries after `tried` broke its tree, toward the
/// tree's own `all`: wave 3, then wave 3 and temps, then wave 2, 3 and temps (each within
/// `all`, and short of it). `None` once it keeps the tree's.
fn fewer_drops(all: u8, tried: u8) -> Option<u8> {
    let mut steps: Vec<u8> = Vec::new();
    for step in [
        DROP_WAVE3,
        DROP_WAVE3 | DROP_TEMPS,
        DROP_WAVE3 | DROP_WAVE2 | DROP_TEMPS,
    ] {
        let d = step & all;
        if d != 0 && d != all && !steps.contains(&d) {
            steps.push(d);
        }
    }
    match steps.iter().position(|&d| d == tried) {
        Some(i) => steps.get(i + 1).copied(),
        None if tried == 0 => steps.first().copied(),
        None => None,
    }
}

/// The converged lift `generated` (which built `recompiled`) with the statements that read
/// or write a local the tree leaves by number written as v2 code (`local[N]`) instead of
/// raw lines. It changes no node: `generated` is kept unless the whole object builds the
/// same bytes, so no verdict changes. The pins carry over to the trees' new text.
///
/// Two stages, each with its own [`LOCAL_READ_BUILDS`] builds:
///
/// 1. Reads only. A tree whose nodes come out different keeps its reads raw
///    ([`Plan::raw_local_reads`]).
/// 2. Writes too ([`Plan::local_writes`]), on top of the first stage's result. A blamed
///    tree that wrote a local keeps its writes raw ([`Plan::raw_local_writes`]); its reads
///    get another try. When this stage does not build the same bytes within its builds,
///    the first stage's result stands, so writes never cost a tree its reads.
fn read_locals_in_place(
    model: &Model,
    plan: &mut Plan,
    generated: Generated,
    recompiled: &RecompiledFile,
) -> Generated {
    plan.local_reads = Some(&generated.pinned | &generated.layout_kept);
    plan.local_writes = false;
    // Stage 2 starts from stage 1's blame: a tree whose reads stayed raw keeps them raw.
    let base = locals_in_place_stage(model, plan, recompiled).unwrap_or(generated);
    plan.local_writes = true;
    let writes = locals_in_place_stage(model, plan, recompiled);
    plan.local_writes = false;
    plan.local_reads = None;
    // Every tree stage 1 wrote in place must still be: stage 2 only adds writes.
    match writes {
        Some(trial) if trial.local_reads.is_superset(&base.local_reads) => trial,
        _ => base,
    }
}

/// One stage of [`read_locals_in_place`]: the lift with the locals `plan` allows written in
/// place, when the whole object builds `recompiled`'s bytes within [`LOCAL_READ_BUILDS`]
/// builds; `None` otherwise (or when no statement is written in place).
fn locals_in_place_stage(
    model: &Model,
    plan: &mut Plan,
    recompiled: &RecompiledFile,
) -> Option<Generated> {
    let same_nodes = |a: Option<&BhavChunk>, b: Option<&BhavChunk>| match (a, b) {
        (Some(a), Some(b)) => {
            (a.args, a.locals, a.format, a.kind) == (b.args, b.locals, b.format, b.kind)
                && a.instructions.len() == b.instructions.len()
                && a.instructions.iter().zip(&b.instructions).all(|(a, b)| {
                    (a.opcode, a.on_true, a.on_false, a.operands)
                        == (b.opcode, b.on_true, b.on_false, b.operands)
                })
        }
        _ => false,
    };
    for _ in 0..LOCAL_READ_BUILDS {
        let trial = model.generate(plan);
        // In stage 2, a text with no write in place is stage 1's.
        if trial.local_reads.is_empty() || (plan.local_writes && trial.local_writes.is_empty()) {
            return None;
        }
        let blamed: BTreeSet<u16> = match model.compile(&trial.text) {
            Ok(built) if built.iff_bytes == recompiled.iff_bytes => return Some(trial),
            Ok(built) => trial
                .local_reads
                .iter()
                .copied()
                .filter(|id| !same_nodes(built.trees.get(id), recompiled.trees.get(id)))
                .collect(),
            Err(Failure::V2 {
                line: Some(line), ..
            }) => trial
                .tree_at_line(line.saturating_sub(1))
                .into_iter()
                .collect(),
            Err(Failure::Air { tree: Some(id), .. }) => BTreeSet::from([id]),
            Err(_) => BTreeSet::new(),
        };
        // Only a tree that read or wrote a local in place is blamed; anything else keeps
        // the converged text. A blamed tree that wrote one keeps its writes raw from the
        // next build on (its reads get another try); one that only read keeps its reads raw.
        if blamed.is_empty() || !blamed.iter().all(|id| trial.local_reads.contains(id)) {
            return None;
        }
        let before = plan.raw_local_reads.len() + plan.raw_local_writes.len();
        for id in blamed {
            if !(trial.local_writes.contains(&id) && plan.raw_local_writes.insert(id)) {
                plan.raw_local_reads.insert(id);
            }
        }
        if plan.raw_local_reads.len() + plan.raw_local_writes.len() == before {
            return None;
        }
    }
    None
}

/// Applies the structured [`crate::v2::lint::LintFix`]es attached to `diags` without
/// reformatting. Returns `None` when no non-overlapping fix applies or an edit is invalid.
fn apply_lint_fixes(text: &str, diags: &[crate::v2::lint::LintDiagnostic]) -> Option<String> {
    let fixes: Vec<&crate::v2::lint::LintFix> =
        diags.iter().filter_map(|d| d.fix.as_ref()).collect();
    if fixes.is_empty() {
        return None;
    }
    let selected = crate::v2::lint::select_non_overlapping_fixes(&fixes);
    if selected.is_empty() {
        return None;
    }
    crate::v2::lint::apply_fix_plan_raw(text, &selected)
        .ok()
        .map(|p| p.source)
}

/// `text` with an `allow(untyped_engine_field)` line above each line holding a cell of
/// `left` (whose typed name builds other nodes that are not proven the same).
fn allow_engine_fields(text: &str, left: &[crate::v2::lint::LintDiagnostic]) -> String {
    let mut by_line: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    for d in left {
        let Some(typed) = d.suggestion.as_deref() else {
            continue;
        };
        let names = by_line.entry(d.line).or_default();
        if !names.contains(&typed) {
            names.push(typed);
        }
    }
    let mut out = String::with_capacity(text.len());
    for (n, l) in text.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        if let Some(names) = by_line.get(&(n + 1)) {
            let indent = &l[..l.len() - l.trim_start().len()];
            let names: Vec<String> = names.iter().map(|t| format!("`{t}`")).collect();
            out.push_str(&format!(
                "{indent}// antics-lint: allow(untyped_engine_field): {} builds other nodes, not proven the same here\n",
                names.join(", ")
            ));
        }
        out.push_str(l);
    }
    out
}

/// The fixes `ok` accepts, found by halving: a set `ok` refuses is split until each part is
/// accepted or is one fix (which is dropped).
fn keep_fixes<T: Clone>(fixes: &[T], ok: &dyn Fn(&[T]) -> bool) -> Vec<T> {
    if fixes.is_empty() || ok(fixes) {
        return fixes.to_vec();
    }
    if fixes.len() == 1 {
        return Vec::new();
    }
    let (a, b) = fixes.split_at(fixes.len() / 2);
    let mut kept = keep_fixes(a, ok);
    kept.extend(keep_fixes(b, ok));
    kept
}

/// The largest run of `fixes` found to pass `ok` together: each part joins what is kept only
/// if `ok` holds for both, and a part that does not is split in halves. At most `budget`
/// calls of `ok`.
fn keep_joint<T: Clone>(fixes: &[T], ok: &dyn Fn(&[T]) -> bool, budget: usize) -> Vec<T> {
    let mut budget = budget;
    keep_joint_onto(Vec::new(), fixes, ok, &mut budget)
}

/// [`keep_joint`] after the fixes `kept` (each trial builds them too), spending from
/// `budget` and leaving what it does not use.
fn keep_joint_onto<T: Clone>(
    mut kept: Vec<T>,
    fixes: &[T],
    ok: &dyn Fn(&[T]) -> bool,
    budget: &mut usize,
) -> Vec<T> {
    fn go<T: Clone>(kept: &mut Vec<T>, part: &[T], ok: &dyn Fn(&[T]) -> bool, budget: &mut usize) {
        if part.is_empty() || *budget == 0 {
            return;
        }
        *budget -= 1;
        let mut trial = kept.clone();
        trial.extend_from_slice(part);
        if ok(&trial) {
            *kept = trial;
            return;
        }
        if part.len() > 1 {
            let (a, b) = part.split_at(part.len() / 2);
            go(kept, a, ok, budget);
            go(kept, b, ok, budget);
        }
    }
    go(&mut kept, fixes, ok, budget);
    kept
}

/// Like [`keep_joint`], returning `(kept, rejected_singletons)`: only candidates that failed
/// an individual 1-element trial on their own (with no prior kept edits in the combination)
/// are recorded in `rejected_singletons`, leaving budget-deferred candidates and combination
/// failures unrejected so a later pass can retry them against the updated baseline.
fn keep_joint_tracked<T: Clone>(
    fixes: &[T],
    ok: &dyn Fn(&[T]) -> bool,
    budget: usize,
) -> (Vec<T>, Vec<T>) {
    fn go<T: Clone>(
        kept: &mut Vec<T>,
        rejected: &mut Vec<T>,
        part: &[T],
        ok: &dyn Fn(&[T]) -> bool,
        budget: &mut usize,
    ) {
        if part.is_empty() || *budget == 0 {
            return;
        }
        *budget -= 1;
        let mut trial = kept.clone();
        trial.extend_from_slice(part);
        if ok(&trial) {
            *kept = trial;
            return;
        }
        if part.len() == 1 {
            if kept.is_empty() {
                rejected.push(part[0].clone());
            }
        } else {
            let (a, b) = part.split_at(part.len() / 2);
            go(kept, rejected, a, ok, budget);
            go(kept, rejected, b, ok, budget);
        }
    }
    let mut kept = Vec::new();
    let mut rejected = Vec::new();
    let mut budget = budget;
    go(&mut kept, &mut rejected, fixes, ok, &mut budget);
    (kept, rejected)
}

/// The most compile rounds [`Model::flip_negations`] takes (initial joint try plus per-tree
/// bisection of any tree that had an observable negation).
const NEGATION_BUILDS: usize = 12;

/// The most builds [`Model::polish`] may take to find the tree names that keep the bytes.
const POLISH_NAME_BUILDS: usize = 8;

/// The most builds [`Model::polish`] may take to find the `if f() {}` statements it can write
/// `let _ = f();` with the same bytes.
const POLISH_DISCARD_BUILDS: usize = 8;

/// The most builds [`Model::polish`] may take to find the cells and flag operations it can
/// write by name with the same bytes.
const POLISH_CELL_BUILDS: usize = 8;

/// The most builds [`Model::polish`] may take to find the `raw { }` blocks it can write as
/// v2 builtins with the same bytes ([`raw_builtin_spellings`]).
const POLISH_RAW_BUILDS: usize = 24;

/// The most builds [`Model::polish`] may take to find the `raw { }` blocks refused alone that
/// it can write as builtins with `keep_layout` added to their tree's header.
const POLISH_LAYOUT_BUILDS: usize = 8;

/// The lifter's self-loop note, as an `allow` and as a plain comment.
const LOOP_ALLOW: &str = "// antics-lint: allow(unbounded_loop_without_yield): the original's";
const LOOP_NOTE: &str = "// The original's";

/// The size note [`write_frame_allow`] writes over a tree whose original is past lint
/// `frame_headroom`'s limits, as an `allow` and as a plain comment.
const SIZE_ALLOW: &str = "// antics-lint: allow(frame_headroom): the original tree is this size";
const SIZE_NOTE: &str = "// The original tree is this size";
/// The `allow` over a tree the lift writes past `frame_headroom`'s limits although its
/// original is within them (a labelled lift copies the nodes it splits).
const LIFTED_SIZE_ALLOW: &str =
    "// antics-lint: allow(frame_headroom): the lifted control flow builds to this size";

/// `text` with each lifter note matching what lint sees. Comments build no bytes.
/// - A self-loop's `allow` over `loop { f(); }` stays a plain comment where it would
///   suppress nothing (lint does not look inside a raw body, and a loop that destroys the
///   object ends), and a plain note becomes the `allow` once polish takes the loop's body
///   out of `raw { }`. Each note keeps its line.
/// - The same for a size note ([`write_frame_allow`]) over a tree that now builds within
///   the limits.
/// - A tree that builds past them although its original does not (a labelled lift with
///   split nodes) gets its own `allow`, on a new line over its `fn`.
fn loop_allows(text: String) -> String {
    use crate::v2::lint::{
        FRAME_HEADROOM, STALE_LINT_ALLOW, UNBOUNDED_LOOP_WITHOUT_YIELD, lint_v2_no_byte_trials,
    };
    let Ok(found) = lint_v2_no_byte_trials(&text, "decompiled.antics") else {
        return text;
    };
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let mut changed = false;
    let mut size_allows = BTreeSet::new();
    for d in found {
        if d.rule == FRAME_HEADROOM {
            if let Some(at) = d.line.checked_sub(1)
                && lines
                    .get(at)
                    .is_some_and(|l| l.trim_start().starts_with("fn "))
            {
                size_allows.insert(at);
            }
            continue;
        }
        // The note's line: the allow's own, or the one above the loop lint points at.
        let (at, notes): (_, &[(&str, &str, &str)]) = match d.rule {
            STALE_LINT_ALLOW => (
                d.line.checked_sub(1),
                &[
                    (LOOP_ALLOW, LOOP_NOTE, "loops on itself"),
                    (SIZE_ALLOW, SIZE_NOTE, ""),
                ],
            ),
            UNBOUNDED_LOOP_WITHOUT_YIELD => (
                d.line.checked_sub(2),
                &[(LOOP_NOTE, LOOP_ALLOW, "loops on itself")],
            ),
            _ => continue,
        };
        let Some(line) = at.and_then(|at| lines.get_mut(at)) else {
            continue;
        };
        let note = line.trim_start();
        if let Some((from, to, _)) = notes
            .iter()
            .find(|(from, _, end)| note.starts_with(from) && note.ends_with(end))
        {
            *line = line.replacen(from, to, 1);
            changed = true;
        }
    }
    for &at in size_allows.iter().rev() {
        let indent = lines[at].len() - lines[at].trim_start().len();
        lines.insert(at, format!("{}{LIFTED_SIZE_ALLOW}", &lines[at][..indent]));
        changed = true;
    }
    if changed { lines.join("\n") } else { text }
}

/// The most `match` passes [`Model::polish`] takes: one per level of chains nested in
/// another chain's arms.
const MATCH_SPELLING_PASSES: usize = 3;

/// The most `const` branch-specialization anti-unification passes [`Model::polish`] takes:
/// outermost qualifying `if`/`match` first, then nested ones inside accepted or refused arms.
const CONST_BRANCH_PASSES: usize = 3;

/// The most builds [`Model::polish`] may take per pass to verify `const` branch-specialization
/// rewrites ([`const_branch_spellings`]).
const POLISH_CONST_BRANCH_BUILDS: usize = 24;

/// Maximum number of distinct `const` bindings a single [`const_branch_spellings`] rewrite may
/// introduce (correlated tuple arity cap for readability).
const MAX_CONST_BRANCH_HOLES: usize = 6;

/// The most builds [`Model::polish`] may take to find the `if let` / `let .. else`
/// statements it can write with the same bytes ([`if_let_spellings`]): one statement per
/// group, and a tree's frame may refuse any of them.
const POLISH_IF_LET_BUILDS: usize = 24;

/// The fewest builds [`Model::polish`] leaves for the `if let` statements in trees that the
/// statements together leave short of locals (each may still build alone), when the others
/// spent more of [`POLISH_IF_LET_BUILDS`].
const POLISH_IF_LET_SHORT_BUILDS: usize = 8;

/// The most builds [`Model::short_of_locals`] takes to find the trees the `if let`
/// statements leave short of locals.
const POLISH_IF_LET_CENSUS_BUILDS: usize = 6;

/// How many diagnostics of each rule, line and message a text lints with.
type LintCounts = BTreeMap<(&'static str, usize, String), usize>;

/// The most builds [`Model::polish`] may take, per pass, to find the functions whose locals
/// can go unpinned, or whose arguments can be named, with the same bytes.
const POLISH_FRAME_BUILDS: usize = 8;
/// Build budget for each Phase 1 byte-identical zero-`temp` polish sub-pass.
const POLISH_ZERO_TEMP_BUILDS: usize = 12;
/// Build budget for Phase 1 behavioral dead-`temp` elimination (`behavioral_zero_temp`).
const BEHAVIORAL_ZERO_TEMP_BUILDS: usize = 8;

/// Names a tree is not given even when nothing in its file uses them, so the name it gets
/// reads as the tree alone: every identifier-like string the v2 lexer, parser and lowering
/// match on (keywords, builtin calls and their options, field names), `.air`'s reserved
/// words, and every callable and module `std` declares.
fn reserved_tree_names() -> &'static BTreeSet<&'static str> {
    const COMPILER: [&str; 27] = [
        include_str!("lexer.rs"),
        include_str!("parser.rs"),
        include_str!("lower/actions.rs"),
        include_str!("lower/air_text.rs"),
        include_str!("lower/ast_facts.rs"),
        include_str!("lower/builtins.rs"),
        include_str!("lower/callable.rs"),
        include_str!("lower/cond.rs"),
        include_str!("lower/consteval.rs"),
        include_str!("lower/dialog.rs"),
        include_str!("lower/env.rs"),
        include_str!("lower/expr.rs"),
        include_str!("lower/inline.rs"),
        include_str!("lower/lvalue.rs"),
        include_str!("lower/match_lower.rs"),
        include_str!("lower/matching.rs"),
        include_str!("lower/mod.rs"),
        include_str!("lower/object.rs"),
        include_str!("lower/prim_table.rs"),
        include_str!("lower/raw.rs"),
        include_str!("lower/raw_consts.rs"),
        include_str!("lower/schema.rs"),
        include_str!("lower/scope.rs"),
        include_str!("lower/stack.rs"),
        include_str!("lower/stmt.rs"),
        include_str!("lower/tree.rs"),
        include_str!("lower/trees.rs"),
    ];
    const STD: [&str; 10] = [
        include_str!("std/budget.antics"),
        include_str!("std/engine.antics"),
        include_str!("std/flags.antics"),
        include_str!("std/globals.antics"),
        include_str!("std/math.antics"),
        include_str!("std/motives.antics"),
        include_str!("std/rel.antics"),
        include_str!("std/rng.antics"),
        include_str!("std/sim.antics"),
        include_str!("std/time.antics"),
    ];
    static NAMES: std::sync::OnceLock<BTreeSet<&'static str>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        let ident = |s: &str| {
            s.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
                && s.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        };
        let mut names = BTreeSet::new();
        for source in COMPILER {
            for line in source.lines() {
                let code = line.trim_start();
                if code.starts_with("//") {
                    continue;
                }
                // The text between quotes, `\"` and `'"'` aside: a stray pair only adds
                // names, which costs a tree its short name and nothing else.
                let code = code.replace("\\\"", "").replace("'\"'", "");
                for lit in code.split('"').skip(1).step_by(2) {
                    if ident(lit) {
                        names.insert(&*lit.to_owned().leak());
                    }
                }
            }
        }
        for source in STD {
            for line in source.lines() {
                let Some(at) = line.find("fn ") else { continue };
                let rest = &line[at + 3..];
                let name = rest.split('(').next().unwrap_or_default().trim();
                if ident(name) {
                    names.insert(&*name.to_owned().leak());
                }
            }
        }
        names.extend([
            "std",
            "globals",
            "more_globals",
            "library_consts",
            "budget",
            "engine",
            "flags",
            "math",
            "motives",
            "rel",
            "rng",
            "sim",
            "time",
            "tree",
        ]);
        names
    })
}

/// Every identifier `text`'s code holds: each identifier token, and each word of a
/// `raw { }` body (strings and comments aside). `None` when `text` does not lex.
fn code_words(text: &str) -> Option<BTreeSet<String>> {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    let mut out = BTreeSet::new();
    for t in tokenize(text).ok()? {
        match t.kind {
            K::Ident(w) => {
                out.insert(w);
            }
            K::RawBlock(body) => out.extend(
                body.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .filter(|w| !w.is_empty())
                    .map(str::to_owned),
            ),
            _ => {}
        }
    }
    Some(out)
}

/// Byte offsets of tokens in `text`. The lexer counts a column per byte, except a
/// multibyte character inside a string literal, which counts once; so a token on a line
/// with any non-ASCII byte gets no offset, and whatever needs it is left as it is.
struct TokenOffsets<'a> {
    text: &'a str,
    line_starts: Vec<usize>,
}

impl<'a> TokenOffsets<'a> {
    fn new(text: &'a str) -> Self {
        let line_starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { text, line_starts }
    }

    fn of(&self, t: &crate::v2::lexer::Token) -> Option<usize> {
        self.of_span(t.span)
    }

    fn of_span(&self, span: crate::error::Span) -> Option<usize> {
        let start = *self.line_starts.get(span.line.checked_sub(1)?)?;
        let line = self.text[start..].split('\n').next()?;
        (line.is_ascii() && span.column >= 1 && span.column - 1 <= line.len())
            .then(|| start + span.column - 1)
    }
}

/// `text` with each word that `renames` maps written as its new name, outside string
/// literals (comments included).
fn apply_renames(text: &str, renames: &[(String, String)]) -> String {
    let map: BTreeMap<&str, &str> = renames
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (mut in_string, mut escaped) = (false, false);
        let mut word_start: Option<usize> = None;
        let flush = |out: &mut String, word: &str| {
            out.push_str(map.get(word).copied().unwrap_or(word));
        };
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            let word_char = c.is_ascii_alphanumeric() || c == b'_';
            if word_char && !in_string {
                word_start.get_or_insert(i);
                i += 1;
                continue;
            }
            if let Some(start) = word_start.take() {
                flush(&mut out, &line[start..i]);
            }
            if !in_string && line[i..].starts_with("//") {
                // A comment: names in it are renamed too, quotes or not.
                let rest = &line[i..];
                let mut last = 0;
                for (at, w) in
                    rest.match_indices(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                {
                    flush(&mut out, &rest[last..at]);
                    out.push_str(w);
                    last = at + w.len();
                }
                flush(&mut out, &rest[last..]);
                break;
            }
            if in_string {
                if escaped {
                    escaped = false;
                } else if c == b'\\' {
                    escaped = true;
                } else if c == b'"' {
                    in_string = false;
                }
            } else if c == b'"' {
                in_string = true;
            }
            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&line[i..i + ch_len]);
            i += ch_len;
        }
        if let Some(start) = word_start.take() {
            flush(&mut out, &line[start..]);
        }
    }
    out
}

/// Every outermost `if x == a { } else if x == b { } else if x == c { } [else { }]` chain of
/// three or more distinct values (integer literals or constant paths) against one operand,
/// as `match x { a => { } b => { } c => { } [_ => { }] }`, the spelling lint
/// `collapsible_if_chain` asks for. v2 lowers a `match` to that same chain; the caller keeps
/// a rewrite only if the file builds the same bytes. The lifter writes `match` itself in
/// trees that keep the extra idioms ([`Translator::match_chain`]); this reaches the trees
/// written without them. Lines are read as the lifter writes them (one statement or brace
/// per line, four spaces per level), and `raw { }` blocks are skipped whole. A chain whose
/// text is in `rejected` (a rewrite the byte gate refused) is not proposed again; the chains
/// in its arms are, as if it were not a chain.
fn match_spellings(text: &str, rejected: &BTreeSet<String>) -> Vec<Rewrite> {
    let mut starts = Vec::new();
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        starts.push(at);
        at += l.len();
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let indent_of = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let value_ok = |v: &str| {
        let digits = v.strip_prefix('-').unwrap_or(v);
        let literal = match digits.strip_prefix("0x") {
            Some(hex) => !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()),
            None => !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()),
        };
        let path = v.split("::").count() >= 2
            && v.split("::")
                .all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        literal || path
    };
    // `if x == v {` / `} else if x == v {` as `(x, v)`.
    let test = |s: &str| -> Option<(String, String)> {
        let cond = s.strip_prefix("if ")?.strip_suffix(" {")?;
        let (x, v) = cond.split_once(" == ")?;
        let ok = !x.is_empty() && !x.contains("==") && !x.contains(['{', '}', '!']);
        (ok && value_ok(v)).then(|| (x.to_owned(), v.to_owned()))
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end_matches('\n');
        let indent = indent_of(line);
        let s = line.trim_start();
        if s == "raw {" {
            let close = format!("{}}}", " ".repeat(indent));
            i += 1;
            while i < lines.len() && lines[i].trim_end_matches('\n') != close {
                i += 1;
            }
            i += 1;
            continue;
        }
        let Some((x, first)) = test(s) else {
            i += 1;
            continue;
        };
        // (value, first body line, end line) per arm, then the `else` body.
        let mut arms: Vec<(String, usize, usize)> = Vec::new();
        let mut fallback: Option<(usize, usize)> = None;
        let mut value = first;
        let mut body = i + 1;
        let mut j = i + 1;
        let end = loop {
            let Some(l) = lines.get(j).map(|l| l.trim_end_matches('\n')) else {
                break None;
            };
            if l.trim().is_empty() || indent_of(l) > indent {
                j += 1;
                continue;
            }
            if indent_of(l) != indent {
                break None;
            }
            let s = l.trim_start();
            if let Some(rest) = s.strip_prefix("} else ") {
                if fallback.is_some() {
                    break None;
                }
                arms.push((std::mem::take(&mut value), body, j));
                if rest == "{" {
                    fallback = Some((j + 1, 0));
                } else {
                    match test(rest) {
                        Some((y, v)) if y == x => value = v,
                        _ => break None,
                    }
                }
                body = j + 1;
                j += 1;
                continue;
            }
            if s == "}" {
                match &mut fallback {
                    Some(f) => f.1 = j,
                    None => arms.push((std::mem::take(&mut value), body, j)),
                }
                break Some(j);
            }
            break None;
        };
        let Some(end) = end else {
            i += 1;
            continue;
        };
        let mut values: Vec<&str> = arms.iter().map(|(v, ..)| v.as_str()).collect();
        values.sort_unstable();
        values.dedup();
        if arms.len() < 3 || values.len() != arms.len() {
            i += 1;
            continue;
        }
        let close_end = starts[end] + lines[end].trim_end_matches('\n').len();
        if rejected.contains(&text[starts[i]..close_end]) {
            i += 1;
            continue;
        }
        let pad = " ".repeat(indent);
        let deeper = |from: usize, to: usize, buf: &mut String| {
            for l in &lines[from..to] {
                if !l.trim().is_empty() {
                    buf.push_str("    ");
                }
                buf.push_str(l);
            }
        };
        let mut rewritten = format!("{pad}match {x} {{\n");
        for (v, from, to) in &arms {
            rewritten.push_str(&format!("{pad}    {v} => {{\n"));
            deeper(*from, *to, &mut rewritten);
            rewritten.push_str(&format!("{pad}    }}\n"));
        }
        if let Some((from, to)) = fallback {
            rewritten.push_str(&format!("{pad}    _ => {{\n"));
            deeper(from, to, &mut rewritten);
            rewritten.push_str(&format!("{pad}    }}\n"));
        }
        rewritten.push_str(&format!("{pad}}}"));
        out.push(Rewrite {
            range: starts[i]..close_end,
            text: rewritten,
        });
        i = end + 1;
    }
    out
}

#[derive(Clone, PartialEq, Eq)]
enum GuardJump {
    ReturnBool(bool),
    ReturnVoid,
    Break(Option<String>),
    Continue(Option<String>),
}

fn guard_jump_of(s: &crate::v2::ast::V2Stmt) -> Option<GuardJump> {
    use crate::v2::ast::{V2Expr, V2Stmt};
    match s {
        V2Stmt::Return {
            value: Some(V2Expr::Bool(_, b)),
            ..
        } => Some(GuardJump::ReturnBool(*b)),
        V2Stmt::Return { value: None, .. } => Some(GuardJump::ReturnVoid),
        V2Stmt::Break { label, .. } => Some(GuardJump::Break(label.clone())),
        V2Stmt::Continue { label, .. } => Some(GuardJump::Continue(label.clone())),
        _ => None,
    }
}

fn expr_has_top_level_binop(e: &crate::v2::ast::V2Expr, target: crate::v2::ast::V2BinOp) -> bool {
    matches!(e, crate::v2::ast::V2Expr::Binary { op, .. } if *op == target)
}

fn slice_has_comment(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        if in_str {
            if b[i] == b'\\' {
                i += 2;
                continue;
            }
            if b[i] == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            in_str = true;
            i += 1;
            continue;
        }
        if b[i..].starts_with(b"//") || b[i..].starts_with(b"/*") {
            return true;
        }
        i += 1;
    }
    false
}

/// Byte bounds `(if_start, cond_start, body_open, body_close)` of a plain `if <cond> { .. }`
/// statement with no trailing `else` token (including an empty `else {}`).
fn plain_if_bounds(
    tokens: &[crate::v2::lexer::Token],
    offsets: &TokenOffsets,
    pairs: &BTreeMap<usize, usize>,
    span: crate::Span,
) -> Option<(usize, usize, usize, usize)> {
    use crate::v2::lexer::TokenKind as K;
    let at = tokens.partition_point(|t| (t.span.line, t.span.column) < (span.line, span.column));
    if !matches!(tokens.get(at).map(|t| &t.kind), Some(K::Ident(w)) if w == "if") {
        return None;
    }
    let mut depth = 0i32;
    let mut open_idx = None;
    for (k, t) in tokens.iter().enumerate().skip(at + 1) {
        match t.kind {
            K::LParen | K::LBracket => depth += 1,
            K::RParen | K::RBracket => depth -= 1,
            K::LBrace if depth == 0 => {
                open_idx = Some(k);
                break;
            }
            K::RBrace | K::Semicolon | K::Eof => return None,
            _ => {}
        }
    }
    let open_idx = open_idx?;
    let close_idx = *pairs.get(&open_idx)?;
    if matches!(tokens.get(close_idx + 1).map(|t| &t.kind), Some(K::Ident(w)) if w == "else") {
        return None;
    }
    let if_start = offsets.of(&tokens[at])?;
    let cond_start = if_start + 2;
    let body_open = offsets.of(&tokens[open_idx])?;
    let body_close = offsets.of(&tokens[close_idx])?;
    (cond_start <= body_open && body_open < body_close)
        .then_some((if_start, cond_start, body_open, body_close))
}

fn for_each_ast_stmt_list<'a>(
    file: &'a crate::v2::ast::V2File,
    mut f: impl FnMut(&'a [crate::v2::ast::V2Stmt]),
) {
    use crate::v2::ast::{ObjectMember, V2Item, V2Stmt};
    fn walk<'a>(stmts: &'a [V2Stmt], f: &mut impl FnMut(&'a [V2Stmt])) {
        f(stmts);
        for s in stmts {
            for body in crate::v2::specialize::stmt_bodies(s) {
                walk(body, f);
            }
        }
    }
    for item in &file.items {
        match item {
            V2Item::Fn(func) => walk(&func.body, &mut f),
            V2Item::Object(obj) => {
                for m in &obj.members {
                    match m {
                        ObjectMember::Tree(t) => walk(&t.body, &mut f),
                        ObjectMember::Fn(func) => walk(&func.body, &mut f),
                        ObjectMember::ImplObject(imp) => {
                            for b in &imp.hooks {
                                walk(&b.body, &mut f);
                            }
                        }
                        ObjectMember::Functional(func) => {
                            if let Some(crate::v2::ast::GuardDecl {
                                kind: crate::v2::ast::GuardBody::Block(body),
                                ..
                            }) = &func.guard
                            {
                                walk(body, &mut f);
                            }
                            walk(&func.body, &mut f);
                        }
                        ObjectMember::Interaction(i) => {
                            if let Some(crate::v2::ast::GuardDecl {
                                kind: crate::v2::ast::GuardBody::Block(body),
                                ..
                            }) = &i.guard
                            {
                                walk(body, &mut f);
                            }
                            walk(&i.run_body, &mut f);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

/// Consecutive sibling `if c1 { X } if c2 { X } ...` where `X` is the same unconditionally
/// diverging jump (`return true;`, `return false;`, `break;`, `continue;`, `break 'lbl;`,
/// `continue 'lbl;`) with no intervening comments or attributes, rewritten to
/// `if c1 || c2 || ... { X }`.
///
/// When `returns_only` is `true`, collects only `return true;` / `return false;` chains; when
/// `false`, collects only `break` / `continue` chains so ineligible loop jumps never exhaust
/// the joint-keep budget for return guard chains.
fn guard_chain_spellings(text: &str, returns_only: bool) -> Vec<Rewrite> {
    use crate::v2::ast::{V2BinOp, V2Stmt};
    use crate::v2::lexer::tokenize;
    use crate::v2::parser::parse_v2_file;

    let (Ok(ast), Ok(tokens)) = (parse_v2_file(text), tokenize(text)) else {
        return Vec::new();
    };
    let Some(pairs) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();

    for_each_ast_stmt_list(&ast, |stmts| {
        let mut i = 0;
        while i < stmts.len() {
            let item = |s: &V2Stmt| {
                let V2Stmt::If {
                    span,
                    cond,
                    then_body,
                    else_body,
                } = s
                else {
                    return None;
                };
                if !else_body.is_empty()
                    || then_body.len() != 1
                    || expr_has_top_level_binop(cond, V2BinOp::And)
                {
                    return None;
                }
                let jump = guard_jump_of(&then_body[0])?;
                if matches!(jump, GuardJump::ReturnBool(_) | GuardJump::ReturnVoid) != returns_only
                {
                    return None;
                }
                let (if_start, cond_start, body_open, body_close) =
                    plain_if_bounds(&tokens, &offsets, &pairs, *span)?;
                let cond_slice = text.get(cond_start..body_open)?;
                let body_slice = text.get(body_open + 1..body_close)?;
                if slice_has_comment(cond_slice) || slice_has_comment(body_slice) {
                    return None;
                }
                let cond_text = cond_slice.trim();
                if cond_text.is_empty() {
                    return None;
                }
                Some((
                    jump,
                    cond_text.to_owned(),
                    body_slice.trim().to_owned(),
                    if_start,
                    body_close,
                ))
            };

            let Some((first_jump, first_cond, first_body, first_start, mut prev_close)) =
                item(&stmts[i])
            else {
                i += 1;
                continue;
            };
            let mut conds = vec![first_cond];
            let mut j = i + 1;
            while j < stmts.len() {
                let Some((next_jump, next_cond, _, next_start, next_close)) = item(&stmts[j])
                else {
                    break;
                };
                if next_jump != first_jump {
                    break;
                }
                if !text
                    .get(prev_close + 1..next_start)
                    .is_some_and(|gap| gap.trim().is_empty())
                {
                    break;
                }
                conds.push(next_cond);
                prev_close = next_close;
                j += 1;
            }
            if conds.len() >= 2 {
                let line_start = text[..first_start].rfind('\n').map_or(0, |n| n + 1);
                let indent = &text[line_start..first_start];
                let indent = if indent.chars().all(|c| c == ' ') {
                    indent
                } else {
                    ""
                };
                out.push(Rewrite {
                    range: first_start..prev_close + 1,
                    text: format!(
                        "if {} {{\n{indent}    {first_body}\n{indent}}}",
                        conds.join(" || ")
                    ),
                });
                i = j;
            } else {
                i += 1;
            }
        }
    });
    out
}

/// Outermost nested single-statement `if a { if b { X } }` (with no `else` on either `if`, no
/// `if let`, and no intervening comments or attributes) rewritten to `if a && b { X }`.
/// Chains already in `refused` are skipped so inner nests can still be tried on a later pass.
fn nested_if_spellings(text: &str, refused: &BTreeSet<String>) -> Vec<Rewrite> {
    use crate::v2::ast::{ObjectMember, V2BinOp, V2Item, V2Stmt};
    use crate::v2::lexer::tokenize;
    use crate::v2::parser::parse_v2_file;

    let (Ok(ast), Ok(tokens)) = (parse_v2_file(text), tokenize(text)) else {
        return Vec::new();
    };
    let Some(pairs) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn visit(
        stmts: &[V2Stmt],
        text: &str,
        tokens: &[crate::v2::lexer::Token],
        offsets: &TokenOffsets,
        pairs: &BTreeMap<usize, usize>,
        refused: &BTreeSet<String>,
        out: &mut Vec<Rewrite>,
    ) {
        for s in stmts {
            if let V2Stmt::If {
                span,
                cond,
                then_body,
                else_body,
            } = s
                && else_body.is_empty()
                && !expr_has_top_level_binop(cond, V2BinOp::Or)
                && let Some((outer_start, mut cur_cond_start, mut cur_open, outer_close)) =
                    plain_if_bounds(tokens, offsets, pairs, *span)
                && !refused.contains(&text[outer_start..outer_close + 1])
            {
                let mut conds: Vec<String> = Vec::new();
                let mut cur_then = then_body.as_slice();
                let mut cur_close = outer_close;
                let mut ok = true;
                loop {
                    let Some(c_slice) = text.get(cur_cond_start..cur_open) else {
                        ok = false;
                        break;
                    };
                    if slice_has_comment(c_slice) || c_slice.trim().is_empty() {
                        ok = false;
                        break;
                    }
                    conds.push(c_slice.trim().to_owned());
                    let [
                        V2Stmt::If {
                            span: inner_span,
                            cond: inner_cond,
                            then_body: inner_then,
                            else_body: inner_else,
                        },
                    ] = cur_then
                    else {
                        break;
                    };
                    if !inner_else.is_empty() || expr_has_top_level_binop(inner_cond, V2BinOp::Or) {
                        break;
                    }
                    let Some((inner_start, inner_cond_start, inner_open, inner_close)) =
                        plain_if_bounds(tokens, offsets, pairs, *inner_span)
                    else {
                        break;
                    };
                    let gap_before = text
                        .get(cur_open + 1..inner_start)
                        .is_some_and(|g| g.trim().is_empty());
                    let gap_after = text
                        .get(inner_close + 1..cur_close)
                        .is_some_and(|g| g.trim().is_empty());
                    if !(gap_before && gap_after) {
                        break;
                    }
                    cur_cond_start = inner_cond_start;
                    cur_open = inner_open;
                    cur_close = inner_close;
                    cur_then = inner_then.as_slice();
                }
                if ok
                    && conds.len() >= 2
                    && let Some(body) = text.get(cur_open..=cur_close)
                {
                    out.push(Rewrite {
                        range: outer_start..outer_close + 1,
                        text: format!("if {} {body}", conds.join(" && ")),
                    });
                    continue;
                }
            }
            for body in crate::v2::specialize::stmt_bodies(s) {
                visit(body, text, tokens, offsets, pairs, refused, out);
            }
        }
    }

    for item in &ast.items {
        match item {
            V2Item::Fn(func) => {
                visit(
                    &func.body, text, &tokens, &offsets, &pairs, refused, &mut out,
                );
            }
            V2Item::Object(obj) => {
                for m in &obj.members {
                    match m {
                        ObjectMember::Tree(t) => {
                            visit(&t.body, text, &tokens, &offsets, &pairs, refused, &mut out);
                        }
                        ObjectMember::Fn(func) => {
                            visit(
                                &func.body, text, &tokens, &offsets, &pairs, refused, &mut out,
                            );
                        }
                        ObjectMember::ImplObject(imp) => {
                            for b in &imp.hooks {
                                visit(&b.body, text, &tokens, &offsets, &pairs, refused, &mut out);
                            }
                        }
                        ObjectMember::Functional(func) => {
                            if let Some(crate::v2::ast::GuardDecl {
                                kind: crate::v2::ast::GuardBody::Block(body),
                                ..
                            }) = &func.guard
                            {
                                visit(body, text, &tokens, &offsets, &pairs, refused, &mut out);
                            }
                            visit(
                                &func.body, text, &tokens, &offsets, &pairs, refused, &mut out,
                            );
                        }
                        ObjectMember::Interaction(i) => {
                            if let Some(crate::v2::ast::GuardDecl {
                                kind: crate::v2::ast::GuardBody::Block(body),
                                ..
                            }) = &i.guard
                            {
                                visit(body, text, &tokens, &offsets, &pairs, refused, &mut out);
                            }
                            visit(
                                &i.run_body,
                                text,
                                &tokens,
                                &offsets,
                                &pairs,
                                refused,
                                &mut out,
                            );
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BranchConstKind {
    Int,
    Bool,
    Str,
    Path,
    CapField,
    Ident,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BranchUnitKind {
    Const(BranchConstKind),
    Other,
}

#[derive(Clone, Debug)]
struct BranchUnit {
    range: std::ops::Range<usize>,
    kind: BranchUnitKind,
}

/// Tokenizes one v2 source line into byte spans grouped into atomic compile-time operands
/// (`-Int`, `A::B(::C)*`, `Upper.field`, literals, identifiers, multi-char punctuation).
/// Returns `None` if the line contains a comment (`//` or `/*`), an unterminated string, or
/// a `raw {` opener outside string literals.
fn branch_line_units(line: &str) -> Option<Vec<BranchUnit>> {
    let b = line.as_bytes();
    let n = b.len();
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum RawKind {
        Int,
        Str,
        Ident,
        Label,
        Punct,
    }
    let mut raw: Vec<(std::ops::Range<usize>, RawKind)> = Vec::new();
    let mut i = 0;
    while i < n {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && b.get(i + 1).is_some_and(|&x| x == b'/' || x == b'*') {
            return None;
        }
        let from = i;
        if c == b'"' {
            i += 1;
            while i < n && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i >= n {
                return None;
            }
            i += 1;
            raw.push((from..i, RawKind::Str));
        } else if c == b'\''
            && b.get(i + 1)
                .is_some_and(|x| x.is_ascii_alphabetic() || *x == b'_')
        {
            i += 2;
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            raw.push((from..i, RawKind::Label));
        } else if c.is_ascii_digit() {
            if c == b'0' && b.get(i + 1).is_some_and(|&x| x == b'x' || x == b'X') {
                i += 2;
                while i < n && (b[i].is_ascii_hexdigit() || b[i] == b'_') {
                    i += 1;
                }
            } else {
                while i < n && (b[i].is_ascii_digit() || b[i] == b'_') {
                    i += 1;
                }
            }
            raw.push((from..i, RawKind::Int));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            raw.push((from..i, RawKind::Ident));
        } else {
            let three = b.get(i..i + 3);
            let two = b.get(i..i + 2);
            let step = if matches!(three, Some(b"..=")) {
                3
            } else if matches!(
                two,
                Some(
                    b"::"
                        | b"->"
                        | b"=>"
                        | b"<="
                        | b">="
                        | b"=="
                        | b"!="
                        | b"&&"
                        | b"||"
                        | b"+="
                        | b"-="
                        | b"*="
                        | b"/="
                        | b"%="
                        | b"&="
                        | b"|="
                        | b"^="
                        | b"<<"
                        | b">>"
                        | b".."
                        | b"#["
                )
            ) {
                2
            } else {
                line[i..].chars().next().map_or(1, char::len_utf8)
            };
            i += step;
            raw.push((from..i, RawKind::Punct));
        }
    }
    if raw
        .windows(2)
        .any(|w| &line[w[0].0.clone()] == "raw" && &line[w[1].0.clone()] == "{")
    {
        return None;
    }

    let mut out: Vec<BranchUnit> = Vec::with_capacity(raw.len());
    let mut k = 0;
    while k < raw.len() {
        let (ref r, rk) = raw[k];
        let tok = &line[r.clone()];
        if rk == RawKind::Punct
            && tok == "-"
            && raw.get(k + 1).is_some_and(|(_, nk)| *nk == RawKind::Int)
        {
            let prev_is_operand = out.last().is_some_and(|u| {
                let pt = &line[u.range.clone()];
                matches!(u.kind, BranchUnitKind::Const(_)) || matches!(pt, ")" | "]" | "@")
            });
            if !prev_is_operand {
                out.push(BranchUnit {
                    range: r.start..raw[k + 1].0.end,
                    kind: BranchUnitKind::Const(BranchConstKind::Int),
                });
                k += 2;
                continue;
            }
        }
        if rk == RawKind::Ident
            && raw
                .get(k + 1)
                .is_some_and(|(nr, _)| &line[nr.clone()] == "::")
            && raw.get(k + 2).is_some_and(|(_, nk)| *nk == RawKind::Ident)
        {
            let mut end_idx = k + 2;
            while raw
                .get(end_idx + 1)
                .is_some_and(|(nr, _)| &line[nr.clone()] == "::")
                && raw
                    .get(end_idx + 2)
                    .is_some_and(|(_, nk)| *nk == RawKind::Ident)
            {
                end_idx += 2;
            }
            out.push(BranchUnit {
                range: r.start..raw[end_idx].0.end,
                kind: BranchUnitKind::Const(BranchConstKind::Path),
            });
            k = end_idx + 1;
            continue;
        }
        if rk == RawKind::Ident
            && tok.starts_with(|c: char| c.is_ascii_uppercase())
            && raw
                .get(k + 1)
                .is_some_and(|(nr, _)| &line[nr.clone()] == ".")
            && raw.get(k + 2).is_some_and(|(_, nk)| *nk == RawKind::Ident)
            && !raw
                .get(k + 3)
                .is_some_and(|(nr, _)| &line[nr.clone()] == "(")
        {
            out.push(BranchUnit {
                range: r.start..raw[k + 2].0.end,
                kind: BranchUnitKind::Const(BranchConstKind::CapField),
            });
            k += 3;
            continue;
        }
        let kind = match rk {
            RawKind::Int => BranchUnitKind::Const(BranchConstKind::Int),
            RawKind::Str => BranchUnitKind::Const(BranchConstKind::Str),
            RawKind::Ident if matches!(tok, "true" | "false") => {
                BranchUnitKind::Const(BranchConstKind::Bool)
            }
            RawKind::Ident
                if matches!(
                    tok,
                    "return"
                        | "if"
                        | "else"
                        | "while"
                        | "loop"
                        | "for"
                        | "match"
                        | "in"
                        | "as"
                        | "let"
                        | "const"
                        | "break"
                        | "continue"
                        | "defer"
                        | "repeat"
                        | "with"
                        | "fn"
                        | "pub"
                        | "use"
                        | "raw"
                        | "animate"
                ) =>
            {
                BranchUnitKind::Other
            }
            RawKind::Ident => BranchUnitKind::Const(BranchConstKind::Ident),
            RawKind::Label | RawKind::Punct => BranchUnitKind::Other,
        };
        out.push(BranchUnit {
            range: r.clone(),
            kind,
        });
        k += 1;
    }
    Some(out)
}

/// File-wide identifier and parsed-statement inventory for [`const_branch_spellings`].
struct BranchSymbols {
    used_idents: BTreeSet<String>,
    declared_consts: BTreeSet<String>,
    declared_locals: BTreeSet<String>,
    /// `#[slot(N)] state name` slots whose field `name` is never referenced as `.name` in the
    /// file, so `lint` relies on literal `attr[N]` tokens to keep the state declaration used.
    unreferenced_state_slots: BTreeSet<i64>,
    /// 1-based start lines of parsed `V2Stmt::If` statements (excludes comments, strings, raw).
    if_lines: BTreeSet<usize>,
    /// 1-based start lines of parsed `V2Stmt::Match` statements (excludes comments, strings, raw).
    match_lines: BTreeSet<usize>,
}

impl BranchSymbols {
    fn collect(text: &str) -> Option<Self> {
        use crate::v2::ast::{GuardBody, GuardDecl, ObjectMember, V2Item, V2Stmt};
        use crate::v2::lexer::{TokenKind, tokenize};
        use crate::v2::parser::parse_v2_file;

        let ast = parse_v2_file(text).ok()?;
        let tokens = tokenize(text).ok()?;
        let mut used_idents = BTreeSet::new();
        let mut field_uses = BTreeSet::new();
        for (i, t) in tokens.iter().enumerate() {
            match &t.kind {
                TokenKind::Ident(n) => {
                    if i > 0 && tokens[i - 1].kind == TokenKind::Dot {
                        field_uses.insert(n.clone());
                    }
                    used_idents.insert(n.clone());
                }
                TokenKind::RawBlock(code) => {
                    let mut w = String::new();
                    for ch in code.chars() {
                        if ch.is_ascii_alphanumeric() || ch == '_' {
                            w.push(ch);
                        } else if !w.is_empty() {
                            used_idents.insert(std::mem::take(&mut w));
                        }
                    }
                    if !w.is_empty() {
                        used_idents.insert(w);
                    }
                }
                _ => {}
            }
        }

        let mut declared_consts = BTreeSet::new();
        let mut declared_locals = BTreeSet::new();
        let mut unreferenced_state_slots = BTreeSet::new();
        let mut if_lines = BTreeSet::new();
        let mut match_lines = BTreeSet::new();

        fn collect_stmts(
            stmts: &[V2Stmt],
            locals: &mut BTreeSet<String>,
            if_lines: &mut BTreeSet<usize>,
            match_lines: &mut BTreeSet<usize>,
        ) {
            for s in stmts {
                match s {
                    V2Stmt::Let { name, .. }
                    | V2Stmt::LetSome { name, .. }
                    | V2Stmt::LetUninit { name, .. }
                    | V2Stmt::IfLetSome { name, .. } => {
                        locals.insert(name.clone());
                    }
                    V2Stmt::ForEach { binding, .. } => {
                        locals.insert(binding.clone());
                    }
                    V2Stmt::Expr { expr, .. } => {
                        fn collect_closure_params(
                            e: &crate::v2::ast::V2Expr,
                            locals: &mut BTreeSet<String>,
                        ) {
                            match e {
                                crate::v2::ast::V2Expr::Closure { param, .. } => {
                                    locals.insert(param.clone());
                                }
                                crate::v2::ast::V2Expr::Call { callee, args, .. } => {
                                    collect_closure_params(callee, locals);
                                    for a in args {
                                        collect_closure_params(&a.value, locals);
                                    }
                                }
                                crate::v2::ast::V2Expr::MethodCall { receiver, args, .. } => {
                                    collect_closure_params(receiver, locals);
                                    for a in args {
                                        collect_closure_params(&a.value, locals);
                                    }
                                }
                                crate::v2::ast::V2Expr::Unary { inner, .. }
                                | crate::v2::ast::V2Expr::Try { inner, .. } => {
                                    collect_closure_params(inner, locals);
                                }
                                _ => {}
                            }
                        }
                        collect_closure_params(expr, locals);
                    }
                    V2Stmt::If { span, .. } => {
                        if_lines.insert(span.line);
                    }
                    V2Stmt::Match { span, .. } => {
                        match_lines.insert(span.line);
                    }
                    _ => {}
                }
                for body in crate::v2::specialize::stmt_bodies(s) {
                    collect_stmts(body, locals, if_lines, match_lines);
                }
            }
        }

        fn add_members(
            members: &[ObjectMember],
            declared_consts: &mut BTreeSet<String>,
            declared_locals: &mut BTreeSet<String>,
            if_lines: &mut BTreeSet<usize>,
            match_lines: &mut BTreeSet<usize>,
        ) {
            for m in members {
                match m {
                    ObjectMember::Const(c) => {
                        declared_consts.insert(c.name.clone());
                    }
                    ObjectMember::Sound(s) => {
                        declared_consts.insert(s.name.clone());
                    }
                    ObjectMember::Slot(s) => {
                        declared_consts.insert(s.name.clone());
                    }
                    ObjectMember::Param(p) => {
                        declared_consts.insert(p.name.clone());
                    }
                    ObjectMember::ParamAssign(pa) => {
                        declared_consts.insert(pa.name.clone());
                    }
                    ObjectMember::Strings(s) => {
                        declared_consts.insert(s.name.clone());
                        if let Some(l) = &s.label {
                            declared_consts.insert(l.clone());
                        }
                    }
                    ObjectMember::Bcon(b) => {
                        declared_consts.insert(b.name.clone());
                    }
                    ObjectMember::ExternBcon(b) => {
                        declared_consts.insert(b.name.clone());
                    }
                    ObjectMember::Fn(f) => {
                        for p in &f.params {
                            declared_locals.insert(p.name.clone());
                        }
                        collect_stmts(&f.body, declared_locals, if_lines, match_lines);
                    }
                    ObjectMember::Tree(t) => {
                        for p in &t.params {
                            declared_locals.insert(p.name.clone());
                        }
                        collect_stmts(&t.body, declared_locals, if_lines, match_lines);
                    }
                    ObjectMember::ImplObject(imp) => {
                        for b in &imp.hooks {
                            collect_stmts(&b.body, declared_locals, if_lines, match_lines);
                        }
                    }
                    ObjectMember::Functional(f) => {
                        for p in &f.params {
                            declared_locals.insert(p.name.clone());
                        }
                        if let Some(GuardDecl {
                            kind: GuardBody::Block(body),
                            ..
                        }) = &f.guard
                        {
                            collect_stmts(body, declared_locals, if_lines, match_lines);
                        }
                        collect_stmts(&f.body, declared_locals, if_lines, match_lines);
                    }
                    ObjectMember::Interaction(i) => {
                        if let Some(GuardDecl {
                            kind: GuardBody::Block(body),
                            ..
                        }) = &i.guard
                        {
                            collect_stmts(body, declared_locals, if_lines, match_lines);
                        }
                        collect_stmts(&i.run_body, declared_locals, if_lines, match_lines);
                    }
                    _ => {}
                }
            }
        }

        for item in &ast.items {
            match item {
                V2Item::Const(c) => {
                    declared_consts.insert(c.name.clone());
                }
                V2Item::ExternBcon(b) => {
                    declared_consts.insert(b.name.clone());
                }
                V2Item::Fn(f) => {
                    for p in &f.params {
                        declared_locals.insert(p.name.clone());
                    }
                    collect_stmts(
                        &f.body,
                        &mut declared_locals,
                        &mut if_lines,
                        &mut match_lines,
                    );
                }
                V2Item::Object(o) => {
                    for m in &o.members {
                        if let ObjectMember::State(s) = m
                            && !s.name.starts_with('_')
                            && !field_uses.contains(&s.name)
                            && let Some((_, slot)) = s.slot
                        {
                            unreferenced_state_slots.insert(i64::from(slot));
                        }
                    }
                    add_members(
                        &o.members,
                        &mut declared_consts,
                        &mut declared_locals,
                        &mut if_lines,
                        &mut match_lines,
                    );
                }
                V2Item::Template(t) => {
                    add_members(
                        &t.members,
                        &mut declared_consts,
                        &mut declared_locals,
                        &mut if_lines,
                        &mut match_lines,
                    );
                }
                _ => {}
            }
        }

        Some(Self {
            used_idents,
            declared_consts,
            declared_locals,
            unreferenced_state_slots,
            if_lines,
            match_lines,
        })
    }

    fn is_const_ident(&self, name: &str) -> bool {
        const NON_CONST: &[&str] = &[
            "error",
            "me",
            "sim",
            "stack_obj",
            "temp",
            "local",
            "param",
            "global",
            "self",
            "world",
            "neighbor",
            "return",
            "break",
            "continue",
            "if",
            "else",
            "match",
            "while",
            "loop",
            "for",
            "let",
            "const",
            "raw",
            "defer",
            "panic",
            "None",
            "Some",
            "Ok",
            "Err",
            "in",
            "as",
            "fn",
            "pub",
            "use",
            "repeat",
            "with",
            "animate",
            "dead_nodes",
        ];
        if NON_CONST.contains(&name) || self.declared_locals.contains(name) {
            return false;
        }
        self.declared_consts.contains(name)
            || (name.len() >= 2
                && name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                && name.chars().any(|c| c.is_ascii_uppercase()))
    }

    fn alloc_names(&mut self, arg_keys: &[Option<String>], arm_counter: &mut usize) -> Vec<String> {
        const SKIP_KEYS: &[&str] = &[
            "local", "param", "temp", "attr", "self", "true", "false", "else", "loop", "type",
            "match", "const", "break", "while", "defer", "return", "error", "world", "sim",
        ];
        let mut names = vec![String::new(); arg_keys.len()];
        let mut needs_fallback = Vec::new();
        for (idx, key) in arg_keys.iter().enumerate() {
            if let Some(k) = key
                && k.len() >= 3
                && !SKIP_KEYS.contains(&k.as_str())
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                let base = k.to_ascii_uppercase();
                let mut cand = base.clone();
                let mut suffix = 2usize;
                while self.used_idents.contains(&cand) {
                    cand = format!("{base}_{suffix}");
                    suffix += 1;
                }
                self.used_idents.insert(cand.clone());
                names[idx] = cand;
            } else {
                needs_fallback.push(idx);
            }
        }
        if !needs_fallback.is_empty() {
            loop {
                *arm_counter += 1;
                let c = *arm_counter;
                let cands: Vec<String> = if needs_fallback.len() == 1 && arg_keys.len() == 1 {
                    vec![format!("ARM_{c}")]
                } else {
                    (0..needs_fallback.len())
                        .map(|n| format!("ARM_{c}_{}", (b'A' + n as u8) as char))
                        .collect()
                };
                if cands.iter().all(|n| !self.used_idents.contains(n)) {
                    for (idx, name) in needs_fallback.into_iter().zip(cands) {
                        self.used_idents.insert(name.clone());
                        names[idx] = name;
                    }
                    break;
                }
            }
        }
        names
    }
}

/// Whether `rel_lines` (0-based relative indentation) unconditionally diverges at its end,
/// matching [`crate::v2::specialize::diverges`], and contains no comments or attributes.
fn is_diverging_branch_body(rel_lines: &[String]) -> bool {
    let Some(last) = rel_lines.iter().rev().find(|l| !l.trim().is_empty()) else {
        return false;
    };
    if rel_lines
        .iter()
        .any(|l| slice_has_comment(l) || l.trim_start().starts_with("#["))
    {
        return false;
    }
    if last.starts_with(' ') {
        return false;
    }
    is_bare_exit_stmt(last.trim())
}

/// Whether a single statement (with or without trailing `;`) is a bare control-flow exit
/// accepted by [`crate::v2::specialize::diverges`] and `parse_bare_exit`.
fn is_bare_exit_stmt(stmt: &str) -> bool {
    let s = stmt.strip_suffix(';').unwrap_or(stmt).trim();
    !s.contains(';')
        && (s == "return"
            || s.starts_with("return ")
            || s == "break"
            || s.starts_with("break '")
            || s == "continue"
            || s.starts_with("continue '")
            || s == "panic!()")
}

struct AntiUnified {
    unique_values: Vec<Vec<String>>,
    arg_keys: Vec<Option<String>>,
    occurrences: Vec<(usize, std::ops::Range<usize>, usize)>,
}

/// Anti-unifies `bodies` (each 0-based relative lines, all the same length) into a shared
/// template with 1..=[`MAX_CONST_BRANCH_HOLES`] compile-time constant holes.
fn anti_unify_bodies(bodies: &[&[String]], syms: &BranchSymbols) -> Option<AntiUnified> {
    if bodies.len() < 2 {
        return None;
    }
    let line_count = bodies[0].len();
    if line_count < 2 || bodies.iter().any(|b| b.len() != line_count) {
        return None;
    }
    let non_empty_lines = bodies[0].iter().filter(|l| !l.trim().is_empty()).count();
    if non_empty_lines < 2 {
        return None;
    }

    for body in bodies {
        for l in *body {
            let trimmed = l.trim_start();
            let is_defer = trimmed.starts_with("defer")
                && trimmed
                    .as_bytes()
                    .get(5)
                    .is_some_and(|b| b.is_ascii_whitespace() || *b == b'{');
            if is_defer || trimmed.starts_with("#[") || trimmed.starts_with("const ") {
                return None;
            }
            if !l.starts_with(' ') && trimmed.starts_with("let ") {
                return None;
            }
        }
    }

    let mut tokenized: Vec<Vec<Vec<BranchUnit>>> = Vec::with_capacity(bodies.len());
    for body in bodies {
        let mut arm_toks = Vec::with_capacity(line_count);
        for l in *body {
            arm_toks.push(branch_line_units(l)?);
        }
        tokenized.push(arm_toks);
    }

    let mut unique_values: Vec<Vec<String>> = Vec::new();
    let mut arg_keys: Vec<Option<String>> = Vec::new();
    let mut occurrences: Vec<(usize, std::ops::Range<usize>, usize)> = Vec::new();

    for li in 0..line_count {
        let ind0 = bodies[0][li].len() - bodies[0][li].trim_start_matches(' ').len();
        if bodies[1..]
            .iter()
            .any(|b| b[li].len() - b[li].trim_start_matches(' ').len() != ind0)
        {
            return None;
        }
        let n_units = tokenized[0][li].len();
        if tokenized[1..].iter().any(|t| t[li].len() != n_units) {
            return None;
        }
        let arm0_line = &bodies[0][li];
        let arm0_units = &tokenized[0][li];
        for ui in 0..n_units {
            let vals: Vec<&str> = bodies
                .iter()
                .zip(&tokenized)
                .map(|(b, t)| &b[li][t[li][ui].range.clone()])
                .collect();
            if vals.iter().all(|&v| v == vals[0]) {
                continue;
            }
            let mut has_bool_or_str = false;
            for (ai, t) in tokenized.iter().enumerate() {
                match t[li][ui].kind {
                    BranchUnitKind::Const(BranchConstKind::Ident) => {
                        if !syms.is_const_ident(vals[ai]) {
                            return None;
                        }
                    }
                    BranchUnitKind::Const(BranchConstKind::Bool | BranchConstKind::Str) => {
                        has_bool_or_str = true;
                    }
                    BranchUnitKind::Const(_) => {}
                    BranchUnitKind::Other => return None,
                }
            }
            let prev = ui
                .checked_sub(1)
                .map(|p| &arm0_line[arm0_units[p].range.clone()]);
            let next = arm0_units.get(ui + 1).map(|u| &arm0_line[u.range.clone()]);
            if matches!(
                prev,
                Some(
                    "." | "@"
                        | "::"
                        | "fn"
                        | "let"
                        | "const"
                        | "for"
                        | "loop"
                        | "while"
                        | "if"
                        | "else"
                        | "match"
                        | "in"
                )
            ) || prev.is_some_and(|p| p.starts_with('\''))
            {
                return None;
            }
            if matches!(
                next,
                Some(
                    "=" | "+="
                        | "-="
                        | "*="
                        | "/="
                        | "%="
                        | "&="
                        | "|="
                        | "^="
                        | ":"
                        | "."
                        | "::"
                        | "("
                )
            ) {
                return None;
            }
            if next == Some("=>") && has_bool_or_str {
                return None;
            }
            // Do not hide a literal `attr[N]` index on a foreign receiver (`stack_obj.attr[N]`)
            // when the object has an unreferenced `#[slot(N)] state` whose lint cleanliness
            // depends on that literal token (lint only credits specialized `self`/`me` attrs).
            if prev == Some("[")
                && ui >= 4
                && &arm0_line[arm0_units[ui - 2].range.clone()] == "attr"
                && &arm0_line[arm0_units[ui - 3].range.clone()] == "."
                && !matches!(&arm0_line[arm0_units[ui - 4].range.clone()], "self" | "me")
                && vals.iter().any(|v| {
                    v.parse::<i64>()
                        .is_ok_and(|n| syms.unreferenced_state_slots.contains(&n))
                })
            {
                return None;
            }

            let next = arm0_units.get(ui + 1).map(|u| &arm0_line[u.range.clone()]);
            let key = if prev == Some("(")
                && next == Some(")")
                && ui >= 3
                && &arm0_line[arm0_units[ui - 3].range.clone()] == "."
                && matches!(
                    arm0_units[ui - 2].kind,
                    BranchUnitKind::Const(BranchConstKind::Ident)
                ) {
                Some(arm0_line[arm0_units[ui - 2].range.clone()].to_owned())
            } else {
                None
            };

            let owned_vals: Vec<String> = vals.into_iter().map(str::to_owned).collect();
            let hole_idx = if let Some(pos) = unique_values.iter().position(|v| *v == owned_vals) {
                if arg_keys[pos] != key {
                    arg_keys[pos] = None;
                }
                pos
            } else {
                let pos = unique_values.len();
                unique_values.push(owned_vals);
                arg_keys.push(key);
                pos
            };
            occurrences.push((li, arm0_units[ui].range.clone(), hole_idx));
        }
    }

    // Measure the actual specialized region (up to the end of the last top-level statement
    // mentioning a hole): trailing hole-free statements like `break;` or `return true;` sit
    // after the specialized `if`/`match` and do not make a 1-line assignment worth folding.
    let last_hole_line = occurrences.iter().map(|(li, ..)| *li).max()?;
    let region_end_line = (last_hole_line + 1..line_count)
        .find(|&li| {
            let l = &bodies[0][li];
            !l.trim().is_empty() && !l.starts_with(' ') && !l.starts_with('}')
        })
        .unwrap_or(line_count);
    let region_non_empty_lines = bodies[0][..region_end_line]
        .iter()
        .filter(|l| !l.trim().is_empty())
        .count();
    let max_holes = region_non_empty_lines.min(MAX_CONST_BRANCH_HOLES);
    if region_non_empty_lines < 2 || unique_values.is_empty() || unique_values.len() > max_holes {
        return None;
    }

    Some(AntiUnified {
        unique_values,
        arg_keys,
        occurrences,
    })
}

/// Partition `arm_bodies` into `(yielding_indices, AntiUnified)` where `yielding_indices` has
/// at least 2 isomorphic arms and every arm outside `yielding_indices` unconditionally diverges.
fn partition_branch_arms(
    arm_bodies: &[Vec<String>],
    syms: &BranchSymbols,
    is_match: bool,
) -> Option<(Vec<usize>, AntiUnified)> {
    let all_refs: Vec<&[String]> = arm_bodies.iter().map(Vec::as_slice).collect();
    if let Some(au) = anti_unify_bodies(&all_refs, syms) {
        return Some(((0..arm_bodies.len()).collect(), au));
    }

    let diverging: Vec<bool> = arm_bodies
        .iter()
        .map(|b| is_diverging_branch_body(b))
        .collect();
    let must_yield: Vec<usize> = (0..arm_bodies.len()).filter(|&i| !diverging[i]).collect();

    // Helper: check whether adding `cand` keeps the whole group structurally anti-unifiable
    // (or identical if all members so far are identical).
    let group_valid = |indices: &[usize]| -> Option<Option<AntiUnified>> {
        if indices.len() < 2 {
            return Some(None);
        }
        if indices[1..]
            .iter()
            .all(|&i| arm_bodies[i] == arm_bodies[indices[0]])
        {
            return Some(None);
        }
        let refs: Vec<&[String]> = indices.iter().map(|&i| arm_bodies[i].as_slice()).collect();
        anti_unify_bodies(&refs, syms).map(Some)
    };

    if !must_yield.is_empty() {
        let target_len = arm_bodies[must_yield[0]].len();
        if target_len < 2
            || must_yield
                .iter()
                .any(|&i| arm_bodies[i].len() != target_len)
        {
            return None;
        }
        // Every non-diverging arm must be in the yielding group.
        let mut best_au = group_valid(&must_yield)?;
        let mut group = must_yield;
        // Greedily absorb any diverging arm of the same length that keeps the whole group valid.
        for (cand, body) in arm_bodies.iter().enumerate() {
            if group.contains(&cand) || body.len() != target_len {
                continue;
            }
            let mut trial = group.clone();
            trial.push(cand);
            trial.sort_unstable();
            if let Some(au) = group_valid(&trial) {
                group = trial;
                best_au = au;
            }
        }
        return best_au.map(|au| (group, au));
    }

    // All arms diverge: search from each seed, growing only with whole-group compatibility,
    // and pick the valid yielding subset with the highest rendered line savings (ties broken
    // by fewest unique holes, then largest group).
    let line_savings = |indices: &[usize]| -> isize {
        let k = indices.len() as isize;
        let l = arm_bodies[indices[0]].len() as isize;
        if is_match {
            k * (l + 1) - l
        } else {
            k * (l - 1) - l
        }
    };
    let mut best: Option<(Vec<usize>, AntiUnified)> = None;
    for (seed, seed_body) in arm_bodies.iter().enumerate() {
        let target_len = seed_body.len();
        if target_len < 2 {
            continue;
        }
        let mut group = vec![seed];
        let mut cur_au: Option<AntiUnified> = None;
        for (cand, body) in arm_bodies.iter().enumerate() {
            if cand == seed || body.len() != target_len {
                continue;
            }
            let mut trial = group.clone();
            trial.push(cand);
            trial.sort_unstable();
            if let Some(au) = group_valid(&trial) {
                group = trial;
                cur_au = au;
            }
        }
        if let Some(au) = cur_au {
            let score = (
                line_savings(&group),
                std::cmp::Reverse(au.unique_values.len()),
                group.len(),
            );
            let better = match &best {
                None => true,
                Some((bg, bau)) => {
                    score
                        > (
                            line_savings(bg),
                            std::cmp::Reverse(bau.unique_values.len()),
                            bg.len(),
                        )
                }
            };
            if better {
                best = Some((group, au));
            }
        }
    }
    best
}

fn format_const_tuple(items: &[&str]) -> String {
    if items.len() == 1 {
        items[0].to_owned()
    } else {
        format!("({})", items.join(", "))
    }
}

/// Identifies one candidate branch occurrence by `(enclosing member scope, occurrence index
/// of identical snippet within that scope, snippet text)`, so refusing one candidate never
/// suppresses an identical branch in another function or another occurrence in the same scope.
type ConstBranchKey = (String, usize, String);

/// One candidate `const` branch-specialization rewrite together with its scoped refusal key.
#[derive(Clone, Debug)]
struct ConstBranchCandidate {
    rewrite: Rewrite,
    key: ConstBranchKey,
}

/// Outermost structurally isomorphic `if`/`else if`/`else` and `match` statements whose
/// multi-line bodies (`>= 2` non-empty lines) differ only in compile-time constant operands
/// (`Int`, `-Int`, `Bool`, `Str`, `Path`, capitalized `Table.entry`, or declared `const`/`sound`
/// identifiers, including inside `[index]` positions), rewritten to `const` branch
/// specialization + one unified body when strictly shorter by at least 2 lines.
///
/// Supports correlated multi-`const` tuples (deduplicating repeated holes), multi-arm `if`
/// chains and `match` statements ending in `_`, and mixed yielding + diverging arms.
/// Blocks already in `refused` are skipped so nested candidates inside their arms can still
/// be tried on a later pass. Only lines that start a parsed `V2Stmt::If` or `V2Stmt::Match`
/// are considered, so commented-out blocks (including `/* ... */`) are never rewritten.
fn const_branch_spellings(
    text: &str,
    refused: &BTreeSet<ConstBranchKey>,
) -> Vec<ConstBranchCandidate> {
    let Some(mut syms) = BranchSymbols::collect(text) else {
        return Vec::new();
    };
    let mut starts = Vec::new();
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        starts.push(at);
        at += l.len();
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let indent_of = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let strip_indent = |l: &str, n: usize| -> String {
        if l.trim().is_empty() {
            String::new()
        } else {
            let cut = n.min(l.len() - l.trim_start_matches(' ').len());
            l[cut..].to_owned()
        }
    };

    let mut out = Vec::new();
    let mut arm_counter = 0usize;
    let mut top_scope = String::new();
    let mut member_scope = String::new();
    let mut sub_scope = String::new();
    let mut seen_in_scope: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end_matches('\n');
        let indent = indent_of(line);
        let s = line.trim_start();
        let line_no = i + 1;
        if s.ends_with('{') && !s.starts_with("//") && !s.starts_with("/*") && !s.starts_with('*') {
            if indent == 0 {
                top_scope = s.to_owned();
                member_scope.clear();
                sub_scope.clear();
            } else if indent == 4 {
                member_scope = s.to_owned();
                sub_scope.clear();
            } else if indent == 8 && (s.starts_with("guard") || s.starts_with("run")) {
                sub_scope = s.to_owned();
            }
        }
        if s == "raw {" || s == "dead_nodes {" {
            let close = format!("{}}}", " ".repeat(indent));
            i += 1;
            while i < lines.len() && lines[i].trim_end_matches('\n') != close {
                i += 1;
            }
            i += 1;
            continue;
        }
        let current_scope = format!("{top_scope}::{member_scope}::{sub_scope}");

        // Case 1: `if cond { ... } [else if ... { ... }] else { ... }`
        if syms.if_lines.contains(&line_no)
            && let Some(first_cond) = s
                .strip_prefix("if ")
                .and_then(|rest| rest.strip_suffix(" {"))
            && !first_cond.starts_with("let ")
            && !slice_has_comment(first_cond)
            && !first_cond.contains(['{', '}'])
        {
            let mut conds: Vec<Option<String>> = vec![Some(first_cond.to_owned())];
            let mut spans: Vec<(usize, usize)> = Vec::new();
            let mut body_start = i + 1;
            let mut has_else = false;
            let mut j = i + 1;
            let end = loop {
                let Some(l) = lines.get(j).map(|l| l.trim_end_matches('\n')) else {
                    break None;
                };
                if l.trim().is_empty() || indent_of(l) > indent {
                    j += 1;
                    continue;
                }
                if indent_of(l) != indent {
                    break None;
                }
                let sj = l.trim_start();
                if let Some(rest) = sj.strip_prefix("} else ") {
                    if has_else {
                        break None;
                    }
                    spans.push((body_start, j));
                    if rest == "{" {
                        conds.push(None);
                        has_else = true;
                    } else if let Some(c) =
                        rest.strip_prefix("if ").and_then(|r| r.strip_suffix(" {"))
                        && !c.starts_with("let ")
                        && !slice_has_comment(c)
                        && !c.contains(['{', '}'])
                    {
                        conds.push(Some(c.to_owned()));
                    } else {
                        break None;
                    }
                    body_start = j + 1;
                    j += 1;
                    continue;
                }
                if sj == "}" {
                    spans.push((body_start, j));
                    break Some(j);
                }
                break None;
            };
            if let Some(end) = end
                && has_else
                && spans.len() >= 2
            {
                let close_end = starts[end] + lines[end].trim_end_matches('\n').len();
                let snippet = text[starts[i]..close_end].to_owned();
                let occ = {
                    let entry = seen_in_scope
                        .entry((current_scope.clone(), snippet.clone()))
                        .or_insert(0);
                    let n = *entry;
                    *entry += 1;
                    n
                };
                let key = (current_scope.clone(), occ, snippet);
                if !refused.contains(&key) {
                    let body_indent = indent + 4;
                    let arm_bodies: Vec<Vec<String>> = spans
                        .iter()
                        .map(|&(from, to)| {
                            lines[from..to]
                                .iter()
                                .map(|l| strip_indent(l.trim_end_matches('\n'), body_indent))
                                .collect()
                        })
                        .collect();
                    if let Some((yielding, au)) = partition_branch_arms(&arm_bodies, &syms, false) {
                        let names = syms.alloc_names(&au.arg_keys, &mut arm_counter);
                        let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
                        let binding = format_const_tuple(&name_refs);
                        let pad = " ".repeat(indent);
                        let mut rewritten: Vec<String> = Vec::new();

                        let arm_val_str = |arm_idx: usize| -> Option<String> {
                            let y_pos = yielding.iter().position(|&idx| idx == arm_idx)?;
                            let vals: Vec<&str> =
                                au.unique_values.iter().map(|v| v[y_pos].as_str()).collect();
                            Some(format_const_tuple(&vals))
                        };

                        let try_one_line = conds.len() == 2
                            && yielding.len() == 2
                            && arm_val_str(0).is_some()
                            && arm_val_str(1).is_some();
                        let one_line = if try_one_line {
                            let line = format!(
                                "{pad}const {binding} = if {} {{ {} }} else {{ {} }};",
                                conds[0].as_deref().unwrap_or(""),
                                arm_val_str(0).unwrap_or_default(),
                                arm_val_str(1).unwrap_or_default(),
                            );
                            (line.len() <= 100).then_some(line)
                        } else {
                            None
                        };

                        if let Some(single) = one_line {
                            rewritten.push(single);
                        } else {
                            for (ai, cond) in conds.iter().enumerate() {
                                match (ai, cond) {
                                    (0, Some(c)) => {
                                        rewritten.push(format!("{pad}const {binding} = if {c} {{"));
                                    }
                                    (_, Some(c)) => {
                                        rewritten.push(format!("{pad}}} else if {c} {{"));
                                    }
                                    (_, None) => {
                                        rewritten.push(format!("{pad}}} else {{"));
                                    }
                                }
                                if let Some(val) = arm_val_str(ai) {
                                    rewritten.push(format!("{pad}    {val}"));
                                } else {
                                    for l in &arm_bodies[ai] {
                                        if l.is_empty() {
                                            rewritten.push(String::new());
                                        } else {
                                            rewritten.push(format!("{pad}    {l}"));
                                        }
                                    }
                                }
                            }
                            rewritten.push(format!("{pad}}};"));
                        }

                        let mut unified = arm_bodies[yielding[0]].clone();
                        for (li, range, hole_idx) in au.occurrences.iter().rev() {
                            unified[*li].replace_range(range.clone(), &names[*hole_idx]);
                        }
                        for l in unified {
                            if l.is_empty() {
                                rewritten.push(String::new());
                            } else {
                                rewritten.push(format!("{pad}{l}"));
                            }
                        }

                        let orig_lines = end - i + 1;
                        if orig_lines >= rewritten.len() + 2 {
                            out.push(ConstBranchCandidate {
                                rewrite: Rewrite {
                                    range: starts[i]..close_end,
                                    text: rewritten.join("\n"),
                                },
                                key,
                            });
                            i = end + 1;
                            continue;
                        }
                    }
                }
            }
        }

        // Case 2: `match scrutinee { pat => ... _ => ... }`
        if syms.match_lines.contains(&line_no)
            && let Some(scrutinee) = s
                .strip_prefix("match ")
                .and_then(|rest| rest.strip_suffix(" {"))
            && !slice_has_comment(scrutinee)
            && !scrutinee.contains(['{', '}'])
        {
            let mut j = i + 1;
            let end = loop {
                let Some(l) = lines.get(j).map(|l| l.trim_end_matches('\n')) else {
                    break None;
                };
                if l.trim().is_empty() || indent_of(l) > indent {
                    j += 1;
                    continue;
                }
                if indent_of(l) == indent && l.trim_start() == "}" {
                    break Some(j);
                }
                break None;
            };
            if let Some(end) = end {
                let close_end = starts[end] + lines[end].trim_end_matches('\n').len();
                let snippet = text[starts[i]..close_end].to_owned();
                let occ = {
                    let entry = seen_in_scope
                        .entry((current_scope.clone(), snippet.clone()))
                        .or_insert(0);
                    let n = *entry;
                    *entry += 1;
                    n
                };
                let key = (current_scope, occ, snippet);
                if !refused.contains(&key) {
                    let arm_indent = indent + 4;
                    let mut pats: Vec<String> = Vec::new();
                    let mut arm_bodies: Vec<Vec<String>> = Vec::new();
                    let mut k = i + 1;
                    let mut valid = true;
                    while k < end {
                        let lk = lines[k].trim_end_matches('\n');
                        if lk.trim().is_empty() {
                            k += 1;
                            continue;
                        }
                        if indent_of(lk) != arm_indent {
                            valid = false;
                            break;
                        }
                        let sk = lk.trim_start();
                        let Some((pat, rhs)) = sk.split_once(" => ") else {
                            valid = false;
                            break;
                        };
                        if slice_has_comment(pat) || pat.trim().is_empty() {
                            valid = false;
                            break;
                        }
                        pats.push(pat.trim().to_owned());
                        if rhs == "{" {
                            let mut m = k + 1;
                            let mut closed = None;
                            while m < end {
                                let lm = lines[m].trim_end_matches('\n');
                                if !lm.trim().is_empty() {
                                    let im = indent_of(lm);
                                    if im < arm_indent {
                                        valid = false;
                                        break;
                                    }
                                    if im == arm_indent {
                                        let sm = lm.trim_start();
                                        if sm == "}" || sm == "}," {
                                            closed = Some(m);
                                            break;
                                        }
                                        valid = false;
                                        break;
                                    }
                                }
                                m += 1;
                            }
                            let Some(m) = closed else {
                                valid = false;
                                break;
                            };
                            let body: Vec<String> = lines[k + 1..m]
                                .iter()
                                .map(|l| strip_indent(l.trim_end_matches('\n'), arm_indent + 4))
                                .collect();
                            arm_bodies.push(body);
                            k = m + 1;
                        } else {
                            let stmt = rhs.strip_suffix(',').unwrap_or(rhs).trim();
                            if slice_has_comment(stmt) || stmt.is_empty() {
                                valid = false;
                                break;
                            }
                            let with_semi = if stmt.ends_with(';') {
                                stmt.to_owned()
                            } else {
                                format!("{stmt};")
                            };
                            arm_bodies.push(vec![with_semi]);
                            k += 1;
                        }
                    }

                    if valid
                        && pats.len() >= 2
                        && pats.last().is_some_and(|p| p == "_")
                        && let Some((yielding, au)) =
                            partition_branch_arms(&arm_bodies, &syms, true)
                    {
                        let names = syms.alloc_names(&au.arg_keys, &mut arm_counter);
                        let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
                        let binding = format_const_tuple(&name_refs);
                        let pad = " ".repeat(indent);
                        let mut rewritten: Vec<String> = Vec::new();
                        rewritten.push(format!("{pad}const {binding} = match {scrutinee} {{"));

                        for (ai, pat) in pats.iter().enumerate() {
                            if let Some(y_pos) = yielding.iter().position(|&idx| idx == ai) {
                                let vals: Vec<&str> =
                                    au.unique_values.iter().map(|v| v[y_pos].as_str()).collect();
                                let val = format_const_tuple(&vals);
                                rewritten.push(format!("{pad}    {pat} => {val},"));
                            } else {
                                let body = &arm_bodies[ai];
                                let non_empty: Vec<&str> = body
                                    .iter()
                                    .map(String::as_str)
                                    .filter(|l| !l.trim().is_empty())
                                    .collect();
                                if non_empty.len() == 1 && is_bare_exit_stmt(non_empty[0].trim()) {
                                    let bare = non_empty[0]
                                        .trim()
                                        .strip_suffix(';')
                                        .unwrap_or(non_empty[0].trim());
                                    rewritten.push(format!("{pad}    {pat} => {bare},"));
                                } else {
                                    rewritten.push(format!("{pad}    {pat} => {{"));
                                    for l in body {
                                        if l.is_empty() {
                                            rewritten.push(String::new());
                                        } else {
                                            rewritten.push(format!("{pad}        {l}"));
                                        }
                                    }
                                    rewritten.push(format!("{pad}    }},"));
                                }
                            }
                        }
                        rewritten.push(format!("{pad}}};"));

                        let mut unified = arm_bodies[yielding[0]].clone();
                        for (li, range, hole_idx) in au.occurrences.iter().rev() {
                            unified[*li].replace_range(range.clone(), &names[*hole_idx]);
                        }
                        for l in unified {
                            if l.is_empty() {
                                rewritten.push(String::new());
                            } else {
                                rewritten.push(format!("{pad}{l}"));
                            }
                        }

                        let orig_lines = end - i + 1;
                        if orig_lines >= rewritten.len() + 2 {
                            out.push(ConstBranchCandidate {
                                rewrite: Rewrite {
                                    range: starts[i]..close_end,
                                    text: rewritten.join("\n"),
                                },
                                key,
                            });
                            i = end + 1;
                            continue;
                        }
                    }
                }
            }
        }

        i += 1;
    }
    out
}

/// `text` with the `use` lines of its leading block that import single names from one
/// module joined into one braced, sorted line (`use std::flags::{Expansions, ObjectFlags};`).
/// A glob or already-braced line stays as it is.
fn group_imports(text: &str) -> String {
    let header: usize = text
        .split_inclusive('\n')
        .take_while(|l| l.starts_with("//"))
        .map(str::len)
        .sum();
    let rest = &text[header..];
    let block = header + rest.len() - rest.trim_start_matches('\n').len();
    let mut end = block;
    let mut lines: Vec<&str> = Vec::new();
    for line in text[block..].split_inclusive('\n') {
        let l = line.trim_end();
        if !(l.starts_with("use ") && l.ends_with(';')) {
            break;
        }
        lines.push(l);
        end += line.len();
    }
    let mut groups: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut kept: Vec<String> = Vec::new();
    for l in &lines {
        let path = &l["use ".len()..l.len() - 1];
        match path.rsplit_once("::") {
            Some((module, name))
                if !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
            {
                groups.entry(module).or_default().insert(name);
            }
            _ => kept.push((*l).to_owned()),
        }
    }
    if groups.values().all(|names| names.len() < 2) {
        return text.to_owned();
    }
    for (module, names) in groups {
        let names: Vec<&str> = names.into_iter().collect();
        kept.push(if names.len() == 1 {
            format!("use {module}::{};", names[0])
        } else {
            format!("use {module}::{{{}}};", names.join(", "))
        });
    }
    kept.sort();
    let mut out = text[..block].to_owned();
    for l in kept {
        out.push_str(&l);
        out.push('\n');
    }
    out.push_str(&text[end..]);
    out
}

/// One text rewrite of the final source: a byte range and its replacement (an `if f(..) {}`
/// statement written `let _ = f(..);`, a cell written by name, a flag method).
#[derive(Clone, Debug)]
struct Rewrite {
    range: std::ops::Range<usize>,
    text: String,
}

/// Every statement `if f(..) {}` (or `if !f(..) {}`) whose test is a call alone (a path or
/// method chain ending in its arguments), with an empty block (no comment) and no `else`,
/// that is not the `if` of an `else if`, as `let _ = f(..);`. `raw { }` bodies are one
/// token, so `.air` is never touched.
fn empty_if_calls(text: &str) -> Vec<Rewrite> {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if !matches!(kind(i), Some(K::Ident(w)) if w == "if") {
            continue;
        }
        // A statement of its own: after `{`, `}`, `;` or a `raw { }` block (one token), not
        // after `else` or inside an expression.
        if i == 0
            || !matches!(
                tokens[i - 1].kind,
                K::LBrace | K::RBrace | K::Semicolon | K::RawBlock(_)
            )
        {
            continue;
        }
        let negated = kind(i + 1) == Some(&K::Bang);
        let first = i + 1 + usize::from(negated);
        // The test: `name(::name|.name)* ( .. )` and further `.name( .. )` links, then `{`.
        let mut k = first;
        let mut call = false;
        let mut ok = matches!(kind(k), Some(K::Ident(_)));
        while ok {
            match kind(k) {
                Some(K::Ident(_)) => {
                    k += 1;
                    call = false;
                }
                Some(K::ColonColon | K::Dot) if matches!(kind(k + 1), Some(K::Ident(_))) => {
                    k += 1;
                }
                Some(K::LParen) if matches!(kind(k - 1), Some(K::Ident(_))) => {
                    // Skip to the matching `)`.
                    let mut depth = 0usize;
                    let mut j = k;
                    loop {
                        match kind(j) {
                            Some(K::LParen) => depth += 1,
                            Some(K::RParen) => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            Some(K::LBrace | K::RBrace | K::Semicolon | K::Eof) | None => {
                                ok = false;
                                break;
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    k = j + 1;
                    call = true;
                    if matches!(kind(k), Some(K::Dot)) {
                        k += 1;
                    }
                }
                Some(K::LBrace) => break,
                _ => ok = false,
            }
        }
        if !ok || !call || kind(k) != Some(&K::LBrace) || kind(k + 1) != Some(&K::RBrace) {
            continue;
        }
        if matches!(kind(k + 2), Some(K::Ident(w)) if w == "else") {
            continue;
        }
        let (Some(start), Some(test), Some(open), Some(close)) = (
            offsets.of(&tokens[i]),
            offsets.of(&tokens[first]),
            offsets.of(&tokens[k]),
            offsets.of(&tokens[k + 1]),
        ) else {
            continue;
        };
        // Nothing but blank space between the braces (a comment is no token).
        if !text[open + 1..close].trim().is_empty() {
            continue;
        }
        out.push(Rewrite {
            range: start..close + 1,
            text: format!("let _ = {};", text[test..open].trim()),
        });
    }
    out
}

/// `text` with each rewrite's range written as its replacement (ranges are disjoint; they
/// are applied in order of position).
fn apply_rewrites(text: &str, rewrites: &[Rewrite]) -> String {
    let mut sorted: Vec<&Rewrite> = rewrites.iter().collect();
    sorted.sort_by_key(|r| (r.range.start, r.range.end));
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for d in sorted {
        out.push_str(&text[done..d.range.start]);
        out.push_str(&d.text);
        done = d.range.end;
    }
    out.push_str(&text[done..]);
    out
}

/// `text` with every rewrite of `groups` applied.
fn apply_groups(text: &str, groups: &[Vec<Rewrite>]) -> String {
    let all: Vec<Rewrite> = groups.iter().flatten().cloned().collect();
    apply_rewrites(text, &all)
}

/// The skill each person word holds, as `sim.skill.<name>` names it (the lowering's own
/// table, `skill_by_name`).
const SKILL_WORDS: [(i64, &str); 6] = [
    (10, "cooking"),
    (11, "charisma"),
    (12, "mechanical"),
    (15, "creativity"),
    (17, "body"),
    (18, "logic"),
];

/// The byte just past token `t`, for an identifier or a punctuation token (whose text is
/// its spelling); `None` on a line [`TokenOffsets`] cannot place.
fn token_end(offsets: &TokenOffsets, t: &crate::v2::lexer::Token) -> Option<usize> {
    use crate::v2::lexer::TokenKind as K;
    let len = match &t.kind {
        K::Ident(s) => s.len(),
        K::ColonColon => 2,
        K::LBracket | K::RBracket | K::LParen | K::RParen | K::Semicolon | K::Dot | K::Bang => 1,
        _ => return None,
    };
    Some(offsets.of(t)? + len)
}

/// For each `{` token, the index of its matching `}` (`None` when the braces do not balance).
fn matching_braces(tokens: &[crate::v2::lexer::Token]) -> Option<BTreeMap<usize, usize>> {
    use crate::v2::lexer::TokenKind as K;
    let mut open = Vec::new();
    let mut out = BTreeMap::new();
    for (i, t) in tokens.iter().enumerate() {
        match t.kind {
            K::LBrace => open.push(i),
            K::RBrace => {
                out.insert(open.pop()?, i);
            }
            _ => {}
        }
    }
    open.is_empty().then_some(out)
}

/// The stack object's neighborhood record cell `scope(24 | 32, index)` read through
/// `handle`: a field (24) or its person's word (32), by the `i16` names PR I-4 gives (the
/// `ObjectId`, `bool` and enum ones would type their uses differently), else by number.
fn neighbor_cell(handle: &str, scope: u8, index: i16) -> String {
    let name = match (scope, index) {
        (24, 2) => Some("age"),
        (24, 5) => Some("friend_count"),
        (24, 6) => Some("family_house"),
        (24, 9) => Some("family_friend_count"),
        (32, 0) => Some("posture"),
        (32, 21) => Some("outfit_variant"),
        (32, 22) => Some("hand_left"),
        (32, 23) => Some("hand_right"),
        (32, 34) => Some("pets_outside"),
        (32, 56) => Some("job_type"),
        (32, 57) => Some("job_level"),
        (32, 60) => Some("skin_tone"),
        (32, 61) => Some("family"),
        (32, 67) => Some("home_house"),
        (32, 77) => Some("date_partner"),
        (32, FAME) => Some("fame"),
        _ => None,
    };
    match name {
        Some(name) => format!("{handle}.neighbor.{name}"),
        None if scope == 24 => format!("{handle}.neighbor.field[{index}]"),
        None => format!("{handle}.neighbor.person[{index}]"),
    }
}

/// Every `raw { }` block whose statements v2 all spells as builtins (what lint
/// `manual_raw_has_builtin` asks for), as those statements, one rewrite per block:
/// - `scope(27, N) := v` and `temp[K] := scope(27, N)`, for `N` and `K` in `0..=7` and `v`
///   a number or `temp[K]`: the stack object's sprite flag `temp[N]`, as
///   `stack_obj.sprite_flags[temp[N]]`;
/// - `remove_object(T)` / `remove_object(T, flags: F)` with `T` the frame's object (`0`,
///   `me`, `self`) or the stack object (`1`, `stack_obj`), as `me.remove(..)` or
///   `stack_obj.remove(..)`, with `no_yield: true` / `skip_resets: true` for flags 1 and 2
///   (`flags: F` for any other bit);
/// - `clear_motive_changes()` with an optional `pad(I: 0xNN, ..)`, as
///   `clear_motive_changes(padI: 0xNN, ..)`;
/// - `temp[K] := scope(24, N)` (`N` in `0..=9`) and `temp[K] := scope(32, N)`, the stack
///   object's neighborhood record ([`neighbor_cell`]);
/// - `play_sound(S [, stack_obj | true | false]) pad(I: 0xNN, ..)` with a literal sound and
///   no pad of bytes 0, 1 or 4, as `play_sound(S, stack_obj | false, padI: 0xNN, ..)`;
/// - a store to or from a frame word `local[N]` ([`raw_local_line`]), which the locals pass
///   left raw in a tree it blamed as a whole.
///
/// The lifter writes these itself only in trees that keep the wave 2 and 3 idioms; the
/// caller keeps a rewrite only if the file builds the same bytes. Each rewrite comes with
/// the raw statements it takes away.
fn raw_builtin_spellings(text: &str, guids: &BTreeMap<u32, String>) -> Vec<(Rewrite, usize)> {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();
    for t in &tokens {
        let K::RawBlock(body) = &t.kind else {
            continue;
        };
        let Some(start) = offsets.of(t) else {
            continue;
        };
        let Some(brace) = text[start..].find('{').map(|b| start + b) else {
            continue;
        };
        let end = brace + 1 + body.len() + 1;
        if text.get(brace + 1..end - 1) != Some(body.as_str())
            || text.get(end - 1..end) != Some("}")
            || !text[start..brace].trim_end().ends_with("raw")
        {
            continue;
        }
        let Some(stmts) = raw_builtin_body(body, guids) else {
            continue;
        };
        let line_start = text[..start].rfind('\n').map_or(0, |n| n + 1);
        let indent = &text[line_start..start];
        if !indent.chars().all(|c| c == ' ') {
            continue;
        }
        let rewrite = Rewrite {
            range: start..end,
            text: stmts.join(&format!("\n{indent}")),
        };
        out.push((rewrite, stmts.len()));
    }
    out
}

/// `rewrites` without the second and later copies of an edit (the `keep_layout` pin two
/// blocks of one tree both bring).
fn unique_rewrites(rewrites: Vec<(Rewrite, usize)>) -> Vec<(Rewrite, usize)> {
    let mut out: Vec<(Rewrite, usize)> = Vec::new();
    for (w, n) in rewrites {
        if !out
            .iter()
            .any(|(o, _)| o.range == w.range && o.text == w.text)
        {
            out.push((w, n));
        }
    }
    out
}

/// The edit adding `keep_layout` to the `#[bhav(..)]` header of the tree that byte `pos` of
/// `text` is in (the last header line before it), or `None` when that tree has no such
/// one-line header or keeps its layout already.
fn keep_layout_pin(text: &str, pos: usize) -> Option<Rewrite> {
    let mut end = pos;
    loop {
        let start = text[..end].rfind('\n').map_or(0, |n| n + 1);
        let line = &text[start..end];
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[id(") {
            return None;
        }
        if trimmed.starts_with("#[bhav(") {
            let body = line.trim_end();
            if unquoted(body).contains("keep_layout") || !body.ends_with(")]") {
                return None;
            }
            let at = start + body.len() - 2;
            return Some(Rewrite {
                range: at..at,
                text: ", keep_layout".to_owned(),
            });
        }
        if start == 0 {
            return None;
        }
        end = start - 1;
    }
}

/// `line` without its string literals (a `label = ".."` may hold any text), each replaced
/// by `""`.
fn unquoted(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '"' {
            while let Some(q) = chars.next() {
                match q {
                    '\\' => {
                        chars.next();
                    }
                    '"' => {
                        out.push('"');
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// The id of the tree whose header (`#[bhav(id = N, ..)]` or `#[id(N)]`) is the last one
/// before byte `pos` of `text`.
fn tree_id_before(text: &str, pos: usize) -> Option<u16> {
    text[..pos].lines().rev().find_map(|l| {
        let rest = l.trim_start();
        let rest = rest
            .strip_prefix("#[bhav(id = ")
            .or_else(|| rest.strip_prefix("#[id("))?;
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..digits].parse().ok()
    })
}

/// The v2 statement of one raw `.air` line naming a frame word `local[N]`, as lint
/// `manual_raw_has_builtin` spells it (#515): `DST OP SRC`, single spaces apart, where DST is
/// `local[N]` (N `0..=255`), `temp[0..=7]`, `param[N]` or `stack_obj`, SRC is one of those or
/// a literal, and OP is `:=` (v2 `=`), a compound assignment, `flag_set` or `flag_clear`; or
/// `set_to_next(..)` into `local[N]` ([`set_to_next_local`]). A line naming no `local[N]` is
/// left to the other spellings. Only a candidate: the caller
/// keeps it when the object builds the same bytes.
fn raw_local_line(stmt: &str, guids: &BTreeMap<u32, String>) -> Option<String> {
    let index = |cell: &str, base: &str| -> Option<u16> {
        cell.strip_prefix(base)?
            .strip_prefix('[')?
            .strip_suffix(']')?
            .parse()
            .ok()
    };
    let local = |c: &str| index(c, "local").is_some_and(|n| n <= 255);
    let cell = |c: &str| {
        local(c)
            || index(c, "temp").is_some_and(|n| n <= 7)
            || index(c, "param").is_some()
            || c == "stack_obj"
    };
    // A decimal or `0x` literal in `-32768..=32767`.
    let literal = |c: &str| {
        let (neg, digits) = c.strip_prefix('-').map_or((false, c), |d| (true, d));
        let n = match digits.strip_prefix("0x") {
            Some(hex) if hex.chars().all(|ch| ch.is_ascii_hexdigit()) => {
                i64::from_str_radix(hex, 16).ok()
            }
            Some(_) => None,
            None if digits.chars().all(|ch| ch.is_ascii_digit()) => digits.parse::<i64>().ok(),
            None => None,
        };
        n.is_some_and(|n| (-32768..=32767).contains(&if neg { -n } else { n }))
    };
    if let Some(call) = stmt.strip_prefix("set_to_next") {
        return set_to_next_local(call, local, guids);
    }
    let mut parts = stmt.split(' ');
    let (Some(dst), Some(op), Some(src), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if !(local(dst) || local(src)) || !cell(dst) || !(cell(src) || literal(src)) {
        return None;
    }
    match op {
        ":=" => Some(format!("{dst} = {src};")),
        "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" => Some(format!("{dst} {op} {src};")),
        "flag_set" => Some(format!("{dst}.set_bit({src});")),
        "flag_clear" => Some(format!("{dst}.clear_bit({src});")),
        _ => None,
    }
}

/// `set_to_next(MODE, ..)` (the text after the name) into a frame word, as lint
/// `manual_raw_has_builtin` spells it: MODE a mode name or a literal in `0..=12` but 9 (which
/// takes `local:`), then a `guid:` (or positional) literal GUID and one `dest:` / `into:`
/// that `local` accepts; `.air`'s `into:` is v2's `dest:`. As the lifter writes the step
/// itself: a mode literal by its name, and a GUID by its `guids` constant (`None` when a
/// GUID-sized one has none, which lint `magic_guid_literal` would ask for). `None` for
/// anything else.
fn set_to_next_local(
    call: &str,
    local: impl Fn(&str) -> bool,
    guids: &BTreeMap<u32, String>,
) -> Option<String> {
    const MODES: &[(&str, u8)] = &[
        ("all", 0),
        ("person", 1),
        ("non_person", 2),
        ("part", 3),
        ("tile", 3),
        ("guid", 4),
        ("neighbor", 5),
        ("category", 6),
        ("neighbor_guid", 7),
        ("on_tile", 8),
        ("career", 10),
        ("family", 12),
    ];
    let guid = |v: &str| -> Option<String> {
        let g = match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => v.parse::<u32>().ok()?,
        };
        match guids.get(&g) {
            Some(name) => Some(name.clone()),
            None if g > 0xFFFF => None,
            None => Some(v.to_owned()),
        }
    };
    let inner = call.trim().strip_prefix('(')?.strip_suffix(')')?;
    let args: Vec<&str> = inner.split(',').map(str::trim).collect();
    let (mode, opts) = args.split_first()?;
    let mode_num = MODES
        .iter()
        .find(|(w, _)| w == mode)
        .map(|(_, n)| *n)
        .or_else(|| mode.parse::<u8>().ok().filter(|n| *n <= 12 && *n != 9))?;
    let mut guid_val: Option<String> = None;
    let mut dest_var: Option<String> = None;
    for o in opts {
        match o.split_once(':').map(|(k, v)| (k.trim(), v.trim())) {
            Some(("guid", v)) if guid_val.is_none() => guid_val = Some(guid(v)?),
            Some(("dest" | "into", v)) if dest_var.is_none() && local(v) => {
                dest_var = Some(v.to_owned());
            }
            None if guid_val.is_none() => guid_val = Some(guid(o)?),
            _ => return None,
        }
    }
    let dest = dest_var?;
    let mut chain = match mode_num {
        0 => "SetToNext::all()".to_owned(),
        1 => "SetToNext::person()".to_owned(),
        2 => "SetToNext::non_person()".to_owned(),
        3 => "SetToNext::part()".to_owned(),
        4 => format!(
            "SetToNext::guid({})",
            guid_val.take().unwrap_or_else(|| "0".to_owned())
        ),
        5 => "SetToNext::neighbor()".to_owned(),
        6 => "SetToNext::category()".to_owned(),
        7 => format!(
            "SetToNext::neighbor_guid({})",
            guid_val.take().unwrap_or_else(|| "0".to_owned())
        ),
        8 => "SetToNext::on_tile()".to_owned(),
        10 => "SetToNext::career()".to_owned(),
        11 => "SetToNext::mode(11)".to_owned(),
        12 => "SetToNext::family()".to_owned(),
        _ => return None,
    };
    if let Some(g) = guid_val {
        chain.push_str(&format!(".guid({g})"));
    }
    Some(format!("{chain}.step(&mut {dest});"))
}

/// `text` with the declaration of each `guids` constant that no other line (nor any of
/// `pending`, text a later step may write) names cleared to a blank line, which keeps the
/// line numbers.
fn clear_unused_guid_consts(
    text: &str,
    guids: &BTreeMap<u32, String>,
    pending: &[String],
) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    for name in guids.values() {
        let decl = format!("const {name} = ");
        let is_decl = |l: &str| l.trim_start().starts_with(&decl);
        let used = lines
            .iter()
            .any(|l| !is_decl(l) && l.contains(name.as_str()))
            || pending.iter().any(|p| p.contains(name.as_str()));
        if !used && let Some(l) = lines.iter_mut().find(|l| is_decl(l)) {
            *l = "";
        }
    }
    lines.join("\n")
}

/// The v2 statements of a `raw { }` body that holds only what [`raw_builtin_spellings`]
/// spells, or `None`.
fn raw_builtin_body(body: &str, guids: &BTreeMap<u32, String>) -> Option<Vec<String>> {
    if body.contains(['#', '"', '{', '}', '@']) || body.contains("//") || body.contains("->") {
        return None;
    }
    let number = |v: &str| {
        let v = v.trim();
        let digits = v.strip_prefix('-').unwrap_or(v);
        let ok = match digits.strip_prefix("0x") {
            Some(hex) => !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()),
            None => !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()),
        };
        ok.then(|| v.to_owned())
    };
    let small = |v: &str| v.trim().parse::<u8>().ok().filter(|n| *n <= 7);
    let temp = |v: &str| {
        let i = v
            .trim()
            .strip_prefix("temp")?
            .trim_start()
            .strip_prefix('[')?;
        small(i.strip_suffix(']')?)
    };
    let scope = |v: &str| -> Option<(u8, i16)> {
        let inner = v
            .trim()
            .strip_prefix("scope")?
            .trim_start()
            .strip_prefix('(')?;
        let (scope, n) = inner.strip_suffix(')')?.split_once(',')?;
        Some((scope.trim().parse().ok()?, n.trim().parse().ok()?))
    };
    let sprite = |v: &str| match scope(v)? {
        (27, n) => small(&n.to_string()),
        _ => None,
    };
    // The read-only neighborhood record cells.
    let neighbor = |v: &str| match scope(v)? {
        (24, n @ 0..=9) => Some(neighbor_cell("stack_obj", 24, n)),
        (32, n @ 0..=255) => Some(neighbor_cell("stack_obj", 32, n)),
        _ => None,
    };
    let mut out = Vec::new();
    for stmt in body.split(';') {
        let stmt = stmt.trim();
        if stmt.is_empty() {
            continue;
        }
        let spelled = if let Some(local) = raw_local_line(stmt, guids) {
            local
        } else if let Some((dst, src)) = stmt.split_once(":=") {
            if let Some(n) = sprite(dst) {
                let value = match temp(src) {
                    Some(k) => format!("temp[{k}]"),
                    None => number(src)?,
                };
                format!("stack_obj.sprite_flags[temp[{n}]] = {value};")
            } else {
                let k = temp(dst)?;
                let cell = match sprite(src) {
                    Some(n) => format!("stack_obj.sprite_flags[temp[{n}]]"),
                    None => neighbor(src)?,
                };
                format!("temp[{k}] = {cell};")
            }
        } else if let Some(rest) = stmt.strip_prefix("play_sound") {
            // `play_sound(N [, stack_obj | true | false]) pad(I: 0xNN, ..)`: the bytes past
            // the sound and the flags (0, 1 and 4) as `.pad(I, 0xNN)`. Unpadded, v2 would
            // rather name a declared sound, which the lifter does in place.
            let (args, pad) = rest.trim().strip_prefix('(')?.split_once(')')?;
            let mut args = args.split(',').map(str::trim);
            let sound = args.next()?.parse::<u16>().ok()?;
            let target = match args.next() {
                None | Some("false") => "false",
                Some("true" | "stack_obj") => "stack_obj",
                Some(_) => return None,
            };
            if args.next().is_some() {
                return None;
            }
            let bytes = pad
                .trim()
                .strip_prefix("pad")?
                .trim_start()
                .strip_prefix('(')?
                .strip_suffix(')')?;
            let mut pads = String::new();
            for b in bytes.split(',') {
                let (i, v) = b.split_once(':')?;
                let i = i
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .filter(|i| !matches!(i, 0 | 1 | 4))?;
                pads.push_str(&format!(".pad({i}, {})", number(v)?));
            }
            format!("PlaySound::new({sound}).on({target}){pads}.play();")
        } else if let Some(rest) = stmt.strip_prefix("remove_object") {
            let inner = rest.trim().strip_prefix('(')?.strip_suffix(')')?;
            let mut args = inner.split(',').map(str::trim);
            let target = match args.next()? {
                "0" | "me" | "self" => "me",
                "1" | "stack_obj" => "stack_obj",
                _ => return None,
            };
            let mut flags = 0u8;
            for a in args {
                let (k, v) = a.split_once(':')?;
                match (k.trim(), v.trim()) {
                    ("flags", v) => flags |= v.parse::<u8>().ok()?,
                    ("no_yield", "true") => flags |= 1,
                    ("skip_resets", "true") => flags |= 2,
                    ("no_yield" | "skip_resets", "false") => {}
                    _ => return None,
                }
            }
            if flags == 0 {
                format!("{target}.remove();")
            } else {
                format!("{target}.remove({flags});")
            }
        } else {
            let rest = stmt.strip_prefix("clear_motive_changes")?;
            let rest = rest.trim().strip_prefix("()")?.trim();
            if rest.is_empty() {
                "clear_motive_changes();".to_owned()
            } else {
                let bytes = rest
                    .strip_prefix("pad")?
                    .trim_start()
                    .strip_prefix('(')?
                    .strip_suffix(')')?;
                let mut arr = CLEAR_MOTIVE_CHANGES;
                for b in bytes.split(',') {
                    let (i, v) = b.split_once(':')?;
                    let i = usize::from(i.trim().parse::<u8>().ok().filter(|i| *i < 8)?);
                    let num = number(v)?;
                    let val = match num.strip_prefix("0x") {
                        Some(hex) => u8::from_str_radix(hex, 16).ok()?,
                        None => num.parse::<u8>().ok()?,
                    };
                    arr[i] = val;
                }
                if arr != CLEAR_MOTIVE_CHANGES {
                    let items: Vec<String> = arr
                        .iter()
                        .map(|&b| {
                            if b == 0 {
                                "0".to_owned()
                            } else {
                                format!("{b:#04x}")
                            }
                        })
                        .collect();
                    format!("clear_motive_changes([{}]);", items.join(", "))
                } else {
                    "clear_motive_changes();".to_owned()
                }
            }
        };
        out.push(spelled);
    }
    (!out.is_empty()).then_some(out)
}

/// The `std::globals` trees declared `#[ret(temp = 0)] .. -> Option<T>`, by name, and the
/// name an `if let` binds their value to. A unit test keeps the list in step with `std`.
const OPTION_CALLS: [(&str, &str); 2] = [
    ("take_elapsed_periods", "periods"),
    ("find_companion", "companion"),
];

/// The ID of the tree whose header (`#[bhav(id = N, ..)]` or `#[id(N)]`) is the last one
/// at or before byte `at` of lifted `text`.
fn tree_id_at(text: &str, at: usize) -> Option<u16> {
    text[..at.min(text.len())].lines().rev().find_map(|l| {
        let l = l.trim_start();
        let rest = l
            .strip_prefix("#[bhav(id = ")
            .or_else(|| l.strip_prefix("#[id("))?;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    })
}

/// Every `if globals::f(..) {` whose callee leaves its value in `temp[0]` when it returns
/// true ([`OPTION_CALLS`]) and whose then block reads that value, as `if let Some(v) =
/// globals::f(..) {` with the reads written `v`; and every `if !globals::f(..) { .. }`
/// with no `else` whose following statements read it, as `let Some(v) = globals::f(..)
/// else { .. };`. One group of rewrites per statement.
/// - The reads are those before anything could change `temp[0]`: from the block's start
///   (the statement's end) to the block's end, the first call (any `(` after a name), the
///   first `raw { }` or the first write of a temp.
/// - A file that already spells the binding's name keeps the `if` as written. `raw { }`
///   bodies are one token.
fn if_let_spellings(text: &str) -> Vec<Vec<Rewrite>> {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let Some(braces) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    let spelled = |w: &str| {
        tokens
            .iter()
            .any(|t| matches!(&t.kind, K::Ident(s) if s == w))
    };
    // The rewrites of the `temp[0]` reads from token `k` on, up to the first change of a
    // temp (an assignment, `flag_set` / `flag_clear`, a method, `&` or `mut`), call or raw
    // block, or the `}` that closes the block `k` is in.
    let reads = |mut k: usize, name: &str| -> Vec<Rewrite> {
        let mut out = Vec::new();
        let mut depth = 0usize;
        while let Some(t) = kind(k) {
            match t {
                K::LBrace => depth += 1,
                K::RBrace if depth == 0 => break,
                K::RBrace => depth -= 1,
                K::RawBlock(_) => break,
                K::Ident(_) if kind(k + 1) == Some(&K::LParen) => break,
                _ => {}
            }
            let is_temp = ident(k, "temp")
                && kind(k + 1) == Some(&K::LBracket)
                && matches!(kind(k + 2), Some(K::Int(_)))
                && kind(k + 3) == Some(&K::RBracket);
            if !is_temp {
                k += 1;
                continue;
            }
            let written = matches!(
                kind(k + 4),
                Some(
                    K::Assign
                        | K::PlusEq
                        | K::MinusEq
                        | K::StarEq
                        | K::SlashEq
                        | K::PercentEq
                        | K::AmpEq
                        | K::PipeEq
                        | K::CaretEq
                )
            )
                // A method (`temp[0].set(F)`, `temp[0].set_bit(3)`) may write the cell.
                || kind(k + 4) == Some(&K::Dot)
                || (k > 0 && (kind(k - 1) == Some(&K::Amp) || ident(k - 1, "mut")));
            if written {
                break;
            }
            if kind(k + 2) == Some(&K::Int(0))
                && let (Some(a), Some(b)) =
                    (offsets.of(&tokens[k]), token_end(&offsets, &tokens[k + 3]))
            {
                out.push(Rewrite {
                    range: a..b,
                    text: name.to_owned(),
                });
            }
            k += 4;
        }
        out
    };
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if !ident(i, "if") {
            continue;
        }
        // `if [!] globals :: f (`
        let negated = kind(i + 1) == Some(&K::Bang);
        let g = i + 1 + usize::from(negated);
        if !ident(g, "globals") || kind(g + 1) != Some(&K::ColonColon) {
            continue;
        }
        let Some(K::Ident(callee)) = kind(g + 2) else {
            continue;
        };
        let Some(&(_, name)) = OPTION_CALLS.iter().find(|(f, _)| f == callee) else {
            continue;
        };
        if kind(g + 3) != Some(&K::LParen) || spelled(name) {
            continue;
        }
        let mut depth = 0usize;
        let mut k = g + 3;
        let close = loop {
            match kind(k) {
                Some(K::LParen) => depth += 1,
                Some(K::RParen) => {
                    depth -= 1;
                    if depth == 0 {
                        break Some(k);
                    }
                }
                Some(K::LBrace | K::RBrace | K::Semicolon) | None => break None,
                _ => {}
            }
            k += 1;
        };
        let Some(open) = close.map(|c| c + 1) else {
            continue;
        };
        let (Some(K::LBrace), Some(&end)) = (kind(open), braces.get(&open)) else {
            continue;
        };
        let (Some(at), Some(callee_at)) = (offsets.of(&tokens[i]), offsets.of(&tokens[g])) else {
            continue;
        };
        let mut group = Vec::new();
        if negated {
            let (Some(open_at), Some(end_at)) =
                (offsets.of(&tokens[open]), offsets.of(&tokens[end]))
            else {
                continue;
            };
            if ident(end + 1, "else") {
                continue;
            }
            group.push(Rewrite {
                range: at..callee_at,
                text: format!("let Some({name}) = "),
            });
            group.push(Rewrite {
                range: open_at..open_at,
                text: "else ".to_owned(),
            });
            group.push(Rewrite {
                range: end_at..end_at + 1,
                text: "};".to_owned(),
            });
            // The `else` block must leave: the build refuses one that falls through.
            group.extend(reads(end + 1, name));
        } else {
            group.push(Rewrite {
                range: callee_at..callee_at,
                text: format!("let Some({name}) = "),
            });
            group.extend(reads(open + 1, name));
        }
        if group.iter().any(|r| r.text == name) {
            out.push(group);
        }
    }
    out
}

/// The cells and flag operations that read better by name, as rewrites:
/// - `h.motive[Motive::Hunger]` as `h.motive.hunger`;
/// - `h.person[10]` (a skill word) as `h.skill.cooking`;
/// - `h.data[51]` as `h.light`;
/// - `place.set_bit(Type::Flag);` as `place.set(Type::Flag);` (`.clear_bit` as `.clear`);
/// - `place.has_bit(Type::Flag)` as `place.contains(Type::Flag)`, and `!(..)` around it as
///   `!place.contains(..)`.
///
/// `h` and `place` are a path of names (`self.flags`, `sim.wall_placement`), not an indexed
/// cell; the flag is a typed constant (`Type::Name`, upper-case, no BCON table of
/// `tables`), never a bit number. Code tokens only: `raw { }` bodies are one token. Each
/// flag rewrite comes with its place's text, each cell rewrite with `None`.
fn cell_spellings(text: &str, tables: &BTreeSet<&str>) -> Vec<(Option<String>, Rewrite)> {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    let span = |a: usize, b: usize| -> Option<std::ops::Range<usize>> {
        Some(offsets.of(tokens.get(a)?)?..token_end(&offsets, tokens.get(b)?)?)
    };
    // `name(.name)*` from `i` (a root: no `.` before it), and the index past it.
    let place = |i: usize| -> Option<usize> {
        if !matches!(kind(i), Some(K::Ident(_))) || (i > 0 && tokens[i - 1].kind == K::Dot) {
            return None;
        }
        let mut k = i + 1;
        while kind(k) == Some(&K::Dot) && matches!(kind(k + 1), Some(K::Ident(_))) {
            k += 2;
        }
        Some(k)
    };
    // A typed constant `Type::Name(::Name)*` from `i`, and the index past it.
    let flag = |i: usize| -> Option<usize> {
        let Some(K::Ident(ty)) = kind(i) else {
            return None;
        };
        if !ty.starts_with(|c: char| c.is_ascii_uppercase()) || tables.contains(ty.as_str()) {
            return None;
        }
        let mut k = i + 1;
        while kind(k) == Some(&K::ColonColon) && matches!(kind(k + 1), Some(K::Ident(_))) {
            k += 2;
        }
        (k > i + 1).then_some(k)
    };
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        let Some(p) = place(i) else {
            continue;
        };
        // `h.motive[Motive::Name]`.
        if p == i + 3
            && ident(i + 2, "motive")
            && kind(p) == Some(&K::LBracket)
            && ident(p + 1, "Motive")
            && kind(p + 2) == Some(&K::ColonColon)
            && kind(p + 4) == Some(&K::RBracket)
            && let Some(K::Ident(name)) = kind(p + 3)
            && let name = name.to_ascii_lowercase()
            && crate::parser::motive_by_name(&name).is_some()
            && let Some(range) = span(p, p + 4)
        {
            out.push((
                None,
                Rewrite {
                    range,
                    text: format!(".{name}"),
                },
            ));
            continue;
        }
        // `h.person[N]` on a skill word.
        if p == i + 3
            && ident(i + 2, "person")
            && kind(p) == Some(&K::LBracket)
            && kind(p + 2) == Some(&K::RBracket)
            && let Some(K::Int(n)) = kind(p + 1)
            && let Some((_, skill)) = SKILL_WORDS.iter().find(|(w, _)| w == n)
            && let Some(range) = span(i + 2, p + 2)
        {
            out.push((
                None,
                Rewrite {
                    range,
                    text: format!("skill.{skill}"),
                },
            ));
            continue;
        }
        // `h.data[51]`: the light the object gives (`self.light`), a word lint
        // `untyped_engine_field` may not name yet.
        if p == i + 3
            && ident(i + 2, "data")
            && kind(p) == Some(&K::LBracket)
            && kind(p + 1) == Some(&K::Int(51))
            && kind(p + 2) == Some(&K::RBracket)
            && let Some(range) = span(i + 2, p + 2)
        {
            out.push((
                None,
                Rewrite {
                    range,
                    text: "light".to_owned(),
                },
            ));
            continue;
        }
        // `place.set_bit(Type::Flag);` / `.clear_bit(Type::Flag);` / `.has_bit(Type::Flag)`
        // (`place(i)` already consumed `.set_bit`/`.clear_bit`/`.has_bit` as its final segment).
        if p < i + 3 || kind(p - 2) != Some(&K::Dot) || kind(p) != Some(&K::LParen) {
            continue;
        }
        let Some(K::Ident(op)) = kind(p - 1) else {
            continue;
        };
        let Some(q) = flag(p + 1) else {
            continue;
        };
        if kind(q) != Some(&K::RParen) {
            continue;
        }
        let (Some(place_at), Some(flag_at)) = (span(i, p - 3), span(p + 1, q - 1)) else {
            continue;
        };
        let (place_text, flag_text) = (&text[place_at], &text[flag_at]);
        match op.as_str() {
            // A statement of its own: after `{`, `}`, `;` or a `raw { }` block.
            "set_bit" | "clear_bit"
                if i > 0
                    && matches!(
                        tokens[i - 1].kind,
                        K::LBrace | K::RBrace | K::Semicolon | K::RawBlock(_)
                    )
                    && kind(q + 1) == Some(&K::Semicolon) =>
            {
                let method = if op == "set_bit" { "set" } else { "clear" };
                if let Some(range) = span(i, q + 1) {
                    out.push((
                        Some(place_text.to_owned()),
                        Rewrite {
                            range,
                            text: format!("{place_text}.{method}({flag_text});"),
                        },
                    ));
                }
            }
            "has_bit"
                if matches!(
                    kind(q + 1),
                    Some(K::RParen | K::LBrace | K::AndAnd | K::OrOr | K::Semicolon | K::Comma)
                ) =>
            {
                let call = format!("{place_text}.contains({flag_text})");
                let negated = i >= 2
                    && tokens[i - 1].kind == K::LParen
                    && tokens[i - 2].kind == K::Bang
                    && kind(q + 1) == Some(&K::RParen);
                if negated {
                    if let Some(range) = span(i - 2, q + 1) {
                        out.push((
                            Some(place_text.to_owned()),
                            Rewrite {
                                range,
                                text: format!("!{call}"),
                            },
                        ));
                    }
                    continue;
                }
                // Where a boolean expression may stand (including `!place.has_bit(F)`).
                let operand = i > 0
                    && match &tokens[i - 1].kind {
                        K::LParen
                        | K::Bang
                        | K::AndAnd
                        | K::OrOr
                        | K::Assign
                        | K::Comma
                        | K::LBrace
                        | K::RBrace
                        | K::Semicolon
                        | K::FatArrow => true,
                        K::Ident(w) => matches!(w.as_str(), "if" | "while" | "return"),
                        _ => false,
                    };
                if operand && let Some(range) = span(i, q) {
                    out.push((Some(place_text.to_owned()), Rewrite { range, text: call }));
                }
            }
            _ => {}
        }
    }
    out
}

/// One function's rewrites for a frame pass ([`unpinned_locals`], [`named_params`]): the
/// tree it is and the lines it spans.
#[derive(Clone)]
struct FrameGroup {
    tree: u16,
    lines: std::ops::RangeInclusive<usize>,
    rewrites: Vec<Rewrite>,
}

/// Each function's `#[slot(N)] let ..` declarations with the attribute dropped, one group
/// per function. A function whose `raw { }` code addresses a frame word by number
/// (`local[`) keeps them: that code and the declaration share the word.
///
/// A `#[slot(N)] let x: T;` local that may be read before definite initialization stays
/// pinned so raw frame-slot reads remain legal under strict definite-initialization.
fn unpinned_locals(text: &str) -> Vec<FrameGroup> {
    use crate::v2::ast::{ObjectMember, V2Item, V2Stmt};
    use crate::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let Some(close) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    // Collect spans (line, col) of `#[slot(N)] let x: T;` declarations that require ` = 0`
    // when unpinned because `x` may be read before definite initialization.
    let mut needs_zero_init: BTreeSet<(usize, usize)> = BTreeSet::new();
    if let Ok(ast) = crate::v2::parser::parse_v2_file(text) {
        let mut enums: BTreeMap<String, Option<Vec<String>>> = BTreeMap::new();
        let mut user_fns: BTreeSet<String> = BTreeSet::new();
        for item in &ast.items {
            match item {
                V2Item::Enum(e) => {
                    enums.insert(
                        e.name.clone(),
                        Some(e.variants.iter().map(|v| v.name.clone()).collect()),
                    );
                }
                V2Item::Fn(f) => {
                    user_fns.insert(f.name.clone());
                }
                V2Item::Object(o) => {
                    for m in &o.members {
                        match m {
                            ObjectMember::Enum(e) => {
                                enums.insert(
                                    e.name.clone(),
                                    Some(e.variants.iter().map(|v| v.name.clone()).collect()),
                                );
                            }
                            ObjectMember::Fn(f) => {
                                user_fns.insert(f.name.clone());
                            }
                            ObjectMember::Tree(t) => {
                                user_fns.insert(t.ident.clone());
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        fn body_has_raw_edges(stmts: &[V2Stmt]) -> bool {
            stmts.iter().any(|s| match s {
                V2Stmt::RawAir { code, .. } => code.contains("->"),
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                }
                | V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                } => body_has_raw_edges(then_body) || body_has_raw_edges(else_body),
                V2Stmt::Match { arms, .. } => arms.iter().any(|a| body_has_raw_edges(&a.body)),
                V2Stmt::While { body, .. }
                | V2Stmt::Block { body, .. }
                | V2Stmt::WithLock { body, .. }
                | V2Stmt::Defer { body, .. } => body_has_raw_edges(body),
                V2Stmt::ForEach {
                    body, else_body, ..
                } => {
                    body_has_raw_edges(body) || else_body.as_deref().is_some_and(body_has_raw_edges)
                }
                V2Stmt::LetSome { else_body, .. } => body_has_raw_edges(else_body),
                _ => false,
            })
        }
        fn scan_body(
            stmts: &[V2Stmt],
            enums: &BTreeMap<String, Option<Vec<String>>>,
            user_fns: &BTreeSet<String>,
            raw_edges: bool,
            out: &mut BTreeSet<(usize, usize)>,
        ) {
            for (i, s) in stmts.iter().enumerate() {
                if let V2Stmt::LetUninit {
                    span,
                    name,
                    slot: Some(_),
                    ..
                } = s
                    && crate::v2::lint::first_unassigned_read(
                        &stmts[i + 1..],
                        name,
                        &|f| user_fns.contains(f),
                        raw_edges,
                        enums,
                    )
                    .is_some()
                {
                    out.insert((span.line, span.column));
                }
                match s {
                    V2Stmt::If {
                        then_body,
                        else_body,
                        ..
                    }
                    | V2Stmt::IfLetSome {
                        then_body,
                        else_body,
                        ..
                    } => {
                        scan_body(then_body, enums, user_fns, raw_edges, out);
                        scan_body(else_body, enums, user_fns, raw_edges, out);
                    }
                    V2Stmt::Match { arms, .. } => {
                        for a in arms {
                            scan_body(&a.body, enums, user_fns, raw_edges, out);
                        }
                    }
                    V2Stmt::While { body, .. }
                    | V2Stmt::Block { body, .. }
                    | V2Stmt::WithLock { body, .. }
                    | V2Stmt::Defer { body, .. } => {
                        scan_body(body, enums, user_fns, raw_edges, out);
                    }
                    V2Stmt::ForEach {
                        body, else_body, ..
                    } => {
                        scan_body(body, enums, user_fns, raw_edges, out);
                        if let Some(eb) = else_body {
                            scan_body(eb, enums, user_fns, raw_edges, out);
                        }
                    }
                    V2Stmt::LetSome { else_body, .. } => {
                        scan_body(else_body, enums, user_fns, raw_edges, out);
                    }
                    _ => {}
                }
            }
        }
        for item in &ast.items {
            if let V2Item::Object(o) = item {
                for m in &o.members {
                    match m {
                        ObjectMember::Tree(t) => {
                            let re = body_has_raw_edges(&t.body);
                            scan_body(&t.body, &enums, &user_fns, re, &mut needs_zero_init);
                        }
                        ObjectMember::ImplObject(imp) => {
                            for h in &imp.hooks {
                                let re = body_has_raw_edges(&h.body);
                                scan_body(&h.body, &enums, &user_fns, re, &mut needs_zero_init);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    let mut open = Vec::new();
    let mut groups: BTreeMap<usize, Vec<Rewrite>> = BTreeMap::new();
    for i in 0..tokens.len() {
        match tokens[i].kind {
            K::LBrace => open.push(i),
            K::RBrace => {
                open.pop();
            }
            K::HashBracket
                if ident(i + 1, "slot")
                    && kind(i + 2) == Some(&K::LParen)
                    && matches!(kind(i + 3), Some(K::Int(_)))
                    && kind(i + 4) == Some(&K::RParen)
                    && kind(i + 5) == Some(&K::RBracket)
                    && ident(i + 6, "let") =>
            {
                if let Some(&block) = open.last()
                    && let (Some(start), Some(end)) =
                        (offsets.of(&tokens[i]), offsets.of(&tokens[i + 6]))
                {
                    let let_tok = &tokens[i + 6];
                    if needs_zero_init.contains(&(let_tok.span.line, let_tok.span.column))
                        || needs_zero_init.contains(&(tokens[i].span.line, tokens[i].span.column))
                    {
                        // This pinned slot is read before definite assignment in the original
                        // BHAV (reading prior `frame_storage` or `Create Object` word 0): keep
                        // `#[slot(N)]` so definite-init allows the raw frame-slot read.
                        continue;
                    }
                    let list = groups.entry(block).or_default();
                    list.push(Rewrite {
                        range: start..end,
                        text: String::new(),
                    });
                }
            }
            _ => {}
        }
    }
    let trees = token_trees(&tokens);
    groups
        .into_iter()
        .filter_map(|(block, rewrites)| {
            let end = close[&block];
            let raw_reads = tokens[block..end]
                .iter()
                .any(|t| matches!(&t.kind, K::RawBlock(b) if b.contains("local[")));
            (!raw_reads).then_some(FrameGroup {
                tree: trees[block]?,
                lines: tokens[block].span.line..=tokens[end].span.line,
                rewrites,
            })
        })
        .collect()
}

/// Each tree function (`#[bhav(.., args = N, ..)] fn f()` or `fn f(sim: Sim)`) whose body
/// only reads its arguments by number (`param[k]`), with them named in its signature: `fn
/// f(sim: Sim, p0: i16, _p1: i16, p2: i16)`, each read written `pK`, one group per
/// function. These keep the numbers:
/// - a function that writes an argument (`param[k] = ..`, `&mut param[k]`) or animates
///   (the events may land in argument 0);
/// - one that names an argument other than as `param[k]` (a `param:` operand) or indexes
///   one by a value;
/// - one whose `raw { }` code names an argument in any form, animates, or runs a primitive
///   by its bytes;
/// - one the file calls (each caller would have to pass the arguments);
/// - one where a name is taken.
///
/// `sleep`/`idle` (and the `std::motives` loops, inlined, that sleep) count down in argument
/// 0 too; the build saves and restores it around them only when the tree reads it, so a
/// sleeping tree that does not read argument 0 keeps the numbers.
/// The calls that sleep in the caller's tree: the builtins, and the `std::motives` loops
/// (inlined at the call site).
const SLEEPING_CALLS: [&str; 5] = [
    "sleep",
    "idle",
    "restore_motive_tracked",
    "restore_two_motives_tracked",
    "repair_by_progress",
];

fn named_params(text: &str) -> Vec<FrameGroup> {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let Some(close) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    // Every word of the file's code, `raw { }` bodies included (they may name a binding).
    let mut words: BTreeSet<&str> = BTreeSet::new();
    for t in &tokens {
        match &t.kind {
            K::Ident(w) => {
                words.insert(w);
            }
            K::RawBlock(b) => {
                words.extend(b.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')));
            }
            _ => {}
        }
    }
    // The functions the file calls: each caller would have to pass the new arguments.
    let called: BTreeSet<&str> = (1..tokens.len())
        .filter_map(|k| match (&tokens[k - 1].kind, &tokens[k].kind, kind(k + 1)) {
            (prev, K::Ident(w), Some(K::LParen)) if !matches!(prev, K::Ident(f) if f == "fn") => {
                Some(w.as_str())
            }
            _ => None,
        })
        .collect();
    let trees = token_trees(&tokens);
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if !(ident(i, "fn")
            && matches!(kind(i + 1), Some(K::Ident(f)) if !called.contains(f.as_str())))
            || kind(i + 2) != Some(&K::LParen)
        {
            continue;
        }
        // The signature: optional `&self` / `&mut self`, then optional `me: Object` and/or
        // `sim: Sim` (with no positional `i16` parameters yet).
        let mut p = i + 3;
        let mut has_prior = false;
        if kind(p) == Some(&K::Amp) && ident(p + 1, "self") {
            p += 2;
            has_prior = true;
            if kind(p) == Some(&K::Comma) {
                p += 1;
            }
        } else if kind(p) == Some(&K::Amp) && ident(p + 1, "mut") && ident(p + 2, "self") {
            p += 3;
            has_prior = true;
            if kind(p) == Some(&K::Comma) {
                p += 1;
            }
        }
        for _ in 0..2 {
            if matches!(kind(p), Some(K::Ident(_)))
                && kind(p + 1) == Some(&K::Colon)
                && (ident(p + 2, "Sim") || ident(p + 2, "Object"))
            {
                p += 3;
                has_prior = true;
                if kind(p) == Some(&K::Comma) {
                    p += 1;
                }
            } else {
                break;
            }
        }
        if kind(p) != Some(&K::RParen) {
            continue;
        }
        let rparen = p;
        // Right after its `#[bhav(..)]` attribute, which gives the argument count.
        if i == 0 || tokens[i - 1].kind != K::RBracket {
            continue;
        }
        let Some(attr) = (0..i).rev().find(|&j| tokens[j].kind == K::HashBracket) else {
            continue;
        };
        if !ident(attr + 1, "bhav") {
            continue;
        }
        let Some(args) = (attr..i).find_map(|j| match (kind(j), kind(j + 1), kind(j + 2)) {
            (Some(K::Ident(w)), Some(K::Assign), Some(K::Int(n))) if w == "args" => Some(*n),
            _ => None,
        }) else {
            continue;
        };
        // The body, after any `-> T`.
        let Some(body) = (rparen + 1..tokens.len())
            .find(|&k| matches!(tokens[k].kind, K::LBrace | K::Semicolon | K::Eof))
            .filter(|&k| tokens[k].kind == K::LBrace)
        else {
            continue;
        };
        let end = close[&body];
        let mut reads: BTreeMap<i64, Vec<std::ops::Range<usize>>> = BTreeMap::new();
        let mut ok = true;
        let mut sleeps = false;
        for j in body..end {
            match &tokens[j].kind {
                // Sleep counts down in argument 0 (`.air`'s `idle`); the build restores it
                // only for a tree that reads it.
                K::RawBlock(b) if b.contains("idle(") => sleeps = true,
                K::Ident(w) if SLEEPING_CALLS.contains(&w.as_str()) => sleeps = true,
                // Raw code that names an argument in any form (`param[k]`, a `param:`
                // operand such as Old Relationship's destination, the `scope(9, k)` cell),
                // animates, or runs a primitive by its bytes may write one.
                K::RawBlock(b)
                    if ["param", "animate", "scope(9,", "op 0x"]
                        .iter()
                        .any(|w| b.contains(w)) =>
                {
                    ok = false
                }
                // Animation events land in argument 0 unless a local is named for them.
                K::Ident(w) if w == "animate" || w == "Anim" => ok = false,
                K::Ident(w) if w == "param" && tokens[j - 1].kind != K::Dot => {
                    let written = matches!(
                        kind(j + 4),
                        Some(
                            K::Assign
                                | K::PlusEq
                                | K::MinusEq
                                | K::StarEq
                                | K::SlashEq
                                | K::PercentEq
                                | K::AmpEq
                                | K::PipeEq
                                | K::CaretEq
                        )
                    ) || matches!(&tokens[j - 1].kind, K::Amp)
                        || matches!(&tokens[j - 1].kind, K::Ident(m) if m == "mut");
                    match (kind(j + 1), kind(j + 2), kind(j + 3)) {
                        (Some(K::LBracket), Some(K::Int(n)), Some(K::RBracket))
                            if !written && (0..args).contains(n) =>
                        {
                            match (offsets.of(&tokens[j]), token_end(&offsets, &tokens[j + 3])) {
                                (Some(a), Some(b)) => reads.entry(*n).or_default().push(a..b),
                                _ => ok = false,
                            }
                        }
                        _ => ok = false,
                    }
                }
                _ => {}
            }
        }
        let Some(&last) = reads.keys().next_back() else {
            continue;
        };
        if !ok || (sleeps && !reads.contains_key(&0)) {
            continue;
        }
        let names: Vec<String> = (0..=last)
            .map(|n| {
                if reads.contains_key(&n) {
                    format!("p{n}")
                } else {
                    format!("_p{n}")
                }
            })
            .collect();
        if (0..=last).any(|n| {
            words.contains(format!("p{n}").as_str()) || words.contains(format!("_p{n}").as_str())
        }) {
            continue;
        }
        let Some(at) = offsets.of(&tokens[rparen]) else {
            continue;
        };
        let list = names
            .iter()
            .map(|n| format!("{n}: i16"))
            .collect::<Vec<_>>()
            .join(", ");
        let Some(tree) = trees[body] else {
            continue;
        };
        let mut group = vec![Rewrite {
            range: at..at,
            text: if !has_prior {
                list
            } else {
                format!(", {list}")
            },
        }];
        for (n, ranges) in reads {
            group.extend(ranges.into_iter().map(|range| Rewrite {
                range,
                text: format!("p{n}"),
            }));
        }
        out.push(FrameGroup {
            tree,
            lines: tokens[i].span.line..=tokens[end].span.line,
            rewrites: group,
        });
    }
    out
}

/// One `if !(a op b) {` / `while !(a op b) {` test written `a flipped b`: the byte range
/// from `!` through `)`, its replacement, and the tree it is in.
#[derive(Clone)]
struct Flip {
    range: std::ops::Range<usize>,
    text: String,
    tree: u16,
}

/// The tree each token is in, read from tokens (a quoted label never counts). A tree is
/// the `fn`, `init`, `main`, `load`, `reset` or `cleanup` member right after a
/// `#[bhav(.., id = N, ..)]` or `#[id(N)]` attribute; any other member (an unpinned `fn`,
/// an interaction with its guard, a declaration) is in no tree. Members are an object's:
/// they sit one brace deep.
fn token_trees(tokens: &[crate::v2::lexer::Token]) -> Vec<Option<u16>> {
    use crate::v2::lexer::TokenKind as K;
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    // Braces and parentheses deep: object members sit at depth 1, and `impl Object { fn ... }`
    // lifecycle hooks sit at depth 2 inside `in_impl_object`.
    let (mut depth, mut parens) = (0usize, 0usize);
    let (mut entering_impl_object, mut in_impl_object) = (false, false);
    let (mut pending, mut tree) = (None, None);
    let mut trees = Vec::with_capacity(tokens.len());
    let mut k = 0;
    while k < tokens.len() {
        let member_level = parens == 0 && (depth == 1 || (depth == 2 && in_impl_object));
        match &tokens[k].kind {
            K::HashBracket => {
                // The attribute runs to its matching `]`.
                let mut end = k + 1;
                let mut nest = 0usize;
                while let Some(t) = kind(end) {
                    match t {
                        K::LBracket | K::HashBracket => nest += 1,
                        K::RBracket if nest == 0 => break,
                        K::RBracket => nest -= 1,
                        _ => {}
                    }
                    end += 1;
                }
                let attr = &tokens[k + 1..end.min(tokens.len())];
                let word = |j: usize, w: &str| matches!(attr.get(j).map(|t| &t.kind), Some(K::Ident(x)) if x == w);
                let int = |j: usize| match attr.get(j).map(|t| &t.kind) {
                    Some(K::Int(n)) => u16::try_from(*n).ok(),
                    _ => None,
                };
                // Only a member's own attribute counts (not a parameter's, nor one inside
                // an `extern mod`); one without an ID (`#[bhav]`) keeps the pending one.
                let id = if word(0, "bhav") {
                    (1..attr.len()).find_map(|j| {
                        (word(j, "id") && attr.get(j + 1).map(|t| &t.kind) == Some(&K::Assign))
                            .then(|| int(j + 2))
                            .flatten()
                    })
                } else if word(0, "id") {
                    int(2)
                } else {
                    None
                };
                if member_level && id.is_some() {
                    pending = id;
                }
                for _ in k..=end.min(tokens.len() - 1) {
                    trees.push(tree);
                }
                k = end + 1;
                continue;
            }
            K::LBrace => {
                depth += 1;
                if depth == 2 && entering_impl_object {
                    in_impl_object = true;
                    entering_impl_object = false;
                }
            }
            K::RBrace => {
                if depth == 2 && in_impl_object {
                    in_impl_object = false;
                    tree = None;
                    pending = None;
                }
                depth = depth.saturating_sub(1);
            }
            K::LParen => parens += 1,
            K::RParen => parens = parens.saturating_sub(1),
            K::Ident(w) if member_level => {
                // A member starts after `{`, `}`, `;`, an attribute's `]` or `pub`.
                let starts = k == 0
                    || matches!(
                        &tokens[k - 1].kind,
                        K::LBrace | K::RBrace | K::Semicolon | K::RBracket
                    )
                    || matches!(&tokens[k - 1].kind, K::Ident(p) if p == "pub");
                if starts {
                    if depth == 1 && w == "impl" {
                        entering_impl_object = true;
                        pending = None;
                        tree = None;
                    } else if w == "fn" {
                        tree = pending.take();
                    } else {
                        if w != "pub" {
                            pending = None;
                        }
                        tree = None;
                    }
                }
            }
            _ => {}
        }
        trees.push(tree);
        k += 1;
    }
    trees
}

/// Every test `!(a op b)` inside an `if` or `while` condition header (either the whole test
/// `if !(a op b) {` or a boolean operand of a compound `&&` / `||` header such as
/// `if !(a op b) && c {`), with one comparison inside the parentheses and nothing else at their
/// top level, as the flipped comparison. `raw { }` bodies are one token, so `.air` is never
/// touched.
/// The edit dropping the `locals = N` pin from tree `tree`'s attributes (its
/// `#[bhav(.., id = N, ..)]` or `#[id(N)]` run, a lone `#[frame(locals = N)]` whole), so a
/// rewrite that inlines a helper with a local of its own can take one more local slot.
/// `None` when the tree pins no count or its attributes are not found.
fn unpin_tree_locals(
    text: &str,
    tokens: &[crate::v2::lexer::Token],
    offsets: &TokenOffsets,
    tree: u16,
) -> Option<crate::v2::lint::TextEdit> {
    use crate::v2::lexer::TokenKind as K;
    let close_of = |open: usize| -> Option<usize> {
        let mut nest = 0usize;
        for (k, t) in tokens.iter().enumerate().skip(open + 1) {
            match t.kind {
                K::LBracket | K::HashBracket => nest += 1,
                K::RBracket if nest == 0 => return Some(k),
                K::RBracket => nest -= 1,
                _ => {}
            }
        }
        None
    };
    let word =
        |k: usize, w: &str| matches!(tokens.get(k).map(|t| &t.kind), Some(K::Ident(x)) if x == w);
    let int = |k: usize| match tokens.get(k).map(|t| &t.kind) {
        Some(K::Int(n)) => Some(*n),
        _ => None,
    };
    let mut k = 0;
    while k < tokens.len() {
        if !matches!(tokens[k].kind, K::HashBracket) {
            k += 1;
            continue;
        }
        // A run of attributes, one after another.
        let mut run: Vec<(usize, usize)> = Vec::new();
        let mut at = k;
        while matches!(tokens.get(at).map(|t| &t.kind), Some(K::HashBracket)) {
            let close = close_of(at)?;
            run.push((at, close));
            at = close + 1;
        }
        k = at;
        let names_tree = run.iter().any(|&(open, close)| {
            (word(open + 1, "bhav")
                && (open + 2..close).any(|j| {
                    word(j, "id")
                        && matches!(tokens[j + 1].kind, K::Assign)
                        && int(j + 2) == Some(i64::from(tree))
                }))
                || (word(open + 1, "id") && int(open + 3) == Some(i64::from(tree)))
        });
        if !names_tree {
            continue;
        }
        for &(open, close) in &run {
            for j in open + 1..close.saturating_sub(2) {
                if !(word(j, "locals")
                    && matches!(tokens[j + 1].kind, K::Assign)
                    && int(j + 2).is_some())
                {
                    continue;
                }
                let prev_comma = matches!(tokens[j - 1].kind, K::Comma);
                let next_comma = j + 3 < close && matches!(tokens[j + 3].kind, K::Comma);
                let (from, to) = if !prev_comma && !next_comma && word(open + 1, "frame") {
                    (open, close)
                } else if prev_comma {
                    (j - 1, j + 2)
                } else if next_comma {
                    (j, j + 3)
                } else {
                    (j, j + 2)
                };
                let start = offsets.of(&tokens[from])?;
                // The last token's end: one character for `]` and `,`, the literal for the int.
                let last = offsets.of(&tokens[to])?;
                let end = match tokens[to].kind {
                    K::Int(_) => {
                        last + text[last..]
                            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                            .unwrap_or(text.len() - last)
                    }
                    _ => last + 1,
                };
                // A `, ` after a dropped `locals = N,` goes too.
                let end = if matches!(tokens[to].kind, K::Comma) && text[end..].starts_with(' ') {
                    end + 1
                } else {
                    end
                };
                return Some(crate::v2::lint::TextEdit {
                    start,
                    end,
                    replacement: String::new(),
                });
            }
        }
        return None;
    }
    None
}

fn negated_comparisons(text: &str) -> Vec<Flip> {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let trees = token_trees(&tokens);
    let mut out = Vec::new();
    for i in 0..tokens.len().saturating_sub(3) {
        let K::Ident(w) = &tokens[i].kind else {
            continue;
        };
        if !(w == "if" || w == "while") {
            continue;
        }
        let Some(tree) = trees[i] else {
            continue;
        };
        if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(K::Ident(l)) if l == "let") {
            continue;
        }
        // Find the `{` opening the body at paren/bracket depth 0.
        let mut hdepth = 0i32;
        let mut header_end = None;
        for (k, t) in tokens.iter().enumerate().skip(i + 1) {
            match t.kind {
                K::LParen | K::LBracket => hdepth += 1,
                K::RParen | K::RBracket => {
                    hdepth -= 1;
                    if hdepth < 0 {
                        break;
                    }
                }
                K::LBrace if hdepth == 0 => {
                    header_end = Some(k);
                    break;
                }
                K::RBrace | K::Semicolon | K::Eof => break,
                _ => {}
            }
        }
        let Some(header_end) = header_end else {
            continue;
        };
        let mut j = i + 1;
        while j + 2 < header_end {
            let prev_ok =
                j == i + 1 || matches!(tokens[j - 1].kind, K::AndAnd | K::OrOr | K::LParen);
            if !prev_ok {
                j += 1;
                continue;
            }
            let Some((edit, close)) = crate::v2::lint::find_negated_comparison_edit(
                text,
                &tokens,
                &|span| offsets.of_span(span),
                j,
                header_end,
            ) else {
                j += 1;
                continue;
            };
            let next_ok = matches!(
                tokens.get(close + 1).map(|t| &t.kind),
                Some(K::LBrace | K::AndAnd | K::OrOr | K::RParen)
            );
            if !next_ok {
                j += 1;
                continue;
            }
            out.push(Flip {
                range: edit.start..edit.end,
                text: edit.replacement,
                tree,
            });
            j = close + 1;
        }
    }
    out
}

/// The most passes [`Model::lint_spellings`] makes over a file.
const LINT_SPELLING_PASSES: usize = 3;

/// The most builds one pass of [`Model::lint_spellings`] may take.
const LINT_SPELLING_BUILDS: usize = 24;

// ---------------------------------------------------------------------------------------
// Model: what the file holds
// ---------------------------------------------------------------------------------------

/// Which lifecycle block a tree is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lifecycle {
    Init,
    Main,
    Load,
    Reset,
    Cleanup,
}

impl Lifecycle {
    fn keyword(self) -> &'static str {
        match self {
            Self::Init => "init",
            Self::Main => "run",
            Self::Load => "load",
            Self::Reset => "reset",
            Self::Cleanup => "cleanup",
        }
    }
}

#[derive(Clone)]
struct TreeModel {
    id: u16,
    label: String,
    ident: String,
    original: BhavChunk,
    /// `without_unused_operands(&original, &ctx_original)`, precomputed once in `Model::build`.
    original_without_unused: BhavChunk,
    /// Sorted unique callee opcodes (`>= 256`) appearing in `original.instructions`.
    original_callees: Vec<u16>,
    /// Lifted `.air` lines (the whole tree, header included).
    lifted: Vec<String>,
    /// Index of the header line in `lifted`, and of the closing `}`.
    body_lines: (usize, usize),
    /// Body of the labeled-CFG lift, dedented.
    labeled: Vec<String>,
    /// Whether `lifted` is the structured lift (otherwise it is the labeled one).
    structured: bool,
    /// Parsed structured body (`None` for a labeled-CFG lift).
    body: Option<Vec<Stmt>>,
    /// The structured lift with the other branch order (true branch first rather than the
    /// lower-numbered one), when it differs: [`Plan::other_order`] swaps it in.
    other_order: Option<Box<OrderedLift>>,
    /// The structured lift and its other branch order with the other tail spelling (shared
    /// tails copied into each branch, or joined in `while true { }`), when that differs:
    /// [`Plan::copy_tails`] swaps it in. The shorter spelling is written first
    /// ([`swap_tails`]).
    other_tails: Option<Box<(OrderedLift, Option<OrderedLift>)>>,
    /// Whether the idiomatic body runs as a Sim acting on this object (`(sim: Sim)`).
    sim_ctx: bool,
    lifecycle: Option<Lifecycle>,
    /// Why the tree cannot be written at all (unsupported header).
    omitted: Option<String>,
}

/// Swaps `t`'s structured lift for its other branch order, if it has one.
fn swap_lift(t: &mut TreeModel) {
    if let Some(other) = t.other_order.as_mut() {
        std::mem::swap(&mut t.lifted, &mut other.lifted);
        std::mem::swap(&mut t.body_lines, &mut other.body_lines);
        std::mem::swap(&mut t.body, &mut other.body);
    }
}

/// Swaps `t`'s structured lifts for [`TreeModel::other_tails`], if it has them.
fn swap_tails(t: &mut TreeModel) {
    let Some(other) = t.other_tails.as_mut() else {
        return;
    };
    let (first, second) = &mut **other;
    std::mem::swap(&mut t.lifted, &mut first.lifted);
    std::mem::swap(&mut t.body_lines, &mut first.body_lines);
    std::mem::swap(&mut t.body, &mut first.body);
    let current = t.other_order.take().map(|b| *b);
    t.other_order = std::mem::replace(second, current).map(Box::new);
}

/// `t`'s structured lifts with their shared tails copied, when they differ from its lifts:
/// first the branch order the mode writes first (behavioral mode the true branch, strict
/// mode the lower-numbered node), then the other one when it is another text. Both orders
/// are made whether or not `t` has two: joined lifts can coincide where copied ones do not.
fn copied_tails(
    t: &TreeModel,
    opts: LiftOptions,
    arities: &BTreeMap<u16, usize>,
    behavioral: bool,
) -> Option<Box<(OrderedLift, Option<OrderedLift>)>> {
    let copy = |node_order| match lift_bhav_structured_copying_tails(
        &t.original,
        opts,
        Some(arities),
        node_order,
    ) {
        StructuredLiftOutcome::Lifted(text) => ordered_lift(&text),
        _ => None,
    };
    let first = copy(!behavioral)?;
    let second = copy(behavioral).filter(|o| o.lifted != first.lifted);
    let differs = first.lifted != t.lifted
        || second.as_ref().map(|o| &o.lifted) != t.other_order.as_ref().map(|o| &o.lifted);
    differs.then(|| Box::new((first, second)))
}

/// One structured lift of a tree: its lines, header and closing-brace indices, and
/// parsed body.
#[derive(Clone)]
struct OrderedLift {
    lifted: Vec<String>,
    body_lines: (usize, usize),
    body: Option<Vec<Stmt>>,
}

/// `text`'s tree as an [`OrderedLift`], or `None` when it holds no tree.
fn ordered_lift(text: &str) -> Option<OrderedLift> {
    let lifted: Vec<String> = text.lines().map(str::to_owned).collect();
    let head = lifted
        .iter()
        .position(|l| l.starts_with("tree ") && l.trim_end().ends_with('{'))?;
    let close = lifted
        .iter()
        .rposition(|l| l.trim_end() == "}")
        .filter(|&i| i > head)
        .unwrap_or(lifted.len());
    let body = crate::parser::parse_module(text)
        .ok()
        .and_then(|m| {
            m.items.into_iter().find_map(|item| match item {
                crate::ast::Item::Tree(t) => Some(t.body),
                _ => None,
            })
        })
        // Labeled-CFG bodies (`@n0:` labels) are only ever written raw.
        .filter(|b| !b.iter().any(|s| matches!(s, Stmt::Label { .. })));
    Some(OrderedLift {
        lifted,
        body_lines: (head, close),
        body,
    })
}

/// One catalog variant (`variant "Name" { ... }`).
struct VariantModel {
    objd_id: u16,
    name: String,
    guid: u32,
    price: u16,
    description: Option<String>,
    init: u16,
    main: u16,
}

struct BconModel {
    id: u16,
    label: String,
    entries: Vec<(String, i16)>,
}

/// A `STR#` table some tree shows text from, written as a `strings` member.
struct StringsModel {
    id: u16,
    label: String,
    /// The table is a classic Mac resource the build writes back byte for byte
    /// (`#[mac_resource]`, [`mac_string_table`]).
    mac_resource: bool,
    /// Entry name -> text (the table's US English entries, in order).
    entries: Vec<(String, String)>,
}

struct SoundModel {
    ident: String,
    wav: String,
}

struct Model {
    name: String,
    guid: u32,
    price: u16,
    /// Further OBJDs that are neither catalog variants nor written (multi-tile parts).
    extra_objds: usize,
    /// Catalog variants: further OBJDs that differ from the first only in the words a v2
    /// `variant` sets.
    variants: Vec<VariantModel>,
    /// The first OBJD's init and main tree IDs.
    primary_init: u16,
    primary_main: u16,
    bcons: Vec<BconModel>,
    /// String tables the trees read, by ID.
    strings: Vec<StringsModel>,
    /// The tables trees show text from that are not written, and why.
    strings_skipped: Vec<(u16, String)>,
    /// Library constant operand address -> entry name in `extern bcon library_consts`.
    extern_bcons: BTreeMap<u16, String>,
    /// Attribute slots referenced as `my.attr` / `stack.attr`.
    states: BTreeSet<i16>,
    /// The OBJD's attribute count, pinned with `attributes:` so states never grow it.
    attributes: Option<u16>,
    /// Highest attribute slot spelled `self.attr_N` (others stay `raw`).
    state_limit: i16,
    /// GUIDs used more than once -> `const` name.
    guid_consts: BTreeMap<u32, String>,
    /// Library trees referenced by a structured call, by ID and source identifier.
    extern_calls: BTreeMap<u16, String>,
    /// Library trees called through `use std::globals::*;`.
    std_globals: BTreeSet<u16>,
    /// A local library declaration clashes with `std::globals` (see
    /// [`Model::globals_module`]).
    local_globals_clash: bool,
    /// Callable trees with a known arity and a structured inline call.
    literal_calls: BTreeMap<u16, usize>,
    /// Private tree IDs referenced as a TTAB guard (`it.test`) or OBJf condition (`cb.condition`).
    guard_tree_ids: BTreeSet<u16>,
    trees: Vec<TreeModel>,
    interactions: Vec<String>,
    /// FWAV chunks written as `sound` declarations, by chunk ID.
    sounds: BTreeMap<u16, SoundModel>,
    /// FWAV chunks v2 cannot declare, and why.
    sounds_skipped: BTreeMap<u16, &'static str>,
    /// Original-side checker context.
    ctx_original: LiveContext,
    /// The sound event each original FWAV names, as the VM reads it (last chunk wins).
    original_sounds: BTreeMap<u16, String>,
    /// Behaviour-relevant non-code chunks of the original, as the VM reads them.
    original_resources: BTreeMap<([u8; 4], u16), Vec<Vec<u8>>>,
    /// The original's object definitions, as the VM reads them.
    original_definitions: Option<Vec<(u16, u16, Vec<u8>)>>,
    /// The original's string tables, as the VM reads their text.
    original_strings: BTreeMap<([u8; 4], u16), StringTexts>,
    /// How the original finds a tree by name.
    original_lookup: NameLookup,
    /// Where the original's object definitions register each tree as a callback.
    original_callbacks: Option<Callbacks>,
    library_arities: BTreeMap<u16, usize>,
    /// Trees are checked under the behavioral relation ([`DecompileV2Options::behavioral`]).
    behavioral: bool,
    /// Per-tree conservative `live_out_temps` masks from the original IFF (behavioral only).
    live_out_temps: BTreeMap<u16, u8>,
    /// Per-private-tree conservative `(may_read, may_write)` temp effects from the original
    /// IFF (behavioral only).
    callee_temp_effects: BTreeMap<u16, (u8, u8)>,
    /// Conservative `(may_read, may_write)` temp effects for trusted global and semi-global
    /// library trees (behavioral only).
    library_temp_effects: BTreeMap<u16, (u8, u8)>,
    /// Audit of external global/semi-global libraries for calls back into private trees
    /// (behavioral only).
    library_private_callers: LibraryPrivateCallers,
    /// Private BHAV IDs registered as `Callback::Main` (slot 1) in the original IFF, or
    /// `None` if an `OBJf` failed to parse (behavioral only).
    main_trees: Option<BTreeSet<u16>>,
    /// Cached incremental compilation base for fast per-tree trial compiles.
    inc_cache: std::cell::RefCell<Option<CachedCompileState>>,
}

impl Model {
    fn build(iff: &Iff, options: &DecompileV2Options) -> Result<Self> {
        let behavioral = options.validate && options.behavioral;
        let objds: Vec<&Chunk> = iff.chunks.iter().filter(|c| &c.tag == b"OBJD").collect();
        let objd_chunk = objds
            .first()
            .ok_or_else(|| Error::new("the file has no OBJD chunk (not an object file)"))?;
        let objd_data = iff.data(objd_chunk);
        let objd = ObjectDefinition::parse(objd_data)?;
        let objd_word = |w: usize| -> Option<u16> {
            let at = 4 + w * 2;
            objd_data
                .get(at..at + 2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
        };
        let attributes = objd_word(OBJD_ATTRIBUTES_WORD);
        // Highest attribute a `state` may name without growing the object. The VM always
        // allocates at least 8 attribute slots (`sims-vm/src/factory.rs`), and lowering keeps
        // the explicit `attributes: N;` word verbatim when `state_count <= N.max(8)`.
        let state_limit = attributes.map_or(MAX_STATE_SLOT, |a| {
            let effective = a.max(8);
            i16::try_from(effective).map_or(MAX_STATE_SLOT, |a| (a - 1).min(MAX_STATE_SLOT))
        });
        let primary_name = primary_object_name(&objd_chunk.label);
        let mut variants: Vec<VariantModel> = Vec::new();
        for c in objds[1..].iter().filter(|_| objd.master_id == 0) {
            let data = iff.data(c);
            let name = clean_label(&c.label);
            let Some(v) = variant_words(objd_data, data) else {
                continue;
            };
            let guid = u32::from(v[1]) | (u32::from(v[2]) << 16);
            // What the v2 compiler requires of a variant: its own name and GUID, and a
            // name whose chunk labels (`{name} Functions`) fit.
            if name.is_empty()
                || name.len() > MAX_CHUNK_LABEL - " Functions".len()
                || name == primary_name
                || guid == objd.guid
                || variants.iter().any(|w| w.name == name || w.guid == guid)
            {
                continue;
            }
            let description = iff
                .get(b"CTSS", v[4])
                .and_then(|t| StringTable::parse_chunk(iff.data(t), t.flags).ok())
                .and_then(|t| t.entries.get(1).map(|e| clean_label(&e.text)));
            variants.push(VariantModel {
                objd_id: c.id,
                name,
                guid,
                price: v[3],
                description,
                init: v[5],
                main: v[0],
            });
        }
        let primary_init = objd_word(OBJD_INIT_WORD).unwrap_or(0);
        let primary_main = objd_word(OBJD_MAIN_WORD).unwrap_or(0);
        let mut lifecycle: BTreeMap<u16, Lifecycle> = BTreeMap::new();
        for (word, kind) in [
            (OBJD_INIT_WORD, Lifecycle::Init),
            (OBJD_MAIN_WORD, Lifecycle::Main),
        ] {
            if let Some(id) = objd_word(word).filter(|id| PRIVATE_TREES.contains(id)) {
                lifecycle.entry(id).or_insert(kind);
            }
        }
        // OBJf / OBJD callback slots 2..=4 register `load`, `reset`, and `cleanup`. Lift them
        // into `impl Object` when unguarded (`condition == 0`), private, and not claimed by
        // `init`/`run`, another lifecycle slot, or a catalog variant's init/main.
        let primary_slot = |slot: usize| -> Option<(u16, u16)> {
            if let Some(table) = iff.get(b"OBJf", objd_chunk.id) {
                let parsed =
                    sims_formats::execution::ObjectFunctions::parse(iff.data(table)).ok()?;
                parsed.entries.get(slot).map(|f| (f.condition, f.action))
            } else {
                let off = *DEFINITION_CALLBACKS.get(slot)?;
                let action = objd_data
                    .get(off..off + 2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))?;
                Some((0, action))
            }
        };
        for (slot, kind) in [
            (2usize, Lifecycle::Load),
            (3usize, Lifecycle::Reset),
            (4usize, Lifecycle::Cleanup),
        ] {
            if let Some((0, action)) = primary_slot(slot)
                && PRIVATE_TREES.contains(&action)
                && !variants
                    .iter()
                    .any(|v| v.init == action || v.main == action)
            {
                lifecycle.entry(action).or_insert(kind);
            }
        }

        let private_arities = bhav_arities_in_range(iff, PRIVATE_TREES);
        let mut lift_arities = options.library_arities.clone();
        lift_arities.extend(private_arities.iter().map(|(&k, &v)| (k, v)));

        // BCON tables.
        let mut bcons = Vec::new();
        // `library_consts` is the extern table's name.
        let mut used_names = BTreeSet::from([name_key("library_consts")]);
        // The VM keeps the last chunk of an ID.
        let mut bcon_chunks: BTreeMap<u16, &Chunk> = BTreeMap::new();
        for c in iff.chunks.iter().filter(|c| &c.tag == b"BCON") {
            if PRIVATE_BCONS.contains(&c.id) {
                bcon_chunks.insert(c.id, c);
            }
        }
        for c in bcon_chunks.into_values() {
            let Ok(mut values) = sims_formats::execution::constants(iff.data(c)) else {
                continue;
            };
            // An operand addresses entries 0..128 only.
            values.truncate(BCON_ADDRESSABLE);
            if values.is_empty() {
                continue;
            }
            let mut label = object_type_ident(&c.label);
            if label == "Object"
                || label.eq_ignore_ascii_case("world")
                || crate::v2::parser::snake_case_ident(&label) == "world"
                || label.starts_with(|ch: char| ch.is_ascii_digit())
                || is_reserved_type_name(&label)
            {
                label = format!("Bcon{label}");
            }
            // Labels are identifiers (ASCII), and must fit a chunk label, leaving room for
            // a `{id}_{n}` suffix when one is needed.
            label.truncate(MAX_CHUNK_LABEL);
            let base: String = label.chars().take(MAX_CHUNK_LABEL - 12).collect();
            let mut n = 0;
            while !used_names.insert(name_key(&label)) {
                n += 1;
                label = if n == 1 {
                    format!("{base}{}", c.id)
                } else {
                    format!("{base}{}_{n}", c.id)
                };
            }
            bcons.push(BconModel {
                id: c.id,
                label,
                entries: bcon_entries(iff, c.id, values),
            });
        }

        // Trees.
        let kept = vm_kept_bhavs(iff);
        let mut trees = Vec::new();
        let mut used_idents = BTreeSet::new();
        for c in kept.chunks {
            if !PRIVATE_TREES.contains(&c.id) {
                continue;
            }
            let original = lift_bhav(c.id, &c.label, iff.data(c))?;
            let ident = unique_ident(&c.label, c.id, &mut used_idents);
            let mut original_callees: Vec<u16> = original
                .instructions
                .iter()
                .map(|ins| ins.opcode)
                .filter(|&op| op >= 256)
                .collect();
            original_callees.sort_unstable();
            original_callees.dedup();
            let original_without_unused = original.clone();
            let mut tree = TreeModel {
                id: c.id,
                label: tree_label(&c.label),
                ident,
                lifted: Vec::new(),
                body_lines: (0, 0),
                labeled: Vec::new(),
                structured: false,
                body: None,
                other_order: None,
                other_tails: None,
                sim_ctx: false,
                lifecycle: lifecycle.get(&c.id).copied(),
                omitted: None,
                original,
                original_without_unused,
                original_callees,
            };
            if !(0x8000..=0x8002).contains(&tree.original.format) {
                tree.omitted = Some(format!(
                    "BHAV format {:#06x} has no v2 spelling",
                    tree.original.format
                ));
                trees.push(tree);
                continue;
            }
            // v2 refuses a 0x8000/0x8001 frame with more than four arguments, which is the
            // VM's own limit for those formats; such a header can only come from a damaged
            // or hand-patched chunk.
            if tree.original.format != 0x8002 && tree.original.args > 4 {
                tree.omitted = Some(format!(
                    "BHAV format {:#06x} with {} arguments has no v2 spelling",
                    tree.original.format, tree.original.args
                ));
                trees.push(tree);
                continue;
            }
            let opts = LiftOptions {
                strict_padding: true,
                annotate_comments: false,
            };
            let labeled =
                format_bhav_labeled_air_with_arities(&tree.original, opts, Some(&lift_arities));
            tree.labeled = tree_body(&labeled);
            let text =
                match lift_bhav_structured_in_node_order(&tree.original, opts, Some(&lift_arities))
                {
                    StructuredLiftOutcome::Lifted(text) => {
                        tree.structured = true;
                        text
                    }
                    // Control flow the clean structurer gives up on gets labelled loops and
                    // blocks; it has no other branch order and no tails to copy.
                    _ => match lift_bhav_structured_labelled(
                        &tree.original,
                        opts,
                        Some(&lift_arities),
                    ) {
                        StructuredLiftOutcome::Lifted(text) => {
                            tree.structured = true;
                            text
                        }
                        _ => labeled,
                    },
                };
            let Some(lift) = ordered_lift(&text) else {
                tree.lifted = text.lines().map(str::to_owned).collect();
                tree.omitted = Some("the lifter produced no tree".to_owned());
                trees.push(tree);
                continue;
            };
            tree.lifted = lift.lifted;
            tree.body_lines = lift.body_lines;
            tree.body = lift.body;
            if tree.structured
                && let StructuredLiftOutcome::Lifted(other) =
                    lift_bhav_structured_with_arities(&tree.original, opts, Some(&lift_arities))
                && other != text
            {
                tree.other_order = ordered_lift(&other).map(Box::new);
                // Node numbers are not compared in behavioral mode: the true branch goes
                // first, as written, which needs no negated conditions.
                if behavioral {
                    swap_lift(&mut tree);
                }
            }
            if tree.structured {
                tree.other_tails = copied_tails(&tree, opts, &lift_arities, behavioral);
                // The structurer joins tails when that builds fewer nodes; the shorter text
                // goes first, the other is the fallback.
                if tree
                    .other_tails
                    .as_ref()
                    .is_some_and(|o| o.0.lifted.len() < tree.lifted.len())
                {
                    swap_tails(&mut tree);
                }
            }
            // A variant runs its init/main tree as the object itself.
            let variant_tree = variants
                .iter()
                .any(|v| v.init == tree.id || v.main == tree.id);
            if let Some(body) = &tree.body {
                tree.sim_ctx =
                    tree.lifecycle.is_none() && !variant_tree && prefers_sim_context(body);
            }
            trees.push(tree);
        }

        // Names the bodies use.
        let mut states = BTreeSet::new();
        let mut guid_uses: BTreeMap<u32, usize> = BTreeMap::new();
        let mut extern_calls = BTreeSet::new();
        let mut literal_calls = BTreeMap::new();
        let mut extern_bcons = BTreeMap::new();
        for t in &trees {
            let Some(body) = &t.body else { continue };
            walk_stmts(body, &mut |s| {
                for op in stmt_operands(s) {
                    if let OperandRef::Direct(o) = op {
                        if matches!(o.scope, 0 | 1) && (0..=state_limit).contains(&o.index) {
                            states.insert(o.index);
                        }
                        if o.scope == 26 {
                            let addr = o.index as u16;
                            if let Some(name) = library_bcon_name(addr) {
                                extern_bcons.insert(addr, name);
                            }
                        }
                    }
                }
                for g in stmt_guids(s) {
                    *guid_uses.entry(g).or_default() += 1;
                }
                if let Some((id, pass_temps)) = stmt_call(s) {
                    if !pass_temps
                        && let Some(&arity @ 1..=4) = lift_arities.get(&id)
                        && (!PRIVATE_TREES.contains(&id)
                            || (!variants.iter().any(|v| v.init == id || v.main == id)
                                && trees.iter().any(|callee| {
                                    callee.id == id && usize::from(callee.original.args) >= arity
                                })))
                    {
                        literal_calls.insert(id, arity);
                    }
                    if id >= 256 && !PRIVATE_TREES.contains(&id) {
                        extern_calls.insert(id);
                    }
                }
            });
        }
        let guid_consts = guid_uses
            .into_iter()
            // `lint` asks for a name for any GUID-sized literal (over 0xFFFF).
            .filter(|&(g, n)| g > 0xFFFF || (n > 1 && g > 0x7FFF))
            .map(|(g, _)| (g, format!("GUID_{g:08X}")))
            .collect();

        // Interactions, as comments.
        // Identical tables (one per OBJD, typically) are written once.
        let mut tables: Vec<(Vec<u16>, Vec<String>)> = Vec::new();
        let tree_ident = |id: u16| -> String {
            trees
                .iter()
                .find(|t| t.id == id)
                .map_or_else(|| format!("tree {id}"), |t| t.ident.clone())
        };
        let mut guard_tree_ids: BTreeSet<u16> = BTreeSet::new();
        // Pre-mark private trees whose original BHAV returns `false` or is called in a
        // branching/tested position by another private tree, so their `-> bool` signature stays
        // invariant across `run_ladder` and `restore_idioms` rounds (avoiding spurious pin
        // invalidations when a caller flips between idiomatic and `raw { }`).
        for t in &trees {
            for ins in &t.original.instructions {
                if ins.on_true == 0xFF || ins.on_false == 0xFF {
                    guard_tree_ids.insert(t.id);
                }
                if PRIVATE_TREES.contains(&ins.opcode) && ins.on_true != ins.on_false {
                    guard_tree_ids.insert(ins.opcode);
                }
            }
        }
        for c in iff.all(b"OBJf") {
            if let Ok(parsed) = sims_formats::execution::ObjectFunctions::parse(iff.data(c)) {
                for entry in &parsed.entries {
                    if PRIVATE_TREES.contains(&entry.condition) {
                        guard_tree_ids.insert(entry.condition);
                    }
                }
            }
        }
        for c in iff.all(b"TTAB") {
            let Ok(table) = InteractionTable::parse(iff.data(c)) else {
                continue;
            };
            let names = iff
                .get(b"TTAs", c.id)
                .and_then(|s| StringTable::parse_chunk(iff.data(s), s.flags).ok());
            let mut lines = Vec::new();
            for (i, it) in table.interactions.iter().enumerate() {
                if PRIVATE_TREES.contains(&it.test) {
                    guard_tree_ids.insert(it.test);
                }
                let name = names
                    .as_ref()
                    .and_then(|n| n.entries.get(it.string_index as usize))
                    .map_or_else(
                        || format!("#{i}"),
                        |e| format!("{:?}", clean_label(&e.text)),
                    );
                let guard = if it.test == 0 {
                    String::new()
                } else {
                    format!(", guard {}", tree_ident(it.test))
                };
                lines.push(format!(
                    "{name}: action {}{guard}, autonomy {}",
                    tree_ident(it.action),
                    it.autonomy
                ));
            }
            match tables.iter_mut().find(|(_, l)| *l == lines) {
                Some((ids, _)) => ids.push(c.id),
                None => tables.push((vec![c.id], lines)),
            }
        }
        let interactions = interaction_comments(tables);

        // Sounds: v2 can pin an FWAV's ID and event name when the name is a plain file
        // name (`const s: Sound = Sound::fwav(N, wav: "name");`).
        let original_sounds = fwav_sounds(iff);
        let mut sounds = BTreeMap::new();
        let mut sounds_skipped = BTreeMap::new();
        // Several FWAVs may share one event name (v2 PR F), but only spelled the same way.
        let mut sound_names: BTreeMap<String, &str> = BTreeMap::new();
        let mut event_counts = BTreeMap::new();
        for name in original_sounds.values() {
            *event_counts.entry(name).or_insert(0) += 1;
        }
        let mut sound_idents: BTreeSet<String> = original_sounds
            .keys()
            .map(|id| format!("sound_{id}"))
            .collect();
        for (&id, name) in &original_sounds {
            let why = if crate::manifest::validate_relative_filename(name, "sound").is_err() {
                "v2 cannot spell its event name (a plain file name)"
            } else if name.len() > MAX_CHUNK_LABEL {
                "its event name is longer than a chunk label, which v2 uses it as"
            } else if *sound_names
                .entry(name.to_ascii_lowercase())
                .or_insert(name.as_str())
                != name.as_str()
            {
                "another FWAV names the same event with other letter case, which v2 does not allow"
            } else {
                let fallback = format!("sound_{id}");
                let label = name
                    .rsplit_once('.')
                    .filter(|(_, ext)| ext.eq_ignore_ascii_case("wav"))
                    .map_or(name.as_str(), |(stem, _)| stem);
                let ident = if event_counts[name] == 1 {
                    unique_metadata_ident(label, id, &mut sound_idents).unwrap_or(fallback)
                } else {
                    // An event shared by multiple chunks has no single source identifier.
                    fallback
                };
                sounds.insert(
                    id,
                    SoundModel {
                        ident,
                        wav: name.clone(),
                    },
                );
                continue;
            };
            sounds_skipped.insert(id, why);
        }

        let mut global_idents = BTreeSet::new();
        let mut semi_global_idents = BTreeSet::new();
        for &id in &extern_calls {
            if id >= 8192 {
                semi_global_idents.insert(format!("semi_global_{id}"));
            } else {
                global_idents.insert(format!("global_{id}"));
            }
        }
        // A library tree `std::globals` declares with the arity the bodies call it with is
        // named from there; the rest stay in a local block.
        let std_globals: BTreeSet<u16> = extern_calls
            .iter()
            .copied()
            .filter(|id| {
                std_global(*id)
                    .is_some_and(|g| g.params == literal_calls.get(id).copied().unwrap_or(0))
            })
            .collect();
        let extern_calls: BTreeMap<u16, String> = extern_calls
            .into_iter()
            .map(|id| {
                if let Some(g) = std_global(id).filter(|_| std_globals.contains(&id)) {
                    return (id, g.name.to_owned());
                }
                let (prefix, used) = if id >= 8192 {
                    ("semi_global", &mut semi_global_idents)
                } else {
                    ("global", &mut global_idents)
                };
                let fallback = format!("{prefix}_{id}");
                let ident = options
                    .library_names
                    .get(&id)
                    .and_then(|label| unique_metadata_ident(label, id, used))
                    .unwrap_or(fallback);
                (id, ident)
            })
            .collect();
        // `use std::globals::*;` merges with a local `extern mod globals`, unless a local
        // declaration takes a tree id or a name `std::globals` declares (another arity, or
        // another tree): the merge refuses that, so those files keep `more_globals`.
        let local_globals_clash = extern_calls.iter().any(|(id, ident)| {
            *id < 8192
                && !std_globals.contains(id)
                && (std_global(*id).is_some() || std_global_names().contains(ident.as_str()))
        });

        let ctx_original = live_context(iff, &options.library_arities);
        for t in &mut trees {
            t.original_without_unused =
                without_unused_operands(&t.original, &ctx_original).into_owned();
        }
        let library_temp_effects: BTreeMap<u16, (u8, u8)> = if behavioral {
            options
                .library_temp_effects
                .iter()
                .filter(|&(&id, _)| id >= 256 && !(4096..=8191).contains(&id))
                .map(|(&id, &eff)| (id, eff))
                .collect()
        } else {
            BTreeMap::new()
        };
        let (live_out_temps, callee_temp_effects, main_trees) = if behavioral {
            let orig_trees: BTreeMap<u16, BhavChunk> =
                trees.iter().map(|t| (t.id, t.original.clone())).collect();
            (
                compute_live_out_temps(
                    iff,
                    &orig_trees,
                    &lift_arities,
                    &library_temp_effects,
                    &options.library_private_callers,
                    ctx_original.my_attribute_count,
                ),
                compute_callee_temp_effects(&orig_trees, &lift_arities, &library_temp_effects),
                main_callback_trees(iff),
            )
        } else {
            (BTreeMap::new(), BTreeMap::new(), None)
        };
        let strings = strings_models(iff, &trees);
        Ok(Self {
            name: objd_chunk.label.trim().to_owned(),
            guid: objd.guid,
            price: objd.price,
            extra_objds: objds.len() - 1 - variants.len(),
            variants,
            primary_init,
            primary_main,
            strings: strings.0,
            strings_skipped: strings.1,
            bcons,
            extern_bcons,
            states,
            attributes,
            state_limit,
            guid_consts,
            extern_calls,
            std_globals,
            local_globals_clash,
            literal_calls,
            guard_tree_ids,
            trees,
            interactions,
            sounds,
            sounds_skipped,
            ctx_original,
            original_sounds,
            original_resources: resource_chunks(iff),
            original_definitions: definition_data(iff),
            original_strings: string_texts(iff),
            original_lookup: NameLookup::of(iff),
            original_callbacks: callback_slots(iff),
            library_arities: options.library_arities.clone(),
            behavioral,
            live_out_temps,
            callee_temp_effects,
            library_temp_effects,
            library_private_callers: options.library_private_callers.clone(),
            main_trees,
            inc_cache: std::cell::RefCell::new(None),
        })
    }

    /// The local block's name for library trees: `globals`, which merges with the
    /// `std::globals` import, unless a local declaration clashes with it.
    /// The v2 path of the object's own BCON entry at operand address `addr`
    /// (`Table.entry`). A raw block resolves the path to the same address.
    fn bcon_path(&self, addr: u16) -> Option<String> {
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
    fn name_bcons(&self, line: &str) -> String {
        rewrite_bcons(line, |addr| {
            self.bcon_path(addr).filter(|path| {
                path.split('.')
                    .next()
                    .is_some_and(|label| !crate::parser::is_reserved_ident(label))
            })
        })
    }

    fn globals_module(&self) -> &'static str {
        if self.std_globals.is_empty() || !self.local_globals_clash {
            "globals"
        } else {
            "more_globals"
        }
    }

    fn statement_count(&self) -> usize {
        self.trees
            .iter()
            .filter_map(|t| t.body.as_ref())
            .map(|b| count_stmts(b))
            .sum()
    }

    fn tree(&self, id: u16) -> Option<&TreeModel> {
        self.trees.iter().find(|t| t.id == id)
    }

    /// Swaps tree `id`'s lifts for [`TreeModel::other_tails`], once. `false` when it has
    /// none (left).
    fn copy_tails(&mut self, id: u16) -> bool {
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
    fn swap_order(&mut self, id: u16) {
        if let Some(t) = self.trees.iter_mut().find(|t| t.id == id) {
            swap_lift(t);
        }
    }

    /// For each tree whose `.air` header in `text` declares its locals, the count it
    /// declares and the count it requires, from one build with the headers' counts left out
    /// (the build then gives each tree what it needs). Empty when that build fails.
    fn locals_needed(&self, text: &str) -> BTreeMap<u16, (u16, u16)> {
        self.try_locals_needed(text).unwrap_or_default()
    }

    /// [`Model::locals_needed`], or `None` when the build fails.
    fn try_locals_needed(&self, text: &str) -> Option<BTreeMap<u16, (u16, u16)>> {
        if !crate::v2::take_trial_build() {
            return None;
        }
        let mut expanded =
            expand_v2_source_to_objects("decompiled.antics", text, &PackResolverConfig::default())
                .ok()?;
        if expanded.len() != 1 {
            return None;
        }
        let mut expanded = expanded.remove(0);
        let (air, declared) = without_locals(&expanded.air_source);
        expanded.air_source = air;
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
    fn short_of_locals(&self, base: &str, groups: &[Vec<Rewrite>], budget: usize) -> BTreeSet<u16> {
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

    fn compile(&self, text: &str) -> std::result::Result<RecompiledFile, Failure> {
        if !crate::v2::take_trial_build() {
            return Err(Failure::Budget);
        }
        if let Some(outcome) = self
            .inc_cache
            .borrow()
            .as_ref()
            .map(|st| st.base.try_compile(text, false))
        {
            match outcome {
                crate::v2::lower::IncrementalOutcome::SameAsBase => {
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
                crate::v2::lower::IncrementalOutcome::Recompiled {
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
                crate::v2::lower::IncrementalOutcome::V2Err { line, message } => {
                    return Err(Failure::V2 { line, message });
                }
                crate::v2::lower::IncrementalOutcome::AirErr { tree, message } => {
                    return Err(Failure::Air { tree, message });
                }
                crate::v2::lower::IncrementalOutcome::DifferentBytes => unreachable!(),
                crate::v2::lower::IncrementalOutcome::Fallback => {}
            }
        }
        self.compile_full_unchecked(text)
    }

    /// Byte-identity trial check: returns `true` iff `text` compiles to the exact bytes of
    /// `expected_iff_bytes`. Uses the incremental base with `bytes_only = true` (zero IFF
    /// re-encoding and zero `Iff::parse`) whenever the cached base matches `expected_iff_bytes`.
    fn same_bytes(&self, text: &str, expected_iff_bytes: &[u8]) -> bool {
        if !crate::v2::take_trial_build() {
            return false;
        }
        let inc_outcome = self.inc_cache.borrow().as_ref().and_then(|st| {
            (st.base.base_iff_bytes() == expected_iff_bytes)
                .then(|| st.base.try_compile(text, true))
        });
        if let Some(outcome) = inc_outcome {
            match outcome {
                crate::v2::lower::IncrementalOutcome::SameAsBase => return true,
                crate::v2::lower::IncrementalOutcome::DifferentBytes
                | crate::v2::lower::IncrementalOutcome::V2Err { .. }
                | crate::v2::lower::IncrementalOutcome::AirErr { .. } => return false,
                crate::v2::lower::IncrementalOutcome::Recompiled { .. } => unreachable!(),
                crate::v2::lower::IncrementalOutcome::Fallback => {}
            }
        }
        self.compile_full_unchecked(text)
            .is_ok_and(|r| r.iff_bytes == expected_iff_bytes)
    }

    /// Rebuilds the cached incremental base from `text` without charging `TrialBudgetGuard`
    /// (called between major finalization passes so accepted edits start with zero dirty trees).
    fn refresh_incremental_base(&self, text: &str, expected_iff_bytes: &[u8]) {
        if self
            .inc_cache
            .borrow()
            .as_ref()
            .is_some_and(|st| st.base.base_text() == text)
        {
            return;
        }
        if let Ok(built) =
            crate::v2::lower::IncrementalV2Base::build_with_compile("decompiled.antics", text)
            && built.compiled.iff_bytes == expected_iff_bytes
            && let Some(base) = built.base
            && let Ok(iff) = Iff::parse(built.compiled.iff_bytes)
        {
            let ctx = live_context(&iff, &self.library_arities);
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

    fn compile_full_unchecked(&self, text: &str) -> std::result::Result<RecompiledFile, Failure> {
        let built =
            crate::v2::lower::IncrementalV2Base::build_with_compile("decompiled.antics", text)
                .map_err(|e| match e {
                    crate::v2::lower::IncrementalBuildErr::V2 { line, message } => {
                        Failure::V2 { line, message }
                    }
                    crate::v2::lower::IncrementalBuildErr::Air {
                        air_source,
                        line,
                        message,
                    } => Failure::Air {
                        tree: line.and_then(|l| air_tree_at_line(&air_source, l)),
                        message,
                    },
                })?;
        let iff_bytes = built.compiled.iff_bytes.clone();
        let iff = Iff::parse(built.compiled.iff_bytes).map_err(|e| Failure::Air {
            tree: None,
            message: format!("the compiled IFF does not parse: {e}"),
        })?;
        let ctx = live_context(&iff, &self.library_arities);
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

    fn recompiled_beh_meta<'a>(&self, recompiled: &'a RecompiledFile) -> &'a RecompiledBehMeta {
        recompiled.beh_meta.get_or_init(|| {
            if !self.behavioral {
                return RecompiledBehMeta::default();
            }
            let Ok(iff) = Iff::parse(recompiled.iff_bytes.clone()) else {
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
            }
        })
    }

    fn check_tree(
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
        let (mask, allow_zero, merged_effects) = if self.behavioral {
            let meta = self.recompiled_beh_meta(recompiled);
            let mask = self.live_out_temps.get(&t.id).copied().unwrap_or(0xFF)
                | meta.live_out_temps.get(&t.id).copied().unwrap_or(0xFF);
            live_opts.live_out_temps = mask;
            let allow_zero = match (&self.main_trees, &meta.main_trees) {
                (Some(ma), Some(mb)) => !ma.contains(&t.id) && !mb.contains(&t.id),
                _ => false,
            };
            live_opts.allow_locals_from_zero = allow_zero;
            (mask, allow_zero, Some(&meta.merged_callee_temp_effects))
        } else {
            (
                live_opts.live_out_temps,
                live_opts.allow_locals_from_zero,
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

    /// Checks every tree that is written: each tree's check, and the trees not proven.
    fn check_all(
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
    /// `untyped_engine_field`'s structured [`crate::v2::lint::LintFix`]es), with what it
    /// compiles to and its checks.
    /// - Every fix is taken when the object builds to the same bytes, or when every tree
    ///   proven with the numbers is still proven (a typed name may lower to other nodes:
    ///   `stack_obj = self.id` is not a copy of data word 11).
    /// - Otherwise the fixes that keep the bytes are taken, and each cell left by number
    ///   carries an `allow` saying why.
    fn type_engine_fields(
        &self,
        text: &str,
        (recompiled, checks, unproven): (RecompiledFile, BTreeMap<u16, TreeCheck>, &[u16]),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        let fixes: Vec<crate::v2::lint::LintDiagnostic> =
            crate::v2::lint::lint_v2_engine_fields(text, "decompiled.antics")
                .unwrap_or_default()
                .into_iter()
                .filter(|d| d.rule == crate::v2::lint::UNTYPED_ENGINE_FIELD && d.fix.is_some())
                .collect();
        let typed = |fixes: &[crate::v2::lint::LintDiagnostic]| {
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
        let same = |fixes: &[crate::v2::lint::LintDiagnostic]| {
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
        let left: Vec<crate::v2::lint::LintDiagnostic> =
            fixes.into_iter().filter(|f| !kept.contains(f)).collect();
        (allow_engine_fields(&base, &left), recompiled, checks)
    }

    /// Unified verified `LintFix` application engine backed by `IncrementalV2Base`
    /// (`self.same_bytes`): finds machine-applicable structured fixes via `find`, selects a
    /// non-overlapping pass batch, bisects with [`keep_joint`] under `build_budget`, and
    /// applies verified edits via [`crate::v2::lint::apply_fix_plan_raw`] up to `max_passes`.
    fn apply_verified_lint_fixes(
        &self,
        mut text: String,
        recompiled: &RecompiledFile,
        find: impl Fn(&str) -> Vec<crate::v2::lint::LintDiagnostic>,
        max_passes: usize,
        build_budget: usize,
    ) -> String {
        for _ in 0..max_passes {
            let diags: Vec<crate::v2::lint::LintDiagnostic> = find(&text)
                .into_iter()
                .filter(|d| {
                    d.fix.as_ref().is_some_and(|f| {
                        f.applicability == crate::v2::lint::Applicability::MachineApplicable
                    })
                })
                .collect();
            if diags.is_empty() {
                break;
            }
            let fix_refs: Vec<&crate::v2::lint::LintFix> =
                diags.iter().filter_map(|d| d.fix.as_ref()).collect();
            let pass_fixes: Vec<crate::v2::lint::LintFix> =
                crate::v2::lint::select_non_overlapping_fixes(&fix_refs)
                    .into_iter()
                    .cloned()
                    .collect();
            if pass_fixes.is_empty() {
                break;
            }
            let base = text.clone();
            let same = |batch: &[crate::v2::lint::LintFix]| {
                let refs: Vec<&crate::v2::lint::LintFix> = batch.iter().collect();
                crate::v2::lint::apply_fix_plan_raw(&base, &refs)
                    .ok()
                    .is_some_and(|p| self.same_bytes(&p.source, &recompiled.iff_bytes))
            };
            let kept = keep_joint(&pass_fixes, &same, build_budget);
            if kept.is_empty() {
                break;
            }
            let refs: Vec<&crate::v2::lint::LintFix> = kept.iter().collect();
            let Ok(applied) = crate::v2::lint::apply_fix_plan_raw(&text, &refs) else {
                break;
            };
            if applied.source == text {
                break;
            }
            text = applied.source;
        }
        text
    }

    /// The final `text` with lint wave 3's spellings written: typed `std` constants
    /// (`untyped_engine_constant`), method forms (`prefer_method_syntax`) and `?`
    /// (`prefer_question_mark`), applied through the unified structured [`crate::v2::lint::LintFix`]
    /// engine and verified against `recompiled`'s exact bytes.
    fn lint_spellings(&self, text: String, recompiled: &RecompiledFile) -> String {
        use crate::v2::lint::{
            PREFER_ANIMATE_SHORTHAND, PREFER_METHOD_SYNTAX, PREFER_QUESTION_MARK,
            PREFER_ROUTE_TO_SHORTHAND, PREFER_SNAP_SHORTHAND, PREFER_STD_REL, PREFER_STD_SIM,
            PREFER_STD_TIME, SEPARATE_LET_INIT, UNTYPED_ENGINE_CONSTANT,
        };
        let text = self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                crate::v2::lint::lint_v2_spellings(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| {
                        matches!(
                            d.rule,
                            UNTYPED_ENGINE_CONSTANT
                                | PREFER_METHOD_SYNTAX
                                | PREFER_QUESTION_MARK
                                | PREFER_ANIMATE_SHORTHAND
                                | PREFER_ROUTE_TO_SHORTHAND
                                | PREFER_SNAP_SHORTHAND
                                | PREFER_STD_SIM
                                | PREFER_STD_TIME
                                | PREFER_STD_REL
                                | SEPARATE_LET_INIT
                        )
                    })
                    .collect()
            },
            LINT_SPELLING_PASSES,
            LINT_SPELLING_BUILDS,
        );
        // `prefer_std_rel` is a secondary proposal (its trials come after every other rule's),
        // so a file with many spellings may run out of passes before its turn: it gets passes
        // of its own once the others are written.
        if !text.contains(".try_get(") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                crate::v2::lint::lint_v2_spellings(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == PREFER_STD_REL)
                    .collect()
            },
            LINT_SPELLING_PASSES,
            LINT_SPELLING_BUILDS,
        )
    }

    /// The final `text` in plainer Rust, where the object still builds to the bytes of
    /// `recompiled` (so every check stands):
    /// - a tree whose short name (its label in `snake_case`) is its own is called by it,
    ///   without the `_{id}` suffix (see [`Self::tree_renames`]);
    /// - `else { if f() {} }` is `else { let _ = f(); }`;
    /// - a named motive or skill cell is a field (`sim.motive.hunger`, `sim.skill.cooking`),
    ///   and a typed flag operation a method (`.set(..)`, `.clear(..)`, `.contains(..)`); see
    ///   [`cell_spellings`];
    /// - a `raw { }` block of builtins only is those builtins ([`raw_builtin_spellings`]);
    /// - in behavioral mode, a local without `#[slot(N)]` and an argument by name, per
    ///   function (see [`Self::keep_frame_groups`]);
    /// - `else { if .. }` holding the chain alone is `else if ..`;
    /// - `use` lines importing from one module are one braced line.
    ///
    /// Each kind is tried together, then in halves (the frame changes per tree first); the
    /// last two never change the bytes, but are checked the same way. Also returns, per tree,
    /// the raw statements the text no longer writes raw.
    /// `text` with its typed flag operations written as methods (`.set(..)`, `.clear(..)`,
    /// `.contains(..)`) where the object still builds `recompiled`'s bytes; one group per
    /// place: a place v2 types as `i16` (not `bitflags`, such as an `i16` local) refuses every
    /// method. `world.expansions` and `wall_placement` are lenient engine `bitflags` words,
    /// which take methods. A step of [`Self::polish`], and run again on a text the last lint
    /// pass changed (a constant it names may be the flag a method needs).
    fn flag_methods(&self, text: String, recompiled: &RecompiledFile) -> String {
        let tables: BTreeSet<&str> = self.bcons.iter().map(|b| b.label.as_str()).collect();
        let mut places: BTreeMap<String, Vec<Rewrite>> = BTreeMap::new();
        for (place, r) in cell_spellings(&text, &tables) {
            if let Some(place) = place {
                places.entry(place).or_default().push(r);
            }
        }
        if places.is_empty() {
            return text;
        }
        let groups: Vec<Vec<Rewrite>> = places.into_values().collect();
        let ok =
            |g: &[Vec<Rewrite>]| self.same_bytes(&apply_groups(&text, g), &recompiled.iff_bytes);
        let kept = keep_joint(&groups, &ok, POLISH_CELL_BUILDS);
        apply_groups(&text, &kept)
    }

    /// Replaces `raw { }` blocks of builtins only with those builtins (pairing refused blocks
    /// with `keep_layout` when that keeps `recompiled`'s bytes) and returns `(text, raw_spelled)`.
    fn polish_raw_builtins(
        &self,
        text: &str,
        recompiled: &RecompiledFile,
    ) -> (String, BTreeMap<u16, usize>) {
        let same = |t: &str| self.same_bytes(t, &recompiled.iff_bytes);
        let mut raw_spelled: BTreeMap<u16, usize> = BTreeMap::new();
        let raws = raw_builtin_spellings(text, &self.guid_consts);
        if raws.is_empty() {
            return (text.to_owned(), raw_spelled);
        }
        let rewrites =
            |r: &[(Rewrite, usize)]| -> Vec<Rewrite> { r.iter().map(|(w, _)| w.clone()).collect() };
        let ok = |r: &[(Rewrite, usize)]| same(&apply_rewrites(text, &rewrites(r)));
        let mut kept = keep_joint(&raws, &ok, POLISH_RAW_BUILDS);
        // A block refused alone may be the last that keeps its tree's layout (a raw block
        // keeps the backend pass off the tree): it goes with `keep_layout` added to the
        // tree's `#[bhav(..)]`, which keeps the layout as the block did.
        let pinned: Vec<Vec<(Rewrite, usize)>> = raws
            .iter()
            .filter(|(w, _)| !kept.iter().any(|(k, _)| k.range == w.range))
            .filter_map(|(w, n)| {
                let pin = keep_layout_pin(text, w.range.start)?;
                Some(vec![(w.clone(), *n), (pin, 0)])
            })
            .collect();
        if !pinned.is_empty() {
            let with = |g: &[Vec<(Rewrite, usize)>]| {
                let mut all = kept.clone();
                all.extend(g.iter().flatten().cloned());
                ok(&unique_rewrites(all))
            };
            let more = keep_joint(&pinned, &with, POLISH_LAYOUT_BUILDS);
            kept = unique_rewrites(kept.into_iter().chain(more.into_iter().flatten()).collect());
        }
        for (w, n) in &kept {
            if let Some(id) = tree_id_before(text, w.range.start) {
                *raw_spelled.entry(id).or_default() += n;
            }
        }
        (apply_rewrites(text, &rewrites(&kept)), raw_spelled)
    }

    fn polish(&self, text: String, recompiled: &RecompiledFile) -> (String, BTreeMap<u16, usize>) {
        self.refresh_incremental_base(&text, &recompiled.iff_bytes);
        let same = |t: &str| self.same_bytes(t, &recompiled.iff_bytes);
        let mut text = text;
        // Engine cells lint `untyped_engine_field` names only once lint wave 3 typed what they
        // are used with (a flag test against an `ObjectFlags` constant), where the name keeps
        // the bytes.
        text = self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                crate::v2::lint::lint_v2_engine_fields(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == crate::v2::lint::UNTYPED_ENGINE_FIELD)
                    .collect()
            },
            1,
            POLISH_CELL_BUILDS,
        );
        let renames = self.tree_renames(&text);
        if !renames.is_empty() {
            let base = text.clone();
            let ok = |r: &[(String, String)]| same(&apply_renames(&base, r));
            let kept = keep_joint(&renames, &ok, POLISH_NAME_BUILDS);
            if !kept.is_empty() {
                text = apply_renames(&text, &kept);
                // A label the new name spells is the one the compiler gives it.
                for t in &self.trees {
                    if kept
                        .iter()
                        .any(|(old, new)| *old == t.ident && *new == t.label)
                    {
                        let attr = format!("#[bhav(id = {}, label = \"{}\", ", t.id, t.label);
                        let plain = format!("#[bhav(id = {}, ", t.id);
                        let dropped = text.replacen(&attr, &plain, 1);
                        if dropped != text && same(&dropped) {
                            text = dropped;
                        }
                    }
                }
            }
        }
        // Before `else if`: `else { let _ = f(); }` is the plainer form of `else if f() {}`.
        let discards = empty_if_calls(&text);
        if !discards.is_empty() {
            let base = text.clone();
            let ok = |d: &[Rewrite]| same(&apply_rewrites(&base, d));
            let kept = keep_joint(&discards, &ok, POLISH_DISCARD_BUILDS);
            text = apply_rewrites(&text, &kept);
        }
        // Motive and skill cells by name: tried together, then in halves (reading the same
        // cell by name in one place and by number in another may lower otherwise).
        let tables: BTreeSet<&str> = self.bcons.iter().map(|b| b.label.as_str()).collect();
        let cells: Vec<Rewrite> = cell_spellings(&text, &tables)
            .into_iter()
            .filter_map(|(place, r)| place.is_none().then_some(r))
            .collect();
        if !cells.is_empty() {
            let base = text.clone();
            let ok = |c: &[Rewrite]| same(&apply_rewrites(&base, c));
            let kept = keep_joint(&cells, &ok, POLISH_CELL_BUILDS);
            text = apply_rewrites(&text, &kept);
        }
        text = self.flag_methods(text, recompiled);
        // `raw { }` blocks of builtins only, as the builtins.
        let (next_text, raw_spelled) = self.polish_raw_builtins(&text, recompiled);
        text = next_text;
        // The GUID constants kept for a spelling the step refused.
        text = clear_unused_guid_consts(&text, &self.guid_consts, &[]);
        // `if let Some(v) = globals::f()` and `let Some(v) = globals::f() else { .. };`, one
        // statement at a time.
        let if_lets = if_let_spellings(&text);
        if !if_lets.is_empty() {
            let base = text.clone();
            let ok = |g: &[Vec<Rewrite>]| same(&apply_groups(&base, g));
            // A binding takes a frame word, which a tree whose header fixes its locals may
            // not have: one build of every statement at once, with the counts left out,
            // names each such tree (parts of them when one statement keeps that from
            // building). Its statements are tried after the others, so a file
            // with many refusals still reaches the ones that build. They get the builds the
            // others left (all of them when every statement is in such a tree, which is the
            // single search over every statement), and at least `POLISH_IF_LET_SHORT_BUILDS`.
            let short = self.short_of_locals(&base, &if_lets, POLISH_IF_LET_CENSUS_BUILDS);
            let (later, first): (Vec<_>, Vec<_>) = if_lets.into_iter().partition(|g| {
                g.first()
                    .and_then(|r| tree_id_at(&base, r.range.start))
                    .is_some_and(|id| short.contains(&id))
            });
            let mut budget = POLISH_IF_LET_BUILDS;
            let kept = keep_joint_onto(Vec::new(), &first, &ok, &mut budget);
            let mut budget = budget.max(POLISH_IF_LET_SHORT_BUILDS);
            let kept = keep_joint_onto(kept, &later, &ok, &mut budget);
            text = apply_groups(&text, &kept);
        }
        // Behavioral mode: locals without `#[slot]`, then arguments by name. Every function's
        // change is tried at once; a function's is kept when its own tree builds the same
        // bytes and the lint reports nothing new on its lines (an unpinned local is linted,
        // a pinned one never is). The file must then build the same bytes and lint nothing
        // new; else the kept ones are tried together, then in halves. A text linted once is
        // not linted again (the second pass starts from the first one's last text).
        if self.behavioral {
            let lints = std::cell::RefCell::new(Vec::new());
            let passes: [fn(&str) -> Vec<FrameGroup>; 2] = [unpinned_locals, named_params];
            for pass in passes {
                let groups = pass(&text);
                if groups.is_empty() {
                    continue;
                }
                let kept = self.keep_frame_groups(&text, groups, recompiled, &lints);
                let rewrites: Vec<Rewrite> = kept.into_iter().flat_map(|g| g.rewrites).collect();
                text = apply_rewrites(&text, &rewrites);
            }
        }
        text = self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                crate::v2::lint::lint_v2_ast_only(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == crate::v2::lint::COLLAPSIBLE_ELSE_IF)
                    .collect()
            },
            1,
            1,
        );
        // Consecutive sibling `if c1 { X } if c2 { X }` diverging guards -> `if c1 || c2 { X }`.
        // Return guards run before loop jumps so an ineligible `break`/`continue` chain cannot
        // exhaust `keep_joint`'s build budget and drop return guard collapses in the same file.
        for returns_only in [true, false] {
            let guards = guard_chain_spellings(&text, returns_only);
            if !guards.is_empty() {
                let base = text.clone();
                let ok = |g: &[Rewrite]| same(&apply_rewrites(&base, g));
                let kept = keep_joint(&guards, &ok, POLISH_RAW_BUILDS);
                text = apply_rewrites(&text, &kept);
            }
        }
        // Nested single-statement `if a { if b { X } }` (no `else`) -> `if a && b { X }`.
        let mut nested_refused = BTreeSet::new();
        for _ in 0..MATCH_SPELLING_PASSES {
            let nested = nested_if_spellings(&text, &nested_refused);
            if nested.is_empty() {
                break;
            }
            let base = text.clone();
            let ok = |n: &[Rewrite]| same(&apply_rewrites(&base, n));
            let kept = keep_joint(&nested, &ok, POLISH_RAW_BUILDS);
            for n in &nested {
                if !kept.iter().any(|k| k.range == n.range) {
                    nested_refused.insert(text[n.range.clone()].to_owned());
                }
            }
            text = apply_rewrites(&text, &kept);
        }
        // `if` chains on one operand as `match`, outermost first, then the ones inside (also
        // inside a chain whose rewrite the gate refused).
        let mut refused = BTreeSet::new();
        for _ in 0..MATCH_SPELLING_PASSES {
            let chains = match_spellings(&text, &refused);
            if chains.is_empty() {
                break;
            }
            let base = text.clone();
            let ok = |c: &[Rewrite]| same(&apply_rewrites(&base, c));
            let kept = keep_joint(&chains, &ok, POLISH_RAW_BUILDS);
            for c in &chains {
                if !kept.iter().any(|k| k.range == c.range) {
                    refused.insert(text[c.range.clone()].to_owned());
                }
            }
            text = apply_rewrites(&text, &kept);
        }
        // Structurally isomorphic multi-line `if`/`else if`/`else` and `match` arms differing
        // only in compile-time constants -> `const` branch specialization + one unified body,
        // outermost first, byte-verified. Only confirmed standalone failing singletons (keyed by
        // enclosing scope + per-scope occurrence + snippet) are recorded in `const_refused`,
        // so budget-deferred candidates and combination failures can still compete on a later pass.
        let mut const_refused = BTreeSet::new();
        for _ in 0..CONST_BRANCH_PASSES {
            let folds = const_branch_spellings(&text, &const_refused);
            if folds.is_empty() {
                break;
            }
            let base = text.clone();
            let ok = |f: &[ConstBranchCandidate]| {
                let rws: Vec<Rewrite> = f.iter().map(|c| c.rewrite.clone()).collect();
                same(&apply_rewrites(&base, &rws))
            };
            let (kept, rejected) = keep_joint_tracked(&folds, &ok, POLISH_CONST_BRANCH_BUILDS);
            let mut added_refused = false;
            for r in &rejected {
                if const_refused.insert(r.key.clone()) {
                    added_refused = true;
                }
            }
            if kept.is_empty() && !added_refused {
                break;
            }
            let kept_rewrites: Vec<Rewrite> = kept.into_iter().map(|c| c.rewrite).collect();
            text = apply_rewrites(&text, &kept_rewrites);
        }
        // Phase 1 byte-identical zero-`temp` passes (active in both strict and behavioral modes):
        // runs after `guard_chain_spellings`, `match_spellings`, and `const_branch_spellings` so
        // guard chains are already collapsed and unified `const ARM = ...` / `match` arms fold too.
        text = self.polish_zero_temp(text, recompiled);
        let grouped = group_imports(&text);
        if grouped != text && same(&grouped) {
            text = grouped;
        }
        (text, raw_spelled)
    }

    /// The groups of `groups` that keep `text` building the bytes of `recompiled` and add no
    /// lint diagnostic (see [`Self::polish`]).
    fn keep_frame_groups(
        &self,
        text: &str,
        groups: Vec<FrameGroup>,
        recompiled: &RecompiledFile,
        lints: &std::cell::RefCell<Vec<(String, Option<LintCounts>)>>,
    ) -> Vec<FrameGroup> {
        use crate::v2::lint::lint_v2_source;
        let diagnostics = |t: &str| -> Option<LintCounts> {
            if let Some((_, counts)) = lints.borrow().iter().find(|(linted, _)| linted == t) {
                return counts.clone();
            }
            let counts = lint_v2_source(t, "decompiled.antics").ok().map(|found| {
                let mut out = LintCounts::new();
                for d in found {
                    if !crate::v2::lint::is_purity_rule(d.rule) {
                        *out.entry((d.rule, d.line, d.message)).or_insert(0) += 1;
                    }
                }
                out
            });
            lints.borrow_mut().push((t.to_owned(), counts.clone()));
            counts
        };
        let Some(before) = diagnostics(text) else {
            return Vec::new();
        };
        // The lines of the diagnostics `t` has that `text` does not (the rewrites keep every
        // line where it is); `None` when `t` does not lint.
        let new_lines = |t: &str| -> Option<BTreeSet<usize>> {
            Some(
                diagnostics(t)?
                    .into_iter()
                    .filter(|(k, n)| before.get(k).is_none_or(|b| n > b))
                    .map(|((_, line, _), _)| line)
                    .collect(),
            )
        };
        let apply = |g: &[FrameGroup]| {
            let all: Vec<Rewrite> = g.iter().flat_map(|g| g.rewrites.iter().cloned()).collect();
            apply_rewrites(text, &all)
        };
        let ok = |g: &[FrameGroup]| {
            let t = apply(g);
            self.same_bytes(&t, &recompiled.iff_bytes)
                && new_lines(&t).is_some_and(|l| l.is_empty())
        };
        let all = apply(&groups);
        let likely: Vec<FrameGroup> = match (self.compile(&all), new_lines(&all)) {
            (Ok(built), Some(lines))
                if built.iff_bytes == recompiled.iff_bytes && lines.is_empty() =>
            {
                return groups;
            }
            (Ok(built), Some(lines)) => groups
                .iter()
                .filter(|g| {
                    let same_tree = match (recompiled.trees.get(&g.tree), built.trees.get(&g.tree))
                    {
                        (Some(a), Some(b)) => same_tree_bytes(a, b),
                        _ => false,
                    };
                    same_tree && !lines.iter().any(|l| g.lines.contains(l))
                })
                .cloned()
                .collect(),
            _ => groups,
        };
        if likely.is_empty() {
            return likely;
        }
        if ok(&likely) {
            return likely;
        }
        keep_joint(&likely, &ok, POLISH_FRAME_BUILDS)
    }

    /// Runs the Phase 1 byte-identical zero-`temp` polish passes (active in both strict and
    /// behavioral modes). Every rewrite/group is accepted only when the file compiles to the exact
    /// same IFF bytes as `recompiled` and adds no lint warning.
    fn polish_zero_temp(&self, mut text: String, recompiled: &RecompiledFile) -> String {
        use crate::v2::lint::lint_v2_source;
        use crate::v2::zero_temp::{
            TextRewrite, ZeroTempCache, builtin_temp_arg_rewrites_with_cache,
            distance_and_if_expr_rewrites_with_cache, existing_param_call_arg_rewrites_with_cache,
            extern_temp_param_groups_with_cache, private_param_groups_with_cache,
            value_return_groups_with_cache,
        };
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
                    if !crate::v2::lint::is_purity_rule(d.rule) {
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
        if crate::v2::trial_exhausted() {
            return text;
        }
        let rws: Vec<Rewrite> = distance_and_if_expr_rewrites_with_cache(&text, &mut zt_cache)
            .into_iter()
            .map(to_rw)
            .collect();
        text = apply_rewrites_fast(text, rws);

        // 1A: Builtin temp-arg folding (`run_tree_by_name`, `generic_call`, `manage_inventory`).
        if crate::v2::trial_exhausted() {
            return text;
        }
        let rws: Vec<Rewrite> = builtin_temp_arg_rewrites_with_cache(&text, &mut zt_cache)
            .into_iter()
            .map(to_rw)
            .collect();
        text = apply_rewrites_fast(text, rws);

        // 1B-i: Call-site folding for already-parameterized `std::globals` / `extern` / private calls.
        if crate::v2::trial_exhausted() {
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
            if crate::v2::trial_exhausted() {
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
            if crate::v2::trial_exhausted() {
                return text;
            }
            let groups: Vec<Vec<Rewrite>> =
                private_param_groups_with_cache(&text, atomic_only, &mut zt_cache)
                    .into_iter()
                    .map(|g| g.into_iter().map(to_rw).collect())
                    .collect();
            text = apply_groups_fast(text, groups);
        }

        // 1D: Value-returning `#[ret(temp = 0)] -> Option<i16>` / `-> i16` on private & extern fns.
        if crate::v2::trial_exhausted() {
            return text;
        }
        let groups: Vec<Vec<Rewrite>> = value_return_groups_with_cache(&text, &mut zt_cache)
            .into_iter()
            .map(|g| g.into_iter().map(to_rw).collect())
            .collect();
        text = apply_groups_fast(text, groups);

        // 1B-i (second pass): fold any `temp[k] = ...;` newly exposed by 1C/1D into outer calls.
        if crate::v2::trial_exhausted() {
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

    /// Behavioral-mode equivalence-verified dead-`temp` elimination (`random(n)`, dead single-use
    /// temp folding, `stack_obj` hoisting across temp staging, dead literal positional calls, and
    /// out-of-order builtin `args: [...]`). Never touches `Identical` trees, requires direct BHAV
    /// proof (`check_tree` in `{Equivalent, Identical}`) before and after, preserves every
    /// reported verdict, and adds zero lint warnings.
    fn behavioral_zero_temp(
        &self,
        mut text: String,
        (mut recompiled, mut checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("temp[") {
            return (text, recompiled, checks);
        }
        let mut zt_cache = crate::v2::zero_temp::ZeroTempCache::default();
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
        zt_cache: &mut crate::v2::zero_temp::ZeroTempCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>, bool) {
        use crate::v2::lint::lint_v2_source;
        use crate::v2::zero_temp::{BehavioralTempEdit, behavioral_temp_edits_with_cache};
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
                if !crate::v2::lint::is_purity_rule(d.rule) {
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
                    (a, Some(b)) if a == b => true,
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

    /// In behavioral mode, the final `text` with `prefer_std_rng`'s rewrites
    /// ([`crate::v2::lint::lint_v2_behavioral_idioms`], the rule `lint` shares): a draw into a
    /// plain local only the next `if` reads is written `if one_in(n)` / `coin_flip()` /
    /// `chance_percent(p)`. The helper draws into a local of its own, so the bytes differ (and
    /// the tree's `locals = N` pin goes, so it can take the slot): a rewrite is kept only as
    /// [`Self::flip_negations`] keeps a flip (never in a tree reported `Identical`, only in a
    /// tree whose BHAV code proves `Equivalent` or `Identical` before and after, per-tree
    /// bisection, every tree's reported verdict unchanged), and only if no lint rule reports
    /// more.
    fn std_rng_idioms(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        use crate::v2::lexer::tokenize;
        use crate::v2::lint::{
            LintFix, PREFER_STD_RNG, apply_fix_plan_raw, lint_v2_behavioral_idioms, lint_v2_source,
        };
        if !self.behavioral || !text.contains("random(&mut ") {
            return (text, recompiled, checks);
        }
        let fixes: Vec<LintFix> = lint_v2_behavioral_idioms(&text, "decompiled.antics")
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.rule == PREFER_STD_RNG)
            .filter_map(|d| d.fix)
            .collect();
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
            // The test's edit starts at a token of the tree.
            if let Some(&tree) = fix
                .edits
                .iter()
                .find(|e| !e.replacement.is_empty())
                .and_then(|e| tree_at.get(&e.start))
            {
                by_tree.entry(tree).or_default().push(fix);
            }
        }
        let mut todo: BTreeMap<u16, Vec<Vec<LintFix>>> = BTreeMap::new();
        // A tree reported `Identical` takes a rewrite only where it stays `Identical` (the
        // helper's frame word lands where the draw's was).
        let identical: BTreeSet<u16> = checks
            .iter()
            .filter(|(_, c)| matches!(c, TreeCheck::Identical))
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
            }
        }
        if todo.is_empty() {
            return (text, recompiled, checks);
        }
        // The helper's local is one more than a tree may pin: each tree tried drops its pin.
        let unpins: BTreeMap<u16, LintFix> = todo
            .keys()
            .filter_map(|&id| {
                unpin_tree_locals(&text, &tokens, &offsets, id).map(|e| {
                    (
                        id,
                        LintFix {
                            edits: vec![e],
                            imports: Vec::new(),
                            applicability: crate::v2::lint::Applicability::MachineApplicable,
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
                if !crate::v2::lint::is_purity_rule(d.rule) {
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
                let ok = self
                    .tree(id)
                    .is_some_and(|t| match self.check_tree(t, &rebuilt, cache) {
                        TreeCheck::Identical => true,
                        TreeCheck::Equivalent => !identical.contains(&id),
                        _ => false,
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
                matches!(
                    self.check_tree(t, &rebuilt, cache),
                    TreeCheck::Equivalent | TreeCheck::Identical
                )
            })
        });
        if new_checks == checks && codes_proven {
            (edited, rebuilt, new_checks)
        } else {
            (text, recompiled, checks)
        }
    }

    /// In behavioral mode, the final `text` with `!(a op b)` tests written as the flipped
    /// comparison (`a <= b` for `!(a > b)`). The flip is the opposite compare node with its
    /// branches swapped back, so it changes the node's own result: it is taken only where
    /// `verify/live.rs` (with `observe_last_result: true` unchanged) formally proves the tree's
    /// BHAV code equivalent:
    /// - never in a tree reported `Identical` (which would regress to `Equivalent`), and never
    ///   in a tree whose direct BHAV proof (`check_tree`) is not `Equivalent` or `Identical`
    ///   (trees whose BHAV code IS proven `Equivalent` and only masked by a settled resource /
    ///   object / sound gap remain eligible so long as their post-flip BHAV code still proves
    ///   `Equivalent` and their reported verdict does not change);
    /// - per-tree bisection keeps all provably equivalent flips in a tree even when another
    ///   flip in the same tree is observable;
    /// - no flip is kept unless every tree's reported verdict is unchanged too.
    ///
    /// Strict mode keeps every `!(a op b)`: the flipped node is never the same bytes.
    fn flip_negations(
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
        let mut by_tree: BTreeMap<u16, Vec<Flip>> = BTreeMap::new();
        for f in all_flips {
            by_tree.entry(f.tree).or_default().push(f);
        }
        // Only trees whose reported verdict is not `Identical` (no `Identical -> Equivalent`
        // regression) AND whose direct BHAV code proof is already `Equivalent` or `Identical`.
        let mut todo: BTreeMap<u16, Vec<Vec<Flip>>> = BTreeMap::new();
        for (id, flips) in by_tree {
            if matches!(checks.get(&id), Some(TreeCheck::Identical) | None) {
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
        let final_flips: Vec<&Flip> = kept.values().flat_map(|v| v.iter()).collect();
        if final_flips.is_empty() {
            return (text, recompiled, checks);
        }
        let flipped = apply_flips(&final_flips);
        let Ok(rebuilt) = self.compile(&flipped) else {
            return (text, recompiled, checks);
        };
        let (new_checks, _) = self.check_all(&rebuilt, cache);
        let verdicts_preserved = new_checks == checks;
        let codes_proven = kept.keys().all(|&id| {
            self.tree(id).is_some_and(|t| {
                matches!(
                    self.check_tree(t, &rebuilt, cache),
                    TreeCheck::Equivalent | TreeCheck::Identical
                )
            })
        });
        if verdicts_preserved && codes_proven {
            (flipped, rebuilt, new_checks)
        } else {
            (text, recompiled, checks)
        }
    }

    /// The final `text` with an `allow` above each `!(a op b)` lint `negated_comparison`
    /// still reports: one the lift keeps on purpose, as the original's compare node (strict
    /// mode keeps every node's bytes, and behavioral mode flips one only where the tree's
    /// check proves it). Unchanged when the result does not lint cleaner.
    fn allow_kept_negations(&self, text: String) -> String {
        use crate::v2::lint::{NEGATED_COMPARISON, lint_v2_no_byte_trials};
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
    fn tree_renames(&self, text: &str) -> Vec<(String, String)> {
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
                    && !crate::parser::is_reserved_ident(&base)
                    && used.contains(t.ident.as_str()))
                .then(|| (t.ident.clone(), base))
            })
            .collect()
    }

    /// Why tree `t`, proven by its code, still may not behave the same in the rebuilt
    /// object, where no other spelling of it helps:
    /// - it is labelled differently (a lifecycle block is named after its kind), which
    ///   Run Tree By Name may see;
    /// - it runs a tree by name, and the rebuilt file's tree labels differ;
    /// - it is the object's `init`/`main`, and the rebuilt object's entry runs another
    ///   tree (a plain tree written for it gets a compiler-made block);
    /// - the rebuilt object links another semi-global file, which any of its trees may
    ///   reach (semi-global calls and constants, and global trees, which run with this
    ///   object as their owner);
    /// - the rebuilt file drops this file's non-private trees or constant tables, which
    ///   its trees reach when it is another object's global or semi-global file;
    /// - it reads this file's definitions or callback tables, or creates an object (whose
    ///   callbacks run), and the rebuilt object differs there.
    fn object_gap(&self, t: &TreeModel, recompiled: &RecompiledFile) -> Option<String> {
        let b = recompiled.trees.get(&t.id)?;
        if b.label != t.original.label {
            return Some(format!(
                "the rebuilt tree is labelled {:?}, not {:?}, which Run Tree By Name may see",
                b.label, t.original.label
            ));
        }
        if self.original_lookup.glob != recompiled.lookup.glob {
            return Some(
                "the rebuilt object links another semi-global file, which its trees reach \
                 through semi-global calls and constants and the global trees they call"
                    .to_owned(),
            );
        }
        let foreign = |of: &BTreeMap<([u8; 4], u16), Vec<Vec<u8>>>| {
            of.iter()
                .filter(|(key, _)| foreign_code(key))
                .map(|(key, data)| (*key, data.clone()))
                .collect::<Vec<_>>()
        };
        let dropped = foreign(&self.original_resources);
        if dropped != foreign(&recompiled.resources) {
            let names: Vec<String> = dropped
                .iter()
                .map(|((tag, id), _)| format!("{} {id}", String::from_utf8_lossy(tag)))
                .collect();
            return Some(format!(
                "the rebuilt file does not keep this file's non-private code ({}), which its \
                 trees reach by number or by name when it is another object's global or \
                 semi-global file",
                names.join(", ")
            ));
        }
        let callbacks = || match (&self.original_callbacks, &recompiled.callbacks) {
            (Some(a), Some(b)) => Some(a.tables == b.tables),
            _ => None,
        };
        for i in &t.original.instructions {
            if i.opcode == EXPRESSION {
                let scopes = [i.operands[6], i.operands[7]];
                if scopes.iter().any(|s| DEFINITION_SCOPES.contains(s))
                    && (self.original_definitions.is_none()
                        || self.original_definitions != recompiled.definitions)
                {
                    return Some(
                        "reads an object definition's words, which the rebuilt object's \
                         definitions give differently"
                            .to_owned(),
                    );
                }
                if scopes.contains(&CALLBACK_SCOPE) && callbacks() != Some(true) {
                    return Some(
                        "reads an object's callback table, which the rebuilt object gives \
                         differently"
                            .to_owned(),
                    );
                }
            }
            if runs_callbacks(i) && callbacks() != Some(true) {
                return Some(
                    "may run object callbacks (creating, moving or removing an object, building a \
                     portrait person or cancelling an action), which the rebuilt object's \
                     tables give differently"
                        .to_owned(),
                );
            }
            let names = self.names_run(i, &self.original_strings);
            if names != self.names_run(i, &recompiled.strings) {
                return Some(
                    "runs a tree by a name the rebuilt object's names table gives differently"
                        .to_owned(),
                );
            }
            if let Some(name) = names
                .iter()
                .find(|n| !self.original_lookup.same_result(&recompiled.lookup, n))
            {
                return Some(match name {
                    TreeName::Known(n) => format!(
                        "runs the tree named {:?} by name, which the rebuilt object may \
                         resolve differently",
                        String::from_utf8_lossy(n)
                    ),
                    TreeName::Unknown | TreeName::Entry(_) => {
                        "runs a tree by a name not known here, which the rebuilt object's tree \
                         labels may resolve differently"
                            .to_owned()
                    }
                });
            }
            if let Some(slot) = functional_callback(i) {
                let (Some(a), Some(b)) = (&self.original_callbacks, &recompiled.callbacks) else {
                    return Some("an object's callback table does not parse".to_owned());
                };
                if a.actions_at(slot) != b.actions_at(slot) {
                    return Some(format!(
                        "runs callback {slot} of an object, which the rebuilt object's callback \
                         tables give another tree"
                    ));
                }
            }
            if self.runs_shared_code(i) && !self.same_owner_environment(recompiled) {
                return Some(
                    "may run code outside this file's private trees (a global or semi-global \
                     tree, a tree found by name, a callback), which may read this object's \
                     data the rebuilt object gives differently"
                        .to_owned(),
                );
            }
        }
        let slots = |c: &Option<Callbacks>| {
            c.as_ref()
                .map(|c| c.by_tree.get(&t.id).cloned().unwrap_or_default())
        };
        match (
            slots(&self.original_callbacks),
            slots(&recompiled.callbacks),
        ) {
            (Some(a), Some(b)) if a == b => None,
            (Some(_), Some(_)) => Some(
                "the rebuilt object's callback tables do not register this tree where the \
                 original's do"
                    .to_owned(),
            ),
            _ => Some("an object's callback table does not parse".to_owned()),
        }
    }

    /// The names instruction `i` may look a tree up by, reading Run Tree By Name's name
    /// from `strings`.
    fn names_run(
        &self,
        i: &sims_formats::behavior::Instruction,
        strings: &BTreeMap<([u8; 4], u16), StringTexts>,
    ) -> Vec<TreeName> {
        if let Some((_, names)) = FIXED_NAME_LOOKUPS.iter().find(|(op, _)| *op == i.opcode) {
            if i.opcode == CREATE_OBJECT && i.operands[5] & CREATE_FROM_RECORD == 0 {
                return Vec::new();
            }
            return names
                .iter()
                .map(|n| TreeName::Known(n.as_bytes().to_vec()))
                .collect();
        }
        if i.opcode != RUN_TREE_BY_NAME
            || u16::from_le_bytes([i.operands[0], i.operands[1]]) != TREE_NAMES_TABLE
        {
            // The VM refuses another table before it looks anything up.
            return Vec::new();
        }
        if i.operands[4] == 0 {
            // Entry 0 names nothing, in either table.
            return Vec::new();
        }
        let entry = match strings.get(&(*b"STR#", TREE_NAMES_TABLE)) {
            // No table: the VM looks nothing up.
            None => Some(None),
            Some(Ok(texts)) => Some(
                usize::from(i.operands[4])
                    .checked_sub(1)
                    .and_then(|i| texts.get(i))
                    .filter(|n| !n.is_empty())
                    .cloned(),
            ),
            Some(Err(_)) => None,
        };
        if i.operands[2] & 1 != 0 {
            // The global file's table. This file may be the global file, so its own entry
            // must not change either.
            return vec![TreeName::Unknown, TreeName::Entry(entry)];
        }
        match entry {
            // No name: the VM looks nothing up.
            Some(None) => Vec::new(),
            Some(Some(n)) => vec![TreeName::Known(n)],
            None => vec![TreeName::Unknown],
        }
    }

    /// The trees a Run Functional Tree instruction `i` may run in the original: the
    /// action each of this file's definitions has for its function.
    fn functional_callees(
        &self,
        i: &sims_formats::behavior::Instruction,
    ) -> impl Iterator<Item = u16> + '_ {
        functional_callback(i)
            .zip(self.original_callbacks.as_ref())
            .into_iter()
            .flat_map(|(slot, c)| c.actions_at(slot).into_values())
            .filter(|&id| id != 0)
    }

    /// Whether instruction `i` may run code outside this file's private trees, which
    /// the lift does not see:
    /// - a global or semi-global tree, called by number;
    /// - a tree found by name, which may be another file's when this one has no match;
    /// - a callback run by function, from whichever object is the stack object;
    /// - callbacks a primitive runs ([`runs_callbacks`]): a created, moved or
    ///   removed object's, its container's, or a cancelled action's target's (any of
    ///   which may be another object).
    ///
    /// Such code may run on this thread with this object as owner, so it may run any
    /// of this file's trees by name, create an object, or read any of its data.
    fn runs_shared_code(&self, i: &sims_formats::behavior::Instruction) -> bool {
        (i.opcode >= 0x100 && !PRIVATE_TREES.contains(&i.opcode))
            || i.opcode == RUN_FUNCTIONAL_TREE
            || runs_callbacks(i)
            || !self.names_run(i, &self.original_strings).is_empty()
            || self
                .direct_named_callees(i)
                .iter()
                .any(|id| !PRIVATE_TREES.contains(id))
    }

    /// Whether the rebuilt object gives code running with it as owner
    /// ([`Self::runs_shared_code`]) the same environment: every resource as the VM
    /// loads it, tree labels and `GLOB` link, text tables, sounds, definitions and
    /// callback tables. The `GLOB` chunk is compared by the name it links (in
    /// `original_lookup`), as the catalog reads it: its NUL-terminated and length-prefixed
    /// forms link the same file, and no primitive reads its bytes.
    fn same_owner_environment(&self, recompiled: &RecompiledFile) -> bool {
        let not_glob = |((tag, _), _): &(&([u8; 4], u16), &Vec<Vec<u8>>)| tag != b"GLOB";
        self.original_resources
            .iter()
            .filter(not_glob)
            .eq(recompiled.resources.iter().filter(not_glob))
            && self.original_lookup == recompiled.lookup
            && self.original_strings == recompiled.strings
            && self.original_sounds == recompiled.sounds
            && self.original_definitions.is_some()
            && self.original_definitions == recompiled.definitions
            && self.original_callbacks.is_some()
            && self.original_callbacks.as_ref().map(|c| &c.tables)
                == recompiled.callbacks.as_ref().map(|c| &c.tables)
    }

    /// The trees of this file instruction `i` may run in the original other than by
    /// number: [`Self::direct_named_callees`], and every private tree when it may run
    /// code outside them ([`Self::runs_shared_code`]).
    fn named_callees(&self, i: &sims_formats::behavior::Instruction) -> Vec<u16> {
        let mut out = self.direct_named_callees(i);
        if self.runs_shared_code(i) {
            out.extend(
                self.original_lookup
                    .names
                    .keys()
                    .copied()
                    .filter(|id| PRIVATE_TREES.contains(id)),
            );
        }
        out
    }

    /// The trees of this file instruction `i` may run by name in the original (the tree
    /// each name finds here, or every tree for a name not known here), by function, or
    /// or as callbacks a primitive runs ([`runs_callbacks`]).
    fn direct_named_callees(&self, i: &sims_formats::behavior::Instruction) -> Vec<u16> {
        let mut out = Vec::new();
        for name in self.names_run(i, &self.original_strings) {
            match name {
                TreeName::Known(n) => out.extend(self.original_lookup.local_hit(&n)),
                TreeName::Unknown => out.extend(self.original_lookup.names.keys().copied()),
                TreeName::Entry(_) => {}
            }
        }
        out.extend(self.functional_callees(i));
        if runs_callbacks(i)
            && let Some(c) = &self.original_callbacks
        {
            // The object whose callbacks run may be one of this file's definitions.
            out.extend(c.by_tree.keys().copied());
        }
        out
    }

    /// Whether `tree` sees the same constants, attribute count and callee shapes in the
    /// recompiled file as in the original (constants as [`live_context`] normalizes
    /// them).
    fn same_context_for(&self, tree: &BhavChunk, recompiled: &RecompiledFile) -> bool {
        let (a, b) = (&self.ctx_original, &recompiled.ctx);
        let callee = |c: &LiveContext, id: u16| {
            (
                c.callee_arities.as_ref().and_then(|m| m.get(&id).copied()),
                c.argless_callees.as_ref().map(|s| s.contains(&id)),
            )
        };
        a.my_attribute_count == b.my_attribute_count
            && self.attributes == recompiled.attributes
            && a.local_bcons == b.local_bcons
            && tree
                .instructions
                .iter()
                .filter(|i| i.opcode >= 0x100)
                .all(|i| callee(a, i.opcode) == callee(b, i.opcode))
    }

    /// Why `tree`'s strings may differ: a Show String (21) or Set Action String (50)
    /// naming a `STR#` table, or a private Dialog (36, `STR#` 301), whose table the
    /// recompiled object does not reproduce (its texts, per language, in order).
    fn string_gap(&self, tree: &BhavChunk, recompiled: &RecompiledFile) -> Option<String> {
        tree.instructions
            .iter()
            .filter_map(string_table_read)
            .find(|&id| {
                STRING_TAGS.iter().any(|tag| {
                    let key = (**tag, id);
                    self.original_strings.get(&key) != recompiled.strings.get(&key)
                })
            })
            .map(|id| format!("reads STR# {id}, which the decompiled object does not reproduce"))
    }

    /// Why `tree`'s sounds may differ: a Play Sound Event (primitive 23) naming an FWAV
    /// whose event the recompiled object does not reproduce.
    fn sound_gap(&self, tree: &BhavChunk, recompiled: &RecompiledFile) -> Option<String> {
        tree.instructions
            .iter()
            .filter(|i| i.opcode == PLAY_SOUND)
            .map(|i| u16::from_le_bytes([i.operands[0], i.operands[1]]))
            .find(|id| self.original_sounds.get(id) != recompiled.sounds.get(id))
            .map(|id| match self.sounds_skipped.get(&id) {
                Some(why) => format!("plays sound {id}: {why}"),
                None => format!("plays sound {id}, which the decompiled object does not reproduce"),
            })
    }

    fn resources_not_reproduced(&self, recompiled: &RecompiledFile) -> Vec<String> {
        self.original_resources
            .iter()
            .filter(|(key, data)| recompiled.resources.get(key) != Some(*data))
            .map(|((tag, id), _)| {
                if tag == b"OBJD"
                    && let Some(v) = self.variants.iter().find(|v| v.objd_id == *id)
                {
                    return format!("OBJD {id} (variant \"{}\")", v.name);
                }
                format!("{} {id}", String::from_utf8_lossy(tag))
            })
            .collect()
    }

    /// The fields of a `variant` member, or why it cannot be written this round.
    fn variant_fields(
        &self,
        v: &VariantModel,
        plan: &Plan,
    ) -> std::result::Result<Vec<String>, String> {
        if let Some(why) = &plan.variants_off {
            return Err(why.clone());
        }
        let mut fields = vec![
            format!("guid: {}", hex_u32(v.guid)),
            format!("price: {}", v.price),
        ];
        if let Some(d) = &v.description {
            fields.push(format!("description: \"{d}\""));
        }
        for (role, id, primary) in [
            ("init", v.init, self.primary_init),
            ("main", v.main, self.primary_main),
        ] {
            let tree = self.tree(id).filter(|t| t.omitted.is_none());
            let block = tree.and_then(|t| t.lifecycle.filter(|_| !plan.standalone.contains(&id)));
            if id == primary && (tree.is_none() || block.is_some()) {
                // The variant inherits the object's own init/main.
                continue;
            }
            match (tree, block) {
                (Some(t), None) if t.original.args <= 4 => {
                    fields.push(format!("{role}: {}", t.ident));
                }
                (Some(t), None) => {
                    return Err(format!(
                        "its {role} tree {id} takes {} arguments",
                        t.original.args
                    ));
                }
                (Some(_), Some(kind)) => {
                    return Err(format!(
                        "its {role} tree {id} is written as the object's {} block",
                        kind.keyword()
                    ));
                }
                (None, _) => {
                    return Err(format!(
                        "its {role} tree {id} is not a written private tree"
                    ));
                }
            }
        }
        Ok(fields)
    }

    /// Marks tree `id` as not writable at any level. Returns `false` if it already was.
    fn omit(&mut self, id: u16, message: &str) -> bool {
        match self.trees.iter_mut().find(|t| t.id == id) {
            Some(t) if t.omitted.is_none() => {
                t.omitted = Some(format!(
                    "it does not compile at any level: {}",
                    message.lines().next().unwrap_or_default()
                ));
                true
            }
            _ => false,
        }
    }
}

/// OBJD words (after the 32-bit version) a v2 `variant` sets: main, GUID low, GUID high,
/// price, catalog strings ID, init.
const VARIANT_WORDS: [usize; 6] = [3, 12, 13, 16, 39, OBJD_INIT_WORD];

/// The [`VARIANT_WORDS`] of `other` if it differs from `primary` in no other word.
fn variant_words(primary: &[u8], other: &[u8]) -> Option<[u16; 6]> {
    let words = |d: &[u8]| -> Vec<u16> {
        d.get(4..)
            .unwrap_or_default()
            .chunks(2)
            .map(|b| u16::from_le_bytes([b[0], b.get(1).copied().unwrap_or(0)]))
            .collect()
    };
    let (a, b) = (words(primary), words(other));
    let same_rest = primary.len() == other.len()
        && primary.get(..4) == other.get(..4)
        && a.len() > OBJD_INIT_WORD
        && a.iter()
            .zip(&b)
            .enumerate()
            .all(|(w, (x, y))| x == y || VARIANT_WORDS.contains(&w));
    same_rest.then(|| VARIANT_WORDS.map(|w| b[w]))
}

/// The `object "..."` name written for an OBJD label.
fn primary_object_name(label: &str) -> String {
    let name = clean_label(label);
    if name.is_empty() {
        "Decompiled Object".to_owned()
    } else {
        name
    }
}

/// The longest chunk label the IFF writer accepts.
const MAX_CHUNK_LABEL: usize = 63;

/// What two table names must not share: the compiler refers to a table by its label
/// and by aliases that differ in case and underscores.
fn name_key(label: &str) -> String {
    label
        .chars()
        .filter(|c| *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

impl Model {
    /// A tree is only as proven as the private trees it calls: a proven caller of a tree
    /// that is not proven (or that the original lacks but the recompiled object has, such
    /// as v2's own `init`) becomes inconclusive. Repeats until callers of callers settle.
    fn propagate_unproven_callees(
        &self,
        trees: &mut [DecompiledTree],
        recompiled: &RecompiledFile,
    ) {
        let proven = |c: &TreeCheck| matches!(c, TreeCheck::Identical | TreeCheck::Equivalent);
        loop {
            let status: BTreeMap<u16, bool> =
                trees.iter().map(|t| (t.id, proven(&t.check))).collect();
            let mut changed = false;
            for (t, model) in trees.iter_mut().zip(&self.trees) {
                if !proven(&t.check) {
                    continue;
                }
                let bad = model.original.instructions.iter().find_map(|ins| {
                    let direct = PRIVATE_TREES.contains(&ins.opcode).then_some(ins.opcode);
                    direct
                        .into_iter()
                        .chain(self.named_callees(ins))
                        .filter(|&callee| callee != t.id)
                        .find(|callee| !match status.get(callee) {
                            Some(&ok) => ok,
                            None => !recompiled.trees.contains_key(callee),
                        })
                });
                if let Some(callee) = bad {
                    t.check = TreeCheck::Inconclusive(format!(
                        "calls tree {callee}, which is not proven the same"
                    ));
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }
}

/// A name a primitive looks a tree up by.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TreeName {
    Known(Vec<u8>),
    /// A name from another file (the global file's or a running object's table).
    Unknown,
    /// This file's `STR#` 303 entry for a name read from another file's table (None
    /// when the table is not one the lift reads as plain text): compared only, since
    /// this file may be that other file.
    Entry(Option<Option<Vec<u8>>>),
}

/// What one file contributes to finding a tree by name (`sims-vm`
/// `Program::named_tree`): the VM searches the owner's file, its semi-global file and
/// the global file by exact name, then the three again ignoring ASCII case; two
/// matches in one file is an error.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NameLookup {
    /// Every tree's label as the VM loads it: the last BHAV chunk of each ID, deleted
    /// ones included.
    names: BTreeMap<u16, Vec<u8>>,
    /// The first `GLOB` chunk: the semi-global file the catalog links (none for an
    /// empty name), or its bytes when it does not parse.
    glob: std::result::Result<Option<String>, Vec<u8>>,
}

impl NameLookup {
    fn of(iff: &Iff) -> Self {
        Self {
            names: vm_kept_bhavs(iff)
                .chunks
                .into_iter()
                .map(|c| (c.id, iff.label_bytes(c).to_vec()))
                .collect(),
            glob: match iff.all(b"GLOB").next() {
                None => Ok(None),
                Some(c) => sims_formats::execution::global_link(iff.data(c))
                    .map_err(|_| iff.data(c).to_vec()),
            },
        }
    }

    /// One pass over this file: by exact name or ignoring case.
    fn find(&self, name: &[u8], exact: bool) -> std::result::Result<Option<u16>, ()> {
        let mut found = self.names.iter().filter(|(_, label)| {
            if exact {
                label.as_slice() == name
            } else {
                label.eq_ignore_ascii_case(name)
            }
        });
        match (found.next(), found.next()) {
            (Some(_), Some(_)) => Err(()),
            (first, _) => Ok(first.map(|(&id, _)| id)),
        }
    }

    /// Whether every lookup of `name` that consults this file gets the same result with
    /// `other` in its place, whether this file is the owner's, the semi-global or
    /// neither. The exact pass must agree; when it finds nothing here, the passes after
    /// it (the semi-global this file links, then this file ignoring case) must too.
    fn same_result(&self, other: &Self, name: &TreeName) -> bool {
        let name = match name {
            TreeName::Known(name) => name,
            TreeName::Unknown => return self == other,
            TreeName::Entry(_) => return true,
        };
        let exact = self.find(name, true);
        exact == other.find(name, true)
            && (exact != Ok(None)
                || (self.glob == other.glob && self.find(name, false) == other.find(name, false)))
    }

    /// The tree of this file a lookup of `name` can run.
    fn local_hit(&self, name: &[u8]) -> Option<u16> {
        match self.find(name, true) {
            Ok(Some(id)) => Some(id),
            Ok(None) => self.find(name, false).ok().flatten(),
            Err(()) => None,
        }
    }
}

/// Each tree an object definition registers as a callback: the definitions naming it (by
/// GUID, and which of the file's definitions with that GUID in the catalog's resource
/// order) and the callback slots, as action (true) or condition.
type CallbackSlots = BTreeMap<u16, BTreeSet<(u32, usize, usize, bool)>>;

/// An object file's callbacks, as the VM finds them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Callbacks {
    by_tree: CallbackSlots,
    /// Each definition's (GUID, nth with that GUID) callback table: (condition, action)
    /// per slot.
    tables: BTreeMap<(u32, usize), Vec<(u16, u16)>>,
}

impl Callbacks {
    /// The action each definition has in `slot` (0 past the table's end).
    fn actions_at(&self, slot: usize) -> BTreeMap<(u32, usize), u16> {
        self.tables
            .iter()
            .map(|(&key, table)| (key, table.get(slot).map_or(0, |&(_, action)| action)))
            .collect()
    }
}

/// The callback a Run Functional Tree instruction runs (`sims-vm`
/// `primitives/run_functional_tree.rs`); None when its function names none.
fn functional_callback(i: &sims_formats::behavior::Instruction) -> Option<usize> {
    if i.opcode != RUN_FUNCTIONAL_TREE {
        return None;
    }
    let function = i16::from_le_bytes([i.operands[0], i.operands[1]]);
    Some(match function {
        0..=7 => 0x12 + function as usize,
        8 => 0x1a,
        9 => 0x1b,
        10 => 0x0e,
        11 => 0x1c,
        12 => 0x10,
        13 => 0x11,
        14 => 0x1d,
        _ => return None,
    })
}

/// Where the VM finds each callback (`sims-vm` `program.rs`): the OBJf table of the
/// definition's chunk ID when there is one, else the definition's own words. The VM
/// keeps one table per chunk ID (the last definition of that ID in resource order), and
/// every definition with that ID uses it. None when the resource map, a definition or a
/// table does not parse.
fn callback_slots(iff: &Iff) -> Option<Callbacks> {
    let definitions = iff.resource_order(b"OBJD").ok()?;
    let mut by_chunk: BTreeMap<u16, Vec<(u16, u16)>> = BTreeMap::new();
    for chunk in &definitions {
        let data = iff.data(chunk);
        let functions = match iff.get(b"OBJf", chunk.id) {
            Some(table) => sims_formats::execution::ObjectFunctions::parse(iff.data(table))
                .ok()?
                .entries
                .iter()
                .map(|f| (f.condition, f.action))
                .collect(),
            None => DEFINITION_CALLBACKS
                .iter()
                .map(|&at| {
                    let b = |k: usize| data.get(at + k).copied().unwrap_or(0);
                    (0, u16::from_le_bytes([b(0), b(1)]))
                })
                .collect(),
        };
        by_chunk.insert(chunk.id, functions);
    }
    let mut out = Callbacks {
        by_tree: CallbackSlots::new(),
        tables: BTreeMap::new(),
    };
    let mut seen: BTreeMap<u32, usize> = BTreeMap::new();
    for chunk in &definitions {
        let guid = ObjectDefinition::parse(iff.data(chunk)).ok()?.guid;
        let nth = seen.entry(guid).or_default();
        let order = *nth;
        *nth += 1;
        let functions = by_chunk.get(&chunk.id)?.clone();
        for (slot, &(condition, action)) in functions.iter().enumerate() {
            for (tree, is_action) in [(action, true), (condition, false)] {
                if tree != 0 {
                    out.by_tree
                        .entry(tree)
                        .or_default()
                        .insert((guid, order, slot, is_action));
                }
            }
        }
        out.tables.insert((guid, order), functions);
    }
    Some(out)
}

/// The first OBJD's attribute count.
fn objd_attributes(iff: &Iff) -> Option<u16> {
    let objd = iff.chunks.iter().find(|c| &c.tag == b"OBJD")?;
    let at = 4 + OBJD_ATTRIBUTES_WORD * 2;
    let b = iff.data(objd).get(at..at + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

/// Entries an operand can address in one BCON table (7 bits of entry index).
const BCON_ADDRESSABLE: usize = 128;

/// Play Sound Event.
const PLAY_SOUND: u16 = 23;

/// The sound event each FWAV chunk names, as the VM reads it: the bytes up to the first
/// zero as Latin-1, the last chunk of an ID winning (`sims-vm/src/program.rs`).
fn fwav_sounds(iff: &Iff) -> BTreeMap<u16, String> {
    let mut out = BTreeMap::new();
    for c in iff.chunks.iter().filter(|c| &c.tag == b"FWAV") {
        let data = iff.data(c);
        let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
        out.insert(c.id, data[..end].iter().map(|&b| char::from(b)).collect());
    }
    out
}

/// The resources a tree can read through a primitive, keyed by tag and ID, as the VM
/// reads them (`sims-vm` `load_library_with_pool`), plus the trees and constants the
/// lift never writes ([`foreign_code`]):
/// - `BHAV`, `BCON`, `FCNS`, `TTAB`, `SLOT`: the last chunk of each ID in file order,
///   deleted ones included;
/// - `STR#`: every chunk of the ID in file order (the VM keeps the last one that
///   parses, deleted or not; comparing them all is stricter);
/// - the rest (`CTSS`, `CATS`, `CST`, `TTAs`, `GLOB`, `TPRP`, `OBJD`, `OBJf`, and
///   `BMP_` 2002): each resource of that key in resource order (live chunks; every
///   chunk of the tag in file order when the resource map does not parse).
fn resource_chunks(iff: &Iff) -> BTreeMap<([u8; 4], u16), Vec<Vec<u8>>> {
    const LAST_CHUNK: [&[u8; 4]; 5] = [b"BCON", b"FCNS", b"TTAB", b"SLOT", b"FWAV"];
    const EVERY_CHUNK: [&[u8; 4]; 1] = [b"STR#"];
    const RESOURCE_ORDER: [&[u8; 4]; 8] = [
        b"CTSS", b"CATS", b"\0CST", b"TTAs", b"GLOB", b"TPRP", b"OBJD", b"OBJf",
    ];
    let mut out: BTreeMap<([u8; 4], u16), Vec<Vec<u8>>> = BTreeMap::new();
    for c in &iff.chunks {
        if LAST_CHUNK.contains(&&c.tag) {
            if &c.tag == b"BCON" && PRIVATE_BCONS.contains(&c.id) {
                // Written by the lift and checked as the trees' constants.
                continue;
            }
            out.insert((c.tag, c.id), vec![iff.data(c).to_vec()]);
        } else if EVERY_CHUNK.contains(&&c.tag) {
            out.entry((c.tag, c.id))
                .or_default()
                .push(iff.data(c).to_vec());
        }
    }
    for tag in RESOURCE_ORDER {
        let chunks = iff
            .resource_order(tag)
            .unwrap_or_else(|_| iff.chunks.iter().filter(|c| &c.tag == tag).collect());
        for c in chunks {
            out.entry((c.tag, c.id))
                .or_default()
                .push(iff.data(c).to_vec());
        }
    }
    // The portrait bitmap the VM checks for (`load_library_with_pool`).
    let bitmaps = iff
        .resource_order(b"BMP_")
        .unwrap_or_else(|_| iff.chunks.iter().filter(|c| &c.tag == b"BMP_").collect());
    for c in bitmaps.into_iter().filter(|c| c.id == PORTRAIT_BITMAP) {
        out.entry((c.tag, c.id))
            .or_default()
            .push(iff.data(c).to_vec());
    }
    for c in vm_kept_bhavs(iff).chunks {
        if !PRIVATE_TREES.contains(&c.id) {
            out.insert((c.tag, c.id), vec![iff.data(c).to_vec()]);
        }
    }
    out
}

/// Whether instruction `i` may run object callbacks in the VM ([`CALLBACK_PRIMITIVES`]).
/// Dialog does when it builds a temporary person for a portrait (`sims-vm`
/// `dialog_portrait`, whose `init` runs): kinds 0 to 4 (operand 5) with icon mode 0
/// or 2 (operand 7 bits 1 to 3).
fn runs_callbacks(i: &sims_formats::behavior::Instruction) -> bool {
    if i.opcode == DIALOG {
        return i.operands[5] <= 4 && matches!((i.operands[7] >> 1) & 7, 0 | 2);
    }
    CALLBACK_PRIMITIVES.contains(&i.opcode)
}

/// The portrait bitmap ID the VM loads (`sims-vm` `program.rs` `PORTRAIT_BITMAP`).
const PORTRAIT_BITMAP: u16 = 2002;

/// Whether a resource key is code the lift never writes: a tree outside the private
/// range, or a constant table outside the private ones. This file's trees reach them
/// when it is another object's global or semi-global file.
fn foreign_code(key: &([u8; 4], u16)) -> bool {
    &key.0 == b"BHAV" || &key.0 == b"BCON"
}

/// Every object definition as the VM reads it, in resource order (None when the
/// resource map does not parse).
fn definition_data(iff: &Iff) -> Option<Vec<(u16, u16, Vec<u8>)>> {
    Some(
        iff.resource_order(b"OBJD")
            .ok()?
            .into_iter()
            .map(|c| (c.id, c.flags, iff.data(c).to_vec()))
            .collect(),
    )
}

#[derive(Default)]
struct RecompiledBehMeta {
    live_out_temps: BTreeMap<u16, u8>,
    merged_callee_temp_effects: BTreeMap<u16, (u8, u8)>,
    main_trees: Option<BTreeSet<u16>>,
}

struct CachedCompileState {
    base: crate::v2::lower::IncrementalV2Base,
    base_ctx: LiveContext,
    sounds: BTreeMap<u16, String>,
    resources: BTreeMap<([u8; 4], u16), Vec<Vec<u8>>>,
    definitions: Option<Vec<(u16, u16, Vec<u8>)>>,
    strings: BTreeMap<([u8; 4], u16), StringTexts>,
    attributes: Option<u16>,
    lookup: NameLookup,
    callbacks: Option<Callbacks>,
}

/// Updates `callee_arities` and `argless_callees` in `base_ctx` for `dirty_ids` using the exact
/// same rules as [`live_context`].
fn update_live_context_for_dirty_bhavs(
    base_ctx: &LiveContext,
    behaviors: &BTreeMap<u16, BhavChunk>,
    dirty_ids: &[u16],
) -> LiveContext {
    let mut ctx = base_ctx.clone();
    for &id in dirty_ids {
        if !PRIVATE_TREES.contains(&id) {
            continue;
        }
        let arity = behaviors.get(&id).and_then(|bhav| {
            if sims_formats::behavior::instruction_refused(id) || bhav.instructions.is_empty() {
                return None;
            }
            match bhav.format {
                0x8000 => Some(4usize),
                0x8001 => Some(usize::from(bhav.args.min(4))),
                0x8002 => Some(usize::from(bhav.args)),
                _ => None,
            }
        });
        if let Some(arities) = ctx.callee_arities.as_mut() {
            match arity {
                Some(n) => {
                    arities.insert(id, n);
                }
                None => {
                    arities.remove(&id);
                }
            }
        }
        if let Some(argless) = ctx.argless_callees.as_mut() {
            let is_argless = arity == Some(0) && behaviors.get(&id).is_some_and(|b| b.kind != 4);
            if is_argless {
                argless.insert(id);
            } else {
                argless.remove(&id);
            }
        }
    }
    ctx
}

/// Exact structural key for one candidate `BhavChunk` (excluding cosmetic label/revision).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct BhavCheckKey {
    format: u16,
    kind: u8,
    args: u8,
    locals: u16,
    instructions: Vec<(u16, u8, u8, [u8; 8])>,
    trailing: Vec<u8>,
}

impl BhavCheckKey {
    fn of(b: &BhavChunk) -> Self {
        Self {
            format: b.format,
            kind: b.kind,
            args: b.args,
            locals: b.locals,
            instructions: b
                .instructions
                .iter()
                .map(|i| (i.opcode, i.on_true, i.on_false, i.operands))
                .collect(),
            trailing: b.trailing.clone(),
        }
    }
}

/// Projected per-callee `LiveContext` slice for one callee opcode (`>= 256`).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CalleeCtxKey {
    opcode: u16,
    arity: Option<usize>,
    is_argless: bool,
    is_overwriter: bool,
    dead_args: Option<Vec<usize>>,
    temp_effect: Option<(u8, u8)>,
}

/// Exact cache key for [`Model::check_tree`], projected onto only the callee opcodes that appear
/// in the checked tree's original or candidate instructions so unrelated tree edits never evict
/// proven verdicts for untouched trees.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct TreeCheckKey {
    id: u16,
    candidate: BhavCheckKey,
    obj_ctx_id: usize,
    callees: Vec<CalleeCtxKey>,
    live_out_temps: u8,
    allow_locals_from_zero: bool,
}

type ObjCtxEntry = (
    usize,
    Option<BTreeMap<u16, Vec<i16>>>,
    Option<crate::verify::TextLocals>,
);

#[derive(Default)]
struct TreeCheckCache {
    /// Interned object-level context `(my_attribute_count, local_bcons, text_locals)`.
    obj_ctxs: Vec<ObjCtxEntry>,
    entries: BTreeMap<TreeCheckKey, TreeCheck>,
    #[cfg(test)]
    hits: usize,
    #[cfg(test)]
    misses: usize,
}

impl TreeCheckCache {
    fn intern_obj_ctx(&mut self, ctx: &LiveContext) -> usize {
        if let Some(pos) = self.obj_ctxs.iter().position(|(a, b, t)| {
            *a == ctx.my_attribute_count && *b == ctx.local_bcons && *t == ctx.text_locals
        }) {
            return pos;
        }
        let id = self.obj_ctxs.len();
        self.obj_ctxs.push((
            ctx.my_attribute_count,
            ctx.local_bcons.clone(),
            ctx.text_locals.clone(),
        ));
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn make_key(
        &mut self,
        id: u16,
        original_callees: &[u16],
        candidate: &BhavChunk,
        ctx: &LiveContext,
        merged_temp_effects: Option<&BTreeMap<u16, (u8, u8)>>,
        live_out_temps: u8,
        allow_locals_from_zero: bool,
    ) -> TreeCheckKey {
        let obj_ctx_id = self.intern_obj_ctx(ctx);
        let mut opcodes: Vec<u16> = Vec::with_capacity(original_callees.len() + 4);
        opcodes.extend_from_slice(original_callees);
        for ins in &candidate.instructions {
            if ins.opcode >= 256 {
                opcodes.push(ins.opcode);
            }
        }
        opcodes.sort_unstable();
        opcodes.dedup();
        let callees = opcodes
            .into_iter()
            .map(|opcode| CalleeCtxKey {
                opcode,
                arity: ctx
                    .callee_arities
                    .as_ref()
                    .and_then(|m| m.get(&opcode).copied()),
                is_argless: ctx
                    .argless_callees
                    .as_ref()
                    .is_some_and(|s| s.contains(&opcode)),
                is_overwriter: ctx
                    .last_result_overwriters
                    .as_ref()
                    .is_some_and(|s| s.contains(&opcode)),
                dead_args: ctx
                    .dead_args
                    .as_ref()
                    .and_then(|m| m.get(&opcode))
                    .map(|s| s.iter().copied().collect()),
                temp_effect: merged_temp_effects.and_then(|m| m.get(&opcode).copied()),
            })
            .collect();
        TreeCheckKey {
            id,
            candidate: BhavCheckKey::of(candidate),
            obj_ctx_id,
            callees,
            live_out_temps,
            allow_locals_from_zero,
        }
    }

    fn get(&mut self, key: &TreeCheckKey) -> Option<&TreeCheck> {
        let hit = self.entries.get(key);
        #[cfg(test)]
        if hit.is_some() {
            self.hits += 1;
        } else {
            self.misses += 1;
        }
        hit
    }

    fn insert(&mut self, key: TreeCheckKey, check: TreeCheck) {
        self.entries.insert(key, check);
    }
}

struct RecompiledFile {
    /// The whole compiled object.
    iff_bytes: Vec<u8>,
    trees: BTreeMap<u16, BhavChunk>,
    ctx: LiveContext,
    sounds: BTreeMap<u16, String>,
    resources: BTreeMap<([u8; 4], u16), Vec<Vec<u8>>>,
    definitions: Option<Vec<(u16, u16, Vec<u8>)>>,
    strings: BTreeMap<([u8; 4], u16), StringTexts>,
    attributes: Option<u16>,
    lookup: NameLookup,
    callbacks: Option<Callbacks>,
    beh_meta: std::cell::OnceCell<RecompiledBehMeta>,
}

/// A string table as the VM reads it: its US English texts in order when the VM's
/// reading is plain ([`plain_string_table`]), else every chunk of its tag and ID as
/// stored (flags and bytes), so that only an identical table compares equal. Comments
/// and the table's encoding are not observable.
type StringTexts = std::result::Result<Vec<Vec<u8>>, Vec<(u16, Vec<u8>)>>;

/// The string table instruction `i` shows text from: Show String (21) and Set Action
/// String (50) name one; a private Dialog (36) of an ordinary kind (0 to 4, operand 5's
/// low 7 bits) reads `STR#` 301 for its nonzero string operands (0 to 4, 6). One that
/// names none reads no table, and the other kinds (pickers and panels, `sims-vm`
/// `primitives/dialog.rs`) return before any text is formatted.
fn string_table_read(i: &sims_formats::behavior::Instruction) -> Option<u16> {
    match i.opcode {
        21 | 50 => Some(u16::from_le_bytes([i.operands[0], i.operands[1]])),
        // Run Tree By Name reads its name from this file's table unless byte 2 bit 0
        // picks the global file's.
        RUN_TREE_BY_NAME
            if i.operands[2] & 1 == 0
                && u16::from_le_bytes([i.operands[0], i.operands[1]]) == TREE_NAMES_TABLE =>
        {
            Some(TREE_NAMES_TABLE)
        }
        36 if i.operands[5] & 0x7f <= 4
            && [0, 1, 2, 3, 4, 6].iter().any(|&k| i.operands[k] != 0) =>
        {
            Some(301)
        }
        _ => None,
    }
}

/// The `STR#` tables the trees show text from that a v2 `strings` member can write (the
/// table's US English entries, each text one a v2 string literal spells), and those it
/// cannot, with why.
fn strings_models(iff: &Iff, trees: &[TreeModel]) -> (Vec<StringsModel>, Vec<(u16, String)>) {
    let ids: BTreeSet<u16> = trees
        .iter()
        .flat_map(|t| t.original.instructions.iter().filter_map(string_table_read))
        .collect();
    let mut used = BTreeSet::new();
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    for id in ids {
        if !iff.chunks.iter().any(|c| &c.tag == b"STR#" && c.id == id) {
            continue;
        }
        let (texts, mac_resource) = match plain_string_table(iff, b"STR#", id) {
            Ok((_, texts)) => (
                texts
                    .iter()
                    .map(|t| sims_formats::strings::decode_verbatim(t, 1))
                    .collect::<Vec<String>>(),
                false,
            ),
            Err(why) => match mac_string_table(iff, id) {
                Some(texts) => (texts, true),
                None => {
                    skipped.push((id, why.to_owned()));
                    continue;
                }
            },
        };
        // A v2 literal spells no other control character, and the table encoder takes no NUL.
        let spellable = |t: &String| {
            !t.chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        };
        // A table with no entries at all is written empty (one with entries and none
        // in US English is not plain).
        if !texts.iter().all(spellable) {
            skipped.push((
                id,
                "a text holds a control character a v2 string does not spell".to_owned(),
            ));
            continue;
        }
        let Some(chunk) = iff.get(b"STR#", id) else {
            continue;
        };
        let entries = texts
            .into_iter()
            .enumerate()
            .map(|(n, text)| (string_entry_name(&text, n + 1, &mut used), text))
            .collect();
        out.push(StringsModel {
            id,
            label: chunk.label.trim().to_owned(),
            mac_resource,
            entries,
        });
    }
    (out, skipped)
}

/// The one chunk the VM reads table `tag` `id` from and its US English texts in the
/// order it reads them, when that reading is plain; else why not. Plain means what
/// `sims-vm` (`program.rs`: `unported_strings`, `english_fallback`, `loaded_order`) and
/// the original's loader agree on, read the simple way:
/// - one chunk of the tag and ID, not deleted, the one the resource map gives;
/// - flag 0x10 (the loader byte-swaps the header of a resource without it);
/// - format -1, -2 or -3 with a count from 0 to 0x7fff;
/// - US English entries in one run, unless there are none at all (the loader puts a
///   later run of a language in front of the earlier ones, and reads a table with
///   entries and none in English again for English).
fn plain_string_table<'a>(
    iff: &'a Iff,
    tag: &[u8; 4],
    id: u16,
) -> std::result::Result<(&'a sims_formats::iff::Chunk, Vec<Vec<u8>>), &'static str> {
    let mut chunks = iff.chunks.iter().filter(|c| &c.tag == tag && c.id == id);
    let (Some(chunk), None) = (chunks.next(), chunks.next()) else {
        return Err("the file has more than one chunk of its ID");
    };
    if chunk.flags & sims_formats::iff::DELETED != 0 {
        return Err("its chunk is marked deleted");
    }
    if iff.map_error().is_some() || !iff.get(tag, id).is_some_and(|c| c.offset == chunk.offset) {
        return Err("the resource map does not name its chunk");
    }
    if iff.resource_flags(chunk) & 0x10 == 0 {
        return Err("its resource lacks flag 0x10, so the loader byte-swaps its header");
    }
    let data = iff.data(chunk);
    let word = |at: usize| {
        data.get(at..at + 2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
    };
    if !matches!(word(0), Some(-3..=-1)) || !word(2).is_some_and(|n| n >= 0) {
        return Err("its format or count is one the loader reads another way");
    }
    let table = StringTable::parse(data).map_err(|_| "it does not parse")?;
    let english: Vec<usize> = table
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.language == 1)
        .map(|(n, _)| n)
        .collect();
    if english.is_empty() && !table.entries.is_empty() {
        return Err("it has entries and none in US English, which the loader reads again");
    }
    if english.windows(2).any(|w| w[1] != w[0] + 1) {
        return Err("its US English entries are not in one run");
    }
    let texts = english
        .into_iter()
        .map(|n| table.entries[n].raw_text.clone())
        .collect();
    Ok((chunk, texts))
}

/// The texts of `STR#` `id` when it is a classic Mac resource that a `#[mac_resource]`
/// table writes back byte for byte, else None. The original's loader byte-swaps the header
/// of a resource without flag 0x10 and reads the rest its own way (`sims-vm`
/// `unported_strings`); a rebuilt table of the same bytes and flags reads the same, however
/// that is. So the chunk must be the one the map names, not deleted, with flags 0 in its
/// header and in the map, and the table built from its texts must be its exact bytes
/// (each text spelled back to the same bytes, no byte after the last). Never table 301:
/// dialogs add their texts to it, so v2 writes it in the plain layout only.
fn mac_string_table(iff: &Iff, id: u16) -> Option<Vec<String>> {
    if id == 301 {
        return None;
    }
    let mut chunks = iff
        .chunks
        .iter()
        .filter(|c| &c.tag == b"STR#" && c.id == id);
    let (Some(chunk), None) = (chunks.next(), chunks.next()) else {
        return None;
    };
    if chunk.flags != 0
        || iff.resource_flags(chunk) != 0
        || iff.map_error().is_some()
        || !iff
            .get(b"STR#", id)
            .is_some_and(|c| c.offset == chunk.offset)
    {
        return None;
    }
    let data = iff.data(chunk);
    let table = StringTable::parse(data).ok()?;
    if table.format != sims_formats::strings::Format::MacResource {
        return None;
    }
    let texts: Vec<String> = table
        .entries
        .iter()
        .map(|e| sims_formats::strings::decode_verbatim(&e.raw_text, 1))
        .collect();
    let rebuilt = crate::ir::StringTableChunk::new(
        *b"STR#",
        id,
        chunk.label.trim(),
        crate::ir::StringFormat::MacResource,
        texts.iter().map(crate::ir::StringEntry::english).collect(),
    );
    (crate::encode::encode_string_table(&rebuilt).ok()? == data).then_some(texts)
}

/// A `strings` entry name from its text: its first words in snake case, else `s<N>`
/// (`n` is the entry's number from 1), unique within the object.
fn string_entry_name(text: &str, n: usize, used: &mut BTreeSet<String>) -> String {
    const RESERVED: &[&str] = &[
        "if",
        "else",
        "let",
        "return",
        "true",
        "false",
        "self",
        "sim",
        "while",
        "loop",
        "match",
        "fn",
        "tree",
        "const",
        "state",
        "strings",
        "for",
        "in",
        "break",
        "continue",
        "raw",
        "defer",
        "repeat",
        "sound",
        "object",
        "mod",
        "use",
        "pub",
        "enum",
        "struct",
        "stack_obj",
        "temp",
        "param",
        "local",
        "none",
        "some",
    ];
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '$' && c != ':')
        .filter(|w| {
            !w.is_empty() && !w.contains('$') && w.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .take(4)
        .map(str::to_ascii_lowercase)
        .collect();
    let mut name = words.join("_");
    name.truncate(32);
    let name = name.trim_end_matches('_').to_owned();
    let base = if name.is_empty()
        || name.starts_with(|c: char| c.is_ascii_digit())
        || RESERVED.contains(&name.as_str())
    {
        format!("s{n}")
    } else {
        name
    };
    let mut candidate = base.clone();
    if used.contains(&candidate) {
        candidate = format!("{base}_{n}");
    }
    let mut k = 2;
    while used.contains(&candidate) {
        candidate = format!("{base}_{n}_{k}");
        k += 1;
    }
    used.insert(candidate.clone());
    candidate
}

/// The chunks a text read can resolve: `STR#`, the catalog's `CTSS`, and the legacy
/// `CST` the loader falls back on when a file has no `STR#` of the id.
const STRING_TAGS: [&[u8; 4]; 3] = [b"STR#", b"CTSS", b"\0CST"];

/// Each text table, by tag and ID ([`StringTexts`]).
fn string_texts(iff: &Iff) -> BTreeMap<([u8; 4], u16), StringTexts> {
    let keys: BTreeSet<([u8; 4], u16)> = iff
        .chunks
        .iter()
        .filter(|c| STRING_TAGS.contains(&&c.tag))
        .map(|c| (c.tag, c.id))
        .collect();
    keys.into_iter()
        .map(|(tag, id)| {
            let texts = plain_string_table(iff, &tag, id)
                .map(|(_, texts)| texts)
                .map_err(|_| {
                    iff.chunks
                        .iter()
                        .filter(|c| c.tag == tag && c.id == id)
                        .map(|c| (c.flags, iff.data(c).to_vec()))
                        .collect()
                });
            ((tag, id), texts)
        })
        .collect()
}

/// Removes bytes that these v2 spellings drop and the VM never reads. Leave the
/// tree unchanged when any record could hold the extended arguments to an inline call.
fn without_unused_operands<'a>(tree: &'a BhavChunk, ctx: &LiveContext) -> Cow<'a, BhavChunk> {
    let canonical = |i: &sims_formats::behavior::Instruction| {
        let mut operands = i.operands;
        match i.opcode {
            // Animate reads byte 2 only with flag 0x20 (the VM's store_event).
            44 if operands[5] & 0x20 == 0 => operands[2] = 0,
            50 => operands = canonicalize_primitive_operands(i.opcode, operands),
            _ => {}
        }
        operands
    };
    if !tree.instructions.iter().any(|i| canonical(i) != i.operands)
        || tree.instructions.iter().any(|i| {
            i.opcode >= 256
                && i.operands != [0xFF; 8]
                && ctx
                    .callee_arities
                    .as_ref()
                    .and_then(|arities| arities.get(&i.opcode))
                    .is_none_or(|&arity| arity > 4)
        })
    {
        return Cow::Borrowed(tree);
    }
    let mut tree = tree.clone();
    for i in &mut tree.instructions {
        i.operands = canonical(i);
    }
    Cow::Owned(tree)
}

enum Failure {
    /// The v2 front end rejected the source (line in the generated text).
    V2 {
        line: Option<usize>,
        message: String,
    },
    /// The `.air` compiler rejected the lowered source (the tree it was in).
    Air { tree: Option<u16>, message: String },
    /// A [`try_drop_callee_inherit`] trial exhausted its build budget.
    Budget,
}

/// Whether `b` is `a` plus one trailing node nothing can reach: the `return true;` v2
/// adds after a `raw` body, which it cannot see always returns. Only node 0 is an entry
/// unless the tree is indexed (kind 4), so a node no edge names never runs.
///
/// The node must also be unread and must not change a fault: every edge of `a` stays
/// in range (an out-of-range target faults with the tree's node count), and the last
/// no call's inline arguments could run on into the appended node
/// (`sims-vm/src/interpreter.rs`, the argument copy past the operand bytes).
fn same_but_unreachable_tail(a: &BhavChunk, b: &BhavChunk, ctx: &LiveContext) -> bool {
    let n = a.instructions.len();
    let header = |x: &BhavChunk| (x.format, x.kind, x.args, x.locals);
    let Ok(tail) = u8::try_from(n) else {
        return false;
    };
    n > 0
        && a.kind != 4
        && header(a) == header(b)
        && b.instructions.len() == n + 1
        && a.instructions.iter().zip(&b.instructions).all(|(x, y)| {
            (x.opcode, x.on_true, x.on_false, x.operands)
                == (y.opcode, y.on_true, y.on_false, y.operands)
        })
        && a.instructions.iter().all(|i| {
            [i.on_true, i.on_false]
                .iter()
                .all(|&t| t < tail || t >= 0xfd)
        })
        && a.instructions.iter().enumerate().all(|(i, ins)| {
            // Bytes the original holds from this call's operands to its last node.
            let available = 8 + 12 * (n - 1 - i);
            ins.opcode < 0x100
                || ins.operands == [0xff; 8]
                || ctx
                    .callee_arities
                    .as_ref()
                    .and_then(|m| m.get(&ins.opcode))
                    .is_some_and(|&argc| argc * 2 <= available)
        })
}

/// The checker context for a file: its private arities plus the library's, its private
/// constant tables, and its argument-free private trees.
fn live_context(iff: &Iff, library: &BTreeMap<u16, usize>) -> LiveContext {
    let private = bhav_arities_in_range(iff, PRIVATE_TREES);
    let mut arities = library.clone();
    arities.extend(private.iter().map(|(&k, &v)| (k, v)));
    let mut bcons = BTreeMap::new();
    for c in iff.chunks.iter().filter(|c| &c.tag == b"BCON") {
        if PRIVATE_BCONS.contains(&c.id)
            && let Ok(values) = sims_formats::execution::constants(iff.data(c))
        {
            bcons.insert(c.id, values);
        }
    }
    // What an operand can read: entries past 127 have no address, and an empty table
    // reads like a missing one (`sims-vm/src/program.rs`, `Program::constant`).
    let bcons: BTreeMap<u16, Vec<i16>> = bcons
        .into_iter()
        .filter_map(|(id, mut values)| {
            values.truncate(BCON_ADDRESSABLE);
            (!values.is_empty()).then_some((id, values))
        })
        .collect();
    let mut argless = BTreeSet::new();
    for c in vm_kept_bhavs(iff).chunks {
        if PRIVATE_TREES.contains(&c.id)
            && private.get(&c.id) == Some(&0)
            && let Ok(t) = lift_bhav(c.id, &c.label, iff.data(c))
            && t.kind != 4
        {
            argless.insert(c.id);
        }
    }
    LiveContext {
        callee_arities: Some(arities),
        local_bcons: Some(bcons),
        argless_callees: Some(argless),
        ..LiveContext::default()
    }
}

/// The dedented body lines of the one `tree ... { ... }` in lifted `.air` text.
fn tree_body(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let Some(head) = lines
        .iter()
        .position(|l| l.starts_with("tree ") && l.trim_end().ends_with('{'))
    else {
        return Vec::new();
    };
    let close = lines
        .iter()
        .rposition(|l| l.trim_end() == "}")
        .filter(|&i| i > head)
        .unwrap_or(lines.len());
    dedent(&lines[head + 1..close])
}

/// The tree whose `tree N "..."` header most recently precedes 1-based `line` of `air`.
fn air_tree_at_line(air: &str, line: usize) -> Option<u16> {
    air.lines()
        .take(line)
        .filter_map(|l| l.strip_prefix("tree "))
        .filter_map(|rest| rest.split_whitespace().next()?.parse().ok())
        .last()
}

/// A tree identifier: the label in `snake_case` plus the ID, so it never collides with
/// a builtin, a helper, or another tree.
fn unique_ident(label: &str, id: u16, used: &mut BTreeSet<String>) -> String {
    let base = snake_case_ident(label);
    let base = if base.starts_with("tree_") || base.len() > 40 {
        "tree".to_owned()
    } else {
        base
    };
    let mut ident = format!("{base}_{id}");
    while !used.insert(ident.clone()) {
        ident.push('_');
    }
    ident
}

fn metadata_ident(label: &str) -> Option<String> {
    let ident = snake_case_ident(label.trim_end_matches('\0'));
    if ident == "tree_" {
        return None;
    }
    let ident = match ident.as_str() {
        "true" | "false" | "if" | "match" | "self" | "sim" | "temp" | "stack_obj" => {
            format!("{ident}_")
        }
        _ => ident,
    };
    Some(ident)
}

fn unique_metadata_ident(label: &str, id: u16, used: &mut BTreeSet<String>) -> Option<String> {
    let mut ident = metadata_ident(label)?;
    if !used.insert(ident.clone()) {
        ident.push_str(&format!("_{id}"));
        while !used.insert(ident.clone()) {
            ident.push('_');
        }
    }
    Some(ident)
}

fn bcon_entries(iff: &Iff, id: u16, values: Vec<i16>) -> Vec<(String, i16)> {
    let str_labels = iff
        .get(b"STR#", id)
        .and_then(|c| StringTable::parse_chunk(iff.data(c), c.flags).ok());
    let trcn_labels = iff
        .get(b"TRCN", id)
        .and_then(|c| trcn_labels(iff.data(c), values.len()))
        .unwrap_or_default();
    let mut used: BTreeSet<String> = (0..values.len()).map(|i| format!("e{i}")).collect();
    values
        .into_iter()
        .enumerate()
        .map(|(i, value)| {
            let trcn = trcn_labels.get(i).and_then(|s| metadata_ident(s));
            let name = trcn
                .or_else(|| metadata_ident(str_labels.as_ref()?.get(i, 1)?))
                .filter(|ident| used.insert(ident.clone()))
                .unwrap_or_else(|| format!("e{i}"));
            (name, value)
        })
        .collect()
}

/// TRCN stores an ordered label and comment per BCON entry. Version 2 uses
/// length-prefixed strings. Earlier versions use padded C strings.
fn trcn_labels(data: &[u8], limit: usize) -> Option<Vec<String>> {
    fn string<'a>(data: &mut &'a [u8], version: u32, pad_even: bool) -> Option<&'a [u8]> {
        if version < 2 {
            let len = data.iter().position(|&b| b == 0)?;
            let padded = (len % 2 == 0) == pad_even;
            let (field, rest) = data.split_at_checked(len + 1 + usize::from(padded))?;
            *data = rest;
            return field.get(..len);
        }
        let mut len = 0u32;
        for shift in (0..=28).step_by(7) {
            let (&byte, rest) = data.split_first()?;
            *data = rest;
            if shift == 28 && byte > 7 {
                return None;
            }
            len |= u32::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                let (field, rest) = data.split_at_checked(len as usize)?;
                *data = rest;
                return Some(field);
            }
        }
        None
    }

    let (header, mut data) = data.split_at_checked(16)?;
    let version = u32::from_le_bytes(header[4..8].try_into().ok()?);
    if header[..4] != [0; 4] || version > 2 {
        return None;
    }
    let count = u32::from_le_bytes(header[12..16].try_into().ok()?) as usize;
    let mut labels = Vec::new();
    for i in 0..count.min(limit) {
        data = data.get(8..)?; // flags, unknown
        let label = string(&mut data, version, i == 0 || version == 0)?;
        string(&mut data, version, true)?;
        if version > 0 {
            data = data.get(5..)?; // range flag and bounds
        }
        labels.push(sims_formats::strings::decode(label, 1));
    }
    Some(labels)
}

/// A tree's label as written (escaped by [`v2_string_literal`]): the whole label, since
/// Run Tree By Name compares all of it. One the compiler cannot store (a control
/// character, a character outside Windows-1252, more than 63 bytes) is cleaned and cut to
/// fit, and the tree is left unproven by its label.
fn tree_label(label: &str) -> String {
    let fits = !label.chars().any(char::is_control)
        && sims_formats::far::encode_name(label).is_some_and(|b| b.len() <= 63);
    if fits {
        return label.to_owned();
    }
    let mut cleaned = clean_label(label);
    cleaned.truncate(63);
    cleaned
}

/// A chunk label as a v2 string body: printable ASCII only, quotes and backslashes dropped.
fn clean_label(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .filter(|&c| c != '"' && c != '\\')
        .collect();
    cleaned.trim().to_owned()
}

/// The `extern bcon library_consts` entry name for a non-private constant address.
fn library_bcon_name(addr: u16) -> Option<String> {
    let (table, entry) = (addr >> 7, addr & 0x7F);
    match table {
        0..=63 => None,
        64..=127 => Some(format!("s{}_{entry}", 8192 + (table - 64))),
        128..=191 => Some(format!("g{}_{entry}", 256 + (table - 128))),
        // No table: the VM reads nothing there (`Program::constant`).
        _ => None,
    }
}

/// Whether a body reads mostly the Sim (`my.motive`, `my.person`, `my.person[temp]`) and
/// the object as the stack object (`stack.attr`), as interaction trees do. Only a Sim tree
/// names `my.person[temp[k]]` (`sim.person[temp[k]]`).
fn prefers_sim_context(body: &[Stmt]) -> bool {
    let (mut sim, mut obj) = (0usize, 0usize);
    walk_stmts(body, &mut |s| {
        for op in stmt_operands(s) {
            if let OperandRef::Direct(o) = op {
                match (o.scope, o.index) {
                    // `my.id` is `sim` in one context and `self` in the other.
                    (3, 11) => {}
                    (1 | 14 | 16 | 18 | 30, _) => sim += 1,
                    (0 | 3, _) => obj += 1,
                    _ => {}
                }
            }
        }
    });
    sim > obj
}

// ---------------------------------------------------------------------------------------
// AST walking
// ---------------------------------------------------------------------------------------

/// The local `s` saves `stack_obj` into (`local[a] := stack_obj`).
fn self_save_local(s: &Stmt) -> Option<i16> {
    match s {
        Stmt::Assign {
            lhs: OperandRef::Direct(Operand { scope: 25, index }),
            op: AssignOp::Set,
            rhs:
                OperandRef::Direct(Operand {
                    scope: 10,
                    index: 0,
                }),
            ..
        } => Some(*index),
        _ => None,
    }
}

/// `local[v] := 0; while set_to_next(person|all, dest: local[v]) { .. } stack_obj :=
/// local[a];`, the loop v2 writes for `for x in lot.sims()` / `lot.objects()`.
struct ForEachParts<'a> {
    /// The local `stack_obj` is restored from.
    saved: i16,
    /// `set_to_next` mode: 1 = people, 0 = all objects.
    mode: u8,
    /// Whether `stack_obj` itself is the cursor (no loop local).
    stack_cursor: bool,
    body: &'a [Stmt],
}

fn for_each_parts<'a>(init: &Stmt, w: &'a Stmt, restore: &Stmt) -> Option<ForEachParts<'a>> {
    let Stmt::Assign {
        lhs: rl,
        op: AssignOp::Set,
        rhs: rr,
        ..
    } = restore
    else {
        return None;
    };
    let saved = direct_local(rr)?;
    if !is_operand(rl, 10, 0) {
        return None;
    }
    for_each_core(init, w, Some(saved)).map(|(mode, stack_cursor, body)| ForEachParts {
        saved,
        mode,
        stack_cursor,
        body,
    })
}

fn direct_local(r: &OperandRef) -> Option<i16> {
    match r {
        OperandRef::Direct(Operand { scope: 25, index }) => Some(*index),
        _ => None,
    }
}

/// Whether a body may assign `stack_obj` (`verify.rs` lists the primitives that write it).
fn assigns_stack_obj(body: &[Stmt]) -> bool {
    fn prim_moves(p: &PrimitiveCall) -> bool {
        match unpadded(p) {
            // Searches and creations select what they find or make.
            PrimitiveCall::FindBestInteraction
            | PrimitiveCall::FindBestObject { .. }
            | PrimitiveCall::MakeNewCharacter { .. }
            | PrimitiveCall::CreateObject { .. } => true,
            PrimitiveCall::ExprRaw { lhs, operator, .. } => {
                is_operand(lhs, 10, 0)
                    && (assign_op_of(*operator).is_some()
                        || matches!(
                            compare_op_of(*operator),
                            Some(CompareOp::IncLt | CompareOp::DecGt)
                        ))
            }
            PrimitiveCall::Random { dst, .. } | PrimitiveCall::GetDirectionTo { dst, .. } => {
                is_operand(dst, 10, 0)
            }
            PrimitiveCall::Relationship { value, .. } => is_operand(value, 10, 0),
            // Without bit 7 the step writes `stack_obj`, whatever `dest` says.
            PrimitiveCall::SetToNext { mode, dest, .. } => {
                mode & 0x80 == 0 || dest.as_ref().is_some_and(|d| is_operand(d, 10, 0))
            }
            _ => false,
        }
    }
    // An unparsed node of an opcode that can write `stack_obj` (expression, random,
    // direction, searches, new character, relationship, set-to-next, create) may.
    fn raw_moves(opcode: u16) -> bool {
        matches!(opcode, 2 | 8 | 12 | 14 | 19 | 26 | 31 | 42)
    }
    fn cond_moves(c: &Condition) -> bool {
        match c {
            Condition::Primitive { prim, .. } => prim_moves(prim),
            Condition::RawOp { opcode, .. } => raw_moves(*opcode),
            Condition::Compare {
                lhs,
                op: CompareOp::IncLt | CompareOp::DecGt,
                ..
            } => is_operand(lhs, 10, 0),
            Condition::Not(inner) => cond_moves(inner),
            _ => false,
        }
    }
    let mut found = false;
    walk_stmts(body, &mut |s| {
        found |= match s {
            Stmt::Assign { lhs, .. } => is_operand(lhs, 10, 0),
            Stmt::Primitive { prim, .. } => prim_moves(prim),
            Stmt::RawOp { opcode, .. } | Stmt::InlineRawOp { opcode, .. } => raw_moves(*opcode),
            Stmt::If { cond, .. } | Stmt::While { cond, .. } => cond_moves(cond),
            _ => false,
        };
    });
    found
}

fn is_operand(r: &OperandRef, scope: u8, index: i16) -> bool {
    matches!(r, OperandRef::Direct(o) if o.scope == scope && o.index == index)
}

/// `local[v] := 0; while set_to_next(mode, dest: local[v]) { body }`: the mode, whether the
/// cursor is `stack_obj` itself (v2 PR F's zero-local form, `stack_obj := 0; while
/// set_to_next(mode, dest: stack_obj)`), and the body, when the body names neither `local[v]`
/// nor the local `stack_obj` is saved in.
fn for_each_core<'a>(
    init: &Stmt,
    w: &'a Stmt,
    saved: Option<i16>,
) -> Option<(u8, bool, &'a [Stmt])> {
    let local = direct_local;
    let Stmt::Assign {
        lhs: il,
        op: AssignOp::Set,
        rhs: ir,
        ..
    } = init
    else {
        return None;
    };
    // A labelled loop keeps its label: a jump inside may name it.
    let Stmt::While {
        cond,
        body,
        label: None,
        ..
    } = w
    else {
        return None;
    };
    // `None`: v2 PR F's zero-local form, with `stack_obj` itself as the cursor.
    let var = if is_operand(il, 10, 0) {
        None
    } else {
        Some(local(il)?)
    };
    if !is_operand(ir, 7, 0) || (var.is_some() && saved == var) {
        return None;
    }
    let Condition::Primitive {
        prim:
            PrimitiveCall::SetToNext {
                mode,
                guid: 0,
                dest: Some(dest),
                local: LocalRef::Index(0),
            },
        ..
    } = cond
    else {
        return None;
    };
    let dest_ok = match var {
        Some(v) => local(dest) == Some(v),
        None => is_operand(dest, 10, 0),
    };
    if !dest_ok || !matches!(mode, 0 | 1) {
        return None;
    }
    // The body must not name either local: v2 gives the loop its own slots. A
    // `stack_obj` cursor must not be written by a plain store either.
    // A primitive names locals in its other fields as well ([`stmt_frame_locals`]).
    let mut names_local = false;
    walk_stmts(body, &mut |s| {
        let named = |l: i16| Some(l) == var || Some(l) == saved;
        names_local |= stmt_operands(s).iter().any(|r| local(r).is_some_and(named))
            || stmt_frame_locals(s).is_none_or(|ls| ls.into_iter().any(named));
        if var.is_none()
            && let Stmt::Assign { lhs, .. } = s
        {
            names_local |= is_operand(lhs, 10, 0);
        }
    });
    (!names_local).then_some((*mode, var.is_none(), body.as_slice()))
}

/// The local a tree's first statement saves `stack_obj` into, when nothing but the
/// restores closing `for`-shaped loops reads it again. v2 hoists that save to the top of a
/// tree whose loops clobber `stack_obj`, so the decompiled tree leaves it to v2.
///
/// The `.air` text is searched for the local as well, so a use the statement walker does
/// not see (a primitive operand, a raw op) keeps the save.
fn hoisted_self_save(body: &[Stmt], lifted: &[String]) -> Option<(i16, usize)> {
    let saved = self_save_local(body.first()?)?;
    fn count(block: &[Stmt], saved: i16, n: &mut usize) {
        for (i, s) in block.iter().enumerate() {
            if i >= 2
                && for_each_parts(&block[i - 2], &block[i - 1], s).is_some_and(|p| p.saved == saved)
            {
                *n += 1;
            }
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    count(then_body, saved, n);
                    count(else_body, saved, n);
                }
                Stmt::While { body, .. } | Stmt::Loop { body, .. } | Stmt::Block { body, .. } => {
                    count(body, saved, n);
                }
                _ => {}
            }
        }
    }
    let mut loops = 0;
    count(&body[1..], saved, &mut loops);
    let needle = format!("local[{saved}]");
    let mentions: usize = lifted.iter().map(|l| l.matches(&needle).count()).sum();
    (loops > 0 && mentions == 1 + loops).then_some((saved, loops))
}

/// The value of `s` when it is `scope(scope, index) := value`.
fn assigned_to(s: &Stmt, scope: u8, index: i16) -> Option<&OperandRef> {
    match s {
        Stmt::Assign {
            lhs: OperandRef::Direct(o),
            op: AssignOp::Set,
            rhs,
            ..
        } if o.scope == scope && o.index == index => Some(rhs),
        _ => None,
    }
}

/// Whether `rest` may start a value builtin's setup ([`Translator::value_builtin`]): a
/// distance read, possibly after a stack-object save and move, or a job-data level store.
fn value_builtin_shape(rest: &[Stmt]) -> bool {
    let distance = |s: Option<&Stmt>| {
        matches!(s, Some(Stmt::Primitive { prim, .. })
            if matches!(unpadded(prim), PrimitiveCall::GetDistanceTo { .. }))
    };
    distance(rest.first())
        || distance(rest.get(2))
        || rest
            .iter()
            .take(2)
            .any(|s| assigned_to(s, 8, 0).is_some() || assigned_to(s, 8, 1).is_some())
}

fn walk_stmts(body: &[Stmt], f: &mut impl FnMut(&Stmt)) {
    for s in body {
        f(s);
        match s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                walk_stmts(then_body, f);
                walk_stmts(else_body, f);
            }
            Stmt::While { body, .. } | Stmt::Loop { body, .. } | Stmt::Block { body, .. } => {
                walk_stmts(body, f);
            }
            _ => {}
        }
    }
}

/// The labels `s` jumps to without defining them: a raw block holding `s` would jump out of
/// itself, which v2 refuses.
fn escaped_labels(s: &Stmt) -> BTreeSet<String> {
    fn walk(body: &[Stmt], defined: &mut Vec<String>, out: &mut BTreeSet<String>) {
        for s in body {
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    walk(then_body, defined, out);
                    walk(else_body, defined, out);
                }
                Stmt::While { body, label, .. } | Stmt::Loop { body, label, .. } => {
                    defined.extend(label.clone());
                    walk(body, defined, out);
                    if label.is_some() {
                        defined.pop();
                    }
                }
                Stmt::Block { body, label, .. } => {
                    defined.push(label.clone());
                    walk(body, defined, out);
                    defined.pop();
                }
                Stmt::Break {
                    label: Some(label), ..
                }
                | Stmt::Continue {
                    label: Some(label), ..
                } if !defined.contains(label) => {
                    out.insert(label.clone());
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(std::slice::from_ref(s), &mut Vec::new(), &mut out);
    out
}

fn count_stmts(body: &[Stmt]) -> usize {
    let mut n = 0;
    walk_stmts(body, &mut |_| n += 1);
    n
}

fn stmt_span_line(s: &Stmt) -> usize {
    match s {
        Stmt::Label { span, .. }
        | Stmt::Let { span, .. }
        | Stmt::RawOp { span, .. }
        | Stmt::InlineRawOp { span, .. }
        | Stmt::Primitive { span, .. }
        | Stmt::Call { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::Idle { span, .. }
        | Stmt::If { span, .. }
        | Stmt::While { span, .. }
        | Stmt::Loop { span, .. }
        | Stmt::Block { span, .. }
        | Stmt::Break { span, .. }
        | Stmt::Continue { span, .. }
        | Stmt::Return { span, .. } => span.line,
    }
}

fn cond_operands<'a>(c: &'a Condition, out: &mut Vec<&'a OperandRef>) {
    match c {
        Condition::Compare { lhs, rhs, .. } => {
            out.push(lhs);
            out.push(rhs);
        }
        Condition::Primitive { prim, .. } => prim_operands(prim, out),
        Condition::Not(inner) => cond_operands(inner, out),
        Condition::Call { .. } | Condition::RawOp { .. } => {}
    }
}

fn prim_operands<'a>(p: &'a PrimitiveCall, out: &mut Vec<&'a OperandRef>) {
    match p {
        PrimitiveCall::ExprRaw { lhs, rhs, .. } => {
            out.push(lhs);
            out.push(rhs);
        }
        PrimitiveCall::Random { dst, range } => {
            out.push(dst);
            out.push(range);
        }
        PrimitiveCall::AlterBudget { amount, .. } => out.push(amount),
        PrimitiveCall::TestObjectType { object, .. } => out.push(object),
        PrimitiveCall::Breakpoint { cond } => out.push(cond),
        PrimitiveCall::Padded { call, .. } => prim_operands(call, out),
        _ => {}
    }
}

/// Operands a statement itself reads or writes (not its nested statements).
fn stmt_operands(s: &Stmt) -> Vec<&OperandRef> {
    let mut out = Vec::new();
    match s {
        Stmt::Assign { lhs, rhs, .. } => {
            out.push(lhs);
            out.push(rhs);
        }
        Stmt::Primitive { prim, .. } => prim_operands(prim, &mut out),
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => cond_operands(cond, &mut out),
        _ => {}
    }
    out
}

/// The locals statement `s` itself may read or write, beyond the operands
/// [`stmt_operands`] lists: every operand field of its primitive, the `local:` fields, and
/// the numbers a primitive's flags make a local (Special Effect's duration, Push
/// Interaction's object), whether or not its mode reads them (an over-approximation, after
/// `verify.rs`'s `primitive_frame_uses`). `None` when it may read any local: a dialog's or
/// action string's `$Local` tokens, or an op the lift does not model.
fn stmt_frame_locals(s: &Stmt) -> Option<Vec<i16>> {
    fn prim(p: &PrimitiveCall, out: &mut Vec<i16>) -> Option<()> {
        let mut operand = |r: &OperandRef| out.extend(direct_local(r));
        match p {
            PrimitiveCall::Dialog { .. } | PrimitiveCall::ActionString { .. } => return None,
            PrimitiveCall::GetDistanceTo { from, .. }
            | PrimitiveCall::FindBestObject { origin: from, .. }
            | PrimitiveCall::UiEffect { target: from, .. }
            | PrimitiveCall::TestSimInteractingWith { person: from }
            | PrimitiveCall::SetToNext { dest: from, .. } => from.iter().for_each(operand),
            PrimitiveCall::GetDirectionTo { dst, from, .. } => {
                operand(dst);
                from.iter().for_each(operand);
            }
            PrimitiveCall::Relationship { value, .. } => operand(value),
            PrimitiveCall::SetMotiveChange {
                delta_per_hour,
                stop_at,
                ..
            } => {
                operand(delta_per_hour);
                operand(stop_at);
            }
            _ => {}
        }
        let mut local = |r: &LocalRef| {
            if let LocalRef::Index(i) = r {
                out.push(i16::from(*i));
            }
        };
        match p {
            PrimitiveCall::PushInteraction {
                icon_local,
                object_slot,
                flags,
                ..
            } => {
                if flags & 1 != 0 {
                    local(icon_local);
                }
                if flags & 2 != 0 {
                    out.push(i16::from(*object_slot));
                }
            }
            // A `local:` field the mode does not read parses as local 0, which is where a
            // hoisted save usually lives: each is gated as the verifier's
            // `primitive_frame_uses` (and `lower.rs`'s usage scan) gates it.
            PrimitiveCall::FindLocation {
                local: l, flags, ..
            } if flags & 1 != 0 => local(l),
            PrimitiveCall::Relationship {
                local: l,
                direction: 2 | 3,
                ..
            } => local(l),
            PrimitiveCall::SetToNext { local: l, mode, .. } if mode & 0x7F == 9 => local(l),
            PrimitiveCall::SetHeadline {
                local: l,
                kind: 7,
                index: 2,
                ..
            } => local(l),
            PrimitiveCall::CreateObject {
                local: l,
                mode: 8 | 9,
                ..
            } => local(l),
            PrimitiveCall::Animate {
                local_index: l,
                flags,
                ..
            } if flags & 0x20 != 0 => local(l),
            PrimitiveCall::MakeNewCharacter { skin, age, sex, .. } => {
                local(skin);
                local(age);
                local(sex);
            }
            PrimitiveCall::SpecialEffect {
                duration, flags, ..
            } if flags & 0x20 != 0 => out.push(*duration),
            PrimitiveCall::Padded { call, .. } => prim(call, out)?,
            _ => {}
        }
        Some(())
    }
    fn cond(c: &Condition, out: &mut Vec<i16>) -> Option<()> {
        match c {
            Condition::Primitive { prim: p, .. } => prim(p, out),
            Condition::Not(inner) => cond(inner, out),
            Condition::RawOp { .. } => None,
            Condition::Compare { .. } | Condition::Call { .. } => Some(()),
        }
    }
    let mut out = Vec::new();
    match s {
        Stmt::Primitive { prim: p, .. } => prim(p, &mut out)?,
        Stmt::If { cond: c, .. } | Stmt::While { cond: c, .. } => cond(c, &mut out)?,
        Stmt::RawOp { .. } | Stmt::InlineRawOp { .. } => return None,
        _ => {}
    }
    Some(out)
}

fn prim_guids(p: &PrimitiveCall, out: &mut Vec<u32>) {
    match p {
        PrimitiveCall::TestObjectType { guid, .. }
        | PrimitiveCall::ManageInventory { guid, .. } => out.push(*guid),
        PrimitiveCall::SetToNext { guid, .. } | PrimitiveCall::CreateObject { guid, .. }
            if *guid != 0 =>
        {
            out.push(*guid);
        }
        PrimitiveCall::Padded { call, .. } => prim_guids(call, out),
        _ => {}
    }
}

fn stmt_guids(s: &Stmt) -> Vec<u32> {
    let mut out = Vec::new();
    let cond = |c: &Condition, out: &mut Vec<u32>| {
        let mut c = c;
        while let Condition::Not(inner) = c {
            c = inner;
        }
        if let Condition::Primitive { prim, .. } = c {
            prim_guids(prim, out);
        }
    };
    match s {
        Stmt::Primitive { prim, .. } => prim_guids(prim, &mut out),
        Stmt::If { cond: c, .. } | Stmt::While { cond: c, .. } => cond(c, &mut out),
        _ => {}
    }
    out
}

/// The callee and argument encoding of a structured call.
fn stmt_call(s: &Stmt) -> Option<(u16, bool)> {
    let call = |target: &CallTarget, pass_temps: bool| match target {
        CallTarget::Id(id) => Some((*id, pass_temps)),
        _ => None,
    };
    match s {
        Stmt::Call {
            target, pass_temps, ..
        } => call(target, *pass_temps),
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => {
            let mut c = cond;
            while let Condition::Not(inner) = c {
                c = inner;
            }
            match c {
                Condition::Call {
                    target, pass_temps, ..
                } => call(target, *pass_temps),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The interaction comment lines: with more than one distinct table, each starts with a
/// line naming its TTAB chunk(s).
fn interaction_comments(tables: Vec<(Vec<u16>, Vec<String>)>) -> Vec<String> {
    let headed = tables.len() > 1;
    let mut out = Vec::new();
    for (ids, lines) in tables {
        if headed {
            let ids: Vec<String> = ids.iter().map(u16::to_string).collect();
            out.push(format!("TTAB {}:", ids.join(", ")));
        }
        out.extend(lines);
    }
    out
}

/// The header lines of a source checked under the behavioral relation. They name the
/// relation only: which trees proved is in the lift's report, not the source.
const BEHAVIORAL_HEADER: [&str; 5] = [
    "// Checked in behavioral mode (`--behavioral`): node numbers, frame storage, and provably",
    "// dead live-out temps were not compared (assumes no out-of-model stack-overflow/budget",
    "// fault or unindexed external caller reads masked temps), so a tree proven equivalent is",
    "// equivalent only for runs that start and end under one build",
    "// (docs/decisions/20261123-verifier-behavioral-mode.md). Not every tree is proven.",
];

/// The checker's bounds for `lift`: the defaults, but at most 50,000 pairs of paths with
/// different outputs (the default is 250,000). Running out leaves a tree unproven, so it
/// falls back to a lower level, and never proves one. It stops a file of many large trees
/// that each fail at the first levels from taking minutes. Over the full corpus no tree's
/// result or written text changed. `behavioral` selects the behavioral relation.
fn lift_live_options(behavioral: bool) -> LiveOptions {
    LiveOptions {
        max_pair_checks: 50_000,
        behavioral,
        ..LiveOptions::default()
    }
}

/// A tree `std::globals` declares.
#[derive(Clone, Copy)]
struct StdGlobal {
    name: &'static str,
    params: usize,
    /// Declared `-> Result` (else `-> bool`).
    result: bool,
}

/// The tree `std::globals` declares with this ID.
fn std_global(id: u16) -> Option<StdGlobal> {
    std_global_table().get(&id).copied()
}

/// Every function name `std::globals` declares.
fn std_global_names() -> &'static BTreeSet<&'static str> {
    static NAMES: std::sync::OnceLock<BTreeSet<&'static str>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        include_str!("std/globals.antics")
            .lines()
            .filter_map(|line| {
                let rest = line.trim().strip_prefix("#[id(")?;
                let (_, rest) = rest.split_once(")]")?;
                let rest = rest
                    .trim()
                    .strip_prefix("#[ret(temp = 0)] ")
                    .unwrap_or(rest.trim());
                let (name, _) = rest.strip_prefix("fn ")?.split_once('(')?;
                Some(name)
            })
            .collect()
    })
}

fn std_global_table() -> &'static BTreeMap<u16, StdGlobal> {
    static TABLE: std::sync::OnceLock<BTreeMap<u16, StdGlobal>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        include_str!("std/globals.antics")
            .lines()
            .filter_map(|line| {
                let rest = line.trim().strip_prefix("#[id(")?;
                let (id, rest) = rest.split_once(")]")?;
                let rest = rest
                    .trim()
                    .strip_prefix("#[ret(temp = 0)] ")
                    .unwrap_or(rest.trim());
                let rest = rest.strip_prefix("fn ")?;
                let (name, rest) = rest.split_once('(')?;
                let (params, ret) = rest.split_once(')')?;
                let params = if params.trim().is_empty() {
                    0
                } else {
                    params.split(',').count()
                };
                let result = match ret.trim() {
                    "-> Result;" => true,
                    "-> bool;" => false,
                    r if r.starts_with("-> Option<") => false,
                    _ => return None,
                };
                Some((
                    id.parse().ok()?,
                    StdGlobal {
                        name,
                        params,
                        result,
                    },
                ))
            })
            .collect()
    })
}

/// Splits `<lhs>.<method>(<rhs>)` at top-level bracket depth 0, requiring no top-level spaces in
/// `<lhs>` or `<rhs>`.
fn split_bit_call<'a>(text: &'a str, method: &str) -> Option<(&'a str, &'a str)> {
    let body = text.strip_suffix(')')?;
    let suffix_pat = format!(".{method}(");
    let mut depth = 0i32;
    let mut split_at: Option<usize> = None;
    let mut call_open = false;
    for (i, c) in body.char_indices() {
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                if let Some(idx) = split_at
                    && i == idx + suffix_pat.len() - 1
                {
                    call_open = true;
                }
            }
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 || (call_open && depth == 0) {
                    return None;
                }
            }
            '.' if depth == 0 && body[i..].starts_with(&suffix_pat) => {
                if split_at.is_some() {
                    return None;
                }
                split_at = Some(i);
            }
            _ => {}
        }
    }
    if !call_open || depth != 1 {
        return None;
    }
    let idx = split_at?;
    let lhs = &body[..idx];
    let rhs = &body[idx + suffix_pat.len()..];
    if lhs.is_empty()
        || rhs.is_empty()
        || (lhs.ends_with(')') && !lhs.starts_with('('))
        || has_top_level_space(lhs)
        || has_top_level_space(rhs)
    {
        return None;
    }
    Some((lhs, rhs))
}

/// Whether `text` is one comparison of two operands (`a op b` or `a.has_bit(b)`, nothing else at
/// the top level), the form `expr(.., pad4:)` takes.
fn is_plain_compare(text: &str) -> bool {
    if let Some((lhs, _)) = split_bit_call(text, "has_bit") {
        return !lhs.starts_with('!');
    }
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ' ' if depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    matches!(
        parts.as_slice(),
        [a, op, b] if !a.is_empty()
            && !b.is_empty()
            && !a.starts_with('!')
            && matches!(*op, "==" | "!=" | "<" | "<=" | ">" | ">=")
    )
}

/// The operand byte 4 an Expression's pad clause writes: the only byte of an Expression the VM
/// never reads (`canonicalize_primitive_operands`), so `pad 0xNN` fills it alone.
fn expression_pad_byte(pad: &crate::ast::OperandPad) -> Option<u8> {
    match pad {
        crate::ast::OperandPad::Fill(v) => Some(*v),
        crate::ast::OperandPad::Bytes(bytes) => match bytes.as_slice() {
            [(4, v)] => Some(*v),
            _ => None,
        },
    }
    .filter(|&v| v != 0)
}

/// Whether `text` is one assignment `#[pad4]` takes (`target op value;`, `target.set_bit(v);`, or
/// `target.clear_bit(v);` with a cell target): not a bitflags method call, and not a bare name,
/// which is a local or `stack_obj` (`#[pad4]` refuses both).
fn pads_as_cell_assignment(text: &str) -> bool {
    if let Some(body) = text.strip_suffix(';')
        && let Some((target, _)) =
            split_bit_call(body, "set_bit").or_else(|| split_bit_call(body, "clear_bit"))
    {
        return !target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_');
    }
    let mut parts = text.splitn(3, ' ');
    let (Some(target), Some(op), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    matches!(
        op,
        "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^="
    ) && !target
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `text` has a space outside brackets: a binary expression, which `!` must
/// parenthesize.
fn has_top_level_space(text: &str) -> bool {
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ' ' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// `line` with each standalone `bcon[addr]` that `path` names replaced by the name.
fn rewrite_bcons(line: &str, path: impl Fn(u16) -> Option<String>) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("bcon[") {
        out.push_str(&rest[..at]);
        let ident_before = out
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        let inner = &rest[at + "bcon[".len()..];
        let named = inner.find(']').filter(|_| !ident_before).and_then(|end| {
            let addr = inner[..end].parse::<u16>().ok()?;
            Some((path(addr)?, end))
        });
        match named {
            Some((name, end)) => {
                out.push_str(&name);
                rest = &inner[end + 1..];
            }
            None => {
                out.push_str("bcon[");
                rest = inner;
            }
        }
    }
    out.push_str(rest);
    out
}

/// An Expression primitive the lift wrote as `expr(..)` (padded or not): its operands and
/// operator byte.
fn expr_parts(p: &PrimitiveCall) -> Option<(&OperandRef, u8, &OperandRef)> {
    match unpadded(p) {
        PrimitiveCall::ExprRaw { lhs, operator, rhs } => Some((lhs, *operator, rhs)),
        _ => None,
    }
}

fn assign_op_of(code: u8) -> Option<AssignOp> {
    [
        AssignOp::Set,
        AssignOp::Add,
        AssignOp::Sub,
        AssignOp::Mul,
        AssignOp::Div,
        AssignOp::Mod,
        AssignOp::BitAnd,
        AssignOp::BitOr,
        AssignOp::BitXor,
        AssignOp::FlagSet,
        AssignOp::FlagClear,
        AssignOp::Sqrt,
    ]
    .into_iter()
    .find(|op| op.code() == code)
}

fn compare_op_of(code: u8) -> Option<CompareOp> {
    [
        CompareOp::Gt,
        CompareOp::Lt,
        CompareOp::Eq,
        CompareOp::FlagTest,
        CompareOp::IncLt,
        CompareOp::Ge,
        CompareOp::Le,
        CompareOp::Ne,
        CompareOp::DecGt,
    ]
    .into_iter()
    .find(|op| op.code() == code)
}

/// The name `.air` gives `create_object` mode `mode` (the parser's `parse_create_mode`; #541
/// added the container slots 10 to 14). Mode 2 reaches `my_slot`'s place with other bytes and
/// keeps its number.
fn create_mode_name(mode: u8) -> Option<&'static str> {
    Some(match mode {
        0 => "ahead",
        1 => "my_slot",
        3 => "stack_ahead",
        4 => "stack_slot",
        5 => "here",
        6 => "off_lot",
        7 => "param_pos",
        8 => "local_pos",
        9 => "turned",
        10 => "my_slot_2",
        11 => "my_slot_3",
        12 => "stack_slot_2",
        13 => "stack_slot_3",
        14 => "stack_slot_4",
        _ => return None,
    })
}

fn call_params(arity: usize) -> impl Iterator<Item = String> {
    (0..arity).map(|i| format!("arg_{i}: i16"))
}

/// The highest slot that needs a named declaration for a primitive's local arguments;
/// `wave2` adds the operands only the wave 2 spellings name (see [`Translator::wave2`]),
/// and `wave3` (which implies `wave2`) those only the wave 3 ones name.
fn builtin_local(s: &Stmt, wave2: bool, wave3: bool) -> Option<u16> {
    let prim = match s {
        Stmt::Primitive {
            prim,
            branches: None,
            ..
        } => prim,
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => {
            let mut cond = cond;
            while let Condition::Not(inner) = cond {
                cond = inner;
            }
            let Condition::Primitive { prim, .. } = cond else {
                return None;
            };
            prim
        }
        _ => return None,
    };
    if let PrimitiveCall::Animate {
        flags,
        local_index: LocalRef::Index(i),
        ..
    } = prim
        && flags & 0x20 != 0
        && matches!(s, Stmt::If { .. } | Stmt::While { .. })
    {
        return Some(u16::from(*i));
    }
    match unpadded(prim) {
        PrimitiveCall::FindLocation {
            local: LocalRef::Index(i),
            flags,
            ..
        } if flags & 1 != 0 || *i != 0 => Some(u16::from(*i)),
        // Mode 9 reads a local; the `dest:` of an `if` or a statement may be one. A loop's
        // is not counted: as a `for`, v2 gives the cursor its own slot.
        PrimitiveCall::SetToNext {
            mode, local, dest, ..
        } => {
            let read = match local {
                LocalRef::Index(i) if mode & 0x7F == 9 => Some(u16::from(*i)),
                _ => None,
            };
            let dest = dest
                .as_ref()
                .filter(|_| wave2 && !matches!(s, Stmt::While { .. }))
                .and_then(direct_local)
                .and_then(|v| u16::try_from(v).ok());
            read.into_iter().chain(dest).max()
        }
        PrimitiveCall::Relationship {
            direction,
            local: LocalRef::Index(i),
            value,
            ..
        } => {
            let value = direct_local(value).and_then(|v| u16::try_from(v).ok());
            // Without wave 2 only a local value is spelled.
            if value.is_none() && !wave2 {
                return None;
            }
            let local = (matches!(direction, 2 | 3) || *i != 0).then_some(u16::from(*i));
            value.into_iter().chain(local).max()
        }
        // Modes 8 and 9 read a local.
        PrimitiveCall::CreateObject {
            mode: 8 | 9,
            local: LocalRef::Index(i),
            ..
        } if wave2 => Some(u16::from(*i)),
        // Flag 0x01: the icon is read from a local.
        PrimitiveCall::PushInteraction {
            flags,
            icon_local: LocalRef::Index(i),
            ..
        } if flags & 0x03 == 0x01 && wave2 => Some(u16::from(*i)),
        // Skin, age and sex are read from locals.
        PrimitiveCall::MakeNewCharacter {
            skin: LocalRef::Index(skin),
            age: LocalRef::Index(age),
            sex: LocalRef::Index(sex),
            species,
        } if *species <= 2 && wave3 => [skin, age, sex].into_iter().copied().max().map(u16::from),
        _ => None,
    }
}

fn unpadded(prim: &PrimitiveCall) -> &PrimitiveCall {
    match prim {
        PrimitiveCall::Padded { call, .. } => call,
        _ => prim,
    }
}

// ---------------------------------------------------------------------------------------
// Plan: how each tree is written this round
// ---------------------------------------------------------------------------------------

/// How a tree is written this round, most readable first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    /// Idioms, in the tree's preferred context.
    Idiomatic,
    /// Idioms in the object's own context (for a tree that prefers `(sim: Sim)`, whose
    /// lowering may add a `stack_obj` save).
    IdiomaticObject,
    Raw,
    RawLabeled,
}

impl Level {
    fn idiomatic(self) -> bool {
        matches!(self, Self::Idiomatic | Self::IdiomaticObject)
    }
}

#[derive(Clone)]
struct Plan {
    /// Tree ID -> level.
    styles: BTreeMap<u16, Level>,
    /// Tree ID -> pre-order statement indices written `raw`.
    raw_stmts: BTreeMap<u16, BTreeSet<usize>>,
    /// `init`/`main` trees written as plain `#[bhav] fn`s.
    standalone: BTreeSet<u16>,
    /// Lifecycle blocks written with their whole header as `#[frame(..)]`: those the default
    /// header does not reproduce.
    framed: BTreeSet<u16>,
    /// Why the catalog variants are left out (the compiler rejected them).
    variants_off: Option<String>,
    /// Why the `strings` members are left out (the compiler rejected them).
    strings_off: Option<String>,
    /// Trees written without the extra idioms (see [`Translator::extra`]), after a round
    /// that used them was not proven.
    plain: BTreeSet<u16>,
    /// Trees whose locals are named only where a builtin addresses them, after a round that
    /// named every local was not proven (a pinned word can take the frame word an idiom
    /// needs); tried before [`Self::plain`].
    builtin_locals_only: BTreeSet<u16>,
    /// Raw-level trees whose lines keep `bcon[addr]`, after a round naming the entries did
    /// not compile (see [`Model::name_bcons`]).
    raw_bcons_numbered: BTreeSet<u16>,
    /// Trees some caller runs in the other context: written `#[context(inherit)]` (an extra
    /// idiom) so that either context may call them.
    inherit: BTreeSet<u16>,
    /// Inherit trees [`Self::drop_inherit`] took out: a new order or context tries them
    /// again, as it does the extras, unless [`Self::inherit_blocked`] keeps them out.
    inherit_dropped: BTreeSet<u16>,
    /// Trees [`try_drop_callee_inherit`] fixed in their own context: neither
    /// [`Self::reset_tree`] nor [`Self::retry_extras`] gives `context = inherit` back to them.
    inherit_blocked: BTreeSet<u16>,
    /// Tree ID -> the level at which its branch order was last swapped (see
    /// [`Plan::other_order`]).
    swapped: BTreeMap<u16, Level>,
    /// Tree ID -> the locals its header declares, when more than the original's (see
    /// [`Plan::grow_locals`]).
    locals: BTreeMap<u16, u16>,
    /// Trees whose `if` chains are written arm by arm, after a round that merged arms (see
    /// [`Translator::merge_arms`]) did not compile or was not proven.
    unmerged: BTreeSet<u16>,
    /// Trees whose temps calls to trees with arguments stay raw, after a round that named
    /// them (see [`Translator::call`]) did not compile or was not proven: v2 copies the temps
    /// through frame locals, which a dialog's `$Local` tokens may read.
    temps_raw: BTreeSet<u16>,
    /// Trees written without the wave 2 spellings (see [`Translator::wave2`]), after a round
    /// that used them did not compile or was not proven.
    pre_wave2: BTreeSet<u16>,
    /// Trees written without the wave 3 spellings (see [`Translator::wave3`]), after a round
    /// that used them did not compile or was not proven.
    pre_wave3: BTreeSet<u16>,
    /// Trees that keep the original's locals, after a round with more (see
    /// [`Plan::grow_locals`]) was not proven: a dialog's `$Local` tokens read the frame, so
    /// the idiom that needed the words goes raw instead.
    fixed_locals: BTreeSet<u16>,
    /// Trees that write their first statement's `stack_obj` save, after a round left it to
    /// v2 while a loop restoring from it was not a `for` loop (see [`Plan::keep_save`]).
    saves_kept: BTreeSet<u16>,
    /// Trees whose comparisons of two literals stay raw, after a round that wrote one was
    /// not proven (see [`Plan::keep_literal_compares`]).
    literal_compares_raw: BTreeSet<u16>,
    /// Tree ID -> the text of the tree (written without a pin) that a node pin was worked
    /// out for, whether that round wrote it with `keep_layout` (which changes the nodes the
    /// pin is predicted from), and the pin: `None` once it was tried and none is kept (see
    /// [`Plan::pin_nodes`]). A pin applies only while the tree is written as that text.
    pins: BTreeMap<u16, (String, bool, Option<QuarantinedPin>)>,
    /// Tree ID -> the text of the tree (written without the pin) that `keep_layout` was
    /// tried for, and whether it is still kept (see [`Plan::keep_layout`]): it
    /// applies only while the tree is written as that text.
    layouts: BTreeMap<u16, (String, bool)>,
    /// The trees and levels `keep_layout` was tried at.
    layout_tried: BTreeSet<(u16, Level)>,
    /// Lifecycle blocks and trees without the extra idioms that leave their locals by number,
    /// after a round that named them was not proven or did not compile.
    unnamed_locals: BTreeSet<u16>,
    /// Set once the lift has converged, for [`read_locals_in_place`], to the trees the
    /// converged round pinned: unnamed locals are read `local[N]` (see
    /// [`Translator::local_word`]), and those trees keep their pins although their text
    /// changes.
    local_reads: Option<BTreeSet<u16>>,
    /// Trees whose reads of unnamed locals stay in `raw { }` blocks, since writing them
    /// `local[N]` changed their nodes ([`read_locals_in_place`]).
    raw_local_reads: BTreeSet<u16>,
    /// Trees whose writes of unnamed locals stay raw, since writing them `local[N]` changed
    /// their nodes or did not build; their reads may still be `local[N]`.
    raw_local_writes: BTreeSet<u16>,
    /// Whether [`read_locals_in_place`] writes unnamed locals as `local[N]` too, after its
    /// reads-only stage.
    local_writes: bool,
    /// Tree ID -> statement -> the drops ([`DROP_WAVE3`] ..) that statement is written
    /// with in place of the tree's own ([`Plan::tree_drops`]): what [`restore_idioms`]
    /// gave back statement by statement once the lift converged.
    restored: BTreeMap<u16, BTreeMap<usize, u8>>,
    /// Behavioral mode: the trees that still write their primitives' `padN:` bytes, since
    /// the bytes make them identical ([`pads_for_identity`]). Strict mode writes every pad.
    keep_pads: BTreeSet<u16>,
    /// Behavioral mode, once the lift converges ([`settle_pads`]): tree ID -> the
    /// statements that left their `padN:` bytes out then, the only ones that may from now on.
    settled_pads: Option<BTreeMap<u16, BTreeSet<usize>>>,
}

/// A statement written without the wave 3 spellings ([`Plan::pre_wave3`]).
const DROP_WAVE3: u8 = 1;
/// A statement written without the wave 2 spellings ([`Plan::pre_wave2`]).
const DROP_WAVE2: u8 = 2;
/// A statement written without the extra idioms ([`Plan::plain`]).
const DROP_EXTRAS: u8 = 4;
/// A statement whose temps calls to trees with arguments stay raw ([`Plan::temps_raw`]).
const DROP_TEMPS: u8 = 8;
/// The statement key of what a tree writes outside its statements (its header, its locals).
const OUTSIDE_STMTS: usize = usize::MAX;

/// `compiled` with the nodes that run alike merged (`share_tails`), or `None` when nothing
/// merges.
fn shared_tails(compiled: &[Instruction]) -> Option<Vec<Instruction>> {
    let wide = crate::node_order::widen(compiled)?;
    let shared = crate::node_order::share_tails(&wide, crate::lower::MAX_BHAV_NODES).ok()?;
    (shared.len() < wide.len()).then(|| crate::node_order::narrow(&shared))
}

fn is_identity(order: &[u16]) -> bool {
    order.iter().enumerate().all(|(i, &n)| usize::from(n) == i)
}

impl Plan {
    fn initial(model: &Model) -> Self {
        let styles = model
            .trees
            .iter()
            .map(|t| {
                let level = if t.body.is_some() {
                    Level::Idiomatic
                } else {
                    Level::RawLabeled
                };
                (t.id, level)
            })
            .collect();
        // A lifecycle block carries any other header as `#[frame(..)]`, but never an empty
        // one (entering a 0-node tree faults; v2 refuses `#[frame(empty)]` there), so a
        // 0-node lifecycle tree starts plain.
        let standalone = model
            .trees
            .iter()
            .filter(|t| t.lifecycle.is_some() && t.original.instructions.is_empty())
            .map(|t| t.id)
            .collect();
        // Formats, kinds and revisions the compiler never gives a block by default start
        // with `#[frame]`; anything else gets one when the default header does not compile or
        // is not proven (see `add_frame`).
        let framed = model
            .trees
            .iter()
            .filter(|t| {
                let b = &t.original;
                t.lifecycle.is_some() && (b.format != 0x8002 || b.kind != 0 || b.revision != 0)
            })
            .map(|t| t.id)
            .collect();
        // A private tree called from a tree of the other context (by the contexts the
        // trees prefer), or from an inherit tree (which, lowered in both contexts, calls
        // only inherit trees); never a lifecycle tree or a variant's init/main. A tree whose
        // body depends on the context fails to compile as inherit and drops back to its own
        // context (`drop_inherit`), keeping its other extras.
        let mut inherit = BTreeSet::new();
        loop {
            let before = inherit.len();
            for caller in &model.trees {
                let Some(body) = &caller.body else {
                    continue;
                };
                let caller_inherits = inherit.contains(&caller.id);
                walk_stmts(body, &mut |s| {
                    if let Some((id, _)) = stmt_call(s)
                        && let Some(callee) = model.tree(id)
                        && (caller_inherits || callee.sim_ctx != caller.sim_ctx)
                        && callee.body.is_some()
                        && callee.lifecycle.is_none()
                        && !model.variants.iter().any(|v| v.init == id || v.main == id)
                    {
                        inherit.insert(id);
                    }
                });
            }
            if inherit.len() == before {
                break;
            }
        }
        Self {
            styles,
            raw_stmts: BTreeMap::new(),
            standalone,
            framed,
            variants_off: None,
            strings_off: None,
            plain: BTreeSet::new(),
            builtin_locals_only: BTreeSet::new(),
            raw_bcons_numbered: BTreeSet::new(),
            inherit,
            inherit_dropped: BTreeSet::new(),
            inherit_blocked: BTreeSet::new(),
            swapped: BTreeMap::new(),
            locals: BTreeMap::new(),
            unmerged: BTreeSet::new(),
            temps_raw: BTreeSet::new(),
            pre_wave2: BTreeSet::new(),
            pre_wave3: BTreeSet::new(),
            fixed_locals: BTreeSet::new(),
            saves_kept: BTreeSet::new(),
            literal_compares_raw: BTreeSet::new(),
            pins: BTreeMap::new(),
            layouts: BTreeMap::new(),
            layout_tried: BTreeSet::new(),
            unnamed_locals: BTreeSet::new(),
            local_reads: None,
            raw_local_reads: BTreeSet::new(),
            raw_local_writes: BTreeSet::new(),
            local_writes: false,
            restored: BTreeMap::new(),
            keep_pads: BTreeSet::new(),
            settled_pads: None,
        }
    }

    /// The idiom switches tree `id` has turned off as a whole ([`DROP_WAVE3`] ..).
    fn tree_drops(&self, id: u16) -> u8 {
        let mut drops = 0;
        if self.pre_wave3.contains(&id) {
            drops |= DROP_WAVE3;
        }
        if self.pre_wave2.contains(&id) {
            drops |= DROP_WAVE2;
        }
        if self.plain.contains(&id) {
            drops |= DROP_EXTRAS;
        }
        if self.temps_raw.contains(&id) {
            drops |= DROP_TEMPS;
        }
        drops
    }

    /// The idiom switches statement `stmt` of tree `id` is written without: the tree's,
    /// unless [`Self::restored`] gave the statement its own.
    fn stmt_drops(&self, id: u16, stmt: usize) -> u8 {
        self.restored
            .get(&id)
            .and_then(|r| r.get(&stmt))
            .copied()
            .unwrap_or_else(|| self.tree_drops(id))
    }

    /// Whether tree `t` is written `#[context(inherit)]` this round.
    fn inherits(&self, t: &TreeModel) -> bool {
        self.inherit.contains(&t.id) && !self.plain.contains(&t.id) && self.level(t).idiomatic()
    }

    /// In behavioral mode, declares the locals tree `id`'s idioms need when the compiler
    /// says the header has too few (`let` copies of call arguments, a builtin's saved
    /// cursor). Frame storage is not compared there; v2 needs the words. Not past the
    /// `frame_headroom` limit unless the original is already beyond it, and not for an
    /// argless tree without locals (the checker's frame-shape rule, `verify/live.rs`).
    fn grow_locals(&mut self, model: &Model, id: u16, message: &str) -> bool {
        let Some(needed) = message
            .split_once(LOCALS_SHORT)
            .and_then(|(_, n)| n.trim().parse::<u16>().ok())
        else {
            return false;
        };
        self.grow_locals_to(model, id, needed)
    }

    /// Gives tree `id`'s header `needed` locals, when that is more than it declares, within
    /// the cap. `false` when it did not.
    fn grow_locals_to(&mut self, model: &Model, id: u16, needed: u16) -> bool {
        let Some(t) = model
            .tree(id)
            .filter(|_| model.behavioral && !self.fixed_locals.contains(&id))
        else {
            return false;
        };
        // Create New Object Instance writes an argless tree's first local, if it has one,
        // so the checker refuses a frame that gains its first local there.
        if t.original.args == 0 && t.original.locals == 0 {
            return false;
        }
        let declared = self.locals.get(&id).copied().unwrap_or(t.original.locals);
        let limit = t.original.locals.max(crate::v2::lint::FRAME_LOCAL_WARN);
        if needed <= declared || needed > limit {
            return false;
        }
        self.locals.insert(id, needed);
        true
    }

    /// Gives tree `id` the original's locals from now on, when it had more. `false` when it
    /// did not.
    fn fix_locals(&mut self, id: u16) -> bool {
        self.fixed_locals.insert(id);
        self.locals.remove(&id).is_some()
    }

    /// The locals tree `t`'s header declares.
    fn locals(&self, t: &TreeModel) -> u16 {
        self.locals.get(&t.id).copied().unwrap_or(t.original.locals)
    }

    /// The next step for tree `id`, which a round's `.air` build failed on with `message`.
    /// `false` when it has none left but being left out.
    fn air_fallback(
        &mut self,
        model: &mut Model,
        generated: &Generated,
        id: u16,
        message: &str,
    ) -> bool {
        self.drop_pin(id, generated)
            || self.drop_layout(id, generated)
            || self.grow_locals(model, id, message)
            || self.add_frame(model, id)
            || self.unname_lifecycle_locals(model, id, generated)
            || self.keep_temps_raw(id, generated)
            || self.unmerge(id, generated)
            || self.drop_wave3(id, generated)
            || self.drop_wave2(id, generated)
            || self.name_builtin_locals_only(id, generated)
            || self.drop_inherit(model, id)
            || self.drop_extras(id, generated)
            || self.unname_locals(id, generated)
            || self.number_raw_bcons(id, generated)
            || self.copy_tails(model, id)
            || self.lower_tree(model, id)
    }

    /// Pins tree `id`'s nodes ([`match_tree_pin_quarantined`]: `dead_false = error`,
    /// `share_tails`, a `node_order`, and the original's unreachable nodes as a
    /// `dead_nodes { }` footer) when the round wrote it without a pin, it is not proven, and
    /// a pin should make it compile to the original's nodes exactly. The pin is a prediction
    /// from the bytes: a pinned tree that is still not proven loses its pin. Each text is
    /// tried once.
    /// - The node numbers are what strict mode compares, so a structured tree that runs the
    ///   original's nodes in another order is proven with its order pinned.
    /// - An indexed tree (kind 4) enters at the node its first argument names: none may move.
    fn pin_nodes(
        &mut self,
        model: &Model,
        id: u16,
        generated: &Generated,
        recompiled: &RecompiledFile,
    ) -> bool {
        if self.drop_pin(id, generated) {
            return true;
        }
        let (Some(text), Some(t), Some(b)) = (
            generated.tree_texts.get(&id),
            model.tree(id),
            recompiled.trees.get(&id),
        ) else {
            return false;
        };
        // A text is tried again once it is written with `keep_layout`: the build it predicts
        // from no longer merges what the layout keeps (Sol review round 1).
        let layout = generated.layout_kept.contains(&id);
        if self
            .pins
            .get(&id)
            .is_some_and(|(written, with, _)| written == text && *with == layout)
        {
            return false;
        }
        let pin = (t.original.kind != 4)
            .then(|| match_tree_pin_quarantined(&b.instructions, &t.original.instructions))
            .flatten();
        let found = pin.is_some();
        self.pins.insert(id, (text.clone(), layout, pin));
        found
    }

    /// Drops tree `id`'s pin when the round wrote it with one: the build refused it (an
    /// inline call to a callee with more than four arguments moves with the nodes), or the
    /// tree is not proven with it.
    fn drop_pin(&mut self, id: u16, generated: &Generated) -> bool {
        if !generated.pinned.contains(&id) {
            return false;
        }
        match self.pins.get_mut(&id) {
            Some((_, _, pin)) => pin.take().is_some(),
            None => false,
        }
    }

    /// Writes tree `id` with `#[bhav(.., keep_layout)]` (#503) for a round, once per tree and
    /// level, when it is not proven: the backend pass may be all that keeps an idiomatic text
    /// from building the original's nodes (two identical `if` arms it merges, say). Tried
    /// before any idiom is dropped, and only for a tree at an idiomatic level written with a
    /// `#[bhav(..)]` header. A tree not proven with it loses it again, and the steps after
    /// this one go on in the same round.
    fn keep_layout(&mut self, model: &Model, id: u16, generated: &Generated) -> bool {
        if generated.layout_kept.contains(&id) {
            if let Some((_, kept)) = self.layouts.get_mut(&id) {
                *kept = false;
            }
            return false;
        }
        let (Some(t), Some(text)) = (model.tree(id), generated.tree_texts.get(&id)) else {
            return false;
        };
        let level = self.level(t);
        // A lifecycle block written whole as a `#[bhav(..)]` tree (standalone, or framed with
        // its header) takes it too (Sol review round 2).
        let bhav_header =
            t.lifecycle.is_none() || self.standalone.contains(&id) || self.framed.contains(&id);
        if !level.idiomatic() || !bhav_header || !self.layout_tried.insert((id, level)) {
            return false;
        }
        self.layouts.insert(id, (text.clone(), true));
        true
    }

    /// Drops tree `id`'s `keep_layout` when the round wrote it with one (the build refused
    /// it, or the tree is not proven with it).
    fn drop_layout(&mut self, id: u16, generated: &Generated) -> bool {
        if !generated.layout_kept.contains(&id) {
            return false;
        }
        match self.layouts.get_mut(&id) {
            Some((_, kept)) => std::mem::replace(kept, false),
            None => false,
        }
    }

    /// Gives `share_tails` to every tree the round compiled to more nodes than lint
    /// `frame_headroom` allows (and its original holds no more), when merging its nodes
    /// brings it down. Each text is tried once; a tree not proven with it loses it again
    /// ([`Self::pin_nodes`]). The order is pinned too when that makes the nodes the original's.
    fn share_large(
        &mut self,
        model: &Model,
        generated: &Generated,
        recompiled: &RecompiledFile,
    ) -> bool {
        let mut changed = false;
        for t in model.trees.iter().filter(|t| t.omitted.is_none()) {
            let (Some(text), Some(b)) =
                (generated.tree_texts.get(&t.id), recompiled.trees.get(&t.id))
            else {
                continue;
            };
            let layout = generated.layout_kept.contains(&t.id);
            if t.original.kind == 4
                || b.instructions.len() <= crate::v2::lint::FRAME_NODE_WARN
                || t.original.instructions.len() > crate::v2::lint::FRAME_NODE_WARN
                || self
                    .pins
                    .get(&t.id)
                    .is_some_and(|(written, with, _)| written == text && *with == layout)
            {
                continue;
            }
            let pin = shared_tails(&b.instructions).map(|shared| QuarantinedPin {
                dead_nodes: Vec::new(),
                pin: Some(TreePin {
                    dead_false_error: false,
                    share_tails: true,
                    order: crate::node_order::match_node_order(&shared, &t.original.instructions)
                        .filter(|order| !is_identity(order)),
                }),
            });
            changed |= pin.is_some();
            self.pins.insert(t.id, (text.clone(), layout, pin));
        }
        changed
    }

    /// Writes lifecycle block `id` with its whole header as `#[frame(..)]` from now on, when
    /// it is still written with the default one. Tried before anything else: the header is
    /// the original's, so it only ever helps.
    fn add_frame(&mut self, model: &Model, id: u16) -> bool {
        model.tree(id).is_some_and(|t| t.lifecycle.is_some())
            && !self.standalone.contains(&id)
            && self.framed.insert(id)
    }

    /// Writes tree `id` in its own context from now on, when the last round wrote it
    /// inherit. Tried before its other extras: a callee the closure made inherit may depend
    /// on the context, and its other idioms may still hold in its own.
    fn drop_inherit(&mut self, model: &Model, id: u16) -> bool {
        model.tree(id).is_some_and(|t| self.inherits(t))
            && self.inherit.remove(&id)
            && self.inherit_dropped.insert(id)
    }

    /// Resets every per-tree ladder and restore decision for `id` back to `snapshot`, while
    /// preserving [`Self::inherit_blocked`] so forced-own-context callees stay out of
    /// `context = inherit`.
    fn reset_tree(&mut self, snapshot: &Plan, id: u16) {
        fn sync_set(dst: &mut BTreeSet<u16>, src: &BTreeSet<u16>, id: u16) {
            if src.contains(&id) {
                dst.insert(id);
            } else {
                dst.remove(&id);
            }
        }
        fn sync_map<V: Clone>(dst: &mut BTreeMap<u16, V>, src: &BTreeMap<u16, V>, id: u16) {
            match src.get(&id) {
                Some(v) => {
                    dst.insert(id, v.clone());
                }
                None => {
                    dst.remove(&id);
                }
            }
        }
        let Self {
            styles,
            raw_stmts,
            standalone,
            framed,
            variants_off: _,
            strings_off: _,
            plain,
            builtin_locals_only,
            raw_bcons_numbered,
            inherit,
            inherit_dropped,
            inherit_blocked,
            swapped,
            locals,
            unmerged,
            temps_raw,
            pre_wave2,
            pre_wave3,
            fixed_locals,
            saves_kept,
            literal_compares_raw,
            pins,
            layouts,
            layout_tried,
            unnamed_locals,
            local_reads: _,
            raw_local_reads,
            raw_local_writes,
            local_writes: _,
            restored,
            keep_pads,
            settled_pads: _,
        } = self;
        sync_map(styles, &snapshot.styles, id);
        sync_map(raw_stmts, &snapshot.raw_stmts, id);
        sync_set(standalone, &snapshot.standalone, id);
        sync_set(framed, &snapshot.framed, id);
        sync_set(plain, &snapshot.plain, id);
        sync_set(builtin_locals_only, &snapshot.builtin_locals_only, id);
        sync_set(raw_bcons_numbered, &snapshot.raw_bcons_numbered, id);
        if snapshot.inherit.contains(&id) && !inherit_blocked.contains(&id) {
            inherit.insert(id);
        } else {
            inherit.remove(&id);
        }
        sync_set(inherit_dropped, &snapshot.inherit_dropped, id);
        sync_map(swapped, &snapshot.swapped, id);
        sync_map(locals, &snapshot.locals, id);
        sync_set(unmerged, &snapshot.unmerged, id);
        sync_set(temps_raw, &snapshot.temps_raw, id);
        sync_set(pre_wave2, &snapshot.pre_wave2, id);
        sync_set(pre_wave3, &snapshot.pre_wave3, id);
        sync_set(fixed_locals, &snapshot.fixed_locals, id);
        sync_set(saves_kept, &snapshot.saves_kept, id);
        sync_set(literal_compares_raw, &snapshot.literal_compares_raw, id);
        sync_map(pins, &snapshot.pins, id);
        sync_map(layouts, &snapshot.layouts, id);
        layout_tried.retain(|&(t, _)| t != id);
        layout_tried.extend(
            snapshot
                .layout_tried
                .iter()
                .copied()
                .filter(|&(t, _)| t == id),
        );
        sync_set(unnamed_locals, &snapshot.unnamed_locals, id);
        sync_set(raw_local_reads, &snapshot.raw_local_reads, id);
        sync_set(raw_local_writes, &snapshot.raw_local_writes, id);
        sync_map(restored, &snapshot.restored, id);
        sync_set(keep_pads, &snapshot.keep_pads, id);
    }

    /// Gives tree `id` its extras, inherit included (unless blocked), another try.
    fn retry_extras(&mut self, id: u16) {
        self.plain.remove(&id);
        if self.inherit_dropped.remove(&id) && !self.inherit_blocked.contains(&id) {
            self.inherit.insert(id);
        }
    }

    /// Behavioral mode: writes tree `id`'s `padN:` bytes from now on, when the last round
    /// left some out. The VM reads none of them, but a check may still compare one (an
    /// invalid-scope `breakpoint`'s, say), so this is the first thing a tree that is not
    /// proven gives up. `false` when it left none out.
    fn keep_pads(&mut self, id: u16, generated: &Generated) -> bool {
        generated.pads_omitted.contains_key(&id) && self.keep_pads.insert(id)
    }

    /// Writes tree `id`'s `if` chains arm by arm from now on, when the last round merged
    /// arms. `false` when it did not.
    fn unmerge(&mut self, id: u16, generated: &Generated) -> bool {
        let changed = generated.merged.contains(&id) && self.unmerged.insert(id);
        if changed {
            self.restored.remove(&id);
        }
        changed
    }

    /// Writes tree `id`'s temps calls to trees with arguments raw from now on, with the
    /// original's locals, when the last round named them. `false` when it did not.
    fn keep_temps_raw(&mut self, id: u16, generated: &Generated) -> bool {
        let changed = generated.temps_named.contains(&id) && self.temps_raw.insert(id);
        if changed {
            self.locals.remove(&id);
            self.restored.remove(&id);
        }
        changed
    }

    /// Writes tree `id`'s first statement, its `stack_obj` save, from now on, when the last
    /// round left it to v2's hoisted save although a loop restoring from it was not written
    /// as a `for` loop (a raw loop, or one the plain level does not spell): that loop's
    /// restore reads the local, and nothing would have saved it. `false` when it did not.
    fn keep_save(&mut self, id: u16, generated: &Generated) -> bool {
        generated.saves_dropped.contains(&id) && self.saves_kept.insert(id)
    }

    /// Writes tree `id`'s comparisons of two literals raw from now on, when the last round
    /// wrote one: v2 folds a constant comparison away, while the original's Expression node
    /// still runs (it sets the branch result and the temps a later node may read). `false`
    /// when it did not.
    fn keep_literal_compares(&mut self, id: u16, generated: &Generated) -> bool {
        generated.literal_compares.contains(&id) && self.literal_compares_raw.insert(id)
    }

    /// Writes tree `id` without the wave 2 spellings from now on, with the original's
    /// locals, when the last round used them. `false` when it did not. Tried before the
    /// older extras are dropped, so a new spelling that breaks a tree costs it no more
    /// than the new spellings.
    fn drop_wave2(&mut self, id: u16, generated: &Generated) -> bool {
        let changed = generated.wave2.contains(&id) && self.pre_wave2.insert(id);
        if changed {
            self.locals.remove(&id);
            self.fixed_locals.insert(id);
            self.restored.remove(&id);
        }
        changed
    }

    /// Writes tree `id` without the wave 3 spellings from now on, when the last round used
    /// them. `false` when it did not. Tried before the wave 2 spellings are dropped, so a
    /// wave 3 spelling that breaks a tree costs it no more than the wave 3 spellings.
    fn drop_wave3(&mut self, id: u16, generated: &Generated) -> bool {
        let changed = generated.wave3.contains(&id) && self.pre_wave3.insert(id);
        if changed {
            self.restored.remove(&id);
        }
        changed
    }

    /// [`Self::drop_wave3`] for every tree, for a failure no one tree is blamed for.
    fn drop_all_wave3(&mut self, generated: &Generated) -> bool {
        let mut changed = false;
        for &id in &generated.wave3 {
            changed |= self.drop_wave3(id, generated);
        }
        changed
    }

    /// [`Self::drop_wave2`] for every tree, for a failure no one tree is blamed for.
    fn drop_all_wave2(&mut self, generated: &Generated) -> bool {
        let mut changed = false;
        for &id in &generated.wave2 {
            changed |= self.drop_wave2(id, generated);
        }
        changed
    }

    /// Names tree `id`'s locals only where builtins address them from now on, when the last
    /// round named others. `false` when it did not.
    fn name_builtin_locals_only(&mut self, id: u16, generated: &Generated) -> bool {
        generated.named_other_locals.contains(&id) && self.builtin_locals_only.insert(id)
    }

    /// Writes raw-level tree `id`'s constants as `bcon[addr]` from now on, when the last
    /// round named them. `false` when it did not.
    fn number_raw_bcons(&mut self, id: u16, generated: &Generated) -> bool {
        generated.raw_bcons_named.contains(&id) && self.raw_bcons_numbered.insert(id)
    }

    /// [`Self::number_raw_bcons`] for every tree, for a failure no one tree is blamed for.
    fn number_all_raw_bcons(&mut self, generated: &Generated) -> bool {
        let before = self.raw_bcons_numbered.len();
        self.raw_bcons_numbered
            .extend(generated.raw_bcons_named.iter().copied());
        self.raw_bcons_numbered.len() != before
    }

    /// Turns off tree `id`'s extra idioms when the last round used them. `false` when it
    /// did not, so the tree has to move down a style instead.
    fn drop_extras(&mut self, id: u16, generated: &Generated) -> bool {
        let changed = generated.extras.contains(&id) && self.plain.insert(id);
        if changed {
            self.restored.remove(&id);
        }
        changed
    }

    /// [`Self::unname_locals`] for a lifecycle block, tried before its other idioms. A
    /// lifecycle block keeps its extra idioms, which it had before it named its locals, so
    /// the names are what it gives up first.
    fn unname_lifecycle_locals(&mut self, model: &Model, id: u16, generated: &Generated) -> bool {
        model.tree(id).is_some_and(|t| t.lifecycle.is_some()) && self.unname_locals(id, generated)
    }

    /// Leaves lifecycle block or plain tree `id`'s locals by number from now on, when the
    /// last round named them. For a plain tree, tried after [`Self::drop_extras`]: names are
    /// no extra idiom, but each pins its frame word.
    fn unname_locals(&mut self, id: u16, generated: &Generated) -> bool {
        generated.named_plain.contains(&id) && self.unnamed_locals.insert(id)
    }

    /// [`Self::unname_locals`] for every tree, for a failure no one tree is blamed for.
    fn unname_all_locals(&mut self, generated: &Generated) -> bool {
        let before = self.unnamed_locals.len();
        self.unnamed_locals
            .extend(generated.named_plain.iter().copied());
        self.unnamed_locals.len() != before
    }

    /// [`Self::drop_extras`] for every tree, for a failure no one tree is blamed for.
    fn drop_all_extras(&mut self, generated: &Generated) -> bool {
        let before = self.plain.len();
        for &id in &generated.extras {
            if self.plain.insert(id) {
                self.restored.remove(&id);
            }
        }
        self.plain.len() != before
    }

    fn level(&self, t: &TreeModel) -> Level {
        self.styles.get(&t.id).copied().unwrap_or(Level::Raw)
    }

    fn style(&self, t: &TreeModel) -> TreeStyle {
        match self.level(t) {
            Level::Idiomatic | Level::IdiomaticObject => TreeStyle::Idiomatic,
            Level::Raw => TreeStyle::Raw,
            Level::RawLabeled => TreeStyle::RawLabeled,
        }
    }

    /// Whether the tree is written with `(sim: Sim)` this round.
    fn sim(&self, t: &TreeModel) -> bool {
        t.sim_ctx && self.level(t) == Level::Idiomatic && !self.inherits(t)
    }

    /// Tries tree `id`'s other branch order at its current level, once per level: node
    /// order usually keeps the original's node numbers, but a tree whose paths visit
    /// nodes out of order can prove only in the other. The extra idioms and the statements
    /// written raw start over, since the statements are numbered differently.
    fn other_order(&mut self, model: &mut Model, id: u16) -> bool {
        let Some(t) = model.tree(id) else {
            return false;
        };
        let level = self.level(t);
        // In behavioral mode node numbers are not compared, so the order cannot matter.
        if model.behavioral
            || t.other_order.is_none()
            || level == Level::RawLabeled
            || self.swapped.get(&id) == Some(&level)
        {
            return false;
        }
        model.swap_order(id);
        self.swapped.insert(id, level);
        self.retry_extras(id);
        self.raw_stmts.remove(&id);
        self.restored.remove(&id);
        true
    }

    /// Writes tree `id` with its other tail spelling ([`TreeModel::other_tails`]: shared
    /// tails copied into each branch, or joined), once, before it goes raw:
    /// a join may build nodes the original does not run in that order, and copies build
    /// more nodes than an original that shares the tail. The extra idioms and the
    /// statements written raw start over, and each branch order gets another try.
    fn copy_tails(&mut self, model: &mut Model, id: u16) -> bool {
        if model
            .tree(id)
            .is_none_or(|t| self.level(t) == Level::RawLabeled)
            || !model.copy_tails(id)
        {
            return false;
        }
        self.swapped.remove(&id);
        self.retry_extras(id);
        self.raw_stmts.remove(&id);
        self.restored.remove(&id);
        true
    }

    /// Moves tree `id` one style down. `false` when it is already at its last style.
    fn lower_tree(&mut self, model: &Model, id: u16) -> bool {
        let Some(t) = model.tree(id) else {
            return false;
        };
        let next = match self.level(t) {
            Level::Idiomatic if t.sim_ctx => {
                // The extra idioms get another try in the object's context.
                self.retry_extras(id);
                Level::IdiomaticObject
            }
            Level::Idiomatic | Level::IdiomaticObject if t.structured => Level::Raw,
            Level::Idiomatic | Level::IdiomaticObject | Level::Raw => Level::RawLabeled,
            Level::RawLabeled if t.lifecycle.is_some() && !self.standalone.contains(&id) => {
                // Start again as a plain tree, which keeps the header.
                self.standalone.insert(id);
                self.raw_stmts.remove(&id);
                self.swapped.remove(&id);
                if t.body.is_some() {
                    Level::Idiomatic
                } else {
                    Level::RawLabeled
                }
            }
            Level::RawLabeled => return false,
        };
        // Raw code declares the original's locals: only idioms needed more.
        if !next.idiomatic() {
            self.locals.remove(&id);
        }
        self.restored.remove(&id);
        self.styles.insert(id, next);
        true
    }

    /// Moves every tree to its last style. `false` when nothing changed.
    fn lower_all(&mut self, model: &Model) -> bool {
        let mut changed = false;
        for t in &model.trees {
            while self.lower_tree(model, t.id) {
                changed = true;
            }
        }
        changed
    }

    /// Lowers whatever generated line `line` (1-based) belongs to: the innermost idiomatic
    /// statement there goes `raw`, otherwise the enclosing tree moves down a style, and
    /// with no line or no tree every tree does.
    /// Leaves the catalog variants out when the compiler rejects them, or rejects the file
    /// at no particular line while they are written. `false` when that cannot help.
    fn drop_variants(
        &mut self,
        model: &Model,
        generated: &Generated,
        line: Option<usize>,
        message: &str,
    ) -> bool {
        let at_variant =
            line.is_none_or(|l| generated.variant_lines.contains(&l.saturating_sub(1)));
        if self.variants_off.is_some() || model.variants.is_empty() || !at_variant {
            return false;
        }
        self.variants_off = Some(format!(
            "the compiler rejected the variants: {}",
            message.lines().next().unwrap_or_default()
        ));
        true
    }

    /// Leaves the `strings` members out when the compiler rejects one of them. `false` when
    /// that cannot help.
    fn drop_strings(
        &mut self,
        model: &Model,
        generated: &Generated,
        line: Option<usize>,
        message: &str,
    ) -> bool {
        let at_strings = line
            .is_some_and(|l| generated.strings_lines.contains(&l.saturating_sub(1)))
            || (line.is_none() && message.contains("STR#"));
        if self.strings_off.is_some() || model.strings.is_empty() || !at_strings {
            return false;
        }
        self.strings_off = Some(message.lines().next().unwrap_or_default().to_owned());
        true
    }

    fn lower_at_line(&mut self, model: &Model, generated: &Generated, line: Option<usize>) -> bool {
        let Some(line) = line else {
            return self.lower_all(model);
        };
        let line = line.saturating_sub(1);
        let innermost = generated
            .stmt_ranges
            .iter()
            .filter(|r| r.start <= line && line <= r.end)
            .min_by_key(|r| r.end - r.start);
        if let Some(r) = innermost {
            return self.raw_stmts.entry(r.tree).or_default().insert(r.stmt)
                || self.lower_tree(model, r.tree);
        }
        match generated.tree_at_line(line) {
            // The caller leaves out a tree that cannot go lower.
            Some(id) => self.lower_tree(model, id),
            None => self.lower_all(model),
        }
    }
}

/// What the `.air` build says of a tree header with too few locals, between the count it
/// declares and the count it requires.
const LOCALS_SHORT: &str = " locals but requires at least ";

fn no_compile(message: &str) -> Error {
    Error::new(format!(
        "decompiled source does not compile even with every tree in 'raw': {}",
        message.lines().next().unwrap_or_default()
    ))
}

// ---------------------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------------------

struct StmtRange {
    start: usize,
    end: usize,
    tree: u16,
    stmt: usize,
}

impl Generated {
    /// The tree whose lines include 0-based line `line`.
    fn tree_at_line(&self, line: usize) -> Option<u16> {
        self.tree_ranges
            .iter()
            .find(|(_, start, end)| *start <= line && line <= *end)
            .map(|&(id, _, _)| id)
    }
}

struct Generated {
    text: String,
    stmt_ranges: Vec<StmtRange>,
    /// `(tree id, first line, last line)`, 0-based.
    tree_ranges: Vec<(u16, usize, usize)>,
    raw_counts: BTreeMap<u16, usize>,
    /// Trees that used an extra idiom (see [`Translator::extra`]).
    extras: BTreeSet<u16>,
    /// Trees that named a local no builtin addresses (see [`Plan::name_builtin_locals_only`]).
    named_other_locals: BTreeSet<u16>,
    /// Trees that read an unnamed local as `local[N]` (see [`read_locals_in_place`]).
    local_reads: BTreeSet<u16>,
    /// Trees that wrote an unnamed local as `local[N]` (a subset of `local_reads`).
    local_writes: BTreeSet<u16>,
    /// Trees with merged `if` arms (see [`Translator::merge_arms`]).
    merged: BTreeSet<u16>,
    /// Trees that named a temps call to a tree with arguments (see [`Plan::keep_temps_raw`]).
    temps_named: BTreeSet<u16>,
    /// Trees that wrote a wave 2 spelling (see [`Plan::drop_wave2`]).
    wave2: BTreeSet<u16>,
    /// Trees that wrote a wave 3 spelling (see [`Plan::drop_wave3`]).
    wave3: BTreeSet<u16>,
    /// Raw-level trees whose lines name BCON entries.
    raw_bcons_named: BTreeSet<u16>,
    /// Tree ID -> the tree's text as written without a pin (see [`Plan::pins`]).
    tree_texts: BTreeMap<u16, String>,
    /// Trees written with a pin.
    pinned: BTreeSet<u16>,
    /// Trees written with `keep_layout` ([`Plan::layouts`]).
    layout_kept: BTreeSet<u16>,
    /// Lifecycle blocks and trees without the extra idioms that named their locals.
    named_plain: BTreeSet<u16>,
    /// Trees whose hoisted `stack_obj` save was left to v2 although a loop restoring from it
    /// was not written as a `for` loop (see [`Plan::keep_save`]).
    saves_dropped: BTreeSet<u16>,
    /// Trees that wrote a comparison of two literals (see [`Plan::keep_literal_compares`]).
    literal_compares: BTreeSet<u16>,
    /// 0-based lines holding the `variant` members.
    variant_lines: std::ops::Range<usize>,
    /// 0-based lines holding the `strings` members.
    strings_lines: std::ops::Range<usize>,
    /// Tree ID -> the statements that wanted an idiom the tree has turned off as a whole
    /// ([`Plan::tree_drops`]): what [`restore_idioms`] may give back.
    refused: BTreeMap<u16, BTreeSet<usize>>,
    /// Behavioral mode: tree ID -> the statements that left out a primitive's `padN:` bytes
    /// ([`Translator::pads`]).
    pads_omitted: BTreeMap<u16, BTreeSet<usize>>,
}

struct Out {
    lines: Vec<String>,
    indent: usize,
}

impl Out {
    fn line(&mut self, text: impl AsRef<str>) {
        let text = text.as_ref();
        if text.is_empty() {
            self.lines.push(String::new());
        } else {
            self.lines
                .push(format!("{}{text}", "    ".repeat(self.indent)));
        }
    }
}

impl Model {
    /// The semi-global library the original links (its `GLOB` chunk), when `semi_global:`
    /// can name it: the rebuilt object then links the same file, and its semi-global calls
    /// name the same trees.
    fn semi_global_link(&self) -> Option<&str> {
        match &self.original_lookup.glob {
            Ok(Some(name)) if crate::compile::check_semi_global_name(name).is_ok() => {
                Some(name.as_str())
            }
            _ => None,
        }
    }

    /// The `#[frame(args = ..)]` width semi-global tree `id`'s declaration in the linked
    /// library's block (`extern "Name" mod`) carries. The block is trusted to declare a
    /// tree's whole frame, so a declaration without one proves a call narrow (four argument
    /// words or fewer). A tree the lift does not know to be that narrow (no literal call of
    /// it, and no catalog arity of 4 or fewer) declares its catalog arity, or `unknown`,
    /// which proves nothing. An unlinked object's block is untagged and proves nothing either.
    fn semi_global_width(&self, id: u16) -> Option<String> {
        let narrow = self.literal_calls.contains_key(&id)
            || self.library_arities.get(&id).is_some_and(|&n| n <= 4);
        if narrow || self.semi_global_link().is_none() {
            return None;
        }
        // `args = N` takes a byte; a wider catalog arity (no install gives one) proves
        // nothing more than `unknown`.
        Some(
            self.library_arities
                .get(&id)
                .and_then(|&n| u8::try_from(n).ok())
                .map_or_else(|| "unknown".to_owned(), |n| n.to_string()),
        )
    }

    fn generate(&self, plan: &Plan) -> Generated {
        let mut out = Out {
            lines: Vec::new(),
            indent: 0,
        };
        let mut stmt_ranges = Vec::new();
        let mut tree_ranges = Vec::new();
        let mut raw_counts = BTreeMap::new();
        let mut extras = BTreeSet::new();
        let mut named_other_locals = BTreeSet::new();
        let mut local_reads = BTreeSet::new();
        let mut local_writes = BTreeSet::new();
        let mut merged = BTreeSet::new();
        let mut temps_named = BTreeSet::new();
        let mut wave2_trees = BTreeSet::new();
        let mut wave3_trees = BTreeSet::new();
        let mut raw_bcons_named = BTreeSet::new();
        let mut tree_texts = BTreeMap::new();
        let mut pinned = BTreeSet::new();
        let mut layout_kept = BTreeSet::new();
        let mut named_plain = BTreeSet::new();
        let mut saves_dropped = BTreeSet::new();
        let mut literal_compares = BTreeSet::new();
        let mut refused = BTreeMap::new();
        let mut pads_omitted = BTreeMap::new();
        out.line("// Decompiled by `sims-antics lift --v2`.");
        if self.behavioral {
            for line in BEHAVIORAL_HEADER {
                out.line(line);
            }
        }
        if self.extra_objds > 0 {
            out.line(format!(
                "// The file has {} additional OBJD chunks that v2 cannot write as catalog variants.",
                self.extra_objds
            ));
        }
        out.line("");

        let mut lib_globals: Vec<u16> = Vec::new();
        let mut lib_semis: Vec<u16> = Vec::new();
        for &id in self.extern_calls.keys() {
            if id >= 8192 {
                lib_semis.push(id);
            } else if id >= 256 && !self.std_globals.contains(&id) {
                lib_globals.push(id);
            }
        }
        if !self.std_globals.is_empty() {
            out.line("use std::globals::*;");
            out.line("");
        }
        // The semi-global library the object links (`semi_global: "Name";`) is the one its
        // semi-global trees belong to.
        let link = self.semi_global_link();
        for (module, ids, lib) in [
            (self.globals_module(), &lib_globals, None),
            ("semi_globals", &lib_semis, link),
        ] {
            if ids.is_empty() {
                continue;
            }
            match lib {
                Some(lib) => out.line(format!("extern \"{lib}\" mod {module} {{")),
                None => out.line(format!("extern mod {module} {{")),
            }
            out.indent += 1;
            for id in ids {
                let (params, comment) =
                    match (self.literal_calls.get(id), self.library_arities.get(id)) {
                        (Some(&arity), _) => (
                            call_params(arity).collect::<Vec<_>>().join(", "),
                            String::new(),
                        ),
                        (None, Some(n)) => (
                            String::new(),
                            format!(" // {n} argument(s), passed in temps"),
                        ),
                        _ => (String::new(), String::new()),
                    };
                let ident = &self.extern_calls[id];
                let frame = match self.semi_global_width(*id).filter(|_| *id >= 8192) {
                    Some(width) => format!("#[frame(args = {width})] "),
                    None => String::new(),
                };
                out.line(format!(
                    "#[id({id})] {frame}fn {ident}({params}) -> bool;{comment}"
                ));
            }
            out.indent -= 1;
            out.line("}");
            out.line("");
        }
        if !self.extern_bcons.is_empty() {
            out.line("#[bcon]");
            out.line("extern mod library_consts {");
            out.indent += 1;
            for (addr, name) in &self.extern_bcons {
                out.line(format!("#[addr({addr})] const {name}: i16;"));
            }
            out.indent -= 1;
            out.line("}");
            out.line("");
        }

        let name = primary_object_name(&self.name);
        out.line(format!("object \"{name}\" {{"));
        out.indent += 1;
        out.line(format!("guid: {};", hex_u32(self.guid)));
        out.line(format!("price: {};", self.price));
        if let Some(n) = self.attributes {
            out.line(format!("attributes: {n};"));
        }
        if let Some(lib) = link {
            out.line(format!("semi_global: \"{lib}\";"));
        }
        out.line("");
        if !self.interactions.is_empty() {
            out.line("// Interactions (TTAB), kept by ID:");
            for i in &self.interactions {
                out.line(format!("// - {i}"));
            }
            out.line("");
        }
        for (g, name) in &self.guid_consts {
            out.line(format!("const {name} = {};", hex_u32(*g)));
        }
        if !self.guid_consts.is_empty() {
            out.line("");
        }
        for b in &self.bcons {
            out.line(format!(
                "#[bcon(id = {}, label = \"{}\")]",
                b.id,
                v2_string_literal(&b.label)
            ));
            out.line(format!("mod {} {{", b.label));
            out.indent += 1;
            for (name, value) in &b.entries {
                out.line(format!("const {name}: i16 = {value};"));
            }
            out.indent -= 1;
            out.line("}");
            out.line("");
        }
        let strings_start = out.lines.len();
        if let Some(why) = &plan.strings_off {
            if !self.strings.is_empty() {
                out.line(format!("// strings are not written: {why}."));
                out.line("");
            }
        } else {
            for (id, why) in &self.strings_skipped {
                out.line(format!("// strings {id} is not written: {why}."));
            }
            if !self.strings_skipped.is_empty() {
                out.line("");
            }
            for st in &self.strings {
                if st.mac_resource {
                    out.line("#[mac_resource]");
                }
                out.line(format!(
                    "#[strings(id = {}, label = \"{}\")]",
                    st.id,
                    v2_string_literal(&st.label)
                ));
                if st.entries.is_empty() {
                    out.line(format!("const STR_{}: &[&str] = &[];", st.id));
                } else {
                    out.line(format!("const STR_{}: &[&str] = &[", st.id));
                    out.indent += 1;
                    for (_, text) in &st.entries {
                        out.line(format!("\"{}\",", v2_string_literal(text)));
                    }
                    out.indent -= 1;
                    out.line("];");
                }
                out.line("");
            }
        }
        let strings_lines = strings_start..out.lines.len();
        let states_insert_at = out.lines.len();
        for (id, sound) in &self.sounds {
            out.line(format!(
                "const {}: Sound = Sound::fwav({id}, \"{}\");",
                sound.ident, sound.wav
            ));
        }
        if !self.sounds.is_empty() {
            out.line("");
        }

        // Map `self.<name>(...)` callees (non-inherit private trees and `impl Object` hooks)
        // and `context = inherit` private trees to their tree IDs for fixed-point `&self` vs
        // `&mut self` propagation (including across `context = inherit` edges).
        let mut self_callees: BTreeMap<&str, u16> = BTreeMap::new();
        let mut inherit_callees: BTreeMap<&str, u16> = BTreeMap::new();
        let mut sim_callees: BTreeMap<&str, u16> = BTreeMap::new();
        for t in &self.trees {
            if t.omitted.is_some() {
                continue;
            }
            if let Some(kind) = t.lifecycle
                && !plan.standalone.contains(&t.id)
            {
                self_callees.insert(kind.keyword(), t.id);
            } else if plan.inherits(t) {
                inherit_callees.insert(t.ident.as_str(), t.id);
            } else {
                self_callees.insert(t.ident.as_str(), t.id);
                if plan.sim(t) {
                    sim_callees.insert(t.ident.as_str(), t.id);
                }
            }
        }

        struct TreeRecord {
            id: u16,
            start: usize,
            end: usize,
            header_line: usize,
            fn_sig_line: usize,
            body_start: usize,
            body_end: usize,
            sig_line: Option<usize>,
            as_lifecycle: bool,
            is_empty: bool,
            no_trailing_return: bool,
            raw_count: usize,
        }
        let mut emitted_trees: Vec<TreeRecord> = Vec::new();
        let mut used_states: BTreeSet<i16> = BTreeSet::new();
        let mut mut_trees: BTreeSet<u16> = BTreeSet::new();
        let mut bool_trees: BTreeSet<u16> = self.guard_tree_ids.clone();
        let mut inherit_mut_me: BTreeSet<u16> = BTreeSet::new();
        let mut inherit_mut_stack: BTreeSet<u16> = BTreeSet::new();
        let mut self_call_edges: Vec<(u16, u16)> = Vec::new();
        let mut inherit_to_inherit_edges: Vec<(u16, u16)> = Vec::new();
        let mut inherit_to_sim_edges: Vec<(u16, u16)> = Vec::new();
        let mut obj_to_inherit_edges: Vec<(u16, u16)> = Vec::new();
        let mut sim_to_inherit_edges: Vec<(u16, u16)> = Vec::new();

        let lifecycle_indices: Vec<usize> = self
            .trees
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.omitted.is_none() && t.lifecycle.is_some() && !plan.standalone.contains(&t.id)
            })
            .map(|(idx, _)| idx)
            .collect();
        let other_indices: Vec<usize> = self
            .trees
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                !(t.omitted.is_none() && t.lifecycle.is_some() && !plan.standalone.contains(&t.id))
            })
            .map(|(idx, _)| idx)
            .collect();

        let mut emit_one = |t: &TreeModel, out: &mut Out, as_lifecycle: Option<Lifecycle>| {
            let level = plan.level(t);
            let start = out.lines.len();
            let sim = plan.sim(t);
            let inherits = as_lifecycle.is_none() && plan.inherits(t);
            // The `#[id(..)]` or `#[bhav(..)]` line, which a pin goes in.
            let mut header_line = start;
            let fn_sig_line: usize;
            let sig_line: Option<usize>;
            let is_empty = t.original.instructions.is_empty();
            let mut no_trailing_return = false;
            match as_lifecycle {
                Some(kind) if !plan.framed.contains(&t.id) => {
                    out.line(format!("#[id({})]", t.id));
                    write_frame_allow(out, &t.original);
                    fn_sig_line = out.lines.len();
                    sig_line = Some(fn_sig_line);
                    out.line(format!("fn {}(&self) {{", kind.keyword()));
                }
                Some(kind) => {
                    // The hook keeps the tree's own header, as a plain tree does.
                    let b = &t.original;
                    out.line(lifecycle_header(t, plan));
                    write_frame_allow(out, b);
                    fn_sig_line = out.lines.len();
                    sig_line = Some(fn_sig_line);
                    out.line(format!("fn {}(&self) {{", kind.keyword()));
                }
                None => {
                    if let Some(kind) = t.lifecycle {
                        out.line(format!(
                            "// The object's {0} tree, written as a plain tree: the build gives the object its own `{0}` tree at a new ID.",
                            kind.keyword()
                        ));
                    }
                    let b = &t.original;
                    header_line = out.lines.len();
                    let mut params = Vec::new();
                    if !inherits {
                        params.push("&self".to_owned());
                    }
                    if sim {
                        params.push("sim: Sim".to_owned());
                    }
                    if let Some(&arity) = self.literal_calls.get(&t.id) {
                        params.extend(call_params(arity));
                    }
                    let mut kind = if b.kind == 0 {
                        String::new()
                    } else {
                        format!(", kind = {}", b.kind)
                    };
                    // A 0-node tree (entering it faults) is `empty` with a `{}` body.
                    if b.instructions.is_empty() {
                        kind.push_str(", empty");
                    } else if b.kind == 4 && trailing_return_droppable(b) {
                        // An indexed tree enters at the node its first argument names, clamped
                        // to its last: the `return true;` v2 adds after a `raw` body would be
                        // one more node to clamp to.
                        kind.push_str(", no_trailing_return");
                        no_trailing_return = true;
                    }
                    let context = if inherits {
                        extras.insert(t.id);
                        ", context = inherit"
                    } else {
                        ""
                    };
                    let label = if t.label == t.ident {
                        String::new()
                    } else {
                        format!(", label = \"{}\"", v2_string_literal(&t.label))
                    };
                    out.line(format!(
                        "#[bhav(id = {}{label}, args = {}, locals = {}, format = {:#06x}, revision = {}{kind}{context})]",
                        t.id,
                        b.args,
                        plan.locals(t),
                        b.format,
                        b.revision,
                    ));
                    write_frame_allow(out, b);
                    fn_sig_line = out.lines.len();
                    sig_line = (!inherits).then_some(fn_sig_line);
                    out.line(format!("fn {}({}) {{", t.ident, params.join(", ")));
                }
            }
            let body_start = out.lines.len();
            out.indent += 1;
            let mut raw_count = 0;
            match &t.body {
                Some(body) if level.idiomatic() => {
                    let mut named_locals = 0;
                    if as_lifecycle.is_none() && !plan.plain.contains(&t.id) {
                        let mut builtin_locals = 0;
                        let wave2 = !plan.pre_wave2.contains(&t.id);
                        let wave3 = wave2 && !plan.pre_wave3.contains(&t.id);
                        // Statement ids count in pre-order, as `walk_stmts` visits them.
                        let mut stmt = 0;
                        walk_stmts(body, &mut |s| {
                            // A statement given its idioms back declares the locals they
                            // name.
                            let drops = plan.stmt_drops(t.id, stmt);
                            stmt += 1;
                            let own2 = drops & (DROP_WAVE2 | DROP_EXTRAS) == 0;
                            let local = builtin_local(s, own2, own2 && drops & DROP_WAVE3 == 0);
                            // A local only a wave 2 (wave 3) spelling names is that
                            // spelling's, even when the spelling is not written:
                            // `drop_wave2` (`drop_wave3`) drops the pin.
                            if wave3 && local != builtin_local(s, wave2, false) {
                                wave3_trees.insert(t.id);
                            }
                            if wave2
                                && builtin_local(s, wave2, false) != builtin_local(s, false, false)
                            {
                                wave2_trees.insert(t.id);
                            }
                            if let Some(index) = local
                                && index < t.original.locals
                            {
                                builtin_locals = builtin_locals.max(index + 1);
                            }
                            // Every local the body reads or writes gets a pinned name.
                            for op in stmt_operands(s) {
                                if let OperandRef::Direct(o) = op
                                    && o.scope == 25
                                    && let Ok(index) = u16::try_from(o.index)
                                    && index < t.original.locals
                                {
                                    named_locals = named_locals.max(index + 1);
                                }
                            }
                        });
                        if plan.builtin_locals_only.contains(&t.id)
                            || named_locals <= builtin_locals
                        {
                            named_locals = builtin_locals;
                        } else {
                            named_other_locals.insert(t.id);
                        }
                    }
                    // A lifecycle block, or a tree written without the extra idioms, still
                    // names every local it reads or writes: a pinned `#[slot]` word is the
                    // frame word the number names (see [`Plan::unname_locals`]).
                    let plain_names = (as_lifecycle.is_some() || plan.plain.contains(&t.id))
                        && !plan.unnamed_locals.contains(&t.id);
                    if plain_names {
                        walk_stmts(body, &mut |s| {
                            for op in stmt_operands(s) {
                                if let OperandRef::Direct(o) = op
                                    && o.scope == 25
                                    && let Ok(index) = u16::try_from(o.index)
                                    && index < t.original.locals
                                {
                                    named_locals = named_locals.max(index + 1);
                                }
                            }
                        });
                        if named_locals > 0 {
                            named_plain.insert(t.id);
                        }
                    }
                    let mut tr = Translator {
                        model: self,
                        plan,
                        tree: t,
                        sim,
                        inherit: inherits,
                        next_id: 0,
                        raw: Vec::new(),
                        raw_count: 0,
                        ranges: &mut stmt_ranges,
                        loop_depth: 0,
                        in_handler: false,
                        handler_depth: 0,
                        for_depth: 0,
                        labels: Vec::new(),
                        raw_escapes: BTreeSet::new(),
                        hoisted_save: hoisted_self_save(body, &t.lifted)
                            .filter(|_| !plan.saves_kept.contains(&t.id)),
                        hoisted_used: 0,
                        literal_compare: std::cell::Cell::new(false),
                        sims_loop: None,
                        cursor: None,
                        named_locals,
                        plain_names,
                        extras: std::cell::Cell::new(false),
                        merged: false,
                        temps_named: std::cell::Cell::new(false),
                        wave2_used: std::cell::Cell::new(false),
                        wave3_used: std::cell::Cell::new(false),
                        local_read: std::cell::Cell::new(false),
                        local_write: std::cell::Cell::new(false),
                        stack_moves: sim && assigns_stack_obj(body),
                        cur: std::cell::Cell::new(OUTSIDE_STMTS),
                        refused: std::cell::RefCell::new(BTreeSet::new()),
                        pads_omitted: std::cell::RefCell::new(BTreeSet::new()),
                    };
                    if named_locals > 0 && (plain_names || tr.extra()) {
                        // `#[slot]` pins each word the builtins address by number; the
                        // build keeps a pinned word in the frame even when nothing names it.
                        for i in 0..named_locals {
                            out.line(format!("#[slot({i})] let slot_{i}: i16;"));
                        }
                    }
                    let body = match (tr.hoisted_save, body.split_first()) {
                        (Some(_), _) => {
                            tr.next_id += 1;
                            &body[1..]
                        }
                        // A kept save is its own statement: a `for` that took it as its
                        // save would leave the later loops' restores without one.
                        (None, Some((save, rest))) if plan.saves_kept.contains(&t.id) => {
                            tr.stmt(save, out);
                            rest
                        }
                        (None, _) => &body[..],
                    };
                    tr.block(body, out);
                    tr.flush_raw(out);
                    raw_count = tr.raw_count;
                    if tr
                        .hoisted_save
                        .is_some_and(|(_, loops)| tr.hoisted_used != loops)
                    {
                        saves_dropped.insert(t.id);
                    }
                    if tr.literal_compare.get() {
                        literal_compares.insert(t.id);
                    }
                    if tr.extras.get() {
                        extras.insert(t.id);
                    }
                    if tr.merged {
                        merged.insert(t.id);
                    }
                    if tr.temps_named.get() {
                        temps_named.insert(t.id);
                    }
                    if tr.wave2_used.get() {
                        wave2_trees.insert(t.id);
                    }
                    if tr.wave3_used.get() {
                        wave3_trees.insert(t.id);
                    }
                    if tr.local_read.get() {
                        local_reads.insert(t.id);
                    }
                    if tr.local_write.get() {
                        local_writes.insert(t.id);
                    }
                    let tree_pads = tr.pads_omitted.take();
                    if !tree_pads.is_empty() {
                        pads_omitted.insert(t.id, tree_pads);
                    }
                    let tree_refused = tr.refused.take();
                    if !tree_refused.is_empty() {
                        refused.insert(t.id, tree_refused);
                    }
                }
                _ => {
                    let mut lines = if level == Level::Raw {
                        let (head, close) = t.body_lines;
                        let lines: Vec<&str> = t.lifted[head + 1..close.min(t.lifted.len())]
                            .iter()
                            .map(String::as_str)
                            .collect();
                        dedent(&lines)
                    } else {
                        t.labeled.clone()
                    };
                    // The names compile to the same addresses, so only a compile failure (or a
                    // tree with no lower style left) turns them off.
                    if !plan.raw_bcons_numbered.contains(&t.id)
                        && lines.iter().any(|l| l.contains("bcon["))
                    {
                        let named: Vec<String> = lines.iter().map(|l| self.name_bcons(l)).collect();
                        if named != lines {
                            raw_bcons_named.insert(t.id);
                            lines = named;
                        }
                    }
                    write_raw_block(out, &lines);
                }
            }
            let body_end = out.lines.len();
            out.indent -= 1;
            out.line("}");
            let end = out.lines.len() - 1;
            let effects = analyze_emitted_tree(
                &out.lines[body_start..body_end],
                sim,
                inherits,
                &self_callees,
                &inherit_callees,
                &sim_callees,
            );
            for s in effects.states {
                if self.states.contains(&s) {
                    used_states.insert(s);
                }
            }
            let has_raw = raw_count > 0 || !level.idiomatic();
            if inherits {
                if effects.mutates_me || has_raw {
                    inherit_mut_me.insert(t.id);
                }
                if effects.mutates_stack_obj || has_raw {
                    inherit_mut_stack.insert(t.id);
                }
                for callee_id in effects.inherit_calls {
                    inherit_to_inherit_edges.push((t.id, callee_id));
                }
                for callee_id in effects.inherit_sim_calls {
                    inherit_to_sim_edges.push((t.id, callee_id));
                }
            } else {
                if sig_line.is_some() && (effects.mutates_self || has_raw) {
                    mut_trees.insert(t.id);
                }
                for callee_id in effects.self_calls {
                    self_call_edges.push((t.id, callee_id));
                }
                for callee_id in effects.inherit_calls {
                    if sim {
                        sim_to_inherit_edges.push((t.id, callee_id));
                    } else {
                        obj_to_inherit_edges.push((t.id, callee_id));
                    }
                }
                for callee_id in effects.inherit_stack_calls {
                    sim_to_inherit_edges.push((t.id, callee_id));
                }
            }
            if effects.returns_non_true_bool {
                bool_trees.insert(t.id);
            }
            for callee_id in effects.tested_callees {
                bool_trees.insert(callee_id);
            }
            emitted_trees.push(TreeRecord {
                id: t.id,
                start,
                end,
                header_line,
                fn_sig_line,
                body_start,
                body_end,
                sig_line,
                as_lifecycle: as_lifecycle.is_some(),
                is_empty,
                no_trailing_return,
                raw_count,
            });
        };

        if !lifecycle_indices.is_empty() {
            out.line("impl Object {");
            out.indent += 1;
            for (pos, &idx) in lifecycle_indices.iter().enumerate() {
                if pos > 0 {
                    out.line("");
                }
                let t = &self.trees[idx];
                emit_one(t, &mut out, t.lifecycle);
            }
            out.indent -= 1;
            out.line("}");
            out.line("");
        }
        for idx in other_indices {
            let t = &self.trees[idx];
            if let Some(why) = &t.omitted {
                out.line(format!(
                    "// tree {} \"{}\" is not written: {why}.",
                    t.id,
                    clean_label(&t.label)
                ));
                out.line("");
                continue;
            }
            emit_one(t, &mut out, None);
            out.line("");
        }

        // Fixed-point propagate `&mut self` across private `self.<method>(...)` and
        // `context = inherit` call edges (matching lowering's `check_inherit_calls`).
        let mut changed = true;
        while changed {
            changed = false;
            for &(caller, callee) in &self_call_edges {
                if mut_trees.contains(&callee) && mut_trees.insert(caller) {
                    changed = true;
                }
            }
            for &(caller, callee) in &inherit_to_inherit_edges {
                if inherit_mut_me.contains(&callee) && inherit_mut_me.insert(caller) {
                    changed = true;
                }
                if inherit_mut_stack.contains(&callee) && inherit_mut_stack.insert(caller) {
                    changed = true;
                }
            }
            for &(caller, sim_callee) in &inherit_to_sim_edges {
                if mut_trees.contains(&sim_callee) && inherit_mut_stack.insert(caller) {
                    changed = true;
                }
            }
            for &(caller, inherit_callee) in &obj_to_inherit_edges {
                if inherit_mut_me.contains(&inherit_callee) && mut_trees.insert(caller) {
                    changed = true;
                }
            }
            for &(caller, inherit_callee) in &sim_to_inherit_edges {
                if inherit_mut_stack.contains(&inherit_callee) && mut_trees.insert(caller) {
                    changed = true;
                }
            }
        }
        for rec in &emitted_trees {
            if let Some(sig_line) = rec.sig_line
                && mut_trees.contains(&rec.id)
            {
                out.lines[sig_line] = out.lines[sig_line].replacen("(&self", "(&mut self", 1);
            }
        }

        // Apply explicit `-> bool` signatures for guard/check trees, trees that return `false`
        // (or a boolean expression), and trees whose callers inspect their boolean outcome.
        // Void trees normalize standalone `return true;` (outside `raw { }`) to `return;`, and
        // bare statement calls to `-> bool` private callees become `let _ = ...;` so they do not
        // trigger `dropped_bool_call`.
        let bool_self_names: BTreeSet<&str> = self_callees
            .iter()
            .filter(|(_, id)| bool_trees.contains(id))
            .map(|(&name, _)| name)
            .collect();
        let bool_inherit_names: BTreeSet<&str> = inherit_callees
            .iter()
            .filter(|(_, id)| bool_trees.contains(id))
            .map(|(&name, _)| name)
            .collect();
        let bool_sim_names: BTreeSet<&str> = sim_callees
            .iter()
            .filter(|(_, id)| bool_trees.contains(id))
            .map(|(&name, _)| name)
            .collect();
        let mut ret_inserts: Vec<(usize, usize)> = Vec::new();
        let mut ret_shift = 0usize;
        for rec in &mut emitted_trees {
            rec.start += ret_shift;
            rec.end += ret_shift;
            rec.header_line += ret_shift;
            rec.fn_sig_line += ret_shift;
            rec.body_start += ret_shift;
            rec.body_end += ret_shift;
            if let Some(s) = &mut rec.sig_line {
                *s += ret_shift;
            }
            let is_bool = bool_trees.contains(&rec.id);
            if is_bool && let Some(head) = out.lines[rec.fn_sig_line].strip_suffix(" {") {
                out.lines[rec.fn_sig_line] = format!("{head} -> bool {{");
            }
            // Rewrite lines in body (outside `raw { ... }` blocks):
            // - void trees: standalone `return true;` -> `return;`
            // - all trees: bare statement calls to `-> bool` private callees -> `let _ = ...;`
            let mut raw_depth = 0usize;
            for line in &mut out.lines[rec.body_start..rec.body_end] {
                let trimmed = line.trim();
                if raw_depth > 0 {
                    for ch in trimmed.chars() {
                        match ch {
                            '{' => raw_depth += 1,
                            '}' => raw_depth = raw_depth.saturating_sub(1),
                            _ => {}
                        }
                    }
                    continue;
                }
                if trimmed == "raw {" || trimmed.starts_with("raw { ") {
                    let opens = trimmed.matches('{').count();
                    let closes = trimmed.matches('}').count();
                    raw_depth = opens.saturating_sub(closes);
                    continue;
                }
                let indent = line.len() - line.trim_start().len();
                if !is_bool && trimmed == "return true;" {
                    *line = format!("{}return;", &line[..indent]);
                    continue;
                }
                if trimmed.ends_with(");")
                    && !trimmed.starts_with("let ")
                    && !trimmed.starts_with("return ")
                    && !trimmed.starts_with("if ")
                    && !trimmed.starts_with("while ")
                {
                    let is_bool_stmt_call = if let Some(rest) = trimmed.strip_prefix("self.")
                        && let Some((name, _)) = rest.split_once('(')
                    {
                        bool_self_names.contains(name)
                    } else if let Some(rest) = trimmed.strip_prefix("stack_obj.")
                        && let Some((name, _)) = rest.split_once('(')
                    {
                        bool_sim_names.contains(name)
                    } else if let Some(rest) = trimmed.strip_prefix("Self::")
                        && let Some((name, _)) = rest.split_once('(')
                    {
                        bool_inherit_names.contains(name) || bool_sim_names.contains(name)
                    } else if let Some((name, _)) = trimmed.split_once('(') {
                        bool_inherit_names.contains(name)
                    } else {
                        false
                    };
                    if is_bool_stmt_call {
                        *line = format!("{}let _ = {trimmed}", &line[..indent]);
                    }
                }
            }
            if is_bool
                && !rec.is_empty
                && !rec.no_trailing_return
                && !emitted_body_always_returns(&out.lines[rec.body_start..rec.body_end])
            {
                let close = &out.lines[rec.end];
                let ci = close.len() - close.trim_start().len();
                let orig_end = rec.end - ret_shift;
                out.lines
                    .insert(rec.end, format!("{}    return true;", &close[..ci]));
                rec.body_end += 1;
                rec.end += 1;
                ret_inserts.push((orig_end, 1));
                ret_shift += 1;
            }
        }
        if !ret_inserts.is_empty() {
            for r in &mut stmt_ranges {
                let shift: usize = ret_inserts
                    .iter()
                    .filter(|&&(orig_end, _)| orig_end < r.start)
                    .map(|&(_, n)| n)
                    .sum();
                r.start += shift;
                r.end += shift;
            }
        }

        // Apply `plan.pins` and `plan.layouts`, recording final tree ranges and texts.
        let mut dead_inserts: Vec<(usize, usize)> = Vec::new();
        let mut line_shift = 0usize;
        for rec in &emitted_trees {
            let start = rec.start + line_shift;
            let end = rec.end + line_shift;
            let header_line = rec.header_line + line_shift;
            let text = out.lines[start..=end].join("\n");
            let mut added_here = 0usize;
            if let Some((written, _, Some(pin))) = plan.pins.get(&rec.id)
                && (*written == text
                    || plan
                        .local_reads
                        .as_ref()
                        .is_some_and(|p| p.contains(&rec.id)))
            {
                let t = self.tree(rec.id).expect("emitted tree exists");
                let line = &mut out.lines[header_line];
                let indent = line.len() - line.trim_start().len();
                let header = if rec.as_lifecycle && !plan.framed.contains(&rec.id) {
                    lifecycle_header(t, plan)
                } else {
                    line.trim_start().to_owned()
                };
                let header = header.strip_suffix(")]").unwrap_or(&header);
                *line = format!(
                    "{}{header}{})]",
                    &line[..indent],
                    pin.pin.as_ref().map_or(String::new(), TreePin::bhav_fields)
                );
                if !pin.dead_nodes.is_empty() {
                    let close = &out.lines[end];
                    let ci = close.len() - close.trim_start().len();
                    let block = crate::node_order::dead_nodes_block(
                        &pin.dead_nodes,
                        &format!("{}    ", &close[..ci]),
                    );
                    let dead_lines: Vec<String> = block.lines().map(str::to_owned).collect();
                    added_here = dead_lines.len();
                    out.lines.splice(end..end, dead_lines);
                    dead_inserts.push((rec.end, added_here));
                    line_shift += added_here;
                }
                pinned.insert(rec.id);
            }
            if let Some((written, true)) = plan.layouts.get(&rec.id)
                && (*written == text
                    || plan
                        .local_reads
                        .as_ref()
                        .is_some_and(|p| p.contains(&rec.id)))
            {
                let line = &mut out.lines[header_line];
                if line.trim_start().starts_with("#[bhav(")
                    && let Some(head) = line.strip_suffix(")]")
                {
                    *line = format!("{head}, keep_layout)]");
                    layout_kept.insert(rec.id);
                }
            }
            tree_texts.insert(rec.id, text);
            tree_ranges.push((rec.id, start, end + added_here));
            raw_counts.insert(rec.id, rec.raw_count);
        }
        if !dead_inserts.is_empty() {
            for r in &mut stmt_ranges {
                let shift: usize = dead_inserts
                    .iter()
                    .filter(|&&(orig_end, _)| orig_end < r.start)
                    .map(|&(_, n)| n)
                    .sum();
                r.start += shift;
                r.end += shift;
            }
        }
        let variant_start = out.lines.len();
        for v in &self.variants {
            match self.variant_fields(v, plan) {
                Ok(fields) => {
                    out.line(format!("variant \"{}\" {{", v.name));
                    out.indent += 1;
                    for f in fields {
                        out.line(format!("{f},"));
                    }
                    out.indent -= 1;
                    out.line("}");
                }
                Err(why) => out.line(format!(
                    "// variant \"{}\" ({}) is not written: {why}.",
                    v.name,
                    hex_u32(v.guid)
                )),
            }
            out.line("");
        }
        let mut variant_lines = variant_start..out.lines.len();
        while out.lines.last().is_some_and(String::is_empty) {
            out.lines.pop();
        }
        out.indent = 0;
        out.line("}");
        // Splice only the `#[slot(N)] state attr_N: i16;` declarations actually referenced on
        // `self` as `self.attr_N`. Keeping `#[slot(N)]` preserves exact slot indices AND
        // `skip_zero_init` so lifted `init` hooks are never altered by implicit zero-init stores.
        if !used_states.is_empty() {
            let mut state_lines = Vec::with_capacity(used_states.len() + 1);
            for &s in &used_states {
                state_lines.push(format!("    #[slot({s})] state attr_{s}: i16;"));
            }
            state_lines.push(String::new());
            let delta = state_lines.len();
            out.lines
                .splice(states_insert_at..states_insert_at, state_lines);
            for r in &mut stmt_ranges {
                r.start += delta;
                r.end += delta;
            }
            for r in &mut tree_ranges {
                r.1 += delta;
                r.2 += delta;
            }
            variant_lines.start += delta;
            variant_lines.end += delta;
        }
        // A GUID constant only `raw` text needed (its trees went `raw`) is left out; the
        // blank line keeps the line numbers the statement ranges use. One that a raw line
        // `polish` may spell natively would name ([`raw_local_line`]) stays until then.
        let spelled: Vec<String> = out
            .lines
            .iter()
            .filter_map(|l| raw_local_line(l.trim().strip_suffix(';')?, &self.guid_consts))
            .collect();
        let mut text = out.lines.join("\n");
        text.push('\n');
        let text = clear_unused_guid_consts(&text, &self.guid_consts, &spelled);
        Generated {
            text,
            stmt_ranges,
            tree_ranges,
            raw_counts,
            extras,
            named_other_locals,
            local_reads,
            local_writes,
            merged,
            temps_named,
            wave2: wave2_trees,
            wave3: wave3_trees,
            raw_bcons_named,
            tree_texts,
            pinned,
            layout_kept,
            named_plain,
            saves_dropped,
            literal_compares,
            variant_lines,
            strings_lines,
            refused,
            pads_omitted,
        }
    }
}

/// Whether indexed tree `b`, lifted as a `raw` body of its nodes with every edge written out,
/// builds with `no_trailing_return`: no branch byte names the node after its last (the
/// trailing `return true;`, which the build would refuse to leave out), and no node calls a
/// tree, whose inline arguments could run on into that node.
fn trailing_return_droppable(b: &BhavChunk) -> bool {
    let n = b.instructions.len();
    b.instructions
        .iter()
        .all(|i| i.opcode < 0x100 && usize::from(i.on_true) != n && usize::from(i.on_false) != n)
}

/// The `#[bhav(..)]` header of lifecycle block `t` that keeps the tree's own header.
/// Summary of receiver-mutation effects, state uses, and private call edges in one emitted tree.
struct EmittedTreeEffects {
    mutates_self: bool,
    mutates_me: bool,
    mutates_stack_obj: bool,
    returns_non_true_bool: bool,
    states: BTreeSet<i16>,
    self_calls: Vec<u16>,
    inherit_calls: Vec<u16>,
    inherit_stack_calls: Vec<u16>,
    inherit_sim_calls: Vec<u16>,
    tested_callees: Vec<u16>,
}

/// Checks whether a decompiled tree body already unconditionally returns on all control-flow
/// paths (matching lowering's `stmts_always_return` for `-> bool` trees).
fn emitted_body_always_returns(body_lines: &[String]) -> bool {
    use crate::v2::ast::{MatchPattern, V2Expr, V2Item, V2Stmt};
    fn stmts_ret(stmts: &[V2Stmt]) -> bool {
        fn has_jump_to(stmts: &[V2Stmt], label: &str) -> bool {
            stmts.iter().any(|s| match s {
                V2Stmt::Break { label: Some(l), .. } | V2Stmt::Continue { label: Some(l), .. } => {
                    l == label
                }
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                }
                | V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                } => has_jump_to(then_body, label) || has_jump_to(else_body, label),
                V2Stmt::Match { arms, .. } => arms.iter().any(|a| has_jump_to(&a.body, label)),
                V2Stmt::While { body, .. }
                | V2Stmt::Block { body, .. }
                | V2Stmt::WithLock { body, .. }
                | V2Stmt::Defer { body, .. } => has_jump_to(body, label),
                V2Stmt::ForEach {
                    body, else_body, ..
                } => {
                    has_jump_to(body, label)
                        || else_body.as_deref().is_some_and(|b| has_jump_to(b, label))
                }
                V2Stmt::LetSome { else_body, .. } => has_jump_to(else_body, label),
                _ => false,
            })
        }
        fn has_any_break(stmts: &[V2Stmt], own_label: Option<&str>) -> bool {
            stmts.iter().any(|s| match s {
                V2Stmt::Break { label: None, .. } => true,
                V2Stmt::Break { label: Some(l), .. } => own_label.is_some_and(|o| o == l),
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                }
                | V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                } => has_any_break(then_body, own_label) || has_any_break(else_body, own_label),
                V2Stmt::Match { arms, .. } => {
                    arms.iter().any(|a| has_any_break(&a.body, own_label))
                }
                V2Stmt::Block { body, .. } | V2Stmt::WithLock { body, .. } => {
                    has_any_break(body, own_label)
                }
                V2Stmt::While { body, .. } | V2Stmt::ForEach { body, .. } => {
                    own_label.is_some_and(|l| has_jump_to(body, l))
                }
                V2Stmt::LetSome { else_body, .. } => has_any_break(else_body, own_label),
                _ => false,
            })
        }
        for s in stmts {
            match s {
                V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } => return true,
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                }
                | V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                } => {
                    if !else_body.is_empty() && stmts_ret(then_body) && stmts_ret(else_body) {
                        return true;
                    }
                }
                V2Stmt::Match {
                    scrutinee, arms, ..
                } => {
                    let exhaustive = !arms.is_empty()
                        && (arms
                            .iter()
                            .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
                            || crate::v2::lower::extract_builder_chain(scrutinee)
                                .is_some_and(|c| c.noun == "Dialog" && c.terminal == "show"));
                    if exhaustive && arms.iter().all(|a| stmts_ret(&a.body)) {
                        return true;
                    }
                }
                V2Stmt::WithLock { body, .. } if stmts_ret(body) => return true,
                V2Stmt::Block { label, body, .. }
                    if !has_jump_to(body, label) && stmts_ret(body) =>
                {
                    return true;
                }
                V2Stmt::ForEach {
                    body,
                    else_body: Some(else_body),
                    label,
                    ..
                } if !has_any_break(body, label.as_deref()) && stmts_ret(else_body) => {
                    return true;
                }
                V2Stmt::While {
                    cond: V2Expr::Bool(_, true),
                    cancel_on_abort: false,
                    body,
                    label,
                    ..
                } if !has_any_break(body, label.as_deref()) => return true,
                _ => {}
            }
        }
        false
    }
    let wrapped = format!("fn __check() -> bool {{\n{}\n}}\n", body_lines.join("\n"));
    let Ok(file) = crate::v2::parser::parse_v2_file(&wrapped) else {
        return false;
    };
    let Some(V2Item::Fn(f)) = file.items.first() else {
        return false;
    };
    stmts_ret(&f.body)
}

/// Inspects the emitted v2 body lines of one tree to determine:
/// 1. whether the body directly mutates `self` / `me` / `stack_obj`,
/// 2. which `self.attr_<N>` state slots it actually spells, and
/// 3. which private trees / lifecycle hooks / `context = inherit` trees it calls (and tests).
fn analyze_emitted_tree(
    body_lines: &[String],
    sim: bool,
    inherits: bool,
    self_callees: &BTreeMap<&str, u16>,
    inherit_callees: &BTreeMap<&str, u16>,
    sim_callees: &BTreeMap<&str, u16>,
) -> EmittedTreeEffects {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    use crate::v2::lower::{PrimSelfEffect, prim_self_effect};

    let text = body_lines.join("\n");
    let Ok(tokens) = tokenize(&text) else {
        return EmittedTreeEffects {
            mutates_self: true,
            mutates_me: true,
            mutates_stack_obj: true,
            returns_non_true_bool: false,
            states: BTreeSet::new(),
            self_calls: Vec::new(),
            inherit_calls: Vec::new(),
            inherit_stack_calls: Vec::new(),
            inherit_sim_calls: Vec::new(),
            tested_callees: Vec::new(),
        };
    };
    let mut mutates_self = false;
    let mut mutates_me = false;
    let mut mutates_stack_obj = false;
    let mut returns_non_true_bool = false;
    let mut states = BTreeSet::new();
    let mut self_calls = Vec::new();
    let mut inherit_calls = Vec::new();
    let mut inherit_stack_calls = Vec::new();
    let mut inherit_sim_calls = Vec::new();
    let mut tested_callees = Vec::new();
    // Tracks whether `stack_obj` has been overwritten with a non-self value along the linear
    // body (conservatively true at entry in Sim/inherit trees, cleared only on direct
    // `stack_obj = <non-self>` at depth 0, restored if `stack_obj` is assigned from `self` or a
    // local/slot/temp previously holding `self`/`stack_obj`). `set_to_next` does not clear it
    // (the false branch leaves `stack_obj` unchanged and searches may land on `self`).
    let mut stack_obj_may_be_self = sim || inherits;
    let mut self_alias_vars: BTreeSet<String> = BTreeSet::new();
    let mut self_alias_raw_locals: BTreeSet<i64> = BTreeSet::new();
    let mut self_alias_raw_temps: BTreeSet<i64> = BTreeSet::new();
    let mut restored_stack_in_nested = false;
    let kind = |idx: usize| tokens.get(idx).map(|t| &t.kind);
    let is_ident = |idx: usize, s: &str| matches!(kind(idx), Some(K::Ident(n)) if n == s);
    let is_assign_op = |k: &K| {
        matches!(
            k,
            K::Assign
                | K::PlusEq
                | K::MinusEq
                | K::StarEq
                | K::SlashEq
                | K::PercentEq
                | K::AmpEq
                | K::PipeEq
                | K::CaretEq
        )
    };
    let find_matching_rparen = |lparen: usize| -> usize {
        let mut depth = 1usize;
        let mut j = lparen + 1;
        while j < tokens.len() && depth > 0 {
            match tokens[j].kind {
                K::LParen => depth += 1,
                K::RParen => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        j.saturating_sub(1)
    };
    let call_is_tested = |start_tok: usize, lparen: usize| -> bool {
        let rparen = find_matching_rparen(lparen);
        if !matches!(kind(rparen + 1), Some(K::Semicolon)) {
            return true;
        }
        let prev = start_tok.checked_sub(1).and_then(kind);
        let is_stmt_start =
            prev.is_none() || matches!(prev, Some(K::LBrace | K::RBrace | K::Semicolon));
        let is_let_discard = matches!(prev, Some(K::Assign))
            && start_tok >= 3
            && is_ident(start_tok - 2, "_")
            && is_ident(start_tok - 3, "let");
        !(is_stmt_start || is_let_discard)
    };

    for pass in 0..2 {
        if pass == 1 {
            if !restored_stack_in_nested {
                break;
            }
            stack_obj_may_be_self = sim || inherits;
        }
        let mut brace_depth = 0usize;
        for i in 0..tokens.len() {
            let is_self_root = |idx: usize,
                                stack_may_self: bool,
                                aliases: &BTreeSet<String>,
                                raw_locals: &BTreeSet<i64>,
                                raw_temps: &BTreeSet<i64>| {
                is_ident(idx, "self")
                    || (!sim && !inherits && is_ident(idx, "me"))
                    || (!inherits && stack_may_self && is_ident(idx, "stack_obj"))
                    || matches!(kind(idx), Some(K::Ident(n)) if aliases.contains(n.as_str()))
                    || (is_ident(idx, "local")
                        && matches!(kind(idx + 1), Some(K::LBracket))
                        && matches!(kind(idx + 2), Some(K::Int(n)) if raw_locals.contains(n))
                        && matches!(kind(idx + 3), Some(K::RBracket)))
                    || (is_ident(idx, "temp")
                        && matches!(kind(idx + 1), Some(K::LBracket))
                        && matches!(kind(idx + 2), Some(K::Int(n)) if raw_temps.contains(n))
                        && matches!(kind(idx + 3), Some(K::RBracket)))
            };
            let prev_is_dot = matches!(i.checked_sub(1).and_then(kind), Some(K::Dot));
            let prev_is_colon2 = matches!(i.checked_sub(1).and_then(kind), Some(K::ColonColon));
            match &tokens[i].kind {
                K::LBrace => {
                    brace_depth += 1;
                    if pass == 1 && restored_stack_in_nested {
                        stack_obj_may_be_self = true;
                    }
                }
                K::RBrace => brace_depth = brace_depth.saturating_sub(1),
                K::RawBlock(_) => {
                    mutates_self = true;
                    mutates_me = true;
                    mutates_stack_obj = true;
                }
                K::Amp if is_ident(i + 1, "mut") => {
                    // Bare `&mut stack_obj` (e.g. `SetToNext::...step(&mut stack_obj)`)
                    // rebinds the cursor register without mutating the object's state;
                    // `&mut stack_obj.attr[0]` or `&mut self.x` does mutate state.
                    let bare_stack_obj = is_ident(i + 2, "stack_obj")
                        && !matches!(kind(i + 3), Some(K::Dot | K::LBracket));
                    if !bare_stack_obj
                        && is_self_root(
                            i + 2,
                            stack_obj_may_be_self,
                            &self_alias_vars,
                            &self_alias_raw_locals,
                            &self_alias_raw_temps,
                        )
                    {
                        mutates_self = true;
                    }
                    if is_ident(i + 2, "me") {
                        mutates_me = true;
                    }
                    if !bare_stack_obj && stack_obj_may_be_self && is_ident(i + 2, "stack_obj") {
                        mutates_stack_obj = true;
                    }
                }
                K::Ident(w) => {
                    // Check `return <expr>;` (anything other than bare `return;`, `return true;`,
                    // or `return error;` requires `-> bool`).
                    if w == "return" && !prev_is_dot && !prev_is_colon2 {
                        let is_bare = matches!(kind(i + 1), Some(K::Semicolon));
                        let is_true_or_err = (is_ident(i + 1, "true") || is_ident(i + 1, "error"))
                            && matches!(kind(i + 2), Some(K::Semicolon));
                        if !is_bare && !is_true_or_err {
                            returns_non_true_bool = true;
                        }
                    }
                    // Track local/slot/temp bindings that capture `self`, `me`, or `stack_obj`.
                    if !prev_is_dot && !prev_is_colon2 {
                        if (w == "local" || w == "temp")
                            && matches!(kind(i + 1), Some(K::LBracket))
                            && let Some(K::Int(slot)) = kind(i + 2)
                            && matches!(kind(i + 3), Some(K::RBracket))
                            && matches!(kind(i + 4), Some(K::Assign))
                            && is_self_root(
                                i + 5,
                                stack_obj_may_be_self,
                                &self_alias_vars,
                                &self_alias_raw_locals,
                                &self_alias_raw_temps,
                            )
                        {
                            if w == "local" {
                                self_alias_raw_locals.insert(*slot);
                            } else {
                                self_alias_raw_temps.insert(*slot);
                            }
                        } else if w != "stack_obj" && w != "temp" && w != "param" && w != "local" {
                            let rhs_idx = if matches!(kind(i + 1), Some(K::Assign)) {
                                Some(i + 2)
                            } else if matches!(kind(i + 1), Some(K::Colon)) {
                                let mut k = i + 2;
                                while k < tokens.len()
                                    && !matches!(
                                        tokens[k].kind,
                                        K::Assign | K::Semicolon | K::LBrace
                                    )
                                {
                                    k += 1;
                                }
                                matches!(kind(k), Some(K::Assign)).then_some(k + 1)
                            } else {
                                None
                            };
                            if let Some(rhs) = rhs_idx
                                && is_self_root(
                                    rhs,
                                    stack_obj_may_be_self,
                                    &self_alias_vars,
                                    &self_alias_raw_locals,
                                    &self_alias_raw_temps,
                                )
                            {
                                self_alias_vars.insert(w.clone());
                            }
                        }
                    }
                    // Linear `stack_obj = <rhs>` tracking at top-level block depth.
                    if w == "stack_obj"
                        && !prev_is_dot
                        && !prev_is_colon2
                        && matches!(kind(i + 1), Some(K::Assign))
                    {
                        let rhs_is_self = is_self_root(
                            i + 2,
                            stack_obj_may_be_self,
                            &self_alias_vars,
                            &self_alias_raw_locals,
                            &self_alias_raw_temps,
                        ) || is_ident(i + 2, "stack_obj");
                        if rhs_is_self {
                            stack_obj_may_be_self = true;
                            if brace_depth > 0 {
                                restored_stack_in_nested = true;
                            }
                        } else if brace_depth == 0 {
                            stack_obj_may_be_self = false;
                        }
                    }
                    // Noun builder chains (`Snap::...`, `SetToNext::...`, `Headline::...`, etc.).
                    if !prev_is_dot && !prev_is_colon2 && matches!(kind(i + 1), Some(K::ColonColon))
                    {
                        match w.as_str() {
                            "SetToNext" => {
                                // Walk the chain to its `.step(...)` call.
                                let mut k = i + 2;
                                while k < tokens.len() {
                                    if matches!(kind(k), Some(K::Dot))
                                        && is_ident(k + 1, "step")
                                        && matches!(kind(k + 2), Some(K::LParen))
                                    {
                                        let rp = find_matching_rparen(k + 2);
                                        let writes_stack = rp == k + 3
                                            || (matches!(kind(k + 3), Some(K::Amp))
                                                && is_ident(k + 4, "mut")
                                                && is_ident(k + 5, "stack_obj"));
                                        if writes_stack {
                                            stack_obj_may_be_self = true;
                                            if brace_depth > 0 {
                                                restored_stack_in_nested = true;
                                            }
                                        }
                                        break;
                                    }
                                    if matches!(kind(k), Some(K::LParen)) {
                                        k = find_matching_rparen(k) + 1;
                                        continue;
                                    }
                                    if matches!(kind(k), Some(K::Semicolon | K::LBrace | K::RBrace))
                                    {
                                        break;
                                    }
                                    k += 1;
                                }
                            }
                            "Snap" | "RunTreeByName" => {
                                mutates_me = true;
                                if stack_obj_may_be_self {
                                    mutates_stack_obj = true;
                                }
                                if !sim || stack_obj_may_be_self {
                                    mutates_self = true;
                                }
                            }
                            "FindLocation" | "ChangeSuit" | "Inventory" => {
                                mutates_me = true;
                                if !sim {
                                    mutates_self = true;
                                }
                            }
                            "Headline" => {
                                let mut targets_stack = false;
                                let mut k = i + 2;
                                while k < tokens.len() {
                                    if matches!(kind(k), Some(K::Dot))
                                        && is_ident(k + 1, "on_stack_obj")
                                        && matches!(kind(k + 2), Some(K::LParen))
                                    {
                                        let rp = find_matching_rparen(k + 2);
                                        targets_stack = rp == k + 3 || is_ident(k + 3, "true");
                                        k = rp + 1;
                                        continue;
                                    }
                                    if matches!(kind(k), Some(K::LParen)) {
                                        k = find_matching_rparen(k) + 1;
                                        continue;
                                    }
                                    if matches!(kind(k), Some(K::Semicolon | K::LBrace | K::RBrace))
                                    {
                                        break;
                                    }
                                    k += 1;
                                }
                                if targets_stack {
                                    if stack_obj_may_be_self {
                                        mutates_stack_obj = true;
                                        if !inherits {
                                            mutates_self = true;
                                        }
                                    }
                                } else {
                                    mutates_me = true;
                                    if !sim {
                                        mutates_self = true;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    // Implicit-target primitive builtins (`snap`, `grab`, `drop`, `drop_onto`, `burn`, ...).
                    if !prev_is_dot && !prev_is_colon2 && matches!(kind(i + 1), Some(K::LParen)) {
                        if w == "find_best_object" {
                            stack_obj_may_be_self = true;
                            if brace_depth > 0 {
                                restored_stack_in_nested = true;
                            }
                        }
                        match prim_self_effect(w.as_str()) {
                            PrimSelfEffect::None => {}
                            PrimSelfEffect::MutatesMe => {
                                mutates_me = true;
                                if !sim {
                                    mutates_self = true;
                                }
                            }
                            PrimSelfEffect::MutatesStackObj => {
                                if stack_obj_may_be_self {
                                    mutates_stack_obj = true;
                                    if !inherits {
                                        mutates_self = true;
                                    }
                                }
                            }
                            PrimSelfEffect::MutatesBoth => {
                                mutates_me = true;
                                if stack_obj_may_be_self {
                                    mutates_stack_obj = true;
                                }
                                if !sim || stack_obj_may_be_self {
                                    mutates_self = true;
                                }
                            }
                        }
                        if w == "refresh" {
                            let rparen = find_matching_rparen(i + 1);
                            let target_tok = (i + 2 < rparen).then_some(i + 2);
                            match target_tok {
                                None => {
                                    mutates_me = true;
                                    if !sim {
                                        mutates_self = true;
                                    }
                                }
                                Some(t) => {
                                    if is_self_root(
                                        t,
                                        stack_obj_may_be_self,
                                        &self_alias_vars,
                                        &self_alias_raw_locals,
                                        &self_alias_raw_temps,
                                    ) || (!sim && matches!(kind(t), Some(K::Int(0))))
                                        || (!inherits
                                            && stack_obj_may_be_self
                                            && matches!(kind(t), Some(K::Int(1))))
                                    {
                                        mutates_self = true;
                                    }
                                    if is_ident(t, "me") || matches!(kind(t), Some(K::Int(0))) {
                                        mutates_me = true;
                                    }
                                    if stack_obj_may_be_self
                                        && (is_ident(t, "stack_obj")
                                            || matches!(kind(t), Some(K::Int(1))))
                                    {
                                        mutates_stack_obj = true;
                                    }
                                }
                            }
                        }
                        // Bare calls to `context = inherit` trees or (inside inherit) Sim trees.
                        if let Some(&callee_id) = inherit_callees.get(w.as_str()) {
                            if call_is_tested(i, i + 1) {
                                tested_callees.push(callee_id);
                            }
                            if !sim || stack_obj_may_be_self || inherits {
                                inherit_calls.push(callee_id);
                            }
                            if !sim && !inherits && stack_obj_may_be_self {
                                inherit_stack_calls.push(callee_id);
                            }
                        } else if inherits && let Some(&callee_id) = sim_callees.get(w.as_str()) {
                            if call_is_tested(i, i + 1) {
                                tested_callees.push(callee_id);
                            }
                            if stack_obj_may_be_self {
                                inherit_sim_calls.push(callee_id);
                            }
                        }
                    }
                    // `Self::callee(...)` calls to `context = inherit` or Sim trees.
                    if w == "Self"
                        && matches!(kind(i + 1), Some(K::ColonColon))
                        && let Some(K::Ident(callee_name)) = kind(i + 2)
                        && matches!(kind(i + 3), Some(K::LParen))
                    {
                        if let Some(&callee_id) = inherit_callees.get(callee_name.as_str()) {
                            if call_is_tested(i, i + 3) {
                                tested_callees.push(callee_id);
                            }
                            if !sim || stack_obj_may_be_self || inherits {
                                inherit_calls.push(callee_id);
                            }
                            if !sim && !inherits && stack_obj_may_be_self {
                                inherit_stack_calls.push(callee_id);
                            }
                        } else if inherits
                            && let Some(&callee_id) = sim_callees.get(callee_name.as_str())
                        {
                            if call_is_tested(i, i + 3) {
                                tested_callees.push(callee_id);
                            }
                            if stack_obj_may_be_self {
                                inherit_sim_calls.push(callee_id);
                            }
                        }
                    }
                    if matches!(
                        w.as_str(),
                        "destroy_self" | "set_graphic" | "set_dynamic_sprite"
                    ) && !prev_is_dot
                        && !prev_is_colon2
                        && matches!(kind(i + 1), Some(K::LParen))
                    {
                        mutates_self = true;
                        mutates_me = true;
                    }
                    if w == "remove_object"
                        && !prev_is_dot
                        && !prev_is_colon2
                        && matches!(kind(i + 1), Some(K::LParen))
                    {
                        if is_self_root(
                            i + 2,
                            stack_obj_may_be_self,
                            &self_alias_vars,
                            &self_alias_raw_locals,
                            &self_alias_raw_temps,
                        ) {
                            mutates_self = true;
                        }
                        if is_ident(i + 2, "me") {
                            mutates_me = true;
                        }
                        if stack_obj_may_be_self && is_ident(i + 2, "stack_obj") {
                            mutates_stack_obj = true;
                        }
                    }
                    if w == "lock"
                        && !prev_is_dot
                        && !prev_is_colon2
                        && matches!(kind(i + 1), Some(K::LParen))
                    {
                        if is_self_root(
                            i + 2,
                            stack_obj_may_be_self,
                            &self_alias_vars,
                            &self_alias_raw_locals,
                            &self_alias_raw_temps,
                        ) {
                            mutates_self = true;
                        }
                        if is_ident(i + 2, "me") {
                            mutates_me = true;
                        }
                        if stack_obj_may_be_self && is_ident(i + 2, "stack_obj") {
                            mutates_stack_obj = true;
                        }
                    }
                    if w == "self"
                        && !prev_is_dot
                        && matches!(kind(i + 1), Some(K::Dot))
                        && let Some(K::Ident(field)) = kind(i + 2)
                    {
                        if let Some(rest) = field.strip_prefix("attr_")
                            && let Ok(n) = rest.parse::<i16>()
                        {
                            states.insert(n);
                        }
                        if matches!(kind(i + 3), Some(K::LParen)) {
                            if let Some(&callee_id) = self_callees.get(field.as_str()) {
                                self_calls.push(callee_id);
                                if call_is_tested(i, i + 3) {
                                    tested_callees.push(callee_id);
                                }
                            }
                            if matches!(
                                field.as_str(),
                                "remove"
                                    | "refresh"
                                    | "run_functional"
                                    | "run_functional_with_icon"
                            ) {
                                mutates_self = true;
                            }
                        }
                    }
                    if w == "stack_obj"
                        && !prev_is_dot
                        && matches!(kind(i + 1), Some(K::Dot))
                        && let Some(K::Ident(field)) = kind(i + 2)
                        && matches!(kind(i + 3), Some(K::LParen))
                    {
                        if let Some(&callee_id) = sim_callees.get(field.as_str()) {
                            if call_is_tested(i, i + 3) {
                                tested_callees.push(callee_id);
                            }
                            if stack_obj_may_be_self {
                                if sim {
                                    self_calls.push(callee_id);
                                } else if inherits {
                                    inherit_sim_calls.push(callee_id);
                                }
                            }
                        }
                        if stack_obj_may_be_self
                            && matches!(
                                field.as_str(),
                                "remove"
                                    | "refresh"
                                    | "run_functional"
                                    | "run_functional_with_icon"
                            )
                        {
                            mutates_stack_obj = true;
                            if !inherits {
                                mutates_self = true;
                            }
                        }
                    }
                    if w == "me"
                        && !prev_is_dot
                        && matches!(kind(i + 1), Some(K::Dot))
                        && let Some(K::Ident(field)) = kind(i + 2)
                        && matches!(kind(i + 3), Some(K::LParen))
                        && matches!(
                            field.as_str(),
                            "remove" | "refresh" | "run_functional" | "run_functional_with_icon"
                        )
                    {
                        mutates_me = true;
                        if !sim && !inherits {
                            mutates_self = true;
                        }
                    }
                    // Detect assignments or mutating bit/flag methods on `self.*`, `me.*`,
                    // `stack_obj.*`, or tracked self-alias variables.
                    let tracks_place = is_ident(i, "self")
                        || is_ident(i, "me")
                        || (stack_obj_may_be_self && is_ident(i, "stack_obj"))
                        || self_alias_vars.contains(w.as_str());
                    if tracks_place && !prev_is_dot && !prev_is_colon2 {
                        let mut j = i + 1;
                        let mut mutated = false;
                        loop {
                            if matches!(kind(j), Some(K::Dot))
                                && let Some(K::Ident(seg)) = kind(j + 1)
                            {
                                if matches!(
                                    seg.as_str(),
                                    "set"
                                        | "clear"
                                        | "set_all"
                                        | "clear_all"
                                        | "set_bit"
                                        | "clear_bit"
                                ) && matches!(kind(j + 2), Some(K::LParen))
                                {
                                    mutated = true;
                                    break;
                                }
                                j += 2;
                            } else if matches!(kind(j), Some(K::LBracket)) {
                                let mut depth = 1usize;
                                j += 1;
                                while j < tokens.len() && depth > 0 {
                                    match tokens[j].kind {
                                        K::LBracket => depth += 1,
                                        K::RBracket => depth -= 1,
                                        _ => {}
                                    }
                                    j += 1;
                                }
                            } else {
                                break;
                            }
                        }
                        if j > i + 1 && kind(j).is_some_and(is_assign_op) {
                            mutated = true;
                        }
                        if mutated {
                            if is_self_root(
                                i,
                                stack_obj_may_be_self,
                                &self_alias_vars,
                                &self_alias_raw_locals,
                                &self_alias_raw_temps,
                            ) {
                                mutates_self = true;
                            }
                            if is_ident(i, "me") {
                                mutates_me = true;
                            }
                            if stack_obj_may_be_self && is_ident(i, "stack_obj") {
                                mutates_stack_obj = true;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    EmittedTreeEffects {
        mutates_self,
        mutates_me,
        mutates_stack_obj,
        returns_non_true_bool,
        states,
        self_calls,
        inherit_calls,
        inherit_stack_calls,
        inherit_sim_calls,
        tested_callees,
    }
}

fn lifecycle_header(t: &TreeModel, plan: &Plan) -> String {
    let b = &t.original;
    let frame_kind = if b.kind == 0 {
        String::new()
    } else {
        format!(", kind = {}", b.kind)
    };
    format!(
        "#[bhav(id = {}, args = {}, locals = {}, format = {:#06x}, revision = {}{frame_kind})]",
        t.id,
        b.args,
        plan.locals(t),
        b.format,
        b.revision,
    )
}

/// `text` as the inside of a v2 string literal.
fn v2_string_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn hex_u32(v: u32) -> String {
    format!("0x{:04X}_{:04X}", v >> 16, v & 0xFFFF)
}

/// Removes the common leading indentation of `lines` (blank lines ignored).
fn dedent(lines: &[&str]) -> Vec<String> {
    let indent_of = |l: &str| l.chars().take_while(|c| c.is_whitespace()).count();
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| indent_of(l))
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            l.chars()
                .skip(indent)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

/// Byte spans of one written v2 line's tokens (identifiers and numbers, strings, single
/// punctuation), or `None` for a line with a comment.
fn ladder_tokens(line: &str) -> Option<Vec<std::ops::Range<usize>>> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let from = i;
        if c == b'"' {
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(b.len());
        } else if c == b'/' && b.get(i + 1).is_some_and(|n| matches!(n, b'/' | b'*')) {
            return None;
        } else if c.is_ascii_alphanumeric() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
        } else {
            i += line[i..].chars().next().map_or(1, char::len_utf8);
        }
        out.push(from..i);
    }
    Some(out)
}

/// Allows `frame_headroom` on a tree whose original already has more nodes or locals than
/// the lint asks for: a faithful lift keeps the original's size. Written between the
/// tree's attribute and its header line, which the lint reports.
fn write_frame_allow(out: &mut Out, original: &BhavChunk) {
    if original.instructions.len() > crate::v2::lint::FRAME_NODE_WARN
        || original.locals > crate::v2::lint::FRAME_LOCAL_WARN
    {
        out.line(SIZE_ALLOW);
    }
}

fn write_raw_block(out: &mut Out, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    out.line("raw {");
    out.indent += 1;
    for l in lines {
        out.line(explicit_false_exit(l));
    }
    out.indent -= 1;
    out.line("}");
}

/// The value a body that is just `return true;` or `return false;` returns.
/// Whether `text` is one call, `path(args)` (`globals::f(1)`, `sim.debit_funds(5)`), so
/// that `text?` applies `?` to the call. A bitflags test (`x.is_empty()`) reads oddly with
/// `?` and is left alone.
/// `.air` text with the `locals:` count left out of every tree header
/// (`tree ID "label" (.., locals: N, ..) {`), and the count each header declared.
fn without_locals(air: &str) -> (String, BTreeMap<u16, u16>) {
    let mut out = String::with_capacity(air.len());
    let mut declared = BTreeMap::new();
    for line in air.split_inclusive('\n') {
        let header = line
            .trim_start()
            .strip_prefix("tree ")
            .and_then(|rest| rest.split_once(' '))
            .and_then(|(id, _)| id.parse::<u16>().ok())
            .and_then(|id| Some((id, line.rfind(" (")?)))
            .and_then(|(id, open)| {
                let head = &line[open..];
                let start = head.find("locals: ")?;
                let digits = head[start + 8..]
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(head.len() - start - 8);
                let end = start + 8 + digits;
                declared.insert(id, head[start + 8..end].parse::<u16>().ok()?);
                // The field with its separator: `, locals: N` or `locals: N, `.
                let (cut_start, cut_end) = if head[..start].ends_with(", ") {
                    (start - 2, end)
                } else if head[end..].starts_with(", ") {
                    (start, end + 2)
                } else {
                    (start, end)
                };
                Some(format!(
                    "{}{}{}",
                    &line[..open],
                    &head[..cut_start],
                    &head[cut_end..]
                ))
            });
        out.push_str(header.as_deref().unwrap_or(line));
    }
    (out, declared)
}

fn is_call_text(text: &str) -> bool {
    let Some(open) = text.find('(') else {
        return false;
    };
    let path = &text[..open];
    if path.is_empty()
        || !path.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.'))
        || path.ends_with("is_empty")
        || !text.ends_with(')')
    {
        return false;
    }
    // The `(` after the path closes at the very end.
    let mut depth = 0usize;
    for (i, c) in text[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return open + i + 1 == text.len();
                }
            }
            '"' => return false,
            _ => {}
        }
    }
    false
}

fn single_return(body: &[Stmt]) -> Option<bool> {
    match body {
        [Stmt::Return { target, .. }] => match target {
            Target::ReturnTrue => Some(true),
            Target::ReturnFalse => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// A bare `call N(..);` line in AIR exits the tree false when the call returns false; it
/// is written `if !call N(..) { return false; }`, the same node with the exit spelled out
/// (lint `raw_bare_call_false_exit` asks for it before v2 code).
fn explicit_false_exit(line: &str) -> Cow<'_, str> {
    let body = line.trim_start();
    let indent = &line[..line.len() - body.len()];
    match body.strip_suffix(';') {
        Some(call) if call.starts_with("call ") && call.ends_with(')') && !call.contains("->") => {
            Cow::Owned(format!("{indent}if !{call} {{ return false; }}"))
        }
        _ => Cow::Borrowed(line),
    }
}

struct Translator<'a> {
    model: &'a Model,
    plan: &'a Plan,
    tree: &'a TreeModel,
    sim: bool,
    /// `#[context(inherit)]`: the runner's cells are `me.*` and the stack object's
    /// `stack_obj.*`; `self` and `sim` are not written.
    inherit: bool,
    /// Pre-order index of the next statement.
    next_id: usize,
    /// Pending raw lines, merged into one `raw { ... }` block.
    raw: Vec<String>,
    raw_count: usize,
    ranges: &'a mut Vec<StmtRange>,
    loop_depth: usize,
    /// Inside an `animate(...) |event| { ... }` handler, where `param[0]` is `event`.
    in_handler: bool,
    /// How many animation handlers enclose the statement being written.
    handler_depth: usize,
    /// The labelled loops and blocks being written, innermost last, each with the
    /// [`handler_depth`](Self::handler_depth) it sits at (a jump may not leave a handler).
    labels: Vec<(String, usize)>,
    /// The labels written raw code jumps to: the construct each names must go raw with it,
    /// since a label does not reach into a `raw { }` block.
    raw_escapes: BTreeSet<String>,
    /// The local the tree's first statement saves `stack_obj` into, when that save exists
    /// only for `for` loops to restore from (v2 writes its own save for them), and how many
    /// loops restore from it.
    hoisted_save: Option<(i16, usize)>,
    /// How many of those loops were written as `for` loops (each consumes its restore).
    hoisted_used: usize,
    /// Whether a comparison of two literals was written (see [`Plan::keep_literal_compares`]).
    literal_compare: std::cell::Cell<bool>,
    /// The binding of the innermost `for p in lot.sims()` (`None` outside one, or inside
    /// a `lot.objects()` loop nested in it).
    sims_loop: Option<String>,
    /// The binding of the innermost `for` loop whose cursor is `stack_obj` itself: inside it,
    /// the stack object's cells are the binding's (`o.data[i]`, `p.person[i]`).
    cursor: Option<String>,
    /// How many `for` loops enclose the statement being written.
    for_depth: usize,
    /// Number of leading frame slots declared for builtins with named local operands.
    named_locals: u16,
    /// The tree names its locals although it is written without the extra idioms (see
    /// [`Plan::unname_locals`]).
    plain_names: bool,
    /// Whether an extra idiom was written (see [`Translator::extra`]).
    extras: std::cell::Cell<bool>,
    /// Whether `if` arms were merged (see [`Translator::merge_arms`]).
    merged: bool,
    /// Whether a temps call to a tree with arguments was named (see [`Plan::keep_temps_raw`]).
    temps_named: std::cell::Cell<bool>,
    /// Whether a wave 2 spelling was written (see [`Translator::wave2`]).
    wave2_used: std::cell::Cell<bool>,
    /// Whether a wave 3 spelling was written (see [`Translator::wave3`]).
    wave3_used: std::cell::Cell<bool>,
    /// Whether an unnamed local was read or written as `local[N]` (see
    /// [`Translator::local_word`]).
    local_read: std::cell::Cell<bool>,
    /// Whether an unnamed local was written as `local[N]`.
    local_write: std::cell::Cell<bool>,
    /// A Sim tree that assigns `stack_obj`: the stack object's cells are written
    /// `stack_obj.attr[i]` / `stack_obj.slot[i]` (the same operands), since `self` would
    /// name another object after the assignment (lint `stack_obj_clobber_after_self`).
    stack_moves: bool,
    /// The statement being written (its pre-order index), or [`OUTSIDE_STMTS`]: whose
    /// switches the idiom gates read ([`Plan::stmt_drops`]).
    cur: std::cell::Cell<usize>,
    /// The statements an idiom gate refused for the tree's own switches
    /// ([`Generated::refused`]).
    refused: std::cell::RefCell<BTreeSet<usize>>,
    /// The statements that left out a primitive's `padN:` bytes ([`Self::pads`]).
    pads_omitted: std::cell::RefCell<BTreeSet<usize>>,
}

/// The person word `fame` names.
const FAME: i16 = 81;

/// Clear Motive Changes' operands (opcode 29), as the lowering writes them.
const CLEAR_MOTIVE_CHANGES: [u8; 8] = [0, 0, 0, 1, 0, 0, 0, 0];

/// PR I-4's `padN: 0xNN` options: one per operand byte that differs from what the call
/// writes without them, in byte order.
fn pad_bytes(operands: &[u8; 8], base: &[u8; 8]) -> Vec<(usize, u8)> {
    (0..8)
        .filter(|&i| operands[i] != base[i])
        .map(|i| (i, operands[i]))
        .collect()
}

impl Translator<'_> {
    /// Whether a primitive writes the `padN:` bytes it has (asked only when it has some).
    /// The VM reads none of them (`apply_operand_pad` refuses any other), so behavioral
    /// mode leaves them out unless they make the tree identical ([`Plan::keep_pads`]), and,
    /// once the lift converges, only where they were left out then ([`Plan::settled_pads`]).
    /// Strict mode compares bytes and keeps them.
    fn pads(&self) -> bool {
        let id = self.tree.id;
        let cur = self.cur.get();
        if !self.model.behavioral
            || self.plan.keep_pads.contains(&id)
            || self
                .plan
                .settled_pads
                .as_ref()
                .is_some_and(|settled| !settled.get(&id).is_some_and(|stmts| stmts.contains(&cur)))
        {
            return true;
        }
        self.pads_omitted.borrow_mut().insert(cur);
        false
    }

    /// Whether the extra idioms are on for this tree, noting that one is written. These are
    /// the PR E spellings (`match`, `inc_lt` / `dec_gt`, `param[n]`, `self.slot[i]`,
    /// `p.person[i]` / `p.kind`, `run_functional`, `set_dynamic_sprite`,
    /// `push_interaction(object: ..)`, the padded `notify_out_of_idle()`). Some lower
    /// differently from the original (`run_functional` and `p.person` restore `stack_obj`),
    /// and one the checker cannot prove would cost the whole tree its style, so a tree that
    /// is not proven with them is retried without them before it moves down a style.
    fn extra(&self) -> bool {
        if self.dropped(DROP_EXTRAS) {
            return false;
        }
        self.extras.set(true);
        true
    }

    /// Whether the statement being written is written without `drop` ([`DROP_WAVE3`] ..).
    /// A statement the tree's own switches refuse is noted, for [`restore_idioms`].
    fn dropped(&self, drop: u8) -> bool {
        let cur = self.cur.get();
        let restored = self
            .plan
            .restored
            .get(&self.tree.id)
            .and_then(|r| r.get(&cur));
        match restored {
            Some(drops) => drops & drop != 0,
            None if self.plan.tree_drops(self.tree.id) & drop != 0 => {
                if cur != OUTSIDE_STMTS {
                    self.refused.borrow_mut().insert(cur);
                }
                true
            }
            None => false,
        }
    }

    /// [`Self::extra`] for the wave 2 spellings (`?`, joined arms, `.remove()`,
    /// `set_to_next` into a cell, `find_best_object` and dialogs as conditions, the
    /// definition and job cells, `create_object`, icon locals, relationship values, motive
    /// changes, named temps calls), noting that one is written. A tree one of them breaks is
    /// written without all of them ([`Plan::drop_wave2`]) before it loses the older extras.
    fn wave2(&self) -> bool {
        if self.dropped(DROP_WAVE2) || !self.extra() {
            return false;
        }
        self.wave2_used.set(true);
        true
    }

    /// Whether this tree may use the wave 3 spellings (the temp-indexed, neighbor and
    /// advertisement cells PR I-4 named), noting that one is written. They sit under the
    /// wave 2 switch: a tree one of them breaks is written without them
    /// ([`Plan::drop_wave3`]) before it loses the wave 2 spellings.
    fn wave3(&self) -> bool {
        if self.dropped(DROP_WAVE3) || !self.wave2() {
            return false;
        }
        self.wave3_used.set(true);
        true
    }

    fn flush_raw(&mut self, out: &mut Out) {
        let lines = std::mem::take(&mut self.raw);
        write_raw_block(out, &lines);
    }

    fn forced_raw(&self, id: usize) -> bool {
        self.plan
            .raw_stmts
            .get(&self.tree.id)
            .is_some_and(|s| s.contains(&id))
    }

    /// The lifted `.air` lines of statement `s` (a compound statement up to its `}`).
    fn lifted_lines(&self, s: &Stmt) -> Vec<String> {
        let lifted = &self.tree.lifted;
        let first = stmt_span_line(s).saturating_sub(1);
        let Some(head) = lifted.get(first) else {
            return Vec::new();
        };
        let indent = head.len() - head.trim_start().len();
        let mut end = first;
        if head.trim_end().ends_with('{') {
            for (i, l) in lifted.iter().enumerate().skip(first + 1) {
                let li = l.len() - l.trim_start().len();
                let t = l.trim();
                if li == indent && t.starts_with('}') && !t.ends_with('{') {
                    end = i;
                    break;
                }
            }
        }
        let lines: Vec<&str> = lifted[first..=end].iter().map(String::as_str).collect();
        dedent(&lines)
    }

    /// Writes statement `s` (statement `id`) raw. Whatever its own translation left out of
    /// it is not written, so its statements' pad omissions are forgotten
    /// ([`Generated::pads_omitted`]).
    fn emit_raw(&mut self, id: usize, s: &Stmt) {
        let end = id + count_stmts(std::slice::from_ref(s));
        self.pads_omitted
            .borrow_mut()
            .retain(|stmt| !(id..end).contains(stmt));
        let mut lines = self.lifted_lines(s);
        if lines.iter().any(|l| l.contains("bcon[")) && self.extra() {
            lines = lines.iter().map(|l| self.model.name_bcons(l)).collect();
        }
        self.raw.extend(lines);
        self.raw_count += 1;
        self.raw_escapes.extend(escaped_labels(s));
    }

    /// Writes labelled construct `s` (statement `id`) with `write`, which writes its head,
    /// body and `}` inside the label's scope; writes `s` raw instead when raw code inside
    /// jumps to the label.
    fn labelled(
        &mut self,
        id: usize,
        s: &Stmt,
        label: &str,
        out: &mut Out,
        write: impl FnOnce(&mut Self, &mut Out),
    ) {
        self.flush_raw(out);
        let lines = out.lines.len();
        let indent = out.indent;
        let ranges = self.ranges.len();
        let raw_count = self.raw_count;
        let hoisted_used = self.hoisted_used;
        let escapes = self.raw_escapes.clone();
        self.labels.push((label.to_owned(), self.handler_depth));
        write(self, out);
        self.labels.pop();
        if self.raw_escapes.contains(label) {
            out.lines.truncate(lines);
            out.indent = indent;
            self.ranges.truncate(ranges);
            self.raw_count = raw_count;
            self.hoisted_used = hoisted_used;
            self.raw_escapes = escapes;
            self.raw.clear();
            self.next_id = id + count_stmts(std::slice::from_ref(s));
            self.emit_raw(id, s);
        }
    }

    /// Whether `panic!()` (and `f(..)?`) may stand for `return error;` here. In an
    /// animation's event handler, a closure, only with no cleanup around it: there the two
    /// expand byte for byte the same (#532), and the `for` loops' `stack_obj` restores are
    /// the cleanups a lift writes.
    fn may_panic(&self) -> bool {
        !self.in_handler || (self.for_depth == 0 && self.wave3())
    }

    /// `break 'label;` / `continue 'label;` when v2 can jump there from here.
    fn labelled_jump(&self, keyword: &str, label: &str) -> Option<String> {
        let &(_, depth) = self.labels.iter().rev().find(|(l, _)| l == label)?;
        (depth == self.handler_depth).then(|| format!("{keyword} '{label};"))
    }

    fn block(&mut self, body: &[Stmt], out: &mut Out) {
        let outer = self.cur.get();
        let mut i = 0;
        while i < body.len() {
            // The idioms a statement writes (or a run of statements folded into one) are
            // switched by the first statement's own switches.
            self.cur.set(self.next_id);
            if let Some(used) = self.for_each_loop(&body[i..], out) {
                i += used;
                continue;
            }
            if let Some(used) = self.value_builtin(&body[i..], out) {
                i += used;
                continue;
            }
            if let Some(used) = self.pair(&body[i..], out) {
                i += used;
                continue;
            }
            self.stmt(&body[i], out);
            i += 1;
        }
        self.cur.set(outer);
    }

    /// Records the output lines `start..` as idiomatic statement `id`.
    fn record(&mut self, id: usize, start: usize, out: &Out) {
        self.ranges.push(StmtRange {
            start,
            end: out.lines.len().saturating_sub(1),
            tree: self.tree.id,
            stmt: id,
        });
    }

    fn stmt(&mut self, s: &Stmt, out: &mut Out) {
        let id = self.next_id;
        self.next_id += 1;
        let skip_children = |me: &mut Self| me.next_id = id + count_stmts(std::slice::from_ref(s));
        if self.forced_raw(id) {
            self.emit_raw(id, s);
            skip_children(self);
            return;
        }
        match s {
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                if self.try_dialog(id, cond, then_body, else_body, out) {
                    return;
                }
                if self.match_chain(id, s, out) {
                    return;
                }
                if self.return_compare(id, cond, then_body, else_body, out) {
                    return;
                }
                // `if !f(..) { panic!(); }` is `f(..)?;`: v2 lowers both to the same test
                // with the same error exit. With the other arm a plain return,
                // `if f(..) { return X; } else { panic!(); }` is `f(..)?; return X;`.
                let is_error = |body: &[Stmt]| {
                    matches!(
                        body,
                        [Stmt::Return {
                            target: Target::Error,
                            ..
                        }]
                    )
                };
                let after = if else_body.is_empty() && is_error(then_body) {
                    Some((true, None))
                } else if is_error(then_body) {
                    single_return(else_body).map(|r| (true, Some(r)))
                } else if is_error(else_body) {
                    single_return(then_body).map(|r| (false, Some(r)))
                } else {
                    None
                };
                if let Some((negated, then)) = after
                    && self.may_panic()
                    && (id + 1..id + count_stmts(std::slice::from_ref(s)))
                        .all(|c| !self.forced_raw(c))
                    && let Some(c) = self.cond(cond)
                    && let Some(call) = (if negated {
                        c.strip_prefix('!')
                    } else {
                        Some(c.as_str())
                    })
                    .filter(|t| is_call_text(t))
                    && self.wave2()
                {
                    self.flush_raw(out);
                    let start = out.lines.len();
                    out.line(format!("{call}?;"));
                    if let Some(r) = then {
                        out.line(format!("return {r};"));
                    }
                    skip_children(self);
                    self.record(id, start, out);
                    return;
                }
                let Some(c) = self.cond(cond) else {
                    self.emit_raw(id, s);
                    skip_children(self);
                    return;
                };
                self.flush_raw(out);
                let start = out.lines.len();
                out.line(format!("if {c} {{"));
                self.if_rest(id, start, then_body, else_body, out);
                if !self.merge_arms(id, start, out) {
                    self.constant_ladder(id, start, out);
                }
            }
            Stmt::While {
                cond, body, label, ..
            } => match label {
                Some(l) => self.labelled(id, s, l, out, |me, out| {
                    me.write_while(id, s, cond, body, Some(l), out);
                }),
                None => self.write_while(id, s, cond, body, None, out),
            },
            Stmt::Loop { body, label, .. } => match label {
                Some(l) => self.labelled(id, s, l, out, |me, out| {
                    me.write_loop(id, body, Some(l), out);
                }),
                None => self.write_loop(id, body, None, out),
            },
            Stmt::Block { body, label, .. } => self.labelled(id, s, label, out, |me, out| {
                let start = out.lines.len();
                out.line(format!("'{label}: {{"));
                out.indent += 1;
                me.block(body, out);
                me.flush_raw(out);
                out.indent -= 1;
                out.line("}");
                me.record(id, start, out);
            }),
            _ => match self.simple(s) {
                Some(text) => {
                    self.flush_raw(out);
                    let start = out.lines.len();
                    out.line(text);
                    self.record(id, start, out);
                }
                None => self.emit_raw(id, s),
            },
        }
    }

    /// `while` statement `id` (or an animation's handler loop), `'label:` when it has one.
    fn write_while(
        &mut self,
        id: usize,
        s: &Stmt,
        cond: &Condition,
        body: &[Stmt],
        label: Option<&str>,
        out: &mut Out,
    ) {
        let skip_children = |me: &mut Self| me.next_id = id + count_stmts(std::slice::from_ref(s));
        let animate = self.animate_loop(cond, body.is_empty());
        let handler = animate.is_some();
        let header = match animate {
            Some((chain, event_local)) if body.is_empty() => {
                self.flush_raw(out);
                let start = out.lines.len();
                let play = match event_local {
                    Some(loc) => format!("{chain}.play(&mut {loc});"),
                    None => format!("{chain}.play();"),
                };
                out.line(play);
                self.record(id, start, out);
                return;
            }
            Some(_) if label.is_some() => {
                self.emit_raw(id, s);
                skip_children(self);
                return;
            }
            Some((chain, event_local)) => match event_local {
                Some(loc) => format!("{chain}.play_events(&mut {loc}, |event| {{"),
                None => format!("{chain}.play_events(|event| {{"),
            },
            None => match self.cond(cond) {
                Some(c) => match label {
                    Some(l) => format!("'{l}: while {c} {{"),
                    None => format!("while {c} {{"),
                },
                None => {
                    self.emit_raw(id, s);
                    skip_children(self);
                    return;
                }
            },
        };
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(header);
        out.indent += 1;
        self.loop_depth += 1;
        let outer_handler = self.in_handler;
        self.in_handler |= handler;
        self.handler_depth += usize::from(handler);
        self.block(body, out);
        self.handler_depth -= usize::from(handler);
        self.in_handler = outer_handler;
        self.loop_depth -= 1;
        self.flush_raw(out);
        out.indent -= 1;
        out.line(if handler { "});" } else { "}" });
        self.record(id, start, out);
    }

    /// `loop` statement `id`, `'label:` when it has one.
    fn write_loop(&mut self, id: usize, body: &[Stmt], label: Option<&str>, out: &mut Out) {
        self.flush_raw(out);
        // A primitive whose true branch is itself: the original's own loop (a
        // breakpoint trap, for one), which runs until the VM errors the object out.
        // A comparison with both branches back to itself (`if dec_gt(..) {}`) loops
        // the same way; a comparison never yields.
        let self_compare = |c: &Condition| match c {
            Condition::Compare { .. } => true,
            Condition::Not(c) => matches!(c.as_ref(), Condition::Compare { .. }),
            _ => false,
        };
        let allow = match body {
            [
                Stmt::Primitive {
                    prim,
                    branches: None,
                    ..
                },
            ] => {
                out.line(if matches!(unpadded(prim), PrimitiveCall::Breakpoint { .. }) {
                        "// antics-lint: allow(unbounded_loop_without_yield): the original's breakpoint loops on itself"
                    } else {
                        "// antics-lint: allow(unbounded_loop_without_yield): the original's node loops on itself"
                    });
                Some(out.lines.len() - 1)
            }
            [
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                },
            ] if then_body.is_empty() && else_body.is_empty() && self_compare(cond) => {
                out.line(
                        "// antics-lint: allow(unbounded_loop_without_yield): the original's node loops on itself",
                    );
                Some(out.lines.len() - 1)
            }
            _ => None,
        };
        let start = out.lines.len();
        out.line(match label {
            Some(l) => format!("'{l}: loop {{"),
            None => "loop {".to_owned(),
        });
        out.indent += 1;
        self.loop_depth += 1;
        self.block(body, out);
        self.loop_depth -= 1;
        self.flush_raw(out);
        out.indent -= 1;
        out.line("}");
        // Lint does not look inside a raw body, so an allow over one suppresses
        // nothing (`stale_lint_allow`): it stays a plain comment, on the same line
        // (statement ranges count lines).
        if let Some(at) = allow
            && out.lines[at + 1..].iter().any(|l| l.trim() == "raw {")
        {
            out.lines[at] = out.lines[at].replacen(
                "antics-lint: allow(unbounded_loop_without_yield): the",
                "The",
                1,
            );
        }
        self.record(id, start, out);
    }

    /// `if a op b { return true; } else { return false; }` as `return a op b;`, and the
    /// other polarity as `return !(a op b);`: each lowers to the same compare node with
    /// the same exits (so the same last result). Also a primitive test or a tree call
    /// returned whole (`return can_afford(..);`, `return !f();`), one node either way.
    fn return_compare(
        &mut self,
        id: usize,
        cond: &Condition,
        then_body: &[Stmt],
        else_body: &[Stmt],
        out: &mut Out,
    ) -> bool {
        let (cond, negated) = match cond {
            Condition::Not(inner) => (inner.as_ref(), true),
            c => (c, false),
        };
        let compare = matches!(
            cond,
            Condition::Compare {
                op: CompareOp::Gt
                    | CompareOp::Lt
                    | CompareOp::Eq
                    | CompareOp::Ge
                    | CompareOp::Le
                    | CompareOp::Ne
                    | CompareOp::FlagTest,
                ..
            }
        );
        // A call returns its result as one node (`if call N { return true; } return false;`),
        // but a `-> Result` one is no `bool` to return.
        let call = match cond {
            Condition::Call {
                target: CallTarget::Id(callee),
                ..
            } => {
                !std_global(*callee).is_some_and(|g| g.result)
                    || !self.model.std_globals.contains(callee)
            }
            _ => false,
        };
        if !compare && !call && !matches!(cond, Condition::Primitive { .. }) {
            return false;
        }
        let (Some(on_true), Some(on_false)) = (single_return(then_body), single_return(else_body))
        else {
            return false;
        };
        if on_true == on_false || self.forced_raw(id + 1) || self.forced_raw(id + 2) {
            return false;
        }
        let Some(c) = self.cond(cond) else {
            return false;
        };
        self.flush_raw(out);
        let start = out.lines.len();
        if on_true != negated {
            out.line(format!("return {c};"));
        } else if compare {
            out.line(format!("return !({c});"));
        } else {
            out.line(format!("return !{c};"));
        }
        self.record(id, start, out);
        self.next_id = id + 3;
        true
    }

    fn try_dialog(
        &mut self,
        id: usize,
        cond: &Condition,
        then_body: &[Stmt],
        else_body: &[Stmt],
        out: &mut Out,
    ) -> bool {
        let (cond, success, failure, failure_id, failure_first) =
            if let Condition::Not(inner) = cond {
                (inner.as_ref(), else_body, then_body, id + 1, true)
            } else {
                (
                    cond,
                    then_body,
                    else_body,
                    id + 1 + count_stmts(then_body),
                    false,
                )
            };
        if self.forced_raw(failure_id)
            || !matches!(
                failure,
                [Stmt::Return {
                    target: Target::Error,
                    ..
                }]
            )
        {
            return false;
        }
        let Condition::Primitive { prim, .. } = cond else {
            return false;
        };
        let Some(dialog) = self.dialog(prim) else {
            return false;
        };
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(format!("{dialog}?;"));
        self.record(id, start, out);
        if failure_first {
            self.next_id += 1;
            self.block(success, out);
        } else {
            self.block(success, out);
            self.next_id += 1;
        }
        true
    }

    /// A dialog, `Dialog::ok(title, message)...show()`: true for its first button.
    fn dialog(&self, prim: &PrimitiveCall) -> Option<String> {
        let PrimitiveCall::Dialog {
            kind,
            message,
            title,
            button1,
            button2,
            button3,
            mode4_str,
            flags,
        } = prim
        else {
            return None;
        };
        let index = |s: &StringRef| match s {
            StringRef::Index(i) => Some(*i),
            _ => None,
        };
        let title = index(title)?;
        let message = index(message)?;
        let b1 = index(button1)?;
        let b2 = index(button2)?;
        let b3 = index(button3)?;
        let m4 = index(mode4_str)?;
        let mut chain = match kind {
            0 => format!("Dialog::ok({title}, {message})"),
            1 => format!("Dialog::yes_no({title}, {message})"),
            2 => format!("Dialog::yes_no_cancel({title}, {message})"),
            3 => format!("Dialog::text_entry({title}, {message})"),
            4 => format!("Dialog::icon({title}, {message})"),
            other => format!("Dialog::custom({other}, {title}, {message})"),
        };
        if b1 != 0 {
            chain.push_str(&format!(".button1({b1})"));
        }
        if b2 != 0 {
            chain.push_str(&format!(".button2({b2})"));
        }
        if b3 != 0 {
            chain.push_str(&format!(".button3({b3})"));
        }
        if m4 != 0 {
            chain.push_str(&format!(".mode4_str({m4})"));
        }
        if *flags != 0 {
            chain.push_str(&format!(".flags({flags})"));
        }
        self.extra().then(|| format!("{chain}.show()"))
    }

    /// The rest of an `if` after its header line: the body, an `else if` (when the `else`
    /// holds just a translatable `if`) or `else`, and the closing brace.
    fn if_rest(
        &mut self,
        id: usize,
        start: usize,
        then_body: &[Stmt],
        else_body: &[Stmt],
        out: &mut Out,
    ) {
        out.indent += 1;
        self.block(then_body, out);
        self.flush_raw(out);
        out.indent -= 1;
        // The `else if` condition is the nested `if`'s, written with its own switches.
        let outer = self.cur.get();
        self.cur.set(self.next_id);
        if let [
            Stmt::If {
                cond,
                then_body: inner_then,
                else_body: inner_else,
                ..
            },
        ] = else_body
            // An `if` that only returns its condition is left to `else { return c; }`.
            && !(single_return(inner_then).is_some()
                && single_return(inner_else).is_some_and(|f| Some(!f) == single_return(inner_then)))
            && !self.forced_raw(self.next_id)
            && let Some(c) = self.cond(cond)
        {
            let inner_id = self.next_id;
            self.next_id += 1;
            let inner_start = out.lines.len();
            out.line(format!("}} else if {c} {{"));
            self.if_rest(inner_id, inner_start, inner_then, inner_else, out);
            self.cur.set(outer);
            self.record(id, start, out);
            return;
        }
        self.cur.set(outer);
        if !else_body.is_empty() {
            out.line("} else {");
            out.indent += 1;
            self.block(else_body, out);
            self.flush_raw(out);
            out.indent -= 1;
        }
        out.line("}");
        self.record(id, start, out);
    }

    /// Merges the arms of the `if` chain at lines `start..`, in place:
    /// - adjacent `if a { X } else if b { X }` arms with the same body become
    ///   `if a || b { X }` (`||` tests `b` only when `a` fails, as the chain does);
    /// - statements every arm ends with, when the chain has a final `else`, move after it:
    ///   each path runs them after its arm, as before.
    ///
    /// v2 lowers either to one copy where the lift wrote one per arm, so the tree is
    /// retried arm by arm ([`Plan::unmerge`]) when it is then not proven. Returns whether
    /// it rewrote the chain.
    fn merge_arms(&mut self, id: usize, start: usize, out: &mut Out) -> bool {
        if self.plan.unmerged.contains(&self.tree.id) {
            return false;
        }
        let lines = &out.lines[start..];
        let Some(head) = lines.first() else {
            return false;
        };
        let indent = head.len() - head.trim_start().len();
        let Some(first) = head
            .trim_start()
            .strip_prefix("if ")
            .and_then(|h| h.strip_suffix(" {"))
        else {
            return false;
        };
        // (condition, body lines) per arm; `None` is the final `else`.
        let mut arms: Vec<(Option<String>, Vec<String>)> =
            vec![(Some(first.to_owned()), Vec::new())];
        let mut closed = false;
        for l in &lines[1..] {
            if closed {
                return false;
            }
            if l.len() - l.trim_start().len() > indent || l.trim().is_empty() {
                arms.last_mut().expect("an arm").1.push(l.clone());
                continue;
            }
            let t = l.trim_start();
            if t == "}" {
                closed = true;
            } else if t == "} else {" {
                arms.push((None, Vec::new()));
            } else if let Some(c) = t
                .strip_prefix("} else if ")
                .and_then(|h| h.strip_suffix(" {"))
            {
                arms.push((Some(c.to_owned()), Vec::new()));
            } else {
                return false;
            }
        }
        if !closed
            || arms.iter().any(|(c, body)| {
                body.is_empty() || c.as_deref().is_some_and(|c| c.starts_with("let "))
            })
        {
            return false;
        }
        let mut changed = false;
        // `if a { X } else if b { X }` -> `if a || b { X }`.
        let mut k = 0;
        while k + 1 < arms.len() {
            if arms[k].1 == arms[k + 1].1 && arms[k + 1].0.is_some() {
                let (next, _) = arms.remove(k + 1);
                let cond = arms[k].0.as_mut().expect("a tested arm");
                *cond = format!("{cond} || {}", next.expect("a tested arm"));
                changed = true;
            } else {
                k += 1;
            }
        }
        // The statements every arm ends with move after the chain.
        let arm_indent = indent + 4;
        // A statement starts at its first line, or at the comments just before it (a lint
        // `allow` belongs to the statement it precedes); a comment is not a statement.
        let starts = |body: &[String]| -> Vec<usize> {
            let mut out = Vec::new();
            let mut comments: Option<usize> = None;
            for (i, l) in body.iter().enumerate() {
                let t = l.trim_start();
                if l.len() - t.len() != arm_indent || t.starts_with('}') || t.is_empty() {
                    continue;
                }
                if t.starts_with("//") {
                    comments.get_or_insert(i);
                } else {
                    out.push(comments.take().unwrap_or(i));
                }
            }
            out
        };
        let mut tail: Vec<String> = Vec::new();
        if arms.len() > 1
            && arms.last().is_some_and(|a| a.0.is_none())
            // A `let` an arm declares may be what its tail reads.
            && !arms.iter().any(|(_, body)| {
                body.iter().any(|l| {
                    l.len() - l.trim_start().len() == arm_indent
                        && (l.trim_start().starts_with("let ")
                            || l.trim_start().starts_with("const "))
                })
            })
        {
            let all_starts: Vec<Vec<usize>> = arms.iter().map(|(_, b)| starts(b)).collect();
            // Common trailing statements, compared as text.
            let mut n = 0;
            'grow: loop {
                let next = n + 1;
                let mut text: Option<&[String]> = None;
                for ((_, body), st) in arms.iter().zip(&all_starts) {
                    // Every arm keeps at least one statement of its own.
                    if st.len() <= next {
                        break 'grow;
                    }
                    let from = st[st.len() - next];
                    let slice = &body[from..];
                    match text {
                        None => text = Some(slice),
                        Some(t) if t == slice => {}
                        Some(_) => break 'grow,
                    }
                }
                n = next;
            }
            if n > 0 {
                let (_, body) = &arms[0];
                let from = all_starts[0][all_starts[0].len() - n];
                tail = body[from..]
                    .iter()
                    .map(|l| l.strip_prefix("    ").unwrap_or(l).to_owned())
                    .collect();
                for ((_, body), st) in arms.iter_mut().zip(&all_starts) {
                    body.truncate(st[st.len() - n]);
                }
                changed = true;
            }
        }
        if !changed || !self.wave2() {
            return false;
        }
        let pad = " ".repeat(indent);
        let mut rewritten = Vec::new();
        for (k, (cond, body)) in arms.into_iter().enumerate() {
            rewritten.push(match (k, cond) {
                (0, Some(c)) => format!("{pad}if {c} {{"),
                (_, Some(c)) => format!("{pad}}} else if {c} {{"),
                (_, None) => format!("{pad}}} else {{"),
            });
            rewritten.extend(body);
        }
        rewritten.push(format!("{pad}}}"));
        rewritten.extend(tail);
        out.lines.truncate(start);
        out.lines.extend(rewritten);
        // The statements inside are one statement now: a failure there writes the `if` raw.
        self.ranges
            .retain(|r| r.tree != self.tree.id || r.start < start);
        self.record(id, start, out);
        self.merged = true;
        true
    }

    /// v2 PR H's branch specialization, `const K = if c { a } else { b };`, for an `if`
    /// whose arms are the same text but for integer literals in value positions: the arms
    /// become one copy reading `K`, which v2 copies per arm again. v2 copies the statements
    /// up to the last one naming `K` and joins after them, so the arm's last statement
    /// must name it; and the arm declares no `let`, which the copy would leave in scope
    /// after the join. Lines `start..` are the written `if`; rewritten in place when it
    /// applies.
    fn constant_ladder(&mut self, id: usize, start: usize, out: &mut Out) {
        let lines = &out.lines[start..];
        let Some(head) = lines.first() else {
            return;
        };
        let indent = head.len() - head.trim_start().len();
        let Some(cond) = head
            .trim_start()
            .strip_prefix("if ")
            .and_then(|h| h.strip_suffix(" {"))
        else {
            return;
        };
        // The `if`'s own lines: the header, `} else {` and the closing `}`.
        let own: Vec<usize> = (1..lines.len())
            .filter(|&k| lines[k].len() - lines[k].trim_start().len() <= indent)
            .collect();
        let [mid, end] = own[..] else {
            return;
        };
        if lines[mid].trim() != "} else {" || lines[end].trim() != "}" || end + 1 != lines.len() {
            return;
        }
        let (then_arm, else_arm) = (&lines[1..mid], &lines[mid + 1..end]);
        if then_arm.is_empty()
            || then_arm.len() != else_arm.len()
            || then_arm.iter().any(|l| {
                let t = l.trim_start();
                l.contains("raw {") || t.starts_with("#[") || t.starts_with("let ") || t.is_empty()
            })
        {
            return;
        }
        // The first line of the arm's last statement.
        let arm_indent = indent + 4;
        let last_stmt = then_arm
            .iter()
            .rposition(|l| {
                l.len() - l.trim_start().len() == arm_indent && !l.trim_start().starts_with('}')
            })
            .unwrap_or(0);
        // (line, byte span, then value, else value) per differing literal.
        let mut holes: Vec<(usize, std::ops::Range<usize>, String, String)> = Vec::new();
        for (k, (a, b)) in then_arm.iter().zip(else_arm).enumerate() {
            let (Some(ta), Some(tb)) = (ladder_tokens(a), ladder_tokens(b)) else {
                return;
            };
            if ta.len() != tb.len() {
                return;
            }
            for (n, (ra, rb)) in ta.iter().zip(&tb).enumerate() {
                let (x, y) = (&a[ra.clone()], &b[rb.clone()]);
                if x == y {
                    continue;
                }
                let value = |t: &str| t.starts_with(|c: char| c.is_ascii_digit());
                let token = |p: Option<usize>| p.map(|p| &a[ta[p].clone()]);
                let mut before = token(n.checked_sub(1));
                let after = ta.get(n + 1).map(|r| &a[r.clone()]);
                // A sign (a `-` after no operand) belongs to the value, in both arms.
                let operand = |t: &str| {
                    t.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                        || matches!(t, ")" | "]" | "\"")
                };
                let signed = before == Some("-")
                    && token(n.checked_sub(2)).is_none_or(|t| !operand(t))
                    && token(n.checked_sub(2)) != Some("@");
                let (mut span, mut x, mut y) = (ra.clone(), x.to_owned(), y.to_owned());
                if signed {
                    span.start = ta[n - 1].start;
                    (x, y) = (format!("-{x}"), format!("-{y}"));
                    before = token(n.checked_sub(2));
                }
                // A value operand only: not an index, a field, a subtrahend, a pattern or
                // a named argument's key.
                if !value(&a[ra.clone()])
                    || !value(&b[rb.clone()])
                    || matches!(before, Some("[" | "." | "-" | "@"))
                    || matches!(after, Some("=" | ":" | "[" | "."))
                {
                    return;
                }
                holes.push((k, span, x, y));
            }
        }
        if holes.is_empty()
            || holes.len() > 4
            || !holes.iter().any(|h| h.0 >= last_stmt)
            || !self.extra()
        {
            return;
        }
        let names: Vec<String> = if holes.len() == 1 {
            vec![format!("ARM_{id}")]
        } else {
            (0..holes.len())
                .map(|n| format!("ARM_{id}_{}", (b'A' + n as u8) as char))
                .collect()
        };
        let tuple = |values: Vec<&str>| {
            if values.len() == 1 {
                values[0].to_owned()
            } else {
                format!("({})", values.join(", "))
            }
        };
        let binding = tuple(names.iter().map(String::as_str).collect());
        let then_values = tuple(holes.iter().map(|h| h.2.as_str()).collect());
        let else_values = tuple(holes.iter().map(|h| h.3.as_str()).collect());
        let pad = " ".repeat(indent);
        let mut region: Vec<String> = then_arm
            .iter()
            .map(|l| l.strip_prefix("    ").unwrap_or(l).to_owned())
            .collect();
        for ((k, span, _, _), name) in holes.iter().zip(&names).rev() {
            // The arm lines lost one indent level: four bytes.
            let span = span.start - 4..span.end - 4;
            region[*k].replace_range(span, name);
        }
        let mut rewritten = vec![format!(
            "{pad}const {binding} = if {cond} {{ {then_values} }} else {{ {else_values} }};"
        )];
        rewritten.extend(region);
        out.lines.truncate(start);
        out.lines.extend(rewritten);
        // The statements inside are one statement now: a failure there writes the `if` raw.
        self.ranges
            .retain(|r| r.tree != self.tree.id || r.start < start);
        self.record(id, start, out);
    }

    /// `if x == a { } else if x == b { } else if x == c { } [else { }]`, three or more
    /// distinct literals against one operand, as `match x { a => { } ... _ => { } }`. v2
    /// lowers a `match` to that same chain. Returns `false` (writing nothing) otherwise.
    fn match_chain(&mut self, id: usize, s: &Stmt, out: &mut Out) -> bool {
        // (literal, arm body) per test, and the final `else` body.
        let mut arms: Vec<(i16, &[Stmt])> = Vec::new();
        let mut scrutinee: Option<&OperandRef> = None;
        let mut cur = s;
        let fallback: &[Stmt] = loop {
            let Stmt::If {
                cond:
                    Condition::Compare {
                        lhs,
                        op: CompareOp::Eq,
                        rhs: OperandRef::Direct(Operand { scope: 7, index }),
                        ..
                    },
                then_body,
                else_body,
                ..
            } = cur
            else {
                return false;
            };
            if scrutinee.is_some_and(|x| x != lhs) || arms.iter().any(|(v, _)| v == index) {
                return false;
            }
            scrutinee = Some(lhs);
            arms.push((*index, then_body));
            match else_body.as_slice() {
                [next @ Stmt::If { .. }] if arms.len() < 3 || self.chain_continues(next, lhs) => {
                    cur = next;
                }
                rest => break rest,
            }
        };
        if arms.len() < 3 {
            return false;
        }
        // Every `if` of the chain gets an arm; none may be forced raw.
        let mut ids = Vec::with_capacity(arms.len());
        let mut next = id + 1;
        for (_, body) in &arms {
            ids.push(next - 1);
            next += count_stmts(body) + 1;
        }
        if ids.iter().any(|&i| self.forced_raw(i)) {
            return false;
        }
        let Some(x) = scrutinee.and_then(|x| self.rvalue(x)) else {
            return false;
        };
        if !self.extra() {
            return false;
        }
        // A literal scrutinee compares two literals, which v2 folds as it does in `cond`.
        if matches!(
            scrutinee,
            Some(OperandRef::Direct(Operand { scope: 7, .. }))
        ) {
            if self.plan.literal_compares_raw.contains(&self.tree.id) {
                return false;
            }
            self.literal_compare.set(true);
        }
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(format!("match {x} {{"));
        out.indent += 1;
        let mut arm_starts = Vec::with_capacity(arms.len());
        for (k, (value, body)) in arms.iter().enumerate() {
            if k > 0 {
                // The `if` this arm comes from.
                self.next_id += 1;
            }
            arm_starts.push(out.lines.len());
            out.line(format!("{value} => {{"));
            out.indent += 1;
            self.block(body, out);
            self.flush_raw(out);
            out.indent -= 1;
            out.line("}");
        }
        if !fallback.is_empty() {
            out.line("_ => {");
            out.indent += 1;
            self.block(fallback, out);
            self.flush_raw(out);
            out.indent -= 1;
            out.line("}");
        }
        out.indent -= 1;
        out.line("}");
        for (k, arm_start) in arm_starts.into_iter().enumerate().skip(1) {
            self.record(ids[k], arm_start, out);
        }
        self.record(id, start, out);
        true
    }

    /// Whether `s` is another `x == literal` test of the chain on `lhs`.
    fn chain_continues(&self, s: &Stmt, lhs: &OperandRef) -> bool {
        matches!(s, Stmt::If {
            cond: Condition::Compare {
                lhs: l,
                op: CompareOp::Eq,
                rhs: OperandRef::Direct(Operand { scope: 7, .. }),
                ..
            },
            ..
        } if l == lhs)
    }

    /// Folds the setup and result store of a value builtin within one structured block.
    fn value_builtin(&mut self, rest: &[Stmt], out: &mut Out) -> Option<usize> {
        let id = self.next_id;
        // Not even looked for in a statement without the extras: the reads below note what
        // they name.
        if self.forced_raw(id) {
            return None;
        }
        if self.plan.stmt_drops(self.tree.id, id) & DROP_EXTRAS != 0 {
            // Noted as refused when it may be one, so the extras can be given back.
            if value_builtin_shape(rest) {
                self.dropped(DROP_EXTRAS);
            }
            return None;
        }
        let (used, text) = self.job_data(rest).or_else(|| self.distance_to(rest))?;
        if (id + 1..id + used).any(|i| self.forced_raw(i)) || !self.extra() {
            return None;
        }
        self.next_id += used;
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(text);
        self.record(id, start, out);
        Some(used)
    }

    /// `temp[0] := career; temp[1] := level; dest := scope(33, field)`.
    fn job_data(&self, rest: &[Stmt]) -> Option<(usize, String)> {
        let (career, rest) = if let Some(career) = assigned_to(rest.first()?, 8, 0) {
            (Some(career), &rest[1..])
        } else {
            // The optimizer drops an identity career store before a plain level store.
            (None, rest)
        };
        let [level, read, ..] = rest else {
            return None;
        };
        let level = assigned_to(level, 8, 1)?;
        let Stmt::Assign {
            lhs,
            op: AssignOp::Set,
            rhs: OperandRef::Direct(Operand { scope: 33, index }),
            ..
        } = read
        else {
            return None;
        };
        if *index < 0 || is_operand(level, 8, 0) {
            return None;
        }
        let (lhs, level) = (self.lvalue(lhs)?, self.rvalue(level)?);
        let career_arg = match career {
            Some(operand) => self.rvalue(operand)?,
            None => "temp[0]".to_owned(),
        };
        Some((
            usize::from(career.is_some()) + 2,
            format!("{lhs} = job_data({career_arg}, {level}, {index});"),
        ))
    }

    /// Get Distance To writes a temp. An adjacent assignment can use the builtin's return
    /// value directly. A move can be folded when the distance is the only use of the entry save.
    fn distance_to(&self, rest: &[Stmt]) -> Option<(usize, String)> {
        if self.cursor.is_some() {
            return None;
        }
        let (target, get, tail, used) = match rest {
            [get @ Stmt::Primitive { prim, .. }, tail @ ..]
                if matches!(unpadded(prim), PrimitiveCall::GetDistanceTo { .. }) =>
            {
                ("stack_obj".to_owned(), get, tail, 1)
            }
            [save, move_to, get, restore, tail @ ..] if self.next_id == 0 => {
                let saved = self_save_local(save)?;
                let target = self.distance_handle(assigned_to(move_to, 10, 0)?)?;
                if target == "stack_obj" || !is_operand(assigned_to(restore, 10, 0)?, 25, saved) {
                    return None;
                }
                let needle = format!("local[{saved}]");
                if self
                    .tree
                    .lifted
                    .iter()
                    .map(|l| l.matches(&needle).count())
                    .sum::<usize>()
                    != 2
                {
                    return None;
                }
                (target, get, tail, 4)
            }
            _ => return None,
        };
        let Stmt::Primitive {
            prim,
            branches: None,
            ..
        } = get
        else {
            return None;
        };
        let PrimitiveCall::GetDistanceTo { temp, flags, from } = unpadded(prim) else {
            return None;
        };
        let from = match (flags, from) {
            (0, None) => None,
            (1, Some(from)) => {
                if used > 1
                    && matches!(from, OperandRef::Direct(o) if matches!(o.scope, 4 | 10 | 16))
                {
                    // With a move, v2 reads a stack-relative 'from' before changing stack_obj.
                    return None;
                }
                Some(self.distance_handle(from)?)
            }
            _ => return None,
        };
        let call = if from.is_none() && *temp == 0 {
            format!("distance_to({target})")
        } else {
            let mut chain = format!("Distance::to({target})");
            if let Some(f) = from {
                chain.push_str(&format!(".from({f})"));
            }
            if *temp != 0 {
                chain.push_str(&format!(".temp({temp})"));
            }
            format!("{chain}.get()")
        };
        if let [
            Stmt::Assign {
                lhs,
                op: AssignOp::Set,
                rhs,
                ..
            },
            ..,
        ] = tail
            && is_operand(rhs, 8, i16::from(*temp))
            && let Some(lhs) = self.lvalue(lhs)
        {
            return Some((used + 1, format!("{lhs} = {call};")));
        }
        // Lowering can eliminate the resulting temp-to-itself store before an Expression.
        Some((used, format!("temp[{temp}] = {call};")))
    }

    fn distance_handle(&self, operand: &OperandRef) -> Option<String> {
        let OperandRef::Direct(o) = operand else {
            return None;
        };
        // In an inherit tree `self` is refused: `me` is whatever runs the tree.
        if self.inherit {
            return match (o.scope, o.index) {
                (10, 0) => Some("stack_obj".to_owned()),
                (3, 11) => Some("me.id".to_owned()),
                _ => None,
            };
        }
        match (o.scope, o.index, self.sim) {
            (10, 0, _) => Some("stack_obj".to_owned()),
            (3, 11, true) => Some("sim".to_owned()),
            (3, 11, false) => Some("self.id".to_owned()),
            (4, 11, true) => Some("self.id".to_owned()),
            (3, 2, true) => Some("sim.container".to_owned()),
            (16, 0..=255, true) | (20, 0..=255, false) => self.rvalue(operand),
            _ => None,
        }
    }

    /// Two-statement idioms, each the exact lowering of its v2 spelling. Returns how many
    /// statements it consumed.
    ///
    /// - `local[0] := <object>; push_interaction(.., object: 0, flags: f | 2)` as
    ///   `push_interaction(.., object: <object>, flags: f)`;
    /// - in a Sim context, `temp[0] := i; scope(27, 0) := v` as
    ///   `set_dynamic_sprite(index: i, value: v)`;
    /// - `param[0] := n; sleep(param[0])` as `sleep(n)`.
    fn pair(&mut self, rest: &[Stmt], out: &mut Out) -> Option<usize> {
        let [first, second, ..] = rest else {
            return None;
        };
        let id = self.next_id;
        if self.forced_raw(id) || self.forced_raw(id + 1) {
            return None;
        }
        let set = assigned_to;
        let text = if let Some(object) = set(first, 25, 0)
            && let Stmt::Primitive {
                prim:
                    PrimitiveCall::PushInteraction {
                        menu,
                        object_slot: 0,
                        priority,
                        flags,
                        icon_local: LocalRef::Index(0),
                    },
                branches: None,
                ..
            } = second
            && flags & 0x03 == 0x02
        {
            let object = match object {
                OperandRef::Direct(Operand {
                    scope: 3,
                    index: 11,
                }) if self.sim => "sim",
                OperandRef::Direct(Operand {
                    scope: 3,
                    index: 11,
                }) => "self",
                OperandRef::Direct(Operand {
                    scope: 10,
                    index: 0,
                }) if self.sim => "self",
                OperandRef::Direct(Operand {
                    scope: 10,
                    index: 0,
                }) => "stack_obj",
                _ => return None,
            };
            let mut chain = format!("PushInteraction::new({menu}, {object})");
            if *priority != 0 {
                chain.push_str(&format!(".priority({priority})"));
            }
            let eff_flags = flags & !0x02;
            if eff_flags != 0 {
                chain.push_str(&format!(".flags({eff_flags})"));
            }
            format!("{chain}.run();")
        } else if self.sim
            && let Some(index) = set(first, 8, 0)
            && let Some(value) = set(second, 27, 0)
        {
            let index = self.rvalue(index)?;
            let value = self.rvalue(value)?;
            if index.contains("temp[0]") || value.contains("temp[0]") {
                return None;
            }
            format!("set_dynamic_sprite({index}, {value});")
        } else if self.cursor.is_none()
            && let Some(index) = set(first, 8, 0)
            && let Stmt::Assign { lhs, op, rhs, .. } = second
        {
            let index = self.rvalue(index)?;
            let sprite = format!("stack_obj.sprite_flags[{index}]");
            let op = assign_operator(op)?;
            let (dest, source) = if is_operand(lhs, 27, 0) {
                let source = self.rvalue(rhs)?;
                // The source is read after temp[0] is set. The compiler would
                // snapshot a temp[0] operand before setting it.
                if is_operand(rhs, 8, 0) {
                    return None;
                }
                (sprite, source)
            } else if is_operand(rhs, 27, 0) {
                (self.lvalue(lhs)?, sprite)
            } else {
                return None;
            };
            format!("{dest} {op} {source};")
        } else if let Some(ticks) = set(first, 9, 0)
            && let Stmt::Primitive {
                prim: PrimitiveCall::Sleep { param_index: 0 },
                branches: None,
                ..
            } = second
        {
            let ticks = self.rvalue(ticks)?;
            if ticks.contains("param[") {
                return None;
            }
            format!("sleep({ticks});")
        } else if let Stmt::Call {
            target: CallTarget::Id(callee),
            args,
            pass_temps,
            branches: None,
            ..
        } = first
            && let Stmt::Return {
                target: Target::ReturnTrue,
                ..
            } = second
            && !self.in_handler
        {
            // A standalone call exits false on failure, so with `return true;` after it the
            // tree returns the call's result: the same node as `return f();`.
            format!("return {};", self.call(*callee, args, *pass_temps)?)
        } else {
            return None;
        };
        if !self.extra() {
            return None;
        }
        self.next_id += 2;
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(text);
        self.record(id, start, out);
        Some(2)
    }

    /// `local[a] := stack_obj; local[v] := 0; while set_to_next(person|all, dest: local[v])
    /// { .. } stack_obj := local[a];` as `for p in lot.sims() { .. }` (or `lot.objects()`).
    /// Without its own save, the loop restores from the tree's hoisted `local[a]` save
    /// (see [`hoisted_self_save`]). Returns how many statements it consumed.
    fn for_each_loop(&mut self, rest: &[Stmt], out: &mut Out) -> Option<usize> {
        // (statements before the body, whether a restore follows it, mode, body)
        let with_save = |save: &Stmt, init, w, restore| {
            let p = for_each_parts(init, w, restore)?;
            (self_save_local(save) == Some(p.saved)).then_some((
                3,
                true,
                p.mode,
                p.stack_cursor,
                p.body,
            ))
        };
        let hoisted = |init, w, restore| {
            let p = for_each_parts(init, w, restore)?;
            (self.hoisted_save.map(|(saved, _)| saved) == Some(p.saved)).then_some((
                2,
                true,
                p.mode,
                p.stack_cursor,
                p.body,
            ))
        };
        // v2's optimizer drops a save and restore nothing reads (a restore just before
        // `return`), leaving the bare loop.
        let bare = |init, w| for_each_core(init, w, None).map(|(m, c, b)| (2, false, m, c, b));
        let (head, restores, mode, stack_cursor, body) = match rest {
            [save, init, w, restore, ..] if self_save_local(save).is_some() => {
                with_save(save, init, w, restore)
            }
            [init, w, restore, ..] => hoisted(init, w, restore).or_else(|| bare(init, w)),
            [init, w, ..] => bare(init, w),
            _ => None,
        }?;
        // The zero-local form is v2 PR F's: a tree that does not prove keeps it raw.
        if stack_cursor && !self.extra() {
            return None;
        }
        let used = head + usize::from(restores);
        let id = self.next_id;
        // The save (if any), the init and the `while` come first in pre-order; the restore
        // follows the loop body.
        let restore = restores.then_some(id + head + count_stmts(body));
        if (id..id + head).chain(restore).any(|i| self.forced_raw(i)) {
            return None;
        }
        self.next_id += head;
        self.flush_raw(out);
        let start = out.lines.len();
        let (var_name, source) = if mode == 1 {
            ("p", "lot.sims()")
        } else {
            ("o", "lot.objects()")
        };
        let suffix = if self.loop_depth > 0 {
            self.loop_depth.to_string()
        } else {
            String::new()
        };
        out.line(format!("for {var_name}{suffix} in {source} {{"));
        out.indent += 1;
        self.loop_depth += 1;
        let outer_sims = std::mem::replace(
            &mut self.sims_loop,
            (mode == 1).then(|| format!("{var_name}{suffix}")),
        );
        let outer_cursor = std::mem::replace(
            &mut self.cursor,
            stack_cursor.then(|| format!("{var_name}{suffix}")),
        );
        self.for_depth += 1;
        self.block(body, out);
        self.for_depth -= 1;
        self.cursor = outer_cursor;
        self.sims_loop = outer_sims;
        self.loop_depth -= 1;
        self.flush_raw(out);
        out.indent -= 1;
        out.line("}");
        if restores {
            self.next_id += 1;
        }
        if head == 2 && restores {
            self.hoisted_used += 1;
        }
        self.record(id, start, out);
        Some(used)
    }

    /// `while !animate(...)` whose events can be exposed through a v2 handler.
    fn animate_loop(&self, cond: &Condition, empty_body: bool) -> Option<(String, Option<String>)> {
        let Condition::Not(inner) = cond else {
            return None;
        };
        let Condition::Primitive { prim, .. } = inner.as_ref() else {
            return None;
        };
        if !empty_body && matches!(prim, PrimitiveCall::Animate { flags, .. } if flags & 0x20 != 0)
        {
            return None;
        }
        self.animate_parts(prim)
    }

    fn animate_parts(&self, prim: &PrimitiveCall) -> Option<(String, Option<String>)> {
        let PrimitiveCall::Animate {
            clip_id,
            table,
            flags,
            events,
            local_index: LocalRef::Index(local),
        } = prim
        else {
            return None;
        };
        let flags_without_local = flags & !0x20;
        let event_local = if flags & 0x20 != 0 {
            Some(self.local_name(u16::from(*local))?)
        } else if *local != 0 && !self.extra() {
            return None;
        } else {
            None
        };
        let mut chain = format!("Anim::new({clip_id})");
        if *table != 0 {
            chain.push_str(&format!(".table({table})"));
        }
        if flags_without_local != 0 {
            chain.push_str(&format!(".flags({flags_without_local})"));
        }
        if *events != 0 {
            chain.push_str(&format!(".events({events})"));
        }
        Some((chain, event_local))
    }

    fn animate(&self, prim: &PrimitiveCall) -> Option<String> {
        let (chain, event_local) = self.animate_parts(prim)?;
        Some(match event_local {
            Some(loc) => format!("{chain}.step(&mut {loc})"),
            None => format!("{chain}.step()"),
        })
    }

    fn simple(&self, s: &Stmt) -> Option<String> {
        match s {
            Stmt::Assign { lhs, op, rhs, .. } => {
                if let Some(lhs) = self.flags_place(lhs)
                    && let Some(rhs) = self.flags_place(rhs)
                    && matches!(
                        op,
                        AssignOp::Set | AssignOp::BitAnd | AssignOp::BitOr | AssignOp::BitXor
                    )
                    && self.extra()
                {
                    return Some(format!("{lhs} {} {rhs};", assign_operator(op)?));
                }
                if matches!(op, AssignOp::FlagSet | AssignOp::FlagClear) && self.extra() {
                    let method = if *op == AssignOp::FlagSet {
                        "set_bit"
                    } else {
                        "clear_bit"
                    };
                    let (lhs, rhs) = (self.lvalue(lhs)?, self.rvalue(rhs)?);
                    return Some(format!("{lhs}.{method}({rhs});"));
                }
                let op = assign_operator(op)?;
                let (lhs, mut rhs) = (self.lvalue(lhs)?, self.rvalue(rhs)?);
                // `stack_obj` takes a handle: an object's data word 11 is its id.
                if lhs == "stack_obj"
                    && op == "="
                    && let Some(base) = rhs.strip_suffix(".data[11]")
                    && matches!(base, "self" | "sim" | "stack_obj" | "me")
                    && self.extra()
                {
                    rhs = format!("{base}.id");
                }
                Some(format!("{lhs} {op} {rhs};"))
            }
            // An `expr(..)` written for its operand padding is the plain assignment, or
            // `#[pad4(0xNN)] a = b;` where the tree keeps its pads (strict mode, or a behavioral
            // tree the pads make identical) and the target is a cell (`#[pad4]` refuses a local
            // or `stack_obj`, which are bare names).
            Stmt::Primitive {
                span,
                prim,
                branches: None,
            } if let Some((lhs, code, rhs)) = expr_parts(prim)
                && let Some(op) = assign_op_of(code)
                && self.extra() =>
            {
                let plain = self.simple(&Stmt::Assign {
                    span: *span,
                    lhs: lhs.clone(),
                    op,
                    rhs: rhs.clone(),
                })?;
                if let PrimitiveCall::Padded { pad, .. } = prim
                    && let Some(byte) = expression_pad_byte(pad)
                    && self.wave3()
                    && self.pads()
                    && pads_as_cell_assignment(&plain)
                {
                    return Some(format!("#[pad4({byte:#04x})] {plain}"));
                }
                Some(plain)
            }
            Stmt::Return {
                target: Target::ReturnTrue,
                ..
            } => Some("return true;".to_owned()),
            // An animation event handler is a closure: `return` there is v2's to place.
            Stmt::Return {
                target: Target::Error,
                ..
            } if self.may_panic() => Some("panic!();".to_owned()),
            Stmt::Return {
                target: Target::ReturnFalse,
                ..
            } => Some("return false;".to_owned()),
            Stmt::Break { label: Some(l), .. } => self.labelled_jump("break", l),
            Stmt::Continue { label: Some(l), .. } => self.labelled_jump("continue", l),
            Stmt::Break { .. } if self.loop_depth > 0 => Some("break;".to_owned()),
            Stmt::Continue { .. } if self.loop_depth > 0 => Some("continue;".to_owned()),
            Stmt::Call {
                target: CallTarget::Id(id),
                args,
                pass_temps,
                branches: None,
                ..
            } => {
                let call = self.call(*id, args, *pass_temps)?;
                // A standalone AIR call exits false on failure.
                Some(format!("if !{call} {{ return false; }}"))
            }
            Stmt::Primitive {
                prim,
                branches: None,
                ..
            } => self.prim_stmt(prim).map(|p| format!("{p};")),
            _ => None,
        }
    }

    fn call(&self, id: u16, args: &[i16], pass_temps: bool) -> Option<String> {
        let mut params = Vec::new();
        let name = if PRIVATE_TREES.contains(&id) {
            let callee = self.model.tree(id)?;
            let standalone = callee.lifecycle.is_none() || self.plan.standalone.contains(&id);
            let callee_sim = self.plan.sim(callee);
            let callee_inherit = self.plan.inherits(callee);
            // Either context calls an inherit tree; an inherit tree, lowered in both, calls
            // no other context's tree.
            let context_ok = callee_inherit || (!self.inherit && callee_sim == self.sim);
            if callee.omitted.is_none() && !standalone && pass_temps {
                return self.lifecycle_call(callee);
            }
            if callee.omitted.is_some() || !standalone || !context_ok {
                return None;
            }
            // A Sim tree's calls name the Sim first, argless ones too (`self.f(sim)` is
            // `call ID(temps)`).
            if self.sim && !callee_inherit {
                params.push("sim".to_owned());
            }
            if callee_inherit {
                callee.ident.clone()
            } else if self.sim && self.stack_moves {
                format!("stack_obj.{}", callee.ident)
            } else {
                format!("self.{}", callee.ident)
            }
        } else {
            let ident = self.model.extern_calls.get(&id)?;
            let module = if id >= 8192 {
                "semi_globals"
            } else if self.model.std_globals.contains(&id) {
                "globals"
            } else {
                self.model.globals_module()
            };
            format!("{module}::{ident}")
        };
        if pass_temps {
            // A callee with arguments takes the caller's temps through as they are:
            // `f(temps)` is the native `call ID(temps)`. The lift declares every parameter
            // `i16` (and `std::globals` declares only `i16`s), which takes any word, so only a
            // frame reading past the 8 temps refuses it.
            if self.model.literal_calls.contains_key(&id)
                && self.temps_frame_fits(id)
                && self.extra()
            {
                params.push("temps".to_owned());
            } else if let Some(&arity) = self.model.literal_calls.get(&id)
                // In behavioral mode a wider callee takes the temps by name: v2 copies them
                // through locals into the same temps (frame storage is not compared there).
                && self.model.behavioral
                && !self.dropped(DROP_TEMPS)
                && self.wave2()
            {
                self.temps_named.set(true);
                params.extend((0..arity).map(|i| format!("temp[{i}]")));
            } else if self.model.literal_calls.contains_key(&id) {
                return None;
            }
        } else {
            let arity = *self.model.literal_calls.get(&id)?;
            let args = args.get(..arity)?;
            if !self.extra() {
                return None;
            }
            params.extend(args.iter().map(i16::to_string));
        }
        Some(format!("{name}({})", params.join(", ")))
    }

    /// Whether tree `id`'s frame reads at most the 8 temps, which `f(temps)` needs (v2 refuses a
    /// wider one: reading past the temps is a native fault). A library tree with a literal call
    /// is declared with its four or fewer `i16` parameters and no other width. Today a private
    /// tree is a literal-call callee only with 1 to 4 arguments, so this holds for every one;
    /// it guards the spelling should that rule widen.
    fn temps_frame_fits(&self, id: u16) -> bool {
        !PRIVATE_TREES.contains(&id) || self.model.tree(id).is_some_and(|t| t.original.args <= 8)
    }

    /// `self.init()` / `self.run()`: a temps call of the object's own `impl Object` lifecycle
    /// hook. It is an object-tree call, so a Sim or inherit tree does not make it. v2 refuses a
    /// kind-4 block (entered at the node `temp[0]` names) and a frame reading past the 8 temps.
    fn lifecycle_call(&self, callee: &TreeModel) -> Option<String> {
        let name = callee.lifecycle?.keyword();
        let b = &callee.original;
        (!self.sim && !self.inherit && b.kind != 4 && b.args <= 8 && self.extra())
            .then(|| format!("self.{name}()"))
    }

    fn cond(&self, c: &Condition) -> Option<String> {
        match c {
            Condition::Compare { lhs, op, rhs, .. } => {
                if matches!(op, CompareOp::Eq | CompareOp::Ne)
                    && is_operand(rhs, 7, 0)
                    && let Some(flags) = self.flags_place(lhs)
                    && self.extra()
                {
                    let not = if *op == CompareOp::Ne { "!" } else { "" };
                    return Some(format!("{not}{flags}.is_empty()"));
                }
                // `x.has_function[N]` is a bool: it is the test against 0 (`!= 0` only; `> 0`
                // differs for a negative cell, which the checker cannot rule out). v2 names
                // functions 0..=255.
                if let OperandRef::Direct(Operand { scope: 35, index }) = lhs
                    && (0..=255).contains(index)
                    && is_operand(rhs, 7, 0)
                    && matches!(op, CompareOp::Eq | CompareOp::Ne)
                    && self.wave2()
                {
                    let not = if *op == CompareOp::Eq { "!" } else { "" };
                    let handle = self.definition_handle()?;
                    return Some(format!("{not}{handle}.has_function[{index}]"));
                }
                // v2 folds a comparison of two literals away, and the original's node runs
                // (see [`Plan::keep_literal_compares`]).
                if let (OperandRef::Direct(l), OperandRef::Direct(r)) = (lhs, rhs)
                    && l.scope == 7
                    && r.scope == 7
                {
                    if self.plan.literal_compares_raw.contains(&self.tree.id) {
                        return None;
                    }
                    self.literal_compare.set(true);
                }
                let op = match op {
                    CompareOp::Gt => ">",
                    CompareOp::Lt => "<",
                    CompareOp::Eq => "==",
                    CompareOp::Ge => ">=",
                    CompareOp::Le => "<=",
                    CompareOp::Ne => "!=",
                    CompareOp::IncLt | CompareOp::DecGt => {
                        let name = if *op == CompareOp::IncLt {
                            "inc_lt"
                        } else {
                            "dec_gt"
                        };
                        // v2 refuses `&mut stack_obj.type_attr[N]`: the word belongs to
                        // whatever `stack_obj` holds when it is used (#541).
                        if matches!(lhs, OperandRef::Direct(Operand { scope: 37, .. })) {
                            return None;
                        }
                        let (place, bound) = (self.lvalue(lhs)?, self.rvalue(rhs)?);
                        return self
                            .extra()
                            .then(|| format!("{name}(&mut {place}, {bound})"));
                    }
                    // Bitflags places, and any other `i16` cell (v2 types both sides as
                    // `i16` there).
                    CompareOp::FlagTest if self.extra() => {
                        let lhs = self.rvalue(lhs)?;
                        let rhs = self.rvalue(rhs)?;
                        let receiver = if lhs.starts_with('-') || has_top_level_space(&lhs) {
                            format!("({lhs})")
                        } else {
                            lhs
                        };
                        return Some(format!("{receiver}.has_bit({rhs})"));
                    }
                    CompareOp::FlagTest => return None,
                };
                Some(format!("{} {op} {}", self.rvalue(lhs)?, self.rvalue(rhs)?))
            }
            Condition::Call {
                target: CallTarget::Id(id),
                args,
                pass_temps,
                ..
            } => self.call(*id, args, *pass_temps),
            // An `expr(..)` written for its operand padding is the plain comparison, or
            // `expr(a op b, pad4: 0xNN)` where the tree keeps its pads (strict mode, or a
            // behavioral tree the pads make identical).
            Condition::Primitive { span, prim }
                if let Some((lhs, code, rhs)) = expr_parts(prim)
                    && let Some(op) = compare_op_of(code) =>
            {
                if !self.extra() {
                    return None;
                }
                let plain = self.cond(&Condition::Compare {
                    span: *span,
                    lhs: lhs.clone(),
                    op,
                    rhs: rhs.clone(),
                })?;
                if let PrimitiveCall::Padded { pad, .. } = prim
                    && is_plain_compare(&plain)
                    && let Some(byte) = expression_pad_byte(pad)
                    && self.wave3()
                    && self.pads()
                {
                    return Some(format!("expr({plain}, {byte:#04x})"));
                }
                Some(plain)
            }
            Condition::Primitive { prim, .. } => self.prim_cond(prim),
            Condition::Not(inner) => {
                let text = self.cond(inner)?;
                // Any binary condition (a compare, or a padded `expr` written as one) binds
                // looser than `!`. A call (`inc_lt(..)`, `x.is_empty()`) does not; a negation
                // keeps its parentheses (`!(!x)`).
                if has_top_level_space(&text) || text.starts_with('!') {
                    Some(format!("!({text})"))
                } else {
                    Some(format!("!{text}"))
                }
            }
            Condition::Call { .. } | Condition::RawOp { .. } => None,
        }
    }

    fn guid(&self, g: u32) -> String {
        self.model
            .guid_consts
            .get(&g)
            .cloned()
            .unwrap_or_else(|| hex_u32(g))
    }

    /// A primitive usable as a condition.
    fn prim_cond(&self, p: &PrimitiveCall) -> Option<String> {
        match p {
            PrimitiveCall::TestObjectType { guid, object } => {
                let obj = self.rvalue(object)?;
                // `local[N]` and a type attribute (scope 37) are plain words, never handles.
                if obj.starts_with("local[") || obj.contains(".type_attr[") {
                    return None;
                }
                let receiver = if self.sim && obj == "stack_obj" && !self.stack_moves {
                    "self".to_owned()
                } else if let Some(base) = obj.strip_suffix(".data[11]").filter(|b| {
                    *b == "self" || (self.sim && *b == "sim") || (self.inherit && *b == "me")
                }) {
                    // Object data word 11 is the object's id; `.is_type` needs it typed as a
                    // handle, which only the `.id` spelling gives (`me.id` in an inherit tree).
                    format!("{base}.id")
                } else if let Some(base) = obj
                    .strip_suffix(".data[2]")
                    .filter(|b| self.sim && *b == "sim")
                {
                    format!("{base}.container")
                } else {
                    obj
                };
                Some(format!("{receiver}.is_type({})", self.guid(*guid)))
            }
            PrimitiveCall::AlterBudget {
                amount,
                category,
                flags,
            } => {
                let name = match flags {
                    0 => "debit_funds",
                    1 => "can_afford",
                    2 => "credit_funds",
                    _ => return None,
                };
                let amt = self.rvalue(amount)?;
                Some(if *category == 0 {
                    format!("{name}({amt})")
                } else {
                    format!("{name}({amt}, {category})")
                })
            }
            PrimitiveCall::Animate { .. } => self.animate(p),
            PrimitiveCall::RemoveObject { target, flags } => self.remove_object(*target, *flags),
            PrimitiveCall::Dialog { .. } if self.wave2() => self.dialog(p),
            // Find Best Object's own node: true selects the object found.
            PrimitiveCall::FindBestObject {
                function,
                flags,
                origin: None,
            } if self.cursor.is_none() && self.wave2() => {
                let kind = crate::parser::FUNCTION_KINDS
                    .iter()
                    .find(|k| k.function == *function)?;
                if kind.search == crate::parser::FunctionSearch::None {
                    return None;
                }
                Some(if *flags == 0 {
                    format!("find_best_object({})", kind.name)
                } else {
                    format!("find_best_object({}, {flags})", kind.name)
                })
            }
            // The pad covers only bytes the VM reads no differently.
            PrimitiveCall::Padded { call, .. } => self
                .builtin(p)
                .or_else(|| self.extra().then(|| self.prim_cond(call)).flatten()),
            other => self.builtin(other),
        }
    }

    /// Remove Object Instance as `x.remove(..)`. Its operand is a mode: 0 the running object
    /// (`self` in an object's own tree, `sim` in a Sim tree, `me` in an inherit tree), 1 the
    /// stack object (`stack_obj`, or the cursor binding that holds it).
    fn remove_object(&self, target: u16, flags: u8) -> Option<String> {
        if !self.wave2() {
            return None;
        }
        let receiver = match target {
            0 if self.inherit => "me",
            0 if self.sim => "sim",
            0 => "self",
            1 => self.cursor.as_deref().unwrap_or("stack_obj"),
            _ => return None,
        };
        Some(if flags == 0 {
            format!("{receiver}.remove()")
        } else {
            format!("{receiver}.remove({flags})")
        })
    }

    /// A primitive as a statement.
    fn prim_stmt(&self, p: &PrimitiveCall) -> Option<String> {
        match p {
            PrimitiveCall::AlterBudget {
                amount,
                category,
                flags: flags @ (0 | 2),
            } => {
                let name = if *flags == 0 {
                    "debit_funds"
                } else {
                    "credit_funds"
                };
                let amt = self.rvalue(amount)?;
                Some(if *category == 0 {
                    format!("{name}({amt})")
                } else {
                    format!("{name}({amt}, {category})")
                })
            }
            PrimitiveCall::PlaySound { sound_id, flags } => self.play_sound(*sound_id, *flags),
            PrimitiveCall::Padded { call, pad } => match call.as_ref() {
                PrimitiveCall::PlaySound { sound_id, flags } => {
                    let [lo, hi] = sound_id.to_le_bytes();
                    let base = [lo, hi, 0, 0, *flags, 0, 0, 0];
                    let operands = apply_operand_pad(23, base, pad).ok()?;
                    if operands[..2] != [lo, hi] {
                        return None;
                    }
                    let pads = pad_bytes(&operands, &[lo, hi, 0, 0, operands[4], 0, 0, 0]);
                    if pads.is_empty() || !self.wave3() || !self.pads() {
                        return self.play_sound(*sound_id, operands[4]);
                    }
                    self.play_sound_with_pads(*sound_id, operands[4], &pads)
                }
                PrimitiveCall::ClearMotiveChanges => {
                    let operands = apply_operand_pad(29, CLEAR_MOTIVE_CHANGES, pad).ok()?;
                    let pads = pad_bytes(&operands, &CLEAR_MOTIVE_CHANGES);
                    if !pads.is_empty() && self.wave2() && self.wave3() && self.pads() {
                        let items: Vec<String> = operands
                            .iter()
                            .map(|&b| {
                                if b == 0 {
                                    "0".to_owned()
                                } else {
                                    format!("{b:#04x}")
                                }
                            })
                            .collect();
                        return Some(format!("clear_motive_changes([{}])", items.join(", ")));
                    }
                    self.builtin(p)
                        .or_else(|| self.extra().then(|| self.prim_stmt(call)).flatten())
                }
                PrimitiveCall::StopAllSounds { .. } if self.extra() => self.prim_stmt(call),
                // `Breakpoint::new()...pad(i, 0xNN).run()` / `Breakpoint::invalid_scope(...).run()`.
                PrimitiveCall::Breakpoint {
                    cond: OperandRef::Direct(Operand { scope: 7, index: 1 }),
                }
                | PrimitiveCall::BreakpointInvalidScope { .. }
                    if self.wave3() =>
                {
                    let (ctor, [i0, i1], [s0, s1]) = match call.as_ref() {
                        PrimitiveCall::BreakpointInvalidScope { scope, index } => (
                            format!("Breakpoint::invalid_scope({scope:#06x}, {index})"),
                            index.to_le_bytes(),
                            scope.to_le_bytes(),
                        ),
                        PrimitiveCall::Breakpoint {
                            cond: OperandRef::Direct(Operand { scope: 7, index: 1 }),
                        } => (
                            "Breakpoint::new()".to_owned(),
                            1i16.to_le_bytes(),
                            7u16.to_le_bytes(),
                        ),
                        _ => return None,
                    };
                    let base = [i0, i1, s0, s1, 0, 0, 0, 0];
                    let operands = apply_operand_pad(15, base, pad).ok()?;
                    if operands[..4] != base[..4] {
                        return None;
                    }
                    let mut pads = pad_bytes(&operands, &base);
                    if !pads.is_empty() && !self.pads() {
                        if ctor == "Breakpoint::new()" {
                            return self
                                .builtin(p)
                                .or_else(|| self.extra().then(|| self.prim_stmt(call)).flatten());
                        }
                        pads.clear();
                    }
                    let mut chain = ctor;
                    for (i, v) in pads {
                        chain.push_str(&format!(".pad({i}, {v:#04x})"));
                    }
                    Some(format!("{chain}.run()"))
                }
                // The pad covers only bytes the VM reads no differently.
                _ => self
                    .builtin(p)
                    .or_else(|| self.extra().then(|| self.prim_stmt(call)).flatten()),
            },
            PrimitiveCall::StopAllSounds { use_stack_object } => {
                let target = self.sound_target(*use_stack_object);
                if !self.sim && *use_stack_object && !self.extra() {
                    return None;
                }
                Some(format!("stop_all_sounds({target})"))
            }
            PrimitiveCall::RemoveObject { target, flags } => {
                let mine = if self.sim { 1 } else { 0 };
                if *target != mine {
                    return self.remove_object(*target, *flags);
                }
                Some(if *flags == 0 {
                    "destroy_self()".to_owned()
                } else {
                    format!("destroy_self({flags})")
                })
            }
            other => self.builtin(other),
        }
    }

    /// The empty spelling selects the running object in an object-context tree and the
    /// stack object in a Sim-context tree.
    fn sound_target(&self, stack: bool) -> &'static str {
        match (self.sim, stack) {
            // An inherit tree's default target depends on the caller; `me` does not.
            (false, false) if self.inherit => "me",
            (false, false) | (true, true) => "",
            (true, false) => "sim",
            (false, true) => "stack_obj",
        }
    }

    fn play_sound(&self, sound_id: u16, flags: u8) -> Option<String> {
        self.play_sound_with_pads(sound_id, flags, &[])
    }

    fn play_sound_with_pads(
        &self,
        sound_id: u16,
        flags: u8,
        pads: &[(usize, u8)],
    ) -> Option<String> {
        // v2 cannot emit 0xff, whose target bit the VM ignores.
        if flags == 0xff || !self.extra() {
            return None;
        }
        let sound = self
            .model
            .sounds
            .get(&sound_id)
            .map_or_else(|| sound_id.to_string(), |sound| sound.ident.clone());
        let target = self.sound_target(flags & 2 != 0);
        let extra_flags = flags & !2;
        if extra_flags == 0 && pads.is_empty() {
            return Some(if target.is_empty() {
                format!("play_sound({sound})")
            } else {
                format!("play_sound({sound}, {target})")
            });
        }
        let mut chain = format!("PlaySound::new({sound})");
        if !target.is_empty() {
            chain.push_str(&format!(".on({target})"));
        }
        if extra_flags != 0 {
            chain.push_str(&format!(".flags({extra_flags})"));
        }
        for &(i, v) in pads {
            chain.push_str(&format!(".pad({i}, {v:#04x})"));
        }
        Some(format!("{chain}.play()"))
    }

    /// Builtins that are the same primitive as a statement or a condition.
    fn builtin(&self, p: &PrimitiveCall) -> Option<String> {
        Some(match p {
            PrimitiveCall::FindBestInteraction => "find_best_interaction()".to_owned(),
            PrimitiveCall::Grab => "grab()".to_owned(),
            PrimitiveCall::Drop => "drop()".to_owned(),
            PrimitiveCall::GosubFoundAction => "gosub_found_action()".to_owned(),
            PrimitiveCall::NotifyIdle => "notify_out_of_idle()".to_owned(),
            // The spelling v2 writes for `notify_out_of_idle()`.
            PrimitiveCall::Padded {
                call,
                pad: crate::ast::OperandPad::Fill(0xff),
            } if **call == PrimitiveCall::NotifyIdle && self.extra() => {
                "notify_out_of_idle()".to_owned()
            }
            // v2 restores `stack_obj` after the call (and, as a condition, carries the
            // result through a local).
            PrimitiveCall::RunFunctionalTree {
                function,
                change_icon,
            } if *function <= 255 && self.extra() => {
                if *change_icon {
                    format!("stack_obj.run_functional_with_icon({function})")
                } else {
                    format!("stack_obj.run_functional({function})")
                }
            }
            PrimitiveCall::SetToNext { .. } => return self.set_to_next(p),
            PrimitiveCall::ClearMotiveChanges if self.wave2() => {
                "clear_motive_changes()".to_owned()
            }
            PrimitiveCall::SetMotiveChange {
                motive,
                delta_per_hour,
                stop_at,
            } if *motive < 16 && self.wave2() => {
                let motive = motive_index(i16::from(*motive));
                format!(
                    "set_motive_change({motive}, {}, {})",
                    self.rvalue(delta_per_hour)?,
                    self.rvalue(stop_at)?
                )
            }
            // `.spawn_into_stack()` is the primitive alone: the new object stays selected (v2
            // saves and restores `stack_obj` around `.spawn()` otherwise).
            PrimitiveCall::CreateObject {
                guid,
                mode,
                flags,
                local: LocalRef::Index(local),
            } if self.cursor.is_none() && self.wave2() => {
                let local_mod = match (mode, local) {
                    (8 | 9, i) => format!(".local({})", self.local_name(u16::from(*i))?),
                    (_, 0) => String::new(),
                    _ => return None,
                };
                let mode_name =
                    create_mode_name(*mode).map_or_else(|| mode.to_string(), str::to_owned);
                let mut chain = format!("CreateObject::new({})", self.guid(*guid));
                if mode_name != "here" {
                    chain.push_str(&format!(".at({mode_name})"));
                }
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                chain.push_str(&local_mod);
                format!("{chain}.spawn_into_stack()")
            }
            PrimitiveCall::Breakpoint { cond } => format!("breakpoint({})", self.rvalue(cond)?),
            PrimitiveCall::BreakpointInvalidScope { scope, index } if self.wave3() => {
                format!("Breakpoint::invalid_scope({scope:#06x}, {index}).run()")
            }
            PrimitiveCall::Random { dst, range } => {
                let range = self.rvalue(range)?;
                if range.starts_with("global[") || range.starts_with("world.") {
                    return None;
                }
                format!("random(&mut {}, {range})", self.lvalue(dst)?)
            }
            PrimitiveCall::ActionString { table, index } => {
                format!("action_label({table}, {index})")
            }
            PrimitiveCall::Padded { call, .. }
                if matches!(call.as_ref(), PrimitiveCall::ActionString { .. }) && self.extra() =>
            {
                return self.builtin(call);
            }
            PrimitiveCall::ShowString { table, index } => {
                format!("show_string({table}, {index})")
            }
            // Frame-local forms: flag 0x02 reads the object from local N (`local[N]`), flag 0x01
            // the icon from local M (`.icon(var)`); an unread icon byte is `.pad(4, icon)`.
            PrimitiveCall::PushInteraction {
                menu,
                object_slot,
                priority,
                flags,
                icon_local: LocalRef::Index(icon),
            } if (flags & 0x02 != 0 || (flags & 0x01 == 0 && *icon != 0)) && self.wave3() => {
                let object = if flags & 0x02 != 0 {
                    self.local_word(i16::from(*object_slot), false)?
                } else {
                    object_slot.to_string()
                };
                let mut chain = format!("PushInteraction::new({menu}, {object})");
                if *priority != 0 {
                    chain.push_str(&format!(".priority({priority})"));
                }
                let eff_flags = flags & !0x03;
                if eff_flags != 0 {
                    chain.push_str(&format!(".flags({eff_flags})"));
                }
                if flags & 0x01 != 0 {
                    let i = u16::from(*icon);
                    let name = self
                        .local_name(i)
                        .or_else(|| self.local_word(i16::try_from(i).ok()?, false))?;
                    chain.push_str(&format!(".icon({name})"));
                } else if *icon != 0 && self.pads() {
                    chain.push_str(&format!(".pad(4, {icon})"));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::PushInteraction {
                menu,
                object_slot,
                priority,
                flags,
                icon_local: LocalRef::Index(0),
            } if flags & 0x03 == 0 => {
                let mut chain = format!("PushInteraction::new({menu}, {object_slot})");
                if *priority != 0 {
                    chain.push_str(&format!(".priority({priority})"));
                }
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                format!("{chain}.run()")
            }
            // Flag 0x01 reads the icon from a local, which `.icon(var)` names (and implies).
            PrimitiveCall::PushInteraction {
                menu,
                object_slot,
                priority,
                flags,
                icon_local: LocalRef::Index(icon),
            } if flags & 0x03 == 0x01 && self.wave2() => {
                let mut chain = format!("PushInteraction::new({menu}, {object_slot})");
                if *priority != 0 {
                    chain.push_str(&format!(".priority({priority})"));
                }
                let eff_flags = flags & !0x01;
                if eff_flags != 0 {
                    chain.push_str(&format!(".flags({eff_flags})"));
                }
                chain.push_str(&format!(".icon({})", self.local_name(u16::from(*icon))?));
                format!("{chain}.run()")
            }
            PrimitiveCall::RunTreeByName {
                table,
                index,
                mode,
                global,
            } => {
                let mut chain = format!("RunTreeByName::new({table}, {index})");
                if *mode != 0 {
                    chain.push_str(&format!(".mode({mode})"));
                }
                if *global {
                    chain.push_str(".global()");
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::GoToRelative {
                location,
                facing,
                options,
            } => {
                let mut chain = format!("GoToRelative::at({location})");
                if *facing != 0 {
                    chain.push_str(&format!(".facing({facing})"));
                }
                if *options != 0 {
                    chain.push_str(&format!(".options({options})"));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::ManageInventory {
                operation,
                kind,
                flags,
                guid,
            } => {
                let mut chain =
                    format!("Inventory::new({operation}, {kind}, {})", self.guid(*guid));
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::Refresh { target, mode } if *target <= 1 => {
                format!("refresh({target}, {mode})")
            }
            PrimitiveCall::SetHeadline {
                use_stack_object,
                local: LocalRef::Index(0),
                index,
                kind,
                duration,
                options,
            } => {
                let mut chain = format!("Headline::new({kind}, {index})");
                if *duration != 0 {
                    chain.push_str(&format!(".duration({duration})"));
                }
                if *options != 0 {
                    chain.push_str(&format!(".options({options})"));
                }
                if *use_stack_object {
                    chain.push_str(".on_stack_obj()");
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::SpecialEffect {
                duration,
                kind,
                size,
                flags,
                str_index,
            } if flags & 0x20 == 0 => {
                let mut chain = format!("SpecialEffect::new({kind})");
                if *duration != 0 {
                    chain.push_str(&format!(".duration({duration})"));
                }
                if *size != 0 {
                    chain.push_str(&format!(".size({size})"));
                }
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                if *str_index != 0 {
                    chain.push_str(&format!(".str_index({str_index})"));
                }
                format!("{chain}.run()")
            }
            // The pad covers only bytes the VM reads no differently.
            PrimitiveCall::Padded { call, .. } if self.extra() => {
                return self.builtin(call).or_else(|| self.pilot_builtin(p));
            }
            _ => self.pilot_builtin(p)?,
        })
    }

    fn pilot_builtin(&self, p: &PrimitiveCall) -> Option<String> {
        let text = match unpadded(p) {
            PrimitiveCall::ChangeSuit {
                index,
                scope,
                remove,
            } => {
                if *remove {
                    format!("ChangeSuit::remove({index}, {scope}).run()")
                } else {
                    format!("ChangeSuit::wear({index}, {scope}).run()")
                }
            }
            PrimitiveCall::Burn { mode, flags } => {
                if *flags == 0 {
                    format!("burn({mode})")
                } else {
                    format!("burn({mode}, {flags})")
                }
            }
            PrimitiveCall::LookTowards { mode } => format!("look_towards({mode})"),
            PrimitiveCall::DropOnto {
                src: SlotSpec::Literal(src),
                dst: SlotSpec::Literal(dst),
            } => format!("drop_onto({src}, {dst})"),
            // PR I-4: a slot read from a tree parameter.
            PrimitiveCall::DropOnto { src, dst } if self.wave3() => format!(
                "drop_onto({}, {})",
                self.slot_spec(src)?,
                self.slot_spec(dst)?
            ),
            // PR I-4: mode 1 reads the slot from a parameter; the others read none.
            PrimitiveCall::Reach {
                mode,
                moves,
                slot_param,
            } if self.wave3() => {
                let mut chain = format!("Reach::new({mode})");
                if *moves {
                    chain.push_str(".moves()");
                }
                match (*mode, *slot_param) {
                    (1, p) => chain.push_str(&format!(".slot({})", self.param_slot(p)?)),
                    (_, 0) => {}
                    _ => return None,
                }
                format!("{chain}.run()")
            }
            // PR I-4: skin, age and sex are read from `i16` locals.
            PrimitiveCall::MakeNewCharacter {
                skin: LocalRef::Index(skin),
                age: LocalRef::Index(age),
                sex: LocalRef::Index(sex),
                species,
            } if *species <= 2 && self.wave3() => {
                let s = self.local_name(u16::from(*skin))?;
                let a = self.local_name(u16::from(*age))?;
                let x = self.local_name(u16::from(*sex))?;
                if *species == 0 {
                    format!("make_new_character({s}, {a}, {x})")
                } else {
                    format!("make_new_character({s}, {a}, {x}, {species})")
                }
            }
            PrimitiveCall::FindLocation {
                mode,
                flags,
                local: LocalRef::Index(local),
            } => {
                let mut chain = format!("FindLocation::new({mode})");
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                if flags & 1 != 0 || *local != 0 {
                    chain.push_str(&format!(".local({})", self.local_name(u16::from(*local))?));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::Relationship {
                column,
                direction,
                flags,
                local: LocalRef::Index(local),
                value,
            } => {
                // A cell the primitive writes (or, with flag 4, reads): a local, a temp or
                // a parameter; with flag 4 also a literal.
                let value = match value {
                    OperandRef::Direct(Operand { scope: 25, index }) => {
                        self.local_name(u16::try_from(*index).ok()?)?
                    }
                    OperandRef::Direct(Operand { scope: 8 | 9, .. }) if self.wave2() => {
                        self.lvalue(value)?
                    }
                    OperandRef::Direct(Operand { scope: 7, index })
                        if flags & 4 != 0 && self.wave2() =>
                    {
                        index.to_string()
                    }
                    _ => return None,
                };
                let mut chain = match *direction {
                    0 => {
                        let mut c = "Rel::from_me()".to_owned();
                        if *local != 0 {
                            c.push_str(&format!(".local({})", self.local_name(u16::from(*local))?));
                        }
                        c
                    }
                    1 => {
                        let mut c = "Rel::to_me()".to_owned();
                        if *local != 0 {
                            c.push_str(&format!(".local({})", self.local_name(u16::from(*local))?));
                        }
                        c
                    }
                    2 => format!(
                        "Rel::between(stack_obj, {})",
                        self.local_name(u16::from(*local))?
                    ),
                    3 => format!(
                        "Rel::between({}, stack_obj)",
                        self.local_name(u16::from(*local))?
                    ),
                    _ => return None,
                };
                if *column != 0 {
                    chain.push_str(&format!(".column({column})"));
                }
                if flags & 2 != 0 {
                    chain.push_str(".neighborhood()");
                }
                let extra_flags = flags & !7;
                if extra_flags != 0 {
                    chain.push_str(&format!(".flags({extra_flags})"));
                }
                let write = flags & 4 != 0;
                let fail = flags & 1 != 0;
                match (write, fail) {
                    (false, false) => format!("{chain}.get(&mut {value})"),
                    (false, true) => format!("{chain}.try_get(&mut {value})"),
                    (true, false) => format!("{chain}.set({value})"),
                    (true, true) => format!("{chain}.try_set({value})"),
                }
            }
            PrimitiveCall::OldRelationship {
                write,
                column,
                param,
                direction,
                flags,
            } => {
                if !(0..=127).contains(param) {
                    return None;
                }
                let mut chain = match *direction {
                    0 => "Rel::from_me()".to_owned(),
                    1 => "Rel::to_me()".to_owned(),
                    2 => "Rel::between(stack_obj, param[0])".to_owned(),
                    3 => "Rel::between(param[0], stack_obj)".to_owned(),
                    _ => return None,
                };
                if *column != 0 {
                    chain.push_str(&format!(".column({column})"));
                }
                if flags & 2 != 0 {
                    chain.push_str(".neighborhood()");
                }
                chain.push_str(".legacy()");
                let extra_flags = flags & !3;
                if extra_flags != 0 {
                    chain.push_str(&format!(".flags({extra_flags})"));
                }
                let fail = flags & 1 != 0;
                match (*write, fail) {
                    (false, false) => format!("{chain}.get(&mut param[{param}])"),
                    (false, true) => format!("{chain}.try_get(&mut param[{param}])"),
                    (true, false) => format!("{chain}.set(param[{param}])"),
                    (true, true) => format!("{chain}.try_set(param[{param}])"),
                }
            }
            PrimitiveCall::GenericCall { routine } => format!("generic_call({routine})"),
            PrimitiveCall::RouteTo {
                slot,
                source,
                flags,
            } if *source <= 2 => {
                let mut chain = match *source {
                    1 => format!("Route::to({slot})"),
                    2 => format!("Route::to_global({slot})"),
                    0 => format!("Route::to_param({slot})"),
                    _ => unreachable!(),
                };
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                format!("{chain}.run()")
            }
            PrimitiveCall::Snap { slot, mode, flags } if *mode <= 4 => {
                let mut chain = match *mode {
                    3 => format!("Snap::to({slot})"),
                    4 => format!("Snap::to_global({slot})"),
                    0 => format!("Snap::to_param({slot})"),
                    1 => {
                        if *slot == 0 {
                            "Snap::into_container()".to_owned()
                        } else {
                            format!("Snap::into_container({slot})")
                        }
                    }
                    2 => {
                        if *slot == 0 {
                            "Snap::in_front()".to_owned()
                        } else {
                            format!("Snap::in_front({slot})")
                        }
                    }
                    _ => unreachable!(),
                };
                if *flags != 0 {
                    chain.push_str(&format!(".flags({flags})"));
                }
                format!("{chain}.run()")
            }
            _ => return None,
        };
        self.extra().then_some(text)
    }

    /// In-place step, `SetToNext::<mode>(...).step([&mut cursor])`: one primitive that moves
    /// the stack object (or another cursor). Not inside a loop whose cursor is `stack_obj`.
    fn set_to_next(&self, p: &PrimitiveCall) -> Option<String> {
        let PrimitiveCall::SetToNext {
            mode,
            guid,
            dest,
            local,
        } = p
        else {
            return None;
        };
        if self.cursor.is_some() || !self.extra() {
            return None;
        }
        let step_arg = match dest {
            None => String::new(),
            Some(d) if is_operand(d, 10, 0) => "&mut stack_obj".to_owned(),
            // A local, a parameter or a temp (`temp[0]` to `temp[7]`).
            Some(OperandRef::Direct(Operand { scope, index }))
                if (*scope == 25 || *scope == 9 || (*scope == 8 && (0..8).contains(index)))
                    && self.wave2() =>
            {
                format!("&mut {}", self.lvalue(dest.as_ref()?)?)
            }
            Some(_) => return None,
        };
        let base = mode & 0x7F;
        if base != 9 && !matches!(local, LocalRef::Index(0)) {
            return None;
        }
        let guid_str = if *guid == 0 {
            "0".to_owned()
        } else {
            self.guid(*guid)
        };
        let mut chain = match base {
            0 => "SetToNext::all()".to_owned(),
            1 => "SetToNext::person()".to_owned(),
            2 => "SetToNext::non_person()".to_owned(),
            3 => "SetToNext::part()".to_owned(),
            4 => format!("SetToNext::guid({guid_str})"),
            5 => "SetToNext::neighbor()".to_owned(),
            6 => "SetToNext::category()".to_owned(),
            7 => format!("SetToNext::neighbor_guid({guid_str})"),
            8 => "SetToNext::on_tile()".to_owned(),
            9 => {
                let LocalRef::Index(i) = local else {
                    return None;
                };
                format!("SetToNext::beside({})", self.local_name(u16::from(*i))?)
            }
            10 => "SetToNext::career()".to_owned(),
            12 => "SetToNext::family()".to_owned(),
            _ => return None,
        };
        if !matches!(base, 4 | 7) && *guid != 0 {
            chain.push_str(&format!(".guid({guid_str})"));
        }
        Some(format!("{chain}.step({step_arg})"))
    }

    /// A slot operand of `drop_onto`: a number, or the tree parameter that holds it.
    fn slot_spec(&self, spec: &SlotSpec) -> Option<String> {
        match spec {
            SlotSpec::Literal(n) => Some(n.to_string()),
            SlotSpec::Param(p) => self.param_slot(*p),
        }
    }

    /// `param[p]`, which a slot argument reads by index. Inside an animation handler too:
    /// the argument names the parameter by index, not the handler's `event` binding.
    fn param_slot(&self, p: i16) -> Option<String> {
        (p >= 0).then(|| format!("param[{p}]"))
    }

    fn local_name(&self, slot: u16) -> Option<String> {
        (slot < self.named_locals && (self.plain_names || self.extra()))
            .then(|| format!("slot_{slot}"))
    }

    fn rvalue(&self, r: &OperandRef) -> Option<String> {
        let OperandRef::Direct(o) = r else {
            return None;
        };
        match o.scope {
            7 => Some(o.index.to_string()),
            26 => {
                let addr = o.index as u16;
                let table = addr >> 7;
                // v2 code names an entry by path (`Table::entry`); raw `.air` keeps the dot.
                let named = if table < 64 {
                    self.model.bcon_path(addr).map(|p| p.replacen('.', "::", 1))
                } else {
                    self.model
                        .extern_bcons
                        .get(&addr)
                        .map(|name| format!("library_consts::{name}"))
                };
                // #532's numbered read, for an address no table names (owner, semi-global
                // and global tables, 0..=191).
                named.or_else(|| (table < 192 && self.wave3()).then(|| format!("bcon[{addr}]")))
            }
            10 if o.index == 0 && self.cursor.is_some() => self.cursor.clone(),
            9 if o.index == 0 && self.in_handler => Some("event".to_owned()),
            20 if !self.sim && !self.inherit && o.index >= 0 && self.extra() => {
                Some(format!("self.slot[{}]", o.index))
            }
            20 if self.sim && (0..=255).contains(&o.index) && self.extra() => {
                Some(format!("sim.slot[{}]", o.index))
            }
            16 if self.sim && o.index >= 0 && self.extra() => {
                let handle = if self.stack_moves {
                    "stack_obj"
                } else {
                    "self"
                };
                Some(format!("{handle}.slot[{}]", o.index))
            }
            3 if self.sim && o.index == 2 && self.extra() => Some("sim.container".to_owned()),
            // The stack object's definition words (read-only).
            21 if matches!(o.index, 9 | 11) && self.wave2() => {
                let field = if o.index == 9 {
                    "object_type"
                } else {
                    "sub_index"
                };
                Some(format!("{}.{field}", self.definition_handle()?))
            }
            // #532's other definition words, read the same way.
            21 if (0..=107).contains(&o.index) && self.wave3() => Some(format!(
                "{}.definition[{}]",
                self.definition_handle()?,
                o.index
            )),
            // The neighborhood data's words (read-only).
            34 if (1..=15).contains(&o.index) && self.wave3() => {
                Some(format!("neighborhood.data[{}]", o.index))
            }
            // A field of the job named by `temp[0]` (career) and `temp[1]` (level).
            33 if o.index >= 0 && self.wave2() => Some(format!("job_field({})", o.index)),
            19 if o.index == 65 && self.person_binding().is_some() => {
                Some(format!("{}.kind", self.person_binding()?))
            }
            // The stack object's neighborhood record, read-only: its fields (24) and its
            // person's words (32).
            24 | 32
                if (0..=if o.scope == 24 { 9 } else { 255 }).contains(&o.index)
                    && self.neighbor_handle().is_some()
                    && self.wave3() =>
            {
                let handle = self.neighbor_handle()?;
                Some(neighbor_cell(handle, o.scope, o.index))
            }
            25 => self
                .place(r, false)
                .or_else(|| self.local_word(o.index, false)),
            _ => self.lvalue(r),
        }
    }

    /// `local[N]`, v2's frame word `N`, for a local the tree leaves by number: a statement
    /// that reads or (`write`) writes it is then v2 code instead of a `raw { }` line. Either
    /// keeps the tree's layout as a raw block does. Only once the lift has converged
    /// ([`read_locals_in_place`]), and not for a tree in [`Plan::raw_local_reads`]. A write
    /// only in that pass's second stage ([`Plan::local_writes`]), and not for a tree in
    /// [`Plan::raw_local_writes`].
    fn local_word(&self, index: i16, write: bool) -> Option<String> {
        // A word past the declared frame stays raw: v2 sizes the frame to cover `local[N]`.
        if self.plan.local_reads.is_none()
            || !u16::try_from(index).is_ok_and(|i| i < self.tree.original.locals)
            || self.plan.raw_local_reads.contains(&self.tree.id)
            || (write
                && (!self.plan.local_writes || self.plan.raw_local_writes.contains(&self.tree.id)))
        {
            return None;
        }
        self.local_read.set(true);
        if write {
            self.local_write.set(true);
        }
        Some(format!("local[{index}]"))
    }

    /// The handle that reads the stack object's definition cells in place (`x.object_type`,
    /// `x.has_function[N]`): `stack_obj`, or `self` in a Sim tree whose stack object is the
    /// entry object. In a cursor loop they are left numbered: another handle moves the
    /// stack object.
    fn definition_handle(&self) -> Option<&'static str> {
        if self.cursor.is_some() {
            return None;
        }
        Some(if self.sim && !self.inherit && !self.stack_moves {
            "self"
        } else {
            "stack_obj"
        })
    }

    /// The handle the stack object's neighborhood record is read through: the cursor
    /// binding inside a `for` loop whose cursor is `stack_obj`, else [`Self::stack_handle`].
    fn neighbor_handle(&self) -> Option<&str> {
        match &self.cursor {
            Some(c) => Some(c),
            None => self.stack_handle(),
        }
    }

    /// The handle the stack object's cells are read through in place, outside cursor and
    /// Sim loops: `stack_obj`, or `self` in a Sim tree that never moves the stack object.
    fn stack_handle(&self) -> Option<&'static str> {
        if self.cursor.is_some() || self.sims_loop.is_some() {
            return None;
        }
        Some(if self.sim && !self.inherit && !self.stack_moves {
            "self"
        } else {
            "stack_obj"
        })
    }

    /// The `for p in lot.sims()` binding that `stack.person[..]` reads through. v2 points
    /// `stack_obj` at `p` around each access and restores it after.
    fn person_binding(&self) -> Option<&str> {
        let p = self.sims_loop.as_deref()?;
        self.extra().then_some(p)
    }

    fn personality(&self, handle: &str, index: i16) -> Option<String> {
        let trait_name = match index {
            2 => "nice",
            3 => "active",
            5 => "playful",
            6 => "outgoing",
            7 => "neat",
            _ => return None,
        };
        self.extra()
            .then(|| format!("{handle}.personality.{trait_name}"))
    }

    /// Numeric uses of the same word keep the `.data[8]` spelling: `.flags` is typed.
    fn flags_place(&self, r: &OperandRef) -> Option<String> {
        let handle = if is_operand(r, 4, 8) {
            self.cursor.as_deref().unwrap_or("stack_obj")
        } else if !self.sim && !self.inherit && is_operand(r, 3, 8) {
            "self"
        } else {
            return None;
        };
        Some(format!("{handle}.flags"))
    }

    fn lvalue(&self, r: &OperandRef) -> Option<String> {
        self.place(r, true)
    }

    /// [`Self::lvalue`], for a cell the statement writes (`write`) or only reads.
    fn place(&self, r: &OperandRef, write: bool) -> Option<String> {
        let OperandRef::Direct(o) = r else {
            return None;
        };
        let i = o.index;
        if i < 0 {
            return None;
        }
        if let Some(c) = &self.cursor {
            // Inside a `stack_obj`-cursor loop the stack object is the binding, and
            // `stack_obj` itself may not be written.
            match o.scope {
                1 => return Some(format!("{c}.attr[{i}]")),
                4 => return Some(format!("{c}.data[{i}]")),
                16 => return Some(format!("{c}.slot[{i}]")),
                19 if i == 65 => return Some(format!("{c}.kind")),
                19 if i == FAME && self.wave3() => return Some(format!("{c}.fame")),
                31 if i < 8 && self.wave3() => return Some(format!("{c}.person[temp[{i}]]")),
                37 if self.wave3() => return Some(format!("{c}.type_attr[{i}]")),
                19 => {
                    return self
                        .personality(c, i)
                        .or_else(|| Some(format!("{c}.person[{i}]")));
                }
                10 | 13 | 15 | 27 => return None,
                _ => {}
            }
        }
        if self.inherit {
            // `me` is whatever runs the tree; its person words and the stack object's.
            match o.scope {
                18 if i == FAME && self.wave3() => return Some("me.fame".to_owned()),
                19 if i == FAME && self.person_binding().is_none() && self.wave3() => {
                    return Some("stack_obj.fame".to_owned());
                }
                30 if i < 8 && self.wave3() => return Some(format!("me.person[temp[{i}]]")),
                _ => {}
            }
            let cell = match o.scope {
                0 => Some(("me", "attr")),
                3 => Some(("me", "data")),
                14 => Some(("me", "motive")),
                18 => Some(("me", "person")),
                20 => Some(("me", "slot")),
                1 => Some(("stack_obj", "attr")),
                4 => Some(("stack_obj", "data")),
                16 => Some(("stack_obj", "slot")),
                19 if self.person_binding().is_none() => Some(("stack_obj", "person")),
                _ => None,
            };
            if let Some((handle, field)) = cell {
                let index = if field == "motive" {
                    motive_index(i)
                } else {
                    i.to_string()
                };
                return (i <= 255).then(|| format!("{handle}.{field}[{index}]"));
            }
        }
        Some(match (o.scope, self.sim) {
            (8, _) => format!("temp[{i}]"),
            (6, _) => crate::v2::parser::WORLD_GLOBALS
                .iter()
                .find(|&&(_, index)| i16::from(index) == i)
                .map_or_else(
                    || format!("global[{i}]"),
                    |(name, _)| format!("world.{name}"),
                ),
            (10, _) if i == 0 => "stack_obj".to_owned(),
            (1, true) if self.stack_moves && i <= 255 => format!("stack_obj.attr[{i}]"),
            (0, false) | (1, true) if i <= self.model.state_limit => format!("self.attr_{i}"),
            (3, false) => format!("self.data[{i}]"),
            (0, true) if i <= 255 && self.extra() => format!("sim.attr[{i}]"),
            (3, true) if i <= 255 && self.extra() => format!("sim.data[{i}]"),
            (4, _) if i == 8 && self.extra() => "stack_obj.data[8]".to_owned(),
            // The stack object's cells: `stack_obj.*` in an object tree; in a Sim tree,
            // where the stack object is `self`, `self.*` unless the tree moves `stack_obj`.
            (0, false) if i <= 255 && self.extra() => format!("self.attr[{i}]"),
            (1, _) | (4, _) if i <= 255 && self.extra() => {
                let handle = if self.sim && !self.stack_moves {
                    "self"
                } else {
                    "stack_obj"
                };
                let field = if o.scope == 1 { "attr" } else { "data" };
                format!("{handle}.{field}[{i}]")
            }
            (15, _) if i <= 255 && self.extra() => format!("stack_obj.motive[{}]", motive_index(i)),
            (14, true) => format!("sim.motive[{}]", motive_index(i)),
            // PR I-4's typed person word (the lint's table does not name it).
            (18, true) if i == FAME && self.wave3() => "sim.fame".to_owned(),
            (19, _) if i == FAME && self.wave3() => {
                format!("{}.fame", self.person_binding().unwrap_or("stack_obj"))
            }
            (18, true) => self
                .personality("sim", i)
                .unwrap_or_else(|| format!("sim.person[{i}]")),
            (9, _) if !(self.in_handler && i == 0) && self.extra() => format!("param[{i}]"),
            (19, _) => {
                let binding = self.person_binding();
                self.personality(binding.unwrap_or("stack_obj"), i)
                    .or_else(|| binding.map(|p| format!("{p}.person[{i}]")))
                    .or_else(|| {
                        (i <= 255 && self.extra()).then(|| format!("stack_obj.person[{i}]"))
                    })?
            }
            (25, _) => self
                .local_name(i as u16)
                .or_else(|| self.local_word(i, write))?,
            // The check tree's advertisement: its motive deltas (12), personality (28) and
            // minimums (29).
            (12 | 28 | 29, _) if i < 16 && self.wave3() => {
                let field = match o.scope {
                    12 => "delta",
                    28 => "personality",
                    _ => "minimum",
                };
                format!("advert.{field}[{i}]")
            }
            // The cells whose number is in `temp[i]`: the stack object's sprite flag (27),
            // the running Sim's person word (30) and the stack object's (31).
            (27, _) if i < 8 && self.stack_handle().is_some() && self.wave3() => {
                format!("{}.sprite_flags[temp[{i}]]", self.stack_handle()?)
            }
            (30, true) if i < 8 && !self.inherit && self.wave3() => {
                format!("sim.person[temp[{i}]]")
            }
            (31, _) if i < 8 && self.stack_handle().is_some() && self.wave3() => {
                format!("stack_obj.person[temp[{i}]]")
            }
            // #532's cells: the stack object's attribute numbered by `param[i]` (22), and the
            // running object's type attribute `i` (36).
            (22, _)
                if usize::try_from(i).is_ok_and(|i| i < usize::from(self.tree.original.args))
                    && !(self.in_handler && i == 0)
                    && self.wave3() =>
            {
                format!("stack_obj.attr[param[{i}]]")
            }
            (36, _) if self.wave3() => format!("me.type_attr[{i}]"),
            // #541's twin: the stack object's type attribute `i` (37), in place.
            (37, _) if self.stack_handle().is_some() && self.wave3() => {
                format!("stack_obj.type_attr[{i}]")
            }
            // The running object's person words and motives, in a lifecycle or self tree
            // (#532: they lower to the scope-18 and scope-14 cells in every tree context).
            (18, false) if i <= 255 && self.wave3() => format!("me.person[{i}]"),
            (14, false) if i <= 255 && self.wave3() => format!("me.motive[{}]", motive_index(i)),
            _ => return None,
        })
    }
}

/// A motive index as v2 writes it: `Motive::Hunger` for the motives `std` names (the
/// lowering's own table, `motive_by_name`), else the number.
fn motive_index(i: i16) -> String {
    const NAMES: [(i16, &str); 10] = [
        (3, "Mood"),
        (5, "Energy"),
        (6, "Comfort"),
        (7, "Hunger"),
        (8, "Hygiene"),
        (9, "Bladder"),
        (11, "Alertness"),
        (13, "Room"),
        (14, "Social"),
        (15, "Fun"),
    ];
    NAMES
        .iter()
        .find(|(m, _)| *m == i)
        .map_or_else(|| i.to_string(), |(_, n)| format!("Motive::{n}"))
}

fn assign_operator(op: &AssignOp) -> Option<&'static str> {
    Some(match op {
        AssignOp::Set => "=",
        AssignOp::Add => "+=",
        AssignOp::Sub => "-=",
        AssignOp::Mul => "*=",
        AssignOp::Div => "/=",
        AssignOp::Mod => "%=",
        AssignOp::BitAnd => "&=",
        AssignOp::BitOr => "|=",
        AssignOp::BitXor => "^=",
        AssignOp::FlagSet | AssignOp::FlagClear | AssignOp::Sqrt => return None,
    })
}

/// The part of a tree's header the code checker does not compare but the game reads and
/// `#[frame]` writes: the revision (saved objects are matched against it). The label is
/// [`Model::object_gap`]'s.
fn header_gap(original: &BhavChunk, rebuilt: &BhavChunk) -> Option<String> {
    (original.revision != rebuilt.revision).then(|| {
        format!(
            "the rebuilt tree has revision {}, not {}",
            rebuilt.revision, original.revision
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_formats::behavior::Instruction;

    #[test]
    fn a_tree_built_past_the_node_limit_gets_its_own_size_allow() {
        // Both trees build past lint's 200-node warning; neither has an allow yet.
        let body = "            self.attr[0] = 1;\n".repeat(crate::v2::lint::FRAME_NODE_WARN + 1);
        let text = format!(
            "object \"Size Allow\" {{\n    guid: 0x7E00_0340;\n    impl Object {{\n        #[id(4096)]\n        fn init(&mut self) {{\n    {body}    }}\n    }}\n    #[bhav(id = 4300, locals = 0)]\n    fn t(&mut self) {{\n{body}    }}\n}}\n"
        );
        let allowed = loop_allows(text);
        let lines: Vec<&str> = allowed.lines().map(str::trim).collect();
        for item in ["fn init(&mut self) {", "fn t(&mut self) {"] {
            let at = lines.iter().position(|l| *l == item).expect(item);
            assert_eq!(lines[at - 1], LIFTED_SIZE_ALLOW, "{allowed}");
        }
    }

    #[test]
    fn a_restored_part_splits_in_halves() {
        assert_eq!(halves(&[4]), vec![vec![4]]);
        assert_eq!(halves(&[1, 5, 9]), vec![vec![1], vec![5, 9]]);
        assert_eq!(halves(&[1, 5, 9, 12]), vec![vec![1, 5], vec![9, 12]]);
    }

    #[test]
    fn a_single_statement_tries_fewer_drops_before_the_trees() {
        let all = DROP_WAVE3 | DROP_WAVE2 | DROP_EXTRAS | DROP_TEMPS;
        let mut tried = 0;
        let mut seen = Vec::new();
        while let Some(next) = fewer_drops(all, tried) {
            seen.push(next);
            tried = next;
        }
        assert_eq!(
            seen,
            [
                DROP_WAVE3,
                DROP_WAVE3 | DROP_TEMPS,
                DROP_WAVE3 | DROP_WAVE2 | DROP_TEMPS
            ]
        );
        // Each step stays within the tree's own drops and short of them.
        assert_eq!(fewer_drops(DROP_TEMPS, 0), None);
        assert_eq!(fewer_drops(DROP_WAVE3 | DROP_TEMPS, 0), Some(DROP_WAVE3));
        assert_eq!(fewer_drops(DROP_WAVE3 | DROP_TEMPS, DROP_WAVE3), None);
        assert_eq!(fewer_drops(DROP_EXTRAS, 0), None);
        assert_eq!(fewer_drops(DROP_WAVE2 | DROP_EXTRAS, 0), Some(DROP_WAVE2));
    }

    #[test]
    fn raw_builtin_blocks_are_spelled_as_builtins() {
        let text = "fn t() {\n    raw {\n        scope(27, 1) := temp[0];\n        temp[2] := scope(27, 1);\n    }\n    raw { remove_object(0, flags: 3) }\n    raw { remove_object(stack_obj, no_yield: true) }\n    raw { remove_object(1, flags: 4) }\n    raw { clear_motive_changes() pad(2: 0x05) }\n}\n";
        let raws = raw_builtin_spellings(text, &BTreeMap::new());
        assert_eq!(raws.iter().map(|(_, n)| n).sum::<usize>(), 6);
        let rewrites: Vec<Rewrite> = raws.into_iter().map(|(w, _)| w).collect();
        let rewritten = apply_rewrites(text, &rewrites);
        assert_eq!(
            rewritten,
            "fn t() {\n    stack_obj.sprite_flags[temp[1]] = temp[0];\n    temp[2] = stack_obj.sprite_flags[temp[1]];\n    me.remove(3);\n    stack_obj.remove(1);\n    stack_obj.remove(4);\n    clear_motive_changes([0, 0, 0x05, 0x01, 0, 0, 0, 0]);\n}\n"
        );
    }

    #[test]
    fn raw_blocks_with_other_statements_stay_raw() {
        for body in [
            "scope(27, 1) := 1; local[0] := my.attr[0]",
            "scope(27, 9) := 1",
            "scope(26, 1) := 1",
            "remove_object(2)",
            "remove_object(me, flags: x)",
            "if x { remove_object(me) }",
            "@n0: remove_object(me) -> true: @n1",
        ] {
            assert_eq!(raw_builtin_body(body, &BTreeMap::new()), None, "{body}");
        }
    }

    #[test]
    fn raw_neighbor_reads_and_padded_sounds_are_spelled_as_builtins() {
        for (body, spelled) in [
            (
                "temp[0] := scope(24, 9);",
                "temp[0] = stack_obj.neighbor.family_friend_count;",
            ),
            (
                "temp[1] := scope(24, 3);",
                "temp[1] = stack_obj.neighbor.field[3];",
            ),
            (
                "temp[2] := scope(32, 61);",
                "temp[2] = stack_obj.neighbor.family;",
            ),
            (
                "temp[2] := scope(32, 200);",
                "temp[2] = stack_obj.neighbor.person[200];",
            ),
            (
                "play_sound(20, stack_obj) pad(3: 0x01);",
                "PlaySound::new(20).on(stack_obj).pad(3, 0x01).play();",
            ),
            (
                "play_sound(10) pad(3: 0x01, 5: 2);",
                "PlaySound::new(10).on(false).pad(3, 0x01).pad(5, 2).play();",
            ),
            (
                "play_sound(7, true) pad(2: 0x10);",
                "PlaySound::new(7).on(stack_obj).pad(2, 0x10).play();",
            ),
        ] {
            assert_eq!(
                raw_builtin_body(body, &BTreeMap::new()),
                Some(vec![spelled.to_owned()]),
                "{body}"
            );
        }
        for body in [
            // Neighborhood cells are read-only, and field 10 has no v2 spelling.
            "scope(24, 1) := 0;",
            "temp[0] := scope(24, 10);",
            "temp[0] := scope(32, 256);",
            // An unpadded sound, a pad of a byte the call spells, a target the call does not take.
            "play_sound(5);",
            "play_sound(5) pad(4: 0x01);",
            "play_sound(5, 2) pad(3: 0x01);",
            "play_sound(x) pad(3: 0x01);",
        ] {
            assert_eq!(raw_builtin_body(body, &BTreeMap::new()), None, "{body}");
        }
    }

    #[test]
    fn literal_if_chains_on_one_operand_are_spelled_as_match() {
        let text = "fn t() {\n    if temp[0] == 0 {\n        a();\n    } else if temp[0] == Kind::B {\n        raw {\n            if x == 1 {\n            } else if x == 2 {\n            } else if x == 3 {\n            }\n        }\n    } else if temp[0] == -2 {\n        if temp[1] == 1 {\n            c();\n        } else if temp[1] == 2 {\n        } else if temp[1] == 3 {\n        }\n    } else {\n        d();\n    }\n    if temp[0] == 0 {\n    } else if temp[0] == 1 {\n    }\n}\n";
        let none = BTreeSet::new();
        let chains = match_spellings(text, &none);
        // The outer chain only: the inner one is the next pass's, the raw one is `.air`, the
        // two-arm one no chain.
        assert_eq!(chains.len(), 1);
        let once = apply_rewrites(text, &chains);
        assert_eq!(
            once,
            "fn t() {\n    match temp[0] {\n        0 => {\n            a();\n        }\n        Kind::B => {\n            raw {\n                if x == 1 {\n                } else if x == 2 {\n                } else if x == 3 {\n                }\n            }\n        }\n        -2 => {\n            if temp[1] == 1 {\n                c();\n            } else if temp[1] == 2 {\n            } else if temp[1] == 3 {\n            }\n        }\n        _ => {\n            d();\n        }\n    }\n    if temp[0] == 0 {\n    } else if temp[0] == 1 {\n    }\n}\n"
        );
        let twice = apply_rewrites(&once, &match_spellings(&once, &none));
        assert!(!twice.contains("match x"), "{twice}");
        assert!(twice.contains("            match temp[1] {\n                1 => {\n                    c();\n                }\n                2 => {\n                }\n                3 => {\n                }\n            }\n"));
        for chain in [
            // A repeated value, another operand, a test that is not `==`, a call as a value.
            "if x == 1 {\n} else if x == 2 {\n} else if x == 1 {\n}\n",
            "if x == 1 {\n} else if y == 2 {\n} else if x == 3 {\n}\n",
            "if x == 1 {\n} else if x != 2 {\n} else if x == 3 {\n}\n",
            "if x == 1 {\n} else if x == f() {\n} else if x == 3 {\n}\n",
        ] {
            assert!(match_spellings(chain, &none).is_empty(), "{chain}");
        }
        // A refused outer chain: the chain in its arm is proposed instead.
        let refused: BTreeSet<String> = [text[chains[0].range.clone()].to_owned()].into();
        let inner = match_spellings(text, &refused);
        assert_eq!(inner.len(), 1);
        assert!(
            text[inner[0].range.clone()]
                .trim_start()
                .starts_with("if temp[1] == 1 {")
        );
    }

    #[test]
    fn library_constant_names() {
        assert_eq!(library_bcon_name((129 << 7) | 3).as_deref(), Some("g257_3"));
        assert_eq!(library_bcon_name((64 << 7) | 1).as_deref(), Some("s8192_1"));
        assert_eq!(library_bcon_name(5), None);
        assert_eq!(library_bcon_name(192 << 7), None);
    }

    #[test]
    fn motive_names_are_the_lowerings() {
        for i in 0..16 {
            let name = motive_index(i);
            let expected = name
                .strip_prefix("Motive::")
                .and_then(|n| crate::parser::motive_by_name(&n.to_ascii_lowercase()));
            match expected {
                Some(m) => assert_eq!(i16::from(m), i),
                None => assert_eq!(name, i.to_string()),
            }
        }
    }

    #[test]
    fn an_else_joins_its_if_only_when_the_if_chain_is_all_it_holds() {
        let collapse = |src: &str| {
            let diags: Vec<_> = crate::v2::lint::lint_v2_ast_only(src, "test.antics")
                .unwrap_or_default()
                .into_iter()
                .filter(|d| d.rule == crate::v2::lint::COLLAPSIBLE_ELSE_IF)
                .collect();
            apply_lint_fixes(src, &diags)
        };
        let text = "fn f() {\n    if a {\n        x = 1;\n    } else {\n        if b {\n            x = 2;\n        } else {\n            if c {\n                x = 3;\n            }\n        }\n    }\n}\n";
        assert_eq!(
            collapse(text).as_deref(),
            Some(
                "fn f() {\n    if a {\n        x = 1;\n    } else if b {\n            x = 2;\n        } else if c {\n                x = 3;\n            }\n}\n"
            )
        );
        // A statement after the chain, a comment, or a `for` loop's `else` stays.
        for kept in [
            "fn f() {\n    if a {\n    } else {\n        if b {\n        }\n        x = 1;\n    }\n}\n",
            "fn f() {\n    if a {\n    } else {\n        // why\n        if b {\n        }\n    }\n}\n",
            "fn f() {\n    for p in lot.sims() {\n    } else {\n        if b {\n        }\n    }\n}\n",
            "fn f() {\n    raw {\n        if a {\n        } else {\n            if b {\n            }\n        }\n    }\n}\n",
        ] {
            assert_eq!(collapse(kept), None, "{kept}");
        }
    }

    #[test]
    fn single_name_imports_from_one_module_are_braced() {
        let text = "// header\n\nuse std::flags::ObjectFlags;\nuse std::engine::RefreshMode;\nuse std::flags::Expansions;\nuse std::globals::*;\n\nobject \"A\" {}\n";
        assert_eq!(
            group_imports(text),
            "// header\n\nuse std::engine::RefreshMode;\nuse std::flags::{Expansions, ObjectFlags};\nuse std::globals::*;\n\nobject \"A\" {}\n"
        );
        let single = "use std::flags::ObjectFlags;\nuse std::globals::*;\n\nobject \"A\" {}\n";
        assert_eq!(group_imports(single), single);
    }

    #[test]
    fn renames_touch_code_and_comments_but_not_strings() {
        let renames = [("open_4100".to_owned(), "open".to_owned())];
        assert_eq!(
            apply_renames(
                "// action open_4100\nfn open_4100() { reopen_4100(); show(\"open_4100\"); }\n",
                &renames
            ),
            "// action open\nfn open() { reopen_4100(); show(\"open_4100\"); }\n"
        );
    }

    #[test]
    fn only_a_lone_empty_if_on_a_call_becomes_a_discard() {
        let text = "fn f() {\n    if make() {}\n    if !a::b(1, (2)).c(x) {}\n    if temp[0] == 1 {}\n    if make() {} else {\n        temp[0] = 1;\n    }\n    if make() {\n        // kept\n    }\n    if make() {\n    } else if make() {}\n    raw {\n        if call 4301(temps) {}\n    }\n    if after_raw() {}\n    if make()? {}\n    if make {}\n}\n";
        let found: Vec<String> = empty_if_calls(text)
            .into_iter()
            .map(|d| format!("{} => {}", &text[d.range], d.text))
            .collect();
        assert_eq!(
            found,
            [
                "if make() {} => let _ = make();",
                "if !a::b(1, (2)).c(x) {} => let _ = a::b(1, (2)).c(x);",
                "if after_raw() {} => let _ = after_raw();"
            ]
        );
    }

    /// [`OPTION_CALLS`] are the `std::globals` trees that return `Option<T>` in `temp[0]`.
    #[test]
    fn option_calls_are_the_std_option_trees() {
        let std = include_str!("std/globals.antics");
        let options: Vec<&str> = std
            .lines()
            .filter(|l| !l.trim_start().starts_with("//") && l.contains("-> Option<"))
            .collect();
        assert!(options.iter().all(|l| l.contains("#[ret(temp = 0)]")));
        let declared: Vec<&str> = options
            .iter()
            .filter_map(|l| l.split("fn ").nth(1)?.split('(').next())
            .collect();
        let listed: Vec<&str> = OPTION_CALLS.iter().map(|(f, _)| *f).collect();
        assert_eq!(declared, listed);
    }

    /// Every `std::motives` function that sleeps is in [`SLEEPING_CALLS`].
    #[test]
    fn sleeping_calls_cover_the_std_motive_loops() {
        let std = include_str!("std/motives.antics");
        for part in std.split("pub fn ").skip(1) {
            let name = part.split('(').next().expect("a name").trim();
            let body = part.split("\npub fn ").next().expect("a body");
            assert_eq!(
                body.contains("sleep(") || body.contains("idle("),
                SLEEPING_CALLS.contains(&name),
                "{name}"
            );
        }
    }

    #[test]
    fn skill_words_are_the_lowerings() {
        for (word, name) in SKILL_WORDS {
            assert_eq!(
                crate::parser::skill_by_name(name).map(i64::from),
                Some(word)
            );
        }
    }

    #[test]
    fn cells_and_typed_flags_are_written_by_name() {
        let text = "fn f() {\n    temp[0] = sim.motive[Motive::Hunger];\n    temp[1] = p.person[10] + sim.person[13] + x.neighbor.person[10];\n    temp[2] = sim.motive[1] + sim.motive[temp[0]];\n    self.flags.set_bit(ObjectFlags::InUse);\n    self.flags.clear_bit(3);\n    self.data[8].set_bit(ObjectFlags::InUse);\n    self.flags.set_bit(Tuning::e1);\n    if !(stack_obj.flags.has_bit(ObjectFlags::InUse)) && w.has_bit(Expansions::Pets) {\n    }\n    if !w.has_bit(Expansions::Pets) {\n    }\n    raw {\n        my.data[8] flag_set 3;\n    }\n    sim.wall_placement.clear_bit(WallPlacement::NoWallLeft);\n}\n";
        let tables = BTreeSet::from(["Tuning"]);
        let found: Vec<String> = cell_spellings(text, &tables)
            .into_iter()
            .map(|(place, r)| format!("{place:?}: {} => {}", &text[r.range], r.text))
            .collect();
        assert_eq!(
            found,
            [
                "None: [Motive::Hunger] => .hunger",
                "None: person[10] => skill.cooking",
                "Some(\"self.flags\"): self.flags.set_bit(ObjectFlags::InUse); => self.flags.set(ObjectFlags::InUse);",
                "Some(\"stack_obj.flags\"): !(stack_obj.flags.has_bit(ObjectFlags::InUse)) => !stack_obj.flags.contains(ObjectFlags::InUse)",
                "Some(\"w\"): w.has_bit(Expansions::Pets) => w.contains(Expansions::Pets)",
                "Some(\"w\"): w.has_bit(Expansions::Pets) => w.contains(Expansions::Pets)",
                "Some(\"sim.wall_placement\"): sim.wall_placement.clear_bit(WallPlacement::NoWallLeft); => sim.wall_placement.clear(WallPlacement::NoWallLeft);",
            ]
        );
    }

    #[test]
    fn frame_groups_skip_raw_frame_reads_written_arguments_and_called_trees() {
        let text = "object \"O\" {\n#[bhav(id = 4300, args = 2, locals = 1)]\nfn a(&mut self, sim: Sim) {\n    #[slot(0)] let slot_0: i16;\n    slot_0 = param[1];\n    temp[0] = slot_0;\n}\n#[bhav(id = 4301, args = 1, locals = 1)]\nfn b(&mut self) {\n    #[slot(0)] let slot_0: i16;\n    raw {\n        local[0] := param[0];\n    }\n}\n#[bhav(id = 4302, args = 1)]\nfn c(&mut self) {\n    param[0] += 1;\n}\n#[bhav(id = 4303, args = 1)]\nfn d(&mut self) {\n    temp[0] = param[0];\n}\n#[bhav(id = 4304, args = 1)]\nfn e(&mut self) {\n    self.d();\n    temp[0] = param[0];\n}\n#[bhav(id = 4305, args = 1, locals = 1)]\nfn f(&mut self) {\n    #[slot(0)] let slot_0: i16;\n    temp[0] = slot_0;\n}\n}\n";
        let show = |groups: Vec<FrameGroup>| -> Vec<String> {
            groups
                .into_iter()
                .map(|g| {
                    let mut rewrites = g.rewrites;
                    rewrites.sort_by_key(|r| r.range.start);
                    let parts: Vec<String> = rewrites
                        .iter()
                        .map(|r| format!("{:?}=>{:?}", &text[r.range.clone()], r.text))
                        .collect();
                    format!("{} {:?}: {}", g.tree, g.lines, parts.join(" "))
                })
                .collect()
        };
        assert_eq!(
            show(unpinned_locals(text)),
            ["4300 3..=7: \"#[slot(0)] \"=>\"\""]
        );
        assert_eq!(
            show(named_params(text)),
            [
                "4300 3..=7: \"\"=>\", _p0: i16, p1: i16\" \"param[1]\"=>\"p1\"",
                "4304 24..=27: \"\"=>\", p0: i16\" \"param[0]\"=>\"p0\"",
            ]
        );
    }

    #[test]
    fn negations_flip_only_as_a_whole_test() {
        let text = "object \"O\" {\n#[bhav(id = 4300)]\nfn f(&mut self) {\n    if !(temp[0] > -1) {\n    }\n    while !(a.b[2] == X::y) {\n    }\n    if !(a > b && c) {\n    }\n    if !(inc_lt(&mut a, 2)) {\n    }\n    raw {\n        if !(a > b) {\n        }\n    }\n}\n}\n";
        let flips: Vec<String> = negated_comparisons(text)
            .into_iter()
            .map(|f| format!("{} => {}", &text[f.range], f.text))
            .collect();
        assert_eq!(
            flips,
            [
                "!(temp[0] > -1) => temp[0] <= -1",
                "!(a.b[2] == X::y) => a.b[2] != X::y"
            ]
        );
    }

    #[test]
    fn a_flip_belongs_to_the_tree_whose_attribute_comes_before_it_in_code() {
        // A quoted label that spells another tree's attribute does not count.
        let text = "object \"O\" {\n#[id(4300)]\nfn a() {\n}\n#[bhav(id = 4301, label = \"Other #[id(4300)]\")]\nfn b(&mut self) {\n    if !(temp[0] > 1) {\n    }\n}\n}\n";
        let trees: Vec<u16> = negated_comparisons(text).iter().map(|f| f.tree).collect();
        assert_eq!(trees, [4301]);
        // `id` after other fields and in hex; an unpinned helper after a tree is in no tree;
        // a lifecycle block's `#[id(N)]` counts.
        let text = "#[bhav(id = 4300)]\nfn a(&mut self) {\n    if !(temp[0] > 1) {\n    }\n}\n#[bhav(locals = 1, id = 0x10CD)]\nfn b(&mut self) {\n    if !(temp[0] > 2) {\n    }\n}\nfn helper() {\n    if !(temp[0] > 3) {\n    }\n}\nimpl Object {\n    #[id(4096)]\n    fn init(&mut self) {\n        if !(temp[0] > 4) {\n        }\n    }\n}\n";
        let wrapped = format!("object \"O\" {{\n{text}}}\n");
        let trees: Vec<u16> = negated_comparisons(&wrapped)
            .iter()
            .map(|f| f.tree)
            .collect();
        assert_eq!(trees, [4300, 0x10CD, 4096]);
        // A parameter's attribute is no member; a bare `#[bhav]` keeps the ID before it; an
        // `extern mod`'s attributes pin nothing after it.
        let text = "object \"O\" {\n#[bhav(id = 4300)]\nfn a(&mut self, #[temp(0)] x: i16) {\n    if !(x > 1) {\n    }\n}\n#[id(4301)]\n#[bhav]\nfn b(&mut self) {\n    if !(temp[0] > 2) {\n    }\n}\nextern mod m {\n    #[id(300)]\n    fn probe() -> bool;\n}\npub fn helper() {\n    if !(temp[0] > 3) {\n    }\n}\n}\n";
        let trees: Vec<u16> = negated_comparisons(text).iter().map(|f| f.tree).collect();
        assert_eq!(trees, [4300, 4301]);
        // A line with a multibyte character gets no offsets, so nothing on it is flipped.
        let text = "object \"O\" {\n#[bhav(id = 4300, label = \"é\")] fn a(&mut self) { if !(temp[0] > 1) {\n    }\n}\n}\n";
        assert!(negated_comparisons(text).is_empty());
        // Before any tree attribute, a test has no tree and is never flipped.
        assert!(
            negated_comparisons("object \"O\" {\nfn f() {\n    if !(a > b) {\n    }\n}\n}\n")
                .is_empty()
        );
    }

    #[test]
    fn tree_idents_are_unique_and_valid() {
        let mut used = BTreeSet::new();
        assert_eq!(
            unique_ident("Helper Tree", 4200, &mut used),
            "helper_tree_4200"
        );
        assert_eq!(unique_ident("", 4201, &mut used), "tree_4201");
        assert_eq!(unique_ident("42 things", 4202, &mut used), "tree_4202");
    }

    fn tree(instructions: &[(u16, u8, u8, [u8; 8])]) -> BhavChunk {
        let mut t = BhavChunk::new(
            4200,
            "T",
            instructions
                .iter()
                .map(|&(opcode, on_true, on_false, operands)| Instruction {
                    opcode,
                    on_true,
                    on_false,
                    operands,
                })
                .collect(),
        );
        t.format = 0x8002;
        t
    }

    fn with_tail(a: &BhavChunk) -> BhavChunk {
        let mut b = a.clone();
        b.instructions.push(Instruction {
            opcode: 2,
            on_true: 0xfe,
            on_false: 0xfe,
            operands: [0; 8],
        });
        b
    }

    fn arities(pairs: &[(u16, usize)]) -> LiveContext {
        LiveContext {
            callee_arities: Some(pairs.iter().copied().collect()),
            ..LiveContext::default()
        }
    }

    #[test]
    fn unreachable_tail_needs_an_unread_node() {
        let ctx = arities(&[(4201, 4), (4202, 5)]);
        let plain = tree(&[(2, 0xfe, 0xfd, [0; 8])]);
        assert!(same_but_unreachable_tail(&plain, &with_tail(&plain), &ctx));
        // An edge to the appended node, or past the original's end, rules it out.
        let to_tail = tree(&[(2, 1, 0xfd, [0; 8])]);
        assert!(!same_but_unreachable_tail(
            &to_tail,
            &with_tail(&to_tail),
            &ctx
        ));
        let out_of_range = tree(&[(2, 0xfe, 9, [0; 8])]);
        assert!(!same_but_unreachable_tail(
            &out_of_range,
            &with_tail(&out_of_range),
            &ctx
        ));
        // A last-node call whose inline arguments run past its operands reads the tail.
        let spill = tree(&[(4202, 0xfe, 0xfd, [0; 8])]);
        assert!(!same_but_unreachable_tail(&spill, &with_tail(&spill), &ctx));
        let unknown = tree(&[(4203, 0xfe, 0xfd, [0; 8])]);
        assert!(!same_but_unreachable_tail(
            &unknown,
            &with_tail(&unknown),
            &ctx
        ));
        let fits = tree(&[(4201, 0xfe, 0xfd, [0; 8])]);
        assert!(same_but_unreachable_tail(&fits, &with_tail(&fits), &ctx));
        let temps = tree(&[(4202, 0xfe, 0xfd, [0xff; 8])]);
        assert!(same_but_unreachable_tail(&temps, &with_tail(&temps), &ctx));
        // An earlier call's arguments can run across later nodes into the tail too:
        // 8 operand bytes plus one 12-byte node hold 10 arguments, not 11.
        let ctx = arities(&[(4210, 10), (4211, 11)]);
        let reaches = |callee| tree(&[(callee, 1, 0xfd, [0; 8]), (2, 0xfe, 0xfd, [0; 8])]);
        let near = reaches(4210);
        assert!(same_but_unreachable_tail(&near, &with_tail(&near), &ctx));
        let far = reaches(4211);
        assert!(!same_but_unreachable_tail(&far, &with_tail(&far), &ctx));
    }

    #[test]
    fn dedent_counts_characters() {
        assert_eq!(
            dedent(&["  a", "\u{a0}  b"]),
            vec!["a".to_owned(), " b".to_owned()]
        );
    }

    /// Lifts the object `source` compiles to: every tree proven, the text compiles again
    /// and lints clean.
    fn lift_source(source: &str) -> String {
        lift_source_with(source, &DecompileV2Options::default())
    }

    fn compile_source(text: &str) -> Iff {
        let object = crate::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("{e}\n{text}"));
        Iff::parse(object.iff_bytes).expect("parse IFF")
    }

    /// Lifts `source`'s object with `options`, asserting every tree is proven and the
    /// result compiles and lints clean.
    fn lift_source_with(source: &str, options: &DecompileV2Options) -> String {
        let compile = compile_source;
        let report = decompile_iff_to_v2_report(&compile(source), options).expect("lift");
        assert!(report.compiled);
        assert!(
            report
                .trees
                .iter()
                .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
            "{:?}\n{}",
            report.trees,
            report.source
        );
        compile(&report.source);
        // The purity rules report what the lift keeps naming (`temp[N]`, `stack_obj`); they are
        // tracked, not gated.
        let lints: Vec<_> = crate::v2::lint_v2_source(&report.source, "lifted.antics")
            .expect("lint")
            .into_iter()
            .filter(|d| !crate::v2::lint::is_purity_rule(d.rule))
            .collect();
        assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
        report.source
    }

    fn has(lifted: &str, spellings: &[&str]) {
        for s in spellings {
            assert!(lifted.contains(s), "missing {s:?} in:\n{lifted}");
        }
    }

    #[test]
    fn std_globals_are_used_and_the_rest_merge_into_a_local_globals() {
        let lifted = lift_source(
            r#"use std::globals::*;

extern mod more_globals {
    #[id(300)] fn other() -> bool;
}

object "Fable Lamp" {
    guid: 0x7E00_0130;
    #[bhav(id = 4300, label = "Use", locals = 0)]
    fn use_it(&mut self) {
        globals::claim_stack_object()?;
        if globals::sim_is_child() {
            temp[0] = 1;
        }
        if more_globals::other() {
            temp[0] = 2;
        }
    }
}"#,
        );
        has(
            &lifted,
            &[
                "use std::globals::*;",
                "extern mod globals {",
                "#[id(300)] fn global_300() -> bool;",
                "globals::claim_stack_object()",
                "globals::sim_is_child()",
                "globals::global_300()",
            ],
        );
        assert!(!lifted.contains("more_globals"), "{lifted}");
        assert!(!lifted.contains("#[id(272)]"), "{lifted}");
    }

    #[test]
    fn a_local_declaration_of_a_std_tree_keeps_more_globals() {
        // 273 is called passing temps, but `std::globals` declares it with one argument:
        // merging the two declarations would be refused.
        let lifted = lift_source(
            r#"use std::globals::*;

extern mod more_globals {
    #[id(273)] fn exit_now() -> bool;
}

object "Fable Lamp" {
    guid: 0x7E00_013A;
    #[bhav(id = 4300, label = "Use", locals = 0)]
    fn use_it(&mut self) {
        globals::claim_stack_object()?;
        if more_globals::exit_now() {
            temp[0] = 1;
        }
    }
}"#,
        );
        has(
            &lifted,
            &[
                "use std::globals::*;",
                "extern mod more_globals {",
                "#[id(273)]",
                "globals::claim_stack_object()",
            ],
        );
        assert!(!lifted.contains("extern mod globals"), "{lifted}");
    }

    #[test]
    fn std_globals_need_the_called_arity() {
        // The bodies call 273 passing temps; std declares it with one argument.
        let lifted = lift_source(
            r#"extern mod globals {
    #[id(273)] fn exit_now() -> bool;
}

object "Fable Lamp" {
    guid: 0x7E00_0131;
    #[bhav(id = 4300, label = "Use", locals = 0)]
    fn use_it(&mut self) {
        if globals::exit_now() {
            temp[0] = 1;
        }
    }
}"#,
        );
        has(&lifted, &["extern mod globals {", "#[id(273)]"]);
        assert!(!lifted.contains("use std::globals"), "{lifted}");
    }

    #[test]
    fn calls_and_flag_tests_are_returned_whole() {
        let lifted = lift_source(
            r#"object "Fable Clock" {
    guid: 0x7E00_0132;
    #[bhav(id = 4300, label = "Ready", locals = 0)]
    fn ready(&mut self) -> bool {
        return self.data[3] == 1;
    }
    #[bhav(id = 4301, label = "Ask", locals = 0)]
    fn ask(&mut self) -> bool {
        return self.ready();
    }
    #[bhav(id = 4302, label = "Ask Not", locals = 0)]
    fn ask_not(&mut self) -> bool {
        return !self.ready();
    }
    #[bhav(id = 4303, label = "Lit", locals = 0)]
    fn lit(&mut self) -> bool {
        return !self.data[8].has_bit(6);
    }
    #[bhav(id = 4304, label = "Either", locals = 0)]
    fn either(&mut self) -> bool {
        if self.data[4] == 0 {
            return self.data[5] == 2;
        } else if self.ready() {
            return true;
        } else {
            return false;
        }
    }
}"#,
        );
        has(
            &lifted,
            &[
                "return self.ready();",
                "return !self.ready();",
                "return !self.flags.contains(ObjectFlags::InUse);",
                "} else {\n            return self.ready();",
            ],
        );
    }

    #[test]
    fn a_standalone_call_keeps_its_false_exit() {
        let lifted = lift_source(
            r#"object "Fable Clock" {
    guid: 0x7E00_0133;
    #[bhav(id = 4300, label = "Ready", locals = 0)]
    fn ready(&mut self) -> bool {
        return self.data[3] == 1;
    }
    #[bhav(id = 4301, label = "Step", locals = 0)]
    fn step(&mut self) -> bool {
        if !self.ready() {
            return false;
        }
        temp[0] = 1;
        return true;
    }
}"#,
        );
        has(
            &lifted,
            &["if !self.ready() {\n            return false;\n        }"],
        );
        assert!(!lifted.contains("raw"), "{lifted}");
    }

    #[test]
    fn raw_bare_calls_spell_out_the_false_exit() {
        assert_eq!(
            explicit_false_exit("    call 4099(temps);"),
            "    if !call 4099(temps) { return false; }"
        );
        assert_eq!(
            explicit_false_exit("call 4099(1, 2, 3, 4);"),
            "if !call 4099(1, 2, 3, 4) { return false; }"
        );
        for kept in [
            "call 4099(temps) -> true: @n2, false: error;",
            "temp[0] := 1;",
            "if call 4099(temps) {",
        ] {
            assert_eq!(explicit_false_exit(kept), kept);
        }
    }

    #[test]
    fn a_sim_tree_that_moves_stack_obj_names_its_cells_by_stack_obj() {
        let lifted = lift_source(
            r#"object "Fable Easel" {
    guid: 0x7E00_0134;
    state paint: i16;
    #[bhav(id = 4300, label = "Pick", locals = 0)]
    fn pick(&mut self, sim: Sim) {
        stack_obj = temp[1];
        stack_obj.attr[0] = 2;
        sim.motive[1] = 3;
    }
}"#,
        );
        has(&lifted, &["stack_obj = temp[1];", "stack_obj.attr[0] = 2;"]);
    }

    #[test]
    fn every_local_a_tree_uses_is_named() {
        let lifted = lift_source(
            r#"object "Fable Kiln" {
    guid: 0x7E00_013B;
    #[bhav(id = 4300, label = "Fire", locals = 2)]
    fn fire(&mut self) {
        raw {
            local[0] := temp[0];
            local[1] := local[0];
            temp[1] := local[1];
            my.attr[2] := local[0];
        }
    }
}"#,
        );
        has(
            &lifted,
            &[
                "#[slot(0)] let slot_0: i16;",
                "#[slot(1)] let slot_1: i16;",
                "slot_1 = slot_0;",
                "temp[1] = slot_1;",
            ],
        );
        assert!(!lifted.contains("raw {"), "{lifted}");
    }

    #[test]
    fn object_and_stack_cells_and_ids_leave_raw() {
        let lifted = lift_source(
            r#"object "Fable Loom" {
    guid: 0x7E00_013C;
    #[bhav(id = 4300, label = "Weave", locals = 0)]
    fn weave(&mut self) {
        raw {
            my.attr[3] := 4;
            stack_obj := temp[0];
            stack.attr[1] := my.attr[3];
            stack.data[2] := 5;
            temp[1] := stack.person[4];
            stack_obj := my.data[11];
            stack.motive[2] := 1;
        }
    }
}"#,
        );
        has(
            &lifted,
            &[
                "self.attr_3 = 4;",
                "stack_obj.attr[1] = self.attr_3;",
                "stack_obj.data[2] = 5;",
                "temp[1] = stack_obj.person[4];",
                "stack_obj = self.id;",
                "stack_obj.motive[2] = 1;",
            ],
        );
        assert!(!lifted.contains("raw {"), "{lifted}");
    }

    #[test]
    fn padded_expressions_and_primitives_leave_raw() {
        let lifted = lift_source(
            r#"object "Fable Lathe" {
    guid: 0x7E00_013D;
    #[bhav(id = 4300, label = "Turn", locals = 0)]
    fn turn(&mut self) {
        raw {
            expr(temp[0] := 3) pad 0xff;
            expr(temp[1] += temp[0]) pad 0xff;
            if expr(temp[1] > 2) pad 0xff {
                notify_idle() pad 0xff;
            }
        }
    }
}"#,
        );
        has(
            &lifted,
            &[
                "temp[0] = 3;",
                "temp[1] += temp[0];",
                // Strict mode keeps a padded comparison's byte 4.
                "if !expr(temp[1] > 2, 0xff) {",
                "notify_out_of_idle();",
            ],
        );
        assert!(!lifted.contains("raw {"), "{lifted}");
    }

    #[test]
    fn a_sim_tree_whose_search_moves_stack_obj_names_its_cells_by_stack_obj() {
        let lifted = lift_source(
            r#"object "Fable Quill" {
    guid: 0x7E00_013E;
    #[bhav(id = 4300, label = "Look", locals = 0)]
    fn look(&mut self, sim: Sim) {
        raw {
            if find_best_interaction() {
                stack.data[25] := 100;
            }
        }
    }
}"#,
        );
        // The lint names cell 25 (`in_use`, #541) on `stack_obj`.
        has(&lifted, &["stack_obj.in_use = 100;"]);
        assert!(!lifted.contains("self.data[25]"), "{lifted}");
        assert!(!lifted.contains("self.in_use"), "{lifted}");
    }

    #[test]
    fn a_sim_tree_whose_step_search_or_creation_moves_stack_obj_names_its_cells_by_stack_obj() {
        // A step with no destination, a search, a creation and a direction read into
        // `stack_obj` all move it.
        let lifted = lift_source(
            r#"object "Fable Quill" {
    guid: 0x7E00_0143;
    #[bhav(id = 4300, label = "Look", locals = 0)]
    fn look(&mut self, sim: Sim) {
        raw {
            my.motive[1] := 2;
            if set_to_next(person) {
                stack.data[25] := 100;
            }
        }
    }
    #[bhav(id = 4301, label = "Seek", locals = 0)]
    fn seek(&mut self, sim: Sim) {
        raw {
            my.motive[1] := 2;
            if find_best_object(0, 0) {
                stack.data[26] := 100;
            }
        }
    }
    #[bhav(id = 4302, label = "Make", locals = 0)]
    fn make(&mut self, sim: Sim) {
        raw {
            my.motive[1] := 2;
            if create_object(0x7E00_0143) {
                stack.data[27] := 100;
            }
        }
    }
    #[bhav(id = 4303, label = "Turn", locals = 0)]
    fn turn(&mut self, sim: Sim) {
        raw {
            my.motive[1] := 2;
            get_direction_to(stack_obj);
            stack.data[28] := 100;
        }
    }
}"#,
        );
        for i in 25..=28 {
            assert!(!lifted.contains(&format!("self.data[{i}]")), "{lifted}");
        }
        has(
            &lifted,
            &[
                "stack_obj.in_use = 100;",
                "stack_obj.support_strength = 100;",
            ],
        );
    }

    #[test]
    fn bit_operations_and_sim_slots_leave_raw() {
        let lifted = lift_source(
            r#"object "Fable Spool" {
    guid: 0x7E00_013F;
    #[bhav(id = 4300, label = "Tidy", locals = 0)]
    fn tidy(&mut self, sim: Sim) {
        raw {
            my.motive[1] := 2;
            my.motive[2] := 3;
            my.data[5] flag_set 3;
            if temp[0] flag_test 2 {
                stack.data[4] flag_clear 1;
            }
            if my.slot[0] == 0 {
                temp[1] := 1;
            }
        }
    }
}"#,
        );
        has(
            &lifted,
            &[
                "sim.wall_adjacency.set(WallAdjacency::WallFront);",
                "if temp[0].has_bit(2) {",
                "self.allowed_heights.clear(Height::Floor);",
                "if !(sim.hand == 0) {",
            ],
        );
        assert!(!lifted.contains("raw {"), "{lifted}");
    }

    /// The lint pass on its own: both `?` shapes are rewritten, and the file builds to the
    /// same bytes with the rewrite.
    #[test]
    fn raw_local_lines_are_spelled_as_the_lint_spells_them() {
        let guids = BTreeMap::from([(0x7E00_01EA, "GUID_7E0001EA".to_owned())]);
        for (line, v2) in [
            ("local[2] := 10", Some("local[2] = 10;")),
            ("temp[0] := local[0]", Some("temp[0] = local[0];")),
            ("local[1] += param[0]", Some("local[1] += param[0];")),
            ("stack_obj := local[255]", Some("stack_obj = local[255];")),
            ("local[0] := -0x8000", Some("local[0] = -0x8000;")),
            ("local[0] flag_set 3", Some("local[0].set_bit(3);")),
            // As the lifter writes the step: the mode by name, the GUID by its constant.
            (
                "set_to_next(4, guid: 0x7e0001ea, dest: local[8])",
                Some("SetToNext::guid(GUID_7E0001EA).step(&mut local[8]);"),
            ),
            (
                "set_to_next(guid, 2113929706, into: local[1])",
                Some("SetToNext::guid(GUID_7E0001EA).step(&mut local[1]);"),
            ),
            (
                "set_to_next(11, guid: 0x7fff, dest: local[1])",
                Some("SetToNext::mode(11).guid(0x7fff).step(&mut local[1]);"),
            ),
            // A GUID-sized literal with no constant would draw `magic_guid_literal`.
            ("set_to_next(4, guid: 0x7e0001eb, dest: local[8])", None),
            ("set_to_next(person, dest: temp[0])", None),
            ("set_to_next(9, dest: local[0])", None),
            ("set_to_next(person, dest: local[0], dest: local[1])", None),
            ("set_to_next(person, local: local[0])", None),
            ("set_to_next(person)", None),
            // No `local[N]`: left to the other spellings.
            ("temp[0] := 1", None),
            // A word past 255, a temp past 7, a literal past an i16, another op or shape.
            ("local[256] := 1", None),
            ("temp[8] := local[0]", None),
            ("local[0] := 32768", None),
            ("local[0] := 0x", None),
            ("local[0] <<= 1", None),
            ("local[0]  := 1", None),
            ("local[0] := my.attr[0]", None),
        ] {
            assert_eq!(raw_local_line(line, &guids).as_deref(), v2, "{line}");
        }
    }

    #[test]
    fn lint_spellings_rewrite_both_question_mark_shapes_to_the_same_bytes() {
        let text = "use std::globals::*;\n\nobject \"Fable Wave3 Query\" {\n    guid: 0x7E00_016B;\n    #[bhav(id = 4300)]\n    fn t(&mut self) {\n        if !globals::set_up_object() {\n            panic!();\n        }\n        if globals::set_up_object() {\n        } else {\n            panic!();\n        }\n        return;\n    }\n}\n";
        let diags: Vec<_> = crate::v2::lint::lint_v2_spellings(text, "decompiled.antics")
            .unwrap()
            .into_iter()
            .filter(|d| d.rule == crate::v2::lint::PREFER_QUESTION_MARK)
            .collect();
        assert_eq!(diags.len(), 2, "{text}");
        let rewritten = apply_lint_fixes(text, &diags).expect("apply question mark fixes");
        assert_eq!(
            rewritten.matches("globals::set_up_object()?;").count(),
            2,
            "{rewritten}"
        );
        assert!(!rewritten.contains("if "), "{rewritten}");
        let bytes = |t: &str| {
            crate::compile_v2_source("q.antics", t, &PackResolverConfig::default())
                .unwrap_or_else(|e| panic!("{e}\n{t}"))
                .iff_bytes
        };
        assert_eq!(bytes(text), bytes(&rewritten));
    }

    #[test]
    fn an_inherit_trees_callees_inherit_and_its_sounds_name_me() {
        let lifted = lift_source(
            r#"object "Fable Bell" {
    guid: 0x7E00_0140;
    #[bhav(id = 4300, label = "Ring", locals = 0)]
    fn ring(&mut self, sim: Sim) {
        raw {
            my.motive[1] := 2;
            if call 4301(temps) {
                temp[0] := 1;
            }
        }
    }
    #[bhav(id = 4301, label = "Chime", locals = 0)]
    fn chime(&mut self) {
        raw {
            if call 4302(temps) {
                temp[1] := 1;
            }
        }
    }
    #[bhav(id = 4302, label = "Tone", locals = 0)]
    fn tone(&mut self) {
        raw {
            play_sound(5);
        }
    }
}"#,
        );
        assert!(!lifted.contains("raw {"), "{lifted}");
        has(&lifted, &["me.play_sound(5);"]);
        assert_eq!(lifted.matches("context = inherit").count(), 2, "{lifted}");
    }

    #[test]
    fn reset_tree_restores_per_tree_state_and_respects_inherit_blocked() {
        let iff = compile_source(
            "object \"V2.10 Callee Context\" {\n    guid: 0x7E00_0290;\n    #[bhav(id = 4300)] fn ring(&mut self, sim: Sim) {\n        raw {\n            my.motive[1] := 2;\n            if call 4301(temps) {\n                temp[0] := 1;\n            }\n        }\n    }\n    #[bhav(id = 4301)] fn chime(&mut self) {\n        raw {\n            if call 4302(temps) {\n                temp[1] := 1;\n            }\n        }\n    }\n    #[bhav(id = 4302)] fn tone(&mut self) {\n        raw {\n            play_sound(5);\n        }\n    }\n    #[bhav(id = 4303)] fn knell(&mut self, sim: Sim) {\n        raw {\n            my.motive[2] := 3;\n            if call 4301(temps) {\n                temp[2] := 1;\n            }\n        }\n    }\n}",
        );
        let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
        let inherits = |plan: &Plan, id: u16| plan.inherits(model.tree(id).expect("tree"));
        let initial = Plan::initial(&model);
        let mut plan = initial.clone();
        assert!(inherits(&plan, 4301) && inherits(&plan, 4302));

        // Perturb 4301 and 4300, then block 4301 from inherit and reset both.
        plan.plain.insert(4300);
        plan.pre_wave3.insert(4301);
        plan.layout_tried.insert((4301, Level::Idiomatic));
        plan.restored.entry(4301).or_default().insert(0, DROP_WAVE3);
        plan.drop_inherit(&model, 4301);
        plan.inherit_blocked.insert(4301);

        // `retry_extras` must not re-enable `inherit` on a blocked callee.
        plan.retry_extras(4301);
        assert!(!inherits(&plan, 4301));

        // `reset_tree` clears per-tree ladder state while honoring `inherit_blocked`.
        plan.reset_tree(&initial, 4300);
        plan.reset_tree(&initial, 4301);
        assert!(!plan.plain.contains(&4300));
        assert!(!plan.pre_wave3.contains(&4301));
        assert!(!plan.layout_tried.contains(&(4301, Level::Idiomatic)));
        assert!(!plan.restored.contains_key(&4301));
        assert!(!inherits(&plan, 4301));
        assert!(inherits(&plan, 4302));
    }

    #[test]
    fn cost_improvement_rejects_net_worse_raw_counts_and_standing_regressions() {
        let make_trees = |raw_a: usize, raw_b: usize, check_a: TreeCheck, check_b: TreeCheck| {
            vec![
                DecompiledTree {
                    id: 4096,
                    style: TreeStyle::Idiomatic,
                    standalone_lifecycle: false,
                    raw_statements: 0,
                    check: TreeCheck::Identical,
                },
                DecompiledTree {
                    id: 4097,
                    style: TreeStyle::Idiomatic,
                    standalone_lifecycle: false,
                    raw_statements: 0,
                    check: TreeCheck::Identical,
                },
                DecompiledTree {
                    id: 4300,
                    style: TreeStyle::Idiomatic,
                    standalone_lifecycle: false,
                    raw_statements: raw_a,
                    check: check_a,
                },
                DecompiledTree {
                    id: 4301,
                    style: TreeStyle::Idiomatic,
                    standalone_lifecycle: false,
                    raw_statements: raw_b,
                    check: check_b,
                },
            ]
        };

        // Baseline: caller 4300 has 8 raw, callee 4301 has 0 raw (total 8).
        let base = make_trees(8, 0, TreeCheck::Equivalent, TreeCheck::Identical);

        // Net worse (caller 0, callee 79 -> total 79): rejected.
        let worse = make_trees(0, 79, TreeCheck::Equivalent, TreeCheck::Identical);
        assert!(!is_report_improvement(&worse, &base));

        // Net equal (caller 4, callee 4 -> total 8): rejected (must strictly improve).
        let equal = make_trees(4, 4, TreeCheck::Equivalent, TreeCheck::Identical);
        assert!(!is_report_improvement(&equal, &base));

        // Equal raw counts, but caller improves Equivalent -> Identical: accepted.
        let identity_win = make_trees(8, 0, TreeCheck::Identical, TreeCheck::Identical);
        assert!(is_report_improvement(&identity_win, &base));

        // Fewer raw statements (caller 0, callee 2 -> total 2), standing preserved: accepted.
        let better = make_trees(0, 2, TreeCheck::Equivalent, TreeCheck::Identical);
        assert!(is_report_improvement(&better, &base));

        // Fewer raw statements, but callee dropped from Identical to Equivalent: rejected.
        let standing_drop = make_trees(0, 0, TreeCheck::Equivalent, TreeCheck::Equivalent);
        assert!(!is_report_improvement(&standing_drop, &base));

        // Fewer raw statements, but caller dropped from Equivalent to Inconclusive (e.g.
        // settled resource/lookup gap or propagated callee failure): rejected.
        let equiv_to_inc = make_trees(
            0,
            0,
            TreeCheck::Inconclusive("resource gap".into()),
            TreeCheck::Identical,
        );
        assert!(!is_report_improvement(&equiv_to_inc, &base));

        // Any Different verdict: rejected.
        let diff = make_trees(
            0,
            0,
            TreeCheck::Different("mismatch".into()),
            TreeCheck::Identical,
        );
        assert!(!is_report_improvement(&diff, &base));
    }

    #[test]
    fn ladder_body_changes_invalidate_restored_idioms() {
        // Branch target `on_true = @n2 > on_false = @n1` guarantees `other_order`, and shared
        // tail `@n3` reached from both arms guarantees `other_tails`.
        let iff = compile_source(SHARED_YIELD);
        let mut model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
        let mut plan = Plan::initial(&model);

        plan.restored.entry(4300).or_default().insert(0, DROP_WAVE3);
        assert!(
            plan.other_order(&mut model, 4300),
            "fixture must have an alternate branch order"
        );
        assert!(!plan.restored.contains_key(&4300));

        plan.restored.entry(4300).or_default().insert(0, DROP_WAVE3);
        assert!(
            plan.copy_tails(&mut model, 4300),
            "fixture must have an alternate tail spelling"
        );
        assert!(!plan.restored.contains_key(&4300));

        plan.restored.entry(4300).or_default().insert(0, DROP_WAVE3);
        assert!(plan.lower_tree(&model, 4300));
        assert!(!plan.restored.contains_key(&4300));
    }

    #[test]
    fn trial_budget_guard_charges_lint_compiles_and_marks_exhaustion() {
        let src = "object \"V2.10 Lint Budget\" {\n    guid: 0x7E00_0293;\n    #[bhav(id = 4300)] fn a(&mut self) {\n        temp[0] = 1;\n        return true;\n    }\n}";
        // With budget 0, `lint_v2_source` cannot compile and immediately marks exhaustion.
        let guard = crate::v2::TrialBudgetGuard::start(0);
        let _ = crate::v2::lint::lint_v2_source(src, "budget.antics");
        let (remaining, exhausted) = guard.finish();
        assert_eq!(remaining, 0);
        assert!(
            exhausted,
            "lint_v2_source must charge the shared trial budget"
        );

        // With budget 10, `lint_v2_source` consumes at least one build and does not exhaust.
        let guard = crate::v2::TrialBudgetGuard::start(10);
        let _ = crate::v2::lint::lint_v2_source(src, "budget.antics");
        let (remaining, exhausted) = guard.finish();
        assert!(
            remaining < 10,
            "lint_v2_source must decrement remaining budget"
        );
        assert!(!exhausted);

        // `lint_v2_engine_fields` shares the exact same budget gate.
        let guard = crate::v2::TrialBudgetGuard::start(0);
        let _ = crate::v2::lint::lint_v2_engine_fields(src, "budget.antics");
        let (remaining, exhausted) = guard.finish();
        assert_eq!(remaining, 0);
        assert!(
            exhausted,
            "lint_v2_engine_fields must charge the shared trial budget"
        );
    }

    #[test]
    fn callee_own_drop_inherit_waits_for_caller_to_keep_wave3_spellings() {
        // Strict fixture where callee `4310` is initially eligible for `context = inherit`
        // (called from Sim-context `4300`) and drops `inherit` on its own ladder, while caller
        // `4300` has wave-3 spellings (`ObjectFlags::InUse`, `sim.motive.energy`) that must
        // survive intact once `4310` settles in its own context.
        let iff = compile_source(
            "use std::flags::ObjectFlags;\nobject \"V2.10 Callee Wait\" {\n    guid: 0x7E00_0294;\n    state slot_a: i16;\n\n    #[bhav(id = 4300, label = \"Caller\", locals = 0)]\n    fn caller(&mut self, sim: Sim) -> bool {\n        if stack_obj.flags.contains(ObjectFlags::InUse) {\n            return false;\n        }\n        if sim.motive.energy < 50 {\n            sim.motive.energy += 10;\n        }\n        raw {\n            if !call 4310(temps) {\n                return false;\n            }\n        }\n        return true;\n    }\n\n    #[bhav(id = 4310, label = \"Callee\", args = 0, locals = 0)]\n    fn callee(&mut self) {\n        raw {\n            my.attr[0] := 1;\n            remove_object(me);\n        }\n    }\n}",
        );
        let report = decompile_iff_to_v2_report(
            &iff,
            &DecompileV2Options {
                validate: true,
                behavioral: false,
                ..DecompileV2Options::default()
            },
        )
        .expect("decompile");
        let caller = report.trees.iter().find(|t| t.id == 4300).expect("4300");
        let callee = report.trees.iter().find(|t| t.id == 4310).expect("4310");
        assert!(
            matches!(caller.check, TreeCheck::Identical | TreeCheck::Equivalent)
                && matches!(callee.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "both trees must prove: caller={:?}, callee={:?}\n{}",
            caller.check,
            callee.check,
            report.source
        );
        assert!(
            report.source.contains("ObjectFlags::InUse")
                && report.source.contains("sim.motive.energy"),
            "caller must keep its wave-3 spellings:\n{}",
            report.source
        );
        assert!(
            !report.source.contains("context = inherit"),
            "callee 4310 must drop inherit:\n{}",
            report.source
        );

        // Also directly exercise `run_ladder`'s Pass 2 / Pass 3 wait when `4310` compiles as
        // `context = inherit` and drops `inherit` during a verification round while `4300` is
        // simultaneously unproven with wave-3 spellings: pre-seeding the verification cache
        // with a mismatch for the inherit build of `(4300, 4310)` simulates a callee whose
        // `inherit` lowering fails verification, and verifies `4300` waits instead of setting
        // `plan.pre_wave3` and proves on the next build with its wave-3 spellings intact.
        let iff_ver = compile_source(
            "use std::flags::ObjectFlags;\nobject \"V2.10 Callee Wait Verify\" {\n    guid: 0x7E00_0295;\n\n    #[bhav(id = 4300, label = \"Caller\", locals = 0)]\n    fn caller(&mut self, sim: Sim) -> bool {\n        #[pad4(0x77)] temp[0] = 1;\n        if stack_obj.flags.contains(ObjectFlags::InUse) {\n            return false;\n        }\n        if sim.motive.energy < 50 {\n            sim.motive.energy += 10;\n        }\n        raw {\n            if !call 4310(temps) {\n                return false;\n            }\n        }\n        return true;\n    }\n\n    #[bhav(id = 4310, label = \"Callee\", args = 0, locals = 0)]\n    fn callee(&mut self) {\n        raw {\n            @n0:\n            expr(temp[0] := 1) -> true: true, false: false;\n        }\n    }\n}",
        );
        let mut model = Model::build(&iff_ver, &DecompileV2Options::default()).expect("model");
        let mut plan = Plan::initial(&model);
        assert!(
            plan.inherit.contains(&4310),
            "4310 must start with context = inherit"
        );
        // Prime cache with `Inconclusive` for the inherit build's (4300, 4310) keys so round 0
        // sees both trees unproven while `4310` is `inherit`.
        let gen0 = model.generate(&plan);
        assert!(
            gen0.wave3.contains(&4300),
            "4300 must have wave-3 spellings"
        );
        assert!(!gen0.wave3.contains(&4310) && !gen0.wave2.contains(&4310));
        let rec0 = model.compile(&gen0.text).ok().expect("compile round 0");
        let mut cache = TreeCheckCache::default();
        for id in [4300u16, 4310u16] {
            let t = model.tree(id).expect("tree");
            let rebuilt = rec0.trees.get(&id).expect("rebuilt");
            let key = cache.make_key(
                id,
                &t.original_callees,
                rebuilt,
                &rec0.ctx,
                None,
                0xFF,
                false,
            );
            cache.insert(
                key,
                TreeCheck::Inconclusive("simulated inherit failure".into()),
            );
        }
        // In round 0, `4310` drops `inherit` in Pass 2 and Pass 3 pauses `4300` instead of
        // setting `plan.pre_wave3`. In round 1, `4300` compiles with `call 4310(temps)` (fresh
        // cache key) and proves with `pre_wave3` still unset!
        let _ = run_ladder(&mut model, &mut plan, &mut cache, None).expect("converge");
        assert!(
            !plan.inherit.contains(&4310),
            "4310 must have dropped inherit in Pass 2"
        );
        assert!(
            !plan.pre_wave3.contains(&4300),
            "caller 4300 must have waited for 4310's drop_inherit instead of setting pre_wave3"
        );
    }

    #[test]
    fn a_callee_that_fails_as_inherit_keeps_its_other_idioms() {
        let lifted = lift_source(
            r#"object "Fable Gong" {
    guid: 0x7E00_0145;
    #[bhav(id = 4300, label = "Strike", locals = 0)]
    fn strike(&mut self, sim: Sim) {
        raw {
            my.motive[1] := 2;
            if call 4301(temps) {
                temp[0] := 1;
            }
        }
    }
    #[bhav(id = 4301, label = "Swing", locals = 0)]
    fn swing(&mut self) {
        raw {
            if call 4302(temps) {
                temp[1] := 1;
            }
        }
    }
    #[bhav(id = 4302, label = "Fade", locals = 0)]
    fn fade(&mut self) {
        raw {
            my.attr[2] := 1;
            play_sound(5);
            remove_object(me);
        }
    }
}"#,
        );
        // The leaf drops back to the object's context and keeps its idioms.
        let leaf = &lifted[lifted.find("fn fade(&mut self)").expect("leaf")..];
        assert!(!leaf.contains("raw {"), "{lifted}");
        has(leaf, &["self.attr_2 = 1;", "play_sound(5);"]);
    }

    #[test]
    fn engine_cells_with_a_typed_name_take_it() {
        let lifted = lift_source(
            r#"object "Fable Lamp" {
    guid: 0x7E00_0146;
    #[bhav(id = 4300, label = "Glow", locals = 0)]
    fn glow(&mut self, sim: Sim) {
        raw {
            my.motive[1] := 2;
            my.person[0] := 1;
            stack.data[25] := 1;
            if global[0] > 20 {
                temp[0] := 1;
            }
        }
    }
}"#,
        );
        has(
            &lifted,
            &["sim.posture = 1;", "self.in_use = 1;", "world.hour > 20"],
        );
    }

    #[test]
    fn typed_engine_fields_keep_what_builds_the_same_and_allow_the_rest() {
        use crate::v2::lint::{Applicability, LintDiagnostic, LintFix, Severity, TextEdit};
        let text = "fn f() {\n    stack_obj = self.data[11];\n    x = sim.slot[0] + global[0];\n}";
        let mk_diag = |line, column, needle: &str, typed: &str| {
            let start = text.find(needle).unwrap();
            LintDiagnostic {
                rule: crate::v2::lint::UNTYPED_ENGINE_FIELD,
                severity: Severity::Warning,
                file: "test.antics".to_owned(),
                line,
                column,
                message: format!("`{needle}` is `{typed}`"),
                help: None,
                suggestion: Some(typed.to_owned()),
                note: None,
                fix: Some(LintFix {
                    edits: vec![TextEdit {
                        start,
                        end: start + needle.len(),
                        replacement: typed.to_owned(),
                    }],
                    imports: Vec::new(),
                    applicability: Applicability::MachineApplicable,
                }),
            }
        };
        let fixes = vec![
            mk_diag(2, 17, "self.data[11]", "self.id"),
            mk_diag(3, 9, "sim.slot[0]", "sim.hand"),
            mk_diag(3, 23, "global[0]", "world.hour"),
        ];
        assert_eq!(
            apply_lint_fixes(text, &fixes).as_deref(),
            Some("fn f() {\n    stack_obj = self.id;\n    x = sim.hand + world.hour;\n}")
        );
        // Halving keeps every fix the check accepts and drops only the one it refuses.
        let ok = |fs: &[LintDiagnostic]| {
            fs.iter()
                .all(|f| f.suggestion.as_deref() != Some("self.id"))
        };
        assert_eq!(keep_fixes(&fixes, &ok), fixes[1..].to_vec());
        assert_eq!(
            allow_engine_fields(text, &fixes[..1]),
            "fn f() {\n    // antics-lint: allow(untyped_engine_field): `self.id` builds other nodes, \
             not proven the same here\n    stack_obj = self.data[11];\n    x = sim.slot[0] + global[0];\n}"
        );
    }

    #[test]
    fn raw_lines_name_the_objects_own_bcon_entries() {
        let lifted = lift_source(
            r#"object "Fable Gauge" {
    guid: 0x7E00_0142;
    #[bcon(id = 4096, label = "Tuning")]
    mod Tuning {
        const speed: i16 = 5;
        const size: i16 = 7;
    }
    #[bhav(id = 4300, label = "Read", locals = 0)]
    fn read(&mut self) {
        raw {
            scope(21, 3) := bcon[1];
        }
        temp[0] = Tuning.speed;
        temp[1] = Tuning.size;
    }
}"#,
        );
        has(
            &lifted,
            &[
                "scope(21, 3) := Tuning.e1;",
                "temp[1] = Tuning::e1;",
                // Lint `unused_decl` counts a `Table::entry` read (Track 7, Step 2), so the
                // entry only v2 code reads takes the path too, though raw code reads the table.
                "temp[0] = Tuning::e0;",
            ],
        );
        assert!(!lifted.contains("bcon["), "{lifted}");
        let path = |addr: u16| (addr == 1).then(|| "Tuning.size".to_owned());
        assert_eq!(
            rewrite_bcons(
                "x := bcon[1]; y := my_bcon[1]; z := bcon[300] + bcon[1];",
                path
            ),
            "x := Tuning.size; y := my_bcon[1]; z := bcon[300] + Tuning.size;"
        );
    }

    #[test]
    fn node_order_puts_the_lower_branch_first() {
        let lifted = lift_source(
            r#"object "Fable Clock" {
    guid: 0x7E00_0135;
    #[bhav(id = 4300, label = "Ready", locals = 0)]
    fn ready(&mut self) -> bool {
        return self.data[3] == 1;
    }
    #[bhav(id = 4301, label = "Pick", locals = 0)]
    fn pick(&mut self) -> bool {
        if !self.ready() {
            temp[0] = 2;
        } else {
            temp[0] = 3;
        }
        return true;
    }
}"#,
        );
        has(&lifted, &["temp[0] = if !self.ready() {\n            2"]);
    }

    #[test]
    fn a_tree_that_proves_only_in_the_other_branch_order_keeps_it() {
        // The true branch visits n4, n2, n3: written first, it keeps the primitive at n3;
        // node order would put it at n4. Since v2.6 the compiler's unreachable fall-through
        // node after the raw block no longer stops a pin, so the tree is pinned (its
        // `node_order`, the node as `dead_nodes`) before the other order is tried. Either way
        // it is structured, with the true branch's nodes in their order.
        let lifted = lift_source(
            r#"object "Fable Clock" {
    guid: 0x7E00_0137;
    #[bhav(id = 4300, label = "Pick", locals = 0)]
    fn pick(&mut self) {
        raw {
            @n0:
            expr(my.data[3] == 1) -> true: @n4, false: @n1;
            @n1:
            expr(temp[0] := 5) -> true: true, false: error;
            @n2:
            expr(temp[1] := 2) -> true: @n3, false: error;
            @n3:
            play_sound(2) -> true: true, false: error;
            @n4:
            expr(temp[0] := 1) -> true: @n2, false: error;
        }
    }
}"#,
        );
        has(
            &lifted,
            &["temp[0] = 1;\n            temp[1] = 2;\n            play_sound(2);"],
        );
        assert!(!lifted.contains("@n"), "{lifted}");
        assert!(!lifted.contains("raw {"), "{lifted}");
    }

    /// n3 (a yield) is reached from n1 and n2. The structured lift writes it once after the
    /// `if`, as the shared tail of both arms.
    const SHARED_YIELD: &str = r#"object "Fable Clock" {
    guid: 0x7E00_0137;
    #[bhav(id = 4300, label = "Pick", locals = 0)]
    fn pick(&mut self) {
        raw {
            @n0:
            expr(my.data[3] == 1) -> true: @n2, false: @n1;
            @n1:
            expr(my.data[4] == 1) -> true: @n3, false: true;
            @n2:
            expr(temp[1] := 2) -> true: @n3, false: error;
            @n3:
            sleep(1) -> true: true, false: error;
        }
    }
}"#;

    #[test]
    fn behavioral_mode_proves_a_renumbered_tree_and_says_so() {
        let strict = lift_source(SHARED_YIELD);
        assert!(!strict.contains("@n"), "{strict}");
        assert_eq!(strict.matches("sleep(param[1])").count(), 1, "{strict}");
        assert!(!strict.contains("behavioral"), "{strict}");

        let behavioral = lift_source_with(
            SHARED_YIELD,
            &DecompileV2Options {
                behavioral: true,
                ..DecompileV2Options::default()
            },
        );
        assert!(!behavioral.contains("@n"), "{behavioral}");
        has(
            &behavioral,
            &[&BEHAVIORAL_HEADER.join("\n"), "temp[1] = 2;"],
        );
        assert_eq!(
            behavioral.matches("sleep(param[1])").count(),
            1,
            "{behavioral}"
        );
    }

    #[test]
    fn a_breakpoint_trap_loop_allows_the_yield_lint() {
        let lifted = lift_source(
            r#"object "Fable Tower" {
    guid: 0x7E00_0138;
    #[bhav(id = 4300, label = "Trap", locals = 0)]
    fn trap(&mut self) {
        if self.data[3] == 1 {
            loop {
                breakpoint(1);
            }
        }
        temp[0] = 2;
        return;
    }
}"#,
        );
        has(
            &lifted,
            &[
                "// antics-lint: allow(unbounded_loop_without_yield): the original's breakpoint loops on itself\n            loop {\n                breakpoint(1);",
            ],
        );
    }

    #[test]
    fn an_unchecked_lift_never_claims_behavioral_mode() {
        let report = decompile_iff_to_v2_report(
            &compile_source(SHARED_YIELD),
            &DecompileV2Options {
                validate: false,
                behavioral: true,
                ..DecompileV2Options::default()
            },
        )
        .expect("lift");
        assert!(!report.source.contains("behavioral"), "{}", report.source);
    }

    #[test]
    fn identical_interaction_tables_are_written_once() {
        let line = |s: &str| vec![s.to_owned()];
        assert_eq!(
            interaction_comments(vec![(vec![128], line("a"))]),
            line("a")
        );
        assert_eq!(
            interaction_comments(vec![(vec![128, 129], line("a")), (vec![130], line("b"))]),
            vec![
                "TTAB 128, 129:".to_owned(),
                "a".to_owned(),
                "TTAB 130:".to_owned(),
                "b".to_owned()
            ]
        );
    }

    #[test]
    fn an_oversized_lifecycle_tree_allows_the_frame_lint() {
        let stores: String = (0..205)
            .map(|i| format!("        temp[0] = {i};\n"))
            .collect();
        for header in [
            "#[id(4096)]",
            "#[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 7)]",
        ] {
            let lifted = lift_source(&format!(
                "object \"Fable Tower\" {{\n    guid: 0x7E00_0136;\n    impl Object {{\n        {header}\n        fn init(&mut self) {{\n    {stores}    }}\n    }}\n}}"
            ));
            has(&lifted, &["// antics-lint: allow(frame_headroom)"]);
        }
    }

    #[test]
    fn a_superseded_lifecycle_pin_does_not_take_a_trees_frame_finding() {
        // The child object's `run` pin (4301) supersedes the template's `run` pin (4300),
        // so the oversized `#[bhav(id = 4300)] fn big` keeps its finding on `fn big`.
        let stores: String = (0..205)
            .map(|i| format!("        temp[0] = {i};\n"))
            .collect();
        let source = format!(
            "template TowerBase {{\n    impl Object {{\n        #[id(4300)]\n        fn run(&mut self) {{\n            temp[0] = 1;\n        }}\n    }}\n}}\nobject \"Fable Tower\" from TowerBase {{\n    guid: 0x7E00_0137;\n    #[bhav(id = 4300)]\n    fn big(&mut self) {{\n{stores}    }}\n    impl Object {{\n        #[id(4301)]\n        fn run(&mut self) {{\n            temp[1] = 1;\n        }}\n    }}\n}}\n"
        );
        let diags = crate::v2::lint::lint_v2_source(&source, "t.antics").expect("lint");
        let frame: Vec<_> = diags
            .iter()
            .filter(|d| d.rule == crate::v2::lint::FRAME_HEADROOM)
            .collect();
        let fn_line = source
            .lines()
            .position(|l| l.contains("fn big(&mut self)"))
            .unwrap()
            + 1;
        assert_eq!(frame.len(), 1, "{diags:?}");
        assert_eq!(frame[0].line, fn_line, "{diags:?}");
    }

    #[test]
    fn a_tree_already_past_the_frame_lint_allows_it() {
        let allow = |nodes: usize, locals: u16| {
            let mut t = tree(&vec![(2, 0xfe, 0xfd, [0; 8]); nodes]);
            t.locals = locals;
            let mut out = Out {
                lines: Vec::new(),
                indent: 0,
            };
            write_frame_allow(&mut out, &t);
            out.lines.len()
        };
        assert_eq!(allow(crate::v2::lint::FRAME_NODE_WARN, 0), 0);
        assert_eq!(allow(crate::v2::lint::FRAME_NODE_WARN + 1, 0), 1);
        assert_eq!(allow(1, crate::v2::lint::FRAME_LOCAL_WARN), 0);
        assert_eq!(allow(1, crate::v2::lint::FRAME_LOCAL_WARN + 1), 1);
    }

    #[test]
    fn std_global_table_reads_the_std_source() {
        let entry = std_global(272).expect("claim_stack_object");
        assert_eq!(
            (entry.name, entry.params, entry.result),
            ("claim_stack_object", 0, true)
        );
        let exit = std_global(273).expect("release_stack_object");
        assert_eq!((exit.params, exit.result), (1, true));
        let child = std_global(363).expect("sim_is_child");
        assert_eq!((child.params, child.result), (0, false));
        assert!(std_global(4096).is_none());
    }

    #[test]
    fn air_lines_map_to_trees() {
        let air = "bcon 4097 \"T\" = [1];\ntree 4096 \"A\" {\n    x;\n}\ntree 4200 \"B\" (args: 1) {\n    y;\n}\n";
        assert_eq!(air_tree_at_line(air, 1), None);
        assert_eq!(air_tree_at_line(air, 3), Some(4096));
        assert_eq!(air_tree_at_line(air, 6), Some(4200));
    }

    /// Tree 4200's lines in `generated`.
    fn tree_text(generated: &Generated) -> String {
        let (_, first, last) = generated
            .tree_ranges
            .iter()
            .find(|r| r.0 == 4200)
            .copied()
            .expect("tree 4200");
        generated.text.lines().collect::<Vec<_>>()[first..=last].join("\n")
    }

    #[test]
    fn a_save_left_to_v2_is_written_once_a_loop_restoring_from_it_is_not_a_for() {
        // The zero-local `for` is an extra idiom: written without the extras, the loop
        // stays a `while`, and its restore reads the save v2 was to write.
        let iff = compile_source(
            "object \"V2.7 Hoisted Save\" {\n    guid: 0x7E00_0274;\n    #[bhav(id = 4200, locals = 1)] fn t(&mut self, sim: Sim) {\n        raw {\n            local[0] := stack_obj;\n            stack_obj := 0;\n            while set_to_next(1, guid: 0x00000000, dest: stack_obj) {\n                stack.data[0] := 1;\n            }\n            stack_obj := local[0];\n        }\n    }\n}",
        );
        let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
        let mut plan = Plan::initial(&model);
        let generated = model.generate(&plan);
        assert!(!generated.saves_dropped.contains(&4200));
        let text = tree_text(&generated);
        assert!(text.contains("for p in lot.sims()"), "{text}");
        assert!(!plan.keep_save(4200, &generated));

        plan.plain.insert(4200);
        let generated = model.generate(&plan);
        let text = tree_text(&generated);
        assert!(generated.saves_dropped.contains(&4200), "{text}");
        assert!(!text.contains("stack_obj;"), "{text}");
        assert!(plan.keep_save(4200, &generated));
        assert!(!plan.keep_save(4200, &generated), "tried once");

        let generated = model.generate(&plan);
        let text = tree_text(&generated);
        assert!(!generated.saves_dropped.contains(&4200), "{text}");
        assert!(text.contains("slot_0 = stack_obj;"), "{text}");
    }

    #[test]
    fn a_kept_save_is_its_own_statement_when_loops_share_it() {
        // Both loops restore from local 0. Once the save is kept, the first loop, whose
        // cursor is a numbered local, would take it as its own `for` save, and the second
        // loop's restore would read a word nothing wrote (Sol review round 1).
        let iff = compile_source(
            "object \"V2.7 Shared Save\" {\n    guid: 0x7E00_0279;\n    #[bhav(id = 4201)] fn h(&mut self, sim: Sim) {\n        temp[3] = 1;\n    }\n    #[bhav(id = 4200)] fn t(&mut self, sim: Sim) {\n        for p in lot.sims() {\n            self.h(sim);\n        }\n        temp[1] = stack_obj;\n        for p in lot.sims() {\n            p.data[1] = 1;\n        }\n        temp[0] = stack_obj;\n    }\n}",
        );
        let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
        let mut plan = Plan::initial(&model);
        plan.plain.insert(4200);
        let generated = model.generate(&plan);
        let text = tree_text(&generated);
        assert!(generated.saves_dropped.contains(&4200), "{text}");
        assert!(plan.keep_save(4200, &generated));

        let generated = model.generate(&plan);
        let text = tree_text(&generated);
        assert!(!generated.saves_dropped.contains(&4200), "{text}");
        let save = text
            .find("slot_0 = stack_obj;")
            .unwrap_or_else(|| panic!("{text}"));
        assert!(text[save..].contains("for p in lot.sims()"), "{text}");
        assert_eq!(text.matches("stack_obj = slot_0;").count(), 2, "{text}");
    }

    #[test]
    fn literal_comparisons_go_raw_once_a_round_writing_one_is_not_proven() {
        // v2 folds `1 < 2` away; the original's Expression node runs.
        let iff = compile_source(
            "object \"V2.7 Literal Compare\" {\n    guid: 0x7E00_0275;\n    state n: i16;\n    #[bhav(id = 4200)] fn t(&mut self, sim: Sim) {\n        raw {\n            if 1 < 2 {\n                temp[1] := 3;\n            }\n        }\n    }\n}",
        );
        let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
        let mut plan = Plan::initial(&model);
        let generated = model.generate(&plan);
        let text = tree_text(&generated);
        assert!(generated.literal_compares.contains(&4200), "{text}");
        assert!(text.contains("(1 < 2)"), "{text}");
        assert!(!text.contains("raw {"), "{text}");
        assert!(plan.keep_literal_compares(4200, &generated));

        let generated = model.generate(&plan);
        let text = tree_text(&generated);
        assert!(!generated.literal_compares.contains(&4200), "{text}");
        assert!(text.contains("raw {"), "{text}");
        assert!(!plan.keep_literal_compares(4200, &generated));
    }

    #[test]
    fn a_match_on_a_literal_goes_raw_with_the_other_literal_comparisons() {
        // `match 3` compares literals in each arm's test, which v2 folds as it does `1 < 2`
        // (review round 2).
        let iff = compile_source(
            "object \"V2.7 Literal Match\" {\n    guid: 0x7E00_027D;\n    state n: i16;\n    #[bhav(id = 4200)] fn t(&mut self, sim: Sim) {\n        raw {\n            if 3 == 1 {\n                temp[0] := 1;\n            } else {\n                if 3 == 2 {\n                    temp[0] := 2;\n                } else {\n                    if 3 == 4 {\n                        temp[0] := 5;\n                    } else {\n                        temp[0] := 4;\n                    }\n                }\n            }\n        }\n    }\n}",
        );
        let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
        let mut plan = Plan::initial(&model);
        let generated = model.generate(&plan);
        let text = tree_text(&generated);
        assert!(text.contains("match 3 {"), "{text}");
        assert!(generated.literal_compares.contains(&4200), "{text}");
        assert!(plan.keep_literal_compares(4200, &generated));

        let generated = model.generate(&plan);
        let text = tree_text(&generated);
        assert!(!text.contains("match 3 {"), "{text}");
        assert!(!generated.literal_compares.contains(&4200), "{text}");
    }

    #[test]
    fn const_branch_spellings_rejects_one_line_region_with_trailing_exit() {
        let src = r#"object "Fable Unit" {
    guid: 0x7E00_0920;

    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) -> bool {
        if temp[0] == 1 {
            temp[1] = 10;
            return true;
        } else {
            temp[1] = 20;
            return true;
        }
    }
}
"#;
        let rewrites = const_branch_spellings(src, &BTreeSet::new());
        assert!(
            rewrites.is_empty(),
            "1-line specialized region + trailing return must not fold: {rewrites:?}"
        );
    }

    #[test]
    fn const_branch_spellings_semantic_builder_methods_avoid_shadowing_outer_const() {
        let src = r#"object "Fable Stage" {
    guid: 0x7E00_0921;
    const TABLE = 1;

    #[bhav(id = 4300, locals = 0)]
    fn act(&mut self, sim: Sim) {
        if temp[0] == 1 {
            Anim::new(1).table(10).events(20).play();
            temp[1] = 10;
            Anim::new(1).table(10).events(20).play();
        } else {
            Anim::new(1).table(30).events(40).play();
            temp[1] = 30;
            Anim::new(1).table(30).events(40).play();
        }
    }
}
"#;
        let rewrites = const_branch_spellings(src, &BTreeSet::new());
        assert_eq!(rewrites.len(), 1, "{rewrites:?}");
        let rws: Vec<Rewrite> = rewrites.into_iter().map(|c| c.rewrite).collect();
        let out = apply_rewrites(src, &rws);
        // Hole 0 `(10, 30)` is used both in `.table(10)` AND positionally `temp[1] = 10`, so it
        // falls back to `ARM_1_A`; hole 1 `(20, 40)` is unanimously `.events(...)` -> `EVENTS`.
        assert!(out.contains("const (ARM_1_A, EVENTS) = "), "{out}");
        assert!(!out.contains("const (TABLE"), "{out}");

        // Now test unanimous `.table(...)` when `const TABLE` already exists -> gets `TABLE_2`!
        let src2 = r#"object "Fable Stage 2" {
    guid: 0x7E00_0922;
    const TABLE = 1;

    #[bhav(id = 4300, locals = 0)]
    fn act(&mut self, sim: Sim) {
        if temp[0] == 1 {
            Anim::new(1).table(10).events(20).play();
            Anim::new(1).table(10).events(20).play();
        } else {
            Anim::new(1).table(30).events(40).play();
            Anim::new(1).table(30).events(40).play();
        }
    }
}
"#;
        let rewrites2 = const_branch_spellings(src2, &BTreeSet::new());
        assert_eq!(rewrites2.len(), 1, "{rewrites2:?}");
        let rws2: Vec<Rewrite> = rewrites2.into_iter().map(|c| c.rewrite).collect();
        let out2 = apply_rewrites(src2, &rws2);
        assert!(out2.contains("const (TABLE_2, EVENTS) = "), "{out2}");
    }

    #[test]
    fn const_branch_spellings_rejects_hygiene_and_density_hazards() {
        let cases = [
            // `if let` is not valid in a const selector.
            r#"object "Fable Bad IfLet" {
    guid: 0x7E00_0923;
    #[bhav(id = 4300, locals = 1)]
    fn f(&mut self) {
        if let Some(x) = globals::find_best_object() {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
    }
}
"#,
            // Comment inside arm.
            r#"object "Fable Comment" {
    guid: 0x7E00_0924;
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            // note
            temp[1] = 10;
            temp[2] = 20;
        } else {
            // note
            temp[1] = 30;
            temp[2] = 40;
        }
    }
}
"#,
            // Top-level `let` in arm.
            r#"object "Fable Let" {
    guid: 0x7E00_0925;
    #[bhav(id = 4300, locals = 1)]
    fn f(&mut self) {
        if temp[0] == 1 {
            let x: i16 = 10;
            temp[1] = x;
        } else {
            let x: i16 = 20;
            temp[1] = x;
        }
    }
}
"#,
            // Too many holes for a 2-line region (3 holes > 2 lines).
            r#"object "Fable Dense" {
    guid: 0x7E00_0926;
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            temp[1] = 10 + 11;
            temp[2] = 12;
        } else {
            temp[1] = 20 + 21;
            temp[2] = 22;
        }
    }
}
"#,
            // Qualifying `if` inside a multiline `/* ... */` block comment must never be rewritten.
            r#"object "Fable Block Comment" {
    guid: 0x7E00_092A;
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        /*
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
        */
        temp[0] = 0;
    }
}
"#,
        ];
        for (idx, src) in cases.iter().enumerate() {
            let r = const_branch_spellings(src, &BTreeSet::new());
            assert!(r.is_empty(), "case {idx} should not fold: {r:?}");
        }
    }

    #[test]
    fn const_branch_spellings_handles_diverging_else_and_refused_outer_descent() {
        let src = r#"object "Fable Diverge" {
    guid: 0x7E00_0927;
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) -> bool {
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
            temp[3] = 30;
            temp[4] = 99;
        } else if temp[0] == 2 {
            temp[1] = 40;
            temp[2] = 50;
            temp[3] = 60;
            temp[4] = 99;
        } else {
            return false;
        }
        return true;
    }
}
"#;
        let r = const_branch_spellings(src, &BTreeSet::new());
        assert_eq!(r.len(), 1, "{r:?}");
        let rws: Vec<Rewrite> = r.into_iter().map(|c| c.rewrite).collect();
        let out = apply_rewrites(src, &rws);
        assert!(
            out.contains("const (ARM_1_A, ARM_1_B, ARM_1_C) = if temp[0] == 1 {")
                && out.contains("} else {\n            return false;\n        };"),
            "{out}"
        );

        // If an outer `if` is in `refused`, the inner qualifying `if` is still proposed.
        let nested = r#"object "Fable Nested" {
    guid: 0x7E00_0928;
    #[bhav(id = 4300, locals = 0)]
    fn f(&mut self) {
        if temp[0] == 1 {
            if temp[1] == 2 {
                temp[2] = 10;
                temp[3] = 20;
            } else {
                temp[2] = 30;
                temp[3] = 40;
            }
        } else {
            if temp[1] == 2 {
                temp[2] = 11;
                temp[3] = 21;
            } else {
                temp[2] = 31;
                temp[3] = 41;
            }
        }
    }
}
"#;
        let first = const_branch_spellings(nested, &BTreeSet::new());
        assert_eq!(first.len(), 1);
        let mut refused = BTreeSet::new();
        refused.insert(first[0].key.clone());
        let second = const_branch_spellings(nested, &refused);
        assert_eq!(
            second.len(),
            2,
            "both inner ifs should be proposed when outer is refused"
        );
    }

    #[test]
    fn keep_joint_tracked_defers_untested_candidates_and_combination_failures() {
        // 32 candidates: 0..16 fail individually, 16..32 succeed together and individually.
        let items: Vec<usize> = (0..32).collect();
        let ok = |slice: &[usize]| slice.iter().all(|&x| x >= 16);
        let mut refused = BTreeSet::new();
        let mut kept_all = Vec::new();
        for _ in 0..CONST_BRANCH_PASSES {
            let remaining: Vec<usize> = items
                .iter()
                .copied()
                .filter(|x| !refused.contains(x) && !kept_all.contains(x))
                .collect();
            if remaining.is_empty() {
                break;
            }
            let (kept, rejected) = keep_joint_tracked(&remaining, &ok, POLISH_CONST_BRANCH_BUILDS);
            kept_all.extend(kept);
            refused.extend(rejected);
        }
        kept_all.sort_unstable();
        assert_eq!(
            kept_all,
            (16..32).collect::<Vec<_>>(),
            "all 16 valid candidates must survive budget exhaustion on the failing prefix"
        );
        assert_eq!(refused, (0..16).collect::<BTreeSet<_>>());

        // Combination failure: candidate 1 fails when combined with already-kept candidate 0, so
        // pass 1 keeps [0] and must NOT permanently reject [1] while `kept` is non-empty.
        let (kept_comb, rejected_comb) =
            keep_joint_tracked(&[0usize, 1], &|s| s == [0], POLISH_CONST_BRANCH_BUILDS);
        assert_eq!(kept_comb, vec![0]);
        assert!(
            rejected_comb.is_empty(),
            "combination failure with non-empty `kept` must not enter permanent refusals"
        );
    }

    #[test]
    fn const_branch_spellings_scopes_refusals_by_function_and_occurrence() {
        let src = r#"object "Fable Scoped Refusal" {
    guid: 0x7E00_092B;

    #[bhav(id = 4300, locals = 0)]
    fn first(&mut self) {
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
    }

    #[bhav(id = 4301, locals = 0)]
    fn second(&mut self) {
        if temp[0] == 1 {
            temp[1] = 10;
            temp[2] = 20;
        } else {
            temp[1] = 30;
            temp[2] = 40;
        }
    }
}
"#;
        let all = const_branch_spellings(src, &BTreeSet::new());
        assert_eq!(all.len(), 3, "{all:?}");
        // All three keys must be distinct even though their snippet texts are byte-identical.
        let keys: BTreeSet<_> = all.iter().map(|c| c.key.clone()).collect();
        assert_eq!(keys.len(), 3);
        // Refusing only the first occurrence in `first()` leaves the second occurrence in `first()`
        // and the occurrence in `second()` untouched.
        let mut refused = BTreeSet::new();
        refused.insert(all[0].key.clone());
        let after = const_branch_spellings(src, &refused);
        assert_eq!(after.len(), 2, "{after:?}");
        assert_eq!(after[0].key, all[1].key);
        assert_eq!(after[1].key, all[2].key);
    }

    #[test]
    fn const_branch_spellings_keeps_profitable_subset_when_third_arm_blows_hole_cap() {
        let src = r#"object "Fable Match Subset" {
    guid: 0x7E00_0929;

    #[bhav(id = 4300, locals = 0)]
    fn dispatch(&mut self) -> bool {
        match temp[0] {
            0 => {
                temp[1] += 1;
                temp[1] += 1;
                temp[1] += 1;
                temp[1] += 1;
                return true;
            }
            1 => {
                temp[2] += 3;
                temp[2] += 3;
                temp[2] += 3;
                temp[2] += 3;
                return true;
            }
            _ => {
                temp[4] += 4;
                temp[5] += 5;
                temp[6] += 6;
                temp[7] += 7;
                return true;
            }
        }
    }
}
"#;
        let r = const_branch_spellings(src, &BTreeSet::new());
        assert_eq!(r.len(), 1, "{r:?}");
        let rws: Vec<Rewrite> = r.into_iter().map(|c| c.rewrite).collect();
        let out = apply_rewrites(src, &rws);
        assert!(
            out.contains("const (ARM_1_A, ARM_1_B) = match temp[0] {")
                && out.contains("0 => (1, 1),")
                && out.contains("1 => (2, 3),")
                && out.contains("_ => {"),
            "{out}"
        );
        // Must compile to identical bytes as `src`.
        let orig = compile_source(src);
        let rewritten = compile_source(&out);
        assert_eq!(orig.bytes, rewritten.bytes);
    }

    #[test]
    fn const_branch_spellings_ranks_all_diverging_partitions_by_rendered_line_savings() {
        // Five diverging match arms: three 2-line arms (saves 7 lines) vs two 8-line arms
        // (saves 10 lines). Ranking by rendered line savings must pick the two 8-line arms.
        let src = r#"object "Fable Match Savings" {
    guid: 0x7E00_092C;

    #[bhav(id = 4300, locals = 0)]
    fn dispatch(&mut self) -> bool {
        match temp[0] {
            0 => {
                temp[1] = 10;
                return true;
            }
            1 => {
                temp[1] = 20;
                return true;
            }
            2 => {
                temp[1] = 30;
                return true;
            }
            3 => {
                temp[2] = 100;
                temp[3] = 100;
                temp[4] = 100;
                temp[5] = 100;
                temp[6] = 100;
                temp[2] += 1;
                temp[7] = 100;
                return true;
            }
            _ => {
                temp[2] = 200;
                temp[3] = 200;
                temp[4] = 200;
                temp[5] = 200;
                temp[6] = 200;
                temp[2] += 1;
                temp[7] = 200;
                return true;
            }
        }
    }
}
"#;
        let r = const_branch_spellings(src, &BTreeSet::new());
        assert_eq!(r.len(), 1, "{r:?}");
        let rws: Vec<Rewrite> = r.into_iter().map(|c| c.rewrite).collect();
        let out = apply_rewrites(src, &rws);
        assert!(
            out.contains("3 => 100,") && out.contains("_ => 200,"),
            "expected the two 8-line arms (saving 10 lines) to beat the three 2-line arms (saving 7):\n{out}"
        );
        let orig = compile_source(src);
        let rewritten = compile_source(&out);
        assert_eq!(orig.bytes, rewritten.bytes);
    }

    #[test]
    fn split_bit_call_and_plain_compare_reject_compound_and_chained_forms() {
        assert_eq!(
            split_bit_call("self.n.has_bit(3)", "has_bit"),
            Some(("self.n", "3"))
        );
        assert_eq!(
            split_bit_call("(-1).has_bit(3)", "has_bit"),
            Some(("(-1)", "3"))
        );
        assert!(is_plain_compare("self.n.has_bit(3)"));
        assert!(is_plain_compare("(-1).has_bit(3)"));
        assert!(!is_plain_compare("!self.n.has_bit(3)"));
        assert_eq!(
            split_bit_call("a.has_bit(1) || (b.has_bit(2))", "has_bit"),
            None
        );
        assert_eq!(
            split_bit_call("a.has_bit(1) && (b.contains(F))", "has_bit"),
            None
        );
        assert_eq!(split_bit_call("a.has_bit(1) && (x)", "has_bit"), None);
        assert_eq!(split_bit_call("a.has_bit(1).has_bit(2)", "has_bit"), None);
        assert!(!is_plain_compare("a.has_bit(1) || (b.has_bit(2))"));
        assert!(!is_plain_compare("a.has_bit(1) && (x)"));
    }

    #[test]
    fn tree_check_cache_hits_untouched_trees_and_invalidates_direct_callers() {
        let base_src = r#"object "CacheFixture" {
    guid: 0x0010_0002;
    #[slot(0)] state val: i16;

    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn caller(&mut self) {
        self.callee(1);
        return;
    }

    #[bhav(id = 4097, args = 1, locals = 0, format = 0x8002, revision = 0)]
    fn callee(&mut self, a: i16) {
        self.val = a;
        return;
    }

    #[bhav(id = 4098, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn independent(&mut self) {
        self.val = 9;
        return;
    }
}
"#;
        let orig = compile_source(base_src);
        let iff = Iff::parse(orig.bytes).expect("parse original iff");

        for behavioral in [false, true] {
            let opts = DecompileV2Options {
                behavioral,
                ..DecompileV2Options::default()
            };
            let model = Model::build(&iff, &opts).expect("model build");
            let mut cache = TreeCheckCache::default();

            let r1 = model
                .compile(&base_src.replace("self.val = 9;", "self.val = 10;"))
                .ok()
                .expect("r1");
            // Check all 3 trees: 4096 and 4097 are identical, 4098 differs (runs verify::live -> miss).
            let _ = model.check_all(&r1, &mut cache);
            let misses_after_r1 = cache.misses;
            assert!(
                misses_after_r1 >= 1,
                "changed tree 4098 must record a cache miss"
            );

            // Now change ONLY tree 4098 again: trees 4096 and 4097 are untouched;
            // re-checking an equivalent non-identical tree 4096 must hit cache when 4098 changes!
            let r2_src = base_src.replace("self.val = 9;", "self.val = 11;").replace(
                "self.callee(1);",
                "if self.val == 0 { self.callee(1); } else { self.callee(1); }",
            );
            let r2 = model.compile(&r2_src).ok().expect("r2");
            let _ = model.check_all(&r2, &mut cache);
            let hits_before = cache.hits;
            let misses_before = cache.misses;

            // Change ONLY unrelated tree 4098 (`11 -> 12`): tree 4096 (non-identical, calls 4097)
            // MUST hit `TreeCheckCache` because neither 4096 nor its direct callee 4097 changed!
            let r3_src = r2_src.replace("self.val = 11;", "self.val = 12;");
            let r3 = model.compile(&r3_src).ok().expect("r3");
            let _ = model.check_tree(model.tree(4096).expect("4096"), &r3, &mut cache);
            assert_eq!(
                cache.hits,
                hits_before + 1,
                "tree 4096 must hit TreeCheckCache when unrelated tree 4098 changes (behavioral={behavioral})"
            );
            assert_eq!(cache.misses, misses_before);

            // Now change direct callee 4097's arity (1 -> 2): tree 4096 MUST miss because its
            // projected direct-callee context changed!
            let r4_src = r3_src
                .replace(
                    "fn callee(&mut self, a: i16)",
                    "fn callee(&mut self, a: i16, b: i16)",
                )
                .replace("args = 1", "args = 2")
                .replace("self.callee(1);", "self.callee(1, 0);");
            let r4 = model.compile(&r4_src).ok().expect("r4");
            let misses_before_r4 = cache.misses;
            let _ = model.check_tree(model.tree(4096).expect("4096"), &r4, &mut cache);
            assert_eq!(
                cache.misses,
                misses_before_r4 + 1,
                "tree 4096 must miss TreeCheckCache when its direct callee 4097 changes (behavioral={behavioral})"
            );
        }
    }

    #[test]
    fn finish_finalize_lift_rejects_uncompilable_final_source() {
        let src = r#"object "FinalCheckObj" {
    guid: 0x0013_0001;
    #[slot(0)] state val: i16;

    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn act(&mut self) {
        self.val = 1;
        return;
    }
}
"#;
        let compiled = compile_source(src);
        let iff = Iff::parse(compiled.bytes).expect("iff");
        let model = Model::build(&iff, &DecompileV2Options::default()).expect("model");
        let plan = Plan::initial(&model);
        let generated = model.generate(&plan);
        let recompiled = model
            .compile_full_unchecked(&generated.text)
            .ok()
            .expect("full compile");
        let mut cache = TreeCheckCache::default();
        let (checks, _) = model.check_all(&recompiled, &mut cache);
        // Simulate a stale `RecompiledFile` paired with broken `text`: finalization must run a
        // full compile unconditionally and return `Err` instead of emitting `compiled: true`.
        let core = FinalizedCore {
            final_plan: plan,
            generated,
            text: src.replace("self.val = 1;", "self.missing_state = 1;"),
            recompiled,
            checks,
        };
        let err = finish_finalize_lift(&model, core, &mut cache)
            .expect_err("finish_finalize_lift must fail when final full compile fails");
        assert!(
            err.message.contains("final full-file compile check failed"),
            "unexpected error: {}",
            err.message
        );
    }
}
