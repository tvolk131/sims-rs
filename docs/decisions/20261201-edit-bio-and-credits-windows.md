# Editable biography (`cWinEditBio`) and the Credits screen (`cWinCredits`)

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{credits.rs, book.rs, edit_bio.rs, dialog.rs, lib.rs}`
  - `crates/sims-game/src/neighborhood/{drawing.rs, keys.rs, lot_saves.rs, lots_and_families.rs, mod.rs, opening.rs, pointer.rs, rezone_and_import.rs, shell_state.rs, travel_shell.rs}`
  - `crates/sims-game/src/game/{edit_bio_dialog.rs, budget_dialog.rs, commands.rs, coop_shell.rs, dialogs.rs, drawing.rs, mod.rs, opening.rs, pointer.rs, ticking.rs}`
  - `crates/sims-game/src/{hud.rs, main.rs}`
  - `crates/sims-formats/src/{iff_write.rs, strings.rs}`, `crates/sims-vm/src/boot.rs`, `crates/sims-sim/src/neighborhood_store.rs`
  - `crates/sims-game/tests/integration/{edit_bio.rs, main.rs, neighborhood_shell.rs, polish_tryon_books_nb_and_fast_saves.rs}`
  - `crates/sims-ui/tests/integration/book.rs`
- **Track:** 1.91 VM→UI parity audit, P2 windows.

Public API changes:

- `sims_ui::credits` (new): `FONT`, `LEAD_MS`, `LINE_MS`, `FADE_MS`, `RISE_AFTER_MS`, `CATCH_UP_MS`, `FRAME_MS`, `load_lines`, `Phase`, `Line`, `Layout`, `CreditsRoll`, `Key`, `closes`;
- `sims_ui::book`: `load_credits_pages`, `CREDITS_TABLES` and `UITEXT_CREDITS_STR` are removed (the paginated credits book was not the original's window);
- `sims_game::neighborhood::NeighborhoodShell::credits` (new); `credits_dialog` and `credits_snapshot` are removed;
- `sims_ui::edit_bio` (new): `INSET`, `RESOURCES`, `FONT`, `LIMIT`, `load_art`, `Layout`, `Action`, `Key`, `Editor`;
- `sims_ui::dialog`: `DialogState` keeps the entry's font, and the multiline entry's drawing takes its fill and ink colours and whether it is outlined (the Save Card passes its old colours and an outline);
- `sims_formats::iff_write::write_chunk_removing` and `sims_formats::strings::encode_western` (new);
- `sims_vm::Lot::{neighborhood_version_in, follow_character_file_commit}` (new); `NeighborhoodStore` is `Clone`;
- `sims_game::Game::{edit_bio_dialog, portrait_bio, edit_bio_page, dialog_select_all}` (new);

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
- The OK button is made by the control manager (vtable `+0x24`) with standard label 3 (`0x5e5214(3)`). The standard labels are set at start-up (`0x4f35c2`) from UIText `STR# 152` entries 1–4 (OK, Cancel, Yes, No → standard labels 3, 1, 4, 2); those four entries equal `STR# 142`'s first four in every language, so the port's `STR# 142` labels are the same text. It is centred, 20 above the window's bottom (`0x50b04a..0x50b07d`).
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
| 0x10 | 168, and the list ends: Init jumps to its cleanup (`0x50b2ef` → `0x50b34a`), so neither 164 nor 163 is read |
| 0x01 | 164 |
| — | 163, last, unless bit 0x10's table ended the list |

A table's strings are read in the game's language, or US English when the table has none in it.

Each string is split into lines (`0x50b425`):

- every CR and every LF ends a line;
- the first line is kept even when empty; later empty lines are dropped;
- a string ending in CR LF adds one empty line more;
- an empty string adds none.

Each line starts 750 ms after the one before it. A line (`0x50b602`, 0x48 bytes) is as wide as its text in the font and one font line tall; an empty line has an empty rectangle. It is centred in the bottom row, truncating, at the row's top (`0x50b73e`).

