# Split the `.antics` v2 parser and zero-`temp` passes into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-antics/src/v2/parser.rs` and `crates/sims-antics/src/v2/zero_temp.rs`, and their new modules in `v2/parser/` and `v2/zero_temp/`.

This change only moves code. None of these changed:

- what the v2 parser accepts or rejects;
- its diagnostics or their spans;
- any zero-`temp` rewrite;
- any API;
- any test.

`v2/mod.rs`, `v2/lint*`, `v2/lower*`, `v2/decompile*`, `verify*`, `tests/`, `docs/roadmap.md` and every other crate are untouched.

## Context

| File | Lines | Shape |
| --- | --- | --- |
| `v2/parser.rs` | 6,158 | entry points, `Parser`, one 5,728-line `impl Parser`, free helpers; no tests |
| `v2/zero_temp.rs` | 6,340 | the byte-identical Phase 1 passes (1A, 1B-i, 1B-ii, 1C, 1D, 1E) and the Stage 2 behavioral pass, each behind one of seven `// ====` banners; one 40-line `mod cache_tests` |

## Decision

Each file is now a root plus one module per job. Each root keeps:

- its module doc, byte for byte;
- its imports;
- the `mod` declarations and the re-exports;
- the types whose private fields several modules use.

A child module sees its parent's private items. So these types stay in the root, and no field was raised, while their impls move to the module that does the work. The tables give sizes after `cargo fmt`.

### `parser.rs` (6,158 → 736 lines)

The root keeps:

- `MAX_NESTING_DEPTH`, `MAX_STATE_SLOT`, `WORLD_GLOBALS` and `world_global`;
- the entry points: `parse_v2_object_members_at`, `parse_v2_file`, `parse_v2_std_file` and their stack helpers;
- `Parser` and the first block of `impl Parser`, the token and attribute helpers `peek` to `parse_item_attrs`. The children use these, and a child sees its parent's private methods, so none needed a raise;
- the free helpers after the impl (`expr_nesting_err` to `extern_frame`), including:
  - `bcon_chunk_table`, `snake_case_ident`, `parse_furniture_shape` and `parse_sound_preset`;
  - the `REMOVED_*` messages.

The 5,728-line `impl Parser` (old lines 173–5900) is cut into eleven `impl Parser {` blocks, at:

- `parse_file`, `parse_fn` and `parse_object_members`;
- `parse_state_decl`, `parse_strings_decl` and `parse_guard`;
- `parse_block`, `parse_attr_stmt`, `parse_if_stmt` and `parse_expr`.

| Module | Lines | Holds |
| --- | --- | --- |
| `items` | 604 | `parse_file` to `parse_fn_params`: the file, `use`, `enum`, `bitflags`, types, receivers, fn parameters |
| `decls` | 577 | `parse_fn` to `parse_object`: ABI parameters and returns, `extern` libraries and modules, `bcon` tables, `#[bhav]` fns, constants, templates |
| `object` | 620 | `parse_object_members` to `parse_param_value` |
| `state_slots` | 418 | `parse_state_decl` to `parse_i32_3`: state, sounds, slots, facings, number triples |
| `meta` | 412 | `parse_strings_decl` to `parse_const_int_expr`: string tables, meta fields, multi-tile blocks, categories, sprites, colours |
| `interactions` | 512 | `parse_guard` to `expect_byte`: guards, run handlers, functionals, interactions, advertisements, tree bodies, dead nodes |
| `stmts` | 526 | `parse_block` to `parse_let_stmt`: blocks, constant bindings, statements, bit assignments |
| `loops` | 783 | `parse_attr_stmt` to `parse_range_bounds`: attribute statements, param `let`, locks, `loop`, labels, `while`, `for` ranges |
| `branches` | 508 | `parse_if_stmt` to `parse_single_match_pattern`: `if`, `match`, value branches, `panic!`, bare exits, patterns |
| `exprs` | 542 | `parse_expr` to `parse_array_expr` |

### `zero_temp.rs` (6,340 → 261 lines)

The root keeps:

- `TextRewrite`, and `ZeroTempCache` with its impl;
- the field-shared types `SourceIndex`, `CallKey`, `BodySlotUsage`, `BehavioralTempEdit`, `LiveCtx`, `RelReadStmt` and `BehBlockEnv`;
- the two `#[cfg(test)]` wrappers, `builtin_temp_arg_rewrites` and `distance_and_if_expr_rewrites`. A root re-export of a test-only item would need its own `cfg`, so these 4-line wrappers stay where they are;
- `mod cache_tests`, inline and unchanged.

Each pass's `// ====` banner now opens the module its section starts in, verbatim.

| Module | Lines | Holds |
| --- | --- | --- |
| `source_index` | 550 | `impl SourceIndex` |
| `common` | 507 | `stmt_span` to `non_overlapping`: shared statement, temp and param helpers |
| `builtin_args` | 224 | Pass 1A |
| `call_args` | 275 | Pass 1B-i |
| `extern_params` | 334 | Pass 1B-ii |
| `body_slots` | 290 | Pass 1C: `impl BodySlotUsage` |
| `private_params` | 583 | Pass 1C: `private_param_groups_with_cache` |
| `value_returns` | 735 | Pass 1D |
| `if_folds` | 298 | Pass 1E |
| `liveness` | 654 | Stage 2: `match_random_into_temp`, `impl LiveCtx`, backward liveness, fault filters, `stack_obj` and local checks |
| `behavioral` | 321 | Stage 2: relationship reads and writes, `header_unpin_locals_edit`, `behavioral_temp_edits_with_cache` |
| `behavioral_block` | 1,116 | Stage 2: `collect_behavioral_block_edits` (one 1,112-line function) |
| `promotion` | 304 | Stage 2: `trailing_temp_prefix_with_stack_obj` to `temp_token_ranges_in_span` |

