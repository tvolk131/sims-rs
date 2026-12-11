//! `.antics` v2 linter (`sims-antics lint`).
//!
//! Rules walk the parsed AST of a set of files that share one symbol table (enums, callee
//! return ABIs, field and identifier uses), so a use in another file of the set counts.
//! Suppression directives come from line comments, scanned here because the AST holds no
//! comments:
//!
//! - `// antics-lint: allow(rule, ...)` on its own line covers the next line of code, and at
//!   the end of a line covers that line;
//! - `//! antics-lint: allow(rule)` covers the whole file.
//!
//! `enum_wildcard_all_covered`, `raw_syntax` and `object_tree_me_field` cannot be
//! suppressed. An `allow` that suppresses nothing is itself a finding (`stale_lint_allow`).
//!
//! Some findings are kept only if their suggestion builds: `untyped_engine_constant`,
//! `prefer_question_mark`, `prefer_method_syntax`, and `untyped_engine_field` past its
//! static tables. Each one carries a source edit, and the file is built again with it. The
//! finding stands only when every object comes out with the same `.iff` bytes.
//!
//! See `docs/decisions/20261124-antics-v2-lint.md`,
//! `docs/decisions/20261125-antics-v2-new-lints.md`,
//! `docs/decisions/20261125-antics-v2-lint-wave2.md`,
//! `docs/decisions/20261125-antics-v2-lint-wave3.md`,
//! `docs/decisions/20261125-antics-v2-lint-wave4.md` and
//! `docs/decisions/20261125-antics-v2-lint-collapsible-else-if.md`.

use sims_antics::error::{Error, Result, Span};
use sims_antics::v2::ast::{
    ErrorExit, ExternFnDecl, FnDecl, ForEachIter, GuardBody, GuardDecl, GuardInit, MatchPattern,
    ObjectDecl, ObjectMember, OnLocked, ReturnAbi, StateType, TreeFrame, V2AssignOp, V2BinOp,
    V2Expr, V2File, V2Item, V2Stmt, V2Type, V2UnaryOp,
};
use sims_antics::v2::lexer::{TokenKind, tokenize};
use sims_antics::v2::parser::parse_v2_file;
use sims_antics::v2::specialize::stmt_span;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod air_frames;
mod anim_events;
mod body_facts;
mod builder_args;
mod collapsible;
mod common_tail;
mod consts;
mod control;
mod cursor_handle;
mod cursor_target;
mod cursor_walk;
mod decls;
mod directives;
mod draw_sites;
mod engine;
mod entry;
mod fields;
mod file_scope;
mod fixes;
mod if_cleanups;
mod layout;
mod memo;
mod temp_args;
mod temp_binding;
pub use layout::LAYOUT_BUDGET;
mod anim_loop;
mod let_init;
mod linter;
mod manual_any;
mod manual_while;
mod mut_bindings;
mod void_fn;
use manual_while::negate_test;
mod explicit_contexts;
mod match_chain;
mod never_loop;
mod positional_params;
mod prefer;
mod prefer_std;
mod quarantine;
mod random_value;
mod range_loop;
mod rel_value;
mod same_branches;
mod same_exit;
mod slot_params;
use quarantine::raw_register_place;
mod raw_forms;
mod raw_native;
mod redundant_else;
mod render;
mod symbols;
mod syntax;
mod traps;
mod trials;
mod unused;
mod walk;

use air_frames::{
    air_frames, expand_for_lint, local_culprits, local_tokens, raw_index_words, verified_frames,
};
use air_text::{
    air_code_only, air_literal, air_members, air_name_uses, air_words, blank_air_comments,
    compact_air, let_source_name, merge_enum, native_operands, raw_bcon_reads, raw_indexes,
    strip_air_comments,
};
use ast_walk::{
    NON_YIELDING_CALLS, NON_YIELDING_METHODS, RAW_BUILTINS, any_expr, binop_str, flipped, is_ident,
    mentions_ident, names_anywhere, pattern_text, place_key, print_expr, raw_names, subexprs,
};
pub(crate) use ast_walk::{stmt_blocks, stmt_exprs, walk_expr, walk_stmts};
pub use body_facts::{const_bool_exits, void_helper_candidates};
use body_facts::{
    if_cond_is_pure, keeps_entry_object, let_init_value_reads, separate_let_init_same_bytes,
    tail_if,
};
use consts::{
    air_consts, bcon_names, block_const_names, const_bindings, guid_scope, item_name, same_abi,
};
pub use definite_init::{check_stmts_definite_init, first_unassigned_read};
use directives::{Directives, stale_allows, unsuppressible_note};
use draw_sites::{DrawSites, draw_sites};
use engine::{CLOSED_DIRECTIONS_WORD, data_flags, std_glob_fns};
pub use entry::{
    lint_v2_anim_loops, lint_v2_common_tail_hoists, lint_v2_common_tails, lint_v2_engine_fields,
    lint_v2_iter_anys, lint_v2_late_gated, lint_v2_match_chains, lint_v2_never_loops,
    lint_v2_no_byte_trials, lint_v2_positional_params, lint_v2_random_values, lint_v2_range_loops,
    lint_v2_raw_local_blocks, lint_v2_rel_values, lint_v2_source_for_lift, lint_v2_spellings,
    lint_v2_void_fns,
};
pub use entry::{lint_v2_ast_only, lint_v2_common_tail_candidates};
pub use entry::{
    lint_v2_behavioral_idioms, lint_v2_cursor_handles, lint_v2_cursor_targets,
    lint_v2_cursor_walks, lint_v2_explicit_contexts, lint_v2_narrow_contexts, lint_v2_paths,
    lint_v2_quarantine, lint_v2_sources, lint_v2_spawn_handles, lint_v2_temp_args,
    lint_v2_temp_bindings, pack_dir_of,
};
use fields::{
    DEFINITION_WORDS, ENGINE_ENUM_WORDS, HANDLE_WORDS, OBJECT_WORDS, SELF_FIELDS, SIM_FIELDS,
    SIM_GROUP_WORDS, SIM_WORDS, TypedField, global_enum, hex_guid, is_strict_enum_word, may_fold,
    one_or_two_tests, proposed_engine_name, reads_ident, runs_a_quiet_node,
};
use file_scope::{
    BodyScope, body_scope, cell_text_is, file_callables, file_callables_with, file_consts,
    file_enum_value_heads, file_enums, file_extern_mods, file_has_foreign_uses,
    file_inline_helpers, file_slot_names, file_states, file_std_rel_column, file_std_rel_try,
    file_sure_callables, foreign_template, resolve_imported_template_name,
};
pub use fixes::find_negated_comparison_edit;
use fixes::insert_imports_dedup;
pub use fixes::{
    apply_fix_plan, apply_fix_plan_raw, apply_verified_fixes, fix_v2_cursor_handles, fix_v2_input,
    fix_v2_inputs, select_non_overlapping_fixes,
};
use flow::{
    addr, ends_list, jumps_out_of_loop, jumps_to, nested_lists, raw_balanced, raw_defines_label,
    raw_guesses, raw_locals, raw_own_consts, raw_parse, spells_jump_to, stmt_leaves,
    stmt_names_temp, temp_mentions, temp_unread_until_written,
};
use layout::{
    PinSite, apply_fixes, brace_pairs, groups_built_whole, layout_pins, lift_fixes, pin_sites,
    wide_strings,
};
pub use manual_while::find_loop_head_while_edit;
pub use render::{diagnostics_to_json, render_diagnostic};
use sims_antics::v2::analysis::definite_init::REL_TRY_HELPERS;
pub use sims_antics::v2::analysis::engine::{std_engine_name, std_engine_value};
use sims_antics::v2::analysis::flow::jumps_out;
use sims_antics::v2::analysis::{air_text, ast_walk, definite_init, flow};
use symbols::{RetKind, Symbols, declares, fresh_word, option_temp, ret_kind, value_reads};
use syntax::{
    GuardJump, IfBounds, bcon_path_reads, comments, else_named, expr_start, group_close, group_end,
    guard_jump, has_comment, if_chain_end, is_flat_logic_cond, is_kw, is_simple_logic_leaf,
    member_type_names, skip_ws, split_args,
};
use trials::{
    GUID_NAME_RESERVED, LayoutTrial, Pending, Root, TestState, UnwrapTrial, pack_config,
    same_bytes, unwrap_proofs, unwrap_unproven_help, verified,
};

