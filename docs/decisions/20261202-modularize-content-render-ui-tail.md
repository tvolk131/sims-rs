# Split `people`, `build_preview`, `album` and `assets` into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/people.rs` and the new `people/` modules;
  - `crates/sims-render/src/build_preview.rs` and the new `build_preview/` modules;
  - `crates/sims-ui/src/album.rs` and the new `album/` modules;
  - `crates/sims-render/src/assets.rs` and the new `assets/` modules.

This change only moves code. Nothing changed in:

- loading people, skeletons, suits or meshes;
- the terrain, water and roof previews;
- the album's layout, hit testing, input or drawing;
- decoding or caching art;
- error messages or test assertions.

## Context

These were the last production files over 2,200 lines in `sims-content`, `sims-render` and `sims-ui`, 10,397 lines in total:

| File | Lines on `main` |
| --- | --- |
| `people.rs` | 2,955 (848 of them inline tests) |
| `build_preview.rs` | 2,873 (604 of them inline tests) |
| `album.rs` | 2,336 (a 1,650-line `impl PhotoAlbumDialog`) |
| `assets.rs` | 2,233 (a 949-line `impl Assets`, 487 lines of inline tests) |

## Decision

Each file is now a slim root plus focused modules under a directory of the same name. Each root keeps:

- its module docs and imports;
- the constants several modules share;
- the types whose private fields several modules read;
- the `mod` lines and re-exports.

Every module starts with `use super::*;`.

- **Module-level items** that one module defines and another uses are `pub(super)`, and the root imports them with plain `use`. A `tests.rs` imports the test-only helpers it uses by name from the sibling that defines them, for example `use super::roof::strip_bmp_ext;`.
- **Methods** that another module's impl block calls are `pub(super)` as well. They need no import or re-export.
- **Struct fields** keep their visibility.
- **Re-exports.** Each root re-exports every moved module-level `pub` and `pub(crate)` item, so every path under `sims_content::people`, `sims_render::{build_preview, assets}` and `sims_ui::album` is unchanged.

Inline tests are now in a `tests.rs` beside the modules. Their paths are unchanged, for example `people::tests::<name>`. `assets::tests` stays `pub(crate)`, because `scene`'s tests use its synthetic sprite helpers.

### `people` (294-line root)

The root keeps `Skeleton`, `Bone`, `Profile`, `People`, `AvatarRegistry`, the body-string word constants, `SkeletonEntry` and `ExportedSkeletons`.

| Module | Lines | Contents |
| --- | --- | --- |
| `registry_load` | 669 | `AvatarRegistry::load` and `load_with_pool` (657 lines on its own) |
| `registry_skeletons` | 224 | the registry's diagnostics, skeleton lookups and exports |
| `person_types` | 629 | `impl People`, suit-head matching, body strings and skin tones |
| `skeleton_files` | 330 | `skeleton_name`, `skeleton_scales`, mesh bones, CMX, BCF and suit readers |
| `tests` | 849 | 17 tests |

### `build_preview` (140-line root)

The root keeps the tile, roof and terrain constants, `is_road_floor` and `OverlayStats`. It also keeps `ScreenVertex` and `RoofVertex` under the original "Shared Geometry" banner. Several modules share them and read their private fields.

| Module | Lines | Contents |
| --- | --- | --- |
| `terrain` | 364 | the terrain tool overlay, and `vertex_exceeds_slope`, the slope limit that only raising and lowering use |
| `water` | 411 | the water and pool digging preview |
| `roof` | 477 | the roof pitch, style and pattern catalog, the preview entry points and `roof_daylight_cap` |
| `roof_layer` | 451 | `draw_roof_layer` (405 lines on its own) and its sun shading |
| `lot_geometry` | 161 | corner heights, walls, water, blocking objects, projection |
| `raster` | 324 | depth-tested, alpha-blended quads, triangles, lines and markers |
| `tests` | 605 | 7 tests |

The section banners move with their sections.

### `album` (276-line root)

The root keeps:

- the string-table, control and color constants, and `load_art`;
- `PhotoId`, `AlbumEntry`, `AlbumSnapshot`, `AlbumCommand`, `AlbumKey`, `EditFocus`, `ControlId` and `AlbumLayout`;
- the `PhotoAlbumDialog` struct;
- `WrappedLine`, whose private fields `input` and `drawing` read. It now sits at the end of the root.

