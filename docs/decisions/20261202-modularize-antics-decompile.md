# Split `sims-antics`'s v2 decompiler into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-antics/src/v2/decompile.rs` and the new
  `v2/decompile/` module. `v2/lint.rs` and every other `sims-antics` file are
  unchanged; `lint.rs` is a separate, later split.

This change only moves code. Nothing changed in:

- decompilation output, the ladder, the idiom and spelling passes, or the
  byte and behavioral checks;
- error messages;
- any test or assertion.

## Context

`v2/decompile.rs` was 20,222 lines. In one file it held:

- the public options and report types;
- the per-tree ladder and the callee-inherit trials;
- about twenty text passes that respell lifted source;
- the per-object `Model`, with one 3,000-line `impl`;
- the write `Plan`;
- the 1,000-line `generate`;
- a 3,000-line `impl Translator`;
- a 2,410-line `mod tests` holding 74 unit tests.

Unrelated decompiler changes all touched the same file. Reviews and merges of
that file were slow.

## Decision

`decompile.rs` is now a 528-line root. It keeps:

- the module docs, unchanged;
- the imports and the shared constants (`PRIVATE_TREES` through
  `OBJD_ATTRIBUTES_WORD`);
- the whole public API: `DecompileV2Options`, `TreeStyle`, `TreeCheck`,
  `DecompiledTree`, `DecompileV2Report`, `decompile_iff_to_v2` and
  `decompile_iff_to_v2_report`;
- `reserved_tree_names` and the `std::globals` table (`StdGlobal`,
  `std_global`, `std_global_names`, `std_global_table`). These read
  `lexer.rs`, `parser.rs`, `lower/*.rs` and `std/*.antics` through
  `include_str!` paths relative to `v2/`, so keeping them in the root keeps
  them byte-identical;
- the `mod` declarations and the `use` lines that bring each module's shared
  items back into the root's scope.

The `impl Model` block was cut at method boundaries into five blocks, and
`impl Translator<'_>` into six.

| Area | Modules (lines) |
| --- | --- |
| Ladder and trials | `ladder` 527, `inherit` 383, `restore` 655 |
| Idiom and spelling passes | `spelling` 404, `guards` 436, `branch_units` 641, `const_branch` 778, `rewrites` 740, `if_let` 389, `frames` 776, `polish` 503, `temps` 587, `idioms` 423 |
| Model and state | `model` 841, `compile` 536, `gaps` 478, `cache` 244, `plan` 951 |
| Object, header and resource emission | `generate` 1,009, `emit` 319, `resources` 346, `strings` 336, `labels` 322, `effects` 818 |
| Tree and CFG translation | `translate` 564, `chains` 640, `patterns` 561, `walk` 569 |
| Builtin and expression emission | `builtins` 360, `exprs` 498, `builtin_calls` 549 |
| Noun builders | `nouns` 401 |
| Unit tests | `tests` 109 (shared helpers), `tests/passes` 457, `tests/emission` 475, `tests/ladder` 676, `tests/branches` 718 |

`generate` is the only module over 1,000 lines. Almost all of it is the
single 975-line `Model::generate`.

What each module holds:

- `ladder`: the inner entry point, finalizing the core lift, the per-tree
  ladder, verdict ranks and report cost.
- `inherit`: trial drops of a callee's inherited frame, and the report-cost
  comparison that keeps them.
- `restore`: restoring idioms a ladder round gave up, pads and locals read in
  place, and the lint-fix keep helpers (`keep_fixes`, `keep_joint*`).
- `spelling`: polish build budgets, loop and size allows, renames and `match`
  spellings.
- `guards`: guard-chain and nested-`if` spellings.
- `branch_units`, `const_branch`: branch line units and symbols, then
  anti-unifying branch bodies and the constant-branch spellings.
- `rewrites`: import grouping, empty-`if` calls, text rewrites and raw builtin
  spellings.
