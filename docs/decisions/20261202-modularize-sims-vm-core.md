# Split `sims-vm`'s `coop.rs`, `lifecycle.rs` and `boot.rs` into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/src/coop.rs`, `crates/sims-vm/src/lifecycle.rs`, `crates/sims-vm/src/boot.rs` and their `coop/`, `lifecycle/` and `boot/` modules.

This change only moves code. No expression, random draw, co-op rule, error message or test assertion changed. The save format (`boot::save::FORMAT`) stays 18 and `PROTOCOL_VERSION` stays 12. Every scenario hash, the 28 ratchet scenes and `crates/sims-game/tests/ratchet.txt` are unchanged.

## Context

Each of the three files had grown past 7,500 lines:

- `coop.rs` had 9,813 lines: about 4,200 of code and 5,600 of inline tests.
- `lifecycle.rs` had 7,547 lines: about 4,950 of code and 2,550 of tests.
- `boot.rs` had 7,928 lines: about 5,480 of code and 2,450 of tests.

Each file mixed several separate jobs, so reviews and merges kept touching unrelated parts of the same file.

## Decision

Each file is now a slim root. It keeps its module doc, its imports, the shared constants and the re-exports, and each job moved to its own module. The modules that already existed (`coop/tests/wire_golden.rs`, `lifecycle/outfit_rows.rs` and `boot/save.rs`) are unchanged.

`coop.rs` (153 lines):

| Module | Holds |
| --- | --- |
| `wire` | converting between the wire's commands and the lot's: special-panel answers, panel modes, pie-menu picks, cancel uids, build prices |
| `context` | the co-op context a lot carries: frozen dialog ticks, forks, non-modal prompts, command statuses, batch reports and errors |
| `snapshot` | the co-op world hash, state fingerprints, snapshots and forks, and restoring them |
| `session` | keeping the lot's globals and the session in step: session commands, selections, emergencies, each player's view |
| `attach` | attaching a session to a lot and detaching it |
| `batch` | applying a tick's command batch, host failover |
| `command` | executing one command: dialogs, event owner icons, the interpreter, mode changes |
| `pick` | pie menus and picks, parked picks and cancels |
| `buy_build` | Buy and Build edits, priced and checked against their committed placement |

`lifecycle.rs` (180 lines):

| Module | Holds |
| --- | --- |
| `types` | lifecycle errors and reports, the neighborhood tuning |
| `prices` | architecture value, the lot's values, the clock's time of day |
| `residents` | the clock and vacant loads, the selection after a change, removing people cleanly |
| `move_in` | lot prices for a family, MagiCoins, moving a family in |
| `cache` | the install cache kept across lot transitions |
| `store` | the spliced character catalog and the neighborhood registry |
| `enter` | entering a lot from a snapshot or a saved lot |
| `base_house` | booting a base house, and its orphaned characters |
| `leave` | saving and leaving a lot, committing outfit edits |
| `evict` | evicting a family and bulldozing a lot |

`boot.rs` (81 lines):

| Module | Holds |
| --- | --- |
| `lot_info` | what a lot reads about itself: the default character name, name and description, zoning, the simulator, the handoff skeletons |
| `types` | `Lot` and what it reports: frames, load reports, rollbacks, asking dialogs and panels, menus, errors |
| `loading` | the setters a caller runs first, and booting |
| `step` | a tick, the idle loop, co-op ticks |
| `interactions` | pie menus, picks, cancels, the selection, speed and pause |
| `modes` | cheats, emergencies, switching the panel mode |
| `buy_mode` | the Buy cursor, selling, moving, placing, undo and redo |
| `build_mode` | the wall cursor, walls, floors and wallpaper, undo and redo |
| `state` | dialog answers, and what the lot exposes about its state |

Every new production module is under 1,100 lines (test files are covered below).

Two large `impl Lot` blocks were cut into several `impl Lot` blocks at method boundaries, so each job's methods sit in its module. One is the `coop.rs` block at old line 1266, and the other is the `boot.rs` block at old line 1014, which held nearly all of the lot's methods. The free function `keep_removed`, shared by the Build, Buy and cheat edits, moved to `step`.

