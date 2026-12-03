# Split the five largest `v2/lower` files into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/lower/stmt.rs`, `builders.rs`, `object.rs`, `cond.rs` and `incremental.rs`;
  - their new modules in `v2/lower/stmt/`, `builders/`, `object/`, `cond/` and `incremental/`.

This change only moves code. No lowering rule, diagnostic, emitted `.air` or API changed. `v2/lower/mod.rs`, every other `v2/lower/*.rs` file, the rest of `crates/sims-antics` and every other crate are untouched.

## Context

These were the largest files under `v2/lower/`:

| File | Lines | Shape |
| --- | --- | --- |
| `stmt.rs` | 4,215 | one 3,777-line `impl TreeLowerer`, free helpers, a second small impl |
| `builders.rs` | 3,527 | builder-chain types and helpers, one 3,346-line `impl TreeLowerer` |
| `object.rs` | 2,747 | `lower_object_with` (one 2,326-line function) and the resolvers |
| `cond.rs` | 2,185 | one 2,050-line `impl TreeLowerer`, free helpers |
| `incremental.rs` | 2,142 | the incremental compiler's types, a 924-line impl, the source scanner, 445 lines of tests |

## Decision

Each file is now a root plus private modules, one per job. Each root keeps, byte for byte:

- its module doc and imports;
- the free helpers and types that several modules share. A child module sees its parent's private items and fields, so these needed no raise.

Each module starts with a one-line `//!` doc and `use super::*;`, then its code in the original order. A large `impl TreeLowerer<'a> {` (or `impl IncrementalV2Base {`) is cut into several `impl` blocks at method boundaries, with the same header in each. A `// ----` section banner above a cut moves with the method it heads. No function was cut. The tables give each file's size after `cargo fmt`.

Every new file is under 800 lines except two, each holding one function of more than 1,600 lines: `stmt/dispatch.rs` and `object/expand.rs`. Splitting those functions would change code, so it is left for a later change.

### `stmt.rs` (4,215 → 242 lines)

The root keeps `lower_stmts`, `lower_stmt` and the free helpers, from `fold_flag_list` to `air_assign_target`, plus `in_place_if_store`.

| Module | Lines | Holds |
| --- | --- | --- |
| `dispatch` | 1,608 | `lower_stmt_at` (one 1,602-line function): lowering one statement of any kind |
| `loops` | 616 | padded assignments, local aliasing, counted and range `for` |
| `lets` | 335 | `let`, `let _`, builtin and hidden discards, trial lowering, the temp-counter check |
| `option` | 608 | inline return propagation, `if let Some`, `let Some … else` |
| `expr_stmt` | 616 | expression statements, sound primitives, bitflag mutation, ambient parameters, parameter words |
| `analysis` | 236 | breaks to a label, exhaustive matches, statements that always leave |

### `builders.rs` (3,527 → 190 lines)

The root keeps `BUILDER_NOUNS`, `is_builder_noun`, `BuilderChain`, `extract_builder_chain`, `require_mut_ref`, `reject_type_args`, `set_once`, `expect_arity` and `format_pad_suffix`. `mod.rs` imports `is_builder_noun`, `BuilderChain`, `extract_builder_chain` and `require_mut_ref` from it, so their paths are unchanged.

| Module | Lines | Holds |
| --- | --- | --- |
| `dispatch` | 292 | shadowing, builder statements, primitives, value expressions |
| `anim` | 272 | `Anim` and its play loop |
| `motion` | 359 | slot parameter words, `Route`, `Snap`, `GoToRelative` |
| `rel` | 360 | `Rel` and its value form |
| `dialog` | 408 | `Dialog` |
| `create_sound` | 332 | `CreateObject`, `PlaySound`, pad modifiers |
| `interactions` | 548 | `SetToNext`, `PushInteraction`, `RunTreeByName` |
| `effects` | 463 | `Inventory`, `Headline`, `SpecialEffect`, `ChangeSuit` |
| `spatial` | 384 | `FindLocation`, `Reach`, `Breakpoint`, `Distance` |

