# Space presses a one-button dialog, the map thumbnail is resized as 1.91 resizes, the lot pickers click at the press, and global 2's boundary

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:**
  - [the host caller hooks](20261204-sims-game-wave11-host-caller-hooks.md) (#774);
  - [the shared resampler slots](20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md) (#769);
  - [UI sounds batches 4–6](20261203-sims-game-ui-sounds-batches-4-5-6.md) (#770), which left the in-lot destination picker clicking at the release.

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The co-op wire is unchanged. The ratchet's 28 scenes are
byte-identical and `ratchet.txt` is unchanged. No simulation hash moves.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | 1.91 | Result |
| --- | --- | --- |
| Space in a simulation dialog | Bound to the first button only when the dialog has one button; a focused text field takes it | **Ported** |
| The map thumbnail's resize | `0x4ba79c`: cubic filter, shared slot spacing, the key skipped and kept | **Ported**; the old resize sampled the nearest pixel |
| The in-lot destination picker's clicks | The lot pickers are the map screens: `UI_Nhood_click` at the press | **Ported**; it clicked `UI_click` at the release |
| Simulator global 2, the camera zoom | `0x46d2e9` stores it on signal 0xf9 from the zoom setter `0x4a7b92` | **Boundary**: `sims-vm` must add `Lot::set_zoom_global` first |

## 1. Space presses the only button of a simulation dialog

The simulation dialog's builder decides which keys press which buttons:

- It sets a flag at `0x436b1e`.
- It clears the flag at `0x436bc7` when it adds a second button, which
  is for kinds 1 and 2 (`[esi+0x50]`). Kinds 0, 3 and 4 have one button.
- It binds keys with `0x5239cd(key, button)`:
  - Enter (`0xd`) to the first button (2);
  - Escape (`0x1b`) to the last;
  - Space (`0x20`) to the first, but only while the flag is still set
    (`0x436caf..0x436cbd`).

The dialog's key map is read by `0x524968`. It is consulted for Enter and
Escape always, and for any other key only while the dialog itself has the
focus. So in a kind-3 dialog, whose entry field has the focus, Space is
typed into the field. `0x524928` presses the bound button exactly as Enter
does, with no sound of its own.

A UI message box in front (`cTSWinMsgBox`, `0x5e5b3b`, `0x5e5b80`) binds
Enter, Escape and the Yes and No letters, not Space.

**Port.** `Hud::confirm_key` now maps `DialogKey::Char(' ')` to the first
button when `Hud::space_presses_button` holds. That needs:

- no UI dialog in front;
- a shown message with exactly one button;
- no entry field.

A non-modal dialog was already left out by `confirm_key`'s guard. The
entry path is unchanged: with an entry the window types the Space through
`type_dialog_char`, before `confirm_key` is asked.

The test `space_presses_the_only_button_of_a_simulation_dialog`
(`game/tests/dialogs.rs`) covers five cases:

| Case | Space |
| --- | --- |
| Kind 0 | Answers button 0 |
| Kinds 1 and 2 | Ignored (Enter still answers) |
| Kind 3 | Types into the field |
| A covered dialog | Ignored until the UI notice closes, then presses |
| A non-modal dialog | Ignored |

## 2. The map thumbnail's resize

**1.91.** `0x4b1ca6` → `0x4b2b1a` renders the lot to a surface. That
surface is keyed when its background is the colour key
(`0x4b3065..0x4b3075`, `[esi+0x182]` against `[0x6f2ab4]`). It is then
shrunk by `0x4ba778` at one scale for both axes: `[0x666a48]`, 0.25, or
0.125 from `0x4b2034`. The result is encoded as a BMP (`0x4b7d93`) into
the house file.

`0x4ba79c` is the resampler `sims-render` already ports for object
pictures (`assets/preview.rs`, #769). That port runs without a key. With
the key on (surface `[+0x28] & 2`, `0x4ba84c..0x4ba85f`), both passes
(`0x4bad4c..0x4baf18`, `0x4bb1a6..0x4bb379`) do two more things:

- **Key pixels add nothing.** A source pixel equal to the key adds
  nothing, not even weight (`0x4bad88..0x4bad91`, `0x4bb1e6..0x4bb1ef`).
  The others' weights are thereby renormalized by the division.
- **Thin pixels take the key.** A pixel whose weight sums under 0.46875
  (`[0x668820]`) takes the key word (`[ebp-0x54]`,
  `0x4baeca..0x4baed9`, `0x4bb322..0x4bb337`). Because the across pass
  writes the key into its intermediate picture, the down pass skips
  those pixels too.

The output side is the ceiling of the side times the scale
(`0x4ba896..0x4ba8fa`). The filter's scale is then the output side over
the input's (`0x4ba8ff..0x4ba911`). The down pass reads its sources at
the across pass's slot spacing (`0x4baa6a`, `0x4bafa6..0x4bafc4`).

**Port.** The port's capture (`capture_lot_thumbnail`) is its own
pipeline:

- It renders the lot at far zoom into a canvas of twice the map cell,
  clamped to 160..512 × 120..384.
- It must fill the lot's map cell exactly, and stores the result in the
  neighborhood store, not the house file.

So the resize now runs `0x4ba79c` at one scale per axis, the cell's side
over the canvas's. That is what the size-targeted wrapper `0x4ba713`
passes (`0x4ba750..0x4ba76b`).

`neighborhood/thumbnail_resample.rs` repeats the filter with the key:

- the contributions, the slot spacing, the shared slots, and the
  weighted sum with its rounding. Both passes read their sources at the
  across filter's spacing, as 1.91's one buffer lays them out. The port
  builds each pixel's shared sources from the later pixels that reach
  back into its slots, rather than one axis-long table;
- `sims-render`'s copies are private to that crate, and this scope may
  not touch it.

`downsample_canvas_to_565` now:

- packs the canvas 5-6-5 (`0x4bb479`);
- makes its empty pixels the key;
- resizes it into the cell.

The output can come out one pixel longer than the cell when the
requested scale rounds up in single precision; the cell keeps its
top-left part. The port resizes one output column at a time. It keeps
one column of the across pass's picture, not the whole of it, so memory
grows with the cell and one column. Area products are checked, and an
overflowing one leaves the cell empty or keyed.

The neighborhood store refuses a thumbnail over 1024 pixels a side
(`MAX_LOT_THUMBNAIL_DIM`). The map's own art can still be larger: a
house bitmap of 16,777,216 × 1 is valid. So `capture_active_lot_thumbnail`
now checks the cell against that limit before it renders and resizes.
A cell the store would refuse is not captured, and the map keeps its
art. Before, such a cell was resized and then refused.

Two visible changes from the old nearest-pixel resize:

- **Edges.** Edges are filtered. A cell pixel built from too little of
  the lot stays transparent instead of taking one sampled pixel.
- **Key-coloured pixels.** A drawn pixel that packs to the key
  (`0xf81f`) is now treated as the key, as 1.91 does. Before, it was
  moved off the key by one bit.

**Tests.**

- `thumbnail_resample`'s ten unit tests:
  - a flat picture stays flat;
  - key pixels add no weight and keep their side;
  - a lone pixel under the least weight takes the key;
  - the cubic blend and its rounding;
  - the down pass's shared slots, and the per-pixel sharing against
    one buffer built in order;
  - a cell a million pixels long;
  - the output side's ceiling and the cell's clip;
  - empty input;
  - overflowing sides, refused without a panic.
- `lot_thumbnail_downsample_keys_the_empty_canvas_and_filters_the_drawn`
  in `neighborhood/tests.rs`.

No existing test pinned the old pixels. The thumbnail tests check sizes,
the vacant-lot fallback, and that a stored picture round-trips.

## 3. The in-lot destination picker clicks at the press

The VM's lot pickers open the destination map screens themselves:

| Dialog kind | Screen | Its entry |
| --- | --- | --- |
| 5 | Downtown, `0x549dae` | `0x54a237` |
| 8 | Old Town, `0x556721` | `0x5569a2` |
| 13 | Magic Town, `0x551285` | `0x55170b` |
| 11 | Studio Town, `0x5644b5` | `0x564a0d` |
| 7 | Vacation, `0x5686e9` | `0x568b87` |

The screens are listed in the special-dialog sweep. Each screen's entry
makes `UI_Nhood_click` the default click, so the pickers' buttons are the
same mask-9 buttons as on the map:

- `UI_Nhood_click` at the press;
- `UI_error` when disabled (`0x5e4478`);
- a silent release.

A picker puts its lots in lot mode 2. `0x54f14e` gives them mask 1 there
(`0x54f17c..0x54f188`), as in Bulldoze and Rezone: a lot clicks at the
press, with no rollover.

**Port.**

- `DestinationMapPicker::press` records the press's sound, and the game
  plays it at the press:
  - a bar control plays `neighborhood::ui_sounds::travel_press`, the same
    rule the map's destination bars use;
  - the Old Town return button and a visitable lot play `UI_Nhood_click`.
- Any bar control under the pointer takes the press, enabled or not
  (`swallows_map`). Magic Town's filters reach into the map hole by
  their bottom edge. Before, a press on a disabled filter there fell
  through to the lot under it, and its `UI_error` was then replaced by
  the lot's click.
- The release plays nothing for a chosen lot, the return button or a
  filter. It plays `UI_error` in two cases: when the VM refuses the
  answer, and on a lot the trip cannot visit (see below).

Tests:

- the unit test `a_picker_clicks_at_the_press_and_its_release_is_silent`
  covers a lot, the return button (dragged off, it still clicked) and an
  empty press;
- the unit test `a_control_reaching_into_the_map_hole_takes_the_press`
  finds a filter pixel inside the map hole and checks that the control
  takes it;
- `goth_magic_hole_opens_kind13_picker_in_game_and_answers_cleanly` now
  checks that Magic Town lot 93 plays `UI_Nhood_click` at the press and
  nothing at the release.

Left as they were:

- A lot the trip cannot visit still errs at the release. Whether 1.91
  disables it, which would make its press silent under mask 1, was not
  read.
- The Escape and Enter keys still play `UI_click` when they answer.
  These screens' key handlers were not read.

## 4. Global 2 is the camera zoom: the boundary

**1.91.** The simulator's signal listener `0x46d2c2(signal, value)` has a
case for 0xf9 at `0x46d2e9`. It stores the value in simulator global 2
(`[ecx+0x14]`; the globals start at `+0x10`).

The signal comes from the camera zoom setter `0x4a7b92(zoom, force, …)`:

- It returns early when the zoom `[0x6f00d8]` already equals the new
  value and `force` is 0.
- Otherwise it stores the zoom and signals `0x40760d(0xf9, zoom)` at
  `0x4a7db0`.
- The house load's camera setup calls it with `force` set
  (`0x4a8610`), so global 2 is written once per load even when the zoom
  is unchanged.

The zoom runs from 1 to 3, where 3 is the closest (`16 << zoom` is the
tile width). Shipped scripts read global 2 (trees 0x1004 and 0x1008).

**Why the port does not write it yet.** `sims_vm::Lot` has no public
writer for a simulator global, and no mutable world. Writing through a
save and restore loses state. This wave may not touch `crates/sims-vm/`.

**The boundary, for `sims-vm`.** Add `Lot::set_zoom_global(zoom: i16)`,
built like `Lot::set_free_will` and `Lot::set_edit_budget`:

- It writes global 2 in the lot's world.
- It writes the same global in the worlds kept for a shown dialog
  (`asking`) and a special panel (`asking_special_panel`), so a resumed
  tree sees it.
- It needs no `Saved::FORMAT` bump, because the globals are already
  saved.

**The caller, for `sims-game`, once that lands.**

- Call it with 1 for far, 2 for medium and 3 for near:
  - wherever the camera's zoom changes to a new value (the setter's
    early return);
  - once at every house load, forced (`0x4a8610`).
- In co-op each player has a camera, but the simulation has one global.
  The choice is one of these, and it is left to that change:
  - the host's zoom drives it, sent as a new `Command`, which bumps
    `PROTOCOL_VERSION`;
  - the global keeps its loaded value in co-op.
- Track 7 adds `Lot::set_zoom_global` next. The wiring follows in
  `sims-game` right after.
