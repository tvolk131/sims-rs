# Split the `sims-antics` test runner's harness and tests, and three integration test files

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/test_runner/{harness.rs, tests.rs}` and the new
    `harness/`, `tests/` and `tests/harness_tests/` modules
  - `crates/sims-antics/tests/integration/{live_equiv.rs, cli_lift.rs,
    open_pack_behavioral.rs}` and the new `live_equiv/`, `cli_lift/` and
    `open_pack_behavioral/` modules
  - Not touched: `src/test_runner.rs`, `src/lib.rs`, `tests/integration/main.rs`
    and every other file

This change only moves code. No test logic, assertion, fixture or
expectation changed. Apart from rustfmt's rewrites at three sites (below), every
item keeps its exact tokens. The only other changes are `pub(super)` raises, the
new modules' `//!` headers, `use super::*;` lines, `mod` declarations, root
`use` lines and one commented root import. Each moved test gains one path
segment, its topic module, for example
`test_runner::tests::spec_file::parses_the_module_doc_example`.

## Context

Five `sims-antics` files were still over 2,000 lines:

| File | Lines |
| --- | --- |
| `tests/integration/live_equiv.rs` | 3,840 |
| `tests/integration/cli_lift.rs` | 3,404 |
| `src/test_runner/tests.rs` | 3,392 |
| `src/test_runner/harness.rs` | 2,712 |
| `tests/integration/open_pack_behavioral.rs` | 2,114 |

`tests.rs` also held the 2,414-line inline module `harness_tests` (the
`vm-replay` tests). Several of these files embed `.antics` sources in raw
string literals with lines at column 0, such as `impl Object {`.

## Decision

Each file is now a root that keeps its module docs, imports, shared
constants, fixtures and helpers, plus the `mod` declarations and root
`use` lines. The topics moved into private submodules. Every new file is
under 800 lines:

| Root (lines) | Modules (lines) |
| --- | --- |
| `test_runner/harness.rs` 381 | `lot` 591, `check` 413, `tree` 385, `game` 273, `world` 267, `case` 247, `setup` 206 |
| `test_runner/tests.rs` 84 | `spec_inputs` 452, `spec_file` 398, `harness_tests` 132, `reports` 59 |
| `test_runner/tests/harness_tests.rs` 132 | `menus` 488, `flow` 487, `probe` 399, `idle_main` 266, `rooms` 257, `multi_tile` 220, `limits` 189 |
| `integration/live_equiv.rs` 250 | `reach` 600, `calls` 544, `enum_domains` 522, `replay` 484, `whole_file` 476, `live` 404, `review_round2` 316, `param_domains` 277 |
| `integration/cli_lift.rs` 282 | `raw_and_flags` 572, `entries` 568, `errors` 560, `install` 496, `install_dispatch` 476, `install_roles` 475 |
| `integration/open_pack_behavioral.rs` 553 | `patterns` 711, `compile` 326, `dsl` 276, `lot` 265 |

What each root keeps:

- **`harness.rs`:**
  - the module docs, constants and imports;
  - the structs `ObjectFile`, `Lot`, `IdleDef`, `EntryLabel`, `Observed`,
    `Game`, `Ids` and `Progress`;
  - `run` and `attribute_names`, which the parent and the tests call;
  - `place_on_tile`, which the module docs link to.

  The modules hold the code the root's banners named:
  - `setup`: compiling a file's sources and stubs, entry labels and the
    case thread;
  - `lot`: the `impl Lot` that links the program;
  - `world`: a case's fresh world and `impl Observed`;
  - `game`: the turn loop and `impl Game`/`impl Ids`;
  - `case`: running one case;
  - `tree`: running a tree or an interaction;
  - `check`: checking a case's expectations.
- **`tests.rs`:** `ScratchDir`, `HEAD`, the spec parsing helpers and
  `open_pack`.
  - `harness_tests` was an inline module and is now the file
    `tests/harness_tests.rs`. It keeps its `#[cfg(feature = "vm-replay")]`
    and its body was dedented by four spaces, but only outside string
    literals, so no literal changed.
  - Its root keeps `scratch`, `PROBE`, `run_probe`, `failures`,
    `assert_all_pass` and `run_spec`.
