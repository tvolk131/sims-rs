# Split `sims-game`'s `hud.rs`, `main.rs` and `game/tests.rs` into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/src/{hud.rs,main.rs,game/tests.rs}` and the new `hud/`, `app/` and `game/tests/` modules.

This change only moves code. No logic, input handling, event order, HUD cache, error message or test assertion changed. The save format (`sims_vm::boot::save::FORMAT`) stays 18 and `PROTOCOL_VERSION` stays 12. Every scenario hash, the 28 ratchet scenes and `crates/sims-game/tests/ratchet.txt` are unchanged.

## Context

Three files in `sims-game` had grown far past what a review can hold:

- `game/tests.rs`: 17,700 lines.
- `hud.rs`: 6,876 lines, most of it one 4,887-line `impl Hud`.
- `main.rs`: 6,377 lines, 1,930 of them inline tests.

This follows the `travel.rs` split (`20261202-modularize-vm-travel.md`).

## Decision

**`hud.rs`** is now a 170-line root. It keeps:

- the module doc and imports;
- the re-exports;
- the four `pub(crate)` floor and mode functions (`upper_level_holds_anything`, `upper_level_supported`, `mode_enabled`, `floor_up_enabled`) with their two constants. Keeping them in the root leaves their `crate::hud::` paths unchanged with no re-export. `Game::floor_up_enabled` calls `crate::hud::floor_up_enabled`; the other three are only used inside the HUD, so a re-export of them would be an unused import.

`impl Hud`'s methods are split by job into nine `impl Hud` blocks; `state` and `panel_parts` hold the supporting types:

| Module | Holds |
| --- | --- |
| `state` | the `Hud` type and its parts, the sound names, `HudStatic` and `HudShared` |
| `open` | opening the HUD for a lot, and what it forgets or keeps between lots |
| `catalogs` | the Buy and Build catalogs, layouts, prices and swatches, and the dispose popup |
| `camera_strip` | the camera strip and its album button |
| `interface` | portrait tips, overheads and headlines, needs trends, modal holds, fades and the panel layout |
| `dialog_input` | the Options and notice dialogs, and typing, editing and pressing in a dialog |
| `vm_dialogs` | dialogs the lot's scripts show, non-modal dialogs, auto answers and blinks |
| `household` | the household on the panel, relationship signs and the live selection |
| `draw` | drawing the HUD |
| `pointer` | hovers, presses, releases, help balloons and pie menus |
| `panel_parts` | pressed buttons, the clock and performance blinks, the funds flash, shown headlines and the sign hook |

The inline tests moved unchanged to `hud/tests.rs`.

**`main.rs`** is now the crate doc, the crate-level lint allowance, `mod app;` and `fn main`. The window shell lives under `app/`:

| Module | Holds |
| --- | --- |
| `mod.rs` | the imports and re-exports |
| `cli` | launch options |
| `pacing` | the budgets, redraw pacer, wake clock and title throttle |
| `startup` | the sound output, the startup loading screen and the session |
| `window` | the `App` type, and window size, scale and canvas points |
| `shell` | `App` plumbing: monitor rate, camera drags, loading presenters, audio, saves and outcomes |
| `input` | keys and hotkeys, focus, buttons and the cursor |
| `ticking` | ticking the session and auto-save |
| `redraw` | redraws, deadlines and blitting |
| `events` | the event loop's `ApplicationHandler` |
| `launch` | `run`: a window, a still image or a PNG |

The bin's inline tests moved to `app/tests.rs`, which holds the shared fixtures, and four files under `app/tests/`.

**`game/tests.rs`** is now a 69-line root with the shared fixtures. Its 115 tests are in nineteen files under `game/tests/`, grouped by subject.

All three files share these rules:

- Every new file is under 1,360 lines.
- Each module starts with `use super::*;` for the root's imports.
- Items, fields and methods used across modules are `pub(super)`, which keeps them inside their parent module. In `hud` that is the reach a private item had in the old `hud.rs`. In the bin it is `app`, narrower than the crate root where they used to sit.
- Every `pub` and `pub(crate)` item keeps its path, through a re-export or by staying in the root.
- Every test keeps its function name. The bin's and `game`'s tests gained module path segments (for example `tests::x` in the bin became `app::tests::hotkeys::x`). The HUD tests keep their full `hud::tests::*` paths.
- No file outside `crates/sims-game/src/` and this entry changed.

## How it was checked

- **Tokens.** A token comparison of each old file against its new files, after dropping `use` lines, `mod` declarations and visibility qualifiers:
  - `game/tests` matches exactly.
  - `hud` and `main` differ only by the extra `impl Hud` / `impl App` headers and braces, the inline `mod tests { }` that became `mod tests;`, five trailing commas from rustfmt reflows (two in `hud`, three in the bin), and one `#[cfg(target_os = "macos")]` on the re-import of the macOS-only cursor helper.
- **Non-macOS branch check.** CI also builds on Linux. A cross-target check from macOS stops in a C dependency's build script, so for one clippy run the `app/` modules' `target_os = "macos"` cfgs were flipped to Linux, then restored. That run found the non-sound `Sound` stub's methods needed the same `pub(super)` as the sound build's. The native Ubuntu build is CI's `clippy -D warnings` and `cargo test` jobs on this PR.
- **Gate.** The release gate ran on `main` (`ecf0a78a1`) and on this branch's head: fmt, workspace `clippy -D warnings`, the history hygiene check, and the `sims-game` lib, bin, integration, `ui_oracle_tour` and ratchet tests, both without and with the private captures. Both runs have 433 passed and 3 ignored, and the run with the captures checks 28/28 ratchet scenes. The per-binary counts and the test-name and status multisets match. The scenario tests live in `sims-vm`, which this change does not touch.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
