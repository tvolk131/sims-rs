# Split `sims-vm`'s `caf.rs`, `boot/save.rs` and `animator.rs` into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/src/caf.rs`, `crates/sims-vm/src/boot/save.rs`, `crates/sims-vm/src/animator.rs`, and their new `caf/`, `boot/save/` and `animator/` modules.

This change only moves code. No expression, random draw, error message or test assertion changed. The Create-a-Family creation and pet rules and the animator's transitions are the same code. The save format (`boot::save::FORMAT`) stays 18, and `PROTOCOL_VERSION` stays 12.

## Context

After the core split ([20261202-modularize-sims-vm-core.md](20261202-modularize-sims-vm-core.md)), these were the three largest files left in `sims-vm` outside the Buy, Build and `.antics` work (`build.rs`, `buy.rs`, `ui_effect.rs` and `generic.rs` are untouched here):

| File | Lines | Code | Tests |
| --- | --- | --- | --- |
| `caf.rs` | 3,809 | about 3,125 | about 685 |
| `boot/save.rs` | 3,776 | about 2,220 | about 1,555 |
| `animator.rs` | 3,580 | about 3,430 | about 150 |

Each file mixed several separate jobs in one place.

## Decision

Each file is now a slim root. The root keeps the module doc (unchanged), the imports, the shared constants, the `mod` declarations and the re-exports. Each job moved to its own module.

### `caf.rs` (3,809 → 180 lines)

The root keeps its constants, `CAF_COMMIT_LOCK`, and the inline `pub mod person_word`.

| Module | Lines | Holds |
| --- | --- | --- |
| `sim_traits` | 356 | a Sim's age, gender, skin tone, personality and zodiac sign |
| `portrait` | 215 | a Sim's portrait bitmaps, the 24-bit BMP encoder (`PortraitKind` itself is in `sim_traits`) |
| `spec` | 371 | what a caller asks Create-a-Family for and gets back: the Sim and family specs, the created household, the delete report, the errors, a commit's context |
| `allocate` | 182 | the starting funds, and allocating family ids, character file numbers and GUIDs |
| `synthesize` | 432 | encoding names and strings, the initial body strings, synthesizing a character's IFF and its neighbor record |
| `commit` | 527 | committing a family to the neighborhood and the Family Bin, deleting a bin family, the neighbor and inventory records |
| `import` | 586 | importing a family from a `.FAM` file |
| `export` | 334 | exporting a family to a `.FAM` file |
| `tests` | 686 | the 13 Create-a-Family tests |

### `boot/save.rs` (3,776 → 105 lines)

The root keeps `MIN_FORMAT` and `FORMAT`, `use super::Lot;`, and the doc link to `Frames::after`.

| Module | Lines | Holds |
| --- | --- | --- |
| `formats_6_to_11` | 505 | save formats 6 to 11 as they were written, and the migrations from each to the next |
| `formats_12_to_17` | 620 | save formats 12 to 17 as they were written, and the migrations up to the current format |
| `saved` | 670 | the current `Saved`: the migration table, the wire form, the errors, encoding and decoding |
| `save_restore` | 352 | saving a lot between two steps, and restoring it from a save |
| `tests` | 214 | the shared fixtures, and the Goth house migrated from formats 6 and 7 |
| `tests/formats` | 855 | round trips and decoding of the current format, and the tests for formats 12 and 14 to 18 |
| `tests/migrations` | 491 | migrating formats 6 and 7 forward, and golden wire bytes migrating losslessly |

The test `goth_house_migrated_from_v6_and_v7_steps_identically_to_live_lot` names `super::super::Frames`. It stays in `save/tests.rs`, where `super::super` is still `boot`, so its body did not change.

### `animator.rs` (3,580 → 345 lines)

