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

use sims_antics::analysis::{
    FrameUse, apply_operand_pad, canonicalize_primitive_operands, primitive_frame_uses,
};
use sims_antics::arity_catalog::{bhav_arities_in_range, vm_kept_bhavs};
use sims_antics::ast::{
    AssignOp, CallTarget, CompareOp, Condition, LocalRef, Operand, OperandRef, PrimitiveCall,
    SlotSpec, Stmt, StringRef, Target,
};
use sims_antics::error::{Error, Result};
use sims_antics::ir::BhavChunk;
use sims_antics::lift::{format_bhav_labeled_air_with_arities, lift_bhav};
use sims_antics::node_order::{QuarantinedPin, TreePin, match_tree_pin_quarantined};
use sims_antics::overlay::DEFINITION_CALLBACKS;
use sims_antics::prim_schema::op::{
    CREATE_OBJECT, DIALOG, EXPRESSION, GENERIC_SIMS_CALL, GET_DISTANCE_TO, PLAY_SOUND,
    RUN_FUNCTIONAL_TREE, RUN_TREE_BY_NAME,
};
use sims_antics::structure_lift::{
    LiftOptions, StructuredSpelling, TypedLift, lift_bhav_structured_labelled_typed,
    lift_bhav_structured_typed,
};
use sims_antics::v2::ast::{ContextSig, is_reserved_type_name, object_type_ident};
use sims_antics::v2::fmt::{format_v2_source, format_v2_source_expanded};
use sims_antics::v2::parser::snake_case_ident;
use sims_antics::v2::{
    PackResolverConfig, compile_expanded_v2_object_for_check, expand_v2_source_to_objects,
};
use sims_antics_verify::verify::{
    EquivOptions, EquivResult, LibraryPrivateCallers, LiveContext, LiveOptions,
    check_bhav_equivalent_combined, common_callee_temp_effects, compute_callee_temp_effects,
    compute_live_out_temps, main_callback_trees, never_false_trees, same_tree_bytes,
};
use sims_formats::behavior::{Instruction, InteractionTable, ObjectDefinition};
use sims_formats::iff::{Chunk, Iff};
use sims_formats::strings::StringTable;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

mod arith_lets;
mod braceless_arms;
mod branch_polish;
mod branch_units;
mod builtin_calls;
mod builtins;
mod cache;
mod chains;
mod compile;
mod effects;
mod emit;
mod engine_names;
mod exprs;
mod fields;
mod first_finds;
mod for_mut_walks;
mod frames;
mod gaps;
mod generate;
mod guards;
mod headers;
mod idioms;
mod if_let;
mod inherit;
mod inline_selector;
mod label_blocks;
mod labels;
mod ladder;
mod late_forms;
mod let_branch_init;
mod let_scopes;
mod library_contexts;
mod lint_memo;
mod live_ranges;
mod loops;
mod match_arms;
mod model;
mod mut_cursors;
mod nouns;
mod option_idioms;
mod pads;
mod params;
mod patterns;
mod plan;
mod polish;
mod public;
mod raw_animates;
mod resources;
mod restore;
mod rewrites;
mod self_id_args;
mod sounds;
mod spawn_forms;
mod spelling;
mod sprite_indexes;
mod strings;
mod table;
mod temps;
#[cfg(test)]
mod tests;
mod tidy;
mod translate;
mod typed_temps;
mod unpin;
mod walk;
mod with_temps;

pub use library_contexts::infer_library_contexts;

