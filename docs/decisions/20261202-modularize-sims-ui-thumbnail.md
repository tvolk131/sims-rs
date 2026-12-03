# Split `sims-ui`'s thumbnail module into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/src/thumbnail.rs` and the new `thumbnail/` modules.

This change only moves code. Nothing changed in:

- which object types have a catalog item, or which thumbnail they keep;
- how an icon, a rendered thumbnail, a balloon picture or a dialog picture is drawn;
- floor shadows, the global palette or the decode budgets;
- error messages or test assertions.

It follows the earlier `sims-ui` splits ([HUD and dialog](20261202-modularize-sims-ui.md) and the panel splits after it).

## Context

`thumbnail.rs` was 2,692 lines: 1,316 lines of code and a 1,376-line inline test module. It was the last multi-function `.rs` file of 2,000 lines or more in the workspace.

## Decision

`thumbnail.rs` is now a 228-line root plus three modules. The root keeps:

- the module docs, which describe what the original does;
- the imports;
- the public constants (`TEMPLATE`, `RESOURCES`, `SIZE`, `THUMBNAIL`, `DIALOG_PICTURE`, `DIALOG_PICTURE_FILL`);
- the private definition-word offsets and budget constants;
- `Item` and `Thumbnails`, whose private fields `catalog` reads;
- `GlobalPalette` and `FloorShadows` with their impls.

| Module | Lines | Contents |
| --- | --- | --- |
| `catalog` | 424 | `impl Thumbnails`, `fitted`, `read_pictures`, `paste`, `item`, `thumbnail`, `table`, `interactions`, `lead`, `word` |
| `cells` | 143 | `SURFACE`, `CELL`, `rendered`, `draw_on_surface` |
| `preview` | 544 | `object_pictures`, the `preview_*` readers, `casts_shadow`, `view_directions`, `Draw`, `render_zoom`, `Rendered`, `render_object_zoom` |

Every module starts with `use super::*;`. Items that one module defines and another uses are `pub(super)` and imported into the root with plain `use`, so the other modules see them through the glob. Items that only the tests use are `pub(super)` too, and imported by name in `thumbnail/tests.rs` (see below). The method `Rendered::picture`, which `cells` calls, is `pub(super)`. No struct field changed visibility.

`preview_sprite` is linked from `GlobalPalette`'s docs in the root, but no root code calls it. A plain import would be unused, so the root imports it under `#[cfg(doc)]`; the link resolves as it did on `main` and the doc comment is unchanged.

`impl Thumbnails` moved whole, with every method at its old visibility, so every `sims_ui::thumbnail::X` path and every method is unchanged.

The module holding `rendered` is named `cells`, not `rendered`: the root's docs link to `rendered`, and a module with the same name as the fn would make that link ambiguous.

### Tests

The inline tests are now `thumbnail/tests.rs`, which keeps the shared fixtures in 411 lines and imports by name the items it uses from `catalog`, `cells` and `preview` that the root does not import in ordinary builds: `interactions`, `thumbnail`, `SURFACE`, `CELL`, `draw_on_surface`, `preview_facing`, `preview_group`, `preview_sprite` and the test-only `render_object_zoom`. The 30 tests moved, unchanged and in their original order within each file, into three files under `thumbnail/tests/`:

| File | Lines | Tests |
| --- | --- | --- |
| `items` | 247 | 10 |
| `preview` | 426 | 13 |
| `floor_shadows` | 306 | 7 |

The shadow tests' file is named `floor_shadows`, not `shadows`: a module named `shadows` would hide the `sims_render::shadows` import the tests call through `use super::*;`.

## How it was checked

- **Token check.** A Rust-aware lexer cut the original and the new files into items and compared them. All 185 original lexer items (top-level items, `impl` members and test-module items, each with its docs and attributes) are found again token for token, string literals and comments byte for byte; whitespace, `pub(super)` and trailing commas before a closer are ignored. All 142 string literals match. The only added items are the 7 module docs, 7 `mod` lines and 13 `use` lines (one of them under `#[cfg(doc)]`).
- **Visibility.** Each of the 17 `pub(super)` raises (16 items and the one method) was removed in turn; every one broke the build, so none is spare.
- **Formatting.** `rustfmt` changed line breaks in three places; tokens are unchanged.
  - It wrapped `thumbnail`'s signature, which grew past the width limit when it became `pub(super)`.
  - After the 4-space test dedent, it joined two wrapped lines that now fit: the `render_object_zoom` call in `floor_shadows` and the `zoomed` call in `preview`.
- **Docs.** `cargo doc --no-deps -p sims-ui` gives the same warnings as on `main`, with and without `--document-private-items`.
- **Tests.** `cargo test --release -p sims-ui`, with the private captures and without, gives the same pass, fail and ignore counts as on `main`. The test-name and status multisets match once the thumbnail tests drop their one added path segment (`thumbnail::tests::<file>::<name>`). No files are left in `$TMPDIR`.
- **Release gate:** `cargo fmt --all -- --check`; `cargo clippy --release --workspace --all-targets -- -D warnings`; `scripts/check_repository.py --history HEAD` with 0 violations.

## What would reopen it

Nothing, unless a module grows past about 800 lines. `preview`, at 544 lines, is the largest; its `render_zoom` is about 300 lines on its own.
