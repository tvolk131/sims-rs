# Options `Interface Effects`, `Export HTML`, `Anti-Alias` Confirmation, and Edit Bio / Save Card Polish

- **Date:** 2026-12-01
- **Status:** Accepted
- **Binary:** Complete Collection 1.91 (`sims-image-00400000.bin`, image base `0x400000`)

## Context

`OptionsState` (`Optn` resource `128`, `0x4e6505..0x4e685e`) already serialized and displayed the Graphics and Play checkboxes, but three `cTSOptions` items and two `#609` dialog residuals remained to close out the options table and text-entry parity:

1. **`Interface Effects`** (`opt+1`, `GetInterfaceEffects` `0x4e5ff2` / `SetInterfaceEffects` `0x4e5ff6`) — modal dialog fades (`cTSDialog` / `cTSUI::DoModal`) did not check `GraphicsOptions::interface_effects` and toggling it off did not snap in-flight transitions.
2. **`Export HTML`** (`opt+5`, `GetExportHtml` `0x4e6304` / `SetExportHtml` `0x4e6308`) — toggled and persisted in `Optn 128`, but saving or evicting a household never wrote household or neighborhood HTML pages.
3. **`Anti-Alias`** (`cWinOptions` control `+0x110`) — persisted at `Optn` byte 15, requiring binary confirmation of its UI visibility in 1.91.
4. **Edit Bio (`cWinEditBio`) & Save Card (`cWinEditLotInfo`) residuals from `#609`** — native vertical scrollbar attachment on Edit Bio (`0x50d2b0` -> `0x5f4afa(1)`) and Save Card Lot Description styling (`0x50db67..0x50dc4a`).

## Binary Findings (Complete Collection 1.91)

### 1. `GetInterfaceEffects` (`0x4e5ff2`) — All 22 Direct Callers

Scanning all direct calls to `0x4e5ff2` across `.text` yields 22 call sites:

| Call Site(s) | Native Window / Subsystem | `Interface Effects` On | `Interface Effects` Off |
| --- | --- | --- | --- |
| `0x439f5a`, `0x4f6a09`, `0x4f6b2a` | `cTSUI::DoModal` / `ObjectError` modal dialogs | `Hide` + `vtable +0xa8` (`Fade(1, 0, 0)`) over 250 ms | Instant `vtable +0x94` (`Show`) at full opacity |
| `0x523503`, `0x525d8f`, `0x526fdd`, `0x5e53fe` | `cTSWinMsgBox` / `cTSWinPopup` / `cWinMsgBox2` / `cTSWinDialog` init | Sets window alpha-fade flag `0x80` (`vtable +0x58`) | Omits flag `0x80` |
| `0x50f915` | `cWinHelpBalloon::Draw` (`vtable 0x66bc90`) | 250 ms alpha blend via `[0x6f06c4]` | 250 ms vertical reveal slide via opaque `vtable +0x9c` (`slide_offset_y`) |
| `0x508dae` | `cWinCatalogPopup::Draw` (`vtable 0x66a994`) | 250 ms alpha blend via `[0x6f06c4]` | 250 ms vertical reveal slide via opaque `vtable +0x9c` |
| `0x50a69c`, `0x50a7b2` | `cWinDisposePopup` / Buy-Build popup (`vtable 0x66aea8`, `0x66ae18`) | Animated reveal / `vtable +0xa8` (`Fade`) | Instant `vtable +0x94` (`Show`) / `vtable +0x98` (`Hide`) |
| `0x51209a` | `cWinLotPopup` (`vtable 0x66c00c`, neighborhood hover popup) | Sets alpha-fade flag `0x80` | Omits flag `0x80` (owned by neighborhood popup track) |
| `0x5253e6`, `0x4d3d22`, `0x4d3d58`, `0x535765`, `0x53b323` | Tooltip / overlay / Quick Tips / control-panel subwindows | `vtable +0xa8` (`Fade`) | Instant `vtable +0x94` (`Show`) / `vtable +0x98` (`Hide`) |
| `0x53a0c8`, `0x53a111` | `cWinNeighborhood` overlay blit (`vtable 0x66f2f0`) | Animated transition (`0x4ba004`) | Direct opaque `vtable +0x9c` blit |
| `0x5163fd`, `0x5172e7` | Options Graphics tab checkbox read/sync/toggle (`SetInterfaceEffects` at `0x51640c`) | — | — |
| `0x5174de` | `cWinOptions` outgoing subpanel hide | `vtable +0xa8` (`Fade(0, 0, 0)`) | Instant `vtable +0x98` (`Hide`) (Rust Options panel currently switches tabs immediately in both modes) |