use branch_polish::{outermost_disjoint, promoted_assert_arms};
use branch_units::{BranchConstKind, BranchSymbols, BranchUnit, BranchUnitKind, branch_line_units};
use builtins::{
    BEHAVIORAL_HEADER, OVERLAY_HEADER, assign_op_of, builtin_local, call_params, compare_op_of,
    create_mode_name, expr_parts, expression_pad_byte, has_top_level_space, is_plain_compare,
    lift_live_options, pads_as_cell_assignment, rewrite_bcons, unpadded,
};
use cache::{
    CachedCompileState, RecompiledBehMeta, RecompiledFile, StringTexts, TreeCheckCache,
    update_live_context_for_dirty_bhavs,
};
use effects::{analyze_emitted_tree, emitted_body_always_returns, trailing_return_droppable};
use emit::{
    Generated, LOCALS_SHORT, Out, StmtRange, dedent, hex_u32, is_call_text, lifecycle_header,
    no_compile, single_return, steps_stack_obj, v2_string_literal, write_frame_allow,
    write_raw_block,
};
use frames::{
    Flip, FrameGroup, named_params, negated_comparisons, token_trees, unpin_tree_locals,
    unpinned_locals,
};
use guards::{
    for_each_ast_stmt_list, guard_chain_spellings, nested_if_spellings, slice_has_comment,
};
use if_let::{cell_spellings, if_let_spellings, tree_id_at};
use inherit::try_drop_callee_inherit;
use inline_selector::{InlineSelectorCandidate, inline_selector_spellings};
use labels::{
    Failure, air_tree_at_line, bcon_entries, clean_label, library_bcon_name, live_context,
    prefers_sim_context, same_but_unreachable_tail, self_save_local, tree_body, tree_label,
    unique_ident, unique_metadata_const, unique_metadata_ident,
};
use ladder::{
    FinalizedCore, decompile_iff_to_v2_report_inner, finalize_core, finish_finalize_lift,
    report_cost, run_ladder, strict_core_trees, verdict_rank,
};
use loops::loop_head_whiles;
use model::{
    LINT_SPELLING_BUILDS, LINT_SPELLING_PASSES, Lifecycle, Model, StringsModel, TreeModel,
    VariantModel, swap_lift, swap_tails,
};
use nouns::{assign_operator, header_gap, motive_index};
use plan::{DROP_EXTRAS, DROP_TEMPS, DROP_WAVE2, DROP_WAVE3, Level, OUTSIDE_STMTS, Plan};
use resources::{
    BCON_ADDRESSABLE, Callbacks, MAX_CHUNK_LABEL, NameLookup, TreeName, callback_slots,
    definition_callbacks, definition_data, foreign_code, functional_callback, fwav_sounds,
    name_key, objd_attributes, primary_object_name, resource_chunks, runs_callbacks,
    variant_callbacks_match, variant_words,
};
use restore::{
    Checked, allow_engine_fields, apply_lint_fixes, dead_false_for_identity, keep_fixes,
    keep_joint, keep_joint_onto, keep_joint_tracked, pads_for_identity, read_locals_in_place,
    restore_idioms, restore_idioms_for, settle_pads,
};
use rewrites::{
    Rewrite, SKILL_WORDS, apply_groups, apply_rewrites, clear_unused_guid_consts, empty_if_calls,
    group_imports, if_twin_calls, keep_layout_pin, matching_braces, neighbor_cell,
    raw_builtin_spellings, raw_local_line, token_end, tree_id_before, unique_rewrites,
};
use spelling::{
    BEHAVIORAL_ZERO_TEMP_BUILDS, FINAL_TAIL_ROUNDS, INLINE_SELECTOR_PASSES, LintCounts,
    MATCH_SPELLING_PASSES, MAX_ANTI_UNIFY_HOLES, NEGATION_BUILDS, POLISH_CELL_BUILDS,
    POLISH_DISCARD_BUILDS, POLISH_ELSE_IF_BUILDS, POLISH_FINAL_GATED_BUILDS, POLISH_FRAME_BUILDS,
    POLISH_IF_LET_BUILDS, POLISH_IF_LET_CENSUS_BUILDS, POLISH_IF_LET_SHORT_BUILDS,
    POLISH_INLINE_SELECTOR_BUILDS, POLISH_LAYOUT_BUILDS, POLISH_NAME_BUILDS, POLISH_RANDOM_BUILDS,
    POLISH_RANGE_LOOP_BUILDS, POLISH_RAW_BUILDS, POLISH_RAW_LOCAL_PASSES, POLISH_REL_BUILDS,
    POLISH_TWIN_BUILDS, POLISH_WHILE_BUILDS, POLISH_ZERO_TEMP_BUILDS, PROMOTED_ASSERT_ROUNDS,
    REDUNDANT_ELSE_BUILDS, REDUNDANT_ELSE_PASSES, SIZE_ALLOW, TokenOffsets, apply_renames,
    code_words, loop_allows, stale_size_notes,
};
use strings::{
    STRING_TAGS, string_table_read, string_texts, strings_models, without_unused_operands,
};
// Only intra-doc links in `model` and `cache` name these two.
#[allow(unused_imports)]
use strings::{mac_string_table, plain_string_table};
use translate::{CLEAR_MOTIVE_CHANGES, FAME, Translator, pad_bytes};
use walk::{
    assigned_to, count_stmts, direct_local, escaped_labels, for_each_core, for_each_parts,
    hoisted_self_save, interaction_comments, is_operand, stmt_call, stmt_guids, stmt_operands,
    stmt_span_line, type_test_locals, value_builtin_shape, walk_stmts,
};

