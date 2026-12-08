//! Phase 1 zero-`temp` lifting passes over parsed `.antics` v2 source.
//!
//! Two tiers, both strictly verified by the decompiler before any rewrite is kept:
//!
//! 1. **Byte-identical passes** (run in `Model::polish`, active in both `strict` and
//!    `behavioral` modes, gated on `r.iff_bytes == recompiled.iff_bytes`):
//!    - Builtin temp-arg folding: `run_tree_by_name(..., args: [...])`,
//!      `generic_call(routine, args: [...])`, and `manage_inventory(..., owner:/count:/index:/neighbor:)`.
//!    - Call-site arg folding for already-parameterized `std::globals`, `extern`, and private
//!      trees (`temp[0] = e0; ...; f(temps)` -> `f(e0, ...)`).
//!    - `extern` (`semi_globals::*`, `more_globals::*`, local `globals::*`) `#[temp(k)]`
//!      parameter inference + call-site folding.
//!    - Private standalone `#[bhav]` parameter inference (`args = 1..=8` positional params and
//!      read-only `#[temp(k)]` params via zero-local `option_alias`) + call-site folding.
//!    - Value-returning `#[ret(temp = 0)] -> Option<i16>` / `-> i16` lifting on private helpers
//!      and `extern` functions + call-site folding (`dst = f()?;`, `if f()? <op> rhs`,
//!      `if let Some(v) = f() { ... }`, `let Some(v) = f() else { ... };`, `dst = f();`).
//!    - `distance_to(...)` condition folding (`temp[N] = distance_to(...); if temp[N] <op> rhs`
//!      -> `if distance_to(...) <op> rhs`) and `if/else` temp-assign expression folding
//!      (`temp[k] = if cond { a } else { b };`).
//!
//! 2. **Behavioral equivalence passes** (run in `finish_finalize_lift`, `behavioral` mode only,
//!    on already-`Equivalent` trees only, verified by `check_tree == Equivalent` with zero new
//!    lint diagnostics and zero `Identical -> Equivalent` regressions):
//!    - Intra-tree backward liveness on `temp[0..8]` (`exit_live = 0xFF`) for provably dead
//!      `temp[k]` live ranges: `random(range)` in conditions & assignments, single-use dead
//!      `temp[k]` expression folding, multi-use dead `temp[k]` local promotion (`let tmp = ...;`),
//!      `stack_obj = x;` hoisting across temp staging before a call, out-of-order builtin
//!      `args: [...]` folding, and dead all-literal positional `pass_temps` call folding.

use sims_antics::error::Span;
use sims_antics::v2::ast::{
    AbiParamSlot, CallArg, ExternFrame, ExternModDecl, ForEachIter, GuardBody, ObjectMember,
    ReturnAbi, TreeMemberDecl, V2AssignOp, V2BinOp, V2Expr, V2File, V2Item, V2Stmt, V2UnaryOp,
};
use sims_antics::v2::lexer::{Token, TokenKind as K, tokenize};
use sims_antics::v2::parser::parse_v2_file;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

mod behavioral;
mod behavioral_block;
mod body_slots;
mod bound_args;
mod builtin_args;
mod call_args;
mod common;
mod extern_params;
mod if_folds;
mod liveness;
mod private_params;
mod promotion;
mod source_index;
mod value_returns;

