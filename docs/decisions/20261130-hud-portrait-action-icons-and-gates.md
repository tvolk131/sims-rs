# Portrait badges, the mode-key gates, the floor-up drop and test temp folders

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{household.rs, hud.rs, resample.rs, lib.rs}`
  - `crates/sims-game/src/game/{buy_mode.rs, commands.rs, drawing.rs, tests.rs}`
  - `crates/sims-game/tests/integration/`: `native_hotkeys.rs`, the shared
    `TempDir` in `common.rs` and the helpers that use it
  - `crates/sims-game/tests/ratchet.txt`: five scenes re-pinned, floors raised
- **Track:** Game parity wave.
- **Follows:** #547's ratchet entry, which left the portrait badge as a
  residual, and #537, which left the community-visit key gate.

There are four changes. The first is new drawing. The other three close
smaller residuals.

Public API changes:

- `sims_ui::household::{PortraitBadge, BADGE_ROWS}`,
  `Resident::portrait_words` and `Resident::portrait_badge`;
- the `badge` field of `Kind::Portrait`;
- `hud::id::REPLACEMENT_PORTRAIT`, now in `OPTIONAL_RESOURCES` (33 → 34);
- `hud::edit_modes_enabled` and `hud::mode_enabled`;
- `sims_ui::resample::scale`;
- `Game::mode_enabled`.

Two of them break source compatibility: `Resident` literals need the
new field, and a `Kind::Portrait` pattern that names every field needs
`badge` or `..`. Every user in the workspace is updated. The water tool
cheat now obeys Build mode's gate (Decision 2).

No snapshot, store or save format changes.

## Decision 1: the portrait badge

Each time the live panel draws (`0x51b366` → `0x51b384`), it calls
`0x51eafd`. That routine sets one overlay on each family portrait
(`0x5938a4` → `0x5e50cf`). The overlay depends on the person:

- **Person data 87 (`+0x63a`, `0x4ea78c`) above 0: a career icon.** A
  child (`0x4ea908` returns 1) gets row 11 (`0x51ecd5`). Anyone else gets
  the row of their career (`0x4ea701`) if it is in 0..22
  (`0x51ecfc..0x51ed0d`). The icon comes from the job panel's career sheet
  (art 4902, the job window's `+0x208`): four states across, 22 rows down
  (`0x51ebac..0x51ebce`), state 2 (`0x51ebd6..0x51ebe1`). It is drawn
  4 pixels in from the portrait's bottom-right corner (`0x51ed7a`,
  `0x51ed82`).
- **Otherwise, person data 86 (`+0x638`, `0x4ea7ac`) above 0: the
  replacement picture.** This is art 4908, a 43×43 picture loaded at
  `0x51ec49`. It is drawn 1 pixel in from the same corner (`0x51ee5d`,
  `0x51ee5e`).
- **Otherwise: the follow marker or nothing.** The person the camera
  follows (`[0x6f6bac]`) gets art 4601 at the portrait's origin; anyone
  else gets no overlay (`0x51eecc`).

`Resident::portrait_badge` returns `PortraitBadge::{Career(row),
Transformed, None}` from words 86 and 87, which `Snapshot::read` copies
out. `hud::layout` carries the badge on `Kind::Portrait`, and `hud::draw`
draws it over the face.

### The resampler's alpha mode

The career icons are built once, when the panel first draws
(`0x51eb0f..0x51ec31`). Each 28×22 cell is shrunk by
`0x4ba778(0.75, sheet, cell, 1)`. The scale is `[0x66743c]` = 0.75f, and
the output is `ceil` of each side: 21×17.

The last argument, pushed at `0x51ebc6`, gives the output an alpha plane.
This changes the routine's keying. The neighborhood map's half-size
port, `resample_half_565`, keys any pixel whose surviving weight is below
0.46875. With the alpha plane:

- both passes key a pixel only when no weight survives at all
  (`0x4bae25`, `0x4bb282`);
- the column pass stores `trunc(w × 255 + 0.5)`, clamped to 0..255, as
  the pixel's alpha (`0x4bb2df..0x4bb31e`).

So a badge's rim blends into the face instead of being cut off. The
first version of this port used the cutoff, and every badge then missed
on its outer ring.

The taps reflect inside the cell, not the sheet (`0x4babeb..0x4bac00`
against the cell width, then offset by the cell's corner at `0x4bad12`).
The port therefore crops the cell before it scales it.

`sims_ui::resample::scale` ports this mode, built on the same contribution
tables as `resample_half_565`. sims-render is not changed.

### Result

On the ratchet, every badge in the five scenes that show one now matches
the original pixel for pixel:

| scene | panel floor |
|---|---|
| home after the portal trip | 99.34 → 99.74 |
| home after the return from a community lot | 99.25 → 99.63 |
| job panel | 99.30 → 99.41 |
| house panel | 99.79 → 99.91 |
| needs panel | 99.68 → 99.79 |

The frame floors rose by 0.02 to 0.09. No other scene changed, and no
floor was lowered.

## Decision 2: the Buy, Build and Live keys follow the panel's buttons

The F1 to F3 keys and the panel's mode buttons now go through one gate,
`Game::mode_enabled`. A key whose button is disabled does nothing and
plays no sound.

- **Buy and Build.** The controller's byte `+0x64` locks Buy and Build
  (read at `0x4cea1d`). The panel disables both buttons from it
  (`0x53b1b8..0x53b221`). The F2 and F3 handlers (`0x4d178d`,
  `0x4d1756`) then return without a sound. In the port the lock is
  `hud::edit_modes_enabled(residential, show_money)`: on a community lot
  with money shown, both stay locked. This is the gate the panel already
  drew, now shared with the keys.
- **Live.** The byte `+0x65` locks Live while global 32 is 1 (set at
  `0x4f2482..0x4f248b`, read at `0x4cea21`/`0x4cea2f`). F1 (`0x4d1826`)
  then does nothing.

The gate is `sims_ui::hud::mode_enabled(mode, residential, edit_mode)`.
`Game::set_mode` and `Game::hotkey_mode` both check it first, and so
does the water tool cheat, which switches to Build mode: on a community
visit it now does nothing. The HUD's press path checks it as well, so a
mode button laid out before its mode was locked (the lot was opened for
editing after the last redraw) does nothing and plays no sound. The
old Live check in `set_mode` (`mode == Live && edit_mode`) is now part of
it.

Not followed: `+0x64` is computed at `0x4ce81c..0x4ce845` from a vector
at `[[[0x6e48bc]]+0x14]+0x38`, and that vector is not identified yet. The
port uses the zoning and money rule that matched every capture so far.

## Decision 3: the view drops to the ground floor

When floor-up is no longer allowed, a view on the second floor drops to
the ground floor. The original checks this every frame (`0x53ac5c` →
`0x4cee08(1, 0)`). `Game::drop_to_ground_floor` runs at the top of
`draw_frame`.

The test `a_view_on_the_upper_floor_drops_to_the_ground_floor_once_floor_up_is_disabled`
covers it. It empties the upper level of the lot under test. Build mode
keeps the view up; Live drops it to floor 1, and floor-up is then
refused. The test fails without the change.

## Decision 4: test temp folders are cleaned up

The integration tests made folders under `$TMPDIR` and never removed
them, or removed them only when every assertion before the removal
passed. `common::TempDir` now owns each folder: the name has a counter
suffix, and `Drop` removes the folder. Every helper that made one uses it,
and `ui_oracle_tour.rs` has its own copy. A full `cargo test --release`
with the assets leaves the count of `$TMPDIR` entries unchanged (6566
before, 6566 after).

## Residuals

- **The follow marker (art 4601) is not drawn.** The port does not keep
  the followed person (`[0x6f6bac]`, set by `0x51c4c3` from Enter at
  `0x4d14d2..0x4d1507` and from the portrait's message 8 at `0x51b83d`).
- **Stale overlay.** When word 87 is positive but the career row is out
  of range or unknown, the original leaves the previous overlay in place
  (`0x51ed21..0x51ed2b` → `0x51eea9`). The port draws nothing.
- **The `+0x64` source vector** (Decision 2) is unidentified.
- **Floor-up in Build mode** stays enabled, as before this change. The
  original also disables it there when nothing on the upper level is
  supported (the lot's byte `+0x81`, set by the rooms' rebuild from the
  upper level's tile flags at `0x47aedf`/`0x47af54`). Until that is
  ported, the drop of Decision 3 never happens in Build mode.
- **Outside these crates**, a test runner test in the `.antics` crate
  leaves a folder holding a named pipe in `$TMPDIR` when it passes. It is
  outside this change's scope.
