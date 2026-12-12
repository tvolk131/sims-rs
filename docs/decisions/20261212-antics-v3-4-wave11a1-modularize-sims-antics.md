# `.antics` v3.4 Wave 11A-1: split `sims-antics`'s largest files into submodules

*Decided 2026-12-12.*

- **Status:** Accepted
- **Scope:** `crates/sims-antics/src/` only. The other `.antics` crates (`sims-antics-lift`, `sims-antics-lint`, `sims-antics-verify`) are not touched.

This change is a pure refactor. No error message, formatter output, `.air`, `.iff`, `.wav` or pack byte changed, and every `pub` and `pub(crate)` path is unchanged. That includes `SIM_PERSON_WORDS_UNLIFTED`, `WORLD_GLOBALS_UNLIFTED` and `format_v2_source_expanded`.

## Context

Before this change, 17 files in `sims-antics` were over 1,600 lines. The largest was `v2/cursor.rs` at 5,024 lines. The largest function, `lower_object_with`, was about 2,400 lines long and held one closure that captured about 50 locals.

## Decision

Each oversized file becomes a root module plus children named after their job. Children start with `use super::*;`. The root re-exports every moved item at its old path: `pub use` for public items, `pub(crate) use` for crate-wide ones, and plain `use` for items that were private and are now `pub(super)`. A crate-internal item that no caller reaches through its old path stays in the root instead, so that path still resolves without an unused re-export.

Some structs have private fields that several children use. Those structs stay in the root, because children can see the root's private fields. Only their `impl` blocks move. No field visibility was widened.

| Old file | Before | Root after | New children |
| --- | ---: | ---: | --- |
| `v2/cursor.rs` | 5,024 | 576 | `allocate`, `desugar`, `find`, `first`, `imports`, `params`, `queries`, `scan`, `skew`, `targets`, `walks` |
| `v2/lower/object/expand.rs` | 2,602 | 221 | `merge`, `params`, `types`, `assets`, `object_env`, `bhav_ids`, `contexts`, `hook_trees`, `functionals`, `interactions`, `standalone`, `tables`, `assemble` |
| `house.rs` | 2,513 | 124 | `surfaces`, `starter`, `lot`, `family`, `tests` |
| `v2/ast.rs` | 2,103 | 132 | `decls`, `object`, `stmt`, `expr` |
| `v2/lower/tree.rs` | 2,098 | 696 | `receivers`, `word_places`, `engine_words` |
| `v2/fmt.rs` | 1,928 | 301 | `scan`, `analyze`, `print` |
| `v2/lower/callable.rs` | 1,918 | 712 | `staging`, `emit` |
| `v2/lower/stmt/dispatch.rs` | 1,840 | 558 | `assign`, `loops`, `returns` |
| `v2/lower/expr.rs` | 1,840 | 569 | `value`, `operands` |
| `v2/lower/inline.rs` | 1,808 | 407 | `bind`, `branch`, `call_mode` |
| `v2/analysis/definite_init.rs` | 1,770 | 239 | `events`, `stmt_events` |
| `v2/lower/ast_facts.rs` | 1,764 | 141 | `writes`, `flow`, `stack_obj` |
| `v2/mir/atom.rs` | 1,732 | 376 | `opnd`, `call`, `inst`, `cond` |
| `v2/lower/incremental/tests.rs` | 1,712 | 725 | `trials`, `tables` |
| `art.rs` | 1,706 | 211 | `geometry`, `raster`, `tests` |
| `v2/loader.rs` | 1,700 | 533 | `fs`, `externs`, `load` |
| `v2/parser/v3.rs` | 1,614 | 374 | `attrs`, `items`, `members` |
| `v2/lower/capabilities.rs` | 1,565 | 783 | `walk` |
| `encode.rs` | 1,520 | 801 | `ttab`, `sprites` |
| `v2/temp_bindings.rs` | 1,481 | 938 | `effects`, `flow` |

Some changes go beyond moving whole items:

