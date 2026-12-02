# Split `world.rs` and four integration test files into modules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-sim/src/world.rs` and the new `world/` modules,
  and four integration test files with their new topic modules:
  `crates/sims-sim/tests/integration/neighborhood_store.rs`,
  `crates/sims-game/tests/integration/neighborhood_shell.rs`,
  `crates/sims-render/tests/integration/lot_cache_parity.rs` and
  `crates/sims-people/tests/integration/lot.rs`.

This change only moves code. No behaviour changes, and no test logic,
assertion, fixture or pin changes. `World` keeps its fields, their order,
its derives and its serde form, so `Saved::FORMAT` (18), `PROTOCOL_VERSION`
(12) and `ALBUM_FORMAT` (2) are untouched. Every `pub` and `pub(crate)`
path in `sims_sim::world` and at the `sims_sim` root is the same. The
integration test binaries keep their names. Each moved integration test
gains one path segment, its topic module: `lot::lot_view::…` instead of
`lot::…`. The `world` unit tests keep their paths (`world::tests::…`).

## Context

This change splits five files of the core game crates that had grown
above 2,000 lines: `world.rs` (2,158), `neighborhood_store.rs` (2,050),
`neighborhood_shell.rs` (2,360), `lot_cache_parity.rs` (2,332) and
`lot.rs` (2,157). `world.rs` held the `World` struct beside about thirty
record types, scratch pointer flags, dialogs, requests and the `World`
methods. Each test file mixed shared fixtures with many unrelated tests.

## Decision

Each file is now a slim root. It keeps its module docs (`world.rs` has
none), its imports, the items its modules share, the `mod` declarations and
the re-exports.

| File | Before | Root | Modules (lines) |
| --- | --- | --- | --- |
| `world` | 2,158 | 450 | `construction` 358, `person_state` 261, `records` 248, `scratch` 218, `dialogs` 163, `tests` 162, `encoding` 134, `requests` 126, `usage` 97 |
| `neighborhood_store` | 2,050 | 82 | `write_back` 547, `formats` 541, `revisions` 469, `thumbnails` 432 |
| `neighborhood_shell` | 2,360 | 83 | `move_in_and_evict` 694, `bar_and_credits` 508, `lot_loop` 477, `saves_and_exports` 329, `magic_town` 293 |
| `lot_cache_parity` | 2,332 | 78 | `house05` 885, `two_tier` 854, `partial_restore` 277, `follows` 257 |
| `lot` | 2,157 | 68 | `lot_view` 564, `outfits_and_offsets` 559, `bobs_and_highlights` 367, `benches_and_caches` 352, `poses_and_light` 273 |

`lot_cache_parity::house05` and `lot_cache_parity::two_tier` each hold one
test of about 850 lines, which cannot be split without changing it.

What each module holds:

- `world`: the root keeps the imports, `TypesByGuidCache` and its private
  `TypesByGuid` index, and the `World` struct. `TypesByGuid` stays in the
  root because `World`'s methods in `construction` read its private
  fields. Moving it would have meant making those fields visible.
  - `scratch`: the `SCRATCH_PTR_*` flags, `ScratchPtrs` and its bit-plane
    serializer.
  - `requests`: neighborhood and trip requests, trip tails, and the
    `World::forget_trip_tail_below` method that drops a trip tail once
    the frame that asked has left the stack.
  - `person_state`: indicator queues, bound slots, outfits and portrait
    files.
  - `usage`: `ADVERTISEMENTS`, advertisements and house usage.
  - `dialogs`: `Dialogs` and `Dialog`.
  - `records`: headlines, person ticks, frame storage, type attributes,
    magic history, the budget, `Object` with its methods, `ROOM`,
    `Whereabouts` and `FULL_SIZE`.
  - `construction`: `forget_unknown_word`, and the `World` methods from
    `empty` to `empty_table`: making a world, types and clock seeding,
    reading a house, selection and registry queries. Next to the house
    readers is `reread_instance_lists`, which rebuilds the instance lists
    a load leaves.
  - `encoding`: the `World` methods from `encode` to `hash`: encoding,
    decoding, snapshots and the hash.
  - Each of these three modules has one `impl World` block. Its methods
    keep their original order with one exception. `reread_instance_lists`
    followed `empty_table` and now comes between `from_house` and
    `registered_people`.
  - `tests`: the former `#[cfg(test)] mod tests`, unchanged apart from
    one level of indent.
- `neighborhood_store`: the root keeps `install`, `sample_family` and
  `sample_neighborhood`.
  - `formats`: lot values, decoding, layout migrations, schema upgrades
    and the order made types keep.
  - `write_back`: neighborhood CRUD, writing a world back, family
    surnames, importing user data and adding character files.
  - `revisions`: store IDs and revisions, atomic saves, and bulldozing
    with its thumbnail.
  - `thumbnails`: lot thumbnails, their checks, compression and the older
    format.