Each cut falls on one of the file's numbered `// ----` builder banners (1. Anim, 2. Route, 5. Rel, 6. Dialog, 7. CreateObject, 9. SetToNext, 12. Inventory, 16. FindLocation), and the banner moved with the code it heads. The 2. Route banner heads the two slot-word helpers above `format_route_builder`, so they go with `motion`.

### `object.rs` (2,747 → 54 lines)

The root keeps `lower_object`, `lower_object_capturing` and `object_text_reads`.

| Module | Lines | Holds |
| --- | --- | --- |
| `expand` | 2,336 | `lower_object_with` (one 2,326-line function) |
| `resolve` | 372 | `resolve_guid_value`, `resolve_variants`, `validate_helper_self_usage` |

### `cond.rs` (2,185 → 140 lines)

The root keeps the free helpers, from `test_result` to `bare_temp_index`.

| Module | Lines | Holds |
| --- | --- | --- |
| `operands` | 497 | pure operands and conditions, comparison operands, bitflag predicates, padded compares |
| `air_cond` | 473 | simple `.air` conditions and their negations |
| `control` | 550 | booleans into locals, blocks, branches, `if` expressions, short-circuit `if`s |
| `last_result` | 214 | whether statements and expressions ignore, or start with, the last result |
| `edges` | 359 | inline boolean and return edges, test edges, boolean returns |

### `incremental.rs` (2,142 → 249 lines)

The root keeps:

- the module doc;
- the shared types, `TreeEmitFacts` to `IncrementalBuilt`, and `IncrementalBuildErr` (only `Scanner` moves, to `split`);
- `merge_inherit_facts`.

The types stay in the root because other modules read their private fields. `mod.rs` and `object/expand.rs` name `IncrementalOutcome`, `TreeEmitFacts` and the rest through `incremental::`, so those paths are unchanged.

| Module | Lines | Holds |
| --- | --- | --- |
| `build` | 404 | `build_with_compile`, assembly, the cached and uncached preamble, the base accessors |
| `trial` | 612 | `try_compile` and the extern declaration comparisons it uses |
| `split` | 455 | `Scanner` and `split_single_object` |
| `tests` | 439 | the 9 unit tests in `mod tests`, unchanged |

The test module moved from `mod tests { … }` to `incremental/tests.rs`. It was not dedented by hand, because a dedent would also change the indented lines inside its multi-line raw-string fixtures; `cargo fmt` re-indented the code and left the strings alone. Its path is still `v2::lower::incremental::tests`, so no test name changed.

### Visibility

Every `pub` and `pub(crate)` item, method and field keeps its visibility. Every item `mod.rs` or a sibling reaches keeps its path, through the root or a re-export. A private item that only its own new module uses stays private, so it now reaches that module rather than the whole old file. No existing caller is affected, because the compiler checks every call.

- **Reach kept, 45 items.** A moved item or method declared `pub(super)` reached `crate::v2::lower`. In a module one level down, `pub(super)` would only reach the old file, so each one is written `pub(in crate::v2::lower)`, which is the same reach:
  - `stmt`: 11 methods;
  - `builders`: 11 methods;
  - `object`: 3 functions;
  - `cond`: 20 methods.

  `object.rs` re-exports its 3 functions with `pub(super) use resolve::{…}`. `mod.rs`'s `use self::object::*` and `schema.rs`'s `super::object::resolve_guid_value` therefore resolve as before.
