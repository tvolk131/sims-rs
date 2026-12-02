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

use crate::error::{Error, Result, Span};
use crate::v2::ast::{
    CallArg, ExternFnDecl, FnDecl, ForEachIter, GuardBody, GuardDecl, MatchPattern, ObjectDecl,
    ObjectMember, ReturnAbi, StateType, TreeFrame, V2AssignOp, V2BinOp, V2Expr, V2File, V2Item,
    V2Stmt, V2Type, V2UnaryOp,
};
use crate::v2::lexer::{TokenKind, tokenize};
use crate::v2::parser::parse_v2_file;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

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
pub const FRAME_HEADROOM: &str = "frame_headroom";
/// `frame_headroom` reports a compiled tree with more nodes than this.
pub(crate) const FRAME_NODE_WARN: usize = 200;
/// `frame_headroom` reports a compiled tree with more locals than this.
pub(crate) const FRAME_LOCAL_WARN: u16 = 12;
pub const WHILE_TRUE: &str = "while_true";
pub const REDUNDANT_BOOL_RETURN: &str = "redundant_bool_return";
pub const COLLAPSIBLE_IF_CHAIN: &str = "collapsible_if_chain";
pub const COLLAPSIBLE_ELSE_IF: &str = "collapsible_else_if";
pub const COLLAPSIBLE_GUARD_CHAIN: &str = "collapsible_guard_chain";
pub const COLLAPSIBLE_IF: &str = "collapsible_if";
pub const MANUAL_RAW_HAS_BUILTIN: &str = "manual_raw_has_builtin";
pub const MAGIC_GUID_LITERAL: &str = "magic_guid_literal";
pub const NEGATED_COMPARISON: &str = "negated_comparison";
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
pub const PREFER_STD_REL: &str = "prefer_std_rel";
pub const DIRECT_TEMP_ACCESS: &str = "direct_temp_access";
pub const RAW_STACK_OBJ: &str = "raw_stack_obj";

/// `std::rel`'s non-creating reads. Each is one `Rel::...try_get(&mut *value)` chain, so a
/// call that surely names the `std` helper (the definite-init check's `user` callback says it
/// is not a user function) writes its `&mut` argument only when it returns true, and never
/// reads it.
pub(crate) const REL_TRY_HELPERS: [&str; 4] = [
    "try_daily",
    "try_lifetime",
    "try_daily_to_me",
    "try_lifetime_to_me",
];

/// Whether a bare call to `name`, resolved to `decl` in `module` (`local`: a function an
/// object declares), is `std::rel`'s own [`REL_TRY_HELPERS`] one under its own name.
/// - **Name:** An alias (`use std::rel::try_lifetime as try_daily`) is not: the definite-init
///   check tells the helpers apart by the name at the call, so an aliased one is an ordinary
///   call there.
/// - **Body:** The module's name alone does not make it the built-in one (a pack's resolver
///   may supply a module of that name), so `decl` must be the built-in declaration itself,
///   whose body is the one `try_get` chain the out semantics rest on.
pub(crate) fn is_std_rel_try(module: &str, decl: &FnDecl, name: &str, local: bool) -> bool {
    !local
        && module == "std::rel"
        && decl.name == name
        && REL_TRY_HELPERS.contains(&name)
        && builtin_rel_try().iter().any(|builtin| builtin == decl)
}

/// The built-in `std::rel` declarations of the [`REL_TRY_HELPERS`], as the resolver parses them.
fn builtin_rel_try() -> &'static [FnDecl] {
    static FNS: std::sync::OnceLock<Vec<FnDecl>> = std::sync::OnceLock::new();
    FNS.get_or_init(|| {
        crate::v2::parser::parse_v2_std_file(include_str!("std/rel.antics"))
            .map(|f| {
                f.items
                    .into_iter()
                    .filter_map(|i| match i {
                        V2Item::Fn(f) if REL_TRY_HELPERS.contains(&f.name.as_str()) => Some(f),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// The purity lints: each names a raw VM register the typed surface covers (`temp[N]`, the
/// `stack_obj` cursor) outside `raw { }`. Advisory for hand-written code, with no fix; the
/// lifter's spelling passes leave them out of their lint-count gates, so a lift that keeps an
/// original's temps or cursor moves is not held back by them.
pub const PURITY_RULES: &[&str] = &[DIRECT_TEMP_ACCESS, RAW_STACK_OBJ];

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
        UNBOUNDED_LOOP_WITHOUT_YIELD,
        "`loop` with no exit and nothing that yields",
    ),
    warn(
        STACK_OBJ_CLOBBER_AFTER_SELF,
        "`self` in a Sim-context body after `stack_obj` was reassigned",
    ),
    warn(UNUSED_DECL, "unused local, state, constant or BCON entry"),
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
        COLLAPSIBLE_IF_CHAIN,
        "an `if`/`else if` chain testing one place against 3+ values",
    ),
    warn(
        COLLAPSIBLE_ELSE_IF,
        "an `else { .. }` holding only an `if`, instead of `else if`",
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
        "a draw into a local only the next test reads (`random(&mut r, n)?; if r == 0`) is `std::rng::one_in(n)`; offered to behavioral lifts only",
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

/// Controls which byte-checked proof stages [`lint_v2_sources_inner`] runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LintMode {
    /// All lint rules and all byte-checked proof stages.
    Full,
    /// Only `UNTYPED_ENGINE_FIELD` byte proofs (isolated `field_budget`/`joint_budget`).
    EngineFieldsOnly,
    /// Only non-`UNTYPED_ENGINE_FIELD` `verified` byte proofs (isolated `TRIAL_BUDGET`),
    /// skipping `unwrap_proofs`, `layout_pins`, and `UNTYPED_ENGINE_FIELD`.
    SpellingsOnly,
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
}

/// Runs only the `untyped_engine_field` verification path of [`lint_v2_source`] on one file,
/// avoiding unrelated `same_bytes` proof compiles (`untyped_engine_constant`, `prefer_method_syntax`,
/// `prefer_question_mark`, `unused_label`, `redundant_keep_layout`) that `engine_field_fixes`
/// discards. Produces the exact same `UNTYPED_ENGINE_FIELD` diagnostics because their proof groups
/// and budget in [`verified`] are isolated from every other rule.
pub(crate) fn lint_v2_engine_fields(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_v2_sources_inner(
        &[LintInput {
            name: filename.to_owned(),
            source: source.to_owned(),
            path: None,
            pack_dir: None,
        }],
        LintMode::EngineFieldsOnly,
    )
}

/// Runs only the non-`UNTYPED_ENGINE_FIELD` `verified` proof path of [`lint_v2_source`] on one
/// file, producing the exact same `UNTYPED_ENGINE_CONSTANT`, `PREFER_METHOD_SYNTAX`, and
/// `PREFER_QUESTION_MARK` suggestions while skipping unrelated `unwrap_proofs`, `layout_pins`,
/// and `UNTYPED_ENGINE_FIELD` byte checks.
pub(crate) fn lint_v2_spellings(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_v2_sources_inner(
        &[LintInput {
            name: filename.to_owned(),
            source: source.to_owned(),
            path: None,
            pack_dir: None,
        }],
        LintMode::SpellingsOnly,
    )
}

/// Runs [`lint_v2_source`] without byte-checked `same_bytes` proof trials (used by lifter passes
/// that only inspect non-byte-checked rules such as `FRAME_HEADROOM`, `UNBOUNDED_LOOP_WITHOUT_YIELD`,
/// `NEGATED_COMPARISON`, and their `STALE_LINT_ALLOW` directives).
pub(crate) fn lint_v2_no_byte_trials(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_v2_sources_inner(
        &[LintInput {
            name: filename.to_owned(),
            source: source.to_owned(),
            path: None,
            pack_dir: None,
        }],
        LintMode::NoByteTrials,
    )
}

/// The behavioral-only idiom rewrites of one file (`prefer_std_rng`), each with a
/// `MaybeIncorrect` fix: they build different bytes and are candidates, which a behavioral lift
/// applies only where its equivalence check proves the tree unchanged. `lint` never reports
/// them.
///
/// # Errors
///
/// When the file does not parse or tokenize.
pub fn lint_v2_behavioral_idioms(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_v2_sources_inner(
        &[LintInput {
            name: filename.to_owned(),
            source: source.to_owned(),
            path: None,
            pack_dir: None,
        }],
        LintMode::BehavioralIdioms,
    )
}

/// Runs pure AST/token lint rules on one file without lowering or compiling (used by lifter
/// passes for purely syntactic rules such as `COLLAPSIBLE_ELSE_IF`).
pub(crate) fn lint_v2_ast_only(source: &str, filename: &str) -> Result<Vec<LintDiagnostic>> {
    lint_v2_sources_inner(
        &[LintInput {
            name: filename.to_owned(),
            source: source.to_owned(),
            path: None,
            pack_dir: None,
        }],
        LintMode::AstOnly,
    )
}

/// Lints the `.antics` files named by `paths` (directories walked for `*.antics`)
/// together. Returns the diagnostics and each file's source, keyed by its shown name.
pub fn lint_v2_paths(paths: &[PathBuf]) -> Result<(Vec<LintDiagnostic>, BTreeMap<String, String>)> {
    let files = crate::v2::fmt::collect_antics_files(paths)?;
    let mut inputs = Vec::new();
    for path in files {
        let source = std::fs::read_to_string(&path)
            .map_err(|e| Error::new(format!("failed to read {}: {e}", path.display())))?;
        // `.air` shares the extension; it is not v2.
        if !crate::v2::is_v2_source(&source) {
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

/// Lints a set of files sharing one symbol table.
pub fn lint_v2_sources(inputs: &[LintInput]) -> Result<Vec<LintDiagnostic>> {
    lint_v2_sources_inner(inputs, LintMode::Full)
}

fn lint_v2_sources_inner(inputs: &[LintInput], mode: LintMode) -> Result<Vec<LintDiagnostic>> {
    let mut parsed = Vec::with_capacity(inputs.len());
    for input in inputs {
        let ast = parse_v2_file(&input.source).map_err(|e| {
            let at = e
                .span
                .map(|s| format!(":{}:{}", s.line, s.column))
                .unwrap_or_default();
            Error::new(format!("{}{at}: {}", input.name, e.message))
        })?;
        let tokens = tokenize(&input.source)?;
        parsed.push((input, ast, tokens));
    }
    let mut symbols = Symbols::default();
    for (input, ast, tokens) in &parsed {
        symbols.add_file(ast, tokens);
        symbols
            .bcon_paths
            .extend(bcon_path_reads(input, ast, tokens));
    }

    let mut out = Vec::new();
    for (input, ast, tokens) in &parsed {
        if !crate::v2::take_trial_build() {
            return Ok(Vec::new());
        }
        let directives = Directives::scan(&input.source, tokens);
        let mut inc_base: Option<crate::v2::lower::IncrementalV2Base> = None;
        let fast_single = input.pack_dir.is_none()
            && !matches!(
                mode,
                LintMode::NoByteTrials | LintMode::AstOnly | LintMode::BehavioralIdioms
            )
            && ast
                .items
                .iter()
                .filter(|i| matches!(i, V2Item::Object(_)))
                .count()
                == 1;
        let (lower_error, lowers, frames, self_attr_indices, compiled) =
            if matches!(mode, LintMode::AstOnly | LintMode::BehavioralIdioms) {
                (None, false, None, BTreeMap::new(), None)
            } else if fast_single
                && let Ok(built) = crate::v2::lower::IncrementalV2Base::build_with_compile(
                    &input.name,
                    &input.source,
                )
            {
                let frames = BTreeMap::from([(
                    built.compiled.name.clone(),
                    parse_air_frames(&built.air_source),
                )]);
                let self_attr_indices =
                    BTreeMap::from([(built.compiled.name.clone(), built.self_attr_indices)]);
                inc_base = built.base;
                (
                    None,
                    true,
                    Some(frames),
                    self_attr_indices,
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
                        .map(|e| (e.name.clone(), parse_air_frames(&e.air_source)))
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
                let compiled: Option<Vec<crate::compile::CompiledObject>> =
                    expanded.and_then(|objects| {
                        objects
                            .into_iter()
                            .enumerate()
                            .map(|(i, e)| {
                                if i > 0 && !crate::v2::take_trial_build() {
                                    return None;
                                }
                                crate::v2::compile_expanded_v2_object_for_check(e).ok()
                            })
                            .collect()
                    });
                (lower_error, lowers, frames, self_attr_indices, compiled)
            };
        if crate::v2::trial_exhausted() {
            return Ok(Vec::new());
        }
        let compiles = compiled.is_some();
        let frames = frames.map(|f| verified_frames(f, compiled.as_deref()));
        let mut cx = FileLinter {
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
            states: file_states(ast),
            body_scope: None,
            frames,
            self_attr_indices,
            object: None,
            object_template: None,
            object_template_params: None,
            object_template_states: None,
            template_lifecycle_hooks: BTreeMap::new(),
            foreign_template: false,
            string_tables_by_name: BTreeMap::new(),
            dialog_strings: Vec::new(),
            tables: BTreeMap::new(),
            tree: None,
            self_handles: BTreeSet::new(),
            sim_body: false,
            body_has_defer: false,
            void_tail: None,
            in_block: 0,
            in_cancel_loop: 0,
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
            block_const_names: block_const_names(tokens),
            guid_scope: BTreeMap::new(),
            wide: wide_strings(tokens),
            diags: Vec::new(),
            behavioral: Vec::new(),
            draw_sites: BTreeMap::new(),
            draw_opaque: false,
        };
        cx.lint_file(ast);
        cx.const_scopes(ast, tokens);
        cx.duplicate_std_globals(ast);
        cx.frame_headroom(ast, compiled.as_deref());
        let pending = std::mem::take(&mut cx.pending);
        let layout_trials = std::mem::take(&mut cx.layout_trials);
        let unwrap_trials = std::mem::take(&mut cx.unwrap_trials);
        let behavioral = std::mem::take(&mut cx.behavioral);
        let mut diags = if mode == LintMode::BehavioralIdioms {
            behavioral
        } else {
            cx.diags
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
                LintMode::AstOnly | LintMode::BehavioralIdioms => {}
                LintMode::EngineFieldsOnly => {
                    let pending: Vec<Pending> = pending
                        .into_iter()
                        .filter(|p| p.diag.rule == UNTYPED_ENGINE_FIELD)
                        .collect();
                    let (stand, _) = verified(input, original, pending, &diags, inc_base.as_ref());
                    if crate::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                    diags.extend(stand);
                }
                LintMode::SpellingsOnly => {
                    let pending: Vec<Pending> = pending
                        .into_iter()
                        .filter(|p| p.diag.rule != UNTYPED_ENGINE_FIELD)
                        .collect();
                    let (stand, _) = verified(input, original, pending, &diags, inc_base.as_ref());
                    if crate::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                    diags.extend(stand);
                }
                LintMode::NoByteTrials => {
                    let seen: Vec<LintDiagnostic> = diags
                        .iter()
                        .chain(pending.iter().map(|p| &p.diag))
                        .cloned()
                        .collect();
                    diags.extend(stale_allows(&directives, &seen, &input.name));
                }
                LintMode::Full => {
                    let shown: Vec<UnwrapTrial> = unwrap_trials
                        .into_iter()
                        .filter(|t| !directives.allows(UNUSED_LABEL, t.at.line))
                        .collect();
                    unwrap_proofs(input, original, &shown, &mut diags, inc_base.as_ref());
                    if crate::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                    let mut untried = layout_pins(
                        input,
                        original,
                        &layout_trials,
                        &mut diags,
                        inc_base.as_ref(),
                    );
                    if crate::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                    let (stand, later) =
                        verified(input, original, pending, &diags, inc_base.as_ref());
                    if crate::v2::trial_exhausted() {
                        return Ok(Vec::new());
                    }
                    untried.extend(later);
                    diags.extend(stand);
                    let seen: Vec<LintDiagnostic> = diags.iter().chain(&untried).cloned().collect();
                    diags.extend(stale_allows(&directives, &seen, &input.name));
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
    Ok(out)
}

/// `stale_lint_allow`: each rule an `allow` names with no finding of that rule on what it
/// covers. Checked against the findings before suppression, after the compiler gate, so
/// only on a file that builds (`frame_headroom` and the frame-reading rules need the
/// build). An `allow` of an unsuppressible rule that has a finding is not stale: the
/// finding stands, with a note that it cannot be allowed.
fn stale_allows(
    directives: &Directives,
    diags: &[LintDiagnostic],
    file: &str,
) -> Vec<LintDiagnostic> {
    let mut out = Vec::new();
    for a in &directives.allows {
        if a.rule == STALE_LINT_ALLOW {
            continue;
        }
        let used = diags.iter().any(|d| {
            d.rule == a.rule
                && a.covers
                    .as_ref()
                    .is_none_or(|lines| lines.contains(&d.line))
        });
        if used {
            continue;
        }
        let what = match &a.covers {
            None => "in this file",
            Some(lines) if lines.is_empty() => "(no code follows it)",
            Some(_) => "on the code it covers",
        };
        let unsuppressible = rule(a.rule).is_some_and(|r| !r.suppressible);
        out.push(LintDiagnostic {
            rule: STALE_LINT_ALLOW,
            severity: Severity::Warning,
            file: file.to_owned(),
            line: a.line,
            column: a.column,
            message: format!(
                "`allow({})` suppresses nothing: no `{}` finding {what}",
                a.rule, a.rule
            ),
            help: Some(format!("remove `{}` from the directive", a.rule)),
            suggestion: None,
            note: unsuppressible.then(|| unsuppressible_note(a.rule)),
            fix: None,
        });
    }
    out
}

/// Why an `allow` of the unsuppressible rule `rule` is ignored.
fn unsuppressible_note(rule: &str) -> String {
    let why = match rule {
        ENUM_WILDCARD_ALL_COVERED => {
            "the `_` arm only runs for a value that is none of the enum's variants. To handle out-of-range raw values on purpose, type the value `i16` instead of the enum."
        }
        _ => "the file does not build while it is there.",
    };
    format!("`{rule}` cannot be allowed: {why}")
}

// ---------------------------------------------------------------------------------------
// Directives
// ---------------------------------------------------------------------------------------

#[derive(Default)]
struct Directives {
    file: BTreeSet<String>,
    lines: BTreeMap<usize, BTreeSet<String>>,
    /// `(line, column, name)` of rule names no rule has.
    unknown: Vec<(usize, usize, String)>,
    /// Each known rule an `allow` names, with what it covers.
    allows: Vec<Allow>,
    /// Each `raw { }` block's body: the `raw` keyword's `(line, column)` -> the byte
    /// offset of the body's first byte (after `{`) in the source.
    raw_bodies: BTreeMap<(usize, usize), usize>,
    /// Each `raw { }` block's end: the `raw` keyword's `(line, column)` -> the byte offset
    /// one past its closing `}`.
    raw_ends: BTreeMap<(usize, usize), usize>,
    /// The byte offset each line starts at.
    line_starts: Vec<usize>,
}

/// One rule named by one `antics-lint: allow(..)` directive.
struct Allow {
    /// The directive's comment: 1-based line and column.
    line: usize,
    column: usize,
    rule: &'static str,
    /// The lines it covers (empty when no code follows it); `None` for the whole file.
    covers: Option<std::ops::RangeInclusive<usize>>,
}

impl Directives {
    fn allows(&self, rule: &str, line: usize) -> bool {
        self.file.contains(rule) || self.lines.get(&line).is_some_and(|s| s.contains(rule))
    }

    fn scan(source: &str, tokens: &[crate::v2::lexer::Token]) -> Self {
        let lines: Vec<&str> = source.lines().collect();
        let line_starts: Vec<usize> = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        // `raw { }` bodies follow `.air` comment and string rules, so they are scanned
        // apart (`scan_raw`): byte offset of each body's `{` -> one past its closing `}`.
        let mut raw_bodies = BTreeMap::new();
        let mut block_ends = BTreeMap::new();
        let raw_ends: BTreeMap<usize, usize> = raw_keywords(source, tokens)
            .into_iter()
            // Keyed by the `{`: comments between `raw` and `{` are v2 comments.
            .map(|(at, (_, open, len))| {
                raw_bodies.insert(at, open + 1);
                block_ends.insert(at, open + 1 + len + 1);
                (open, open + 1 + len + 1)
            })
            .collect();
        let mut skip_until = 0usize;
        // Per line: whether it holds code, and its line comment (column, text after `//`).
        let mut code = vec![false; lines.len()];
        let mut comments: Vec<Option<(usize, String)>> = vec![None; lines.len()];
        let mut block_depth = 0usize;
        let mut in_str = false;
        for (n, line) in lines.iter().enumerate() {
            let b = line.as_bytes();
            let mut i = 0;
            while i < b.len() {
                let offset = line_starts[n] + i;
                if offset < skip_until {
                    i += 1;
                    continue;
                }
                if block_depth > 0 {
                    if b[i..].starts_with(b"*/") {
                        block_depth -= 1;
                        i += 2;
                    } else if b[i..].starts_with(b"/*") {
                        block_depth += 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if in_str {
                    match b[i] {
                        b'\\' => i += 2,
                        b'"' => {
                            in_str = false;
                            i += 1;
                        }
                        _ => i += 1,
                    }
                    continue;
                }
                if b[i..].starts_with(b"//") {
                    comments[n] = Some((i + 1, line[i + 2..].to_owned()));
                    break;
                }
                if b[i..].starts_with(b"/*") {
                    block_depth += 1;
                    i += 2;
                    continue;
                }
                if let Some(&end) = raw_ends.get(&offset) {
                    skip_until = end;
                    scan_raw(source, offset..end, &line_starts, &mut code, &mut comments);
                    continue;
                }
                if b[i] == b'"' {
                    in_str = true;
                }
                if !b[i].is_ascii_whitespace() {
                    code[n] = true;
                }
                i += 1;
            }
        }
        let mut out = Self {
            raw_bodies,
            raw_ends: block_ends,
            line_starts: line_starts.clone(),
            ..Self::default()
        };
        for (n, comment) in comments.iter().enumerate() {
            let Some((column, text)) = comment else {
                continue;
            };
            let (inner, text) = match text.strip_prefix('!') {
                Some(rest) => (true, rest),
                None => (false, text.strip_prefix('/').unwrap_or(text)),
            };
            let Some(names) = parse_allow(text) else {
                continue;
            };
            let target = if inner {
                None
            } else if code[n] {
                Some(n + 1)
            } else {
                // The next line holding code.
                (n + 1..lines.len()).find(|&m| code[m]).map(|m| m + 1)
            };
            // At the end of a line that opens a block (`if c { // antics-lint: allow(..)`,
            // where `fmt` puts the comment of a one-line `if c { .. } // ..`), it covers
            // the block through its closing `}`.
            // On its own line above an item's attributes (`#[bhav(..)]`), it covers them and
            // the item's line, as it does above the item itself.
            let last_line = match target {
                Some(line) if code[n] => block_end_line(tokens, line).unwrap_or(line),
                Some(line) => attributes_end_line(tokens, line).unwrap_or(line),
                None => 0,
            };
            for name in names {
                let Some(known) = rule(&name) else {
                    out.unknown.push((n + 1, *column, name));
                    continue;
                };
                out.allows.push(Allow {
                    line: n + 1,
                    column: *column,
                    rule: known.name,
                    covers: match target {
                        None if inner => None,
                        // Empty: it covers no line.
                        None => Some(std::ops::RangeInclusive::new(1, 0)),
                        Some(line) => Some(line..=last_line.max(line)),
                    },
                });
                match target {
                    None if inner => {
                        out.file.insert(name);
                    }
                    None => {}
                    Some(line) => {
                        for l in line..=last_line.max(line) {
                            out.lines.entry(l).or_default().insert(name.clone());
                        }
                    }
                }
            }
        }
        out
    }
}

/// Marks the lines of the `raw { }` block at `range` of `source` that hold `.air` code,
/// and records each of its line comments (`// ...` or `# ...`) as [`Directives::scan`]
/// does, so `// antics-lint: allow(..)` works on a `raw` line as on any other.
fn scan_raw(
    source: &str,
    range: std::ops::Range<usize>,
    line_starts: &[usize],
    code: &mut [bool],
    comments: &mut [Option<(usize, String)>],
) {
    let line_of = |offset: usize| line_starts.partition_point(|&s| s <= offset) - 1;
    let Some(text) = source.get(range.clone()) else {
        return;
    };
    let b = text.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut block_depth = 0usize;
    while i < b.len() {
        let at = range.start + i;
        if block_depth > 0 {
            if b[i..].starts_with(b"*/") {
                block_depth -= 1;
                i += 2;
            } else if b[i..].starts_with(b"/*") {
                block_depth += 1;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if in_str {
            match b[i] {
                b'\\' => i += 2,
                b'"' => {
                    in_str = false;
                    i += 1;
                }
                _ => i += 1,
            }
            continue;
        }
        let comment = if b[i..].starts_with(b"//") {
            Some(2)
        } else if b[i] == b'#' {
            Some(1)
        } else {
            None
        };
        if let Some(skip) = comment {
            let end = text[i..].find('\n').map_or(text.len(), |e| i + e);
            let n = line_of(at);
            // Never a file-level `//!` directive: it covers its line, like any other.
            let body = text[i + skip..end].trim_start_matches(['!', '/']);
            if let Some(slot) = comments.get_mut(n) {
                *slot = Some((at - line_starts[n] + 1, body.to_owned()));
            }
            i = end;
            continue;
        }
        if b[i..].starts_with(b"/*") {
            block_depth += 1;
            i += 2;
            continue;
        }
        if b[i] == b'"' {
            in_str = true;
        }
        if !b[i].is_ascii_whitespace()
            && let Some(c) = code.get_mut(line_of(at))
        {
            *c = true;
        }
        i += 1;
    }
}

/// When the last token on 1-based `line` is a `{`, the line of its matching `}`.
/// When `line` starts with attributes (`#[..]`), the line of the first token after them (the
/// item they belong to).
fn attributes_end_line(tokens: &[crate::v2::lexer::Token], line: usize) -> Option<usize> {
    let mut i = tokens.iter().position(|t| t.span.line == line)?;
    if tokens[i].kind != TokenKind::HashBracket {
        return None;
    }
    while tokens.get(i)?.kind == TokenKind::HashBracket {
        let mut depth = 0usize;
        loop {
            match tokens.get(i)?.kind {
                TokenKind::HashBracket | TokenKind::LBracket => depth += 1,
                TokenKind::RBracket => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
    Some(tokens[i].span.line)
}

fn block_end_line(tokens: &[crate::v2::lexer::Token], line: usize) -> Option<usize> {
    let open = tokens.iter().rposition(|t| t.span.line == line)?;
    if tokens[open].kind != TokenKind::LBrace {
        return None;
    }
    // Through the matching `}`, and on through an `else` / `else if` chain.
    let mut depth = 0usize;
    let mut i = open;
    while i < tokens.len() {
        match tokens[i].kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    let is_else = tokens
                        .get(i + 1)
                        .is_some_and(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "else"));
                    if !is_else {
                        return Some(tokens[i].span.line);
                    }
                    // Skip to the next arm's `{`.
                    i += 1;
                    while i < tokens.len() && tokens[i].kind != TokenKind::LBrace {
                        i += 1;
                    }
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The byte offset of the first byte at or after `at` that is not whitespace or inside a
/// `//` or (nested) `/* */` comment.
/// Each `raw { }` token's `(line, column)` -> the byte offsets of its `raw` keyword and
/// its `{`, and its body's length. Found by walking the source as the lexer does: its
/// columns count bytes, except inside a v2 string, where they count characters.
fn raw_keywords(
    source: &str,
    tokens: &[crate::v2::lexer::Token],
) -> BTreeMap<(usize, usize), (usize, usize, usize)> {
    let mut wanted: BTreeMap<(usize, usize), usize> = tokens
        .iter()
        .filter_map(|t| match &t.kind {
            TokenKind::RawBlock(body) => Some(((t.span.line, t.span.column), body.len())),
            _ => None,
        })
        .collect();
    let mut out = BTreeMap::new();
    let b = source.as_bytes();
    let (mut at, mut line, mut col) = (0usize, 1usize, 1usize);
    // Moves on to byte `to`, counting lines and byte columns.
    let advance = |at: &mut usize, line: &mut usize, col: &mut usize, to: usize| {
        while *at < to.min(b.len()) {
            if b[*at] == b'\n' {
                *line += 1;
                *col = 1;
            } else {
                *col += 1;
            }
            *at += 1;
        }
    };
    while at < b.len() && !wanted.is_empty() {
        if let Some(len) = wanted.remove(&(line, col))
            && b[at..].starts_with(b"raw")
        {
            let open = skip_ws_and_comments(source, at + 3);
            if b.get(open) == Some(&b'{') {
                out.insert((line, col), (at, open, len));
                advance(&mut at, &mut line, &mut col, open + 1 + len + 1);
                continue;
            }
        }
        match b[at] {
            b'"' => {
                // A v2 string: one column per character.
                col += 1;
                at += 1;
                while at < b.len() && b[at] != b'"' && b[at] != b'\n' {
                    if b[at] == b'\\' {
                        col += 1;
                        at += 1;
                    }
                    let c = source
                        .get(at..)
                        .and_then(|r| r.chars().next())
                        .map_or(1, char::len_utf8);
                    col += 1;
                    at += c;
                }
                if b.get(at) == Some(&b'"') {
                    col += 1;
                    at += 1;
                }
            }
            b'/' if matches!(b.get(at + 1), Some(b'/' | b'*')) => {
                let to = skip_ws_and_comments(source, at).max(at + 1);
                advance(&mut at, &mut line, &mut col, to);
            }
            _ => {
                let to = at + 1;
                advance(&mut at, &mut line, &mut col, to);
            }
        }
    }
    out
}

fn skip_ws_and_comments(source: &str, mut at: usize) -> usize {
    let b = source.as_bytes();
    loop {
        while at < b.len() && b[at].is_ascii_whitespace() {
            at += 1;
        }
        if b[at..].starts_with(b"//") {
            while at < b.len() && b[at] != b'\n' {
                at += 1;
            }
        } else if b[at..].starts_with(b"/*") {
            let mut depth = 0usize;
            while at < b.len() {
                if b[at..].starts_with(b"/*") {
                    depth += 1;
                    at += 2;
                } else if b[at..].starts_with(b"*/") {
                    depth -= 1;
                    at += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    at += 1;
                }
            }
        } else {
            return at;
        }
    }
}

/// `antics-lint: allow(a, b)` → `[a, b]`.
fn parse_allow(text: &str) -> Option<Vec<String>> {
    let rest = text.trim().strip_prefix("antics-lint:")?.trim();
    let inner = rest.strip_prefix("allow")?.trim().strip_prefix('(')?;
    let inner = &inner[..inner.find(')')?];
    Some(
        inner
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

// ---------------------------------------------------------------------------------------
// Symbols shared by the file set
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetKind {
    Bool,
    Result,
    Other,
}

#[derive(Default)]
struct Symbols {
    /// Callee (`name` or `module::name`) -> return kind (`None` when definitions disagree).
    returns: BTreeMap<String, Option<RetKind>>,
    /// Callee -> the temp an `#[ret(temp = N)] -> Option<T>` definition leaves its value in
    /// (`None` when a definition is no such tree, or definitions disagree).
    option_temps: BTreeMap<String, Option<u8>>,
    /// Every identifier written right after a `.` (fields, methods, BCON entries).
    field_names: BTreeSet<String>,
    /// Every two-segment path `A::b` that may read a BCON entry, as `(body, A, b)` with
    /// `body` `object:<file>:Name`, `template:Name`, or `module` (outside any body). Filled
    /// per file by [`bcon_path_reads`].
    bcon_paths: BTreeSet<(String, String, String)>,
    /// The names of BCON tables (`bcon` labels, `extern bcon` names), anywhere in the set.
    bcon_names: BTreeSet<String>,
    /// The templates the file set declares.
    template_names: BTreeSet<String>,
    /// Template name -> how many templates of that name the file set declares.
    template_counts: BTreeMap<String, usize>,
    /// Template name -> the functions and trees it declares: an object that extends it, in
    /// any file, calls them by their bare names.
    template_fns: BTreeMap<String, BTreeSet<String>>,
    /// Template name -> the `const NAME: i16|bool [= ...];` tuning parameters it declares.
    template_params: BTreeMap<String, BTreeSet<String>>,
    /// Template name -> its `state` declarations `(name, explicit_slot)` in declaration order.
    template_states: BTreeMap<String, Vec<(String, Option<u16>)>>,
    /// Template name -> the member constants (`Const`, `Param`, `ParamAssign`, `Sound`, `Slot`)
    /// it declares.
    template_consts: BTreeMap<String, BTreeSet<String>>,
    /// Literal `attr[N]` indices (from raw tokens and `raw { }` blocks).
    attr_indices: BTreeSet<i64>,
    /// Identifier-like words in `raw { }` code (not its comments or strings), less the
    /// names a block declares as its own `.air` constants: lowering resolves every other
    /// v2 `const` a raw block names.
    raw_words: BTreeSet<String>,
    /// How often each identifier is written outside a `const` declaration's name and not as an
    /// index base (`ident[...]`). A `raw` block's uses are in `raw_words`.
    const_uses: BTreeMap<String, usize>,
    /// How often each identifier is written outside a `const` declaration's name immediately
    /// before `[` (can be a use of a block `const` bound to `local`/`temp`/`global`/`param`,
    /// never a scalar file/object `const`).
    indexed_const_uses: BTreeMap<String, usize>,
    /// Whether code outside the file set's names may read BCON entries by number: a `raw`
    /// `bcon[N]`, or an `extern` tree (globals and semi-globals can read an object's
    /// private tables).
    bcon_by_number: bool,
    /// The literal indices `raw` blocks read as `bcon[N]` or `const[N]` (an `extern bcon`
    /// entry's address, read by number).
    raw_bcon_numbers: BTreeSet<i64>,
    /// Whether a `raw` block reads `bcon[..]` or `const[..]` at an index that is not a
    /// literal number.
    raw_bcon_dynamic: bool,
}

impl Symbols {
    fn add_file(&mut self, file: &V2File, tokens: &[crate::v2::lexer::Token]) {
        // A `use` may import a BCON table named `me` (not resolved here): an imported `me`,
        // or a glob from outside `std`.
        for u in &file.uses {
            for item in &u.items {
                let glob = item.name == "*" && u.module_path.first().is_none_or(|m| m != "std");
                if glob || item.alias.as_deref().unwrap_or(&item.name) == "me" {
                    self.bcon_names.insert("me".to_owned());
                }
            }
        }
        let mut declared: BTreeSet<usize> = const_bindings(tokens)
            .into_iter()
            .flat_map(|b| b.names.into_iter().map(|(i, _)| i))
            .collect();
        // Also exclude declaration-site identifiers of `#[strings] const` and `mod { const ... }`
        // items (which `const_bindings` skips) so they do not count as uses of an outer `const`.
        for (i, t) in tokens.iter().enumerate() {
            if matches!(&t.kind, TokenKind::Ident(k) if k == "const")
                && matches!(
                    tokens.get(i + 1).map(|n| &n.kind),
                    Some(TokenKind::Ident(_))
                )
            {
                declared.insert(i + 1);
            }
        }
        for (i, t) in tokens.iter().enumerate() {
            if let TokenKind::Ident(name) = &t.kind
                && !declared.contains(&i)
            {
                if matches!(
                    tokens.get(i + 1).map(|n| &n.kind),
                    Some(TokenKind::LBracket)
                ) {
                    *self.indexed_const_uses.entry(name.clone()).or_default() += 1;
                } else {
                    *self.const_uses.entry(name.clone()).or_default() += 1;
                }
            }
            match &t.kind {
                TokenKind::Ident(name) => {
                    if i > 0 && tokens[i - 1].kind == TokenKind::Dot {
                        self.field_names.insert(name.clone());
                    }
                    if name == "attr"
                        && let (Some(open), Some(idx)) = (tokens.get(i + 1), tokens.get(i + 2))
                        && open.kind == TokenKind::LBracket
                        && let TokenKind::Int(n) = idx.kind
                    {
                        self.attr_indices.insert(n);
                    }
                }
                TokenKind::RawBlock(code) => {
                    // `.air` reads a BCON entry as `bcon[N]` or `const[N]`.
                    let (numbers, dynamic) = raw_bcon_reads(code);
                    self.bcon_by_number |= raw_indexes(code, "bcon")
                        || raw_indexes(code, "const")
                        || !numbers.is_empty()
                        || dynamic;
                    self.raw_bcon_numbers.extend(numbers);
                    self.raw_bcon_dynamic |= dynamic;
                    // Names and indices in `.air` code, not in its comments or strings
                    // (a quoted tree label may read `attr[7]`).
                    let outside = air_code_only(code);
                    self.raw_words
                        .extend(air_name_uses(&outside).into_iter().map(str::to_owned));
                    // A BCON entry read by name: `Table.entry` or `Table::entry`.
                    self.field_names
                        .extend(air_members(&outside).into_iter().map(str::to_owned));
                    for (pos, _) in code.match_indices("attr[") {
                        let digits: String = code[pos + 5..]
                            .chars()
                            .take_while(char::is_ascii_digit)
                            .collect();
                        if let Ok(n) = digits.parse() {
                            self.attr_indices.insert(n);
                        }
                    }
                }
                _ => {}
            }
        }
        let add_members = |members: &[ObjectMember], this: &mut Self| {
            for m in members {
                match m {
                    ObjectMember::Bcon(b) => {
                        this.bcon_names.extend(bcon_names(&b.name));
                    }
                    ObjectMember::ExternBcon(b) => {
                        this.bcon_names.insert(b.name.clone());
                    }
                    ObjectMember::Fn(f) => this.add_fn(f),
                    ObjectMember::Tree(t) => this.add_tree(&t.ident, &t.ret),
                    ObjectMember::ImplObject(imp) => {
                        for h in &imp.hooks {
                            let kind = if h.returns_bool {
                                RetKind::Bool
                            } else {
                                RetKind::Other
                            };
                            this.add_return(h.kind.fn_name(), kind);
                        }
                    }
                    ObjectMember::ExternMod(m) => {
                        this.bcon_by_number = true;
                        for f in &m.fns {
                            this.add_tree(&format!("{}::{}", m.name, f.name), &f.ret);
                        }
                    }
                    _ => {}
                }
            }
        };
        for item in &file.items {
            match item {
                V2Item::Fn(f) => self.add_fn(f),
                V2Item::ExternMod(m) => {
                    self.bcon_by_number = true;
                    for f in &m.fns {
                        self.add_tree(&format!("{}::{}", m.name, f.name), &f.ret);
                    }
                }
                V2Item::ExternBcon(b) => {
                    self.bcon_names.insert(b.name.clone());
                }
                V2Item::Object(o) => add_members(&o.members, self),
                V2Item::Template(t) => {
                    self.template_names.insert(t.name.clone());
                    *self.template_counts.entry(t.name.clone()).or_insert(0) += 1;
                    let fns = self.template_fns.entry(t.name.clone()).or_default();
                    let params = self.template_params.entry(t.name.clone()).or_default();
                    let states = self.template_states.entry(t.name.clone()).or_default();
                    let consts = self.template_consts.entry(t.name.clone()).or_default();
                    for m in &t.members {
                        match m {
                            ObjectMember::Fn(f) => {
                                fns.insert(f.name.clone());
                            }
                            ObjectMember::Tree(t) => {
                                fns.insert(t.ident.clone());
                            }
                            ObjectMember::State(s) => {
                                states.push((s.name.clone(), s.slot.map(|(_, n)| n)));
                            }
                            ObjectMember::Param(p) => {
                                params.insert(p.name.clone());
                                consts.insert(p.name.clone());
                            }
                            ObjectMember::Const(c) => {
                                consts.insert(c.name.clone());
                            }
                            ObjectMember::ParamAssign(pa) => {
                                consts.insert(pa.name.clone());
                            }
                            ObjectMember::Sound(s) => {
                                consts.insert(s.name.clone());
                            }
                            ObjectMember::Slot(s) => {
                                consts.insert(s.name.clone());
                            }
                            ObjectMember::Strings(s) => {
                                consts.insert(s.name.clone());
                            }
                            _ => {}
                        }
                    }
                    add_members(&t.members, self);
                }
                _ => {}
            }
        }
    }

    fn add_fn(&mut self, f: &FnDecl) {
        let kind = match f.return_type {
            Some(V2Type::Bool) => RetKind::Bool,
            _ => RetKind::Other,
        };
        self.add_return(&f.name, kind);
        self.add_option(&f.name, None);
    }

    /// A tree or `extern` function and its return ABI.
    fn add_tree(&mut self, name: &str, ret: &ReturnAbi) {
        self.add_return(name, ret_kind(ret));
        self.add_option(name, option_temp(ret));
    }

    fn add_option(&mut self, name: &str, temp: Option<u8>) {
        self.option_temps
            .entry(name.to_owned())
            .and_modify(|t| {
                if *t != temp {
                    *t = None;
                }
            })
            .or_insert(temp);
    }

    fn add_return(&mut self, name: &str, kind: RetKind) {
        self.returns
            .entry(name.to_owned())
            .and_modify(|k| {
                if *k != Some(kind) {
                    *k = None;
                }
            })
            .or_insert(Some(kind));
    }

    fn user_defined(&self, name: &str) -> bool {
        self.returns.contains_key(name)
    }

    /// The return kind of a call, when it is known and unambiguous.
    fn call_kind(&self, callee: &V2Expr) -> Option<(String, RetKind)> {
        let name = match callee {
            V2Expr::Ident(_, n) => n.clone(),
            V2Expr::Path(_, segs) => segs.join("::"),
            _ => return None,
        };
        if let Some(kind) = self.returns.get(&name) {
            return kind.map(|k| (name, k));
        }
        match name.as_str() {
            // Pure: a dropped result makes the call pointless.
            "can_afford" | "expr" => Some((name, RetKind::Bool)),
            _ => None,
        }
    }
}

/// Whether `word` (the last word of a callee's name) can name its value: an identifier that
/// is no keyword or builtin word.
fn fresh_word(word: &str) -> bool {
    const TAKEN: &[&str] = &[
        "as",
        "attr",
        "break",
        "const",
        "continue",
        "data",
        "else",
        "enum",
        "false",
        "fn",
        "for",
        "global",
        "if",
        "in",
        "let",
        "local",
        "loop",
        "match",
        "me",
        "mod",
        "my",
        "param",
        "return",
        "self",
        "stack_obj",
        "state",
        "temp",
        "true",
        "use",
        "while",
    ];
    word.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !TAKEN.contains(&word)
}

/// Whether `list` (nested statements included) declares a binding named `name`.
fn declares(list: &[V2Stmt], name: &str) -> bool {
    let mut found = false;
    walk_stmts(list, &mut |s| {
        found |= match s {
            V2Stmt::Let { name: n, .. }
            | V2Stmt::LetSome { name: n, .. }
            | V2Stmt::IfLetSome { name: n, .. }
            | V2Stmt::LetUninit { name: n, .. }
            | V2Stmt::ForEach { binding: n, .. } => n == name,
            _ => false,
        };
        if !found {
            for e in stmt_exprs(s) {
                walk_expr(e, &mut |x| {
                    if let V2Expr::Closure { param, .. } = x
                        && param == name
                    {
                        found = true;
                    }
                });
            }
        }
    });
    found
}

/// Whether `e` reads `temp[N]`.
fn is_temp_read(e: &V2Expr, temp: u8) -> bool {
    matches!(e, V2Expr::Index { base, index, .. }
        if is_ident(base, "temp") && matches!(index.as_ref(), V2Expr::Int(_, n) if *n == i64::from(temp)))
}

/// The `temp[N]` reads in `list` that still read what a call before the list left there:
/// those of the statements before the first that may change a temp (a call, a `raw` block,
/// a loop or block statement, a `let Some`, a write naming `temp`, a `&mut`, a `?`).
fn value_reads(list: &[V2Stmt], temp: u8) -> Vec<&V2Expr> {
    let mut reads = Vec::new();
    for s in list {
        let one = std::slice::from_ref(s);
        let mut keeps = true;
        walk_stmts(one, &mut |st| {
            keeps &= match st {
                V2Stmt::RawAir { .. }
                | V2Stmt::While { .. }
                | V2Stmt::ForEach { .. }
                | V2Stmt::Block { .. }
                | V2Stmt::WithLock { .. }
                | V2Stmt::Defer { .. }
                | V2Stmt::LetSome { .. }
                | V2Stmt::IfLetSome { .. }
                | V2Stmt::LetUninit { .. } => false,
                V2Stmt::Assign { target, .. } => mentions_ident(target, "temp").is_none(),
                _ => true,
            };
        });
        let calls = any_expr(one, &mut |e| {
            matches!(
                e,
                V2Expr::Call { .. }
                    | V2Expr::MethodCall { .. }
                    | V2Expr::MutRef { .. }
                    | V2Expr::Try { .. }
                    | V2Expr::Block { .. }
            )
        });
        if !keeps || calls {
            break;
        }
        walk_stmts(one, &mut |st| {
            for e in stmt_exprs(st) {
                walk_expr(e, &mut |x| {
                    if is_temp_read(x, temp) {
                        reads.push(x);
                    }
                });
            }
        });
    }
    reads
}

/// The temp a `#[ret(temp = N)] -> Option<T>` tree leaves its value in.
fn option_temp(r: &ReturnAbi) -> Option<u8> {
    match r {
        ReturnAbi::Value {
            temp, option: true, ..
        } => Some(*temp),
        _ => None,
    }
}

/// A `#[bhav] fn` or `extern` fn's return kind. A `-> bool` tree is often run for what it does
/// (a test that also acts), so only a dropped `Result` counts for these.
fn ret_kind(r: &ReturnAbi) -> RetKind {
    match r {
        ReturnAbi::Bool => RetKind::Other,
        ReturnAbi::Result | ReturnAbi::ResultValue { .. } => RetKind::Result,
        ReturnAbi::Void | ReturnAbi::Value { .. } => RetKind::Other,
    }
}

// ---------------------------------------------------------------------------------------
// Walking
// ---------------------------------------------------------------------------------------

/// The expressions a statement holds directly (not those of nested statements).
pub(crate) fn stmt_exprs(s: &V2Stmt) -> Vec<&V2Expr> {
    match s {
        V2Stmt::Let { init, .. }
        | V2Stmt::LetSome { init, .. }
        | V2Stmt::IfLetSome { init, .. } => {
            vec![init]
        }
        V2Stmt::Assign { target, value, .. } => vec![target, value],
        V2Stmt::WithLock { lock_expr, .. } => vec![lock_expr],
        V2Stmt::While { cond, .. } | V2Stmt::If { cond, .. } => vec![cond],
        V2Stmt::ForEach { iter, .. } => match iter {
            ForEachIter::ObjectsByGuid(e) => vec![e],
            ForEachIter::Range { start, end, .. } => vec![start, end],
            _ => Vec::new(),
        },
        V2Stmt::Match { scrutinee, .. } => vec![scrutinee],
        V2Stmt::Return { value: Some(v), .. } => vec![v],
        V2Stmt::Expr { expr, .. } => vec![expr],
        _ => Vec::new(),
    }
}

/// The statement lists nested in a statement.
fn stmt_blocks(s: &V2Stmt) -> Vec<&[V2Stmt]> {
    match s {
        V2Stmt::LetSome { else_body, .. } => vec![else_body],
        V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => vec![then_body, else_body],
        V2Stmt::WithLock { body, .. }
        | V2Stmt::Defer { body, .. }
        | V2Stmt::While { body, .. }
        | V2Stmt::Block { body, .. } => vec![body],
        V2Stmt::ForEach {
            body, else_body, ..
        } => std::iter::once(body.as_slice())
            .chain(else_body.as_deref())
            .collect(),
        V2Stmt::If {
            then_body,
            else_body,
            ..
        } => vec![then_body, else_body],
        V2Stmt::Match { arms, .. } => arms.iter().map(|a| a.body.as_slice()).collect(),
        // The diverging `{ ..; return ..; }` branches of `let x = if .. / match ..`, plus any
        // closure bodies in `let _ = Anim::...play_events(|ev| { ... });`.
        V2Stmt::Let { init, .. } => {
            let mut out = crate::v2::specialize::init_blocks(init);
            out.extend(crate::v2::specialize::closure_bodies(init));
            out
        }
        V2Stmt::Expr { expr, .. } => crate::v2::specialize::closure_bodies(expr),
        _ => Vec::new(),
    }
}

fn args_exprs(args: &[CallArg]) -> impl Iterator<Item = &V2Expr> {
    args.iter().map(|a| &a.value)
}

fn subexprs(e: &V2Expr) -> Vec<&V2Expr> {
    match e {
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items.iter().collect(),
        V2Expr::Field { base, .. } => vec![base],
        V2Expr::Index { base, index, .. } => vec![base, index],
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Try { inner, .. } => vec![inner],
        V2Expr::Binary { lhs, rhs, .. } => vec![lhs, rhs],
        V2Expr::Call { callee, args, .. } => std::iter::once(callee.as_ref())
            .chain(args_exprs(args))
            .collect(),
        V2Expr::MethodCall { receiver, args, .. } => std::iter::once(receiver.as_ref())
            .chain(args_exprs(args))
            .collect(),
        V2Expr::Match {
            scrutinee, arms, ..
        } => std::iter::once(scrutinee.as_ref())
            .chain(arms.iter().map(|a| &a.value))
            .collect(),
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => vec![cond, then_value, else_value],
        _ => Vec::new(),
    }
}

fn walk_expr<'a>(e: &'a V2Expr, f: &mut dyn FnMut(&'a V2Expr)) {
    f(e);
    for c in subexprs(e) {
        walk_expr(c, f);
    }
}

fn walk_stmts<'a>(list: &'a [V2Stmt], f: &mut dyn FnMut(&'a V2Stmt)) {
    for s in list {
        f(s);
        for b in stmt_blocks(s) {
            walk_stmts(b, f);
        }
    }
}

/// Whether any expression in `list` (nested statements included) satisfies `pred`.
fn any_expr(list: &[V2Stmt], pred: &mut dyn FnMut(&V2Expr) -> bool) -> bool {
    let mut found = false;
    walk_stmts(list, &mut |s| {
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| found |= pred(x));
        }
    });
    found
}

fn is_ident(e: &V2Expr, name: &str) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == name)
}

/// Whether `.air` code names the v2 binding `name`: by its own name, or by the frame word
/// it lowers to (`__v_<name>_<n>`, which a raw block may read).
fn raw_names(code: &str, name: &str) -> bool {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w == name || let_source_name(w) == Some(name))
}

/// Whether `list` names `name` anywhere: in an expression or in raw code.
fn names_anywhere(list: &[V2Stmt], name: &str) -> bool {
    let mut raw = false;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::RawAir { code, .. } = s {
            raw |= raw_names(code, name);
        }
    });
    raw || any_expr(list, &mut |x| is_ident(x, name))
}

fn mentions_ident(e: &V2Expr, name: &str) -> Option<Span> {
    let mut at = None;
    walk_expr(e, &mut |x| {
        if at.is_none() && is_ident(x, name) {
            at = Some(x.span());
        }
    });
    at
}

/// Renders an expression as source text (`None` for forms not worth spelling out).
/// `text` as a v2 string literal, or `None` when it holds a control character v2's
/// escapes (`\"`, `\\`, `\n`, `\r`, `\t`, `\0`) do not spell.
fn v2_string(text: &str) -> Option<String> {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => return None,
            c => out.push(c),
        }
    }
    out.push('"');
    Some(out)
}

fn print_expr(e: &V2Expr) -> Option<String> {
    let child = |c: &V2Expr| -> Option<String> {
        let s = print_expr(c)?;
        Some(if matches!(c, V2Expr::Binary { .. } | V2Expr::If { .. }) {
            format!("({s})")
        } else {
            s
        })
    };
    let args = |args: &[CallArg]| -> Option<String> {
        let mut out = Vec::new();
        for a in args {
            out.push(print_expr(&a.value)?);
        }
        Some(out.join(", "))
    };
    Some(match e {
        V2Expr::Int(_, v) => v.to_string(),
        V2Expr::Bool(_, b) => b.to_string(),
        V2Expr::Str(_, s) => v2_string(s)?,
        V2Expr::Ident(_, n) => n.clone(),
        V2Expr::Path(_, segs) => segs.join("::"),
        V2Expr::Array(_, items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(print_expr(item)?);
            }
            format!("[{}]", out.join(", "))
        }
        V2Expr::Field { base, field, .. } => format!("{}.{field}", child(base)?),
        V2Expr::Index { base, index, .. } => format!("{}[{}]", child(base)?, print_expr(index)?),
        V2Expr::Deref { inner, .. } => format!("*{}", child(inner)?),
        V2Expr::MutRef { inner, .. } => format!("&mut {}", child(inner)?),
        V2Expr::Unary { op, inner, .. } => {
            let op = match op {
                V2UnaryOp::Not => "!",
                V2UnaryOp::Neg => "-",
                V2UnaryOp::AsI16 => return Some(format!("{} as i16", child(inner)?)),
            };
            format!("{op}{}", child(inner)?)
        }
        V2Expr::Binary {
            lhs,
            op: V2BinOp::FlagTest,
            rhs,
            ..
        } => {
            let receiver = match lhs.as_ref() {
                V2Expr::Unary { .. } | V2Expr::Deref { .. } | V2Expr::MutRef { .. } => {
                    format!("({})", print_expr(lhs)?)
                }
                V2Expr::Int(_, v) if *v < 0 => format!("({})", print_expr(lhs)?),
                _ => child(lhs)?,
            };
            format!("{receiver}.has_bit({})", print_expr(rhs)?)
        }
        V2Expr::Binary { lhs, op, rhs, .. } => {
            format!("{} {} {}", child(lhs)?, binop_str(*op)?, child(rhs)?)
        }
        V2Expr::Call {
            callee,
            args: a,
            type_args,
            ..
        } if type_args.is_empty() => {
            format!("{}({})", print_expr(callee)?, args(a)?)
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args: a,
            type_args,
            ..
        } if type_args.is_empty() => format!("{}.{method}({})", child(receiver)?, args(a)?),
        V2Expr::Try { inner, .. } => format!("{}?", child(inner)?),
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            let tail = match else_value.as_ref() {
                V2Expr::If { .. } => print_expr(else_value)?,
                other => format!("{{ {} }}", print_expr(other)?),
            };
            format!(
                "if {} {{ {} }} else {tail}",
                print_expr(cond)?,
                print_expr(then_value)?
            )
        }
        _ => return None,
    })
}

fn binop_str(op: V2BinOp) -> Option<&'static str> {
    Some(match op {
        V2BinOp::Or => "||",
        V2BinOp::And => "&&",
        V2BinOp::Eq => "==",
        V2BinOp::Ne => "!=",
        V2BinOp::Lt => "<",
        V2BinOp::Le => "<=",
        V2BinOp::Gt => ">",
        V2BinOp::Ge => ">=",
        V2BinOp::FlagTest => return None,
        V2BinOp::Add => "+",
        V2BinOp::Sub => "-",
        V2BinOp::Mul => "*",
        V2BinOp::Div => "/",
        V2BinOp::Mod => "%",
        V2BinOp::BitAnd => "&",
        V2BinOp::BitOr => "|",
        V2BinOp::BitXor => "^",
    })
}

/// The comparison that `!(a op b)` equals.
fn flipped(op: V2BinOp) -> Option<V2BinOp> {
    Some(match op {
        V2BinOp::Eq => V2BinOp::Ne,
        V2BinOp::Ne => V2BinOp::Eq,
        V2BinOp::Lt => V2BinOp::Ge,
        V2BinOp::Le => V2BinOp::Gt,
        V2BinOp::Gt => V2BinOp::Le,
        V2BinOp::Ge => V2BinOp::Lt,
        _ => return None,
    })
}

/// A side-effect-free place (`x`, `self.a`, `temp[2]`, `Table.e`) as text.
fn place_key(e: &V2Expr) -> Option<String> {
    match e {
        V2Expr::Ident(_, n) => Some(n.clone()),
        V2Expr::Path(_, segs) => Some(segs.join("::")),
        V2Expr::Field { base, field, .. } => Some(format!("{}.{field}", place_key(base)?)),
        V2Expr::Index { base, index, .. } => {
            let idx = match index.as_ref() {
                V2Expr::Int(_, v) => v.to_string(),
                other => place_key(other)?,
            };
            Some(format!("{}[{idx}]", place_key(base)?))
        }
        _ => None,
    }
}

/// A value a `match` arm can name: a literal, a const, or an enum path.
fn pattern_text(e: &V2Expr) -> Option<String> {
    match e {
        V2Expr::Int(_, v) => Some(v.to_string()),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => match inner.as_ref() {
            V2Expr::Int(_, v) => Some(format!("-{v}")),
            _ => None,
        },
        V2Expr::Path(_, segs) if segs.len() == 2 => Some(segs.join("::")),
        // A `match` arm takes no other identifier, not even a `const`.
        _ => None,
    }
}

/// Calls inside a `loop` that never yield (and are not shadowed by a user definition).
const NON_YIELDING_CALLS: &[&str] = &[
    "random",
    "can_afford",
    "debit_funds",
    "credit_funds",
    "play_sound",
    "stop_all_sounds",
    "refresh",
    "set_graphic",
    "set_motive_change",
    "clear_motive_changes",
    "action_label",
    "set_dynamic_sprite",
    "inc_lt",
    "dec_gt",
    "breakpoint",
    "show_string",
    "Some",
    // `expr(a > b, 0xNN)`: one comparison node.
    "expr",
];

/// Methods that never yield: among them every bitflags method, the list forms
/// (`set_all([A, B])`, [`crate::v2::ast::FLAG_LIST_METHODS`]) too.
const NON_YIELDING_METHODS: &[&str] = &[
    "is_type",
    "set",
    "clear",
    "contains",
    "intersects",
    "is_empty",
    "set_all",
    "clear_all",
    "contains_all",
    "contains_any",
    "play_sound",
    "stop_all_sounds",
    "refresh",
    "debit_funds",
    "credit_funds",
];

/// `.air` primitives a v2 builtin spells with the same operands, with that spelling.
///
/// Primitives whose v2 spelling takes different operands are left out, since a raw block
/// holding them is often the only way to say it: an unpadded `play_sound` (v2 names a
/// declared `sound`), `stop_all_sounds` and `push_interaction`
/// (v2 picks the target from the tree's context), `test_object_type` as a statement,
/// `set_to_next` outside a loop, and `stack_obj :=` (not every source has a v2 spelling).
/// `play_sound` with `pad(..)` bytes, `clear_motive_changes` and `reach` are judged operand by
/// operand in `FileLinter::raw_native_form`.
const RAW_BUILTINS: &[(&str, &str)] = &[
    ("action_string", "action_label(table, index)"),
    ("refresh", "refresh(target, mode)"),
    ("go_to_relative", "GoToRelative::at(...).run()"),
    ("run_tree_by_name", "RunTreeByName::new(...).run()"),
    ("manage_inventory", "Inventory::...run()"),
    ("show_string", "show_string(table, index)"),
    ("set_headline", "Headline::...show()"),
    ("special_effect", "SpecialEffect::...play()"),
    ("breakpoint", "breakpoint(...)"),
    ("notify_idle", "notify_out_of_idle()"),
];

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
    /// Same-file inherited template's `impl Object` hooks, by kind (for composed lifecycle pin sites).
    template_lifecycle_hooks:
        BTreeMap<crate::v2::ast::LifecycleKind, (Span, Option<crate::v2::ast::TreeFrame>)>,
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
    /// The body being linted is one a Sim runs (`self` follows `stack_obj`).
    sim_body: bool,
    /// The body being linted holds a `defer`.
    body_has_defer: bool,
    /// The `if` ending a void body, whose twin `return;` branches collapse to nothing
    /// ([`Self::if_same_then_else`]): a `return;` there would be a `needless_return`.
    void_tail: Option<Span>,
    /// How many `with lock`, `defer` or `animate` blocks the list being linted is in:
    /// a `return` there lowers through the block's own exit.
    in_block: usize,
    /// How many `cancel_on_abort` loops the list being linted is in: `single_pass_loop_ok` is
    /// false there, so `||` guards lower through `__cond`.
    in_cancel_loop: usize,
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
    raw_blocks: Vec<(Span, String)>,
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
    tokens: &'a [crate::v2::lexer::Token],
    /// Whether some `else` in the file is a name, not the keyword (see [`else_named`]).
    else_named: bool,
    /// Its `use` declarations.
    uses: &'a [crate::v2::ast::UseDecl],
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
    /// The names a block `const` (an `if` / `match` selector) or a `const` parameter binds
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
    /// In the body being linted, where each local a draw may fill is named ([`draw_sites`]).
    draw_sites: DrawSites,
    /// The body has a `raw { }` block, which may name a local [`Self::draw_sites`] does not
    /// place.
    draw_opaque: bool,
}

/// Per scratch cell, the `(line, column, writes only)` of each place a body names it.
type DrawSites = BTreeMap<String, Vec<(usize, usize, bool)>>;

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

/// Whether `o` is built `from` a template its own file does not declare. A template of the
/// same name elsewhere in the file set may not be the one its `use` imports, so only the
/// file's own template is known.
fn foreign_template(file: &V2File, o: &ObjectDecl) -> bool {
    o.from_template.as_ref().is_some_and(|(t, _)| {
        !file
            .items
            .iter()
            .any(|i| matches!(i, V2Item::Template(d) if &d.name == t))
    })
}

/// Resolves an imported template alias (`use crate::base::Base as B;`) back to its declared name.
fn resolve_imported_template_name<'a>(
    uses: &'a [crate::v2::ast::UseDecl],
    name: &'a str,
) -> &'a str {
    for u in uses {
        for item in &u.items {
            if item.alias.as_deref() == Some(name) {
                return &item.name;
            }
        }
    }
    name
}

/// The bare names a call in `file` may resolve to a user function or tree by, which then
/// takes the call over a builtin of the same name: the file's own functions and trees, the
/// names it imports (by alias when it has one, and a `std` module's `pub fn`s for its glob; see
/// [`std_glob_fns`]), and every template's members (an object may
/// extend a template of another file). `None` when a glob import other than `std::*` may bring
/// in any name, or an object extends a template the linted files do not declare (its members
/// are unknown). Another file's private methods are not visible here.
///
/// With `only`, the names a call in that object's body may resolve to: as above, but of the
/// file's objects only `only`'s members (another object's helper is not in scope there, so a
/// builtin of its name is still the builtin).
fn file_callables(
    file: &V2File,
    symbols: &Symbols,
    only: Option<&ObjectDecl>,
) -> Option<BTreeSet<String>> {
    file_callables_with(file, symbols, only, true)
}

/// [`file_callables`], with the names the file's imports bring in or not (`uses`): without
/// them, the names its own functions, trees and templates' members take, which a call resolves
/// to before any import.
fn file_callables_with(
    file: &V2File,
    symbols: &Symbols,
    only: Option<&ObjectDecl>,
    uses: bool,
) -> Option<BTreeSet<String>> {
    let unknown_template = file.items.iter().any(|item| {
        matches!(item, V2Item::Object(o)
            if only.is_none_or(|only| std::ptr::eq(o, only))
                && o.from_template.as_ref().is_some_and(|(t, _)| !symbols.template_names.contains(t)))
    });
    if unknown_template {
        return None;
    }
    // An object calls the members of the template it extends; elsewhere (a top-level function)
    // any template's may be meant.
    let mut out: BTreeSet<String> = match only {
        Some(o) => o
            .from_template
            .as_ref()
            .and_then(|(t, _)| symbols.template_fns.get(t))
            .cloned()
            .unwrap_or_default(),
        None => symbols.template_fns.values().flatten().cloned().collect(),
    };
    for u in file.uses.iter().filter(|_| uses) {
        for item in &u.items {
            if item.name == "*" {
                if u.module_path.first().map(String::as_str) != Some("std") {
                    return None;
                }
                out.extend(std_glob_fns(&u.module_path).iter().cloned());
            } else {
                out.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
            }
        }
    }
    let add_members = |members: &[ObjectMember], out: &mut BTreeSet<String>| {
        for m in members {
            match m {
                ObjectMember::Fn(f) => {
                    out.insert(f.name.clone());
                }
                ObjectMember::Tree(t) => {
                    out.insert(t.ident.clone());
                }
                _ => {}
            }
        }
    };
    for item in &file.items {
        match item {
            V2Item::Fn(f) => {
                out.insert(f.name.clone());
            }
            V2Item::Object(o) if only.is_none_or(|only| std::ptr::eq(o, only)) => {
                add_members(&o.members, &mut out);
            }
            V2Item::Template(t) if only.is_none() => add_members(&t.members, &mut out),
            _ => {}
        }
    }
    Some(out)
}

/// The names a call in `file` may run an inline helper by: its own plain `fn`s (objects'
/// and templates' too) and the names it imports by name from a non-`std` module. `None` when
/// it globs a non-`std` module, which may bring any name.
fn file_inline_helpers(file: &V2File) -> Option<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for u in &file.uses {
        let is_std = u.module_path.first().is_some_and(|m| m == "std");
        for item in &u.items {
            if item.name == "*" && !is_std {
                return None;
            }
            // A `std` item under another name is not followed by name (`animate as spin`
            // still lands events in word 0): taken as a helper.
            match (&item.alias, is_std) {
                (Some(a), _) => {
                    out.insert(a.clone());
                }
                (None, false) => {
                    out.insert(item.name.clone());
                }
                (None, true) => {}
            }
        }
    }
    let add_members = |members: &[ObjectMember], out: &mut BTreeSet<String>| {
        for m in members {
            if let ObjectMember::Fn(f) = m {
                out.insert(f.name.clone());
            }
        }
    };
    for item in &file.items {
        match item {
            V2Item::Fn(f) => {
                out.insert(f.name.clone());
            }
            V2Item::Object(o) => add_members(&o.members, &mut out),
            V2Item::Template(t) => add_members(&t.members, &mut out),
            _ => {}
        }
    }
    Some(out)
}

/// Whether `file` imports from a non-`std` module: an imported template may bring routing
/// slots and members the file does not show.
fn file_has_foreign_uses(file: &V2File) -> bool {
    file.uses
        .iter()
        .any(|u| u.module_path.first().is_none_or(|m| m != "std"))
}

/// The routing slot names `file` declares in an object or template: `to(name)` of one is that
/// slot, even where a parameter has the name too.
fn file_slot_names(file: &V2File) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let add_members = |members: &[ObjectMember], out: &mut BTreeSet<String>| {
        for m in members {
            if let ObjectMember::Slot(s) = m {
                out.insert(s.name.clone());
            }
        }
    };
    for item in &file.items {
        match item {
            V2Item::Object(o) => add_members(&o.members, &mut out),
            V2Item::Template(t) => add_members(&t.members, &mut out),
            _ => {}
        }
    }
    out
}

/// The `extern mod` names `file` declares (at the top level or in an object or template).
fn file_extern_mods(file: &V2File) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let add_members = |members: &[ObjectMember], out: &mut BTreeSet<String>| {
        for m in members {
            if let ObjectMember::ExternMod(e) = m {
                out.insert(e.name.clone());
            }
        }
    };
    for item in &file.items {
        match item {
            V2Item::ExternMod(e) => {
                out.insert(e.name.clone());
            }
            V2Item::Object(o) => add_members(&o.members, &mut out),
            V2Item::Template(t) => add_members(&t.members, &mut out),
            _ => {}
        }
    }
    out
}

/// The [`REL_TRY_HELPERS`] a bare call in `file` surely resolves to in `std::rel` under its
/// own name: imported by name (unaliased) or by a `use std::rel::*;`, and brought by no other
/// import or declaration. A name imported by name wins over a glob's, as in the compiler's
/// scopes, so a glob of a user module (which may bring any name) drops only the names the
/// `std::rel` glob brought.
fn file_std_rel_try(file: &V2File) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    let mut globbed = BTreeSet::new();
    let mut renamed = BTreeSet::new();
    for u in file.uses.iter().filter(|u| u.module_path == ["std", "rel"]) {
        for item in &u.items {
            if item.name == "*" {
                globbed.extend(REL_TRY_HELPERS.iter().map(|&h| h.to_owned()));
            } else if let Some(alias) = item.alias.as_ref().filter(|a| **a != item.name) {
                // `use std::rel::try_lifetime as try_daily`: the call names another helper.
                renamed.insert(alias.clone());
            } else if REL_TRY_HELPERS.contains(&item.name.as_str()) {
                named.insert(item.name.clone());
            }
        }
    }
    // A name another import may bring (a glob of a user module brings any), or a function
    // or tree the file declares, makes the call another's.
    for u in file.uses.iter().filter(|u| u.module_path != ["std", "rel"]) {
        for item in &u.items {
            if item.name == "*" {
                if u.module_path.first().is_some_and(|m| m == "std") {
                    let fns = std_glob_fns(&u.module_path);
                    named.retain(|h| !fns.contains(h));
                    globbed.retain(|h| !fns.contains(h));
                } else {
                    globbed.clear();
                }
            } else {
                renamed.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
            }
        }
    }
    // Declarations are judged per body, against the callables in its scope
    // ([`FileLinter::std_rel_sure`]).
    named
        .into_iter()
        .chain(globbed)
        .filter(|h| !renamed.contains(h))
        .collect()
}

/// Whether `RelColumn` in `file` surely is `std::engine`'s: imported from it by name
/// (unaliased) or by its glob, and neither declared by the file (as any item or member) nor
/// brought by another import.
fn file_std_rel_column(file: &V2File) -> bool {
    const NAME: &str = "RelColumn";
    let imported = file.uses.iter().any(|u| {
        u.module_path == ["std", "engine"]
            && u.items
                .iter()
                .any(|i| i.name == "*" || (i.name == NAME && i.alias.is_none()))
    });
    let other_import = file.uses.iter().any(|u| {
        u.module_path != ["std", "engine"]
            && u.items.iter().any(|i| {
                (i.name == "*" && u.module_path.first().is_none_or(|m| m != "std"))
                    || i.alias.as_ref().unwrap_or(&i.name) == NAME
            })
    });
    let declares = |members: &[ObjectMember]| {
        members.iter().any(|m| match m {
            ObjectMember::Enum(e) => e.name == NAME,
            ObjectMember::Bitflags(b) => b.name == NAME,
            ObjectMember::Const(c) => c.name == NAME,
            _ => false,
        })
    };
    let declared = file.items.iter().any(|item| match item {
        V2Item::Enum(e) => e.name == NAME,
        V2Item::Bitflags(b) => b.name == NAME,
        V2Item::Const(c) => c.name == NAME,
        V2Item::Object(o) => declares(&o.members),
        V2Item::Template(t) => declares(&t.members),
        _ => false,
    });
    imported && !other_import && !declared
}

fn file_sure_callables(file: &V2File) -> BTreeSet<String> {
    let mut out = declared_callables(&file.items);
    for u in &file.uses {
        for item in &u.items {
            if item.name == "*" {
                out.extend(std_glob_fns(&u.module_path).iter().cloned());
            } else {
                out.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
            }
        }
    }
    out
}

/// The functions and trees a file declares, at top level and in its objects and templates.
fn declared_callables(items: &[V2Item]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for item in items {
        let members = match item {
            V2Item::Fn(f) => {
                out.insert(f.name.clone());
                continue;
            }
            V2Item::Object(o) => &o.members,
            V2Item::Template(t) => &t.members,
            _ => continue,
        };
        for m in members {
            match m {
                ObjectMember::Fn(f) => {
                    out.insert(f.name.clone());
                }
                ObjectMember::Tree(t) => {
                    out.insert(t.ident.clone());
                }
                _ => {}
            }
        }
    }
    out
}

/// A file's object and template states by name, with their type (`None` when two
/// declarations disagree).
fn file_consts(file: &V2File) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for item in &file.items {
        match item {
            V2Item::Const(c) => {
                out.insert(c.name.clone());
            }
            V2Item::Object(o) => {
                for m in &o.members {
                    if let ObjectMember::Const(c) = m {
                        out.insert(c.name.clone());
                    }
                }
            }
            V2Item::Template(t) => {
                for m in &t.members {
                    if let ObjectMember::Const(c) = m {
                        out.insert(c.name.clone());
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The enum and bitflags types and the states an object's body sees as members.
struct BodyScope {
    types: BTreeSet<String>,
    states: BTreeSet<String>,
}

/// The members object `o` sees: its own and its template's. `None` when the template is
/// not in `file`: its members are unknown here.
fn body_scope(file: &V2File, o: &ObjectDecl) -> Option<BodyScope> {
    let mut members = vec![o.members.as_slice()];
    if let Some((t, _)) = &o.from_template {
        let template = file.items.iter().find_map(|item| match item {
            V2Item::Template(d) if d.name == *t => Some(d),
            _ => None,
        })?;
        members.push(&template.members);
    }
    Some(BodyScope {
        types: members.iter().flat_map(|m| member_type_names(m)).collect(),
        states: members
            .iter()
            .flat_map(|m| m.iter())
            .filter_map(|m| match m {
                ObjectMember::State(st) => Some(st.name.clone()),
                _ => None,
            })
            .collect(),
    })
}

/// Whether `raw` is the cell `root.cell[..]` as written, spaces aside: not
/// `(root).cell[..]`, whose range would start inside the parentheses.
fn cell_text_is(raw: &str, root: &str, cell: &str) -> bool {
    let blank = |t: &str| t.trim_start_matches([' ', '\t', '\r']).to_owned();
    let Some(rest) = raw.strip_prefix(root).map(blank) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix('.').map(blank) else {
        return false;
    };
    rest.strip_prefix(cell)
        .map(blank)
        .is_some_and(|rest| rest.starts_with('['))
}

fn file_states(file: &V2File) -> BTreeMap<String, Option<StateType>> {
    let mut out: BTreeMap<String, Option<StateType>> = BTreeMap::new();
    for item in &file.items {
        let members = match item {
            V2Item::Object(o) => &o.members,
            V2Item::Template(t) => &t.members,
            _ => continue,
        };
        for m in members {
            if let ObjectMember::State(st) = m {
                out.entry(st.name.clone())
                    .and_modify(|t| {
                        if t.as_ref() != Some(&st.ty) {
                            *t = None;
                        }
                    })
                    .or_insert_with(|| Some(st.ty.clone()));
            }
        }
    }
    out
}

/// The enums a file can name: its own declarations, then its `use` imports (under their
/// alias) as the module loader resolves them. A name declared twice with different
/// variants maps to `None`. Imports are left out when the file's imports do not resolve
/// (no pack on disk), since a same-named enum elsewhere may not be the one imported.
fn file_enums(input: &LintInput, file: &V2File) -> BTreeMap<String, Option<Vec<String>>> {
    let mut local = BTreeMap::new();
    let mut add = |e: &crate::v2::ast::EnumDecl| {
        let names = e.variants.iter().map(|v| v.name.clone()).collect();
        merge_enum(&mut local, &e.name, Some(names));
    };
    for item in &file.items {
        let members = match item {
            V2Item::Enum(e) => {
                add(e);
                continue;
            }
            V2Item::Object(o) => &o.members,
            V2Item::Template(t) => &t.members,
            _ => continue,
        };
        for m in members {
            if let ObjectMember::Enum(e) = m {
                add(e);
            }
        }
    }
    if file.uses.is_empty() {
        return local;
    }
    let resolved = match (&input.path, &input.pack_dir) {
        (Some(path), Some(pack)) => crate::v2::resolve_v2_file(path, Some(pack)).ok(),
        _ => None,
    };
    let Some(resolved) = resolved else {
        return local;
    };
    for u in &file.uses {
        for item in &u.items {
            let name = item.alias.as_deref().unwrap_or(&item.name);
            if local.contains_key(name) {
                continue;
            }
            if let Some((_, e)) = resolved.enums.get(name) {
                let names = e.variants.iter().map(|v| v.name.clone()).collect();
                local.insert(name.to_owned(), Some(names));
            }
        }
    }
    local
}

/// An `.air` integer literal: decimal or `0x` hex, maybe negative, with `_` separators.
fn air_literal(v: &str) -> Option<i64> {
    let v = v.trim();
    let (neg, digits) = v.strip_prefix('-').map_or((false, v), |d| (true, d));
    if digits.is_empty() || digits.starts_with(['_', '-', '+']) {
        return None;
    }
    // As the `.air` lexer reads them: digits (and `_` separators) only, so no sign after
    // `0x` or a leading `+`, which Rust's parsers would accept.
    let body = |text: &str, radix: u32| {
        text.starts_with(|c: char| c.is_digit(radix))
            && text.chars().all(|c| c == '_' || c.is_digit(radix))
    };
    let n = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) if body(hex, 16) => i64::from_str_radix(&hex.replace('_', ""), 16).ok()?,
        Some(_) => return None,
        None if body(digits, 10) => digits.replace('_', "").parse().ok()?,
        None => return None,
    };
    if neg { n.checked_neg() } else { Some(n) }
}

/// Whether the operands of raw `.air` primitive `word` (`args` is the text after its name)
/// have a v2 spelling: `name()` for argless ones, otherwise only `key: <literal>` pairs, and
/// none of the flag bits that make the VM read an operand from a local slot.
fn native_operands(word: &str, args: &str) -> bool {
    let Some(inner) = args.strip_prefix('(').and_then(|a| a.strip_suffix(')')) else {
        return false;
    };
    let inner = inner.trim();
    if matches!(word, "notify_idle" | "breakpoint") {
        return inner.is_empty();
    }
    let literal = air_literal;
    !inner.is_empty()
        && inner.split(',').all(|arg| {
            let Some((key, value)) = arg.split_once(':') else {
                return false;
            };
            let Some(&(_, _, kind)) = PRIM_OPERANDS
                .iter()
                .find(|(w, k, _)| *w == word && *k == key.trim())
            else {
                return false;
            };
            let value = value.trim();
            match (kind, literal(value)) {
                (Operand::Range(lo, hi), Some(n)) => (lo..=hi).contains(&n),
                // `special_effect` flag 0x20 reads the duration from a local.
                (Operand::Flags(lo, hi), Some(n)) => (lo..=hi).contains(&n) && n & 0x20 == 0,
                (Operand::Bool, None) => matches!(value, "true" | "false"),
                _ => false,
            }
        })
}

/// `.air` text with its whitespace removed, or `None` when whitespace separates two word
/// characters (`1 2`, `scope(1 2, 0)`: two tokens, which removing the space would read as
/// one) or follows a `-` (`- 2`, which the `.air` lexer does not read as `-2`).
fn compact_air(text: &str) -> Option<String> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut gap = false;
    for c in text.chars() {
        if c.is_whitespace() {
            gap = true;
            continue;
        }
        // `- 2` is not `-2`: the `.air` lexer reads a sign only next to its digits.
        if gap
            && out
                .chars()
                .last()
                .is_some_and(|p| p == '-' || (word(c) && word(p)))
        {
            return None;
        }
        gap = false;
        out.push(c);
    }
    Some(out)
}

/// What a v2 builtin accepts for one named operand.
#[derive(Clone, Copy)]
enum Operand {
    Range(i64, i64),
    /// A flags operand of `special_effect` (bit `0x20` reads a local).
    Flags(i64, i64),
    Bool,
}

/// `(.air primitive, operand key, what the v2 builtin accepts)`, mirroring the v2 lowering's
/// one-to-one builtins. A key not listed (such as `set_headline`'s `local`) is not judged.
const PRIM_OPERANDS: &[(&str, &str, Operand)] = &[
    ("run_tree_by_name", "table", Operand::Range(0, 65535)),
    ("run_tree_by_name", "index", Operand::Range(0, 255)),
    ("run_tree_by_name", "mode", Operand::Range(0, 255)),
    ("run_tree_by_name", "global", Operand::Bool),
    ("go_to_relative", "location", Operand::Range(-128, 127)),
    ("go_to_relative", "facing", Operand::Range(0, 255)),
    ("go_to_relative", "options", Operand::Range(0, 255)),
    ("manage_inventory", "op", Operand::Range(0, 255)),
    ("manage_inventory", "kind", Operand::Range(0, 255)),
    ("manage_inventory", "flags", Operand::Range(0, 65535)),
    ("manage_inventory", "guid", Operand::Range(0, 0xFFFF_FFFF)),
    // v2 names the target `self` / `stack_obj`, or `0` / `1`.
    ("refresh", "target", Operand::Range(0, 1)),
    ("refresh", "mode", Operand::Range(0, 65535)),
    ("action_string", "table", Operand::Range(0, 65535)),
    ("action_string", "index", Operand::Range(0, 255)),
    ("show_string", "table", Operand::Range(0, 65535)),
    ("show_string", "index", Operand::Range(0, 65535)),
    ("set_headline", "kind", Operand::Range(0, 255)),
    ("set_headline", "index", Operand::Range(0, 255)),
    ("set_headline", "duration", Operand::Range(-32768, 32767)),
    ("set_headline", "options", Operand::Range(0, 65535)),
    ("set_headline", "stack_obj", Operand::Bool),
    ("special_effect", "duration", Operand::Range(-32768, 32767)),
    ("special_effect", "kind", Operand::Range(0, 255)),
    ("special_effect", "size", Operand::Range(0, 255)),
    ("special_effect", "flags", Operand::Flags(0, 255)),
    ("special_effect", "str_index", Operand::Range(0, 255)),
];

/// `.air` text with its comments (`//`, `#`, nested `/* */`) replaced by a space; strings
/// are kept as they are.
/// `code` with its `.air` comments and string literals blanked to spaces.
fn air_code_only(code: &str) -> String {
    let mut outside = String::new();
    let (mut quoted, mut escaped) = (false, false);
    for c in blank_air_comments(code).chars() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
            outside.push(if c == '\n' { c } else { ' ' });
        } else {
            quoted = c == '"';
            outside.push(if quoted { ' ' } else { c });
        }
    }
    outside
}

/// The identifier-like words of `.air` text.
/// The names `.air` code may read a v2 constant by: every word except a field (after
/// `.`) and the block's own constant declarations. `const K = ..;` declares the block's
/// own `K`, which every bare `K` in the block then means; `const K.e = ..` declares the
/// block's `K.e` (so `K.e` there is not the v2 `K`, but a bare `K` is); `const[K]` and
/// `x.const` declare nothing.
fn air_name_uses(code: &str) -> Vec<&str> {
    let bytes = code.as_bytes();
    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let prev = |at: usize| code[..at].trim_end().bytes().last();
    let mut words: Vec<(usize, &str)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if is_word(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_word(bytes[i]) {
                i += 1;
            }
            words.push((start, &code[start..i]));
        } else {
            i += 1;
        }
    }
    // The member after `K.`, if any.
    let member = |at: usize, name: &str| {
        let rest = code[at + name.len()..]
            .trim_start()
            .strip_prefix('.')?
            .trim_start();
        let end = rest.bytes().position(|c| !is_word(c)).unwrap_or(rest.len());
        (end > 0).then(|| &rest[..end])
    };
    let mut own = BTreeSet::new();
    let mut own_members = BTreeSet::new();
    let mut declaring = BTreeSet::new();
    for pair in words.windows(2) {
        let [(keyword_at, keyword), (name_at, name)] = pair else {
            continue;
        };
        // `x.const` is a field, and `const[K]` reads `K`.
        if *keyword != "const" || prev(*keyword_at) == Some(b'.') || prev(*name_at) == Some(b'[') {
            continue;
        }
        declaring.insert(*name_at);
        if let Some(m) = member(*name_at, name) {
            own_members.insert((*name, m));
            continue;
        }
        let rest = code[name_at + name.len()..].trim_start();
        if rest.starts_with('=') && !rest.starts_with("==") {
            own.insert(*name);
        }
    }
    words
        .into_iter()
        .filter(|(at, w)| {
            prev(*at) != Some(b'.')
                && !declaring.contains(at)
                && !own.contains(w)
                && !member(*at, w).is_some_and(|m| own_members.contains(&(*w, m)))
        })
        .map(|(_, w)| w)
        .collect()
}

/// The words of `.air` code (comments and strings already blanked) that follow a `.` or a
/// `::`: fields, and the entries of `Table.entry` / `Table::entry` BCON paths.
fn air_members(code: &str) -> Vec<&str> {
    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !is_word(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && is_word(bytes[i]) {
            i += 1;
        }
        let before = code[..start].trim_end();
        let path = before.ends_with("::") || (before.ends_with('.') && !before.ends_with(".."));
        if path && !bytes[start].is_ascii_digit() {
            out.push(&code[start..i]);
        }
    }
    out
}

fn air_words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
}

/// `code` with its `.air` comments (`# ..`, `// ..`, `/* .. */`, nested) blanked to
/// spaces, newlines kept: the same length, so offsets into it are offsets into `code`.
fn blank_air_comments(code: &str) -> String {
    let b = code.as_bytes();
    let mut out = b.to_vec();
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for c in &mut out[from..to] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
    };
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b'#' => {
                let end = code[i..].find('\n').map_or(b.len(), |e| i + e);
                blank(&mut out, i, end);
                i = end;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = code[i..].find('\n').map_or(b.len(), |e| i + e);
                blank(&mut out, i, end);
                i = end;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                // `.air` block comments do not nest: the first `*/` ends one.
                let start = i;
                let end = code[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
                blank(&mut out, start, end);
                i = end;
            }
            _ => i += 1,
        }
    }
    // Only ASCII bytes were replaced, by ASCII spaces, so whole characters went.
    String::from_utf8(out).unwrap_or_else(|_| code.to_owned())
}

fn strip_air_comments(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                let mut escaped = false;
                for s in chars.by_ref() {
                    out.push(s);
                    if escaped {
                        escaped = false;
                    } else if s == '\\' {
                        escaped = true;
                    } else if s == '"' {
                        break;
                    }
                }
            }
            '#' => {
                chars.by_ref().find(|&s| s == '\n');
                out.push('\n');
            }
            '/' if chars.peek() == Some(&'/') => {
                chars.by_ref().find(|&s| s == '\n');
                out.push('\n');
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut depth = 1usize;
                while depth > 0 {
                    match chars.next() {
                        Some('/') if chars.peek() == Some(&'*') => {
                            chars.next();
                            depth += 1;
                        }
                        Some('*') if chars.peek() == Some(&'/') => {
                            chars.next();
                            depth -= 1;
                        }
                        Some(_) => {}
                        None => break,
                    }
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out
}

/// `.air` text (comments already stripped) with each string literal's contents blanked, so
/// a label such as `"bcon[INDEX]"` reads no BCON.
fn blank_air_strings(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '"' {
            let mut escaped = false;
            for s in chars.by_ref() {
                if escaped {
                    escaped = false;
                } else if s == '\\' {
                    escaped = true;
                } else if s == '"' {
                    out.push(s);
                    break;
                }
                out.push(' ');
            }
        }
    }
    out
}

/// Whether `.air` text indexes `word` by number (`word[`, spaces allowed before the `[`).
/// The BCON addresses `.air` code reads by number: `bcon[N]` / `const[N]`, the table-and-entry
/// forms `bcon[T:E]` / `bcon[T,E]` (address `(T << 7) | E`), and `scope(26, N)`; and whether
/// it reads one at an index it does not write as a number (then any address may be read).
fn raw_bcon_reads(code: &str) -> (BTreeSet<i64>, bool) {
    let code = &blank_air_strings(&strip_air_comments(code));
    let mut numbers = BTreeSet::new();
    let mut dynamic = false;
    let word_at = |at: usize| {
        !code[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    };
    for word in ["bcon", "const"] {
        for (at, _) in code.match_indices(word) {
            if !word_at(at) {
                continue;
            }
            // `bcon.Name` is read by name; `const NAME = ..` declares a block constant.
            let Some(rest) = code[at + word.len()..].trim_start().strip_prefix('[') else {
                continue;
            };
            let index = rest.split(']').next().unwrap_or("");
            let parts: Vec<Option<i64>> = index.split([':', ',']).map(air_int).collect();
            match parts.as_slice() {
                [Some(n)] => {
                    numbers.insert(*n);
                }
                [Some(table), Some(entry)] => {
                    numbers.insert((table << 7) | entry);
                }
                _ => dynamic = true,
            }
        }
    }
    for (at, _) in code.match_indices("scope") {
        if !word_at(at) {
            continue;
        }
        let Some(rest) = code[at + "scope".len()..].trim_start().strip_prefix('(') else {
            continue;
        };
        let args: Vec<&str> = rest.split(')').next().unwrap_or("").split(',').collect();
        match args.as_slice() {
            [s, i] if air_int(s) == Some(26) => match air_int(i) {
                Some(n) => {
                    numbers.insert(n);
                }
                None => dynamic = true,
            },
            [s, _] if air_int(s).is_some() => {}
            _ => dynamic = true,
        }
    }
    (numbers, dynamic)
}

/// An `.air` integer literal: decimal or `0x` hex, with an optional `-`. A word that does
/// not start with a digit (`_16896`) is a name, not a literal.
fn air_int(text: &str) -> Option<i64> {
    let text = text.trim();
    let (neg, digits) = match text.strip_prefix('-') {
        Some(d) => (true, d.trim_start()),
        None => (false, text),
    };
    if !digits.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let n = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => i64::from_str_radix(&hex.replace('_', ""), 16).ok()?,
        None => digits.replace('_', "").parse().ok()?,
    };
    Some(if neg { -n } else { n })
}

fn raw_indexes(code: &str, word: &str) -> bool {
    let code = &strip_air_comments(code);
    code.match_indices(word).any(|(at, _)| {
        let before = code[..at].chars().next_back();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
            && code[at + word.len()..].trim_start().starts_with('[')
    })
}

/// Records `name`'s variants, or `None` once two declarations of it disagree.
fn merge_enum(
    map: &mut BTreeMap<String, Option<Vec<String>>>,
    name: &str,
    variants: Option<Vec<String>>,
) {
    map.entry(name.to_owned())
        .and_modify(|e| {
            if *e != variants {
                *e = None;
            }
        })
        .or_insert(variants);
}

/// What kind of body a statement list is.
#[derive(Clone, Copy)]
struct BodyCx {
    /// A Sim acts on this object: `self` follows `stack_obj`.
    sim: bool,
}

impl FileLinter<'_> {
    /// Whether a bare call to `name` in this file may resolve to a user function or tree,
    /// which takes it over a builtin of the same name.
    fn user_fn(&self, name: &str) -> bool {
        self.callables
            .as_ref()
            .is_none_or(|names| names.contains(name))
    }

    /// Whether a bare call to `name` in the body being linted surely is `std::rel`'s
    /// [`REL_TRY_HELPERS`] one: the file imports it under its own name, and no function or
    /// tree in the body's scope (the file's, its object's members, the template it extends)
    /// takes the name first. A template the linted files do not declare may bring any name.
    fn std_rel_sure(&self, name: &str) -> bool {
        self.std_rel_try.contains(name)
            && self
                .own_callables
                .as_ref()
                .is_some_and(|own| !own.contains(name))
    }

    /// Whether a bare call to `name` in this file surely resolves to a user function or
    /// tree. A rule that reports more when a call is a user's (a read of an unassigned
    /// local) asks this, not [`Self::user_fn`].
    fn sure_user_fn(&self, name: &str) -> bool {
        self.sure_callables.contains(name)
    }

    #[allow(clippy::too_many_arguments)]
    fn emit(
        &mut self,
        rule_name: &'static str,
        at: Span,
        message: String,
        help: Option<String>,
        suggestion: Option<String>,
        note: Option<String>,
    ) {
        self.emit_with_fix(rule_name, at, message, help, suggestion, note, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_with_fix(
        &mut self,
        rule_name: &'static str,
        at: Span,
        message: String,
        help: Option<String>,
        suggestion: Option<String>,
        note: Option<String>,
        fix: Option<LintFix>,
    ) {
        let severity = rule(rule_name).map_or(Severity::Warning, |r| r.severity);
        self.diags.push(LintDiagnostic {
            rule: rule_name,
            severity,
            file: self.file.to_owned(),
            line: at.line,
            column: at.column,
            message,
            help,
            suggestion,
            note,
            fix,
        });
    }

    /// Source text from `at` to the end of its line.
    fn text_at(&self, at: Span) -> &str {
        self.lines
            .get(at.line.wrapping_sub(1))
            .and_then(|l| l.get(at.column.saturating_sub(1)..))
            .unwrap_or("")
    }

    fn lint_file(&mut self, file: &V2File) {
        for item in &file.items {
            self.air_consts = air_consts(file, &[]);
            self.guid_scope = guid_scope(file, None);
            self.me_bcon = self.symbols.bcon_names.contains("me");
            match item {
                V2Item::Fn(f) => self.lint_fn(f),
                V2Item::Const(c) if !c.is_pub => self.unused_const(c),
                // A template from another file may read the entry too.
                V2Item::ExternBcon(b)
                    if !b.is_pub
                        && !file.items.iter().any(
                            |i| matches!(i, V2Item::Object(o) if foreign_template(file, o)),
                        ) =>
                {
                    self.unused_extern_bcon(b);
                }
                V2Item::Object(o) => {
                    self.object = Some(o.name.clone());
                    self.object_template = o.from_template.as_ref().map(|(t, _)| t.clone());
                    self.foreign_template = foreign_template(file, o);
                    self.object_template_params = match &o.from_template {
                        None => Some(BTreeSet::new()),
                        Some((t, _)) => {
                            if let Some(tpl) = file.items.iter().find_map(|i| match i {
                                V2Item::Template(d) if d.name == *t => Some(d),
                                _ => None,
                            }) {
                                Some(
                                    tpl.members
                                        .iter()
                                        .filter_map(|m| match m {
                                            ObjectMember::Param(p) => Some(p.name.clone()),
                                            _ => None,
                                        })
                                        .collect(),
                                )
                            } else {
                                let resolved = resolve_imported_template_name(&file.uses, t);
                                if self.symbols.template_names.contains(resolved) {
                                    Some(
                                        self.symbols
                                            .template_params
                                            .get(resolved)
                                            .cloned()
                                            .unwrap_or_default(),
                                    )
                                } else {
                                    None
                                }
                            }
                        }
                    };
                    self.object_template_states = match &o.from_template {
                        None => Some(Vec::new()),
                        Some((t, _)) => {
                            if let Some(tpl) = file.items.iter().find_map(|i| match i {
                                V2Item::Template(d) if d.name == *t => Some(d),
                                _ => None,
                            }) {
                                Some(
                                    tpl.members
                                        .iter()
                                        .filter_map(|m| match m {
                                            ObjectMember::State(s) => {
                                                Some((s.name.clone(), s.slot.map(|(_, n)| n)))
                                            }
                                            _ => None,
                                        })
                                        .collect(),
                                )
                            } else {
                                let resolved = resolve_imported_template_name(&file.uses, t);
                                if self.symbols.template_names.contains(resolved) {
                                    Some(
                                        self.symbols
                                            .template_states
                                            .get(resolved)
                                            .cloned()
                                            .unwrap_or_default(),
                                    )
                                } else {
                                    None
                                }
                            }
                        }
                    };
                    self.body_scope = body_scope(file, o);
                    let file_wide = std::mem::replace(
                        &mut self.callables,
                        file_callables(file, self.symbols, Some(o)),
                    );
                    let own_file_wide = std::mem::replace(
                        &mut self.own_callables,
                        file_callables_with(file, self.symbols, Some(o), false),
                    );
                    // A template from another module may declare a BCON table `me`.
                    self.me_bcon |= o
                        .from_template
                        .as_ref()
                        .is_some_and(|(t, _)| !self.symbols.template_names.contains(t));
                    let load_strings = |members: &[ObjectMember], this: &mut Self| {
                        for m in members {
                            if let ObjectMember::Strings(s) = m {
                                let entries: Vec<String> =
                                    s.entries.iter().map(|(_, _, t)| t.clone()).collect();
                                if s.id == 301 {
                                    this.dialog_strings = entries.clone();
                                }
                                this.tables.insert(i64::from(s.id), entries.clone());
                                this.string_tables_by_name
                                    .insert(s.name.clone(), (s.id, entries));
                            }
                        }
                    };
                    self.template_lifecycle_hooks.clear();
                    if let Some((t, _)) = &o.from_template
                        && let Some(tpl) = file.items.iter().find_map(|i| match i {
                            V2Item::Template(d) if d.name == *t => Some(d),
                            _ => None,
                        })
                    {
                        load_strings(&tpl.members, self);
                        for m in &tpl.members {
                            if let ObjectMember::ImplObject(imp) = m {
                                for h in &imp.hooks {
                                    self.template_lifecycle_hooks
                                        .insert(h.kind, (h.span, h.frame.clone()));
                                }
                            }
                        }
                    }
                    load_strings(&o.members, self);
                    self.air_consts = air_consts(file, &o.members);
                    self.guid_scope = guid_scope(file, Some(o));
                    self.lint_members(&o.members, false);
                    self.template_lifecycle_hooks.clear();
                    self.callables = file_wide;
                    self.own_callables = own_file_wide;
                    self.object = None;
                    self.object_template = None;
                    self.object_template_params = None;
                    self.object_template_states = None;
                    self.foreign_template = false;
                    self.body_scope = None;
                    self.string_tables_by_name.clear();
                    self.dialog_strings.clear();
                    self.tables.clear();
                }
                V2Item::Template(t) => {
                    for m in &t.members {
                        if let ObjectMember::Strings(s) = m {
                            let entries: Vec<String> =
                                s.entries.iter().map(|(_, _, text)| text.clone()).collect();
                            if s.id == 301 {
                                self.dialog_strings = entries.clone();
                            }
                            self.tables.insert(i64::from(s.id), entries.clone());
                            self.string_tables_by_name
                                .insert(s.name.clone(), (s.id, entries));
                        }
                    }
                    self.air_consts = air_consts(file, &t.members);
                    self.lint_members(&t.members, true);
                    self.string_tables_by_name.clear();
                    self.dialog_strings.clear();
                    self.tables.clear();
                }
                _ => {}
            }
        }
    }

    fn lint_fn(&mut self, f: &FnDecl) {
        let sim = f.params.iter().any(|p| p.ty == V2Type::Sim);
        // An inline helper runs in its caller's context: only its own Sim parameters are
        // known to be the Sim.
        self.enter_context(
            f.params
                .iter()
                .filter(|p| p.ty == V2Type::Sim)
                .map(|p| p.name.as_str()),
            false,
            false,
        );
        self.bind(
            f.params
                .iter()
                .filter(|p| p.ty != V2Type::Sim)
                .map(|p| p.name.as_str()),
        );
        let unbuilt = std::mem::replace(&mut self.unbuilt, true);
        self.void_tail = f
            .return_type
            .is_none()
            .then(|| tail_if(&f.body, None))
            .flatten();
        self.lint_body(&f.body, BodyCx { sim });
        self.void_tail = None;
        if f.return_type.is_none() {
            self.needless_return(&f.body, None);
        }
        self.unbuilt = unbuilt;
        if f.return_type == Some(V2Type::Bool) && !f.is_pub {
            self.always_returns_const(&f.name, f.span, &f.body, None);
        }
        self.leave_context();
    }

    /// Sets the Sim names (`sims`, plus `me` when `me_is_sim`) and whether `me` is the
    /// object (`object_me`) for the body about to be linted.
    fn enter_context<'n>(
        &mut self,
        sims: impl Iterator<Item = &'n str>,
        me_is_sim: bool,
        object_me: bool,
    ) {
        self.sims = sims.map(str::to_owned).collect();
        self.sim_bindings = self.sims.iter().cloned().collect();
        if me_is_sim && !self.me_bcon {
            self.sims.push("me".to_owned());
        }
        self.object_me = object_me && !self.me_bcon;
        self.object_tree = object_me;
    }

    /// Records names the body being linted binds itself.
    fn bind<'n>(&mut self, names: impl Iterator<Item = &'n str>) {
        for name in names {
            self.bind_name(name, false);
        }
    }

    /// Binds `name` from here to the end of its scope: a `lot.objects()` loop handle or
    /// not (a new binding of a handle's name hides it).
    fn bind_name(&mut self, name: &str, loop_handle: bool) {
        self.bound.insert(name.to_owned());
        if loop_handle {
            self.loop_handles.insert(name.to_owned());
        } else {
            self.loop_handles.remove(name);
        }
    }

    /// The names in scope, to restore when a scope ends.
    fn scope(&self) -> (BTreeSet<String>, BTreeSet<String>) {
        (self.bound.clone(), self.loop_handles.clone())
    }

    fn restore_scope(&mut self, (bound, loop_handles): (BTreeSet<String>, BTreeSet<String>)) {
        self.bound = bound;
        self.loop_handles = loop_handles;
    }

    /// Whether `root` names an object whose flag words read as engine words: `stack_obj`,
    /// or a `lot.objects()` loop handle (a handle of a typed object may have a state of
    /// the name, which this file does not show).
    fn engine_flag_root(&self, root: &str) -> bool {
        !self.bound.contains(root)
            || root == "stack_obj"
            // A BCON table of the name takes `o.entry` from the handle.
            || (self.loop_handles.contains(root) && !self.symbols.bcon_names.contains(root))
    }

    fn leave_context(&mut self) {
        self.sims.clear();
        self.sim_bindings.clear();
        self.object_me = false;
        self.object_tree = false;
        self.bound.clear();
        self.loop_handles.clear();
    }

    fn lint_members(&mut self, members: &[ObjectMember], template: bool) {
        let (unbuilt, in_template) = (self.unbuilt, self.in_template);
        self.unbuilt |= template;
        self.in_template |= template;
        self.lint_members_inner(members, template);
        self.unbuilt = unbuilt;
        self.in_template = in_template;
    }

    fn lint_members_inner(&mut self, members: &[ObjectMember], template: bool) {
        // Compute effective attribute slot indices for `state` declarations (matching
        // `allocate_state_slots` across merged template + object declarations) so unslotted
        // `state` fields still receive credit for `attr[N]` / `self.attr[N]` reads.
        let mut state_slots: BTreeMap<&str, i64> = BTreeMap::new();
        if !template {
            let mut used_slots = BTreeSet::new();
            let mut tpl_unslotted = 0usize;
            if let Some(tpl_states) = &self.object_template_states {
                for (_, slot) in tpl_states {
                    if let Some(n) = *slot {
                        used_slots.insert(usize::from(n));
                    } else {
                        tpl_unslotted += 1;
                    }
                }
            }
            for m in members {
                if let ObjectMember::State(s) = m
                    && let Some((_, n)) = s.slot
                {
                    used_slots.insert(usize::from(n));
                    state_slots.insert(s.name.as_str(), i64::from(n));
                }
            }
            if self.object_template_states.is_some() {
                let mut next = 0usize;
                for _ in 0..tpl_unslotted {
                    while used_slots.contains(&next) {
                        next += 1;
                    }
                    used_slots.insert(next);
                    next += 1;
                }
                for m in members {
                    if let ObjectMember::State(s) = m
                        && s.slot.is_none()
                    {
                        while used_slots.contains(&next) {
                            next += 1;
                        }
                        used_slots.insert(next);
                        state_slots.insert(s.name.as_str(), next as i64);
                        next += 1;
                    }
                }
            }
        }
        for m in members {
            match m {
                ObjectMember::Fn(f) => self.lint_fn(f),
                ObjectMember::Tree(t) => {
                    self.missing_sim_frame_args(t);
                    self.layout_pin = self.keep_layout_fix(t.span, t.frame.as_ref());
                    self.enter_tree(t.pinned_id, &t.label, &t.body);
                    let sim = t.sim_binding.is_some();
                    self.enter_context(
                        t.sim_binding.iter().map(String::as_str),
                        sim || t.inherit_context,
                        !sim && !t.inherit_context,
                    );
                    self.bind(
                        t.params
                            .iter()
                            .filter(|p| p.ty != V2Type::Sim)
                            .map(|p| p.name.as_str()),
                    );
                    self.void_tail = matches!(t.ret, ReturnAbi::Void)
                        .then(|| tail_if(&t.body, t.frame.as_ref()))
                        .flatten();
                    self.lint_body(&t.body, BodyCx { sim });
                    self.void_tail = None;
                    self.constant_slot_param(&t.params, &t.body);
                    if matches!(t.ret, ReturnAbi::Void) {
                        self.needless_return(&t.body, t.frame.as_ref());
                    } else if matches!(t.ret, ReturnAbi::Bool) {
                        self.always_returns_const(&t.ident, t.span, &t.body, t.frame.as_ref());
                    }
                    self.leave_context();
                    self.layout_pin = None;
                }
                ObjectMember::ImplObject(imp) => {
                    for b in &imp.hooks {
                        let label = match b.kind {
                            crate::v2::ast::LifecycleKind::Init => "Init",
                            crate::v2::ast::LifecycleKind::Run => "Main",
                            crate::v2::ast::LifecycleKind::Load => "Load",
                            crate::v2::ast::LifecycleKind::Reset => "Reset",
                            crate::v2::ast::LifecycleKind::Cleanup => "Cleanup",
                        };
                        self.layout_pin = self.lifecycle_pin(b);
                        self.enter_tree(None, label, &b.body);
                        self.enter_context(std::iter::empty(), false, true);
                        self.void_tail = (!b.returns_bool)
                            .then(|| tail_if(&b.body, b.frame.as_ref()))
                            .flatten();
                        self.lint_body(&b.body, BodyCx { sim: false });
                        self.void_tail = None;
                        if !b.returns_bool {
                            self.needless_return(&b.body, b.frame.as_ref());
                        }
                        self.leave_context();
                        self.layout_pin = None;
                    }
                }
                ObjectMember::Functional(f) => {
                    self.lint_guard(f.guard.as_ref(), &f.params);
                    self.enter_context(std::iter::once(f.sim_binding.as_str()), true, false);
                    self.bind(
                        f.params
                            .iter()
                            .filter(|p| p.ty != V2Type::Sim)
                            .map(|p| p.name.as_str()),
                    );
                    self.lint_body(&f.body, BodyCx { sim: true });
                    self.leave_context();
                }
                ObjectMember::Interaction(i) => {
                    self.lint_guard(i.guard.as_ref(), &[]);
                    let label = crate::v2::ast::object_type_ident(&i.label);
                    self.enter_tree(i.pinned_id, &label, &i.run_body);
                    self.enter_context(std::iter::once(i.sim_binding.as_str()), true, false);
                    self.lint_body(&i.run_body, BodyCx { sim: true });
                    self.leave_context();
                }
                // An untyped `const NAME = val;` in an inheriting object may override a template
                // tuning `const NAME: i16|bool [= ...];` (emitting a BCON 4096 slot or fulfilling
                // an abstract template param). Skip `unused_decl` when it overrides a known
                // template param or when the foreign template is not part of this lint run.
                ObjectMember::Const(c)
                    if !template
                        && !c.is_pub
                        && self
                            .object_template_params
                            .as_ref()
                            .is_some_and(|params| !params.contains(&c.name)) =>
                {
                    self.unused_const(c);
                }
                // A template from another file may read the entry; an object-local
                // `#[bcon] extern mod` cannot be imported even if marked `pub`.
                ObjectMember::ExternBcon(b) if !template && !self.foreign_template => {
                    self.unused_extern_bcon(b);
                }
                ObjectMember::State(s) if !template => {
                    let used = self.symbols.field_names.contains(&s.name)
                        || state_slots.get(s.name.as_str()).is_some_and(|&slot| {
                            self.symbols.attr_indices.contains(&slot)
                                || self.object.as_ref().is_some_and(|o| {
                                    self.self_attr_indices
                                        .get(o)
                                        .is_some_and(|set| set.contains(&slot))
                                })
                        });
                    if !used && !s.name.starts_with('_') {
                        self.emit(
                            UNUSED_DECL,
                            s.span,
                            format!("state `{}` is never used", s.name),
                            Some(
                                "remove it, or allow the lint if another tool reads the attribute"
                                    .to_owned(),
                            ),
                            None,
                            None,
                        );
                    }
                }
                ObjectMember::Bcon(b) if !template && !self.symbols.bcon_by_number => {
                    // `Table::entry` reads the table too (see `bcon_path_reads`): in this
                    // object's body, or in its template's unless this object declares a type
                    // of the table's name, which wins the path in the merged scope.
                    let tables = bcon_names(&b.name);
                    let own_types = member_type_names(members);
                    let mut bodies = vec![("module".to_owned(), false)];
                    if let Some(o) = &self.object {
                        bodies.push((format!("object:{}:{o}", self.file), false));
                    }
                    if let Some(t) = &self.object_template {
                        bodies.push((format!("template:{t}"), true));
                    }
                    let used: Vec<bool> = b
                        .entries
                        .iter()
                        .map(|(_, name, _)| {
                            self.symbols.field_names.contains(name)
                                || tables.iter().any(|t| {
                                    bodies.iter().any(|(body, inherited)| {
                                        !(*inherited && own_types.contains(t))
                                            && self.symbols.bcon_paths.contains(&(
                                                body.clone(),
                                                t.clone(),
                                                name.clone(),
                                            ))
                                    })
                                })
                        })
                        .collect();
                    if used.iter().any(|u| *u) {
                        for ((span, name, _), used) in b.entries.iter().zip(used) {
                            if !used && !name.starts_with('_') {
                                self.emit(
                                    UNUSED_DECL,
                                    *span,
                                    format!("BCON entry `{name}` of table {} is never read", b.id),
                                    Some("remove it (keep the slot with a `_` name), or allow the lint if a global tree reads it by index".to_owned()),
                                    None,
                                    None,
                                );
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// `unused_decl` on an `extern bcon` entry nothing reads. An entry is read by name (a
    /// path or member read in the file set, through any table name, since a `use` may
    /// rename the table; or a word of `raw` code) or by number (a `raw` `bcon[N]` or
    /// `const[N]` at its address, which lifted files declare a name for; or at an index
    /// that is not a literal). Each entry stands alone: unlike a private table's, it is the
    /// library's, so another tree reading the library's constant by index does not read
    /// this name.
    fn unused_extern_bcon(&mut self, b: &crate::v2::ast::ExternBconDecl) {
        if self.symbols.raw_bcon_dynamic {
            return;
        }
        for e in &b.entries {
            let read = e.name.starts_with('_')
                || self.symbols.field_names.contains(&e.name)
                || self.symbols.raw_words.contains(&e.name)
                || self
                    .symbols
                    .bcon_paths
                    .iter()
                    .any(|(_, _, entry)| *entry == e.name)
                || self
                    .symbols
                    .raw_bcon_numbers
                    .contains(&i64::from(e.address));
            if !read {
                self.emit(
                    UNUSED_DECL,
                    e.span,
                    format!(
                        "`#[bcon] extern mod` entry `{}` of `{}` is never read",
                        e.name, b.name
                    ),
                    Some("remove it".to_owned()),
                    None,
                    None,
                );
            }
        }
    }

    fn unused_const(&mut self, c: &crate::v2::ast::ConstDecl) {
        if self.const_used(&c.name, false) {
            return;
        }
        self.emit(
            UNUSED_DECL,
            c.span,
            format!("constant `{}` is never used", c.name),
            Some("remove it".to_owned()),
            None,
            None,
        );
    }

    /// Whether the constant `name` may be used: a `_` name, a name written anywhere in the
    /// file set other than as a `const` name (a `guid:`, an index, a BCON value, an
    /// attribute), or one a `raw` block names (lowering declares it for the block as an
    /// `.air` constant). A `raw` block that writes the value as a number does not use it.
    /// `allow_indexed` is true for block `const`s (which may bind `local`/`temp`/etc. and appear
    /// as `bank[0]`), and false for scalar file/object `const`s (which cannot be indexed, so
    /// `DIALOG[0]` on a `#[strings]` table does not mark an outer `const DIALOG = 5;` as used).
    fn const_used(&self, name: &str, allow_indexed: bool) -> bool {
        name.starts_with('_')
            || self.symbols.const_uses.get(name).is_some_and(|&n| n > 0)
            || (allow_indexed
                && self
                    .symbols
                    .indexed_const_uses
                    .get(name)
                    .is_some_and(|&n| n > 0))
            || self.symbols.raw_words.contains(name)
    }

    /// `untyped_engine_field`: `x` is an engine cell by number that has a typed name.
    fn untyped_engine_field(&mut self, x: &V2Expr, parent: Option<&V2Expr>) {
        let V2Expr::Index {
            base,
            index,
            span: open,
        } = x
        else {
            return;
        };
        let V2Expr::Int(n_at, n) = index.as_ref() else {
            return;
        };
        // A literal, not a constant (a specialized `const` may stand for several cells).
        if !self
            .text_at(*n_at)
            .starts_with(|c: char| c.is_ascii_digit())
        {
            return;
        }
        let n = *n;
        // The finding, its typed name, and the root and cell of a `root.cell[N]` (`None` for
        // `global[N]`).
        let (at, typed, field, cell) = match base.as_ref() {
            // `world.hour` parses to `global[0]` too: only the spelled-out form counts.
            V2Expr::Ident(at, name)
                if name == "global" && self.text_at(*at).starts_with("global") =>
            {
                let Some((name, _)) = crate::v2::parser::WORLD_GLOBALS
                    .iter()
                    .find(|(_, i)| i64::from(*i) == n)
                else {
                    return;
                };
                let field = TypedField {
                    cell: "",
                    index: n,
                    name,
                    writable: true,
                    object_id: false,
                };
                (*at, format!("world.{name}"), field, None)
            }
            V2Expr::Field {
                base: root, field, ..
            } => {
                let V2Expr::Ident(at, root) = root.as_ref() else {
                    return;
                };
                let kind = if self.bound.contains(root) || root == "stack_obj" {
                    Root::Handle
                } else if root == "self" {
                    // `self` is never a binding (v2.4): it is always the running object.
                    Root::Object
                } else if self.sims.iter().any(|s| s == root) {
                    Root::Sim
                } else {
                    return;
                };
                let table = match kind {
                    Root::Object => SELF_FIELDS,
                    Root::Sim => SIM_FIELDS,
                    Root::Handle => &[],
                };
                let Some(&typed) = table
                    .iter()
                    .find(|f| f.cell == field.as_str() && f.index == n)
                else {
                    self.trial_engine_field(x, parent, *at, root, kind, field, n, None);
                    return;
                };
                // A state of the same name wins over the engine word (`self.graphic` with a
                // `state graphic` is the state): the object's own and its template's. When
                // the template is in another file its states are unknown here, and so is a
                // BCON table `me` it may declare (whose entry `me.<name>` would read): the
                // name is only proposed, and kept when it builds the same bytes.
                let unresolved = match kind {
                    Root::Object => match self.body_scope.as_ref() {
                        Some(scope) if scope.states.contains(typed.name) => return,
                        Some(_) => false,
                        None => true,
                    },
                    Root::Sim => root == "me" && self.foreign_template,
                    Root::Handle => false,
                };
                if unresolved {
                    self.trial_engine_field(x, parent, *at, root, kind, field, n, Some(typed));
                    return;
                }
                (
                    *at,
                    format!("{root}.{}", typed.name),
                    typed,
                    Some((root, field)),
                )
            }
            _ => return,
        };
        if self.written.contains(&addr(x)) && !field.writable {
            return;
        }
        // An `ObjectId` field stands in for the `i16` cell only where the two types behave
        // alike: compared for (in)equality, or assigned as a whole.
        if field.object_id {
            let compared = matches!(
                parent,
                Some(V2Expr::Binary {
                    op: V2BinOp::Eq | V2BinOp::Ne,
                    ..
                })
            );
            if !compared && self.assigned != Some(addr(x)) {
                return;
            }
        }
        // The suggestion replaces the text from the finding's column to the first `]`: that
        // must be the whole cell as written (`global[20]`, `self.data [13]`), on one line, not
        // `(global)[20]` or a cell with a `]` in a comment.
        let (Some(start), Some(open)) = (self.offset(at), self.offset(*open)) else {
            return;
        };
        let Some(end) = group_end(self.source, open) else {
            return;
        };
        let raw = self.source[start..end].to_owned();
        let shaped = match cell {
            Some((root, cell)) => cell_text_is(&raw, root, cell),
            None => raw
                .strip_prefix("global")
                .is_some_and(|rest| rest.trim_start_matches([' ', '\t', '\r']).starts_with('[')),
        };
        // Between the brackets only the number itself, maybe in parentheses: no comment,
        // no other `]`.
        let literal = raw
            .rfind('[')
            .and_then(|i| raw[i + 1..].strip_suffix(']'))
            .is_some_and(|n| {
                let mut n = n.trim_matches([' ', '\t', '\r']);
                while let Some(inner) = n.strip_prefix('(').and_then(|n| n.strip_suffix(')')) {
                    n = inner.trim_matches([' ', '\t', '\r']);
                }
                !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            });
        // `global[20]flag_set ..` would read `world.expansionsflag_set ..`.
        let glued = self.source[end..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !self.column_is_byte(at)
            || raw.contains('\n')
            || raw.find(']') != Some(raw.len() - 1)
            || !shaped
            || !literal
            || glued
        {
            return;
        }
        let fix = LintFix {
            edits: vec![TextEdit {
                start,
                end,
                replacement: typed.clone(),
            }],
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        };
        self.emit_with_fix(
            UNTYPED_ENGINE_FIELD,
            at,
            format!("`{raw}` is `{typed}`"),
            Some(format!("write `{typed}`; it names the same cell")),
            Some(typed),
            None,
            Some(fix),
        );
    }

    /// `object_tree_me_field`: `me.<field>` where `me` is the object running its own tree.
    fn object_tree_me_field(&mut self, x: &V2Expr, parent: Option<&V2Expr>) {
        if !self.object_me {
            return;
        }
        let V2Expr::Field { base, field, .. } = x else {
            return;
        };
        let V2Expr::Ident(at, name) = base.as_ref() else {
            return;
        };
        if name != "me" || self.bound.contains("me") {
            return;
        }
        // `me.attr[N]`, `me.data[N]` and the like index the object's own cells.
        if matches!(
            field.as_str(),
            "attr" | "data" | "person" | "motive" | "slot" | "sprite_flags"
        ) && matches!(parent, Some(V2Expr::Index { base, .. }) if addr(base.as_ref()) == addr(x))
        {
            return;
        }
        let help = if SIM_FIELDS.iter().any(|f| f.name == field.as_str())
            || matches!(field.as_str(), "motive" | "skill")
        {
            format!(
                "`me` is the object in its own tree, not a Sim: give the tree a Sim parameter (`fn t(sim: Sim)`) and write `sim.{field}`, or mark it `context = inherit` if a Sim calls it"
            )
        } else {
            format!(
                "`me` is the object in its own tree and has no fields: write `self.{field}`, or index a cell (`me.data[N]`)"
            )
        };
        self.emit(
            OBJECT_TREE_ME_FIELD,
            *at,
            format!("`me.{field}` in an object's own tree"),
            Some(help),
            None,
            None,
        );
    }

    /// `raw_syntax` for the body's `raw` blocks (in order), which share one `.air` tree.
    ///
    /// A block is parsed the way lowering validates it, after the constants lowering would
    /// declare for it. The rule must not report code `check` accepts, so a block that fails
    /// is parsed again before anything is reported:
    /// - with no tree-wide `.air` locals (one may sit in discarded code), and every other
    ///   name it uses declared as a constant (a `use` may bring it in from another module),
    ///   once as a number and once as a `bcon[..]` operand;
    /// - when other raw blocks share the tree, with all of them, in order: one block may
    ///   finish another's statement.
    ///
    /// Only an error that stays in the block in every reading is reported, and only for a
    /// block whose brackets balance.
    fn raw_syntax_body(&mut self) {
        let blocks = std::mem::take(&mut self.raw_blocks);
        let mut lenient: Vec<String> = Vec::with_capacity(blocks.len());
        let mut failed: Vec<(usize, crate::error::Error, usize)> = Vec::new();
        for (k, (_, code)) in blocks.iter().enumerate() {
            let (prelude, _) = self.raw_prelude(code, true);
            let strict = raw_parse(&prelude, code);
            let (known, names) = self.raw_prelude(code, false);
            let guesses = raw_guesses(code, &names);
            let as_int = format!("{known}{}", guesses.replace("= GUESS;", "= 1;"));
            let as_bcon = format!("{known}{}", guesses.replace("= GUESS;", "= bcon[0];"));
            let fails = strict.is_err()
                && raw_parse(&as_int, code).is_err()
                && raw_parse(&as_bcon, code).is_err();
            lenient.push(as_int);
            if let (true, Err((e, first))) = (fails, strict)
                && raw_balanced(code)
            {
                failed.push((k, e, first));
            }
        }
        if failed.is_empty() {
            return;
        }
        // All blocks in order, under the union of their lenient preludes (a name one block
        // declares itself is left to it).
        let together = (blocks.len() > 1).then(|| {
            let own: BTreeSet<String> = blocks
                .iter()
                .flat_map(|(_, code)| raw_own_consts(code))
                .collect();
            let mut seen = BTreeSet::new();
            let mut prelude = String::new();
            for line in lenient.iter().flat_map(|p| p.lines()) {
                let name = line
                    .strip_prefix("const ")
                    .and_then(|l| l.split(" = ").next())
                    .unwrap_or("");
                if !own.contains(name) && seen.insert(name.to_owned()) {
                    prelude.push_str(line);
                    prelude.push('\n');
                }
            }
            let mut code = String::new();
            let mut starts = Vec::with_capacity(blocks.len());
            for (_, c) in &blocks {
                starts.push(code.lines().count());
                code.push_str(c);
                code.push('\n');
            }
            (raw_parse(&prelude, &code), starts)
        });
        for (k, e, first) in failed {
            match &together {
                None => {}
                Some((Ok(()), _)) => continue,
                Some((Err((te, tfirst)), starts)) => {
                    // The shared reading fails too: report only an error inside this block.
                    let Some(line) = te.span.and_then(|s| s.line.checked_sub(*tfirst)) else {
                        continue;
                    };
                    let end = starts.get(k + 1).copied().unwrap_or(usize::MAX);
                    if line < starts[k] || line >= end || te.message.contains("duplicate") {
                        continue;
                    }
                }
            }
            let (span, code) = &blocks[k];
            let pos = e.span.and_then(|s| {
                let line = s.line.checked_sub(first)?;
                let starts: Vec<usize> = std::iter::once(0)
                    .chain(code.match_indices('\n').map(|(i, _)| i + 1))
                    .collect();
                let start = *starts.get(line)?;
                Some((start + s.column.saturating_sub(1)).min(code.len()))
            });
            let at = pos.map_or(*span, |pos| self.raw_span(*span, pos));
            self.emit(
                RAW_SYNTAX,
                at,
                format!("invalid `.air` in `raw {{ }}`: {}", e.message),
                Some("`check` rejects the file until the `.air` parses".to_owned()),
                None,
                None,
            );
        }
    }

    /// The `const` lines lowering puts before a `raw` block's code, and their names: each
    /// constant of the object or file (`NAME`, `TABLE.entry`) the code names and does not
    /// declare itself, less (with `locals`) the `.air` locals the tree's raw blocks declare.
    fn raw_prelude(&self, code: &str, locals: bool) -> (String, BTreeSet<String>) {
        let mut prelude = String::new();
        let mut declared = BTreeSet::new();
        let Ok(tokens) = crate::lexer::tokenize(code) else {
            return (prelude, declared);
        };
        use crate::lexer::TokenKind as K;
        let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
        let own = raw_own_consts(code);
        for (i, t) in tokens.iter().enumerate() {
            let K::Ident(word) = &t.kind else {
                continue;
            };
            if (i > 0 && tokens[i - 1].kind == K::Dot)
                || crate::parser::is_reserved_ident(word)
                || (locals && self.raw_declared.contains(word))
            {
                continue;
            }
            let dotted = match (kind(i + 1), kind(i + 2)) {
                (Some(K::Dot), Some(K::Ident(entry))) => Some(format!("{word}.{entry}")),
                _ => None,
            };
            let found = match dotted {
                Some(d) if own.contains(&d) => continue,
                Some(d) if self.air_consts.contains_key(&d) => self.air_consts.get_key_value(&d),
                _ if own.contains(word) => continue,
                _ => self.air_consts.get_key_value(word),
            };
            let Some((name, value)) = found else {
                continue;
            };
            if declared.insert(name.clone()) {
                prelude.push_str(&format!("const {name} = {value};\n"));
            }
        }
        (prelude, declared)
    }

    /// `shadowed_const`, and `unused_decl` for block `const` bindings (which parsing
    /// specializes away, so they are found in the tokens).
    fn const_scopes(&mut self, file: &V2File, tokens: &[crate::v2::lexer::Token]) {
        let member_consts = |members: &[ObjectMember]| -> Vec<(String, Span)> {
            members
                .iter()
                .filter_map(|m| match m {
                    ObjectMember::Const(c) => Some((c.name.clone(), c.span)),
                    ObjectMember::Strings(s) => Some((s.name.clone(), s.span)),
                    ObjectMember::Param(p) => Some((p.name.clone(), p.span)),
                    ObjectMember::ParamAssign(pa) => Some((pa.name.clone(), pa.span)),
                    ObjectMember::Sound(s) => Some((s.name.clone(), s.span)),
                    ObjectMember::Slot(s) => Some((s.name.clone(), s.span)),
                    _ => None,
                })
                .collect()
        };
        let mut top: BTreeMap<String, Span> = BTreeMap::new();
        let mut template_consts: BTreeMap<String, Vec<(String, Span)>> = BTreeMap::new();
        for item in &file.items {
            if let V2Item::Template(t) = item {
                template_consts.insert(t.name.clone(), member_consts(&t.members));
            }
        }
        enum OuterConst {
            Local(Span),
            Template(String),
        }
        struct ConstScope {
            at: Span,
            own: Vec<(String, Span)>,
            visible: Vec<(String, OuterConst)>,
        }
        // Each object, template and helper by where it starts, with its own and visible
        // (including same-file and unambiguous cross-file inherited template) member constants.
        let mut scopes: Vec<ConstScope> = Vec::new();
        for item in &file.items {
            match item {
                V2Item::Const(c) => {
                    top.insert(c.name.clone(), c.span);
                }
                V2Item::Object(o) => {
                    let own = member_consts(&o.members);
                    let mut visible: Vec<(String, OuterConst)> = own
                        .iter()
                        .map(|(n, at)| (n.clone(), OuterConst::Local(*at)))
                        .collect();
                    if let Some((tpl_name, _)) = &o.from_template {
                        if let Some(tconsts) = template_consts.get(tpl_name) {
                            for (name, at) in tconsts {
                                if !visible.iter().any(|(n, _)| n == name) {
                                    visible.push((name.clone(), OuterConst::Local(*at)));
                                }
                            }
                        } else {
                            let resolved = resolve_imported_template_name(&file.uses, tpl_name);
                            if self.symbols.template_counts.get(resolved) == Some(&1)
                                && let Some(tconsts) = self.symbols.template_consts.get(resolved)
                            {
                                for name in tconsts {
                                    if !visible.iter().any(|(n, _)| n == name) {
                                        visible.push((
                                            name.clone(),
                                            OuterConst::Template(resolved.to_owned()),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    scopes.push(ConstScope {
                        at: o.span,
                        own,
                        visible,
                    });
                }
                V2Item::Template(t) => {
                    let own = member_consts(&t.members);
                    let visible = own
                        .iter()
                        .map(|(n, at)| (n.clone(), OuterConst::Local(*at)))
                        .collect();
                    scopes.push(ConstScope {
                        at: t.span,
                        own,
                        visible,
                    });
                }
                V2Item::Fn(f) => scopes.push(ConstScope {
                    at: f.span,
                    own: Vec::new(),
                    visible: Vec::new(),
                }),
                _ => {}
            }
        }
        scopes.sort_by_key(|s| (s.at.line, s.at.column));
        let declared: BTreeSet<(usize, usize)> = top
            .values()
            .chain(scopes.iter().flat_map(|s| s.own.iter().map(|(_, at)| at)))
            .map(|at| (at.line, at.column))
            .collect();
        for scope in &scopes {
            for (name, at) in &scope.own {
                if let Some(outer) = top.get(name) {
                    self.shadowed(*at, name, "object constant", *outer);
                }
            }
        }
        for b in const_bindings(tokens) {
            if declared.contains(&(b.at.line, b.at.column)) {
                continue;
            }
            let scope = scopes
                .iter()
                .rev()
                .find(|s| (s.at.line, s.at.column) <= (b.at.line, b.at.column));
            for (i, name) in &b.names {
                if name == "_" {
                    continue;
                }
                let at = tokens[*i].span;
                let outer =
                    scope.and_then(|s| s.visible.iter().find(|(n, _)| n == name).map(|(_, o)| o));
                let what = if b.param {
                    "`const` parameter"
                } else {
                    "block constant"
                };
                match outer {
                    Some(OuterConst::Local(span)) => self.shadowed(at, name, what, *span),
                    Some(OuterConst::Template(tpl)) => {
                        self.shadowed_template_const(at, name, what, tpl);
                    }
                    None => {
                        if let Some(span) = top.get(name).copied() {
                            self.shadowed(at, name, what, span);
                        }
                    }
                }
                if !b.param && !b.diverges && !self.const_used(name, true) {
                    self.emit(
                        UNUSED_DECL,
                        at,
                        format!("block constant `{name}` is never used"),
                        Some(if b.names.len() > 1 {
                            "write `_` in its place".to_owned()
                        } else if b.calls {
                            "remove it, keeping as statements any calls in its value that have effects".to_owned()
                        } else {
                            "remove it".to_owned()
                        }),
                        None,
                        None,
                    );
                }
            }
        }
    }

    fn shadowed(&mut self, at: Span, name: &str, what: &str, outer: Span) {
        self.emit(
            SHADOWED_CONST,
            at,
            format!(
                "{what} `{name}` shadows the constant `{name}` declared at line {}",
                outer.line
            ),
            Some(format!(
                "rename one of them: here `{name}` means the inner binding, not the outer constant"
            )),
            None,
            None,
        );
    }

    fn shadowed_template_const(&mut self, at: Span, name: &str, what: &str, template: &str) {
        self.emit(
            SHADOWED_CONST,
            at,
            format!(
                "{what} `{name}` shadows the constant `{name}` inherited from template `{template}`"
            ),
            Some(format!(
                "rename one of them: here `{name}` means the inner binding, not the outer constant"
            )),
            None,
            None,
        );
    }

    /// `duplicate_std_global`: an `extern mod` function `std::globals` already declares.
    fn duplicate_std_globals(&mut self, file: &V2File) {
        let mut mods = Vec::new();
        for item in &file.items {
            match item {
                V2Item::ExternMod(m) => mods.push(m),
                V2Item::Object(o) => mods.extend(o.members.iter().filter_map(|m| match m {
                    ObjectMember::ExternMod(m) => Some(m),
                    _ => None,
                })),
                V2Item::Template(t) => mods.extend(t.members.iter().filter_map(|m| match m {
                    ObjectMember::ExternMod(m) => Some(m),
                    _ => None,
                })),
                _ => {}
            }
        }
        for m in mods {
            for f in &m.fns {
                let Some(std) = std_globals().iter().find(|g| same_abi(g, f)) else {
                    continue;
                };
                self.emit(
                    DUPLICATE_STD_GLOBAL,
                    f.span,
                    format!(
                        "`{}::{}` is global {} as `std::globals` declares it (`globals::{}`)",
                        m.name, f.name, f.id, std.name
                    ),
                    Some(format!(
                        "drop it and call `globals::{}` after `use std::globals::*;` (if `globals` names something else here, `use std::globals::{{globals as std_globals}};` and `std_globals::{}`){}. A local `extern mod globals` hides all of `std::globals`: keep other globals in a module of another name",
                        std.name,
                        std.name,
                        if std.params.iter().zip(&f.params).any(|(a, b)| a.name != b.name) {
                            format!(
                                " (its parameters are named {}: rename named arguments)",
                                std.params
                                    .iter()
                                    .map(|p| format!("`{}`", p.name))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        } else {
                            String::new()
                        }
                    )),
                    None,
                    None,
                );
            }
        }
    }

    /// Lints a guard; `params` are those of the functional it guards, which it sees too.
    fn lint_guard(&mut self, guard: Option<&GuardDecl>, params: &[crate::v2::ast::FnParam]) {
        let Some(g) = guard else {
            return;
        };
        self.enter_context(
            std::iter::once(g.sim_binding.as_str()).chain(
                params
                    .iter()
                    .filter(|p| p.ty == V2Type::Sim)
                    .map(|p| p.name.as_str()),
            ),
            true,
            false,
        );
        self.bind(g.autonomous_binding.iter().map(String::as_str));
        self.bind(
            params
                .iter()
                .filter(|p| p.ty != V2Type::Sim)
                .map(|p| p.name.as_str()),
        );
        match &g.kind {
            GuardBody::Expr(e) => self.lint_expr(e),
            GuardBody::Block(b) => self.lint_body(b, BodyCx { sim: true }),
        }
        self.leave_context();
    }

    fn lint_body(&mut self, body: &[V2Stmt], cx: BodyCx) {
        self.body += 1;
        self.sim_body = cx.sim;
        self.body_has_defer = false;
        self.raw_declared.clear();
        self.raw_edges = false;
        walk_stmts(body, &mut |s| {
            self.body_has_defer |= matches!(s, V2Stmt::Defer { .. });
            if let V2Stmt::RawAir { code, .. } = s {
                self.raw_declared.extend(raw_locals(code));
                let clean = air_code_only(code);
                self.raw_edges |= clean.contains("->") || clean.contains("goto");
            }
        });
        self.raw_blocks.clear();
        (self.draw_sites, self.draw_opaque) = draw_sites(body);
        self.lint_list(body, false, false);
        self.raw_syntax_body();
        if cx.sim && !keeps_entry_object(body) {
            self.self_handles.clear();
            self.clobber_walk(body, None);
        }
        self.dialog_local_slots();
        self.tree = None;
    }

    /// Sets up [`TreeCx`] for the tree `id` / `label` (its `.air` label) of the current
    /// object, whose body is `body`.
    fn enter_tree(&mut self, id: Option<u16>, label: &str, body: &[V2Stmt]) {
        let frame = self.object.as_ref().and_then(|o| {
            let frames = self.frames.as_ref()?;
            let list = frames
                .get(o)
                .or_else(|| frames.values().next().filter(|_| frames.len() == 1))?;
            id.and_then(|id| list.iter().find(|f| f.id == id))
                .or_else(|| {
                    let mut named = list
                        .iter()
                        .filter(|f| !label.is_empty() && f.label == label);
                    named.next().filter(|_| named.next().is_none())
                })
                .cloned()
        });
        let mut tokens: BTreeMap<usize, Vec<(Span, String, String)>> = BTreeMap::new();
        let mut lets = BTreeSet::new();
        let mut unknown_strings = false;
        let string_tables_by_name = &self.string_tables_by_name;
        let dialog_strings = &self.dialog_strings;
        let tables = &self.tables;
        let mut note = |span: Span, text: &str, from: String| {
            for (token, slot) in local_tokens(text) {
                tokens
                    .entry(slot)
                    .or_default()
                    .push((span, token, from.clone()));
            }
        };
        walk_stmts(body, &mut |s| {
            match s {
                V2Stmt::Let { name, .. }
                | V2Stmt::LetSome { name, .. }
                | V2Stmt::IfLetSome { name, .. }
                | V2Stmt::LetUninit { name, .. } => {
                    lets.insert(name.clone());
                }
                // A `raw` dialog, Set Action String or bare opcode shows strings this
                // linter does not follow.
                V2Stmt::RawAir { code, .. } => {
                    unknown_strings |= air_words(&air_code_only(code))
                        .any(|w| matches!(w, "dialog" | "action_string" | "op"));
                }
                _ => {}
            }
            // Strings reach a primitive as call arguments: a literal, a `strings`
            // entry's name, or (for a dialog) its 1-based number in `STR#` 301.
            let mut args: Vec<(&str, &V2Expr)> = Vec::new();
            for e in stmt_exprs(s) {
                walk_expr(e, &mut |x| match x {
                    V2Expr::Call {
                        callee, args: a, ..
                    } => {
                        let name = match callee.as_ref() {
                            V2Expr::Ident(_, n) => n.as_str(),
                            _ => "",
                        };
                        // Show String's text is presentation: the VM formats no token.
                        if name == "show_string" {
                            return;
                        }
                        // Set Action String formats string `index` (from 1) of `table`.
                        if matches!(name, "action_label" | "action_string") {
                            let text = match a.as_slice() {
                                [t, i] => match (&t.value, &i.value) {
                                    (V2Expr::Int(_, t), V2Expr::Int(_, i)) => {
                                        usize::try_from(*i - 1)
                                            .ok()
                                            .and_then(|idx| tables.get(t)?.get(idx))
                                            .map(|text| (*t, *i, text))
                                    }
                                    _ => None,
                                },
                                _ => None,
                            };
                            match text {
                                Some((t, i, text)) => {
                                    note(x.span(), text, format!("string {i} of table {t}"));
                                }
                                // A table this file does not hold, or not by number.
                                None => unknown_strings = true,
                            }
                            return;
                        }
                        if matches!(callee.as_ref(), V2Expr::Path(_, segs) if segs.first().map(String::as_str) == Some("Dialog"))
                        {
                            return;
                        }
                        args.extend(a.iter().map(|a| (name, &a.value)));
                    }
                    V2Expr::MethodCall { args: a, .. } => {
                        if let Some(chain) = crate::v2::lower::extract_builder_chain(x)
                            && chain.noun == "Dialog"
                            && chain.terminal == "show"
                        {
                            match chain.ctor {
                                "ok" | "message" | "yes_no" | "yes_no_cancel" | "three_choice"
                                | "text_entry" | "icon" => {
                                    for a in chain.ctor_args {
                                        args.push(("dialog", &a.value));
                                    }
                                }
                                "custom" => {
                                    for a in chain.ctor_args.iter().skip(1) {
                                        args.push(("dialog", &a.value));
                                    }
                                }
                                _ => {}
                            }
                            for &(m, margs, _, _) in &chain.modifiers {
                                match (m, margs) {
                                    ("buttons", [a]) => {
                                        if let V2Expr::Tuple(_, items) = &a.value {
                                            args.extend(items.iter().map(|v| ("dialog", v)));
                                        }
                                    }
                                    (
                                        "title" | "message" | "text" | "mode4_str" | "button1"
                                        | "button2" | "button3",
                                        [a],
                                    ) => args.push(("dialog", &a.value)),
                                    _ => {}
                                }
                            }
                            return;
                        }
                        if crate::v2::lower::extract_builder_chain(x)
                            .is_some_and(|c| c.noun == "Dialog")
                        {
                            return;
                        }
                        args.extend(a.iter().map(|a| ("", &a.value)));
                    }
                    _ => {}
                });
            }
            for (callee, value) in args {
                match value {
                    V2Expr::Str(span, text) => note(*span, text, "this string".to_owned()),
                    V2Expr::Index { span, base, index } => {
                        if let V2Expr::Ident(_, tname) = base.as_ref() {
                            if let Some((_, entries)) = string_tables_by_name.get(tname) {
                                if let V2Expr::Int(_, idx) = index.as_ref()
                                    && let Some(text) =
                                        usize::try_from(*idx).ok().and_then(|i| entries.get(i))
                                {
                                    note(*span, text, format!("string `{tname}[{idx}]`"));
                                } else {
                                    unknown_strings = true;
                                }
                            } else if callee == "dialog" {
                                // A `#[strings]` const from a foreign template: its text is unknown here.
                                unknown_strings = true;
                            }
                        }
                    }
                    V2Expr::Int(span, n) if callee == "dialog" && *n > 0 => {
                        match usize::try_from(*n - 1)
                            .ok()
                            .and_then(|i| dialog_strings.get(i))
                        {
                            Some(text) => note(*span, text, format!("dialog string {n}")),
                            // The object's own `STR#` 301 (a spliced resource), not this
                            // file's: its tokens are unknown.
                            None => unknown_strings = true,
                        }
                    }
                    _ => {}
                }
            }
        });
        self.tree = Some(TreeCx {
            frame,
            tokens,
            lets,
            unknown_strings,
        });
    }

    /// Whether a `$Local:N` token of the current tree's strings reads `name`'s slot (or,
    /// with no frame to check, whether the tree's strings have any such token). Always,
    /// when the tree shows strings by number that this file does not hold.
    fn read_by_string_token(&self, name: &str) -> bool {
        let Some(t) = &self.tree else {
            return false;
        };
        if t.unknown_strings {
            return true;
        }
        if t.tokens.is_empty() {
            return false;
        }
        let Some(f) = &t.frame else {
            return true;
        };
        t.tokens.keys().any(|&n| {
            f.slots
                .get(n)
                .is_some_and(|s| let_source_name(s) == Some(name))
        })
    }

    /// For a local nothing reads in a tree whose strings have `$Local:N` tokens: which
    /// slots they read, and which slot the local is on.
    fn string_token_note(&self, name: &str) -> Option<String> {
        let t = self.tree.as_ref()?;
        let frame = t.frame.as_ref()?;
        if t.tokens.is_empty() {
            return None;
        }
        let read: Vec<String> = t
            .tokens
            .iter()
            .filter_map(|(slot, uses)| {
                uses.first()
                    .map(|(_, token, _)| format!("`{token}` (slot {slot})"))
            })
            .collect();
        let on = frame
            .slots
            .iter()
            .position(|s| let_source_name(s) == Some(name))
            .map_or_else(String::new, |n| format!("; `{name}` is on slot {n}"));
        Some(format!("this tree's strings read {}{on}", read.join(", ")))
    }

    /// `dialog_local_slot_mismatch`: every `$Local:N` token of the current tree's strings
    /// must read a slot that holds one of the tree's own `let`s (or a raw `local[N]`).
    fn dialog_local_slots(&mut self) {
        let Some(t) = self.tree.take() else {
            return;
        };
        let Some(frame) = &t.frame else {
            return;
        };
        let layout = || {
            let shown: Vec<String> = frame
                .slots
                .iter()
                .enumerate()
                .map(|(i, s)| match let_source_name(s) {
                    Some(name) => format!("{i} `{name}`"),
                    None if s.starts_with("local[") => format!("{i} raw"),
                    None => format!("{i} `{s}` (compiler)"),
                })
                .collect();
            if shown.is_empty() {
                "this tree has no locals".to_owned()
            } else {
                format!("this tree's local slots: {}", shown.join(", "))
            }
        };
        for (slot, uses) in &t.tokens {
            let Some((at, token, from)) = uses.first() else {
                continue;
            };
            let what = match frame.slots.get(*slot) {
                None => format!("no local: the frame has {} slot(s)", frame.slots.len()),
                Some(s) if s.starts_with("local[") => continue,
                Some(s) => match let_source_name(s) {
                    Some(name) if t.lets.contains(name) => continue,
                    Some(name) => format!(
                        "`{name}`, which is not a `let` of this tree (an inlined helper's local)"
                    ),
                    None => format!("the compiler temporary `{s}`"),
                },
            };
            self.emit(
                DIALOG_LOCAL_SLOT_MISMATCH,
                *at,
                format!("`{token}` in {from} reads local slot {slot}, which holds {what}"),
                Some(format!("declare the `let` the string shows so that it lands on slot {slot}: locals take slots in the order the lowered tree declares them, after any raw `local[N]`, compiler temporaries included (`sims-antics expand` shows the order)")),
                None,
                Some(format!("{}. The verifier compares the dialog primitive, not the slots its string tokens read, so a shifted slot proves and shows the wrong value", layout())),
            );
        }
    }

    /// `missing_sim_frame_args`: a `(sim: Sim)` tree with no parameters whose `raw` blocks
    /// read `param[n]` past its `#[frame(args = )]`.
    fn missing_sim_frame_args(&mut self, t: &crate::v2::ast::TreeMemberDecl) {
        if t.sim_binding.is_none() || !t.params.is_empty() {
            return;
        }
        // A pinned `#[frame(args = )]` declares the frame (a read past it does not compile).
        if t.frame.as_ref().is_some_and(|f| f.args.is_some()) {
            return;
        }
        let args = 0usize;
        let mut hit: Option<(Span, i64)> = None;
        walk_stmts(&t.body, &mut |s| {
            if let V2Stmt::RawAir { span, code } = s {
                for (word, n) in raw_index_words(&strip_air_comments(code)) {
                    // A frame has at most 255 argument words; a larger index is the
                    // compiler's to reject.
                    if word == "param"
                        && usize::try_from(n).is_ok_and(|n| n >= args && n < 256)
                        && hit.is_none_or(|(_, m)| n > m)
                    {
                        hit = Some((hit.map_or(*span, |(at, _)| at), n));
                    }
                }
            }
        });
        let Some((at, n)) = hit else {
            return;
        };
        self.emit(
            MISSING_SIM_FRAME_ARGS,
            at,
            format!(
                "this Sim tree's `raw` block reads `param[{n}]`, but the tree declares no argument words"
            ),
            Some(format!(
                "declare its arguments: pin `#[frame(args = {})]` (or the original's count), or declare the parameters; `(sim: Sim)` is the frame's Sim, not an argument word",
                n + 1
            )),
            None,
            Some("the compiled header takes its argument count from the raw read alone, and only a caller that passes `temps` fills those words; a lifted tree keeps the original's `#[frame(args = N)]` so the count matches".to_owned()),
        );
    }

    /// Lints one statement list. `elif` marks the `else if` tail of a chain checked above. `follows`: whether code runs after the list ends (it
    /// is nested in a list that goes on, or is a loop body).
    fn lint_list(&mut self, list: &[V2Stmt], elif: bool, follows: bool) {
        // Names a statement binds are in scope from the next statement to the list's end.
        let outer = self.scope();
        self.unreachable_code(list);
        self.collapsible_guard_chains(list, elif);
        for (i, s) in list.iter().enumerate() {
            if !(elif && i == 0) {
                self.collapsible_chain(s);
            }
            self.collapsible_if(s);
            self.lint_stmt(s);
            self.redundant_bool_return(list, i);
            self.negated_comparison(list, i);
            self.prefer_if_let(list, i);
            self.separate_let_init(list, i);
            self.separate_let_run(list, i);
            self.if_same_then_else(s);
            self.needless_if(s);
            self.prefer_std_rng(list, i);
            let after = i + 1 < list.len() || follows;
            if let V2Stmt::RawAir { span, code } = s
                && after
            {
                self.raw_bare_call(*span, code);
            }
            self.unused_let(list, i);
            match s {
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    self.lint_list(then_body, false, after);
                    let is_elif = matches!(
                        else_body.as_slice(),
                        [V2Stmt::If { .. } | V2Stmt::IfLetSome { .. }]
                    );
                    self.lint_list(else_body, is_elif, after);
                }
                // `if let Some(v) = f()` binds `v` in its `then` block alone.
                V2Stmt::IfLetSome {
                    name,
                    then_body,
                    else_body,
                    ..
                } => {
                    let before = self.scope();
                    self.bind_name(name, false);
                    self.lint_list(then_body, false, after);
                    self.restore_scope(before);
                    let is_elif = matches!(
                        else_body.as_slice(),
                        [V2Stmt::If { .. } | V2Stmt::IfLetSome { .. }]
                    );
                    self.lint_list(else_body, is_elif, after);
                }
                V2Stmt::ForEach {
                    binding,
                    iter,
                    cancel_on_abort,
                    body,
                    else_body,
                    ..
                } => {
                    let before = self.scope();
                    self.in_cancel_loop += usize::from(*cancel_on_abort);
                    self.bind_name(binding, matches!(iter, ForEachIter::LotObjects));
                    self.lint_list(body, false, true);
                    self.in_cancel_loop -= usize::from(*cancel_on_abort);
                    self.restore_scope(before);
                    if let Some(else_body) = else_body {
                        self.lint_list(else_body, false, after);
                    }
                }
                other => {
                    // A loop body goes back to its test.
                    let looped = matches!(other, V2Stmt::While { .. } | V2Stmt::ForEach { .. });
                    let has_closure = matches!(
                        other,
                        V2Stmt::Expr { expr, .. } | V2Stmt::Let { init: expr, .. }
                            if !crate::v2::specialize::closure_bodies(expr).is_empty()
                    );
                    let block = matches!(other, V2Stmt::WithLock { .. } | V2Stmt::Defer { .. })
                        || has_closure;
                    let cancel_loop = matches!(
                        other,
                        V2Stmt::While {
                            cancel_on_abort: true,
                            ..
                        }
                    );
                    self.in_block += usize::from(block);
                    self.in_cancel_loop += usize::from(cancel_loop);
                    let before = self.scope();
                    if let V2Stmt::Expr { expr, .. } | V2Stmt::Let { init: expr, .. } = other {
                        let mut params = Vec::new();
                        walk_expr(expr, &mut |x| {
                            if let V2Expr::Closure { param, .. } = x {
                                params.push(param.as_str());
                            }
                        });
                        for p in params {
                            self.bind_name(p, false);
                        }
                    }
                    for b in stmt_blocks(other) {
                        self.lint_list(b, false, after || looped);
                    }
                    self.restore_scope(before);
                    self.in_block -= usize::from(block);
                    self.in_cancel_loop -= usize::from(cancel_loop);
                }
            }
            if let V2Stmt::Let { name, .. }
            | V2Stmt::LetSome { name, .. }
            | V2Stmt::LetUninit { name, .. } = s
            {
                self.bind_name(name, false);
            }
        }
        self.restore_scope(outer);
    }

    fn lint_stmt(&mut self, s: &V2Stmt) {
        self.stmt = Some(stmt_span(s));
        self.stmt_flows = matches!(
            s,
            V2Stmt::Let { .. }
                | V2Stmt::LetSome { .. }
                | V2Stmt::IfLetSome { .. }
                | V2Stmt::ForEach { .. }
                | V2Stmt::Match { .. }
        );
        self.written.clear();
        self.assigned = None;
        if let V2Stmt::Assign { target, value, .. } = s {
            self.written.insert(addr(target));
            self.assigned = Some(addr(value));
        }
        for e in stmt_exprs(s) {
            self.lint_expr(e);
        }
        if let V2Stmt::Assign {
            target,
            op: op @ (V2AssignOp::FlagSet | V2AssignOp::FlagClear),
            value,
            ..
        } = s
        {
            self.flag_constant(target, value);
            let (op, method) = if *op == V2AssignOp::FlagSet {
                ("set_bit", "set")
            } else {
                ("clear_bit", "clear")
            };
            self.flag_method(target, value, op, method);
        }
        self.written.clear();
        self.assigned = None;
        self.prefer_question_mark(s);
        self.unused_label(s);
        if let V2Stmt::If { else_body, .. } | V2Stmt::IfLetSome { else_body, .. } = s
            && let [V2Stmt::If { span, .. } | V2Stmt::IfLetSome { span, .. }] = else_body.as_slice()
        {
            self.collapsible_else_if(*span);
        }
        match s {
            // `while true cancel_on_abort` leaves when the Sim's interaction is cancelled,
            // and `loop` has no such form.
            V2Stmt::While {
                span,
                cond: V2Expr::Bool(_, true),
                cancel_on_abort: false,
                body,
                label,
            } => {
                if self.text_at(*span).starts_with("while") {
                    let fix = self.while_true_fix(*span);
                    self.emit_with_fix(
                        WHILE_TRUE,
                        *span,
                        "`while true` is spelled `loop` in v2".to_owned(),
                        Some("write `loop { ... }`; it lowers to the same tree".to_owned()),
                        Some("loop".to_owned()),
                        None,
                        fix,
                    );
                }
                if !self.loop_exits_or_yields(label.as_deref(), body) {
                    self.emit(
                        UNBOUNDED_LOOP_WITHOUT_YIELD,
                        *span,
                        "this loop never exits and never yields".to_owned(),
                        Some("add `idle(n);` / `sleep(n);` inside it, or a `break` / `return`; a loop that never yields runs until the VM's per-tick iteration limit errors the object out".to_owned()),
                        None,
                        None,
                    );
                }
            }
            V2Stmt::Match { arms, .. } => {
                let pats: Vec<&MatchPattern> = arms.iter().map(|a| &a.pattern).collect();
                self.enum_wildcard(&pats);
            }
            V2Stmt::Expr { span, expr } => {
                self.dropped_bool_call(*span, expr);
                self.prefer_method_syntax(expr);
            }
            // `let _ = f(..);` drops the call's result on purpose (no `dropped_bool_call`),
            // and the call may still have a method form.
            V2Stmt::Let { name, init, .. } if name == "_" => self.prefer_method_syntax(init),
            V2Stmt::RawAir { span, code } => {
                self.raw_builtin(*span, code);
                self.raw_blocks.push((*span, code.clone()));
            }
            _ => {}
        }
    }

    fn lint_expr(&mut self, e: &V2Expr) {
        let mut found: Vec<&V2Expr> = Vec::new();
        walk_expr(e, &mut |x| found.push(x));
        let mut parents: BTreeMap<usize, &V2Expr> = BTreeMap::new();
        for &x in &found {
            for c in subexprs(x) {
                parents.insert(addr(c), x);
            }
            match x {
                V2Expr::MutRef { inner, .. } => {
                    self.written.insert(addr(inner));
                }
                V2Expr::Call { callee, args, .. } => {
                    if let V2Expr::Ident(_, name) = callee.as_ref() {
                        for k in 0..args.len() {
                            if writes_arg(name, args, k) {
                                self.written.insert(addr(&args[k].value));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        for x in found {
            let parent = parents.get(&addr(x)).copied();
            self.untyped_engine_field(x, parent);
            self.object_tree_me_field(x, parent);
            self.prefer_prelude_shorthand(x);
            self.prefer_std_predicate(x, parent);
            self.prefer_std_rel(x);
            self.purity_access(x, parent);
            match x {
                V2Expr::Binary {
                    lhs,
                    op: V2BinOp::FlagTest,
                    rhs,
                    ..
                } => {
                    self.flag_constant(lhs, rhs);
                    self.flag_method(lhs, rhs, "has_bit", "contains");
                }
                V2Expr::Binary {
                    lhs,
                    op: V2BinOp::Eq | V2BinOp::Ne,
                    rhs,
                    ..
                } => {
                    self.interface_mode_constant(lhs, rhs);
                    self.route_side_constant(lhs, rhs);
                }
                V2Expr::Call { .. } | V2Expr::MethodCall { .. } => self.call_constants(x),
                V2Expr::Int(span, v) if *v > 0xFFFF => {
                    let text = self.text_at(*span);
                    if text.starts_with("0x") || text.starts_with("0X") {
                        self.emit(
                            MAGIC_GUID_LITERAL,
                            *span,
                            format!("inline GUID literal `{}`", hex_guid(*v)),
                            Some(format!(
                                "name it: `const SOME_OBJECT = {};` and use the name here",
                                hex_guid(*v)
                            )),
                            None,
                            None,
                        );
                    }
                }
                V2Expr::Match { arms, .. } => {
                    let pats: Vec<&MatchPattern> = arms.iter().map(|a| &a.pattern).collect();
                    self.enum_wildcard(&pats);
                }
                V2Expr::If { else_value, .. } => {
                    if let V2Expr::If { span, .. } = else_value.as_ref() {
                        self.collapsible_else_if(*span);
                    }
                }
                _ => {}
            }
        }
    }

    /// `collapsible_else_if`: `else { if .. }`, an `else` block holding one `if` and
    /// nothing else, where `else if ..` says the same. `inner` is the `if` the `else` holds.
    ///
    /// The parser reads both spellings to the same tree, so the AST cannot tell them apart:
    /// the tokens around `inner` do. Reported only when the `if` and its `else` chain are
    /// the whole block, and no comment sits where the collapse drops text (between `else`,
    /// `{` and `if`, or between the chain's last `}` and the block's `}`).
    fn collapsible_else_if(&mut self, inner: Span) {
        let toks = self.tokens;
        if self.else_named {
            return;
        }
        let at =
            toks.partition_point(|t| (t.span.line, t.span.column) < (inner.line, inner.column));
        if at < 2 || !is_kw(toks.get(at), "if") {
            return;
        }
        let (open, else_at) = (at - 1, at - 2);
        if toks[open].kind != TokenKind::LBrace || !is_kw(toks.get(else_at), "else") {
            return;
        }
        let Some(end) = if_chain_end(toks, at) else {
            return;
        };
        let close = end + 1;
        if toks.get(close).map(|t| &t.kind) != Some(&TokenKind::RBrace) {
            return;
        }
        let offset = |i: usize| self.offset(toks[i].span);
        let (Some(e), Some(o), Some(f), Some(x), Some(c)) = (
            offset(else_at),
            offset(open),
            offset(at),
            offset(end),
            offset(close),
        ) else {
            return;
        };
        let blank = |from: usize, to: usize| {
            from <= to
                && self
                    .source
                    .get(from..to)
                    .is_some_and(|gap| gap.trim().is_empty())
        };
        if !(blank(e + 4, o) && blank(o + 1, f) && blank(x + 1, c)) {
            return;
        }
        let fix = (self.source.get(e..e + 4) == Some("else")
            && self.source.get(o..=o) == Some("{")
            && self.source.get(x..=x) == Some("}")
            && self.source.get(c..=c) == Some("}")
            && e + 4 <= f
            && x <= c)
            .then(|| LintFix {
                edits: vec![
                    TextEdit {
                        start: e + 4,
                        end: f,
                        replacement: " ".to_owned(),
                    },
                    TextEdit {
                        start: x + 1,
                        end: c + 1,
                        replacement: String::new(),
                    },
                ],
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            });
        self.emit_with_fix(
            COLLAPSIBLE_ELSE_IF,
            toks[else_at].span,
            "this `else` block holds only an `if`".to_owned(),
            Some(
                "write `else if ..`: drop the `else` block's braces; it parses to the same tree"
                    .to_owned(),
            ),
            None,
            None,
            fix,
        );
    }

    /// Exact byte edit turning `while true` (or `while (true)`) at `span` into `loop`.
    fn while_true_fix(&self, span: Span) -> Option<LintFix> {
        let toks = self.tokens;
        let at = self.token_at(span)?;
        if !is_kw(toks.get(at), "while") {
            return None;
        }
        let w_start = self.offset(toks[at].span)?;
        if self.source.get(w_start..w_start + 5) != Some("while") {
            return None;
        }
        let end = if is_kw(toks.get(at + 1), "true") {
            let t_start = self.offset(toks[at + 1].span)?;
            if self.source.get(t_start..t_start + 4) != Some("true") {
                return None;
            }
            t_start + 4
        } else if toks.get(at + 1).map(|t| &t.kind) == Some(&TokenKind::LParen)
            && is_kw(toks.get(at + 2), "true")
            && toks.get(at + 3).map(|t| &t.kind) == Some(&TokenKind::RParen)
        {
            let rp = self.offset(toks[at + 3].span)?;
            if self.source.get(rp..=rp) != Some(")") {
                return None;
            }
            rp + 1
        } else {
            return None;
        };
        if self.source.get(w_start..end).is_none_or(has_comment) {
            return None;
        }
        Some(LintFix {
            edits: vec![TextEdit {
                start: w_start,
                end,
                replacement: "loop".to_owned(),
            }],
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        })
    }

    /// Byte bounds `(if_start, cond_start, body_open, body_close)` of a plain `if <cond> { .. }`
    /// statement with no trailing `else` token (including an empty `else {}`).
    fn plain_if_bounds(&self, span: Span) -> Option<(usize, usize, usize, usize)> {
        let toks = self.tokens;
        let at = toks.partition_point(|t| (t.span.line, t.span.column) < (span.line, span.column));
        if !is_kw(toks.get(at), "if") {
            return None;
        }
        let mut depth = 0i32;
        let mut open_idx = None;
        for (k, t) in toks.iter().enumerate().skip(at + 1) {
            match t.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                TokenKind::LBrace if depth == 0 => {
                    open_idx = Some(k);
                    break;
                }
                TokenKind::RBrace | TokenKind::Semicolon | TokenKind::Eof => return None,
                _ => {}
            }
        }
        let open_idx = open_idx?;
        let close_idx = *self.brace_pairs.get(&open_idx)?;
        if is_kw(toks.get(close_idx + 1), "else") {
            return None;
        }
        let if_start = self.offset(toks[at].span)?;
        let cond_start = if_start + 2;
        let body_open = self.offset(toks[open_idx].span)?;
        let body_close = self.offset(toks[close_idx].span)?;
        (cond_start <= body_open && body_open < body_close)
            .then_some((if_start, cond_start, body_open, body_close))
    }

    /// `collapsible_guard_chain`: consecutive sibling `if c1 { X } if c2 { X } ...` where `X`
    /// is the same unconditionally diverging jump (`return true;`, `return false;`, `break;`,
    /// `continue;`, `break 'lbl;`, `continue 'lbl;`), with no intervening comments or attributes,
    /// and homogeneous `||`-flattenable conditions that compile to the exact same bytes.
    fn collapsible_guard_chains(&mut self, list: &[V2Stmt], elif: bool) {
        let mut i = usize::from(elif);
        while i < list.len() {
            let Some((first_span, first_jump, first_if, first_cond, first_open, first_close)) =
                self.guard_chain_item(&list[i])
            else {
                i += 1;
                continue;
            };
            let mut prev_close = first_close;
            let mut conds = vec![self.source[first_cond..first_open].trim()];
            let mut count = 1usize;
            while i + count < list.len() {
                let Some((_, next_jump, next_if, next_cond, next_open, next_close)) =
                    self.guard_chain_item(&list[i + count])
                else {
                    break;
                };
                if next_jump != first_jump {
                    break;
                }
                if !self
                    .source
                    .get(prev_close + 1..next_if)
                    .is_some_and(|gap| gap.trim().is_empty())
                {
                    break;
                }
                conds.push(self.source[next_cond..next_open].trim());
                prev_close = next_close;
                count += 1;
            }
            if count >= 2 {
                let combined = conds.join(" || ");
                let first_body = &self.source[first_open..=first_close];
                let replacement = format!("if {combined} {first_body}");
                let jump_text = first_jump.display();
                self.secondary = true;
                self.propose(
                    COLLAPSIBLE_GUARD_CHAIN,
                    first_span,
                    format!("{count} consecutive `if` guards share the same `{jump_text}` body"),
                    format!("combine their conditions with `||`: `if c1 || c2 {{ {jump_text} }}`"),
                    format!("if {combined} {{ {jump_text} }}"),
                    vec![TextEdit {
                        start: first_if,
                        end: prev_close + 1,
                        replacement,
                    }],
                    None,
                );
                self.secondary = false;
                i += count;
            } else {
                i += 1;
            }
        }
    }

    fn guard_chain_item<'a>(
        &self,
        s: &'a V2Stmt,
    ) -> Option<(Span, GuardJump<'a>, usize, usize, usize, usize)> {
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = s
        else {
            return None;
        };
        if !else_body.is_empty() || then_body.len() != 1 || self.in_cancel_loop > 0 {
            return None;
        }
        let jump = guard_jump(&then_body[0])?;
        if matches!(jump, GuardJump::Break(_) | GuardJump::Continue(_))
            && (self.body_has_defer || self.in_block > 0)
        {
            return None;
        }
        if !is_flat_logic_cond(cond, V2BinOp::Or) {
            return None;
        }
        let (if_start, cond_start, body_open, body_close) = self.plain_if_bounds(*span)?;
        if self
            .source
            .get(cond_start..body_open)
            .is_none_or(has_comment)
            || self
                .source
                .get(body_open + 1..body_close)
                .is_none_or(has_comment)
        {
            return None;
        }
        Some((*span, jump, if_start, cond_start, body_open, body_close))
    }

    /// Whether `s` and its single inner statement form an eligible `if a { if b { .. } }` pair
    /// (no `else`, no comments/attributes between headers or closing braces, homogeneous `&&`
    /// conditions). Used both to walk contiguous eligible chains and to suppress duplicate
    /// warnings on inner levels of a 3+-deep nest.
    fn collapsible_if_step<'a>(
        &self,
        s: &'a V2Stmt,
    ) -> Option<(Span, IfBounds, &'a V2Stmt, IfBounds)> {
        let V2Stmt::If {
            span: outer_span,
            cond: outer_cond,
            then_body,
            else_body: outer_else,
        } = s
        else {
            return None;
        };
        if !outer_else.is_empty() || then_body.len() != 1 {
            return None;
        }
        let inner = &then_body[0];
        let V2Stmt::If {
            span: inner_span,
            cond: inner_cond,
            else_body: inner_else,
            ..
        } = inner
        else {
            return None;
        };
        if !inner_else.is_empty()
            || !is_flat_logic_cond(outer_cond, V2BinOp::And)
            || !is_flat_logic_cond(inner_cond, V2BinOp::And)
        {
            return None;
        }
        let outer_bounds = self.plain_if_bounds(*outer_span)?;
        let inner_bounds = self.plain_if_bounds(*inner_span)?;
        let (_, outer_cond_start, outer_open, outer_close) = outer_bounds;
        let (inner_if, inner_cond_start, inner_open, inner_close) = inner_bounds;
        let blank = |from: usize, to: usize| {
            from <= to
                && self
                    .source
                    .get(from..to)
                    .is_some_and(|gap| gap.trim().is_empty())
        };
        if !(blank(outer_open + 1, inner_if)
            && blank(inner_close + 1, outer_close)
            && self
                .source
                .get(outer_cond_start..outer_open)
                .is_some_and(|s| !has_comment(s))
            && self
                .source
                .get(inner_cond_start..inner_open)
                .is_some_and(|s| !has_comment(s)))
        {
            return None;
        }
        Some((*outer_span, outer_bounds, inner, inner_bounds))
    }

    /// `collapsible_if`: `if a { if b { X } }` (or a deeper contiguous nest) with no `else`,
    /// no intervening comments or attributes, and homogeneous `&&`-flattenable conditions that
    /// compile to the exact same bytes. Inner levels of a chain are proposed independently and
    /// suppressed in `keep_pending` only when a covering outer `collapsible_if` passes
    /// `same_bytes` verification.
    fn collapsible_if(&mut self, s: &V2Stmt) {
        let Some((outer_span, outer_bounds, mut cur, mut last_bounds)) =
            self.collapsible_if_step(s)
        else {
            return;
        };
        let (outer_if, outer_cond_start, outer_open, outer_close) = outer_bounds;
        let mut conds = vec![
            self.source[outer_cond_start..outer_open].trim(),
            self.source[last_bounds.1..last_bounds.2].trim(),
        ];
        while let Some((_, _, next, next_bounds)) = self.collapsible_if_step(cur) {
            conds.push(self.source[next_bounds.1..next_bounds.2].trim());
            cur = next;
            last_bounds = next_bounds;
        }
        let combined = conds.join(" && ");
        let (_, _, last_open, last_close) = last_bounds;
        self.secondary = true;
        self.propose(
            COLLAPSIBLE_IF,
            outer_span,
            "this `if` block holds only another `if`".to_owned(),
            "combine both conditions with `&&`: `if a && b { .. }`".to_owned(),
            format!("if {combined} {{ .. }}"),
            vec![
                TextEdit {
                    start: outer_if,
                    end: last_open,
                    replacement: format!("if {combined} "),
                },
                TextEdit {
                    start: last_close + 1,
                    end: outer_close + 1,
                    replacement: String::new(),
                },
            ],
            None,
        );
        self.secondary = false;
    }

    fn enum_wildcard(&mut self, pats: &[&MatchPattern]) {
        let Some(wild) = pats.iter().find_map(|p| match p {
            MatchPattern::Wildcard(s) => Some(*s),
            _ => None,
        }) else {
            return;
        };
        // Every alternative of an OR-pattern (`Mode::Low | Mode::High`) names its variant.
        fn alternatives<'p>(p: &'p MatchPattern, out: &mut Vec<&'p MatchPattern>) {
            match p {
                MatchPattern::Or(_, alts) => alts.iter().for_each(|a| alternatives(a, out)),
                other => out.push(other),
            }
        }
        let mut flat = Vec::new();
        for p in pats {
            match p {
                MatchPattern::Wildcard(_) => {}
                other => alternatives(other, &mut flat),
            }
        }
        let mut enum_name: Option<&str> = None;
        let mut named = BTreeSet::new();
        for p in flat {
            match p {
                MatchPattern::Path(_, segs) if segs.len() == 2 => {
                    if enum_name.is_some_and(|e| e != segs[0]) {
                        return;
                    }
                    enum_name = Some(&segs[0]);
                    named.insert(segs[1].as_str());
                }
                _ => return,
            }
        }
        let Some(name) = enum_name else {
            return;
        };
        let Some(Some(variants)) = self.enums.get(name) else {
            return;
        };
        if named.iter().any(|n| !variants.iter().any(|v| v == n)) {
            return;
        }
        let missing: Vec<&String> = variants
            .iter()
            .filter(|v| !named.contains(v.as_str()))
            .collect();
        match missing.as_slice() {
            [] => self.emit(
                ENUM_WILDCARD_ALL_COVERED,
                wild,
                format!("every variant of `{name}` is already matched, so this `_` arm only runs for an out-of-range value"),
                Some("remove the `_` arm".to_owned()),
                None,
                Some("to handle out-of-range raw values on purpose, type the value `i16` instead of the enum".to_owned()),
            ),
            [one] => self.emit(
                ENUM_WILDCARD_SINGLE_VARIANT,
                wild,
                format!("this `_` arm stands for exactly one variant, `{name}::{one}`"),
                Some(format!("name it, so a variant added later is not silently caught: `{name}::{one} => ...`")),
                Some(format!("{name}::{one}")),
                None,
            ),
            _ => {}
        }
    }

    fn dropped_bool_call(&mut self, span: Span, expr: &V2Expr) {
        let (name, kind) = match expr {
            // A call handing out `&mut` locals is made for those writes; its result is
            // often redundant with them.
            V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }
                if args
                    .iter()
                    .any(|a| matches!(a.value, V2Expr::MutRef { .. })) =>
            {
                return;
            }
            V2Expr::Call { callee, .. } => match self.call_kind(callee) {
                Some(k) => k,
                None => return,
            },
            // The help spells the receiver: `is_type` alone is no callable.
            V2Expr::MethodCall {
                receiver, method, ..
            } if method == "is_type" => {
                fn dotted(e: &V2Expr) -> Option<String> {
                    match e {
                        V2Expr::Ident(_, r) => Some(r.clone()),
                        V2Expr::Field { base, field, .. } => {
                            Some(format!("{}.{field}", dotted(base)?))
                        }
                        _ => None,
                    }
                }
                let receiver = dotted(receiver).unwrap_or_else(|| "<object>".to_owned());
                (format!("{receiver}.is_type"), RetKind::Bool)
            }
            V2Expr::MethodCall {
                receiver, method, ..
            } if is_ident(receiver, "self")
                && !matches!(
                    method.as_str(),
                    "run_functional"
                        | "play_sound"
                        | "stop_all_sounds"
                        | "refresh"
                        | "debit_funds"
                        | "credit_funds"
                        | "push_interaction"
                        | "remove"
                        | "set"
                        | "clear"
                        | "set_all"
                        | "clear_all"
                        | "contains"
                        | "contains_all"
                        | "contains_any"
                        | "has_bit"
                        | "set_bit"
                        | "clear_bit"
                ) =>
            {
                match self.symbols.returns.get(method).copied().flatten() {
                    Some(k) => (format!("self.{method}"), k),
                    None => return,
                }
            }
            _ => return,
        };
        let help = match kind {
            RetKind::Result => format!(
                "propagate the failure with `{name}(..)?;`, test it with `if !{name}(..) {{ ... }}`, or drop it on purpose with `let _ = {name}(..);`"
            ),
            RetKind::Bool => format!(
                "test it: `if {name}(..) {{ ... }}`, return it, or drop it on purpose with `let _ = {name}(..);`"
            ),
            RetKind::Other => return,
        };
        self.emit(
            DROPPED_BOOL_CALL,
            span,
            format!(
                "the {} result of `{name}` is dropped",
                if kind == RetKind::Result {
                    "`Result`"
                } else {
                    "`bool`"
                }
            ),
            Some(help),
            None,
            None,
        );
    }

    fn loop_exits_or_yields(&self, label: Option<&str>, body: &[V2Stmt]) -> bool {
        if jumps_out_of_loop(body, label, self.raw_edges) {
            return true;
        }
        // The statements control can reach: a dead `idle(1);` does not yield.
        let mut live: Vec<&V2Stmt> = Vec::new();
        fn reach<'a>(list: &'a [V2Stmt], raw_edges: bool, out: &mut Vec<&'a V2Stmt>) {
            for (i, s) in list.iter().enumerate() {
                out.push(s);
                for b in stmt_blocks(s) {
                    reach(b, raw_edges, out);
                }
                if ends_list(list, i, raw_edges) {
                    break;
                }
            }
        }
        reach(body, self.raw_edges, &mut live);
        let yields = |e: &V2Expr| match e {
            V2Expr::Try { .. } => true,
            V2Expr::Call { callee, .. } => match callee.as_ref() {
                V2Expr::Ident(_, n) => {
                    // A user's only when some file of the set declares the name and, outside
                    // a template, this body can call it: a helper of the name in another
                    // object hides no builtin. An unknown scope (a glob, an imported
                    // template) stays as wide as the file set. In a template any name may
                    // be a user's, since an object in another file may extend it.
                    let user =
                        self.symbols.user_defined(n) && (self.in_template || self.user_fn(n));
                    user || !NON_YIELDING_CALLS.contains(&n.as_str())
                }
                V2Expr::Path(_, segs)
                    if segs.len() == 2 && crate::v2::lower::is_builder_noun(&segs[0]) =>
                {
                    matches!(
                        segs[0].as_str(),
                        "Anim"
                            | "Route"
                            | "Snap"
                            | "GoToRelative"
                            | "Dialog"
                            | "CreateObject"
                            | "RunTreeByName"
                    )
                }
                _ => true,
            },
            V2Expr::MethodCall { method, .. } => {
                if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
                    matches!(
                        chain.noun,
                        "Anim"
                            | "Route"
                            | "Snap"
                            | "GoToRelative"
                            | "Dialog"
                            | "CreateObject"
                            | "RunTreeByName"
                    )
                } else {
                    !NON_YIELDING_METHODS.contains(&method.as_str())
                }
            }
            _ => false,
        };
        live.into_iter().any(|s| {
            let mut found = matches!(
                s,
                V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } | V2Stmt::RawAir { .. }
            );
            for e in stmt_exprs(s) {
                walk_expr(e, &mut |x| found |= yields(x));
            }
            found
        })
    }

    /// Reports the first `self` after `stack_obj` is reassigned, once per reassignment.
    /// Returns whether `list` ends the clobbered state (a `stack_obj = self` restore, or a
    /// report) anywhere, and the state where control leaves `list` (its end, or a statement
    /// that always leaves it).
    fn clobber_walk(&mut self, list: &[V2Stmt], clobbered: Option<Span>) -> (bool, Option<Span>) {
        // A `let` in this list ends with it: a shadowing binding's handle state does not
        // leak out (stores to outer bindings do).
        let declared: BTreeSet<String> = list
            .iter()
            .filter_map(|s| match s {
                V2Stmt::Let { name, .. }
                | V2Stmt::LetSome { name, .. }
                | V2Stmt::LetUninit { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        let outer: BTreeSet<String> = declared
            .iter()
            .filter(|n| self.self_handles.contains(*n))
            .cloned()
            .collect();
        // Control goes on past a list that always leaves by `return` (no jump out of it) only
        // by a raw jump: its handle stores do not reach what follows it.
        let leaves = !self.raw_edges && list.iter().any(stmt_leaves) && !jumps_out(list);
        let before = leaves.then(|| self.self_handles.clone());
        let walked = self.clobber_walk_list(list, clobbered);
        for name in declared {
            if outer.contains(&name) {
                self.self_handles.insert(name);
            } else {
                self.self_handles.remove(&name);
            }
        }
        if let Some(before) = before {
            self.self_handles = before;
        }
        walked
    }

    fn clobber_walk_list(
        &mut self,
        list: &[V2Stmt],
        mut clobbered: Option<Span>,
    ) -> (bool, Option<Span>) {
        let finds_best = |e: &V2Expr| {
            let mut found = false;
            walk_expr(e, &mut |x| {
                found |= matches!(x, V2Expr::Call { callee, .. }
                    if is_ident(callee, "find_best_interaction"));
            });
            found
        };
        let mut ended = false;
        // The `defer` bodies of this list, run when control leaves it, each with the handles
        // held where it was registered (a later `let` may shadow one it names).
        let mut defers: Vec<(&[V2Stmt], BTreeSet<String>)> = Vec::new();
        // Whether the state where control leaves the list is `clobbered`: it is at the list's
        // end, or at a jump statement in it that leaves. A compound statement that leaves (an
        // `if` whose branches return, an endless loop) leaves it in states not told apart.
        let mut exit_known = !self.raw_edges;
        for (i, s) in list.iter().enumerate() {
            // A local that takes this object's handle before any reassignment holds it
            // (`let saved = stack_obj;`), and assigning it back restores `self`.
            let handle = |e: &V2Expr| is_ident(e, "stack_obj") || is_ident(e, "self");
            match s {
                V2Stmt::Let { name, init, .. } => {
                    if clobbered.is_none() && handle(init) {
                        self.self_handles.insert(name.clone());
                    } else {
                        self.self_handles.remove(name);
                    }
                }
                V2Stmt::Assign {
                    target: V2Expr::Ident(_, name),
                    value,
                    ..
                } if name != "stack_obj" => {
                    if clobbered.is_none() && handle(value) {
                        self.self_handles.insert(name.clone());
                    } else {
                        self.self_handles.remove(name);
                    }
                }
                _ => {}
            }
            let is_clobber = match s {
                V2Stmt::Assign {
                    target,
                    op: V2AssignOp::Set,
                    value,
                    ..
                } if is_ident(target, "stack_obj") => {
                    let restores = is_ident(value, "self")
                        || matches!(value, V2Expr::Ident(_, n) if self.self_handles.contains(n));
                    if restores {
                        clobbered = None;
                        ended = true;
                        continue;
                    }
                    // `stack_obj = stack_obj;` changes nothing.
                    !is_ident(value, "stack_obj")
                }
                // `find_best_interaction()` leaves its pick in `stack_obj`.
                other => {
                    !self.symbols.user_defined("find_best_interaction")
                        && stmt_exprs(other).into_iter().any(finds_best)
                }
            };
            if let Some(at) = clobbered
                && let Some(use_at) = stmt_exprs(s)
                    .into_iter()
                    .find_map(|e| mentions_ident(e, "self"))
            {
                self.report_clobber(use_at, at);
                clobbered = None;
                ended = true;
            }
            if is_clobber {
                clobbered = Some(stmt_span(s));
            }
            let mut inner_ended = false;
            if let V2Stmt::IfLetSome {
                name,
                then_body,
                else_body,
                ..
            } = s
            {
                // `if let Some(x)` binds a new `x` in its `then` block alone: an outer `x`
                // holding this object's handle is hidden there, and back after it.
                let held = self.self_handles.remove(name);
                inner_ended |= self.clobber_walk(then_body, clobbered).0;
                if held {
                    self.self_handles.insert(name.clone());
                } else {
                    self.self_handles.remove(name);
                }
                inner_ended |= self.clobber_walk(else_body, clobbered).0;
            } else if let V2Stmt::Block { label, body, .. } = s {
                // A block's body runs from its start. When control leaves it only by falling
                // off its end (or a last `break 'b;`), the state there goes on past the
                // block. Otherwise the paths past it are not told apart: as for an `if`, a
                // restore or report anywhere in it ends the state, and else it stands.
                let own_break = matches!(body.last(),
                    Some(V2Stmt::Break { label: Some(l), .. }) if l == label);
                let run = &body[..body.len() - usize::from(own_break)];
                let straight =
                    !self.raw_edges && !jumps_to(run, label) && !run.iter().any(stmt_leaves);
                let (body_ended, out) = self.clobber_walk(body, clobbered);
                if straight {
                    ended |= body_ended;
                    clobbered = out;
                } else {
                    inner_ended |= body_ended;
                }
            } else if let V2Stmt::Defer { body, .. } = s {
                // A `defer` body runs when control leaves this list, after what follows.
                defers.push((body, self.self_handles.clone()));
            } else {
                for b in stmt_blocks(s) {
                    inner_ended |= self.clobber_walk(b, clobbered).0;
                }
            }
            if inner_ended {
                clobbered = None;
                ended = true;
            }
            // An endless loop may never end the list (it has no cleanups to run then).
            if matches!(
                s,
                V2Stmt::While {
                    cond: V2Expr::Bool(_, true),
                    ..
                }
            ) {
                exit_known = false;
            }
            // What follows a statement that always leaves runs only by a raw jump.
            if ends_list(list, i, self.raw_edges) {
                exit_known &= matches!(
                    s,
                    V2Stmt::Return { .. }
                        | V2Stmt::ReturnError { .. }
                        | V2Stmt::Break { .. }
                        | V2Stmt::Continue { .. }
                );
                break;
            }
        }
        // Cleanups run last first, in the state where control leaves the list, and each
        // leaves its own state to the next. Where that state is not known, each is checked
        // from an unclobbered start: what it clobbers itself still counts.
        if !defers.is_empty() && !exit_known {
            clobbered = None;
        }
        for (body, held) in defers.into_iter().rev() {
            // A handle held at registration or now may be the one the body names: either
            // counts as a restore (a superset only hides findings).
            let now = self.self_handles.clone();
            self.self_handles.extend(held);
            let (body_ended, out) = self.clobber_walk(body, clobbered);
            self.self_handles.extend(now);
            ended |= body_ended;
            // The cleanups may never run, or run from states not told apart: each is checked
            // alone, and none hands its state on.
            if exit_known {
                clobbered = out;
            }
        }
        (ended, clobbered)
    }

    fn report_clobber(&mut self, use_at: Span, clobber_at: Span) {
        self.emit(
            STACK_OBJ_CLOBBER_AFTER_SELF,
            use_at,
            format!(
                "`self` here is the object `stack_obj` was set to on line {}, not this object",
                clobber_at.line
            ),
            Some("in a Sim-context body `self` follows `stack_obj`. To act on the other object, write `stack_obj.<field>` (`stack_obj.attr[N]` for a state) — it compiles to the same operand and says so; to act on this object, restore it first with `stack_obj = self;` (or a handle saved before the swap)".to_owned()),
            None,
            None,
        );
    }

    fn redundant_bool_return(&mut self, list: &[V2Stmt], i: usize) {
        let ret_bool = |s: &[V2Stmt]| match s {
            [
                V2Stmt::Return {
                    value: Some(V2Expr::Bool(_, b)),
                    ..
                },
            ] => Some(*b),
            _ => None,
        };
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = &list[i]
        else {
            return;
        };
        let Some(t) = ret_bool(then_body) else {
            return;
        };
        let other = if else_body.is_empty() {
            list.get(i + 1)
                .and_then(|n| ret_bool(std::slice::from_ref(n)))
        } else {
            ret_bool(else_body)
        };
        // Only the same-polarity form: `return c;` ends on the node that tests `c`, with
        // the same exits, so the tree's last result is unchanged. The inverted form
        // (`if c { return false; } return true;`) would need `return !c;`, which ends
        // on the opposite last result, observable at the tree's exit.
        if !t || other != Some(false) {
            return;
        }
        // The `if` lowers to the node testing `c` only when `c` cannot fold: a constant
        // comparison (`1 < 2`) folds away, leaving the node before it as the last
        // result, where `return 1 < 2;` would run a compare. A literal or `&&` / `||`
        // with one may fold in part. Each comparison must read a place or call.
        // A `defer` runs its block before each `return`, so the two forms lower
        // differently.
        // Only one test, or `a && b` of two: a longer chain lowers `return` through a
        // local. Inside `with lock` (or `defer`, `animate`) `return` leaves through the
        // block's exit, after the test.
        if may_fold(cond) || self.body_has_defer || self.in_block > 0 || !one_or_two_tests(cond) {
            return;
        }
        let suggestion = print_expr(cond).map(|c| format!("return {c};"));
        let fix = self.redundant_bool_return_fix(*span, else_body.is_empty(), list.get(i + 1));
        self.emit_with_fix(
            REDUNDANT_BOOL_RETURN,
            *span,
            "this `if` returns true when the condition holds and false otherwise".to_owned(),
            Some("return the condition directly: `return <condition>;`".to_owned()),
            suggestion,
            Some(
                "`if c { return false; } return true;` is not reported: `return !c;` ends the \
                 tree on the opposite last result"
                    .to_owned(),
            ),
            fix,
        );
    }

    /// Exact byte edit turning `if <cond> { return true; } [else { return false; } | return false;]`
    /// into `return <cond>;`, skipped when preceded by `else` or when any replaced range holds a comment.
    fn redundant_bool_return_fix(
        &self,
        if_span: Span,
        no_else: bool,
        next_stmt: Option<&V2Stmt>,
    ) -> Option<LintFix> {
        let toks = self.tokens;
        let if_idx = self.token_at(if_span)?;
        if !is_kw(toks.get(if_idx), "if") {
            return None;
        }
        // `else if c { return true; } else { return false; }` cannot become `else return c;`.
        if if_idx > 0 && is_kw(toks.get(if_idx - 1), "else") {
            return None;
        }
        let mut depth = 0i32;
        let mut open_idx = None;
        for (k, t) in toks.iter().enumerate().skip(if_idx + 1) {
            match t.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                TokenKind::LBrace if depth == 0 => {
                    open_idx = Some(k);
                    break;
                }
                TokenKind::RBrace | TokenKind::Semicolon | TokenKind::Eof => return None,
                _ => {}
            }
        }
        let open_idx = open_idx?;
        if open_idx <= if_idx + 1 {
            return None;
        }
        let close_idx = *self.brace_pairs.get(&open_idx)?;
        let if_start = self.offset(toks[if_idx].span)?;
        let cond_start = self.offset(toks[if_idx + 1].span)?;
        let open_off = self.offset(toks[open_idx].span)?;
        let cond_src = self.source.get(cond_start..open_off)?.trim();
        if cond_src.is_empty() {
            return None;
        }
        let end_off = if no_else {
            let V2Stmt::Return { span: ret_span, .. } = next_stmt? else {
                return None;
            };
            let ret_idx = self.token_at(*ret_span)?;
            if ret_idx != close_idx + 1 {
                return None;
            }
            let mut semi_idx = None;
            for (k, t) in toks.iter().enumerate().skip(ret_idx + 1) {
                match t.kind {
                    TokenKind::Semicolon => {
                        semi_idx = Some(k);
                        break;
                    }
                    TokenKind::LBrace | TokenKind::RBrace | TokenKind::Eof => return None,
                    _ => {}
                }
            }
            let semi_off = self.offset(toks[semi_idx?].span)?;
            if self.source.get(semi_off..=semi_off) != Some(";") {
                return None;
            }
            semi_off + 1
        } else {
            if !is_kw(toks.get(close_idx + 1), "else")
                || toks.get(close_idx + 2).map(|t| &t.kind) != Some(&TokenKind::LBrace)
            {
                return None;
            }
            let else_close = *self.brace_pairs.get(&(close_idx + 2))?;
            let close_off = self.offset(toks[else_close].span)?;
            if self.source.get(close_off..=close_off) != Some("}") {
                return None;
            }
            close_off + 1
        };
        if if_start >= end_off || self.source.get(if_start..end_off).is_none_or(has_comment) {
            return None;
        }
        Some(LintFix {
            edits: vec![TextEdit {
                start: if_start,
                end: end_off,
                replacement: format!("return {cond_src};"),
            }],
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        })
    }

    /// `negated_comparison`: an `if` / `while` testing `!(a op b)` whose both successors
    /// run a node before the tree can end, so the flipped compare's opposite result is
    /// never the tree's last result.
    fn negated_comparison(&mut self, list: &[V2Stmt], i: usize) {
        let next = list.get(i + 1);
        let (cond, on_true, on_false) = match &list[i] {
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => (cond, then_body.first().or(next), else_body.first().or(next)),
            // An empty body loops back to the test, which is a node.
            V2Stmt::While { cond, body, .. } => (cond, body.first().or(Some(&list[i])), next),
            _ => return,
        };
        let V2Expr::Unary {
            span,
            op: V2UnaryOp::Not,
            inner,
        } = cond
        else {
            return;
        };
        let V2Expr::Binary { lhs, op, rhs, .. } = inner.as_ref() else {
            return;
        };
        let Some(flip) = flipped(*op) else {
            return;
        };
        let sim = self.sim_body;
        let (states, consts) = (&self.states, &self.consts);
        let quiet = |s: Option<&V2Stmt>| {
            s.is_some_and(|s| {
                runs_a_quiet_node(s, sim, &|f| states.contains_key(f), &|n| consts.contains(n))
            })
        };
        if !(quiet(on_true) && quiet(on_false)) {
            return;
        }
        let operand = |e: &V2Expr| {
            print_expr(e).map(|t| {
                if matches!(e, V2Expr::Binary { .. } | V2Expr::If { .. }) {
                    format!("({t})")
                } else {
                    t
                }
            })
        };
        let (Some(op_s), Some(flip_s)) = (binop_str(*op), binop_str(flip)) else {
            return;
        };
        let suggestion = operand(lhs)
            .zip(operand(rhs))
            .map(|(l, r)| format!("{l} {flip_s} {r}"));
        let fix = self.token_at(*span).and_then(|bang_idx| {
            let (edit, close) = find_negated_comparison_edit(
                self.source,
                self.tokens,
                &|s| self.offset(s),
                bang_idx,
                self.tokens.len(),
            )?;
            // Must be the whole condition right before `{`.
            (self.tokens.get(close + 1).map(|t| &t.kind) == Some(&TokenKind::LBrace)).then(|| {
                LintFix {
                    edits: vec![edit],
                    imports: Vec::new(),
                    applicability: Applicability::MachineApplicable,
                }
            })
        });
        self.emit_with_fix(
            NEGATED_COMPARISON,
            *span,
            format!("`!(a {op_s} b)` is `a {flip_s} b`"),
            Some(format!("write the comparison with `{flip_s}`")),
            suggestion,
            Some("v2 keeps `!(a op b)` as the negated compare node with its branches swapped (the opposite last-result polarity); this one is only reported because both branches go on to a plain store that cannot fault, so the node's own result is never the tree's last result. Before a call, a primitive, `sleep` or the tree's end the result is observable, and that is not reported. If you mirror an original tree's node bytes on purpose, allow this lint".to_owned()),
            fix,
        );
    }

    fn collapsible_chain(&mut self, s: &V2Stmt) {
        let mut key: Option<String> = None;
        let mut values: Vec<String> = Vec::new();
        let mut scrutinee: Option<&V2Expr> = None;
        let mut patterns: Vec<&V2Expr> = Vec::new();
        let mut has_else = false;
        let mut cur = s;
        while let V2Stmt::If {
            cond, else_body, ..
        } = cur
        {
            let V2Expr::Binary {
                lhs,
                op: V2BinOp::Eq,
                rhs,
                ..
            } = cond
            else {
                return;
            };
            let (Some(k), Some(v)) = (place_key(lhs), pattern_text(rhs)) else {
                return;
            };
            scrutinee = Some(lhs);
            patterns.push(rhs);
            if key.as_ref().is_some_and(|x| *x != k) || values.contains(&v) {
                return;
            }
            key = Some(k);
            values.push(v);
            match else_body.as_slice() {
                [next @ V2Stmt::If { .. }] => cur = next,
                [] => break,
                _ => {
                    has_else = true;
                    break;
                }
            }
        }
        if values.len() < 3 {
            return;
        }
        let (Some(key), Some(scrutinee)) = (key, scrutinee) else {
            return;
        };
        if !self.matchable(scrutinee, &patterns) {
            return;
        }
        let arms: Vec<String> = values.iter().map(|v| format!("{v} => {{ ... }}")).collect();
        let fallback = if has_else { "_ => { ... }" } else { "_ => {}" };
        self.emit(
            COLLAPSIBLE_IF_CHAIN,
            stmt_span(s),
            format!("{} `if`s test `{key}` against one value each", values.len()),
            Some(format!(
                "write a `match`: `match {key} {{ {} {fallback} }}`",
                arms.join(" ")
            )),
            None,
            None,
        );
    }

    /// Whether `match scrutinee { patterns.. }` would compile: integer literals against an
    /// `i16` place (`temp[N]`, `param[N]`, an `i16` state), or variants of one resolved enum
    /// against a state of that enum. Places of unknown or other types are not judged.
    fn matchable(&self, scrutinee: &V2Expr, patterns: &[&V2Expr]) -> bool {
        let ty = match scrutinee {
            V2Expr::Index { base, .. } if is_ident(base, "temp") || is_ident(base, "param") => {
                StateType::I16
            }
            V2Expr::Field { base, field, .. } if is_ident(base, "self") => {
                match self.states.get(field) {
                    Some(Some(ty)) => ty.clone(),
                    _ => return false,
                }
            }
            _ => return false,
        };
        match ty {
            StateType::I16 => patterns
                .iter()
                .all(|p| pattern_text(p).is_some() && !matches!(p, V2Expr::Path(..))),
            StateType::Named(e) => patterns.iter().all(|p| match p {
                V2Expr::Path(_, segs) => {
                    segs.len() == 2
                        && segs[0] == e
                        && matches!(self.enums.get(&e), Some(Some(vs)) if vs.contains(&segs[1]))
                }
                _ => false,
            }),
            _ => false,
        }
    }

    /// `raw_bare_call_false_exit`: a `raw` block that v2 code follows, ending in a bare
    /// `call N(...);` statement, whose false edge is the tree's false exit rather than
    /// the code after the block. (Inside a block of `.air`, the false exit is visible to
    /// whoever writes `.air`; a lifted tree mirrors the original's.)
    fn raw_bare_call(&mut self, span: Span, code: &str) {
        // Comments blanked in place, so offsets into it are offsets into `code`.
        let stripped = blank_air_comments(code);
        let Some(last) = stripped
            .split([';', '{', '}'])
            .rev()
            .find(|f| !f.trim().is_empty())
        else {
            return;
        };
        // The call must be the block's last statement: nothing (not a `}`) after its `;`.
        if !stripped.trim_end().ends_with(';') {
            return;
        }
        {
            // A label (`@done:`) may start the statement.
            let mut t = last.trim();
            while let Some(rest) = t.strip_prefix('@')
                && let Some((label, after)) = rest.split_once(':')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                t = after.trim_start();
            }
            // Point at the call's own line (past any label): `t` is a slice of `stripped`.
            let pos = t.as_ptr() as usize - stripped.as_ptr() as usize;
            let Some(rest) = t.strip_prefix("call") else {
                return;
            };
            // `call N(..) -> true: @a, false: @b;` names its own edges.
            if !rest.starts_with(char::is_whitespace) || rest.contains("->") {
                return;
            }
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            let at = self.raw_span(span, pos);
            self.emit(
                RAW_BARE_CALL_FALSE_EXIT,
                at,
                format!("`{t};` as a statement exits the tree false when the call returns false"),
                Some(format!("to go on after either result, write `if {t} {{}}`; allow this lint if the false exit is meant")),
                None,
                Some("in `.air` a statement's false edge defaults to the tree's false exit; a v2 call statement goes on either way".to_owned()),
            );
        }
    }

    /// The source position of byte `pos` of the body of the `raw` block at `span`.
    fn raw_span(&self, span: Span, pos: usize) -> Span {
        let Some(&body) = self.raw_bodies.get(&(span.line, span.column)) else {
            return span;
        };
        let at = body + pos;
        let line = self.line_starts.partition_point(|&s| s <= at);
        Span::new(line, at - self.line_starts[line - 1] + 1)
    }

    /// Whether a bare call to builtin `name` in the body being linted surely means the builtin:
    /// no user function the file can call takes the name, and the body is not a template's
    /// member (an object in another file that extends the template may declare one).
    fn call_free(&self, name: &str) -> bool {
        !self.in_template && !self.user_fn(name)
    }

    /// [`Symbols::call_kind`] where the body is linted: a pure builtin's when no user
    /// function this body can call takes its name ([`Self::call_free`]), as a helper of that
    /// name in another object does not.
    fn call_kind(&self, callee: &V2Expr) -> Option<(String, RetKind)> {
        match callee {
            V2Expr::Ident(_, n)
                if matches!(n.as_str(), "can_afford" | "expr") && self.call_free(n) =>
            {
                Some((n.clone(), RetKind::Bool))
            }
            _ => self.symbols.call_kind(callee),
        }
    }

    /// [`Self::user_fn`] for a local's reads: a `create_object` counts as a user's unless the
    /// call surely is the builtin ([`Self::call_free`]), whose `mode:` name reads nothing, and
    /// a [`REL_TRY_HELPERS`] name unless it surely is `std::rel`'s.
    fn local_user_fn(&self, name: &str) -> bool {
        if name == "create_object" {
            !self.call_free(name)
        } else if REL_TRY_HELPERS.contains(&name) {
            // `std::rel`'s `try_daily(&mut x)` and its kin only write `x`.
            !self.std_rel_sure(name)
        } else {
            self.user_fn(name)
        }
    }

    fn raw_builtin(&mut self, span: Span, code: &str) {
        let code: Vec<&str> = code
            .lines()
            .map(|l| {
                let l = l.split("//").next().unwrap_or("");
                l.split('#').next().unwrap_or("")
            })
            .collect();
        // One `.air` statement per entry: only `;` ends one, never a line break.
        let code = code.join("\n");
        let mut lines: Vec<&str> = code.split(';').map(str::trim).collect();
        // The block must end its last statement and hold no empty one: `.air` reads adjacent
        // raw blocks as one stream, so `raw { f() } raw { pad(3: 0x05); }` is one padded
        // primitive, and the leading `;` of `raw { f() } raw { ; g(); }` ends `f()`.
        if lines.pop() != Some("") || lines.is_empty() || lines.iter().any(|l| l.is_empty()) {
            return;
        }
        let mut spellings = Vec::new();
        // The exact statements, while every line has one.
        let mut exact: Option<Vec<String>> = Some(Vec::new());
        // Whether a line names a frame word `local[N]` ([`Self::raw_local_form`]).
        let mut local = false;
        // Whether a line has only the spelling [`Self::raw_local_form`] gives, which stands
        // only on a build: the block must then name `local[N]`, whose finding has one.
        let mut built = false;
        for l in &lines {
            let word: String = l
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            // Only the two primitives v2 gives `padN:` bytes may carry a `pad`.
            let padded = matches!(word.as_str(), "play_sound" | "clear_motive_changes");
            if (!padded
                && l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .any(|w| w == "pad"))
                || l.contains("->")
                || l.contains('{')
                || l.contains('}')
            {
                return;
            }
            let (v2, stmt) = match RAW_BUILTINS.iter().find(|(air, _)| *air == word) {
                Some((_, v2))
                    if native_operands(&word, l[word.len()..].trim())
                        && self.call_free(v2.split('(').next().unwrap_or(v2)) =>
                {
                    ((*v2).to_owned(), None)
                }
                Some(_) => return,
                None => match self.raw_native_form(&word, l) {
                    Some(form) => form,
                    None => match self.raw_local_form(l) {
                        Some(form) => {
                            built = true;
                            form
                        }
                        None => return,
                    },
                },
            };
            local |= raw_indexes(l, "local");
            match (&mut exact, stmt) {
                (Some(list), Some(stmt)) => list.push(stmt),
                _ => exact = None,
            }
            if !spellings.contains(&v2) {
                spellings.push(v2);
            }
        }
        if built && !local {
            return;
        }
        let message = "this `raw` block only holds primitives v2 spells natively".to_owned();
        let help = format!("use {}", spellings.join(", "));
        if local {
            // A block naming `local[N]` stands only on a build: every line needs its exact
            // statement, and the native form must build the same bytes (alone, or with the
            // tree's `keep_layout`, since such a block keeps the tree's layout).
            if let Some(stmts) = exact {
                let severity =
                    rule(MANUAL_RAW_HAS_BUILTIN).map_or(Severity::Warning, |r| r.severity);
                let finding = LintDiagnostic {
                    rule: MANUAL_RAW_HAS_BUILTIN,
                    severity,
                    file: self.file.to_owned(),
                    line: span.line,
                    column: span.column,
                    message,
                    // Every statement, in order: the block is rewritten whole.
                    help: Some(format!(
                        "write the block as `{}`; v2 reads and writes `local[N]` natively",
                        stmts.join(" ")
                    )),
                    suggestion: None,
                    note: None,
                    fix: None,
                };
                self.layout_trial(span, &stmts, Some(finding));
            }
            return;
        }
        self.emit(
            MANUAL_RAW_HAS_BUILTIN,
            span,
            message,
            Some(help),
            None,
            None,
        );
        if let Some(stmts) = exact {
            self.layout_trial(span, &stmts, None);
        }
    }

    /// The v2 statement of one raw `.air` line `l` of a block naming a frame word `local[N]`
    /// (N 0..=255), or `None`: `DST OP SRC` (single spaces apart, as the `.air` printer writes
    /// it), where
    /// - DST is `local[N]`, `temp[0..7]`, a `param[N]` below the tree's compiled argument
    ///   count, `stack_obj`, or (v2.7) one of the cells below; SRC is one of those or a
    ///   literal (−32768..=32767);
    /// - OP is `:=` (v2 `=`), a compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`,
    ///   `|=`, `^=`) or `flag_set` / `flag_clear`, each spelled alike in v2.
    ///
    /// The cells v2.7 adds, each in the spelling v2 lowers back to it:
    /// - `global[N]` (N 0..=255) as `world.<name>` where the parser names it (a binding of
    ///   `global` does not change it), else as itself;
    /// - `my.attr[N]` / `my.data[N]` (N 0..=255) as `self.` in an object's own tree, or as the
    ///   running Sim's (`sim.`, `me.`) where it is a Sim: by their typed name where
    ///   `untyped_engine_field` would ask for one (an `i16` name of [`SELF_FIELDS`] /
    ///   [`SIM_FIELDS`] or [`OBJECT_WORDS`], writable when written, and on `self.` no state
    ///   of the object's of that name), else by number;
    /// - `stack.<field>[N]` as `stack_obj.<field>[N]`: `attr`, `data` and `person` (N
    ///   0..=255), `motive` (N 0..=15) and, only read, `slot` (N 0..=255; v2's slots are
    ///   read-only).
    ///
    /// (`.air` has no `dec_gt` / `inc_lt` statement: they are comparisons, and an `if` /
    /// `while` test or an edge keeps its block raw.) Each spelling is only a candidate: the
    /// block's finding stands when its native form builds the same bytes ([`LayoutTrial`]),
    /// so a line of none of `local[N]` stands only in a block that names it elsewhere. Nothing
    /// is spelled when the body rebinds a name the line uses (`temp`, `param`, `stack_obj`,
    /// `global`, `world`).
    fn raw_local_form(&self, l: &str) -> Option<(String, Option<String>)> {
        let free = |name: &str| {
            !self.bound.contains(name)
                && !self.sim_bindings.contains(name)
                && !self.const_names.contains(name)
        };
        let index = |cell: &str, base: &str| -> Option<i64> {
            let inner = cell
                .strip_prefix(base)?
                .strip_prefix('[')?
                .strip_suffix(']')?;
            air_literal(inner)
        };
        let word = |cell: &str, base: &str| index(cell, base).filter(|n| (0..=255).contains(n));
        let args_count = self
            .tree
            .as_ref()
            .and_then(|t| t.frame.as_ref())
            .and_then(|f| f.args);
        // The v2 spelling of cell `c`, which the line writes when `write`.
        let cell = |c: &str, write: bool| -> Option<String> {
            let plain = word(c, "local").is_some()
                || (free("temp") && index(c, "temp").is_some_and(|n| (0..=7).contains(&n)))
                || (free("param")
                    && index(c, "param").is_some_and(|n| {
                        args_count.is_some_and(|args| usize::try_from(n).is_ok_and(|n| n < args))
                    }))
                || (c == "stack_obj" && free("stack_obj"));
            if plain {
                return Some(c.to_owned());
            }
            if let Some(n) = word(c, "global") {
                // The parser reads `world.<name>` as `global[N]` whatever `world` is bound
                // to (`parser::world_global`), so no binding blocks it.
                let named = crate::v2::parser::WORLD_GLOBALS
                    .iter()
                    .find(|(_, i)| i64::from(*i) == n);
                return match named {
                    Some((name, _)) => Some(format!("world.{name}")),
                    None => free("global").then(|| format!("global[{n}]")),
                };
            }
            for field in ["attr", "data"] {
                let Some(n) = word(c, &format!("my.{field}")) else {
                    continue;
                };
                // `self` is never a binding (v2.4); a Sim name a `let` rebinds is not the Sim.
                let (root, table) = if self.object_tree {
                    ("self", SELF_FIELDS)
                } else {
                    let sim = self.sims.iter().find(|s| !self.bound.contains(*s))?;
                    (sim.as_str(), SIM_FIELDS)
                };
                // On `self.`, a state of the name reads the state: only where the object's
                // members (and its template's) are known to declare none. On `me.`, a BCON
                // table `me` of a template in another file would take the name.
                let unshadowed = |name: &str| match root {
                    "self" => self
                        .body_scope
                        .as_ref()
                        .is_some_and(|scope| !scope.states.contains(name)),
                    "me" => !self.foreign_template,
                    _ => true,
                };
                // Past the static table, the `i16` object words (`self.surface_score`) that
                // `untyped_engine_field` proposes: no flags word and no enum, which an `i16`
                // operand does not always type-check as.
                let words = OBJECT_WORDS
                    .iter()
                    .filter(|f| data_flags(f.index).is_none() && !ENUM_WORDS.contains(&f.name));
                let typed = table.iter().chain(words).find(|f| {
                    f.cell == field
                        && f.index == n
                        && !f.object_id
                        && (f.writable || !write)
                        && unshadowed(f.name)
                });
                return Some(match typed {
                    Some(f) => format!("{root}.{}", f.name),
                    None => format!("{root}.{field}[{n}]"),
                });
            }
            for field in ["attr", "data", "person", "slot", "motive"] {
                if let Some(n) = word(c, &format!("stack.{field}")) {
                    let ok = match field {
                        "slot" => !write,
                        "motive" => n <= 15,
                        _ => true,
                    };
                    return (ok && free("stack_obj")).then(|| format!("stack_obj.{field}[{n}]"));
                }
            }
            None
        };
        let mut parts = l.split(' ');
        let (Some(dst), Some(op), Some(src), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        let written = cell(dst, true)?;
        let read = match cell(src, false) {
            Some(read) => read,
            None if air_literal(src).is_some_and(|n| (-32768..=32767).contains(&n)) => {
                src.to_owned()
            }
            None => return None,
        };
        let stmt = match op {
            ":=" => format!("{written} = {read};"),
            "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" => {
                format!("{written} {op} {read};")
            }
            "flag_set" => format!("{written}.set_bit({read});"),
            "flag_clear" => format!("{written}.clear_bit({read});"),
            _ => return None,
        };
        Some((format!("`{}`", &stmt[..stmt.len() - 1]), Some(stmt)))
    }

    /// The name of a `const` in scope whose value is the GUID literal `v` (above `0xFFFF`,
    /// where `magic_guid_literal` would flag the literal), for the v2 statement of a raw
    /// `set_to_next(.., guid: v, dest: local[N])`: a constant the body sees ([`guid_scope`]:
    /// the file's, its template's, its own) that it has not rebound, that no block `const`
    /// or `const` parameter of the file names (it may shadow the constant here), and that is
    /// no word v2 reads otherwise ([`GUID_NAME_RESERVED`]: `true` is the boolean).
    /// `GUID_XXXXXXXX` (its hex digits) is preferred, then the first such name in order. The
    /// statement stands only on a build ([`layout_pins`]), so a name that resolves otherwise
    /// costs the finding, never its bytes.
    fn guid_const(&self, v: &str) -> Option<String> {
        let n = air_literal(v).filter(|n| (0x1_0000..=0xFFFF_FFFF).contains(n))?;
        // A block `const` or `const` parameter of the name may shadow it: skip the name.
        let free = |name: &str| {
            !self.bound.contains(name)
                && !self.sim_bindings.contains(name)
                && !self.block_const_names.contains(name)
                && !GUID_NAME_RESERVED.contains(&name)
        };
        let names: Vec<&String> = self
            .guid_scope
            .iter()
            .filter(|(name, value)| **value == n && free(name))
            .map(|(name, _)| name)
            .collect();
        let preferred = format!("GUID_{n:08X}");
        names
            .iter()
            .find(|name| **name == &preferred)
            .or_else(|| names.first())
            .map(|name| (*name).clone())
    }

    /// The `keep_layout` edit for a lifecycle hook inside `impl Object`.
    /// For appended hooks (`init`, `load`, `reset`, `cleanup`) composed with a same-file
    /// template, the hook that carries the `#[frame]` / `#[bhav]` header (or the template's
    /// hook when neither has one) is the pin site.
    fn lifecycle_pin(&self, head: &crate::v2::ast::LifecycleBlock) -> Option<(TextEdit, String)> {
        let (target_span, target_frame) = if head.kind != crate::v2::ast::LifecycleKind::Run
            && let Some((tpl_span, tpl_frame)) = self.template_lifecycle_hooks.get(&head.kind)
        {
            if head.frame.as_ref().is_some_and(|f| f.keep_layout)
                || tpl_frame.as_ref().is_some_and(|f| f.keep_layout)
            {
                return None;
            }
            if head.frame.is_some() {
                (head.span, head.frame.as_ref())
            } else {
                (*tpl_span, tpl_frame.as_ref())
            }
        } else {
            (head.span, head.frame.as_ref())
        };
        let (fix, advice) = self.keep_layout_fix(target_span, target_frame)?;
        let line = self.line_starts.partition_point(|&s| s <= fix.start);
        Some((fix, format!("{advice} on line {line}")))
    }

    /// The edit adding `keep_layout` to the header of the tree whose keyword (`fn`, or a
    /// lifecycle keyword) is at `span`, when the tree (header `frame`) has no pin yet, and the
    /// help's advice for it ([`pin_sites`]).
    fn keep_layout_fix(
        &self,
        span: Span,
        frame: Option<&crate::v2::ast::TreeFrame>,
    ) -> Option<(TextEdit, String)> {
        if frame.is_some_and(|f| f.keep_layout) {
            return None;
        }
        let site = self.pin_sites.get(&(span.line, span.column))?;
        let start = self.offset(site.at)? + site.past;
        Some((
            TextEdit {
                start,
                end: start,
                replacement: site.text.to_owned(),
            },
            site.advice.to_owned(),
        ))
    }

    /// Queues the `keep_layout` trial of the `manual_raw_has_builtin` finding at `span`
    /// ([`LayoutTrial`]): the raw block becomes `stmts`, and the pin goes in the header of the
    /// `#[bhav] fn` or lifecycle tree being linted. Not for a tree that already has the pin
    /// (the block keeps nothing more), a block holding a comment (the rewrite would drop it),
    /// a template no object of the file builds, or the body of a functional, an interaction or
    /// an inline fn (their trees take no header).
    ///
    /// With `finding` (a block naming `local[N]`), the trial is the finding's own byte check:
    /// it stands when the native form builds the same bytes, alone or with the pin (then
    /// saying so); it is tried in any body, with no pin where the tree takes none.
    fn layout_trial(&mut self, span: Span, stmts: &[String], finding: Option<LintDiagnostic>) {
        let (pin, advice) = match self.layout_pin.clone() {
            Some((pin, advice)) => (Some(pin), advice),
            None if finding.is_some() => (None, String::new()),
            None => return,
        };
        if self.unbuilt {
            return;
        }
        let (Some(start), Some(&end)) = (
            self.offset(span),
            self.raw_ends.get(&(span.line, span.column)),
        ) else {
            return;
        };
        let Some(block) = self.source.get(start..end) else {
            return;
        };
        if has_comment(block) || block.contains('#') || block.contains("/*") {
            return;
        }
        // A body lowering walks more than once (a `const` selector's specializations) meets
        // the block once per copy; its one source edit is one trial (the first copy's: the
        // build checks the edit against every copy).
        if self.layout_trials.iter().any(|t| t.at == span) {
            return;
        }
        let line = self.lines.get(span.line - 1).copied().unwrap_or_default();
        let indent = &line[..line.len() - line.trim_start().len()];
        self.layout_trials.push(LayoutTrial {
            at: span,
            object: self.object.clone(),
            native: TextEdit {
                start,
                end,
                replacement: stmts.join(&format!("\n{indent}")),
            },
            pin,
            advice,
            finding,
        });
    }

    /// The v2 spelling of one raw `.air` statement `l` (leading word `word`) that PR I-3's
    /// forms spell with the same operands, or `None`:
    /// - `remove_object(me | stack_obj, flags: N)` (target 2 has no v2 spelling);
    /// - `find_best_object(kind, flags: N)` with no `origin:`, as an `if` / `while` test;
    /// - `set_to_next(mode, dest: X)` into `temp[0..7]`, or `param[N]` below the tree's
    ///   compiled argument count (not `beside`, which takes `local:`);
    /// - `temp[K] := scope(21, 9 | 11)` or `scope(33, F)`: the stack object's `object_type` /
    ///   `sub_index`, and `job_field(F)`.
    ///
    /// And PR I-4's (#469), each lowering to the statement's own `.air` text:
    /// - `play_sound(N [, false | true | stack_obj [: bool]]) pad(i: 0xNN, ..)` with a
    ///   literal FWAV id, as `play_sound(N, false | stack_obj, padI: 0xNN)` (an explicit target,
    ///   so the spelling does not depend on the tree's context); not `flags:`, not a pad of
    ///   bytes 0, 1 or 4, which the call spells, and not without a pad (wave 1 leaves that raw,
    ///   since v2 would rather name a declared `sound`);
    /// - `clear_motive_changes() [pad(i: 0xNN, ..)]`, as `clear_motive_changes(padI: 0xNN)`;
    /// - `reach(mode: M, moves: B [, param: P])`: mode 1 as `slot: param[P]` (P below the
    ///   tree's compiled argument count; `.air` defaults P to 0), any other mode only with P 0;
    /// - `temp[K] := scope(S, N)` and `scope(S, N) := X` (X a literal, `temp[J]` or a
    ///   `param[J]` as above) for the cells #469 spells: `advert.delta[N]` (12, N 0..16),
    ///   `stack_obj.sprite_flags[temp[N]]` (27), `me.person[temp[N]]` (30) and
    ///   `stack_obj.person[temp[N]]` (31) with N 0..=7; and the read-only neighbor cells
    ///   `stack_obj.neighbor.<field>` / `.field[N]` (24, N 0..=9) and
    ///   `stack_obj.neighbor.person[N]` (32, N 0..=255).
    ///
    /// `make_new_character` is not spelled: v2 reads skin, age and sex from named `i16` locals,
    /// and a raw block names only frame words, which a v2 local need not land on.
    ///
    /// Raw code cannot name a v2 local, and `has_function[N]` (`scope(35, N)`) is a `bool`
    /// no `temp` takes, so neither is a store here. Nothing is spelled when the body rebinds
    /// the name the spelling uses (`temp`, `param`, `me`, `stack_obj`), or a user function
    /// shadows the builtin.
    ///
    /// With the spelling (for the help), the exact v2 statement the line becomes, where the
    /// form gives one (`None` for a test, or a form the help spells with `..`): the
    /// `keep_layout` trial builds it ([`LayoutTrial`]).
    fn raw_native_form(&self, word: &str, l: &str) -> Option<(String, Option<String>)> {
        let rest = l[word.len()..].trim();
        let args = || -> Option<Vec<&str>> {
            let inner = rest.strip_prefix('(')?.strip_suffix(')')?.trim();
            (!inner.is_empty()).then(|| inner.split(',').map(str::trim).collect())
        };
        let in_range =
            |v: &str, lo: i64, hi: i64| air_literal(v).is_some_and(|n| (lo..=hi).contains(&n));
        // A builtin, or a name the body has not rebound.
        let free = |name: &str| {
            !self.bound.contains(name)
                && !self.sim_bindings.contains(name)
                && !self.const_names.contains(name)
                && !self.user_fn(name)
        };
        // A builtin's call name: in a template's member, an extending object's member of
        // that name would take the call.
        let free_call = |name: &str| free(name) && !self.in_template;
        let index = |cell: &str, base: &str| -> Option<i64> {
            let inner = cell
                .strip_prefix(base)?
                .trim_start()
                .strip_prefix('[')?
                .strip_suffix(']')?;
            air_literal(inner.trim())
        };
        let temp =
            |cell: &str| free("temp") && index(cell, "temp").is_some_and(|n| (0..=7).contains(&n));
        let args_count = self
            .tree
            .as_ref()
            .and_then(|t| t.frame.as_ref())
            .and_then(|f| f.args);
        let param = |cell: &str| {
            free("param")
                && index(cell, "param").is_some_and(|n| {
                    args_count.is_some_and(|args| usize::try_from(n).is_ok_and(|n| n < args))
                })
        };
        match word {
            "remove_object" if free_call("remove_object") => {
                let args = args()?;
                let (target, opts) = args.split_first()?;
                // `.air` reads `me` / `self` / `0` as the frame's object, as v2's `me` is.
                let target = match (*target, air_literal(target)) {
                    ("me" | "self", _) | (_, Some(0)) if free("me") && !self.me_bcon => "me",
                    ("stack_obj", _) | (_, Some(1)) if free("stack_obj") => "stack_obj",
                    _ => return None,
                };
                let mut flags = 0i64;
                for o in opts {
                    let (k, v) = o.split_once(':')?;
                    match (k.trim(), v.trim()) {
                        ("flags", v) => {
                            flags |= air_literal(v).filter(|n| (0..=255).contains(n))?
                        }
                        ("no_yield", "true") => flags |= 1,
                        ("skip_resets", "true") => flags |= 2,
                        ("no_yield" | "skip_resets", "false") => {}
                        _ => return None,
                    }
                }
                let v2 = if flags == 0 {
                    format!("remove_object({target})")
                } else {
                    format!("remove_object({target}, {flags})")
                };
                let exact = format!("{v2};");
                Some((v2, Some(exact)))
            }
            "find_best_object" if free_call("find_best_object") => {
                let args = args()?;
                let (kind, opts) = args.split_first()?;
                let searched = |k: &crate::parser::FunctionKind| {
                    k.search != crate::parser::FunctionSearch::None
                };
                let named = match air_literal(kind) {
                    Some(n) => crate::parser::FUNCTION_KINDS
                        .iter()
                        .any(|k| i64::from(k.function) == n && searched(k)),
                    None => crate::parser::function_kind(kind).is_some_and(searched),
                };
                let ok = named
                    && opts.len() <= 1
                    && opts.iter().all(|o| match o.split_once(':') {
                        Some((k, v)) => k.trim() == "flags" && in_range(v.trim(), 0, 255),
                        None => in_range(o, 0, 255),
                    });
                // Only where `self` is the object: in a Sim's body, v2 saves and restores the
                // entry stack object around the search for a later `self`, which the raw
                // block does not.
                (ok && self.object_me).then(|| {
                    (
                        "`find_best_object(..)` as an `if` / `while` test".to_owned(),
                        None,
                    )
                })
            }
            "set_to_next" if free_call("set_to_next") => {
                const MODES: &[&str] = &[
                    "all",
                    "person",
                    "non_person",
                    "part",
                    "tile",
                    "guid",
                    "neighbor",
                    "category",
                    "neighbor_guid",
                    "on_tile",
                    "career",
                    "family",
                ];
                let args = args()?;
                let (mode, opts) = args.split_first()?;
                let mode_ok = MODES.contains(mode)
                    || air_literal(mode).is_some_and(|n| (0..=12).contains(&n) && n != 9);
                let mut dest = false;
                // Into a frame word `local[N]` (since #512): the statement is the line itself,
                // and the finding stands only on a build ([`Self::raw_local_form`]).
                let mut local_dest = false;
                let ok = mode_ok
                    && opts.iter().all(|o| match o.split_once(':') {
                        Some((k, v)) => match k.trim() {
                            "guid" => in_range(v.trim(), 0, 0xFFFF_FFFF),
                            "dest" | "into" if !dest => {
                                dest = true;
                                local_dest = index(v.trim(), "local")
                                    .is_some_and(|n| (0..=255).contains(&n));
                                temp(v.trim()) || param(v.trim()) || local_dest
                            }
                            _ => false,
                        },
                        // A positional GUID.
                        None => in_range(o, 0, 0xFFFF_FFFF),
                    });
                (ok && dest).then(|| {
                    if local_dest {
                        let mut dest_expr = String::new();
                        let mut guid_expr: Option<String> = None;
                        for (i, a) in args.iter().enumerate().skip(1) {
                            match a.split_once(':') {
                                Some((k, v)) if matches!(k.trim(), "dest" | "into") => {
                                    dest_expr = v.trim().to_owned();
                                }
                                Some((k, v)) if k.trim() == "guid" => {
                                    guid_expr = Some(
                                        self.guid_const(v.trim())
                                            .unwrap_or_else(|| v.trim().to_owned()),
                                    );
                                }
                                None if i > 0 => {
                                    guid_expr =
                                        Some(self.guid_const(a).unwrap_or_else(|| (*a).to_owned()));
                                }
                                _ => {}
                            }
                        }
                        let (ctor, used_guid) = match (*mode, guid_expr.as_deref()) {
                            ("guid" | "4", Some(g)) => (format!("SetToNext::guid({g})"), true),
                            ("neighbor_guid" | "7", Some(g)) => {
                                (format!("SetToNext::neighbor_guid({g})"), true)
                            }
                            ("all" | "0", _) => ("SetToNext::all()".to_owned(), false),
                            ("person" | "1", _) => ("SetToNext::person()".to_owned(), false),
                            ("non_person" | "2", _) => {
                                ("SetToNext::non_person()".to_owned(), false)
                            }
                            ("part" | "tile" | "3", _) => ("SetToNext::part()".to_owned(), false),
                            ("neighbor" | "5", _) => ("SetToNext::neighbor()".to_owned(), false),
                            ("category" | "6", _) => ("SetToNext::category()".to_owned(), false),
                            ("on_tile" | "8", _) => ("SetToNext::on_tile()".to_owned(), false),
                            ("career" | "10", _) => ("SetToNext::career()".to_owned(), false),
                            ("family" | "12", _) => ("SetToNext::family()".to_owned(), false),
                            (other, _) => (format!("SetToNext::mode({other})"), false),
                        };
                        let guid_mod = match guid_expr {
                            Some(g) if !used_guid => format!(".guid({g})"),
                            _ => String::new(),
                        };
                        let call = format!("{ctor}{guid_mod}.step(&mut {dest_expr})");
                        (format!("`{call}`"), Some(format!("{call};")))
                    } else {
                        ("SetToNext::...step(&mut ..)".to_owned(), None)
                    }
                })
            }
            "play_sound" | "clear_motive_changes" if free_call(word) => {
                // `name(args)`, then an optional `pad(i: 0xNN, ..)`.
                let close = rest.find(')')?;
                let inner = rest.strip_prefix('(')?[..close - 1].trim();
                let after = rest[close + 1..].trim();
                let mut pads: Vec<(u8, u8)> = Vec::new();
                if !after.is_empty() {
                    let bytes = after
                        .strip_prefix("pad")?
                        .trim_start()
                        .strip_prefix('(')?
                        .strip_suffix(')')?;
                    for b in bytes.split(',') {
                        let (i, v) = b.split_once(':')?;
                        let i = u8::try_from(air_literal(i.trim())?).ok()?;
                        let v = u8::try_from(air_literal(v.trim())?).ok()?;
                        pads.push((i, v));
                    }
                }
                // The call's own operands, as the `.air` encoder lays them out.
                let (opcode, base, spelled, target) = if word == "clear_motive_changes" {
                    if !inner.is_empty() {
                        return None;
                    }
                    (29, [0, 0, 0, 1, 0, 0, 0, 0], &[][..], None)
                } else {
                    // Wave 1 leaves an unpadded sound raw: v2 would rather name a declared
                    // sound.
                    if pads.is_empty() {
                        return None;
                    }
                    let mut args = inner.split(',').map(compact_air);
                    let sound = u16::try_from(air_literal(&args.next()??)?).ok()?;
                    let on_stack = match args.next().map(|a| a.unwrap_or_default()).as_deref() {
                        None | Some("false" | "stack_obj:false") => false,
                        Some("true" | "stack_obj" | "stack_obj:true") => true,
                        Some(_) => return None,
                    };
                    if args.next().is_some() {
                        return None;
                    }
                    let [s0, s1] = sound.to_le_bytes();
                    let flags = if on_stack { 2 } else { 0 };
                    let target = match (on_stack, free("stack_obj")) {
                        (false, _) => "false",
                        (true, true) => "stack_obj",
                        (true, false) => "true",
                    };
                    (
                        23,
                        [s0, s1, 0, 0, flags, 0, 0, 0],
                        &[0u8, 1, 4][..],
                        Some((sound, target)),
                    )
                };
                // v2 refuses a pad of a byte the call spells; the encoder refuses the rest
                // (order, repeats, a byte that already holds the value, a byte the VM reads).
                if pads.iter().any(|(i, _)| spelled.contains(i))
                    || (!pads.is_empty()
                        && crate::verify::apply_operand_pad(
                            opcode,
                            base,
                            &crate::ast::OperandPad::Bytes(pads.clone()),
                        )
                        .is_err())
                {
                    return None;
                }
                Some(match target {
                    None => {
                        if pads.is_empty() {
                            (
                                "clear_motive_changes()".to_owned(),
                                Some("clear_motive_changes();".to_owned()),
                            )
                        } else {
                            let mut arr = [0u8, 0, 0, 1, 0, 0, 0, 0];
                            for &(i, v) in &pads {
                                if usize::from(i) < 8 {
                                    arr[usize::from(i)] = v;
                                }
                            }
                            let bytes = arr
                                .iter()
                                .map(|b| {
                                    if *b == 0 {
                                        "0".to_owned()
                                    } else {
                                        format!("0x{b:02x}")
                                    }
                                })
                                .collect::<Vec<_>>()
                                .join(", ");
                            (
                                "clear_motive_changes([...])".to_owned(),
                                Some(format!("clear_motive_changes([{bytes}]);")),
                            )
                        }
                    }
                    Some((sound, target)) => {
                        let pad_chain = pads
                            .iter()
                            .map(|(i, v)| format!(".pad({i}, 0x{v:02x})"))
                            .collect::<String>();
                        (
                            format!("PlaySound::new(..).on({target}).pad(..).play()"),
                            Some(format!(
                                "PlaySound::new({sound}).on({target}){pad_chain}.play();"
                            )),
                        )
                    }
                })
            }
            "reach" if free_call("reach") => {
                let (mut mode, mut moves, mut slot) = (None, None, None);
                for a in args()? {
                    let (k, v) = a.split_once(':')?;
                    let v = v.trim();
                    let cell = match k.trim() {
                        "mode" => &mut mode,
                        "moves" => &mut moves,
                        "param" | "slot_param" => &mut slot,
                        _ => return None,
                    };
                    if cell.replace(v).is_some() {
                        return None;
                    }
                }
                // `.air` defaults the mode to 0.
                let mode = match mode {
                    None => 0,
                    Some(m) => air_literal(m).filter(|m| (-32768..=32767).contains(m))?,
                };
                if !moves.is_none_or(|b| matches!(b, "true" | "false")) {
                    return None;
                }
                // `.air` reads `param: param[P]` or `param: P`.
                let p = match slot {
                    None => 0,
                    Some(v) => match index(v, "param") {
                        Some(p) => p,
                        None => air_literal(v)?,
                    },
                };
                if mode == 1 {
                    param(&format!("param[{p}]"))
                        .then(|| ("Reach::new(1).slot(..).run()".to_owned(), None))
                } else {
                    (p == 0).then(|| ("Reach::new(..).run()".to_owned(), None))
                }
            }
            "remove_object"
            | "find_best_object"
            | "set_to_next"
            | "play_sound"
            | "clear_motive_changes"
            | "reach" => None,
            _ => {
                let (dst, src) = l.split_once(":=")?;
                let (dst, src) = (compact_air(dst)?, compact_air(src)?);
                let scope_cell = |cell: &str| -> Option<(i64, i64)> {
                    let inner = cell.strip_prefix("scope(")?.strip_suffix(')')?;
                    let (scope, n) = inner.split_once(',')?;
                    Some((air_literal(scope)?, air_literal(n)?))
                };
                // A cell #469 spells, readable and writable alike: its help spelling, and its
                // exact text.
                let cell = |scope: i64, n: i64| -> Option<(String, String)> {
                    let temp_n = (0..=7).contains(&n) && free("temp");
                    let indexed =
                        |base: &str| (format!("{base}[temp[..]]"), format!("{base}[temp[{n}]]"));
                    match scope {
                        12 if (0..16).contains(&n) && free("advert") => {
                            let v2 = format!("advert.delta[{n}]");
                            Some((v2.clone(), v2))
                        }
                        27 if temp_n && free("stack_obj") => {
                            Some(indexed("stack_obj.sprite_flags"))
                        }
                        30 if temp_n && free("me") && !self.me_bcon => Some(indexed("me.person")),
                        31 if temp_n && free("stack_obj") => Some(indexed("stack_obj.person")),
                        _ => None,
                    }
                };
                // A `temp[N]` / `param[N]` (checked above) or a literal, as v2 writes it.
                let operand = |text: &str| -> Option<String> {
                    ["temp", "param"]
                        .into_iter()
                        .find_map(|base| index(text, base).map(|n| format!("{base}[{n}]")))
                        .or_else(|| air_literal(text).map(|n| n.to_string()))
                };
                if temp(&dst) {
                    let (scope, n) = scope_cell(&src)?;
                    let read = match (scope, n) {
                        (21, 9) if free("stack_obj") => "stack_obj.object_type".to_owned(),
                        (21, 11) if free("stack_obj") => "stack_obj.sub_index".to_owned(),
                        (33, 0..=32767) if free_call("job_field") => format!("job_field({n})"),
                        (24, 0..=9) if free("stack_obj") => match n {
                            2 => "stack_obj.neighbor.age".to_owned(),
                            5 => "stack_obj.neighbor.friend_count".to_owned(),
                            6 => "stack_obj.neighbor.family_house".to_owned(),
                            9 => "stack_obj.neighbor.family_friend_count".to_owned(),
                            _ => format!("stack_obj.neighbor.field[{n}]"),
                        },
                        (32, 0..=255) if free("stack_obj") => {
                            format!("stack_obj.neighbor.person[{n}]")
                        }
                        _ => {
                            let (v2, exact) = cell(scope, n)?;
                            let exact = operand(&dst).map(|d| format!("{d} = {exact};"));
                            return Some((v2, exact));
                        }
                    };
                    let exact = operand(&dst).map(|d| format!("{d} = {read};"));
                    Some((read, exact))
                } else {
                    let (scope, n) = scope_cell(&dst)?;
                    if !(temp(&src) || param(&src) || in_range(&src, -32768, 32767)) {
                        return None;
                    }
                    let (v2, exact) = cell(scope, n)?;
                    let exact = operand(&src).map(|s| format!("{exact} = {s};"));
                    Some((v2, exact))
                }
            }
        }
    }

    /// `unreachable_code`: the first statement of `list` after one that always leaves it.
    /// Not in a body whose raw code has an explicit edge (`-> true: @a` / `there` / `2`):
    /// it may jump to any later statement. Not when a `raw { }` block from there on defines
    /// an `.air` label, and not for a lone `return` closing the list
    /// after an `if` / `match` whose every branch leaves (a trailing return written for the
    /// reader).
    fn unreachable_code(&mut self, list: &[V2Stmt]) {
        if self.raw_edges {
            return;
        }
        let Some(i) = list.iter().position(stmt_leaves) else {
            return;
        };
        let Some(next) = list.get(i + 1) else {
            return;
        };
        let direct = matches!(
            list[i],
            V2Stmt::Return { .. }
                | V2Stmt::ReturnError { .. }
                | V2Stmt::Break { .. }
                | V2Stmt::Continue { .. }
        );
        if !direct && i + 2 == list.len() && matches!(next, V2Stmt::Return { .. }) {
            return;
        }
        let mut labelled = false;
        walk_stmts(&list[i + 1..], &mut |s| {
            if let V2Stmt::RawAir { code, .. } = s {
                labelled |= raw_defines_label(code);
            }
        });
        if labelled {
            return;
        }
        let what = match &list[i] {
            V2Stmt::Return { .. } => "`return`",
            V2Stmt::ReturnError { .. } => "`panic!()`",
            V2Stmt::Break { .. } => "`break`",
            V2Stmt::Continue { .. } => "`continue`",
            V2Stmt::If { .. } => "every branch of the `if`",
            V2Stmt::IfLetSome { .. } => "every branch of the `if let`",
            V2Stmt::Block { .. } => "every path through the labelled block",
            _ => "every arm of the `match`",
        };
        let at = stmt_span(&list[i]);
        self.emit(
            UNREACHABLE_CODE,
            stmt_span(next),
            "unreachable code: nothing can run this statement".to_owned(),
            Some(
                "remove it, or move it before the statement that leaves; the build drops it"
                    .to_owned(),
            ),
            None,
            Some(format!(
                "{what} on line {} always leaves this block",
                at.line
            )),
        );
    }

    /// `unused_label`: a loop or block label that no `break 'l;` / `continue 'l;` in it
    /// names. Such a label builds nothing (#532), so dropping it from a loop changes no byte.
    /// v2 has no unlabelled block statement: an unused block label goes with its braces. The
    /// help proposes that only when the block declares nothing whose scope it ends and the
    /// unwrapped file builds the same bytes ([`unwrap_proofs`]; a block `const` before it
    /// specializes the block as one statement).
    fn unused_label(&mut self, s: &V2Stmt) {
        let (label, body, keyword): (&str, &[V2Stmt], Option<Span>) = match s {
            V2Stmt::Block { label, body, .. } => (label, body, None),
            // A `for` loop's `else` block cannot name the loop (#532 refuses a jump there).
            V2Stmt::While {
                label: Some(label),
                body,
                span,
                ..
            }
            | V2Stmt::ForEach {
                label: Some(label),
                body,
                span,
                ..
            } => (label, body, Some(*span)),
            _ => return,
        };
        if jumps_to(body, label) {
            return;
        }
        let toks = self.tokens;
        let is_label =
            |t: &crate::v2::lexer::Token| matches!(&t.kind, TokenKind::Label(l) if l == label);
        let message = format!("label `'{label}` is never used");
        let Some(kw) = keyword else {
            let at = stmt_span(s);
            let defers = body.iter().any(|s| matches!(s, V2Stmt::Defer { .. }));
            let declares = body.iter().any(|s| {
                matches!(
                    s,
                    V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::LetUninit { .. }
                )
            }) || self.block_binds_const(at);
            let help = if defers {
                format!(
                    "the block runs its `defer` at its `}}`; unwrapped (dropping `'{label}: {{` and its `}}`), the `defer` would run at the end of the enclosing block instead: keep the block and allow this lint"
                )
            } else {
                self.unwrap_trial(at, label, declares);
                unwrap_unproven_help(label, declares)
            };
            self.emit(UNUSED_LABEL, at, message, Some(help), None, None);
            return;
        };
        // A loop keeps its keyword's span: its label is the `'l` `:` before it.
        let label_span = self
            .token_at(kw)
            .and_then(|i| Some((toks.get(i.checked_sub(2)?)?, toks.get(i - 1)?)))
            .filter(|(l, colon)| is_label(l) && colon.kind == TokenKind::Colon)
            .map(|(l, _)| l.span);
        let at = label_span.unwrap_or(kw);
        // Lowering keeps a loop label any jump in its body spells, even one naming a
        // same-spelled label of a nested `defer` / `animate` / `else` scope.
        let (help, fix) = if spells_jump_to(body, label) {
            (
                format!(
                    "a jump inside names a nested label also spelled `'{label}`, and the build keeps this label for it: rename one of them, or keep it and allow this lint"
                ),
                None,
            )
        } else {
            let fix = label_span.and_then(|l_span| {
                let start = self.offset(l_span)?;
                let end = self.offset(kw)?;
                let slice = self.source.get(start..end)?;
                (start < end && slice.starts_with('\'') && !has_comment(slice)).then(|| LintFix {
                    edits: vec![TextEdit {
                        start,
                        end,
                        replacement: String::new(),
                    }],
                    imports: Vec::new(),
                    applicability: Applicability::MachineApplicable,
                })
            });
            (
                format!("remove `'{label}: `; a label no jump names builds nothing"),
                fix,
            )
        };
        self.emit_with_fix(UNUSED_LABEL, at, message, Some(help), None, None, fix);
    }

    /// The index of the token at `at`. Tokens are in source order, so it is searched by
    /// position, and by a scan should that ever not find it.
    fn token_at(&self, at: Span) -> Option<usize> {
        let toks = self.tokens;
        let i = toks.partition_point(|t| (t.span.line, t.span.column) < (at.line, at.column));
        if toks.get(i).is_some_and(|t| t.span == at) {
            return Some(i);
        }
        toks.iter().position(|t| t.span == at)
    }

    /// The token indices of the `{` and `}` of the labelled block whose label is at `at`.
    fn block_braces(&self, at: Span) -> Option<(usize, usize)> {
        let toks = self.tokens;
        let open = self
            .token_at(at)
            .map(|i| i + 2)
            .filter(|&i| toks.get(i).is_some_and(|t| t.kind == TokenKind::LBrace))?;
        Some((open, *self.brace_pairs.get(&open)?))
    }

    /// Whether the labelled block whose label is at `at` binds a block `const` of its own
    /// (a `const` statement at its top level; the parser has already expanded it). When its
    /// braces are not found, it is taken to (the help then stays cautious).
    fn block_binds_const(&self, at: Span) -> bool {
        let Some((open, close)) = self.block_braces(at) else {
            return true;
        };
        let mut depth = 0usize;
        self.tokens[open..close].iter().any(|t| {
            match &t.kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => depth -= 1,
                _ => {}
            }
            depth == 1 && matches!(&t.kind, TokenKind::Ident(w) if w == "const")
        })
    }

    /// Records the edit unwrapping the labelled block at `at` (dropping `'label: {` and its
    /// `}`), built once the file is ([`unwrap_proofs`]). A body lowering walks more than once
    /// meets the block once per copy: one trial.
    fn unwrap_trial(&mut self, at: Span, label: &str, declares: bool) {
        if self.unbuilt || !self.unwrap_tried.insert((at.line, at.column)) {
            return;
        }
        let Some((open, close)) = self.block_braces(at) else {
            return;
        };
        let toks = self.tokens;
        let (Some(start), Some(open_at), Some(close_at)) = (
            self.offset(at),
            self.offset(toks[open].span),
            self.offset(toks[close].span),
        ) else {
            return;
        };
        if self.source.get(open_at..=open_at) != Some("{")
            || self.source.get(close_at..=close_at) != Some("}")
            || self.source.get(start..open_at + 1).is_none_or(has_comment)
        {
            return;
        }
        self.unwrap_trials.push(UnwrapTrial {
            at,
            label: label.to_owned(),
            declares,
            fixes: vec![
                TextEdit {
                    start,
                    end: open_at + 1,
                    replacement: String::new(),
                },
                TextEdit {
                    start: close_at,
                    end: close_at + 1,
                    replacement: String::new(),
                },
            ],
        });
    }

    /// `let` bindings never read, and `let x: T;` read before any assignment.
    fn unused_let(&mut self, list: &[V2Stmt], i: usize) {
        let (span, name, uninit) = match &list[i] {
            V2Stmt::Let { span, name, .. }
            | V2Stmt::LetSome { span, name, .. }
            | V2Stmt::IfLetSome { span, name, .. } => (*span, name, None),
            V2Stmt::LetUninit { span, name, ty, .. } => (*span, name, Some(ty)),
            _ => return,
        };
        // `#[slot(N)] let`: the frame word is pinned so that code addressing it by number
        // (raw `op` bytes, a primitive, another tree sharing the frame) can read or fill
        // it; the source does not say which, and the build keeps every store to it. A
        // `#[param(N)] let` names an argument word, which holds the caller's value and which a
        // primitive (`Snap::to_param(N)`, a `$Param:N` token) may read by number.
        if name.starts_with('_')
            || matches!(
                &list[i],
                V2Stmt::Let { slot: Some(_), .. }
                    | V2Stmt::LetUninit { slot: Some(_), .. }
                    | V2Stmt::LetUninit { param: Some(_), .. }
            )
        {
            return;
        }
        // `if let Some(v)` binds `v` in its `then` block alone.
        let if_let = matches!(&list[i], V2Stmt::IfLetSome { .. });
        let rest = match &list[i] {
            V2Stmt::IfLetSome { then_body, .. } => then_body.as_slice(),
            _ => &list[i + 1..],
        };
        let mut read = false;
        // A raw block that addresses `local[N]` may be reading or writing this binding's
        // slot, which the source does not say.
        let mut by_slot = false;
        walk_stmts(rest, &mut |s| {
            if let V2Stmt::RawAir { code, .. } = s {
                read |= raw_names(code, name);
                by_slot |= raw_indexes(code, "local");
            }
            for (k, e) in stmt_exprs(s).into_iter().enumerate() {
                // The target of a plain `x = ...` is a write, not a read.
                if k == 0
                    && matches!(
                        s,
                        V2Stmt::Assign {
                            op: V2AssignOp::Set,
                            ..
                        }
                    )
                    && is_ident(e, name)
                {
                    continue;
                }
                // `Anim::...play_events(&mut x, |ev| { ... })` only writes `x`, unless its
                // closure reads `ev`, which shares the same frame word.
                if let Some(chain) = crate::v2::lower::extract_builder_chain(e)
                    && chain.noun == "Anim"
                    && chain.terminal == "play_events"
                    && let [out_arg, closure_arg] = chain.terminal_args
                    && let V2Expr::MutRef { inner, .. } = &out_arg.value
                    && is_ident(inner, name)
                    && let V2Expr::Closure { param, body, .. } = &closure_arg.value
                {
                    walk_stmts(body, &mut |t| {
                        if let V2Stmt::RawAir { code, .. } = t {
                            read |= raw_names(code, param);
                        }
                        for e in stmt_exprs(t) {
                            read |= reads_ident(e, param, &|f| self.local_user_fn(f));
                        }
                    });
                    continue;
                }
                // `SetToNext::...step(&mut x)` reads `x`; `random(&mut x, ..)` only writes it.
                read |= reads_ident(e, name, &|f| self.local_user_fn(f));
            }
        });
        if by_slot {
            return;
        }
        // `else` bodies of `let Some` cannot see the binding; its own uses are in `rest`.
        if !read && !self.read_by_string_token(name) {
            let note = self.string_token_note(name);
            let help = if if_let {
                // A name the block already uses (an outer `_v` it reads) would be captured.
                let fresh = std::iter::once(format!("_{name}"))
                    .chain((2..).map(|n| format!("_{name}{n}")))
                    .find(|n| !names_anywhere(rest, n))
                    .unwrap_or_default();
                format!("name it `{fresh}`")
            } else {
                format!("remove it, or name it `_{name}`")
            };
            self.emit(
                UNUSED_DECL,
                span,
                format!("local `{name}` is never read"),
                Some(help),
                None,
                note,
            );
            return;
        }
        if !read {
            return;
        }
        if let Some(ty) = uninit
            && let Some(at) =
                // A `create_object(mode: x)` name skips its read only when the call surely
                // is the builtin: a user `create_object` (an import may bring one, and an
                // object extending a template may declare one) reads it.
                first_unassigned_read(
                    rest,
                    name,
                    &|f| {
                        if f == "create_object" {
                            !self.call_free(f)
                        } else if REL_TRY_HELPERS.contains(&f) {
                            !self.std_rel_sure(f)
                        } else {
                            self.sure_user_fn(f)
                        }
                    },
                    self.raw_edges,
                    &self.enums,
                )
        {
            // The initialized `let` keeps the declared type (`let c: ObjectId = 0;`).
            let init = match ty {
                V2Type::I16 => format!(": `let {name} = 0;`"),
                V2Type::Bool => format!(": `let {name}: bool = false;`"),
                V2Type::ObjectId | V2Type::Guid => {
                    format!(": `let {name}: {} = 0;`", ty.display_name())
                }
                _ => " where it is declared".to_owned(),
            };
            self.emit(
                UNINITIALIZED_LOCAL_READ,
                at,
                format!("`{name}` may be read before it is initialized"),
                Some(format!("assign it on all paths before this read, or initialize it{init}")),
                None,
                Some("SimAntics frames inherit stale `frame_storage` words from earlier popped frames rather than zeroing locals on entry; initialize locals explicitly before reading them".to_owned()),
            );
        }
    }

    /// `if_same_then_else`: `if c { A } else { A }`, both blocks the same tokens (an `else if`
    /// tail is checked as its own `if`). Advisory, with no fix: the condition still runs, and
    /// dropping its test changes the tree. A behavioral lift is offered the collapse to `A` as
    /// a candidate ([`lint_v2_behavioral_idioms`]) only where the condition is pure (no call,
    /// no division, nothing that writes) and `A` binds no name at its top level (which would
    /// then reach the statements after it); it keeps one only where its proof shows the tree
    /// unchanged.
    fn if_same_then_else(&mut self, s: &V2Stmt) {
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = s
        else {
            return;
        };
        let toks = self.tokens;
        let Some(at) = self.token_at(*span) else {
            return;
        };
        if !matches!(&toks[at].kind, TokenKind::Ident(k) if k == "if") {
            return;
        }
        // The `then` block's `{`: the first at parenthesis depth 0 after `if`. A condition
        // with a block of its own (`if if c { .. } else { .. } { .. }`, a `match`, a `loop`)
        // is not scanned, since its first `{` is not the branch's.
        let mut depth = 0i32;
        let mut open = None;
        for (k, t) in toks.iter().enumerate().skip(at + 1) {
            match &t.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                TokenKind::LBrace if depth == 0 => {
                    open = Some(k);
                    break;
                }
                TokenKind::Ident(w) if matches!(w.as_str(), "if" | "match" | "loop") => return,
                TokenKind::Semicolon | TokenKind::Eof => return,
                _ => {}
            }
        }
        let Some(open) = open else {
            return;
        };
        let Some(&close) = self.brace_pairs.get(&open) else {
            return;
        };
        let else_open = close + 2;
        if !matches!(toks.get(close + 1).map(|t| &t.kind), Some(TokenKind::Ident(k)) if k == "else")
            || toks.get(else_open).map(|t| &t.kind) != Some(&TokenKind::LBrace)
        {
            return;
        }
        let Some(&else_close) = self.brace_pairs.get(&else_open) else {
            return;
        };
        let kinds = |a: usize, b: usize| toks[a + 1..b].iter().map(|t| &t.kind);
        if !kinds(open, close).eq(kinds(else_open, else_close)) {
            return;
        }
        let pure = if_cond_is_pure(cond, self.object_tree);
        // A call alone (`f(..)`, `!f(..)`) still runs as `let _ = f(..);`.
        let call = match cond {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => inner.as_ref(),
            other => other,
        };
        // The test's text, from just after `if` (and any `!`) to the `{`: a method call's span
        // starts at its `.`, so the receiver is taken from the source.
        let call = matches!(call, V2Expr::Call { .. } | V2Expr::MethodCall { .. })
            .then(|| self.offset(*span).zip(self.offset(toks[open].span)))
            .flatten()
            .and_then(|(a, b)| self.source.get(a..b))
            .and_then(|t| t.strip_prefix("if"))
            .map(|t| t.trim_start().trim_start_matches('!').trim());
        self.emit(
            IF_SAME_THEN_ELSE,
            *span,
            "both branches of this `if` are the same".to_owned(),
            Some(if pure {
                "write the branch once, without the `if`".to_owned()
            } else if let Some(call) = call {
                format!("run the call for its effects, then write the branch once: `let _ = {call};` and the branch")
            } else {
                "write the branch once after the condition's effects; the condition may have effects of its own or fault, so it must still run".to_owned()
            }),
            None,
            None,
        );
        // The behavioral candidate: `A` in place of the whole statement.
        let binds = then_body.iter().any(|s| {
            matches!(
                s,
                V2Stmt::Let { .. } | V2Stmt::LetUninit { .. } | V2Stmt::LetSome { .. }
            )
        });
        // An `else if` tail has no statement of its own to replace: `else A` is not Rust.
        let else_tail = at
            .checked_sub(1)
            .is_some_and(|p| matches!(&toks[p].kind, TokenKind::Ident(k) if k == "else"));
        if !pure || binds || else_tail || then_body.len() != else_body.len() {
            return;
        }
        let (Some(start), Some(inner_start), Some(inner_end), Some(end)) = (
            self.offset(toks[at].span),
            self.offset(toks[open].span),
            self.offset(toks[close].span),
            self.offset(toks[else_close].span),
        ) else {
            return;
        };
        let (Some(whole), Some(inner)) = (
            self.source.get(start..end + 1),
            self.source.get(inner_start + 1..inner_end),
        ) else {
            return;
        };
        if has_comment(whole) {
            return;
        }
        // Twin `return;` branches ending a void body: the body falls off its end to the
        // same exit, so the whole statement goes, from the end of the one before it.
        let edit = if inner.trim() == "return;"
            && Some(*span) == self.void_tail
            && !self.body_has_defer
            && !self.in_template
        {
            let Some(prev) = at.checked_sub(1).and_then(|p| self.offset(toks[p].span)) else {
                return;
            };
            TextEdit {
                start: prev + 1,
                end: end + 1,
                replacement: String::new(),
            }
        } else {
            TextEdit {
                start,
                end: end + 1,
                replacement: inner.trim().to_owned(),
            }
        };
        self.behavioral.push(LintDiagnostic {
            rule: IF_SAME_THEN_ELSE,
            severity: Severity::Warning,
            file: self.file.to_owned(),
            line: span.line,
            column: span.column,
            message: "both branches of this `if` are the same".to_owned(),
            help: Some("write the branch once, without the `if`".to_owned()),
            suggestion: None,
            note: None,
            fix: Some(LintFix {
                edits: vec![edit],
                imports: Vec::new(),
                // Drops the test node: a candidate only, kept where the lift's proof holds.
                applicability: Applicability::MaybeIncorrect,
            }),
        });
    }

    /// `constant_slot_param`: a slot-parameter use (`Route::to_param(i)`, `Snap::to_param(i)`,
    /// or `to(x)` of an argument word) that only `param[i] = K;` reaches
    /// ([`crate::v2::slot_params::constant_slot_params`]), which names slot `K` as
    /// `Route::to(K)` / `Snap::to(K)` does. Advisory, with no fix: the literal slot is
    /// another operand mode, so the tree changes. A behavioral lift is offered each word's
    /// uses as one candidate, with the word's `param[i] = K;` writes gone when nothing else
    /// reads it (no other read, no `raw { }`, no dialog or action string, whose text may name
    /// it as `$Param:i`), and keeps it only where its proof shows the tree unchanged.
    fn constant_slot_param(&mut self, params: &[crate::v2::ast::AbiParam], body: &[V2Stmt]) {
        use crate::v2::ast::AbiParamSlot;
        // An imported template may bring routing slots (which win over a parameter's name in
        // `to(name)`) and members this file does not show: not followed.
        if self.foreign_uses {
            return;
        }
        let mut names = BTreeMap::new();
        let mut word = 0i64;
        for p in params {
            if p.slot == AbiParamSlot::Positional {
                // `to(name)` of a routing slot's name is the slot, as in the compiler.
                if p.ty == V2Type::I16 && !self.slot_names.contains(&p.name) {
                    names.insert(p.name.clone(), word);
                }
                word += 1;
            }
        }
        // A call that may run an inline helper in this frame, which may read or write any
        // argument word. A tree, an `extern mod` tree or a `std` call runs in a frame of its own
        // (or is one of the word-0 writers the analysis knows).
        let helpers = self.inline_helpers.clone();
        let externs = self.extern_mods.clone();
        let is_helper = |n: &str| helpers.as_ref().is_none_or(|h| h.contains(n));
        let user_call = |x: &V2Expr| match x {
            // On any receiver: a helper inlines into this frame whatever object it acts on.
            // (A file importing from a non-`std` module, whose templates may bring members it
            // does not show, is not linted.)
            V2Expr::MethodCall { method, .. } => is_helper(method),
            V2Expr::Call { callee, .. } => match callee.as_ref() {
                V2Expr::Ident(_, n) => is_helper(n),
                V2Expr::Path(_, p) => p.first().is_some_and(|m| {
                    m != "std"
                        && !externs.contains(m)
                        && m.starts_with(|c: char| c.is_ascii_lowercase())
                }),
                _ => false,
            },
            _ => false,
        };
        for fold in
            crate::v2::slot_params::constant_slot_params(body, &names, &self.slot_names, &user_call)
        {
            let mut edits = Vec::new();
            let mut whole = true;
            for &(span, k) in &fold.sites {
                self.emit(
                    CONSTANT_SLOT_PARAM,
                    span,
                    format!(
                        "this slot parameter reads argument word {}, which holds {k} on every path here",
                        fold.word
                    ),
                    Some(format!("name the slot itself: `to({k})`")),
                    None,
                    None,
                );
                match self.slot_call_edit(span, k) {
                    Some(e) => edits.push(e),
                    None => whole = false,
                }
            }
            if !whole || edits.is_empty() {
                continue;
            }
            let drops: Option<Vec<TextEdit>> = fold
                .drop_writes
                .iter()
                .map(|&s| self.statement_deletion(s))
                .collect();
            edits.extend(drops.unwrap_or_default());
            let Some(&(first, _)) = fold.sites.first() else {
                continue;
            };
            self.behavioral.push(LintDiagnostic {
                rule: CONSTANT_SLOT_PARAM,
                severity: Severity::Warning,
                file: self.file.to_owned(),
                line: first.line,
                column: first.column,
                message: format!(
                    "slot parameters reading argument word {} name a constant slot",
                    fold.word
                ),
                help: Some("name each slot itself".to_owned()),
                suggestion: None,
                note: None,
                fix: Some(LintFix {
                    edits,
                    imports: Vec::new(),
                    // Another operand mode: a candidate only, kept where the lift's proof holds.
                    applicability: Applicability::MaybeIncorrect,
                }),
            });
        }
    }

    /// `to_param(..)` / `to(..)` of the `Route::` / `Snap::` call at `span`, written `to(k)`.
    fn slot_call_edit(&self, span: Span, k: i64) -> Option<TextEdit> {
        let toks = self.tokens;
        // The call's span is its `(` (or, in some spellings, its path's first word).
        let mut at = self.token_at(span)?;
        if toks[at].kind == TokenKind::LParen {
            at = at.checked_sub(3)?;
        }
        if toks.get(at + 1).map(|t| &t.kind) != Some(&TokenKind::ColonColon)
            || toks.get(at + 3).map(|t| &t.kind) != Some(&TokenKind::LParen)
        {
            return None;
        }
        let mut depth = 0usize;
        let close = (at + 3..toks.len()).find(|&j| match toks[j].kind {
            TokenKind::LParen => {
                depth += 1;
                false
            }
            TokenKind::RParen => {
                depth -= 1;
                depth == 0
            }
            _ => false,
        })?;
        let start = self.offset(toks[at + 2].span)?;
        let end = self.offset(toks[close].span)? + 1;
        if self.source.get(start..end).is_none_or(has_comment) {
            return None;
        }
        Some(TextEdit {
            start,
            end,
            replacement: format!("to({k})"),
        })
    }

    /// The statement at `span` (an assignment, to its `;`) deleted from the end of the `{`, `}`
    /// or `;` before it; `None` when another token or a comment comes between.
    fn statement_deletion(&self, span: Span) -> Option<TextEdit> {
        let toks = self.tokens;
        let at = self.token_at(span)?;
        let prev = at.checked_sub(1)?;
        if !matches!(
            toks[prev].kind,
            TokenKind::LBrace | TokenKind::RBrace | TokenKind::Semicolon
        ) {
            return None;
        }
        let mut depth = 0i32;
        let semi = (at..toks.len()).find(|&j| match toks[j].kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                depth += 1;
                false
            }
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                depth -= 1;
                false
            }
            TokenKind::Semicolon => depth == 0,
            _ => false,
        })?;
        let start = self.offset(toks[prev].span)? + 1;
        let end = self.offset(toks[semi].span)? + 1;
        if self.source.get(start..end).is_none_or(has_comment) {
            return None;
        }
        Some(TextEdit {
            start,
            end,
            replacement: String::new(),
        })
    }

    /// `needless_if`: `if c {}` with no `else`, whose test has no effect and cannot fault
    /// (the [`if_cond_is_pure`] tests `if_same_then_else` collapses). Advisory, with no fix:
    /// the test is a node of the tree, so dropping it changes the tree. A behavioral lift is
    /// offered the deletion as a candidate ([`lint_v2_behavioral_idioms`]) and keeps one only
    /// where its proof shows the tree unchanged. (An `if f(..) {}` whose test is a call
    /// still runs it: the lift writes it `let _ = f(..);`.)
    fn needless_if(&mut self, s: &V2Stmt) {
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = s
        else {
            return;
        };
        if !then_body.is_empty()
            || !else_body.is_empty()
            || !if_cond_is_pure(cond, self.object_tree)
        {
            return;
        }
        let toks = self.tokens;
        let Some(at) = self.token_at(*span) else {
            return;
        };
        if !matches!(&toks[at].kind, TokenKind::Ident(k) if k == "if") {
            return;
        }
        // The `{}`: the first `{` at depth 0 after `if`, then its `}`, with no `else`.
        let mut depth = 0i32;
        let mut open = None;
        for (k, t) in toks.iter().enumerate().skip(at + 1) {
            match &t.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                TokenKind::LBrace if depth == 0 => {
                    open = Some(k);
                    break;
                }
                TokenKind::Semicolon | TokenKind::Eof => return,
                _ => {}
            }
        }
        let Some(open) = open else {
            return;
        };
        if toks.get(open + 1).map(|t| &t.kind) != Some(&TokenKind::RBrace)
            || matches!(toks.get(open + 2).map(|t| &t.kind), Some(TokenKind::Ident(k)) if k == "else")
        {
            return;
        }
        self.emit(
            NEEDLESS_IF,
            *span,
            "this `if` has an empty body and no `else`, and its test has no effect".to_owned(),
            Some("remove the statement".to_owned()),
            None,
            None,
        );
        // The behavioral candidate: the statement gone, from the end of the `{`, `}` or `;`
        // before it (not the `else` of an `else if`, which has no statement of its own).
        let Some(prev) = at.checked_sub(1) else {
            return;
        };
        if !matches!(
            &toks[prev].kind,
            TokenKind::LBrace | TokenKind::RBrace | TokenKind::Semicolon
        ) {
            return;
        }
        let (Some(from), Some(start), Some(end)) = (
            self.offset(toks[prev].span),
            self.offset(toks[at].span),
            self.offset(toks[open + 1].span),
        ) else {
            return;
        };
        let from = from + 1;
        let Some(gap) = self.source.get(from..start) else {
            return;
        };
        if has_comment(gap) || self.source.get(start..=end).is_none_or(has_comment) {
            return;
        }
        self.behavioral.push(LintDiagnostic {
            rule: NEEDLESS_IF,
            severity: Severity::Warning,
            file: self.file.to_owned(),
            line: span.line,
            column: span.column,
            message: "this `if` has an empty body and no `else`, and its test has no effect"
                .to_owned(),
            help: Some("remove the statement".to_owned()),
            suggestion: None,
            note: None,
            fix: Some(LintFix {
                edits: vec![TextEdit {
                    start: from,
                    end: end + 1,
                    replacement: String::new(),
                }],
                imports: Vec::new(),
                // Drops the test node: a candidate only, kept where the lift's proof holds.
                applicability: Applicability::MaybeIncorrect,
            }),
        });
    }

    /// `always_returns_const`: a private `-> bool` tree or helper whose every exit is `return
    /// true;` (or every exit `return false;`), with no `?`, `panic!()`, `raw { }` or other
    /// value that could exit otherwise ([`const_bool_exits`]), which the file calls and names
    /// no other way ([`Self::only_called`]). Advisory, with no fix: whether the tree is closed
    /// (no other object's interaction, callback or name table runs it) is not in the source.
    /// A behavioral lift makes a closed always-`true` tree a void `fn` where its proof holds
    /// ([`void_helper_candidates`]).
    fn always_returns_const(
        &mut self,
        name: &str,
        at: Span,
        body: &[V2Stmt],
        frame: Option<&TreeFrame>,
    ) {
        if frame.is_some_and(|f| f.no_trailing_return || f.empty) || !self.only_called(name) {
            return;
        }
        let Some(value) = const_bool_exits(body) else {
            return;
        };
        self.emit(
            ALWAYS_RETURNS_CONST,
            at,
            format!("`{name}` returns `{value}` on every exit"),
            Some(if value {
                format!(
                    "where nothing but this object's code runs `{name}`, it can be a void `fn` (no `-> bool`, no `?` at its calls)"
                )
            } else {
                format!("every caller of `{name}` sees `false`")
            }),
            None,
            None,
        );
    }

    /// Whether the file names `name` at least once outside its `fn` line, and only as a
    /// call's callee (`name(..)` or `self.name(..)`): never as an interaction's, a hook's or an attribute's
    /// tree, nor in a `raw { }` block. A tree nothing in the file calls may be the engine's,
    /// so `always_returns_const` leaves it alone.
    fn only_called(&self, name: &str) -> bool {
        let toks = self.tokens;
        let mut calls = 0usize;
        for (k, t) in toks.iter().enumerate() {
            match &t.kind {
                TokenKind::RawBlock(code)
                    if code
                        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .any(|w| w == name) =>
                {
                    return false;
                }
                TokenKind::Ident(n) if n == name => {
                    let prev = k.checked_sub(1).map(|p| &toks[p].kind);
                    if matches!(prev, Some(TokenKind::Ident(w)) if w == "fn") {
                        continue;
                    }
                    let self_call = matches!(prev, Some(TokenKind::Dot))
                        && k >= 2
                        && matches!(&toks[k - 2].kind, TokenKind::Ident(w) if w == "self");
                    if (matches!(prev, Some(TokenKind::Dot | TokenKind::ColonColon)) && !self_call)
                        || toks.get(k + 1).map(|t| &t.kind) != Some(&TokenKind::LParen)
                    {
                        return false;
                    }
                    calls += 1;
                }
                _ => {}
            }
        }
        calls > 0
    }

    /// `needless_return`: a `return;` ending a void body (a `#[bhav] fn`, an `impl Object`
    /// hook or a helper), which falls off its end to the same exit. Proposed: it stands only
    /// where the file builds the same bytes without it. A plain `fn`'s is reported with a
    /// `MaybeIncorrect` fix, since it builds wherever it is inlined. Left alone:
    /// - a `no_trailing_return` or `empty` frame, where the build adds no return of its own;
    /// - a body with a `defer`, whose exits run the deferred code where they are written;
    /// - a `return;` right after a `raw { }` block (a body ending in one keeps its layout);
    /// - a template's body, which builds only in the objects that take it.
    fn needless_return(&mut self, body: &[V2Stmt], frame: Option<&TreeFrame>) {
        if frame.is_some_and(|f| f.no_trailing_return || f.empty)
            || self.body_has_defer
            || self.in_template
        {
            return;
        }
        let Some(V2Stmt::Return {
            span, value: None, ..
        }) = body.last()
        else {
            return;
        };
        if body.len() >= 2 && matches!(body[body.len() - 2], V2Stmt::RawAir { .. }) {
            return;
        }
        let toks = self.tokens;
        let Some(ri) = self.token_at(*span) else {
            return;
        };
        if !matches!(toks.get(ri).map(|t| &t.kind), Some(TokenKind::Ident(k)) if k == "return")
            || toks.get(ri + 1).map(|t| &t.kind) != Some(&TokenKind::Semicolon)
            || !ri.checked_sub(1).is_some_and(|p| {
                matches!(
                    toks[p].kind,
                    TokenKind::Semicolon | TokenKind::RBrace | TokenKind::LBrace
                )
            })
        {
            return;
        }
        // From just past the token before (its `;` or `}`, one byte) through the `;`.
        let (Some(prev), Some(semi)) = (
            self.offset(toks[ri - 1].span),
            self.offset(toks[ri + 1].span),
        ) else {
            return;
        };
        let (start, end) = (prev + 1, semi + 1);
        if start >= end || self.source.get(semi..end) != Some(";") {
            return;
        }
        let edit = TextEdit {
            start,
            end,
            replacement: String::new(),
        };
        let message = "`return;` ends a void body, which ends here anyway".to_owned();
        let help = "remove the `return;`".to_owned();
        // A plain `fn` builds only where it is inlined, in this file or in any file that
        // imports it, so whether its bytes stay the same cannot be checked here: the edit is
        // offered, not applied.
        if self.unbuilt {
            let fix = (!has_comment(&self.source[start..end])).then(|| LintFix {
                edits: vec![edit],
                imports: Vec::new(),
                applicability: Applicability::MaybeIncorrect,
            });
            self.emit_with_fix(NEEDLESS_RETURN, *span, message, Some(help), None, None, fix);
            return;
        }
        let (stmt, flows, secondary) = (self.stmt, self.stmt_flows, self.secondary);
        (self.stmt, self.stmt_flows, self.secondary) = (Some(*span), false, false);
        self.propose(
            NEEDLESS_RETURN,
            *span,
            message,
            help,
            String::new(),
            vec![edit],
            None,
        );
        (self.stmt, self.stmt_flows, self.secondary) = (stmt, flows, secondary);
    }

    /// `separate_let_init`: `let [mut] x: T;` immediately followed by `x = expr;` where `expr`
    /// does not reference `x`.
    fn separate_let_init(&mut self, list: &[V2Stmt], i: usize) {
        // A `#[param(N)]` binding takes no value: it names the caller's argument.
        let V2Stmt::LetUninit {
            span,
            name,
            ty,
            slot,
            param: None,
        } = &list[i]
        else {
            return;
        };
        let Some(V2Stmt::Assign {
            target,
            op: V2AssignOp::Set,
            value,
            pad4: None,
            ..
        }) = list.get(i + 1)
        else {
            return;
        };
        if !is_ident(target, name) {
            return;
        }
        // Do not fold if the RHS mentions `name` (self-read) or raw `local[..]` when pinned.
        if let_init_value_reads(value, &[name.as_str()], slot.is_some()) {
            return;
        }
        let applicability =
            if !self.unbuilt && separate_let_init_same_bytes(ty, value, self.object_tree) {
                Applicability::MachineApplicable
            } else {
                Applicability::MaybeIncorrect
            };
        let fix = self.separate_let_init_fix(*span, name, applicability);
        self.emit_with_fix(
            SEPARATE_LET_INIT,
            *span,
            format!("`let {name}: ...;` is immediately assigned on the next statement"),
            Some(format!(
                "combine the declaration and assignment into `let {name}: ... = ...;`"
            )),
            None,
            None,
            fix,
        );
    }

    /// `separate_let_init` over a run: `let a: T; let b: U; a = e1; b = e2;` (two or more
    /// declarations, then their assignments in declaration order) is `let a: T = e1; let b: U =
    /// e2;`. The run folds only when every declaration's assignment follows, in order; a value may
    /// read the declarations before its own (they hold their values by then), but not its own
    /// or a later one (which the fold would declare after it), nor raw `local[..]` when any of
    /// the run is pinned. Declarations keep their order, so each local keeps its slot.
    /// `MachineApplicable` when every folded value is one [`separate_let_init_same_bytes`]
    /// knows builds the same bytes either way (so none allocates a scratch local ahead of a
    /// later slot), in code built as itself; else `MaybeIncorrect`.
    fn separate_let_run(&mut self, list: &[V2Stmt], i: usize) {
        if i > 0 && matches!(list[i - 1], V2Stmt::LetUninit { param: None, .. }) {
            return;
        }
        let decls: Vec<(&Span, &String, &V2Type, bool)> = list[i..]
            .iter()
            .map_while(|s| match s {
                V2Stmt::LetUninit {
                    span,
                    name,
                    ty,
                    slot,
                    param: None,
                } => Some((span, name, ty, slot.is_some())),
                _ => None,
            })
            .collect();
        let k = decls.len();
        if k < 2 {
            return;
        }
        let names: Vec<&str> = decls.iter().map(|d| d.1.as_str()).collect();
        if (1..k).any(|m| names[..m].contains(&names[m])) {
            return;
        }
        let pinned = decls.iter().any(|d| d.3);
        let mut values: Vec<(&Span, &V2Expr)> = Vec::new();
        for (m, name) in names.iter().enumerate() {
            let Some(V2Stmt::Assign {
                span,
                target,
                op: V2AssignOp::Set,
                value,
                pad4: None,
            }) = list.get(i + k + m)
            else {
                break;
            };
            if !is_ident(target, name) || let_init_value_reads(value, &names[m..], pinned) {
                break;
            }
            values.push((span, value));
        }
        // Only a whole run folds: folding a prefix leaves the rest declared ahead of what
        // follows, where they can start a new run, and `lint --fix` would fold one more on
        // every pass.
        let j = values.len();
        if j < k {
            return;
        }
        // A plain `fn` builds only where it is inlined, in this file or another, so its bytes
        // cannot be checked here.
        let same = !self.unbuilt
            && values
                .iter()
                .zip(&decls)
                .all(|((_, v), d)| separate_let_init_same_bytes(d.2, v, self.object_tree));
        let applicability = if same {
            Applicability::MachineApplicable
        } else {
            Applicability::MaybeIncorrect
        };
        let fix = self.separate_let_run_fix(&decls, &values, applicability);
        let shown: Vec<String> = names[..j].iter().map(|n| format!("`{n}`")).collect();
        self.emit_with_fix(
            SEPARATE_LET_INIT,
            *decls[0].0,
            format!(
                "{} are declared together, then assigned in order on the next statements",
                shown.join(", ")
            ),
            Some("give each declaration its value: `let a: T = e1; let b: U = e2;`".to_owned()),
            None,
            None,
            fix,
        );
    }

    /// The one edit of [`Self::separate_let_run`]: from the first declaration's `;` through
    /// the last folded assignment's `;`, each folded declaration's `;` becomes `= value;` (the
    /// value's own text) and the assignments go.
    fn separate_let_run_fix(
        &self,
        decls: &[(&Span, &String, &V2Type, bool)],
        values: &[(&Span, &V2Expr)],
        applicability: Applicability,
    ) -> Option<LintFix> {
        let toks = self.tokens;
        // Each declaration's `;`.
        let mut semis = Vec::with_capacity(decls.len());
        for d in decls {
            let at = self.token_at(*d.0)?;
            let k = toks[at..].iter().position(|t| {
                matches!(
                    t.kind,
                    TokenKind::Semicolon | TokenKind::LBrace | TokenKind::RBrace | TokenKind::Eof
                )
            })? + at;
            if toks[k].kind != TokenKind::Semicolon {
                return None;
            }
            semis.push(self.offset(toks[k].span)?);
        }
        // Each assignment's value text: after its `=`, up to its `;` at depth 0.
        let mut texts = Vec::with_capacity(values.len());
        let mut end = 0;
        for ((span, _), d) in values.iter().zip(decls) {
            let at = self.token_at(**span)?;
            if !matches!(&toks.get(at)?.kind, TokenKind::Ident(n) if n == d.1)
                || toks.get(at + 1)?.kind != TokenKind::Assign
            {
                return None;
            }
            let mut depth = 0i32;
            let mut semi = None;
            for (k, t) in toks.iter().enumerate().skip(at + 2) {
                match t.kind {
                    TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                    TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
                    TokenKind::Semicolon if depth == 0 => {
                        semi = Some(k);
                        break;
                    }
                    TokenKind::Eof => return None,
                    _ => {}
                }
                if depth < 0 {
                    return None;
                }
            }
            let semi = self.offset(toks[semi?].span)?;
            let eq = self.offset(toks[at + 1].span)?;
            texts.push(self.source.get(eq + 1..semi)?.trim().to_owned());
            end = semi + 1;
        }
        let start = semis[0];
        let range = self.source.get(start..end)?;
        if has_comment(range) || texts.iter().any(String::is_empty) {
            return None;
        }
        let mut replacement = String::new();
        for (m, &semi) in semis.iter().enumerate() {
            match texts.get(m) {
                Some(t) => {
                    replacement.push_str(" = ");
                    replacement.push_str(t);
                    replacement.push(';');
                }
                None => replacement.push(';'),
            }
            if let Some(&next) = semis.get(m + 1) {
                replacement.push_str(self.source.get(semi + 1..next)?);
            }
        }
        Some(LintFix {
            edits: vec![TextEdit {
                start,
                end,
                replacement,
            }],
            imports: Vec::new(),
            applicability,
        })
    }

    fn separate_let_init_fix(
        &self,
        let_span: Span,
        name: &str,
        applicability: Applicability,
    ) -> Option<LintFix> {
        let toks = self.tokens;
        let let_idx = self.token_at(let_span)?;
        let mut semi_idx = None;
        for (k, t) in toks.iter().enumerate().skip(let_idx) {
            match t.kind {
                TokenKind::Semicolon => {
                    semi_idx = Some(k);
                    break;
                }
                TokenKind::LBrace | TokenKind::RBrace | TokenKind::Eof => return None,
                _ => {}
            }
        }
        let semi_idx = semi_idx?;
        if !matches!(toks.get(semi_idx + 1).map(|t| &t.kind), Some(TokenKind::Ident(n)) if n == name)
            || toks.get(semi_idx + 2).map(|t| &t.kind) != Some(&TokenKind::Assign)
        {
            return None;
        }
        let start = self.offset(toks[semi_idx].span)?;
        let eq_off = self.offset(toks[semi_idx + 2].span)?;
        let end = eq_off + 1;
        if self.source.get(start..start + 1) != Some(";")
            || self.source.get(eq_off..end) != Some("=")
            || start >= end
            || self.source.get(start..end).is_none_or(has_comment)
        {
            return None;
        }
        Some(LintFix {
            edits: vec![TextEdit {
                start,
                end,
                replacement: " =".to_owned(),
            }],
            imports: Vec::new(),
            applicability,
        })
    }

    /// `frame_headroom`: compiles the file (with its pack, when it has one) and checks
    /// every tree's node and local counts.
    fn frame_headroom(&mut self, ast: &V2File, objects: Option<&[crate::compile::CompiledObject]>) {
        let Some(objects) = objects else {
            return;
        };
        // Per source object: its span, and the spans of its members that become trees, by
        // pinned id and by label (labels repeat across objects).
        struct Spans {
            name: String,
            span: Span,
            by_id: BTreeMap<u16, Span>,
            /// `None` for a label two members share.
            by_label: BTreeMap<String, Option<Span>>,
        }
        let mut sources = Vec::new();
        for item in &ast.items {
            let V2Item::Object(o) = item else {
                continue;
            };
            let mut spans = Spans {
                name: o.name.clone(),
                span: o.span,
                by_id: BTreeMap::new(),
                by_label: BTreeMap::new(),
            };
            // Like the lowering, the last pinned `init` / `main` block's pin is the one the
            // lifecycle tree takes; an earlier, superseded pin names no tree of its own.
            let mut lifecycle_pins: [Option<(u16, Span)>; 2] = [None, None];
            for m in &o.members {
                match m {
                    ObjectMember::Tree(t) => {
                        if let Some(id) = t.pinned_id {
                            spans.by_id.insert(id, t.span);
                        }
                        spans
                            .by_label
                            .entry(t.label.clone())
                            .and_modify(|s| *s = None)
                            .or_insert(Some(t.span));
                    }
                    ObjectMember::Interaction(i) => {
                        if let Some(id) = i.pinned_id {
                            spans.by_id.insert(id, i.span);
                        }
                        spans
                            .by_label
                            .entry(i.label.clone())
                            .and_modify(|s| *s = None)
                            .or_insert(Some(i.span));
                    }
                    ObjectMember::ImplObject(imp) => {
                        for b in &imp.hooks {
                            let (slot, label) = match b.kind {
                                crate::v2::ast::LifecycleKind::Init => (0, "init"),
                                crate::v2::ast::LifecycleKind::Run => (1, "main"),
                                _ => continue,
                            };
                            if let Some(id) = b.pinned_id {
                                lifecycle_pins[slot] = Some((id, b.span));
                            }
                            spans
                                .by_label
                                .entry(label.to_owned())
                                .and_modify(|s| *s = None)
                                .or_insert(Some(b.span));
                        }
                    }
                    _ => continue,
                }
            }
            for (id, span) in lifecycle_pins.into_iter().flatten() {
                spans.by_id.entry(id).or_insert(span);
            }
            sources.push(spans);
        }
        let single = sources.len() == 1 && objects.len() == 1;
        for obj in objects {
            // An object the file does not declare (from elsewhere in its pack) is not
            // this file's to report.
            let Some(source) = sources
                .iter()
                .find(|s| s.name == obj.name)
                .or_else(|| sources.first().filter(|_| single))
            else {
                continue;
            };
            for b in obj.behaviors.values() {
                let nodes = b.instructions.len();
                let at = source
                    .by_id
                    .get(&b.id)
                    .copied()
                    .or_else(|| source.by_label.get(&b.label).copied().flatten())
                    .unwrap_or(source.span);
                if nodes > FRAME_NODE_WARN {
                    self.emit(
                        FRAME_HEADROOM,
                        at,
                        format!(
                            "tree {} \"{}\" compiles to {nodes} nodes; a tree holds at most {}",
                            b.id,
                            b.label,
                            crate::lower::MAX_BHAV_NODES
                        ),
                        Some(
                            "split it: move a self-contained part into its own `#[bhav] fn`"
                                .to_owned(),
                        ),
                        None,
                        None,
                    );
                }
                if b.locals > FRAME_LOCAL_WARN {
                    let frame = self.frames.as_ref().and_then(|f| {
                        f.get(&obj.name)
                            .or_else(|| f.values().next().filter(|_| single))?
                            .iter()
                            .find(|f| f.id == b.id)
                    });
                    let culprits = frame.and_then(local_culprits);
                    self.emit(
                        FRAME_HEADROOM,
                        at,
                        match &culprits {
                            Some(c) => format!(
                                "tree {} \"{}\" uses {} locals: {c}",
                                b.id, b.label, b.locals
                            ),
                            None => format!("tree {} \"{}\" uses {} locals", b.id, b.label, b.locals),
                        },
                        Some("reuse locals across disjoint parts, call a `#[bhav] fn` instead of inlining a plain `fn` many times (each inlined call gets its own locals), or split the tree".to_owned()),
                        None,
                        None,
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// Rewrites checked by building them
// ---------------------------------------------------------------------------------------

/// A finding that stands only if its rewrite builds the file to the same bytes.
#[derive(Debug, Clone)]
struct Pending {
    diag: LintDiagnostic,
    fixes: Vec<TextEdit>,
    /// A `use` line the rewrite needs, inserted at the top of the file.
    import: Option<String>,
    /// The statement it is in: two findings of one statement are built apart, so a rewrite
    /// that builds only with another (two cells compared, typed alike only together) does
    /// not stand.
    stmt: Option<Span>,
    /// The body it is in (a count of linted bodies).
    body: usize,
    /// Its statement binds names (`let`, `match`, `for`) whose types its rewrite may change:
    /// it is built apart from every other `untyped_engine_field` finding of its body.
    flows: bool,
    /// It restates a typed spelling in a nicer form (a Sim's dot names, a flag method):
    /// builds go to the other findings first, so these never crowd one out of the budget.
    secondary: bool,
}

/// The most builds one file's pending findings may take: its `untyped_engine_field`
/// findings, and its other findings, each get this many.
const TRIAL_BUDGET: usize = 48;

/// The most builds one file's `untyped_engine_field` findings may take to build together.
const JOINT_BUDGET: usize = 16;

/// What a `x.data[N]` root is, for the typed names its cells have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Root {
    /// `self` in a body where it is an object.
    Object,
    /// A name of the running Sim.
    Sim,
    /// `stack_obj`, or a local holding an object handle.
    Handle,
}

/// The pending findings whose rewrite builds `input` to the bytes of `original`. A group of
/// findings is built with all their rewrites; a group that fails is split in halves until
/// each finding stands or falls alone, within [`TRIAL_BUDGET`] builds.
/// The findings of `pending` that stand, and those the budget left untried (they may
/// stand: an `allow` of them is not stale).
fn verified(
    input: &LintInput,
    original: &[crate::compile::CompiledObject],
    pending: Vec<Pending>,
    reported: &[LintDiagnostic],
    inc_base: Option<&crate::v2::lower::IncrementalV2Base>,
) -> (Vec<LintDiagnostic>, Vec<LintDiagnostic>) {
    if pending.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let Some(builds_same) = same_bytes(input, original, inc_base) else {
        return (Vec::new(), Vec::new());
    };
    // `untyped_engine_field` findings (which the lift applies) have their own builds, so other
    // rules' refusals, halved one by one, cannot leave one untried.
    let mut budget = TRIAL_BUDGET;
    let mut field_budget = TRIAL_BUDGET;
    let mut joint_budget = JOINT_BUDGET;
    let mut stands = Vec::new();
    let mut accepted_groups: Vec<Vec<usize>> = Vec::new();
    // A group builds its findings together, so two that might build only together go in
    // separate groups:
    // - findings of one statement;
    // - findings whose fixes overlap (a `refresh` constant and the call's method form);
    // - two `untyped_engine_field` findings of one body when either is in a statement that
    //   binds names: the binding takes the typed word's type on to other statements;
    // - an `untyped_engine_field` finding and another rule's, which take separate budgets.
    // Rewrites of other statements, and of other bodies, do not meet: each group member
    // then stands or falls as it would alone.
    // Secondary findings go in groups of their own, built after every other group (and its
    // halves), so they never take a build another finding needs.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let field = |p: &Pending| p.diag.rule == UNTYPED_ENGINE_FIELD;
    let order = (0..pending.len())
        .filter(|&i| !pending[i].secondary)
        .chain((0..pending.len()).filter(|&i| pending[i].secondary));
    for i in order {
        let p = &pending[i];
        let clashes = |g: &Vec<usize>| {
            g.iter().any(|&j| {
                let q = &pending[j];
                (q.stmt.is_some() && q.stmt == p.stmt)
                    || field(p) != field(q)
                    || (field(p) && field(q) && p.body == q.body && (p.flows || q.flows))
                    || q.fixes
                        .iter()
                        .any(|a| p.fixes.iter().any(|b| a.start < b.end && b.start < a.end))
            })
        };
        match groups
            .iter_mut()
            .find(|g| !clashes(g) && pending[g[0]].secondary == p.secondary)
        {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
    }
    groups.reverse();
    let mut untried: Vec<usize> = Vec::new();
    while let Some(group) = groups.pop() {
        let budget = if field(&pending[group[0]]) {
            &mut field_budget
        } else {
            &mut budget
        };
        if *budget == 0 {
            untried.extend(group);
            continue;
        }
        *budget -= 1;
        let rewritten = apply_fixes(&input.source, group.iter().map(|&i| &pending[i]));
        if rewritten.is_some_and(|s| builds_same(&s)) {
            stands.extend(&group);
            accepted_groups.push(group);
        } else if group.len() > 1 {
            let (a, b) = group.split_at(group.len() / 2);
            groups.push(b.to_vec());
            groups.push(a.to_vec());
        }
    }
    // The lift applies every `untyped_engine_field` suggestion at once, so those must also build
    // together: two typed words of one statement may not compare (`flags2 == buy_flags`).
    // The static table's suggestions (`self.id`, ...) are always applied, as the lift applies
    // them. Each half joins only if it builds with everything kept so far; what the budget does
    // not reach is dropped.
    let statics = lift_fixes(reported);
    stands.sort_unstable();
    let (fields, mut kept): (Vec<usize>, Vec<usize>) = stands
        .into_iter()
        .partition(|&i: &usize| pending[i].diag.rule == UNTYPED_ENGINE_FIELD);
    // The other findings join first; the secondary ones (a Sim's dot names) then join only
    // what those kept, so they never crowd one out.
    let (secondary, fields): (Vec<usize>, Vec<usize>) =
        fields.into_iter().partition(|&i| pending[i].secondary);
    let mut joint: Vec<usize> = Vec::new();
    let mut todo = vec![secondary, fields];
    let mut first = true;
    while let Some(part) = todo.pop() {
        if part.is_empty() {
            continue;
        }
        // One passing group already built them all together.
        let tested = first && statics.is_empty() && groups_built_whole(&part, &accepted_groups);
        first = false;
        if tested {
            joint.extend(part);
            continue;
        }
        if joint_budget == 0 {
            untried.extend(part);
            continue;
        }
        joint_budget -= 1;
        let all = joint
            .iter()
            .chain(&part)
            .map(|&i| &pending[i])
            .chain(&statics);
        if apply_fixes(&input.source, all).is_some_and(|s| builds_same(&s)) {
            joint.extend(part);
        } else if part.len() > 1 {
            let (a, b) = part.split_at(part.len() / 2);
            todo.push(b.to_vec());
            todo.push(a.to_vec());
        }
    }
    kept.extend(joint);
    kept.sort_unstable();
    // A verified outer `collapsible_if` covers every inner `if` in its contiguous chain (whose
    // header starts strictly inside the outer header fix). Filtering descendants after
    // `same_bytes` ensures a rejected outer proposal (e.g. `if true { ... }`) never hides valid
    // inner collapses.
    let kept_if_headers: Vec<(usize, usize)> = kept
        .iter()
        .filter_map(|&i| {
            let p = &pending[i];
            (p.diag.rule == COLLAPSIBLE_IF)
                .then(|| p.fixes.first().map(|f| (f.start, f.end)))
                .flatten()
        })
        .collect();
    if !kept_if_headers.is_empty() {
        kept.retain(|&i| {
            let p = &pending[i];
            if p.diag.rule != COLLAPSIBLE_IF {
                return true;
            }
            let Some(f) = p.fixes.first() else {
                return true;
            };
            !kept_if_headers
                .iter()
                .any(|&(start, end)| start < f.start && f.start < end)
        });
    }
    untried.sort_unstable();
    let diags = |list: Vec<usize>| list.into_iter().map(|i| pending[i].diag.clone()).collect();
    (diags(kept), diags(untried))
}

/// Whether a rewritten `source` builds the bytes of `original`, as `input` is built: a pack
/// file against its pack, under its file name, as `expand_for_lint` does. `None` when the
/// pack does not load.
fn same_bytes<'a>(
    input: &'a LintInput,
    original: &'a [crate::compile::CompiledObject],
    inc_base: Option<&'a crate::v2::lower::IncrementalV2Base>,
) -> Option<impl Fn(&str) -> bool + 'a> {
    let pack = match pack_config(input) {
        Some(config) => Some(config.ok()?),
        None => None,
    };
    Some(move |source: &str| {
        if !crate::v2::take_trial_build() {
            return false;
        }
        if pack.is_none()
            && let Some(base) = inc_base
            && original.len() == 1
            && base.base_iff_bytes() == original[0].iff_bytes.as_slice()
        {
            match base.try_compile(source, true) {
                crate::v2::lower::IncrementalOutcome::SameAsBase => return true,
                crate::v2::lower::IncrementalOutcome::DifferentBytes
                | crate::v2::lower::IncrementalOutcome::V2Err { .. }
                | crate::v2::lower::IncrementalOutcome::AirErr { .. } => return false,
                crate::v2::lower::IncrementalOutcome::Recompiled { .. } => unreachable!(),
                crate::v2::lower::IncrementalOutcome::Fallback => {}
            }
        }
        let lowered = match &pack {
            Some((label, config)) => crate::v2::resolve_v2_source(label, source, config)
                .and_then(|r| crate::v2::lower_resolved_module(&r)),
            None => crate::v2::expand_v2_source_to_objects(
                &input.name,
                source,
                &crate::v2::PackResolverConfig::default(),
            ),
        };
        let Ok(objects) = lowered else {
            return false;
        };
        objects.len() == original.len()
            && objects
                .into_iter()
                .zip(original)
                .enumerate()
                .all(|(i, (e, o))| {
                    if i > 0 && !crate::v2::take_trial_build() {
                        return false;
                    }
                    crate::v2::compile_expanded_v2_object_for_check(e)
                        .is_ok_and(|c| c.iff_bytes == o.iff_bytes)
                })
    })
}

/// For a pack file, the label it is built under (its file name) and its pack's resolver
/// config, as `check` reads them, with the same path checks (`check_v2_file`); `None` for a
/// file built on its own. The file is never read here: the lint builds `input.source`, the
/// text it read once, so a file that changes (or stops decoding) on disk mid-lint keeps its
/// byte-checked findings.
fn pack_config(input: &LintInput) -> Option<Result<(String, crate::v2::PackResolverConfig)>> {
    let (Some(path), Some(pack)) = (&input.path, &input.pack_dir) else {
        return None;
    };
    Some(
        crate::v2::loader::check_v2_file(path, Some(pack)).map(|checked| {
            let config = checked.config;
            let label = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("<input.antics>")
                .to_owned();
            (label, config)
        }),
    )
}

/// An unused label's block to unwrap: `fixes` drop `'label: {` and its `}`.
#[derive(Debug, Clone)]
struct UnwrapTrial {
    /// The label's position (the finding's).
    at: Span,
    label: String,
    /// The block declares names (`let`, `const`) whose scope it ends.
    declares: bool,
    fixes: Vec<TextEdit>,
}

/// How many [`UnwrapTrial`]s a file builds.
const UNWRAP_BUDGET: usize = 8;

/// The `unused_label` help for a block with no `defer`, until its unwrapping is built.
fn unwrap_unproven_help(label: &str, declares: bool) -> String {
    let why = if declares {
        "the block ends the scope of what it declares (`let`, `const`), and unwrapping it"
    } else {
        "unwrapping the block"
    };
    format!(
        "{why} (dropping `'{label}: {{` and its `}}`; v2 has no unlabelled block) did not build the same bytes, or was not tried (a block `const` before it, for one, builds the block as one statement): keep it and allow this lint"
    )
}

/// Each [`UnwrapTrial`] (up to [`UNWRAP_BUDGET`]; the caller leaves out those an `allow`
/// hides) whose unwrapped file builds the bytes of `original`: its `unused_label` finding's
/// help proposes unwrapping the block.
fn unwrap_proofs(
    input: &LintInput,
    original: &[crate::compile::CompiledObject],
    trials: &[UnwrapTrial],
    diags: &mut [LintDiagnostic],
    inc_base: Option<&crate::v2::lower::IncrementalV2Base>,
) {
    if trials.is_empty() {
        return;
    }
    let Some(builds_same) = same_bytes(input, original, inc_base) else {
        return;
    };
    for t in trials.iter().take(UNWRAP_BUDGET) {
        let p = Pending {
            diag: LintDiagnostic {
                rule: UNUSED_LABEL,
                severity: Severity::Warning,
                file: String::new(),
                line: 0,
                column: 0,
                message: String::new(),
                help: None,
                suggestion: None,
                note: None,
                fix: None,
            },
            fixes: t.fixes.clone(),
            import: None,
            stmt: None,
            body: 0,
            flows: false,
            secondary: false,
        };
        if !apply_fixes(&input.source, std::iter::once(&p)).is_some_and(|s| builds_same(&s)) {
            continue;
        }
        let label = &t.label;
        for d in diags
            .iter_mut()
            .filter(|d| d.rule == UNUSED_LABEL && (d.line, d.column) == (t.at.line, t.at.column))
        {
            let names = if t.declares {
                ", and what it declares stays in scope after it"
            } else {
                ""
            };
            d.help = Some(format!(
                "unwrap the block: drop `'{label}: {{` and its closing `}}` (v2 has no unlabelled block); the file builds the same bytes without them{names}"
            ));
            d.fix = Some(LintFix {
                edits: t.fixes.clone(),
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            });
        }
    }
}

/// A `manual_raw_has_builtin` finding whose raw block every line of which has an exact v2
/// statement, in a `#[bhav] fn` or lifecycle tree without `keep_layout`. A raw block that
/// keeps the tree's layout (`raw_block_is_layout_free` is false for it) keeps the backend pass
/// off the whole tree, and its native form does not: that form may then build other bytes
/// (or not build, when the tree's `node_order` counts the kept nodes). `keep_layout` in the
/// tree's header keeps the pass off as such a block does when it ends the body (#503).
#[derive(Debug, Clone)]
struct LayoutTrial {
    /// The finding's position.
    at: Span,
    /// The raw block, rewritten to its exact statements.
    native: TextEdit,
    /// `keep_layout` added to the tree's header, when the tree takes one and has none yet.
    pin: Option<TextEdit>,
    /// Where the help says the pin goes ([`PinSite::advice`]).
    advice: String,
    /// For a block naming `local[N]`, the finding: it is reported only when the trial builds
    /// the same bytes ([`FileLinter::raw_local_form`]).
    finding: Option<LintDiagnostic>,
    /// The object whose body the block is in (`None` for a module tree, which every object
    /// may build): see [`layout_pins`]'s joint rounds.
    object: Option<String>,
}

/// Words a constant may be named but v2 reads as something else in an argument:
/// [`FileLinter::guid_const`] skips them.
const GUID_NAME_RESERVED: &[&str] = &[
    "true",
    "false",
    "self",
    "me",
    "my",
    "sim",
    "world",
    "global",
    "local",
    "temp",
    "param",
    "stack",
    "stack_obj",
    "guid",
    "none",
    "some",
    "None",
    "Some",
    "if",
    "else",
    "match",
    "let",
    "const",
    "return",
    "loop",
    "while",
    "for",
    "in",
    "break",
    "continue",
    "raw",
    "fn",
    "tree",
];

/// The most `keep_layout` trials one file may take of each kind (each takes up to two
/// builds): trials with their own finding (a block naming `local[N]`), and the others.
const LAYOUT_BUDGET: usize = 8;

/// The most joint rounds [`layout_pins`] builds (one build each) for the findings of blocks
/// naming `local[N]`, before (and apart from) [`LAYOUT_BUDGET`].
const JOINT_LAYOUT_ROUNDS: usize = 8;

/// `manual_raw_has_builtin` with `keep_layout`.
///
/// First (v2.7), the trials with their own finding (a block naming `local[N]`) in an
/// object's body are built in joint rounds, within [`JOINT_LAYOUT_ROUNDS`]: round `r`
/// rewrites the `r`-th such block (in source order) of each object, so no two rewrites of a
/// round are in one object. One object's trees are not built apart: lowering takes facts of
/// the whole object (how calls stage their arguments, which text a tree may read), so a
/// rewrite in one tree can change another's bytes. Objects lower apart, so when a round
/// builds the same bytes, each of its blocks does alone, and their findings stand (with no
/// pin). A round that builds other bytes proves nothing of any one block of it (but a lone
/// one, which then built other bytes alone): its blocks go on to the single trials. A module
/// tree, which any object may build, has no round.
///
/// Then the other trials, in source order, are built alone, and when that does not build the
/// same bytes, with the pin: within [`LAYOUT_BUDGET`] for those with their own finding, and
/// [`LAYOUT_BUDGET`] again for the others (whose finding is reported regardless, and gains
/// the pin's advice), so new candidates never take the budget the advice had. When only the
/// pinned form builds the same bytes, the help says so. A trial's own finding is added when
/// either form builds the same bytes.
///
/// The trial findings left untried (past the budget, or when the file's pack config does
/// not read): an `allow` of them is not stale.
fn layout_pins(
    input: &LintInput,
    original: &[crate::compile::CompiledObject],
    trials: &[LayoutTrial],
    diags: &mut Vec<LintDiagnostic>,
    inc_base: Option<&crate::v2::lower::IncrementalV2Base>,
) -> Vec<LintDiagnostic> {
    let findings = || trials.iter().filter_map(|t| t.finding.clone()).collect();
    if trials.is_empty() {
        return Vec::new();
    }
    let Some(builds_same) = same_bytes(input, original, inc_base) else {
        return findings();
    };
    let builds = |fixes: Vec<TextEdit>| {
        let p = Pending {
            diag: LintDiagnostic {
                rule: MANUAL_RAW_HAS_BUILTIN,
                severity: Severity::Warning,
                file: String::new(),
                line: 0,
                column: 0,
                message: String::new(),
                help: None,
                suggestion: None,
                note: None,
                fix: None,
            },
            fixes,
            import: None,
            stmt: None,
            body: 0,
            flows: false,
            secondary: false,
        };
        apply_fixes(&input.source, std::iter::once(&p)).is_some_and(|s| builds_same(&s))
    };
    let mut rounds: Vec<Vec<usize>> = Vec::new();
    let mut taken: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, t) in trials.iter().enumerate() {
        let (Some(_), Some(object)) = (&t.finding, &t.object) else {
            continue;
        };
        let r = taken.entry(object.as_str()).or_insert(0);
        if *r == rounds.len() {
            rounds.push(Vec::new());
        }
        rounds[*r].push(i);
        *r += 1;
    }
    // Whether the trial's block built the same bytes in a round, and whether it built other
    // bytes alone (a round of one block).
    let mut stands = vec![false; trials.len()];
    let mut alone_failed = vec![false; trials.len()];
    for round in rounds.iter().take(JOINT_LAYOUT_ROUNDS) {
        if builds(round.iter().map(|&i| trials[i].native.clone()).collect()) {
            for &i in round {
                stands[i] = true;
            }
        } else if let [i] = round[..] {
            alone_failed[i] = true;
        }
    }
    diags.extend(
        trials
            .iter()
            .zip(&stands)
            .filter(|(_, s)| **s)
            .filter_map(|(t, _)| {
                let mut d = t.finding.clone()?;
                d.fix = Some(LintFix {
                    edits: vec![t.native.clone()],
                    imports: Vec::new(),
                    applicability: Applicability::MachineApplicable,
                });
                Some(d)
            }),
    );
    // The single trials' budgets: of the trials with their own finding, and of the others.
    let mut budgets = [LAYOUT_BUDGET, LAYOUT_BUDGET];
    let mut left = Vec::new();
    for (i, t) in trials.iter().enumerate() {
        // A lone block that built other bytes, with no pin to try, is settled.
        if stands[i] || (alone_failed[i] && t.pin.is_none()) {
            continue;
        }
        let budget = &mut budgets[usize::from(t.finding.is_none())];
        if *budget == 0 {
            left.extend(t.finding.clone());
            continue;
        }
        *budget -= 1;
        let (pinned, proven_edits) = if !alone_failed[i] && builds(vec![t.native.clone()]) {
            (false, vec![t.native.clone()])
        } else if let Some(pin) = &t.pin
            && builds(vec![t.native.clone(), pin.clone()])
        {
            (true, vec![t.native.clone(), pin.clone()])
        } else {
            continue;
        };
        let proven_fix = LintFix {
            edits: proven_edits,
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        };
        let advice = format!(
            ", and {}: this block keeps the tree's layout, and the native form builds the same \
             bytes only with the pin",
            t.advice
        );
        if let Some(finding) = &t.finding {
            let mut d = finding.clone();
            if pinned && let Some(help) = &mut d.help {
                help.push_str(&advice);
            }
            d.fix = Some(proven_fix);
            diags.push(d);
            continue;
        }
        let Some(d) = diags.iter_mut().find(|d| {
            d.rule == MANUAL_RAW_HAS_BUILTIN && (d.line, d.column) == (t.at.line, t.at.column)
        }) else {
            continue;
        };
        d.fix = Some(proven_fix);
        if pinned && let Some(help) = &mut d.help {
            help.push_str(&advice);
        }
    }
    left
}

/// The help's advice for a pin in a tree's `#[bhav(..)]`.
const BHAV_PIN_ADVICE: &str = "add `keep_layout` to the tree's `#[bhav(..)]`";
/// The help's advice for a pin in a lifecycle tree's `#[frame(..)]`.
const FRAME_PIN_ADVICE: &str = "add `keep_layout` to the tree's `#[frame(..)]`";
/// The help's advice for a lifecycle tree with no header attribute.
const NEW_FRAME_PIN_ADVICE: &str = "add `#[frame(keep_layout)]` to the tree";

/// The names of an object's lifecycle hooks inside `impl Object`, which take a header as
/// `#[frame(..)]` or `#[bhav(..)]`.
const LIFECYCLE_KEYWORDS: [&str; 5] = ["init", "run", "load", "reset", "cleanup"];

/// Where `keep_layout` goes in one tree's header ([`pin_sites`]).
#[derive(Debug, Clone, Copy)]
struct PinSite {
    /// The token the pin is inserted at.
    at: Span,
    /// The bytes past that token's start.
    past: usize,
    /// The inserted text.
    text: &'static str,
    /// What the help tells the user to add.
    advice: &'static str,
}

/// Per tree keyword (keyed by its position), where `keep_layout` goes in the tree's header:
/// - a `#[bhav] fn` (its `fn` keyword): in its `#[bhav(..)]`;
/// - a lifecycle tree (`init`, `main`, `load`, `reset`, `cleanup`): in its `#[bhav(..)]`,
///   else its `#[frame(..)]`, else a new `#[frame(keep_layout)]` before the keyword.
///
/// `#[bhav]` / `#[frame]` take `(keep_layout)` after their name; `#[bhav(..)]` /
/// `#[frame(..)]` take `, keep_layout` before their `)` (`keep_layout` after a `(` or a
/// trailing comma). Other attributes (and `pub`, before `fn`) may stand between the attribute
/// and the keyword. The lint looks a tree up by its keyword's position, so an entry for a
/// token that is not a tree's keyword is never used.
/// The token index of each `}` by the index of the `{` it closes.
fn brace_pairs(tokens: &[crate::v2::lexer::Token]) -> BTreeMap<usize, usize> {
    let mut pairs = BTreeMap::new();
    let mut open = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        match t.kind {
            TokenKind::LBrace => open.push(i),
            TokenKind::RBrace => {
                if let Some(o) = open.pop() {
                    pairs.insert(o, i);
                }
            }
            _ => {}
        }
    }
    pairs
}

fn pin_sites(tokens: &[crate::v2::lexer::Token]) -> BTreeMap<(usize, usize), PinSite> {
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    let is_ident = |i: usize, name: &str| matches!(kind(i), Some(TokenKind::Ident(n)) if n == name);
    // One past the `]` closing the attribute that opens at `i` (`#[`), or `None`.
    let attr_end = |i: usize| {
        let mut depth = 0usize;
        for j in i..tokens.len() {
            match kind(j)? {
                TokenKind::HashBracket | TokenKind::LBracket => depth += 1,
                TokenKind::RBracket => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j + 1);
                    }
                }
                _ => {}
            }
        }
        None
    };
    // The pin inside the attribute `#[name]` / `#[name(..)]` opening at `i` and ending
    // before `end`, or `None` for another shape.
    let inside = |i: usize, end: usize, name: &str| match kind(i + 2) {
        Some(TokenKind::RBracket) => Some((tokens[i + 1].span, name.len(), "(keep_layout)")),
        // `#[name(..)]`: the `)` just before the closing `]`.
        Some(TokenKind::LParen) if matches!(kind(end - 2), Some(TokenKind::RParen)) => {
            let text = if matches!(kind(end - 3), Some(TokenKind::LParen | TokenKind::Comma)) {
                "keep_layout"
            } else {
                ", keep_layout"
            };
            Some((tokens[end - 2].span, 0, text))
        }
        _ => None,
    };
    let site = |(at, past, text): (Span, usize, &'static str), advice: &'static str| PinSite {
        at,
        past,
        text,
        advice,
    };
    let mut out = BTreeMap::new();
    let mut i = 0;
    while i < tokens.len() {
        // A run of attributes (none when `i` is not a `#[`), then the item's keyword.
        let (mut bhav, mut frame) = (None, None);
        let mut next = i;
        while matches!(kind(next), Some(TokenKind::HashBracket)) {
            let Some(end) = attr_end(next) else {
                return out;
            };
            if is_ident(next + 1, "bhav") {
                bhav = Some(inside(next, end, "bhav"));
            } else if is_ident(next + 1, "frame") {
                frame = Some(inside(next, end, "frame"));
            }
            next = end;
        }
        let at = |n: usize| (tokens[n].span.line, tokens[n].span.column);
        if is_ident(next, "pub") && is_ident(next + 1, "fn") {
            next += 1;
        }
        if is_ident(next, "fn") {
            if let Some(Some(pin)) = bhav {
                out.insert(at(next), site(pin, BHAV_PIN_ADVICE));
            } else if LIFECYCLE_KEYWORDS.iter().any(|k| is_ident(next + 1, k)) {
                let pin = match frame {
                    Some(pin) => pin.map(|p| site(p, FRAME_PIN_ADVICE)),
                    None => Some(site(
                        (tokens[next].span, 0, "#[frame(keep_layout)] "),
                        NEW_FRAME_PIN_ADVICE,
                    )),
                };
                if let Some(pin) = pin {
                    out.insert(at(next), pin);
                }
            }
        }
        i = next + 1;
    }
    out
}

/// Per line, each string literal's column and how many more bytes than characters it
/// holds (the lexer counts a string's characters, all else by bytes).
fn wide_strings(tokens: &[crate::v2::lexer::Token]) -> BTreeMap<usize, Vec<(usize, usize)>> {
    let mut out: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for t in tokens {
        if let TokenKind::Str(s) = &t.kind {
            let extra = s.len() - s.chars().count();
            if extra > 0 {
                out.entry(t.span.line)
                    .or_default()
                    .push((t.span.column, extra));
            }
        }
    }
    out
}

/// The `untyped_engine_field` suggestions of `reported` as structured edits.
fn lift_fixes(reported: &[LintDiagnostic]) -> Vec<Pending> {
    reported
        .iter()
        .filter(|d| d.rule == UNTYPED_ENGINE_FIELD)
        .filter_map(|d| {
            let fix = d.fix.as_ref()?;
            Some(Pending {
                diag: d.clone(),
                fixes: fix.edits.clone(),
                import: fix.imports.first().cloned(),
                stmt: None,
                body: 0,
                flows: false,
                secondary: false,
            })
        })
        .collect()
}

/// Whether `part` lies inside one group that built whole.
fn groups_built_whole(part: &[usize], accepted: &[Vec<usize>]) -> bool {
    accepted.iter().any(|g| part.iter().all(|i| g.contains(i)))
}

/// `source` with the fixes and imports of `pending` applied, or `None` when two fixes overlap.
fn apply_fixes<'p>(source: &str, pending: impl Iterator<Item = &'p Pending>) -> Option<String> {
    let mut fixes: Vec<&TextEdit> = Vec::new();
    let mut imports = BTreeSet::new();
    for p in pending {
        fixes.extend(&p.fixes);
        imports.extend(p.import.as_deref());
    }
    fixes.sort_by(|a, b| (a.start, a.end, &a.replacement).cmp(&(b.start, b.end, &b.replacement)));
    fixes.dedup();
    if fixes
        .windows(2)
        .any(|w| w[1].start < w[0].end || (w[0].start == w[1].start && w[0].end == w[1].end))
    {
        return None;
    }
    let mut out = source.to_owned();
    for f in fixes.iter().rev() {
        source.get(f.start..f.end)?;
        out.replace_range(f.start..f.end, &f.replacement);
    }
    // The imports go in as the exported fix puts them (`apply_fix_plan_raw`), so the trial
    // builds the text a fix writes.
    Some(insert_imports_dedup(&out, &imports).0)
}

/// Where an expression's text starts (a call's, field's or index's span is its `(`, `.` or `[`).
fn expr_start(e: &V2Expr) -> Span {
    match e {
        V2Expr::Field { base, .. } | V2Expr::Index { base, .. } => expr_start(base),
        V2Expr::Call { callee, .. } => expr_start(callee),
        V2Expr::MethodCall { receiver, .. } => expr_start(receiver),
        V2Expr::Try { inner, .. }
        | V2Expr::Unary {
            op: V2UnaryOp::AsI16,
            inner,
            ..
        } => expr_start(inner),
        V2Expr::Binary { lhs, .. } => expr_start(lhs),
        other => other.span(),
    }
}

/// One past the bracket closing the group that opens at `open`, or `None` when the group
/// holds a comment (a rewrite would drop it) or does not close.
fn group_end(src: &str, open: usize) -> Option<usize> {
    let b = src.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += usize::from(b[i] == b'\\') + 1;
                }
            }
            b'/' if matches!(b.get(i + 1), Some(b'/' | b'*')) => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

/// The trimmed top-level comma-separated parts of `src[from..to]` (a call's arguments).
fn split_args(src: &str, from: usize, to: usize) -> Option<Vec<&str>> {
    let b = src.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = from;
    let mut i = from;
    while i < to {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.checked_sub(1)?,
            b'"' => {
                i += 1;
                while i < to && b[i] != b'"' {
                    i += usize::from(b[i] == b'\\') + 1;
                }
            }
            b',' if depth == 0 => {
                parts.push(src.get(start..i)?.trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let last = src.get(start..to)?.trim();
    if !last.is_empty() {
        parts.push(last);
    }
    Some(parts)
}

/// `at` past any whitespace in `src`.
fn skip_ws(src: &str, at: usize) -> usize {
    src.get(at..)
        .map_or(at, |rest| at + rest.len() - rest.trim_start().len())
}

/// Whether some `else` in `toks` names something (`let else = 0;`) instead of being the
/// keyword, which is always followed by `{` or `if`. `collapsible_else_if` is off in such a
/// file: the collapse moves the inner chain's end next to whatever follows the block, and a
/// statement `else = 3;` there would be read as the chain's `else`.
fn else_named(toks: &[crate::v2::lexer::Token]) -> bool {
    toks.windows(2).any(|w| {
        is_kw(Some(&w[0]), "else") && w[1].kind != TokenKind::LBrace && !is_kw(Some(&w[1]), "if")
    })
}

/// The enum and bitflags types `members` declare.
fn member_type_names(members: &[ObjectMember]) -> BTreeSet<String> {
    members
        .iter()
        .filter_map(|m| match m {
            ObjectMember::Bitflags(b) => Some(b.name.clone()),
            ObjectMember::Enum(e) => Some(e.name.clone()),
            _ => None,
        })
        .collect()
}

/// The two-segment paths `A::b` in a file that may read BCON entry `b` of a table named
/// `A`, as `(body, A, b)`. `body` is `object:<file>:Name` or `template:Name` (a BCON table
/// is in scope only in its object, and its template's body), or `module` for a path outside
/// any body: a module-level helper is inlined into whatever object calls it.
/// Lowering gives the path to an enum or bitflags type `A` in scope first. Not counted:
/// - a segment of a longer path (`m::A::b`);
/// - a called path (`globals::f()`, `((globals::f))()`);
/// - a path whose `A` names such a type: one the file's module sees (its own items,
///   imports, globs and aliases, from the resolver), a `std` prelude type, or one the body
///   declares or (for an object) its `from` template declares. An object's own types also
///   win in its template's body; the BCON check applies that, since templates are shared.
///   When the module does not resolve, every name the file imports is taken for a type.
///
/// Raw blocks are one token: `.air` reads are counted from their text instead.
fn bcon_path_reads(
    input: &LintInput,
    file: &V2File,
    tokens: &[crate::v2::lexer::Token],
) -> BTreeSet<(String, String, String)> {
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    // Candidate paths first: most files have none, and they need no resolving.
    let mut candidates = Vec::new();
    for i in 2..tokens.len() {
        let (TokenKind::Ident(table), Some(TokenKind::ColonColon), Some(TokenKind::Ident(entry))) =
            (&tokens[i - 2].kind, kind(i - 1), kind(i))
        else {
            continue;
        };
        let longer = (i >= 3 && kind(i - 3) == Some(&TokenKind::ColonColon))
            || kind(i + 1) == Some(&TokenKind::ColonColon);
        // `(( A::b ))(..)` calls it too.
        let mut groups = 0;
        while i >= 3 + groups
            && kind(i - 3 - groups) == Some(&TokenKind::LParen)
            && kind(i + 1 + groups) == Some(&TokenKind::RParen)
        {
            groups += 1;
        }
        let called = kind(i + 1 + groups) == Some(&TokenKind::LParen);
        if !longer && !called {
            candidates.push((i, table, entry));
        }
    }
    if candidates.is_empty() {
        return BTreeSet::new();
    }
    let resolved = match (&input.path, &input.pack_dir) {
        (Some(path), Some(pack)) => crate::v2::resolve_v2_file(path, Some(pack)),
        _ => crate::v2::resolve_v2_source(
            &input.name,
            &input.source,
            &crate::v2::PackResolverConfig::default(),
        ),
    }
    .ok();
    let mut types = BTreeSet::new();
    for item in &file.items {
        match item {
            V2Item::Bitflags(b) => {
                types.insert(b.name.clone());
            }
            V2Item::Enum(e) => {
                types.insert(e.name.clone());
            }
            _ => {}
        }
    }
    match &resolved {
        Some(m) => {
            types.extend(m.enums.keys().cloned());
            types.extend(m.bitflags.keys().cloned());
        }
        None => {
            for u in &file.uses {
                for item in &u.items {
                    if item.name != "*" {
                        types.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
                    }
                }
            }
        }
    }
    let template_members = |name: &str| -> Option<&[ObjectMember]> {
        file.items
            .iter()
            .find_map(|i| match i {
                V2Item::Template(t) if t.name == name => Some(t.members.as_slice()),
                _ => None,
            })
            .or_else(|| {
                resolved
                    .as_ref()
                    .and_then(|m| m.templates.get(name))
                    .map(|(_, t)| t.members.as_slice())
            })
    };
    // Each object or template body's token range, its key, and the types in scope in it.
    let mut bodies: Vec<(usize, usize, String, BTreeSet<String>)> = Vec::new();
    for item in &file.items {
        let (span, key, members, from) = match item {
            V2Item::Object(o) => (
                o.span,
                format!("object:{}:{}", input.name, o.name),
                &o.members,
                o.from_template.as_ref().map(|(t, _)| t),
            ),
            V2Item::Template(t) => (t.span, format!("template:{}", t.name), &t.members, None),
            _ => continue,
        };
        let at = (span.line, span.column);
        let Some(start) = tokens
            .iter()
            .position(|t| (t.span.line, t.span.column) >= at)
            .and_then(|k| {
                tokens[k..]
                    .iter()
                    .position(|t| t.kind == TokenKind::LBrace)
                    .map(|o| k + o)
            })
        else {
            continue;
        };
        let mut depth = 0usize;
        let mut end = tokens.len();
        for (k, t) in tokens.iter().enumerate().skip(start) {
            match t.kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        end = k;
                        break;
                    }
                }
                _ => {}
            }
        }
        let mut own = member_type_names(members);
        if let Some(members) = from.and_then(|t| template_members(t)) {
            own.extend(member_type_names(members));
        }
        bodies.push((start, end, key, own));
    }
    let mut out = BTreeSet::new();
    for (i, table, entry) in candidates {
        // Outside any body (a module-level helper, inlined into whatever object calls it):
        // it counts for every object.
        let (key, own) = match bodies
            .iter()
            .find(|(start, end, ..)| (*start..*end).contains(&i))
        {
            Some((_, _, key, own)) => (key.clone(), Some(own)),
            None => ("module".to_owned(), None),
        };
        let typed = types.contains(table)
            || crate::v2::ast::is_std_prelude_type_name(table)
            || own.is_some_and(|own| own.contains(table));
        if !typed {
            out.insert((key, table.clone(), entry.clone()));
        }
    }
    out
}

/// Whether `t` is the keyword (identifier token) `kw`.
fn is_kw(t: Option<&crate::v2::lexer::Token>, kw: &str) -> bool {
    matches!(t.map(|t| &t.kind), Some(TokenKind::Ident(k)) if k == kw)
}

/// Byte offsets `(if_start, cond_start, body_open, body_close)` of a plain `if` statement.
type IfBounds = (usize, usize, usize, usize);

#[derive(Clone, PartialEq, Eq)]
enum GuardJump<'a> {
    ReturnBool(bool),
    ReturnVoid,
    Break(Option<&'a str>),
    Continue(Option<&'a str>),
}

impl GuardJump<'_> {
    fn display(&self) -> String {
        match self {
            Self::ReturnBool(true) => "return true;".to_owned(),
            Self::ReturnBool(false) => "return false;".to_owned(),
            Self::ReturnVoid => "return;".to_owned(),
            Self::Break(None) => "break;".to_owned(),
            Self::Break(Some(l)) => format!("break '{l};"),
            Self::Continue(None) => "continue;".to_owned(),
            Self::Continue(Some(l)) => format!("continue '{l};"),
        }
    }
}

fn guard_jump(s: &V2Stmt) -> Option<GuardJump<'_>> {
    match s {
        V2Stmt::Return {
            value: Some(V2Expr::Bool(_, b)),
            ..
        } => Some(GuardJump::ReturnBool(*b)),
        V2Stmt::Return { value: None, .. } => Some(GuardJump::ReturnVoid),
        V2Stmt::Break { label, .. } => Some(GuardJump::Break(label.as_deref())),
        V2Stmt::Continue { label, .. } => Some(GuardJump::Continue(label.as_deref())),
        _ => None,
    }
}

/// Whether `e` flattens cleanly into a homogeneous `op` (`&&` or `||`) chain of simple leaves
/// (no mixed `&&`/`||`, no negated compound logic, no block/if/match expressions).
fn is_flat_logic_cond(e: &V2Expr, op: V2BinOp) -> bool {
    match e {
        V2Expr::Binary {
            lhs, op: b, rhs, ..
        } if *b == op => is_flat_logic_cond(lhs, op) && is_flat_logic_cond(rhs, op),
        _ => is_simple_logic_leaf(e),
    }
}

fn is_simple_logic_leaf(e: &V2Expr) -> bool {
    match e {
        V2Expr::Binary {
            op: V2BinOp::And | V2BinOp::Or,
            ..
        } => false,
        V2Expr::If { .. }
        | V2Expr::Match { .. }
        | V2Expr::Block { .. }
        | V2Expr::Closure { .. } => false,
        V2Expr::MethodCall { method, .. }
            if matches!(
                method.as_str(),
                "run_functional" | "run_functional_with_icon"
            ) =>
        {
            false
        }
        V2Expr::Unary { inner, .. } => is_simple_logic_leaf(inner),
        V2Expr::Binary { lhs, rhs, .. } => is_simple_logic_leaf(lhs) && is_simple_logic_leaf(rhs),
        _ => true,
    }
}

/// The index of the `}` that ends the `if` at `toks[at]` with its `else if` / `else`
/// chain, or `None` when the tokens are not plainly such a chain: a condition holding
/// braces or an `if` / `match` (whose braces would be misread), or an unclosed group.
fn if_chain_end(toks: &[crate::v2::lexer::Token], mut at: usize) -> Option<usize> {
    // The `}` matching the `{` at `open`.
    let group = |open: usize| {
        let mut depth = 0usize;
        for (i, t) in toks.iter().enumerate().skip(open) {
            match t.kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                TokenKind::Eof => return None,
                _ => {}
            }
        }
        None
    };
    loop {
        // The condition: up to the first `{` outside brackets.
        let mut depth = 0usize;
        let mut open = at + 1;
        loop {
            match &toks.get(open)?.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth = depth.checked_sub(1)?,
                TokenKind::LBrace if depth == 0 => break,
                TokenKind::LBrace | TokenKind::RBrace | TokenKind::Eof => return None,
                TokenKind::Ident(k) if k == "if" || k == "match" => return None,
                _ => {}
            }
            open += 1;
        }
        let end = group(open)?;
        if !is_kw(toks.get(end + 1), "else") {
            return Some(end);
        }
        match toks.get(end + 2)?.kind {
            TokenKind::LBrace => return group(end + 2),
            TokenKind::Ident(ref k) if k == "if" => at = end + 2,
            _ => return None,
        }
    }
}

/// Whether `text` holds a `//` or `/*` comment outside its strings.
fn has_comment(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += usize::from(b[i] == b'\\') + 1;
                }
            }
            b'/' if matches!(b.get(i + 1), Some(b'/' | b'*')) => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// The types `std::flags` and `std::engine` declare: (module, type) -> each value or bit
/// and its name.
type StdEngineTypes = BTreeMap<(&'static str, String), Vec<(i64, String)>>;

/// The `pub fn`s `use <path>::*;` brings in when `path` is a built-in `std::<module>` (the
/// loader's embedded `std` sources: `std::math::min`, `std::motives::restore_motive_loop`,
/// `std::budget::try_charge`, ...); empty for any other path.
fn std_glob_fns(path: &[String]) -> &'static [String] {
    static FNS: std::sync::OnceLock<BTreeMap<&'static str, Vec<String>>> =
        std::sync::OnceLock::new();
    let fns = FNS.get_or_init(|| {
        let mut out = BTreeMap::new();
        for module in crate::v2::loader::STD_MODULES {
            let Some(src) = crate::v2::loader::std_module_source(&[module.to_owned()]) else {
                continue;
            };
            let Ok(file) = crate::v2::parser::parse_v2_std_file(src) else {
                continue;
            };
            let names = file
                .items
                .into_iter()
                .filter_map(|item| match item {
                    V2Item::Fn(f) if f.is_pub => Some(f.name),
                    _ => None,
                })
                .collect();
            out.insert(module, names);
        }
        out
    });
    match path {
        [std, module] if std == "std" => fns.get(module.as_str()).map_or(&[], Vec::as_slice),
        _ => &[],
    }
}

/// [`StdEngineTypes`], read from the `std` sources.
fn std_engine_types() -> &'static StdEngineTypes {
    static TYPES: std::sync::OnceLock<StdEngineTypes> = std::sync::OnceLock::new();
    TYPES.get_or_init(|| {
        let mut out = BTreeMap::new();
        for (module, src) in [
            ("flags", include_str!("std/flags.antics")),
            ("engine", include_str!("std/engine.antics")),
        ] {
            let Ok(file) = crate::v2::parser::parse_v2_std_file(src) else {
                continue;
            };
            for item in file.items {
                let (name, values) = match item {
                    V2Item::Bitflags(b) => (
                        b.name,
                        b.flags
                            .into_iter()
                            .map(|f| (i64::from(f.bit), f.name))
                            .collect(),
                    ),
                    V2Item::Enum(e) => (
                        e.name,
                        e.variants
                            .into_iter()
                            .map(|v| (i64::from(v.value), v.name))
                            .collect(),
                    ),
                    _ => continue,
                };
                out.insert((module, name), values);
            }
        }
        out
    })
}

/// The name `std::<module>::<ty>` gives `value` (a bit number for a bitflags type).
fn std_engine_name(module: &'static str, ty: &str, value: i64) -> Option<&'static str> {
    std_engine_types()
        .get(&(module, ty.to_owned()))?
        .iter()
        .find(|(v, _)| *v == value)
        .map(|(_, n)| n.as_str())
}

/// The `std::flags` type of an object's data word, by index.
fn data_flags(index: i64) -> Option<&'static str> {
    Some(match index {
        4 => "Height",
        5 => "WallAdjacency",
        8 => "ObjectFlags",
        13 => "WallPlacement",
        40 => "ObjectFlags2",
        42 => "Placement",
        43 => "BuyFlags",
        _ => return None,
    })
}

/// The `std::flags` type of an object or Sim's named flag word.
fn field_flags(field: &str) -> Option<&'static str> {
    Some(match field {
        "allowed_heights" => "Height",
        "wall_adjacency" => "WallAdjacency",
        "flags" => "ObjectFlags",
        "wall_placement" => "WallPlacement",
        "flags2" => "ObjectFlags2",
        "placement" => "Placement",
        "buy_flags" => "BuyFlags",
        "route_side" => "RouteSide",
        _ => return None,
    })
}

impl FileLinter<'_> {
    /// The byte offset of `at` in the source.
    fn offset(&self, at: Span) -> Option<usize> {
        let line = *self.line_starts.get(at.line.checked_sub(1)?)?;
        let wide: usize = self.wide.get(&at.line).map_or(0, |strings| {
            strings
                .iter()
                .filter(|(column, _)| *column < at.column)
                .map(|(_, extra)| extra)
                .sum()
        });
        let at = line + at.column.checked_sub(1)? + wide;
        self.source.is_char_boundary(at).then_some(at)
    }

    /// Whether the column of `at` is its byte offset in its line, as the lift reads it.
    fn column_is_byte(&self, at: Span) -> bool {
        self.wide
            .get(&at.line)
            .is_none_or(|strings| strings.iter().all(|(column, _)| *column >= at.column))
    }

    /// Queues a finding that stands only if `fixes` (with `import`) build the file to the
    /// same bytes; its suggestion is `suggestion`.
    #[allow(clippy::too_many_arguments)]
    fn propose(
        &mut self,
        rule_name: &'static str,
        at: Span,
        message: String,
        help: String,
        suggestion: String,
        fixes: Vec<TextEdit>,
        import: Option<String>,
    ) {
        // A rewrite drops what it replaces: a comment there is lost.
        if fixes
            .iter()
            .any(|f| self.source.get(f.start..f.end).is_none_or(has_comment))
        {
            return;
        }
        if self.unbuilt {
            return;
        }
        let severity = rule(rule_name).map_or(Severity::Warning, |r| r.severity);
        let fix = (!fixes.is_empty()).then(|| LintFix {
            edits: fixes.clone(),
            imports: import.iter().cloned().collect(),
            applicability: Applicability::MachineApplicable,
        });
        self.pending.push(Pending {
            diag: LintDiagnostic {
                rule: rule_name,
                severity,
                file: self.file.to_owned(),
                line: at.line,
                column: at.column,
                message,
                help: Some(help),
                suggestion: Some(suggestion),
                note: None,
                fix,
            },
            fixes,
            import,
            stmt: self.stmt,
            body: self.body,
            flows: self.stmt_flows,
            secondary: self.secondary,
        });
    }

    /// `untyped_engine_field` for a cell the static tables do not name (a `std` engine word,
    /// a Sim's new person words, `stack_obj` and handles), or one they name (`known`) on a
    /// root whose scope this file does not resolve: proposed, and kept when the typed spelling
    /// builds the same bytes.
    #[allow(clippy::too_many_arguments)]
    fn trial_engine_field(
        &mut self,
        x: &V2Expr,
        parent: Option<&V2Expr>,
        at: Span,
        root: &str,
        kind: Root,
        cell: &str,
        n: i64,
        known: Option<TypedField>,
    ) {
        let tables: &[&[TypedField]] = match kind {
            Root::Object => &[OBJECT_WORDS],
            Root::Sim => &[SIM_WORDS, SIM_GROUP_WORDS, OBJECT_WORDS],
            Root::Handle => &[HANDLE_WORDS, SIM_GROUP_WORDS, OBJECT_WORDS],
        };
        // `known`: a static table's field, proposed where its scope is not resolved here.
        let Some(field) = known.or_else(|| {
            tables
                .iter()
                .flat_map(|t| t.iter())
                .find(|f| f.cell == cell && f.index == n)
                .copied()
        }) else {
            return;
        };
        // A state of the same name wins over the engine word: on `self`, and on a typed handle
        // (`h: Self`), which names its object's states. Any state of the file counts, a
        // template's too: a template no object of the set builds is not tried, and code the
        // build folds away (`if false`) builds the same bytes either way. `stack_obj` never
        // names a state, so it is left to the trial build.
        if kind != Root::Sim && root != "stack_obj" && self.states.contains_key(field.name) {
            return;
        }
        // An engine enum (`Direction`, `PersonKind`) is no `i16`: it stands in for the cell
        // only cast back (`self.facing as i16`).
        if ENUM_WORDS.contains(&field.name)
            && !matches!(
                parent,
                Some(V2Expr::Unary {
                    op: V2UnaryOp::AsI16,
                    ..
                })
            )
        {
            return;
        }
        if self.written.contains(&addr(x)) && !field.writable {
            return;
        }
        if field.object_id {
            let compared = matches!(
                parent,
                Some(V2Expr::Binary {
                    op: V2BinOp::Eq | V2BinOp::Ne,
                    ..
                })
            );
            if !compared && self.assigned != Some(addr(x)) {
                return;
            }
        }
        let V2Expr::Index { span: open, .. } = x else {
            return;
        };
        let (Some(start), Some(open)) = (self.offset(at), self.offset(*open)) else {
            return;
        };
        let Some(end) = group_end(self.source, open) else {
            return;
        };
        // The lift replaces from the column (as a byte offset) to the first `]`: the cell
        // must be that text, on one line.
        let raw = self.source[start..end].to_owned();
        if !self.column_is_byte(at)
            || raw.contains('\n')
            || raw.find(']') != Some(raw.len() - 1)
            || !cell_text_is(&raw, root, cell)
        {
            return;
        }
        let typed = format!("{root}.{}", field.name);
        // A Sim's dot names (`skill.cooking`) are secondary to the typed words.
        self.secondary = field.name.contains('.');
        self.propose(
            UNTYPED_ENGINE_FIELD,
            at,
            format!("`{raw}` is `{typed}`"),
            format!("write `{typed}`; it names the same cell"),
            typed.clone(),
            vec![TextEdit {
                start,
                end,
                replacement: typed,
            }],
            None,
        );
        self.secondary = false;
    }

    /// How this file spells `std::<module>::<ty>`, and the `use` line it needs first:
    /// `None` when another item of the file or another import is named `ty`.
    fn engine_type_scope(&self, module: &str, ty: &str) -> Option<(String, Option<String>)> {
        // Prelude types: every module sees them.
        if matches!(ty, "Height" | "Placement") {
            return Some((ty.to_owned(), None));
        }
        if self.item_names.contains(ty) {
            return None;
        }
        let mut glob = false;
        for u in self.uses {
            let std_module =
                u.module_path.len() == 2 && u.module_path[0] == "std" && u.module_path[1] == module;
            for item in &u.items {
                let local = item.alias.as_deref().unwrap_or(&item.name);
                if std_module && item.name == "*" {
                    glob = true;
                } else if std_module && item.name == ty {
                    return Some((local.to_owned(), None));
                } else if local == ty {
                    return None;
                }
            }
        }
        if glob {
            return Some((ty.to_owned(), None));
        }
        Some((ty.to_owned(), Some(format!("use std::{module}::{ty};"))))
    }

    /// `untyped_engine_constant`: the literal `lit` where a `std::<module>::<ty>` value
    /// goes, when the type names it.
    fn engine_constant(&mut self, lit: &V2Expr, module: &'static str, ty: &str) {
        self.engine_constant_as(lit, module, ty, "");
    }

    /// [`Self::engine_constant`] for an `i16` place: the value spelled with `cast` after it
    /// (` as i16`).
    fn engine_constant_as(&mut self, lit: &V2Expr, module: &'static str, ty: &str, cast: &str) {
        let V2Expr::Int(at, v) = lit else {
            return;
        };
        let Some(text) = self.offset(*at).and_then(|o| self.source.get(o..)) else {
            return;
        };
        // A literal, not a constant.
        if !text.starts_with(|c: char| c.is_ascii_digit()) {
            return;
        }
        let len = text
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(text.len());
        let raw = text[..len].to_owned();
        let Some(variant) = std_engine_name(module, ty, *v) else {
            return;
        };
        let Some((spelled, import)) = self.engine_type_scope(module, ty) else {
            return;
        };
        let Some(start) = self.offset(*at) else {
            return;
        };
        let typed = format!("{spelled}::{variant}{cast}");
        let what = if module == "flags" {
            format!("bit {v} of `{ty}`")
        } else {
            format!("`{ty}` value {v}")
        };
        let help = match &import {
            Some(line) => format!("write `{typed}` and add `{line}`; it builds the same nodes"),
            None => format!("write `{typed}`; it builds the same nodes"),
        };
        self.propose(
            UNTYPED_ENGINE_CONSTANT,
            *at,
            format!("`{raw}` is {what}, `{typed}`"),
            help,
            typed.clone(),
            vec![TextEdit {
                start,
                end: start + len,
                replacement: typed,
            }],
            import,
        );
    }

    /// `untyped_engine_constant` on `world.interface_mode == N` (or `global[19]`, either
    /// side, `!=` too): `N` as `InterfaceMode::<V> as i16`. The global is an `i16`, so the
    /// enum value is cast back; an ordering (`<`) or a `match` arm is left alone.
    fn interface_mode_constant(&mut self, lhs: &V2Expr, rhs: &V2Expr) {
        let is_mode = |e: &V2Expr| {
            matches!(e, V2Expr::Index { base, index, .. }
                if matches!(base.as_ref(), V2Expr::Ident(_, g) if g == "global")
                    && matches!(index.as_ref(), V2Expr::Int(_, 19)))
        };
        if is_mode(lhs) {
            self.engine_constant_as(rhs, "engine", "InterfaceMode", " as i16");
        } else if is_mode(rhs) {
            self.engine_constant_as(lhs, "engine", "InterfaceMode", " as i16");
        }
    }

    /// `untyped_engine_constant` on `sim.route_side == N` (or `person[37]`, either side, `!=`
    /// too): a single-bit mask `1, 2, 4, 8, 16, 32, 64, 128` as `RouteSide::<V>`.
    fn route_side_constant(&mut self, lhs: &V2Expr, rhs: &V2Expr) {
        let is_route_side = |e: &V2Expr| self.flag_word_type(e) == Some("RouteSide");
        let lit = if is_route_side(lhs) {
            rhs
        } else if is_route_side(rhs) {
            lhs
        } else {
            return;
        };
        let V2Expr::Int(at, v) = lit else {
            return;
        };
        if *v <= 0 || *v > 128 || (*v & (*v - 1)) != 0 {
            return;
        }
        let Some(text) = self.offset(*at).and_then(|o| self.source.get(o..)) else {
            return;
        };
        if !text.starts_with(|c: char| c.is_ascii_digit()) {
            return;
        }
        let len = text
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(text.len());
        let raw = text[..len].to_owned();
        let bit = i64::from(v.trailing_zeros()) + 1;
        let Some(variant) = std_engine_name("flags", "RouteSide", bit) else {
            return;
        };
        let Some((spelled, import)) = self.engine_type_scope("flags", "RouteSide") else {
            return;
        };
        let Some(start) = self.offset(*at) else {
            return;
        };
        let typed = format!("{spelled}::{variant}");
        let help = match &import {
            Some(line) => format!("write `{typed}` and add `{line}`; it builds the same nodes"),
            None => format!("write `{typed}`; it builds the same nodes"),
        };
        self.propose(
            UNTYPED_ENGINE_CONSTANT,
            *at,
            format!("`{raw}` is `RouteSide` mask {v}, `{typed}`"),
            help,
            typed.clone(),
            vec![TextEdit {
                start,
                end: start + len,
                replacement: typed,
            }],
            import,
        );
    }

    /// The `std::flags` type of the engine word `place` (`global[20]`, an object's or Sim's flag
    /// words by name or number).
    fn flag_word_type(&self, place: &V2Expr) -> Option<&'static str> {
        match place {
            V2Expr::Index { base, index, .. } => {
                let V2Expr::Int(_, n) = index.as_ref() else {
                    return None;
                };
                match base.as_ref() {
                    V2Expr::Ident(_, g) if g == "global" => (*n == 20).then_some("Expansions"),
                    V2Expr::Field {
                        base: root, field, ..
                    } if field == "data" && matches!(root.as_ref(), V2Expr::Ident(..)) => {
                        data_flags(*n)
                    }
                    V2Expr::Field {
                        base: root, field, ..
                    } if field == "person" && matches!(root.as_ref(), V2Expr::Ident(..)) => {
                        (*n == 37).then_some("RouteSide")
                    }
                    _ => None,
                }
            }
            V2Expr::Field {
                base: root, field, ..
            } => {
                let V2Expr::Ident(_, root) = root.as_ref() else {
                    return None;
                };
                // A state of the same name wins over the engine word, and a typed handle's
                // object may have one this file does not show.
                if (root == "self" || root == "me") && self.states.contains_key(field) {
                    return None;
                }
                if !self.engine_flag_root(root) {
                    return None;
                }
                field_flags(field)
            }
            _ => None,
        }
    }

    /// `untyped_engine_constant` on a flag operation: `place.set_bit(N)` / `.clear_bit(N)` /
    /// `.has_bit(N)`.
    fn flag_constant(&mut self, place: &V2Expr, bit: &V2Expr) {
        if let Some(ty) = self.flag_word_type(place) {
            self.engine_constant(bit, "flags", ty);
        }
    }

    /// Whether `name` names `std::flags::<ty>` in this file: an import of it (`ObjectFlags`,
    /// `Of`), or `ty` itself from a `std::flags` glob or the prelude (`Placement`,
    /// `Height`). Not when a file item or another import takes the name, nor `ty` itself
    /// by a glob or the prelude when a glob of another module may bind it.
    fn std_flag_spelling(&self, ty: &str, name: &str) -> bool {
        if self.item_names.contains(name) {
            return false;
        }
        let std_flags = |u: &crate::v2::ast::UseDecl| u.module_path == ["std", "flags"];
        let mut imported = false;
        let mut glob = matches!(ty, "Height" | "Placement");
        let mut foreign_glob = false;
        for u in self.uses {
            for item in &u.items {
                let local = item.alias.as_deref().unwrap_or(&item.name);
                if item.name == "*" {
                    if std_flags(u) {
                        glob = true;
                    } else if u.module_path.first().is_none_or(|m| m != "std") {
                        foreign_glob = true;
                    }
                } else if local == name {
                    if std_flags(u) && item.name == ty {
                        imported = true;
                    } else {
                        return false;
                    }
                }
            }
        }
        // An explicit import wins over a glob; another module's glob may bind `ty` where
        // only a glob or the prelude brings `std`'s.
        imported || (glob && name == ty && !foreign_glob)
    }

    /// `prefer_method_syntax` on a flag operation: `place.set_bit(T::F)` is
    /// `place.set(T::F)`, `.clear_bit(..)` is `.clear(..)`, `.has_bit(..)` is `.contains(..)`.
    ///
    /// Only in an object's body, for a named object flag word (`self.flags`,
    /// `stack_obj.wall_placement`, `o.flags` on a `for o in lot.objects()` handle; not
    /// `self.data[8]`, which lowering types `i16`) or
    /// `world.expansions` (not `global[20]` written out), whose `std::flags` type `T` the
    /// operand names: a raw bit
    /// (`.set_bit(8)`) or another constant has no method form. `op` is the bit method's
    /// spelling, `method` the typed method's.
    fn flag_method(&mut self, place: &V2Expr, bit: &V2Expr, op: &str, method: &str) {
        // In an object's body, whose members (and its template's) are known: a template's
        // objects, or a module helper's callers, may declare a state or type of the name.
        let Some(scope) = self.body_scope.as_ref() else {
            return;
        };
        let src = self.source;
        // The receiver as written, where it starts (as a span and as a byte offset), and its
        // `std::flags` type.
        let (at, start, receiver, ty) = match place {
            V2Expr::Field {
                base: root, field, ..
            } => {
                let V2Expr::Ident(at, root) = root.as_ref() else {
                    return;
                };
                // A state of the same name wins over the engine word (`me` is the Sim in a
                // Sim's body), and a typed handle's object may have one this file does not
                // show.
                if (root == "self" || (root == "me" && !self.sim_body))
                    && scope.states.contains(field)
                {
                    return;
                }
                if !self.engine_flag_root(root) {
                    return;
                }
                let Some(ty) = field_flags(field) else {
                    return;
                };
                let Some(start) = self.offset(*at) else {
                    return;
                };
                (*at, start, format!("{root}.{field}"), ty)
            }
            // `world.expansions`, which the parser reads as `global[20]` with the span of
            // its dot. A `global[20]` written out has no `world.` before its span.
            V2Expr::Index { span, base, index }
                if matches!(base.as_ref(), V2Expr::Ident(_, g) if g == "global")
                    && matches!(index.as_ref(), V2Expr::Int(_, 20)) =>
            {
                let receiver = "world.expansions";
                let Some(dot) = self.offset(*span) else {
                    return;
                };
                let Some(start) = dot.checked_sub("world".len()) else {
                    return;
                };
                if src.get(start..start + receiver.len()) != Some(receiver)
                    || src[..start]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    return;
                }
                // The finding points at `world`, as at any receiver's start.
                let at = Span {
                    line: span.line,
                    column: span.column.saturating_sub("world".len()),
                };
                (at, start, receiver.to_owned(), "Expansions")
            }
            _ => return,
        };
        // The lift places a fix by its column as a byte offset: after a string with
        // multi-byte characters on the line, the two differ.
        if !self.column_is_byte(at) {
            return;
        }
        let V2Expr::Path(bit_at, segs) = bit else {
            return;
        };
        let [ty_name, _] = segs.as_slice() else {
            return;
        };
        if !self.std_flag_spelling(ty, ty_name) || scope.types.contains(ty_name) {
            return;
        }
        let Some(bit_start) = self.offset(*bit_at) else {
            return;
        };
        let path = segs.join("::");
        let word_ends = |at: usize| {
            src[at..]
                .chars()
                .next()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
        };
        // The receiver, `.op(`, the operand, and `)`, as written, with nothing else.
        let receiver_end = start + receiver.len();
        let path_end = bit_start + path.len();
        if bit_start < receiver_end
            || src.get(start..receiver_end) != Some(receiver.as_str())
            || src.get(bit_start..path_end) != Some(path.as_str())
            || !word_ends(receiver_end)
            || !word_ends(path_end)
        {
            return;
        }
        let Some(after_dot) = src[receiver_end..bit_start].trim_start().strip_prefix('.') else {
            return;
        };
        let Some(after_op) = after_dot.trim_start().strip_prefix(op) else {
            return;
        };
        let Some(after_lparen) = after_op.trim_start().strip_prefix('(') else {
            return;
        };
        if !after_lparen.trim().is_empty() {
            return;
        }
        let tail = &src[path_end..];
        let ws_len = tail.len() - tail.trim_start().len();
        if !tail[ws_len..].starts_with(')') {
            return;
        }
        let end = path_end + ws_len + 1;
        let text = format!("{receiver}.{method}({path})");
        // Drop redundant outer parens in `!(x.has_bit(F))` -> `!x.contains(F)`.
        let (edit_start, edit_end) = if method == "contains"
            && start >= 2
            && src.as_bytes()[start - 1] == b'('
            && src.as_bytes()[start - 2] == b'!'
            && src.as_bytes().get(end) == Some(&b')')
        {
            (start - 1, end + 1)
        } else {
            (start, end)
        };
        self.secondary = true;
        self.propose(
            PREFER_METHOD_SYNTAX,
            at,
            format!("`.{op}(...)` on a typed flag word has a method form"),
            format!("write `{text}`; it builds the same nodes"),
            text.clone(),
            vec![TextEdit {
                start: edit_start,
                end: edit_end,
                replacement: text,
            }],
            None,
        );
        self.secondary = false;
    }

    /// `untyped_engine_constant` on a builtin's arguments: the `category:` of the budget
    /// calls, and `refresh`'s target and mode.
    fn call_constants(&mut self, x: &V2Expr) {
        let (name, args, method) = match x {
            V2Expr::Call { callee, args, .. } => match callee.as_ref() {
                V2Expr::Ident(_, name) if !self.user_fn(name) => (name.as_str(), args, false),
                _ => return,
            },
            V2Expr::MethodCall { method, args, .. } => (method.as_str(), args, true),
            _ => return,
        };
        match name {
            "can_afford" | "debit_funds" | "credit_funds" if !method || name != "can_afford" => {
                if let Some(a) = args.get(1) {
                    self.engine_constant(&a.value, "engine", "BudgetCategory");
                }
            }
            "generic_call" if !method => {
                if let Some(a) = args.first() {
                    self.engine_constant(&a.value, "engine", "GenericRoutine");
                }
            }
            "refresh" if method => {
                if let Some(a) = args.first() {
                    self.engine_constant(&a.value, "engine", "RefreshMode");
                }
            }
            "refresh" => {
                if let Some(a) = args.first() {
                    self.engine_constant(&a.value, "engine", "RefreshTarget");
                }
                if let Some(a) = args.get(1) {
                    self.engine_constant(&a.value, "engine", "RefreshMode");
                }
            }
            _ => {}
        }
    }

    /// The name of `callee` when it surely returns `Result`: a tree or `extern` function of
    /// the file set, or a `std::globals` tree the file imports.
    fn result_callee(&self, callee: &V2Expr) -> Option<String> {
        if let Some((name, kind)) = self.call_kind(callee) {
            return (kind == RetKind::Result).then_some(name);
        }
        let V2Expr::Path(_, segs) = callee else {
            return None;
        };
        let [module, name] = segs.as_slice() else {
            return None;
        };
        if module != "globals"
            || !self.std_globals
            || self.symbols.returns.contains_key(&segs.join("::"))
        {
            return None;
        }
        std_globals()
            .iter()
            .find(|f| &f.name == name)
            .filter(|f| ret_kind(&f.ret) == RetKind::Result)
            .map(|_| segs.join("::"))
    }

    /// `prefer_question_mark`: `if !f(..) { panic!(); }` or
    /// `if f(..) {} else { panic!(); }` on a call that returns `Result`.
    fn prefer_question_mark(&mut self, s: &V2Stmt) {
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = s
        else {
            return;
        };
        let error = |b: &[V2Stmt]| matches!(b, [V2Stmt::ReturnError { panic: true, .. }]);
        let (call, else_form) = match cond {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } if error(then_body) && else_body.is_empty() => (inner.as_ref(), false),
            c if then_body.is_empty() && error(else_body) => (c, true),
            _ => return,
        };
        let src = self.source;
        let (open, name) = match call {
            V2Expr::Call {
                span: open, callee, ..
            } => {
                let Some(name) = self.result_callee(callee) else {
                    return;
                };
                let Some(open) = self.offset(*open) else {
                    return;
                };
                (open, name)
            }
            V2Expr::MethodCall {
                span: dot,
                receiver,
                method,
                ..
            } if is_ident(receiver, "self") => {
                let Some(name) = self.result_callee(&V2Expr::Ident(*dot, method.clone())) else {
                    return;
                };
                let Some(dot_off) = self.offset(*dot) else {
                    return;
                };
                let Some(rel) = src[dot_off..].find('(') else {
                    return;
                };
                (dot_off + rel, format!("self.{name}"))
            }
            _ => return,
        };
        let (Some(start), Some(call_start)) = (self.offset(*span), self.offset(expr_start(call)))
        else {
            return;
        };
        // Not the `if` of an `else if`: `else f()?;` is no statement.
        if !src[start..].starts_with("if") || src[..start].trim_end().ends_with("else") {
            return;
        }
        let Some(call_end) = group_end(src, open) else {
            return;
        };
        let block = |at: usize| {
            let at = skip_ws(src, at);
            src[at..]
                .starts_with('{')
                .then(|| group_end(src, at))
                .flatten()
        };
        let Some(mut end) = block(call_end) else {
            return;
        };
        if else_form {
            let at = skip_ws(src, end);
            if !src[at..].starts_with("else") {
                return;
            }
            let Some(e) = block(at + 4) else {
                return;
            };
            end = e;
        }
        if has_comment(&src[start..end]) {
            return;
        }
        let text = format!("{}?;", &src[call_start..call_end]);
        self.propose(
            PREFER_QUESTION_MARK,
            *span,
            format!("this `if` only returns the error of `{name}`"),
            format!("write `{text}`; `?` returns the error the same way"),
            text.clone(),
            vec![TextEdit {
                start,
                end,
                replacement: text,
            }],
            None,
        );
    }

    /// The name of `callee` and the temp it leaves its value in, when it surely is an
    /// `#[ret(temp = N)] -> Option<T>` tree: of the file set, or a `std::globals` tree the
    /// file imports.
    fn option_callee(&self, callee: &V2Expr) -> Option<(String, u8)> {
        let name = match callee {
            V2Expr::Ident(_, n) => n.clone(),
            V2Expr::Path(_, segs) => segs.join("::"),
            _ => return None,
        };
        if self.symbols.returns.contains_key(&name) {
            let temp = self.symbols.option_temps.get(&name).copied().flatten()?;
            return Some((name, temp));
        }
        let V2Expr::Path(_, segs) = callee else {
            return None;
        };
        let [module, short] = segs.as_slice() else {
            return None;
        };
        if module != "globals" || !self.std_globals {
            return None;
        }
        std_globals()
            .iter()
            .find(|f| &f.name == short)
            .and_then(|f| option_temp(&f.ret))
            .map(|temp| (name, temp))
    }

    /// One past the `}` closing the block whose `{` is at byte `open`, by the lexer's tokens:
    /// comments (nested ones too), strings and `raw` blocks hold no brace that counts.
    fn block_end(&self, open: usize) -> Option<usize> {
        let first = self
            .tokens
            .iter()
            .position(|t| t.kind == TokenKind::LBrace && self.offset(t.span) == Some(open))?;
        let mut depth = 0usize;
        for t in &self.tokens[first..] {
            match t.kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return self.offset(t.span).map(|at| at + 1);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// `prefer_if_let`: `if f(..) { .. temp[N] .. }`, or `if !f(..) { return ..; }` followed
    /// by `.. temp[N] ..`, on an `#[ret(temp = N)] -> Option<T>` call: the code reads the
    /// call's value by its temp, where `if let Some(v) = f(..)` (or
    /// `let Some(v) = f(..) else { .. };`) names it. Only the reads before anything that
    /// may change the temp are renamed; the trial build keeps a rewrite only when it builds
    /// the same bytes.
    fn prefer_if_let(&mut self, list: &[V2Stmt], i: usize) {
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = &list[i]
        else {
            return;
        };
        let (call, negated) = match cond {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => (inner.as_ref(), true),
            c => (c, false),
        };
        let src = self.source;
        let (open, callee_name, temp) = match call {
            V2Expr::Call {
                span: open, callee, ..
            } => {
                let Some((callee_name, temp)) = self.option_callee(callee) else {
                    return;
                };
                let Some(open) = self.offset(*open) else {
                    return;
                };
                (open, callee_name, temp)
            }
            V2Expr::MethodCall {
                span: dot,
                receiver,
                method,
                ..
            } if is_ident(receiver, "self") => {
                let Some((callee_name, temp)) =
                    self.option_callee(&V2Expr::Ident(*dot, method.clone()))
                else {
                    return;
                };
                let Some(dot_off) = self.offset(*dot) else {
                    return;
                };
                let Some(rel) = src[dot_off..].find('(') else {
                    return;
                };
                (dot_off + rel, callee_name, temp)
            }
            _ => return,
        };
        let region: &[V2Stmt] = if negated {
            // `let .. else` takes an `else` block that always leaves, and binds the name
            // for the rest of the list.
            if !else_body.is_empty() || !then_body.last().is_some_and(stmt_leaves) {
                return;
            }
            &list[i + 1..]
        } else {
            then_body
        };
        let reads = value_reads(region, temp);
        if reads.is_empty() {
            return;
        }
        let (Some(start), Some(call_start)) = (self.offset(*span), self.offset(expr_start(call)))
        else {
            return;
        };
        if !src[start..].starts_with("if") || call_start < start + 2 {
            return;
        }
        // `if f(..)`, or `if !f(..)` that is no `else if` (`else let` is no statement).
        let head = &src[start + 2..call_start];
        let head_ok = if negated {
            head.trim() == "!" && !src[..start].trim_end().ends_with("else")
        } else {
            !head.is_empty() && head.trim().is_empty()
        };
        if !head_ok {
            return;
        }
        let Some(call_end) = group_end(src, open) else {
            return;
        };
        let short = callee_name.rsplit("::").next().unwrap_or(&callee_name);
        // `find_companion` -> `companion`; a one-word callee names no value.
        let word = short.rsplit('_').next().unwrap_or(short);
        let base = if word != short && fresh_word(word) {
            word
        } else {
            "value"
        };
        let taken = |n: &str| {
            self.bound.contains(n)
                || self.symbols.user_defined(n)
                || names_anywhere(list, n)
                || declares(list, n)
        };
        let Some(name) = std::iter::once(base.to_owned())
            .chain((2..10).map(|n| format!("{base}_{n}")))
            .find(|n| !taken(n))
        else {
            return;
        };
        let call_text = &src[call_start..call_end];
        let binding = format!("let Some({name}) = ");
        let mut fixes = Vec::new();
        let (suggestion, help) = if negated {
            let at = skip_ws(src, call_end);
            if !src[at..].starts_with('{') {
                return;
            }
            // The block may hold comments: the fixes go around it, not through it.
            let Some(end) = self.block_end(at) else {
                return;
            };
            fixes.push(TextEdit {
                start,
                end: call_start,
                replacement: binding.clone(),
            });
            fixes.push(TextEdit {
                start: call_end,
                end: call_end,
                replacement: " else".to_owned(),
            });
            fixes.push(TextEdit {
                start: end,
                end,
                replacement: ";".to_owned(),
            });
            let text = format!("{binding}{call_text} else {{ .. }};");
            let help = format!("write `{text}`; `{name}` is the value for the rest of the block");
            (text, help)
        } else {
            fixes.push(TextEdit {
                start: call_start,
                end: call_start,
                replacement: binding.clone(),
            });
            let text = format!("if {binding}{call_text} {{");
            let help = format!("write `{text}`; `{name}` is the value in the block");
            (text, help)
        };
        // The reads the rewrite renames, by place: later ones may read another value.
        let places: Vec<String> = reads
            .iter()
            .map(|r| {
                let at = expr_start(r);
                format!("{}:{}", at.line, at.column)
            })
            .collect();
        let help = format!(
            "{help}; rename `temp[{temp}]` to `{name}` at {} only (a later `temp[{temp}]` may \
             hold another value)",
            places.join(", ")
        );
        for r in reads {
            let (Some(a), Some(b)) = (self.offset(expr_start(r)), self.offset(r.span())) else {
                return;
            };
            if !src[b..].starts_with('[') {
                return;
            }
            let Some(e) = group_end(src, b) else {
                return;
            };
            fixes.push(TextEdit {
                start: a,
                end: e,
                replacement: name.clone(),
            });
        }
        self.propose(
            PREFER_IF_LET,
            *span,
            format!(
                "`{callee_name}` returns `Option`, and this code reads its value as `temp[{temp}]`"
            ),
            help,
            suggestion,
            fixes,
            None,
        );
    }

    /// `prefer_method_syntax`: a builtin call statement whose target has a method form:
    /// `play_sound(s, x)` is `x.play_sound(s)`, `refresh(target: 0, mode: m)` is
    /// `self.refresh(m)`.
    fn prefer_method_syntax(&mut self, expr: &V2Expr) {
        let V2Expr::Call {
            span: open,
            callee,
            type_args,
            args,
        } = expr
        else {
            return;
        };
        let V2Expr::Ident(name_at, name) = callee.as_ref() else {
            return;
        };
        if !type_args.is_empty() || self.user_fn(name) {
            return;
        }
        let src = self.source;
        let (Some(start), Some(open)) = (self.offset(*name_at), self.offset(*open)) else {
            return;
        };
        let Some(end) = group_end(src, open) else {
            return;
        };
        let Some(parts) = split_args(src, open + 1, end - 1) else {
            return;
        };
        if parts.len() != args.len() {
            return;
        }
        let ident = |i: usize| match &args[i].value {
            V2Expr::Ident(_, n) => Some(n.clone()),
            _ => None,
        };
        // The receiver, the method, and the argument texts it keeps.
        let (receiver, method, kept): (String, &str, Vec<String>) = match name.as_str() {
            "play_sound" => {
                if args.len() != 2 {
                    return;
                }
                let Some(receiver) = ident(1) else {
                    return;
                };
                (receiver, "play_sound", vec![parts[0].to_owned()])
            }
            "stop_all_sounds" => {
                if args.len() != 1 {
                    return;
                }
                let Some(receiver) = ident(0) else {
                    return;
                };
                (receiver, "stop_all_sounds", Vec::new())
            }
            "refresh" => {
                if args.len() != 2 {
                    return;
                }
                let target = match &args[0].value {
                    V2Expr::Path(_, segs) if segs.len() == 2 && segs[0] == "RefreshTarget" => {
                        match segs[1].as_str() {
                            "Me" => Some(true),
                            "StackObject" => Some(false),
                            _ => return,
                        }
                    }
                    V2Expr::Int(_, 0) => Some(true),
                    V2Expr::Int(_, 1) => Some(false),
                    V2Expr::Ident(..) => None,
                    _ => return,
                };
                let receiver = match target {
                    None => ident(0).unwrap_or_default(),
                    Some(false) => "stack_obj".to_owned(),
                    // `me` of the tree: the object in its own tree, the Sim in a Sim's
                    // body, else (an inline helper runs in its caller's frame) `me`.
                    Some(true) if self.object_me => "self".to_owned(),
                    Some(true) => match self.sims.first() {
                        Some(sim) if self.sim_body => sim.clone(),
                        _ => "me".to_owned(),
                    },
                };
                (receiver, "refresh", vec![parts[1].to_owned()])
            }
            "remove_object" => {
                if args.is_empty() || args.len() > 2 {
                    return;
                }
                let Some(receiver) = ident(0) else {
                    return;
                };
                (
                    receiver,
                    "remove",
                    parts[1..].iter().map(|p| (*p).to_owned()).collect(),
                )
            }
            _ => return,
        };
        let text = format!("{receiver}.{method}({})", kept.join(", "));
        self.propose_method(name, *name_at, start, end, text);
    }

    /// Proposes the 1-arg `std::prelude` convenience verb (`animate(clip)`, `route_to(slot)`,
    /// `snap(slot)`) for zero-option builder chains (`Anim::new(clip).play()`,
    /// `Route::to(slot).run()`, `Snap::to(slot).run()`) when the prelude verb is not shadowed.
    fn prefer_prelude_shorthand(&mut self, expr: &V2Expr) {
        if self.in_template {
            return;
        }
        let V2Expr::MethodCall {
            span: term_span,
            receiver,
            method,
            type_args: term_targs,
            args: term_args,
        } = expr
        else {
            return;
        };
        if !term_targs.is_empty() || !term_args.is_empty() {
            return;
        }
        let V2Expr::Call {
            span: ctor_open,
            callee,
            type_args: ctor_targs,
            args: ctor_args,
        } = receiver.as_ref()
        else {
            return;
        };
        if !ctor_targs.is_empty() || ctor_args.len() != 1 {
            return;
        }
        let V2Expr::Path(noun_span, segs) = callee.as_ref() else {
            return;
        };
        if segs.len() != 2 {
            return;
        }
        let (rule_name, verb) = match (segs[0].as_str(), segs[1].as_str(), method.as_str()) {
            ("Anim", "new", "play") => {
                // `std::prelude::animate(clip: i16)` accepts signed i16 (<= 32767).
                if matches!(ctor_args[0].value, V2Expr::Int(_, v) if v > 32767) {
                    return;
                }
                (PREFER_ANIMATE_SHORTHAND, "animate")
            }
            ("Route", "to", "run") => (PREFER_ROUTE_TO_SHORTHAND, "route_to"),
            ("Snap", "to", "run") => (PREFER_SNAP_SHORTHAND, "snap"),
            _ => return,
        };
        if self.user_fn(verb)
            || self.bound.contains(verb)
            || self.sim_bindings.contains(verb)
            || self.const_names.contains(verb)
        {
            return;
        }
        let src = self.source;
        let (Some(start), Some(ctor_lparen), Some(term_at)) = (
            self.offset(*noun_span),
            self.offset(*ctor_open),
            self.offset(*term_span),
        ) else {
            return;
        };
        let Some(ctor_end) = group_end(src, ctor_lparen) else {
            return;
        };
        // Find the `(` of `.play()` / `.run()` starting at `term_at`.
        let Some(rel_open) = src[term_at..].find('(') else {
            return;
        };
        let Some(end) = group_end(src, term_at + rel_open) else {
            return;
        };
        let arg_text = src[ctor_lparen + 1..ctor_end - 1].trim();
        let replacement = format!("{verb}({arg_text})");
        self.propose(
            rule_name,
            *noun_span,
            format!(
                "`{}::{}({arg_text}).{method}()` can be written as `{replacement}`",
                segs[0], segs[1]
            ),
            format!("write `{replacement}`; `std::prelude::{verb}` builds the same primitive"),
            replacement.clone(),
            vec![TextEdit {
                start,
                end,
                replacement,
            }],
            None,
        );
    }

    /// How this file calls `std::<module>::<name>` by its bare name: `Some(None)` when it is
    /// in scope already, `Some(Some(line))` when `line` brings it in, and `None` when the bare
    /// name may mean something else here (a binding, a constant, an item, a user function or
    /// another import) or the code is a template's member, which other files build.
    fn std_fn_scope(&self, module: &str, name: &str) -> Option<Option<String>> {
        if self.in_template
            || self.bound.contains(name)
            || self.sim_bindings.contains(name)
            || self.const_names.contains(name)
            || self.item_names.contains(name)
            || self
                .own_callables
                .as_ref()
                .is_none_or(|own| own.contains(name))
        {
            return None;
        }
        let mut imported = false;
        for u in self.uses {
            let std_module =
                u.module_path.len() == 2 && u.module_path[0] == "std" && u.module_path[1] == module;
            for item in &u.items {
                let local = item.alias.as_deref().unwrap_or(&item.name);
                if std_module && (item.name == "*" || (item.name == name && local == name)) {
                    imported = true;
                } else if local == name
                    || (item.name == "*" && std_glob_fns(&u.module_path).iter().any(|f| f == name))
                {
                    return None;
                }
            }
        }
        if imported {
            return Some(None);
        }
        if self.user_fn(name) {
            return None;
        }
        Some(Some(format!("use std::{module}::{name};")))
    }

    /// `prefer_std_sim` / `prefer_std_time`: a comparison that a `std::sim` or `std::time`
    /// predicate names (`h.age < 18` is `is_child(h)`, `world.time_of_day == 2` is
    /// `is_night()`), negated or not. The predicates inline to the same compare node, so the
    /// rewrite is proposed like any spelling and kept only where it builds the same bytes.
    fn prefer_std_predicate(&mut self, x: &V2Expr, parent: Option<&V2Expr>) {
        let V2Expr::Binary {
            span: op_at,
            lhs,
            op,
            rhs,
        } = x
        else {
            return;
        };
        let V2Expr::Int(_, value) = rhs.as_ref() else {
            return;
        };
        let (rule_name, module, name, handle, lhs_text) = match lhs.as_ref() {
            V2Expr::Field { base, field, .. } => {
                // `stack_obj.neighbor.age`: the stack object's neighbor record, which the
                // helpers reading only its words take by name.
                let (h, neighbor) = match base.as_ref() {
                    V2Expr::Ident(_, h) => (h, false),
                    V2Expr::Field {
                        base: record,
                        field: n,
                        ..
                    } if n == "neighbor"
                        && matches!(record.as_ref(), V2Expr::Ident(_, s) if s == "stack_obj") =>
                    {
                        let V2Expr::Ident(_, h) = record.as_ref() else {
                            return;
                        };
                        (h, true)
                    }
                    _ => return,
                };
                let name = match (field.as_str(), op, *value) {
                    ("age", V2BinOp::Lt, 18) => "is_child",
                    ("age", V2BinOp::Ge, 18) => "is_adult",
                    ("kind", V2BinOp::Gt, 1) => "is_pet",
                    ("object_type", V2BinOp::Eq, 2) => "is_person",
                    ("visitor_kind", V2BinOp::Gt, 0) => "is_visitor",
                    ("visitor_kind", V2BinOp::Eq, 0) => "is_resident",
                    _ => return,
                };
                // The running Sim or the stack object: a handle the helper binds by name. Any
                // other handle (a loop's, a `let`'s) the helper copies and reads through the
                // cursor, as a foreign field read is built; either way the rewrite is kept only
                // where it builds the same bytes.
                let sim = self.sims.iter().any(|s| s == h)
                    && (h != "me" || !(self.me_bcon || self.bound.contains("me")));
                let stack =
                    h == "stack_obj" && !self.bound.contains(h) && !self.sim_bindings.contains(h);
                let handle = h != "stack_obj"
                    && h != "me"
                    && (self.bound.contains(h) || self.sim_bindings.contains(h));
                if neighbor && !stack {
                    return;
                }
                if !(sim || stack || handle) {
                    return;
                }
                let arg = if neighbor {
                    format!("{h}.neighbor")
                } else {
                    h.clone()
                };
                let lhs_text = format!("{arg}.{field}");
                (PREFER_STD_SIM, "sim", name, arg, lhs_text)
            }
            V2Expr::Index { base, index, .. }
                if is_ident(base, "global") && matches!(index.as_ref(), V2Expr::Int(_, 4)) =>
            {
                let name = match (op, *value) {
                    (V2BinOp::Eq, 0) => "is_day",
                    (V2BinOp::Eq, 1) => "is_dusk",
                    (V2BinOp::Eq, 2) => "is_night",
                    (V2BinOp::Eq, 3) => "is_dawn",
                    _ => return,
                };
                if self.bound.contains("world") || self.sim_bindings.contains("world") {
                    return;
                }
                (
                    PREFER_STD_TIME,
                    "time",
                    name,
                    String::new(),
                    "world.time_of_day".to_owned(),
                )
            }
            _ => return,
        };
        let src = self.source;
        let Some(op_off) = self.offset(*op_at) else {
            return;
        };
        let op_text = match op {
            V2BinOp::Lt => "<",
            V2BinOp::Ge => ">=",
            V2BinOp::Gt => ">",
            _ => "==",
        };
        if !src[op_off..].starts_with(op_text) {
            return;
        }
        // The comparison's own text: `<lhs> <op> <digits>`, the handle not part of a longer
        // path (`a.stack_obj.age`).
        let before = src[..op_off].trim_end_matches([' ', '\t']);
        let Some(start) = before.strip_suffix(lhs_text.as_str()).map(str::len) else {
            return;
        };
        if src[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == ':')
        {
            return;
        }
        let after_op = op_off + op_text.len();
        let digits_at = after_op
            + (src[after_op..].len() - src[after_op..].trim_start_matches([' ', '\t']).len());
        let digits = src[digits_at..]
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(src.len() - digits_at);
        if src[digits_at..digits_at + digits] != value.to_string() {
            return;
        }
        let mut end = digits_at + digits;
        let mut start = start;
        let call = format!("{name}({handle})");
        let mut replacement = call.clone();
        // `!(<comparison>)` reads `!is_child(h)`.
        if let Some(V2Expr::Unary {
            op: V2UnaryOp::Not,
            span: not_at,
            ..
        }) = parent
            && let Some(not_off) = self.offset(*not_at)
            && src[not_off..start]
                .chars()
                .all(|c| matches!(c, '!' | '(' | ' '))
            && src[not_off..start].replace(' ', "") == "!("
            && src[end..].trim_start_matches(' ').starts_with(')')
        {
            end += src[end..].len() - src[end..].trim_start_matches(' ').len() + 1;
            start = not_off;
            replacement = format!("!{call}");
        }
        if src[start..end].contains('\n') {
            return;
        }
        let Some(import) = self.std_fn_scope(module, name) else {
            return;
        };
        let raw = src[start..end].to_owned();
        let help = match &import {
            Some(line) => format!(
                "write `{replacement}` and add `{line}`; `std::{module}::{name}` builds the same compare"
            ),
            None => {
                format!("write `{replacement}`; `std::{module}::{name}` builds the same compare")
            }
        };
        self.propose(
            rule_name,
            *op_at,
            format!("`{raw}` is `{replacement}`"),
            help,
            replacement.clone(),
            vec![TextEdit {
                start,
                end,
                replacement,
            }],
            import,
        );
    }

    /// `prefer_std_rel`: a non-creating relationship read `std::rel` names, on the plain
    /// daily or lifetime column of either direction: `Rel::from_me().try_get(&mut v)` is
    /// `try_daily(&mut v)`, `Rel::to_me().column(RelColumn::Lifetime).try_get(&mut v)` is
    /// `try_lifetime_to_me(&mut v)`. The helper is that one chain, so the rewrite is proposed
    /// like any spelling and kept only where it builds the same bytes. A chain with another
    /// modifier (`.legacy()`, `.neighborhood()`, `.of(..)`) is not one of them.
    fn prefer_std_rel(&mut self, x: &V2Expr) {
        let Some(chain) = crate::v2::lower::extract_builder_chain(x) else {
            return;
        };
        if chain.noun != "Rel"
            || chain.terminal != "try_get"
            || !chain.ctor_args.is_empty()
            || !chain.ctor_type_args.is_empty()
            || !chain.terminal_type_args.is_empty()
        {
            return;
        }
        let to_me = match chain.ctor {
            "from_me" => false,
            "to_me" => true,
            _ => return,
        };
        let lifetime = match chain.modifiers.as_slice() {
            [] => false,
            [("column", [a], [], _)] => match &a.value {
                V2Expr::Int(_, 0) => false,
                V2Expr::Int(_, 1) => true,
                V2Expr::Path(_, segs)
                    if segs.len() == 2 && segs[0] == "RelColumn" && self.std_rel_column =>
                {
                    match segs[1].as_str() {
                        "Daily" => false,
                        "Lifetime" => true,
                        _ => return,
                    }
                }
                _ => return,
            },
            _ => return,
        };
        let [arg] = chain.terminal_args else {
            return;
        };
        if !matches!(arg.value, V2Expr::MutRef { .. }) {
            return;
        }
        let name = match (lifetime, to_me) {
            (false, false) => "try_daily",
            (true, false) => "try_lifetime",
            (false, true) => "try_daily_to_me",
            (true, true) => "try_lifetime_to_me",
        };
        // The chain's own text: from `Rel::` to the `)` closing `try_get(..)`.
        let mut root = x;
        while let V2Expr::MethodCall { receiver, .. } = root {
            root = receiver.as_ref();
        }
        let V2Expr::Call { callee, .. } = root else {
            return;
        };
        let src = self.source;
        let (Some(start), Some(term_off), Some(arg_off)) = (
            self.offset(callee.span()),
            self.offset(chain.terminal_span),
            self.offset(arg.span),
        ) else {
            return;
        };
        if !src[start..].starts_with("Rel::")
            || src[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
            || term_off < start
            || arg_off < term_off
        {
            return;
        }
        let Some(open) = src[term_off..arg_off].rfind('(').map(|k| term_off + k) else {
            return;
        };
        if src[term_off..open].trim_start_matches('.').trim() != "try_get" {
            return;
        }
        let mut depth = 0usize;
        let mut end = None;
        for (k, c) in src[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(open + k + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            return;
        };
        let arg_text = src[open + 1..end - 1]
            .trim()
            .trim_end_matches(',')
            .trim_end();
        if !arg_text.starts_with("&mut") || arg_text.contains('\n') {
            return;
        }
        let Some(import) = self.std_fn_scope("rel", name) else {
            return;
        };
        let raw: String = src[start..end]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let replacement = format!("{name}({arg_text})");
        let help = match &import {
            Some(line) => format!(
                "write `{replacement}` and add `{line}`; `std::rel::{name}` builds the same read"
            ),
            None => format!("write `{replacement}`; `std::rel::{name}` builds the same read"),
        };
        // Secondary: a nicer spelling of a read that is already typed, so its builds never
        // crowd another rule's finding out of the file's trial budget.
        self.secondary = true;
        self.propose(
            PREFER_STD_REL,
            callee.span(),
            format!("`{raw}` is `{replacement}`"),
            help,
            replacement.clone(),
            vec![TextEdit {
                start,
                end,
                replacement,
            }],
            import,
        );
        self.secondary = false;
    }

    /// `direct_temp_access` and `raw_stack_obj`: a `temp[N]` (or bare `temp`) or `stack_obj`
    /// named outside `raw { }`. Reported at the place itself, a write (an assignment's target,
    /// a `&mut` argument) told from a read. A `raw { }` block is a statement the walk never
    /// enters, and a `std` helper's body is inlined by lowering, never linted where it is
    /// called, so neither reports. A binding named `temp` (a `let`, a parameter) hides the
    /// bare register name, but not `temp[N]`, which lowering always reads as the register.
    fn purity_access(&mut self, x: &V2Expr, parent: Option<&V2Expr>) {
        let V2Expr::Ident(span, name) = x else {
            return;
        };
        let (rule_name, place_at, place, place_addr) = match name.as_str() {
            // `temp[N]` is the register whatever the body binds (lowering reads an indexed
            // `temp` as one); a bare `temp` is the register only where nothing binds the name.
            "temp" => match parent {
                Some(p @ V2Expr::Index { base, index, .. }) if std::ptr::eq(base.as_ref(), x) => {
                    let place = match index.as_ref() {
                        V2Expr::Int(_, n) => format!("temp[{n}]"),
                        _ => "temp[..]".to_owned(),
                    };
                    (DIRECT_TEMP_ACCESS, *span, place, addr(p))
                }
                _ if self.bound.contains("temp") || self.sim_bindings.contains("temp") => return,
                _ => (DIRECT_TEMP_ACCESS, *span, "temp".to_owned(), addr(x)),
            },
            "stack_obj" => (RAW_STACK_OBJ, *span, "stack_obj".to_owned(), addr(x)),
            _ => return,
        };
        let write = self.written.contains(&place_addr);
        let (message, help) = if rule_name == DIRECT_TEMP_ACCESS {
            (
                format!(
                    "`{place}` {} directly",
                    if write { "written" } else { "read" }
                ),
                "hold the value in a typed `let` local, pass it through a `&mut` out-parameter, or keep the access in a `raw { }` block where the tree must name the temp".to_owned(),
            )
        } else {
            (
                format!(
                    "the `stack_obj` cursor {} directly",
                    if write { "written" } else { "read" }
                ),
                "name the object with a typed handle (`let h: Object = ..;`, `if let Some(h) = ..`, `for h in ..`) or a `std` helper, or keep the cursor move in a `raw { }` block".to_owned(),
            )
        };
        self.emit(rule_name, place_at, message, Some(help), None, None);
    }

    /// `prefer_std_rng`, offered to behavioral lifts only: a draw into a plain local whose
    /// value only the next statement's `if` test reads (`random(&mut r, 3)?; if r == 0 {`) is
    /// `if one_in(3) {` (`coin_flip()` for a range of 2, `chance_percent(p)` for `r < p` on a
    /// range of 100; `!(..)`, `r != 0` and `r >= p` as the negations). The helper draws into a
    /// local of its own and the `?` goes (a draw never fails: it returns true or faults), so
    /// the rewrite builds other bytes. The local is declared once (`let r: i16;`), and nothing
    /// else in the body reads it (every other place that names it writes it), so the drawn
    /// value is dead after the test on every path. A local named nowhere else loses its `let`
    /// too, but a `#[slot(N)]` one keeps its frame word and is rewritten only where the body
    /// names it elsewhere. A body with a `raw { }` block or a `local[N]` is skipped. A draw into
    /// a temp (`temp[0]` to `temp[7]`) is a candidate where the statements after the test in
    /// its own block write the temp before any reads it (or none names it); enclosing blocks,
    /// loop back edges, callers, callees and primitives are the checker's to prove. The lift
    /// keeps the rewrite only where its equivalence check proves the tree unchanged.
    fn prefer_std_rng(&mut self, list: &[V2Stmt], i: usize) {
        if self.unbuilt
            || self.in_template
            || self.draw_opaque
            || self.user_fn("random")
            || self.bound.contains("random")
        {
            return;
        }
        let V2Stmt::Expr {
            span: draw_at,
            expr,
        } = &list[i]
        else {
            return;
        };
        let call = match expr {
            V2Expr::Try { inner, .. } => inner.as_ref(),
            e => e,
        };
        let V2Expr::Call {
            callee,
            type_args,
            args,
            ..
        } = call
        else {
            return;
        };
        if !is_ident(callee, "random") || !type_args.is_empty() || args.len() != 2 {
            return;
        }
        let V2Expr::MutRef { inner: cell, .. } = &args[0].value else {
            return;
        };
        let range = match &args[1].value {
            V2Expr::Int(_, n) if *n > 0 => n.to_string(),
            V2Expr::Path(_, segs) => segs.join("::"),
            _ => return,
        };
        let Some(V2Stmt::If {
            span: if_at,
            cond: if_cond,
            then_body,
            else_body,
        }) = list.get(i + 1)
        else {
            return;
        };
        if if_at.line != draw_at.line + 1 {
            return;
        }
        // A plain local, declared once (`let c: i16;`) and not pinned to a frame word, or a
        // temp (`temp[0]` to `temp[7]`).
        let (cell_text, local) = match cell.as_ref() {
            V2Expr::Ident(_, cell_text) => {
                let decl_line = match self
                    .draw_sites
                    .get(&format!("let {cell_text}"))
                    .map(Vec::as_slice)
                {
                    Some([(line, _, true)]) => *line,
                    _ => return,
                };
                if self.sims.contains(cell_text) || self.sim_bindings.contains(cell_text) {
                    return;
                }
                let pinned = self.draw_sites.contains_key(&format!("slot {cell_text}"));
                let Some(sites) = self.draw_sites.get(cell_text) else {
                    return;
                };
                // The test reads the cell once, and nothing else in the body reads it: every
                // other place that names it writes it (`c = ..`), so the drawn value is dead
                // after the test on every path, around any loop, and no `local[N]` names its
                // frame word.
                let on = |line: usize| sites.iter().filter(move |(l, _, _)| *l == line);
                if on(draw_at.line).count() != 1
                    || on(if_at.line).count() != 1
                    || self.draw_sites.contains_key("local")
                    || sites
                        .iter()
                        .any(|(l, _, write)| *l != draw_at.line && *l != if_at.line && !write)
                {
                    return;
                }
                // A local named nowhere else goes with its `let`; a `#[slot(N)]` one keeps its
                // frame word, so it is rewritten only where the body still names it elsewhere.
                let local = match (sites.len() == 2, pinned) {
                    (true, true) => return,
                    (true, false) => Some(decl_line),
                    (false, _) => None,
                };
                (cell_text.clone(), local)
            }
            // A temp is other state than a local: a caller, a callee or a primitive may read
            // it, so no reading of the body shows the drawn value dead. The behavioral checker
            // does, where it is: it compares only the temps each primitive may read and the
            // tree's callers read after it returns (`live_out_temps`), and every temp at a
            // fault. Here the shape only has to leave the value unread by the code in view: the
            // test is its one read on the line, and up to the next statement that overwrites
            // the temp whole, nothing after the draw names it but writes.
            V2Expr::Index { base, index, .. }
                if is_ident(base, "temp") && !self.bound.contains("temp") =>
            {
                let V2Expr::Int(_, k) = index.as_ref() else {
                    return;
                };
                if !(0..8).contains(k) {
                    return;
                }
                let k = *k as u8;
                if temp_mentions(if_cond, k) != 1
                    || then_body
                        .iter()
                        .chain(else_body)
                        .any(|s| stmt_names_temp(s, k))
                    || !temp_unread_until_written(&list[i + 2..], k)
                {
                    return;
                }
                (format!("temp[{k}]"), None)
            }
            _ => return,
        };
        let cell_text = &cell_text;
        let line_of = |n: usize| -> Option<(usize, &str)> {
            let start = *self.line_starts.get(n.checked_sub(1)?)?;
            let text = *self.lines.get(n - 1)?;
            text.is_ascii().then_some((start, text))
        };
        let (Some((draw_start, draw_line)), Some((if_start, if_line))) =
            (line_of(draw_at.line), line_of(if_at.line))
        else {
            return;
        };
        let draw_stmt = draw_line.trim();
        let call_text = format!("random(&mut {cell_text}, {range})");
        if draw_stmt != format!("{call_text}?;") && draw_stmt != format!("{call_text};") {
            return;
        }
        let indent = if_line.len() - if_line.trim_start().len();
        let Some(cond) = if_line
            .trim()
            .strip_prefix("if ")
            .and_then(|c| c.strip_suffix(" {"))
        else {
            return;
        };
        let (mut negated, bare) = match cond.strip_prefix("!(").and_then(|c| c.strip_suffix(')')) {
            Some(inner) => (true, inner),
            None => (false, cond),
        };
        // `t != 0` and `t >= p` are the negations, as a behavioral lift may flip them.
        let flipped = [(" != ", " == "), (" >= ", " < ")]
            .iter()
            .find_map(|(from, to)| {
                bare.strip_prefix(cell_text.as_str())
                    .and_then(|r| r.strip_prefix(from))
                    .map(|r| format!("{cell_text}{to}{r}"))
            });
        let bare = match flipped {
            Some(b) => {
                negated = !negated;
                b
            }
            None => bare.to_owned(),
        };
        let (module, name, helper) = if bare == format!("{cell_text} == 0") {
            if range == "2" {
                ("rng", "coin_flip", "coin_flip()".to_owned())
            } else {
                ("rng", "one_in", format!("one_in({range})"))
            }
        } else if let Some(p) = bare.strip_prefix(&format!("{cell_text} < "))
            && range == "100"
            && !p.is_empty()
            && !p.contains(cell_text.as_str())
            // A literal, a plain name or a state (`40`, `odds`, `self.odds`): the helper reads
            // it before the draw, so it must be a read that cannot fault or draw.
            && {
                let name = |t: &str| {
                    t.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                };
                p.parse::<i16>().is_ok()
                    || name(p)
                    || p.strip_prefix("self.").is_some_and(name)
            }
        {
            ("math", "chance_percent", format!("chance_percent({p})"))
        } else {
            return;
        };
        if self.bound.contains(name) || self.sim_bindings.contains(name) {
            return;
        }
        let Some(import) = self.std_fn_scope(module, name) else {
            return;
        };
        let replacement = if negated {
            format!("!{helper}")
        } else {
            helper
        };
        let cond_start = if_start + indent + "if ".len();
        let mut edits = vec![
            TextEdit {
                start: draw_start,
                end: draw_start + draw_line.len() + 1,
                replacement: String::new(),
            },
            TextEdit {
                start: cond_start,
                end: cond_start + cond.len(),
                replacement: replacement.clone(),
            },
        ];
        if let Some(n) = local {
            let Some((decl_start, decl_line)) = line_of(n) else {
                return;
            };
            let decl = decl_line.trim();
            if decl != format!("let {cell_text}: i16;")
                && decl != format!("let mut {cell_text}: i16;")
            {
                return;
            }
            edits.insert(
                0,
                TextEdit {
                    start: decl_start,
                    end: decl_start + decl_line.len() + 1,
                    replacement: String::new(),
                },
            );
        }
        if edits.iter().any(|e| {
            self.source
                .get(e.start..e.end)
                .is_none_or(|t| has_comment(t) || (e.replacement.is_empty() && !t.ends_with('\n')))
        }) {
            return;
        }
        let what = format!("`{call_text}` then `if {cond}`");
        self.behavioral.push(LintDiagnostic {
            rule: PREFER_STD_RNG,
            severity: Severity::Warning,
            file: self.file.to_owned(),
            line: draw_at.line,
            column: draw_at.column,
            message: format!("{what} is `if {replacement}`"),
            help: Some(format!(
                "write `if {replacement}`; `std::{module}::{name}` draws into a local of its own"
            )),
            suggestion: Some(replacement),
            note: None,
            fix: Some(LintFix {
                edits,
                imports: import.into_iter().collect(),
                // Other bytes, and a candidate only: frame words read through a helper the
                // body calls, and the like, are left to the proof the lift runs on it.
                applicability: Applicability::MaybeIncorrect,
            }),
        });
    }

    fn propose_method(&mut self, name: &str, at: Span, start: usize, end: usize, text: String) {
        self.propose(
            PREFER_METHOD_SYNTAX,
            at,
            format!("`{name}(..)` has a method form on its target"),
            format!("write `{text}`; it builds the same primitive"),
            text.clone(),
            vec![TextEdit {
                start,
                end,
                replacement: text,
            }],
            None,
        );
    }
}

/// Whether a `break` or `continue` in `list` leaves it: an unlabelled one outside every loop
/// nested in `list`, or one naming a label `list` does not declare. Jumps in a `defer` or
/// `animate` body stay in it (#532). Syntactic: a dead jump counts.
fn jumps_out(list: &[V2Stmt]) -> bool {
    fn walk(list: &[V2Stmt], loops: usize, labels: &mut Vec<String>) -> bool {
        list.iter().any(|s| match s {
            V2Stmt::Break { label, .. } | V2Stmt::Continue { label, .. } => match label {
                None => loops == 0,
                Some(l) => !labels.contains(l),
            },
            V2Stmt::Defer { .. } => false,
            V2Stmt::Expr { expr, .. } | V2Stmt::Let { init: expr, .. }
                if !crate::v2::specialize::closure_bodies(expr).is_empty() =>
            {
                false
            }
            _ => {
                let (is_loop, label) = match s {
                    V2Stmt::While { label, .. } | V2Stmt::ForEach { label, .. } => {
                        (true, label.as_deref())
                    }
                    V2Stmt::Block { label, .. } => (false, Some(label.as_str())),
                    _ => (false, None),
                };
                if let Some(l) = label {
                    labels.push(l.to_owned());
                }
                // A loop's own jumps stay in it; a `for` loop's `else` block is in its
                // list too, and #532 refuses any jump there.
                let inner = loops + usize::from(is_loop);
                let out = nested_lists(s).into_iter().any(|b| walk(b, inner, labels));
                if label.is_some() {
                    labels.pop();
                }
                out
            }
        })
    }
    walk(list, 0, &mut Vec::new())
}

/// Whether lowering keeps a Sim tree's `self` in a saved entry object (`__self_obj`), so that
/// `self` does not follow `stack_obj`: the body moves the cursor on purpose. A superset of
/// lowering's `ExplicitStackOps` builtins, found anywhere in the body (helpers are not
/// followed); taking more bodies only hides `stack_obj_clobber_after_self` findings.
fn keeps_entry_object(body: &[V2Stmt]) -> bool {
    let mut found = false;
    walk_stmts(body, &mut |s| {
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                found |= match x {
                    V2Expr::Call { callee, .. } => ["find_best_object", "make_new_character"]
                        .iter()
                        .any(|n| is_ident(callee, n)),
                    V2Expr::MethodCall { .. } => crate::v2::lower::extract_builder_chain(x)
                        .is_some_and(|c| {
                            (c.noun == "SetToNext" && c.terminal == "step")
                                || (c.noun == "CreateObject" && c.terminal == "spawn_into_stack")
                        }),
                    V2Expr::MutRef { inner, .. } => is_ident(inner, "stack_obj"),
                    _ => false,
                };
            });
        }
    });
    found
}

/// The one value every exit of a `-> bool` body returns: `Some(true)` when each is `return
/// true;`, `Some(false)` when each is `return false;`. `None` when an exit could return
/// otherwise: a non-literal `return`, `panic!()`, a `?`, a `raw { }` block (whose `.air` may
/// leave by any edge), or an expression block or closure (whose `return` this walk does not
/// follow).
pub(crate) fn const_bool_exits(body: &[V2Stmt]) -> Option<bool> {
    let mut seen: Option<bool> = None;
    let mut ok = true;
    walk_stmts(body, &mut |s| match s {
        V2Stmt::Return {
            value: Some(V2Expr::Bool(_, b)),
            ..
        } => {
            ok &= seen.is_none_or(|v| v == *b);
            seen = Some(*b);
        }
        V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } | V2Stmt::RawAir { .. } => ok = false,
        _ => {}
    });
    if !ok
        || any_expr(body, &mut |x| {
            matches!(
                x,
                V2Expr::Try { .. } | V2Expr::Block { .. } | V2Expr::Closure { .. }
            )
        })
    {
        return None;
    }
    seen
}

/// A private `#[bhav] fn` tree that returns `true` on every exit ([`const_bool_exits`]),
/// with the edits that make it a void `fn`.
#[derive(Debug, Clone)]
pub(crate) struct VoidHelperCandidate {
    /// Its pinned tree ID.
    pub(crate) id: u16,
    /// Its own edits (no `-> bool`; `return true;` is `return;`, or goes where it ends the
    /// body) and its calls' (`f(..)?;` and `let _ = f(..);` are `f(..);`).
    pub(crate) edits: Vec<TextEdit>,
    /// The byte offset of each call's name, so the lift finds the calling trees.
    pub(crate) calls: Vec<usize>,
    /// How many of the calls are `f(..)?;`: dropping a `?` changes the caller's bytes.
    pub(crate) tries: usize,
}

/// The [`VoidHelperCandidate`]s of `source`: each `-> bool` `#[bhav(id = N)]` fn of an object
/// whose every exit is `return true;` and whose name appears only as the callee of a call
/// statement (`f(..);`, `f(..)?;` or `let _ = f(..);`, each also as `self.f(..)`), never in a `raw { }` block (by name or
/// ID) and never with `no_trailing_return` or `empty`. Whether something outside the source
/// runs the tree (an interaction, a callback, a name table) is the lift's to rule out.
pub(crate) fn void_helper_candidates(source: &str) -> Vec<VoidHelperCandidate> {
    let (Ok(ast), Ok(toks)) = (parse_v2_file(source), tokenize(source)) else {
        return Vec::new();
    };
    let starts: Vec<usize> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let off = |at: Span| -> Option<usize> {
        let o = starts.get(at.line.checked_sub(1)?)? + at.column.checked_sub(1)?;
        source.is_char_boundary(o).then_some(o)
    };
    // Lines holding a non-ASCII character: their columns may not be byte offsets.
    if !source.is_ascii() {
        return Vec::new();
    }
    let raw: Vec<&str> = toks
        .iter()
        .filter_map(|t| match &t.kind {
            TokenKind::RawBlock(code) => Some(code.as_str()),
            _ => None,
        })
        .collect();
    let in_raw = |word: &str| {
        raw.iter().any(|code| {
            code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .any(|w| w == word)
        })
    };
    let close_of = |open: usize| -> Option<usize> {
        let mut depth = 0i32;
        for (k, t) in toks.iter().enumerate().skip(open) {
            match t.kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                TokenKind::Eof => return None,
                _ => {}
            }
        }
        None
    };
    let is_kw = |k: usize, w: &str| matches!(toks.get(k).map(|t| &t.kind), Some(TokenKind::Ident(x)) if x == w);
    let stmt_start = |k: usize| {
        k.checked_sub(1).is_some_and(|p| {
            matches!(
                toks[p].kind,
                TokenKind::Semicolon | TokenKind::LBrace | TokenKind::RBrace
            )
        })
    };
    let mut out = Vec::new();
    for item in &ast.items {
        let V2Item::Object(o) = item else {
            continue;
        };
        for m in &o.members {
            let ObjectMember::Tree(t) = m else {
                continue;
            };
            let Some(id) = t.pinned_id else {
                continue;
            };
            if !matches!(t.ret, ReturnAbi::Bool)
                || t.frame
                    .as_ref()
                    .is_some_and(|f| f.no_trailing_return || f.empty)
                || const_bool_exits(&t.body) != Some(true)
                || in_raw(&t.ident)
                || in_raw(&id.to_string())
            {
                continue;
            }
            let mut edits = Vec::new();
            let mut calls = Vec::new();
            let mut tries = 0;
            let mut decl = None;
            let mut ok = true;
            for (k, tok) in toks.iter().enumerate() {
                if !matches!(&tok.kind, TokenKind::Ident(n) if *n == t.ident) {
                    continue;
                }
                if is_kw(k.wrapping_sub(1), "fn") {
                    if decl.replace(k).is_some() {
                        ok = false;
                    }
                    continue;
                }
                let Some(close) = (toks.get(k + 1).map(|t| &t.kind) == Some(&TokenKind::LParen))
                    .then(|| close_of(k + 1))
                    .flatten()
                else {
                    ok = false;
                    break;
                };
                let next = toks.get(close + 1).map(|t| &t.kind);
                // The call's first token: `self` in `self.f(..)`, else the name. Another
                // receiver (`stack_obj.f(..)`) or a path is not a plain call.
                let head = match k.checked_sub(1).map(|p| &toks[p].kind) {
                    Some(TokenKind::Dot) if k >= 2 && is_kw(k - 2, "self") => k - 2,
                    Some(TokenKind::Dot | TokenKind::ColonColon) => {
                        ok = false;
                        break;
                    }
                    _ => k,
                };
                let (Some(at), Some(head_at)) = (off(tok.span), off(toks[head].span)) else {
                    ok = false;
                    break;
                };
                if stmt_start(head) && next == Some(&TokenKind::Semicolon) {
                    // `f(..);`
                } else if stmt_start(head)
                    && next == Some(&TokenKind::Question)
                    && toks.get(close + 2).map(|t| &t.kind) == Some(&TokenKind::Semicolon)
                {
                    let Some(q) = off(toks[close + 1].span) else {
                        ok = false;
                        break;
                    };
                    tries += 1;
                    edits.push(TextEdit {
                        start: q,
                        end: q + 1,
                        replacement: String::new(),
                    });
                } else if head >= 3
                    && is_kw(head - 3, "let")
                    && is_kw(head - 2, "_")
                    && toks[head - 1].kind == TokenKind::Assign
                    && stmt_start(head - 3)
                    && next == Some(&TokenKind::Semicolon)
                {
                    let Some(l) = off(toks[head - 3].span) else {
                        ok = false;
                        break;
                    };
                    edits.push(TextEdit {
                        start: l,
                        end: head_at,
                        replacement: String::new(),
                    });
                } else {
                    ok = false;
                    break;
                }
                calls.push(at);
            }
            let Some(decl) = decl.filter(|_| ok) else {
                continue;
            };
            // `fn name(..) -> bool {`: the `-> bool` goes.
            let Some(close) = close_of(decl + 1) else {
                continue;
            };
            if toks.get(close + 1).map(|t| &t.kind) != Some(&TokenKind::Arrow)
                || !is_kw(close + 2, "bool")
                || toks.get(close + 3).map(|t| &t.kind) != Some(&TokenKind::LBrace)
            {
                continue;
            }
            let (Some(paren), Some(ty)) = (off(toks[close].span), off(toks[close + 2].span)) else {
                continue;
            };
            edits.push(TextEdit {
                start: paren + 1,
                end: ty + "bool".len(),
                replacement: String::new(),
            });
            // Each `return true;`: the last statement goes, the others are `return;`.
            let last = match t.body.last() {
                Some(V2Stmt::Return { span, .. }) => Some(*span),
                _ => None,
            };
            let mut returns_ok = true;
            walk_stmts(&t.body, &mut |s| {
                let V2Stmt::Return { span, .. } = s else {
                    return;
                };
                let k = toks
                    .partition_point(|x| (x.span.line, x.span.column) < (span.line, span.column));
                let (Some(r), Some(v), Some(semi)) = (
                    toks.get(k)
                        .filter(|x| x.span == *span)
                        .and_then(|x| off(x.span)),
                    toks.get(k + 1)
                        .filter(|x| matches!(&x.kind, TokenKind::Ident(w) if w == "true"))
                        .and_then(|x| off(x.span)),
                    toks.get(k + 2)
                        .filter(|x| x.kind == TokenKind::Semicolon)
                        .and_then(|x| off(x.span)),
                ) else {
                    returns_ok = false;
                    return;
                };
                if Some(*span) == last
                    && let Some(prev) = k
                        .checked_sub(1)
                        .filter(|&p| {
                            matches!(
                                toks[p].kind,
                                TokenKind::Semicolon | TokenKind::LBrace | TokenKind::RBrace
                            )
                        })
                        .and_then(|p| off(toks[p].span))
                {
                    edits.push(TextEdit {
                        start: prev + 1,
                        end: semi + 1,
                        replacement: String::new(),
                    });
                } else {
                    edits.push(TextEdit {
                        start: r + "return".len(),
                        end: v + "true".len(),
                        replacement: String::new(),
                    });
                }
            });
            if !returns_ok {
                continue;
            }
            out.push(VoidHelperCandidate {
                id,
                edits,
                calls,
                tries,
            });
        }
    }
    out
}

/// The span of the `if` ending `body`, unless `frame` adds no return of its own.
fn tail_if(body: &[V2Stmt], frame: Option<&TreeFrame>) -> Option<Span> {
    if frame.is_some_and(|f| f.no_trailing_return || f.empty) {
        return None;
    }
    match body.last() {
        Some(V2Stmt::If { span, .. }) => Some(*span),
        _ => None,
    }
}

/// Whether an `if` condition is pure for `if_same_then_else`'s collapse: dropping its test
/// changes nothing but the test. Literals, names, the object's own cells, flag tests
/// (`.contains(..)`, whose flag may be a path), comparisons, logic and the arithmetic that cannot trap (no `/` or
/// `%`). No call, no `?`, no block, and no read that may trap or fault: not a path (an
/// `extern bcon` entry), not another object's cell (`stack_obj.attr[0]` with no stack
/// object), and not a `self` field where `self` is the stack object (a tree a Sim runs,
/// `object_tree` false). Cells read: `self.<field>` in an object's own tree, `my.attr[..]`,
/// and `temp`, `local` and `param` words.
fn if_cond_is_pure(e: &V2Expr, object_tree: bool) -> bool {
    let pure = |e: &V2Expr| if_cond_is_pure(e, object_tree);
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Ident(..) => true,
        // `self.in_use` is data word 25, the lockout word: reading it wakes the object.
        V2Expr::Field { base, field, .. } => {
            object_tree && is_ident(base, "self") && field != "in_use"
        }
        // Not `my.attr[i]`: `my` may name a Sim, and a read past the attributes the running
        // object or Sim has faults.
        V2Expr::Index { base, index, .. } => {
            ["temp", "local", "param"].iter().any(|w| is_ident(base, w)) && pure(index)
        }
        V2Expr::Unary { inner, .. } => pure(inner),
        V2Expr::Binary { op, lhs, rhs, .. } => {
            !matches!(op, V2BinOp::Div | V2BinOp::Mod) && pure(lhs) && pure(rhs)
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            // A flag argument names its constant by path.
            method == "contains"
                && pure(receiver)
                && args
                    .iter()
                    .all(|a| matches!(a.value, V2Expr::Path(..)) || pure(&a.value))
        }
        _ => false,
    }
}

/// Whether a `separate_let_init` fold of `value` into its declaration would read a name it
/// must not: any of `names` (its own, or one the fold declares after it), anywhere in it
/// (closures and diverging blocks too), or raw `local[..]` when `pinned` (a `#[slot]` local
/// in the run, whose word a raw read may name).
fn let_init_value_reads(value: &V2Expr, names: &[&str], pinned: bool) -> bool {
    let mut reads = false;
    walk_expr(value, &mut |e| match e {
        V2Expr::Ident(_, id) if names.contains(&id.as_str()) => reads = true,
        V2Expr::Index { base, .. } if pinned && is_ident(base, "local") => reads = true,
        V2Expr::Block { body, .. } | V2Expr::Closure { body, .. }
            if names.iter().any(|n| names_anywhere(body, n)) =>
        {
            reads = true;
        }
        _ => {}
    });
    reads
}

/// Whether folding `let [mut] x: T; x = value;` into `let [mut] x: T = value;` is guaranteed to
/// produce byte-for-byte identical compiled IFFs (no temp local allocated before `x`, and no
/// `lower_let`-only direct-destination fast path such as `if`/`match`/inlined calls).
///
/// Arithmetic lowers in place into a fresh `let`, but into an assigned local only when no step
/// can trap or fault partway (`can_lower_arith_in_place`), else through a scratch local. So
/// arithmetic counts only when no step can: no `/` or `%` but by a nonzero literal, no
/// `as i16` (whose staging differs), and operands that are literals, names or, where `self`
/// is the object itself (`object_tree`), `self` fields. Not a `bcon` entry, which may trap,
/// nor another object's cell (a `self` field in a tree a Sim runs is the stack object's),
/// whose read may fault.
fn separate_let_init_same_bytes(ty: &V2Type, value: &V2Expr, object_tree: bool) -> bool {
    let is_safe_operand = |e: &V2Expr| match e {
        V2Expr::Int(..) | V2Expr::Ident(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        V2Expr::Field { base, .. } => object_tree && is_ident(base, "self"),
        _ => false,
    };
    fn is_simple_atom(e: &V2Expr) -> bool {
        match e {
            V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Ident(..) | V2Expr::Path(..) => true,
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } => matches!(inner.as_ref(), V2Expr::Int(..)),
            V2Expr::Unary {
                op: V2UnaryOp::AsI16,
                inner,
                ..
            } => is_simple_atom(inner),
            V2Expr::Field { base, .. } => is_simple_atom(base),
            V2Expr::Index { base, index, .. } => is_simple_atom(base) && is_simple_atom(index),
            _ => false,
        }
    }
    fn is_simple_arith(e: &V2Expr, is_safe_operand: &dyn Fn(&V2Expr) -> bool) -> bool {
        match e {
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } => is_safe_operand(inner),
            V2Expr::Binary {
                op:
                    V2BinOp::Add
                    | V2BinOp::Sub
                    | V2BinOp::Mul
                    | V2BinOp::BitAnd
                    | V2BinOp::BitOr
                    | V2BinOp::BitXor,
                lhs,
                rhs,
                ..
            } => {
                (is_safe_operand(lhs) || is_simple_arith(lhs, is_safe_operand))
                    && is_safe_operand(rhs)
            }
            V2Expr::Binary {
                op: V2BinOp::Div | V2BinOp::Mod,
                lhs,
                rhs,
                ..
            } => {
                (is_safe_operand(lhs) || is_simple_arith(lhs, is_safe_operand))
                    && matches!(rhs.as_ref(), V2Expr::Int(_, v) if *v != 0)
            }
            _ => false,
        }
    }
    if matches!(ty, V2Type::Bool) {
        return matches!(value, V2Expr::Bool(..) | V2Expr::Ident(..));
    }
    if is_simple_atom(value) || is_simple_arith(value, &is_safe_operand) {
        return true;
    }
    if let V2Expr::Call { callee, args, .. } = value
        && matches!(callee.as_ref(), V2Expr::Ident(_, f) if f == "job_data")
        && args.iter().all(|a| is_simple_atom(&a.value))
    {
        return true;
    }
    false
}

/// Evaluates a pure boolean literal expression (`true`, `false`, `!`, short-circuit `&&`/`||`).
fn pure_const_bool_lit(expr: &V2Expr) -> Option<bool> {
    match expr {
        V2Expr::Bool(_, b) => Some(*b),
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => pure_const_bool_lit(inner).map(|b| !b),
        V2Expr::Binary {
            op: V2BinOp::And,
            lhs,
            rhs,
            ..
        } => match pure_const_bool_lit(lhs) {
            Some(false) => Some(false),
            Some(true) => pure_const_bool_lit(rhs),
            None => None,
        },
        V2Expr::Binary {
            op: V2BinOp::Or,
            lhs,
            rhs,
            ..
        } => match pure_const_bool_lit(lhs) {
            Some(true) => Some(true),
            Some(false) => pure_const_bool_lit(rhs),
            None => None,
        },
        _ => None,
    }
}

/// Inspects a `raw { ... }` block using the `.air` parser and returns:
/// `(defined_labels, external_target_labels, has_unresolved_jump)`.
/// Handles `@label`, bare `label:` / `-> true: label`, `raw(N)`, and numeric node targets;
/// falls back conservatively to `has_unresolved_jump = true` if parsing fails on raw code that
/// contains `->` or `goto`.
fn analyze_raw_air_jumps(code: &str) -> (Vec<String>, Vec<String>, bool) {
    use crate::ast::{Item as AirItem, Stmt as AirStmt, Target as AirTarget};

    let wrapped = format!("tree 4096 \"__raw_init_check\" {{\n{code}\n}}\n");
    let Ok(module) = crate::parser::parse_module(&wrapped) else {
        let clean = air_code_only(code);
        let conservative = clean.contains("->") || clean.contains("goto");
        return (Vec::new(), Vec::new(), conservative);
    };
    let Some(AirItem::Tree(tree)) = module.items.first() else {
        return (Vec::new(), Vec::new(), false);
    };
    let mut defined: BTreeSet<String> = BTreeSet::new();
    let mut refs: Vec<String> = Vec::new();
    let mut has_unresolved = false;

    fn visit_target(t: &AirTarget, refs: &mut Vec<String>, has_unresolved: &mut bool) {
        match t {
            AirTarget::Label(lbl) => refs.push(lbl.clone()),
            AirTarget::Node(_) | AirTarget::Raw(_) => *has_unresolved = true,
            AirTarget::ReturnTrue | AirTarget::ReturnFalse | AirTarget::Error => {}
        }
    }

    fn walk_air(
        stmts: &[AirStmt],
        defined: &mut BTreeSet<String>,
        refs: &mut Vec<String>,
        has_unresolved: &mut bool,
    ) {
        for s in stmts {
            match s {
                AirStmt::Label { name, .. } => {
                    defined.insert(name.clone());
                }
                AirStmt::RawOp { branches, .. } => {
                    visit_target(&branches.on_true, refs, has_unresolved);
                    visit_target(&branches.on_false, refs, has_unresolved);
                }
                AirStmt::Primitive {
                    branches: Some(branches),
                    ..
                }
                | AirStmt::Call {
                    branches: Some(branches),
                    ..
                } => {
                    visit_target(&branches.on_true, refs, has_unresolved);
                    visit_target(&branches.on_false, refs, has_unresolved);
                }
                AirStmt::Return { target, .. } => {
                    visit_target(target, refs, has_unresolved);
                }
                AirStmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    walk_air(then_body, defined, refs, has_unresolved);
                    walk_air(else_body, defined, refs, has_unresolved);
                }
                AirStmt::While { body, .. }
                | AirStmt::Loop { body, .. }
                | AirStmt::Block { body, .. } => {
                    walk_air(body, defined, refs, has_unresolved);
                }
                _ => {}
            }
        }
    }

    walk_air(&tree.body, &mut defined, &mut refs, &mut has_unresolved);
    let external: Vec<String> = refs.into_iter().filter(|l| !defined.contains(l)).collect();
    (defined.into_iter().collect(), external, has_unresolved)
}

/// The first read of `name` that is not definitely preceded by an initialization on all
/// control-flow paths (`None` when every reachable read follows a definite assignment or pure-out
/// builtin write).
/// `raw_edges`: the body has a raw `->` edge, which may land past a statement that leaves.
pub(crate) fn first_unassigned_read(
    list: &[V2Stmt],
    name: &str,
    user: &dyn Fn(&str) -> bool,
    raw_edges: bool,
    enums: &BTreeMap<String, Option<Vec<String>>>,
) -> Option<Span> {
    #[derive(Clone, Copy)]
    enum Event {
        Read(Span),
        /// Definite assignment on every normal-exit path (via an actual assignment / out-write).
        Write,
        /// Definite assignment on normal fallthrough ONLY because an alternative branch exited
        /// early (e.g. `if !try_get(&mut x) { break 'done; }`, or a `match` arm that `break`s).
        /// Counts as initialized for subsequent statements in the same block, but is dropped at a
        /// block/loop boundary when an unassigned `break` targets that boundary.
        GuardWrite,
        /// A new binding of the name: what follows reads that one.
        Shadow,
    }
    type FlagWrites = BTreeMap<String, (bool, bool)>;
    /// Labels of `break` statements executed while `name` is still unassigned (`None` = unlabelled
    /// `break` targeting the innermost enclosing loop).
    type UnwrittenBreaks = BTreeSet<Option<String>>;
    /// Active raw jumps executed while `name` was still uninitialized that may skip subsequent
    /// assignments before landing at a later `@label:` or numeric node target.
    #[derive(Default)]
    struct RawBypass {
        pending_labels: BTreeSet<String>,
        numeric_jump: bool,
    }
    impl RawBypass {
        fn is_active(&self) -> bool {
            self.numeric_jump || !self.pending_labels.is_empty()
        }
    }

    /// Summarizes a sub-block/branch/arm's event stream before any `Shadow`: returns the first
    /// `Read` if no definite write preceded it, otherwise the strongest write guarantee (`Write` >
    /// `GuardWrite`).
    fn summarize_events(ev: &[Event]) -> Option<Event> {
        let mut best: Option<Event> = None;
        for &e in ev {
            match e {
                Event::Shadow => break,
                Event::Read(at) => {
                    if best.is_none() {
                        return Some(Event::Read(at));
                    }
                }
                Event::Write => best = Some(Event::Write),
                Event::GuardWrite => {
                    if !matches!(best, Some(Event::Write)) {
                        best = Some(Event::GuardWrite);
                    }
                }
            }
        }
        best
    }

    /// Evaluates active `defer` blocks in reverse registration (LIFO) order, returning the
    /// earliest uninitialized read if one runs before any newer defer definitely writes `name`,
    /// or falling back to `outer` when no defer in `defers` definitely writes `name`.
    fn effective_defer_read(defers: &[(Option<Span>, bool)], outer: Option<Span>) -> Option<Span> {
        for &(read, writes) in defers.iter().rev() {
            if let Some(at) = read {
                return Some(at);
            }
            if writes {
                return None;
            }
        }
        outer
    }

    #[derive(Clone, Copy)]
    struct Cx<'a> {
        name: &'a str,
        user: &'a dyn Fn(&str) -> bool,
        raw_edges: bool,
        enums: &'a BTreeMap<String, Option<Vec<String>>>,
        /// Earliest uninitialized read inside an active enclosing `defer` block (runs on early
        /// exits like `return`, `return error`, `?`, `break`, `continue`).
        defer_read: Option<Span>,
        /// Tree-wide pending raw jumps taken while `name` was still uninitialized.
        raw_bypass: &'a std::cell::RefCell<RawBypass>,
    }

    fn is_exhaustive_match(
        scrutinee: &V2Expr,
        arms: &[crate::v2::ast::MatchArm],
        enums: &BTreeMap<String, Option<Vec<String>>>,
    ) -> bool {
        if arms
            .iter()
            .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
            || crate::v2::lower::extract_builder_chain(scrutinee)
                .is_some_and(|c| c.noun == "Dialog" && c.terminal == "show")
        {
            return true;
        }
        fn collect_enum_variants<'a>(
            pat: &'a MatchPattern,
            enum_name: &mut Option<&'a str>,
            seen: &mut BTreeSet<&'a str>,
        ) -> bool {
            match pat {
                MatchPattern::Path(_, segs) if segs.len() == 2 => {
                    match *enum_name {
                        Some(prev) if prev != segs[0].as_str() => return false,
                        None => *enum_name = Some(segs[0].as_str()),
                        _ => {}
                    }
                    seen.insert(segs[1].as_str());
                    true
                }
                MatchPattern::Or(_, alts) => alts
                    .iter()
                    .all(|p| collect_enum_variants(p, enum_name, seen)),
                _ => false,
            }
        }
        let mut enum_name: Option<&str> = None;
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        if arms
            .iter()
            .all(|arm| collect_enum_variants(&arm.pattern, &mut enum_name, &mut seen))
            && let Some(en) = enum_name
            && let Some(Some(variants)) = enums.get(en)
            && !variants.is_empty()
            && variants.iter().all(|v| seen.contains(v.as_str()))
        {
            return true;
        }
        fn collect_i16_ranges(pat: &MatchPattern, out: &mut Vec<(i32, i32)>) {
            match pat {
                MatchPattern::Int(_, n) => out.push((i32::from(*n), i32::from(*n))),
                MatchPattern::Range(_, lo, hi) => out.push((i32::from(*lo), i32::from(*hi))),
                MatchPattern::Or(_, alts) => {
                    for p in alts {
                        collect_i16_ranges(p, out);
                    }
                }
                _ => {}
            }
        }
        let mut ranges = Vec::new();
        for arm in arms {
            collect_i16_ranges(&arm.pattern, &mut ranges);
        }
        if !ranges.is_empty() {
            ranges.sort_unstable();
            let mut next = i32::from(i16::MIN);
            for (lo, hi) in ranges {
                if lo > next {
                    break;
                }
                next = next.max(hi + 1);
            }
            if next > i32::from(i16::MAX) {
                return true;
            }
        }
        false
    }

    /// Whether every path through `s` leaves the current statement list (`return`, `panic!()`,
    /// any `break`, or any `continue`), using [`is_exhaustive_match`] so closed enum matches are
    /// recognized alongside wildcard and dialog matches.
    fn stmt_leaves_any(s: &V2Stmt, enums: &BTreeMap<String, Option<Vec<String>>>) -> bool {
        let all_leave = |list: &[V2Stmt]| list.iter().any(|st| stmt_leaves_any(st, enums));
        match s {
            V2Stmt::Return { .. }
            | V2Stmt::ReturnError { .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. } => true,
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => match pure_const_bool_lit(cond) {
                Some(true) => all_leave(then_body),
                Some(false) => !else_body.is_empty() && all_leave(else_body),
                None => !else_body.is_empty() && all_leave(then_body) && all_leave(else_body),
            },
            V2Stmt::IfLetSome {
                then_body,
                else_body,
                ..
            } => !else_body.is_empty() && all_leave(then_body) && all_leave(else_body),
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                !arms.is_empty()
                    && is_exhaustive_match(scrutinee, arms, enums)
                    && arms.iter().all(|a| all_leave(&a.body))
            }
            V2Stmt::Block { label, body, .. } => all_leave(body) && !jumps_to(body, label),
            V2Stmt::WithLock { body, .. } => all_leave(body),
            _ => false,
        }
    }

    /// Whether `s` contains any early scope-exit (`return`, `return error`, `break`, `continue`,
    /// or `?`) outside a nested `defer`.
    fn stmt_may_exit_scope(s: &V2Stmt) -> bool {
        match s {
            V2Stmt::Return { .. }
            | V2Stmt::ReturnError { .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. } => return true,
            V2Stmt::Defer { .. } => return false,
            _ => {}
        }
        let mut has_try = false;
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if matches!(x, V2Expr::Try { .. }) {
                    has_try = true;
                }
            });
        }
        has_try
            || nested_lists(s)
                .into_iter()
                .any(|b| b.iter().any(stmt_may_exit_scope))
    }

    fn builder_has_mut_out(chain: &crate::v2::lower::BuilderChain<'_>, name: &str) -> bool {
        chain
            .terminal_args
            .iter()
            .any(|a| matches!(&a.value, V2Expr::MutRef { inner, .. } if is_ident(inner, name)))
    }

    /// Outcome of a condition edge for definite-initialization analysis of `name`.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum CondWrite {
        /// This boolean outcome cannot be reached (e.g., `false` evaluating to `true`, or a
        /// diverging `if`/`match` arm). Acts as the identity element for path merges without
        /// pretending an unreachable edge actually wrote `name`.
        Unreachable,
        /// Every reachable path yielding this outcome definitely wrote `name`.
        Written,
        /// Some reachable path yielding this outcome may leave `name` unwritten.
        Unknown,
    }

    impl CondWrite {
        /// Sequential conjunction along one execution path (`a` then `b`).
        fn seq(self, other: Self) -> Self {
            match (self, other) {
                (Self::Unreachable, _) | (_, Self::Unreachable) => Self::Unreachable,
                (Self::Written, _) | (_, Self::Written) => Self::Written,
                (Self::Unknown, Self::Unknown) => Self::Unknown,
            }
        }

        /// Merge across two alternative paths reaching the same boolean outcome.
        fn merge(self, other: Self) -> Self {
            match (self, other) {
                (Self::Unreachable, x) | (x, Self::Unreachable) => x,
                (Self::Written, Self::Written) => Self::Written,
                _ => Self::Unknown,
            }
        }
    }

    fn scan_builder_non_out_args(
        chain: &crate::v2::lower::BuilderChain<'_>,
        cx: &Cx<'_>,
        flags: &mut FlagWrites,
        out: &mut Vec<Event>,
        breaks: &mut UnwrittenBreaks,
    ) {
        let name = cx.name;
        for a in chain.ctor_args {
            expr_events(&a.value, cx, flags, out, breaks);
        }
        for &(_, margs, _, _) in &chain.modifiers {
            for a in margs {
                expr_events(&a.value, cx, flags, out, breaks);
            }
        }
        for a in chain.terminal_args {
            if let V2Expr::MutRef { inner, .. } = &a.value
                && is_ident(inner, name)
            {
                flags.remove(name);
            } else {
                expr_events(&a.value, cx, flags, out, breaks);
            }
        }
    }

    fn invalidate_mutated_expr_flags(e: &V2Expr, flags: &mut FlagWrites) {
        if flags.is_empty() {
            return;
        }
        walk_expr(e, &mut |x| match x {
            V2Expr::MutRef { inner, .. } => {
                if let V2Expr::Ident(_, k) = inner.as_ref() {
                    flags.remove(k.as_str());
                }
            }
            V2Expr::Closure { body, .. } | V2Expr::Block { body, .. } => {
                for s in body {
                    invalidate_mutated_flags(s, flags);
                }
            }
            _ => {}
        });
    }

    fn invalidate_mutated_flags(s: &V2Stmt, flags: &mut FlagWrites) {
        if flags.is_empty() {
            return;
        }
        match s {
            V2Stmt::RawAir { .. } => {
                flags.clear();
                return;
            }
            V2Stmt::Assign {
                target: V2Expr::Ident(_, k),
                ..
            } => {
                flags.remove(k.as_str());
            }
            V2Stmt::Let { name, .. }
            | V2Stmt::LetSome { name, .. }
            | V2Stmt::LetUninit { name, .. } => {
                flags.remove(name.as_str());
            }
            V2Stmt::WithLock {
                lock_expr: V2Expr::Ident(_, k),
                ..
            } => {
                flags.remove(k.as_str());
            }
            _ => {}
        }
        for e in stmt_exprs(s) {
            invalidate_mutated_expr_flags(e, flags);
        }
        for b in nested_lists(s) {
            for inner in b {
                invalidate_mutated_flags(inner, flags);
            }
        }
    }

    /// Scans `e` in a single linear bottom-up pass, mutating `flags` in-place to reflect any
    /// flag invalidations caused by evaluating `e`, recording read/write events for `cx.name`
    /// into `out` and any unassigned `break` targets into `breaks`, and returning
    /// `(on_true, on_false)` write guarantees for `e`'s boolean exits.
    fn expr_events(
        e: &V2Expr,
        cx: &Cx<'_>,
        flags: &mut FlagWrites,
        out: &mut Vec<Event>,
        breaks: &mut UnwrittenBreaks,
    ) -> (CondWrite, CondWrite) {
        let (name, user) = (cx.name, cx.user);
        match e {
            V2Expr::Bool(_, true) => return (CondWrite::Unknown, CondWrite::Unreachable),
            V2Expr::Bool(_, false) => return (CondWrite::Unreachable, CondWrite::Unknown),
            V2Expr::Block { body, .. } => {
                stmt_events(body, true, cx, flags, out, breaks);
                let leaves = !cx.raw_edges && body.iter().any(|s| stmt_leaves_any(s, cx.enums));
                return if leaves {
                    (CondWrite::Unreachable, CondWrite::Unreachable)
                } else {
                    (CondWrite::Unknown, CondWrite::Unknown)
                };
            }
            V2Expr::Closure { .. } => return (CondWrite::Unknown, CondWrite::Unknown),
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => {
                let (t, f) = expr_events(inner, cx, flags, out, breaks);
                return (f, t);
            }
            // Short-circuit `&&` / `||`: `rhs` runs only when `lhs` takes its continuing edge, so
            // dead (`Unreachable`) or already-written (`Written`) edges skip `rhs` read reporting,
            // and `rhs` sees `flags` already updated in-place by `lhs` in O(1) extra work.
            V2Expr::Binary {
                lhs,
                op: op @ (V2BinOp::And | V2BinOp::Or),
                rhs,
                ..
            } => {
                let (lt, lf) = expr_events(lhs, cx, flags, out, breaks);
                let mut rhs_flags = flags.clone();
                let mut rhs_ev = Vec::new();
                let rhs_entry = if matches!(op, V2BinOp::And) { lt } else { lf };
                let mut rhs_breaks = UnwrittenBreaks::new();
                let (rt, rf) = expr_events(rhs, cx, &mut rhs_flags, &mut rhs_ev, &mut rhs_breaks);
                if rhs_entry == CondWrite::Unknown {
                    breaks.extend(rhs_breaks);
                }
                flags.retain(|k, _| rhs_flags.contains_key(k));
                if rhs_entry == CondWrite::Unknown
                    && let Some(Event::Read(at)) = rhs_ev.first()
                {
                    out.push(Event::Read(*at));
                }
                let res = if matches!(op, V2BinOp::And) {
                    (lt.seq(rt), lf.merge(lt.seq(rf)))
                } else {
                    (lt.merge(lf.seq(rt)), lf.seq(rf))
                };
                if res.0.merge(res.1) == CondWrite::Written {
                    out.push(Event::Write);
                }
                return res;
            }
            // `expr?` exits on false (running any active `defer`), so any write guaranteed on
            // `expr == true` holds on fallthrough, while an unwritten false exit runs `defer_read`.
            V2Expr::Try { inner, .. } => {
                let (t, f) = expr_events(inner, cx, flags, out, breaks);
                if f == CondWrite::Unknown
                    && let Some(at) = cx.defer_read
                {
                    out.push(Event::Read(at));
                }
                if t == CondWrite::Written {
                    out.push(Event::Write);
                }
                return (t, t);
            }
            // Expression `if c { a } else { b }`: each arm sees the condition edge that enters it
            // and `flags` already updated by `cond`.
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                let (ct, cf) = expr_events(cond, cx, flags, out, breaks);
                let mut t_flags = flags.clone();
                let mut t_ev = Vec::new();
                let mut t_breaks = UnwrittenBreaks::new();
                let (tt, tf) = expr_events(then_value, cx, &mut t_flags, &mut t_ev, &mut t_breaks);
                if ct == CondWrite::Unknown {
                    breaks.extend(t_breaks);
                    if let Some(Event::Read(at)) = t_ev.first() {
                        out.push(Event::Read(*at));
                    }
                }
                let mut e_flags = flags.clone();
                let mut e_ev = Vec::new();
                let mut e_breaks = UnwrittenBreaks::new();
                let (et, ef) = expr_events(else_value, cx, &mut e_flags, &mut e_ev, &mut e_breaks);
                if cf == CondWrite::Unknown {
                    breaks.extend(e_breaks);
                    if let Some(Event::Read(at)) = e_ev.first() {
                        out.push(Event::Read(*at));
                    }
                }
                flags.retain(|k, _| t_flags.contains_key(k) && e_flags.contains_key(k));
                let t_sum = summarize_events(&t_ev);
                let e_sum = summarize_events(&e_ev);
                let arm_write = |entry: CondWrite, arm: &V2Expr, sum: Option<Event>| match entry {
                    CondWrite::Unreachable => CondWrite::Unreachable,
                    CondWrite::Written => CondWrite::Written,
                    CondWrite::Unknown => {
                        if matches!(sum, Some(Event::Write | Event::GuardWrite)) {
                            CondWrite::Written
                        } else if let V2Expr::Block { body, .. } = arm
                            && !cx.raw_edges
                            && body.iter().any(|s| stmt_leaves_any(s, cx.enums))
                        {
                            CondWrite::Unreachable
                        } else {
                            CondWrite::Unknown
                        }
                    }
                };
                let then_w = arm_write(ct, then_value, t_sum);
                let else_w = arm_write(cf, else_value, e_sum);
                if then_w.merge(else_w) == CondWrite::Written {
                    let used_guard = then_w == CondWrite::Unreachable
                        || else_w == CondWrite::Unreachable
                        || matches!(t_sum, Some(Event::GuardWrite))
                        || matches!(e_sum, Some(Event::GuardWrite));
                    out.push(if used_guard {
                        Event::GuardWrite
                    } else {
                        Event::Write
                    });
                }
                return (ct.seq(tt).merge(cf.seq(et)), ct.seq(tf).merge(cf.seq(ef)));
            }
            // Expression `match scrutinee { ... }`: `flags` already updated by `scrutinee`;
            // isolate each arm's events so one arm's write cannot mask another, while propagating
            // unassigned `break` targets to the enclosing block/loop.
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                let (st, sf) = expr_events(scrutinee, cx, flags, out, breaks);
                let scrut_wrote = st.merge(sf) == CondWrite::Written;
                if arms.is_empty() {
                    return if scrut_wrote {
                        (CondWrite::Written, CondWrite::Written)
                    } else {
                        (CondWrite::Unknown, CondWrite::Unknown)
                    };
                }
                let mut res_t = CondWrite::Unreachable;
                let mut res_f = CondWrite::Unreachable;
                let mut all_w = CondWrite::Unreachable;
                let mut any_guard = false;
                let mut merged_flags = flags.clone();
                for arm in arms {
                    let mut a_flags = flags.clone();
                    let mut a_ev = Vec::new();
                    let mut a_breaks = UnwrittenBreaks::new();
                    let (at, af) =
                        expr_events(&arm.value, cx, &mut a_flags, &mut a_ev, &mut a_breaks);
                    let a_sum = summarize_events(&a_ev);
                    merged_flags.retain(|k, _| a_flags.contains_key(k));
                    if !scrut_wrote {
                        breaks.extend(a_breaks);
                        if let Some(Event::Read(pos)) = a_sum {
                            out.push(Event::Read(pos));
                        }
                    }
                    let arm_w =
                        if scrut_wrote || matches!(a_sum, Some(Event::Write | Event::GuardWrite)) {
                            if !scrut_wrote && matches!(a_sum, Some(Event::GuardWrite)) {
                                any_guard = true;
                            }
                            CondWrite::Written
                        } else if let V2Expr::Block { body, .. } = &arm.value
                            && !cx.raw_edges
                            && body.iter().any(|s| stmt_leaves_any(s, cx.enums))
                        {
                            any_guard = true;
                            CondWrite::Unreachable
                        } else {
                            CondWrite::Unknown
                        };
                    all_w = all_w.merge(arm_w);
                    res_t = res_t.merge(if scrut_wrote {
                        CondWrite::Written.seq(at)
                    } else {
                        at
                    });
                    res_f = res_f.merge(if scrut_wrote {
                        CondWrite::Written.seq(af)
                    } else {
                        af
                    });
                }
                *flags = merged_flags;
                if all_w == CondWrite::Written {
                    out.push(if any_guard {
                        Event::GuardWrite
                    } else {
                        Event::Write
                    });
                }
                return (res_t, res_f);
            }
            _ => {}
        }
        if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
            // `SetToNext::...step(&mut cursor)` reads `cursor` before writing it.
            if chain.noun == "SetToNext" && chain.terminal == "step" {
                let mut writes_name = false;
                for a in chain.ctor_args {
                    expr_events(&a.value, cx, flags, out, breaks);
                }
                for &(_, margs, _, _) in &chain.modifiers {
                    for a in margs {
                        expr_events(&a.value, cx, flags, out, breaks);
                    }
                }
                for a in chain.terminal_args {
                    if let V2Expr::MutRef { inner, .. } = &a.value
                        && is_ident(inner, name)
                    {
                        flags.remove(name);
                        out.push(Event::Read(inner.span()));
                        out.push(Event::Write);
                        writes_name = true;
                    } else {
                        expr_events(&a.value, cx, flags, out, breaks);
                    }
                }
                return if writes_name {
                    (CondWrite::Written, CondWrite::Written)
                } else {
                    (CondWrite::Unknown, CondWrite::Unknown)
                };
            }
            // `CreateObject::...at(here)` is a mode name, not a variable read.
            if chain.noun == "CreateObject" {
                for a in chain.ctor_args {
                    expr_events(&a.value, cx, flags, out, breaks);
                }
                for &(m, margs, _, _) in &chain.modifiers {
                    if matches!(m, "at" | "mode")
                        && matches!(margs, [a] if matches!(a.value, V2Expr::Ident(..)))
                    {
                        continue;
                    }
                    for a in margs {
                        expr_events(&a.value, cx, flags, out, breaks);
                    }
                }
                for a in chain.terminal_args {
                    expr_events(&a.value, cx, flags, out, breaks);
                }
                return (CondWrite::Unknown, CondWrite::Unknown);
            }
            // `Rel::...try_get(&mut x)` writes `x` only when it returns true.
            if chain.noun == "Rel"
                && chain.terminal == "try_get"
                && builder_has_mut_out(&chain, name)
            {
                scan_builder_non_out_args(&chain, cx, flags, out, breaks);
                return (CondWrite::Written, CondWrite::Unknown);
            }
            // `Anim::...step(&mut x)` writes `x` only on the event (`false`) edge;
            // `Anim::...play(&mut x)` / `.play_events(&mut x, ..)` can complete without writing
            // `x` (e.g., clip 0, `events(0)`, or resuming an already-playing clip).
            if chain.noun == "Anim"
                && matches!(chain.terminal, "step" | "play" | "play_events")
                && builder_has_mut_out(&chain, name)
            {
                scan_builder_non_out_args(&chain, cx, flags, out, breaks);
                return if chain.terminal == "step" {
                    (CondWrite::Unknown, CondWrite::Written)
                } else {
                    (CondWrite::Unknown, CondWrite::Unknown)
                };
            }
            // Any other builder chain with `&mut name`: scan arguments before recording the write.
            if builder_has_mut_out(&chain, name) {
                scan_builder_non_out_args(&chain, cx, flags, out, breaks);
                out.push(Event::Write);
                return (CondWrite::Written, CondWrite::Written);
            }
        }
        // `std::rel`'s `try_daily(&mut x)` (and its kin) is the `Rel::...try_get(&mut x)` chain
        // it inlines to: it writes `x` only when it returns true.
        if let V2Expr::Call { callee, args, .. } = e
            && let V2Expr::Ident(_, f) = callee.as_ref()
            && REL_TRY_HELPERS.contains(&f.as_str())
            && !user(f)
            && let [a] = args.as_slice()
            && let V2Expr::MutRef { inner, .. } = &a.value
            && is_ident(inner, name)
        {
            return (CondWrite::Written, CondWrite::Unknown);
        }
        // Pure-out builtin calls (`random(&mut x, n)`, `distance_to(&mut x, other)`) write
        // `&mut x` without reading `x` first; all other calls (including `inc_lt`, `dec_gt`, and
        // user helpers taking `&mut T`) require `x` to be initialized before borrowing `&mut x`.
        if let V2Expr::Call { callee, args, .. } = e {
            let pure_out_builtin = matches!(
                callee.as_ref(),
                V2Expr::Ident(_, f) if matches!(f.as_str(), "random" | "distance_to") && !user(f)
            );
            expr_events(callee, cx, flags, out, breaks);
            let mut writes_name = false;
            for (k, a) in args.iter().enumerate() {
                if let V2Expr::MutRef { inner, .. } = &a.value {
                    if let V2Expr::Ident(_, ident) = inner.as_ref() {
                        flags.remove(ident.as_str());
                    }
                    if is_ident(inner, name) {
                        if !(pure_out_builtin && k == 0) {
                            out.push(Event::Read(inner.span()));
                        }
                        writes_name = true;
                    } else {
                        expr_events(inner, cx, flags, out, breaks);
                    }
                } else {
                    expr_events(&a.value, cx, flags, out, breaks);
                }
            }
            if writes_name {
                out.push(Event::Write);
                return (CondWrite::Written, CondWrite::Written);
            }
            return (CondWrite::Unknown, CondWrite::Unknown);
        }
        if let V2Expr::MutRef { inner, .. } = e {
            if let V2Expr::Ident(_, k) = inner.as_ref() {
                flags.remove(k.as_str());
            }
            if is_ident(inner, name) {
                out.push(Event::Read(inner.span()));
                out.push(Event::Write);
                return (CondWrite::Written, CondWrite::Written);
            }
            return expr_events(inner, cx, flags, out, breaks);
        }
        if let V2Expr::Ident(_, id) = e {
            if id == name {
                out.push(Event::Read(e.span()));
                return (CondWrite::Unknown, CondWrite::Unknown);
            }
            let (t, f) = flags.get(id.as_str()).copied().unwrap_or((false, false));
            return (
                if t {
                    CondWrite::Written
                } else {
                    CondWrite::Unknown
                },
                if f {
                    CondWrite::Written
                } else {
                    CondWrite::Unknown
                },
            );
        }
        let mut any_wrote = false;
        for c in subexprs(e) {
            let (ct, cf) = expr_events(c, cx, flags, out, breaks);
            any_wrote |= ct.merge(cf) == CondWrite::Written;
        }
        if any_wrote {
            (CondWrite::Written, CondWrite::Written)
        } else {
            (CondWrite::Unknown, CondWrite::Unknown)
        }
    }

    fn scan_expr_closures(
        expr: &V2Expr,
        cx: &Cx<'_>,
        flags: &FlagWrites,
        out: &mut Vec<Event>,
        breaks: &mut UnwrittenBreaks,
    ) {
        let name = cx.name;
        // If this expression is `Anim::...play_events(&mut name, |ev| { body })`, an event just
        // fired before `body` runs, so `name` is already initialized inside `body`.
        let anim_writes_name_on_entry =
            crate::v2::lower::extract_builder_chain(expr).is_some_and(|c| {
                c.noun == "Anim" && c.terminal == "play_events" && builder_has_mut_out(&c, name)
            });
        let mut closures = Vec::new();
        walk_expr(expr, &mut |x| {
            if let V2Expr::Closure { param, body, .. } = x {
                closures.push((param.as_str(), body.as_slice()));
            }
        });
        for (param, body) in closures {
            if !anim_writes_name_on_entry {
                // An animation handler may run zero or multiple times: invalidate flags mutated
                // anywhere in the handler before scanning, and forward only an unassigned read
                // (never a guaranteed post-call write). If `param == name`, shadow `name` inside
                // `body` while still tracking outer `defer_read`, breaks, and raw jumps.
                let mut body_ev = Vec::new();
                let mut sub_flags = flags.clone();
                for bs in body {
                    invalidate_mutated_flags(bs, &mut sub_flags);
                }
                let mut body_breaks = UnwrittenBreaks::new();
                let body_cx = if param == name {
                    Cx { name: "", ..*cx }
                } else {
                    *cx
                };
                stmt_events(
                    body,
                    true,
                    &body_cx,
                    &mut sub_flags,
                    &mut body_ev,
                    &mut body_breaks,
                );
                body_breaks.remove(&None);
                breaks.extend(body_breaks);
                if let Some(Event::Read(at)) = body_ev.first() {
                    out.push(Event::Read(*at));
                }
            }
        }
    }

    /// `nested`: `list` is inside the one the binding is read in, so a `defer` of `list` runs
    /// at the end of a scope that statements after `list` follow.
    fn stmt_events(
        list: &[V2Stmt],
        nested: bool,
        cx: &Cx<'_>,
        flags: &mut FlagWrites,
        out: &mut Vec<Event>,
        breaks: &mut UnwrittenBreaks,
    ) {
        let name = cx.name;
        let is_definitely_written = |ev: &[Event]| {
            for e in ev {
                match e {
                    Event::Write | Event::GuardWrite => return true,
                    Event::Shadow => return false,
                    _ => {}
                }
            }
            false
        };
        // Registered `defer` blocks in this statement list in registration order:
        // `(first_uninitialized_read, definitely_writes)`. At scope exit they execute in LIFO
        // (reverse registration) order.
        let mut defers: Vec<(Option<Span>, bool)> = Vec::new();
        let mut return_only_exit = false;
        let mut shadowed = false;
        let mut scratch_breaks = UnwrittenBreaks::new();
        for (i, s) in list.iter().enumerate() {
            let written_before = is_definitely_written(out);
            let active_defer_read = if written_before {
                None
            } else {
                effective_defer_read(&defers, cx.defer_read)
            };
            // For breaks/early exits, a newer defer that writes before any older defer reads
            // initializes `name` before scope exit completes.
            let covered_by_defer =
                !written_before && active_defer_read.is_none() && defers.iter().any(|&(_, w)| w);
            let covered = written_before || covered_by_defer;
            let step_cx = Cx {
                defer_read: active_defer_read,
                ..*cx
            };
            let active_breaks = if covered {
                scratch_breaks.clear();
                &mut scratch_breaks
            } else {
                &mut *breaks
            };
            let before_stmt = out.len();
            let bypass_before = cx.raw_bypass.borrow().is_active();
            match s {
                V2Stmt::Break { label, .. } => {
                    if !covered {
                        if let Some(at) = active_defer_read {
                            out.push(Event::Read(at));
                        }
                        active_breaks.insert(label.clone());
                    }
                }
                V2Stmt::Continue { .. } | V2Stmt::ReturnError { .. } => {
                    if !covered && let Some(at) = active_defer_read {
                        out.push(Event::Read(at));
                    }
                }
                V2Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        expr_events(v, &step_cx, flags, out, active_breaks);
                        scan_expr_closures(v, &step_cx, flags, out, active_breaks);
                    }
                    if !is_definitely_written(out)
                        && let Some(at) = active_defer_read
                    {
                        out.push(Event::Read(at));
                    }
                }
                V2Stmt::Assign {
                    target,
                    op: V2AssignOp::Set,
                    value,
                    ..
                } if is_ident(target, name) => {
                    expr_events(value, &step_cx, flags, out, active_breaks);
                    out.push(Event::Write);
                    invalidate_mutated_flags(s, flags);
                }
                V2Stmt::Assign {
                    target: V2Expr::Ident(_, dst),
                    op: V2AssignOp::Set,
                    value,
                    ..
                } => {
                    let (wt, wf) = expr_events(value, &step_cx, flags, out, active_breaks);
                    let (on_t, on_f) = (wt == CondWrite::Written, wf == CondWrite::Written);
                    invalidate_mutated_flags(s, flags);
                    if on_t || on_f {
                        flags.insert(dst.clone(), (on_t, on_f));
                    }
                }
                V2Stmt::RawAir { code, .. } => {
                    flags.clear();
                    let (defined, external, has_numeric) = analyze_raw_air_jumps(code);
                    let mut rb = cx.raw_bypass.borrow_mut();
                    for lbl in defined {
                        rb.pending_labels.remove(&lbl);
                    }
                    if !written_before {
                        for lbl in external {
                            rb.pending_labels.insert(lbl);
                        }
                        rb.numeric_jump |= has_numeric;
                    }
                }
                // A new binding of the name ends this one's scope for what follows.
                // Its initializer, and the diverging branches in it, run first and see this
                // binding. Any active `defer` of the outer binding still runs at scope exit.
                V2Stmt::Let { name: n, init, .. } if n == name => {
                    let mut init_ev = Vec::new();
                    let mut init_flags = flags.clone();
                    expr_events(init, &step_cx, &mut init_flags, &mut init_ev, active_breaks);
                    scan_expr_closures(init, &step_cx, &init_flags, &mut init_ev, active_breaks);
                    let wrote_in_diverging = init_ev.is_empty()
                        && crate::v2::specialize::init_blocks(init)
                            .into_iter()
                            .any(|b| {
                                let mut b_ev = Vec::new();
                                let mut sub_flags = init_flags.clone();
                                let mut ignored_breaks = UnwrittenBreaks::new();
                                stmt_events(
                                    b,
                                    true,
                                    &step_cx,
                                    &mut sub_flags,
                                    &mut b_ev,
                                    &mut ignored_breaks,
                                );
                                matches!(b_ev.first(), Some(Event::Write | Event::GuardWrite))
                            });
                    out.extend(init_ev);
                    if wrote_in_diverging {
                        out.push(Event::Write);
                    }
                    if !is_definitely_written(out) {
                        let outer = cx
                            .defer_read
                            .filter(|_| list[i + 1..].iter().any(stmt_may_exit_scope));
                        if let Some(at) = effective_defer_read(&defers, outer) {
                            out.push(Event::Read(at));
                        }
                    }
                    shadowed = true;
                    out.push(Event::Shadow);
                    *flags = init_flags;
                    invalidate_mutated_flags(s, flags);
                }
                V2Stmt::LetSome {
                    name: n,
                    init,
                    else_body,
                    ..
                } if n == name => {
                    expr_events(init, &step_cx, flags, out, active_breaks);
                    let mut sub_flags = flags.clone();
                    stmt_events(
                        else_body,
                        true,
                        &step_cx,
                        &mut sub_flags,
                        out,
                        active_breaks,
                    );
                    if !is_definitely_written(out) {
                        let outer = cx
                            .defer_read
                            .filter(|_| list[i + 1..].iter().any(stmt_may_exit_scope));
                        if let Some(at) = effective_defer_read(&defers, outer) {
                            out.push(Event::Read(at));
                        }
                    }
                    shadowed = true;
                    out.push(Event::Shadow);
                    invalidate_mutated_flags(s, flags);
                }
                V2Stmt::Let { name: n, init, .. } => {
                    let (wt, wf) = expr_events(init, &step_cx, flags, out, active_breaks);
                    scan_expr_closures(init, &step_cx, flags, out, active_breaks);
                    let (on_t, on_f) = (wt == CondWrite::Written, wf == CondWrite::Written);
                    invalidate_mutated_flags(s, flags);
                    if n != "_" && (on_t || on_f) {
                        flags.insert(n.clone(), (on_t, on_f));
                    }
                }
                V2Stmt::LetUninit {
                    name: n,
                    param: None,
                    ..
                } if n == name => {
                    if !is_definitely_written(out) {
                        let outer = cx
                            .defer_read
                            .filter(|_| list[i + 1..].iter().any(stmt_may_exit_scope));
                        if let Some(at) = effective_defer_read(&defers, outer) {
                            out.push(Event::Read(at));
                        }
                    }
                    shadowed = true;
                    out.push(Event::Shadow);
                    flags.remove(n.as_str());
                }
                // `with lock(x)` sets `x` before its body runs, without reading it.
                V2Stmt::WithLock {
                    lock_expr, body, ..
                } if is_ident(lock_expr, name) => {
                    out.push(Event::Write);
                    let mut sub_flags = flags.clone();
                    let mut ignored_breaks = UnwrittenBreaks::new();
                    stmt_events(
                        body,
                        true,
                        &step_cx,
                        &mut sub_flags,
                        out,
                        &mut ignored_breaks,
                    );
                    invalidate_mutated_flags(s, flags);
                }
                // `if let Some(n) = init { then_body } else { else_body }`: `n` shadows `name`
                // inside `then_body` alone; isolate `then_body` and `else_body` so a one-branch
                // assignment cannot satisfy definite initialization.
                V2Stmt::IfLetSome {
                    name: n,
                    init,
                    then_body,
                    else_body,
                    ..
                } => {
                    expr_events(init, &step_cx, flags, out, active_breaks);
                    let mut t_ev = Vec::new();
                    let mut t_flags = flags.clone();
                    let then_cx = if n == name {
                        Cx {
                            name: "",
                            ..step_cx
                        }
                    } else {
                        step_cx
                    };
                    stmt_events(
                        then_body,
                        true,
                        &then_cx,
                        &mut t_flags,
                        &mut t_ev,
                        active_breaks,
                    );
                    let mut e_flags = flags.clone();
                    let mut e_ev = Vec::new();
                    stmt_events(
                        else_body,
                        true,
                        &step_cx,
                        &mut e_flags,
                        &mut e_ev,
                        active_breaks,
                    );
                    let t_sum = summarize_events(&t_ev);
                    let e_sum = summarize_events(&e_ev);
                    if let Some(Event::Read(at)) = t_sum {
                        out.push(Event::Read(at));
                    }
                    if let Some(Event::Read(at)) = e_sum {
                        out.push(Event::Read(at));
                    }
                    let t_leaves = !then_body.is_empty()
                        && !cx.raw_edges
                        && then_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                    let e_leaves = !else_body.is_empty()
                        && !cx.raw_edges
                        && else_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                    let t_write = matches!(t_sum, Some(Event::Write));
                    let e_write = matches!(e_sum, Some(Event::Write));
                    let t_def = t_write || matches!(t_sum, Some(Event::GuardWrite)) || t_leaves;
                    let e_def = e_write || matches!(e_sum, Some(Event::GuardWrite)) || e_leaves;
                    if t_write && e_write {
                        out.push(Event::Write);
                    } else if t_def && e_def {
                        out.push(Event::GuardWrite);
                    }
                    invalidate_mutated_flags(s, flags);
                }
                // A `defer` body runs when its scope ends (in reverse registration / LIFO order),
                // after subsequent statements and newer `defer` blocks in `list[i + 1..]`, so
                // invalidate any flag mutated after registration before checking `body`.
                V2Stmt::Defer { body, .. } => {
                    let mut events = Vec::new();
                    let mut sub_flags = flags.clone();
                    for later in &list[i + 1..] {
                        invalidate_mutated_flags(later, &mut sub_flags);
                    }
                    let mut defer_breaks = UnwrittenBreaks::new();
                    let defer_cx = Cx {
                        defer_read: None,
                        ..*cx
                    };
                    stmt_events(
                        body,
                        true,
                        &defer_cx,
                        &mut sub_flags,
                        &mut events,
                        &mut defer_breaks,
                    );
                    let d_read = match summarize_events(&events) {
                        Some(Event::Read(at)) => Some(at),
                        _ => None,
                    };
                    let d_write = events
                        .iter()
                        .take_while(|e| !matches!(e, Event::Shadow))
                        .any(|e| matches!(e, Event::Write));
                    defers.push((d_read, d_write));
                    invalidate_mutated_flags(s, flags);
                }
                // Labelled block `'label: { body }`: isolate `body` so an unassigned `break 'label`
                // drops any post-block definite write and propagates unassigned breaks to outer labels.
                V2Stmt::Block { label, body, .. } => {
                    let mut b_ev = Vec::new();
                    let mut sub_flags = flags.clone();
                    let mut b_breaks = UnwrittenBreaks::new();
                    stmt_events(
                        body,
                        true,
                        &step_cx,
                        &mut sub_flags,
                        &mut b_ev,
                        &mut b_breaks,
                    );
                    let had_unwritten_break = b_breaks.remove(&Some(label.clone()));
                    if !covered {
                        active_breaks.extend(b_breaks);
                    }
                    let b_sum = summarize_events(&b_ev);
                    if let Some(Event::Read(at)) = b_sum {
                        out.push(Event::Read(at));
                    }
                    if !had_unwritten_break
                        && let Some(ev @ (Event::Write | Event::GuardWrite)) = b_sum
                    {
                        out.push(ev);
                    }
                    invalidate_mutated_flags(s, flags);
                }
                // `if cond { then } else { else }`: track separate boolean-exit write facts so
                // short-circuit `&&`/`||`, stored flags, `Rel::try_get`, `Anim::step`, and
                // literal conditions (`if true` / `if false`) only treat `name` as initialized
                // on reachable branch(es) where a write is guaranteed.
                V2Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    let (wt, wf) = expr_events(cond, &step_cx, flags, out, active_breaks);
                    let t_unreach = wt == CondWrite::Unreachable;
                    let f_unreach = wf == CondWrite::Unreachable;
                    let (on_t, on_f) = (wt == CondWrite::Written, wf == CondWrite::Written);
                    if t_unreach && f_unreach {
                        // Neither branch is reachable.
                    } else if f_unreach {
                        if on_t {
                            out.push(Event::Write);
                        } else {
                            let mut t_flags = flags.clone();
                            let mut t_ev = Vec::new();
                            stmt_events(
                                then_body,
                                true,
                                &step_cx,
                                &mut t_flags,
                                &mut t_ev,
                                active_breaks,
                            );
                            let t_sum = summarize_events(&t_ev);
                            if let Some(Event::Read(at)) = t_sum {
                                out.push(Event::Read(at));
                            }
                            let t_leaves = !then_body.is_empty()
                                && !cx.raw_edges
                                && then_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                            if matches!(t_sum, Some(Event::Write)) {
                                out.push(Event::Write);
                            } else if t_leaves || matches!(t_sum, Some(Event::GuardWrite)) {
                                out.push(Event::GuardWrite);
                            }
                        }
                    } else if t_unreach {
                        if on_f {
                            out.push(Event::Write);
                        } else {
                            let mut e_flags = flags.clone();
                            let mut e_ev = Vec::new();
                            stmt_events(
                                else_body,
                                true,
                                &step_cx,
                                &mut e_flags,
                                &mut e_ev,
                                active_breaks,
                            );
                            let e_sum = summarize_events(&e_ev);
                            if let Some(Event::Read(at)) = e_sum {
                                out.push(Event::Read(at));
                            }
                            let e_leaves = !else_body.is_empty()
                                && !cx.raw_edges
                                && else_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                            if matches!(e_sum, Some(Event::Write)) {
                                out.push(Event::Write);
                            } else if e_leaves || matches!(e_sum, Some(Event::GuardWrite)) {
                                out.push(Event::GuardWrite);
                            }
                        }
                    } else {
                        match (on_t, on_f) {
                            (true, true) => {
                                out.push(Event::Write);
                            }
                            (true, false) | (false, true) => {
                                let unwritten_branch = if on_t { else_body } else { then_body };
                                let mut branch_events = Vec::new();
                                let mut sub_flags = flags.clone();
                                stmt_events(
                                    unwritten_branch,
                                    true,
                                    &step_cx,
                                    &mut sub_flags,
                                    &mut branch_events,
                                    active_breaks,
                                );
                                let b_sum = summarize_events(&branch_events);
                                if let Some(Event::Read(at)) = b_sum {
                                    out.push(Event::Read(at));
                                }
                                let branch_leaves = !unwritten_branch.is_empty()
                                    && !cx.raw_edges
                                    && unwritten_branch
                                        .iter()
                                        .any(|st| stmt_leaves_any(st, cx.enums));
                                if matches!(b_sum, Some(Event::Write)) {
                                    out.push(Event::Write);
                                } else if branch_leaves || matches!(b_sum, Some(Event::GuardWrite))
                                {
                                    out.push(Event::GuardWrite);
                                }
                            }
                            (false, false) => {
                                let mut t_flags = flags.clone();
                                let mut t_ev = Vec::new();
                                stmt_events(
                                    then_body,
                                    true,
                                    &step_cx,
                                    &mut t_flags,
                                    &mut t_ev,
                                    active_breaks,
                                );
                                let mut e_flags = flags.clone();
                                let mut e_ev = Vec::new();
                                stmt_events(
                                    else_body,
                                    true,
                                    &step_cx,
                                    &mut e_flags,
                                    &mut e_ev,
                                    active_breaks,
                                );
                                let t_sum = summarize_events(&t_ev);
                                let e_sum = summarize_events(&e_ev);
                                if let Some(Event::Read(at)) = t_sum {
                                    out.push(Event::Read(at));
                                }
                                if let Some(Event::Read(at)) = e_sum {
                                    out.push(Event::Read(at));
                                }
                                let t_leaves = !then_body.is_empty()
                                    && !cx.raw_edges
                                    && then_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                                let e_leaves = !else_body.is_empty()
                                    && !cx.raw_edges
                                    && else_body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                                let t_write = matches!(t_sum, Some(Event::Write));
                                let e_write = matches!(e_sum, Some(Event::Write));
                                let t_def =
                                    t_write || matches!(t_sum, Some(Event::GuardWrite)) || t_leaves;
                                let e_def =
                                    e_write || matches!(e_sum, Some(Event::GuardWrite)) || e_leaves;
                                if t_write && e_write {
                                    out.push(Event::Write);
                                } else if t_def && e_def {
                                    out.push(Event::GuardWrite);
                                }
                            }
                        }
                    }
                    invalidate_mutated_flags(s, flags);
                }
                // `match scrutinee { arms }`: `flags` already updated by `scrutinee`; isolate
                // each arm's writes so a partial-arm or conditional write cannot escape, and emit
                // a definite post-match write when exhaustive and every arm definitely writes or
                // leaves (any unassigned `break` target is tracked in `active_breaks`).
                V2Stmt::Match {
                    scrutinee, arms, ..
                } => {
                    let (st, sf) = expr_events(scrutinee, &step_cx, flags, out, active_breaks);
                    let scrut_wrote = st.merge(sf) == CondWrite::Written;
                    let exhaustive = is_exhaustive_match(scrutinee, arms, cx.enums);
                    let mut all_arms_write_or_leave = exhaustive && !arms.is_empty();
                    let mut any_guard = false;
                    let mut ignored_breaks = UnwrittenBreaks::new();
                    for arm in arms {
                        let mut a_ev = Vec::new();
                        let mut f = flags.clone();
                        let arm_breaks = if scrut_wrote {
                            ignored_breaks.clear();
                            &mut ignored_breaks
                        } else {
                            &mut *active_breaks
                        };
                        stmt_events(&arm.body, true, &step_cx, &mut f, &mut a_ev, arm_breaks);
                        let a_sum = summarize_events(&a_ev);
                        if !scrut_wrote && let Some(Event::Read(at)) = a_sum {
                            out.push(Event::Read(at));
                        }
                        let arm_leaves = !arm.body.is_empty()
                            && !cx.raw_edges
                            && arm.body.iter().any(|st| stmt_leaves_any(st, cx.enums));
                        if matches!(a_sum, Some(Event::Write)) {
                            // Direct definite write in this arm.
                        } else if arm_leaves || matches!(a_sum, Some(Event::GuardWrite)) {
                            any_guard = true;
                        } else {
                            all_arms_write_or_leave = false;
                        }
                    }
                    if !scrut_wrote && all_arms_write_or_leave {
                        out.push(if any_guard {
                            Event::GuardWrite
                        } else {
                            Event::Write
                        });
                    }
                    invalidate_mutated_flags(s, flags);
                }
                // `while cond { body }` / `loop { body }`: `body` sees writes guaranteed on
                // `cond == true`; after the loop, `name` is initialized only when `cond == false`
                // guarantees a write (or `loop` / `while true` writes before every `break`) and
                // no unassigned `break` can skip that exit.
                V2Stmt::While {
                    cond, body, label, ..
                } => {
                    let mut loop_flags = flags.clone();
                    invalidate_mutated_expr_flags(cond, &mut loop_flags);
                    for bs in body {
                        invalidate_mutated_flags(bs, &mut loop_flags);
                    }
                    let (wt, wf) = expr_events(cond, &step_cx, &mut loop_flags, out, active_breaks);
                    let (on_t, on_f) = (wt == CondWrite::Written, wf == CondWrite::Written);
                    if on_t || on_f {
                        let mut had_unwritten_break = false;
                        if !on_t {
                            let mut body_ev = Vec::new();
                            let mut sub_flags = loop_flags.clone();
                            let mut b_breaks = UnwrittenBreaks::new();
                            stmt_events(
                                body,
                                true,
                                &step_cx,
                                &mut sub_flags,
                                &mut body_ev,
                                &mut b_breaks,
                            );
                            had_unwritten_break = b_breaks.remove(&None)
                                | label
                                    .as_ref()
                                    .is_some_and(|l| b_breaks.remove(&Some(l.clone())));
                            if !covered {
                                active_breaks.extend(b_breaks);
                            }
                            if let Some(Event::Read(at)) = summarize_events(&body_ev) {
                                out.push(Event::Read(at));
                            }
                        }
                        let exit_safe = on_t
                            || (!had_unwritten_break && !cx.raw_edges)
                            || !jumps_out_of_loop(body, label.as_deref(), cx.raw_edges);
                        if on_f && exit_safe {
                            out.push(Event::Write);
                        }
                    } else {
                        let mut sub_flags = loop_flags;
                        let mut body_ev = Vec::new();
                        let mut b_breaks = UnwrittenBreaks::new();
                        stmt_events(
                            body,
                            true,
                            &step_cx,
                            &mut sub_flags,
                            &mut body_ev,
                            &mut b_breaks,
                        );
                        let had_unwritten_break = b_breaks.remove(&None)
                            | label
                                .as_ref()
                                .is_some_and(|l| b_breaks.remove(&Some(l.clone())));
                        if !covered {
                            active_breaks.extend(b_breaks);
                        }
                        let b_sum = summarize_events(&body_ev);
                        if let Some(Event::Read(at)) = b_sum {
                            out.push(Event::Read(at));
                        }
                        if !had_unwritten_break
                            && wf == CondWrite::Unreachable
                            && let Some(ev @ (Event::Write | Event::GuardWrite)) = b_sum
                        {
                            out.push(ev);
                        }
                    }
                    invalidate_mutated_flags(s, flags);
                }
                V2Stmt::ForEach {
                    binding,
                    body,
                    else_body,
                    label,
                    ..
                } => {
                    let mut loop_flags = flags.clone();
                    for e in stmt_exprs(s) {
                        expr_events(e, &step_cx, &mut loop_flags, out, active_breaks);
                    }
                    for bs in body {
                        invalidate_mutated_flags(bs, &mut loop_flags);
                    }
                    // Exhaustion (`else`) runs after zero or more iterations of `body`, so it
                    // sees flags after `body`'s mutations too.
                    let mut else_flags = loop_flags.clone();
                    // A `for` loop may run zero times: forward an unassigned read, never let a
                    // conditional body write escape as guaranteed post-loop initialization.
                    // When `binding == name`, the loop variable shadows the outer `name` inside
                    // `body` (so writes inside `body` target the loop binding, not the outer
                    // local), while `break`/`return`/raw jumps still affect the outer local.
                    let mut body_ev = Vec::new();
                    let mut b_breaks = UnwrittenBreaks::new();
                    let body_cx = if binding == name {
                        Cx {
                            name: "",
                            ..step_cx
                        }
                    } else {
                        step_cx
                    };
                    stmt_events(
                        body,
                        true,
                        &body_cx,
                        &mut loop_flags,
                        &mut body_ev,
                        &mut b_breaks,
                    );
                    let had_unwritten_break = b_breaks.remove(&None)
                        | label
                            .as_ref()
                            .is_some_and(|l| b_breaks.remove(&Some(l.clone())));
                    if !covered {
                        active_breaks.extend(b_breaks);
                    }
                    if let Some(Event::Read(at)) = summarize_events(&body_ev) {
                        out.push(Event::Read(at));
                    }
                    if let Some(eb) = else_body {
                        let mut else_ev = Vec::new();
                        stmt_events(
                            eb,
                            true,
                            &step_cx,
                            &mut else_flags,
                            &mut else_ev,
                            active_breaks,
                        );
                        let e_sum = summarize_events(&else_ev);
                        if let Some(Event::Read(at)) = e_sum {
                            out.push(Event::Read(at));
                        }
                        // When no unassigned `break` can leave the loop early, exhaustion (or a
                        // post-write `break`) always initializes `name`.
                        let break_safe = if cx.raw_edges {
                            !jumps_out_of_loop(body, label.as_deref(), cx.raw_edges)
                        } else {
                            !had_unwritten_break
                        };
                        if break_safe {
                            if matches!(e_sum, Some(Event::Write)) {
                                out.push(Event::Write);
                            } else if matches!(e_sum, Some(Event::GuardWrite))
                                || (!eb.is_empty()
                                    && !cx.raw_edges
                                    && eb.iter().any(|st| stmt_leaves_any(st, cx.enums)))
                            {
                                out.push(Event::GuardWrite);
                            }
                        }
                    }
                    invalidate_mutated_flags(s, flags);
                }
                other => {
                    let mut block_flags = flags.clone();
                    for e in stmt_exprs(other) {
                        expr_events(e, &step_cx, &mut block_flags, out, active_breaks);
                    }
                    if let V2Stmt::Expr { expr, .. } = other {
                        scan_expr_closures(expr, &step_cx, &block_flags, out, active_breaks);
                    } else {
                        for b in stmt_blocks(other) {
                            let mut sub_flags = block_flags.clone();
                            stmt_events(b, true, &step_cx, &mut sub_flags, out, active_breaks);
                        }
                    }
                    invalidate_mutated_flags(other, flags);
                }
            }
            // If an earlier `raw { ... }` jump taken while `name` was uninitialized may skip
            // past this statement, do not credit any write produced here as definite initialization.
            if bypass_before || cx.raw_bypass.borrow().is_active() {
                let mut write_idx = before_stmt;
                for read_idx in before_stmt..out.len() {
                    if !matches!(out[read_idx], Event::Write | Event::GuardWrite) {
                        out.swap(write_idx, read_idx);
                        write_idx += 1;
                    }
                }
                out.truncate(write_idx);
            }
            // What follows a statement that always leaves runs only by a raw jump.
            if ends_list(list, i, cx.raw_edges) {
                // A list no `break` / `continue` leaves (up to and with the statement
                // that ends it) leaves by `return` (or never): the cleanups run as the tree ends, and
                // nothing reads after them.
                if !jumps_out(&list[..=i]) {
                    return_only_exit = true;
                }
                break;
            }
        }
        if !shadowed
            && !is_definitely_written(out)
            && let Some(at) = effective_defer_read(&defers, None)
        {
            out.push(Event::Read(at));
        }
        if nested
            && !return_only_exit
            && !cx.raw_bypass.borrow().is_active()
            && defers.iter().any(|&(_, w)| w)
        {
            out.push(Event::Write);
        }
    }
    let mut events = Vec::new();
    let mut flags = FlagWrites::new();
    let mut breaks = UnwrittenBreaks::new();
    let raw_bypass = std::cell::RefCell::new(RawBypass::default());
    let cx = Cx {
        name,
        user,
        raw_edges,
        enums,
        defer_read: None,
        raw_bypass: &raw_bypass,
    };
    stmt_events(list, false, &cx, &mut flags, &mut events, &mut breaks);
    match events.first()? {
        Event::Read(at) => Some(*at),
        Event::Write | Event::GuardWrite | Event::Shadow => None,
    }
}

/// Hard compiler definite-initialization check over a statement list (tree body, lifecycle hook,
/// guard body, or helper function body). Every unpinned `let [mut] x: T;` local must be
/// definitely initialized on all control-flow paths before any read; pinned `#[slot(N)] let x: T;`
/// frame words and bodies whose `raw { }` code addresses `local[N]` are exempt.
pub(crate) fn check_stmts_definite_init(
    stmts: &[V2Stmt],
    enums: &BTreeMap<String, Option<Vec<String>>>,
    user: &dyn Fn(&str) -> bool,
) -> Result<()> {
    let mut has_raw_local_slot = false;
    let mut raw_edges = false;
    walk_stmts(stmts, &mut |s| {
        if let V2Stmt::RawAir { code, .. } = s {
            let clean = air_code_only(code);
            has_raw_local_slot |= raw_indexes(&clean, "local");
            raw_edges |= clean.contains("->") || clean.contains("goto");
        }
    });
    if has_raw_local_slot {
        return Ok(());
    }
    fn check_list(
        list: &[V2Stmt],
        enums: &BTreeMap<String, Option<Vec<String>>>,
        user: &dyn Fn(&str) -> bool,
        raw_edges: bool,
    ) -> Result<()> {
        for (i, s) in list.iter().enumerate() {
            if let V2Stmt::LetUninit {
                name,
                ty,
                slot: None,
                param: None,
                ..
            } = s
                && let Some(at) =
                    first_unassigned_read(&list[i + 1..], name, user, raw_edges, enums)
            {
                let init_hint = match ty {
                    V2Type::Bool => format!("`let {name}: bool = false;`"),
                    V2Type::I16 => format!("`let {name}: i16 = 0;`"),
                    V2Type::ObjectId | V2Type::Guid => {
                        format!("`let {name}: {} = 0;`", ty.display_name())
                    }
                    _ => format!("`let {name}: {} = ...;`", ty.display_name()),
                };
                return Err(Error::at(
                    at,
                    format!(
                        "local '{name}' may be read before it is initialized; assign it on all paths before reading or initialize it where declared (e.g. {init_hint}; SimAntics frames reuse prior `frame_storage` words rather than zeroing locals on entry)"
                    ),
                ));
            }
            for b in nested_lists(s) {
                check_list(b, enums, user, raw_edges)?;
            }
            for e in stmt_exprs(s) {
                let mut err = None;
                walk_expr(e, &mut |x| {
                    if err.is_none()
                        && let V2Expr::Closure { body, .. } = x
                        && let Err(e) = check_list(body, enums, user, raw_edges)
                    {
                        err = Some(e);
                    }
                });
                if let Some(e) = err {
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    check_list(stmts, enums, user, raw_edges)
}

/// Whether control never goes on past `s` to the next statement of its block: a `return`,
/// `panic!()`, `break` or `continue`, or an `if` with an `else` / a `match` with a `_`
/// arm whose every branch leaves, a labelled block whose body leaves and that no jump
/// names, or a `with lock` whose body leaves. (A `match` without `_` falls through for a
/// value no arm names; a loop, `defer` or `animate` may go on.)
fn stmt_leaves(s: &V2Stmt) -> bool {
    let leaves = |list: &[V2Stmt]| list.iter().any(stmt_leaves);
    match s {
        V2Stmt::Return { .. }
        | V2Stmt::ReturnError { .. }
        | V2Stmt::Break { .. }
        | V2Stmt::Continue { .. } => true,
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => !else_body.is_empty() && leaves(then_body) && leaves(else_body),
        // `match Dialog::...show()` is checked exhaustive by lowering, as one with `_` is.
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            (arms
                .iter()
                .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
                || crate::v2::lower::extract_builder_chain(scrutinee)
                    .is_some_and(|c| c.noun == "Dialog" && c.terminal == "show"))
                && arms.iter().all(|a| leaves(&a.body))
        }
        // `'b: { .. }` goes on past its `}` when its body does, or by a `break 'b;` in it
        // (a dead one too: searching only live jumps would call this again for each nested
        // block, exponential in the nesting).
        V2Stmt::Block { label, body, .. } => leaves(body) && !jumps_to(body, label),
        // `with lock` always runs its body (it sets the lock, and releases it on the way out).
        V2Stmt::WithLock { body, .. } => leaves(body),
        _ => false,
    }
}

/// The statement lists nested in `s`, each once: [`stmt_blocks`], and the diverging `{ .. }`
/// branches of `if` / `match` expressions anywhere in its expressions (a labelled `break` may
/// sit in one; a `let`'s top-level branches are in both).
fn nested_lists(s: &V2Stmt) -> Vec<&[V2Stmt]> {
    let mut lists = stmt_blocks(s);
    let mut branches: Vec<&[V2Stmt]> = Vec::new();
    for e in stmt_exprs(s) {
        walk_expr(e, &mut |x| {
            if let V2Expr::Block { body, .. } = x {
                branches.push(body);
            }
        });
    }
    for b in branches {
        if !lists.iter().any(|l| std::ptr::eq(*l, b)) {
            lists.push(b);
        }
    }
    lists
}

/// Whether a `break 'label;` or `continue 'label;` in `list`, the body of the statement
/// labelled `label`, names that statement. A label may not shadow one in scope, but a
/// `defer` body or an `animate` handler starts its own scope, and no jump leaves one (#532):
/// neither is searched. A statement in the body labelled the same (inside such a scope, or
/// in a `for` loop's `else` block) hides the label in its own body.
fn jumps_to(list: &[V2Stmt], label: &str) -> bool {
    list.iter().any(|s| match s {
        V2Stmt::Break { label: Some(l), .. } | V2Stmt::Continue { label: Some(l), .. } => {
            l == label
        }
        V2Stmt::Defer { .. } => false,
        V2Stmt::Expr { expr, .. } | V2Stmt::Let { init: expr, .. }
            if !crate::v2::specialize::closure_bodies(expr).is_empty() =>
        {
            false
        }
        V2Stmt::Block { label: l, .. } if l == label => false,
        V2Stmt::While { label: Some(l), .. } | V2Stmt::ForEach { label: Some(l), .. }
            if l == label =>
        {
            false
        }
        other => nested_lists(other).into_iter().any(|b| jumps_to(b, label)),
    })
}

/// Whether any `break 'label;` / `continue 'label;` in `list` spells `label`, in any scope.
/// Lowering keeps a loop's label (and its `.air` label) when one does, even one naming a
/// same-spelled label in a nested `defer`.
fn spells_jump_to(list: &[V2Stmt], label: &str) -> bool {
    list.iter().any(|s| match s {
        V2Stmt::Break { label: Some(l), .. } | V2Stmt::Continue { label: Some(l), .. } => {
            l == label
        }
        other => nested_lists(other)
            .into_iter()
            .any(|b| spells_jump_to(b, label)),
    })
}

/// Whether nothing after `list[i]` runs: it always leaves, and the body has no raw `->` edge
/// (`raw_edges`; a numeric or named edge may land anywhere, so nothing is cut).
fn ends_list(list: &[V2Stmt], i: usize, raw_edges: bool) -> bool {
    !raw_edges && stmt_leaves(&list[i])
}

/// Whether a jump in the body of a loop labelled `own` leaves the loop: a `break;` outside
/// any nested loop, a `break 'l;` naming a label outside the body (the loop's own, or an
/// enclosing loop's or block's), or a `continue 'l;` naming an enclosing loop. (`continue
/// 'own;` stays in the loop, and a jump to a label the body declares stays in the body.)
/// Only jumps control can reach count: a list is not searched past a statement that always
/// leaves it, and no jump leaves a `defer` body or an `animate` handler (#532).
fn jumps_out_of_loop(body: &[V2Stmt], own: Option<&str>, raw_edges: bool) -> bool {
    fn walk(
        list: &[V2Stmt],
        own: Option<&str>,
        nested: bool,
        raw_edges: bool,
        inner: &mut Vec<String>,
    ) -> bool {
        for (i, s) in list.iter().enumerate() {
            let inside = |l: &String| inner.contains(l);
            let out = match s {
                V2Stmt::Break { label: None, .. } => !nested,
                V2Stmt::Break { label: Some(l), .. } => !inside(l),
                V2Stmt::Continue { label: Some(l), .. } => !inside(l) && own != Some(l.as_str()),
                V2Stmt::Continue { label: None, .. } | V2Stmt::Defer { .. } => false,
                V2Stmt::Expr { expr, .. } | V2Stmt::Let { init: expr, .. }
                    if !crate::v2::specialize::closure_bodies(expr).is_empty() =>
                {
                    false
                }
                V2Stmt::While { label, body, .. } => {
                    inner.extend(label.iter().cloned());
                    let out = walk(body, own, true, raw_edges, inner);
                    inner.truncate(inner.len() - usize::from(label.is_some()));
                    out
                }
                V2Stmt::ForEach {
                    label,
                    body,
                    else_body,
                    ..
                } => {
                    inner.extend(label.iter().cloned());
                    // The `else` block runs after the loop: an unlabelled `break` there is
                    // taken as leaving this one (no exit is missed).
                    let out = walk(body, own, true, raw_edges, inner)
                        || else_body
                            .as_deref()
                            .is_some_and(|b| walk(b, own, nested, raw_edges, inner));
                    inner.truncate(inner.len() - usize::from(label.is_some()));
                    out
                }
                V2Stmt::Block { label, body, .. } => {
                    inner.push(label.clone());
                    let out = walk(body, own, nested, raw_edges, inner);
                    inner.pop();
                    out
                }
                other => nested_lists(other)
                    .into_iter()
                    .any(|b| walk(b, own, nested, raw_edges, inner)),
            };
            if out {
                return true;
            }
            if ends_list(list, i, raw_edges) {
                return false;
            }
        }
        false
    }
    walk(body, own, false, raw_edges, &mut Vec::new())
}

/// Whether `.air` code defines a label (`@name:`) outside its comments and strings.
fn raw_defines_label(code: &str) -> bool {
    let code = air_code_only(code);
    code.match_indices('@').any(|(at, _)| {
        let rest = &code[at + 1..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        end > 0 && rest[end..].trim_start().starts_with(':')
    })
}

/// A statement's span (that of its first token).
/// The address of an expression node, to recognise it again in a walk.
fn addr(e: &V2Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

/// The `.air` locals (`let NAME` / `local NAME`) a `raw` block declares.
fn raw_locals(code: &str) -> Vec<String> {
    use crate::lexer::TokenKind as K;
    let Ok(tokens) = crate::lexer::tokenize(code) else {
        return Vec::new();
    };
    tokens
        .windows(2)
        .filter_map(|w| match (&w[0].kind, &w[1].kind) {
            (K::Ident(kw), K::Ident(name)) if kw == "let" || kw == "local" => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// Parses a `raw` block's `code` after `prelude` the way lowering validates it. On failure,
/// the error and the wrapped text's line holding the code's first line.
fn raw_parse(prelude: &str, code: &str) -> std::result::Result<(), (crate::error::Error, usize)> {
    let wrapped = format!("tree 4096 \"__raw_check\" {{\n{prelude}{code}\n}}\n");
    match crate::parser::parse_module(&wrapped) {
        Ok(_) => Ok(()),
        Err(e) => Err((e, 2 + prelude.lines().count())),
    }
}

/// The constants a `raw` block declares itself, by full name (`K`, `T.e`).
fn raw_own_consts(code: &str) -> BTreeSet<String> {
    use crate::lexer::TokenKind as K;
    let Ok(tokens) = crate::lexer::tokenize(code) else {
        return BTreeSet::new();
    };
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    tokens
        .iter()
        .enumerate()
        .filter(|(_, t)| matches!(&t.kind, K::Ident(k) if k == "const"))
        .filter_map(|(i, _)| match (kind(i + 1), kind(i + 2), kind(i + 3)) {
            (Some(K::Ident(n)), Some(K::Dot), Some(K::Ident(e))) => Some(format!("{n}.{e}")),
            (Some(K::Ident(n)), _, _) => Some(n.clone()),
            _ => None,
        })
        .collect()
}

/// `const NAME = GUESS;` for each name a `raw` block's code uses that another module may
/// declare: a word (`NAME`) or table entry (`T.e`) that is no keyword, call, label, field
/// or declaration, is not in `known`, and the block does not declare itself.
fn raw_guesses(code: &str, known: &BTreeSet<String>) -> String {
    use crate::lexer::TokenKind as K;
    let Ok(tokens) = crate::lexer::tokenize(code) else {
        return String::new();
    };
    let own = raw_own_consts(code);
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    let mut out = BTreeSet::new();
    for (i, t) in tokens.iter().enumerate() {
        let K::Ident(word) = &t.kind else {
            continue;
        };
        let declares = i > 0
            && matches!(&tokens[i - 1].kind, K::Ident(k) if matches!(k.as_str(), "let" | "local" | "const"));
        if (i > 0 && tokens[i - 1].kind == K::Dot)
            || declares
            || crate::parser::is_reserved_ident(word)
            || matches!(kind(i + 1), Some(K::LParen | K::Colon))
        {
            continue;
        }
        let name = match (kind(i + 1), kind(i + 2)) {
            (Some(K::Dot), Some(K::Ident(entry))) => format!("{word}.{entry}"),
            _ => word.clone(),
        };
        if !known.contains(&name) && !own.contains(&name) {
            out.insert(name);
        }
    }
    out.iter()
        .map(|n| format!("const {n} = GUESS;\n"))
        .collect()
}

/// Whether a `raw` block's brackets balance (an unbalanced block may continue another).
fn raw_balanced(code: &str) -> bool {
    use crate::lexer::TokenKind as K;
    let Ok(tokens) = crate::lexer::tokenize(code) else {
        return false;
    };
    let mut depth = 0i64;
    for t in &tokens {
        match t.kind {
            K::LBrace | K::LParen | K::LBracket => depth += 1,
            K::RBrace | K::RParen | K::RBracket => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

/// The names v2 code refers to a BCON table labelled `label` by.
/// The name a top-level item declares in its module (an object's is a display name).
fn item_name(item: &V2Item) -> Option<&str> {
    match item {
        V2Item::Const(c) => Some(&c.name),
        V2Item::Fn(f) => Some(&f.name),
        V2Item::Template(t) => Some(&t.name),
        V2Item::Enum(e) => Some(&e.name),
        V2Item::Bitflags(b) => Some(&b.name),
        V2Item::ExternMod(m) => Some(&m.name),
        V2Item::ExternBcon(b) => Some(&b.name),
        V2Item::Object(_) => None,
    }
}

fn bcon_names(ident: &str) -> Vec<String> {
    let mut names = vec![
        ident.to_owned(),
        crate::v2::ast::object_type_ident(ident),
        crate::v2::parser::snake_case_ident(ident),
    ];
    names.sort();
    names.dedup();
    names
}

/// The constants a body of object `o` (or a module body, for `None`) sees by name, with their
/// values: the file's, then its template's, then its own, each hiding the ones before. The
/// constants of a template another file declares are unknown here; one may hide a file
/// constant with another value, and then the finding's build (always checked, see
/// [`FileLinter::guid_const`]) builds other bytes and drops it.
fn guid_scope(file: &V2File, o: Option<&ObjectDecl>) -> BTreeMap<String, i64> {
    let consts = |members: &[ObjectMember], out: &mut BTreeMap<String, i64>| {
        for m in members {
            if let ObjectMember::Const(c) = m {
                out.insert(c.name.clone(), c.value);
            }
        }
    };
    let mut out = BTreeMap::new();
    for item in &file.items {
        if let V2Item::Const(c) = item {
            out.insert(c.name.clone(), c.value);
        }
    }
    let Some(o) = o else {
        return out;
    };
    if let Some((t, _)) = &o.from_template
        && let Some(template) = file.items.iter().find_map(|i| match i {
            V2Item::Template(d) if d.name == *t => Some(d),
            _ => None,
        })
    {
        consts(&template.members, &mut out);
    }
    consts(&o.members, &mut out);
    out
}

/// The constants a `raw` block in an item with `members` may name: the file's and the
/// members' `const`s, and the BCON entries (`TABLE.entry`) of the members' tables and of
/// the file's and members' `extern bcon`s.
fn air_consts(file: &V2File, members: &[ObjectMember]) -> BTreeMap<String, String> {
    let value = |v: i64| {
        if i16::try_from(v).is_ok() {
            v.to_string()
        } else {
            format!("{v:#010x}")
        }
    };
    let extern_bcon = |b: &crate::v2::ast::ExternBconDecl, out: &mut BTreeMap<String, String>| {
        for e in &b.entries {
            out.insert(
                format!("{}.{}", b.name, e.name),
                format!("bcon[{}]", e.address),
            );
        }
    };
    let mut out = BTreeMap::new();
    for item in &file.items {
        match item {
            V2Item::Const(c) => {
                out.insert(c.name.clone(), value(c.value));
            }
            V2Item::ExternBcon(b) => extern_bcon(b, &mut out),
            _ => {}
        }
    }
    for m in members {
        match m {
            ObjectMember::Const(c) => {
                out.insert(c.name.clone(), value(c.value));
            }
            ObjectMember::Bcon(b) => {
                // Lowering names the table both ways and passes `bcon[(table << 7) | entry]`.
                let Some(table) = b.id.checked_sub(4096) else {
                    continue;
                };
                for (i, (_, entry, _)) in b.entries.iter().enumerate() {
                    let at = (u32::from(table) << 7) | i as u32;
                    for name in bcon_names(&b.name) {
                        out.insert(format!("{name}.{entry}"), format!("bcon[{at}]"));
                    }
                }
            }
            ObjectMember::ExternBcon(b) => extern_bcon(b, &mut out),
            _ => {}
        }
    }
    out
}

/// A `const` in the token stream that binds names.
struct ConstBinding {
    /// The `const` keyword.
    at: Span,
    /// Each bound name's token index, and the name.
    names: Vec<(usize, String)>,
    /// A `const n: T` parameter, not a `const NAME = ..;` / `const (A, B) = ..;`
    /// declaration or binding.
    param: bool,
    /// An arm of its selector returns, breaks or continues: the binding is control flow.
    diverges: bool,
    /// Its selector calls something, which may have effects of its own.
    calls: bool,
}

/// Whether the selector after the `=` at token `eq` (up to its `;`) holds a `return`,
/// `break` or `continue`.
fn selector_diverges(tokens: &[crate::v2::lexer::Token], eq: usize) -> bool {
    selector_words(tokens, eq, false, |w, _| {
        matches!(w, "return" | "break" | "continue")
    })
}

/// Whether the selector after the `=` at token `eq` (up to its `;`) calls a function or
/// method.
fn selector_calls(tokens: &[crate::v2::lexer::Token], eq: usize) -> bool {
    selector_words(tokens, eq, true, |_, next| next == Some(&TokenKind::LParen))
}

/// Whether a word of the selector after the `=` at token `eq` (a field, method or entry
/// after a `.` only with `members`) satisfies `pred(word, next token)`.
fn selector_words(
    tokens: &[crate::v2::lexer::Token],
    eq: usize,
    members: bool,
    pred: impl Fn(&str, Option<&TokenKind>) -> bool,
) -> bool {
    let mut depth = 0i32;
    for i in eq + 1..tokens.len() {
        match &tokens[i].kind {
            TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket => depth += 1,
            TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket => depth -= 1,
            TokenKind::Semicolon if depth <= 0 => return false,
            TokenKind::Ident(w)
                if (members || tokens[i - 1].kind != TokenKind::Dot)
                    && pred(w, tokens.get(i + 1).map(|t| &t.kind)) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// The names of the block `const` bindings (their value an `if` / `match` selector) and
/// `const` parameters in `tokens`; a file or object `const` takes a plain value.
fn block_const_names(tokens: &[crate::v2::lexer::Token]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for b in const_bindings(tokens) {
        let Some(&(last, _)) = b.names.last() else {
            continue;
        };
        let selector = tokens[last..]
            .iter()
            .position(|t| matches!(t.kind, TokenKind::Assign))
            .and_then(|k| tokens.get(last + k + 1))
            .is_some_and(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "if" || w == "match"));
        if b.param || selector {
            out.extend(b.names.into_iter().map(|(_, n)| n));
        }
    }
    out
}

/// Every `const` declaration, block binding and `const` parameter in `tokens`.
fn const_bindings(tokens: &[crate::v2::lexer::Token]) -> Vec<ConstBinding> {
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        // Skip `mod Name { ... }` blocks (`#[bcon(...)] mod` and `[#[bcon]] extern mod`):
        // their `const` items are BCON table entries, not block constants or `const` parameters.
        if matches!(&tokens[i].kind, TokenKind::Ident(k) if k == "mod")
            && matches!(kind(i + 1), Some(TokenKind::Ident(_)))
            && matches!(kind(i + 2), Some(TokenKind::LBrace))
        {
            let mut depth = 1usize;
            i += 3;
            while i < tokens.len() && depth > 0 {
                match tokens[i].kind {
                    TokenKind::LBrace => depth += 1,
                    TokenKind::RBrace => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        let t = &tokens[i];
        if !matches!(&t.kind, TokenKind::Ident(k) if k == "const") {
            i += 1;
            continue;
        }
        match kind(i + 1) {
            Some(TokenKind::Ident(name)) => {
                let param = matches!(kind(i + 2), Some(TokenKind::Colon))
                    && i > 0
                    && matches!(kind(i - 1), Some(TokenKind::LParen | TokenKind::Comma));
                let is_strings_const = matches!(kind(i + 2), Some(TokenKind::Assign))
                    && matches!(kind(i + 3), Some(TokenKind::Amp));
                if param || (matches!(kind(i + 2), Some(TokenKind::Assign)) && !is_strings_const) {
                    out.push(ConstBinding {
                        at: t.span,
                        names: vec![(i + 1, name.clone())],
                        param,
                        diverges: !param && selector_diverges(tokens, i + 2),
                        calls: !param && selector_calls(tokens, i + 2),
                    });
                }
            }
            Some(TokenKind::LParen) => {
                let mut names = Vec::new();
                let mut j = i + 2;
                loop {
                    match kind(j) {
                        Some(TokenKind::Ident(n)) => names.push((j, n.clone())),
                        Some(TokenKind::Comma) => {}
                        _ => break,
                    }
                    j += 1;
                }
                if matches!(kind(j), Some(TokenKind::RParen))
                    && matches!(kind(j + 1), Some(TokenKind::Assign))
                {
                    out.push(ConstBinding {
                        at: t.span,
                        names,
                        param: false,
                        diverges: selector_diverges(tokens, j + 1),
                        calls: selector_calls(tokens, j + 1),
                    });
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The functions `std::globals` declares.
fn std_globals() -> &'static [ExternFnDecl] {
    static STD: std::sync::OnceLock<Vec<ExternFnDecl>> = std::sync::OnceLock::new();
    STD.get_or_init(|| {
        parse_v2_file(include_str!("std/globals.antics"))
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

/// Whether two `extern` functions call the same tree the same way: one ID, the same
/// parameter types and slots, the same return ABI and the same frame width (names aside).
/// The width counts: a declaration whose `#[frame(args = N | unknown)]` is wider than four
/// (or unknown) vetoes the tree's narrow frame for the whole object, so a call to it keeps
/// the tree's layout, and dropping that declaration would change the bytes.
fn same_abi(a: &ExternFnDecl, b: &ExternFnDecl) -> bool {
    a.id == b.id
        && a.frame_args() == b.frame_args()
        && a.ret == b.ret
        && a.params.len() == b.params.len()
        && a.params
            .iter()
            .zip(&b.params)
            .all(|(p, q)| p.ty == q.ty && p.slot == q.slot)
}

/// An engine cell with a typed name (`untyped_engine_field`).
#[derive(Debug, Clone, Copy)]
struct TypedField {
    /// The indexed cell group (`data`, `person`, `slot`; empty for `global`).
    cell: &'static str,
    index: i64,
    name: &'static str,
    /// Whether the typed name may be assigned.
    writable: bool,
    /// The typed name is an `ObjectId`, the cell an `i16`.
    object_id: bool,
}

const fn typed(
    cell: &'static str,
    index: i64,
    name: &'static str,
    writable: bool,
    object_id: bool,
) -> TypedField {
    TypedField {
        cell,
        index,
        name,
        writable,
        object_id,
    }
}

/// `self.data[N]` cells with an `i16` or `ObjectId` name, as lowering maps them
/// (`lower/lvalue.rs`, `lower/expr.rs`, `lower/tree.rs` `OBJECT_DATA_FIELDS`). `flags`
/// (`data[8]`), `allowed_heights` (`data[4]`), `wall_placement` (`data[13]`) and
/// `placement` (`data[42]`) are typed bitflags, which an `i16` use of the cell does not
/// always type-check as: [`OBJECT_WORDS`] proposes them, byte-checked.
const SELF_FIELDS: &[TypedField] = &[
    typed("data", 0, "graphic", true, false),
    typed("data", 7, "room_impact", true, false),
    typed("data", 11, "id", false, true),
    typed("data", 15, "broken", true, false),
    typed("data", 25, "in_use", true, false),
    typed("data", 29, "room", false, false),
    typed("data", 31, "prep_score", true, false),
    typed("data", 32, "cook_score", true, false),
];

/// A Sim handle's cells with a name (`lower/expr.rs`, `lower/lvalue.rs`,
/// `lower/tree.rs` `SIM_PERSON_FIELDS`).
const SIM_FIELDS: &[TypedField] = &[
    typed("data", 2, "container", false, true),
    typed("data", 11, "id", false, true),
    typed("data", 29, "room", false, false),
    typed("slot", 0, "hand", false, false),
    typed("person", 0, "posture", true, false),
    typed("person", 32, "visitor_kind", true, false),
    typed("person", 33, "priority", true, false),
    typed("person", 34, "pets_outside", true, false),
    typed("person", 56, "job_type", true, false),
    typed("person", 57, "job_level", true, false),
    typed("person", 58, "age", true, false),
    typed("person", 61, "family", true, false),
];

/// Object-data words every object (Sims included) names (`lower/tree.rs`
/// `OBJECT_DATA_WORDS`), past [`SELF_FIELDS`]: `untyped_engine_field` proposes them and
/// keeps a proposal that builds the same bytes (the typed words are not all `i16`).
const OBJECT_WORDS: &[TypedField] = &[
    typed("data", 1, "facing", true, false),
    typed("data", 2, "container", false, true),
    typed("data", 4, "allowed_heights", true, false),
    typed("data", 5, "wall_adjacency", true, false),
    typed("data", 7, "room_impact", true, false),
    typed("data", 8, "flags", true, false),
    typed("data", 13, "wall_placement", true, false),
    typed("data", 15, "broken", true, false),
    // How a light source lights the lot (#495): 1 casts floor pools and light on Sims.
    typed("data", 16, "light_mode", true, false),
    typed("data", 27, "weight", true, false),
    typed("data", 28, "support_strength", true, false),
    typed("data", 40, "flags2", true, false),
    typed("data", 41, "value", true, false),
    typed("data", 42, "placement", true, false),
    typed("data", 43, "buy_flags", true, false),
    // The light the object gives (#491).
    typed("data", 51, "light", true, false),
    typed("data", 59, "category", true, false),
    // #541's words: every object names them, `stack_obj` and handles too (`self` spells
    // `graphic`, `in_use`, `prep_score` and `cook_score` from [`SELF_FIELDS`] first).
    typed("data", 0, "graphic", true, false),
    typed("data", 17, "pace", true, false),
    typed("data", 25, "in_use", true, false),
    typed("data", 31, "prep_score", true, false),
    typed("data", 32, "cook_score", true, false),
    typed("data", 33, "surface_score", true, false),
    typed("data", 34, "hidden", true, false),
    typed("data", 36, "dispose_score", true, false),
    typed("data", 37, "wash_dish_score", true, false),
    typed("data", 38, "eating_surface_score", true, false),
    typed("data", 39, "clean_score", true, false),
    typed("data", 61, "serving_surface_score", true, false),
    typed("data", 62, "use_count", true, false),
    typed("data", 64, "gardening_score", true, false),
    typed("data", 65, "wash_hands_score", true, false),
];

/// The typed words whose type is a `std::engine` enum.
const ENUM_WORDS: &[&str] = &["facing", "gender_kind"];

/// A Sim's person words past [`SIM_FIELDS`] (`lower/tree.rs` `SIM_PERSON_WORDS`).
const SIM_WORDS: &[TypedField] = &[
    typed("person", 1, "show_request", true, false),
    typed("person", 8, "suit", true, false),
    typed("person", 21, "outfit_variant", true, false),
    typed("person", 22, "hand_left", true, false),
    typed("person", 23, "hand_right", true, false),
    typed("person", 27, "tick_count", true, false),
    typed("person", 29, "no_motive_decay", true, false),
    typed("person", 31, "neighbor_id", true, false),
    typed("person", 36, "autonomy_level", true, false),
    typed("person", 37, "route_side", true, false),
    typed("person", 41, "head_target", true, false),
    typed("person", 42, "head_mode", true, false),
    typed("person", 44, "head_at_limit", true, false),
    typed("person", 45, "head_countdown", true, false),
    typed("person", 60, "skin_tone", true, false),
    typed("person", 62, "route_result", true, false),
    typed("person", 65, "gender_kind", true, false),
    typed("person", 67, "home_house", true, false),
    typed("person", 68, "no_room", true, false),
    typed("person", 71, "no_idle_interrupt", true, false),
    typed("person", 73, "footprint_extension", true, false),
    typed("person", 77, "date_partner", true, false),
    typed("person", 81, "fame", true, false),
    typed("person", 84, "carried", true, false),
];

/// A Sim's skills, personality traits and motives by number, with their dot names
/// (`parser.rs` `skill_by_name` and `motive_by_name`, `lower/prim_table.rs`
/// `personality_trait`). A Sim and an untyped handle name them; a typed handle's
/// object is no Sim, and lowering refuses the dot name there, so that proposal falls.
const SIM_GROUP_WORDS: &[TypedField] = &[
    typed("person", 2, "personality.nice", true, false),
    typed("person", 3, "personality.active", true, false),
    typed("person", 5, "personality.playful", true, false),
    typed("person", 6, "personality.outgoing", true, false),
    typed("person", 7, "personality.neat", true, false),
    typed("person", 10, "skill.cooking", true, false),
    typed("person", 11, "skill.charisma", true, false),
    typed("person", 12, "skill.mechanical", true, false),
    typed("person", 15, "skill.creativity", true, false),
    typed("person", 17, "skill.body", true, false),
    typed("person", 18, "skill.logic", true, false),
    typed("motive", 3, "motive.mood", true, false),
    typed("motive", 5, "motive.energy", true, false),
    typed("motive", 6, "motive.comfort", true, false),
    typed("motive", 7, "motive.hunger", true, false),
    typed("motive", 8, "motive.hygiene", true, false),
    typed("motive", 9, "motive.bladder", true, false),
    typed("motive", 11, "motive.alertness", true, false),
    typed("motive", 13, "motive.room", true, false),
    typed("motive", 14, "motive.social", true, false),
    typed("motive", 15, "motive.fun", true, false),
];

/// The cells `stack_obj` and handles name (`lower/tree.rs` `handle_field_cell`), besides
/// [`OBJECT_WORDS`]; the person words only through an untyped handle.
const HANDLE_WORDS: &[TypedField] = &[
    typed("slot", 0, "hand", false, true),
    typed("data", 29, "room", false, false),
    typed("person", 0, "posture", true, false),
    typed("person", 1, "show_request", true, false),
    typed("person", 8, "suit", true, false),
    typed("person", 21, "outfit_variant", true, false),
    typed("person", 22, "hand_left", true, false),
    typed("person", 23, "hand_right", true, false),
    typed("person", 27, "tick_count", true, false),
    typed("person", 29, "no_motive_decay", true, false),
    typed("person", 31, "neighbor_id", true, false),
    typed("person", 32, "visitor_kind", true, false),
    typed("person", 33, "priority", true, false),
    typed("person", 34, "pets_outside", true, false),
    typed("person", 36, "autonomy_level", true, false),
    typed("person", 37, "route_side", true, false),
    typed("person", 41, "head_target", true, false),
    typed("person", 42, "head_mode", true, false),
    typed("person", 44, "head_at_limit", true, false),
    typed("person", 45, "head_countdown", true, false),
    typed("person", 56, "job_type", true, false),
    typed("person", 57, "job_level", true, false),
    typed("person", 58, "age", true, false),
    typed("person", 60, "skin_tone", true, false),
    typed("person", 61, "family", true, false),
    typed("person", 62, "route_result", true, false),
    typed("person", 65, "kind", true, false),
    typed("person", 67, "home_house", true, false),
    typed("person", 68, "no_room", true, false),
    typed("person", 71, "no_idle_interrupt", true, false),
    typed("person", 73, "footprint_extension", true, false),
    typed("person", 77, "date_partner", true, false),
    typed("person", 81, "fame", true, false),
    typed("person", 84, "carried", true, false),
];

fn stmt_span(s: &V2Stmt) -> Span {
    {
        match s {
            V2Stmt::Let { span, .. }
            | V2Stmt::LetSome { span, .. }
            | V2Stmt::IfLetSome { span, .. }
            | V2Stmt::Assign { span, .. }
            | V2Stmt::WithLock { span, .. }
            | V2Stmt::Defer { span, .. }
            | V2Stmt::While { span, .. }
            | V2Stmt::ForEach { span, .. }
            | V2Stmt::If { span, .. }
            | V2Stmt::Match { span, .. }
            | V2Stmt::Block { span, .. }
            | V2Stmt::Break { span, .. }
            | V2Stmt::Continue { span, .. }
            | V2Stmt::Return { span, .. }
            | V2Stmt::ReturnError { span, .. }
            | V2Stmt::Expr { span, .. }
            | V2Stmt::RawAir { span, .. }
            | V2Stmt::LetUninit { span, .. } => *span,
        }
    }
}

fn hex_guid(v: i64) -> String {
    format!("0x{:04X}_{:04X}", (v >> 16) & 0xFFFF, v & 0xFFFF)
}

/// Legacy bare-call local-writing check (all out-parameters now use `&mut var`).
fn writes_arg(_callee: &str, _args: &[CallArg], _k: usize) -> bool {
    false
}

/// Whether `e` reads `name`: a mention that is not only a write-only `&mut name` out-parameter
/// (`random(&mut x, n)`, `distance_to(&mut x, t)`, `Distance::...into(&mut x)`,
/// `Rel::...get(&mut x)`, `try_daily(&mut x)`, `Anim::...play(&mut x)`) or a `CreateObject::...at(mode_ident)` name.
fn reads_ident(e: &V2Expr, name: &str, user: &dyn Fn(&str) -> bool) -> bool {
    if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
        if chain.noun == "CreateObject" {
            let ctor_reads = chain
                .ctor_args
                .iter()
                .any(|a| reads_ident(&a.value, name, user));
            let mod_reads = chain.modifiers.iter().any(|&(m, margs, _, _)| {
                !(matches!(m, "at" | "mode")
                    && matches!(margs, [a] if matches!(a.value, V2Expr::Ident(..))))
                    && margs.iter().any(|a| reads_ident(&a.value, name, user))
            });
            let term_reads = chain
                .terminal_args
                .iter()
                .any(|a| reads_ident(&a.value, name, user));
            return ctor_reads || mod_reads || term_reads;
        }
        // Write-only `&mut name` terminals: `Anim::play(&mut x)` / `.step(&mut x)`,
        // `Rel::get(&mut x)` / `.try_get(&mut x)`, `Distance::into(&mut x)`.
        // (`SetToNext::step(&mut x)` reads `x` first, so it falls through!)
        if matches!(
            (chain.noun, chain.terminal),
            ("Anim", "play" | "step" | "play_events")
                | ("Rel", "get" | "try_get")
                | ("Distance", "into")
        ) {
            let ctor_reads = chain
                .ctor_args
                .iter()
                .any(|a| reads_ident(&a.value, name, user));
            let mod_reads = chain
                .modifiers
                .iter()
                .any(|&(_, margs, _, _)| margs.iter().any(|a| reads_ident(&a.value, name, user)));
            let term_reads = chain.terminal_args.iter().any(|a| {
                if let V2Expr::MutRef { inner, .. } = &a.value
                    && is_ident(inner, name)
                {
                    false
                } else {
                    reads_ident(&a.value, name, user)
                }
            });
            return ctor_reads || mod_reads || term_reads;
        }
    }
    if let V2Expr::Call { callee, args, .. } = e
        && let V2Expr::Ident(_, f) = callee.as_ref()
        && REL_TRY_HELPERS.contains(&f.as_str())
        && !user(f)
        && let [a] = args.as_slice()
        && let V2Expr::MutRef { inner, .. } = &a.value
        && is_ident(inner, name)
    {
        return false;
    }
    if let V2Expr::Call { callee, args, .. } = e
        && let V2Expr::Ident(_, f) = callee.as_ref()
        && matches!(f.as_str(), "random" | "distance_to")
        && args.len() == 2
        && !user(f)
    {
        return args.iter().enumerate().any(|(k, a)| {
            if k == 0
                && let V2Expr::MutRef { inner, .. } = &a.value
                && is_ident(inner, name)
            {
                false
            } else {
                reads_ident(&a.value, name, user)
            }
        });
    }
    if is_ident(e, name) {
        return true;
    }
    subexprs(e).into_iter().any(|c| reads_ident(c, name, user))
}

/// Whether a statement is a store that lowers to one expression node which cannot
/// fault and calls nothing: a store to `temp[0]` to `temp[7]` (or to a `state` of
/// `self` outside a Sim's body, where `self` is the object running the tree and cannot
/// be missing) of literals, `const` names, enum paths and such places, with no division and no
/// flag operation (a bit out of range faults). The result of the node before it is
/// then overwritten without being observed: the tree does not end, call, or fault in
/// between. Conservative: a store to a `let` may be folded or dropped, and a test may
/// fold away (`if 1 < 2 {}`), so neither counts. A local in the value counts only as a
/// `const` name (`is_const`): an unwritten local may fault.
fn runs_a_quiet_node(
    s: &V2Stmt,
    sim: bool,
    is_state: &dyn Fn(&str) -> bool,
    is_const: &dyn Fn(&str) -> bool,
) -> bool {
    let place = |e: &V2Expr| match e {
        V2Expr::Index { base, index, .. } => {
            matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp")
                && matches!(index.as_ref(), V2Expr::Int(_, n) if (0..=7).contains(n))
        }
        // A declared `state`: an attribute of the object (another field may lower to
        // a primitive).
        V2Expr::Field { base, field, .. } => {
            !sim && matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "self") && is_state(field)
        }
        _ => false,
    };
    fn value(e: &V2Expr, place: &dyn Fn(&V2Expr) -> bool, is_const: &dyn Fn(&str) -> bool) -> bool {
        match e {
            V2Expr::Int(..) | V2Expr::Path(..) => true,
            V2Expr::Ident(_, n) => is_const(n),
            V2Expr::Index { .. } | V2Expr::Field { .. } => place(e),
            V2Expr::Unary {
                op: V2UnaryOp::Neg,
                inner,
                ..
            } => value(inner, place, is_const),
            V2Expr::Binary { lhs, op, rhs, .. } => {
                matches!(
                    op,
                    V2BinOp::Add
                        | V2BinOp::Sub
                        | V2BinOp::Mul
                        | V2BinOp::BitAnd
                        | V2BinOp::BitOr
                        | V2BinOp::BitXor
                ) && value(lhs, place, is_const)
                    && value(rhs, place, is_const)
            }
            _ => false,
        }
    }
    let V2Stmt::Assign {
        target,
        op,
        value: v,
        ..
    } = s
    else {
        return false;
    };
    place(target)
        && matches!(
            op,
            V2AssignOp::Set
                | V2AssignOp::Add
                | V2AssignOp::Sub
                | V2AssignOp::Mul
                | V2AssignOp::BitAnd
                | V2AssignOp::BitOr
                | V2AssignOp::BitXor
        )
        && value(v, &place, is_const)
        && print_expr(target).is_none_or(|t| print_expr(v).is_none_or(|v| t != v))
}

/// Whether `e` reads a place (`self.x`, `temp[0]`, a local) or calls: a value that is
/// not a constant. A bare name may be a `const`, so it does not count.
/// Whether `e` is one test, or `a && b` of two tests (each maybe negated).
fn one_or_two_tests(e: &V2Expr) -> bool {
    fn test(e: &V2Expr) -> bool {
        match e {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => test(inner),
            V2Expr::Binary { op, .. } => flipped(*op).is_some() || *op == V2BinOp::FlagTest,
            V2Expr::Ident(..)
            | V2Expr::Field { .. }
            | V2Expr::Index { .. }
            | V2Expr::Call { .. }
            | V2Expr::MethodCall { .. } => true,
            _ => false,
        }
    }
    match e {
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And,
            rhs,
            ..
        } => test(lhs) && test(rhs),
        other => test(other),
    }
}

/// Whether a condition's tests may fold to a constant: a `bool` literal, or a comparison
/// or flag test reading no place, in its `!` / `&&` / `||` structure. (A literal inside a
/// call's arguments does not make the call's test fold.)
fn may_fold(e: &V2Expr) -> bool {
    match e {
        V2Expr::Bool(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => may_fold(inner),
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And | V2BinOp::Or,
            rhs,
            ..
        } => may_fold(lhs) || may_fold(rhs),
        V2Expr::Binary { lhs, op, rhs, .. }
            if flipped(*op).is_some() || *op == V2BinOp::FlagTest =>
        {
            !(reads_a_place(lhs) || reads_a_place(rhs))
        }
        _ => false,
    }
}

fn reads_a_place(e: &V2Expr) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        found |= matches!(
            x,
            V2Expr::Field { .. }
                | V2Expr::Index { .. }
                | V2Expr::Call { .. }
                | V2Expr::MethodCall { .. }
        );
    });
    found
}

/// `word[N]` literal indices in `.air` text: `(word, N)` for decimal and hex `N`.
fn raw_index_words(code: &str) -> Vec<(&str, i64)> {
    let mut out = Vec::new();
    for (pos, _) in code.match_indices('[') {
        // Identifier bytes are ASCII, so the byte after the last other byte starts a char.
        let word_start = code.as_bytes()[..pos]
            .iter()
            .rposition(|&b| !(b.is_ascii_alphanumeric() || b == b'_'))
            .map_or(0, |n| n + 1);
        let word = &code[word_start..pos];
        let Some(len) = code[pos + 1..].find(']') else {
            continue;
        };
        if let Some(n) = parse_air_int(code[pos + 1..pos + 1 + len].trim())
            && !word.is_empty()
        {
            out.push((word, n));
        }
    }
    out
}

/// An `.air` integer literal: decimal or `0x` hex, `_` separators allowed.
fn parse_air_int(text: &str) -> Option<i64> {
    let text = text.replace('_', "");
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The `$Local:N` / `$TimeLocal:N` tokens of a string: `(token as written, N)`. The game's
/// loader may read `¡` as `o` and `Õ` as `'` (as the MIR's `strings_read` does), so a
/// `$L¡cal:N` is one too.
fn local_tokens(text: &str) -> Vec<(String, usize)> {
    let loaded = text.replace('\u{a1}', "o").replace('\u{d5}', "'");
    let mut out = Vec::new();
    for prefix in ["$Local:", "$TimeLocal:"] {
        for (pos, _) in loaded.match_indices(prefix) {
            let digits: String = loaded[pos + prefix.len()..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if let Ok(n) = digits.parse() {
                // The mapping is char for char: the written token is at the same chars.
                let at = loaded[..pos].chars().count();
                let len = prefix.len() + digits.len();
                out.push((text.chars().skip(at).take(len).collect(), n));
            }
        }
    }
    out
}

/// The v2 `let` an `.air` local name lowers from (`__v_count_3` -> `count`).
fn let_source_name(air: &str) -> Option<&str> {
    let rest = air.strip_prefix("__v_")?;
    let (name, id) = rest.rsplit_once('_')?;
    (!name.is_empty() && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(name)
}

/// What a crowded frame's locals are, largest groups first (`None` when no group
/// repeats), e.g. "12 × `ingredient`".
fn local_culprits(frame: &AirFrame) -> Option<String> {
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    for slot in &frame.slots[frame.raw_slots..] {
        let base = let_source_name(slot).map_or_else(
            || match slot.rsplit_once('_') {
                Some((head, id)) if id.bytes().all(|b| b.is_ascii_digit()) => {
                    format!("`{head}` temporaries")
                }
                _ => format!("`{slot}`"),
            },
            |name| format!("`{name}`"),
        );
        *groups.entry(base).or_default() += 1;
    }
    let mut parts: Vec<(usize, String)> = groups
        .into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(name, n)| (n, format!("{n} × {name}")))
        .collect();
    parts.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut shown: Vec<String> = parts.into_iter().take(3).map(|(_, p)| p).collect();
    if frame.raw_slots > 0 {
        shown.insert(
            0,
            format!(
                "{} raw slot(s) up to `local[{}]` before the named locals",
                frame.raw_slots,
                frame.raw_slots - 1
            ),
        );
    }
    (!shown.is_empty()).then(|| shown.join(", "))
}

/// The frames of a lowered `.air` file's trees. Named locals take slots in declaration
/// order after the highest explicit `local[N]` (`.air` lowering's rule). Other forms can
/// reserve slots too (numeric primitive locals), so the caller keeps a frame only when
/// the compiled tree has exactly as many locals ([`verified_frames`]).
fn parse_air_frames(air: &str) -> Vec<AirFrame> {
    fn header(line: &str) -> Option<(u16, String, Option<usize>)> {
        let mut parts = line.splitn(3, ' ');
        let word = parts.next()?;
        let id = parts.next()?.parse().ok()?;
        let rest = parts.next()?;
        if !word.bytes().all(|b| b.is_ascii_lowercase()) || !rest.trim_end().ends_with('{') {
            return None;
        }
        let label = rest.strip_prefix('"')?;
        // The label's closing quote: a `\"` inside it is part of the label.
        let bytes = label.as_bytes();
        let mut end = 0;
        while end < bytes.len() && bytes[end] != b'"' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        if end >= bytes.len() {
            return None;
        }
        let args = label
            .get(end + 1..)?
            .split_once("args:")
            .and_then(|(_, r)| {
                let r = r.trim_start();
                r[..r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len())]
                    .parse()
                    .ok()
            });
        // The label as the source wrote it: `\x` is `x`.
        let mut decoded = String::new();
        let mut chars = label.get(..end)?.chars();
        while let Some(c) = chars.next() {
            decoded.push(if c == '\\' { chars.next()? } else { c });
        }
        Some((id, decoded, args))
    }
    fn frame(id: u16, label: String, args: Option<usize>, body: &str) -> Option<AirFrame> {
        let code = strip_air_comments(body);
        let mut lets = Vec::new();
        let mut explicit: Option<usize> = None;
        let mut prev: Option<&str> = None;
        let bytes = code.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            if c == b'"' {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
                prev = None;
                continue;
            }
            if c.is_ascii_alphabetic() || c == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &code[start..i];
                if word == "local" && code[i..].trim_start().starts_with('[') {
                    let rest = &code[i..].trim_start()[1..];
                    let inner = rest.split(']').next().unwrap_or("").trim();
                    match parse_air_int(inner).map(usize::try_from) {
                        // A frame holds at most 255 locals; anything else is the
                        // compiler's to reject.
                        Some(Ok(n)) if n < 256 => explicit = Some(explicit.map_or(n, |m| m.max(n))),
                        _ => return None,
                    }
                    prev = None;
                    continue;
                }
                if matches!(prev, Some("let" | "local")) {
                    lets.push(word.to_owned());
                    prev = None;
                } else {
                    prev = Some(word);
                }
                continue;
            }
            if !c.is_ascii_whitespace() {
                prev = None;
            }
            i += 1;
        }
        let raw_slots = explicit.map_or(0, |m| m + 1);
        let slots = (0..raw_slots)
            .map(|n| format!("local[{n}]"))
            .chain(lets)
            .collect();
        Some(AirFrame {
            id,
            label,
            slots,
            raw_slots,
            args,
        })
    }
    let mut out = Vec::new();
    let mut current: Option<(u16, String, Option<usize>, String)> = None;
    for line in air.lines() {
        if let Some((_, _, _, body)) = &mut current {
            if line == "}" {
                let (id, label, args, body) = current.take().expect("open tree");
                out.extend(frame(id, label, args, &body));
            } else {
                body.push_str(line);
                body.push('\n');
            }
        } else if let Some((id, label, args)) = header(line) {
            current = Some((id, label, args, String::new()));
        }
    }
    out
}

/// Keeps the frames whose slot count is the compiled tree's local count, so a slot
/// layout the scan got wrong (a reserved slot it does not see, `#[frame(locals = )]`) is
/// dropped rather than trusted.
fn verified_frames(
    frames: BTreeMap<String, Vec<AirFrame>>,
    compiled: Option<&[crate::compile::CompiledObject]>,
) -> BTreeMap<String, Vec<AirFrame>> {
    let single = frames.len() == 1;
    frames
        .into_iter()
        .map(|(name, list)| {
            let obj = compiled.and_then(|objects| {
                objects
                    .iter()
                    .find(|o| o.name == name)
                    .or_else(|| objects.first().filter(|_| single && objects.len() == 1))
            });
            let kept = list
                .into_iter()
                .filter(|f| {
                    obj.is_some_and(|o| {
                        o.behaviors
                            .values()
                            .any(|b| b.id == f.id && usize::from(b.locals) == f.slots.len())
                    })
                })
                .collect();
            (name, kept)
        })
        .collect()
}

/// Expands a lint input's objects, or `None` when it does not expand on its own.
/// The file's objects as `check` lowers them, or where lowering stopped (`None` when the
/// error has no place).
fn expand_for_lint(
    input: &LintInput,
) -> std::result::Result<Vec<crate::v2::ExpandedV2Object>, Option<Span>> {
    let lowered = match pack_config(input) {
        // The file as the linter read it (`input.source`), not read again: the byte checks
        // build edits of that text, so the baseline must be built from it too.
        Some(config) => config.and_then(|(label, config)| {
            crate::v2::resolve_v2_source(&label, &input.source, &config)
                .and_then(|resolved| crate::v2::lower_resolved_module(&resolved))
        }),
        None => crate::v2::expand_v2_source_to_objects(
            &input.name,
            &input.source,
            &crate::v2::PackResolverConfig::default(),
        ),
    };
    lowered.map_err(|e| e.span)
}

// ---------------------------------------------------------------------------------------
// Shared structured autofix engine
// ---------------------------------------------------------------------------------------

/// Scans `!(lhs op rhs)` starting at token `bang_idx` (before `limit_idx`) and returns the
/// flipped comparison [`TextEdit`] along with the closing `)` token index, or `None` when the
/// parenthesized expression is not a single plain comparison or contains a comment.
pub(crate) fn find_negated_comparison_edit(
    source: &str,
    tokens: &[crate::v2::lexer::Token],
    offset_of: &dyn Fn(Span) -> Option<usize>,
    bang_idx: usize,
    limit_idx: usize,
) -> Option<(TextEdit, usize)> {
    let limit = limit_idx.min(tokens.len());
    if bang_idx + 2 >= limit
        || tokens[bang_idx].kind != TokenKind::Bang
        || tokens[bang_idx + 1].kind != TokenKind::LParen
    {
        return None;
    }
    let mut depth = 0i32;
    let mut op: Option<(usize, &'static str)> = None;
    let mut close = None;
    for (k, t) in tokens.iter().enumerate().take(limit).skip(bang_idx + 2) {
        match &t.kind {
            TokenKind::LParen | TokenKind::LBracket => depth += 1,
            TokenKind::RParen if depth == 0 => {
                close = Some(k);
                break;
            }
            TokenKind::RParen | TokenKind::RBracket => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            TokenKind::EqEq
            | TokenKind::BangEq
            | TokenKind::Lt
            | TokenKind::Gt
            | TokenKind::LtEq
            | TokenKind::GtEq
                if depth == 0 =>
            {
                if op.is_some() {
                    return None;
                }
                let flipped = match t.kind {
                    TokenKind::EqEq => "!=",
                    TokenKind::BangEq => "==",
                    TokenKind::Lt => ">=",
                    TokenKind::Gt => "<=",
                    TokenKind::LtEq => ">",
                    _ => "<",
                };
                op = Some((k, flipped));
            }
            TokenKind::AndAnd
            | TokenKind::OrOr
            | TokenKind::Bang
            | TokenKind::LBrace
            | TokenKind::RBrace
            | TokenKind::Semicolon
            | TokenKind::Eof
                if depth == 0 =>
            {
                return None;
            }
            _ => {}
        }
    }
    let (close, (at, flipped)) = (close?, op?);
    if at <= bang_idx + 2 || at + 1 >= close {
        return None;
    }
    let bang = offset_of(tokens[bang_idx].span)?;
    let lhs_start = offset_of(tokens[bang_idx + 2].span)?;
    let op_start = offset_of(tokens[at].span)?;
    let op_end = offset_of(tokens[at + 1].span)?;
    let close_at = offset_of(tokens[close].span)?;
    if bang > close_at
        || source.get(bang..=bang) != Some("!")
        || source.get(close_at..=close_at) != Some(")")
        || source.get(bang..close_at + 1).is_none_or(has_comment)
    {
        return None;
    }
    let lhs = source.get(lhs_start..op_start)?.trim();
    let rhs = source.get(op_end..close_at)?.trim();
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    Some((
        TextEdit {
            start: bang,
            end: close_at + 1,
            replacement: format!("{lhs} {flipped} {rhs}"),
        },
        close,
    ))
}

fn edits_conflict(a: &TextEdit, b: &TextEdit) -> bool {
    if a == b {
        return false;
    }
    (a.start < b.end && b.start < a.end) || (a.start == b.start && a.end == b.end)
}

fn select_non_overlapping_fix_indices(fixes: &[&LintFix]) -> Vec<usize> {
    let mut candidates: Vec<(usize, usize, usize)> = Vec::new();
    for (idx, fix) in fixes.iter().enumerate() {
        if fix.edits.is_empty() {
            continue;
        }
        let mut valid = true;
        for (i, a) in fix.edits.iter().enumerate() {
            if a.start > a.end {
                valid = false;
                break;
            }
            for b in &fix.edits[i + 1..] {
                if edits_conflict(a, b) {
                    valid = false;
                    break;
                }
            }
            if !valid {
                break;
            }
        }
        if !valid {
            continue;
        }
        let min_start = fix.edits.iter().map(|e| e.start).min().unwrap_or(0);
        let max_end = fix.edits.iter().map(|e| e.end).max().unwrap_or(0);
        candidates.push((min_start, max_end, idx));
    }
    // Earliest edit first; widest span first so outer rewrites win over inner ones in pass 1.
    candidates.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let mut chosen: Vec<usize> = Vec::new();
    let mut accepted_edits: Vec<&TextEdit> = Vec::new();
    for (_, _, idx) in candidates {
        let fix = fixes[idx];
        let clashes = fix
            .edits
            .iter()
            .any(|e| accepted_edits.iter().any(|a| edits_conflict(e, a)));
        if !clashes {
            chosen.push(idx);
            accepted_edits.extend(&fix.edits);
        }
    }
    chosen
}

/// Selects a deterministic, non-overlapping subset of [`LintFix`]es suitable for one pass
/// (earliest span first, widest span first so outer rewrites win and inner ones are
/// rediscovered on the next fixed-point pass).
#[must_use]
pub fn select_non_overlapping_fixes<'a>(fixes: &[&'a LintFix]) -> Vec<&'a LintFix> {
    select_non_overlapping_fix_indices(fixes)
        .into_iter()
        .map(|i| fixes[i])
        .collect()
}

/// Parses a single `use a::b::Item;` line into `(["a", "b"], "Item")`.
fn parse_single_use_line(line: &str) -> Option<(Vec<&str>, &str)> {
    let inner = line.trim().strip_prefix("use ")?.strip_suffix(';')?.trim();
    let (mod_part, item) = inner.rsplit_once("::")?;
    let item = item.trim();
    if item.is_empty() || item.contains('{') || item.contains(' ') {
        return None;
    }
    let module: Vec<&str> = mod_part.split("::").map(str::trim).collect();
    if module.is_empty() || module.iter().any(|s| s.is_empty()) {
        return None;
    }
    Some((module, item))
}

fn import_already_present(
    text: &str,
    parsed_uses: Option<&[crate::v2::ast::UseDecl]>,
    import_line: &str,
) -> bool {
    let trimmed = import_line.trim();
    if text.lines().any(|l| l.trim() == trimmed) {
        return true;
    }
    let Some(uses) = parsed_uses else {
        return false;
    };
    let Some((module, item)) = parse_single_use_line(trimmed) else {
        return false;
    };
    uses.iter().any(|u| {
        u.module_path.len() == module.len()
            && u.module_path
                .iter()
                .zip(&module)
                .all(|(a, b)| a.as_str() == *b)
            && u.items
                .iter()
                .any(|i| i.name == "*" || (i.name == item && i.alias.is_none()))
    })
}

fn skip_blank_lines(text: &str) -> usize {
    text.split_inclusive('\n')
        .take_while(|l| l.trim().is_empty())
        .map(str::len)
        .sum()
}

/// Where the body `body` names each local a draw may fill (see [`FileLinter::draw_sites`]):
/// by name, each at its `(line, column)` and whether it only writes it there (`c = <value not
/// naming c>` or a draw into it); each `let` of a name as `let <name>` (a `let c: i16;` at its
/// line, writing; any other binding twice, reading), and as `slot <name>` when pinned to a
/// frame word. Also whether the body has a `raw { }` block, which may name any local.
fn draw_sites(body: &[V2Stmt]) -> (DrawSites, bool) {
    fn names(e: &V2Expr, k: &str) -> bool {
        let mut found = false;
        walk_expr(e, &mut |x| found |= is_ident(x, k));
        found
    }
    let mut sites: DrawSites = BTreeMap::new();
    let mut opaque = false;
    walk_stmts(body, &mut |s| {
        let mut writes: BTreeSet<usize> = BTreeSet::new();
        match s {
            V2Stmt::RawAir { .. } => opaque = true,
            V2Stmt::LetUninit {
                span, name, slot, ..
            } => {
                let mut mark = |k: String| sites.entry(k).or_default().push((span.line, 0, true));
                mark(format!("let {name}"));
                if slot.is_some() {
                    mark(format!("slot {name}"));
                }
            }
            V2Stmt::Let { name, .. }
            | V2Stmt::LetSome { name, .. }
            | V2Stmt::IfLetSome { name, .. }
            | V2Stmt::ForEach { binding: name, .. } => {
                let e = sites.entry(format!("let {name}")).or_default();
                e.push((0, 0, false));
                e.push((0, 0, false));
            }
            V2Stmt::Assign {
                target: target @ V2Expr::Ident(_, n),
                op: V2AssignOp::Set,
                value,
                ..
            } if !names(value, n) => {
                writes.insert(addr(target));
            }
            _ => {}
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Call { callee, args, .. } = x
                    && is_ident(callee, "random")
                    && let [cell, range] = args.as_slice()
                    && let V2Expr::MutRef { inner, .. } = &cell.value
                    && let V2Expr::Ident(_, n) = inner.as_ref()
                    && !names(&range.value, n)
                {
                    writes.insert(addr(inner.as_ref()));
                }
                if let V2Expr::Ident(at, n) = x {
                    let write = writes.contains(&addr(x));
                    sites
                        .entry(n.clone())
                        .or_default()
                        .push((at.line, at.column, write));
                }
            });
        }
    });
    for v in sites.values_mut() {
        v.sort_unstable();
    }
    (sites, opaque)
}

/// How many times `e` names `temp[k]`.
fn temp_mentions(e: &V2Expr, k: u8) -> usize {
    let mut n = 0;
    walk_expr(e, &mut |x| n += usize::from(is_temp_index(x, k)));
    n
}

fn is_temp_index(e: &V2Expr, k: u8) -> bool {
    matches!(e, V2Expr::Index { base, index, .. }
        if is_ident(base, "temp") && matches!(index.as_ref(), V2Expr::Int(_, n) if *n == i64::from(k)))
}

/// Whether `s` (with its nested bodies) names `temp[k]`, or holds a `raw { }` block.
fn stmt_names_temp(s: &V2Stmt, k: u8) -> bool {
    let mut found = false;
    walk_stmts(std::slice::from_ref(s), &mut |t| {
        found |= matches!(t, V2Stmt::RawAir { .. })
            || stmt_exprs(t).into_iter().any(|e| temp_mentions(e, k) > 0);
    });
    found
}

/// Whether `list` reads `temp[k]` nowhere before a statement of its own that overwrites it
/// whole (`temp[k] = <value not naming it>;`, or a draw into it). Statements before that one
/// may not name it at all.
fn temp_unread_until_written(list: &[V2Stmt], k: u8) -> bool {
    for s in list {
        let whole_write = match s {
            V2Stmt::Assign {
                target,
                op: V2AssignOp::Set,
                value,
                ..
            } => is_temp_index(target, k) && temp_mentions(value, k) == 0,
            V2Stmt::Expr { expr, .. } => {
                let call = match expr {
                    V2Expr::Try { inner, .. } => inner.as_ref(),
                    e => e,
                };
                matches!(call, V2Expr::Call { callee, args, .. }
                    if is_ident(callee, "random")
                        && matches!(args.as_slice(), [cell, range]
                            if matches!(&cell.value, V2Expr::MutRef { inner, .. } if is_temp_index(inner, k))
                                && temp_mentions(&range.value, k) == 0))
            }
            _ => false,
        };
        if whole_write {
            return true;
        }
        if stmt_names_temp(s, k) {
            return false;
        }
    }
    true
}

/// The `use` block after adding `added` to `existing` (whole `use` lines, in file order). The
/// existing lines keep their order, since the loader binds imports in order (a glob skips a name
/// an earlier line bound, and a later explicit import of a name a glob bound is a duplicate).
/// Each added single-name import of a module is folded into that module's first plain import
/// (`use std::sim::is_child;` into `use std::sim::{is_adult, is_pet};` reads `use
/// std::sim::{is_adult, is_child, is_pet};`, names sorted). The other added lines follow, sorted,
/// one line per module. Lines with an alias, a glob or a nested group are kept as written. A
/// block with no glob, whose order binds nothing differently, is sorted.
fn merge_use_lines(existing: &[&str], added: &BTreeSet<&str>) -> Vec<String> {
    let plain = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let parse = |l: &str| -> Option<(String, Vec<String>)> {
        let path = l.strip_prefix("use ")?.strip_suffix(';')?.trim();
        let (module, tail) = path.rsplit_once("::")?;
        let names: Vec<String> = match tail.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
            Some(group) => group
                .split(',')
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .collect(),
            None => vec![tail.to_owned()],
        };
        (module
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
            && !names.is_empty()
            && names.iter().all(|n| plain(n)))
        .then(|| (module.to_owned(), names))
    };
    let render = |module: &str, names: &BTreeSet<String>| -> String {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        if names.len() == 1 {
            format!("use {module}::{};", names[0])
        } else {
            format!("use {module}::{{{}}};", names.join(", "))
        }
    };
    // Each line, with its module and names where it is a plain import.
    type UseLine = (String, Option<(String, BTreeSet<String>)>);
    let mut lines: Vec<UseLine> = existing
        .iter()
        .map(|l| {
            let parsed = parse(l).map(|(m, names)| (m, names.into_iter().collect()));
            ((*l).to_owned(), parsed)
        })
        .collect();
    let mut merged = vec![false; lines.len()];
    let mut new_groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut new_other: BTreeSet<String> = BTreeSet::new();
    for l in added {
        match parse(l) {
            Some((module, names)) if names.len() == 1 => {
                if let Some(i) = lines
                    .iter()
                    .position(|(_, p)| p.as_ref().is_some_and(|(m, _)| *m == module))
                {
                    if let Some((_, set)) = lines[i].1.as_mut() {
                        set.extend(names);
                    }
                    merged[i] = true;
                } else {
                    new_groups.entry(module).or_default().extend(names);
                }
            }
            _ => {
                new_other.insert((*l).to_owned());
            }
        }
    }
    let mut out: Vec<String> = lines
        .iter_mut()
        .zip(&merged)
        .map(|((line, parsed), &m)| match (m, parsed) {
            (true, Some((module, names))) => render(module, names),
            _ => std::mem::take(line),
        })
        .collect();
    let mut tail: BTreeSet<String> = new_other;
    tail.extend(new_groups.iter().map(|(m, names)| render(m, names)));
    out.extend(tail);
    // Only a glob makes the order matter: without one, the block is sorted.
    if !out.iter().any(|l| l.contains('*')) {
        out.sort();
        out.dedup();
    }
    out
}

/// Inserts any missing `use ...;` lines into `text`'s top `use` block (or creates one after
/// file-header comments), returning `(updated_source, imports_added)`.
fn insert_imports_dedup(text: &str, imports: &BTreeSet<&str>) -> (String, usize) {
    if imports.is_empty() {
        return (text.to_owned(), 0);
    }
    let parsed = parse_v2_file(text).ok();
    let parsed_uses = parsed.as_ref().map(|f| f.uses.as_slice());
    let missing: Vec<&str> = imports
        .iter()
        .copied()
        .filter(|line| !import_already_present(text, parsed_uses, line))
        .collect();
    if missing.is_empty() {
        return (text.to_owned(), 0);
    }
    let added = missing.len();
    let comment_end: usize = text
        .split_inclusive('\n')
        .take_while(|l| l.starts_with("//"))
        .map(str::len)
        .sum();
    let after_comments = &text[comment_end..];
    let blank_after_comments = skip_blank_lines(after_comments);
    let block = comment_end + blank_after_comments;
    let has_use_block = text[block..].lines().next().is_some_and(|l| {
        let l = l.trim_end();
        l.starts_with("use ") && l.ends_with(';')
    });
    // Only keep leading `//` lines above the inserted `use` block when they are separated by a
    // blank line, are followed by an existing `use` block, or are file-level `//!` lines. This
    // avoids detaching a line-level `// antics-lint: allow(...)` from the first item.
    let header = if has_use_block || blank_after_comments > 0 {
        comment_end
    } else {
        text.split_inclusive('\n')
            .take_while(|l| l.starts_with("//!"))
            .map(str::len)
            .sum()
    };
    let rest = &text[header..];
    let block = header + skip_blank_lines(rest);
    let added_lines: BTreeSet<&str> = missing.iter().copied().collect();
    let mut existing: Vec<&str> = Vec::new();
    let mut end = block;
    if has_use_block {
        for line in text[block..].split_inclusive('\n') {
            let l = line.trim_end();
            if !(l.starts_with("use ") && l.ends_with(';')) {
                break;
            }
            if !existing.contains(&l) {
                existing.push(l);
            }
            end += line.len();
        }
    }
    let uses = merge_use_lines(&existing, &added_lines);
    let mut out = text[..header].to_owned();
    if header > 0 {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    for line in uses {
        out.push_str(&line);
        out.push('\n');
    }
    if !text[end..].is_empty() && !text[end..].starts_with('\n') && !text[end..].starts_with("\r\n")
    {
        out.push('\n');
    }
    out.push_str(&text[end..]);
    (out, added)
}

/// Applies `fixes` to `source` without running the formatter (used by trial compiles and the
/// decompiler). Validates UTF-8 char boundaries and rejects overlapping edits.
pub fn apply_fix_plan_raw(source: &str, fixes: &[&LintFix]) -> Result<AppliedFixPlan> {
    let mut edits: Vec<&TextEdit> = Vec::new();
    let mut imports: BTreeSet<&str> = BTreeSet::new();
    for fix in fixes {
        for edit in &fix.edits {
            if edit.start > edit.end || edit.end > source.len() {
                return Err(Error::new(format!(
                    "lint fix span {}..{} is out of bounds for source length {}",
                    edit.start,
                    edit.end,
                    source.len()
                )));
            }
            if !source.is_char_boundary(edit.start) || !source.is_char_boundary(edit.end) {
                return Err(Error::new(format!(
                    "lint fix span {}..{} is not on a UTF-8 character boundary",
                    edit.start, edit.end
                )));
            }
            edits.push(edit);
        }
        for imp in &fix.imports {
            let trimmed = imp.trim();
            if !trimmed.is_empty() {
                imports.insert(trimmed);
            }
        }
    }
    edits.sort_by(|a, b| (a.start, a.end, &a.replacement).cmp(&(b.start, b.end, &b.replacement)));
    edits.dedup();
    if edits
        .windows(2)
        .any(|w| w[1].start < w[0].end || (w[0].start == w[1].start && w[0].end == w[1].end))
    {
        return Err(Error::new("overlapping lint fix edits"));
    }
    let edits_applied = edits.len();
    let mut out = source.to_owned();
    for edit in edits.iter().rev() {
        out.replace_range(edit.start..edit.end, &edit.replacement);
    }
    let (out, imports_added) = insert_imports_dedup(&out, &imports);
    Ok(AppliedFixPlan {
        source: out,
        edits_applied,
        imports_added,
    })
}

/// Applies `fixes` to `source` and formats the result with [`crate::v2::fmt::format_v2_source`]
/// whenever at least one edit or import was applied.
pub fn apply_fix_plan(source: &str, fixes: &[&LintFix]) -> Result<AppliedFixPlan> {
    let mut plan = apply_fix_plan_raw(source, fixes)?;
    if plan.edits_applied > 0 || plan.imports_added > 0 {
        plan.source = crate::v2::fmt::format_v2_source(&plan.source)?;
    }
    Ok(plan)
}

fn compile_v2_input_bytes(input: &LintInput) -> Option<Vec<Vec<u8>>> {
    if parse_v2_file(&input.source).is_err() {
        return None;
    }
    let objects = expand_for_lint(input).ok()?;
    let mut out = Vec::with_capacity(objects.len());
    for obj in objects {
        let compiled = crate::v2::compile_expanded_v2_object_for_check(obj).ok()?;
        out.push(compiled.iff_bytes);
    }
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FixVerifyMode {
    /// Candidate must parse, format, and compile cleanly.
    Compiles,
    /// Candidate must parse, format, compile, and produce byte-for-byte identical IFFs.
    SameBytes,
}

/// Whether a mechanical lint rule promises exact compiled-IFF byte preservation.
/// `negated_comparison` and `redundant_bool_return` intentionally change compiled nodes while
/// preserving semantics, so they run in a separate compile-checked phase after byte-preserving
/// fixes converge.
fn fix_must_preserve_bytes(rule: &str) -> bool {
    !matches!(rule, NEGATED_COMPARISON | REDUNDANT_BOOL_RETURN)
}

const AUTOFIX_BISECT_BUDGET: usize = 32;

/// Applies a batch of candidate fixes to `input` with parse, format, and compile validation.
/// If the full non-overlapping batch fails validation, it bisects the batch so every valid fix
/// is kept and any invalid fix is rolled back.
///
/// Returns `(applied_plan, applied_indices, rejected_count)`.
pub fn apply_verified_fixes(
    input: &LintInput,
    fixes: &[&LintFix],
) -> Result<(AppliedFixPlan, Vec<usize>, usize)> {
    apply_verified_fixes_with_mode(input, fixes, FixVerifyMode::Compiles)
}

fn apply_verified_fixes_with_mode(
    input: &LintInput,
    fixes: &[&LintFix],
    mode: FixVerifyMode,
) -> Result<(AppliedFixPlan, Vec<usize>, usize)> {
    let selected = select_non_overlapping_fix_indices(fixes);
    if selected.is_empty() {
        return Ok((
            AppliedFixPlan {
                source: input.source.clone(),
                edits_applied: 0,
                imports_added: 0,
            },
            Vec::new(),
            0,
        ));
    }
    let baseline_bytes = match mode {
        FixVerifyMode::Compiles => None,
        FixVerifyMode::SameBytes => {
            let Some(bytes) = compile_v2_input_bytes(input) else {
                return Ok((
                    AppliedFixPlan {
                        source: input.source.clone(),
                        edits_applied: 0,
                        imports_added: 0,
                    },
                    Vec::new(),
                    selected.len(),
                ));
            };
            Some(bytes)
        }
    };
    let try_batch = |indices: &[usize]| -> Option<AppliedFixPlan> {
        let batch: Vec<&LintFix> = indices.iter().map(|&i| fixes[i]).collect();
        let plan = apply_fix_plan(&input.source, &batch).ok()?;
        if plan.edits_applied == 0 && plan.imports_added == 0 {
            return Some(plan);
        }
        let candidate = LintInput {
            name: input.name.clone(),
            source: plan.source.clone(),
            path: input.path.clone(),
            pack_dir: input.pack_dir.clone(),
        };
        let compiled_bytes = compile_v2_input_bytes(&candidate)?;
        if let Some(expected) = &baseline_bytes
            && &compiled_bytes != expected
        {
            return None;
        }
        Some(plan)
    };
    if let Some(plan) = try_batch(&selected) {
        return Ok((plan, selected, 0));
    }
    // Bisect incrementally so the final kept set is guaranteed to pass together.
    fn keep_valid(
        kept: &mut Vec<usize>,
        part: &[usize],
        try_batch: &dyn Fn(&[usize]) -> Option<AppliedFixPlan>,
        budget: &mut usize,
    ) {
        if part.is_empty() || *budget == 0 {
            return;
        }
        *budget -= 1;
        let mut trial = kept.clone();
        trial.extend_from_slice(part);
        if try_batch(&trial).is_some() {
            kept.extend_from_slice(part);
            return;
        }
        if part.len() == 1 {
            return;
        }
        let (a, b) = part.split_at(part.len() / 2);
        keep_valid(kept, a, try_batch, budget);
        keep_valid(kept, b, try_batch, budget);
    }
    let mut kept = Vec::new();
    let mut budget = AUTOFIX_BISECT_BUDGET;
    keep_valid(&mut kept, &selected, &try_batch, &mut budget);
    let rejected = selected.len() - kept.len();
    if kept.is_empty() {
        return Ok((
            AppliedFixPlan {
                source: input.source.clone(),
                edits_applied: 0,
                imports_added: 0,
            },
            Vec::new(),
            rejected,
        ));
    }
    let Some(plan) = try_batch(&kept) else {
        return Ok((
            AppliedFixPlan {
                source: input.source.clone(),
                edits_applied: 0,
                imports_added: 0,
            },
            Vec::new(),
            selected.len(),
        ));
    };
    Ok((plan, kept, rejected))
}

/// Runs bounded fixed-point automated lint fixes (`MachineApplicable` only) across `inputs`,
/// enforcing exact compiled-IFF byte preservation for all byte-preserving rules (before
/// applying semantic-only rewrites such as `negated_comparison` / `redundant_bool_return`)
/// and formatting modified files. Returns per-file outcomes and the final post-fix diagnostics.
pub fn fix_v2_inputs(inputs: &[LintInput]) -> Result<(Vec<LintFixOutcome>, Vec<LintDiagnostic>)> {
    let mut unique_names = BTreeSet::new();
    for inp in inputs {
        if !unique_names.insert(inp.name.as_str()) {
            return Err(Error::new(format!(
                "duplicate lint input name '{}' passed to fix_v2_inputs",
                inp.name
            )));
        }
    }
    let mut current: Vec<LintInput> = inputs.to_vec();
    let mut outcomes: Vec<LintFixOutcome> = inputs
        .iter()
        .map(|i| LintFixOutcome {
            name: i.name.clone(),
            original_source: i.source.clone(),
            fixed_source: i.source.clone(),
            changed: false,
            passes: 0,
            fixes_applied: 0,
            edits_applied: 0,
            imports_added: 0,
            fixes_skipped: 0,
            applied_rules: Vec::new(),
        })
        .collect();
    let mut seen: Vec<BTreeSet<String>> = inputs
        .iter()
        .map(|i| BTreeSet::from([i.source.clone()]))
        .collect();

    for _pass in 0..MAX_FIX_PASSES {
        let diags = lint_v2_sources(&current)?;
        let mut by_file: BTreeMap<&str, Vec<&LintDiagnostic>> = BTreeMap::new();
        for d in &diags {
            if let Some(fix) = &d.fix
                && fix.applicability == Applicability::MachineApplicable
            {
                by_file.entry(d.file.as_str()).or_default().push(d);
            }
        }
        let mut any_changed = false;
        for (i, inp) in current.iter_mut().enumerate() {
            let Some(file_diags) = by_file.get(inp.name.as_str()) else {
                outcomes[i].fixes_skipped = 0;
                continue;
            };
            let byte_diags: Vec<&LintDiagnostic> = file_diags
                .iter()
                .copied()
                .filter(|d| fix_must_preserve_bytes(d.rule))
                .collect();
            let semantic_diags: Vec<&LintDiagnostic> = file_diags
                .iter()
                .copied()
                .filter(|d| !fix_must_preserve_bytes(d.rule))
                .collect();

            let mut file_skipped = 0usize;
            let mut file_changed = false;
            // Phase A: byte-preserving rules verified against exact baseline IFF bytes.
            if !byte_diags.is_empty() {
                let fixes: Vec<&LintFix> =
                    byte_diags.iter().filter_map(|d| d.fix.as_ref()).collect();
                let rules: Vec<&'static str> = byte_diags
                    .iter()
                    .filter(|d| d.fix.is_some())
                    .map(|d| d.rule)
                    .collect();
                let (plan, kept, rejected) =
                    apply_verified_fixes_with_mode(inp, &fixes, FixVerifyMode::SameBytes)?;
                file_skipped += rejected;
                if !kept.is_empty() && plan.source != inp.source && !seen[i].contains(&plan.source)
                {
                    seen[i].insert(plan.source.clone());
                    inp.source = plan.source;
                    outcomes[i].fixed_source = inp.source.clone();
                    outcomes[i].changed = true;
                    outcomes[i].passes += 1;
                    outcomes[i].fixes_applied += kept.len();
                    outcomes[i].edits_applied += plan.edits_applied;
                    outcomes[i].imports_added += plan.imports_added;
                    for idx in kept {
                        outcomes[i].applied_rules.push(rules[idx]);
                    }
                    file_changed = true;
                    any_changed = true;
                }
            }
            // Phase B: intentionally byte-changing semantic rules run once Phase A has no
            // further changes on this pass (so byte-preserving cascades such as multi-raw-block
            // `keep_layout` discovery finish under exact byte parity first).
            if !file_changed && !semantic_diags.is_empty() {
                let fixes: Vec<&LintFix> = semantic_diags
                    .iter()
                    .filter_map(|d| d.fix.as_ref())
                    .collect();
                let rules: Vec<&'static str> = semantic_diags
                    .iter()
                    .filter(|d| d.fix.is_some())
                    .map(|d| d.rule)
                    .collect();
                let (plan, kept, rejected) =
                    apply_verified_fixes_with_mode(inp, &fixes, FixVerifyMode::Compiles)?;
                file_skipped += rejected;
                if !kept.is_empty() && plan.source != inp.source && !seen[i].contains(&plan.source)
                {
                    seen[i].insert(plan.source.clone());
                    inp.source = plan.source;
                    outcomes[i].fixed_source = inp.source.clone();
                    outcomes[i].changed = true;
                    outcomes[i].passes += 1;
                    outcomes[i].fixes_applied += kept.len();
                    outcomes[i].edits_applied += plan.edits_applied;
                    outcomes[i].imports_added += plan.imports_added;
                    for idx in kept {
                        outcomes[i].applied_rules.push(rules[idx]);
                    }
                    any_changed = true;
                }
            }
            // Track only the unverified fixes remaining on the latest pass (no cross-pass double counting).
            outcomes[i].fixes_skipped = file_skipped;
        }
        if !any_changed {
            return Ok((outcomes, diags));
        }
    }
    let final_diags = lint_v2_sources(&current)?;
    Ok((outcomes, final_diags))
}

/// Runs bounded fixed-point automated lint fixes (`MachineApplicable` only) on a single file.
pub fn fix_v2_input(input: &LintInput) -> Result<LintFixOutcome> {
    let (mut outcomes, _) = fix_v2_inputs(std::slice::from_ref(input))?;
    Ok(outcomes.remove(0))
}

// ---------------------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------------------

/// Renders a diagnostic the way `rustc` does, quoting its source line.
#[must_use]
pub fn render_diagnostic(d: &LintDiagnostic, source: Option<&str>) -> String {
    let mut out = format!("{}[{}]: {}\n", d.severity.as_str(), d.rule, d.message);
    let gutter = d.line.to_string().len();
    let pad = " ".repeat(gutter);
    out.push_str(&format!("{pad}--> {}:{}:{}\n", d.file, d.line, d.column));
    if let Some(line) = source.and_then(|s| s.lines().nth(d.line.wrapping_sub(1))) {
        let caret_pad: String = line
            .get(..d.column.saturating_sub(1))
            .unwrap_or("")
            .chars()
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        out.push_str(&format!(
            "{pad} |\n{} | {line}\n{pad} | {caret_pad}^\n",
            d.line
        ));
    }
    if let Some(h) = &d.help {
        out.push_str(&format!("{pad} = help: {h}\n"));
    }
    if let Some(s) = &d.suggestion {
        out.push_str(&format!("{pad} = suggestion: `{s}`\n"));
    }
    if let Some(n) = &d.note {
        out.push_str(&format!("{pad} = note: {n}\n"));
    }
    out
}

fn fix_to_json(fix: &LintFix) -> String {
    let edits: Vec<String> = fix
        .edits
        .iter()
        .map(|e| {
            format!(
                "{{\"start\":{},\"end\":{},\"replacement\":{}}}",
                e.start,
                e.end,
                json_str(&e.replacement)
            )
        })
        .collect();
    let imports: Vec<String> = fix.imports.iter().map(|i| json_str(i)).collect();
    format!(
        "{{\"applicability\":{},\"edits\":[{}],\"imports\":[{}]}}",
        json_str(fix.applicability.as_str()),
        edits.join(","),
        imports.join(",")
    )
}

/// The diagnostics as a JSON array.
#[must_use]
pub fn diagnostics_to_json(diags: &[LintDiagnostic]) -> String {
    let opt = |v: &Option<String>| v.as_deref().map_or("null".to_owned(), json_str);
    let items: Vec<String> = diags
        .iter()
        .map(|d| {
            let fix = d.fix.as_ref().map_or_else(|| "null".to_owned(), fix_to_json);
            format!(
                "{{\"rule\":{},\"severity\":{},\"file\":{},\"line\":{},\"column\":{},\"message\":{},\"help\":{},\"suggestion\":{},\"note\":{},\"fix\":{}}}",
                json_str(d.rule),
                json_str(d.severity.as_str()),
                json_str(&d.file),
                d.line,
                d.column,
                json_str(&d.message),
                opt(&d.help),
                opt(&d.suggestion),
                opt(&d.note),
                fix,
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