/// How serious a [`LintDiagnostic`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Warning,
    Error,
}

impl Severity {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

/// One exact UTF-8 byte-range replacement in a source file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

/// How safely a [`LintFix`] can be applied automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Applicability {
    /// Mechanical, verified or semantically equivalent rewrite safe for `--fix`.
    MachineApplicable,
    /// May change intent or require human review; not applied automatically by `--fix`.
    MaybeIncorrect,
}

impl Applicability {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MachineApplicable => "machine_applicable",
            Self::MaybeIncorrect => "maybe_incorrect",
        }
    }
}

/// Structured source edits attached to a [`LintDiagnostic`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintFix {
    pub edits: Vec<TextEdit>,
    /// `use ...;` lines required by these edits.
    pub imports: Vec<String>,
    pub applicability: Applicability,
}

/// Result of applying a batch of [`LintFix`] plans to a source string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedFixPlan {
    pub source: String,
    pub edits_applied: usize,
    pub imports_added: usize,
}

/// Maximum fixed-point passes executed by [`fix_v2_input`] and [`fix_v2_inputs`].
pub const MAX_FIX_PASSES: usize = 8;

/// Outcome of running bounded fixed-point automated lint fixes on one `.antics` v2 file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintFixOutcome {
    pub name: String,
    pub original_source: String,
    pub fixed_source: String,
    pub changed: bool,
    pub passes: usize,
    pub fixes_applied: usize,
    pub edits_applied: usize,
    pub imports_added: usize,
    pub fixes_skipped: usize,
    pub applied_rules: Vec<&'static str>,
}

/// One lint finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintDiagnostic {
    pub rule: &'static str,
    pub severity: Severity,
    pub file: String,
    /// 1-based line.
    pub line: usize,
    /// 1-based byte column.
    pub column: usize,
    pub message: String,
    /// What to do about it.
    pub help: Option<String>,
    /// Replacement source text, when the fix is mechanical.
    pub suggestion: Option<String>,
    pub note: Option<String>,
    /// Structured byte-range edits when the fix is mechanical.
    pub fix: Option<LintFix>,
}

/// A lint rule and its default severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LintRule {
    pub name: &'static str,
    pub severity: Severity,
    /// Whether `antics-lint: allow(...)` silences it.
    pub suppressible: bool,
    pub summary: &'static str,
}

const fn warn(name: &'static str, summary: &'static str) -> LintRule {
    LintRule {
        name,
        severity: Severity::Warning,
        suppressible: true,
        summary,
    }
}