pub use behavioral::behavioral_temp_edits_with_cache;
use behavioral::{
    is_simple_relationship_value, match_relationship_read_expr, match_relationship_read_stmt,
    match_relationship_write_stmt,
};
use behavioral_block::collect_behavioral_block_edits;
pub use bound_args::bound_temp_call_rewrites_with_cache;
pub use builtin_args::builtin_temp_arg_rewrites_with_cache;
pub use call_args::{Callees, callees, existing_param_call_arg_rewrites_with_cache};
use call_args::{
    classify_call, collect_declared_params, collect_extern_mods, collect_private_trees,
    is_temps_call_args, is_zero_arg_call, param_temp_slots,
};
use common::{
    bare_param_index, bare_temp_index, collect_const_and_bcon_names, eval_lit_i64,
    expr_temp_read_mask, find_cond_temp_use, for_each_stmt_list, has_comment, head_call_expr,
    is_temp_independent_builder, is_temp_independent_builtin, may_pack_as_literal, non_overlapping,
    stmt_span, trailing_temp_prefix,
};
pub use extern_params::extern_temp_param_groups_with_cache;
use extern_params::{is_atomic_stage_expr, stmt_direct_exprs};
pub use if_folds::distance_and_if_expr_rewrites_with_cache;
use liveness::{
    backward_temp_liveness_ctx, distance_to_written_temp, expr_reads_stack_obj_or_self,
    expr_temp_read_mask_env, is_pure_stack_obj_assign, match_random_into_temp, resolve_callee_id,
    stmt_temp_live_in_ctx, tree_can_add_local, wrap_expr_for_paste,
};
pub use private_params::private_param_groups_with_cache;
use promotion::{
    expr_temp_read_mask_stmt, stmt_blocks_temp_promo, temp_token_ranges_in_span,
    trailing_temp_prefix_with_stack_obj,
};
pub use value_returns::{tuple_return_groups_with_cache, value_return_groups_with_cache};

/// A single byte-range source replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRewrite {
    pub range: Range<usize>,
    pub text: String,
}

/// Cached parsed AST and `SourceIndex` reused across consecutive zero-`temp` sub-passes.
///
/// Rebuilds only when the input source text actually changes, avoiding repeated lex/parse/index
/// work across no-op passes.
#[derive(Default)]
pub struct ZeroTempCache {
    cached: Option<(V2File, SourceIndex)>,
    #[cfg(test)]
    builds: usize,
}

impl ZeroTempCache {
    fn get(&mut self, text: &str) -> Option<(&V2File, &SourceIndex)> {
        let hit = self
            .cached
            .as_ref()
            .is_some_and(|(_, idx)| idx.text == text);
        if !hit {
            let file = parse_v2_file(text).ok()?;
            let idx = SourceIndex::build(text)?;
            self.cached = Some((file, idx));
            #[cfg(test)]
            {
                self.builds += 1;
            }
        }
        self.cached.as_ref().map(|(f, i)| (f, i))
    }

    #[cfg(test)]
    pub(super) fn build_count(&self) -> usize {
        self.builds
    }
}

/// Precomputed token stream, line offsets, and matched delimiter pairs for one source file.
struct SourceIndex {
    text: String,
    tokens: Vec<Token>,
    line_starts: Vec<usize>,
    pairs: BTreeMap<usize, usize>,
    rev_pairs: BTreeMap<usize, usize>,
    words: BTreeSet<String>,
}

/// Finds byte-identical builtin temp-arg folding rewrites (`run_tree_by_name(..., args: [...])`,
/// `generic_call(routine, args: [...])`, `manage_inventory(..., owner:/count:/index:/neighbor:)`).
#[cfg(test)]
pub(super) fn builtin_temp_arg_rewrites(text: &str) -> Vec<TextRewrite> {
    builtin_temp_arg_rewrites_with_cache(text, &mut ZeroTempCache::default())
}

/// Target of a call expression (for matching call sites to declarations).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum CallKey {
    Extern { module: String, name: String },
    Private(String),
}

/// Scans a tree body for reads/writes of `temp[0..8]` and `param[0..8]`, plus raw block safety.
/// Also tracks `leading_temp_reads`: reads of `temp[k]` occurring at the top of the tree strictly
/// before any write, call, raw block, or control-flow clobber of `temp[k]` (so `option_alias`
/// aliases `#[temp(k)]` in place with 0 locals even if `temp[k]` is written later in the tree).
struct BodySlotUsage {
    temp_reads: [Vec<Span>; 8],
    leading_temp_reads: [Vec<Span>; 8],
    leading_stopped: u8,
    temp_written: u8,
    temp_in_raw: bool,
    param_reads: [Vec<Span>; 8],
    param_written: u8,
    param_in_raw: bool,
    has_sleep_or_animate: bool,
    has_temp_passthrough: bool,
}