- `if_let`: `if let` spellings for the `std` option trees, and cell spellings.
- `frames`: unpinned locals, named parameters, tree-local unpins and negated
  comparisons.
- `model`: `TreeModel`, `Model` and the other per-object models, and
  `Model::build`.
- `compile`: locals censuses, recompiling the generated object, and checking
  trees against the original.
- `polish`: verified lint fixes, `lint_spellings`, `flag_methods`, raw builtin
  polish and `Model::polish`.
- `temps`: the zero-`temp` polish passes, strict and behavioral.
- `idioms`: `std` RNG idioms, negation flips and tree renames.
- `gaps`: object, string and sound gaps, and callee propagation.
- `resources`: variant words, tree name lookups, callback slots and resource
  chunks.
- `cache`: incremental compile state and the tree-check cache.
- `strings`: string-table reads and the string models.
- `labels`: check failures, live contexts, unique identifiers, constant
  entries and tree labels.
- `walk`: `for` loop parts and statement walkers over the lifted `.air` AST.
- `builtins`: the behavioral header, bit calls and builtin locals.
- `plan`: the per-tree write plan.
- `emit`: generated text, the output buffer, lifecycle headers and raw
  blocks.
- `generate`: `Model::generate` and the semi-global helpers.
- `effects`: what an emitted tree does: trailing returns, exits and tested
  callees.
- `translate`: the `Translator` struct and its raw fallbacks, blocks,
  statements and loops.
- `chains`: returned compares, dialogs, merged arms, constant ladders and
  `match` chains.
- `patterns`: value builtins, pairs, `for` loops and animations.
- `exprs`: calls, conditions, primitive tests and statements, and sounds.
- `builtin_calls`: `builtin`, `pilot_builtin` and `set_to_next`.
- `nouns`: slots, locals, values, handles, places, and the motive and
  operator tables.

Each new production module starts with `use super::*;`. Some items, methods
and fields are defined in one module and used in another. Those became
`pub(super)`:

- 210 items: 136 functions, 38 types and 36 constants;
- 136 methods;
- 230 fields.

`pub(super)` gives each one the reach it had as a private item of the old
file: `decompile` and its descendants. No other code text changed. There are
three exceptions:

- **Doc-only import.** `strings::{mac_string_table, plain_string_table}` is
  imported into the root under `#[allow(unused_imports)]` with a comment.
  Only intra-doc links in `model` and `cache` name these two, so they still
  resolve in a `--document-private-items` build.
- **Test `include_str!` paths.** Two unit tests now use
  `include_str!("../../std/…")` where they used `include_str!("std/…")`:
  `option_calls_are_the_std_option_trees` and
  `sleeping_calls_cover_the_std_motive_loops`. Such a path is relative to the
  file that contains it, and any separate test file is deeper than `v2/`.
- **Test indentation.** The test bodies moved from inside `mod tests { }` to
  top level, so rustfmt re-indented their code. The multi-line raw strings
  they hold as fixtures are byte-identical (see Verification).
- **rustfmt reflows.** A `pub(super)` raise can push a signature past the
  line width. rustfmt then breaks it over several lines and adds the
  trailing comma it uses in that layout. This happened in 20 production items,
  such as `walk::for_each_parts`. A trailing comma before `)` has no meaning,
  so the tokens are otherwise identical.

The unit tests keep their names, but each full path gains its topic segment:
`v2::decompile::tests::option_calls_are_the_std_option_trees` is now
`v2::decompile::tests::passes::option_calls_are_the_std_option_trees`. A
filter on a test name alone still selects the test. A `--exact` filter needs
the new path. No doc or script in the repository names one of these paths.

Every public item is still defined in the root, and the root is still
`pub mod decompile`. So all of these resolve unchanged:

- every `pub` path under `sims_antics::v2::decompile`;
- the `sims_antics::v2` re-exports.

The decompiler had no `pub(crate)` items. The new submodules are private,
and so are their contents.

## Verification

