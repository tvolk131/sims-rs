# Split `sims-game`'s `coop.rs`, `game/mod.rs`, `sound.rs` and `game/pointer.rs` into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-game/src/coop.rs` and the new `coop/` modules;
  - `crates/sims-game/src/game/mod.rs` and its new sibling modules in `game/`;
  - `crates/sims-game/src/sound.rs` and the new `sound/` modules;
  - `crates/sims-game/src/game/pointer.rs` and the new `game/pointer/` modules.

This change only moves code. Nothing changed in the co-op session and lockstep wiring, the game loop, input, pointer hit-testing, sound routing or cues. No error message or test assertion changed either. `PROTOCOL_VERSION` stays 12 and the save format (`sims_vm::boot::save::FORMAT`) stays 18.

## Context

These were the four `sims-game` source files over 2,000 lines:

| File | Lines | Tests inside |
| --- | --- | --- |
| `coop.rs` | 2,862 | none |
| `game/mod.rs` | 2,523 | `camera_pan_tests` (49 lines); the rest are in `game/tests/` |
| `sound.rs` | 2,430 | about 490 lines |
| `game/pointer.rs` | 2,183 | none: one `impl Game` block of 2,156 lines |

Each file mixed several separate jobs.

## Decision

Each file is now a slim root. The root keeps the module doc (unchanged), the imports, the shared constants, the `mod` declarations and the re-exports. Each job moved to its own module. Every new module is under 800 lines.

### `coop.rs` (2,862 → 73 lines)

The root keeps the timeouts and the toast duration.

| Module | Lines | Holds |
| --- | --- | --- |
| `helpers` | 163 | the clipboard, player badge colours, the install manifest, the default player name, the iroh runtime |
| `transport` | 313 | the iroh bridge, the in-memory transport, `CoopTransport` |
| `state` | 472 | what the controller holds: start options, poll output, pending restages, iroh starts, local pauses, focus-pause recovery, `ActiveCoop`, `CoopController` |
| `controller` | 432 | creating the controller, what it reports about the session, focus pauses |
| `session` | 328 | starting a session as host or joiner, leaving and shutting it down |
| `poll` | 593 | submitting commands, polling and handling the session |
| `host_ticks` | 396 | the host's ticks and step batches, restaging the host's lot |
| `ui` | 151 | toasts, the UI snapshot, dropping the controller |

The `impl CoopController` block (old line 991, 1,858 lines) was cut at six method boundaries, so each job's methods sit in their own `impl CoopController` block.

### `game/mod.rs` (2,523 → 661 lines)

The root keeps:

- its constants, except the travel splash fallbacks, which moved to `types` and are re-exported;
- the camera glide (`CameraPan`) with its inline `camera_pan_tests`, so those tests keep their path;
- the `Game` struct itself (369 lines), whose fields every `game` module reads;
- the declarations of the existing `game` modules, which are unchanged;
- `mod tests;`.

The new modules sit next to the existing ones in `game/`:

| Module | Lines | Holds |
| --- | --- | --- |
| `types` | 198 | `Options` and `Outcome`, and the smaller types the game holds: destination lots, choice openings, try-on targets, special panels, dirty rects, steady frames, pre-pause audio, the travel splash |
| `install` | 218 | the install's assets, the cast preloaded for a lot, the Goths' house |
| `coop_ui` | 240 | the co-op overlay buttons, the co-op Buy preview, the plumb bob diamond, the requests the host has yet to take |
| `build_helpers` | 147 | Build mode's drags, roof pitches and terrain overlays |
| `panels` | 313 | special panels' cancel answers, the default shop items, panel modes, the tutorial marker |
| `step_report` | 131 | the errors play mode caught, and the speed after a tick |
| `camera` | 325 | where the camera centres, lot points on screen, scroll limits, zooming and rotating, the viewport |
| `labels` | 375 | who the Phonebook lists, wardrobe rows and outfit names, catalog names, Charm costumes, pet breeds, whether two trips are the same |

### `sound.rs` (2,430 → 133 lines)

The root keeps the register and data-word constants.

