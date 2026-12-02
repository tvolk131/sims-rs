# Split `sims-vm`'s dialog primitive, interpreter, program, tick and outfits into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/src/primitives/dialog.rs`, `crates/sims-vm/src/interpreter.rs`, `crates/sims-vm/src/program.rs`, `crates/sims-vm/src/tick.rs`, `crates/sims-vm/src/outfits.rs`, and their new `primitives/dialog/`, `interpreter/`, `program/`, `tick/` and `outfits/` modules.

This change only moves code. No expression, random draw, error message or test assertion changed. These stay the same code:

- the interpreter's dispatch;
- the dialog formatter's token replacement (#630);
- how a program is decoded and checked;
- the order in which a lot's tick runs its work;
- how an outfit is looked up and resolved.

The save format (`boot::save::FORMAT`) stays 18, and `PROTOCOL_VERSION` stays 12.

## Context

After the secondary split ([20261202-modularize-sims-vm-secondary.md](20261202-modularize-sims-vm-secondary.md)), these were the last five production files in `crates/sims-vm/src/` over 2,000 lines. The Buy, Build and placement files were split separately ([20261202-modularize-sims-vm-build-buy.md](20261202-modularize-sims-vm-build-buy.md)), and `crates/sims-vm/tests/` is out of scope. After this split, no file in `crates/sims-vm/src/` is over 1,900 lines.

| File | Lines | Code | Tests |
| --- | --- | --- | --- |
| `primitives/dialog.rs` | 2,383 | about 2,362 | 21 |
| `interpreter.rs` | 2,308 | about 2,018 | about 290 |
| `program.rs` | 2,305 | about 2,206 | about 100 |
| `tick.rs` | 2,124 | 2,124 | none |
| `outfits.rs` | 2,060 | 2,060 | none |

Each file mixed several separate jobs in one place.

## Decision

Each file is now a root plus one module per job. The root keeps:

- the module doc, unchanged;
- the imports;
- the shared constants and the core types;
- the `mod` declarations and the re-exports.

The tables below give each module's size after `cargo fmt`.

### `primitives/dialog.rs` (2,383 → 98 lines)

The root keeps the operand and data-word constants (`TYPE` to `CAREER`) that several modules use.

| Module | Lines | Holds |
| --- | --- | --- |
| `tokens` | 188 | replacing a text's tokens: names, locals, the hour |
| `special_panel` | 323 | dialog records' statuses and answers, and special panels: the requests and responses, the panel shown inline |
| `pickers` | 365 | the dialog primitive itself, and the pickers it opens: lots, the wardrobe, the Charm transform, calling a neighbor, pets, the reference book |
| `portrait` | 378 | portraits in dialogs: a Sim's portrait, a catalog entry's rendered portrait, saved portrait files |
| `text` | 382 | a dialog's strings: string tables, formatting the text, catalog names, descriptions and entries |
| `passes` | 358 | the formatter's passes over objects, locals, families, tables, neighbors and the time |
| `career` | 322 | the career passes and a career's text |
| `tests` | 20 | the formatter's one test |

### `interpreter.rs` (2,308 → 643 lines)

As the brief asked, the root keeps the `Interpreter` struct and its core wiring:

- the constants, `Stream`, `Status`, `Flow` and `AtOnce`;
- `Interpreter`, `Asked` and `impl Interpreter`;
- the `Machine` struct;
- the test-only `bare_program_and_catalog`, at its `crate::interpreter` path.

Every field of `Interpreter` and `Machine` keeps its visibility. The moved code still reaches the private ones, because a child module can see its parent's private items.

| Module | Lines | Holds |
| --- | --- | --- |
| `machine` | 357 | the active frame and the cached owner, the object definition, and the `Machine` accessors: the interpreter, the owner, the frame, faults, the definition, behaviors |
| `step` | 479 | running a thread: `ThreadPlace`, `can_push_behavior`, `run`, stepping, calling a tree, branching |
| `frames` | 570 | entering trees and the frame stack: pushing, popping and syncing frames, the locals, writing a frame to storage, `PointerHalf` |
| `tests` | 289 | the 3 interpreter tests |

### `program.rs` (2,305 → 365 lines)

The root keeps the shared types:

- the library types: `LibraryTuningCache`, `ProgramFast`, `LibraryData` and `Library`, with their impls;
- the constants;
- `Tree`, `Callback` and the `Program` struct.

| Module | Lines | Holds |
| --- | --- | --- |
| `link` | 292 | linking a program: `link`, `link_with_pool`, `link_with_base_cache` |
| `loading` | 293 | loading the library, and its room, autonomy and score-curve tuning |
| `lookup` | 429 | what a linked program answers: tuning, trees, constants, definitions, interactions, slots, type attributes, callbacks |
| `careers` | 479 | careers and their strings: character files, icons, sprites, fame and grade strings, which language's strings are read |
| `resources` | 383 | labels, finding resources, type attributes, definition words, string tables, native portrait bitmaps |
| `tests` | 96 | the 7 program tests |

### `tick.rs` (2,124 → 209 lines)

The root keeps:

- the long module doc on the tick's order of work;
- the constants and the inline `mod person` data words;
- `time_of_day` and `scheduler_cursor`;
- the helpers several modules share: `below_zero`, `world_room`, `global` and `set_global`.

| Module | Lines | Holds |
| --- | --- | --- |
| `player` | 223 | the `Player` trait, the scripted player, and its answers |
| `update` | 141 | `TickError`, `Update` and `SkippedFrame` |
| `scheduler` | 375 | a lot's update: running it, the scheduler's pass, counting down |
| `ticks` | 432 | ticking an object and a person, noting rooms, recovering |
| `end_of_update` | 482 | the registry's end-of-update pass, and Play Mode's recovery |
| `panels` | 296 | special panels in the end-of-update pass: drawing an open panel's preview, and the modal dispatch by panel kind |

