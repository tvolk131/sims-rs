# Split `sims-render`'s `scene.rs`, `neighborhood.rs` and `canvas.rs` into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-render/src/{scene,neighborhood,canvas}.rs` and the new `scene/`, `neighborhood/` and `canvas/` modules.

This change only moves code. No rendering math, draw order, SIMD loop, color, error message or test assertion changed. The 28 ratchet scenes and `crates/sims-game/tests/ratchet.txt` are unchanged.

## Context

The three largest files in `sims-render` were:

- `scene.rs`: 10,860 lines, about 6,900 of code and 3,950 of inline tests;
- `neighborhood.rs`: 7,262 lines, 5,520 of code and 1,740 of tests;
- `canvas.rs`: 4,430 lines, 3,440 of code and 990 of tests.

Each mixed many jobs, so reviews and merges touched unrelated parts of the same file.

## Decision

Each file is now a slim root that keeps:

- the module doc and imports;
- the shared constants;
- the types whose private fields many modules read: `Canvas`, `CanvasBand`, `Image`, `Ids`, `RowSpans` in `canvas`; `NeighborhoodMap` in `neighborhood`; `RenderOptions`, `Stats`, `Painter` in `scene`;
- the re-exports.

The roots are 216 (`scene`), 209 (`neighborhood`) and 249 (`canvas`) lines. The code lives in these modules:

| Root | Modules |
| --- | --- |
| `scene` | `entry` (the `draw*` entry points), `held`, `moving`, `headline`, `painting`, `highlights`, `geometry`, `commands`, `bands`, `painter`, `floors`, `walls`, `objects`, `placement`, `order` |
| `neighborhood` | `kind`, `surface`, `options`, `cache`, `map`, `render`, `picking`, `cells`, `iff`, `lot_data`, `jpeg`, `frame`, `blit` (`pub mod res` stays inline in the root) |
| `canvas` | `image`, `ids`, `surface`, `draw`, `blend`, `band`, `band_sprites` |

Some large impl blocks are split at method boundaries across modules:

- `impl Canvas` across `surface` and `draw`;
- `impl CanvasBand<'_>` across `band` and `band_sprites`;
- `impl NeighborhoodMap` across `map`, `render` and `picking`;
- `impl<'a> Painter<'a>` across `painter`, `floors`, `walls` and `objects`.

The largest module is `scene/walls.rs`, at 1,113 lines.

Each module starts with `use super::*;`. Items, methods and fields shared between modules are `pub(super)`. The scene module that paints levels is `painting`, not `paint`, so that rustdoc links to the `paint` function are not ambiguous.

The roots re-export every moved `pub` and `pub(crate)` item, so every path is unchanged:

- `crate::scene::X`, `sims_render::canvas::X` and `sims_render::neighborhood::X`;
- `neighborhood::res`;
- the `#[cfg(test)]` re-export of `scene::moving_roots`.

Two `pub(crate)` functions that nothing outside their module calls stay in their roots: `canvas::lift_luma` and `scene::shadow_of_tile`. Re-exporting them would trip `unused_imports`.

The inline tests moved to:

- `<root>/tests.rs`, which holds the shared fixtures;
- for `scene` and `neighborhood`, files under `<root>/tests/` grouped by subject (each under 1,100 lines).

Every test keeps its name. The `scene` and `neighborhood` tests gained one module path segment (`scene::tests::<file>::<name>`); the `canvas` tests keep their full paths. The release test list for `sims-render` and `sims-game` matches name for name, 693 tests in both.

## How it was checked

- **Token check.** Every original range was found again, token for token, in the new files. The comparison ignores whitespace, `pub(super)` and trailing commas before a closing bracket. The only differences:
  - the module headers, `mod` lines and re-exports;
  - the impl-block wrappers;
  - rustfmt's trailing commas, added where `pub(super)` lengthened a signature and removed from one call in a dedented test;
  - one intra-doc link, `self#which-object-drew-a-pixel`, which became `super#…` so that it still points at the `canvas` module docs.
- **Paths.** The set of `pub` and `pub(crate)` names at each root is the same before and after.
- **Docs.** `cargo doc --document-private-items` gives the same warnings as on `main`.
- **Release gate:**
  - fmt;
  - `clippy --release --workspace --all-targets -D warnings`;
  - `sims-render` and `sims-game` tests with and without the private captures, including the 28/28 ratchet scenes;
  - `scripts/check_repository.py --history HEAD`.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
