# Split `sims-ui`'s household, Create-a-Family, Buy and Build panels into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/household.rs` and the new `household/` modules;
  - `crates/sims-ui/src/caf.rs` and the new `caf/` modules;
  - `crates/sims-ui/src/buy.rs` and the new `buy/` modules;
  - `crates/sims-ui/src/build.rs` and the new `build/` modules.

This change only moves code. Nothing changed in:

- UI layout, hit testing or pixel rendering;
- household snapshot, Create-a-Family, Buy or Build logic;
- keyboard or mouse handling;
- error messages or test assertions.

It completes the `sims-ui` split that [the HUD and dialog split](20261202-modularize-sims-ui.md) started.

## Context

Four `sims-ui` panel files were 2,360 to 3,084 lines each, 11,218 lines in total:

| File | Lines on `main` |
| --- | --- |
| `household.rs` | 3,084 (2,019 production, 1,065 inline tests) |
| `caf.rs` | 2,980 (a 1,655-line `impl CafController`) |
| `buy.rs` | 2,794 (2,153 production, 641 inline tests) |
| `build.rs` | 2,360 |

Unrelated work kept touching the same files.

## Decision

Each file is now a slim root plus focused modules under a directory of the same name. Each root keeps:

- its module docs and imports;
- its constants and resource IDs;
- the types whose private fields several modules read;
- the re-exports.

Every module starts with `use super::*;`. The test roots `household/tests.rs` and `buy/tests.rs` also import, by name, the test-only helpers they use from sibling modules (for example `use super::signs::{ZODIAC_PROFILES, nearest_sign};`). Items, methods and five fields that one module defines and another uses are `pub(super)`. The fields are:

- `BuyCatalog::{rating_labels, sell_labels}`;
- `BuildCatalog::{terrain_subtools, water_subtools, roof_patterns}`.

Each root re-exports every moved `pub` and `pub(crate)` item, so every `sims_ui::{household, caf, buy, build}::X` path is unchanged. Shared private helpers are imported into the roots with plain `use`.

### `household` (437-line root)

The root keeps:

- the clock and budget globals;
- `PetKind`, `JobPanel`, `Resident`, `Work` and `WorkLevel`;
- the personality, zodiac, skill and interest word tables;
- the person-data word constants;
- `PortraitBadge` and `Snapshot`.

| Module | Lines | Contents |
| --- | --- | --- |
| `signs` | 92 | zodiac profiles, `zodiac`, `nearest_zodiac_sign`, `relation_zodiac` |
| `acquaintances` | 297 | `Acquaintances`, `Relation`, the relationship-list run (see below), `person_data_for_guid`, `first_relation`, `relations` |
| `snapshot` | 452 | `impl Snapshot`, `money`, US English decoding, `lot_family`, `friends_family` |
| `careers` | 291 | `Careers`, titles, grade strings |
| `fame` | 200 | `Fame`, `friend_star_power` |
| `faces` | 298 | `Faces`, portraits, moods, catalog names and bios |

The inline tests are now in `household/tests.rs`, which keeps the shared fixtures in 66 lines. The 14 tests moved, unchanged and in their original order within each file, into four files under `household/tests/`:

| File | Tests |
| --- | --- |
| `relation_lists` | 5 |
| `snapshot_text` | 4 |
| `career_panel` | 3 |
| `fame_rules` | 2 |

### `caf` (589-line root)

The root keeps:

- `id` and `RESOURCES`;
- the size, budget and color constants;
- `CafScreen`, `Age`, `Gender`, `SkinTone`, `MemberKind` and `Trait`;
- `Personality`, `SimAppearance`, `SimDraft` and `FamilyDraft`;
- `ConfirmKind`, `FocusField`, `ControlId` and `CafCommand`;
- the `CafController` struct;
- `look_slot`, which both `controller` and `actions` use.

| Module | Lines | Contents |
| --- | --- | --- |
| `texts` | 252 | `CafTexts`, loaded from `UIText.iff` |
| `text_field` | 104 | `TextFieldState`, `char_byte_index` |
| `layout` | 158 | `CafLayout` |
| `controller` | 437 | constructors, accessors, tooltips, pointer and key input |
| `actions` | 422 | clicks, edits, confirmations, `hit_test` |
| `drawing` | 563 | `draw`, the family and sim screens |
| `widgets` | 517 | confirmations, buttons, tooltips, text boxes, wells, bars and scaled images |

`impl CafController` is split at method boundaries across `controller`, `actions`, `drawing` and `widgets`.

### `buy` (407-line root)

The root keeps:

- `BuyZone`, `BuySort`, `BuyPageMemory` and the `BuyState` struct;
- `UsageRestriction` and `BuyItem`;
- the category bit and bitmap tables;
- the grid constants;
- `resource_ids`.

| Module | Lines | Contents |
| --- | --- | --- |
| `state` | 147 | `impl BuyState` |
| `labels` | 264 | `RatingLabels`, `SellLabels`, `card_header` |
| `dispose` | 302 | the dispose slide, `SellInfo`, `layout_dispose_popup`, `draw_dispose_popup` |
| `catalog` | 510 | `BuyCatalog`, the OBJD offsets, TTAB usage, text decoding |
| `panel_layout` | 375 | widgets, `BuyLayout`, `layout`, `layout_with_sell`, the `commercial_{cat,back,sub}_bmps` lookups (the bitmap tables stay in the root) |
| `drawing` | 186 | `draw`, `draw_with_slide` |