The port drops two things the old paginated book did, because the original does neither: it read UIText `STR# 163` when `Credits.iff` had nothing, and it filtered marker lines.

### Each frame (`0x50b7fd`, vtable `+0x164`)

**The roll's clock** (`0x50ac4b`) is the interface clock, but it moves on by at most 50 ms a frame when it lags behind. A clock of 0 means unset: every frame that finds it 0 takes the interface clock (`0x50ac4b..0x50ac59`).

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
  - `next_wake_us_with_window` wakes the shell every frame (33 ms) while it is up, and the roll advances only on those frames (`CreditsRoll::frame_due`), so extra shell ticks (pointer moves) do not speed up its 50 ms catch-up;
  - its close drains the shell's audio the same frame, so the map's music comes back at once;
  - a second open while it is up does nothing, and leaving the map (the Family Bin, Create a Family, a lot or loading) drops it;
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

## Decision 3: the editable biography is the original's window

Control-click on a roster portrait opens the biography editor (window vtable `0x66b3fc`, ctor `0x50d057`, `new 0xf4`). The opener (`0x51bc08`) tests Ctrl, builds the window, centres it on the root window (halved, truncated), pauses the game (`0x4d3d98(1)`), runs it modally (`DoModal` `0x5dab4b`), unpauses and deletes it. The text comes from `0x4e9a81` (via `0x4e97dc`).

### Init (`0x50d0f7`)

