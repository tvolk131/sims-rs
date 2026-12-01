# Editable biography (`cWinEditBio`) and the Credits screen (`cWinCredits`)

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{credits.rs, book.rs, lib.rs}`
  - `crates/sims-game/src/neighborhood/{drawing.rs, keys.rs, mod.rs, opening.rs, pointer.rs, rezone_and_import.rs, shell_state.rs}`
  - `crates/sims-game/tests/integration/{neighborhood_shell.rs, polish_tryon_books_nb_and_fast_saves.rs}`
  - `crates/sims-ui/tests/integration/book.rs`
  - EDIT_BIO_SCOPE
- **Track:** 1.91 VM→UI parity audit, P2 windows.

Public API changes:

- `sims_ui::credits` (new): `FONT`, `LEAD_MS`, `LINE_MS`, `FADE_MS`, `RISE_AFTER_MS`, `CATCH_UP_MS`, `FRAME_MS`, `load_lines`, `Phase`, `Line`, `Layout`, `CreditsRoll`, `Key`, `closes`;
- `sims_ui::book`: `load_credits_pages`, `CREDITS_TABLES` and `UITEXT_CREDITS_STR` are removed (the paginated credits book was not the original's window);
- `sims_game::neighborhood::NeighborhoodShell::credits` (new); `credits_dialog` and `credits_snapshot` are removed;
- EDIT_BIO_API

`Saved::FORMAT`, `PROTOCOL_VERSION`, the snapshot formats and `crates/sims-game/tests/ratchet.txt` are unchanged.

No credit text is in the repository: every credit line is read at run time from the player's `GameData/Credits.iff`, and the tests check counts, timing and geometry, never text.

## Decision 1: the Credits screen is the original's rising roll, read from the install

The port showed the credits as a paginated reference book. The original's window (vtable `0x66af1c`, ctor `0x50aec9`, `new 0x160`) is a timed roll, and the port now plays it.

### Opening and closing

The map logo's handler (Magic Town's at `0x552eff`) does this, in order:

1. Returns if a Credits window is already up (`[0x6f5781]`).
2. Builds the window, calls the map's vtable `+0x98`, and starts the credits music (`0x6cdd88` on Magic Town, `0x6cda84` on every other map). The port already chose the music in `open_credits_with_music`.
3. Sizes the window to the map window's rectangle (vtable `+0x60`), runs it modally (`DoModal` `0x5dab4b`) and deletes it (`0x5da5ce`).
4. Restores the map's music (`0x552fc5` on Magic Town) and calls the map's vtable `+0x94`.

The window closes three ways:

- Escape or Enter (`0x50bcbe`);
- its OK button's event 1 (`0x50bc93`);
- by itself, once no line is left (`0x50bbfd`: vtable `+0x12c` with 1, as OK does).

It has no other mouse handling. In the port, every close restores the map's music, and while the roll is up:

- other keys and the wheel are swallowed;
- presses off the OK button do nothing;
- the press plays the interface click.

### Init (`0x50afc0`)

- The background is the 3008 nine-slice over the whole window.
- The OK button is made by the control manager (vtable `+0x24`) with standard label 3 (`0x5e5214(3)`: UIText `STR# 142` index 1). It is centred, 20 above the window's bottom (`0x50b04a..0x50b07d`).
- The two rows (`0x50b082..0x50b0e5`):
  - the top row, where lines fade out: {16, 100, w − 16, 140};
  - the bottom row, where they fade in: {16, h − 200, w − 16, h − 160}.
- The lines' font is slot 14 (`[0x6f2afc]`).
- The roll's start is now + 1000 ms.

### The lines

The lines come from `GameData/Credits.iff` (`0x4fff1b`). The installed packs' edition bits (`[0x6e48bc] + 0x66`, the port's `Install::expansions.0`) choose the tables, read in this order:

| Bit | `STR#` |
| --- | --- |
| 0x80 | 171 |
| 0x40 | 170 |
| 0x20 | 169 |
| 0x08 | 167 |
| 0x04 | 166 |
| 0x02 | 165 |
| 0x10 | 168, then bit 0x01 is skipped (`0x50b2ef`) |
| 0x01 | 164 |
| always | 163 |

A table's strings are read in the game's language, or US English when the table has none in it.

Each string is split into lines (`0x50b425`):

- every CR and every LF ends a line;
- the first line is kept even when empty; later empty lines are dropped;
- a string ending in CR LF adds one empty line more;
- an empty string adds none.

Each line starts 750 ms after the one before it. A line (`0x50b602`, 0x48 bytes) is as wide as its text in the font and one font line tall; an empty line has an empty rectangle. It is centred in the bottom row, truncating, at the row's top (`0x50b73e`).

The port drops two things the old paginated book did, because the original does neither: it read UIText `STR# 163` when `Credits.iff` had nothing, and it filtered marker lines.

