# The Help Topics dialog is the original's window

*Decided 2026-11-29.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{help,dialog,hud,art}.rs`
  - `crates/sims-ui/tests/integration/ui_ratchet.rs`
  - `crates/sims-game/src/game/{help_dialog,drawing}.rs`, `crates/sims-game/src/hud.rs`
  - `crates/sims-game/tests/integration/help.rs`
- **Supersedes:**
  - the placeholder reader this file first described;
  - the kHelpBtn item under "Not done" in `20261127-ui-hud-parity-polish.md`;
  - the help window and steady-red pause items under "Not ported" in
    `20261121-control-panel-visibility-friends-pause-help-pet.md`.

## Context

The control panel's question-mark button (`0x53aaad`) builds a modal
window of 0x188 bytes (`0x50e8d3`). The window lists help topics and shows
the selected topic's article. The first port drew a reader of its own
design, with a heading, the topic title over the article, and a dimmed
game behind it. None of those is in the original.

## Decision

`sims_ui::help::HelpDialog` lays out and draws the original's window from
the install's art. The geometry is read from `Init` (`0x50e9b8`) and
measured against a 1.91 capture at 800×600. The capture is the Goths'
house at night, with the dialog just opened, and it stays in the local
cache.

### What `Init` builds

| Part | Address | What it does |
| --- | --- | --- |
| Frame | `0x50e9e1..0x50e9ef` | Loads `PopupInfoTiles` (3008, `0xbc0`) into `+0x118`. |
| Frame | `0x50eee4` | Draws the sheet as a 3×3 nine-slice over the window. |
| OK button | `0x50ea2a..0x50ea43` | `CtrlMgr` slot `+0x24` with standard label 3 (`0x5e5214`, `STR#` 142 entry 1), stored at `+0x10c`. |
| Article pane | `0x50eac6..0x50eb5f` | `CtrlMgr` slot `+0x28`, stored at `+0x110`, 340 wide (`[0x6f36b8]`). |
| List | `0x50eb62..0x50ebfc` | Class `0x5f4f77` at `+0x108` in the caller's font (`[0x6f2af4]`, size 12). It shows 12 rows (`+0xe8`) and sits at (20, 20) (`[0x6f36d0]`, `[0x6f36d4]`). |
| Titles | `0x50ec7d..0x50ed8a` | Reads `STR#` 0xa6 from `UIText.iff` and adds every other entry. The list is as wide as its widest title plus 25 (`0x4ec07f`). |

The rest of the layout (`0x50edb2..0x50ee6e`):
- The article pane starts 20 right of the list (the `+0x14` at
  `0x50edd2`). It is as tall as the list.
- The window is 20 wider than the article's right edge and two button
  heights taller than the list's bottom (`0x4cb040`).
- The button is centred across the window, half a button height under
  the list.
- The window is centred on the screen (`0x4b4491`, vtable `+0x64`).

### The list (vtable `0x675734`)

- A row is the font's line height (`+0x58`, `0x41691c`) plus 3
  (`0x5f5091`): 26 pixels in size 12.
- Each row is a text-only button (`0x5e3844`) as wide as the list less
  20. The selected row is cyan, the row under the pointer is white, and
  the rest use the label colour (`0x5e3b40..0x5e3c3e`).
- The scrollbar (`0x5f683e`, `+0xe0`) runs down the list's right 20
  pixels. It uses `WinScrol` (21), whose cells are 17×20:
  - 0 and 1 are the up arrow and the up arrow pressed;
  - 2 is the thumb, which is always 20 tall;
  - 3 is the track, repeated from the track's top;
  - 4 and 5 are the down arrow and the down arrow pressed.
- Selecting row *i* (message 0x15, `0x50ef57`):
  - puts `STR#` entry 2*i*+2 in the article pane;
  - scrolls the article to its top (`+0xd4`, vtable `+0x1c`);
  - scrolls the list only as far as it takes to show the row (`0x5f579e`).

### The caller (`0x53aaad..0x53ab5a`)

- The caller restores the topic last selected (`[cp + 0x1f0]`,
  `0x50f07a`) and stores it again on close (`0x50f066`). A new list
  starts at its top, so reopening scrolls only as far as that row.
- Enter and Escape press OK (`0x50f013`).
- Around the modal loop (`0x4f6b95`), `0x4d3d98` sets `[game + 0x119]`
  to 1 and then back to 0, and refreshes the pause button through
  `0x53b536(3)`. If the game is unpaused in Live mode, that is state 1:
  steady red (`0x53b67b..0x53b690`). If the game is paused, the button
  stays in state 2 and keeps blinking. `Controls::modal_pause` carries
  the flag, and the game sets it each frame while the dialog is open.
  The capture shows the button red.

