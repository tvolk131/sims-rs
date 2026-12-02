# Split `sims-ui` `options` and `balloon` into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/options.rs` and the new `options/` modules;
  - `crates/sims-ui/src/balloon.rs` and the new `balloon/` modules.

This change only moves code. Nothing changed in:

- the Options settings, the `OPTN` chunk, or how a command changes them;
- the Options strip's layout, help balloon, tooltip, checkboxes, radios or sliders;
- the help balloons' texts, layout, picture slots, fade or drawing;
- hit testing, error messages or test assertions.

## Context

After the earlier `sims-ui` splits
([20261202-modularize-sims-ui](20261202-modularize-sims-ui.md),
[20261202-modularize-sims-ui-panels](20261202-modularize-sims-ui-panels.md),
[20261202-modularize-content-render-ui-tail](20261202-modularize-content-render-ui-tail.md)),
these were the last two `sims-ui` files over 2,000 lines, 4,052 lines in total:

| File | Lines on `main` |
| --- | --- |
| `options.rs` | 2,041 (182 of them inline tests; `layout_strip_for_lot` alone is 633 with its doc comment) |
| `balloon.rs` | 2,011 (611 of them inline tests) |

## Decision

Each file is now a slim root plus focused modules under a directory of the same name.
Each root keeps its module docs, its imports, the items listed below, the `mod` lines and
the re-exports. Every module that uses a root item or import starts with `use super::*;`.
`balloon/fade.rs` and `balloon/help.rs` use none, so they have no such line. `help.rs`
instead has `#[cfg(doc)] use super::Texts;`, so that its doc links to `Texts::job` and
`Texts::relation` still resolve.

- **Visibility.** An item that one child module defines and a sibling uses is
  `pub(super)`, since a private item of a child is not visible to its siblings. The root or
  `tests.rs` imports it with a plain `use`. There are two:
  - `options::layout::LABEL_FONT`, which `widgets` also draws with. The root imports it.
  - `balloon::texts::REPORT_CARD_PICTURES`, which `Texts::set_live` reads and one test
    reads too. `balloon/tests.rs` imports it by name.

  No item became `pub` or `pub(crate)`, and no struct field or method changed visibility.
- **Re-exports.** Each root re-exports every moved `pub` item, so every path under
  `sims_ui::options` and `sims_ui::balloon` is unchanged.
- **Tests.** The inline tests are now in a `tests.rs` beside the modules. Their paths are
  unchanged, for example `options::tests::<name>`.

### `options` (124-line root)

The root keeps the `id` module, `RESOURCES`, `HELP_RESOURCES` and `help_bitmap`.

| Module | Lines | Contents |
| --- | --- | --- |
| `state` | 474 | `LotVisibility`, `VOLUME_MAX`, `GraphicsOptions`, `SoundOptions`, `PlayOptions`, `OptionsState`, `OPTN_CHUNK_ID` and `impl OptionsState` (reading and writing `OPTN`, loading, saving, applying a command) |
| `texts` | 332 | `help_index` (private; only `OptionsTexts::help_text` calls it), `OPTIONS_STRINGS`, `CONFIRM_STRINGS`, `OptionsTexts`, its default English layout, `parse_pair` and loading from `UIText.iff` |
| `widgets` | 272 | `SLIDER_CELL_WIDTH`, `SLIDER_HEIGHT`, the help balloon (`OptionsBalloon`, its constants, `layout_balloon`, `draw_balloon*`), the Quick Tips tooltip, the slider math, `draw_toggle` and `draw_slider` |
| `layout` | 692 | the label, header, divider and cell constants, `layout_strip`, `layout_strip_with` and `layout_strip_for_lot` (629 lines on its own, 633 with its doc comment, so the module cannot be much smaller) |
| `tests` | 182 | 6 tests |

### `balloon` (55-line root)

The root keeps the geometry constants that `draw` and the tests share: `BACKGROUND`,
`WIDTH`, the two fonts, `TEXT_LEFT`, `PADDING` and `MIN_HEIGHT`. Keeping them in the root
needs no raises. It also keeps two that only `draw` uses: `TILE`, which `BACKGROUND`'s doc
links to, and `TEXT_RIGHT`, which shares its doc comment with `TEXT_LEFT`, so the pair
stays together.