### `outfits.rs` (2,060 → 49 lines)

The root keeps the module doc and the constants.

| Module | Lines | Holds |
| --- | --- | --- |
| `encoding` | 168 | code page 1252 text, row descriptors, ages, gender codes |
| `matching` | 382 | patterns, the best match, the suit scan order, matching suits, textures and body pairs |
| `rows` | 249 | a character's clothing rows: reading them, building the default ones, `BodyCommitState` |
| `commit` | 362 | `commit_character_clothing` |
| `costume` | 281 | costume specs |
| `dress` | 604 | binding slots, and `dress_person` |

### Splitting the big impl blocks

Three big impl blocks were each cut into several `impl … {` blocks, at method boundaries:

- `impl Machine` in `primitives/dialog.rs` (old line 587), at `dialog_portrait`, `string_table`, `object_name` and `career_passes`;
- `impl Machine` in `interpreter.rs` (old line 698), at `enter` and `refuse_unsettled_animator`;
- `impl Interpreter` in `tick.rs` (old line 529), at `tick_object`, `end_of_update` and `draw_panel_open`.

Each part sits in its own module.

Every new module is under 650 lines, and so is every root.

### Visibility

No item gained reach, and every `pub` and `pub(crate)` path is unchanged.

- Each new module starts with `use super::*;`, so it sees the root's constants and imports. Four kinds of file are the exceptions. `primitives/dialog/special_panel.rs`, `outfits/encoding.rs` and `outfits/costume.rs` need nothing from their root. `primitives/dialog/tests.rs` and `program/tests.rs` keep their old test module's explicit `use super::{…}` imports.
- A private item that another module of the same file needs became `pub(super)`. Its reach is still the old module, which is what the private item reached before. There are 77 raises in all. They cover:
  - free functions, types and constants. One of these types is `outfits::costume::CostumeSpec`, which is raised because `costume_spec` returns it to `dress`;
  - the methods called across the cuts in the three impl blocks, and the `Pattern` and `BestMatch` methods that other `outfits` modules call;
  - seven struct fields: the six fields of `CostumeSpec`, and `BestMatch::name` in `outfits::matching`.
- A private item that only its own module uses stayed private, so it is now private to that submodule, which is narrower than before.
- None of the five files had a `pub(super)` item before, so no existing visibility had to be rewritten.
- The root re-exports every moved `pub` and `pub(crate)` item, so every outside path is unchanged:
  - `crate::primitives::dialog::X`;
  - `crate::interpreter::X`;
  - `crate::program::X`;
  - `crate::tick::X`;
  - `crate::outfits::X`;
  - `sims_vm::…`.
- No child module takes the name of a module the moved code imports. For example, `career` in `primitives/dialog/` is safe because the code only names `sims_formats::career`, an absolute path.

No file outside these five files, their new folders and this entry changed.

### Tests

Each test keeps its name, its body and its path:

- `primitives::dialog::tests::<name>`;
- `interpreter::tests::<name>`;
- `program::tests::<name>`.

The `#[cfg(test)] mod tests { … }` blocks became `tests.rs` files, which are still the `tests` module, so no test path gained a segment. `tick.rs` and `outfits.rs` have no tests.

## How it was checked

- **Verbatim audit.** Every original item, method and test was cut out of the old file and found again in the new files, compared with whitespace normalised:
  - `primitives/dialog.rs`: 93 chunks, none missing;
  - `interpreter.rs`: 106 chunks, none missing;
  - `program.rs`: 122 chunks, none missing;
  - `tick.rs`: 99 chunks, none missing;
  - `outfits.rs`: 58 chunks, none missing.

  The only new text is:
  - the module headers, each child's `use super::*;`, and the `mod` declarations;
  - the roots' re-exports and imports;
  - the `impl … {` / `}` lines at the cuts;
  - the `pub(super)` raises.

  Each root's module doc, and the original imports that follow it, are byte-identical.
- **Paths and docs.** Every `pub` and `pub(crate)` item of the old files is declared again with the same visibility and re-exported at the same path. `cargo doc --release -p sims-vm --no-deps` gives the same 52 warnings before and after. It also renders the same 690 pages, with one kind of difference. 28 items are defined in these private modules and re-exported at the crate root. Rustdoc writes a redirect stub for each at the path where the item is defined. Those stubs moved from the old module folders into the new submodule folders, for example from `program/` to `program/careers/`. All 56 of these pages, the 28 old stubs and the 28 new ones, are redirects.
- **Release gate.** The gate ran on `main` (`e685607f6`) and on this branch:
  - `cargo fmt --all -- --check`;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`;
  - `cargo test --release -p sims-vm -p sims-game`, with the private captures unset and set.

  Across the tracked test binaries, both runs pass with 2,045 tests passed, 0 failed and 9 ignored, with the captures unset and set. The per-binary result lines and the test-name multisets match exactly. The branch's local checkout also has a gitignored probe file, `crates/sims-vm/tests/private_tests.rs`, which adds 5 passing tests. They are left out of the comparison. No test path changed, so no segment had to be removed before comparing. The ratchet's 28 scenes score the same, byte for byte. The runs left nothing in `$TMPDIR`, and `scripts/check_repository.py --history HEAD` reports 0 violations.
- **Review.** Two read-only review rounds by GPT-6.2 Sol (high). Round 1 found no P0–P2 issues. Its four P3 notes, on the ADR's wording and one module doc, are fixed. Round 2 also found no P0–P2 issues. Its three P3 notes, all on the ADR's wording, are fixed.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