The root keeps the long module doc (the tick's order of work), the constants, `RouteResult` and `Next`, and the small helpers several modules share (`stop_walk_destination`, `stop_walk_step`, `base_selection` and `unsupported`).

| Module | Lines | Holds |
| --- | --- | --- |
| `tick` | 502 | the tick: the skin, translations, refreshing the animator and the people seen, the foreground, base and carry layers |
| `base` | 556 | dispatching the base layer: base clips, seats, specials, carries and postures, the foreground |
| `turns` | 516 | standing, turning and sidestepping, the root bone's displacement |
| `follow` | 659 | following a path: its end, stops on a timer, stopping and slowing down |
| `walk` | 739 | walking: the head, the stop walk, each walk step, strides and footfalls, clips, starting a route |
| `data` | 177 | the person's data words, footfall events, snapping to the path |
| `tests` | 149 | the 6 animator tests |

The big `impl Interpreter<'_>` block (old line 822) was cut at four method boundaries (`stand`, `start_clip`, `follow` and `head`). Each job's methods now sit in their own `impl Interpreter<'_>` block in their module.

Every new module is under 1,000 lines.

### Visibility

No item gained reach, and every `pub` and `pub(crate)` path is unchanged.

- Each new module starts with `use super::*;`, so it sees the root's constants and imports.
- A private item that a sibling module or the tests need became `pub(super)`. Its reach is still the parent module, which is what the private item reached before. This covers:
  - functions and constants such as `caf::commit::encode_nbrs` and `animator::data::datum`;
  - the `impl Interpreter` methods called across the animator's modules;
  - private struct fields. Most of these are in the old save formats, `SavedV6` to `SavedV17` (152 lines in `formats_6_to_11`, 258 in `formats_12_to_17`): the migration at each module's edge builds the next module's format, and the tests build and read them.
- A private item that only its own module uses stayed private, so it is now private to that submodule, which is narrower than before.
- None of the three files had a `pub(super)` item before, so no existing visibility had to be rewritten.
- The root re-exports every moved `pub` and `pub(crate)` item, so every outside path (`crate::caf::X`, `crate::boot::save::X`, `crate::animator::X`, `sims_vm::…`) is unchanged.
- `animator::slow_down` and `animator::stop_route` are now called only from `animator::follow` and the animator tests. Their `pub(crate)` re-export is kept under `#[allow(unused_imports)]`, with a comment, so their `crate::animator` paths stay.

No file outside `crates/sims-vm/src/{caf,animator}*`, `crates/sims-vm/src/boot/save*` and this entry changed.

### Tests

Each test keeps its name and body. The `caf` and `animator` tests keep their path (`caf::tests::<name>`, `animator::tests::<name>`). Ten of the eleven save tests gained one segment (`boot::save::tests::formats::<name>` or `boot::save::tests::migrations::<name>`). A search by the bare name still finds them, but an exact libtest filter needs the new segment.

## How it was checked

- **Verbatim audit.** Every original item and test was cut out of the old file and found again in the new files, compared with whitespace normalised:
  - `caf.rs`: 173 chunks, none missing;
  - `animator.rs`: 168 chunks, none missing;
  - `boot/save.rs`: 90 chunks, none missing.

  The only new text is the module headers, the `mod` declarations, the root's re-exports and imports, the tests' imports of `pub(super)` items, the `impl Interpreter<'_> {` / `}` lines at the four cuts, and the `pub(super)` raises. Each root's module doc is byte-identical. The doc comment on `caf`'s `mod tests` stays on the root's `mod tests;` declaration.
- **Paths and docs.** Every `pub` and `pub(crate)` item of the old files is declared again with the same visibility and re-exported at the same path. `cargo doc --release -p sims-vm --no-deps` gives the same 52 warnings before and after.
- **Release gate.** The gate ran on `main` and on this branch:
  - `cargo fmt --all -- --check`;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`;
  - `cargo test --release -p sims-vm -p sims-sim -p sims-net -p sims-game`, with the private captures unset and set.

  Both runs pass with 2,321 tests passed, 0 failed and 9 ignored, with the captures unset and set. The per-binary result lines match exactly, and so do the test-name sets once the new `formats::` and `migrations::` segments are removed. The ratchet's scene scores are the same byte for byte.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