Crucially, disassembly confirms that **`cWinActionQueueIcon` (`0x4cb190..0x4cb480`)**, **`cTSPieMenu` (`0x5ea600..0x5ec000`)**, and **`cTSPieHead` (`0x462000..0x462800`)** do **not** call `GetInterfaceEffects`: action-queue icon slides and pie-menu animations run unconditionally, and `cWinHelpBalloon::Draw` (`0x50f915`) still animates over 250 ms via vertical reveal slide when `Interface Effects` is off (already implemented in `hud.rs`).

### 2. `Export HTML` (`0x4e6304` / `0x4e6308`)

`GetExportHtml` (`0x4e6304`) has four callers:
- `0x516495` and `0x517478`: Options Play tab checkbox sync/toggle (`SetExportHtml` at `0x4f9d4d`, `0x5164a4`).
- `0x4f2880` (inside `cTSUI::SaveGame` `0x4f26cf`): after saving the lot, calls `0x4e2e4c(family_id)`.
- `0x4e18b5`: household save/eviction helper (called with `export = 1` on eviction at `0x4e29c8`); when enabled, calls `0x4e2e4c(family_id)`.

`0x4e2e4c` (`ExportFamilyHtml`) and `0x4e30e4` (`ExportNeighborhoodHtml`):
- Path table `0x415336`: `0x7` = `UserData/`, `0x55` = `Web Pages/`, `0x56` = `Web Templates/`.
- Skips unoccupied/system/NPC family IDs (`0x4e2efe..0x4e2f48`, `cmp ecx, 0xbc2; jl`): `0`, `2000` (`0x7d0`), `3000..=3009` (`0xbb8..0xbc2`), `4000` (`0xfa0`), `5000` (`0x1388`), `5500` (`0x157c`), `6000` (`0x1770`).
- Occupied families (`house > 0`, `0x4dcaf0`) write `<Family>_<house>_Sim_Lane/` using the corresponding lot template folder (falling back to slot 1) with `familyhome.html`, `house.html`, 1-based `familymember1.html`..`familymemberN.html` (generated from input template `familymemberX.html` at `0x6c848c`), and 1-based `scrapbook1.html` (`0x6c8454`/`0x6c8464`), substituting native `^^^^sims_*^^^^` tokens (`0x6c7e3c..0x6c8bb4`, including numeric `sims_house_address`, `sims_family_cashbalance` at `0x6c8204`, lowercase `human`/`dog`/`cat` species, JS-safe scrapbook captions, and `sims_familymember*` at `0x6c8024`).
- Houseless families (`house == 0`, `0x4dde45`, `0x4ddf68..0x4ddfe8`) write `<Family>/` (disambiguated as `<Family>_<family_id>/` when two houseless households share a sanitized surname) from the houseless template folder and omit `house.html`.
- Neighborhood export (`0x4dd83c`, `0x4db210`) renders `neighborhood.html`, `addressbook.html`, companion navigation pages, and per-family `family{n}.html` from `familyX.html` (with directory-only `targetURL`) alongside the self-contained directory `index.html`.

### 3. `Anti-Alias` (`cWinOptions + 0x110`)

At `0x517485..0x5174a1` inside the Options Graphics panel setup, both `[esi + 0xf8]` and `[esi + 0x110]` (`Anti-Alias`) unconditionally invoke `vtable +0x98` (`Hide`). The control is therefore permanently hidden in Complete Collection 1.91 (matching our current Graphics tab layout); `Optn 128` byte 15 continues to round-trip faithfully without surfacing a dead checkbox.

### 4. Edit Bio Scrollbar (`0x50d2b0`) & Save Card Lot Description (`0x50db67..0x50dc50`)