- The frame is the 3008 nine-slice (+0xe0); the inset is art 4991 (+0xdc).
- The window is the inset plus 16 on each side, and the button height plus 16 more below: width = inset width + 32, height = inset height + button height + 48. With the install's art that is 369×245.
- OK (+0xe4, id 3, standard label 3) and Cancel (+0xe8, id 1, standard label 1) come from the control manager (vtable `+0x24`). With gap = (width − both button widths) / 3, OK is at (gap, height − button height − 16) and Cancel at (2 × gap + OK's width, the same y).
- The text field (ctor `0x5f19f5`) is the inset less 4 on each side:
  - font slot 10 (`[0x6f2aec]`);
  - white text (`0x5f4591`, `[0x6f2a98]`), a black fill with a white caret (`0x5f44b1(0, white, white)`) and no outline (`0x5f44ef(0)`, `0x5f44fc(0)`);
  - no line limit (`0x5f4511(-1)`), so Enter types a line break (`0x5f28c4`);
  - at most 2048 characters (`0x5f45ba(0x800)`);
  - it opens with the text selected (`0x5f45c7`).

### Drawing, keys and events

- Draw (`0x50d4d4`, vtable `+0x164`): the nine-slice over the window, then the inset at (16, 16).
- Keys (`0x50d651`): Escape is Cancel.
- Events (`0x50d5aa`): OK's event 1 writes the text (`0x4e9a1a`) and closes (`0x5dad37(0x10)`); Cancel's event 1 and event 0x18 close.

### The write

`0x4e9a1a` writes only for a character whose file sits in the neighborhood's Characters mount (`0x43ba52` kind 1: registration bits 2–3 of `definition[+0xb4]` equal 4). It rewrites the character's catalog strings (`CTSS`, by the definition's catalog id, OBJD word 41) and removes a `CATS` of the same id (`0x40636e`, `0x470696`).

In the port:

- `sims_ui::edit_bio::Editor` is the window: the layout above, the multiline field, OK/Cancel presses and releases, Escape and Enter.
- `Game` opens it from a Ctrl-click on a portrait, holds the simulation as `DoModal` does (the pause light is on and no tick runs), and on OK writes the new text into the character file in the neighborhood store, without saving the lot. The write is checked against the neighborhood's revision. A lot opened by the shell stages the edit and the shell commits it, and a later lot save replays it into the character file.
- **Co-op:** `PROTOCOL_VERSION` and `Saved::FORMAT` are unchanged because the biography never enters the simulation. While co-op is starting or active, and while the lot holds a host's world (a guest that has left keeps it, and its local saves stay blocked), Ctrl-click on a portrait is a plain selection, and the shell drops a staged edit instead of writing it. Starting co-op or restoring a co-op snapshot closes an open editor without writing, as the Budget dialog does.


## Tests

- **`sims-ui` `credits.rs` unit tests:**
  - the table order, bit 0x10 ending the list, and the tables read from a built `Credits.iff`;
  - the CR/LF splitting;
  - the rows and the button at 800×600;
  - the line starts and the centring;
  - the clock's 50 ms catch-up and its 0 = unset sentinel;
  - frames due only every 33 ms, so extra ticks do not speed up the catch-up;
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
  - every close restores the map's music, the self-close included;
  - a second open does nothing, and opening the Family Bin drops it.
- **`polish_tryon_books_nb_and_fast_saves.rs`:** the Credits bar button now opens the roll.
- **`sims-game` `edit_bio_dialog.rs` unit test:** the rewrite replaces the US English biography, keeps the name, the other languages and the other resources, removes `CATS`, and is idempotent; split English runs and rows holding a NUL are refused; a length-prefixed table is rewritten.
- **`sims-ui` `edit_bio.rs` unit tests:** the layout at 800×600 from the inset size; the text opens selected and only the line break types among the control keys; inserts and pastes are capped at 2048 Windows-1252 bytes; navigation by wrapped rows and pages; buttons act on a release over the button pressed; a draw over procedural art.
- **`sims-game` `edit_bio.rs` (`SIMS_INSTALL`):**
  - Ctrl-click opens the editor with the current text and keeps the selection; the game is paused and does not tick;
  - Escape and Cancel discard; OK writes the character file without saving the lot, the portrait's tip shows the new text, and the text survives a lot save and re-entry;
  - starting co-op closes the editor without writing, neither host nor peer can open it in co-op, and a guest that has left (still holding the host's world) cannot either.

## Residuals

- **Credits:**
  - Init saves and zeroes the float `[0x6fe888]` and restores it on cleanup. It has 62 references and its meaning is not known; the port does not model it.
  - The original scrolls the drawn rows with a blit between frames; the port redraws the whole window each frame. The pixels are the same.
  - The 15-bit display path of the blend (`0x49a82c`) is not ported; the port draws for the 16-bit display.
  - The window sets the app's `[[0x6e48bc] + 0x2c] + 0x60`:
    - Init sets it to 100 (`0x50b40f`);
    - the window's vtable `+0x94` sets it to 30 (`0x50bc5d`);
    - `+0x98` and cleanup set it to 0 (`0x50bc79`, `0x50b7c6`).

    It is a frame rate: the pacing code (`0x5c8caa`) waits floor(1000 / rate) ms between frames. While the roll is up the port runs a frame every 1000 / 30 = 33 ms (`FRAME_MS`). The brief 100/s rate between Init and vtable `+0x94` is not modelled.
  - When `Credits.iff` has no string in a table, the original falls back to the string set's CST file (`\0CST`, `0x47028b`, `0x4702ce`). The port reads only the IFF tables.
- **Save Card:** its description field has the same setup as the biography's (`0x50db67..0x50dba0`: black fill, white text). The port still draws it in its old entry colours; that is unchanged here.
- **Dispose popup:** see Decision 2.
- **Biography:**
  - The field's scroll bar is not drawn.
  - The write needs a lot opened from the neighborhood store. A lot opened without one leaves the text unchanged and shows a note; the original writes the character file directly.
  - The buttons' labels come from `STR# 142` (equal to `STR# 152`'s first four, see Decision 1).
  - On a visit, Ctrl-click on a portrait is a plain selection: the trip fences its own store writes (its outfit commits and the return), and a biography write in between would need that fence too.
  - The rewrite refuses, with a note, a catalog table whose US English rows are split into more than one run (the native loader puts a later run first, `0x46ffcc`) or whose rows hold a NUL (possible in a length-prefixed table); the original writes those tables anyway.
