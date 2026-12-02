# Split three `sims-vm` integration test files into topic modules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/tests/integration/{resize, boot,
  build_terrain_pool_roof}.rs` and the new `resize/`, `boot/` and
  `build_terrain_pool_roof/` modules. `tests/interpreter/` is untouched.

This change only moves tests. No test logic, assertion, fixture, pin or
expectation changed. The test binary is still `integration`. Each moved test
gains one path segment, its topic module: `resize::first_tick::…` instead of
`resize::…`.

## Context

Three files in the `integration` binary had grown past 2,600 lines:
`resize.rs` (3,234), `boot.rs` (2,937) and `build_terrain_pool_roof.rs`
(2,651). Each mixed shared fixtures, byte-encoding helpers, pinned hashes
and dozens of unrelated tests.

## Decision

Each file is now a slim root that keeps its module docs, imports, the
fixtures and helpers its topics share, the `mod` declarations and the
re-exports. The tests, and the constants and helpers that belong to one
topic, moved to these modules:

| File | Root | Modules (lines) |
| --- | --- | --- |
| `resize` | 104 | `first_tick` 916, `load` 819, `formats_later` 628, `visits` 470, `formats` 344 |
| `boot` | 184 | `goth_day` 652, `player` 644, `imports` 615, `pie_menus` 396, `snack` 284, `goth_ticks` 210 |
| `build_terrain_pool_roof` | 265 | `parity` 924, `regressions` 795, `tools` 567, `wall_refunds` 117 |

`resize::first_tick` is one test of about 910 lines, which cannot be split
without changing it.

What each module holds:

- `resize`: the root keeps the Goth house fixtures (`resized`, `with_goth`,
  `with_goth_people`).
  - `formats`: the byte encodings of save formats 7 to 10 and 12, and the
    motion, layer, animator and routing encodings that later formats reuse.
  - `formats_later`: formats 5, 6, 11 and 13 to 31, the world copies they
    compare, and `digest`.
  - `load`: the resize, the clear, the arrays, the type table, the objects,
    the people, the controllers, the rooms and the household.
  - `visits`: the selected Goth, the object visits and the end of the load.
  - `first_tick`: the first tick against the original.
- `boot`: the root keeps `every_start_gives_one_state`, `digest`, the
  `format_24_bytes`..`format_31_bytes` encodings and `without_saved_targets`.
  - `goth_ticks`: the tick-33 and tick-1103 pins, `GOTH_VIEW_CENTRE`, tick
    33 and the footsteps.
  - `imports`: Old Town and imported homes, opening and importing a
    neighborhood.
  - `pie_menus`: pie menus, joining, visitors, listing every object.
  - `snack`: the snack order, the school bus, the salesman, selecting
    another Goth.
  - `goth_day`: the day-long pins and draw offsets, and the whole day under
    strict mode and under the recorded frames.
  - `player`: a newbie's route, cancelled snacks, pausing, dialogs, texts
    and several days of play.
- `build_terrain_pool_roof`: the root keeps the synthetic world, object
  and interpreter builders.
  - `tools`: terrain, water, pool and roof tools with Undo and Redo.
  - `regressions`: the live Goth lot round trip and the guard regressions.
  - `parity`: the two Build Mode parity sweeps.
  - `wall_refunds`: the wall-demolition portal refund and a refused Redo.

Each new module starts with `use super::*;`. A constant or helper that one
topic defines and another uses became `pub(super)`, and the root brings it
in with a plain `use`: 37 items in `resize`, 20 in `boot` and none in
`build_terrain_pool_roof`. No other text changed. No item is `pub` or
`pub(crate)`, so nothing outside these files can see a difference.

## Verification

- **Verbatim.** Every test, helper, constant and doc comment of the three
  original files reappears in the new files: 159, 157 and 37 chunks, none
  missing. The comparison ignores whitespace and the optional trailing
  commas rustfmt adds when it reflows a line. The only new text is the
  `//!` module headers, each module's `use super::*;`, the `mod`
  declarations, the root `use` lines and the `pub(super)` raises. The roots' module docs are byte-identical. The `#[test]` counts
  are unchanged: 11, 28 and 18.
- **Gates.** `cargo fmt --all -- --check` and
  `cargo clippy --release --workspace --all-targets -- -D warnings` pass.
  The repository check (`scripts/check_repository.py --history HEAD`) reports
  0 violations. `cargo test --release -p sims-vm`, run without the private
  install and captures and again with them, gives the same pass, fail and
  ignore totals as the base commit `fae36ebdd`. Every binary other than
  `integration` has the same test-name multiset. In `integration`, the
  multiset is the same once the topic segment is dropped from the moved
  tests' names: 1,612 passed, 0 failed and 6 ignored in each run, with 57
  tests renamed. No files are left in `$TMPDIR`. After rebasing onto
  `a8f727ae8`, the same gates pass with the same totals, and `integration`
  is identical to the pre-rebase run. The only other differences are 182
  `interpreter` tests that #659 moved into topic modules. Their test names
  and outcomes are unchanged.

## Review

One independent review (GPT-6.2 Sol, high) found no P0 or P1 issues. All
57 tests keep their bodies, attributes, docs and pins, every moved name
gains exactly one topic segment, and no identifier resolves differently.
It also matched the before and after logs by name and outcome once the
topic segment was dropped. Its P2 note said the format ranges given for
`formats` and `formats_later` overlapped. Its P3 note said the
verification list left out `use super::*;`. Both are fixed: in this ADR,
and in the two modules' `//!` headers. No test changed, so no second round
ran.

## Reopen if

A topic module needs to grow past about 1,000 lines, or another binary
needs these fixtures, which would then belong in `common.rs`.