- **`live_equiv.rs`:**
  - the expression, primitive and tree builders;
  - `live`, `live_with` and the three verdict asserts;
  - the whole-file chunk helpers (`str_table`, `bhav_chunk`, `str_chunk`,
    `cli`, `scratch_dir`, `write_with_map`);
  - the parameter-domain helpers (`domains`, `with_domains`,
    `defensive_pair`, `literal_call`).
- **`cli_lift.rs`:**
  - `TEST_DIR_SEQ`, `CleanupDir` and the CLI and directory helpers;
  - the synthetic install fixtures (`one_node_bhav` to `run_lift`).
- **`open_pack_behavioral.rs`:** the GUID and motive constants, the VM
  loaders, `PackVmFixture` and `played_sounds`.

Section banners (`// ---` and `// ===` blocks) move with the item they
head. Some stay in a root because the item they head stayed there:

- `Running` above `struct Observed` in `harness.rs`;
- `Collecting files` above `open_pack` in `tests.rs`;
- `Whole-file checker` above `str_table` and `Parameter domains` above
  `domains` in `live_equiv.rs`.

`The harness` still heads the `mod harness_tests;` declaration in
`tests.rs`.

### Visibility raises

None of the five files has a `pub` or `pub(crate)` item, before or after,
so nothing outside these files can see a difference. The base `harness.rs`
has five `pub(super)` items, and all five are unchanged. The split adds
these `pub(super)` raises, each for an item that a sibling module or the
root uses:

- `harness/setup.rs`: `library_behaviors`, `CASE_STACK`, `on_case_thread`,
  `elide`, `compile_source`, `stub_chunks`, `content_error`, and the method
  `EntryLabel::shown`.
- `harness/lot.rs`, `impl Lot` methods: `build`, `tree`, `interaction`,
  `menu_names_interaction`, `attr_label`, `attr_indices`, `runs_at_once`,
  `displayed_name`, `menu_name`.
- `harness/world.rs`: `set_funds`, `empty_world`, `new_dialog_kinds`,
  `tuning`, and the methods `Observed::{new, fault, stopped}`.
- `harness/game.rs`: `turn`, `Step`, `real_turn`, `returned_stack_obj`,
  `motive_changes_pending`, `settled`, and the methods `Game::settle` and
  `Ids::{resolve, name, who}`.
- `harness/case.rs`: `run_case`.
- `harness/tree.rs`: `run_tree`, `run_interaction`.
- `harness/check.rs`: `check`.
- `tests/harness_tests/menus.rs`: `REVIEW` (used by a `flow` test) and
  `two_definitions_with` (used by an `idle_main` test).

That is 40 raises: 23 items and 17 methods. The root brings each raised
item in with a plain `use`. The raised methods need no `use`.

`setup`'s moved code calls `super::open_regular_file` and
`super::stub_range`, the parent `test_runner`'s helpers. From `setup`,
`super::` now means `harness`, so the root imports both with a comment:

```rust
// The parent's file helpers, which `setup`'s moved code names as `super::`.
use super::{open_regular_file, stub_range};
```

Both paths resolve to the same functions as before.

### rustfmt rewrites

`cargo fmt` changed four tokens at three sites:

- `harness/game.rs` `turn` and `returned_stack_obj`: the `pub(super)`
  raise makes each signature too wide, so rustfmt wraps the parameters and
  adds a trailing comma.
- `tests/harness_tests/menus.rs` `two_definitions_with`: after the
  four-space dedent the `chunk` closure fits on one line, so rustfmt drops
  the block around its single expression:
  `|iff, c| { ChunkData { .. } }` becomes `|iff, c| ChunkData { .. }`.

Neither changes meaning: a trailing comma in a parameter list and a block
holding only a tail expression are equivalent to their originals.