pub const ENUM_WILDCARD_SINGLE_VARIANT: &str = "enum_wildcard_single_variant";
pub const ENUM_WILDCARD_ALL_COVERED: &str = "enum_wildcard_all_covered";
pub const DROPPED_BOOL_CALL: &str = "dropped_bool_call";
pub const UNBOUNDED_LOOP_WITHOUT_YIELD: &str = "unbounded_loop_without_yield";
pub const STACK_OBJ_CLOBBER_AFTER_SELF: &str = "stack_obj_clobber_after_self";
pub const UNUSED_DECL: &str = "unused_decl";
pub const DEAD_CODE: &str = "dead_code";
pub const UNCONDITIONAL_TRAP: &str = "unconditional_trap";
pub const FRAME_HEADROOM: &str = "frame_headroom";
/// `frame_headroom` reports a compiled tree with more nodes than this.
pub const FRAME_NODE_WARN: usize = 200;
/// `frame_headroom` reports a compiled tree with more locals than this.
pub const FRAME_LOCAL_WARN: u16 = 12;
pub const WHILE_TRUE: &str = "while_true";
pub const REDUNDANT_BOOL_RETURN: &str = "redundant_bool_return";
/// `if c { ..; return; } else { B }` instead of `if c { ..; return; } B` (v3.3 Wave 8B-1).
pub const REDUNDANT_ELSE: &str = "redundant_else";
pub const COLLAPSIBLE_IF_CHAIN: &str = "collapsible_if_chain";
pub const HOIST_COMMON_TAIL: &str = "hoist_common_tail";
pub const COLLAPSIBLE_ELSE_IF: &str = "collapsible_else_if";
pub const COLLAPSIBLE_GUARD_CHAIN: &str = "collapsible_guard_chain";
pub const COLLAPSIBLE_IF: &str = "collapsible_if";
/// `if a { if b { T } else { E } } else { E }` instead of `if a && b { T } else { E }` (v3.3 Wave 7E-2).
pub const COLLAPSIBLE_DUPLICATE_ELSE: &str = "collapsible_duplicate_else";
/// `if a { E } else if b { E }` instead of `if a || b { E }` (v3.3 Wave 7E-2).
pub const COLLAPSIBLE_SAME_ARMS: &str = "collapsible_same_arms";
/// The rules the lift's common-tail rounds propose: the shared tails, and the joins a hoist
/// leaves or a chain writes twice ([`lint_v2_common_tails`], [`lint_v2_common_tail_candidates`]).
const COMMON_TAIL_RULES: &[&str] = &[
    HOIST_COMMON_TAIL,
    COLLAPSIBLE_IF,
    COLLAPSIBLE_DUPLICATE_ELSE,
    COLLAPSIBLE_SAME_ARMS,
];
pub const MANUAL_RAW_HAS_BUILTIN: &str = "manual_raw_has_builtin";
pub const MAGIC_GUID_LITERAL: &str = "magic_guid_literal";
pub const NEGATED_COMPARISON: &str = "negated_comparison";
pub const MANUAL_WHILE: &str = "manual_while";
pub const NEVER_LOOP: &str = "never_loop";
pub const UNREAD_ANIM_EVENT: &str = "unread_anim_event";
pub const MANUAL_ANIM_LOOP: &str = "manual_anim_loop";
/// `for p in lot.sims() { if test { return true; } } false` instead of `lot.sims().any(|p| test)`.
pub const MANUAL_ANY: &str = "manual_any";
pub const PREFER_VOID_FN: &str = "prefer_void_fn";
pub const PREFER_POSITIONAL_PARAM: &str = "prefer_positional_param";
/// The lift's v3 explicit capability contexts (proposed only in the lift's own mode).
pub const EXPLICIT_CONTEXTS: &str = "explicit_contexts";
/// A context or receiver a lifted signature declares `&mut` that its body no longer needs
/// (proposed only in the lift's own mode, v3.3 Wave 7E-2).
pub const NARROW_CONTEXTS: &str = "narrow_contexts";
pub const NEEDLESS_MUT: &str = "needless_mut";
pub const PREFER_RANDOM_VALUE: &str = "prefer_random_value";
/// `Rel::..().get(&mut x)` / `try_get(&mut x)` where the value form names the read (v3.3 Wave 7C-2).
pub const PREFER_REL_VALUE: &str = "prefer_rel_value";
pub const MANUAL_RANGE_LOOP: &str = "manual_range_loop";
pub const UNKNOWN_LINT_RULE: &str = "unknown_lint_rule";
pub const UNINITIALIZED_LOCAL_READ: &str = "uninitialized_local_read";
pub const DIALOG_LOCAL_SLOT_MISMATCH: &str = "dialog_local_slot_mismatch";
pub const RAW_BARE_CALL_FALSE_EXIT: &str = "raw_bare_call_false_exit";
pub const MISSING_SIM_FRAME_ARGS: &str = "missing_sim_frame_args";
pub const SHADOWED_CONST: &str = "shadowed_const";
pub const DUPLICATE_STD_GLOBAL: &str = "duplicate_std_global";
pub const UNTYPED_ENGINE_FIELD: &str = "untyped_engine_field";
pub const RAW_SYNTAX: &str = "raw_syntax";
pub const OBJECT_TREE_ME_FIELD: &str = "object_tree_me_field";
pub const STALE_LINT_ALLOW: &str = "stale_lint_allow";
pub const UNREACHABLE_CODE: &str = "unreachable_code";
pub const UNTYPED_ENGINE_CONSTANT: &str = "untyped_engine_constant";
pub const PREFER_QUESTION_MARK: &str = "prefer_question_mark";
pub const PREFER_IF_LET: &str = "prefer_if_let";
pub const PREFER_METHOD_SYNTAX: &str = "prefer_method_syntax";
pub const PREFER_ANIMATE_SHORTHAND: &str = "prefer_animate_shorthand";
pub const PREFER_ROUTE_TO_SHORTHAND: &str = "prefer_route_to_shorthand";
pub const PREFER_SNAP_SHORTHAND: &str = "prefer_snap_shorthand";
pub const SEPARATE_LET_INIT: &str = "separate_let_init";
pub const NEEDLESS_RETURN: &str = "needless_return";
pub const IF_SAME_THEN_ELSE: &str = "if_same_then_else";
pub const ALWAYS_RETURNS_CONST: &str = "always_returns_const";
pub const NEEDLESS_IF: &str = "needless_if";
pub const CONSTANT_SLOT_PARAM: &str = "constant_slot_param";
pub const UNUSED_LABEL: &str = "unused_label";
pub const PREFER_STD_SIM: &str = "prefer_std_sim";
pub const PREFER_STD_TIME: &str = "prefer_std_time";
pub const PREFER_STD_RNG: &str = "prefer_std_rng";
pub const SHORT_SAME_EXIT_GUARD: &str = "short_same_exit_guard";
pub const PREFER_STD_REL: &str = "prefer_std_rel";
pub const DIRECT_TEMP_ACCESS: &str = "direct_temp_access";
pub const RAW_STACK_OBJ: &str = "raw_stack_obj";
pub const RAW_REGISTER: &str = "raw_register";
pub const UNUSED_UNSAFE: &str = "unused_unsafe";
pub const QUARANTINE_RAW_REGISTERS: &str = "quarantine_raw_registers";
pub const CURSOR_HANDLE: &str = "cursor_handle";
pub const CURSOR_WALK: &str = "cursor_walk";
pub const CURSOR_TARGET: &str = "cursor_target";
pub const TEMP_ARGS: &str = "temp_args";
pub const TEMP_BINDING: &str = "temp_binding";

/// The purity lints: each names a raw VM register the typed surface covers (`temp[N]`, the
/// `stack_obj` cursor) outside `raw { }`. Advisory for hand-written code, with no fix; the
/// lifter's spelling passes leave them out of their lint-count gates, so a lift that keeps an
/// original's temps or cursor moves is not held back by them.
pub const PURITY_RULES: &[&str] = &[DIRECT_TEMP_ACCESS, RAW_STACK_OBJ, RAW_REGISTER];

/// Whether `rule` is one of [`PURITY_RULES`].
#[must_use]
pub fn is_purity_rule(rule: &str) -> bool {
    PURITY_RULES.contains(&rule)
}

/// The rules a lift tracks but does not gate on: the [`PURITY_RULES`], and the advice that a
/// lift's own rewrites may bring out without making the source worse (a rewrite that drops a
/// `?` can leave a tree `always_returns_const`; an `if_same_then_else` the lift cannot prove
/// it may collapse stays).
#[must_use]
pub fn is_advisory_rule(rule: &str) -> bool {
    is_purity_rule(rule)
        || matches!(
            rule,
            ALWAYS_RETURNS_CONST | IF_SAME_THEN_ELSE | NEEDLESS_IF | CONSTANT_SLOT_PARAM
        )
}

/// The rules the lift's spelling passes write (`Model::lint_spellings`): the only rules whose
/// byte-checked proposals [`lint_v2_spellings`] tries, so a rule the lift writes elsewhere
/// (`prefer_if_let`, `collapsible_guard_chain`, `never_loop`, ...) spends none of its builds.
pub const LIFT_SPELLING_RULES: &[&str] = &[
    UNTYPED_ENGINE_CONSTANT,
    PREFER_METHOD_SYNTAX,
    PREFER_QUESTION_MARK,
    PREFER_ANIMATE_SHORTHAND,
    PREFER_ROUTE_TO_SHORTHAND,
    PREFER_SNAP_SHORTHAND,
    PREFER_STD_SIM,
    PREFER_STD_TIME,
    PREFER_STD_REL,
    SEPARATE_LET_INIT,
    NEEDLESS_RETURN,
    UNREAD_ANIM_EVENT,
];