- `neighborhood_shell`: the root keeps `temp_redb` and the point finders
  for lots, the bar and game commands.
  - `lot_loop`: the save, move-in, evict and bulldoze loop, music and
    volume, and moving into an edited vacant lot.
  - `magic_town`: move-in rollback, Magic Town, MagiCoins and the family
    bin.
  - `bar_and_credits`: resizing the shell, the Magic Town bar and the
    credits.
  - `saves_and_exports`: auto-saving the home lot, exporting HTML, and the
    family bin's Export button with its `sorted_files` helper.
  - `move_in_and_evict`: move-in refusals, hover highlights, the evict
    and bulldoze chain and switching kinds.
- `lot_cache_parity`: the root keeps `install`, `assert_parity` and
  `assert_parity_with_hit`. Both `two_tier` and `follows` use the last one.
  - `house05`: the cache against uncached drawing across House05's states.
  - `two_tier`: the cache's two tiers, its hits and the environment.
  - `follows`: tile object order, hidden people, slot lists and
    highlights.
  - `partial_restore`: partial tier-2 restores and deferred pans.
- `lot`: the root keeps `install`, `fixture_house`, the colour constants,
  and the `changed` and `pixels` helpers that several topics use.
  - `lot_view`: people drawn from a running lot's state and in the lot
    renderer's view, hidden behind the lot, and upstairs.
  - `bobs_and_highlights`: the plumb bob, hidden people, the pointed
    person and poses on the edge tiles.
  - `poses_and_light`: posture clips, people above the shown levels, room
    light and lamps, and benches in use.
  - `benches_and_caches`: Mortimer without his book, bench people, and
    cached poses and skinning.
  - `outfits_and_offsets`: costume suits and accessories, and negative
    animator offsets at the lot edge.

Each new module starts with `use super::*;`. The `world` root brings
every item that was `pub` back in with `pub use`, so
`sims_sim::world::Object` and `sims_sim::Object` still name the same item.
Two items that one module defines and another uses became `pub(super)`,
both in `world/records.rs`: the private `ROOM` constant and the private
`Object::from_instance`. No test helper was raised. The three that more
than one topic uses moved to their roots instead. No field and no
struct changed visibility.

## Verification

- **Verbatim.** Every line of the five original files reappears in the new
  files: 0 lines lost in each. That comparison strips `pub(super) ` and the
  tests module's one level of indent. A token comparison finds the same: 0
  tokens lost. The `world` root's tokens equal the original lines that no
  module took. The test roots' tokens differ from them only by the three
  moved helpers. The only new text is the `//!` module headers, each
  module's `use super::*;`, the `impl World {` and `}` lines around the
  methods in `construction`, `encoding` and `requests` (the original's
  one pair is gone), the `mod` declarations, the root `use` and `pub use`
  lines and the two `pub(super)` raises. The `#[test]` counts
  are unchanged: 5, 18, 13, 6 and 19.
- **API.** The `pub` and `pub(crate)` names declared or re-exported by
  `world.rs` (35) and `lib.rs` (134) are the same before and after.
- **Gates.** `cargo fmt --all -- --check` and
  `cargo clippy --release --workspace --all-targets -- -D warnings` pass.
  The repository check (`scripts/check_repository.py --history HEAD`)
  reports 0 violations.
  - `cargo test --release -p sims-sim -p sims-people -p sims-render -p
    sims-game` was run twice, without the private install and captures and
    again with them. Each run gives the same results as the base commit
    `24619168a`: 1,088 passed, 0 failed and 6 ignored.
  - The listed test names (1,095) and the per-binary multisets of test
    name and outcome are identical once the topic segment is dropped from
    the 56 moved integration tests.
  - The ratchet's 28 scenes print byte-identical lines.
  - `cargo doc` for `sims-sim`, with and without private items, gives the
    same warnings as the base.
  - No files are left in `$TMPDIR`.
  - After rebasing onto `ff52e1aea`, which includes #662, #663 and #664,
    the same gates pass against that commit with the same totals and
    identical multisets, ratchet lines and doc warnings. The squashed
    head then moved onto `2798992a4`, which changes only
    `docs/roadmap.md`.

## Review

Two rounds of independent review (GPT-6.2 Sol, high) found no P0 or P1
issues. Both rounds checked the `World` declaration, its serde attributes,
the CoW code, the format constants and the re-exports. They also checked
that every moved test keeps its body and gains exactly one segment.

- **Round 1** asked for four moves, all applied:
  - `reread_instance_lists` to `construction`, beside the house readers;
  - `forget_trip_tail_below` to `requests`, beside `TripTail`;
  - the surname test to `write_back` and the made-types test to
    `formats`;
  - the family bin Export test and `sorted_files` to `saves_and_exports`.

  It also asked to update the exact test path cited in
  `20261123-travel-chrome-native-audit.md`, which is done.
- **Round 2** found no P0, P1 or P2 issues. Its P3 notes on this ADR's
  scope sentence, method order and the new `impl World` lines are fixed
  above.
- **Residual (P3).** Older ADRs still name the files these tests used to
  live in, for example `tests/integration/lot.rs` or `tests/lot.rs`. They
  are dated records of what each change touched, and several already name
  paths from before the tests were gathered under `tests/integration/`. So
  they stay as written. Only the travel audit's exact test ID, which
  someone would run as written, was updated. The module lists above map
  each old file to its new modules.

## Reopen if

A module grows past about 1,000 lines, or a second crate needs the test
fixtures, which would then belong in that crate's `common.rs`.