- **Item-exact.** A checker
  (`cache/modularize-antics-decompile/tools/itemcheck.py`) lexes Rust,
  including raw strings and nested comments. It cuts the original and the
  split files into items, with each `impl` block's members keyed by the
  `impl` header and the items of `mod tests`. It then compares the two
  multisets token by token. It ignores only whitespace between tokens,
  `pub(super)`, and trailing commas before a closer.
  - All 580 original items reappear, except the two tests whose
    `include_str!` paths changed.
  - All 2,111 string literals are byte-identical, again apart from those two
    paths.
  - The added items are:
    - 37 module docs;
    - 37 `mod` declarations;
    - 66 `use` lines;
    - the doc-only import.
- **Indentation check.** The first split attempt dedented the test bodies by
  four spaces, raw-string fixtures included. That changed one
  constant-branch fixture's expected output, and its test failed. A
  whitespace-insensitive verbatim check had passed it. The tests were
  regenerated with their indentation intact and then formatted with rustfmt.
  The token-exact check above is what confirms the fix.
- **API.** Public `cargo doc -p sims-antics` gives the same 520 page paths as
  the base. In the `--document-private-items` build, rustdoc's warnings are the
  same 13 as the base's.
- **Gates.** All `--release`:
  - `cargo fmt --all -- --check` passes.
  - `cargo check -p sims-antics --no-default-features` passes, and its lib
    tests pass `181/181`.
  - `cargo clippy --workspace --all-targets -- -D warnings` passes.
  - `cargo test -p sims-antics` gives the same per-binary counts as base
    `720f60710`:
    - `229` lib;
    - `7` and `1,608` in the two test binaries;
    - 0 failed, 0 ignored.
  - The test-name multisets match once the new topic segment
    (`v2::decompile::tests::<topic>::`) is dropped. No files are left in
    `$TMPDIR`.
  - open-pack, 7/7:
    - `build`: 65/65 files SHA-identical to `cache/track8/v41/pack-final`;
    - `check`, `fmt --check`;
    - `lint --deny-warnings` with 0 warnings, `lint --fix --dry-run` with 0
      fixes;
    - `verify`: 28 invariants, 0 violations;
    - `test`: 156/156.
  - `scripts/check_repository.py --history HEAD` reports 0 violations.
  - The commit was rebased onto `origin/main` `1f04ecf4d`, the squash of
    #671, whose `sims-antics` tree is identical to `720f60710`. Every gate
    above was rerun on the rebased head with the same results.
- **Lifts.** The split binary relifted the 1,191-object v47 manifest in
  both modes, `--behavioral` and strict. All 1,191 output files are
  byte-identical to the final v47 outputs (`cache/track8/v47/beh4` and
  `strict4`), with `diff -rq` reporting no differences. The batch summaries
  match too:
  - strict: 4,807 identical, 2,739 equivalent, 18,659 inconclusive, 1
    omitted, 0 different;
  - behavioral: 1,153 identical, 6,393 equivalent, 18,659 inconclusive, 1
    omitted, 0 different.

## Review

One independent review (GPT-6.2 Sol, high) of the split commit found no P0,
P1 or P2 issues. It ran its own token comparison: after the 20 trailing commas
and the two `include_str!` edits, all 549 items and methods matched. It also
found:

- no dropped or duplicated items;
- no other literal changes;
- no name-resolution changes and no visibility wider than the old reach;
- no public API drift;
- identical private-item rustdoc warnings.

It raised three P3 notes:

- **Trailing commas.** rustfmt's trailing commas were not listed as an
  allowed change. They are now, under Decision.
- **Test paths.** The new test paths break `--exact` filters on the old
  paths. This is now documented above.
- **Module doc.** The `spelling` module doc named the reserved tree names,
  which stayed in the root. The doc is fixed.

The only change after the review is that one `//!` line, so no second round
ran.

## Reopen if

A later change needs one of these modules to grow well past 1,000 lines. Also
reopen if the root's `include_str!` tables (`reserved_tree_names`,
`std_global_table`) move into a module of their own.