| Module | Lines | Contents |
| --- | --- | --- |
| `fade` | 133 | `FADE_DURATION_MS` and `BalloonFadeState` |
| `help` | 182 | `Picture`, `Help` and `JobGadget` |
| `texts` | 677 | `RelationTexts`, `Text`, `Texts`, the string-table IDs, indices and tokens, the picture tables, `read_table`, `read_optional_iff`, `impl Texts` and `format_relation_full_name` |
| `draw` | 383 | the draw-only picture slot, indent and title-top constants, `Balloon`, `lay_out`, `slot_vertical`, `draw`, `draw_with_thumbnails`, `draw_with_alpha`, `composite` and the private drawing helpers |
| `tests` | 612 | 10 tests |

The string and picture tables stay in `texts`, beside `impl Texts`, which is the only
production code that reads them. A separate tables module would have needed 42
`pub(super)` raises: 40 constants and the two `.iff` readers.

### Other references

`docs/legacy-mining-audit.md` cites line numbers in `options.rs` and `balloon.rs` on
`main`. Like the earlier splits, this change leaves those historical references as written.

## How it was checked

- **Byte check.** Every non-blank line of the two originals reappears unchanged once the
  `pub(super) ` prefix and the 4-space test dedent are removed: 1,943 lines of `options.rs`
  and 1,913 of `balloon.rs`, none lost. `rustfmt` rewrapped nothing. The added lines are
  module headers, `mod` lines, `use super::*;`, the two raises' imports, the re-exports and
  the `#[cfg(doc)]` import in `balloon/help.rs`.
- **Token check.** Every original range was found again, token for token. For each root,
  the original lines that were not moved match the new root exactly, once the inserted
  declarations are taken out.
- **Paths.** The `pub` names at both roots and at `sims-ui`'s `lib.rs` are the same before
  and after (30, 17 and 44).
- **Docs.** `cargo doc -p sims-ui` gives the same warnings as on `main`: 11 without and 13
  with `--document-private-items`, not counting the summary lines. The five in these files
  were already on `main`: public docs that link to the private `TILE`, `TEXT_INDENT`,
  `PADDING`, `MIN_HEIGHT` and `help_index`. The `TILE` warning still points at
  `balloon.rs`; the other four now point at `balloon/draw.rs` and `options/texts.rs`.
- **Tests.** The release test list for `sims-ui` and `sims-game` has 845 entries on both
  sides, with the private captures unset and set, identical name for name. No test path
  changed.
- **Release gate, on `main` (`ff52e1aea`) and on this branch, run again after rebasing onto
  `e685607f6` against that commit, with the same results:**
  - `cargo fmt --all -- --check`;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`;
  - the two crates' tests with the private captures unset and set. Each run gives
    840 passed, 0 failed and 4 ignored, the same as `main`, and the test-name and status
    multisets are identical;
  - the ratchet: 28/28 scenes `ok`, with every per-scene score identical to `main`;
  - no files left in `$TMPDIR`;
  - `scripts/check_repository.py --history HEAD`: 0 violations.

## Review

There were two read-only review rounds with a second model (GPT-6.2 Sol, high).

- **Round 1** found no P0, P1 or P2. Its P3s are applied: `help_index` moved to
  `options::texts` beside its only caller; the picture slot, indent and title-top constants
  moved to `balloon::draw`; and the ADR's line counts, visibility rationale and doc-warning
  statement were corrected.
- **Round 2** found no P0, P1 or P2 and confirmed the moves, paths, line counts and doc
  warnings. Its two P3s, a method name and the list of shared constants in this ADR, are
  fixed.

No residuals remain.

## What would reopen it

Nothing, unless a module grows past about 1,000 lines. `options::layout`, at 692 lines, is
the closest, and most of it is the one function `layout_strip_for_lot`. Splitting that
function would be a code change, not a move.