No item gained reach, and every `pub` and `pub(crate)` path is unchanged:

- Each new production module starts with `use super::*;`, so it sees the root's constants and imports. The test files do too, except `boot/tests.rs`, which keeps the old test module's explicit imports (see below).
- A private item that a sibling module needs became `pub(super)`. Its reach is still the parent module.
- A private item that only its own module uses stayed private, so it is now private to that submodule. That is narrower than before: for example, `CoopSnapshotEnvelope` is now private to `coop::snapshot`.
- A few items in `boot.rs` were already `pub(super)` (reach: the crate root) and moved one level down, so they became `pub(crate)`, which keeps the same reach. These are the fields of `ActiveBuyCursor`, `is_active_buy_cursor` and `strip_detached_origin_children`.
- `lifecycle::cache::VmInstallCacheInner` became `pub(super)`, because its holder is shared with the root.
- Nothing gained reach outside its crate.

The root re-exports every moved `pub` and `pub(crate)` item, so every outside path (`crate::coop::X`, `crate::lifecycle::X`, `crate::boot::X`, `sims_vm::…`) is unchanged.

`coop::sync_session_globals` is now called only from `coop::session`. Its `pub(crate)` re-export is kept under `#[allow(unused_imports)]`, with a comment, so its `crate::coop` path stays.

No file outside `crates/sims-vm/src/{coop,lifecycle,boot}*` and this entry changed.

### Tests

The tests moved out of each file, grouped by subject:

- The 34 inline `coop` tests went to six files under `coop/tests/`, next to the existing `wire_golden.rs`.
- The 27 `lifecycle` tests went to five files under `lifecycle/tests/`.
- The 25 `boot` tests went to three files under `boot/tests/`.

Each `tests.rs` holds the shared fixtures and the module declarations.

Test bodies are unchanged apart from rustfmt reflowing them after the dedent. The boot tests name some lot items as `super::X` and one fixture as `super::tests::lot`. `boot/tests.rs` imports those names (`use super::tests;` and `use super::{EFFECT_SHOWN, Rollback, read_simulator, residential, save};`), so the bodies did not need editing.

Every test file is under 900 lines except `coop/tests/fire.rs` (1,696 lines). That file is one test function, and splitting it would mean editing the test.

Every test keeps its name; only its module path gained one segment (`coop::tests::<file>::<name>`). Earlier entries in `docs/decisions/` and `docs/roadmap.md` that name a test by its old path still find it with a search by the bare name, but an exact libtest filter now needs the new segment. Those files are outside this change's scope and are left as written.

## How it was checked

- **Verbatim audit.** Every original item and test was cut out of the old file and found again in the new files, compared with whitespace normalised. The only differences are:
  - rustfmt reflows: line breaks, trailing commas, and braces dropped from a one-expression closure or match arm after the dedent;
  - module headers, `mod` declarations, re-exports and imports, including the test fixtures' imports of `pub(super)` items and the boot compatibility imports;
  - the visibility raises above;
  - the `impl Lot` cuts;
  - two doc comments that now name the moved `snapshot::CoopSnapshotEnvelope` in code instead of linking it, because a private item in a child module cannot be linked from the root.
- **Paths and docs.** Every `pub` and `pub(crate)` item of the old files is reachable at the same path with the same visibility, and `cargo doc` gives the same warnings before and after.
- **Release gate.** The gate ran on `main` and on this branch:
  - fmt;
  - workspace `clippy --all-targets -D warnings`;
  - the `sims-vm`, `sims-sim`, `sims-net` and `sims-game` tests, with and without the private captures. These include Scenarios 1, 2, 3, 3B and 4, `wire_golden`, `coop_soak` and the 28/28 ratchet scenes.

  The per-binary pass counts match exactly, and the test-name sets match once the new `<file>::` segment is removed.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