| Module | Lines | Holds |
| --- | --- | --- |
| `points` | 240 | where sounds are: sources, the screen, the lot's bounds and tile corners, object and fine points, the speed register |
| `lot` | 213 | what the lot sets: ambience mode and zone, entering live mode, pause events, radio stations, music mode |
| `feed` | 623 | `Feed`: the world key, focus and blur, volumes, the per-frame update, events, shots and voices |
| `mixer` | 764 | `Mixer`: inputs and voices, the open-pack audio bank and WAV decoding, rendering, spatial and stereo gains |
| `tests` | 488 | the 11 sound tests |

### `game/pointer.rs` (2,183 → 33 lines)

The root keeps `centred_origin`. The single `impl Game` block was cut at seven method boundaries:

| Module | Lines | Holds |
| --- | --- | --- |
| `camera` | 353 | window size, moving and dragging the camera, centring the view |
| `hover` | 325 | hovering, and what the pointer is over |
| `press` | 425 | pressing the pointer |
| `release` | 477 | releasing the pointer, and the pointer leaving the window |
| `pie_menu` | 348 | pie menus: listing, opening and closing them, ordering and cancelling |
| `answers` | 261 | answering dialogs, selecting a Sim |

The module is `pie_menu`, not `menu`. A child named `menu` would shadow `crate::menu`, which these methods name as `menu::…`.

### Visibility

No item gained reach, and every `pub` and `pub(crate)` path is unchanged.

- Each new module starts with `use super::*;`, so it sees its root's constants and imports.
- A private item that a sibling module, an existing `game` module or a test needs became `pub(super)`. Its reach is still the parent module, which is what the private item reached before. This also covers private struct fields:
  - `state`'s session types in `coop` (54 lines);
  - `types` and `coop_ui` in `game`.
- The root imports those items, so the existing `game` modules and `game/tests/` still find them as `super::X` or through `use super::*;`.
- `game/pointer.rs` had 20 `pub(super)` methods, reaching `crate::game`. They moved one level down, so they are now `pub(in crate::game)`, which is the same reach.
- A private item that only its own module uses stayed private. It is now private to that submodule, which is narrower than before.
- The roots re-export every moved `pub` and `pub(crate)` item, so every outside path is unchanged: `crate::coop::X`, `crate::game::X`, `crate::sound::X`, `sims_game::…`, and `sims_game::{Game, Options, Outcome}`.
- `game::describe` is only used by `game/tests/`. Its root import is `#[cfg(test)]`.

No file outside `crates/sims-game/src/{coop,sound}*`, `crates/sims-game/src/game/` and this entry changed.

### Tests

Every test keeps its name, body and path: the `sound::tests::…` tests, `game::camera_pan_tests::…`, and the tests in `game/tests/`.

## How it was checked

- **Verbatim audit.** Every original item and test was cut out of the old file and found again in the new files, compared with whitespace normalised:
  - `coop.rs`: 163 chunks, none missing;
  - `game/mod.rs`: 164 chunks, none missing;
  - `sound.rs`: 123 chunks, none missing;
  - `game/pointer.rs`: 56 chunks, none missing.

  The only new text is the module headers, the `mod` declarations, the roots' re-exports and imports, the `impl …` / `}` lines at the cuts, and the visibility changes above. Each root's module doc is byte-identical.
- **Paths and docs.** Every `pub` and `pub(crate)` item of the old files is declared again with the same visibility and re-exported at the same path. `cargo doc --release -p sims-game --no-deps` gives the same warnings before and after. It also writes the same pages, plus 47 redirect stubs inside the new private module folders.
- **Release gate.** The gate ran on `main` and on this branch:
  - `cargo fmt --all -- --check`;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`;
  - `cargo test --release -p sims-game`, with the private captures unset and set.

  Both runs pass with 433 tests passed, 0 failed and 3 ignored, with the captures unset and set. The per-binary result lines and the test-name sets match exactly. The ratchet's 28 scenes print the same scores byte for byte. The gate leaves `$TMPDIR` empty, and `scripts/check_repository.py --history HEAD` reports 0 violations.
- **Review.** Two read-only review rounds. Neither found a P0, P1 or P2 issue.

### Residual

`std::any::type_name` of a moved type now names its new module, for example `sims_game::game::types::Options` for `Options`. No code in the tree reads those strings.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
