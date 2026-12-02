# Split `sims-ui`'s `hud.rs` and `dialog.rs` into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/src/hud.rs`, `crates/sims-ui/src/dialog.rs` and the new `crates/sims-ui/src/hud/` and `crates/sims-ui/src/dialog/` modules.

This change only moves code. No expression, formatting pass, pixel position, hit test, string, error message or test changed. Every scenario hash, the 28 ratchet scenes and `crates/sims-game/tests/ratchet.txt` are unchanged.

## Context

`hud.rs` had grown to 8,369 lines (about 4,300 of code and 4,050 of inline tests) and `dialog.rs` to 6,545 (about 4,400 of code and 2,100 of tests). Each held many separate jobs: the live panel's state, layout, sub-panels, drawing and hit-testing; the dialog's message, icons, `0x44bf1a` text formatter, layout, entry state and drawing. Reviews and merges kept touching unrelated parts of the same file.

## Decision

Both files are now slim roots. Each keeps its module doc, its imports, the shared public constants and the re-exports. The jobs moved to their own modules.

`hud.rs` (227 lines):

| Module | Holds |
| --- | --- |
| `id` | the panel's resource ids (`hud::id`, formerly an inline `pub mod id`) |
| `controls` | `Controls`, `Selected`, `CameraState`, `FundsShown`, the clock and performance blinks |
| `item` | `Item`, `Kind`, `Align`, the shared colors, which modes and speeds the lot allows, `WithSize` |
| `layout` | `layout*`, `fit`, the help-balloon checks, `JobHelpPress` |
| `live_strip` | the live strip, the portrait block and its hit lookups |
| `panels` | the personality, zodiac, skills, pet skills, report card, fame and house sub-panels, `JobLayout` |
| `work` | the job sub-panel's work column, `job_gadget_rect`, the portrait badges |
| `interests` | the interests and inventory sub-panels, `clamp_pages` |
| `relationships` | the relationships sub-panel and its colors |
| `draw` | the needs and mood meters, `draw`, `draw_with_thumbnails` |
| `hit` | `press`, sliders, `covers`, and what the pointer is over |

`dialog.rs` (126 lines):

| Module | Holds |
| --- | --- |
| `message` | `Presentation`, `FrameStyle`, `Message`, the entry limits, `Labels`, `pending`, `DialogContext` |
| `icons` | catalog text, person portraits, object, named and job icons |
| `tokens` | the `0x44bf1a` text formatter, `format_text`, `format_hour` |
| `load` | `load_dialog_strings` and the `Message` constructors and readers |
| `layout` | `Layout`, `layout`, `dismiss_rect`, the save-card and generic layouts |
| `state` | `DialogState`, word moves, clipboard and single-line text |
| `draw` | the frame colors, nine-slice art, `DialogFadeState`, `draw*`, entries, `press*` |

Every module is under 1,100 lines. Each module except `hud::id` starts with `use super::*;`, so it sees the root's constants and imports. A private item that a sibling module needs became `pub(super)` (items already `pub(crate)`, such as `dialog::BUTTON_SIZE`, kept it); nothing gained visibility outside its crate. `WithSize` moved next to `Item`, its other shared vocabulary, and `FUNDS_BOX_TEXT` sits beside `fit`, its only user. The root re-exports every moved `pub` and `pub(crate)` item, so every outside path (`sims_ui::hud::X`, `sims_ui::hud::id::X`, `crate::dialog::X`) is unchanged. No file outside `crates/sims-ui/src/{hud,dialog}*` and this entry changed.

The 48 `hud` tests moved to six files under `hud/tests/`, grouped by subject; `hud/tests.rs` holds the shared fixtures and the module declarations. The 42 `dialog` tests moved the same way to five files under `dialog/tests/`, with `dialog/tests.rs` holding their fixtures. Each test file is under 850 lines. Every test keeps its name; only its module path gained one segment (`hud::tests::<file>::<name>`). Earlier entries in `docs/decisions/` that name a test by its old path (`hud::tests::<name>`, `dialog::tests::<name>`) still find it with a search by the bare name, while a full-path test filter needs the new segment; they are left as written.

## How it was checked

- Every original item and test was split out of the old file and found again, whitespace-normalised, in the new files. The only differences are rustfmt reflows (line breaks and trailing commas), the module headers, `mod` declarations, re-exports and imports (including the test fixtures' imports of `pub(super)` items), and the `pub(super)` raises.
- Every `pub` and `pub(crate)` item of the old files is reachable at the same path with the same visibility; `cargo doc` gives the same warnings before and after.
- The release gate ran on `main` and on this branch: fmt, workspace `clippy -D warnings`, and the `sims-ui`, `sims-viewer` and `sims-game` tests without and with the private captures (including 28/28 ratchet scenes, `ui_oracle_tour` and `ui_ratchet`). The per-binary pass counts match exactly, and the test-name sets match once the new `<file>::` segment is removed.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