/// Private BHAV IDs a decompiled object declares as its own trees.
const PRIVATE_TREES: std::ops::RangeInclusive<u16> = 4096..=8191;
/// Private BCON chunk IDs a v2 `bcon` table can declare.
const PRIVATE_BCONS: std::ops::RangeInclusive<u16> = 4096..=4159;
/// Highest attribute slot a v2 `state` may bind (`parser::MAX_STATE_SLOT`).
const MAX_STATE_SLOT: i16 = 255;
/// OBJD words holding the main and init tree IDs (after the 32-bit version).
const OBJD_MAIN_WORD: usize = 3;
const OBJD_INIT_WORD: usize = 41;
/// The string table Run Tree By Name's names are in.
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
/// Create Object Instance's operand flag under which it runs `init visitor`.
const CREATE_FROM_RECORD: u8 = 0x04;
/// Primitives whose VM work may run object callbacks (`sims-vm` `.callback(`): of the
/// object they move, of its container, or of the target of a queued action they
/// cancel, or the check trees Find Best Object (14) runs from the candidates' function
/// tables. Generic Sims Call (1; routine 13 cancels the stack object's queued actions,
/// others create and place people), Grab (4), Drop (5), Burn (9), Push Interaction
/// (13), Find Location For (16), Idle For Input (17), Remove Object Instance (18), Go To
/// Relative Position (27), UI Effect (34), Create Object Instance (42), Drop Onto (43),
/// Go To Routing Slot (45), Snap (46) and Reach (47); Dialog (36) too when it builds a
/// portrait person, and Generic Sims Call only for some routines ([`runs_callbacks`]).
const CALLBACK_PRIMITIVES: [u16; 16] = [1, 4, 5, 9, 13, 14, 16, 17, 18, 27, 34, 42, 43, 45, 46, 47];
/// The Generic Sims Call routines whose work runs no object code (`sims-vm`
/// `generic.rs` `generic_call`): 7 and 22 trap (as do routines past 43 and negative
/// ones), 10 and 11 keep the fire list, 12 reads the tile depth, 14 sets a global, 28
/// reads a lot's zoning, 30 and 31 read outfits, 38 reads a number string, and 41 does
/// nothing.
const QUIET_GENERIC_ROUTINES: [i16; 11] = [7, 10, 11, 12, 14, 22, 28, 30, 31, 38, 41];
/// The operand scopes through which a primitive reads object definitions
/// (`sims-vm` `memory.rs`): the stack object's words (21), the type-attribute record that
/// definition words 92 and 93 of me (36) or the stack object (37) may name, and a
/// neighbor's linked definition (38).
const DEFINITION_SCOPES: [u8; 4] = [21, 36, 37, 38];
/// The operand scope that reads whether the stack object's callback table names a tree.
const CALLBACK_SCOPE: u8 = 35;
/// The person-data scopes (`sims-vm` `memory.rs`): mine (18), the stack object's (19), and
/// either indexed by a temp (30, 31).
const PERSON_SCOPES: [u8; 4] = [18, 19, 30, 31];
/// The definition word that holds the object type (`sims-vm` `distance.rs`, `ui_effect.rs`).
const OBJECT_TYPE_WORD: usize = 9;
/// The object type the compiler writes when the source names none (`object_type:`).
const DEFAULT_OBJECT_TYPE: u16 = 4;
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
    /// Inferred capability requirements of catalogued library trees (behavioral mode only).
    pub library_contexts: BTreeMap<u16, ContextSig>,
    /// Global and semi-global library trees that read none of a call's operand bytes: no
    /// arguments, not indexed (`library_argless_from_iff`). One counts only when
    /// `library_arities` also gives it 0 arguments. The check then compares calls into
    /// them without their operands, as `verify-equiv` does with `--global`/`--semi-global`,
    /// and behavioral lifts write such a call argless whatever operands it carries. The set
    /// must come from the library the file actually links: a call into a tree that is
    /// indexed there, or takes arguments, would be proven wrongly (a `--semiglobal` override
    /// in a batch applies to every object in it).
    pub library_argless: BTreeSet<u16>,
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
    /// Check trees inside the original's asset envelope ([`sims_antics::overlay`]): each build
    /// is overlaid on the original IFF before its resources, definitions, texts, sounds
    /// and callback tables are compared, so the verdicts hold for what
    /// `build --overlay <original>` writes, not for the source built alone (default
    /// `false`). The source says so in its header.
    pub overlay: bool,
    /// The object's private trees that code in other files runs: by name (`Run Tree By
    /// Name` through a table the tree's own file is searched with) or by ID from a global or
    /// semi-global tree, e.g. from an install's reachability index
    /// ([`sims_antics::v2::visibility::external_trees`]). The lift writes these `pub fn`. `None`
    /// (no install) makes every private tree nothing in the file runs `pub fn`, since
    /// another object may run it.
    pub external_trees: Option<BTreeSet<u16>>,
}