- **`lower_object_with`** is now a driver of about 180 lines that calls one helper per phase. Its member-merge closure became `Merged::apply_members`, and its tree-id allocator closure became `TreeIdAllocator::alloc_tree_id`. The order of checks, map insertions and id allocations is the same. The recursive second-pass call stays in the driver, at the same point.
- **`v2/lower/stmt/dispatch.rs`**: the `while`, `for`, assignment and `return` arms of `lower_stmt_at`'s match are now methods named `lower_*_stmt`. The match is the function's tail expression, so a `return` inside an arm still means the same thing.
- **`v2/analysis/definite_init.rs`**: `first_unassigned_read` defined fn items inside its body. They are now module-level functions. Nested fn items cannot capture locals, so they behave the same. The types those functions share moved to module level in the root.
- **`super::` paths**: moved code now uses the absolute path of the item it named before (for example `crate::v2::lower::…`), so each path still names the same item.

`v2/lower/mod.rs` (1,502 lines) stays as it is. It is the hub of the lowering structs whose private fields every lowering module reads. Splitting it would mean widening those fields.

**Cleanup:**
- One `#[allow(clippy::too_many_arguments)]` was removed, on `stmt_events`. It takes 7 arguments, so the allowance was never needed. Every other allowance in the crate is still needed: each was checked by turning it into `#[expect]`.
- Four doc links to private items now in a sibling child became plain code spans.
- The tests in `v2/lower/incremental/tests.rs` that moved to `tests/trials.rs` and `tests/tables.rs` keep their names. Their module path gains one segment (`tests::trials::…`, `tests::tables::…`).

**Sizes:**

| | Files | Lines | Largest | Over 1,200 lines |
| --- | ---: | ---: | ---: | ---: |
| Before (`1c527195f`) | 170 | 117,211 | 5,024 | 26 |
| After | 244 | 118,657 | 1,502 | 6 |

The extra 1,446 lines are module docs, `use` lists, re-exports and the headers of split `impl` blocks.

Top 10 files before: `v2/cursor.rs` 5,024; `v2/lower/object/expand.rs` 2,602; `house.rs` 2,513; `v2/ast.rs` 2,103; `v2/lower/tree.rs` 2,098; `v2/fmt.rs` 1,928; `v2/lower/callable.rs` 1,918; `v2/lower/stmt/dispatch.rs` 1,840; `v2/lower/expr.rs` 1,840; `v2/lower/inline.rs` 1,808.

Top 10 files after: `v2/lower/mod.rs` 1,502; `v2/parser/stmts.rs` 1,318; `manifest.rs` 1,318; `v2/lower/stmt/option.rs` 1,296; `parser/primitive.rs` 1,247; `compile.rs` 1,233; `v2/parser/loops.rs` 1,189; `structure_lift/decode_named.rs` 1,175; `v2/mod.rs` 1,158; `v2/lower/incremental/trial.rs` 1,097.

## How it was checked

- **Items:** every original item was found again, token for token, in the new files. The only differences ignored were `pub(super)` and `pub(in …)` raises, the `super::` rewrites and the decompositions described above. Every string literal (error and diagnostic text) is unchanged in each split.
- **Byte parity:** a dump compared this branch with `1c527195f`. It covered every file of the `v115-10d2` `beh` and `strict` corpora plus `open-pack`. For each file it hashed `.air`, `.iff`, `.wav`, `format_v2_source` and `format_v2_source_expanded`, plus the pack's FAR, objects and sounds. Result: 38,038 lines on each side and 0 different lines.
- **Gates** (toolchain 1.99.0):
  - `fmt --check`
  - workspace `clippy --all-targets -D warnings`
  - both `sims-antics` doc builds with `-D warnings`
  - all four `.antics` test suites
  - `open-pack` specs and verify
  - `check-corpus` on `beh`, `strict` and `open-pack`
  - `check_repository.py --history`

## What would reopen it

A file in this crate growing past about 1,600 lines. Split it the same way.