The inline tests are now `buy/tests.rs`: 641 lines, 15 tests, with unchanged paths.

### `build` (438-line root)

The root keeps:

- `id` and `resource_ids`;
- the layout, string-table and OBJD constants;
- the subtool enums and entries;
- `BuildSubtoolAction` and the `BuildState` struct.

| Module | Lines | Contents |
| --- | --- | --- |
| `state` | 131 | `impl BuildState` |
| `catalog` | 750 | `BuildCatalog`, `tool_for_build_mode_type`, `BuildSwatches`, roof patterns, tables, tool tips, CTSS |
| `panel_layout` | 782 | widgets, popups, `BuildLayout`, `layout` (616 lines on its own) |
| `drawing` | 286 | `draw`, `draw_with_catalog`, popup cards |

### Placement and naming notes

- Five private helpers sit beside their only callers:
  - `commercial_{cat,back,sub}_bmps` in `buy::panel_layout`;
  - `lot_family` and `friends_family` in `household::snapshot`.
- `look_slot` sits in the `caf` root, because `controller` and `actions` both use it.
- A run of lines on `main` stays together, in its original order, in `household::acquaintances`. The run is:
  - `VISITOR`, `LISTED_ANYWAY` and `FAME`;
  - `pick_title`;
  - `person_data_for_guid`, `person_data`, `first_relation` and `relations`.

  The run has two doc comments that were already misplaced on `main`, and both stay where they were:
  - the doc above `VISITOR` describes `relations`;
  - the doc above `pick_title` describes `person_data`.

  Keeping the run whole means the code moved without being edited. Re-attaching those docs is left to a later docs change.
- The household relationship module is named `acquaintances`, not `relations`, because a fn `relations` already exists. A module with the same name as a fn makes rustdoc links ambiguous.
- The Buy and Build layout modules are named `panel_layout`, not `layout`, for the same reason: both crates have a `layout` fn.

## How it was checked

- **Token check.** Every original range was found again, token for token, in the new files. The comparison ignores whitespace, `pub(super)` and trailing commas before a closing bracket.
  - The only added tokens are the module headers, the `mod` lines, the re-exports, the roots' private imports, the test roots' named imports of test-only helpers and the impl-block wrappers.
  - For each root, the original lines that were not moved match the new root exactly, once the inserted declarations are taken out. The one exception is `look_slot`, which now sits at the end of the `caf` root.
- **Formatting.** `rustfmt` reflowed lines in two places. Tokens and behavior are unchanged; only line breaks and trailing commas differ.
  - Five signatures grew past the width limit when they became `pub(super)`: `relations`, `decode_bounded_entry`, `draw_confirm`, `draw_remaining_points_bar` and `draw_personality_bar`.
  - After the 4-space dedent, rustfmt joined the wrapped `make_neighbor` closure in `fame_rules`.
- **Paths.** The `pub` and `pub(crate)` names at the four roots and at `lib.rs` are the same before and after.
- **Docs.** `cargo doc` gives the same warnings as on `main`, 11 warnings by default and 13 with `--document-private-items`. One pre-existing warning now points at `household/acquaintances.rs`.
- **Tests.** The release test list for `sims-ui` and `sims-game` has 845 entries in both, including the custom ratchet harness. The lists match name for name once the 14 household tests drop their one added path segment (`household::tests::<file>::<name>`). The 15 Buy test paths match exactly.
- **Release gate:**
  - `cargo fmt --all -- --check`;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`;
  - `sims-ui` and `sims-game` tests with and without the private captures. Each run gives 840 passed, 0 failed and 4 ignored, the same as on `main`. The test-name and status multisets match `main` once the household segment is dropped;
  - the ratchet: 28/28 scenes `ok`, with every per-scene score identical to `main`, and `ratchet.txt` unchanged;
  - no files left in `$TMPDIR`;
  - `scripts/check_repository.py --history HEAD`: 0 violations.

## Review

There were two read-only review rounds with a second model. Neither found a P0 or P1 problem.

- **Round 1** asked for the five signature reflows and the `make_neighbor` reflow to be reverted. Both are forced by the `cargo fmt --check` gate, so they stay and are documented above. Its P2s moved `VISITOR` and `LISTED_ANYWAY` back with `relations`, and `look_slot` into the `caf` root.
- **Round 2** found only P2 inaccuracies in this ADR, all fixed: the rustdoc counts, the test-list wording, the Buy bitmap tables, the test-root imports, and a string-continuation note that did not apply.

Residual (P3): two doc comments that were already misplaced on `main` stay above `VISITOR` and `pick_title` (see above).

## What would reopen it

Nothing, unless a module grows past about 1,000 lines. `build::panel_layout`, at 782 lines, is the closest: it is mostly the single 616-line `layout` fn. If any module does grow that far, split it the same way.