| Module | Lines | Contents |
| --- | --- | --- |
| `labels` | 156 | `AlbumStrings`, loaded from `UIText.iff` |
| `state` | 262 | opening, selection, drafts, the caret blink, edits |
| `panel_layout` | 391 | `layout`, hit testing, which controls are enabled |
| `input` | 444 | pointer, scroll and key input |
| `drawing` | 664 | `draw`, its buttons, inputs and caption, and the drawing helpers |
| `text` | 193 | wrapping text, moving the cursor, drawing text |

`impl PhotoAlbumDialog` is split at method boundaries across `state`, `panel_layout`, `input` and `drawing`. The layout module is named `panel_layout`, like the Buy and Build layout modules.

### `assets` (275-line root)

The root keeps:

- `HeadlineSprite`, `Part`, `Definition`, `BaseAssets`, the cache types and `Assets`;
- `read_pools`, which only `BaseAssets` calls. It now sits at the end of the root.

| Module | Lines | Contents |
| --- | --- | --- |
| `setup` | 232 | constructors, accessors and the hooks tests use to fill the assets |
| `headlines` | 322 | headline sprites and pictures, with their definition word indices and bitmap decoding |
| `floors_and_pools` | 193 | floors, pool and water tiles, shadow masks |
| `walls` | 152 | wall patterns, shapes and trims |
| `objects` | 333 | definitions, wall parts, files, draw groups and the cached lookups |
| `decode` | 293 | definition words, floor masks, palettes, SPR2 decoding, legacy SPR# origins, loading draw groups |
| `tests` | 490 | 5 tests |

`impl Assets` is split at method boundaries across `setup`, `headlines`, `floors_and_pools`, `walls` and `objects`. The second, one-method `impl Assets` block on `main` stays a block of its own in `objects`.

## How it was checked

- **Byte check.** Every non-blank line of the four originals reappears unchanged, except seven signatures that rustfmt rewrapped (see below). The comparison removes only the `pub(super) ` prefixes and the 4-space test dedent. The added lines are module headers, `mod` lines, `use super::*;`, imports, re-exports and impl-block wrappers.
- **Token check.** Every original range was found again, token for token. For each root, the original lines that were not moved match the new root exactly, once the inserted declarations are taken out.
- **Formatting.** `rustfmt` rewrapped seven signatures that grew past the width limit when they became `pub(super)`:
  - `decode_body_string_table` and `read_bcf_skeletons`;
  - `draw_quad_outline`;
  - `wrap_text_ranges` and `draw_text`;
  - `legacy_spr_frame_left` and `headline_picture_from_iff`.

  Two byte-string literals in the `people` tests use `\` line continuations. One of them, `valid_skn`, has indented continuation lines, so the dedent changes only whitespace that the continuations skip. Its bytes are unchanged.
- **Paths.** The `pub` and `pub(crate)` names at the four roots and at the three crates' `lib.rs` are the same before and after.
- **Docs.** `cargo doc` gives the same warnings as on `main`, with and without `--document-private-items`. The one warning in these files was already on `main`: a public doc links to the private `decode_body_string_table`. It now points at `people/person_types.rs`.
- **Tests.** The release test list for `sims-content`, `sims-render`, `sims-ui` and `sims-game` has 1,221 entries on both sides, identical name for name. No test path changed.
- **Release gate, on `main` and on this branch:**
  - `cargo fmt --all -- --check`;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`;
  - the four crates' tests with the private captures unset and set. Each run gives 1,214 passed, 0 failed and 6 ignored, the same as `main`, and the test-name and status multisets are identical;
  - the ratchet: 28/28 scenes `ok`, with every per-scene score identical to `main`;
  - no files left in `$TMPDIR`;
  - `scripts/check_repository.py --history HEAD`: 0 violations.

## Review

There were two read-only review rounds with a second model. Neither found a P0 or P1 problem.

- **Round 1** raised placement P2s:
  - `read_pools` went back to the `assets` root beside its only caller;
  - `legacy_spr_frame_left` went to `decode`, which both its users import from;
  - `vertex_exceeds_slope` went to `terrain`.

  `MAX_TERRAIN_SLOPE_DELTA` stays with the other terrain constants in the root. Round 1 also corrected ADR wording and one line count.
- **Round 2** asked for this ADR to describe imports and re-exports precisely, and to name the dedented literal. Both are fixed.

Residual (P2): only `Assets::load_definition` in `objects` uses `ANIMATED`. It stays in `decode` with the other OBJD word-index constants (`GROUP` to `ANIMATED`), which are one run on `main`.

## What would reopen it

Nothing, unless a module grows past about 1,000 lines. `people::tests`, at 849 lines, is the closest. If any module does grow that far, split it the same way.