/// Whether a finding of `rule` refuses a lift's rewrite that brings it out: every rule but the
/// advisory ones ([`is_advisory_rule`]), a `let`'s needless `mut` ([`NEEDLESS_MUT`]) and the
/// chain shapes the lift's common-tail rounds settle for whatever the rewrites leave
/// ([`HOIST_COMMON_TAIL`], [`REDUNDANT_ELSE`], [`COLLAPSIBLE_DUPLICATE_ELSE`],
/// [`COLLAPSIBLE_SAME_ARMS`]): a rewrite keeps a `mut` the compiler may need, and the pass
/// drops the ones it does not; a rewrite that turns a guard into a chain whose branches end
/// alike, repeat one another, or whose `then` block leaves, leaves them to the late rounds.
#[must_use]
pub fn gates_lift_rewrites(rule: &str) -> bool {
    !is_advisory_rule(rule)
        && ![
            NEEDLESS_MUT,
            HOIST_COMMON_TAIL,
            REDUNDANT_ELSE,
            COLLAPSIBLE_DUPLICATE_ELSE,
            COLLAPSIBLE_SAME_ARMS,
        ]
        .contains(&rule)
}

/// Every rule `lint` knows.
pub const LINT_RULES: &[LintRule] = &[
    warn(
        ENUM_WILDCARD_SINGLE_VARIANT,
        "`_` arm of an enum match that stands for exactly one variant",
    ),
    LintRule {
        name: ENUM_WILDCARD_ALL_COVERED,
        severity: Severity::Error,
        suppressible: false,
        summary: "`_` arm of an enum match after every variant is named",
    },
    warn(
        DROPPED_BOOL_CALL,
        "a `bool` / `Result` call used as a statement, its result dropped",
    ),
    warn(
        UNCONDITIONAL_TRAP,
        "an operation whose literal operands make it fault on every run: `random(0)`, `/ 0`, `% 0`, or a flag outside `0..=16`",
    ),
    warn(
        UNBOUNDED_LOOP_WITHOUT_YIELD,
        "`loop` with no exit and nothing that yields",
    ),
    warn(
        STACK_OBJ_CLOBBER_AFTER_SELF,
        "`self` in a Sim-context body after `stack_obj` was reassigned",
    ),
    warn(UNUSED_DECL, "unused local, state, constant or BCON entry"),
    warn(
        DEAD_CODE,
        "a private `#[bhav] fn` nothing in the file runs (no call, guard, variant or by-name run), with no interaction, functional or callback entry",
    ),
    warn(
        UNINITIALIZED_LOCAL_READ,
        "a read of a `let x: T;` local before it is definitely initialized",
    ),
    warn(
        SEPARATE_LET_INIT,
        "uninitialized `let x: T;` (or a run of them) immediately followed by its assignment (theirs, in order)",
    ),
    warn(
        NEEDLESS_RETURN,
        "a `return;` ending a void body, which ends there anyway",
    ),
    warn(
        IF_SAME_THEN_ELSE,
        "`if c { A } else { A }`: both branches are the same",
    ),
    warn(
        CONSTANT_SLOT_PARAM,
        "`Route::to_param(i)` / `Snap::to_param(i)` of an argument word that holds one constant there",
    ),
    warn(
        NEEDLESS_IF,
        "`if c {}` with a test that has no effect, no body and no `else`",
    ),
    warn(
        ALWAYS_RETURNS_CONST,
        "a `-> bool` function or tree that returns `true` on every exit (or `false` on every exit)",
    ),
    warn(
        FRAME_HEADROOM,
        "a compiled tree close to the node limit, or with many locals",
    ),
    warn(WHILE_TRUE, "`while true` instead of `loop`"),
    warn(
        REDUNDANT_BOOL_RETURN,
        "`if c { return true; } return false;` instead of `return c;`",
    ),
    warn(
        REDUNDANT_ELSE,
        "an `else` after a block that always leaves (`return`, `break`, `continue`, `panic!()`)",
    ),
    warn(
        COLLAPSIBLE_IF_CHAIN,
        "an `if`/`else if` chain testing one place against 3+ values",
    ),
    warn(
        COLLAPSIBLE_ELSE_IF,
        "an `else { .. }` holding only an `if`, instead of `else if`",
    ),
    warn(
        HOIST_COMMON_TAIL,
        "a tail `if` chain or `match` whose every branch ends in the same `return X;`",
    ),
    warn(
        COLLAPSIBLE_GUARD_CHAIN,
        "consecutive `if` guards with the same diverging body, instead of `||`",
    ),
    warn(
        COLLAPSIBLE_IF,
        "a nested `if` inside an `if` with no `else`, instead of `&&`",
    ),
    warn(
        COLLAPSIBLE_DUPLICATE_ELSE,
        "an `if` holding only an `if`, both ending in the same `else`, instead of `&&`",
    ),
    warn(
        COLLAPSIBLE_SAME_ARMS,
        "adjacent arms of an `if` chain with the same branch, instead of `||`",
    ),
    warn(
        MANUAL_RAW_HAS_BUILTIN,
        "a `raw { }` block that v2 can spell with a builtin",
    ),
    warn(
        MAGIC_GUID_LITERAL,
        "an inline 32-bit GUID literal in a body",
    ),
    warn(
        NEGATED_COMPARISON,
        "`!(a op b)` instead of the flipped comparison",
    ),
    warn(
        MANUAL_WHILE,
        "`loop { if c { break; } .. }` instead of `while !c { .. }`",
    ),
    warn(
        NEVER_LOOP,
        "a `while` (or `loop`) whose body always leaves it, instead of `if` (or the body)",
    ),
    warn(
        PREFER_POSITIONAL_PARAM,
        "`#[param(N)] let x: T;` at a tree's top instead of its positional parameter `x: T`",
    ),
    warn(
        EXPLICIT_CONTEXTS,
        "a tree or hook reaching a context (its runner, the lot, world, neighborhood or advertisement) its signature leaves ambient (the lift's rewrite of its internal forms; never reported by `lint`)",
    ),
    warn(
        NARROW_CONTEXTS,
        "a lifted signature's `&mut self` or `&mut` context its body no longer needs (the lift's last narrowing; never reported by `lint`)",
    ),
    warn(
        PREFER_VOID_FN,
        "a private `-> bool` tree that returns `true` on every exit, called only as a statement, instead of a void `fn`",
    ),
    warn(
        MANUAL_ANIM_LOOP,
        "`let ev: i16; while !Anim::..step(&mut ev) { .. }` instead of `for event in Anim::.. { .. }`",
    ),
    warn(
        MANUAL_ANY,
        "`for p in ITER { if test { return true; } } false` instead of `ITER.any(|p| test)`",
    ),
    warn(
        UNREAD_ANIM_EVENT,
        "`let ev: i16;` only an `Anim` writes events to, instead of `.ignore_events()`",
    ),
    warn(
        NEEDLESS_MUT,
        "a `let mut` whose binding is never written after it holds a value",
    ),
    warn(
        PREFER_RANDOM_VALUE,
        "`random(&mut place, n);` instead of `place = random(n);`",
    ),
    warn(
        PREFER_REL_VALUE,
        "`Rel::..().get(&mut x)` / `let x: i16;` and `try_get(&mut x)` instead of the value forms `x = Rel::..().get()`, `let Some(x) = Rel::..().try_get() else { .. }`, `if let Some(x) = ..`",
    ),
    warn(
        MANUAL_RANGE_LOOP,
        "a counter that only counts `i = K; loop { ..; if !inc_lt(&mut i, N) { break; } }` instead of `for i in K..N { .. }`",
    ),
    warn(
        DIALOG_LOCAL_SLOT_MISMATCH,
        "a `$Local:N` / `$TimeLocal:N` string token whose slot holds no `let` of the tree",
    ),
    warn(
        RAW_BARE_CALL_FALSE_EXIT,
        "a `raw { }` block ending in a bare `call N(...);`, whose false edge exits the tree",
    ),
    warn(
        MISSING_SIM_FRAME_ARGS,
        "a `(sim: Sim)` tree whose `raw { }` reads `param[n]` beyond its argument words",
    ),
    warn(
        SHADOWED_CONST,
        "a block `const`, `const` parameter or object `const` named like an outer constant",
    ),
    warn(
        DUPLICATE_STD_GLOBAL,
        "an `extern mod` function `std::globals` declares with the same ID and ABI",
    ),
    warn(
        UNTYPED_ENGINE_FIELD,
        "`global[N]`, or a `data` / `person` / `motive` / `slot` cell of `self`, a Sim or a handle, that has a typed name (`sim.skill.cooking`)",
    ),
    warn(
        UNTYPED_ENGINE_CONSTANT,
        "a number standing for a named `std::flags` bit or `std::engine` value",
    ),
    warn(
        PREFER_QUESTION_MARK,
        "`if !f(..) { panic!(); }` on a `Result` call instead of `f(..)?;`",
    ),
    warn(
        PREFER_IF_LET,
        "`if f(..) { .. temp[N] .. }` or `if !f(..) { return ..; } .. temp[N] ..` on an `Option` call instead of `if let Some(v) = f(..)` / `let Some(v) = f(..) else { .. };`",
    ),
    warn(
        PREFER_METHOD_SYNTAX,
        "a builtin call whose target has a method form (`x.play_sound(s)`), or a flag operator on a typed flag word (`x.flags.set(F)`)",
    ),
    warn(
        PREFER_ANIMATE_SHORTHAND,
        "`Anim::new(clip).play()` with no modifiers can use the `animate(clip)` prelude shorthand",
    ),
    warn(
        PREFER_ROUTE_TO_SHORTHAND,
        "`Route::to(slot).run()` with no modifiers can use the `route_to(slot)` prelude shorthand",
    ),
    warn(
        PREFER_STD_SIM,
        "a person-word comparison a `std::sim` predicate names (`h.age < 18` is `is_child(h)`)",
    ),
    warn(
        PREFER_STD_TIME,
        "a `world.time_of_day` comparison a `std::time` predicate names (`== 2` is `is_night()`)",
    ),
    warn(
        PREFER_STD_RNG,
        "a draw into a local only the next test reads (`random(&mut r, n); if r == 0`) is `std::rng::one_in(n)`; offered to behavioral lifts only",
    ),
    warn(
        SHORT_SAME_EXIT_GUARD,
        "a guard returning the value a `-> bool` body's tail returns, before a short body (`if c { return V; } A V` is `if !c { A } V`); offered to behavioral lifts only",
    ),
    warn(
        PREFER_STD_REL,
        "a relationship read `std::rel` names (`Rel::to_me().try_get(&mut v)` is `try_daily_to_me(&mut v)`)",
    ),
    warn(
        DIRECT_TEMP_ACCESS,
        "`temp[N]` read or written outside `raw { }`, where a typed `let` local, a `&mut` out-parameter or an explicit `raw { }` block says what the word holds",
    ),
    warn(
        RAW_STACK_OBJ,
        "the `stack_obj` cursor read or written outside `raw { }`, where a typed handle (`Object` / `Sim`, `if let Some(h)`, `for h in ..`) or a `std` helper names the object",
    ),
    warn(
        RAW_REGISTER,
        "a `local[N]` / `param[N]` frame word, a `.person[N]` / `.data[N]` index or a `#[pad4]` byte named outside `unsafe { }`, where a typed local, parameter or field says what the word holds",
    ),
    warn(
        QUARANTINE_RAW_REGISTERS,
        "the behavioral lift's runs of statements naming a raw register, inside `unsafe { }`; proposed by the lift alone",
    ),
    warn(
        CURSOR_HANDLE,
        "the behavioral lift's runs of statements reading the object a `stack_obj = ..;` put in the cursor, written with a cursor handle (`let obj: Object = ..;`); proposed by the lift alone",
    ),
    warn(
        CURSOR_WALK,
        "the lift's `SetToNext` step loops walking the cursor (`stack_obj = 0; while SetToNext::X(..).step() { .. }`), written as the walk `for obj in SetToNext::X(..) { .. }`; proposed by the lift alone",
    ),
    warn(
        CURSOR_TARGET,
        "the lift's moves of the cursor (`stack_obj = o;`) right before a primitive acting on the cursor's object, written as that primitive's `.on(o)`; proposed by the lift alone",
    ),
    warn(
        TEMP_ARGS,
        "the lift's runs of `temp[0] = v0; ..` right before a call taking its arguments in the temps (`f(temps)`, an argless tree or library call), written as the call's `temps(v0, ..)`: the lift's intermediate form, which its last pass writes as the typed call or `call_with_temps!`; proposed by the lift alone, under its guard",
    ),
    warn(
        TEMP_BINDING,
        "the lift's stores `temp[k] = v;` whose register later statements read, written as a `#[temp(k)] let` those reads name (and its intermediate `f(temps)` as `f(temps(word_0, ..))`); proposed by the lift alone, under its guard",
    ),
    warn(
        UNUSED_UNSAFE,
        "an `unsafe { }` block that names no raw register (or sits inside another one)",
    ),
    warn(
        PREFER_SNAP_SHORTHAND,
        "`Snap::to(slot).run()` with no modifiers can use the `snap(slot)` prelude shorthand",
    ),
    LintRule {
        name: RAW_SYNTAX,
        severity: Severity::Error,
        suppressible: false,
        summary: "a `raw { }` body that is not valid `.air`",
    },
    LintRule {
        name: OBJECT_TREE_ME_FIELD,
        severity: Severity::Error,
        suppressible: false,
        summary: "`me.<field>` in an object's own tree, where `me` is the object and has no fields",
    },
    warn(
        UNREACHABLE_CODE,
        "a statement after a `return`, `break`, `continue` or an `if` / `match` whose every branch leaves",
    ),
    warn(
        UNUSED_LABEL,
        "a loop or block label that no `break` / `continue` names",
    ),
    warn(
        UNKNOWN_LINT_RULE,
        "an `antics-lint: allow(...)` directive naming no rule",
    ),
    warn(
        STALE_LINT_ALLOW,
        "an `antics-lint: allow(...)` directive that suppresses nothing",
    ),
];