- **Raises, 35 items.** A private item or method that another module of the same old file uses became `pub(super)`. That reaches the old file's module, which is what the private item reached before:
  - `stmt`: 8 methods: `lower_stmt_at`, `lower_padded_assign`, `lower_counted_for`, `lower_let`, `lower_discard_let`, `check_temp_counter_untouched`, `reject_ambient_params`, `bind_param_word`;
  - `builders`: 19 methods: 15 `format_*_builder` methods, `lower_distance_into`, `lower_anim_play_loop`, `lower_rel_value_builder` and `collect_pad_modifier`, each called from another module;
  - `object`: `lower_object_with`;
  - `cond`: `jump_target_ignores_last_result`;
  - `incremental`: `resolve_preamble_cached`, `split_single_object`, `extern_bcon_equal`, `extern_mod_equal`, `collect_changed_extern_fn_names`, `slice_mentions_ident`.

  The roots import the 6 raised free functions (`use expand::lower_object_with;`, `use split::split_single_object;` and `use trial::{…};`), so sibling modules reach them through `use super::*;`. No field was raised.

## How it was checked

- **Token audit.** The lexer handles raw strings (multi-line ones included), block comments and chars. Each original file and its new files were lexed and cut into items and `impl` members, keyed by the impl header. Then the multisets were compared, ignoring only whitespace and trailing commas.
  - Visibility was compared by reach. The old file's `pub(super)` and a module's `pub(in crate::v2::lower)` must match. A module's `pub(super)` counts as a raise of a private item.
  - **Results:**
    - 0 items lost in all five files.
    - Every string literal matches byte for byte: 509, 861, 212, 308 and 135.
    - The only additions are the module docs, `use super::*;`, the `mod` declarations, the root imports above and `object.rs`'s re-export.
- **Line audit.** Every non-blank original line appears again, ignoring visibility, apart from rustfmt reflows:
  - 18 signatures that grew past the width with `pub(super)` or `pub(in crate::v2::lower)` and now take one parameter per line, with the trailing comma rustfmt adds: 2 in `stmt`, 9 in `builders`, 1 in `object`, 5 in `cond`, 1 in `incremental`.
  - 8 statements in `incremental/tests.rs`, now at a shallower indent, which rustfmt joins or rebreaks: 4 `let built = …` joins, plus `full_raw2`, two `let full = …` and `full_err`.
- **API.** `mod.rs` is unchanged, and so is every `pub` and `pub(crate)` token: the token audit includes visibilities. `cargo doc --release -p sims-antics --no-deps` gives the same warnings before and after, with and without `--document-private-items`: 13 and 14 warnings, with the same messages.
- **Release gate.** The gate ran on `main` (`e4d91e6d8`) and on this branch, release builds only:
  - `cargo fmt --all -- --check`: clean;
  - `cargo check --release -p sims-antics --no-default-features`: clean;
  - `cargo test --release -p sims-antics --no-default-features --lib`: 181 passed;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`: clean;
  - `cargo test --release -p sims-antics`: 1,904 passed, 0 failed, 0 ignored, on both (229 + 7 + 1,668 + 0 doctests). The (name, result) multisets are identical; no test path changed. Neither run left anything in `$TMPDIR`.

  The `open-pack/` gates all pass:
  - `build`: 65 of 65 files SHA-256-identical to `main`'s build;
  - `check`, `fmt --check` and `verify`, with 0 violations;
  - `lint --deny-warnings`: 0;
  - `lint --fix --dry-run`: 0 files;
  - `test`: 156 of 156.

  `scripts/check_repository.py --history HEAD` reports 0 violations.
- **Review.** One read-only review round by GPT-6.2 Sol (high) found no P0–P2 issues. It confirmed the byte-identical literals and raw strings, the preserved comments, banners and attributes, the 45 rewrites, the 35 raises and the 8 test reflows, and found no name-resolution change. Its three P3 notes are fixed: this ADR's span counts, its root inventories, and the note above that a single-module private item now reaches only that module. A second round was not needed.

## What would reopen it

Splitting `lower_stmt_at` or `lower_object_with` into smaller functions. That is a code change, not a move, and needs its own review. Otherwise, any module that grows past about 1,000 lines.
