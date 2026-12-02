# Split `sims-game`'s `integration/goth.rs` and `ratchet.rs` test files into modules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/tests/integration/goth.rs`, `crates/sims-game/tests/ratchet.rs` and their new `integration/goth/` and `ratchet/` modules.

This change only moves code. No test body, assertion, scene, recording, pixel floor, printed line or error message changed. `crates/sims-game/tests/ratchet.txt` is untouched. The test binaries are still `integration` and `ratchet`, and no new test target appears.

## Context

`integration/goth.rs` had 10,507 lines holding 69 tests of the Goth house played headless. It was the largest file left outside `sims-antics`. `ratchet.rs` had 4,777 lines: the screenshot ratchet's whole harness, from its settings and manifest parser to its recordings, replays and pixel comparison. Both were hard to review and kept drawing unrelated edits.

## Decision

### `integration/goth.rs`

The file is now a 165-line root. It keeps the module doc, the imports and the helpers that several topics share:

- `install`
- `snack_pie`
- `order`
- `recorded`
- `pie_entry`
- `run_to`
- `room`
- `action`

The tests moved to twelve modules under `integration/goth/`, grouped by subject. Each module starts with `use super::*;`, so it sees the root's private helpers and imports. No visibility modifier was added or changed. A private helper that moved into a module is now private to that module, which narrows its reach and widens nothing. The helpers that only one topic uses moved with that topic:

- `Thumbnails`, `Shown`, `delete` and `panel` moved to `orders`.
- `drawn_bounds` moved to `drawing`.

| Module | Holds |
| --- | --- |
| `play` | booting and playing the house: drawing, clicks on people, the help dialog, the plumb bob, play mode, the sounds |
| `orders` | the menus objects and tiles offer, the pie, the queue's icons, cancels, selecting a Goth |
| `panels` | the live panel's job, house, personality, sign, needs, skills and relationship sub-panels |
| `replays` | recorded orders replayed in the window: snack, sit, cancel, talk, read, with shots and with the pick watched |
| `more_replays` | switching, reading with the pick watched, sitting and reading with shots, buying a chair |
| `pointer` | what the pointer finds, and the camera |
| `control_panel` | pause blink, help, budget, the pet sub-panels, the job gadgets, the report card |
| `buy_mode` | placing, rotating and cancelling, placing on surfaces |
| `buy_selling` | moving and selling, refunds, surface slots |
| `buy_hand_tool` | the hand tool's guards, depreciation, undo, redo and what follows |
| `drawing` | a bench in use, the pie's head, what the sims carry |
| `build_mode` | walls, floors, wallpaper, doors and windows, undo and redo |

Every module is under 1,200 lines except `buy_hand_tool` (1,357 lines). That module holds a single test of 1,353 lines, counting its doc comment and `#[test]`, and splitting it would mean editing the test.

Every test keeps its name. Its path gains one segment, from `goth::<name>` to `goth::<module>::<name>`. A filter on the bare name still finds it, but a filter on `goth::<name>` no longer matches. Earlier entries in `docs/decisions/` that name a test by its old path keep it as history.

### `ratchet.rs`

The file is now a 250-line root. It keeps the module doc (the ratchet's manual), the imports, the shared constants (`NAME`, `WIDTH`, `HEIGHT`, `CLASSES`, `BASELINE`) and `main`. The rest moved to eight modules under `tests/ratchet/`:

| Module | Holds |
| --- | --- |
| `config` | the arguments, the environment, the manifest's path and text, where difference images go, replacing the manifest |
| `self_checks` | the checks the ratchet runs on itself first, on every run |
| `scenes` | the manifest's scenes, and the streams and recordings they name |
| `pixels` | reading and hashing screenshots, and the share of each class of pixel that matches |
| `legs` | what a recording is: its legs, the player's inputs, the replies to dialogs, how the family travels |
| `recordings` | the recordings the scenes are reached by (`RECORDINGS` and its frame tables) |
| `replay` | replaying a recording up to a scene's tick, in a temporary folder |
| `runner` | running the scenes: opening the house, setting the panel and pointer, drawing and comparing each frame |

The root stays at `tests/ratchet.rs`, because its `--help` line and `ratchet.txt` name that path. A crate root's `mod x;` would look for `tests/x.rs`, which Cargo would also build as its own test target, so the root declares each module with `#[path = "ratchet/x.rs"]`. `tests/ratchet/` has no `main.rs`, so Cargo finds no new target there.

Visibility changed only as follows, and nothing gained reach:

- A private item that a sibling module names became `pub(super)` and is imported in the root, so its siblings see it through `use super::*;`. This also covers fields and methods used across modules, such as `Leg`'s fields, which `RECORDINGS` builds, and `Manifest`'s fields, which `config` builds and `runner::run` destructures.
- In a child of the crate root, `pub(super)` reaches the whole crate, which is what the old private item, defined at the crate root, reached.
- An item that stayed private and moved into a module is now private to that module, which is narrower than before.

## How it was checked

- **Verbatim audit.** Every original item was cut out of each old file and found again in the new files, compared with whitespace normalised:
  - `goth.rs`: 98 chunks, none missing.
  - `ratchet.rs`: 91 chunks, none missing.

  The only new text is the module headers, the `mod` declarations, the root's imports and the `pub(super)` raises.
- **Release gate.** The same gate ran on `main` and on this branch:
  - fmt;
  - workspace `clippy --all-targets -D warnings`;
  - `sims-game`'s tests with the private captures unset and set: the lib, the bin, `integration`, `ratchet` and `ui_oracle_tour`.

  On both, the per-binary pass counts match, and the test-name sets match once the new `goth::<module>::` segment is removed. The 28 ratchet scenes print the same scores byte for byte.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