/// Whether `e` or an expression nested in it satisfies `pred` ([`walk_expr`]'s nodes; every
/// node is visited).
fn expr_any(e: &V2Expr, pred: &mut dyn FnMut(&V2Expr) -> bool) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| found |= pred(x));
    found
}

fn rule(name: &str) -> Option<&'static LintRule> {
    LINT_RULES.iter().find(|r| r.name == name)
}

/// One file to lint.
#[derive(Debug, Clone, Default)]
pub struct LintInput {
    /// Name shown in diagnostics.
    pub name: String,
    pub source: String,
    /// Path on disk, used with `pack_dir` to compile the file for `frame_headroom`.
    pub path: Option<PathBuf>,
    /// The pack the file belongs to (a directory holding `pack.toml`).
    pub pack_dir: Option<PathBuf>,
}

/// Lints one self-contained source file.
pub fn lint_v2_source(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_v2_sources(&[LintInput {
        name: filename.to_owned(),
        source: source.to_owned(),
        path: None,
        pack_dir: None,
    }])
}

// ---------------------------------------------------------------------------------------
// Per-file rules
// ---------------------------------------------------------------------------------------

struct FileLinter<'a> {
    file: &'a str,
    /// The names a call may run an inline helper by (the file's own plain `fn`s and what it
    /// imports by name from non-`std` modules); `None` when a glob of a non-`std` module may
    /// bring any name ([`file_inline_helpers`]).
    inline_helpers: Option<BTreeSet<String>>,
    /// The file's `extern mod` names: a call through one runs a tree in its own frame.
    extern_mods: BTreeSet<String>,
    /// Whether the file imports from a non-`std` module ([`file_has_foreign_uses`]).
    foreign_uses: bool,
    /// The routing slot names the file declares ([`file_slot_names`]).
    slot_names: BTreeSet<String>,
    lines: Vec<&'a str>,
    symbols: &'a Symbols,
    /// The bare names a call in this file may resolve to a user function or tree by (see
    /// [`file_callables`]); `None` when a glob import may bring in any name.
    callables: Option<BTreeSet<String>>,
    /// [`Self::callables`] without the imports: the file's own functions and trees and its
    /// templates' members, which take a bare call before any import (`None` when unknown).
    own_callables: Option<BTreeSet<String>>,
    /// The bare names a call in this file surely resolves to a user function or tree by:
    /// the file's own functions and trees, and the names it imports by name.
    sure_callables: BTreeSet<String>,
    /// The [`REL_TRY_HELPERS`] the file's imports bring from `std::rel` under their own name
    /// ([`file_std_rel_try`]); [`Self::std_rel_sure`] judges them against a body's scope.
    std_rel_try: BTreeSet<String>,
    /// Whether `RelColumn` surely is `std::engine`'s ([`file_std_rel_column`]).
    std_rel_column: bool,
    /// Enums this file can name (see `file_enums`).
    enums: BTreeMap<String, Option<Vec<String>>>,
    /// The enums a path value surely names in every body ([`file_enum_value_heads`]).
    enum_value_heads: BTreeSet<String>,
    /// The file's object states by name, with their type (`None` when two disagree).
    states: BTreeMap<String, Option<StateType>>,
    /// What the linted object's body declares, with its template's (`None` outside an
    /// object, or when the template is in another file).
    body_scope: Option<BodyScope>,
    /// The lowered `.air` frames of each object the file expands to, by object name
    /// (`None` when the file does not expand on its own).
    frames: Option<BTreeMap<String, Vec<AirFrame>>>,
    /// Compiler-resolved owning-object `self.attr[idx]` / object-tree `me.attr[idx]` slot
    /// numbers for each expanded object in this file, by object name.
    self_attr_indices: BTreeMap<String, BTreeSet<i64>>,
    /// The `!(a op b)` tests lowering found quiet, by `(line, column, comparison)`
    /// (`ExpandedV2Object::quiet_negations`): empty when the file is not lowered.
    quiet_negations: BTreeSet<(usize, usize, String)>,
    /// Each tree's and hook's capability contexts as lowering found them
    /// (`ExpandedV2Object::context_needs`), for the lift-only `explicit_contexts` rewrite:
    /// empty when the file is not lowered.
    context_needs: Vec<sims_antics::v2::lower::capabilities::ContextNeed>,
    /// The lift's quarantine mode (`LintMode::Quarantine`): the only one that
    /// proposes `quarantine_raw_registers`.
    quarantine: bool,
    /// The lift's cursor-handle mode (`LintMode::CursorHandles`): the only one that proposes
    /// `cursor_handle`.
    cursor_handles: bool,
    /// The strict lift's spawn-handle mode (`LintMode::SpawnHandles`): `cursor_handle`
    /// proposes only the fold of a spawn's guard into its `Some(o)` pattern.
    spawn_handles_only: bool,
    /// The lift's cursor-walk mode (`LintMode::CursorWalks`): the only one that proposes
    /// `cursor_walk`.
    cursor_walks: bool,
    /// The lift's context-narrowing mode (`LintMode::NarrowContexts`): the only one that
    /// proposes `narrow_contexts`.
    narrow_contexts: bool,
    /// Whether `hoist_common_tail` may invert a test whose `then` is the shared tail. Off in
    /// the lift's early hoist mode (`LintMode::CommonTailHoists`): an inversion there runs
    /// before the passes that bind temps and write `first()` finds, and can cost them their
    /// sites, so inversions wait for the final common-tail rounds.
    invert_tails: bool,
    /// Whether `collapsible_if` joins a level whose test is a `||` group, parenthesized
    /// (`if a { if b || c { .. } }` is `if a && (b || c) { .. }`, v3.3 Wave 7H-3). Off in the
    /// lift's early hoist mode (`LintMode::CommonTailHoists`), whose joins run before the
    /// passes that bind temps and write `first()` finds, and in the behavioral candidates
    /// (`LintMode::CommonTailCandidates`): a mixed join is kept only where it builds the
    /// same bytes, so it never adds the scratch local a mixed test falls back to.
    mixed_ifs: bool,
    /// The lift's cursor-target mode (`LintMode::CursorTargets`): the only one that proposes
    /// `cursor_target`.
    cursor_targets: bool,
    /// The lift's staged-arguments mode (`LintMode::TempArgs`): the only one that proposes
    /// `temp_args`.
    temp_args: bool,
    /// The lift's temp-binding mode (`LintMode::TempBindings`): the only one that proposes
    /// `temp_binding`.
    temp_bindings: bool,
    /// The object being linted.
    object: Option<String>,
    /// The template it is built `from`, if any.
    object_template: Option<String>,
    /// The `const NAME: i16|bool [= ...];` parameter names of the template the object extends,
    /// or `None` when the object extends a foreign template not present in this lint run.
    object_template_params: Option<BTreeSet<String>>,
    /// The inherited template's `state` declarations `(name, explicit_slot)` in declaration order,
    /// or `None` when the object extends a foreign template not present in this lint run.
    object_template_states: Option<Vec<(String, Option<u16>)>>,
    /// Whether the object may link a semi-global library (`semi_global: "..";`): it or a
    /// same-file template it extends does, or it extends a template of another module, whose
    /// link this file cannot see. That library's trees run as the object and read its private
    /// BCON tables by number (tables 0 to 63 of a constant operand are the running object's
    /// own), so an entry no tree of this file names may still be read.
    object_semi_global: bool,
    /// Same-file inherited template's `impl Object` hooks, by kind (for composed lifecycle pin sites).
    template_lifecycle_hooks: BTreeMap<
        sims_antics::v2::ast::LifecycleKind,
        (Span, Option<sims_antics::v2::ast::TreeFrame>),
    >,
    /// Whether that template is declared outside the object's file ([`foreign_template`]).
    foreign_template: bool,
    /// The linted object's `#[strings]` tables by const name: name -> (table_id, entries).
    string_tables_by_name: BTreeMap<String, (u16, Vec<String>)>,
    /// Its dialog strings (`STR#` 301), in order: a dialog's numeric string is 1-based.
    dialog_strings: Vec<String>,
    /// Its `strings` tables by ID, each entry's text in order.
    tables: BTreeMap<i64, Vec<String>>,
    /// The tree being linted.
    tree: Option<TreeCx>,
    /// Locals holding this object's own handle (`let saved = stack_obj;` before any
    /// reassignment), in the Sim-context body `clobber_walk` is in.
    self_handles: BTreeSet<String>,
    /// The `on_drop` closures pending where `clobber_walk` is, outermost first.
    clobber_cleanups: Vec<control::PendingCleanup>,
    /// The body being linted is one a Sim runs (`self` follows `stack_obj`).
    sim_body: bool,
    /// Where the body being linted names a `#[temp(k)]` binding in its range, by line and
    /// column, with `k`: each is `temp[k]` itself.
    temp_places: BTreeMap<(usize, usize), u8>,
    /// The body being linted holds a guard (`try_lock`, `on_drop`).
    body_has_glue: bool,
    /// The `if` ending a void body, whose twin `return;` branches collapse to nothing
    /// ([`Self::if_same_then_else`]): a `return;` there would be a `needless_return`.
    void_tail: Option<Span>,
    /// How many guard or `animate` blocks the list being linted is in:
    /// a `return` there lowers through the block's own exit.
    in_block: usize,
    /// How many guard scopes (`on_drop`, `try_lock`) the list being linted is in: no
    /// statement is hoisted out of a chain there ([`Self::hoist_common_tail`]).
    in_guard: usize,
    /// How many `unsafe { }` blocks the list being linted is in: the purity rules are quiet
    /// there.
    in_unsafe: usize,
    /// How many `cancel_on_abort` loops the list being linted is in: `single_pass_loop_ok` is
    /// false there, so `||` guards lower through `__cond`.
    in_cancel_loop: usize,
    /// The bodies of the `while` / `loop`s being linted with a guard `never_loop` would write
    /// negated as `!(T)` (`if a == b { break; }`): `redundant_else` leaves the `else` ending
    /// such a body, whose drop would end the loop's only round there (v3.3 Wave 8B-1).
    negating_loops: Vec<*const V2Stmt>,
    /// The file's `const` names (top level and object members).
    consts: BTreeSet<String>,
    /// Where each `raw { }` body starts in the source ([`Directives::raw_bodies`]).
    raw_bodies: BTreeMap<(usize, usize), usize>,
    /// Where each `raw { }` block ends ([`Directives::raw_ends`]).
    raw_ends: BTreeMap<(usize, usize), usize>,
    /// Per `#[bhav] fn` (its `fn` keyword) and lifecycle tree (its keyword), where
    /// `keep_layout` goes in its header ([`pin_sites`]).
    pin_sites: BTreeMap<(usize, usize), PinSite>,
    /// The `keep_layout` edit of the tree being linted (a `#[bhav] fn` or a lifecycle tree),
    /// when it has no pin yet, and the help's advice for it.
    layout_pin: Option<(TextEdit, String)>,
    /// The `manual_raw_has_builtin` findings whose native form is built with and without
    /// `keep_layout` ([`layout_pins`]).
    layout_trials: Vec<LayoutTrial>,
    /// `unused_label` blocks whose unwrapping is built once the file is.
    unwrap_trials: Vec<UnwrapTrial>,
    /// The (line, column) of each block in `unwrap_trials`, or met and not tried.
    unwrap_tried: BTreeSet<(usize, usize)>,
    /// The token index of each `}` by the index of its `{`.
    brace_pairs: BTreeMap<usize, usize>,
    expr_syntax: &'a sims_antics::v2::parser::ExprSyntax,
    /// The byte offset each source line starts at.
    line_starts: Vec<usize>,
    /// The names that are the running Sim in the body being linted: its Sim binding, and
    /// `me` where the frame's `me` is the Sim (an interaction, a functional, a tree with a
    /// Sim parameter or `context = inherit`).
    sims: Vec<String>,
    /// The body's own Sim bindings (its Sim parameters or `|sim|` names), which shadow a
    /// builtin name such as `param` or `me` like any other binding.
    sim_bindings: BTreeSet<String>,
    /// The body being linted is an object's own tree (no Sim parameter, not `context =
    /// inherit`), where `me` is the object itself.
    object_me: bool,
    /// The body being linted is an object's own tree, whether or not `me` names a BCON
    /// table (`object_me` without that condition): `self.` cells are the object's.
    object_tree: bool,
    /// A file of the set names a BCON table `me`, so `me.x` may read it.
    me_bcon: bool,
    /// The names the body being linted binds itself (`let`s, `for` bindings, non-Sim
    /// parameters): such a `me`, `self` or Sim name is not the frame's.
    bound: BTreeSet<String>,
    /// Those of `bound` that are `for o in lot.objects()` handles here: an untyped object
    /// whose flag words lowering names as engine words, as on `stack_obj`.
    loop_handles: BTreeSet<String>,
    /// The names the body's `raw` blocks declare as `.air` locals (`let` / `local`), which
    /// every raw block of the tree shares.
    raw_declared: BTreeSet<String>,
    /// A `raw` block of the body has an explicit edge (`->`), which may jump to any later
    /// statement (a label, or a node by number).
    raw_edges: bool,
    /// The body's `raw` blocks (span, code), in order, checked together when it ends.
    raw_blocks: Vec<(Span, sims_antics::v2::ast::RawCode)>,
    /// Addresses of the expressions the statement being linted writes (an assignment's
    /// target, a `&mut` operand, a builtin's out argument).
    written: BTreeSet<usize>,
    /// Address of the value the statement being linted assigns as a whole.
    assigned: Option<usize>,
    /// The constants a `raw` block of the object being linted may name, as lowering
    /// declares them for it (`NAME` or `TABLE.entry` -> `.air` value).
    air_consts: BTreeMap<String, String>,
    /// The file's source.
    source: &'a str,
    /// Its tokens (comments are not tokens; a `raw { }` body is one).
    tokens: &'a [sims_antics::v2::lexer::Token],
    /// The names [`FileLinter::only_called`] accepts, found in one pass over [`Self::tokens`]
    /// when it is first asked.
    only_called: std::cell::OnceCell<BTreeSet<&'a str>>,
    /// Whether some `else` in the file is a name, not the keyword (see [`else_named`]).
    else_named: bool,
    /// Its `use` declarations.
    uses: &'a [sims_antics::v2::ast::UseDecl],
    /// The names of its top-level items.
    item_names: BTreeSet<String>,
    /// It imports `std::globals` (`globals::f` calls a `std::globals` tree).
    std_globals: bool,
    /// Findings that stand only if their rewrite builds the same bytes ([`verified`]).
    pending: Vec<Pending>,
    /// What is proposed now is secondary (see [`Pending::secondary`]).
    secondary: bool,
    /// The statement being linted.
    stmt: Option<Span>,
    /// Whether that statement binds names (see [`Pending::flows`]).
    stmt_flows: bool,
    /// How many bodies have been linted: the current body's number.
    body: usize,
    /// The code being linted is not built as itself: a plain (inlined) `fn`, which other
    /// files may inline too, or a template's member, built only into the objects that
    /// extend it. Its rewrites could not be checked, so none is proposed.
    unbuilt: bool,
    /// The code being linted is a template's member: a bare call in it may resolve to a
    /// member of an object in another file that extends the template.
    in_template: bool,
    /// Every name a `const` binds anywhere in the file (file, member, block and `const`
    /// parameters). Parsing substitutes a block constant for its name, so a spelling rooted
    /// at one would read the constant.
    const_names: BTreeSet<String>,
    /// The names a block `const` or a `const` parameter binds
    /// anywhere in the file: in its scope such a name is not the file's or object's constant.
    block_const_names: BTreeSet<String>,
    /// The file and object constants the body being linted sees by name, with their values
    /// ([`guid_scope`]).
    guid_scope: BTreeMap<String, i64>,
    /// Per line, each string literal's column and how many more bytes than characters it
    /// holds: the lexer counts a string's characters, everything else by bytes.
    wide: BTreeMap<usize, Vec<(usize, usize)>>,
    diags: Vec<LintDiagnostic>,
    /// Rewrites only a behavioral lift may apply ([`lint_v2_behavioral_idioms`]): they build
    /// different bytes, so `lint` never reports them.
    behavioral: Vec<LintDiagnostic>,
    /// In the body being linted, where each local a draw may fill is named ([`draw_sites()`]).
    draw_sites: DrawSites,
    /// The body has a `raw { }` block, which may name a local [`Self::draw_sites`] does not
    /// place.
    draw_opaque: bool,
}