- **`cWinEditBio`** (`0x50d2b0`): calls `cGZWinTextEdit::SetScrollbar(1)` (`0x5f4afa(1)`), attaching a vertical `WinScrol` (`SCROLLBAR = 21`, 12-cell `17x20` sheet) whenever wrapped lines exceed the visible field height, with 200 ms (`0xc8` ms at `0x5f6dc8..0x5f6e13`) repeat on held arrow/track presses.
- **`cWinEditLotInfo`** (`0x50db67..0x50dc50`, Save Card Lot Description): sets font slot `10` (`[0x6f2aec]`), white text and caret (`[0x6f2a98]` = `[255, 255, 255]`), black background fill (`0x5f44b1(0, white, white)` = `[0, 0, 0]`), unlimited wrapped lines (`0x5f4511(-1)`), vertical scrollbar flag (`0x5f4afa(1)`), **no focus outline** (`0x5f44ef(0)` and `0x5f44fc(0)`), and max length `0xfe` (`254`).

## Decisions

1. **Modal dialog fade gating (`Interface Effects`):**
   - Gate `Hud::start_dialog_fade`, `Hud::is_ui_animating`, `Hud::draw`, `NeighborhoodShell::open_dialog`, `NeighborhoodShell::draw_shell_dialog`, and `NeighborhoodShell::tick_shell` on `GraphicsOptions::interface_effects`.
   - Keep `NeighborhoodShell::options_state` synchronized with the active lot in both `load_saved_options` and `persist_options` even if a disk options write fails.
   - When `OptionsToggle::InterfaceEffects` is toggled off or loaded as `false`, call `Hud::snap_interface_effects()` to snap any in-flight modal dialog fade and dispose popup slide immediately.
   - Preserve authentic 1.91 behavior for `BalloonFadeState` (250 ms vertical reveal slide when off, `0x50f915`), `QueueSlideState` (`0x4cb190`), and pie-menu animations (`0x5ea600` / `0x462000`).
2. **Safe, fenced `Export HTML` (`crates/sims-game/src/html_export.rs`):**
   - `NeighborhoodShell` holds `html_export_root: Option<PathBuf>`, defaulting to `None` so headless tests never write stray files or touch `$TMPDIR`. Desktop `main.rs` sets it to `<saves>.userdata/Web Pages` (`user_files::web_pages_dir`), and export explicitly rejects any target inside `$SIMS_INSTALL`.
   - Triggered after a successful local home-lot save (when the post-commit neighborhood reload succeeds) and after household eviction (`0x4e29c8` -> `0x4e18b5`), fenced off for co-op guests/remote host worlds, active travel visits, destination edits, disabled `export_html`, unset root, and non-exportable family IDs.
   - Hardens both write and template-read paths with `symlink_metadata` rejection, canonical containment checks, atomic sibling temp-write + rename (zero `$TMPDIR` usage), HTML escaping (`&`, `<`, `>`, `"`, `'`), stripping of unmatched `^^^^sims_*^^^^` tokens in template mode, and zero dead links in `index.html`.
   - Failures are non-fatal (surfaced as a soft status note without failing the committed REDB save).
3. **Edit Bio scrollbar & Save Card description styling:**
   - Expose `help::Scrollbar` (`BAR_WIDTH = 20`, `BAR_CELL = 20`, `WinScrol` resource `21`) as `pub(crate)` in `sims-ui` and attach it to `edit_bio::Editor` whenever wrapped text overflows the field height (shrinking the text wrap/hit-test/double-click rect width by `BAR_WIDTH`), supporting up/down arrows, track page clicks, 200 ms held arrow/track repeat (`Editor::tick` / `Editor::next_step_us`), captured thumb dragging, mouse wheel (`Game::edit_bio_wheel`, fenced behind shell/travel/co-op/splash modals), and automatic caret re-follow on typing and navigation keys.
   - Update Save Card's multiline description in `sims_ui::dialog` to use font slot `10`, black fill `[0, 0, 0]`, white ink `[255, 255, 255]`, and `outline = false` across drawing, wrapping, and pointer hit-testing.

## Notes / Residuals

- Save Card Lot Description vertical scrollbar (`0x50dbad`, max 254 chars), `cWinOptions` subpanel hide fade (`0x5174de`), and `cWinCatalogPopup` (`0x508dae`) fade animation remain follow-up polish items; `cWinLotPopup` (`0x51209a`) is owned separately by the neighborhood popup track.
- Rendering exported lot exterior/floorplan snapshot images and copying install graphic directories are intentionally omitted from `html_export` in this phase so HTML export remains lightweight, deterministic, and free of extra image-encoder dependencies.
