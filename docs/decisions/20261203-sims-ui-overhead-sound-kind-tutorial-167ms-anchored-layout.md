# sims-ui: the overhead's yellow number, the tutorial marker's 167 ms cell, and the anchored dialog put by its anchor

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/` only. `sims-game` is not changed. Its
  calls compile as they are and pick the new placement up through
  `dialog::layout`.
- **Implements:**
  - `20261203-sims-vm-go-here-and-floating-text-audit.md`, the
    `sims-ui::overhead` caller hook;
  - `20261203-sims-app-port-verdicts-tutorial-marker-and-anchored-dialogs.md`,
    residual A (Decision 2) and the `sims-ui` half of Decision 4.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The ratchet's
28 scenes are unchanged, and so is `ratchet.txt`.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | Where | 1.91 | Result |
| --- | --- | --- | --- |
| The yellow number over a person | `overhead::Overhead::of`, `SOUND_INK`, `SOUND_FILL` | `0x4a69aa`, `0x4d3516` | **Ported** |
| The tutorial marker's cell | `tutorial::FRAME_US` = 167 000 | `0x5e9aef` | **Ported** |
| The anchored dialog's place | `dialog::anchored_origin`, `dialog::layout_with_anchor`, `dialog::layout` | `0x523d3e..0x523ee2`, `0x436cea..0x436d5e` | **Ported** for the first anchored dialog; a later one needs `sims-game` (below) |

## 1. The overhead's third kind (`0x4a69aa`)

`0x4a69aa` takes person word 1 as a 32-bit value `v`:

- `0x4a69c8..0x4a69d8`: if `v < −20000` (`0xffffb1e0`), `v` becomes
  `−20000 − v`, and the number kind is chosen.
- `0x4a69da..0x4a69ea`: if the value is still below `−10000`
  (`0xffffd8f0`), it becomes `−10000 − v`, and the sound kind is chosen.
  A number-kind value is positive by then, so it never takes this branch.
- Both kinds format with `"%d"` (`0x6c08e4`, through `0x5d5290`).
- The sound kind plays its sound (`0x4a6a5b`, ported in `sims-vm` by
  #751), then draws through `0x4d3516`.

`0x4d3516` passes `(0xff, 0xcb, 0x17)` for the ink and `(0, 0, 0)` for
the fill through the display's colour function (vtable `+0x38`). It
then builds the same surface as the other kinds (`0x4d322c`).

The port packs to 5-6-5 bits and widens back, as `rgb565` does for the
other kinds. The ink is therefore `0xfe42`, which is `[0xff, 0xcb, 0x10]`.

| `v` | Text | Colours |
| --- | --- | --- |
| −20001 | `1` | magenta on black (unchanged) |
| −20000 | `10000` | yellow on black (**new**) |
| −15000 | `5000` | yellow on black (**new**) |
| −10001 | `1` | yellow on black (**new**) |
| −10000 | `-$10,000` | green on navy (unchanged) |

Before this change, `Overhead::of` returned `None` from −20000 to
−10001. Since #751, `sims-vm` emits that kind as
`UiEffectEvent::Overhead`. `sims-game` already feeds every value through
`Overhead::of` (`crates/sims-game/src/hud/interface.rs`), so the box now
shows with no `sims-game` change.

## 2. The tutorial marker's cell is 167 ms (`0x5e9aef`)

`0x5e9aef` arms the step timer for `_ftol(1 / rate × 1000.0 + 0.5)`
whole milliseconds, and re-arms it at each step. With rate 6.0 that is
167 ms, not a sixth of a second.

- `tutorial::FRAME_US` is now `167_000`.
- `cell_at` and `next_cell_us` follow from it.
- The unit test pins:
  - 167 000 itself;
  - the boundary: 166 999 µs is cell 0 and 167 000 µs is cell 1;
  - that a sixth of a second, plus one, is still cell 0.

`sims-game`'s marker test uses `FRAME_US` by name and still passes.

Residual B of the same record is not done here. That residual is
"moving a shown marker keeps its phase". It is in
`Game::place_tutorial_marker`, which is `sims-game`'s.

## 3. The anchored dialog is put by its anchor (mode 1)

### `dialog::anchored_origin(size, dialog, anchor)`

This is the mode 1 rule of `0x523d3e..0x523ee2`, as specified in the
#754 record:

- The window is split at `(w / 2, h / 2)`, truncated. The quarters are
  top left, top right, bottom left and bottom right, in that order.
- Each quarter is clipped to the anchor (`0x5de95f`). The strictly
  largest overlap wins. A tie keeps the earlier quarter, and no overlap
  gives the top left.
- The dialog goes by the anchor's corner for that quarter:
  - top left: its top left on the anchor's;
  - top right: its top right on the anchor's (`0x523e83`);
  - bottom left: its bottom left on the anchor's (`0x523e67`);
  - bottom right: its bottom right on the anchor's (`0x523e4b`).
- Right and bottom are exclusive, as `Rect`'s are.
- Nothing is clamped to the window.
- Areas and corners are computed in `i64`, so no anchor can overflow
  them. A corner beyond `i32` saturates.

### `dialog::layout_with_anchor(size, message, art, anchor)`

- An anchored dialog (`Presentation::anchored`) that fits the window is
  placed by `anchored_origin`. The anchor is the one passed, or, when `None`, the
  event owner's icon at its home (`tutorial_icon::home`), which is
  `(w − 46, 1)..(w − 1, 46)`.
- In any window at least 92 by 92, that home lies wholly in the top
  right quarter, so the dialog's top right goes on `(w − 1, 1)`. At 800 wide a `w`-wide dialog is at
  **`(799 − w, 1)`**, as in 1.91. The port used to put it at
  `(800 − w, 0)`.
- An unanchored dialog ignores the anchor and is centred as before.

`dialog::layout(size, message, art)` keeps its signature. It now calls
`layout_with_anchor(…, None)`, so every existing `sims-game` call site
compiles unchanged and gets the 1.91 placement for the first anchored
dialog.

### The port's guard for a dialog bigger than the window

This is a recorded divergence: 1.91 lets such a dialog overhang the
window.

- An anchored dialog the guard had to cut down is placed as the port
  placed it before it had an anchor:
  - flush with the window's right edge, so the dismiss box at its top
    right and its last button stay on screen as far as the window
    allows;
  - at the top, then kept to the bottom if modal or to the top if not.

  Clamping it against the anchor instead would push a dialog wider than
  a narrow window to x = 0, and its dismiss box off screen.
- An anchored dialog that fits is not clamped, as in 1.91. Only its
  origin is kept within 2^20 of the window (the layout's `WIDEST`), so
  no part's place can overflow, whatever anchor a host passes.
- The centred path is unchanged, byte for byte.

### Compatibility checked

- No `sims-game` test pins `(800 − w, 0)`. The one anchored-dialog
  `sims-game` test, `game::tests::dialogs`, checks that the dialog
  covers the icon's home column and that the icon hides. It passes with
  the dialog at `(799 − w, 1)`.
- No ratchet scene shows an anchored dialog. All 28 scenes are `ok`,
  and `ratchet.txt` is untouched.
- The `sims-ui` test that pinned the old corner now pins
  `(size[0] − 1 − w, 1)` at 800 and 1024 wide. Its tall-dialog cases,
  where the guard keeps the buttons or the dismiss box on screen, still
  hold.

One `sims-game` comment is now stale:
`crates/sims-game/src/game/tests/interface_pass.rs` says "A sound kind
or zero shows nothing". The test still passes, because it sends −15000
while a `$10` box is up, and the HUD keeps the box that is already
showing. With no box up, the same value now shows a yellow `5000`. The
comment should be reworded the next time `sims-game` is touched.

## The `sims-game` switchover hook (not changed here)

1.91 anchors a later anchored dialog on the icon's **remembered** rect,
not its home. Per the #754 record, Decision 4:

1. Keep the icon's remembered rect (`W + 0x10c`). It starts empty: the
   constructor `0x4ff6fe` sets it to −1.
2. Lay an anchored dialog out with
   `dialog::layout_with_anchor(size, message, art, Some(anchor))`. The
   anchor is the remembered rect while it is non-empty, otherwise the
   icon's current rect.
   - The sites are the `dialog::layout` calls for simulation dialogs in
     `crates/sims-game/src/hud/vm_dialogs.rs`, `hud/dialog_input.rs` and
     `hud/draw.rs`.
   - The neighborhood's dialogs are never anchored, so they can keep
     `dialog::layout`.
3. When an anchored dialog closes, store its rect (`0x437058` →
   `0x4ff7d7`). When one is answered, store its rect and start the
   icon's zoom home (`0x4370be` → `0x4ffa53`).
4. Clear the rect where `0x4ffd1d` runs (`0x4f67a9`, `0x4f6838`), once
   those two signals are named.

Until then, `None` gives the icon's home. That is exact for the first
anchored dialog, and for every anchored dialog after a reset.

## Verification

All gates use `--release`:

- `cargo fmt --all -- --check`;
- `cargo clippy --release --workspace --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --release -p sims-ui --no-deps`,
  both public and with `--document-private-items`;
- `cargo test --release -p sims-ui -p sims-game --no-fail-fast`, once
  with no `SIMS_*` variables and once with `SIMS_INSTALL` and
  `SIMS_RATCHET` set. With them set, 28 of 28 ratchet scenes are
  `ratchet: ok`.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations.

New `sims-ui` tests:

- `overhead::tests::from_minus_20000_to_minus_10001_is_a_yellow_number`,
  with the boundaries −20001, −20000, −10001 and −10000;
- `tutorial::tests::the_marker_plays_its_cells_up_and_back_down_every_167_ms`;
- `dialog::tests::presentation::an_anchored_dialog_goes_by_the_corner_of_the_quarter_its_anchor_overlaps_most`,
  covering each quarter, the icon's home, a straddle, a tie, no overlap,
  and a truncated middle;
- `dialog::tests::presentation::an_anchored_dialog_takes_the_anchor_it_is_given_and_a_centered_one_ignores_it`;
- `dialog::tests::presentation::an_anchored_dialog_sits_by_the_event_icon_home`,
  which replaces the corner test;
- `dialog::tests::presentation::an_anchored_dialog_cut_down_to_the_window_keeps_to_its_top_right`
  (a 20-wide window);
- `dialog::tests::presentation::an_extreme_anchor_does_not_overflow_the_layout`.