/// One lowered `.air` tree's frame.
#[derive(Debug, Clone)]
struct AirFrame {
    id: u16,
    label: String,
    /// What each local slot holds: `local[N]` for a raw slot, else the `.air` name.
    slots: Vec<String>,
    /// Slots `raw` blocks address by number (`0..raw_slots`).
    raw_slots: usize,
    /// Its argument count, from the `(args: N, ..)` header.
    args: Option<usize>,
}

/// The tree a body belongs to, for the rules that read its compiled frame.
struct TreeCx {
    /// Its `.air` frame (`None` when the file does not expand, or the tree is not found).
    frame: Option<AirFrame>,
    /// `$Local:N` / `$TimeLocal:N` slots its strings read: slot -> (span of the string's
    /// use, the token, where the string comes from).
    tokens: BTreeMap<usize, Vec<(Span, String, String)>>,
    /// Names of the `let`s its body declares.
    lets: BTreeSet<String>,
    /// It shows strings by number from a table this file does not declare (a dialog's
    /// `STR#` 301 entry past the file's own, an `action_label` of another table): their
    /// `$Local:N` tokens are unknown, so any of its locals may be read by one.
    unknown_strings: bool,
}

/// What kind of body a statement list is.
#[derive(Clone, Copy)]
struct BodyCx {
    /// A Sim acts on this object: `self` follows `stack_obj`.
    sim: bool,
}