### Each frame (`0x50b7fd`, vtable `+0x164`)

**The roll's clock** (`0x50ac4b`) is the interface clock, but it moves on by at most 50 ms a frame when it lags behind.

**The rise.** On the first frame the lines do not move. After that, the risen distance is −trunc((u32)(clock − start) × 0.035 + 0.5) (`[0x6cc714]`, `[0x666578]`), and every rising line moves by the change since the last frame.

**Each line's phases** (`0x50acd7`):

1. **Waiting** until the clock reaches its start.
2. **Fading in:** from 0 to 1 over 400 ms on the interface clock (`0x4733b7`/`0x473390`, linear).
3. **Rising**, once the fade has ended or the clock is 400 ms past its start (`[0x66aee4]`). It moves up with the rise. When its top reaches the top row's top, it is clamped there and starts to fade out.
4. **Fading out:** from 1 to 0 over 400 ms. It is removed when the fade ends.

**Drawing** (`0x50ad95`):

- A rising line's place in the climb is t = y × scale + offset (f32), where scale is 1 / (top row − bottom row), so t runs from 0 at the bottom row to 1 at the top row.
- Its brightness is b = 2t up to 0.5 and 2 − 2t after.
- It is drawn in the label colour (`[0x6f2a94]` = 0xc679), blended toward white by trunc(b × 255 + 0.5) >> 3.
- A fading line is blended from the background colour to the label colour by its fade. The background colour (`[0x6f3648]`) is the pixel the nine-slice drew at (sheet width, sheet height).
- The blend is the 16-bit table blend `0x49a60b`, which keeps 5 bits of green.

### The port

- `sims_ui::credits::CreditsRoll` holds the lines, the rows, the roll's clock and the OK button. `advance`, `draw`, `press`/`hover`/`release`, `resize` and `finished` drive it.
- `NeighborhoodShell` keeps one in `credits`:
  - `tick_shell` advances it every frame and closes it when it has finished;
  - `next_wake_us_with_window` wakes the shell every 30 ms while it is up;
  - the frame draws it over the whole window.
- The roll follows a resize of the window. The original's window cannot change size while it is up.

## Decision 2: the dispose popup (`0x66b25c`) is documented, not ported

The audit listed vtable `0x66b25c` as an unknown window. It is `cWinDisposePopup`: ctor `0x50ca18`, made by the control panel's Init at `0x50a0ee`.

It is the sell strip shown while the hand tool holds a lot object in Buy or Build mode:

- art 4910 and 2036;
- UIText `STR# 136` indices 0–5 for its prompts;
- the refund factor is 0, 0.8 or 1.0;
- a click on it, Delete or Backspace sells the held object (`0x487e18`).

The port already has the Buy-mode prompt and the sale. The remaining differences are the strip's own art and its exact prompt choice, about five behaviours in all. They are kept for a later Buy/Build polish pass, so this PR stays small.

EDIT_BIO_DECISION

## Tests

- **`sims-ui` `credits.rs` unit tests:**
  - the table order and the bit 0x10 skip;
  - the CR/LF splitting;
  - the rows and the button at 800×600;
  - the line starts and the centring;
  - the clock's 50 ms catch-up;
  - a line's phases and timing;
  - the rise and the spacing;
  - the colours through the blend table;
  - the OK button's press and release;
  - a draw over procedural art.
- **`sims-game` `neighborhood_shell.rs` (`SIMS_INSTALL`):**
  - the lines read from the install: starts 750 ms apart, centred in the bottom row, nothing shown during the 1 s lead, and the window covering the map;
  - the first line fades in, then rises;
  - the roll follows a resize;
  - Escape, Enter and the OK button close it, but a press elsewhere or a release off the button does not;
  - left alone, it closes itself within 200 ms of fade in + climb + fade out after the last line;
  - every close restores the map's music.
- **`polish_tryon_books_nb_and_fast_saves.rs`:** the Credits bar button now opens the roll.
- EDIT_BIO_TESTS

## Residuals

- **Credits:**
  - Init saves and zeroes the float `[0x6fe888]` and restores it on cleanup. It has 62 references and its meaning is not known; the port does not model it.
  - The original scrolls the drawn rows with a blit between frames; the port redraws the whole window each frame. The pixels are the same.
  - The 15-bit display path of the blend (`0x49a82c`) is not ported; the port draws for the 16-bit display.
  - The window sets the app's `[[0x6e48bc] + 0x2c] + 0x60`:
    - Init sets it to 100 (`0x50b40f`);
    - the window's vtable `+0x94` sets it to 30 (`0x50bc5d`);
    - `+0x98` and cleanup set it to 0 (`0x50bc79`, `0x50b7c6`).

    The port reads it as the idle interval in milliseconds and wakes the shell every 30 ms while the roll is up.
- **Dispose popup:** see Decision 2.
- EDIT_BIO_RESIDUALS
