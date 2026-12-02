# Split `sims-vm`'s build, buy and placement files into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/src/{build, buy, placement}.rs` and the new
  `build/`, `buy/` and `placement/` modules. `placement/dynamic.rs` and
  `placement/find.rs` are unchanged.

This change only moves code. Nothing changed in:

- Build Mode, Buy Mode or placement rules;
- the wall-demolition 80% portal refund, Undo and Redo atomicity, or the
  catalog, budget and refund arithmetic;
- placement footprint, slot and collision checks;
- `Saved::FORMAT` (18) or `PROTOCOL_VERSION` (12);
- error variants or messages;
- any test.

## Context

Three files held most of Build and Buy Mode: `build.rs` (5,398 lines),
`buy.rs` (3,101) and `placement.rs` (2,904). Each mixed plan types, tile
predicates, diff checks and one or two large `impl Interpreter` blocks, so
unrelated reviews and merges touched the same file. `build.rs` had no tests,
`buy.rs` had a 20-line `mod tests` and `placement.rs` had a 104-line
`pub(crate) mod tests`, which `boot/save.rs` uses as
`crate::placement::tests::pool_object`.

## Decision

Each file is now a slim root. The root keeps:

- the module docs, unchanged;
- the imports;
- the constants and shared types: the Build Mode array numbers and prices;
  the Buy Mode global and data-word numbers; and placement's
  `PORTRAIT_SEARCH_RULES`, `PortraitPutPlan`, `Refreshing`, `Pending`,
  `Kept`, `Place`, the `data` and `word` modules and the grid constants;
- placement's existing `mod dynamic;` and `mod find;` and their re-exports;
- the re-exports and the `mod` declarations.

The `impl Interpreter` blocks are split at method boundaries across the
modules below. The two test modules moved whole to `buy/tests.rs` and
`placement/tests.rs`, and keep their visibility, so
`crate::placement::tests::pool_object` still resolves.

| File | Root | Modules (lines) |
| --- | --- | --- |
| `build` | 152 | `support` 650, `terrain` 578, `types` 558, `commit` 452, `water` 436, `land_diffs` 434, `history` 417, `walls` 355, `wallpaper` 312, `floors` 279, `pools_roofs` 277, `land_commit` 249, `cursor` 167, `geometry` 154, `preview` 69 |
| `buy` | 91 | `cursor` 694, `held` 640, `rules` 617, `commit` 617, `types` 289, `mode` 190, `tests` 20 |
| `placement` | 257 | `links` 442, `portrait` 361, `query` 349, `removal` 324, `stars` 309, `turn` 291, `standing` 250, `moves` 197, `tests` 104, `redraw` 99 |

What each module holds:

- `build`:
  - `types`: wall styles, prices, cursors, drag modes, plans, history
    entries, and the terrain, water, pool and roof plan types.
  - `geometry`: corner snapping, cursor positions and drag segments.
  - `support`: whether a tile, wall edge or the objects on it allow building.
  - `walls`, `floors`, `wallpaper`: planning each tool's edits.
  - `cursor`: the Wall Cursor and refreshing the architecture.
  - `commit`: committing wall, floor and wallpaper plans, and the cell diffs.
  - `history`: Undo and Redo for walls, floors and wallpaper.
  - `preview`: previewing every plan on a copy of the world.
  - `terrain`, `water`, `pools_roofs`: tile and vertex checks and planning.
  - `land_diffs`: checking and applying terrain, water, pool and roof diffs.
  - `land_commit`: committing those plans, on an interpreter and on a `Lot`.
- `buy`:
  - `types`: placements, cursors, purchases, sell refunds, mode helpers.
  - `mode`: switching the panel mode and the come-and-see marker.
  - `rules`: whether an object can be bought, picked up, deleted or sold.
  - `cursor`: picking up, moving, turning and rechecking the held object.
  - `commit`: buying, selling, Undo and Redo of purchases, cancelling.
  - `held`: the tile cursor, turning, callbacks and fit tests.