/// A private `#[bhav] fn` tree that returns `true` on every exit ([`const_bool_exits`]),
/// with the edits that make it a void `fn`.
#[derive(Debug, Clone)]
pub struct VoidHelperCandidate {
    /// Its pinned tree ID.
    pub id: u16,
    /// Its name in its `fn` line.
    pub at: Span,
    /// Its name.
    pub(crate) name: String,
    /// Its own edits (no `-> bool`; `return true;` is `return;`, or goes where it ends the
    /// body) and its calls' (`f(..)?;` and `let _ = f(..);` are `f(..);`).
    pub edits: Vec<TextEdit>,
    /// How many of the calls are `f(..)?;`: dropping a `?` changes the caller's bytes.
    pub tries: usize,
    /// How many calls the file makes to it.
    pub calls: usize,
}

/// The functions `std::globals` declares.
fn std_globals() -> &'static [ExternFnDecl] {
    static STD: std::sync::OnceLock<Vec<ExternFnDecl>> = std::sync::OnceLock::new();
    STD.get_or_init(|| {
        parse_v2_file(include_str!("../../sims-antics/src/v2/std/globals.antics"))
            .map(|f| {
                f.items
                    .into_iter()
                    .filter_map(|i| match i {
                        V2Item::ExternMod(m) => Some(m.fns),
                        _ => None,
                    })
                    .flatten()
                    .collect()
            })
            .unwrap_or_default()
    })
}