### Measured, not read

- The article uses font 11. Its lines in the capture are 21 pixels
  apart, which is font 11's line height. The text is drawn 2 pixels in
  from the pane's left edge and 2 pixels down from its top.
- It wraps at 336 pixels (the pane less 2 pixels on each side), and at
  20 pixels less when it needs its own scrollbar.
- The capture's article has no scrollbar, so the port shows one only
  when the text runs past the pane.
- A row's title is drawn at the row's top-left corner.
- The list's width measures titles with the font's measure, the advances
  plus `width_extra` (`Font::box_width`). Measuring with only the
  advances made the window one pixel narrow.

## Match

The port draws the dialog as first opened over the capture. With the
complete-collection install, the window is at (111, 101) and is 577×398,
the original's bounds. The list is 177 wide, the article pane is at
x 328, and OK is at (349, 449).

Of the 229,646 pixels in those bounds:

| Measure | Pixels | Share |
| --- | --- | --- |
| RGB565 codes match | 229,630 | 99.993% |
| Every channel within 8 levels | 229,641 | 99.998% |
| Same RGB888 values | 3,993 | 1.74% |

- **RGB888 match is low because of the capture.** The capture widens
  5-6-5 differently from `hud::rgb565`. For example, the fill is 82
  there and 81 here. This was already seen in
  `20261115-help-system-dialog-matches-original.md`.
- **The 16 pixels that differ** are on rows 413 to 416, at the top
  corners of the list's down arrow. There the original shows track
  pixels where cell 4's corners are opaque. Drawing the track under the
  whole bar, or the arrow first, would not explain it. (Resolved in
  `20261130-hud-job-balloons-and-floor-up.md`: a vertical bar draws
  cells 6 to 11, and the check now allows no difference.)
- The frame is opaque, so drawing over black gives the same counts.
- `ui_ratchet::the_help_topics_dialog_matches_the_191_capture` checks
  the bounds and allowed at most 16 pixels to differ (none since
  `20261130-hud-job-balloons-and-floor-up.md`). It needs
  `SIMS_INSTALL` and the private capture (`SIMS_HELP_TOPICS_ORACLE`).

## Fallbacks

The open-pack art (`Art::clean_room_procedural`) supplies a procedural
`WinScrol` strip next to its 3008 sheet and its button. Without an
install there are no topics. The list is then 25 wide, and the article
says that topics are unavailable. Without any art at all, the frame is a
flat fill with an edge, and nothing panics. Without a usable `WinScrol`
sheet, the scrollbar parts are drawn as flat fills, and without a
`WinBtn` sheet so is OK, so nothing that takes a press is invisible. Without a label table, the button reads "OK".

## Unchanged from the first port

- **Ticks and speed.** In single player the lot stops stepping while the
  dialog is open, and its speed stays as it was.
- **Timers.** In single player, an armed non-modal auto-answer keeps
  its remaining time.
- **Co-op.** The dialog captures local input while shared ticks
  continue, and the host's timers keep running, so an armed auto-answer
  can expire while it is open.
- **Keys.** Up and Down select topics, and Page Up and Page Down scroll
  the article. These are the port's own; the original list's key
  handling was not traced.
- **Wheel.** Over the list, the mouse wheel scrolls the list.
  Anywhere else, including the margins and the OK button, it scrolls the
  article.
- **Click.** Releasing on OK plays the HUD's click, as the port's other
  buttons do. That sound was not checked against the original.
- **Thumb drag.** A dragged thumb moves by the pointer's vertical
  movement since the press, and its place on the track picks the offset,
  so the track's ends are the pane's ends. A sideways move scrolls
  nothing. A key, the wheel or a new topic that moves the pane lets go of
  the thumb.
- **Arrows.** A held arrow shows pressed only while the pointer is on it.

## Not done

- **Auto-repeat on held arrows.** A held arrow does not repeat. A press
  scrolls one line and shows the pressed cell until release.
- **Other sounds.** Rows and scrollbar parts make no sound.
- **`WinScrol` cells 6 to 11** and **the narrower article**: resolved in
  `20261130-hud-job-balloons-and-floor-up.md` (the vertical bar's cells;
  the narrowing is overwritten before use).
- **Timer policy.** Whether the original's 40 s auto-answer runs during
  the modal loop is **unverified**.

What would reopen it: a capture with a long article, a scrolled list, or
another screen size that disagrees.