`zero_temp/behavioral_block.rs` is the one module over 1,000 lines. It holds a single function. Splitting that function would change code, not just move it. Every other module is under 800 lines.

### Visibility and paths

- **API.** Every `pub` and `pub(crate)` item keeps its visibility and path, re-exported from its root where it moved. The non-private name sets are identical before and after: 10 in `parser.rs` and 13 in `zero_temp.rs`. These count every non-private item and method at its original module path, including the test-only ones and not counting fields. The five `pub(super)` fields of `TextRewrite` and `BehavioralTempEdit` stay in the root, unchanged.
- **Pass entry points.** Seven `pub(super)` zero-`temp` entry points, all called from `decompile/temps.rs`, moved one level down. They became `pub(in crate::v2)`, re-exported from the root with `pub(super) use`, so their reach is still exactly `v2`.
- **Item raises.** A private item that another module of the same file needs became `pub(super)`, which reaches the old module, as the private item did. There are 43 item raises, all in `zero_temp/`.
- **Method raises.** A private method called from another module also became `pub(super)`. There are 72 method raises:
  - 51 `Parser` methods, called across the impl cuts;
  - 18 `SourceIndex` methods;
  - 2 `LiveCtx` methods (`for_tree` and `with_out`);
  - `BodySlotUsage::scan`.
- **Field raises.** None.

## How it was checked

- **Token audit.** Each original file and its new files were lexed (raw strings, block comments and chars included) and cut into items and impl members. The item multisets were then compared, ignoring only whitespace, `pub(super)` and trailing commas. For `zero_temp`, the seven moved banners were also set aside, and `pub(in crate::v2)` was read as `pub(super)`.
  - Nothing was lost. The only additions are the new module docs, `mod` declarations, imports and re-exports, and the `impl Parser {` / `}` lines at the cuts.
  - The seven banners match byte for byte.
  - Every string literal matches byte for byte: 1,217 in the parser and 311 in `zero_temp`.
- **Line audit.** Nothing was dedented. Every non-blank original line appears again with the same indentation (`pub(super)` and `pub(in crate::v2)` ignored). The only rustfmt reflows are 8 signatures that grew past the width with `pub(super)` and wrapped:
  - in the parser: `parse_fn`, `parse_bcon_table`, `parse_bhav_fn` and `parse_state_decl`;
  - in `zero_temp`: `SourceIndex::prefix_delete_range`, `SourceIndex::fn_header_tokens`, `match_relationship_read_stmt` and `stmt_blocks_temp_promo`.
- **API.** The non-private name-set diff above is empty, with re-exported children read at their root re-export's reach.
- **Docs.** `cargo doc --release -p sims-antics --no-deps --lib` gives the same 12 warnings before and after, and 13 with `--document-private-items`. The messages and files are the same, and none is in `v2/`.
- **Release gate.** The gate ran on `main` (`e4d91e6d8`, from a clean export) and on this branch, release builds only:
  - `cargo fmt --all -- --check`: clean;
  - `cargo check --release -p sims-antics --no-default-features`: clean;
  - `cargo test --release -p sims-antics --no-default-features --lib`: 181 passed;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`: clean;
  - `cargo test --release -p sims-antics`: 1,904 passed, 0 failed, 0 ignored, on both (229 lib + 7 binary + 1,668 integration + 0 doctests).
    - The per-binary (name, result) multisets are identical, since no test moved.
    - Neither run left anything in `$TMPDIR`.

  The `open-pack/` gates all pass:
  - `build`: 65 of 65 files SHA-256-identical to `main`'s build;
  - `check`, `fmt --check` and `verify`, with 28 lock invariants proven and 0 violations;
  - `lint --deny-warnings`: 0;
  - `lint --fix --dry-run`: 0 files;
  - `test`: 156 of 156.

  `scripts/check_repository.py --history HEAD` reports 0 violations.
- **Review.** Two read-only review rounds by GPT-6.2 Sol (high).
  - Round 1 found no P0–P2 issues. It checked that every raise has a cross-module caller, and found no glob collisions, detached `cfg` or attributes, or changed intra-doc targets. Its five P3 notes are fixed: this ADR's `impl Parser` and `collect_behavioral_block_edits` line counts, its banner wording, and the `extern_params`, `private_params` and `if_folds` module docs.
  - Round 2 found no P0–P2 issues and reproduced every count above. Its two P3 notes are fixed: the `private_params` module doc's `param[k]` case, and the API count's convention.
  - After round 2, the gate above ran again on the final commit.

## What would reopen it

A module growing past about 1,000 lines. Then split it the same way. `zero_temp/behavioral_block.rs` is already past that. Splitting `collect_behavioral_block_edits` would be a separate change that alters code.