- `placement`:
  - `redraw`: head slot redraws and which primitives read no animator.
  - `links`: grids, slots and link words; capture, unlink and relink.
  - `standing`: the placement cursor and what stands on a tile.
  - `query`: footprints, definition words, functions, moving trees, portals.
  - `moves`: taking one object off and putting one on.
  - `portrait`: portrait placement plans and objects placed from outside.
  - `stars`: star pools, marks and head slots.
  - `removal`: taking objects off and removing them.
  - `turn`: putting and turning objects, offsets, wall sides and steps.

Each new production module starts with `use super::*;`. The moved test
modules keep their own imports: `buy::tests` imports only `SellRefund`, and
`placement::tests` uses `use super::*;` as before. Items, methods and struct
fields that one child defines and another uses became `pub(super)`. That
gives them the reach they had as private items of the old file: the parent
module and its children.

| File | `pub(super)` items | methods | fields |
| --- | --- | --- | --- |
| `build` | 44 | 2 | 0 |
| `buy` | 6 | 15 | 2 |
| `placement` | 13 | 10 | 1 |

No other text changed.

The roots re-export every moved item at its old visibility: `pub use` for
public items and `pub(crate) use` for crate-internal ones. Plain `use` brings
in the private helpers that the root, a sibling, `dynamic`, `find` or the
tests need. So every `pub` and `pub(crate)` path under `crate::build`,
`crate::buy` and `crate::placement`, and every `sims_vm::X` re-export,
resolves as before at the same visibility. Private helpers that only one
module uses, such as `build::support::is_road_tile`, are not re-exported.
They are now reachable only inside their defining submodule, just as a
private item is. Two `pub(crate)` re-exports are now used only inside one module,
`buy::collect_placement_ids` and `placement::portrait_start`. Each carries
`#[allow(unused_imports)]` and a comment, as `coop.rs` already does, so the
path stays without a lint. The guarantee covers source paths:
`std::any::type_name` would now name the defining submodule, and nothing in
the workspace calls it on these types.

## Verification

- **Verbatim.** Every item, method, doc comment and test of the three
  original files reappears in the new files: 225, 119 and 146 chunks, none
  missing. The comparison ignores whitespace and the optional trailing
  commas rustfmt adds when it reflows a line. The only new text is the
  module headers, `mod` declarations, re-exports, the `impl` headers and
  closing braces at the split points, the `pub(super)` raises and the two
  allow attributes. The roots' module docs are byte-identical, and
  `dynamic.rs` and `find.rs` are byte-identical.
- **API.** `cargo doc -p sims-vm`, with and without
  `--document-private-items`, produces the same multiset of pages once each
  page under a new submodule is mapped back to its old module. The only
  extra pages are the 30 new submodules' index pages in the private-items
  build. No page outside `build`, `buy` and `placement` was added or
  removed. Their content differs only where it links to source: for
  example, `Interpreter::build_cursor_open` now links to `build/cursor.rs`
  instead of a line of `build.rs`. Rustdoc warnings are identical in both
  modes.
- **Gates.** `cargo fmt --all -- --check` and
  `cargo clippy --release --workspace --all-targets -- -D warnings` pass.
  The repository check (`scripts/check_repository.py --history HEAD`) reports
  0 violations. `cargo test --release -p sims-vm -p sims-game`, run without
  the private install and captures and again with them, gives the same
  per-binary pass, fail and ignore counts and the same test-name multisets
  as the base commit `4a6e20b35`: 2,045 passed, 0 failed and 9 ignored in
  each run. That covers `wire_golden`, Scenarios 1–4 and 3B, `coop_soak`,
  and 28/28 ratchet scenes `ok`, with a ratchet table identical to the
  base's. No files are left in `$TMPDIR`. After rebasing onto `fae36ebdd`,
  the same gates pass with the same totals and ratchet table. The only
  test-name differences are ten `boot::save::tests` paths that #657 moved
  into submodules; their test names are unchanged.

## Review

One independent review (GPT-6.2 Sol, high) found no P0 or P1 issues: no
dropped, duplicated or re-resolved code, every `pub` and `pub(crate)` path
kept, and the three moved tests unchanged. Its two P2 notes and one P3 note
were about this ADR's wording: private helper paths, rustdoc source links
and the test modules' imports. All three are fixed above. No code changed
after the review, so no second round ran.

## Reopen if

A later change needs one of these modules to grow past about 1,000 lines,
or the shared constants and types need to move out of the roots.