impl Default for DecompileV2Options {
    fn default() -> Self {
        Self {
            library_arities: BTreeMap::new(),
            library_names: BTreeMap::new(),
            library_temp_effects: BTreeMap::new(),
            library_contexts: BTreeMap::new(),
            library_argless: BTreeSet::new(),
            library_private_callers: LibraryPrivateCallers::default(),
            validate: true,
            behavioral: false,
            overlay: false,
            external_trees: None,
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
///
/// The lift runs with no trial build budget ([`sims_antics::v2::TrialBudgetGuard`]): its
/// strict trials start and clear their own, so a budget the caller holds on the thread the
/// lift runs on is not honored.
pub fn decompile_iff_to_v2_report(
    iff: &Iff,
    options: &DecompileV2Options,
) -> Result<DecompileV2Report> {
    // Run the entire lift on one deep-stack thread so recursive passes (v2 parser, lowering,
    // `.air` compiler, linter) reuse `ON_DEEP_STACK` instead of spawning an OS thread per build.
    let iff_clone = iff.clone();
    let opts_clone = options.clone();
    sims_antics::deep_stack::run(move || decompile_iff_to_v2_report_inner(&iff_clone, &opts_clone))
}

/// Names a tree is not given even when nothing in its file uses them, so the name it gets
/// reads as the tree alone: every identifier-like string the v2 lexer, parser and lowering
/// match on (keywords, builtin calls and their options, field names), `.air`'s reserved
/// words, and every callable and module `std` declares.
fn reserved_tree_names() -> &'static BTreeSet<&'static str> {
    const COMPILER: [&str; 27] = [
        include_str!("../../sims-antics/src/v2/lexer.rs"),
        include_str!("../../sims-antics/src/v2/parser.rs"),
        include_str!("../../sims-antics/src/v2/lower/actions.rs"),
        include_str!("../../sims-antics/src/v2/lower/air_text.rs"),
        include_str!("../../sims-antics/src/v2/lower/ast_facts.rs"),
        include_str!("../../sims-antics/src/v2/lower/builtins.rs"),
        include_str!("../../sims-antics/src/v2/lower/callable.rs"),
        include_str!("../../sims-antics/src/v2/lower/cond.rs"),
        include_str!("../../sims-antics/src/v2/lower/consteval.rs"),
        include_str!("../../sims-antics/src/v2/lower/dialog.rs"),
        include_str!("../../sims-antics/src/v2/lower/env.rs"),
        include_str!("../../sims-antics/src/v2/lower/expr.rs"),
        include_str!("../../sims-antics/src/v2/lower/inline.rs"),
        include_str!("../../sims-antics/src/v2/lower/lvalue.rs"),
        include_str!("../../sims-antics/src/v2/lower/match_lower.rs"),
        include_str!("../../sims-antics/src/v2/lower/matching.rs"),
        include_str!("../../sims-antics/src/v2/lower/mod.rs"),
        include_str!("../../sims-antics/src/v2/lower/object.rs"),
        include_str!("../../sims-antics/src/v2/lower/prim_table.rs"),
        include_str!("../../sims-antics/src/v2/lower/raw.rs"),
        include_str!("../../sims-antics/src/v2/lower/raw_consts.rs"),
        include_str!("../../sims-antics/src/v2/lower/schema.rs"),
        include_str!("../../sims-antics/src/v2/lower/scope.rs"),
        include_str!("../../sims-antics/src/v2/lower/stack.rs"),
        include_str!("../../sims-antics/src/v2/lower/stmt.rs"),
        include_str!("../../sims-antics/src/v2/lower/tree.rs"),
        include_str!("../../sims-antics/src/v2/lower/trees.rs"),
    ];
    const STD: [&str; 10] = [
        include_str!("../../sims-antics/src/v2/std/budget.antics"),
        include_str!("../../sims-antics/src/v2/std/engine.antics"),
        include_str!("../../sims-antics/src/v2/std/flags.antics"),
        include_str!("../../sims-antics/src/v2/std/globals.antics"),
        include_str!("../../sims-antics/src/v2/std/math.antics"),
        include_str!("../../sims-antics/src/v2/std/motives.antics"),
        include_str!("../../sims-antics/src/v2/std/rel.antics"),
        include_str!("../../sims-antics/src/v2/std/rng.antics"),
        include_str!("../../sims-antics/src/v2/std/sim.antics"),
        include_str!("../../sims-antics/src/v2/std/time.antics"),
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
        include_str!("../../sims-antics/src/v2/std/globals.antics")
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
        include_str!("../../sims-antics/src/v2/std/globals.antics")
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