/// Folds:
/// 1. `temp[N] = distance_to(...); if temp[N] <op> rhs {` -> `if distance_to(...) <op> rhs {`
/// 2. `if cond { temp[k] = a; } else { temp[k] = b; }` -> `temp[k] = if cond { a } else { b };`
#[cfg(test)]
pub(super) fn distance_and_if_expr_rewrites(text: &str) -> Vec<TextRewrite> {
    distance_and_if_expr_rewrites_with_cache(text, &mut ZeroTempCache::default())
}

/// A candidate behavioral rewrite tied to its owning BHAV tree ID.
#[derive(Debug, Clone)]
pub struct BehavioralTempEdit {
    pub range: Range<usize>,
    pub text: String,
    /// True when this edit introduces a new local slot (`let tmp_k`, `random(...)`,
    /// `distance_to(...)`), requiring any pinned `locals = N` in `#[bhav(...)]`/`#[frame(...)]`
    /// to be unpinned.
    pub needs_local: bool,
}

/// Loop-aware backward liveness context for `temp[0..8]`.
#[derive(Clone, Copy)]
struct LiveCtx {
    live_out: u8,
    exit_live: u8,
    /// When the tree has `#[ret(temp = k)]` (value return in `temp[k]`), `return Some(e)` /
    /// `return e` overwrites `temp[k]` before returning.
    return_temps: u8,
    break_live: u8,
    cont_live: u8,
    loop_depth: u8,
}

struct RelReadStmt {
    temp: u8,
    val_range: Range<usize>,
    stmt_range: Range<usize>,
    fail_if_missing: bool,
    is_try: bool,
}

/// Shared read-only metadata passed down [`collect_behavioral_block_edits`].
struct BehBlockEnv<'a> {
    private_names: &'a BTreeSet<String>,
    private_ids: &'a BTreeMap<String, u16>,
    extern_ids: &'a BTreeMap<(String, String), u16>,
    std_global_ids: &'a BTreeMap<&'static str, u16>,
    callee_temp_effects: &'a BTreeMap<u16, (u8, u8)>,
    declared: &'a BTreeMap<CallKey, Vec<AbiParamSlot>>,
    can_add_local: bool,
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn zero_temp_cache_reuses_parse_across_unchanged_passes_and_rebuilds_on_change() {
        let src = r#"#[derive(Default)]
struct Widget {}

impl Object for Widget {
    const NAME: &str = "Widget";
}

impl Widget {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn act(&mut self) {
        temp[0] = 5;
        play_sound("beep");
        return;
    }
}
"#;
        let mut cache = ZeroTempCache::default();
        assert_eq!(cache.build_count(), 0);

        let r1 = builtin_temp_arg_rewrites_with_cache(src, &mut cache);
        assert_eq!(cache.build_count(), 1);
        assert_eq!(r1, builtin_temp_arg_rewrites(src));

        let r2 = distance_and_if_expr_rewrites_with_cache(src, &mut cache);
        assert_eq!(
            cache.build_count(),
            1,
            "second pass on identical source must reuse cached AST + SourceIndex"
        );
        assert_eq!(r2, distance_and_if_expr_rewrites(src));

        let mutated = src.replace("temp[0] = 5;", "temp[0] = 6;");
        let r3 = builtin_temp_arg_rewrites_with_cache(&mutated, &mut cache);
        assert_eq!(
            cache.build_count(),
            2,
            "mutated source must invalidate and rebuild cache"
        );
        assert_eq!(r3, builtin_temp_arg_rewrites(&mutated));
    }
}