rustfmt also rewrapped the lines of seven items without changing their
tokens:

- the three items above;
- in `tests/harness_tests/`, after the dedent:
  `a_name_the_file_lacks_is_a_setup_error_when_the_menu_faults` (`flow`),
  `idle_main_replaces_only_the_definitions_given_it` (`idle_main`),
  `given_create_refuses_the_runners_reserved_guids` (`probe`) and
  `expect_objects_counts_and_checks_each_object` (`rooms`).

## Verification

The base is `origin/main` at `08b732d7a` (#676), and both trees ran the same
gates. #676 touches none of the five files, and they are byte-identical to
their `1d5eb142a` versions, where the split was first verified with the same
results.

- **Token audit.** A lexer-aware comparison of each base file against its
  new root and modules. String, char and raw-string literals are single,
  byte-exact tokens, and comments are trimmed tokens.
  - Each side is cut into top-level items, with the inline `harness_tests`
    flattened.
  - Before comparing, the audit drops `pub(super)` and the new glue: the
    `//!` headers of new files, `use super::*;`, `mod` declarations, root
    `use` lines and the commented import above.
  - Every group matched as an item multiset (base/head): `harness` 92/92,
    `tests` 118/118, `live_equiv` 140/140, `cli_lift` 76/76 and
    `open_pack_behavioral` 66/66.
  - The only exceptions are the rustfmt rewrites listed above.
  - The string literals match exactly: 239, 878, 740, 1,341 and 230. So do
    the `#[test]` attributes: 0, 80, 86, 44 and 14.
  - As a check on the audit, indenting one line inside a raw string in a
    copy of the tree made it fail.
- **API.** Every group has the same `pub` and `pub(crate)` items before and
  after: none. `cargo doc --release -p sims-antics --no-deps
  --document-private-items` gives the same 13 warnings, all from other
  files.
- **Gates.**
  - `cargo fmt --all -- --check` passes.
  - `cargo check --release -p sims-antics --no-default-features` passes, and
    its `--lib` tests give 181 passed in both trees.
  - `cargo clippy --release --workspace --all-targets -- -D warnings`
    passes.
- **Tests.** `cargo test --release -p sims-antics` gives 1,844 passed,
  0 failed and 0 ignored in both trees: lib 229, bin 7, integration 1,608.
  - The (name, outcome) multisets are identical once the topic segment is
    dropped from the 223 moved tests.
  - No files are left in `$TMPDIR`.
- **`open-pack/`.**
  - `build` gives 65 files, SHA-256-identical to the reference pack.
  - `check`, `fmt --check`, `lint --deny-warnings` and `lint --fix
    --dry-run` all pass, with 0 fixes.
  - `verify` reports 28 lock invariants proven, and `test` gives 156/156.
- **Repository check.** `python3 scripts/check_repository.py --history
  HEAD` reports 0 violations.

`open-pack/tests/README.md` still names the spec-coverage test by its old
path, `open_pack_behavioral::every_open_pack_object_has_a_behavioral_spec`.
Its path is now
`open_pack_behavioral::compile::every_open_pack_object_has_a_behavioral_spec`.
The README is outside this change's scope and is left to a docs follow-up.

## Review

One independent review (GPT-6.2 Sol, high) found no P0, P1 or P2 issues.

- It repeated the token audit. Every original item appears once, and the
  raw `.antics` literals match byte for byte.
- It found no change to an assertion, attribute, doc link, name resolution
  or shared static.
- All 40 raises match the list above, and each has a caller outside its
  module.
- Its own release run gave 1,844 passed, with the same test names once the
  topic segment is dropped.

Its P3 notes, all fixed in this ADR:

- the rustfmt rewrites are four tokens at three sites;
- `live_equiv` has 86 `#[test]` attributes, not 92;
- the list of banners that stay in a root was incomplete;
- the stale README test path, recorded above for a follow-up.

No code changed, so no second round ran.

## Reopen if

A topic module needs to grow past about 1,000 lines, or another test binary
needs these fixtures.
